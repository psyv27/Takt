import { createHash, randomBytes } from 'node:crypto';

export const communitySchema = `
  CREATE TABLE IF NOT EXISTS communities (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64)
  ) STRICT;
  CREATE TABLE IF NOT EXISTS community_members (
    community_id INTEGER NOT NULL REFERENCES communities(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id),
    role TEXT NOT NULL CHECK (role IN ('owner', 'moderator', 'member')),
    PRIMARY KEY (community_id, user_id)
  ) STRICT;
  CREATE UNIQUE INDEX IF NOT EXISTS community_owner
    ON community_members (community_id) WHERE role = 'owner';
  CREATE INDEX IF NOT EXISTS memberships_by_user ON community_members (user_id);
  CREATE TABLE IF NOT EXISTS channels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    community_id INTEGER NOT NULL REFERENCES communities(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    kind TEXT NOT NULL CHECK (kind IN ('text', 'voice'))
  ) STRICT;
  CREATE INDEX IF NOT EXISTS channels_by_community ON channels (community_id);
  CREATE TABLE IF NOT EXISTS community_invites (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    community_id INTEGER NOT NULL REFERENCES communities(id) ON DELETE CASCADE,
    issuer_id INTEGER NOT NULL REFERENCES users(id),
    code_hash BLOB NOT NULL UNIQUE CHECK (length(code_hash) = 32),
    expires_at INTEGER NOT NULL
  ) STRICT;
  CREATE INDEX IF NOT EXISTS invites_by_community ON community_invites (community_id, expires_at);
`;

const inviteLifetime = 24 * 60 * 60;
const digest = code => createHash('sha256').update(code).digest();
const validId = id => Number.isSafeInteger(id) && id > 0;
const actions = {
  'community.create': ['name'],
  'community.rename': ['communityId', 'name'],
  'community.delete': ['communityId'],
  'channel.create': ['communityId', 'kind', 'name'],
  'channel.rename': ['communityId', 'channelId', 'name'],
  'channel.delete': ['communityId', 'channelId'],
  'invite.create': ['communityId'],
  'invite.revoke': ['communityId', 'inviteId'],
  'invite.accept': ['code'],
  'member.role': ['communityId', 'userId', 'role'],
  'member.remove': ['communityId', 'userId'],
};

export function communities(db, { fail, audit, now }) {
  const one = (sql, ...args) => db.prepare(sql).get(...args);
  const rows = (sql, ...args) => db.prepare(sql).all(...args).map(row => ({ ...row }));
  const run = (sql, ...args) => db.prepare(sql).run(...args);
  const invalid = () => fail(400, 'invalid_request');
  const missing = () => fail(404, 'not_found');
  const invalidInvite = () => fail(400, 'invalid_invite');
  const checkLimit = (sql, id, limit) => {
    if (one(sql, id).n >= limit) fail(409, 'limit_reached');
  };

  function validate(action, data) {
    if (typeof action !== 'string' || !Object.hasOwn(actions, action) ||
        !data || typeof data !== 'object' || Array.isArray(data)) invalid();
    const keys = actions[action];
    if (Object.keys(data).length !== keys.length) invalid();
    for (const key of keys) {
      if (!Object.hasOwn(data, key) || (key.endsWith('Id') && !validId(data[key]))) invalid();
    }
    if (keys.includes('role') && !['moderator', 'member'].includes(data.role)) invalid();
    if (keys.includes('kind') && !['text', 'voice'].includes(data.kind)) invalid();
    if (keys.includes('name')) {
      const raw = data.name;
      if (typeof raw !== 'string' || raw.length > 256 ||
          /[\p{Cc}\p{Cs}\p{Zl}\p{Zp}\p{Bidi_Control}]/u.test(raw)) invalid();
      const name = raw.trim().normalize('NFC');
      if ([...name].length > 64 || !/[^\s\p{Default_Ignorable_Code_Point}\p{M}]/u.test(name)) invalid();
      return name;
    }
  }

  function list(actor) {
    if (!actor.isOwner) {
      return rows(`SELECT c.id, c.name, m.role FROM community_members m
        JOIN communities c ON c.id = m.community_id WHERE m.user_id = ? ORDER BY c.id`, actor.id);
    }
    return rows(`SELECT c.id, c.name, coalesce(m.role, 'admin') AS role
      FROM communities c LEFT JOIN community_members m
        ON m.community_id = c.id AND m.user_id = ?
      ORDER BY c.id`, actor.id);
  }

  function access(actor, id) {
    if (!validId(id)) invalid();
    const community = one(`SELECT c.id, c.name, m.role FROM communities c
      LEFT JOIN community_members m ON m.community_id = c.id AND m.user_id = ?
      WHERE c.id = ?`, actor.id, id);
    if (!community || (!community.role && !actor.isOwner)) missing();
    const manage = actor.isOwner || community.role === 'owner';
    return { community, manage, moderate: manage || community.role === 'moderator' };
  }

  function detail(actor, id) {
    const { community, moderate } = access(actor, id);
    return {
      id, name: community.name, role: community.role ?? 'admin',
      channels: rows('SELECT id, name, kind FROM channels WHERE community_id = ? ORDER BY id', id),
      members: rows(`SELECT u.id, u.username, m.role FROM community_members m
        JOIN users u ON u.id = m.user_id WHERE m.community_id = ? ORDER BY u.id`, id),
      invites: moderate ? rows(`SELECT i.id, i.expires_at AS expiresAt FROM community_invites i
        JOIN users u ON u.id = i.issuer_id
        LEFT JOIN community_members issuer ON issuer.community_id = i.community_id AND issuer.user_id = i.issuer_id
        WHERE i.community_id = ? AND i.expires_at > ? AND u.disabled = 0
        AND (u.is_owner = 1 OR issuer.role IN ('owner', 'moderator')) ORDER BY i.id`, id, now()) : [],
    };
  }

  function addMember(id, userId, role) {
    checkLimit('SELECT count(*) AS n FROM community_members WHERE user_id = ?', userId, 100);
    checkLimit('SELECT count(*) AS n FROM community_members WHERE community_id = ?', id, 512);
    run('INSERT INTO community_members (community_id, user_id, role) VALUES (?, ?, ?)', id, userId, role);
  }

  // Called alongside account suspension so reactivation cannot restore old codes.
  function revokeIssued(userId) {
    if (!validId(userId)) invalid();
    run('DELETE FROM community_invites WHERE issuer_id = ?', userId);
  }

  // The caller starts BEGIN IMMEDIATE before reading the authenticated actor.
  // Membership checks, writes, invite consumption and audit must commit together.
  function perform(actor, action, data) {
    if (!db.isTransaction) throw new Error('A transaction is required for community changes');
    const name = validate(action, data);
    if (action === 'community.create') {
      const id = run('INSERT INTO communities (name) VALUES (?)', name).lastInsertRowid;
      addMember(id, actor.id, 'owner');
      run(`INSERT INTO channels (community_id, name, kind)
           VALUES (?, 'общий', 'text'), (?, 'Гостиная', 'voice')`, id, id);
      audit(actor.id, action, String(id));
      return { communityId: id };
    }
    if (action === 'invite.accept') {
      if (typeof data.code !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(data.code)) invalidInvite();
      const invite = one(`SELECT i.id, i.community_id FROM community_invites i
        JOIN users u ON u.id = i.issuer_id
        LEFT JOIN community_members issuer ON issuer.community_id = i.community_id AND issuer.user_id = i.issuer_id
        WHERE i.code_hash = ? AND i.expires_at > ? AND u.disabled = 0
        AND (u.is_owner = 1 OR issuer.role IN ('owner', 'moderator'))`, digest(data.code), now());
      if (!invite) invalidInvite();
      const id = invite.community_id;
      if (one('SELECT 1 FROM community_members WHERE community_id = ? AND user_id = ?', id, actor.id)) {
        fail(409, 'already_member');
      }
      addMember(id, actor.id, 'member');
      run('DELETE FROM community_invites WHERE id = ?', invite.id);
      audit(actor.id, action, `${id}:${invite.id}`);
      return { communityId: id };
    }

    const { communityId: id, channelId, inviteId, userId } = data;
    const { manage, moderate } = access(actor, id);
    const moderatorAction = action.startsWith('channel.') || action.startsWith('invite.');
    if (!(moderatorAction ? moderate : manage)) fail(403, 'forbidden');
    let target = String(id);
    const result = { communityId: id };
    switch (action) {
      case 'community.rename':
        run('UPDATE communities SET name = ? WHERE id = ?', name, id);
        break;
      case 'community.delete':
        run('DELETE FROM communities WHERE id = ?', id);
        break;
      case 'channel.create': {
        checkLimit('SELECT count(*) AS n FROM channels WHERE community_id = ?', id, 100);
        const created = run('INSERT INTO channels (community_id, name, kind) VALUES (?, ?, ?)', id, name, data.kind);
        target += ':' + created.lastInsertRowid;
        break;
      }
      case 'channel.rename':
        if (!run('UPDATE channels SET name = ? WHERE community_id = ? AND id = ?', name, id, channelId).changes) missing();
        target += ':' + channelId;
        break;
      case 'channel.delete':
        if (!run('DELETE FROM channels WHERE community_id = ? AND id = ?', id, channelId).changes) missing();
        target += ':' + channelId;
        break;
      case 'invite.create': {
        const time = now();
        // Expired or no longer authorized codes may not occupy the invitation
        // quota (even if an old database has stale invitation rows).
        run(`DELETE FROM community_invites WHERE community_id = ? AND (expires_at <= ? OR NOT EXISTS (
          SELECT 1 FROM users u LEFT JOIN community_members issuer
          ON issuer.community_id = community_invites.community_id AND issuer.user_id = u.id
          WHERE u.id = community_invites.issuer_id AND u.disabled = 0
          AND (u.is_owner = 1 OR issuer.role IN ('owner', 'moderator'))
        ))`, id, time);
        checkLimit('SELECT count(*) AS n FROM community_invites WHERE community_id = ?', id, 50);
        result.code = randomBytes(32).toString('base64url');
        result.expiresAt = time + inviteLifetime;
        const created = run(`INSERT INTO community_invites (community_id, issuer_id, code_hash, expires_at)
          VALUES (?, ?, ?, ?)`, id, actor.id, digest(result.code), result.expiresAt);
        target += ':' + created.lastInsertRowid;
        break;
      }
      case 'invite.revoke':
        if (!run('DELETE FROM community_invites WHERE community_id = ? AND id = ?', id, inviteId).changes) missing();
        target += ':' + inviteId;
        break;
      case 'member.role':
      case 'member.remove': {
        const member = one('SELECT role FROM community_members WHERE community_id = ? AND user_id = ?', id, userId);
        if (!member) missing();
        if (member.role === 'owner') fail(403, 'forbidden');
        if (action === 'member.remove') {
          run('DELETE FROM community_members WHERE community_id = ? AND user_id = ?', id, userId);
        } else {
          run('UPDATE community_members SET role = ? WHERE community_id = ? AND user_id = ?', data.role, id, userId);
        }
        // On privilege transitions, including a later promotion, discard
        // any prior codes rather than silently resurrecting stale ones.
        if (action === 'member.remove' || member.role !== data.role) {
          run('DELETE FROM community_invites WHERE community_id = ? AND issuer_id = ?', id, userId);
        }
        target += ':' + userId;
        break;
      }
      default:
        invalid();
    }
    audit(actor.id, action, target);
    return result;
  }

  return { list, detail, perform, revokeIssued };
}

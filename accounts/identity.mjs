import { argon2, randomBytes, createHash, timingSafeEqual } from 'node:crypto';
import { promisify } from 'node:util';
import { DatabaseSync } from 'node:sqlite';

export class RequestError extends Error {
  constructor(status, code) {
    super(code);
    this.status = status;
  }
}
export function fail(status, code) { throw new RequestError(status, code); }

export function fields(data, ...expected) {
  if (!data || typeof data !== 'object' || Array.isArray(data) ||
      Object.keys(data).length !== expected.length ||
      !expected.every(k => Object.hasOwn(data, k))) fail(400, 'invalid_request');
}
export const sessionLifetime = 12 * 3600;
const idleLifetime = 30 * 60;
const actionWindow = 60;
const actionsPerWindow = 120;
const messageSendsPerWindow = 30;
const messageReadsPerWindow = 180;
const digest = text => createHash('sha256').update(text).digest('hex');
const hash = promisify(argon2);
const profile = 'argon2id-v19-m32768-t3-p1';
const dummySalt = randomBytes(16);
const dummyHash = randomBytes(32);
const schema = `
  CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL COLLATE NOCASE UNIQUE
      CHECK(length(username) BETWEEN 3 AND 32 AND username NOT GLOB '*[^a-zA-Z0-9_]*'),
    profile TEXT NOT NULL CHECK(profile='${profile}'),
    salt BLOB NOT NULL UNIQUE CHECK(length(salt)=16),
    verifier BLOB NOT NULL CHECK(length(verifier)=32),
    is_owner INTEGER NOT NULL DEFAULT 0 CHECK(is_owner IN (0,1)),
    disabled INTEGER NOT NULL DEFAULT 0 CHECK(disabled IN (0,1)),
    generation INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    CHECK(is_owner=0 OR disabled=0)
  ) STRICT;
  CREATE UNIQUE INDEX single_owner ON users(is_owner) WHERE is_owner=1;
  CREATE TRIGGER immutable_global_role BEFORE UPDATE OF is_owner ON users
    BEGIN SELECT RAISE(ABORT,'immutable global role'); END;
  CREATE TRIGGER protect_owner BEFORE DELETE ON users WHEN OLD.is_owner=1
    BEGIN SELECT RAISE(ABORT,'owner cannot be removed'); END;
  CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY CHECK(length(token_hash)=64),
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    issued INTEGER NOT NULL, expires INTEGER NOT NULL, last_seen INTEGER NOT NULL
  ) STRICT;
  CREATE INDEX sessions_by_user ON sessions(user_id, issued);
  CREATE INDEX sessions_expiry ON sessions(expires);
  CREATE TABLE attempts (
    bucket TEXT PRIMARY KEY, expires INTEGER NOT NULL, hits INTEGER NOT NULL
  ) STRICT;
  CREATE INDEX attempt_expiry ON attempts(expires);
  CREATE TABLE audit (
    id INTEGER PRIMARY KEY, at INTEGER NOT NULL,
    actor_id INTEGER NOT NULL REFERENCES users(id), action TEXT NOT NULL, target TEXT NOT NULL
  ) STRICT;
  CREATE TRIGGER keep_audit BEFORE DELETE ON audit
    BEGIN SELECT RAISE(ABORT,'append only'); END;
  CREATE TRIGGER keep_audit_history BEFORE UPDATE ON audit
    BEGIN SELECT RAISE(ABORT,'append only'); END;
`;
const applicationId = 0x54414b54;

function accountName(name) {
  if (typeof name !== 'string' || !/^[a-zA-Z0-9_]{3,32}$/.test(name)) fail(400, 'invalid_username');
  return name.toLowerCase();
}
function validatePassword(value) {
  if (typeof value !== 'string' || !value.isWellFormed() || /[\x00-\x1f\x7f]/.test(value) ||
      [...value].length < 15 || [...value].length > 128) fail(400, 'invalid_password');
}

const asActor = row => ({ id: row.id, username: row.username, isOwner: Boolean(row.is_owner) });

// No public registration can initialize the owner. All instances, including CLI,
// serialize schema and role decisions with the database's own write lock.
export function openStore(path, communitySchema, messageSchema, now = () => Math.floor(Date.now() / 1000), migrateFeature = () => {}) {
  const db = new DatabaseSync(path, {
    enableForeignKeyConstraints: true, enableDoubleQuotedStringLiterals: false,
    allowExtension: false, defensive: true, timeout: 3000,
  });
  function transaction(work) {
    db.exec('BEGIN IMMEDIATE');
    try {
      const result = work();
      if (result?.then) throw new Error('Async work inside SQL transaction');
      db.exec('COMMIT');
      return result;
    } catch (err) {
      if (db.isTransaction) db.exec('ROLLBACK');
      throw err;
    }
  }
  try {
    db.exec('PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA synchronous=FULL;');
    transaction(() => {
      const version = db.prepare('PRAGMA user_version').get().user_version;
      const id = db.prepare('PRAGMA application_id').get().application_id;
      if (version === 0 && id === 0 && !db.prepare('SELECT 1 FROM sqlite_master LIMIT 1').get()) {
        db.exec(schema);
        db.exec(communitySchema);
        db.exec(messageSchema);
        db.exec(`PRAGMA application_id=${applicationId}; PRAGMA user_version=2;`);
      } else if (version === 1 && id === applicationId) {
        // Additive, transactional migration: do not rewrite users, sessions,
        // community metadata, invitations or existing audit history.
        db.exec(messageSchema);
        db.exec('PRAGMA user_version=2;');
      } else if (version !== 2 || id !== applicationId) {
        throw new Error('Unsupported account database');
      }
      // Feature extensions have independent schema markers; retain the core
      // v2 identity/community/message schema for a compatible old binary.
      migrateFeature(db);
    });
    if (db.prepare('PRAGMA foreign_keys').get().foreign_keys !== 1) throw new Error('Foreign keys off');
  } catch (error) {
    db.close();
    throw error;
  }
  function audit(actorId, action, target) {
    db.prepare('INSERT INTO audit(at,actor_id,action,target) VALUES (?,?,?,?)')
      .run(now(), actorId, action, String(target));
  }
  function ready() { return !!db.prepare('SELECT 1 FROM users WHERE is_owner=1').get(); }

  // Bound concurrent memory usage per process. The counters below also survive restarts.
  let busy = 0;
  async function derive(password, salt) {
    if (busy >= 2) fail(503, 'busy');
    busy++;
    const bytes = Buffer.from(password);
    try {
      return await hash('argon2id', {
        message: bytes, nonce: salt, memory: 32768, passes: 3, parallelism: 1, tagLength: 32,
      });
    } finally {
      bytes.fill(0);
      busy--;
    }
  }
  function consumeBuckets(buckets) {
    const at = now();
    db.prepare('DELETE FROM attempts WHERE expires<=?').run(at);
    for (const [key, max, seconds, error = 'limited'] of buckets) {
      const row = db.prepare(`INSERT INTO attempts(bucket,expires,hits) VALUES(?,?,1)
        ON CONFLICT(bucket) DO UPDATE SET hits=min(hits+1,?) RETURNING hits`)
        .get(digest(key), at + seconds, max + 1);
      if (row.hits > max) return error;
    }
    return null;
  }
  function limit(buckets) {
    // A capacity refusal is not a login attempt. No await occurs between this
    // check and reserving an Argon2 slot on this process's event loop.
    if (busy >= 2) fail(503, 'busy');
    const blocked = transaction(() => consumeBuckets(buckets));
    if (blocked) fail(429, blocked);
  }
  function issue(id, previous) {
    const at = now();
    const token = randomBytes(32).toString('base64url');
    db.prepare('DELETE FROM sessions WHERE expires<=? OR last_seen<=?').run(at, at-idleLifetime);
    if (previous) db.prepare('DELETE FROM sessions WHERE token_hash=?').run(digest(previous));
    db.prepare(`DELETE FROM sessions WHERE token_hash IN (
      SELECT token_hash FROM sessions WHERE user_id=? ORDER BY issued DESC, rowid DESC LIMIT -1 OFFSET 4
    )`).run(id);
    db.prepare('INSERT INTO sessions VALUES (?,?,?,?,?)')
      .run(digest(token), id, at, at + sessionLifetime, at);
    return { user: asActor(db.prepare('SELECT id,username,is_owner FROM users WHERE id=?').get(id)), token };
  }
  async function createAccount(credentials, owner, ip, previous) {
    fields(credentials, 'username', 'password');
    const name = accountName(credentials.username);
    validatePassword(credentials.password);
    if (owner ? ready() : !ready()) fail(409, 'owner_setup');
    if (!owner) limit([['register:'+ip, 6, 900]]);
    const salt = randomBytes(16);
    const verifier = await derive(credentials.password, salt);
    try {
      return transaction(() => {
        if (owner ? ready() : !ready()) fail(409, 'owner_setup');
        const result = db.prepare(`INSERT INTO users(username,profile,salt,verifier,is_owner,created_at)
          VALUES(?,?,?,?,?,?) ON CONFLICT(username) DO NOTHING`)
          .run(name, profile, salt, verifier, +owner, now());
        if (!result.changes) fail(409, 'name_taken');
        const id = result.lastInsertRowid;
        audit(id, owner ? 'owner.init' : 'user.register', id);
        // Owner initialization does not issue a web session.
        return owner ? undefined : issue(id, previous);
      });
    } finally { verifier.fill(0); }
  }
  async function login(credentials, ip, previous) {
    fields(credentials, 'username', 'password');
    const name = accountName(credentials.username);
    validatePassword(credentials.password);
    limit([['login-ip:'+ip, 30, 900], ['login-name:'+name, 8, 900]]);
    const row = db.prepare('SELECT id,generation,salt,verifier,profile FROM users WHERE username=?').get(name);
    const candidate = await derive(credentials.password, row?.salt ?? dummySalt);
    const match = timingSafeEqual(candidate, row?.verifier ?? dummyHash);
    candidate.fill(0);
    if (!row || !match || row.profile !== profile) fail(401, 'bad_login');
    return transaction(() => {
      // Check again after Argon2: the owner may have revoked access while we waited.
      if (!db.prepare('SELECT 1 FROM users WHERE id=? AND disabled=0 AND generation=?')
        .get(row.id, row.generation)) fail(401, 'bad_login');
      db.prepare('DELETE FROM attempts WHERE bucket=?').run(digest('login-name:'+name));
      return issue(row.id, previous);
    });
  }
  function authenticate(token, touch = true) {
    if (typeof token !== 'string' || !/^[a-zA-Z0-9_-]{43}$/.test(token)) fail(401, 'session');
    return authenticateHash(digest(token),touch);
  }
  // Internal only: the media server stores session hashes, not login cookies.
  function authenticateHash(key, touch = false) {
    if (typeof key !== 'string' || !/^[a-f0-9]{64}$/.test(key)) fail(401, 'session');
    const at = now();
    const row = db.prepare(`SELECT u.id,u.username,u.is_owner,s.last_seen FROM sessions s
      JOIN users u ON u.id=s.user_id WHERE s.token_hash=? AND s.expires>? AND s.last_seen>? AND u.disabled=0`)
      .get(key, at, at - idleLifetime);
    if (!row) fail(401, 'session');
    if (touch && row.last_seen < at) db.prepare('UPDATE sessions SET last_seen=? WHERE token_hash=?').run(at,key);
    return asActor(row);
  }
  function limitAuthenticated(token, buckets) {
    // Charge authenticated mutation attempts, including rejected actions, in
    // a separate commit so a failed operation cannot roll back its quota.
    // The operation then re-authenticates in its own transaction: revocation
    // between these transactions can never grant access.
    const blocked = transaction(() => {
      const actor = authenticate(token, false);
      return consumeBuckets(buckets.map(([prefix, ...limits]) => [prefix + actor.id, ...limits]));
    });
    if (blocked) fail(429, blocked);
  }
  function limitAction(token, message = false) {
    // Message sends use both the general mutation quota and a lower send
    // quota. Other reads and logout do not consume either budget.
    const buckets = [['action-user:', actionsPerWindow, actionWindow, 'action_limited']];
    if (message) buckets.push(['message-send-user:', messageSendsPerWindow, actionWindow, 'message_limited']);
    limitAuthenticated(token, buckets);
  }
  function limitHistory(token) {
    limitAuthenticated(token, [['message-read-user:', messageReadsPerWindow, actionWindow, 'history_limited']]);
  }
  function limitSocial(token,kind) {
    const exactName=[['social-name-minute:',10,60,'lookup_limited'],['social-name-hour:',60,3600,'lookup_limited']];
    const contacts=[['social-contact:',20,60,'contact_limited']];
    const buckets=kind==='lookup'?exactName:kind==='name-action'?[...exactName,...contacts]:
      kind==='contact'?contacts:kind==='profile'?[['social-profile:',10,60,'profile_limited']]:
      kind==='avatar'?[['social-avatar:',5,60,'profile_limited']]:
      kind==='read'?[['social-read:',180,60,'social_read_limited']]:null;
    if(!buckets)throw new Error('Unknown social quota');
    limitAuthenticated(token,buckets);
  }
  function revoke(id) {
    db.prepare('UPDATE users SET generation=generation+1 WHERE id=?').run(id);
    db.prepare('DELETE FROM sessions WHERE user_id=?').run(id);
  }
  function logout(actor, token, all) {
    if (all) {
      revoke(actor.id);
      audit(actor.id,'user.logout_all',actor.id);
    } else {
      db.prepare('DELETE FROM sessions WHERE token_hash=? AND user_id=?').run(digest(token),actor.id);
    }
  }
  function admin(actor) {
    if (!actor.isOwner) fail(403,'forbidden');
    return {
      users: db.prepare('SELECT id,username,is_owner,disabled FROM users ORDER BY id').all()
        .map(u => ({...asActor(u), disabled: Boolean(u.disabled)})),
      audit: db.prepare(`SELECT a.at,u.username AS actor,a.action,a.target FROM audit a
        JOIN users u ON u.id=a.actor_id ORDER BY a.id DESC LIMIT 100`).all(),
    };
  }
  function manage(actor, action, data, groups) {
    if (!actor.isOwner) fail(403, 'forbidden');
    const disable = action === 'user.disable';
    if (!disable && action !== 'user.revoke') fail(400, 'invalid_request');
    if (disable) fields(data, 'userId', 'disabled');
    else fields(data, 'userId');
    const {userId, disabled} = data;
    if (!Number.isSafeInteger(userId) || userId < 1 ||
        (disable && typeof disabled !== 'boolean')) fail(400, 'invalid_request');
    const user = db.prepare('SELECT is_owner,disabled FROM users WHERE id=?').get(userId);
    if (!user) fail(404, 'not_found');
    if (user.is_owner) fail(403, 'forbidden');
    if (disable) {
      db.prepare('UPDATE users SET disabled=? WHERE id=?').run(+disabled,userId);
      // Also clear stale codes on reactivation, so a prior disabled account
      // cannot regain an invitation that should have been invalidated.
      if (disabled || user.disabled) groups.revokeIssued(userId);
    }
    revoke(userId);
    audit(actor.id, disable && !disabled ? 'user.enable' : action, userId);
    return {ok:true};
  }
  return {
    db, now, audit, ready, transaction, login, authenticate, authenticateHash, limitAction, limitHistory, limitSocial, logout, admin, manage,
    initialize: credentials => createAccount(credentials, true),
    register: (credentials, ip, previous) => createAccount(credentials, false, ip, previous),
    close: () => db.close(),
  };
}

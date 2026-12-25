import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempDisposableSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import test from 'node:test';
import { communities, communitySchema } from './communities.mjs';

const [owner, mod, member, guest, admin] = ['anna', 'boris', 'carol', 'dan', 'emil']
  .map((username, index) => ({ id: index + 1, username, isOwner: index === 4 }));

function fixture(t, filename = ':memory:') {
  const db = new DatabaseSync(filename);
  t.after(() => { if (db.isOpen) db.close(); });
  db.exec(`PRAGMA foreign_keys = ON;
    BEGIN IMMEDIATE;
    CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, username TEXT, disabled INTEGER, is_owner INTEGER);
    CREATE TABLE IF NOT EXISTS audit (actor INTEGER, action TEXT, target TEXT);
    ${communitySchema}
    COMMIT;`);
  for (const actor of [owner, mod, member, guest, admin]) {
    db.prepare('INSERT OR IGNORE INTO users VALUES (?, ?, 0, ?)').run(actor.id, actor.username, Number(actor.isOwner));
  }
  let time = 1700000000;
  const service = communities(db, {
    now: () => time,
    fail(status, code) { throw Object.assign(new Error(code), { status, code }); },
    audit(actorId, action, target) {
      assert.match(target, /^\d+(:\d+)?$/);
      db.prepare('INSERT INTO audit VALUES (?, ?, ?)').run(actorId, action, target);
    },
  });
  function transaction(fn) {
    db.exec('BEGIN IMMEDIATE');
    try {
      const result = fn();
      db.exec('COMMIT');
      return result;
    } catch (error) {
      db.exec('ROLLBACK');
      throw error;
    }
  }
  const perform = (...args) => transaction(() => service.perform(...args));
  const create = (actor = owner) => perform(actor, 'community.create', { name: ' Клуб ' }).communityId;
  const invite = (communityId, actor = owner) => perform(actor, 'invite.create', { communityId });
  const accept = (actor, code) => perform(actor, 'invite.accept', { code });
  return {
    ...service, db, transaction, perform, create, invite, accept,
    setTime: value => { time = value; },
  };
}

const denied = { status: 403, code: 'forbidden' };
const missing = { status: 404, code: 'not_found' };
const invalid = { status: 400, code: 'invalid_request' };
const expired = { status: 400, code: 'invalid_invite' };
const full = { status: 409, code: 'limit_reached' };

test('communities, channels, members and active invitations survive reopening SQLite', t => {
  const dir = mkdtempDisposableSync(join(tmpdir(), 'takt-community-'));
  const filename = join(dir.path, 'db.sqlite');
  let service;
  try {
    service = fixture(t, filename);
    const id = service.create();
    service.accept(member, service.invite(id).code);
    const { code } = service.invite(id);
    service.db.close();
    service = fixture(t, filename);
    assert.deepEqual(service.list(member), [{ id, name: 'Клуб', role: 'member' }]);
    const data = service.detail(owner, id);
    assert.equal(data.role, 'owner');
    assert.deepEqual(data.channels.map(c => [c.name, c.kind]), [['общий', 'text'], ['Гостиная', 'voice']]);
    assert.deepEqual(data.members.map(m => [m.username, m.role]), [['anna', 'owner'], ['carol', 'member']]);
    assert.deepEqual(service.accept(guest, code), { communityId: id });
  } finally {
    if (service?.db.isOpen) service.db.close();
    dir.remove();
  }
});

test('member access, moderator delegation and immediate withdrawal of privileges', t => {
  const { create, list, detail, perform, invite, accept } = fixture(t);
  const communityId = create();
  const scope = { communityId };
  assert.deepEqual(list(guest), []);
  assert.throws(() => detail(guest, communityId), missing);
  assert.throws(() => invite(communityId, guest), missing);
  accept(mod, invite(communityId).code);
  accept(member, invite(communityId).code);
  const promote = { ...scope, userId: mod.id, role: 'moderator' };
  const channel = { ...scope, name: 'Тема', kind: 'text' };
  assert.throws(() => perform(mod, 'member.role', promote), denied);
  assert.throws(() => perform(mod, 'channel.create', channel), denied);
  assert.throws(() => invite(communityId, mod), denied);
  perform(owner, 'member.role', promote);
  assert.equal(detail(mod, communityId).role, 'moderator');
  assert.throws(() => perform(mod, 'member.remove', { ...scope, userId: member.id }), denied);
  assert.throws(() => perform(mod, 'member.role', { ...promote, userId: member.id }), denied);
  assert.throws(() => perform(mod, 'community.delete', scope), denied);
  assert.throws(() => perform(mod, 'community.rename', { ...scope, name: 'X' }), denied);
  perform(mod, 'channel.create', channel);
  const channelId = detail(member, communityId).channels.at(-1).id;
  perform(mod, 'channel.rename', { ...scope, channelId, name: 'Новая тема' });
  assert.equal(detail(member, communityId).channels.at(-1).name, 'Новая тема');
  perform(mod, 'channel.delete', { ...scope, channelId });
  const inviteByMod = invite(communityId, mod);
  assert.deepEqual(detail(member, communityId).invites, []);
  assert.equal(detail(mod, communityId).invites.length, 1);
  perform(owner, 'member.role', { ...promote, role: 'member' });
  assert.throws(() => accept(guest, inviteByMod.code), expired);
  assert.throws(() => invite(communityId, mod), denied);
  perform(owner, 'member.remove', { ...scope, userId: mod.id });
  assert.throws(() => detail(mod, communityId), missing);
  assert.throws(() => perform(owner, 'member.remove', { ...scope, userId: owner.id }), denied);
  assert.throws(() => perform(owner, 'member.role', { ...promote, userId: owner.id }), denied);
});

test('global owner can administer every community without membership, deletion cascades', t => {
  const { create, list, detail, perform, invite, accept, db } = fixture(t);
  const communityId = create();
  const other = create(member);
  assert.deepEqual(list(admin).map(c => c.role), ['admin', 'admin']);
  assert.equal(detail(admin, communityId).role, 'admin');
  perform(admin, 'community.rename', { communityId, name: 'Круг' });
  assert.equal(detail(owner, communityId).name, 'Круг');
  accept(member, invite(communityId, admin).code);
  perform(admin, 'member.role', { communityId, userId: member.id, role: 'moderator' });
  assert.equal(detail(member, communityId).role, 'moderator');
  const pending = invite(communityId);
  perform(admin, 'community.delete', { communityId });
  assert.throws(() => accept(guest, pending.code), expired);
  assert.deepEqual(list(admin).map(c => c.id), [other]);
  assert.equal(detail(member, other).channels.length, 2);
  assert.deepEqual(db.prepare('PRAGMA foreign_key_check').all(), []);
  assert.notEqual(create(), communityId);
});

test('channel, invite and user identifiers are scoped to the selected community', t => {
  const { create, invite, accept, perform, detail } = fixture(t);
  const communityId = create();
  const other = create();
  accept(member, invite(other).code);
  const pending = invite(other);
  const before = detail(owner, other);
  const channelId = before.channels[0].id;
  const inviteId = before.invites[0].id;
  for (const [action, data] of [
    ['channel.delete', { channelId }], ['channel.rename', { channelId, name: 'A' }],
    ['invite.revoke', { inviteId }], ['member.remove', { userId: member.id }],
    ['member.role', { userId: member.id, role: 'moderator' }],
  ]) {
    assert.throws(() => perform(owner, action, { communityId, ...data }), missing);
  }
  assert.deepEqual(detail(owner, other), before);
  perform(owner, 'invite.revoke', { communityId: other, inviteId });
  assert.throws(() => accept(guest, pending.code), expired);
});

test('invites persist as digests, are single-use and expire exactly at the deadline', t => {
  const { create, invite, accept, detail, setTime, db } = fixture(t);
  const id = create();
  const { code, expiresAt } = invite(id);
  assert.ok(/^[A-Za-z0-9_-]{43}$/.test(code));
  assert.equal(expiresAt, 1700000000 + 86400);
  const row = db.prepare('SELECT * FROM community_invites').get();
  assert.ok(createHash('sha256').update(code).digest().equals(row.code_hash));
  assert.deepEqual(detail(owner, id).invites, [{ id: row.id, expiresAt }]);
  assert.throws(() => accept(owner, code), { status: 409, code: 'already_member' });
  assert.throws(() => accept(guest, 'bad'), expired);
  accept(member, code);
  assert.throws(() => accept(guest, code), expired);
  const another = invite(id);
  setTime(expiresAt);
  assert.throws(() => accept(guest, another.code), expired);
  assert.deepEqual(detail(owner, id).invites, []);
  const actions = db.prepare('SELECT action FROM audit ORDER BY rowid').all().map(r => r.action);
  assert.deepEqual(actions, ['community.create', 'invite.create', 'invite.accept', 'invite.create']);
});

test('suspension invalidates outstanding invitations even after account reactivation', t => {
  const { db, transaction, create, invite, accept, revokeIssued } = fixture(t);
  const pending = invite(create());
  transaction(() => {
    db.prepare('UPDATE users SET disabled = 1 WHERE id = ?').run(owner.id);
    revokeIssued(owner.id);
  });
  db.prepare('UPDATE users SET disabled = 0 WHERE id = ?').run(owner.id);
  assert.throws(() => accept(guest, pending.code), expired);
});

test('stale invitations cannot outlive the issuer privilege or revive after promotion', t => {
  const { db, create, invite, accept, detail, perform } = fixture(t);
  const communityId = create();
  accept(mod, invite(communityId).code);
  const scope = { communityId, userId: mod.id };
  perform(owner, 'member.role', { ...scope, role: 'moderator' });
  const pending = Array.from({ length: 50 }, () => invite(communityId, mod));
  // Simulate legacy or repaired membership records with stale invitation rows.
  db.prepare("UPDATE community_members SET role='member' WHERE community_id=? AND user_id=?")
    .run(communityId, mod.id);
  assert.deepEqual(detail(owner, communityId).invites, []);
  assert.throws(() => accept(guest, pending[0].code), expired);
  // Even a full quota of stale invitations cannot block new valid ones.
  const fresh = invite(communityId);
  assert.equal(detail(owner, communityId).invites.length, 1);
  assert.throws(() => accept(guest, pending[0].code), expired);

  perform(owner, 'member.role', { ...scope, role: 'moderator' });
  const old = invite(communityId, mod);
  db.prepare("UPDATE community_members SET role='member' WHERE community_id=? AND user_id=?")
    .run(communityId, mod.id);
  perform(owner, 'member.role', { ...scope, role: 'moderator' });
  assert.throws(() => accept(guest, old.code), expired);
  accept(guest, fresh.code);
});

test('failed audit rolls back both membership and invitation consumption', t => {
  const { db, create, invite, accept, list } = fixture(t);
  const pending = invite(create());
  db.exec("CREATE TRIGGER stop_audit BEFORE INSERT ON audit BEGIN SELECT RAISE(ABORT, 'audit failed'); END");
  assert.throws(() => accept(member, pending.code), /audit failed/);
  assert.deepEqual(list(member), []);
  db.exec('DROP TRIGGER stop_audit');
  accept(member, pending.code);
});

test('strict action payloads, Unicode name validation, bounded channel and invite lists', t => {
  const { create, perform, invite, setTime, detail } = fixture(t);
  const communityId = create();
  for (const name of ['', '  ', '\u200b', '\u202eabc', 'a\nb', '\ud800', 'a'.repeat(65), 1, null]) {
    assert.throws(() => perform(owner, 'community.create', { name }), invalid);
  }
  for (const id of [0, -1, '1', 1.5, Number.MAX_SAFE_INTEGER + 1]) {
    assert.throws(() => detail(owner, id), invalid);
  }
  assert.throws(() => perform(owner, 'toString', {}), invalid);
  assert.throws(() => perform(owner, 'community.delete', { communityId, isOwner: true }), invalid);
  assert.throws(() => perform(owner, 'member.role', { communityId, userId: mod.id, role: 'owner' }), invalid);
  const channel = { communityId, name: '🔊', kind: 'voice' };
  assert.throws(() => perform(owner, 'channel.create', { ...channel, kind: 'other' }), invalid);
  for (let i = 2; i < 100; i++) perform(owner, 'channel.create', channel);
  assert.throws(() => perform(owner, 'channel.create', channel), full);
  for (let i = 0; i < 50; i++) invite(communityId);
  assert.throws(() => invite(communityId), full);
  setTime(1700000000 + 86400);
  invite(communityId);
  assert.equal(detail(owner, communityId).invites.length, 1);
});

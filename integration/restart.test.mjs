// End-to-end persistence test. Uses only an isolated temporary database and
// a short-lived loopback certificate; never contacts the deployed relay.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, rmdirSync } from 'node:fs';
import { once } from 'node:events';
import { request } from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

test('accounts, roles, channels and session revocation survive HTTPS service restarts', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'takt-restart-'));
  const dbPath = join(directory, 'accounts.sqlite');
  const tls = testCertificate();
  const credentials = username => ({username, password: randomBytes(24).toString('base64url')});
  const owner = credentials('test_owner');
  const creator = credentials('test_creator');
  const guest = credentials('test_guest');
  let time = 1_800_000_000;
  let store, server, origin;
  async function stop() {
    if (server) {
      const closing = new Promise((resolve, reject) => server.close(err => err ? reject(err) : resolve()));
      server.closeAllConnections();
      await closing;
      server = undefined;
    }
    if (store) { store.close(); store = undefined; }
  }
  async function boot(initialize = false) {
    store = openAccounts(dbPath, () => time);
    if (initialize) await store.initialize(owner);
    assert.ok(store.ready());
    server = accountServer(store, {...tls, origin: 'https://127.0.0.1:0'});
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    origin = `https://127.0.0.1:${server.address().port}`;
  }
  async function call(path, {cookie, body, status = 200} = {}) {
    const post = body !== undefined;
    const req = request(origin + path, {
      ca: tls.cert, agent: false, method: post ? 'POST' : 'GET', timeout: 5000,
      headers: {
        ...(cookie ? {Cookie: cookie} : {}),
        ...(post ? {'Content-Type': 'application/json', 'X-Takt': '1', Origin: origin} : {}),
      },
    });
    req.on('timeout', () => req.destroy(new Error('Request timeout')));
    const response = once(req, 'response');
    req.end(post ? JSON.stringify(body) : undefined);
    const [res] = await response;
    const chunks = [];
    for await (const part of res) chunks.push(part);
    assert.equal(res.statusCode, status, path);
    assert.equal(res.headers['cache-control'], 'no-store');
    return {value: JSON.parse(Buffer.concat(chunks)), cookie: res.headers['set-cookie']?.[0].split(';')[0]};
  }
  const act = async (cookie, action, params, status) =>
    (await call('/api/action', {cookie, body: {action, ...params}, status})).value;
  const login = async (body, path = 'login') => call('/api/' + path, {body});
  try {
    await boot(true);
    const admin = await login(owner);
    const a = await login(creator, 'register');
    const b = await login(guest, 'register');
    const {communityId} = await act(a.cookie, 'community.create', {name: 'Takt restart test'});
    const {code} = await act(a.cookie, 'invite.create', {communityId});
    const detailPath = `/api/communities/${communityId}`;
    await act(a.cookie, 'channel.create', {communityId, name: 'After restart', kind: 'voice'});
    await call(detailPath, {cookie: b.cookie, status: 404});

    await stop();
    time += 60;
    await boot();
    assert.equal((await call('/api/me', {cookie: a.cookie})).value.user.username, creator.username);
    await act(b.cookie, 'invite.accept', {code});
    await act(a.cookie, 'member.role', {communityId, userId: b.value.user.id, role: 'moderator'});
    let detail = (await call(detailPath, {cookie: b.cookie})).value;
    assert.equal(detail.role, 'moderator');
    assert.ok(detail.channels.some(channel => channel.name === 'After restart' && channel.kind === 'voice'));
    assert.equal(detail.members.length, 2);
    await act(b.cookie, 'community.delete', {communityId}, 403);
    await act(admin.cookie, 'user.revoke', {userId: b.value.user.id});
    await call('/api/me', {cookie: b.cookie, status: 401});
    await call('/api/logout', {cookie: a.cookie, body: {}});

    await stop();
    time += 60;
    await boot();
    await call('/api/me', {cookie: b.cookie, status: 401});
    await call('/api/me', {cookie: a.cookie, status: 401});
    const again = await login(guest);
    detail = (await call(detailPath, {cookie: again.cookie})).value;
    assert.equal(detail.role, 'moderator');
    await act(again.cookie, 'invite.accept', {code}, 400);
    const adminInfo = (await call('/api/admin', {cookie: admin.cookie})).value;
    assert.equal(adminInfo.users.filter(user => user.isOwner).length, 1);
    assert.ok(adminInfo.audit.some(entry => entry.action === 'user.revoke'));
    assert.equal(store.db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    assert.equal(store.db.prepare('PRAGMA foreign_key_check').all().length, 0);

    // Use a deterministic time jump to exercise the server's idle timeout.
    time += 31 * 60;
    await call('/api/me', {cookie: again.cookie, status: 401});
    await stop();

    // This is not proof against memory disclosure, but the persistent SQLite
    // file must not contain these randomly generated passwords and tokens.
    const dbFile = readFileSync(dbPath);
    for (const secret of [owner.password, creator.password, guest.password, code,
      ...[admin.cookie, a.cookie, b.cookie, again.cookie].map(cookie => cookie.split('=')[1])]) {
      assert.ok(!dbFile.includes(Buffer.from(secret)), 'plaintext secret in SQLite');
    }
  } finally {
    await stop();
    for (const suffix of ['', '-journal', '-wal', '-shm']) rmSync(dbPath + suffix, {force: true});
    rmdirSync(directory);
  }
});

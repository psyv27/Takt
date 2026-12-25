// HTTPS acceptance test: existing account, community and new text-channel APIs
// against a disposable on-disk SQLite database, including a clean restart.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync, rmdirSync } from 'node:fs';
import { once } from 'node:events';
import { request } from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

test('community text chat: restart, membership boundaries, idempotency and concurrent sends', {timeout: 30_000}, async () => {
  const tls = testCertificate();
  const dir = mkdtempSync(join(tmpdir(), 'takt-community-chat-'));
  const db = join(dir, 'accounts.sqlite');
  const credentials = username => ({username, password: randomBytes(24).toString('base64url')});
  const owner = credentials('chat_admin');
  const author = credentials('chat_creator');
  const member = credentials('chat_member');
  const outsider = credentials('chat_outsider');
  const nonce = () => randomBytes(16).toString('hex');
  const text = 'Привет 🌐\n<example> & literal text';
  let time = 1_800_100_000;
  let store, server, base;

  async function stop() {
    if (server) {
      const closing = new Promise((resolve,reject) => server.close(err => err ? reject(err) : resolve()));
      server.closeAllConnections();
      await closing;
      server = undefined;
    }
    if (store) { store.close(); store = undefined; }
  }
  async function start(first = false) {
    store = openAccounts(db, () => time);
    if (first) await store.initialize(owner);
    assert.ok(store.ready());
    server = accountServer(store, {...tls, origin:'https://127.0.0.1:0'});
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    base = `https://127.0.0.1:${server.address().port}`;
  }
  async function http(path, {cookie, body, status = 200} = {}) {
    const post = body !== undefined;
    const req = request(base + path, {
      ca: tls.cert, agent: false, method: post ? 'POST' : 'GET', timeout: 5000,
      headers: {
        ...(cookie ? {Cookie: cookie} : {}),
        ...(post ? {'Content-Type': 'application/json', 'X-Takt': '1', Origin: base} : {}),
      },
    });
    req.on('timeout', () => req.destroy(new Error('Request timeout')));
    const received = once(req, 'response');
    req.end(post ? JSON.stringify(body) : undefined);
    const [res] = await received;
    const chunks = [];
    for await (const chunk of res) chunks.push(chunk);
    const value = JSON.parse(Buffer.concat(chunks));
    assert.equal(res.statusCode, status, `${path} (${value.error ?? 'ok'})`);
    assert.equal(res.headers['cache-control'], 'no-store');
    return {value, cookie: res.headers['set-cookie']?.[0].split(';')[0]};
  }
  const signIn = (body, register = false) => http(register ? '/api/register' : '/api/login', {body});
  const act = async (cookie, action, params, status) => (await http('/api/action', {
    cookie, status, body: {action, ...params},
  })).value;
  const details = async (cookie, communityId) => (await http(`/api/communities/${communityId}`, {cookie})).value;
  const read = async (cookie, communityId, channelId, status) => (await http(
    `/api/communities/${communityId}/channels/${channelId}/messages`, {cookie,status},
  )).value;
  const send = (cookie, communityId, channelId, text, clientNonce, status) =>
    act(cookie, 'message.send', {communityId, channelId, text, clientNonce}, status);

  try {
    await start(true);
    const admin = await signIn(owner);
    const a = await signIn(author,true);
    const b = await signIn(member,true);
    const c = await signIn(outsider,true);
    const {communityId: group} = await act(a.cookie,'community.create',{name:'Chat integration test'});
    const {communityId: otherGroup} = await act(c.cookie,'community.create',{name:'Other chat'});
    const channels = (await details(a.cookie,group)).channels;
    const channel = channels.find(x=>x.kind==='text').id;
    const voice = channels.find(x=>x.kind==='voice').id;
    const otherChannel = (await details(c.cookie,otherGroup)).channels.find(x=>x.kind==='text').id;
    const {code} = await act(a.cookie,'invite.create',{communityId:group});
    await act(b.cookie,'invite.accept',{code});

    // A global administrator can see community metadata, but must not be
    // silently granted read/write access to another community's actual text.
    assert.equal((await details(admin.cookie,group)).id,group);
    await read(admin.cookie,group,channel,404);
    await send(admin.cookie,group,channel,'No implicit global-owner access',nonce(),404);
    await read(c.cookie,group,channel,404);
    await read(a.cookie,group,otherChannel,404);
    await read(a.cookie,group,voice,404);
    await send(a.cookie,group,voice,'Voice is not text',nonce(),404);
    await read(undefined,group,channel,401);
    assert.deepEqual((await read(a.cookie,group,channel)).messages,[]);

    const stableNonce = nonce();
    const first = await send(a.cookie,group,channel,text,stableNonce);
    assert.equal(first.communityId,group);
    assert.equal(first.channelId,channel);
    assert.equal(first.message.text,text);
    assert.equal(first.message.username,author.username);
    assert.equal(first.message.senderId,a.value.user.id);
    assert.equal(first.message.createdAt,time);
    assert.ok(Number.isSafeInteger(first.message.id));
    assert.deepEqual(Object.keys(first.message).sort(),['createdAt','id','senderId','text','username']);
    assert.deepEqual((await send(a.cookie,group,channel,text,stableNonce)).message,first.message);
    await send(a.cookie,group,channel,'Different text under same nonce',stableNonce,409);
    time += 1;
    const reply = await send(b.cookie,group,channel,'Ответ участника ✅',nonce());
    assert.deepEqual((await read(a.cookie,group,channel)).messages,[first.message,reply.message]);
    assert.deepEqual((await read(c.cookie,otherGroup,otherChannel)).messages,[]);

    await stop();
    time += 15;
    await start();
    assert.deepEqual((await read(b.cookie,group,channel)).messages,[first.message,reply.message]);
    assert.deepEqual((await send(a.cookie,group,channel,text,stableNonce)).message,first.message);
    assert.equal((await read(b.cookie,group,channel)).messages.length,2);
    const adminInfo = (await http('/api/admin',{cookie:admin.cookie})).value;
    const serialized = JSON.stringify(adminInfo);
    assert.ok(!serialized.includes('literal text') && !serialized.includes(stableNonce));

    // Removal ends chat access immediately, even though the account session
    // itself remains valid. Old messages must not become public or invisible
    // to remaining members merely because their sender left the group.
    await act(a.cookie,'member.remove',{communityId:group,userId:b.value.user.id});
    assert.equal((await http('/api/me',{cookie:b.cookie})).value.user.username,member.username);
    await read(b.cookie,group,channel,404);
    await send(b.cookie,group,channel,'No longer a member',nonce(),404);
    assert.deepEqual((await read(a.cookie,group,channel)).messages,[first.message,reply.message]);

    await act(a.cookie,'channel.delete',{communityId:group,channelId:channel});
    await read(a.cookie,group,channel,404);
    await act(a.cookie,'channel.create',{communityId:group,name:'Replacement text',kind:'text'});
    const replacement = (await details(a.cookie,group)).channels.find(x=>x.name==='Replacement text').id;
    assert.notEqual(channel,replacement);
    assert.deepEqual((await read(a.cookie,group,replacement)).messages,[]);

    // Simulate three real clients writing concurrently through the same HTTPS
    // service. Each stays within the send budget; advancing the test clock
    // starts a new quota window. Verify an ordered, bounded 50-record view.
    time += 60;
    for (const client of [b,c]) {
      const invite = await act(a.cookie,'invite.create',{communityId:group});
      await act(client.cookie,'invite.accept',{code:invite.code});
    }
    const concurrent = await Promise.all([a,b,c].map(async client => {
      const sent = [];
      for (let i=0; i<20; i++) {
        sent.push((await send(client.cookie,group,replacement,`Message ${client.value.user.username} #${i}`,nonce())).message);
      }
      return sent;
    }));
    const all = concurrent.flat().sort((x,y)=>x.id-y.id);
    assert.equal(all.length,60);
    assert.equal(new Set(all.map(m=>m.id)).size,60);
    const expected = all.slice(-50);
    for (const client of [a,b,c]) {
      assert.deepEqual((await read(client.cookie,group,replacement)).messages,expected);
    }
    time += 29 * 60;
    await read(a.cookie,group,replacement);
    time += 60;
    await read(a.cookie,group,replacement,401);
    assert.equal(store.db.prepare('PRAGMA integrity_check').get().integrity_check,'ok');
    assert.equal(store.db.prepare('PRAGMA foreign_key_check').all().length,0);
  } finally {
    await stop();
    for (const suffix of ['', '-journal', '-wal', '-shm']) rmSync(db+suffix,{force:true});
    rmdirSync(dir);
  }
});

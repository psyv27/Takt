import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { mkdtempDisposableSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { openAccounts } from './service.mjs';
import { fail } from './identity.mjs';
import { communities } from './communities.mjs';
import { textMessages } from './messages.mjs';

const creds = username => ({ username, password:randomBytes(24).toString('base64url') });
const nonce = n => n.toString(16).padStart(32,'0');
const digest = n => createHash('sha256').update(n,'ascii').digest();
const error = (status,code) => err => err.status===status && err.message===code;
const peer = '127.0.0.1';

function api(store) {
  const options={fail,now:store.now,audit:store.audit};
  const groups=communities(store.db,options), chat=textMessages(store.db,options);
  const tx=store.transaction;
  return {
    groups, chat,
    act:(actor,action,data)=>tx(()=>groups.perform(actor,action,data)),
    detail:(actor,id)=>tx(()=>groups.detail(actor,id)),
    send:(actor,body)=>tx(()=>chat.send(actor,body)),
    history:(actor,communityId,channelId)=>tx(()=>chat.history(actor,communityId,channelId)),
  };
}

async function fixture(t) {
  const store=openAccounts(':memory:',()=>1700000000);
  t.after(()=>store.close());
  const owner=creds('owner');
  await store.initialize(owner);
  const session=await store.login(owner,peer);
  const service=api(store), actor=session.user;
  const {communityId}=service.act(actor,'community.create',{name:'chat'});
  const channelId=service.detail(actor,communityId).channels.find(c=>c.kind==='text').id;
  return {...service,store,actor,communityId,channelId};
}

test('version 1 migrates additively, retains accounts/sessions/metadata and supports persistent messages',async t=>{
  const dir=mkdtempDisposableSync(join(tmpdir(),'takt-message-migration-'));
  const filename=join(dir.path,'accounts.sqlite');
  let store=openAccounts(filename,()=>1700000000);
  t.after(()=>{if(store.db.isOpen) store.close();dir.remove();});
  const owner=creds('owner'), guest=creds('guest');
  await store.initialize(owner);
  const root=await store.login(owner,peer), member=await store.register(guest,peer);
  const before=api(store);
  const {communityId}=before.act(root.user,'community.create',{name:'old community'});
  const channelId=before.detail(root.user,communityId).channels[0].id;
  const {code}=before.act(root.user,'invite.create',{communityId});
  const original={users:store.db.prepare('SELECT * FROM users ORDER BY id').all(),
    sessions:store.db.prepare('SELECT * FROM sessions ORDER BY user_id').all(),
    audit:store.db.prepare('SELECT * FROM audit ORDER BY id').all(),
    detail:before.detail(root.user,communityId)};
  // Recreate the exact previous additive schema (v1 predated both of these
  // new tables). Keep its real credentials, tokens, metadata and invitation.
  store.transaction(()=>store.db.exec('DROP TABLE channel_messages; DROP TABLE message_receipts; PRAGMA user_version=1;'));
  store.close();
  store=openAccounts(filename,()=>1700000000);
  assert.equal(store.db.prepare('PRAGMA user_version').get().user_version,2);
  const migrated=api(store);
  assert.deepEqual(store.db.prepare('SELECT * FROM users ORDER BY id').all(),original.users);
  assert.deepEqual(store.db.prepare('SELECT * FROM sessions ORDER BY user_id').all(),original.sessions);
  assert.deepEqual(store.db.prepare('SELECT * FROM audit ORDER BY id').all(),original.audit);
  assert.deepEqual(migrated.detail(store.authenticate(root.token),communityId),original.detail);
  migrated.act(store.authenticate(member.token),'invite.accept',{code});
  const rawNonce='ab'.repeat(16), payload={communityId,channelId,text:'server-readable text 🌍',clientNonce:rawNonce};
  const result=migrated.send(member.user,payload);
  store.close();
  store=openAccounts(filename,()=>1700000000);
  const reopened=api(store);
  assert.deepEqual(reopened.send(store.authenticate(member.token),payload),result);
  assert.deepEqual(reopened.history(root.user,communityId,channelId),{messages:[result.message]});
  assert.ok(readFileSync(filename).includes('server-readable text')); // deliberately not E2EE
  assert.ok(!readFileSync(filename).includes(rawNonce)); // store only nonce digest
  assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
});

test('latest 50 ascend by id; per-channel history cap and tombstone prevent duplicate replay', async t=>{
  const {store,actor,communityId,channelId,send,history,act}=await fixture(t);
  let first;
  for(let i=1;i<=501;i++) {
    const result=send(actor,{communityId,channelId,text:`message ${i}`,clientNonce:nonce(i)});
    if(i===1) first=result;
  }
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,500);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts').get().n,501);
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages WHERE id=?').get(first.message.id).n,0);
  assert.throws(()=>send(actor,{communityId,channelId,text:'message 1',clientNonce:nonce(1)}),error(409,'message_expired'));
  const page=history(actor,communityId,channelId).messages;
  assert.equal(page.length,50);
  assert.deepEqual(page.map(m=>m.text),Array.from({length:50},(_,i)=>`message ${i+452}`));
  assert.ok(page[0].id<page.at(-1).id);
  assert.ok(page.every(m=>m.createdAt===1700000000));
  assert.equal(store.db.prepare("SELECT count(*) n FROM audit WHERE action='message.send'").get().n,0);
  act(actor,'channel.delete',{communityId,channelId});
  assert.throws(()=>history(actor,communityId,channelId),error(404,'not_found'));
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,0);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts').get().n,0);
});

test('global retention bounds messages and pruned nonce receipts without dropping retained receipts',async t=>{
  const {store,actor,communityId,channelId,send,detail,act}=await fixture(t);
  for(let i=0;i<20;i++) act(actor,'channel.create',{communityId,name:`channel ${i}`,kind:'text'});
  const channelIds=detail(actor,communityId).channels.filter(c=>c.kind==='text').map(c=>c.id);
  assert.equal(channelIds.length,21);
  let seq=1;
  let oldestId;
  // Seed a populated, near-limit database directly. Calling send once below
  // must enforce both global caps via its normal transaction/pruning code.
  const insertReceipt=store.db.prepare('INSERT INTO message_receipts(channel_id,sender_id,nonce_hash) VALUES(?,?,?)');
  const insertMessage=store.db.prepare('INSERT INTO channel_messages(id,text,created_at) VALUES(?,?,?)');
  store.transaction(()=>{
    for(const ch of channelIds.slice(0,20)) for(let i=0;i<500;i++) {
      const id=insertReceipt.run(ch,actor.id,digest(nonce(seq++))).lastInsertRowid;
      oldestId??=id;
      insertMessage.run(id,'seed text',store.now());
    }
    for(let i=0;i<10000;i++) insertReceipt.run(channelIds.at(-1),actor.id,digest(nonce(seq++)));
  });
  const newMessage=send(actor,{communityId,channelId:channelIds.at(-1),text:'new message',clientNonce:nonce(seq++)});
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,10000);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts').get().n,20000);
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages WHERE id=?').get(oldestId).n,0);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts WHERE id=?').get(oldestId).n,0); // oldest tombstone evicted
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages WHERE id=?').get(newMessage.message.id).n,1);
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages WHERE id=?').get(oldestId+1).n,1);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts WHERE id=?').get(oldestId+1).n,1);
  // Newest pruned nonce remains reserved even without its text.
  assert.throws(()=>send(actor,{communityId,channelId:channelIds.at(-1),text:'x',clientNonce:nonce(seq-2)}),error(409,'message_expired'));
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages m LEFT JOIN message_receipts r ON r.id=m.id WHERE r.id IS NULL').get().n,0);
  act(actor,'community.delete',{communityId});
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,0);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts').get().n,0);
  assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
});

test('dedicated message send and history limits persist across sessions and restart',async t=>{
  const dir=mkdtempDisposableSync(join(tmpdir(),'takt-message-limit-'));
  const filename=join(dir.path,'limits.sqlite');
  let clock=1700000000;
  let store=openAccounts(filename,()=>clock);
  t.after(()=>{if(store.db.isOpen) store.close();dir.remove();});
  const owner=creds('owner'), guest=creds('guest');
  await store.initialize(owner);
  const member=await store.register(guest,peer);
  const second=await store.login(guest,peer);
  for(let i=0;i<30;i++) store.limitAction(i%2?member.token:second.token,true);
  for(let i=0;i<180;i++) store.limitHistory(i%2?member.token:second.token);
  store.close();
  store=openAccounts(filename,()=>clock);
  assert.throws(()=>store.limitAction(second.token,true),error(429,'message_limited'));
  assert.throws(()=>store.limitHistory(member.token),error(429,'history_limited'));
  store.limitAction(member.token); // other mutations remain available
  const root=await store.login(owner,peer);
  store.limitAction(root.token,true);
  store.limitHistory(root.token);
  clock+=60;
  store.limitAction(member.token,true);
  store.limitHistory(second.token);
});

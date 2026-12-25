import {test} from 'node:test';
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {mkdtempSync, readFileSync, unlinkSync, rmdirSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {openAccounts} from './service.mjs';
import {sessionLifetime} from './identity.mjs';

const make = username => ({ username, password:randomBytes(24).toString('base64url') });
const bad = status => err => err.status === status;
const peer = '127.0.0.1';
function isolated(t) {
  const dir = mkdtempSync(join(tmpdir(),'takt-identity-'));
  const file = join(dir,'store.db');
  let clock = 100000;
  let store;
  function reopen() {
    store?.close();
    store = openAccounts(file, () => clock);
    return store;
  }
  t.after(() => {
    store?.close();
    unlinkSync(file);
    rmdirSync(dir);
  });
  return {s:reopen(), file, reopen, advance:s => clock+=s};
}

test('owner can only be provisioned once, including concurrent initialization', async t => {
  const {s,reopen} = isolated(t);
  const a = make('owner_one');
  const b = make('owner_two');
  await assert.rejects(s.register(a,peer),bad(409));
  const results = await Promise.allSettled([s.initialize(a),s.initialize(b)]);
  assert.equal(results.filter(r=>r.status==='fulfilled').length,1);
  assert.equal(s.db.prepare('SELECT count(*) n FROM users WHERE is_owner=1').get().n,1);
  assert.equal(s.db.prepare('SELECT count(*) n FROM sessions').get().n,0);
  const again = reopen();
  await assert.rejects(again.initialize(make('other')),bad(409));
  assert.throws(()=>again.db.exec('UPDATE users SET is_owner=0'));
  assert.throws(()=>again.db.exec('DELETE FROM users'));
  assert.throws(()=>again.db.exec('UPDATE users SET disabled=1'));
  assert.throws(()=>again.transaction(async()=>0));
  assert.ok(!again.db.isTransaction);
});

test('case-insensitive usernames, strong input contract, per-user salts and no plaintext',async t=>{
  const {s,file,reopen} = isolated(t);
  const owner=make('Emil');
  await s.initialize(owner);
  const a={...owner,username:'Friend'};
  for (const data of [{...a,isOwner:true},{...a,role:'owner'}, {...a,password:'x'.repeat(14)},
    {...a,password:'a'.repeat(129)},{...a,username:'ab'},{...a,username:'Alias X'}]) {
    await assert.rejects(s.register(data,peer),bad(400));
  }
  const session=await s.register(a,peer);
  assert.equal(session.user.username,'friend');
  assert.ok(!session.user.isOwner);
  await assert.rejects(s.register({...a, username:'eMIL'},peer),bad(409));
  const rows=s.db.prepare('SELECT salt,verifier,profile FROM users').all();
  assert.equal(rows.length,2);
  assert.ok(!Buffer.from(rows[0].salt).equals(rows[1].salt));
  assert.ok(!Buffer.from(rows[0].verifier).equals(rows[1].verifier));
  assert.ok(rows.every(r=>r.salt.length===16 && r.verifier.length===32 && r.profile.startsWith('argon2id-')));
  const fresh=reopen();
  assert.equal(fresh.authenticate(session.token).id,session.user.id);
  const contents=readFileSync(file);
  for(const secret of [a.password, session.token]) assert.ok(!contents.includes(secret));
  const logged=await fresh.login(a,peer,session.token);
  assert.equal(logged.user.id,session.user.id);
  assert.ok(logged.token!==session.token);
  assert.throws(()=>fresh.authenticate(session.token),bad(401));
});

test('login limits survive restart, expire, and give generic login failures',async t=>{
  const {s,reopen,advance}=isolated(t);
  const owner=make('Emil');
  await s.initialize(owner);
  const missing=await s.login(make('missing'),peer).catch(e=>e.message);
  for(let i=0;i<8;i++) {
    const err=await s.login(make('EMIL'),peer).catch(e=>e);
    assert.equal(err.message,missing);
    assert.equal(err.status,401);
  }
  const again=reopen();
  await assert.rejects(again.login(owner,peer),bad(429));
  advance(900);
  assert.ok((await again.login(owner,peer)).user.isOwner);
});

test('idle and absolute expiry, logout and upper bound of five sessions',async t=>{
  const {s,advance}=isolated(t);
  const own=make('owner');
  await s.initialize(own);
  const first=await s.login(own,peer);
  advance(1800);
  assert.throws(()=>s.authenticate(first.token),bad(401));
  const live=await s.login(own,peer);
  for(let time=900;time<sessionLifetime;time+=900) {
    advance(900);
    assert.ok(s.authenticate(live.token).isOwner);
  }
  advance(900);
  assert.throws(()=>s.authenticate(live.token),bad(401));
  const sessions=[];
  for(let i=0;i<6;i++) sessions.push(await s.login(own,peer));
  assert.throws(()=>s.authenticate(sessions[0].token),bad(401));
  assert.ok(s.authenticate(sessions[1].token).isOwner);
  const {user,token}=sessions[5];
  s.transaction(()=>s.logout(user,token,false));
  assert.throws(()=>s.authenticate(token),bad(401));
  assert.ok(s.authenticate(sessions[1].token).isOwner);
  s.transaction(()=>s.logout(user,sessions[1].token,true));
  assert.throws(()=>s.authenticate(sessions[2].token),bad(401));
});

test('an in-flight login cannot undo a revocation', async t=>{
  const {s}=isolated(t);
  const owner=make('emil'), guest=make('guest');
  await s.initialize(owner);
  const {user}=await s.login(owner,peer);
  const member=await s.register(guest,peer);
  const inFlight=s.login(guest,peer);
  s.transaction(()=>s.manage(user,'user.revoke',{userId:member.user.id}));
  await assert.rejects(inFlight,bad(401));
  assert.throws(()=>s.authenticate(member.token),bad(401));
});

test('mutation limit is account-scoped across sessions and survives restart', async t=>{
  const {s,reopen,advance}=isolated(t);
  const owner=make('emil'), guest=make('guest');
  await s.initialize(owner);
  const root=await s.login(owner,peer);
  const member=await s.register(guest,peer);
  const second=await s.login(guest,peer);
  for (let i=0;i<120;i++) s.limitAction(i % 2 ? member.token : second.token);
  const again=reopen();
  assert.throws(()=>again.limitAction(member.token),bad(429));
  assert.throws(()=>again.limitAction(second.token),bad(429));
  assert.throws(()=>again.limitAction('invalid'),bad(401));
  assert.ok(again.authenticate(member.token)); // read access unaffected
  again.limitAction(root.token); // unrelated account unaffected
  advance(60);
  again.limitAction(member.token);
});

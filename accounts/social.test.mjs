import {test,before} from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomBytes} from 'node:crypto';
import {request} from 'node:https';
import {once} from 'node:events';
import {mkdtempDisposableSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {testCertificate} from './test-cert.mjs';
import {openAccounts,accountServer} from './service.mjs';
import {openStore,fail} from './identity.mjs';
import {communitySchema,communities} from './communities.mjs';
import {messageSchema,textMessages} from './messages.mjs';
import {socialAccounts,validAvatarJpeg,migrateSocial} from './social.mjs';

// Synthetic 128x128 teal disk/ellipse, ordinary baseline JPEG generated via
// GDI+. Not a user's photo, no EXIF/ICC/COM. Exercise actual entropy parsing.
const avatar=Buffer.from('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','base64');
const credentials=username=>({username,password:randomBytes(24).toString('base64url')});
const nonce=n=>n.toString(16).padStart(32,'0');
const digest=n=>createHash('sha256').update(nonce(n),'ascii').digest();
const status=(s,code)=>e=>e.status===s&&e.message===code;
const clock=()=>1700000000;
let tls;
before(()=>{tls=testCertificate();});
async function listen(store,t) {
  const server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const origin='https://127.0.0.1:'+server.address().port;
  t.after(async()=>{await new Promise(resolve=>server.close(resolve));if(store.db.isOpen)store.close();});
  async function call(path,{cookie,body,headers={},expected=200}={}) {
    const req=request(origin+path,{ca:tls.cert,agent:false,timeout:6000,method:body===undefined?'GET':'POST',
      headers:{...(cookie?{Cookie:cookie}:{}),...(body===undefined?{}:{'Content-Type':'application/json',Origin:origin,'X-Takt':'1'}),...headers}});
    req.on('timeout',()=>req.destroy(new Error('timeout')));
    const response=once(req,'response');req.end(body===undefined?undefined:JSON.stringify(body));
    const [res]=await response,parts=[];
    for await(const chunk of res)parts.push(chunk);
    const b=Buffer.concat(parts);
    const data=res.headers['content-type'].startsWith('application/json')?JSON.parse(b):b;
    assert.equal(res.statusCode,expected,path+' '+JSON.stringify(Buffer.isBuffer(data)?{bytes:data.length}:data));
    assert.equal(res.headers['cache-control'],'no-store');
    return {data,headers:res.headers,cookie:res.headers['set-cookie']?.[0].split(';')[0]};
  }
  const act=(cookie,action,params,expected=200)=>call('/api/action',{cookie,body:{action,...params},expected}).then(x=>x.data);
  return {call,act};
}
function socialApi(store){
  const api=socialAccounts(store.db,{fail,now:store.now});
  const tx=(name,...args)=>store.transaction(()=>api[name](...args));
  return {api,tx};
}
function fakeUsers(store,n){
  const p=store.db.prepare('INSERT INTO users(username,profile,salt,verifier,created_at) VALUES(?,?,?,?,?)');
  return store.transaction(()=>Array.from({length:n},(_,i)=>{
    const username='synthetic_'+i;
    return {id:p.run(username,'argon2id-v19-m32768-t3-p1',randomBytes(16),randomBytes(32),clock()).lastInsertRowid,username};
  }));
}
function pair(db,a,b,accepted=1){
  db.prepare('INSERT INTO social_contacts(lo,hi,requester_id,accepted) VALUES(?,?,?,?)')
    .run(Math.min(a.id,b.id),Math.max(a.id,b.id),a.id,accepted);
}
function seedDM(db,a,b,n){
  return db.prepare('INSERT INTO social_dm_messages(lo,hi,sender_id,nonce_hash,text,created_at) VALUES(?,?,?,?,?,?)')
    .run(Math.min(a.id,b.id),Math.max(a.id,b.id),a.id,digest(n),'synthetic seed '+n,clock()).lastInsertRowid;
}

test('avatar: actual baseline entropy, reject extra metadata/trailing data/truncated scan, wrong dimensions and malformed tables',()=>{
  assert.ok(validAvatarJpeg(avatar));
  for(const marker of [0xe1,0xe2,0xfe])assert.ok(!validAvatarJpeg(Buffer.concat([avatar.subarray(0,2),Buffer.from([255,marker,0,4,1,2]),avatar.subarray(2)])));
  assert.ok(!validAvatarJpeg(Buffer.concat([avatar.subarray(0,-2),Buffer.from([0,255,217])])));
  assert.ok(!validAvatarJpeg(Buffer.concat([avatar.subarray(0,-22),avatar.subarray(-2)])));
  assert.ok(!validAvatarJpeg(Buffer.concat([avatar,Buffer.from([0])])));
  const dimensions=Buffer.from(avatar),sof=dimensions.indexOf(Buffer.from([255,192]));
  assert.ok(sof>0);dimensions.writeUInt16BE(127,sof+5);
  assert.ok(!validAvatarJpeg(dimensions));
  const progressive=Buffer.from(avatar);progressive[sof+1]=194;assert.ok(!validAvatarJpeg(progressive));
  const quant=Buffer.from(avatar),dqt=quant.indexOf(Buffer.from([255,219]));assert.ok(dqt>0);quant[dqt+5]=0;
  assert.ok(!validAvatarJpeg(quant));assert.ok(!validAvatarJpeg(Buffer.alloc(32769)));
});

test('real verified HTTPS social: explicit requests and pending masking, avatar bounded/scoped, no administrator bypass, block retains readonly history',async t=>{
  const store=openAccounts(':memory:',clock);
  const owner=credentials('synthetic_owner');await store.initialize(owner);
  const {call,act}=await listen(store,t);
  const login=await call('/api/login',{body:owner});
  const reg=async username=>call('/api/register',{body:credentials(username)});
  const a=await reg('synthetic_alice'),b=await reg('synthetic_bob'),c=await reg('synthetic_outsider');
  const aid=a.data.user.id,bid=b.data.user.id,base='/api/profiles/'+bid;
  await call('/api/profile',{expected:401});
  await call('/api/profile',{cookie:a.cookie,expected:403,headers:{'Sec-Fetch-Site':'cross-site'}});
  await call('/api/profile/avatar',{cookie:b.cookie,body:{jpeg:avatar.toString('base64')},expected:403,headers:{Origin:'https://invalid.test'}});
  await call('/api/profile/avatar',{cookie:b.cookie,body:{jpeg:'a'.repeat(44001)},expected:413});
  const profile=(await act(b.cookie,'profile.update',{displayName:' Bob Example ',about:' Test about '})).profile;
  assert.deepEqual(profile,{userId:bid,username:'synthetic_bob',displayName:'Bob Example',about:'Test about',hasAvatar:false,avatarVersion:0});
  const uploaded=(await call('/api/profile/avatar',{cookie:b.cookie,body:{jpeg:avatar.toString('base64')}})).data.profile;
  assert.equal(uploaded.avatarVersion,1);assert.equal(uploaded.hasAvatar,true);
  assert.equal((await call('/api/profile/avatar',{cookie:b.cookie,body:{jpeg:avatar.toString('base64')}})).data.profile.avatarVersion,1);
  await call(base,{cookie:a.cookie,expected:404});await call(base+'/avatar',{cookie:login.cookie,expected:404});
  assert.equal((await call('/api/contacts/lookup',{cookie:a.cookie,body:{username:'@SYNTHETIC_BOB'}})).data.contact.relation,'none');
  assert.equal((await call('/api/contacts/lookup',{cookie:a.cookie,body:{username:'synthetic_bob\u212a'},expected:400})).data.error,'invalid_username');
  await act(a.cookie,'contact.request',{username:'synthetic_bob'});
  assert.deepEqual((await call(base,{cookie:a.cookie})).data.profile,{userId:bid,username:'synthetic_bob',displayName:'synthetic_bob',about:'',hasAvatar:false,avatarVersion:0});
  await call(base+'/avatar',{cookie:a.cookie,expected:404});
  assert.equal((await act(b.cookie,'contact.request',{username:'synthetic_alice'},409)).error,'contact_conflict');
  await act(a.cookie,'contact.accept',{userId:bid},404);
  await act(c.cookie,'contact.accept',{userId:aid},404);
  await act(b.cookie,'contact.accept',{userId:aid});
  const photo=await call(base+'/avatar',{cookie:a.cookie});assert.equal(photo.headers['content-type'],'image/jpeg');assert.deepEqual(photo.data,avatar);
  const dm={userId:bid,text:'synthetic secret message',clientNonce:nonce(1)};
  await act(c.cookie,'dm.send',{...dm},404);
  const first=await act(a.cookie,'dm.send',dm);assert.deepEqual(await act(a.cookie,'dm.send',dm),first);
  assert.equal((await act(a.cookie,'dm.send',{...dm,text:'changed'},409)).error,'nonce_conflict');
  await call('/api/dms/'+bid+'/messages',{cookie:login.cookie,expected:404});
  await call('/api/dms/'+bid+'/messages',{cookie:c.cookie,expected:404});
  await act(b.cookie,'contact.block',{username:'synthetic_alice'});
  const retained=(await call('/api/dms/'+bid+'/messages',{cookie:a.cookie})).data;
  assert.equal(retained.canSend,false);assert.deepEqual(retained.messages,[first.message]);
  await act(a.cookie,'dm.send',dm,404);await call(base+'/avatar',{cookie:a.cookie,expected:404});
  await call('/api/contacts/lookup',{cookie:a.cookie,body:{username:'synthetic_bob'},expected:404});
  assert.equal((await call('/api/dms',{cookie:a.cookie})).data.conversations[0].relation,'none');
  assert.equal((await call('/api/contacts',{cookie:b.cookie})).data.contacts[0].relation,'blocked');
  await act(b.cookie,'contact.unblock',{userId:aid});await act(a.cookie,'dm.send',dm,404);
  assert.equal((await call('/api/profile/avatar',{cookie:b.cookie,body:{jpeg:null}})).data.profile.avatarVersion,2);
  await call(base+'/avatar',{cookie:b.cookie,expected:404});
  assert.equal(store.db.prepare('SELECT count(*) n FROM social_dm_messages').get().n,1);
  assert.equal(store.db.prepare("SELECT count(*) n FROM audit WHERE action LIKE 'dm.%' OR action LIKE 'profile.%' OR action LIKE 'contact.%'").get().n,0);
});

test('hard DM pair and total/peer quota: no pruning, authorized nonce replay at quota, scope before idempotency',t=>{
  const store=openAccounts(':memory:',clock);t.after(()=>store.close());
  const all=fakeUsers(store,224),[a,b,c,d]=all;
  const {tx}=socialApi(store),db=store.db;
  const send=(actor,userId,n,text='new text')=>tx('send',actor,{userId,text,clientNonce:nonce(n)});
  store.transaction(()=>{
    pair(db,a,b);for(let n=1;n<=499;n++)seedDM(db,a,b,n);
  });
  const atLimit=send(a,b.id,500);
  assert.equal(db.prepare('SELECT count(*) n FROM social_dm_messages').get().n,500);
  assert.throws(()=>send(a,b.id,501),status(409,'dm_full'));
  assert.deepEqual(send(a,b.id,500),atLimit);
  assert.throws(()=>send(a,b.id,500,'different'),status(409,'nonce_conflict'));
  assert.ok(db.prepare('SELECT 1 FROM social_dm_messages WHERE text=?').get('synthetic seed 1'));
  tx('contactAction',b,'contact.remove',{userId:a.id});
  assert.throws(()=>send(a,b.id,500),status(404,'not_found'));
  assert.equal(tx('history',a,b.id).canSend,false);
  store.transaction(()=>{
    // a + 199 historical peer rows => 200, b is already one. A new 201st
    // peer must not displace any of them, even if the new partner is a friend.
    for(const peer of all.slice(4,203))seedDM(db,a,peer,600+peer.id);
    pair(db,a,c);
  });
  assert.equal(tx('conversations',a).conversations.length,201);
  assert.throws(()=>send(a,c.id,7010),status(409,'dm_full'));
  store.transaction(()=>{
    pair(db,c,d);
    let total=db.prepare('SELECT count(*) n FROM social_dm_messages').get().n;
    for(const peer of all.slice(204)){
      for(let i=0;i<500&&total<9999;i++,total++)seedDM(db,d,peer,20000+total);
    }
    assert.equal(total,9999);
  });
  const full=send(c,d.id,50000);
  assert.equal(db.prepare('SELECT count(*) n FROM social_dm_messages').get().n,10000);
  assert.throws(()=>send(c,d.id,50001),status(409,'dm_full'));
  assert.deepEqual(send(c,d.id,50000),full);
  assert.equal(db.prepare('SELECT count(*) n FROM social_dm_messages').get().n,10000);
  assert.ok(db.prepare('SELECT 1 FROM social_dm_messages WHERE text=?').get('synthetic seed 1'));
  assert.deepEqual(db.prepare('PRAGMA foreign_key_check').all(),[]);
});

test('additive extension preserves core v2, old-style open ignores social rows, reupgrade retains all; malformed extension rejected',async t=>{
  const dir=mkdtempDisposableSync(join(tmpdir(),'takt-social-schema-')),path=join(dir.path,'accounts.sqlite');
  let store=openStore(path,communitySchema,messageSchema,clock);
  t.after(()=>{if(store.db.isOpen)store.close();dir.remove();});
  assert.equal(store.db.prepare("SELECT count(*) n FROM sqlite_master WHERE name='takt_social_version'").get().n,0);
  const owner=credentials('test_owner'),guest=credentials('test_guest');
  await store.initialize(owner);const a=(await store.login(owner,'127.0.0.1')).user,b=(await store.register(guest,'127.0.0.1')).user;
  const groupApi=()=>communities(store.db,{fail,now:clock,audit:store.audit});
  const textApi=()=>textMessages(store.db,{fail,now:clock});
  const {communityId}=store.transaction(()=>groupApi().perform(a,'community.create',{name:'old group'}));
  const channelId=store.transaction(()=>groupApi().detail(a,communityId)).channels.find(c=>c.kind==='text').id;
  const oldChat=store.transaction(()=>textApi().send(a,{communityId,channelId,text:'old chat',clientNonce:nonce(1)}));
  store.close();store=openAccounts(path,clock);
  assert.equal(store.db.prepare('PRAGMA user_version').get().user_version,2);
  assert.equal(store.db.prepare('SELECT version FROM takt_social_version WHERE id=1').get().version,1);
  const {tx}=socialApi(store);
  tx('contactAction',a,'contact.request',{username:b.username});tx('contactAction',b,'contact.accept',{userId:a.id});
  const newDM=tx('send',a,{userId:b.id,text:'new DM',clientNonce:nonce(1)});
  tx('changeAvatar',a,{jpeg:avatar.toString('base64')});
  store.close();store=openStore(path,communitySchema,messageSchema,clock); // old API shape (no feature callback)
  assert.deepEqual(store.transaction(()=>textApi().history(a,communityId,channelId)),{messages:[oldChat.message]});
  const rolledBackChat=store.transaction(()=>textApi().send(a,{communityId,channelId,text:'rollback chat',clientNonce:nonce(2)}));
  store.close();store=openAccounts(path,clock);
  const reopened=socialApi(store).tx;
  assert.deepEqual(reopened('history',b,a.id).messages,[newDM.message]);
  assert.deepEqual(reopened('avatar',b,a.id),avatar);
  assert.deepEqual(store.transaction(()=>textApi().history(a,communityId,channelId)),{messages:[oldChat.message,rolledBackChat.message]});
  assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
  store.transaction(()=>store.db.exec('DROP TABLE social_blocks'));
  store.close();
  assert.throws(()=>openAccounts(path,clock),/Incomplete social schema/);
});
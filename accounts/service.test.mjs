import { test, before } from 'node:test';
import assert from 'node:assert/strict';
import { request } from 'node:https';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { testCertificate } from './test-cert.mjs';
import { openAccounts, accountServer } from './service.mjs';

let tls;
before(() => { tls = testCertificate(); });
const credentials = username => ({username, password:randomBytes(24).toString('base64url')});

async function start(t) {
  const store = openAccounts(':memory:');
  const owner = credentials('emil');
  const config = {...tls, origin:'https://127.0.0.1:0'};
  assert.throws(()=>accountServer(store,config),/Owner/);
  await store.initialize(owner);
  const server = accountServer(store,config);
  server.listen(0,'127.0.0.1');
  await once(server, 'listening');
  const base = 'https://127.0.0.1:' + server.address().port;
  t.after(async () => {
    await new Promise(resolve => server.close(resolve));
    store.close();
  });

  async function call(path,{cookie,body,headers,expected=200,maxVersion,omitOrigin=false}={}) {
    const post = body !== undefined;
    const req = request(base + path,{
      ca:tls.cert, agent:false, maxVersion, timeout:4000,
      method: post?'POST':'GET',
      headers:{
        ...(cookie?{Cookie:cookie}:{}),
        ...(post?{'Content-Type':'application/json','X-Takt':'1',...(omitOrigin?{}:{Origin:base})}:{}),
        ...headers,
      },
    });
    req.on('timeout',()=>req.destroy(new Error('timeout')));
    const response = once(req,'response');
    req.end(post?JSON.stringify(body):undefined);
    const [res] = await response;
    const bytes = [];
    for await(const part of res) bytes.push(part);
    const text = Buffer.concat(bytes).toString('utf8');
    assert.equal(res.statusCode,expected,`unexpected status from ${path}`);
    assert.equal(res.headers['cache-control'],'no-store');
    const data = res.headers['content-type'].startsWith('application/json')?JSON.parse(text):{};
    const set = res.headers['set-cookie']?.[0];
    if(set) {
      assert.ok(set.startsWith('__Host-takt='));
      for (const flag of ['Secure','HttpOnly','SameSite=Strict','Path=/']) assert.ok(set.includes(flag));
      assert.ok(!set.includes('Domain='));
    }
    return {data,cookie:set?.split(';')[0],text,headers:res.headers};
  }
  const act = async (cookie,action,params,expected) =>
    (await call('/api/action',{cookie,body:{action,...params},expected})).data;
  return {call,act,owner,store,base};
}

test('verified TLS 1.3, protected POST, strict origin, static whitelist and bounded input',async t=>{
  const {call,owner}=await start(t);
  await assert.rejects(call('/api/me',{maxVersion:'TLSv1.2'}),e=>
    ['EPROTO','ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION'].includes(e.code) &&
    /alert protocol version/i.test(e.message));
  assert.equal((await call('/api/me',{expected:401})).data.error,'session');
  await call('/api/login',{body:owner,expected:403,headers:{Origin:'https://other.invalid'}});
  await call('/api/login',{body:owner,expected:403,headers:{'X-Takt':'0'}});
  await call('/api/login',{body:owner,expected:415,headers:{'Content-Type':'text/plain'}});
  await call('/api/login',{body:{username:'x'.repeat(4150)},expected:413});
  await call('/api/login',{body:owner,expected:403,headers:{Host:'127.0.0.1:1'}});
  await call('/api/login',{body:owner,expected:403,headers:{'Sec-Fetch-Site':'cross-site'}});
  await call('/identity.mjs',{expected:404});
  await call('/api/me?param=redacted',{expected:404});
  const page=await call('/');
  assert.ok(page.text.includes('/app.js') && page.text.includes('/style.css'));
  assert.ok(page.headers['content-security-policy'].includes("frame-ancestors 'none'"));
  for (const path of ['/app.js','/style.css']) assert.ok((await call(path)).text.length>1000);
});

test('three HTTPS accounts: local roles, cross-community overview, invitations, revocation and audit',async t=>{
  const {call,owner,act,store}=await start(t);
  const creator=credentials('creator'), guest=credentials('guest');
  const root=await call('/api/login',{body:owner});
  const a=await call('/api/register',{body:creator});
  const b=await call('/api/register',{body:guest});
  assert.ok(root.data.user.isOwner);
  assert.ok(!a.data.user.isOwner && !b.data.user.isOwner);
  assert.equal((await call('/api/admin',{cookie:b.cookie,expected:403})).data.error,'forbidden');
  const {communityId}=await act(a.cookie,'community.create',{name:'Тестовая комната'});
  const path='/api/communities/'+communityId;
  assert.equal((await call('/api/communities',{cookie:b.cookie})).data.communities.length,0);
  await call(path,{cookie:b.cookie,expected:404});
  assert.equal((await call(path,{cookie:root.cookie})).data.role,'admin');
  const {code}=await act(a.cookie,'invite.create',{communityId});
  await act(b.cookie,'invite.accept',{code});
  assert.equal((await act(b.cookie,'invite.accept',{code},400)).error,'invalid_invite');
  const channel={communityId,name:'Игры',kind:'voice'};
  await act(b.cookie,'channel.create',channel,403);
  await act(a.cookie,'member.role',{communityId,userId:b.data.user.id,role:'moderator'});
  await act(b.cookie,'channel.create',channel);
  const details=(await call(path,{cookie:root.cookie})).data;
  assert.equal(details.channels.length,3);
  assert.equal(details.members.length,2);
  assert.ok(details.channels.some(c=>c.name==='Игры' && c.kind==='voice'));
  const {code:second}=await act(b.cookie,'invite.create',{communityId});
  await act(b.cookie,'community.delete',{communityId},403);
  await act(a.cookie,'user.disable',{userId:b.data.user.id,disabled:true},403);
  await act(root.cookie,'user.disable',{userId:root.data.user.id,disabled:true},403);
  await act(root.cookie,'user.disable',{userId:b.data.user.id,disabled:true});
  await call('/api/me',{cookie:b.cookie,expected:401});
  await call('/api/login',{body:guest,expected:401});
  await act(root.cookie,'user.disable',{userId:b.data.user.id,disabled:false});
  await act(root.cookie,'invite.accept',{code:second},400);
  const again=await call('/api/login',{body:guest});
  await act(root.cookie,'user.revoke',{userId:b.data.user.id});
  await call('/api/me',{cookie:again.cookie,expected:401});
  await call('/api/me',{cookie:b.cookie,expected:401});
  const result=await call('/api/admin',{cookie:root.cookie});
  const {users,audit}=result.data;
  assert.equal(users.length,3);
  assert.equal(users.filter(u=>u.isOwner).length,1);
  assert.ok(users.every(u=>Object.keys(u).sort().join(',')==='disabled,id,isOwner,username'));
  assert.ok(audit.some(r=>r.actor==='emil' && r.action==='user.disable'));
  assert.ok(audit.some(r=>r.actor==='creator' && r.action==='member.role'));
  for(const secret of [owner.password,creator.password,guest.password,code,second,a.cookie.split('=')[1]]) {
    assert.ok(!result.text.includes(secret));
  }
  const loggedOut=await call('/api/logout',{cookie:a.cookie,body:{}});
  assert.ok(loggedOut.headers['set-cookie'][0].includes('Max-Age=0'));
  await call('/api/me',{cookie:a.cookie,expected:401});
  await call('/api/logout-all',{cookie:root.cookie,body:{}});
  await call('/api/admin',{cookie:root.cookie,expected:401});
  assert.equal(store.db.prepare('PRAGMA foreign_key_check').all().length,0);
});

test('failed authenticated mutation attempts consume quota; reads and logout stay available', async t=>{
  const {call,act,owner,store}=await start(t);
  const root=await call('/api/login',{body:owner});
  const member=await call('/api/register',{body:credentials('member')});
  const token=member.cookie.slice('__Host-takt='.length);
  for(let i=0;i<119;i++) store.limitAction(token);
  assert.equal((await act(member.cookie,'community.unknown',{},400)).error,'invalid_request');
  const blocked=await call('/api/action',{
    cookie:member.cookie,body:{action:'community.create',name:'blocked'},expected:429,
  });
  assert.equal(blocked.data.error,'action_limited');
  assert.equal(blocked.headers['retry-after'],'60');
  assert.deepEqual((await call('/api/communities',{cookie:member.cookie})).data.communities,[]);
  await act(root.cookie,'community.create',{name:'other'});
  await call('/api/logout',{cookie:member.cookie,body:{}});
  await call('/api/me',{cookie:member.cookie,expected:401});
});

test('HTTPS text chat is member-only, channel-scoped, idempotent and immediately revocable', async t=>{
  const {call,act,owner,store}=await start(t);
  const root=await call('/api/login',{body:owner});
  const a=await call('/api/register',{body:credentials('creator')});
  const guest=credentials('guest');
  const b=await call('/api/register',{body:guest});
  const {communityId}=await act(a.cookie,'community.create',{name:'chat'});
  const other=(await act(a.cookie,'community.create',{name:'other'})).communityId;
  const details=(await call('/api/communities/'+communityId,{cookie:a.cookie})).data;
  const channelId=details.channels.find(c=>c.kind==='text').id;
  const voice=details.channels.find(c=>c.kind==='voice').id;
  const otherChannel=(await call('/api/communities/'+other,{cookie:a.cookie})).data.channels.find(c=>c.kind==='text').id;
  const route=(group=communityId,channel=channelId)=>`/api/communities/${group}/channels/${channel}/messages`;
  const clientNonce=randomBytes(16).toString('hex');
  const text='  привет 🌍 e\u0301\r\nline\ttext  ';
  const payload={communityId,channelId,text,clientNonce};
  const send=(cookie,body=payload,expected)=>act(cookie,'message.send',body,expected);

  await call(route(),{expected:401});
  await send(undefined,payload,401);
  assert.equal((await call('/api/communities/'+communityId,{cookie:root.cookie})).data.role,'admin');
  for(const nonmember of [root,b]) {
    await call(route(),{cookie:nonmember.cookie,expected:404});
    await send(nonmember.cookie,payload,404);
  }
  for(const [group,channel] of [[other,channelId],[communityId,otherChannel],[communityId,voice]]) {
    await call(route(group,channel),{cookie:a.cookie,expected:404});
    await send(a.cookie,{...payload,communityId:group,channelId:channel},404);
  }
  assert.deepEqual((await call(route(),{cookie:a.cookie})).data,{messages:[]});
  const first=await send(a.cookie);
  assert.deepEqual(Object.keys(first).sort(),['channelId','communityId','message']);
  assert.deepEqual(Object.keys(first.message).sort(),['createdAt','id','senderId','text','username']);
  assert.equal(first.message.text,text.replace(/\r\n/g,'\n'));
  assert.equal(first.message.senderId,a.data.user.id);
  assert.equal(first.message.username,a.data.user.username);
  assert.ok(Number.isSafeInteger(first.message.id) && first.message.id>0);
  assert.ok(Number.isSafeInteger(first.message.createdAt));
  assert.deepEqual(await send(a.cookie,{...payload,text:first.message.text}),first);
  assert.equal((await send(a.cookie,{...payload,text:'changed'},409)).error,'nonce_conflict');

  const invite=async user=>{
    const {code}=await act(a.cookie,'invite.create',{communityId});
    await act(user.cookie,'invite.accept',{code});
  };
  await invite(b);
  assert.deepEqual((await call(route(),{cookie:b.cookie})).data,{messages:[first.message]});
  const second=await send(b.cookie);
  const foreign=await send(a.cookie,{...payload,communityId:other,channelId:otherChannel});
  assert.notEqual(first.message.id,second.message.id);
  assert.notEqual(first.message.id,foreign.message.id);
  assert.deepEqual((await call(route(),{cookie:b.cookie})).data.messages,[first.message,second.message]);
  assert.deepEqual((await call(route(other,otherChannel),{cookie:a.cookie})).data.messages,[foreign.message]);
  await call(route(other,otherChannel),{cookie:b.cookie,expected:404});
  await invite(root); // global owner is allowed after actually joining
  assert.equal((await call(route(),{cookie:root.cookie})).data.messages.length,2);
  await act(a.cookie,'member.remove',{communityId,userId:root.data.user.id});
  await call(route(),{cookie:root.cookie,expected:404});
  await send(root.cookie,payload,404);
  await act(a.cookie,'member.remove',{communityId,userId:b.data.user.id});
  await call(route(),{cookie:b.cookie,expected:404});
  await send(b.cookie,payload,404); // even a duplicate retry is denied
  await invite(b);
  assert.deepEqual(await send(b.cookie),second);
  await act(root.cookie,'user.revoke',{userId:b.data.user.id});
  await call(route(),{cookie:b.cookie,expected:401});
  await send(b.cookie,payload,401);
  const again=await call('/api/login',{body:guest});
  await act(root.cookie,'user.disable',{userId:b.data.user.id,disabled:true});
  await call(route(),{cookie:again.cookie,expected:401});

  const report=await call('/api/admin',{cookie:root.cookie});
  assert.ok(!report.text.includes(clientNonce));
  assert.ok(!report.text.includes('привет'));
  assert.ok(report.data.audit.every(event=>event.action!=='message.send'));
  await act(a.cookie,'channel.delete',{communityId,channelId});
  await call(route(),{cookie:a.cookie,expected:404});
  await send(a.cookie,payload,404);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts WHERE channel_id=?').get(channelId).n,0);
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,1);
  await act(a.cookie,'community.delete',{communityId:other});
  assert.equal(store.db.prepare('SELECT count(*) n FROM channel_messages').get().n,0);
  assert.equal(store.db.prepare('SELECT count(*) n FROM message_receipts').get().n,0);
  assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
});

test('HTTPS message text and nonce validation, distinct send and history quotas', async t=>{
  const {call,act,owner,store}=await start(t);
  const root=await call('/api/login',{body:owner});
  const {communityId}=await act(root.cookie,'community.create',{name:'limits'});
  const channelId=(await call('/api/communities/'+communityId,{cookie:root.cookie})).data.channels[0].id;
  const route=`/api/communities/${communityId}/channels/${channelId}/messages`;
  const payload={communityId,channelId,text:'🙂'.repeat(500),clientNonce:'1'.repeat(32)};
  const valid=await act(root.cookie,'message.send',payload);
  assert.equal(valid.message.text,payload.text);
  let attempts=1;
  for (const text of ['', ' \t\n', '\u200b\u200d', '\u0301', '🙂'.repeat(501), 'x\rtext', 'x\u0000', 'x\u0085', 'x\u202e', 'x\u2028', '\ud800', 7]) {
    assert.equal((await act(root.cookie,'message.send',{...payload,text},400)).error,'invalid_request');
    attempts++;
  }
  for (const clientNonce of ['A'.repeat(32),'f'.repeat(31),'g'.repeat(32),7]) {
    assert.equal((await act(root.cookie,'message.send',{...payload,clientNonce},400)).error,'invalid_request');
    attempts++;
  }
  assert.equal((await act(root.cookie,'message.send',{...payload,senderId:999},400)).error,'invalid_request');
  attempts++;
  const token=root.cookie.slice('__Host-takt='.length);
  for(;attempts<30;attempts++) store.limitAction(token,true);
  const blocked=await call('/api/action',{cookie:root.cookie,body:{action:'message.send',...payload},expected:429});
  assert.equal(blocked.data.error,'message_limited');
  assert.equal(blocked.headers['retry-after'],'60');
  assert.deepEqual((await call(route,{cookie:root.cookie})).data.messages,[valid.message]);
  for(let i=1;i<180;i++) store.limitHistory(token);
  const blockedRead=await call(route,{cookie:root.cookie,expected:429});
  assert.equal(blockedRead.data.error,'history_limited');
  assert.equal(blockedRead.headers['retry-after'],'60');
  await act(root.cookie,'channel.create',{communityId,name:'still permitted',kind:'text'});
  await call('/api/me',{cookie:root.cookie});
  await call('/api/logout',{cookie:root.cookie,body:{}});
});

test('Safari same-origin POST policy preserves Origin without loosening CSRF',async t=>{
  const {call,store,base}=await start(t);
  // A representative iPhone Safari UA is fixture data only, never an auth
  // signal. This test uses real HTTPS and synthetic credentials.
  const headers={'User-Agent':'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1'};
  const signup=credentials('safari_fixture');
  const page=await call('/',{headers});
  assert.equal(page.headers['referrer-policy'],'same-origin');
  // The former no-referrer page can trigger Origin:null on WebKit. Do not
  // accept null or missing Origin based on UA, Referer, or Fetch Metadata.
  const foreignVariants=[
    {...headers,Origin:'null','Sec-Fetch-Site':'same-origin'},
    {...headers,Origin:'https://foreign.invalid',Referer:base+'/'},
    {...headers,Origin:'null',Referer:base+'/'},
    {...headers,'Sec-Fetch-Site':'cross-site'},
    {...headers,'Sec-Fetch-Site':'same-site'},
    {...headers,'Sec-Fetch-Site':'none'},
    {...headers,'X-Takt':'0'},
  ];
  for (const attempt of foreignVariants) {
    const denied=await call('/api/register',{body:signup,headers:attempt,expected:403});
    assert.equal(denied.data.error,'forbidden');assert.equal(denied.cookie,undefined);
  }
  const missing=await call('/api/register',{body:signup,omitOrigin:true,
    headers:{...headers,Referer:base+'/','Sec-Fetch-Site':'same-origin'},expected:403});
  assert.equal(missing.data.error,'forbidden');
  assert.equal(store.db.prepare('SELECT count(*) n FROM users WHERE username=?').get(signup.username).n,0);
  // Exact Origin and custom header are sufficient even when an older
  // browser omits optional Sec-Fetch-Site/Referer altogether.
  const created=await call('/api/register',{body:signup,headers});
  assert.equal(created.data.user.username,signup.username);
  assert(created.cookie);
  assert.equal(created.headers['referrer-policy'],'same-origin');
  const logged=await call('/api/login',{body:signup,headers:{...headers,'Sec-Fetch-Site':'same-origin'}});
  assert.equal(logged.data.user.id,created.data.user.id);
  assert(logged.cookie);
});

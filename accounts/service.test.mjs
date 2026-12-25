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

  async function call(path,{cookie,body,headers,expected=200,maxVersion}={}) {
    const post = body !== undefined;
    const req = request(base + path,{
      ca:tls.cert, agent:false, maxVersion, timeout:4000,
      method: post?'POST':'GET',
      headers:{
        ...(cookie?{Cookie:cookie}:{}),
        ...(post?{'Content-Type':'application/json','X-Takt':'1',Origin:base}:{}),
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
  return {call,act,owner,store};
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

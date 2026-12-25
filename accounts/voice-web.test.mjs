// Real TLS loopback tests use browser-compatible headers and synthetic media.
// Never connect to the production Accounts origin.
import { test, before } from 'node:test';
import assert from 'node:assert/strict';
import { request } from 'node:https';
import { connect as tlsConnect } from 'node:tls';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { WebSocket } from 'ws';
import { testCertificate } from './test-cert.mjs';
import { openAccounts, accountServer } from './service.mjs';

let tls;
before(()=>{tls=testCertificate();});
const protocol='takt.voice.pcmu.v1', prefix='takt.voice.ticket.';
const timeout=4000;
const route=(cid,chid,web,ticket=false)=>
  '/api/communities/'+cid+'/channels/'+chid+'/voice'+(web?'-web':'')+(ticket?'-ticket':'');
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function wait(fn,label) {
  const deadline=Date.now()+timeout;
  for (;;) {
    const result=fn();
    if(result!==undefined && result!==null && result!==false) return result;
    if(Date.now()>deadline) throw new Error(label);
    await delay(10);
  }
}
async function start(t) {
  let clock=1798200000;
  const store=openAccounts(':memory:',()=>clock);
  const owner=creds('web_global_owner');
  await store.initialize(owner);
  const server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1'); await once(server,'listening');
  const port=server.address().port;
  const host='127.0.0.1:'+port, base='https://'+host;
  const sockets=[];
  t.after(async()=>{
    for(const ws of sockets) if(ws.readyState!==WebSocket.CLOSED) ws.terminate();
    await new Promise(resolve=>server.close(resolve));
    store.close();
  });
  async function call(path,body,cookie,expected=200,extra={}) {
    const req=request(base+path,{
      ca:tls.cert,minVersion:'TLSv1.3',agent:false,timeout,
      method:body===undefined?'GET':'POST',
      headers:{...(cookie?{Cookie:cookie}:{}),
        ...(body===undefined?{}:{'Content-Type':'application/json',Origin:base,'X-Takt':'1'}),
        ...extra,
      },
    });
    req.on('timeout',()=>req.destroy(new Error('HTTP timeout')));
    const response=once(req,'response');
    req.end(body===undefined?undefined:JSON.stringify(body));
    const [res]=await response, chunks=[];
    for await(const part of res) chunks.push(part);
    const data=res.headers['content-type']?.includes('application/json')?JSON.parse(Buffer.concat(chunks)):null;
    assert.equal(res.statusCode,expected,'HTTP status for '+path);
    return {data,headers:res.headers,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
  }
  const admin=await call('/api/login',owner);
  async function user(name) {
    const c=creds(name);
    return {...await call('/api/register',c),credentials:c};
  }
  const action=async(a,action,args,expected=200)=>
    (await call('/api/action',{action,...args},a.cookie,expected)).data;
  async function room(a,members=[]) {
    const {communityId:cid}=await action(a,'community.create',{name:'Browser fixture'});
    for(const m of members) {
      const {code}=await action(a,'invite.create',{communityId:cid});
      await action(m,'invite.accept',{code});
    }
    await action(a,'channel.create',{communityId:cid,kind:'voice',name:'Other'});
    const detail=(await call('/api/communities/'+cid,undefined,a.cookie)).data;
    return {cid,voice:detail.channels.filter(c=>c.kind==='voice').map(c=>c.id),
      text:detail.channels.find(c=>c.kind==='text').id};
  }
  const ticket=async(a,cid,chid,web=true,expected=200,extra={})=>
    (await call(route(cid,chid,web,true),{},a?.cookie,expected,extra)).data;
  async function connect(cid,chid,grant,{web=true,cookie,expected=101,headers={}}={}) {
    const protocols=web?[protocol,prefix+grant]:[protocol];
    const ws=new WebSocket(base.replace('https:','wss:')+route(cid,chid,web),protocols,{
      ca:tls.cert,minVersion:'TLSv1.3',followRedirects:false,handshakeTimeout:timeout,
      headers:{Origin:base,...(web?{...(cookie?{Cookie:cookie}:{}),'Sec-Fetch-Site':'same-origin'}:
        {Authorization:'TaktVoice '+grant,'X-Takt':'1'}),...headers},
    });
    sockets.push(ws);
    const msgs=[],audio=[]; let closed=null,selected;
    ws.on('upgrade',res=>{selected=res.headers['sec-websocket-protocol'];});
    ws.on('message',(data,binary)=>{
      if(binary) audio.push(Buffer.from(data));
      else {
        const m=JSON.parse(data.toString());
        if(m.type==='ping') ws.send(JSON.stringify({type:'pong',n:m.n}));
        else msgs.push(m);
      }
    });
    ws.on('close',(code,reason)=>{closed={code,reason:reason.toString()};});
    ws.on('error',()=>{});
    const status=await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{ws.terminate();reject(new Error('Upgrade timeout'));},timeout);
      const done=status=>{clearTimeout(timer);resolve(status);};
      ws.once('open',()=>done(101));
      ws.once('unexpected-response',(req,res)=>{
        const body=[];
        res.on('data',data=>body.push(data));
        res.once('end',()=>{
          const response=Buffer.concat(body).toString();
          assert(!response.includes(grant),'admission secret not echoed in error');
          req.destroy();done(res.statusCode);
        });
      });
      ws.once('error',err=>{if(expected===101){clearTimeout(timer);reject(err);}});
    });
    assert.equal(status,expected,'Voice upgrade status');
    if(status!==101) return;
    assert.equal(ws.protocol,protocol);
    assert.equal(selected,protocol);
    assert.equal(ws.extensions,'');
    const read=async fn=>wait(()=>{
      const i=msgs.findIndex(fn);
      return i<0?undefined:msgs.splice(i,1)[0];
    },'Voice roster timeout');
    const ready=await read(m=>m.type==='ready');
    return {ws,ready,msgs,audio,read,
      packet:()=>wait(()=>audio.shift(),'Missing audio'),
      closed:()=>wait(()=>closed,'Missing close'),
      mic:trueOrFalse=>ws.send(JSON.stringify({type:'mic',enabled:trueOrFalse})),
      send:(seq,value)=>{
        const packet=Buffer.alloc(325,value);
        packet[0]=1;packet.writeUInt32BE(seq,1);
        ws.send(packet);
      },
    };
  }
  // Raw TLS preserves normal certificate/loopback IP verification while
  // testing malformed HTTP Host/Cookie/Protocol headers independent of TLS.
  async function rawRequest(headerLines) {
    const socket=tlsConnect({host:'127.0.0.1',port,ca:tls.cert,minVersion:'TLSv1.3'});
    socket.setTimeout(timeout,()=>socket.destroy(new Error('raw TLS timeout')));
    await once(socket,'secureConnect');
    assert(socket.authorized);
    const response=[];
    const done=once(socket,'end');
    socket.on('data',d=>response.push(d));
    socket.write([...headerLines,'',''].join('\r\n'));
    await done;
    socket.destroy();
    return Buffer.concat(response).toString('utf8');
  }
  async function rawUpgrade(cid,chid,lines,expected,secret,rawHost=host) {
    const text=await rawRequest([
      'GET '+route(cid,chid,true)+' HTTP/1.1',
      'Host: '+rawHost,'Origin: '+base,'Upgrade: websocket','Connection: Upgrade',
      'Sec-WebSocket-Version: 13','Sec-WebSocket-Key: '+randomBytes(16).toString('base64'),
      ...lines,
    ]);
    assert(text.startsWith('HTTP/1.1 '+expected+' '),'Raw upgrade denied with expected status');
    assert(!text.includes(secret),'admission secret not echoed in raw denial');
  }
  return {base,host,store,admin,call,user,room,action,ticket,connect,rawUpgrade,rawRequest,
    forward:s=>{clock+=s;}};
}
function packetMatches(data,sender,seq,value) {
  assert.equal(data.length,337);
  assert.equal(data[0],2);
  assert.equal(data.readBigUInt64BE(1),BigInt(sender.ready.selfId));
  assert.equal(data.readUInt32BE(9),sender.ready.selfStreamId);
  assert.equal(data.readUInt32BE(13),seq);
  assert.deepEqual(data.subarray(17),Buffer.alloc(320,value));
}
test('browser ticket + native WSS share exact TLS room and three-person PCMU fanout', {timeout:30000}, async t=>{
  const f=await start(t);
  const alice=await f.user('alice'), bob=await f.user('boris'), carol=await f.user('carol');
  const {cid,voice:[one],text}=await f.room(alice,[bob,carol]);
  assert.equal((await f.ticket(f.admin,cid,one,true,404)).error,'not_found');
  assert.equal((await f.ticket(alice,cid,text,true,404)).error,'not_found');
  const A=await f.connect(cid,one,(await f.ticket(alice,cid,one)).ticket,{cookie:alice.cookie});
  const B=await f.connect(cid,one,(await f.ticket(bob,cid,one,false)).ticket,{web:false});
  const C=await f.connect(cid,one,(await f.ticket(carol,cid,one)).ticket,{cookie:carol.cookie});
  for(const x of [A,B,C]) {
    assert.equal(x.ready.codec,'pcmu8k40');
    assert.equal(x.ready.participants.find(p=>p.userId===x.ready.selfId).mic,false);
  }
  assert.equal((await f.ticket(alice,cid,one,false,409)).error,'voice_busy');
  A.send(1,13);await delay(80);assert.equal(B.audio.length+C.audio.length,0);
  for(const x of [A,B,C]) x.mic(true);
  for(const x of [A,B,C]) await x.read(m=>m.type==='roster'&&m.participants.length===3&&m.participants.every(p=>p.mic));
  A.send(2,33);
  packetMatches(await B.packet(),A,2,33);
  packetMatches(await C.packet(),A,2,33);
  B.send(1,45);
  packetMatches(await A.packet(),B,1,45);
  packetMatches(await C.packet(),B,1,45);
  C.send(1,56);
  packetMatches(await A.packet(),C,1,56);
  packetMatches(await B.packet(),C,1,56);
  await delay(80);assert.equal(A.audio.length+B.audio.length+C.audio.length,0);
  await f.action(alice,'member.remove',{communityId:cid,userId:carol.data.user.id});
  assert.deepEqual(await C.closed(),{code:1008,reason:'not_found'});
  await A.read(m=>m.type==='roster'&&m.participants.length===2);
  await f.call('/api/logout',{},alice.cookie);
  assert.deepEqual(await A.closed(),{code:1008,reason:'session'});
  await B.read(m=>m.type==='roster'&&m.participants.length===1);
});

test('browser CSRF, exact origin/host and exact cookie session binding', {timeout:30000}, async t=>{
  const f=await start(t);
  const alice=await f.user('alice'), bob=await f.user('boris');
  const {cid,voice:[one]}=await f.room(alice,[bob]);
  const path=route(cid,one,true,true);
  const page=await f.call('/',undefined,undefined);
  const csp=page.headers['content-security-policy'];
  assert(csp.includes("connect-src 'self' wss://"+f.host+";"));
  assert(csp.includes("worker-src 'self';"));
  assert(!csp.includes('wss://*'));
  assert.equal(page.headers['permissions-policy'],'camera=(self), microphone=(self), speaker-selection=(self), display-capture=(self), geolocation=()');
  const badHost=await f.rawRequest(['GET / HTTP/1.1','Host: wrong.example','Connection: close']);
  assert(badHost.startsWith('HTTP/1.1 403 '));
  assert.equal(/^Content-Security-Policy: (.+)\r$/mi.exec(badHost)?.[1],csp);
  await f.call(path,{},undefined,401);
  await f.call(path,{},alice.cookie,403,{Origin:'https://wrong.example'});
  await f.call(path,{},alice.cookie,403,{'X-Takt':'0'});
  await f.call(path,{},alice.cookie,403,{'Sec-Fetch-Site':'cross-site'});
  await f.call(path,{},alice.cookie+'; '+alice.cookie,401);
  const original=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,one,original,{cookie:alice.cookie,expected:403,headers:{Origin:'https://wrong.example'}});
  await f.rawUpgrade(cid,one,['Cookie: '+alice.cookie,
    'Sec-WebSocket-Protocol: '+protocol+', '+prefix+original],403,original,'wrong.example');
  await f.connect(cid,one,original,{cookie:alice.cookie,expected:403,headers:{'Sec-Fetch-Site':'cross-site'}});
  // Site denial didn't consume; exact-origin missing cookie now consumes.
  await f.connect(cid,one,original,{expected:401});
  await f.connect(cid,one,original,{cookie:alice.cookie,expected:401});
  const wrong=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,one,wrong,{cookie:bob.cookie,expected:401});
  await f.connect(cid,one,wrong,{cookie:alice.cookie,expected:401});
  const otherSession=await f.call('/api/login',alice.credentials);
  assert.notEqual(otherSession.cookie,alice.cookie);
  const sameUser=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,one,sameUser,{cookie:otherSession.cookie,expected:401});
  const doubled=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,one,doubled,{cookie:alice.cookie+'; '+alice.cookie,expected:401});
  const duplicateHeader=(await f.ticket(alice,cid,one)).ticket;
  await f.rawUpgrade(cid,one,['Cookie: '+alice.cookie,'Cookie: other=abc',
    'Sec-WebSocket-Protocol: '+protocol+', '+prefix+duplicateHeader],401,duplicateHeader);
  await f.connect(cid,one,duplicateHeader,{cookie:alice.cookie,expected:401});
  const valid=(await f.ticket(alice,cid,one)).ticket;
  const A=await f.connect(cid,one,valid,{cookie:'other=abc; '+alice.cookie});
  await f.connect(cid,one,valid,{cookie:alice.cookie,expected:401});
  A.ws.close();
});

test('old native and web admission cannot cross modes; malformed offers burn ticket; expiry/scope enforced', {timeout:30000}, async t=>{
  const f=await start(t);
  const alice=await f.user('alice'), bob=await f.user('boris');
  const {cid,voice:[one,two]}=await f.room(alice,[bob]);
  const native=(await f.ticket(alice,cid,one,false)).ticket;
  await f.connect(cid,one,native,{cookie:alice.cookie,expected:401});
  await f.connect(cid,one,native,{web:false,expected:401});
  const web=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,one,web,{web:false,expected:401});
  await f.connect(cid,one,web,{cookie:alice.cookie,expected:401});
  const scope=(await f.ticket(alice,cid,one)).ticket;
  await f.connect(cid,two,scope,{cookie:alice.cookie,expected:401});
  await f.connect(cid,one,scope,{cookie:alice.cookie,expected:401});
  const expired=(await f.ticket(alice,cid,one)).ticket;
  f.forward(16);
  await f.connect(cid,one,expired,{cookie:alice.cookie,expected:401});
  for(const raw of [
    grant=>['Sec-WebSocket-Protocol: '+prefix+grant+', '+protocol],
    grant=>['Sec-WebSocket-Protocol: '+protocol+', '+prefix+grant+', extra'],
    grant=>['Sec-WebSocket-Protocol: '+protocol+', '+prefix+grant+', '+protocol],
    grant=>['Sec-WebSocket-Protocol: '+protocol,'Sec-WebSocket-Protocol: '+prefix+grant],
  ]) {
    const token=(await f.ticket(bob,cid,one)).ticket;
    await f.rawUpgrade(cid,one,['Cookie: '+bob.cookie,...raw(token)],400,token);
    await f.connect(cid,one,token,{cookie:bob.cookie,expected:401});
  }
  const hybrid=(await f.ticket(bob,cid,one)).ticket;
  await f.connect(cid,one,hybrid,{cookie:bob.cookie,expected:400,headers:{'X-Takt':'1'}});
  await f.connect(cid,one,hybrid,{cookie:bob.cookie,expected:401});
  const revoked=(await f.ticket(bob,cid,one)).ticket;
  await f.action(alice,'member.remove',{communityId:cid,userId:bob.data.user.id});
  await f.connect(cid,one,revoked,{cookie:bob.cookie,expected:404});
  const loggedOut=(await f.ticket(alice,cid,one)).ticket;
  await f.call('/api/logout',{},alice.cookie);
  await f.connect(cid,one,loggedOut,{cookie:alice.cookie,expected:401});
  assert.equal(f.store.db.prepare("SELECT count(*) AS n FROM sqlite_master WHERE name LIKE '%voice%'").get().n,0);
});
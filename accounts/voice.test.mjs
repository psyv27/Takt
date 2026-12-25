import { test, before } from 'node:test';
import assert from 'node:assert/strict';
import { request } from 'node:https';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { WebSocket } from 'ws';
import { testCertificate } from './test-cert.mjs';
import { openAccounts, accountServer } from './service.mjs';

let tls;
before(()=>{tls=testCertificate();});
const protocol='takt.voice.pcmu.v1', cookieName='__Host-takt';
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
const timeout=4000;
const ticketRoute=(cid,chid)=>'/api/communities/'+cid+'/channels/'+chid+'/voice-ticket';
const mediaRoute=(cid,chid)=>'/api/communities/'+cid+'/channels/'+chid+'/voice';
function frame(seq,byte=0x7f) {
  const b=Buffer.alloc(325,byte);
  b[0]=1;
  b.writeUInt32BE(seq,1);
  return b;
}
async function until(fn,message='Timed out') {
  const deadline=Date.now()+timeout;
  for (;;) {
    const found=fn();
    if(found!==undefined && found!==false && found!==null) return found;
    if(Date.now()>deadline) throw new Error(message);
    await delay(10);
  }
}
async function start(t) {
  let now=1798150000;
  const store=openAccounts(':memory:',()=>now);
  const owner=creds('global_owner');
  await store.initialize(owner);
  const server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const base='https://127.0.0.1:'+server.address().port;
  const sockets=[];
  t.after(async()=>{
    for(const ws of sockets) if(ws.readyState!==WebSocket.CLOSED) ws.terminate();
    await new Promise(resolve=>server.close(resolve));
    store.close();
  });
  async function call(path,body,cookie,expected=200,headers={}) {
    const req=request(base+path,{
      ca:tls.cert,minVersion:'TLSv1.3',agent:false,timeout,
      method:body===undefined?'GET':'POST',
      headers:{
        ...(cookie?{Cookie:cookie}:{}),
        ...(body===undefined?{}:{Origin:base,'X-Takt':'1','Content-Type':'application/json'}),
        ...headers,
      },
    });
    req.on('timeout',()=>req.destroy(new Error('HTTP timeout')));
    const response=once(req,'response');
    req.end(body===undefined?undefined:JSON.stringify(body));
    const [res]=await response;
    const chunks=[];
    for await(const chunk of res) chunks.push(chunk);
    const data=JSON.parse(Buffer.concat(chunks));
    assert.equal(res.statusCode,expected,'HTTP '+path+' '+JSON.stringify({error:data.error}));
    return {data,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
  }
  const admin=await call('/api/login',owner);
  const action=async(account,action,params,expected=200)=>
    (await call('/api/action',{action,...params},account.cookie,expected)).data;
  const ticket=async(account,cid,chid,expected=200)=>
    (await call(ticketRoute(cid,chid),{},account?.cookie,expected)).data;
  async function account(name,index) {
    // Distinct synthetic IP buckets when a cap fixture needs >6 accounts;
    // authenticate their sessions through actual TLS calls before use.
    if(index!==undefined) {
      const c=creds(name);
      await store.register(c,'test-ip-'+index,undefined);
      return call('/api/login',c);
    }
    return call('/api/register',creds(name));
  }
  async function room(ownerAccount,members,addCount=0) {
    const {communityId:cid}=await action(ownerAccount,'community.create',{name:'Fixture'});
    for(const m of members){
      const {code}=await action(ownerAccount,'invite.create',{communityId:cid});
      await action(m,'invite.accept',{code});
    }
    for(let i=0;i<addCount;i++)
      await action(ownerAccount,'channel.create',{communityId:cid,kind:'voice',name:'Other '+i});
    const d=(await call('/api/communities/'+cid,undefined,ownerAccount.cookie)).data;
    return {cid,voice:d.channels.filter(c=>c.kind==='voice').map(c=>c.id),
      text:d.channels.find(c=>c.kind==='text').id};
  }
  async function connect(cid,chid,secret,expected=101,headers={}) {
    const ws=new WebSocket(base.replace('https:','wss:')+mediaRoute(cid,chid),[protocol],{
      ca:tls.cert,minVersion:'TLSv1.3',followRedirects:false,handshakeTimeout:timeout,
      perMessageDeflate:true,
      headers:{Authorization:'TaktVoice '+secret,Origin:base,'X-Takt':'1',...headers},
    });
    sockets.push(ws);
    let closed=null;
    const controls=[],audio=[];
    ws.on('message',(data,binary)=>{
      if(binary) audio.push(Buffer.from(data));
      else {
        const msg=JSON.parse(data.toString('utf8'));
        if(msg.type==='ping') ws.send(JSON.stringify({type:'pong',n:msg.n}));
        else controls.push(msg);
      }
    });
    ws.on('close',(code,reason)=>{closed={code,reason:reason.toString()};});
    ws.on('error',()=>{});
    const status=await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{ws.terminate();reject(new Error('Upgrade timeout'));},timeout);
      const done=(v)=>{clearTimeout(timer);resolve(v);};
      ws.once('open',()=>done(101));
      ws.once('unexpected-response',(req,res)=>{
        const st=res.statusCode;
        res.resume();
        res.once('end',()=>{req.destroy();done(st);});
      });
      ws.once('error',err=>{clearTimeout(timer);if(expected===101)reject(err);});
    });
    assert.equal(status,expected,'WebSocket upgrade');
    if(status!==101) return;
    assert.equal(ws.protocol,protocol);
    assert.equal(ws.extensions,'');
    return {ws,controls,audio, get closed(){return closed;},
      async control(fn) {
        return until(()=>{
          const i=controls.findIndex(fn);
          if(i>=0)return controls.splice(i,1)[0];
        },'Missing voice control');
      },
      async packet(){return until(()=>audio.shift(),'Missing audio packet');},
      async closeExpected(code,reason){
        const result=await until(()=>closed,'Voice close not received');
        assert.equal(result.code,code);
        if(reason!==undefined)assert.equal(result.reason,reason);
      },
      mic(enabled){ws.send(JSON.stringify({type:'mic',enabled}));},
      send(seq,byte){ws.send(frame(seq,byte));},
    };
  }
  async function join(a,cid,chid) {
    const grant=await ticket(a,cid,chid);
    assert.deepEqual(Object.keys(grant).sort(),['expiresIn','ticket']);
    assert.equal(grant.expiresIn,15);
    assert.match(grant.ticket,/^[A-Za-z0-9_-]{43}$/);
    const c=await connect(cid,chid,grant.ticket);
    const ready=await c.control(x=>x.type==='ready');
    assert.equal(ready.version,1);
    assert.equal(ready.codec,'pcmu8k40');
    assert.equal(ready.selfId,a.data.user.id);
    assert.equal(ready.communityId,cid);
    assert.equal(ready.channelId,chid);
    assert(ready.selfStreamId>0);
    assert(ready.participants.some(p=>p.userId===ready.selfId&&!p.mic));
    return { ...c, get closed(){return c.closed;},ready,ticket:grant.ticket};
  }
  return {base,store,server,admin,account,call,action,ticket,room,connect,join,
    advance:seconds=>{now+=seconds;}};
}
function verifyPacket(packet,sender,seq,byte) {
  assert.equal(packet.length,337);
  assert.equal(packet[0],2);
  assert.equal(packet.readBigUInt64BE(1),BigInt(sender.ready.selfId));
  assert.equal(packet.readUInt32BE(9),sender.ready.selfStreamId);
  assert.equal(packet.readUInt32BE(13),seq);
  assert.deepEqual(packet.subarray(17),Buffer.alloc(320,byte));
}
test('real TLS: scoped one-use tickets, three-person fanout, isolation and immediate revocation', {timeout:45000}, async t=>{
  const f=await start(t);
  const alice=await f.account('alice'), bob=await f.account('boris');
  const carol=await f.account('carol'), dan=await f.account('danny');
  const {cid,voice:[one,two],text}=await f.room(alice,[bob,carol,dan],1);
  assert.equal((await f.ticket(f.admin,cid,one,404)).error,'not_found');
  assert.equal((await f.ticket(alice,cid,text,404)).error,'not_found');
  assert.equal((await f.call(ticketRoute(cid,one),{},undefined,401)).data.error,'session');
  assert.equal((await f.call(ticketRoute(cid,one),{},alice.cookie,403,{Origin:'https://not-this-origin.invalid'})).data.error,'forbidden');

  const old=await f.ticket(alice,cid,one);
  const newest=await f.ticket(alice,cid,one);
  await f.connect(cid,one,old.ticket,401);
  await f.connect(cid,two,newest.ticket,401);
  await f.connect(cid,one,newest.ticket,401);
  const exp=await f.ticket(alice,cid,one);
  f.advance(16);
  await f.connect(cid,one,exp.ticket,401);
  const wrongOrigin=await f.ticket(alice,cid,one);
  await f.connect(cid,one,wrongOrigin.ticket,403,{Origin:'https://not-this-origin.invalid'});
  await f.connect(cid,one,wrongOrigin.ticket,403,{Host:'wrong.example'});
  // Fresh ticket for successful connection, old valid ticket is invalidated.
  const A=await f.join(alice,cid,one), B=await f.join(bob,cid,one), C=await f.join(carol,cid,one);
  const D=await f.join(dan,cid,two);
  await f.connect(cid,one,A.ticket,401);
  const expectedIds=[A.ready.selfId,B.ready.selfId,C.ready.selfId].sort((a,b)=>a-b);
  const roster=await A.control(x=>x.type==='roster'&&x.participants.length===3);
  assert.deepEqual(roster.participants.map(p=>p.userId),expectedIds);
  assert.equal((await f.ticket(alice,cid,one,409)).error,'voice_busy');
  A.send(1,0x55); // muted, no forwarding
  await delay(80);
  assert.equal(B.audio.length+C.audio.length+D.audio.length,0);
  A.mic(true); B.mic(true); C.mic(true);
  for(const x of [A,B,C]) await x.control(m=>m.type==='roster'&&m.participants.every(p=>p.mic));
  A.send(2,0x01); B.send(1,0x02); C.send(1,0x03);
  const verifySources=async(dest,others)=>{
    const packets=[await dest.packet(),await dest.packet()];
    for(const [s,seq,byte] of others){
      const packet=packets.find(p=>p.readBigUInt64BE(1)===BigInt(s.ready.selfId));
      assert(packet);verifyPacket(packet,s,seq,byte);
    }
  };
  await verifySources(A,[[B,1,2],[C,1,3]]);
  await verifySources(B,[[A,2,1],[C,1,3]]);
  await verifySources(C,[[A,2,1],[B,1,2]]);
  await delay(100);
  assert.equal(D.audio.length+A.audio.length+B.audio.length+C.audio.length,0);
  A.mic(false);
  await B.control(m=>m.type==='roster'&&!m.participants.find(p=>p.userId===A.ready.selfId)?.mic);
  A.send(3,0x09);
  await delay(80);
  assert.equal(B.audio.length+C.audio.length,0);

  await f.call('/api/logout',{},bob.cookie);
  await B.closeExpected(1008,'session');
  await A.control(m=>m.type==='roster'&&m.participants.length===2);
  assert.equal((await f.ticket(bob,cid,one,401)).error,'session');
  await f.action(alice,'member.remove',{communityId:cid,userId:carol.data.user.id});
  await C.closeExpected(1008,'not_found');
  assert.equal((await f.ticket(carol,cid,one,404)).error,'not_found');
  // Revocation/kind change also closes a connected stream (watchdog checks
  // deliberately out-of-band SQLite mutation, impossible through normal API).
  f.store.db.prepare("UPDATE channels SET kind='text' WHERE id=?").run(two);
  await D.closeExpected(1008,'not_found');
  assert.equal((await f.ticket(dan,cid,two,404)).error,'not_found');
  await f.action(alice,'channel.delete',{communityId:cid,channelId:one});
  await A.closeExpected(1008,'not_found');
  assert.equal(f.store.db.prepare("SELECT count(*) AS n FROM sqlite_master WHERE name LIKE '%voice%'").get().n,0);
  assert.equal(f.store.db.prepare('SELECT count(*) AS n FROM channel_messages').get().n,0);
});

test('pending tickets cannot revive after member re-add or revoked session; frame controls bounded', {timeout:30000}, async t=>{
  const f=await start(t);
  const alice=await f.account('alice'), bob=await f.account('boris');
  const {cid,voice:[one]}=await f.room(alice,[bob]);
  const removed=await f.ticket(bob,cid,one);
  await f.action(alice,'member.remove',{communityId:cid,userId:bob.data.user.id});
  const {code}=await f.action(alice,'invite.create',{communityId:cid});
  await f.action(bob,'invite.accept',{code});
  await f.connect(cid,one,removed.ticket,404);
  const revoked=await f.ticket(bob,cid,one);
  await f.action(f.admin,'user.revoke',{userId:bob.data.user.id});
  await f.connect(cid,one,revoked.ticket,401);
  const A=await f.join(alice,cid,one);
  A.ws.send(Buffer.alloc(4097));
  await A.closeExpected(1009);
  const B=await f.join(alice,cid,one);
  B.mic(true);await B.control(m=>m.type==='roster'&&m.participants[0]?.mic);
  B.send(2);B.send(2);
  await B.closeExpected(1008,'protocol');
  const C=await f.join(alice,cid,one);
  C.mic(true);
  await C.control(m=>m.type==='roster'&&m.participants[0]?.mic);
  for(let i=0;i<40;i++) C.send(i);
  await C.closeExpected(1008,'limited');
});

test('voice ticket and room/global participant caps', {timeout:90000}, async t=>{
  const f=await start(t);
  const users=[];
  // Do not create production records. Each test uses private in-memory SQLite.
  for(let i=0;i<17;i++) users.push(await f.account('voice_'+i,i));
  const {cid,voice:[one,two,three]}=await f.room(users[0],users.slice(1),2);
  // A separate user consumes only ticket quota, no active participant.
  for(let i=0;i<10;i++) await f.ticket(users[16],cid,three);
  assert.equal((await f.ticket(users[16],cid,three,429)).error,'voice_limited');
  for(let i=0;i<8;i++) await f.join(users[i],cid,one);
  assert.equal((await f.ticket(users[8],cid,one,409)).error,'voice_full');
  for(let i=8;i<16;i++) await f.join(users[i],cid,two);
  assert.equal((await f.ticket(users[16],cid,three,503)).error,'voice_unavailable');
});

test('active user revocation, idle expiry and invalid heartbeat close voice without refreshing auth', {timeout:30000}, async t=>{
  const f=await start(t);
  const alice=await f.account('alice'), bob=await f.account('boris');
  const {cid,voice:[one]}=await f.room(alice,[bob]);
  const A=await f.join(alice,cid,one), B=await f.join(bob,cid,one);
  B.mic(true);
  await A.control(m=>m.type==='roster'&&m.participants.some(p=>p.userId===B.ready.selfId&&p.mic));
  await f.action(f.admin,'user.revoke',{userId:bob.data.user.id});
  await B.closeExpected(1008,'session');
  await A.control(m=>m.type==='roster'&&m.participants.length===1);
  f.advance(1801);
  A.send(1); // muted audio is neither access renewal nor persistence
  await A.closeExpected(1008,'session');
  const c=creds('heart');
  await f.store.register(c,'heartbeat-fixture',undefined);
  const heart=await f.call('/api/login',c);
  const {cid:hc,voice:[hv]}=await f.room(heart,[]);
  const H=await f.join(heart,hc,hv);
  H.ws.send(JSON.stringify({type:'pong',n:7}));
  await H.closeExpected(1008,'protocol');
});

test('RFC ping/pong controls have a bounded reply budget', {timeout:20000}, async t=>{
  const f=await start(t);
  const a=await f.account('pinguser');
  const {cid,voice:[v]}=await f.room(a,[]);
  const A=await f.join(a,cid,v);
  const echo=once(A.ws,'pong');
  A.ws.ping(Buffer.from([1,2,3]));
  assert.deepEqual((await echo)[0],Buffer.from([1,2,3]));
  for(let i=0;i<40;i++) A.ws.ping(Buffer.alloc(125));
  const event=await until(()=>A.closed,'RFC control flood was not closed');
  assert([1008,1006].includes(event.code));
  if(event.code===1008) assert.equal(event.reason,'limited');
});

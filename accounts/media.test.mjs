// Actual HTTPS/WSS loopback only; all accounts and the JPEG are synthetic.
// Solid-color 48x32 baseline JPEG generated from an in-memory bitmap.
import {test,before} from 'node:test';
import assert from 'node:assert/strict';
import {request} from 'node:https';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {setTimeout as delay} from 'node:timers/promises';
import {WebSocket} from 'ws';
import {testCertificate} from './test-cert.mjs';
import {openAccounts,accountServer} from './service.mjs';

const JPEG=Buffer.from('/9j/4AAQSkZJRgABAQEAYABgAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCAAgADADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD58ooor70+KCiiigAooooAKKKKACiiigAooooA/9k=','base64');
const protocol='takt.media.jpeg.v1', prefix='takt.media.ticket.';
let tls;
before(()=>{tls=testCertificate();});
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
const path=(cid,chid,web,ticket=false,purpose='media')=>
  '/api/communities/'+cid+'/channels/'+chid+'/'+purpose+(web?'-web':'')+(ticket?'-ticket':'');
const wait=async(fn,label='Timeout')=>{
  const end=Date.now()+5000;
  for(;;){const result=fn();if(result!==undefined&&result!==false&&result!==null)return result;
    if(Date.now()>end)throw new Error(label);await delay(10);}
};
async function start(t) {
  let clock=1798200000;
  const store=openAccounts(':memory:',()=>clock), owner=creds('media_global_owner');
  await store.initialize(owner);
  const server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const base='https://127.0.0.1:'+server.address().port,sockets=[];
  t.after(async()=>{
    for(const ws of sockets)if(ws.readyState!==WebSocket.CLOSED)ws.terminate();
    await new Promise(done=>server.close(done));store.close();
  });
  async function call(route,body,cookie,status=200,headers={}) {
    const req=request(base+route,{ca:tls.cert,minVersion:'TLSv1.3',agent:false,timeout:5000,
      method:body===undefined?'GET':'POST',
      headers:{...(cookie?{Cookie:cookie}:{}),...(body===undefined?{}:{Origin:base,'X-Takt':'1','Content-Type':'application/json'}),...headers}});
    req.on('timeout',()=>req.destroy(new Error('HTTP timeout')));
    const response=once(req,'response');req.end(body===undefined?undefined:JSON.stringify(body));
    const [res]=await response,parts=[];for await(const part of res)parts.push(part);
    assert.equal(res.statusCode,status,'HTTP '+route);
    return {data:res.headers['content-type']?.includes('application/json')?JSON.parse(Buffer.concat(parts)):null,
      cookie:res.headers['set-cookie']?.[0]?.split(';')[0],headers:res.headers};
  }
  const admin=await call('/api/login',owner);
  async function user(name){const credentials=creds(name);return {...await call('/api/register',credentials),credentials};}
  const act=async(a,action,args)=> (await call('/api/action',{action,...args},a.cookie)).data;
  async function group(a,members=[],extra=0) {
    const {communityId:cid}=await act(a,'community.create',{name:'Fixture'});
    for(const m of members){const {code}=await act(a,'invite.create',{communityId:cid});await act(m,'invite.accept',{code});}
    for(let i=0;i<extra;i++)await act(a,'channel.create',{communityId:cid,kind:'voice',name:'Other '+i});
    const d=(await call('/api/communities/'+cid,undefined,a.cookie)).data;
    return {cid,voice:d.channels.filter(c=>c.kind==='voice').map(c=>c.id),text:d.channels.find(c=>c.kind==='text').id};
  }
  const ticket=async(a,cid,chid,web=false,status=200,headers={},purpose='media',version=1)=>
    (await call(path(cid,chid,web,true,purpose),version===1?{}:{version},a?.cookie,status,headers)).data;
  async function connect(cid,chid,token,{web=false,cookie,status=101,headers={},purpose='media',fetchMetadata=true,protocolHeaders,omitOrigin=false,version=1}={}) {
    const p=purpose==='media'?(version===3?'takt.media.jpeg.control.v3':version===2?'takt.media.jpeg.v2':protocol):(version===2?'takt.voice.pcmu16.v2':'takt.voice.pcmu.v1');
    const ws=new WebSocket(base.replace('https:','wss:')+path(cid,chid,web,false,purpose),
      web?[p,(purpose==='media'?prefix:'takt.voice.ticket.')+token]:[p],
      {ca:tls.cert,minVersion:'TLSv1.3',followRedirects:false,handshakeTimeout:5000,
        headers:{Origin:base,...(web?{...(cookie?{Cookie:cookie}:{}),...(fetchMetadata?{'Sec-Fetch-Site':'same-origin'}:{})}:
          {Authorization:(purpose==='media'?'TaktMedia ':'TaktVoice ')+token,'X-Takt':'1'}),...headers},
        ...((protocolHeaders||omitOrigin)?{finishRequest(req){
          if(protocolHeaders)req.setHeader('Sec-WebSocket-Protocol',protocolHeaders);
          if(omitOrigin)req.removeHeader('Origin');req.end();
        }}:{})});
    sockets.push(ws);
    let closed=null,chosen;const events=[],frames=[];
    ws.on('upgrade',res=>{chosen=res.headers['sec-websocket-protocol'];});
    ws.on('error',()=>{});ws.on('close',(code,reason)=>closed={code,reason:reason.toString()});
    ws.on('message',(data,binary)=>{
      if(binary){frames.push(Buffer.from(data));return;}
      const m=JSON.parse(data.toString());
      if(m.type==='ping')ws.send(JSON.stringify({type:'pong',n:m.n}));else events.push(m);
    });
    const result=await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{ws.terminate();reject(new Error('Upgrade timeout'));},5000);
      const done=v=>{clearTimeout(timer);resolve(v);};
      ws.once('open',()=>done(101));
      ws.once('unexpected-response',(req,res)=>{res.resume();res.once('end',()=>{req.destroy();done(res.statusCode);});});
      ws.once('error',e=>{if(status===101){clearTimeout(timer);reject(e);}});
    });
    assert.equal(result,status,'WSS status');if(result!==101)return;
    assert.equal(chosen,p);assert.equal(ws.protocol,p);assert.equal(ws.extensions,'');
    const read=fn=>wait(()=>{const i=events.findIndex(fn);return i<0?undefined:events.splice(i,1)[0];},'Control missing');
    const ready=await read(m=>m.type==='ready');assert.equal(ready.version,version);
    return {ws,ready,events,frames,read,closed:()=>wait(()=>closed,'Close missing'),
      send:body=>ws.send(JSON.stringify(body)),
      frame:(streamId,seq,jpeg=JPEG)=>{
        const b=Buffer.alloc(9+jpeg.length);b[0]=1;b.writeUInt32BE(streamId,1);b.writeUInt32BE(seq,5);jpeg.copy(b,9);ws.send(b);
      },
      image:()=>wait(()=>frames.shift(),'Image missing')};
  }
  async function join(a,cid,chid,web=false,version=1,purpose='media'){
    const grant=await ticket(a,cid,chid,web,200,{},purpose,version);assert.equal(grant.expiresIn,15);
    assert.match(grant.ticket,/^[A-Za-z0-9_-]{43}$/);assert.equal(grant.version,version>=2?version:undefined);
    return connect(cid,chid,grant.ticket,{web,cookie:web?a.cookie:undefined,version,purpose});
  }
  return {store,admin,call,user,act,group,ticket,connect,join,advance:s=>{clock+=s;}};
}
const begin=(peer,kind='screen',width=48,height=32)=>peer.send({type:'start',kind,width,height,fps:5,controlCapable:kind==='screen'});
const watch=async(peer,id,enabled=true)=>{peer.send({type:'watch',streamId:id,enabled});await peer.read(m=>m.type==='watching'&&m.streamId===id&&m.enabled===enabled);};
const beginAck=async peer=>peer.read(m=>m.type==='started');
function imageMatches(packet,owner,id,seq){
  assert.equal(packet[0],2);assert.equal(packet.readBigUInt64BE(1),BigInt(owner.ready.selfId));
  assert.equal(packet.readUInt32BE(9),id);assert.equal(packet.readUInt32BE(13),seq);
  assert.deepEqual(packet.subarray(17),JPEG);
}
const noEvent=async(peer,fn)=>{await delay(80);assert(!peer.events.some(fn));};
const noImage=async(...peers)=>{await delay(80);assert(peers.every(p=>p.frames.length===0));};
async function ask(viewer,owner,streamId,allow=true){
  viewer.send({type:'control.request',streamId});
  const pending=await viewer.read(m=>m.type==='control.pending'&&m.streamId===streamId);
  const req=await owner.read(m=>m.type==='control.request'&&m.requestId===pending.requestId);
  assert.equal(req.requesterId,viewer.ready.selfId);
  owner.send({type:'control.answer',streamId,requestId:req.requestId,allow});
  if(allow){
    const g=await viewer.read(m=>m.type==='control.granted'&&m.streamId===streamId);
    const og=await owner.read(m=>m.type==='control.granted'&&m.grantId===g.grantId);
    assert.deepEqual(g,og);assert.equal(g.expiresIn,120);
    return g;
  }
  await viewer.read(m=>m.type==='control.denied'&&m.requestId===req.requestId);
  await owner.read(m=>m.type==='control.denied'&&m.requestId===req.requestId);
}
test('media independent from voice: explicit start/watch, mixed transport JPEG, consent pointer only and revocation',{timeout:35000},async t=>{
  const f=await start(t);
  const a=await f.user('alice'),b=await f.user('boris'),c=await f.user('carol');
  const {cid,voice:[one],text}=await f.group(a,[b,c]);
  assert.equal((await f.ticket(f.admin,cid,one,true,404)).error,'not_found');
  assert.equal((await f.ticket(a,cid,text,false,404)).error,'not_found');
  const A=await f.join(a,cid,one), B=await f.join(b,cid,one,true), C=await f.join(c,cid,one);
  assert.equal(A.ready.codec,'jpeg1');assert.equal(A.ready.communityId,cid);assert.equal(A.ready.channelId,one);
  await A.read(m=>m.type==='roster'&&m.participants.length===3);
  A.frame(1,0);await noImage(B,C); // not yet started
  begin(A);const {streamId:id}=await beginAck(A);
  await B.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===id&&s.controlCapable));
  A.frame(id,1);await noImage(B,C); // not watched
  await watch(B,id);A.frame(id,2);imageMatches(await B.image(),A,id,2);await noImage(C,A);
  C.send({type:'control.request',streamId:id});await C.read(m=>m.type==='error'&&m.code==='not_granted');

  B.send({type:'control.request',streamId:id});
  const pending=await B.read(m=>m.type==='control.pending'&&m.streamId===id);
  const req=await A.read(m=>m.type==='control.request'&&m.requestId===pending.requestId);
  assert.equal(req.requesterName,b.data.user.username);
  C.send({type:'control.answer',streamId:id,requestId:req.requestId,allow:true});
  await C.read(m=>m.type==='error'&&m.code==='not_granted');
  B.send({type:'input',streamId:id,grantId:1,seq:0,x:0,y:0});await noEvent(A,m=>m.type==='input');
  A.send({type:'control.answer',streamId:id,requestId:req.requestId,allow:true});
  const grant=await B.read(m=>m.type==='control.granted');
  await A.read(m=>m.type==='control.granted'&&m.grantId===grant.grantId);
  const input={type:'input',streamId:id,grantId:grant.grantId,seq:0,x:65535,y:1234};
  B.send(input);assert.deepEqual(await A.read(m=>m.type==='input'),{...input,controllerId:B.ready.selfId});
  C.send({...input,seq:1});B.send(input); // wrong sender and replay
  B.send({...input,seq:2,button:'left'});await B.read(m=>m.type==='error'&&m.code==='invalid_request');
  await noEvent(A,m=>m.type==='input');await noEvent(C,m=>m.type==='input');
  await watch(B,id,false);
  assert.equal((await A.read(m=>m.type==='control.revoked'&&m.grantId===grant.grantId)).reason,'unwatch');
  B.send({...input,seq:3});await noEvent(A,m=>m.type==='input');
  await watch(B,id,true);
  await ask(B,A,id,false);
  const newGrant=await ask(B,A,id);
  assert.notEqual(newGrant.grantId,grant.grantId);
  f.advance(121);
  assert.equal((await A.read(m=>m.type==='control.revoked'&&m.grantId===newGrant.grantId)).reason,'expired');
  const last=await ask(B,A,id);
  await watch(C,id);
  await delay(240);A.frame(id,3);
  imageMatches(await B.image(),A,id,3);imageMatches(await C.image(),A,id,3);
  // Same account can use voice independently; closing voice does not end media.
  const voice=await f.connect(cid,one,(await f.ticket(b,cid,one,false,200,{},'voice')).ticket,{purpose:'voice'});
  assert.equal(voice.ready.codec,'pcmu8k40');voice.ws.close();await voice.closed();
  A.send({type:'stop',streamId:id});await A.read(m=>m.type==='stopped'&&m.streamId===id);
  await B.read(m=>m.type==='control.revoked'&&m.grantId===last.grantId);
  await C.read(m=>m.type==='roster'&&m.streams.length===0);
  A.frame(id,4);await noImage(B,C);
  begin(A);const fresh=(await beginAck(A)).streamId;assert.notEqual(fresh,id);await watch(B,fresh);
  A.frame(id,5);await noImage(B);
  await delay(240);A.frame(fresh,0);imageMatches(await B.image(),A,fresh,0);
  const final=await ask(B,A,fresh);
  await f.act(a,'member.remove',{communityId:cid,userId:b.data.user.id});
  assert.deepEqual(await B.closed(),{code:1008,reason:'not_found'});
  await A.read(m=>m.type==='control.revoked'&&m.grantId===final.grantId);
  assert.equal(f.store.db.prepare("SELECT count(*) n FROM sqlite_master WHERE name LIKE '%media%'").get().n,0);
});
test('media tickets are session, channel, purpose and transport scoped; camera policy and expiry',{timeout:30000},async t=>{
  const f=await start(t);const a=await f.user('alice'),b=await f.user('boris');
  const {cid,voice:[one,two]}=await f.group(a,[b],1);
  const page=await f.call('/',undefined);
  assert.match(page.headers['permissions-policy'],/camera=\(self\).*display-capture=\(self\).*geolocation=\(\)/);
  await f.ticket(a,cid,one,true,403,{Origin:'https://wrong.invalid'});
  const web=(await f.ticket(a,cid,one,true)).ticket;
  await f.connect(cid,one,web,{web:true,cookie:b.cookie,status:401});
  await f.connect(cid,one,web,{web:true,cookie:a.cookie,status:401});
  const native=(await f.ticket(a,cid,one,false)).ticket;
  await f.connect(cid,one,native,{web:true,cookie:a.cookie,status:401});
  const cross=(await f.ticket(a,cid,one,true)).ticket;
  await f.connect(cid,one,cross,{status:401});
  const scope=(await f.ticket(b,cid,one,false)).ticket;
  await f.connect(cid,two,scope,{status:401});await f.connect(cid,one,scope,{status:401});
  const stale=(await f.ticket(b,cid,one,true)).ticket;f.advance(16);
  await f.connect(cid,one,stale,{web:true,cookie:b.cookie,status:401});
  const voice=(await f.ticket(a,cid,one,false,200,{},'voice')).ticket;
  await f.connect(cid,one,voice,{status:401});
  const media=(await f.ticket(a,cid,one,false)).ticket;
  await f.connect(cid,one,media,{status:401,purpose:'voice'});
  const A=await f.connect(cid,one,media);
  await f.call('/api/logout',{},a.cookie);
  assert.deepEqual(await A.closed(),{code:1008,reason:'session'});
});
test('resource caps, malformed JPEG dimensions and metadata, no stale camera or pointer privilege',{timeout:30000},async t=>{
  const f=await start(t);const a=await f.user('alice'),b=await f.user('boris'),c=await f.user('carol');
  const {cid,voice:[one,two]}=await f.group(a,[b,c],1);
  const A=await f.join(a,cid,one), B=await f.join(b,cid,one), C=await f.join(c,cid,two);
  begin(A);const id=(await beginAck(A)).streamId;
  begin(A,'camera');await A.read(m=>m.type==='error'&&m.code==='media_busy');
  begin(B);await B.read(m=>m.type==='error'&&m.code==='media_full'); // one screen per room
  begin(B,'camera');const cam=(await beginAck(B)).streamId;
  begin(C,'camera');await C.read(m=>m.type==='error'&&m.code==='media_full'); // 2 global
  await watch(A,cam);A.send({type:'control.request',streamId:cam});await A.read(m=>m.type==='error'&&m.code==='not_granted');
  C.send({type:'watch',streamId:id,enabled:true});await C.read(m=>m.type==='error'&&m.code==='not_found');
  const metadata=Buffer.concat([JPEG.subarray(0,2),Buffer.from([255,225,0,8,69,120,105,102,0,0]),JPEG.subarray(2)]);
  B.frame(cam,0,metadata);assert.equal((await B.closed()).reason,'protocol');
  begin(C,'camera',47,32);const wrong=(await beginAck(C)).streamId;
  C.frame(wrong,0);assert.equal((await C.closed()).reason,'protocol');
  A.send({type:'stop',streamId:id});await A.read(m=>m.type==='stopped');
  begin(A);const fresh=(await beginAck(A)).streamId;
  A.ws.send(Buffer.alloc(49162));assert.equal((await A.closed()).code,1009);
  assert.notEqual(id,fresh);
});

test('media rate limiter drops excess frames rather than queuing them; pending assistance expires',{timeout:25000},async t=>{
  const f=await start(t),a=await f.user('alice'),b=await f.user('boris');
  const {cid,voice:[one]}=await f.group(a,[b]);
  const A=await f.join(a,cid,one),B=await f.join(b,cid,one,true);
  assert.equal((await f.ticket(a,cid,one,false,409)).error,'media_busy');
  A.send({type:'start',kind:'screen',width:48,height:32,fps:1,controlCapable:true});
  const id=(await beginAck(A)).streamId;
  await watch(B,id);
  for(let seq=0;seq<6;seq++)A.frame(id,seq);
  imageMatches(await B.image(),A,id,0);imageMatches(await B.image(),A,id,1);
  await delay(1250);assert.equal(B.frames.length,0,'rate-dropped frames must not be replayed later');
  A.frame(id,6);imageMatches(await B.image(),A,id,6);
  B.send({type:'control.request',streamId:id});
  const request=await B.read(m=>m.type==='control.pending');
  await A.read(m=>m.type==='control.request'&&m.requestId===request.requestId);
  f.advance(16);
  const denied=await A.read(m=>m.type==='control.denied'&&m.requestId===request.requestId);
  assert.equal(denied.reason,'expired');
  await B.read(m=>m.type==='control.denied'&&m.requestId===request.requestId);
  A.send({type:'control.answer',streamId:id,requestId:request.requestId,allow:true});
  await A.read(m=>m.type==='error'&&m.code==='not_granted');
  await noEvent(B,m=>m.type==='control.granted');
  const grant=await ask(B,A,id);
  await f.act(f.admin,'user.revoke',{userId:b.data.user.id});
  assert.deepEqual(await B.closed(),{code:1008,reason:'session'});
  await A.read(m=>m.type==='control.revoked'&&m.grantId===grant.grantId);
});

// Safari-style opening handshake: WebKit can omit Fetch Metadata for
// WebSocket requests. A genuine TLS origin and cookie are still obligatory.
// A representative user-agent is NOT an authentication exception; this is
// a synthetic HTTP/WSS regression, not an on-device Safari test.
test('browser voice and media accept absent optional Fetch Metadata, never absent origin or session', {timeout:30000},async t=>{
  const f=await start(t), a=await f.user('iphone_fixture'), b=await f.user('other_session');
  const {cid,voice:[one]}=await f.group(a,[b]);
  const ua='Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1';
  const safari={'User-Agent':ua};
  const connected=[];
  for(const purpose of ['voice','media']){
    // Same-origin HTTPS ticket issuance without optional Fetch Metadata.
    const issue=async()=> (await f.ticket(a,cid,one,true,200,safari,purpose)).ticket;
    const options={web:true,cookie:a.cookie,purpose,fetchMetadata:false,headers:safari};
    const connect=(token,more={})=>f.connect(cid,one,token,{...options,...more});
    await f.ticket(a,cid,one,true,403,{...safari,Origin:'null'},purpose);
    await f.ticket(a,cid,one,true,403,{...safari,'Sec-Fetch-Site':'cross-site'},purpose);
    await f.ticket(a,cid,one,true,401,{...safari,Cookie:b.cookie+'; '+b.cookie},purpose);
    const valid=await issue();
    for(const headers of [
      {Origin:'null'},
      {Origin:'https://other.invalid'},
      {Origin:['https://other.invalid','null']},
      {Host:'other.invalid'},
      {'Sec-Fetch-Site':'none'},
      {'Sec-Fetch-Site':'same-site'},
      {'Sec-Fetch-Site':'cross-site'},
      {'Sec-Fetch-Site':['same-origin','cross-site']},
    ]) await connect(valid,{status:403,headers:{...safari,...headers}});
    await connect(valid,{status:403,omitOrigin:true});
    // Wrong origin/host cannot consume a ticket created in the real origin.
    const first=await connect(valid);
    assert.equal(first.ready.selfId,a.data.user.id);
    first.ws.close();assert.equal((await first.closed()).code,1005);
    await connect(valid,{status:401});
    const unauthenticated=await issue();
    await connect(unauthenticated,{status:401,cookie:undefined});
    await connect(unauthenticated,{status:401}); // single use even on failure
    const wrong=await issue();
    await connect(wrong,{status:401,cookie:b.cookie});
    await connect(wrong,{status:401});
    const duplicate=await issue();
    await connect(duplicate,{status:401,cookie:a.cookie+'; '+a.cookie});
    await connect(duplicate,{status:401});
    const malformed=await issue();
    const p=purpose==='media'?'takt.media.jpeg.v1':'takt.voice.pcmu.v1';
    const offer='takt.'+purpose+'.ticket.'+malformed;
    await connect(malformed,{status:400,protocolHeaders:[p,offer,offer]});
    await connect(malformed,{status:401});
    const stale=await issue();f.advance(16);
    await connect(stale,{status:401});
    const fresh=await issue();
    // Both purpose-specific connections may coexist for the same account;
    // exact host and origin, unique cookie and canonical protocol are enough.
    const peer=await connect(fresh);
    assert.equal(peer.ready.selfId,a.data.user.id);
    assert.equal(peer.ready.codec,purpose==='voice'?'pcmu8k40':'jpeg1');
    await connect(fresh,{status:401});
    connected.push(peer);
  }
  await f.call('/api/logout',{},a.cookie);
  for(const peer of connected)assert.deepEqual(await peer.closed(),{code:1008,reason:'session'});
});


// Test the negotiated version at the actual TLS API and WSS entry points.
test('quality tickets are purpose, version, transport, session and room bound; legacy response is exact',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('quality_alice'),b=await f.user('quality_boris');
  const {cid,voice:[one,two]}=await f.group(a,[b],1);
  for(const purpose of ['voice','media']){
    const route=path(cid,one,true,true,purpose);
    for(const data of [{version:1},{version:4},{version:'2'},{version:2,extra:true},...(purpose==='voice'?[{version:3}]:[])])
      assert.equal((await f.call(route,data,a.cookie,400)).data.error,'invalid_request');
    const old=await f.ticket(a,cid,one,true,200,{},purpose);
    assert.deepEqual(Object.keys(old).sort(),['expiresIn','ticket']);
    const web={web:true,purpose,cookie:a.cookie,version:2};
    await f.connect(cid,one,old.ticket,{...web,status:401});
    await f.connect(cid,one,old.ticket,{...web,version:1,status:401});
    const issue=async()=>{const x=await f.ticket(a,cid,one,true,200,{},purpose,2);
      assert.deepEqual(Object.keys(x).sort(),['expiresIn','ticket','version']);assert.equal(x.version,2);
      assert.equal(x.expiresIn,15);return x.ticket;};
    const downgrade=await issue();
    await f.connect(cid,one,downgrade,{...web,version:1,status:401});
    await f.connect(cid,one,downgrade,{...web,status:401});
    const other=await issue();
    await f.connect(cid,one,other,{...web,cookie:b.cookie,status:401});
    await f.connect(cid,one,other,{...web,status:401});
    const target=await issue();
    await f.connect(cid,two,target,{...web,status:401});
    await f.connect(cid,one,target,{...web,status:401});
    const wrongTransport=await issue();
    await f.connect(cid,one,wrongTransport,{purpose,version:2,status:401});
    await f.connect(cid,one,wrongTransport,{...web,status:401});
    const expired=await issue();f.advance(16);
    await f.connect(cid,one,expired,{...web,status:401});
    const live=await issue();
    await f.connect(cid,one,live,{...web,headers:{Origin:'https://else.invalid'},status:403});
    const peer=await f.connect(cid,one,live,web);
    assert.equal(peer.ready.version,2);
    assert.equal(peer.ready.codec,purpose==='voice'?'pcmu16k40':'jpeg2');
    await f.connect(cid,one,live,{...web,status:401});
    peer.ws.close(1000);assert.equal((await peer.closed()).code,1000);
  }
});

const decodeMu=byte=>{
  const code=255-byte, sign=code&128?-1:1;
  return sign*((132+8*(code&15))*2**((code>>4)&7)-132);
};
const encodeMu=pcm=>{
  // Independent inverse-table nearest quantization for synthetic tones.
  let best=255,dist=Infinity;
  for(let b=0;b<256;b++){
    const next=Math.abs(decodeMu(b)-pcm);
    if(next<dist){best=b;dist=next;}
  }
  return best;
};
const tone=(hz,count,rate)=>Buffer.from(Array.from({length:count},(_,i)=>encodeMu(12000*Math.sin(2*Math.PI*hz*i/rate))));
const rms=bytes=>Math.sqrt(bytes.reduce((s,b)=>s+decodeMu(b)**2,0)/bytes.length);
const voiceFrame=(seq,samples)=>{
  const b=Buffer.alloc(5+samples.length);b[0]=1;b.writeUInt32BE(seq,1);samples.copy(b,5);return b;
};
async function voiceImage(dest,owner,seq,size){
  const packet=await dest.image();
  assert.equal(packet.length,17+size);assert.equal(packet[0],2);
  assert.equal(packet.readBigUInt64BE(1),BigInt(owner.ready.selfId));
  assert.equal(packet.readUInt32BE(9),owner.ready.selfStreamId);
  assert.equal(packet.readUInt32BE(13),seq);return packet.subarray(17);
}
test('mixed 16k/8k voice: byte-exact same-version, interpolation and high-band anti-alias, no wrong-sized frame',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('legacy_one'),b=await f.user('wide_two'),c=await f.user('wide_three'),d=await f.user('legacy_four');
  const {cid,voice:[one]}=await f.group(a,[b,c,d]);
  const A=await f.join(a,cid,one,false,1,'voice'),B=await f.join(b,cid,one,true,2,'voice'),
        C=await f.join(c,cid,one,false,2,'voice'),D=await f.join(d,cid,one,true,1,'voice');
  assert.equal(A.ready.codec,'pcmu8k40');assert.equal(B.ready.codec,'pcmu16k40');
  for(const sender of [A,B]){
    sender.send({type:'mic',enabled:true});
    await sender.read(m=>m.type==='roster'&&m.participants.some(p=>p.userId===sender.ready.selfId&&p.mic));
  }
  const low=tone(1000,640,16000),high=tone(6000,640,16000);
  B.ws.send(voiceFrame(0,low));
  const [l1,l2,l3]=await Promise.all([voiceImage(A,B,0,320),voiceImage(C,B,0,640),voiceImage(D,B,0,320)]);
  assert.deepEqual(l2,low);assert.deepEqual(l1,l3);assert(rms(l1.subarray(20,-20))>6000);
  B.ws.send(voiceFrame(1,high));
  const [h1,h2,h3]=await Promise.all([voiceImage(A,B,1,320),voiceImage(C,B,1,640),voiceImage(D,B,1,320)]);
  assert.deepEqual(h2,high);assert.deepEqual(h1,h3);
  assert(rms(h1.subarray(20,-20))<0.15*rms(l1.subarray(20,-20)),'6kHz must be attenuated before 8kHz decimation');
  const narrow=tone(1000,320,8000);A.ws.send(voiceFrame(0,narrow));
  const [up1,up2,unchanged]=await Promise.all([voiceImage(B,A,0,640),voiceImage(C,A,0,640),voiceImage(D,A,0,320)]);
  assert.deepEqual(unchanged,narrow);assert.deepEqual(up1,up2);
  assert.deepEqual(Buffer.from(up1.filter((_,i)=>i%2===0)),narrow);
  // A validly authenticated peer cannot smuggle framing of another version.
  A.ws.send(voiceFrame(1,low));assert.equal((await A.closed()).reason,'protocol');
  B.ws.send(voiceFrame(2,narrow));assert.equal((await B.closed()).reason,'protocol');
  await noImage(C,D);
});


test('media v2 profiles have explicit limits, old roster and payload isolation, consent and legacy compatibility',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('quality_owner'),b=await f.user('old_viewer'),c=await f.user('new_viewer');
  const {cid,voice:[one]}=await f.group(a,[b,c]);
  const A=await f.join(a,cid,one,true,2),B=await f.join(b,cid,one),C=await f.join(c,cid,one,false,2);
  assert.equal(A.ready.codec,'jpeg2');assert.equal(B.ready.codec,'jpeg1');
  const camera={type:'start',kind:'camera',width:48,height:32,fps:5,controlCapable:false};
  for(const invalid of [camera,{...camera,profile:'__proto__'},{...camera,profile:'legacy',fps:6},
      {...camera,profile:'screen'},{...camera,profile:'motion',fps:13},
      {...camera,profile:'motion',width:961,height:540}]){
    A.send(invalid);await A.read(m=>m.type==='error'&&m.code==='invalid_request');
  }
  B.send({...camera,profile:'motion'});await B.read(m=>m.type==='error'&&m.code==='invalid_request');
  const source={type:'start',kind:'screen',width:48,height:32,fps:8,controlCapable:true,profile:'screen'};
  A.send({...source,width:1281,height:720});await A.read(m=>m.type==='error'&&m.code==='invalid_request');
  A.send({...source,width:1280,height:721});await A.read(m=>m.type==='error'&&m.code==='invalid_request');
  A.send(source);const started=await beginAck(A);const id=started.streamId;
  assert.equal(started.profile,'screen');assert.equal(started.fps,8);
  const visible=await C.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===id));
  assert.equal(visible.streams.find(s=>s.streamId===id).profile,'screen');
  B.send({type:'watch',streamId:id,enabled:true});
  await B.read(m=>m.type==='error'&&m.code==='not_found');
  B.send({type:'control.request',streamId:id});
  await B.read(m=>m.type==='error'&&m.code==='not_found');
  assert(B.events.filter(m=>m.type==='roster').every(m=>m.streams.every(s=>s.streamId!==id)));
  await watch(C,id);A.frame(id,0);imageMatches(await C.image(),A,id,0);await noImage(B);
  const grant=await ask(C,A,id);
  C.send({type:'input',streamId:id,grantId:grant.grantId,seq:0,x:123,y:456});
  await A.read(m=>m.type==='input'&&m.controllerId===C.ready.selfId&&m.x===123&&m.y===456);
  A.send({type:'stop',streamId:id});await A.read(m=>m.type==='stopped'&&m.streamId===id);
  await C.read(m=>m.type==='control.revoked'&&m.grantId===grant.grantId);
  C.send({type:'input',streamId:id,grantId:grant.grantId,seq:1,x:100,y:200});
  await noEvent(A,m=>m.type==='input'&&m.seq===1);
  // An explicit legacy profile is visible and byte-compatible in both
  // generations; the old client must never see the extra profile field.
  A.send({...camera,profile:'legacy'});const legacy=await beginAck(A);
  assert.equal(legacy.profile,'legacy');
  const bRow=(await B.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===legacy.streamId))).streams.find(s=>s.streamId===legacy.streamId);
  const cRow=(await C.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===legacy.streamId))).streams.find(s=>s.streamId===legacy.streamId);
  assert(!Object.hasOwn(bRow,'profile'));assert.equal(cRow.profile,'legacy');
  assert.deepEqual({...bRow,profile:'legacy'},cRow);
  await watch(B,legacy.streamId);await watch(C,legacy.streamId);
  A.frame(legacy.streamId,0);
  imageMatches(await B.image(),A,legacy.streamId,0);imageMatches(await C.image(),A,legacy.streamId,0);
  // v2 transport cannot bypass the chosen legacy stream's frame cap.
  A.frame(legacy.streamId,1,Buffer.alloc(49153));
  assert.deepEqual(await A.closed(),{code:1009,reason:'protocol'});
  await noImage(B,C);
  // A source published by an unmodified v1 client is represented as
  // legacy in the v2 roster without altering the old started response.
  B.send(camera);const old=await beginAck(B);assert(!Object.hasOwn(old,'profile'));
  const oldRow=(await C.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===old.streamId))).streams.find(s=>s.streamId===old.streamId);
  assert.equal(oldRow.profile,'legacy');
  await watch(C,old.streamId);B.frame(old.streamId,0);imageMatches(await C.image(),B,old.streamId,0);
  await f.call('/api/logout',{},b.cookie);
  assert.deepEqual(await B.closed(),{code:1008,reason:'session'});
  await C.read(m=>m.type==='roster'&&m.streams.length===0);
});


// Synthetic consent and typed events only. No operating-system input,
// real screen/camera, recording or live account is used in these tests.
const deskStart={type:'start',kind:'screen',width:48,height:32,fps:5,controlCapable:true,profile:'legacy',desktopCapable:true};
const desktopPacket=(streamId,grantId,seq,event)=>({type:'desktop.input',streamId,grantId,seq,event});
const move=(x=123,y=456)=>({type:'move',x,y});
async function desktopRequest(viewer,owner,streamId){
  viewer.send({type:'desktop.request',streamId});
  const pending=await viewer.read(m=>m.type==='desktop.pending'&&m.streamId===streamId);
  const request=await owner.read(m=>m.type==='desktop.request'&&m.requestId===pending.requestId);
  assert.equal(request.requesterId,viewer.ready.selfId);
  assert.equal(typeof request.requesterName,'string');
  return request;
}
async function desktopApprove(viewer,owner,request){
  const {streamId,requestId}=request;
  owner.send({type:'desktop.answer',streamId,requestId,allow:true});
  const grant=await viewer.read(m=>m.type==='desktop.granted'&&m.requestId===requestId);
  const other=await owner.read(m=>m.type==='desktop.granted'&&m.requestId===requestId);
  assert.deepEqual(grant,other);assert.equal(grant.expiresIn,60);
  return grant;
}
async function desktopArm(viewer,owner,grant){
  owner.send({type:'desktop.arm',streamId:grant.streamId,grantId:grant.grantId});
  const armed=await viewer.read(m=>m.type==='desktop.armed'&&m.grantId===grant.grantId);
  const other=await owner.read(m=>m.type==='desktop.armed'&&m.grantId===grant.grantId);
  assert.deepEqual(armed,other);assert(armed.expiresIn>=1&&armed.expiresIn<=60);
  return armed;
}
async function desktopGrant(viewer,owner,streamId){
  const req=await desktopRequest(viewer,owner,streamId);
  return desktopApprove(viewer,owner,req);
}
const expectError=async(peer,code)=>peer.read(m=>m.type==='error'&&m.code===code);
const deskControl=m=>m.type==='desktop.input';

test('v3 ticket version and authenticated session scope; native explicit screen capability only; no old roster fields',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('local_host'),b=await f.user('web_viewer'),c=await f.user('old_viewer');
  const {cid,voice:[one,two]}=await f.group(a,[b,c],1);
  const issue=async(account,web)=> {
    const grant=await f.ticket(account,cid,one,web,200,{},'media',3);
    assert.deepEqual(Object.keys(grant).sort(),['expiresIn','ticket','version']);assert.equal(grant.version,3);
    return grant.ticket;
  };
  const wrong=await issue(a,false);
  await f.connect(cid,one,wrong,{version:2,status:401});
  await f.connect(cid,one,wrong,{version:3,status:401});
  const old=(await f.ticket(a,cid,one,false,200,{},'media',2)).ticket;
  await f.connect(cid,one,old,{version:3,status:401});
  await f.connect(cid,one,old,{version:2,status:401});
  const other=await f.call('/api/login',b.credentials);
  const wrongSession=await issue(b,true);
  await f.connect(cid,one,wrongSession,{version:3,web:true,cookie:other.cookie,status:401});
  await f.connect(cid,one,wrongSession,{version:3,web:true,cookie:b.cookie,status:401});
  const wrongRoom=await issue(b,true);
  await f.connect(cid,two,wrongRoom,{version:3,web:true,cookie:b.cookie,status:401});
  await f.connect(cid,one,wrongRoom,{version:3,web:true,cookie:b.cookie,status:401});
  const nativeTicket=await issue(a,false);
  await f.connect(cid,one,nativeTicket,{version:3,web:true,cookie:a.cookie,status:401});
  await f.connect(cid,one,nativeTicket,{version:3,status:401});
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3),C=await f.join(c,cid,one,false,2);
  assert.equal(A.ready.codec,'jpeg2');assert.equal(B.ready.codec,'jpeg2');
  B.send(deskStart);await expectError(B,'invalid_request'); // browser cannot advertise native assistance
  for(const invalid of [{...deskStart,kind:'camera',controlCapable:false},{...deskStart,controlCapable:false},{...deskStart,desktopCapable:'true'}]){
    A.send(invalid);await expectError(A,'invalid_request');
  }
  A.send({...deskStart,desktopCapable:false});const first=await beginAck(A);
  assert.equal(first.desktopCapable,false);
  await watch(B,first.streamId);B.send({type:'desktop.request',streamId:first.streamId});await expectError(B,'not_granted');
  A.send({type:'stop',streamId:first.streamId});await A.read(m=>m.type==='stopped'&&m.streamId===first.streamId);
  A.send(deskStart);const started=await beginAck(A);assert.equal(started.desktopCapable,true);
  const sid=started.streamId;
  const newRow=(await B.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===sid))).streams.find(s=>s.streamId===sid);
  const oldRow=(await C.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===sid))).streams.find(s=>s.streamId===sid);
  assert.equal(newRow.desktopCapable,true);assert.equal(newRow.desktopControllerId,0);assert.equal(newRow.desktopArmed,false);
  assert(!Object.hasOwn(oldRow,'desktopCapable')&&!Object.hasOwn(oldRow,'desktopControllerId')&&!Object.hasOwn(oldRow,'desktopArmed'));
  C.send({type:'desktop.request',streamId:sid});await expectError(C,'invalid_request');
  B.send({type:'desktop.request',streamId:sid});await expectError(B,'not_granted');
  await watch(B,sid);A.frame(sid,0);imageMatches(await B.image(),A,sid,0);
  await noEvent(A,m=>m.type==='desktop.request'); // watching never requests control
});


test('desktop consent and local arm, exact sender/mode/stream/sequence and typed bounded events',{timeout:35000},async t=>{
  const f=await start(t),a=await f.user('consent_host'),b=await f.user('named_viewer'),c=await f.user('other_peer'),d=await f.user('legacy_two');
  const {cid,voice:[one]}=await f.group(a,[b,c,d]);
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3),
        C=await f.join(c,cid,one,false,3),D=await f.join(d,cid,one,false,2);
  A.send(deskStart);const {streamId:sid}=await beginAck(A);
  await watch(B,sid);await watch(C,sid);await watch(D,sid);

  // The existing named pointer permission cannot authorize operating-system
  // events, even when controller/stream/grant IDs otherwise match.
  const pointer=await ask(B,A,sid);
  B.send(desktopPacket(sid,pointer.grantId,0,move()));await noEvent(A,deskControl);
  B.send({type:'desktop.request',streamId:sid});await expectError(B,'media_busy');
  B.send({type:'input',streamId:sid,grantId:pointer.grantId,seq:0,x:1,y:2});
  await A.read(m=>m.type==='input'&&m.grantId===pointer.grantId);
  B.send({type:'desktop.revoke',streamId:sid,grantId:pointer.grantId});await expectError(B,'not_granted');
  B.send({type:'control.revoke',streamId:sid,grantId:pointer.grantId});
  await A.read(m=>m.type==='control.revoked'&&m.grantId===pointer.grantId);

  const req=await desktopRequest(B,A,sid);
  C.send({type:'desktop.request',streamId:sid});await expectError(C,'media_busy');
  B.send({type:'desktop.request',streamId:sid});await expectError(B,'media_busy');
  D.send({type:'control.request',streamId:sid});await expectError(D,'media_busy');
  C.send({type:'desktop.answer',streamId:sid,requestId:req.requestId,allow:true});await expectError(C,'not_granted');
  A.send({type:'control.answer',streamId:sid,requestId:req.requestId,allow:true});await expectError(A,'not_granted');
  const grant=await desktopApprove(B,A,req);
  assert.notEqual(grant.grantId,pointer.grantId);
  const unarmed=(await B.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===sid&&s.desktopControllerId===B.ready.selfId))).streams.find(s=>s.streamId===sid);
  assert.equal(unarmed.desktopArmed,false);assert.equal(unarmed.controllerId,0);
  B.send(desktopPacket(sid,grant.grantId,1,move()));await noEvent(A,deskControl);
  B.send({type:'desktop.arm',streamId:sid,grantId:grant.grantId});await expectError(B,'not_granted');
  A.send({type:'desktop.arm',streamId:sid,grantId:grant.grantId+1});await expectError(A,'not_granted');
  const armed=await desktopArm(B,A,grant);
  assert(armed.expiresIn<=60);
  A.send({type:'desktop.arm',streamId:sid,grantId:grant.grantId});await expectError(A,'not_granted'); // no renewal
  const armedRow=(await C.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===sid&&s.desktopArmed===true))).streams.find(s=>s.streamId===sid);
  assert.equal(armedRow.desktopControllerId,B.ready.selfId);assert.equal(armedRow.controllerId,0);
  assert(!D.events.some(m=>m.type.startsWith('desktop.')));
  assert(D.events.filter(m=>m.type==='roster').every(m=>m.streams.every(s=>!Object.hasOwn(s,'desktopControllerId'))));

  // Replay of a pre-arm sequence, forged controller, wrong stream and wrong
  // mode are invisible to the owner. A new sequence is forwarded exactly.
  B.send(desktopPacket(sid,grant.grantId,1,move()));C.send(desktopPacket(sid,grant.grantId,100,move()));
  B.send(desktopPacket(sid+1,grant.grantId,2,move()));
  B.send({type:'input',streamId:sid,grantId:grant.grantId,seq:2,x:1,y:2});
  await noEvent(A,m=>deskControl(m)||m.type==='input');
  for(const [seq,event] of [
    [2,move(0,65535)],[3,{type:'click',x:50,y:100,button:'left'}],
    [4,{type:'click',x:65535,y:0,button:'right'}],[5,{type:'scroll',x:10,y:20,delta:-3}],
    [6,{type:'text',text:'\u00e9'}],[7,{type:'text',text:'\u{1f600}'}],[8,{type:'key',key:'ArrowLeft'}],
  ]){
    const packet=desktopPacket(sid,grant.grantId,seq,event);
    B.send(packet);
    assert.deepEqual(await A.read(m=>m.type==='desktop.input'&&m.seq===seq),{...packet,controllerId:B.ready.selfId});
    await delay(60);
  }
  B.send(desktopPacket(sid,grant.grantId,8,{type:'key',key:'Enter'}));await noEvent(A,deskControl);
  B.send({type:'control.revoke',streamId:sid,grantId:grant.grantId});await expectError(B,'not_granted');

  // Reject anything outside the tiny typed event language, including
  // duplicate JSON keys/escapes, control code points, scripts or chords.
  const invalid=[
    {type:'move',x:-1,y:0},{type:'move',x:0.5,y:0},{type:'move',x:0,y:65536},
    {type:'click',x:0,y:0,button:'middle'}, {type:'scroll',x:0,y:0,delta:0},
    {type:'scroll',x:0,y:0,delta:4},{type:'key',key:'Alt+Tab'},{type:'key',key:'Meta'},
    {type:'text',text:'ab'},{type:'text',text:'a\n'},{type:'text',text:'\u200d'},
    {type:'text',text:'\u0000'},{type:'text',text:'\ud800'},{type:'text',text:'\ue000'},
    {type:'text',text:'\u2028'},{type:'drag',x:0,y:0,toX:1,toY:1},
    {type:'move',x:0,y:0,extra:true},{type:'exec',command:'synthetic'},
  ];
  for(let i=0;i<invalid.length;i++){
    B.send(desktopPacket(sid,grant.grantId,20+i,invalid[i]));await expectError(B,'invalid_request');await delay(40);
  }
  const duplicate=JSON.stringify(desktopPacket(sid,grant.grantId,60,move())).replace('"x":123','"x":123,"\\u0078":124');
  B.ws.send(duplicate);await expectError(B,'invalid_request');
  await noEvent(A,deskControl);
  // Positive valid event after malformed packets proves no silent widening;
  // a stale earlier grant or sequence still has no effect.
  B.send(desktopPacket(sid,grant.grantId,61,move(12,34)));
  assert.equal((await A.read(m=>deskControl(m)&&m.seq===61)).event.x,12);
  B.send({type:'desktop.revoke',streamId:sid,grantId:grant.grantId});
  assert.equal((await A.read(m=>m.type==='desktop.revoked'&&m.grantId===grant.grantId)).reason,'controller');
  B.send(desktopPacket(sid,grant.grantId,62,move()));
  await noEvent(A,deskControl);
  const after=(await B.read(m=>m.type==='roster'&&m.streams.some(s=>s.streamId===sid&&s.desktopControllerId===0))).streams.find(s=>s.streamId===sid);
  assert.equal(after.desktopArmed,false);
});


test('desktop requests, unarmed grant and armed grant expire separately; no stale arm, renewal, cross-room or unwatch replay',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('expiry_host'),b=await f.user('expiry_viewer'),c=await f.user('other_room');
  const {cid,voice:[one,two]}=await f.group(a,[b,c],1);
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3),C=await f.join(c,cid,two,false,3);
  A.send(deskStart);const {streamId:sid}=await beginAck(A);await watch(B,sid);
  C.send({type:'desktop.request',streamId:sid});await expectError(C,'not_found');
  C.send(desktopPacket(sid,1,0,move()));await noEvent(A,deskControl);
  const pending=await desktopRequest(B,A,sid);
  f.advance(16);
  assert.equal((await B.read(m=>m.type==='desktop.denied'&&m.requestId===pending.requestId)).reason,'expired');
  await A.read(m=>m.type==='desktop.denied'&&m.requestId===pending.requestId);
  A.send({type:'desktop.answer',streamId:sid,requestId:pending.requestId,allow:true});await expectError(A,'not_granted');
  const unarmed=await desktopGrant(B,A,sid);
  f.advance(13);
  assert.equal((await B.read(m=>m.type==='desktop.revoked'&&m.grantId===unarmed.grantId)).reason,'unarmed');
  A.send({type:'desktop.arm',streamId:sid,grantId:unarmed.grantId});await expectError(A,'not_granted');
  const armed=await desktopGrant(B,A,sid);await desktopArm(B,A,armed);
  assert.notEqual(armed.grantId,unarmed.grantId);
  C.send(desktopPacket(sid,armed.grantId,0,move()));await noEvent(A,deskControl);
  f.advance(61);
  B.send(desktopPacket(sid,armed.grantId,0,move()));
  assert.equal((await B.read(m=>m.type==='desktop.revoked'&&m.grantId===armed.grantId)).reason,'expired');
  await noEvent(A,deskControl);
  const fresh=await desktopGrant(B,A,sid);await desktopArm(B,A,fresh);
  await watch(B,sid,false);
  assert.equal((await B.read(m=>m.type==='desktop.revoked'&&m.grantId===fresh.grantId)).reason,'unwatch');
  await watch(B,sid);
  B.send(desktopPacket(sid,fresh.grantId,10,move()));await noEvent(A,deskControl);
  // A fresh explicit request may be declined; no implicit regrant after expiry.
  const decline=await desktopRequest(B,A,sid);
  A.send({type:'desktop.answer',streamId:sid,requestId:decline.requestId,allow:false});
  assert.equal((await B.read(m=>m.type==='desktop.denied'&&m.requestId===decline.requestId)).reason,'declined');
});

test('desktop scope revokes synchronously on source stop, exact session replacement, member loss and owner logout',{timeout:30000},async t=>{
  const f=await start(t),a=await f.user('revoke_host'),b=await f.user('revoke_viewer'),c=await f.user('new_viewer');
  const {cid,voice:[one]}=await f.group(a,[b,c]);
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3),C=await f.join(c,cid,one,true,3);
  A.send(deskStart);const first=(await beginAck(A)).streamId;await watch(B,first);
  const g1=await desktopGrant(B,A,first);await desktopArm(B,A,g1);
  A.send({type:'stop',streamId:first});
  assert.equal((await B.read(m=>m.type==='desktop.revoked'&&m.grantId===g1.grantId)).reason,'stopped');
  await A.read(m=>m.type==='stopped'&&m.streamId===first);
  A.send(deskStart);const sid=(await beginAck(A)).streamId;assert.notEqual(sid,first);
  await watch(B,sid);B.send(desktopPacket(sid,g1.grantId,1,move()));await noEvent(A,deskControl);
  const g2=await desktopGrant(B,A,sid);await desktopArm(B,A,g2);
  await f.call('/api/logout',{},b.cookie);
  assert.deepEqual(await B.closed(),{code:1008,reason:'session'});
  assert.equal((await A.read(m=>m.type==='desktop.revoked'&&m.grantId===g2.grantId)).reason,'access');
  const newB=await f.call('/api/login',b.credentials);
  const B2=await f.join(newB,cid,one,true,3);assert.equal(B2.ready.selfId,B.ready.selfId);
  await watch(B2,sid);B2.send(desktopPacket(sid,g2.grantId,2,move()));await noEvent(A,deskControl);
  const g3=await desktopGrant(B2,A,sid);await desktopArm(B2,A,g3);
  await f.act(a,'member.remove',{communityId:cid,userId:B.ready.selfId});
  assert.deepEqual(await B2.closed(),{code:1008,reason:'not_found'});
  assert.equal((await A.read(m=>m.type==='desktop.revoked'&&m.grantId===g3.grantId)).reason,'access');
  await watch(C,sid);C.send(desktopPacket(sid,g3.grantId,3,move()));await noEvent(A,deskControl);
  await delay(500);
  const g4=await desktopGrant(C,A,sid);await desktopArm(C,A,g4);
  await f.call('/api/logout',{},a.cookie);
  assert.deepEqual(await A.closed(),{code:1008,reason:'session'});
  assert.equal((await C.read(m=>m.type==='desktop.revoked'&&m.grantId===g4.grantId)).reason,'access');
  await C.read(m=>m.type==='roster'&&m.streams.length===0);
});


test('desktop discrete action budget revokes instead of queueing or replaying',{timeout:25000},async t=>{
  const f=await start(t),a=await f.user('rate_host'),b=await f.user('rate_controller');
  const {cid,voice:[one]}=await f.group(a,[b]);
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3);
  A.send(deskStart);const {streamId:sid}=await beginAck(A);await watch(B,sid);
  const grant=await desktopGrant(B,A,sid);await desktopArm(B,A,grant);
  // Pace by actual receipt, not a socket flood: the discrete action bucket
  // itself must revoke the grant, even with a fast responsive owner.
  let delivered=0,revoked;
  for(let seq=0;seq<16&&!revoked;seq++){
    B.send(desktopPacket(sid,grant.grantId,seq,{type:'click',x:5,y:6,button:'left'}));
    const result=await wait(()=>{
      const j=B.events.findIndex(m=>m.type==='desktop.revoked'&&m.grantId===grant.grantId);
      if(j>=0)return {revoked:B.events.splice(j,1)[0]};
      const i=A.events.findIndex(m=>deskControl(m)&&m.seq===seq);
      if(i>=0)return {input:A.events.splice(i,1)[0]};
    },'Discrete event or revoke missing');
    if(result.revoked)revoked=result.revoked;else delivered++;
  }
  assert(revoked&&revoked.reason==='limited','action rate budget must revoke');
  assert(delivered<=8,'too many discrete actions in immediate burst');
  B.send(desktopPacket(sid,grant.grantId,100,move()));await noEvent(A,m=>deskControl(m)&&m.seq===100);
  await delay(250);
  assert(!A.events.some(m=>deskControl(m)&&m.seq===100),'late desktop replay');
});

test('desktop hard input flood fails closed, owner disconnect or revoke, no further forwarding',{timeout:25000},async t=>{
  const f=await start(t),a=await f.user('flood_host'),b=await f.user('flood_controller'),c=await f.user('other_watcher');
  const {cid,voice:[one]}=await f.group(a,[b,c]);
  const A=await f.join(a,cid,one,false,3),B=await f.join(b,cid,one,true,3),C=await f.join(c,cid,one,true,3);
  A.send(deskStart);const {streamId:sid}=await beginAck(A);
  await watch(B,sid);await watch(C,sid);
  const grant=await desktopGrant(B,A,sid);await desktopArm(B,A,grant);
  for(let seq=0;seq<40;seq++)B.send(desktopPacket(sid,grant.grantId,seq,move(seq,seq)));
  assert.deepEqual(await B.closed(),{code:1008,reason:'limited'});
  // In-flight transport bytes cannot be recalled. The server invalidates
  // routing first, and may terminate a backlogged host rather than enqueue
  // a revoke behind stale input. Either outcome clears local permission.
  const cleared=await wait(()=>A.events.find(m=>m.type==='desktop.revoked'&&m.grantId===grant.grantId)||
    (A.ws.readyState===WebSocket.CLOSED?{closed:true}:undefined),'Owner did not fail closed');
  assert(cleared.closed||cleared.reason==='limited');
  const count=A.events.filter(deskControl).length;
  assert(count<=16);
  C.send(desktopPacket(sid,grant.grantId,123,move()));
  await delay(200);assert.equal(A.events.filter(deskControl).length,count);
  assert.equal(f.store.db.prepare("SELECT count(*) n FROM sqlite_master WHERE name LIKE '%desktop%' OR name LIKE '%assist%'").get().n,0);
});

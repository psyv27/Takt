// Mixed browser-style and native voice admission, isolated loopback only.
// Node ws models the browser's exact handshake headers; the separate Chromium
// smoke exercises the real browser API, capture/render stack and UI.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { createRequire } from 'node:module';
import { once } from 'node:events';
import { request } from 'node:https';
import { setTimeout as delay } from 'node:timers/promises';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

const {WebSocket} = createRequire(new URL('../accounts/package.json', import.meta.url))('ws');
const protocol = 'takt.voice.pcmu.v1';
const offer = t => 'takt.voice.ticket.' + t;

async function eventually(check,label,timeout=4000) {
  const end=performance.now()+timeout;
  for (;;) {
    const found=check();
    if(found)return found;
    assert.ok(performance.now()<end,'timed out: '+label);
    await delay(10);
  }
}
function frame(seq,fill) {
  const packet=Buffer.alloc(325,fill);
  packet[0]=1;
  packet.writeUInt32BE(seq,1);
  return packet;
}
class Peer {
  constructor(socket) {
    this.socket=socket; this.controls=[]; this.frames=[]; this.closed=false;
    socket.on('error',()=>{}); // no request/credential contents in diagnostic output
    socket.on('close',(code,reason)=>{this.closed={code,reason:reason.toString()};});
    socket.on('message',(data,binary)=>{
      if(binary){this.frames.push(Buffer.from(data));return;}
      const body=JSON.parse(data.toString());
      if(body.type==='ping')socket.send(JSON.stringify({type:'pong',n:body.n}));
      else this.controls.push(body);
    });
  }
  async ready(cid,chid,id) {
    const msg=await eventually(()=>this.controls.find(x=>x.type==='ready'),'ready');
    assert.equal(this.socket.protocol,protocol,'only canonical protocol is echoed');
    assert.deepEqual({
      version:msg.version,codec:msg.codec,communityId:msg.communityId,channelId:msg.channelId,selfId:msg.selfId,
    },{version:1,codec:'pcmu8k40',communityId:cid,channelId:chid,selfId:id});
    assert.equal(msg.participants.find(x=>x.userId===id)?.mic,false,'join starts muted');
    this.id=id;this.stream=msg.selfStreamId;
    assert.ok(Number.isInteger(this.stream)&&this.stream>0);
    return this;
  }
  roster(check) {
    return eventually(()=>this.controls.find(x=>x.type==='roster'&&check(x.participants)), 'canonical roster');
  }
  mic(enabled) {this.socket.send(JSON.stringify({type:'mic',enabled}));}
  send(seq,fill) {this.socket.send(frame(seq,fill));}
  async receive(other,seq,fill) {
    const data=await eventually(()=>this.frames.find(b=>b.length===337&&b[0]===2&&
      b.readBigUInt64BE(1)===BigInt(other.id)&&b.readUInt32BE(9)===other.stream&&b.readUInt32BE(13)===seq),'mixed voice frame');
    assert.deepEqual(data.subarray(17),Buffer.alloc(320,fill));
  }
}

test('browser and native voice share one authenticated room; admission is transport and session bound',
  {timeout:60000},async()=>{
    const tls=testCertificate(),store=openAccounts(':memory:');
    const sockets=new Set();
    const credential=name=>({username:name,password:randomBytes(24).toString('base64url')});
    let server,origin;
    const makePath=(group,channel)=>'/api/communities/'+group+'/channels/'+channel;
    async function json(path,{cookie,body,headers={},status=200}={}) {
      const post=body!==undefined;
      const req=request(origin+path,{ca:tls.cert,rejectUnauthorized:true,agent:false,method:post?'POST':'GET',
        timeout:5000,headers:{...(cookie?{Cookie:cookie}:{}),...(post?{
          Origin:origin,'X-Takt':'1','Content-Type':'application/json'}:{}),...headers}});
      req.on('timeout',()=>req.destroy(new Error('mixed fixture HTTPS timeout')));
      const received=once(req,'response');
      req.end(post?JSON.stringify(body):undefined);
      const [res]=await received;
      const chunks=[];for await(const chunk of res)chunks.push(chunk);
      const result=JSON.parse(Buffer.concat(chunks));
      assert.equal(res.statusCode,status,path+' '+(result.error??'ok'));
      assert.equal(res.headers['cache-control'],'no-store');
      return {value:result,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
    }
    const act=async(cookie,action,params)=>(await json('/api/action',{cookie,body:{action,...params}})).value;
    const auth=(body,create=true)=>json(create?'/api/register':'/api/login',{body});
    async function ticket(user,path,mode,status=200,headers={}) {
      const {value}=await json(path+(mode==='web'?'/voice-web-ticket':'/voice-ticket'),
        {cookie:user?.cookie,body:{},status,headers});
      if(status!==200)return value;
      assert.deepEqual(Object.keys(value).sort(),['expiresIn','ticket']);
      assert.equal(value.expiresIn,15);assert.match(value.ticket,/^[A-Za-z0-9_-]{43}$/);
      return value.ticket;
    }
    function socket(path,mode,t,cookie,overrides={},protocols) {
      const web=mode==='web';
      const url=origin.replace('https:','wss:')+path+(web?'/voice-web':'/voice');
      assert.ok(!url.includes(t),'no token in URL');
      const ws=new WebSocket(url,protocols||(web?[protocol,offer(t)]:protocol),
        {ca:tls.cert,rejectUnauthorized:true,followRedirects:false,perMessageDeflate:false,
          handshakeTimeout:5000,maxPayload:4096,headers: web?{Origin:origin,'Sec-Fetch-Site':'same-origin',
            ...(cookie?{Cookie:cookie}:{}),...overrides}:{Origin:origin,'X-Takt':'1',Authorization:'TaktVoice '+t,...overrides}});
      sockets.add(ws);ws.once('close',()=>sockets.delete(ws));
      return ws;
    }
    async function reject(path,mode,t,cookie,status,overrides={},protocols) {
      const ws=socket(path,mode,t,cookie,overrides,protocols);
      const outcome=await new Promise((resolve,reject)=>{
        const timer=setTimeout(()=>{ws.terminate();reject(new Error('mixed rejected upgrade timeout'));},5000);
        const finish=f=>{clearTimeout(timer);f();};
        ws.once('open',()=>finish(()=>{ws.terminate();reject(new Error('disallowed upgrade accepted'));}));
        ws.on('error',()=>finish(()=>reject(new Error('upgrade did not return HTTP error'))));
        ws.once('unexpected-response',(_req,res)=>{
          const code=res.statusCode;res.resume();finish(()=>resolve(code));ws.terminate();
        });
      });
      assert.equal(outcome,status,'rejected upgrade status');
    }
    try{
      await store.initialize(credential('mixed_owner'));
      server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
      server.listen(0,'127.0.0.1');await once(server,'listening');
      origin='https://127.0.0.1:'+server.address().port;
      const bLogin=credential('mixed_browser_one');
      const a=await auth(credential('mixed_native'));
      const b=await auth(bLogin),bOtherSession=await auth(bLogin,false);
      const c=await auth(credential('mixed_browser_two'));
      const {communityId:group}=await act(a.cookie,'community.create',{name:'Mixed synthetic room'});
      for(const user of [b,c]){
        const {code}=await act(a.cookie,'invite.create',{communityId:group});
        await act(user.cookie,'invite.accept',{code});
      }
      const detail=(await json('/api/communities/'+group,{cookie:a.cookie})).value;
      const voice=detail.channels.find(x=>x.kind==='voice').id,textChannel=detail.channels.find(x=>x.kind==='text').id;
      const path=makePath(group,voice);
      await ticket(undefined,path,'web',401);
      await ticket(b,makePath(group,textChannel),'web',404);
      await ticket(c,path,'web',403,{Origin:'https://other.invalid'});

      const sessionBound=await ticket(b,path,'web');
      await reject(path,'web',sessionBound,bOtherSession.cookie,401);
      await reject(path,'web',sessionBound,b.cookie,401);
      const dup=await ticket(b,path,'web');
      await reject(path,'web',dup,b.cookie+'; '+b.cookie,401);
      const nativeOnly=await ticket(b,path,'native');
      await reject(path,'web',nativeOnly,b.cookie,401);
      await reject(path,'native',nativeOnly,null,401);
      const webOnly=await ticket(a,path,'web');
      await reject(path,'native',webOnly,null,401);
      await reject(path,'web',webOnly,a.cookie,401);
      const malformed=await ticket(c,path,'web');
      await reject(path,'web',malformed,c.cookie,400,{},[offer(malformed),protocol]);
      await reject(path,'web',malformed,c.cookie,401);

      const ta=await ticket(a,path,'native'),tb=await ticket(b,path,'web'),tc=await ticket(c,path,'web');
      await reject(path,'web',tc,c.cookie,403,{Origin:'https://other.invalid'});
      // A wrong-origin attempt cannot burn another site's legitimate ticket.
      const pa=await new Peer(socket(path,'native',ta)).ready(group,voice,a.value.user.id);
      const pb=await new Peer(socket(path,'web',tb,b.cookie)).ready(group,voice,b.value.user.id);
      const pc=await new Peer(socket(path,'web',tc,c.cookie)).ready(group,voice,c.value.user.id);
      assert.equal(new Set([pa.stream,pb.stream,pc.stream]).size,3);
      await Promise.all([pa.roster(rows=>rows.length===3),pb.roster(rows=>rows.length===3)]);
      await reject(path,'web',tb,b.cookie,401);
      for(const talker of [pa,pb]){
        talker.mic(true);
        await Promise.all([pa,pb,pc].map(p=>p.roster(rows=>rows.some(x=>x.userId===talker.id&&x.mic))));
      }
      pa.send(0,0x88);pb.send(0,0x44);
      await Promise.all([pa.receive(pb,0,0x44),pb.receive(pa,0,0x88),pc.receive(pa,0,0x88),pc.receive(pb,0,0x44)]);
      assert.ok(!pa.frames.some(x=>x.readBigUInt64BE(1)===BigInt(pa.id)));
      assert.ok(!pb.frames.some(x=>x.readBigUInt64BE(1)===BigInt(pb.id)));
      const before=[pa.frames.length,pb.frames.length];pc.send(0,0x55);await delay(100);
      assert.deepEqual([pa.frames.length,pb.frames.length],before,'muted browser packets never forwarded');

      const body='Synthetic text during mixed native/browser voice';
      const sent=(await act(b.cookie,'message.send',{communityId:group,channelId:textChannel,text:body,
        clientNonce:randomBytes(16).toString('hex')})).message;
      assert.equal(sent.text,body);
      const history=(await json(makePath(group,textChannel)+'/messages',{cookie:c.cookie})).value;
      assert.ok(history.messages.some(m=>m.id===sent.id&&m.text===body));
      pa.send(1,0x77);await pc.receive(pa,1,0x77);
      await act(a.cookie,'member.remove',{communityId:group,userId:b.value.user.id});
      await eventually(()=>pb.closed,'browser membership revocation');
      await pc.roster(rows=>!rows.some(x=>x.userId===pb.id));
      const removedCount=pb.frames.length;
      pa.send(2,0x66);await pc.receive(pa,2,0x66);await delay(100);
      assert.equal(pb.frames.length,removedCount);
      await json('/api/logout',{cookie:c.cookie,body:{}});
      await eventually(()=>pc.closed,'browser logout revocation');
      await pa.roster(rows=>rows.length===1);
    }finally{
      for(const ws of sockets)ws.terminate();
      if(server)await new Promise(resolve=>{server.close(resolve);server.closeAllConnections();});
      store.close();
    }
  });

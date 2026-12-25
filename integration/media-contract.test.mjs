// Independent mixed native/browser visual-media acceptance over trusted loopback.
// All pictures are a generated 48x32 color pattern; no camera, user screen,
// actual remote input, production account or persistent database is involved.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {createRequire} from 'node:module';
import {once} from 'node:events';
import {request} from 'node:https';
import {setTimeout as delay} from 'node:timers/promises';
import {accountServer, openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

const {WebSocket}=createRequire(new URL('../accounts/package.json',import.meta.url))('ws');
const JPEG=Buffer.from('/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAoHBwgHBgoICAgLCgoLDhgQDg0NDh0VFhEYIx8lJCIfIiEmKzcvJik0KSEiMEExNDk7Pj4+JS5ESUM8SDc9Pjv/2wBDAQoLCw4NDhwQEBw7KCIoOzs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozv/wAARCAAgADADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDyyKy9quRWXtWpFZe1XIrL2qI1DnoYwyorL2q5FZe1asVl7VbisvauiNQ92hjDLisvarkVl7VqRWXtVyKy9q6Y1D3aGMMSKy9quRWXtWrFZe1W4rL2r5+NQ/F6GM8zLisvarkVl7VqRWXtVyKy9q6Y1D3aGM8zKisvarkVl7VqxWXtVuKy9q6I1D3aGM8z/9k=','base64');
const WIDTH=48,HEIGHT=32,FPS=2;
const mp='takt.media.jpeg.v1',vp='takt.voice.pcmu.v1';
const pathFor=(cid,chid)=>'/api/communities/'+cid+'/channels/'+chid;
async function eventually(fn,label,timeout=4000){
  const end=performance.now()+timeout;
  for(;;){const value=fn();if(value)return value;assert.ok(performance.now()<end,'timeout: '+label);await delay(10);}
}
class Peer {
  constructor(ws){
    this.ws=ws;this.controls=[];this.frames=[];this.closed=null;
    ws.on('error',()=>{});
    ws.on('close',(code,reason)=>{this.closed={code,reason:reason.toString()};});
    ws.on('message',(data,binary)=>{
      if(binary){this.frames.push(Buffer.from(data));return;}
      const m=JSON.parse(data.toString());
      if(m.type==='ping')ws.send(JSON.stringify({type:'pong',n:m.n}));
      else this.controls.push(m);
    });
  }
  send(body){this.ws.send(JSON.stringify(body));}
  control(type,check=()=>true){
    return eventually(()=>{
      const i=this.controls.findIndex(x=>x.type===type&&check(x));
      return i<0?null:this.controls.splice(i,1)[0];
    },type+' control');
  }
  async ready(protocol,id){
    const r=await this.control('ready');
    assert.equal(this.ws.protocol,protocol,'only canonical protocol selected');
    assert.equal(r.version,1);assert.equal(r.selfId,id);this.id=id;return r;
  }
  async start(kind,controlCapable=false){
    this.send({type:'start',kind,width:WIDTH,height:HEIGHT,fps:FPS,controlCapable});
    const r=await this.control('started');
    assert.deepEqual({kind:r.kind,width:r.width,height:r.height,fps:r.fps},{kind,width:WIDTH,height:HEIGHT,fps:FPS});
    assert.ok(Number.isInteger(r.streamId)&&r.streamId>0);
    return r.streamId;
  }
  async watch(streamId,enabled){
    this.send({type:'watch',streamId,enabled});
    await this.control('watching',x=>x.streamId===streamId&&x.enabled===enabled);
  }
  publish(streamId,seq){
    const out=Buffer.alloc(9+JPEG.length);out[0]=1;out.writeUInt32BE(streamId,1);out.writeUInt32BE(seq,5);JPEG.copy(out,9);
    this.ws.send(out);
  }
  async picture(ownerId,streamId,seq){
    const f=await eventually(()=>this.frames.find(b=>b.length===17+JPEG.length&&b[0]===2&&
      b.readBigUInt64BE(1)===BigInt(ownerId)&&b.readUInt32BE(9)===streamId&&b.readUInt32BE(13)===seq),'watched JPEG');
    assert.deepEqual(f.subarray(17),JPEG);
    return f;
  }
}
test('mixed visual media: independent authenticated membership, watched JPEG, explicit consent and voice/text coexistence',
  {timeout:90000},async()=>{
    const tls=testCertificate(),store=openAccounts(':memory:');
    const live=new Set();let server,origin;
    const credential=username=>({username,password:randomBytes(24).toString('base64url')});
    async function api(path,{cookie,body,status=200,headers={}}={}){
      const post=body!==undefined,req=request(origin+path,{ca:tls.cert,rejectUnauthorized:true,agent:false,
        method:post?'POST':'GET',timeout:5000,headers:{...(cookie?{Cookie:cookie}:{}),
          ...(post?{Origin:origin,'X-Takt':'1','Content-Type':'application/json'}:{}),...headers}});
      req.on('timeout',()=>req.destroy(new Error('local fixture HTTPS timeout')));
      const response=once(req,'response');req.end(post?JSON.stringify(body):undefined);
      const [res]=await response;const chunks=[];for await(const c of res)chunks.push(c);
      const value=JSON.parse(Buffer.concat(chunks));assert.equal(res.statusCode,status,path+' '+(value.error??'ok'));
      assert.equal(res.headers['cache-control'],'no-store');
      return {value,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
    }
    const auth=(body,reg=true)=>api(reg?'/api/register':'/api/login',{body});
    const act=async(cookie,action,params)=>(await api('/api/action',{cookie,body:{action,...params}})).value;
    async function ticket(account,path,what='media',web=false,status=200){
      const {value}=await api(path+'/'+what+(web?'-web-ticket':'-ticket'),{cookie:account?.cookie,body:{},status});
      if(status!==200)return value;
      assert.deepEqual(Object.keys(value).sort(),['expiresIn','ticket']);
      assert.equal(value.expiresIn,15);assert.match(value.ticket,/^[a-z0-9_-]{43}$/i);return value.ticket;
    }
    function open(path,what,web,token,cookie,headers={}){
      const protocol=what==='media'?mp:vp;
      const url=origin.replace('https:','wss:')+path+'/'+what+(web?'-web':'');
      assert.ok(!url.includes(token),'no ticket in URL');
      const protocols=web?[protocol,'takt.'+what+'.ticket.'+token]:protocol;
      const ws=new WebSocket(url,protocols,{ca:tls.cert,rejectUnauthorized:true,followRedirects:false,perMessageDeflate:false,
        handshakeTimeout:5000,maxPayload:65536,headers:web?{Origin:origin,'Sec-Fetch-Site':'same-origin',...(cookie?{Cookie:cookie}:{}),...headers}:
        {Origin:origin,'X-Takt':'1',Authorization:(what==='media'?'TaktMedia ':'TaktVoice ')+token,...headers}});
      live.add(ws);ws.once('close',()=>live.delete(ws));return ws;
    }
    async function reject(path,what,web,token,cookie,status,headers={}){
      const ws=open(path,what,web,token,cookie,headers);
      const result=await new Promise((resolve,reject)=>{
        let done=false;const timer=setTimeout(()=>{ws.terminate();finish(reject,new Error('rejected upgrade timeout'));},5000);
        function finish(f,x){if(done)return;done=true;clearTimeout(timer);f(x);}
        ws.once('open',()=>{finish(reject,new Error('forbidden media upgrade accepted'));ws.terminate();});
        ws.on('error',()=>finish(reject,new Error('unexpected media upgrade transport error')));
        ws.once('unexpected-response',(_req,res)=>{res.resume();finish(resolve,res.statusCode);ws.terminate();});
      });
      assert.equal(result,status);
    }
    async function connect(account,path,what='media',web=false,preissued){
      const token=preissued??await ticket(account,path,what,web);
      const p=new Peer(open(path,what,web,token,account.cookie));
      const r=await p.ready(what==='media'?mp:vp,account.value.user.id);
      return {p,r};
    }
    try{
      const admin=credential('media_admin'), bLogin=credential('media_web');
      await store.initialize(admin);server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
      server.listen(0,'127.0.0.1');await once(server,'listening');origin='https://127.0.0.1:'+server.address().port;
      const owner=await auth(admin,false),a=await auth(credential('media_host')),b=await auth(bLogin),
        bOther=await auth(bLogin,false),c=await auth(credential('media_guest')),d=await auth(credential('media_outside'));
      const {communityId:group}=await act(a.cookie,'community.create',{name:'Synthetic media acceptance'});
      const {communityId:other}=await act(d.cookie,'community.create',{name:'Isolated room'});
      for(const guest of [b,c]){
        const {code}=await act(a.cookie,'invite.create',{communityId:group});
        await act(guest.cookie,'invite.accept',{code});
      }
      const detail=(await api('/api/communities/'+group,{cookie:a.cookie})).value;
      const chid=detail.channels.find(x=>x.kind==='voice').id, text=detail.channels.find(x=>x.kind==='text').id;
      const otherDetail=(await api('/api/communities/'+other,{cookie:d.cookie})).value;
      const otherPath=pathFor(other,otherDetail.channels.find(x=>x.kind==='voice').id),path=pathFor(group,chid);
      await ticket(owner,path,'media',false,404);await ticket(d,path,'media',false,404);
      await ticket(undefined,path,'media',true,401);await ticket(b,pathFor(group,text),'media',true,404);
      const t=await ticket(b,path,'media',true);
      await reject(path,'media',true,t,bOther.cookie,401);
      await reject(path,'media',true,t,b.cookie,401);
      const nativeMedia=await ticket(b,path,'media',false);
      await reject(path,'media',true,nativeMedia,b.cookie,401);
      const voiceTicket=await ticket(a,path,'voice',false);
      await reject(path,'media',false,voiceTicket,null,401);
      const webMedia=await ticket(b,path,'media',true);
      await reject(path,'media',true,webMedia,b.cookie,403,{Origin:'https://other.invalid'});

      // Visual session does not depend on the foreground audio connection:
      // this is required for explicitly consented Android screen projection.
      const {p:pa,r:ready}=await connect(a,path);
      assert.equal(ready.codec,'jpeg1');assert.equal(ready.communityId,group);assert.equal(ready.channelId,chid);
      const {p:pb}=await connect(b,path,'media',true,webMedia),{p:pc}=await connect(c,path),
        {p:pd}=await connect(d,otherPath);
      await pa.control('roster',r=>r.participants.length===3);
      const stream=await pa.start('screen',true);
      await pb.control('roster',r=>r.streams.some(s=>s.streamId===stream&&s.ownerId===pa.id));
      await pb.watch(stream,true);
      pa.publish(stream,0);await pb.picture(pa.id,stream,0);await delay(200);
      assert.equal(pc.frames.length,0,'unwatched images never sent');
      assert.equal(pd.frames.length,0,'isolated room cannot receive image');
      await pc.watch(stream,true);
      await delay(500);pa.publish(stream,1);
      await Promise.all([pb.picture(pa.id,stream,1),pc.picture(pa.id,stream,1)]);
      assert.equal(pa.frames.length,0,'no self-echo');

      // The second publisher is allowed; another room cannot consume a third global slot.
      const camera=await pc.start('camera',false);
      await pb.watch(camera,true);pc.publish(camera,0);await pb.picture(pc.id,camera,0);
      pd.send({type:'start',kind:'camera',width:WIDTH,height:HEIGHT,fps:FPS,controlCapable:false});
      await pd.control('error',x=>x.code==='media_full');
      pb.send({type:'control.request',streamId:camera});
      await pb.control('error',x=>x.code==='not_granted'||x.code==='invalid_request');

      // Requests do not grant control. The first request is explicitly rejected.
      pb.send({type:'control.request',streamId:stream});
      const pending1=await pb.control('control.pending',x=>x.streamId===stream);
      const asked1=await pa.control('control.request',x=>x.requestId===pending1.requestId);
      assert.equal(asked1.requesterId,pb.id);assert.equal(asked1.requesterName,b.value.user.username);
      pa.send({type:'control.answer',streamId:stream,requestId:asked1.requestId,allow:false});
      await pb.control('control.denied',x=>x.requestId===asked1.requestId&&x.reason==='declined');
      pb.send({type:'control.request',streamId:stream});
      const pending2=await pb.control('control.pending',x=>x.streamId===stream);
      const asked2=await pa.control('control.request',x=>x.requestId===pending2.requestId);
      pa.send({type:'control.answer',streamId:stream,requestId:asked2.requestId,allow:true});
      const [g,h]=await Promise.all([pa.control('control.granted'),pb.control('control.granted')]);
      assert.deepEqual(g,h);assert.equal(g.ownerId,pa.id);assert.equal(g.controllerId,pb.id);
      assert.equal(g.streamId,stream);assert.equal(g.expiresIn,120);
      pb.send({type:'input',streamId:stream,grantId:g.grantId,seq:0,x:32768,y:15000});
      const pointed=await pa.control('input',x=>x.grantId===g.grantId);
      assert.deepEqual(pointed,{type:'input',streamId:stream,grantId:g.grantId,seq:0,x:32768,y:15000,controllerId:pb.id});
      assert.equal(pc.controls.some(x=>x.type==='input'),false,'pointer visible only to consenting owner');
      pa.send({type:'control.revoke',streamId:stream,grantId:g.grantId});
      await Promise.all([pa.control('control.revoked',x=>x.grantId===g.grantId),pb.control('control.revoked',x=>x.grantId===g.grantId)]);
      pb.send({type:'input',streamId:stream,grantId:g.grantId,seq:1,x:1,y:1});
      await delay(100);
      assert.equal(pa.controls.some(x=>x.type==='input'&&x.seq===1),false,'revoked pointer not delivered');

      // Voice and account text still work concurrently with independent visual transport.
      const {p:va,r:vr}=await connect(a,path,'voice',false,voiceTicket);
      const {p:vb}=await connect(b,path,'voice',true);
      va.send({type:'mic',enabled:true});
      await va.control('roster',r=>r.participants.some(p=>p.userId===va.id&&p.mic));
      await vb.control('roster',r=>r.participants.some(p=>p.userId===va.id&&p.mic));
      const audio=Buffer.alloc(325,0x88);audio[0]=1;audio.writeUInt32BE(0,1);va.ws.send(audio);
      const heard=await eventually(()=>vb.frames.find(f=>f.length===337&&f[0]===2&&f.readBigUInt64BE(1)===BigInt(va.id)&&
        f.readUInt32BE(9)===vr.selfStreamId),'simultaneous voice');
      assert.deepEqual(heard.subarray(17),Buffer.alloc(320,0x88));
      const message=(await act(b.cookie,'message.send',{communityId:group,channelId:text,text:'Synthetic text during media and voice',
        clientNonce:randomBytes(16).toString('hex')})).message;
      const history=(await api(pathFor(group,text)+'/messages',{cookie:c.cookie})).value;
      assert.ok(history.messages.some(m=>m.id===message.id));

      // Membership revocation takes effect for both sockets and the watch set.
      await act(a.cookie,'member.remove',{communityId:group,userId:pb.id});
      await Promise.all([eventually(()=>pb.closed,'visual revoked'),eventually(()=>vb.closed,'voice revoked')]);
      await pc.control('roster',r=>!r.participants.some(p=>p.userId===pb.id));
      const removed=pb.frames.length;
      await delay(500);pa.publish(stream,2);await pc.picture(pa.id,stream,2);await delay(100);
      assert.equal(pb.frames.length,removed);
      pa.send({type:'stop',streamId:stream});await pa.control('stopped',x=>x.streamId===stream);
      await pc.control('roster',r=>!r.streams.some(s=>s.streamId===stream));
    }finally{
      for(const ws of live)ws.terminate();
      if(server)await new Promise(resolve=>{server.close(resolve);server.closeAllConnections();});
      store.close();
    }
  });

// Actual isolated TLS/WSS acceptance for negotiated wideband voice and bounded
// enhanced JPEG quality. All samples and JPEG patterns are synthetic, no devices,
// production accounts, persisted media or dependencies beyond the Accounts lock.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomBytes} from 'node:crypto';
import {createRequire} from 'node:module';
import {once} from 'node:events';
import {readFileSync} from 'node:fs';
import {request} from 'node:https';
import {setTimeout as delay} from 'node:timers/promises';
import {accountServer,openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

const {WebSocket}=createRequire(new URL('../accounts/package.json',import.meta.url))('ws');
const protocols={voice:{1:'takt.voice.pcmu.v1',2:'takt.voice.pcmu16.v2'},media:{1:'takt.media.jpeg.v1',2:'takt.media.jpeg.v2'}};
const image=name=>readFileSync(new URL('fixtures/quality/'+name+'.jpg',import.meta.url));
const screen=[image('screen-720-1'),image('screen-720-2')],motion=[image('motion-540-1'),image('motion-540-2')],light=[image('motion-light-540-1'),image('motion-light-540-2')],legacy=image('legacy-360');
const digest=b=>createHash('sha256').update(b).digest('hex');
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=4000){const end=performance.now()+timeout;for(;;){const v=fn();if(v)return v;assert.ok(performance.now()<end,'timeout '+label);await delay(10);}}
// Independent G.711 companding math, not the server or client implementation.
function encodeMu(x){let n=Math.round(Math.max(-1,Math.min(1,x))*32767),sign=n<0?128:0;n=Math.min(Math.abs(n),32635)+132;let exponent=7;for(let mask=0x4000;exponent>0&&!(n&mask);mask>>=1)exponent--;return (~(sign|(exponent<<4)|((n>>(exponent+3))&15)))&255;}
function decodeMu(b){const u=(~b)&255,sign=u&128,x=((u&15)<<3)+132,pcm=(x<<((u>>4)&7))-132;return (sign?-pcm:pcm)/32768;}
function tone(rate,freqs,phase=0){const n=rate/25,b=Buffer.alloc(n);for(let i=0;i<n;i++)b[i]=encodeMu(freqs.reduce((sum,[f,a])=>sum+a*Math.sin(2*Math.PI*f*(i+phase)/rate),0));return b;}
function amplitude(payload,rate,freq){const skip=rate*4/1000,seg=payload.subarray(skip,payload.length-skip);let re=0,im=0;for(let i=0;i<seg.length;i++){const x=decodeMu(seg[i]),p=2*Math.PI*freq*i/rate;re+=x*Math.cos(p);im+=x*Math.sin(p);}return 2*Math.hypot(re,im)/seg.length;}
class Peer{
 constructor(ws,version,kind,id){this.ws=ws;this.version=version;this.kind=kind;this.id=id;this.seq=0;this.frames=[];this.controls=[];this.latest=null;this.close=null;this.failure=null;ws.on('error',()=>{});ws.on('message',(data,binary)=>{if(binary){this.frames.push({data:Buffer.from(data),at:performance.now()});return;}
   try{const m=JSON.parse(data.toString());if(m.type==='ping')this.send({type:'pong',n:m.n});else{if(m.type==='ready'||m.type==='roster')this.latest=m;this.controls.push(m);}}catch(e){this.failure=e;}});
   ws.on('close',(code,reason)=>this.close={code,reason:reason.toString()});}
 send(m){this.ws.send(JSON.stringify(m));}
 async ctrl(type,predicate=()=>true){return until(()=>{assert.equal(this.failure,null);const i=this.controls.findIndex(m=>m.type===type&&predicate(m));return i<0?null:this.controls.splice(i,1)[0];},this.kind+' '+type);}
 async ready(){const r=await this.ctrl('ready');assert.equal(this.ws.protocol,protocols[this.kind][this.version]);assert.equal(r.version,this.version);assert.equal(r.selfId,this.id);assert.equal(r.codec,this.kind==='voice'?(this.version===2?'pcmu16k40':'pcmu8k40'):(this.version===2?'jpeg2':'jpeg1'));return r;}
 async mic(on){this.send({type:'mic',enabled:on});await this.ctrl('roster',m=>m.participants.some(p=>p.userId===this.id&&p.mic===on));}
 audio(payload){const seq=this.seq++,b=Buffer.alloc(5+payload.length);b[0]=1;b.writeUInt32BE(seq,1);payload.copy(b,5);this.ws.send(b);return seq;}
 async audioFrom(id,seq){const row=await until(()=>this.frames.find(x=>x.data[0]===2&&x.data.readBigUInt64BE(1)===BigInt(id)&&x.data.readUInt32BE(13)===seq),'audio from '+id);assert.equal(row.data.length,this.version===2?657:337);return row.data.subarray(17);}
 async start(kind,profile,width,height,fps){const req={type:'start',kind,width,height,fps,controlCapable:kind==='screen',...(this.version===2?{profile}:{})};this.send(req);const ack=await this.ctrl('started');assert.equal(ack.kind,kind);assert.equal(ack.width,width);assert.equal(ack.height,height);assert.equal(ack.fps,fps);if(this.version===2)assert.equal(ack.profile,profile);else assert.equal(Object.hasOwn(ack,'profile'),false);return ack.streamId;}
 async stop(streamId){this.send({type:'stop',streamId});return this.ctrl('stopped',m=>m.streamId===streamId);}
 async watch(streamId){this.send({type:'watch',streamId,enabled:true});return this.ctrl('watching',m=>m.streamId===streamId&&m.enabled);}
 publish(streamId,payload){const seq=this.seq++,b=Buffer.alloc(9+payload.length);b[0]=1;b.writeUInt32BE(streamId,1);b.writeUInt32BE(seq,5);payload.copy(b,9);this.ws.send(b);return seq;}
 async frame(streamId,seq){return (await until(()=>this.frames.find(x=>x.data[0]===2&&x.data.readUInt32BE(9)===streamId&&x.data.readUInt32BE(13)===seq),'visual frame')).data.subarray(17);}
}

test('mixed v1/v2 voice high-band and visual quality actual fanout + budget', {timeout:120000},async()=>{
 const tls=testCertificate(),store=openAccounts(':memory:');let server,origin;const sockets=[];
 async function json(path,body,cookie,status=200){const req=request(origin+path,{ca:tls.cert,rejectUnauthorized:true,agent:false,minVersion:'TLSv1.3',timeout:5000,
  method:body===undefined?'GET':'POST',headers:{...(cookie?{Cookie:cookie}:{}),...(body===undefined?{}:{Origin:origin,'X-Takt':'1','Content-Type':'application/json'})}});
  req.on('timeout',()=>req.destroy(new Error('test HTTPS timeout')));const received=once(req,'response');req.end(body===undefined?undefined:JSON.stringify(body));const [res]=await received;const chunks=[];for await(const c of res)chunks.push(c);const data=JSON.parse(Buffer.concat(chunks));assert.equal(res.statusCode,status,path+' '+data.error);return {data,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};}
 const action=async(a,action,params)=>(await json('/api/action',{action,...params},a.cookie)).data;
 let roomPath,textPath;
 async function ticket(account,kind,version,browser){const result=(await json(roomPath+'/'+kind+(browser?'-web':'')+'-ticket',version===2?{version:2}:{},account.cookie)).data;assert.deepEqual(Object.keys(result).sort(),version===2?['expiresIn','ticket','version']:['expiresIn','ticket']);assert.match(result.ticket,/^[A-Za-z0-9_-]{43}$/);assert.equal(result.expiresIn,15);if(version===2)assert.equal(result.version,2);return result.ticket;}
 function open(account,kind,version,browser,token){const offered=protocols[kind][version],headers=browser?{Origin:origin,Cookie:account.cookie,'Sec-Fetch-Site':'same-origin'}:{Origin:origin,'X-Takt':'1',Authorization:(kind==='voice'?'TaktVoice ':'TaktMedia ')+token};const ws=new WebSocket(origin.replace('https:','wss:')+roomPath+'/'+kind+(browser?'-web':''),browser?[offered,`takt.${kind}.ticket.${token}`]:[offered],{ca:tls.cert,rejectUnauthorized:true,minVersion:'TLSv1.3',followRedirects:false,perMessageDeflate:false,handshakeTimeout:5000,maxPayload:100000,headers});sockets.push(ws);return ws;}
 async function connect(account,kind,version,browser){const t=await ticket(account,kind,version,browser),p=new Peer(open(account,kind,version,browser,t),version,kind,account.data.user.id);await p.ready();return p;}
 async function reject(account,kind,version,browser,token){const ws=open(account,kind,version,browser,token);const status=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error('upgrade rejection timeout')),5000);ws.on('error',()=>{});ws.on('open',()=>{clearTimeout(timer);reject(new Error('wrong version admitted'));});ws.on('unexpected-response',(_req,res)=>{res.resume();clearTimeout(timer);resolve(res.statusCode);ws.terminate();});});assert.equal(status,401);}
 try{
  await store.initialize(creds('quality_admin'));server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});server.listen(0,'127.0.0.1');await once(server,'listening');origin='https://127.0.0.1:'+server.address().port;
  const accounts=[];for(let i=0;i<8;i++){const c=creds('quality_'+i);await store.register(c,'quality-fixture-ip-'+i,undefined);accounts.push(await json('/api/login',c));}
  const [a,b,c,d,e,f,g,h]=accounts;const {communityId:cid}=await action(a,'community.create',{name:'Quality fixture'});for(const guest of accounts.slice(1)){const {code}=await action(a,'invite.create',{communityId:cid});await action(guest,'invite.accept',{code});}
  const detail=(await json('/api/communities/'+cid,undefined,a.cookie)).data;const chid=detail.channels.find(x=>x.kind==='voice').id,textid=detail.channels.find(x=>x.kind==='text').id;roomPath=`/api/communities/${cid}/channels/${chid}`;textPath=`/api/communities/${cid}/channels/${textid}/messages`;
  // A v2 ticket must not be usable with the legacy protocol, nor replayable.
  for(const [kind,browser] of [['voice',false],['media',true]]){const token=await ticket(a,kind,2,browser);await reject(a,kind,1,browser,token);await reject(a,kind,2,browser,token);}
  const versions=[2,2,1,1,2,2,2,2],voice=[];for(const [i,account] of accounts.entries())voice.push(await connect(account,'voice',versions[i],i%2===1));
  await until(()=>voice[0].latest.participants.length===8,'eight voice participants');const [va,vb,vc,vd]=voice;
  await va.mic(true);await vc.mic(true);
  const signal=tone(16000,[[1000,.18],[6000,.18]]);const seqA=va.audio(signal);
  const exact=await vb.audioFrom(va.id,seqA),narrow=await vc.audioFrom(va.id,seqA);assert.deepEqual(exact,signal,'same-version wideband unchanged');
  const wide6=amplitude(exact,16000,6000),low=amplitude(narrow,8000,1000),alias=amplitude(narrow,8000,2000);
  assert.ok(wide6>.15,'measured >4 kHz detail preserved');assert.ok(low>.13&&low<.23,'legacy low-frequency signal retained');assert.ok(alias<wide6*.20,'downsample filter suppresses high-band alias');
  const legacySignal=tone(8000,[[1000,.20]]);const seqC=vc.audio(legacySignal);assert.deepEqual(await vd.audioFrom(vc.id,seqC),legacySignal,'same-version old voice unchanged');const up=await vb.audioFrom(vc.id,seqC);assert.ok(amplitude(up,16000,1000)>.15,'old sender preserved on wideband listener');
  console.log('Quality voice measured',JSON.stringify({wide6:+wide6.toFixed(4),legacyLow:+low.toFixed(4),legacyAlias:+alias.toFixed(4),upsampledLow:+amplitude(up,16000,1000).toFixed(4)}));
  // Independent visual sessions in the same community. Old versions must never
  // see or watch enhanced sources. New viewers can still watch legacy sources.
  const media=[];for(const [i,account] of accounts.entries())media.push(await connect(account,'media',versions[i],i%2===1));const [ma,mb,mc,md,me,mf,mg,mh]=media;
  const camera=await mb.start('camera','motion',960,540,12);
  await until(()=>ma.latest.streams.some(s=>s.streamId===camera&&s.profile==='motion'),'enhanced camera roster');assert.ok(!mc.latest.streams.some(s=>s.streamId===camera));
  mc.send({type:'watch',streamId:camera,enabled:true});await mc.ctrl('error',x=>x.code==='not_found');
  await ma.watch(camera);
  const first=performance.now();const sent=[];
  for(let i=0;i<27;i++){sent.push(mb.publish(camera,light[i%2]));await delay(87);}
  await until(()=>ma.frames.filter(x=>x.data.readUInt32BE(9)===camera).length>=25,'higher measured camera rate');
  const delivered=ma.frames.filter(x=>x.data.readUInt32BE(9)===camera&&sent.includes(x.data.readUInt32BE(13)));const time=(delivered.at(-1).at-delivered[0].at)/1000;
  const fps=(delivered.length-1)/time;assert.ok(delivered.length>=25&&fps>=9,'actual motion delivery above 5fps');assert.ok(new Set(delivered.map(x=>digest(x.data.subarray(17)))).size===2,'distinct valid JPEG motion payloads');
  assert.equal(mc.frames.length,0,'legacy receives no enhanced frame');console.log('Quality motion measured',JSON.stringify({frames:delivered.length,seconds:+time.toFixed(3),fps:+fps.toFixed(2),bytes:delivered.reduce((n,x)=>n+x.data.length,0)}));
  // Higher detail 720p screen plus noisy 540p camera: real per-viewer egress
  // bound, not just per-source accounting. Source rates remain below ingress cap.
  const screenId=await ma.start('screen','screen',1280,720,8);await until(()=>mb.latest.streams.some(s=>s.streamId===screenId&&s.profile==='screen'),'720p screen roster');
  assert.ok(!md.latest.streams.some(s=>s.streamId===screenId));for(const w of [mb,me,mf,mg,mh])await w.watch(screenId);for(const w of [me,mf,mg,mh])await w.watch(camera);
  const mediaBase=media.map(p=>p.frames.length),voiceBase=voice.map(p=>p.frames.length);const begin=performance.now(),end=begin+5500;
  async function pace(period,send){while(performance.now()<end){send();await delay(period);}}
  let sa=0,sb=0,aa=0,ac=0;
  await Promise.all([pace(500,()=>ma.publish(screenId,screen[sa++%2])),pace(360,()=>mb.publish(camera,motion[sb++%2])),pace(40,()=>{va.audio(signal);aa++;}),pace(40,()=>{vc.audio(legacySignal);ac++;}),(async()=>{await delay(700);const text='Synthetic text during both quality streams';await action(a,'message.send',{communityId:cid,channelId:textid,text,clientNonce:randomBytes(16).toString('hex')});const history=(await json(textPath,undefined,b.cookie)).data;assert.ok(history.messages.some(m=>m.text===text));})()]);
  await delay(200);const elapsed=(performance.now()-begin)/1000;
  const currentFrames=media.flatMap((p,i)=>p.frames.slice(mediaBase[i]).map(x=>({peer:p.id,...x})));
  const forwardedBytes=currentFrames.reduce((n,x)=>n+x.data.length+(x.data.length>65535?10:4),0);
  assert.ok(forwardedBytes<=768*1024*elapsed+256*1024+1024,'viewer-counted visual egress bounded');
  const screenFrames=currentFrames.filter(x=>x.data.readUInt32BE(9)===screenId),cameraFrames=currentFrames.filter(x=>x.data.readUInt32BE(9)===camera);
  assert.ok(screenFrames.length>=5&&cameraFrames.length>=5,'both enhanced sources continue');assert.ok(screenFrames.every(x=>screen.some(j=>x.data.subarray(17).equals(j))),'720p JPEG remains exact at native watcher');
  assert.ok(cameraFrames.every(x=>motion.some(j=>x.data.subarray(17).equals(j))),'high-detail camera JPEG exact');
  assert.ok(new Set(screenFrames.map(x=>x.peer)).size>=3&&new Set(cameraFrames.map(x=>x.peer)).size>=3,'multiple subscribed watchers make progress under cap');
  assert.equal(mc.frames.length,0);assert.equal(md.frames.length,0);
  const voiceA=vb.frames.slice(voiceBase[1]).filter(x=>x.data.readBigUInt64BE(1)===BigInt(va.id));const voiceC=vb.frames.slice(voiceBase[1]).filter(x=>x.data.readBigUInt64BE(1)===BigInt(vc.id));
  assert.ok(voiceA.length>=aa*.98&&voiceC.length>=ac*.98,'audio stays near-lossless during visual cap');
  console.log('Quality combined budget measured',JSON.stringify({seconds:+elapsed.toFixed(3),forwardedBytes,visualBps:Math.round(forwardedBytes/elapsed),screenDeliveries:screenFrames.length,cameraDeliveries:cameraFrames.length,screenWatchers:new Set(screenFrames.map(x=>x.peer)).size,cameraWatchers:new Set(cameraFrames.map(x=>x.peer)).size,voiceA:`${voiceA.length}/${aa}`,voiceLegacy:`${voiceC.length}/${ac}`}));
  await ma.stop(screenId);await mb.stop(camera);await until(()=>media.every(p=>!p.latest.streams.some(s=>s.streamId===screenId||s.streamId===camera)),'enhanced roster clears');
  const shared=await ma.start('screen','legacy',640,360,5);await until(()=>mc.latest.streams.some(s=>s.streamId===shared),'legacy-compatible new source visible old');assert.equal(Object.hasOwn(mc.latest.streams.find(s=>s.streamId===shared),'profile'),false);assert.equal(mb.latest.streams.find(s=>s.streamId===shared)?.profile,'legacy');await mc.watch(shared);await md.watch(shared);await mb.watch(shared);const sharedSeq=ma.publish(shared,legacy);assert.deepEqual(await mc.frame(shared,sharedSeq),legacy);assert.deepEqual(await mb.frame(shared,sharedSeq),legacy);await ma.stop(shared);
  const old=await mc.start('camera','legacy',640,360,5);await until(()=>ma.latest.streams.some(s=>s.streamId===old&&s.profile==='legacy'),'old source visible v2');await ma.watch(old);const oldSeq=mc.publish(old,legacy);assert.deepEqual(await ma.frame(old,oldSeq),legacy);
  // Revoking membership shuts both negotiated transports and does not change
  // the old relay or database schema; no production state is involved.
  await action(a,'member.remove',{communityId:cid,userId:e.data.user.id});await until(()=>voice[4].close&&media[4].close,'both v2 revoked sessions close');
 }finally{for(const ws of sockets)try{ws.terminate();}catch{}if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}store.close();}
});

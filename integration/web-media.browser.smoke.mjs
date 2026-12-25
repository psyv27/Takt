// Opt-in real Chromium fake camera + synthetic canvas display + native JPEG peers.
// Never captures a physical camera, screen, microphone or user account.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomBytes,X509Certificate} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {existsSync,mkdtempSync,mkdirSync,readFileSync,realpathSync,rmSync,writeFileSync} from 'node:fs';
import {request} from 'node:https';
import {once} from 'node:events';
import {dirname,isAbsolute,join} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';
import {accountServer,openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

const {WebSocket:NativeSocket}=createRequire(new URL('../accounts/package.json',import.meta.url))('ws');
const browser=process.env.TAKT_TEST_BROWSER;
const expectV2=process.env.TAKT_EXPECT_V2==='1';
const screenshots=process.env.TAKT_MEDIA_SCREENSHOTS;
if(screenshots){assert.ok(isAbsolute(screenshots));mkdirSync(screenshots,{recursive:true});}
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=12000) {
  const end=Date.now()+timeout;
  do {const result=await fn();if(result)return result;await delay(40);}while(Date.now()<end);
  throw new Error('Timed out: '+label);
}
for(const mobileEntry of [false,true]) test(
 `real Chromium ${mobileEntry?'fresh mobile touch':'desktop'} media: synthetic camera/display, native JPEG viewers, pointer consent and cleanup`,
 {skip:!browser,timeout:120000},async()=>{
  assert.ok(existsSync(browser));
  const tempRoot=realpathSync(tmpdir());
  const profile=mkdtempSync(join(tempRoot,'takt-media-chrome-'));
  const tls=testCertificate();
  const spki=createHash('sha256').update(new X509Certificate(tls.cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
  const store=openAccounts(':memory:');
  const web=creds('mira_demo'),first=creds('nova_demo'),second=creds('kai_demo');
  let server,child,debug;
  const natives=[];
  try {
    await store.initialize(creds('voice_admin'));
    server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const origin='https://127.0.0.1:'+server.address().port;
    async function call(path,body,cookie) {
      const req=request(origin+path,{ca:tls.cert,minVersion:'TLSv1.3',agent:false,timeout:5000,
        method:body===undefined?'GET':'POST',headers:{...(cookie?{Cookie:cookie}:{}),
          ...(body===undefined?{}:{Origin:origin,'X-Takt':'1','Content-Type':'application/json'})}});
      req.on('timeout',()=>req.destroy(new Error('local HTTPS timeout')));
      const response=once(req,'response');
      req.end(body===undefined?undefined:JSON.stringify(body));
      const [res]=await response;const parts=[];for await(const p of res)parts.push(p);
      assert.equal(res.statusCode,200,'local fixture API failed');
      return {data:JSON.parse(Buffer.concat(parts)),cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
    }
    const webAccount=await call('/api/register',web),a=await call('/api/register',first),b=await call('/api/register',second);
    const action=async(account,action,params)=>(await call('/api/action',{action,...params},account.cookie)).data;
    const {communityId:cid}=await action(a,'community.create',{name:'Свои · тест видео'});
    for(const guest of [webAccount,b]) {
      const {code}=await action(a,'invite.create',{communityId:cid});
      await action(guest,'invite.accept',{code});
    }
    const room=(await call('/api/communities/'+cid,undefined,a.cookie)).data;
    const chid=room.channels.find(ch=>ch.kind==='voice').id;
    const textid=room.channels.find(ch=>ch.kind==='text').id;
    async function native(account,wide=false) {
      const grant=(await call('/api/communities/'+cid+'/channels/'+chid+'/media-ticket',wide?{version:2}:{},account.cookie)).data;
      const socket=new NativeSocket(origin.replace('https:','wss:')+'/api/communities/'+cid+'/channels/'+chid+'/media',
        [wide?'takt.media.jpeg.v2':'takt.media.jpeg.v1'],{ca:tls.cert,minVersion:'TLSv1.3',handshakeTimeout:5000,
          headers:{Origin:origin,'X-Takt':'1',Authorization:'TaktMedia '+grant.ticket}});
      const data={socket,ready:null,participants:[],streams:[],frames:[],events:[],seq:0};
      natives.push(data);
      socket.on('error',()=>{});
      socket.on('message',(message,binary)=>{
        if(binary) {if(data.frames.length>=12)data.frames.shift();data.frames.push(Buffer.from(message));return;}
        const m=JSON.parse(message.toString());
        if(m.type==='ping')socket.send(JSON.stringify({type:'pong',n:m.n}));
        else if(m.type==='ready'){data.ready=m;data.participants=m.participants;data.streams=m.streams;}
        else if(m.type==='roster'){data.participants=m.participants;data.streams=m.streams;}
        else data.events.push(m);
      });
      await until(()=>data.ready,'native visual ready');
      data.send=m=>socket.send(JSON.stringify(m));
      data.event=(type,predicate=()=>true)=>until(()=>{
        const i=data.events.findIndex(m=>m.type===type&&predicate(m));
        return i>=0?data.events.splice(i,1)[0]:null;
      },'native '+type);
      return data;
    }
    const p1=await native(a,expectV2),p2=await native(b);
    const webId=webAccount.data.user.id;
    let startupDiagnostics='';
    child=spawn(browser,['--headless=new','--disable-gpu','--no-first-run','--no-default-browser-check',
      '--disable-background-networking','--disable-sync','--disable-component-update','--disable-breakpad',
      '--disable-crash-reporter','--disable-extensions','--disable-default-apps','--no-proxy-server',
      '--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream','--mute-audio',
      '--remote-debugging-address=127.0.0.1','--remote-debugging-port=0','--user-data-dir='+profile,
      '--ignore-certificate-errors-spki-list='+spki,'--window-size=1536,1024',origin],
      {windowsHide:true,stdio:['ignore','ignore','pipe']});
    child.stderr.on('data',x=>{if(startupDiagnostics.length<1000)startupDiagnostics+=x.toString().slice(0,1000);});
    child.on('error',()=>{});
    const active=join(profile,'DevToolsActivePort');
    const port=await until(()=>{
      if(child.exitCode!==null)throw new Error('Browser exited: '+startupDiagnostics.slice(0,600));
      if(!existsSync(active))return null;
      const v=readFileSync(active,'utf8').split(/\r?\n/)[0];return /^\d{2,5}$/.test(v)?v:null;
    },'DevTools port');
    const target=await until(async()=>{
      const r=await fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(3000)});
      return (await r.json()).find(p=>p.type==='page'&&p.url.startsWith(origin));
    },'test page');
    const debugUrl=new URL(target.webSocketDebuggerUrl);assert.equal(debugUrl.hostname,'127.0.0.1');
    debug=new globalThis.WebSocket(debugUrl.href);
    await new Promise((resolve,reject)=>{debug.addEventListener('open',resolve,{once:true});debug.addEventListener('error',reject,{once:true});});
    const pending=new Map(),exceptions=[];
    let next=0;
    debug.addEventListener('message',e=>{
      const m=JSON.parse(e.data);
      if(m.method==='Runtime.exceptionThrown')exceptions.push('uncaught web exception');
      const item=pending.get(m.id);if(!item)return;
      pending.delete(m.id);clearTimeout(item.timer);
      if(m.error)item.reject(new Error('CDP command failed'));else item.resolve(m.result);
    });
    const send=(method,params={})=>new Promise((resolve,reject)=>{
      const id=++next,timer=setTimeout(()=>{pending.delete(id);reject(new Error('CDP timeout'));},5000);
      pending.set(id,{resolve,reject,timer});debug.send(JSON.stringify({id,method,params}));
    });
    async function evaluate(expression) {
      const r=await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});
      if(r.exceptionDetails)throw new Error('browser evaluation failed: '+(r.exceptionDetails.exception?.description||r.exceptionDetails.text).split('\\n')[0]);
      return r.result.value;
    }
    const when=(expression,label)=>until(()=>evaluate(expression),label);
    const has=(selector,text)=>when('document.querySelector('+JSON.stringify(selector)+')?.textContent.includes('+JSON.stringify(text)+')','visible '+selector);
    const fill=(selector,value)=>evaluate('(()=>{const e=document.querySelector('+JSON.stringify(selector)+');e.value='+JSON.stringify(value)+';e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    const click=selector=>evaluate('document.querySelector('+JSON.stringify(selector)+').click()');
    async function gesture(selector) {
      const point=await evaluate('(()=>{const el=document.querySelector('+JSON.stringify(selector)+');if(!el||el.disabled)return null;el.scrollIntoView({block:"nearest"});const r=el.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2};})()');
      assert.ok(point,'gesture target missing or disabled: '+selector);
      if(mobileEntry&&await evaluate('window.innerWidth<=760')) {
        await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[point]});
        await send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
      }else{
        await send('Input.dispatchMouseEvent',{type:'mousePressed',button:'left',clickCount:1,...point});
        await send('Input.dispatchMouseEvent',{type:'mouseReleased',button:'left',clickCount:1,...point});
      }
    }
    async function capture(name) {
      if(!screenshots||mobileEntry)return;
      await when('!document.querySelector("#notice").textContent','notification cleared for screenshot');
      await delay(160);
      const data=await send('Page.captureScreenshot',{format:'png',fromSurface:true});
      writeFileSync(join(screenshots,name),Buffer.from(data.data,'base64'));
    }
    await send('Runtime.enable');await send('Page.enable');
    if(mobileEntry){
      await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true});
      await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
    }
    await when('Boolean(document.querySelector("#auth")&&!document.querySelector("#auth").hidden)','login page');
    await fill('#username',web.username);await fill('#password',web.password);
    if(mobileEntry)await gesture('#submit-auth');else await click('#submit-auth');
    await has('#content','Свои · тест видео');
    // Camera uses Chromium's actual fake-camera getUserMedia. Screen uses a
    // generated canvas MediaStream in place of the platform chooser; no
    // physical display or private desktop can be captured by this fixture.
    await evaluate(`(()=>{const md=navigator.mediaDevices,orig=md.getUserMedia.bind(md);
      window.__cameraCalls=0;window.__audioCalls=0;window.__displayCalls=0;window.__streams=[];window.__timers=[];window.__promptGrace=false;
      md.getUserMedia=async c=>{if(c.audio)window.__audioCalls++;if(c.video){window.__cameraCalls++;if(window.__cameraCalls===1)throw new DOMException('fixture','NotAllowedError');}
        if(window.__promptGrace){
          window.__promptGrace=false;
          Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});
          document.dispatchEvent(new Event('visibilitychange'));
          window.__cameraGrace=media.permissionPending()&&media.session?.permissionHidden&&voice.session?.permissionHidden&&voice.session.playbackGate.gain.value===0&&!media.session.source.stream&&!voice.snapshot()?.micOn;
          await new Promise(r=>setTimeout(r,150));
          delete document.hidden;document.dispatchEvent(new Event('visibilitychange'));
        }
        const stream=await orig(c);window.__streams.push(stream);
        if(window.__grantWhileHidden){
          window.__grantWhileHidden=false;
          Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});
          document.dispatchEvent(new Event('visibilitychange'));
        }
        return stream;};
      Object.defineProperty(md,'getDisplayMedia',{configurable:true,value:async c=>{
        window.__displayCalls++;if(c.audio)throw new Error('visual audio must be false');
        if(window.__displayCalls===1)throw new DOMException('fixture','NotAllowedError');
        const cv=document.createElement('canvas');cv.width=window.__enhancedFixture?1280:640;cv.height=window.__enhancedFixture?720:360;const d=cv.getContext('2d');if(window.__enhancedFixture)d.scale(2,2);
        let n=0;const draw=()=>{d.fillStyle='#252746';d.fillRect(0,0,640,360);d.fillStyle='#9187ff';d.fillRect(24+n%120,45,410,215);d.fillStyle='#111723';d.fillRect(70,84,280,135);d.fillStyle='#fff';d.font='24px sans-serif';d.fillText('SYNTHETIC SCREEN',82,147);n+=9;};
        draw();window.__timers.push(setInterval(draw,180));
        const stream=cv.captureStream(5);window.__streams.push(stream);return stream;
      }});
    })()`);
    if(mobileEntry){
      await gesture('#content .open-chat');
      await when('Boolean(document.querySelector("#chat-message"))','fresh mobile chat');
      await gesture('#open-menu');
      await when('document.querySelector("#drawer").open','mobile channel drawer');
      await gesture('#drawer button.voice-link');
    }else await gesture('button.voice-link');
    await when('voice.snapshot()?.phase==="ready"&&media.snapshot().phase==="ready"','audio and visual sockets ready');
    assert.equal(await evaluate('window.__cameraCalls+window.__displayCalls+window.__audioCalls'),0);
    if(mobileEntry){
      await gesture('.voice-room-controls button[aria-label="Включить микрофон"]');
      await when('voice.snapshot()?.micOn===true&&window.__audioCalls===1','mobile touch mic permission and server ack');
      await gesture('.voice-room-controls button[aria-label="Выключить микрофон"]');
      await when('voice.snapshot()?.micOn===false','mobile touch mute');
    }
    const version=await evaluate('media.snapshot().version');if(expectV2)assert.ok(version>=2);
    assert.ok(await evaluate('media.session.ws.protocol===(media.snapshot().version===3?"takt.media.jpeg.control.v3":media.snapshot().version===2?"takt.media.jpeg.v2":"takt.media.jpeg.v1")&&!media.session.ws.url.includes("?")'));
    await evaluate('window.__enhancedFixture='+String(expectV2));
    await gesture('button[aria-label="Качество видео"]');
    await has('#modal','Качество видео');
    await evaluate(`(()=>{const resolution=document.querySelector('#media-resolution'),rate=document.querySelector('#media-fps'),profile=document.querySelector('#media-profile');resolution.value='${expectV2?540:360}';rate.value='${expectV2?10:3}';profile.value='${expectV2?'motion':'legacy'}';resolution.dispatchEvent(new Event('change',{bubbles:true}));})()`);
    await click('#modal .icon-button');
    await when('!document.querySelector("#modal").open&&media.viewVisible','quality settings closed');
    await gesture('button.camera-start');
    await when('window.__cameraCalls===1&&media.snapshot().source===null','camera permission denied');
    assert.equal(p1.streams.length,0);
    await has('#media-workspace .call-diagnostic','Доступ к камере запрещён');
    await evaluate('window.__promptGrace=true');
    await gesture('button.camera-start');
    await when('media.snapshot().source?.phase==="active"','actual fake-camera stream started');
    assert.ok(await evaluate('window.__cameraGrace&&voice.snapshot()?.phase==="ready"&&voice.session.playbackGate.gain.value===1&&!document.hidden'),'temporary permission prompt preserves inactive voice and media sockets');
    assert.ok(await evaluate('media.session.source.video.isConnected&&media.session.source.video.muted&&media.session.source.video.playsInline&&!media.session.source.video.paused'));
    const cam=await evaluate('media.snapshot().source.streamId');
    if(expectV2){assert.equal(await evaluate('media.snapshot().source.profile'),'motion');assert.equal(await evaluate('media.snapshot().source.fps'),10);}
    await until(()=>p1.streams.some(x=>x.streamId===cam),'native sees camera');
    p1.send({type:'watch',streamId:cam,enabled:true});
    await p1.event('watching',x=>x.streamId===cam&&x.enabled);
    const cameraFrame=await until(()=>p1.frames.find(x=>x[0]===2&&x.readUInt32BE(9)===cam),'native receives actual browser JPEG');
    assert.equal(cameraFrame.readBigUInt64BE(1),BigInt(webId));
    assert.equal(cameraFrame[17],255);assert.equal(cameraFrame[18],216);
    assert.equal(p2.frames.length,0,'nonwatching native receives no frames');
    if(expectV2)assert.ok(!p2.streams.some(x=>x.streamId===cam),'legacy roster does not expose enhanced stream');
    await when('media.snapshot().source.sent>=2','camera encoder active');
    // A first successful JPEG is not enough: mobile users reported a frozen
    // one-frame preview. Watch actual camera clock, visual pixels and native
    // JPEG bodies for >5s, including real visual roster changes and a voice
    // state rerender. The same live element must never be detached.
    const startTime=await evaluate(`(()=>{
      const v=media.session.source.video;window.__motionVideo=v;window.__videoDetach=0;
      window.__motionObserver=new MutationObserver(records=>{for(const r of records)for(const n of r.removedNodes)
        if(n===v||(n.nodeType===1&&n.contains(v)))window.__videoDetach++;});
      window.__motionObserver.observe(document.body,{childList:true,subtree:true});
      window.__previewPixelDigest=()=>{const c=document.createElement('canvas');c.width=64;c.height=36;
        const d=c.getContext('2d');d.drawImage(v,0,0,64,36);const a=d.getImageData(0,0,64,36).data;
        let h=2166136261;for(const x of a)h=Math.imul(h^x,16777619);return h>>>0;};
      return v.currentTime;
    })()`);
    const jpegDigests=new Set(),pixels=new Set(),seenSeq=new Set();
    const beginMotion=Date.now();
    let secondSource=null,voiceRerender=false,visualRerender=false;
    while(Date.now()-beginMotion<5500) {
      for(const packet of p1.frames)if(packet.readUInt32BE(9)===cam){
        seenSeq.add(packet.readUInt32BE(13));jpegDigests.add(createHash('sha256').update(packet.subarray(17)).digest('hex'));
      }
      pixels.add(await evaluate('window.__previewPixelDigest()'));
      assert.ok(await evaluate('media.session.source.video===window.__motionVideo&&window.__motionVideo.isConnected&&!window.__motionVideo.paused&&window.__videoDetach===0'));
      if(!voiceRerender&&Date.now()-beginMotion>900){
        voiceRerender=true;await evaluate('voice.changed()');
      }
      if(secondSource===null&&Date.now()-beginMotion>1800){
        p2.send({type:'start',kind:'camera',width:320,height:180,fps:2,controlCapable:false});
        secondSource=(await p2.event('started',x=>x.kind==='camera')).streamId;
        await when('media.snapshot().streams.some(x=>x.streamId==='+secondSource+')','actual peer roster rerender');
      }
      if(secondSource!==null&&!visualRerender&&Date.now()-beginMotion>3300){
        visualRerender=true;p2.send({type:'stop',streamId:secondSource});await p2.event('stopped');
        await when('!media.snapshot().streams.some(x=>x.streamId==='+secondSource+')','actual peer stop rerender');
      }
      await delay(250);
    }
    assert.ok(voiceRerender&&visualRerender);
    assert.ok(seenSeq.size>=10&&jpegDigests.size>=5,'native peer receives continuing distinct JPEG bodies');
    assert.ok(pixels.size>=3,'visible live camera pixels change');
    assert.ok(await evaluate('window.__motionVideo.currentTime>'+String(startTime+3.5)+'&&window.__videoDetach===0&&!window.__motionVideo.paused'),'preview clock advances without detach/pause');
    if(await evaluate('window.innerWidth>=1101')){
      const t0=await evaluate('window.__motionVideo.currentTime'),sent=await evaluate('media.snapshot().source.sent');
      await gesture('.stage-chat-toggle');
      await when('activeChat?.aside&&media.snapshot().source?.phase==="active"&&media.snapshot().source.sent>'+String(sent+2),'camera continues in wide side chat');
      assert.ok(await evaluate('window.__motionVideo.isConnected&&window.__motionVideo===media.session.source.video&&window.__videoDetach===0&&!window.__motionVideo.paused&&window.__motionVideo.currentTime>'+String(t0+.15)),'stable live video stays attached while side chat opens');
      await gesture('#side-chat .emoji-toggle');await gesture('#side-chat .emoji');
      assert.ok(await evaluate('document.querySelector("#side-chat #chat-message").value.includes("😀")'));
      await gesture('.stage-chat-toggle');
      await when('!activeChat&&!document.querySelector("#side-chat").classList.contains("chat")&&media.viewVisible','side chat closed');
      assert.ok(await evaluate('window.__motionVideo.isConnected&&window.__videoDetach===0&&!window.__motionVideo.paused'),'closing side chat keeps active preview');
    }
    await evaluate('window.__motionObserver.disconnect()');
    if(expectV2){
      const motionFps=seenSeq.size*1000/(Date.now()-beginMotion);
      console.log('enhanced motion native JPEG sequences',seenSeq.size,'unique payloads',jpegDigests.size,'observed fps',motionFps.toFixed(1));
      assert.ok(motionFps>5,'enhanced observed motion exceeds legacy 5fps cap');
      const before=await evaluate('({sent:media.session.source.sent,dropped:media.session.source.dropped,quality:media.session.source.quality,fps:media.session.source.effectiveFps})');
      // A bounded network-pressure signal on the actual WebSocket client, not
      // a physical network or other user traffic change. No outgoing backlog.
      await evaluate('Object.defineProperty(media.session.ws,"bufferedAmount",{configurable:true,get:()=>40000})');
      await delay(1000);
      const after=await evaluate('({sent:media.session.source.sent,dropped:media.session.source.dropped,quality:media.session.source.quality,fps:media.session.source.effectiveFps})');
      assert.ok(after.dropped>before.dropped&&after.sent<=before.sent+1,'backpressure drops rather than queues frames');
      assert.ok(after.quality<before.quality||after.fps<before.fps,'Auto adapts compression or fps');
      await evaluate('delete media.session.ws.bufferedAmount');
      await when('media.session.source.sent>'+String(after.sent),'visual recovers after bounded pressure');
    }
    if(mobileEntry)await send('Emulation.setTouchEmulationEnabled',{enabled:false});
    await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
    await capture('Takt-Web-Camera.png');
    // Camera remains active during real same-community text navigation;
    // persistent stop action is visible, and native receives newer frames.
    const beforeSeq=Math.max(...p1.frames.filter(x=>x.readUInt32BE(9)===cam).map(x=>x.readUInt32BE(13)));
    const beforeTextTime=await evaluate('media.session.source.video.currentTime');
    await evaluate(`(()=>{[...document.querySelectorAll('#navigation .channel-link')].find(x=>x.textContent.trim()==='общий').click();})()`);
    await has('.chat-heading','общий');
    assert.equal(await evaluate('media.snapshot().source.phase'),'active');
    assert.ok(await evaluate('!document.querySelector("#media-strip").hidden'));
    await until(()=>p1.frames.some(x=>x.readUInt32BE(9)===cam&&x.readUInt32BE(13)>beforeSeq),'camera continues during text');
    await when('media.session.source.video.currentTime>'+String(beforeTextTime+.4)+'&&!media.session.source.video.paused','camera clock continues during text');
    await fill('#chat-message','Видео и переписка работают одновременно.');
    await click('.chat-form button[type=submit]');
    await has('.chat-log','Видео и переписка работают одновременно.');
    assert.ok((await call('/api/communities/'+cid+'/channels/'+textid+'/messages',undefined,a.cookie)).data.messages.length);
    await gesture('#media-strip .media-strip-open');
    await has('#media-workspace','Камера');
    assert.ok(await evaluate('media.session.source.video===window.__motionVideo&&media.session.source.video.isConnected&&!media.session.source.video.paused'),'return to preview uses the continuing video source');
    await gesture('button.source-stop');
    await until(()=>!p1.streams.some(x=>x.streamId===cam),'camera stopped');
    await when('!media.snapshot().transition','camera stop acknowledged');
    assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    if(expectV2){
      // Explicit compatible profile on the same v2 session must still be
      // visible and decodable by the old native viewer.
      await evaluate('media.setSettings({profile:"legacy",resolution:360,fps:3,quality:"auto"})');
      await gesture('button.camera-start');
      await when('media.snapshot().source?.phase==="active"','explicit legacy source on enhanced session');
      const legacy=await evaluate('media.snapshot().source.streamId');
      await until(()=>p2.streams.some(x=>x.streamId===legacy),'old native sees compatible source');
      p2.send({type:'watch',streamId:legacy,enabled:true});await p2.event('watching',x=>x.streamId===legacy);
      const legacyFrame=await until(()=>p2.frames.find(x=>x.readUInt32BE(9)===legacy),'old native receives compatible JPEG');
      assert.ok(legacyFrame.length<=17+49152);await gesture('button.source-stop');
      await when('!media.snapshot().transition','compatible source stopped');
      assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    }
    await evaluate('window.__grantWhileHidden=true');
    await gesture('button.camera-start');
    await when('document.hidden&&media.snapshot().phase==="idle"','hidden permission grant closes media');
    assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    await evaluate('delete document.hidden;document.dispatchEvent(new Event("visibilitychange"));');
    await gesture('#media-workspace button.primary');
    await when('media.snapshot().phase==="ready"','explicit media reconnect after hidden grant');
    if(expectV2)await evaluate('media.setSettings({profile:"screen",resolution:720,fps:6,quality:"auto"})');
    if(await evaluate('!voice.snapshot()')){await gesture('.voice-room-controls button.primary');await when('voice.snapshot()?.phase==="ready"','explicit audio rejoin muted for quick screen');}
    await evaluate('document.querySelector(".quick-screen").click()');await delay(100);
    assert.equal(await evaluate('window.__displayCalls'),0,'untrusted synthetic click cannot open display chooser');
    await gesture('.quick-screen');
    await when('window.__displayCalls===1&&media.snapshot().source===null','quick display permission denied');
    await gesture('.quick-screen');
    await when('media.snapshot().source?.kind==="screen"&&media.snapshot().source?.phase==="active"','synthetic display stream active');
    const screen=await evaluate('media.snapshot().source.streamId');
    if(expectV2){assert.ok(await evaluate('media.snapshot().source.profile==="screen"&&media.snapshot().source.width===1280&&media.snapshot().source.height===720&&media.snapshot().source.fps===6'));}
    await until(()=>p1.streams.some(x=>x.streamId===screen),'native sees synthetic screen');
    p1.send({type:'watch',streamId:screen,enabled:true});
    await p1.event('watching',x=>x.streamId===screen);
    const screenFrame=await until(()=>p1.frames.find(x=>x.readUInt32BE(9)===screen),'native receives synthetic screen JPEG');
    assert.ok(screenFrame.length<=17+(expectV2?98304:49152));
    if(expectV2){
      const screenSamples=new Map(),digests=new Set(),began=Date.now();
      while(Date.now()-began<5200){
        for(const packet of p1.frames)if(packet.readUInt32BE(9)===screen){
          screenSamples.set(packet.readUInt32BE(13),packet.length);digests.add(createHash('sha256').update(packet.subarray(17)).digest('hex'));
          assert.ok(packet.length<=17+98304);
        }
        await delay(230);
      }
      const elapsed=(Date.now()-began)/1000,bytes=[...screenSamples.values()].reduce((a,b)=>a+b,0);
      console.log('enhanced 720p screen unique JPEGs',digests.size,'native sequences',screenSamples.size,'observed fps',(screenSamples.size/elapsed).toFixed(1),'observed KiB/s',(bytes/elapsed/1024).toFixed(1));
      assert.ok(screenSamples.size>=15&&digests.size>=5,'continuous 720p animated screen reaches native peer');
      assert.ok(bytes<=elapsed*160*1024+98304*2,'screen sustained wire rate and burst remain bounded');
    }
    // Owner sees the authenticated requester's actual account name. Explicit
    // deny followed by a new explicit allow; no pointer before grant.
    p1.send({type:'control.request',streamId:screen});await p1.event('control.pending');
    await has('.pointer-consent',first.username);
    await gesture('button.pointer-deny');
    await p1.event('control.denied',x=>x.streamId===screen);
    assert.equal(await evaluate('media.snapshot().grant'),null);
    p1.send({type:'control.request',streamId:screen});await p1.event('control.pending');
    await when('!!document.querySelector("button.pointer-allow")&&!document.querySelector("button.pointer-allow").disabled','new explicit pointer prompt');
    await gesture('button.pointer-allow');
    const grant=await p1.event('control.granted',x=>x.streamId===screen);
    await when('media.snapshot().grant?.role==="owner"','browser ownership consent');
    if(screenshots)await when('!document.querySelector("#notice").textContent','pointer request notification cleared for screenshot');
    p1.send({type:'input',streamId:screen,grantId:grant.grantId,seq:0,x:35000,y:18000});
    await when('media.session.grant?.lastSeq===0','granted pointer reached preview');
    assert.ok(await evaluate('(()=>{const c=media.session.source.overlay;return c.getContext("2d").getImageData(0,0,c.width,c.height).data.some((v,i)=>i%4===3&&v>0);})()'));
    await capture('Takt-Web-Screen-Pointer.png');
    await gesture('button.pointer-revoke');
    await p1.event('control.revoked',x=>x.grantId===grant.grantId);
    assert.equal(await evaluate('media.snapshot().grant'),null);
    p1.send({type:'input',streamId:screen,grantId:grant.grantId,seq:1,x:1000,y:1000});
    await delay(200);
    assert.ok(await evaluate('(()=>{const c=media.session.source.overlay;return !c.getContext("2d").getImageData(0,0,c.width,c.height).data.some((v,i)=>i%4===3&&v>0);})()'));
    // Simulate the selected synthetic display track ending. The real event
    // handler must stop all media resources and remove the server source.
    await evaluate('(()=>{const t=media.session.source.stream.getVideoTracks()[0];t.stop();t.dispatchEvent(new Event("ended"));})()');
    await when('media.snapshot().source===null&&!media.snapshot().transition','display ended and stop acknowledged');
    await until(()=>!p1.streams.some(x=>x.streamId===screen),'native sees display stopped');
    // Now native owner starts a screen and the browser is a real viewer.
    const jpeg=await evaluate(`(()=>{const c=document.createElement('canvas');c.width=320;c.height=180;const d=c.getContext('2d');d.fillStyle='#3d347e';d.fillRect(0,0,320,180);d.fillStyle='#f4c6a2';d.fillRect(50,45,220,90);d.fillStyle='#24243a';d.font='18px sans-serif';d.fillText('NATIVE TEST',96,98);const raw=Uint8Array.from(atob(c.toDataURL('image/jpeg',.55).split(',')[1]),x=>x.charCodeAt(0));const clean=TaktMedia.inspectJpeg(raw,true);if(!clean)throw new Error('fixture JPEG');return btoa(String.fromCharCode(...clean.bytes));})()`);
    p1.send({type:'start',kind:'screen',width:320,height:180,fps:3,controlCapable:true,...(expectV2?{profile:'screen'}:{})});
    const nativeScreen=(await p1.event('started',x=>x.kind==='screen')).streamId;
    await when('media.snapshot().streams.some(x=>x.streamId==='+nativeScreen+')','browser sees native stream');
    // Exercise the actual bounded image-element decoder used where older
    // WebKit lacks createImageBitmap. The JPEG is still from a live peer.
    await evaluate('window.__bitmap=globalThis.createImageBitmap;globalThis.createImageBitmap=undefined');
    await gesture('button[data-stream-id="'+nativeScreen+'"]');
    await when('media.snapshot().watchers.some(x=>x.streamId==='+nativeScreen+'&&x.phase==="watching")','browser watch acknowledged');
    const jpg=Buffer.from(jpeg,'base64'),packet=Buffer.alloc(9+jpg.length);
    packet[0]=1;packet.writeUInt32BE(nativeScreen,1);packet.writeUInt32BE(0,5);jpg.copy(packet,9);
    p1.socket.send(packet);
    await when('media.snapshot().watchers.some(x=>x.streamId==='+nativeScreen+'&&x.frames>0)','actual decoded browser JPEG');
    assert.ok(await evaluate('(()=>{const c=media.viewerElement('+nativeScreen+');const p=c.getContext("2d").getImageData(100,60,1,1).data;return p[0]>100&&p[3]===255;})()'));
    await evaluate('globalThis.createImageBitmap=window.__bitmap;delete window.__bitmap');
    await gesture('button.pointer-request-button');
    const pointerReq=await p1.event('control.request',x=>x.requesterId===webId);
    p1.send({type:'control.answer',streamId:nativeScreen,requestId:pointerReq.requestId,allow:true});
    const viewerGrant=await p1.event('control.granted',x=>x.streamId===nativeScreen);
    await when('media.snapshot().grant?.role==="viewer"','native consent for web viewer pointer');
    const point=await evaluate('(()=>{const c=media.viewerElement('+nativeScreen+');c.scrollIntoView({block:"nearest"});const r=c.getBoundingClientRect();return {x:r.left+r.width*.55,y:r.top+r.height*.45};})()');
    await send('Input.dispatchMouseEvent',{type:'mouseMoved',button:'none',...point});
    const pointer=await p1.event('input',x=>x.grantId===viewerGrant.grantId);
    assert.deepEqual(Object.keys(pointer).sort(),['controllerId','grantId','seq','streamId','type','x','y']);
    assert.equal(pointer.controllerId,webId);assert.ok(Math.abs(pointer.x-36044)<2000&&Math.abs(pointer.y-29491)<2000);
    await capture('Takt-Web-Native-Screen-Viewer.png');
    // The same real browser view at a compact mobile viewport, not a mockup.
    await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
    await when('document.documentElement.scrollWidth<=window.innerWidth','mobile media has no horizontal page overflow');
    if(screenshots)await capture('Takt-Web-Mobile-Screen-Viewer.png');
    await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
    await gesture('button.pointer-revoke');
    await p1.event('control.revoked',x=>x.grantId===viewerGrant.grantId);
    p1.send({type:'stop',streamId:nativeScreen});await p1.event('stopped');
    await when('media.snapshot().watchers.length===0','remote source stop removes viewer');
    // Active camera cleanup on hidden-tab lifecycle and explicit rejoin.
    await gesture('button.camera-start');
    await when('media.snapshot().source?.phase==="active"','camera active before hidden event');
    await evaluate(`(()=>{Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});document.dispatchEvent(new Event('visibilitychange'));delete document.hidden;})()`);
    await when('media.snapshot().source===null&&media.snapshot().phase==="idle"','hidden releases capture');
    assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    await until(()=>!p1.participants.some(p=>p.userId===webId),'native sees media disconnect');
    // Reopen video explicitly, no permission until camera is clicked; then
    // an authorized account removal must stop capture immediately.
    await gesture('#media-workspace button.primary');
    await when('media.snapshot().phase==="ready"','explicit media reconnect');
    await gesture('button.camera-start');
    await when('media.snapshot().source?.phase==="active"','camera active before access revoke');
    await action(a,'member.remove',{communityId:cid,userId:webId});
    await when('media.snapshot().source===null&&media.snapshot().phase!=="ready"','revocation stops browser capture');
    assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    assert.equal(await evaluate('window.__audioCalls'),mobileEntry?1:0,'only explicit mic gesture may request microphone, never visual feature');
    await evaluate('window.__timers.forEach(clearInterval)');
    assert.deepEqual(exceptions,[]);
    await send('Browser.close').catch(()=>{});
  } finally {
    debug?.close();
    if(child&&child.exitCode===null){child.kill();await Promise.race([once(child,'exit').catch(()=>{}),delay(3000)]);}
    for(const p of natives)if(p.socket.readyState!==NativeSocket.CLOSED)p.socket.terminate();
    if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}
    store.close();
    if(dirname(realpathSync(profile))===tempRoot&&profile.startsWith(join(tempRoot,'takt-media-chrome-')))
      rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  }
});

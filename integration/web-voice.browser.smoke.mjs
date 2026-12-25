// Opt-in isolated Chromium + synthetic media + two native-protocol peers.
// No physical microphone, real accounts, external host, or persistent test DB.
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
const screenshots=process.env.TAKT_VOICE_SCREENSHOTS;
if(screenshots){assert.ok(isAbsolute(screenshots));mkdirSync(screenshots,{recursive:true});}
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=12000) {
  const end=Date.now()+timeout;
  do {const result=await fn();if(result)return result;await delay(40);}while(Date.now()<end);
  throw new Error('Timed out: '+label);
}
for(const mobileEntry of [false,true]) test(
 `real Chromium ${mobileEntry?'fresh mobile touch':'desktop'} web voice: native peers, permission/mute, gains, devices, text navigation and teardown`,
 {skip:!browser,timeout:120000},async()=>{
  assert.ok(existsSync(browser));
  const tempRoot=realpathSync(tmpdir());
  const profile=mkdtempSync(join(tempRoot,'takt-voice-chrome-'));
  // A generated, non-musical mono test tone, not a recording from a device.
  const wave=join(profile,'synthetic-microphone.wav');
  const samples=48000*2, wav=Buffer.alloc(44+samples*2);
  wav.write('RIFF',0);wav.writeUInt32LE(wav.length-8,4);wav.write('WAVEfmt ',8);
  wav.writeUInt32LE(16,16);wav.writeUInt16LE(1,20);wav.writeUInt16LE(1,22);
  wav.writeUInt32LE(48000,24);wav.writeUInt32LE(96000,28);wav.writeUInt16LE(2,32);wav.writeUInt16LE(16,34);
  wav.write('data',36);wav.writeUInt32LE(samples*2,40);
  for(let i=0;i<samples;i++)wav.writeInt16LE(Math.round(6500*Math.sin(2*Math.PI*440*i/48000)+(expectV2?4500*Math.sin(2*Math.PI*5500*i/48000):0)),44+i*2);
  writeFileSync(wave,wav);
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
    const {communityId:cid}=await action(a,'community.create',{name:'Свои · голосовой тест'});
    for(const guest of [webAccount,b]) {
      const {code}=await action(a,'invite.create',{communityId:cid});
      await action(guest,'invite.accept',{code});
    }
    await action(webAccount,'community.create',{name:'Другой тест'});
    const room=(await call('/api/communities/'+cid,undefined,a.cookie)).data;
    const chid=room.channels.find(ch=>ch.kind==='voice').id;
    const textid=room.channels.find(ch=>ch.kind==='text').id;
    async function native(account,wide=false) {
      const grant=(await call('/api/communities/'+cid+'/channels/'+chid+'/voice-ticket',wide?{version:2}:{},account.cookie)).data;
      const socket=new NativeSocket(origin.replace('https:','wss:')+'/api/communities/'+cid+'/channels/'+chid+'/voice',
        [wide?'takt.voice.pcmu16.v2':'takt.voice.pcmu.v1'],{ca:tls.cert,minVersion:'TLSv1.3',handshakeTimeout:5000,
          headers:{Origin:origin,'X-Takt':'1',Authorization:'TaktVoice '+grant.ticket}});
      const data={socket,ready:null,roster:[],frames:[],received:new Map(),seq:0,bytes:wide?640:320};
      natives.push(data);
      socket.on('error',()=>{});
      socket.on('message',(message,binary)=>{
        if(binary) {const frame=Buffer.from(message),id=frame.readBigUInt64BE(1).toString();data.received.set(id,(data.received.get(id)||0)+1);if(data.frames.length>=150)data.frames.shift();data.frames.push(frame);return;}
        const m=JSON.parse(message.toString());
        if(m.type==='ping')socket.send(JSON.stringify({type:'pong',n:m.n}));
        else if(m.type==='ready'){data.ready=m;data.roster=m.participants;}
        else if(m.type==='roster')data.roster=m.participants;
      });
      await until(()=>data.ready,'native ready');
      return data;
    }
    const p1=await native(a),p2=await native(b,expectV2);
    const webId=webAccount.data.user.id;
    let startupDiagnostics='';
    child=spawn(browser,['--headless=new','--disable-gpu','--no-first-run','--no-default-browser-check',
      '--disable-background-networking','--disable-sync','--disable-component-update','--disable-breakpad',
      '--disable-crash-reporter','--disable-extensions','--disable-default-apps','--no-proxy-server',
      '--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream','--use-file-for-fake-audio-capture='+wave,'--mute-audio',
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
    let touchEntry=mobileEntry;
    async function gesture(selector) {
      const point=await evaluate('(()=>{const el=document.querySelector('+JSON.stringify(selector)+');if(!el||el.disabled)return null;el.scrollIntoView({block:"nearest"});const r=el.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2};})()');
      assert.ok(point,'gesture target missing or disabled: '+selector);
      if(touchEntry){
        await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[point]});
        await send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
      }else{
        await send('Input.dispatchMouseEvent',{type:'mousePressed',button:'left',clickCount:1,...point});
        await send('Input.dispatchMouseEvent',{type:'mouseReleased',button:'left',clickCount:1,...point});
      }
    }
    async function capture(name) {
      if(!screenshots||mobileEntry)return;
      await delay(160);
      const data=await send('Page.captureScreenshot',{format:'png',fromSurface:true});
      writeFileSync(join(screenshots,name),Buffer.from(data.data,'base64'));
    }
    const micSelector='.voice-room-controls button[aria-label="Включить микрофон"]';
    await send('Runtime.enable');await send('Page.enable');
    if(mobileEntry){
      await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true});
      await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
    }
    await when('Boolean(document.querySelector("#auth")&&!document.querySelector("#auth").hidden)','login page');
    await fill('#username',web.username);await fill('#password',web.password);
    if(mobileEntry)await gesture('#submit-auth');else await click('#submit-auth');
    await has('#content','Свои · голосовой тест');
    // Actual browser APIs, with one deliberate denied permission and Chromium's
    // generated (never physical) audio stream for subsequent user gestures.
    await evaluate(`(()=>{const md=navigator.mediaDevices,orig=md.getUserMedia.bind(md);
      window.__gumCalls=0;window.__testStreams=[];window.__denyOnce=true;window.__promptGrace=false;
      md.getUserMedia=async c=>{
        window.__gumCalls++;window.__lastMediaConstraints=c;
        if(window.__denyOnce){window.__denyOnce=false;throw new DOMException('fixture','NotAllowedError');}
        if(window.__promptGrace){
          window.__promptGrace=false;
          // Real mobile OS permission sheets may temporarily hide the page
          // and suspend AudioContext before a granted stream is returned.
          Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});
          document.dispatchEvent(new Event('visibilitychange'));
          window.__voiceGrace=voice.permissionPending()&&voice.session?.permissionHidden&&media.session?.permissionHidden&&voice.session.playbackGate.gain.value===0&&!voice.snapshot()?.micOn&&!media.snapshot().source;
          await voice.session?.ctx.suspend();
          await new Promise(r=>setTimeout(r,150));
          delete document.hidden;document.dispatchEvent(new Event('visibilitychange'));
        }
        const s=await orig(c);window.__testStreams.push(s);
        if(window.__grantWhileHidden){
          window.__grantWhileHidden=false;
          Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});
          document.dispatchEvent(new Event('visibilitychange'));
        }
        return s;
      };
    })()`);
    if(mobileEntry){
      await gesture('#content .open-chat');
      await when('Boolean(document.querySelector("#chat-message"))','fresh mobile chat');
      await gesture('#open-menu');
      await when('document.querySelector("#drawer").open','mobile drawer');
      await gesture('#drawer button.voice-link');
    }else await gesture('button.voice-link');
    await when('voice.snapshot()?.phase==="ready"&&voice.snapshot().participants.length===3&&media.snapshot().phase==="ready"','three-way real browser join');
    assert.equal(await evaluate('window.__gumCalls'),0,'join must not ask for microphone');
    assert.equal(await evaluate('voice.snapshot().micOn'),false);
    const negotiated=await evaluate('voice.snapshot().codec');
    if(expectV2)assert.equal(negotiated,'pcmu16k40');
    assert.ok(await evaluate('voice.session.ws.protocol===(voice.snapshot().codec==="pcmu16k40"?"takt.voice.pcmu16.v2":"takt.voice.pcmu.v1")&&!voice.session.ws.url.includes("?")'));
    if(expectV2){
      // Disable optional hardware/browser processors for the known synthetic
      // high-band tone, via actual settings. No permission is requested here.
      await gesture('.voice-room-controls button[aria-label="Настройки звука"]');
      for(const name of ['Подавление эха','Подавление шума','Автогромкость микрофона']){
        const selector='input[aria-label='+JSON.stringify(name)+']';
        const enabled=await evaluate('(()=>{const e=document.querySelector('+JSON.stringify(selector)+');return e&&!e.disabled&&e.checked;})()');
        if(enabled)await gesture(selector);
      }
      await click('#modal .icon-button');
      assert.equal(await evaluate('window.__gumCalls'),0,'processing settings cannot request capture');
    }
    await gesture(micSelector);
    await when('window.__gumCalls===1&&!voice.snapshot().desiredMic','permission denial keeps mic muted');
    assert.equal(await evaluate('voice.snapshot().micOn'),false);
    await has('.voice-room-intro .call-diagnostic','Доступ к микрофону запрещён');
    // Local output mute is separate from microphone permissions and survives a short OS prompt.
    await gesture('.voice-room-controls .playback');
    assert.ok(await evaluate('voice.snapshot().outputMuted&&voice.session.playbackGate.gain.value===0&&!voice.snapshot().micOn'));
    await evaluate('window.__promptGrace=true');
    await gesture(micSelector);
    await when('voice.snapshot()?.micOn===true&&window.__gumCalls===2','actual fake media permission + authoritative mic ack');
    assert.ok(await evaluate('window.__voiceGrace&&media.snapshot().phase==="ready"&&voice.session.playbackGate.gain.value===0&&voice.snapshot().outputMuted&&!document.hidden'),'temporary permission prompt preserves only inactive ready sessions');
    const nonzero=(x,peer)=>x.length===17+peer.bytes&&x.readBigUInt64BE(1)===BigInt(webId)&&x.subarray(17).some(b=>b!==0xff&&b!==0x7f);
    await until(()=>p1.frames.some(x=>nonzero(x,p1))&&p2.frames.some(x=>nonzero(x,p2)),'both native peers receive nonzero synthetic browser PCMU');
    const sample=p1.frames.find(x=>nonzero(x,p1));
    assert.ok(sample);assert.equal(sample[0],2);
    if(!expectV2)assert.ok(p2.frames.some(x=>x.equals(sample)),'same legacy forwarding matches native packets');
    else {
      const amplitude=(packet,rate,freq)=>{let sin=0,cos=0;const data=packet.subarray(17);for(let i=0;i<data.length;i++){
        const v=(~data[i])&255,n=(((v&15)<<3)+132)<<((v>>4)&7),sample=(v&128?132-n:n-132)/32768;
        const phase=2*Math.PI*freq*i/rate;sin+=sample*Math.sin(phase);cos+=sample*Math.cos(phase);
      }return 2*Math.hypot(sin,cos)/data.length;};
      const high=await until(()=>p2.frames.find(x=>nonzero(x,p2)&&amplitude(x,16000,5500)>.018),'wideband native receives real 5.5kHz audio',5000);
      assert.equal(high.length,657);assert.ok(amplitude(high,16000,440)>.02);assert.ok(amplitude(sample,8000,440)>.02);
      assert.ok(p1.frames.some(x=>x.readUInt32BE(13)===high.readUInt32BE(13)),'version conversion preserves frame sequence');
      console.log('wideband 5.5kHz amplitude',amplitude(high,16000,5500).toFixed(4));
    }
    assert.ok(sample.subarray(17).some(x=>x!==0xff&&x!==0x7f),'browser fake audio was actually encoded');
    await when('voice.snapshot().txFrames>0&&document.querySelector("#voice-flow").textContent.includes("В сеть: ")','actual voice transmit counters');
    // Actual downlink playback graph receives two native-protocol contributors.
    for(const p of [p1,p2])p.socket.send(JSON.stringify({type:'mic',enabled:true}));
    await when('voice.snapshot().participants.filter(p=>p.mic).length===3','three authoritative mic states');
    await evaluate(`(()=>{const s=voice.session;window.__analyser=s.ctx.createAnalyser();window.__analyser.fftSize=256;s.playback.connect(window.__analyser);window.__gateAnalyser=s.ctx.createAnalyser();window.__gateAnalyser.fftSize=256;s.playbackGate.connect(window.__gateAnalyser);})()`);
    const peak=()=>evaluate(`(()=>{const a=new Float32Array(window.__analyser.fftSize);window.__analyser.getFloatTimeDomainData(a);return Math.max(...a.map(Math.abs));})()`);
    const gatePeak=()=>evaluate('(()=>{const a=new Float32Array(window.__gateAnalyser.fftSize);window.__gateAnalyser.getFloatTimeDomainData(a);return Math.max(...a.map(Math.abs));})()');
    async function pulse(peer,count=8,byte=0x85) {
      for(let i=0;i<count;i++){const packet=Buffer.alloc(5+peer.bytes,byte);packet[0]=1;packet.writeUInt32BE(peer.seq++,1);peer.socket.send(packet);await delay(40);}
    }
    await Promise.all([pulse(p1),pulse(p2),until(async()=>await peak()>.03&&await gatePeak()<.001,'actual native audio reaches pre-gate but local output is silent',4000)]);
    assert.ok(await evaluate('voice.snapshot().micOn&&window.__gumCalls===2&&voice.snapshot().outputMuted'));
    await gesture('.voice-room-controls .playback');
    await Promise.all([pulse(p1),pulse(p2),until(async()=>await gatePeak()>.03,'unmuted actual post-gate playback',4000)]);
    assert.ok(await evaluate('voice.snapshot().micOn&&!voice.snapshot().outputMuted&&window.__gumCalls===2'),'output toggle neither changes mic nor requests capture');
    if(mobileEntry){
      touchEntry=false;
      await send('Emulation.setTouchEmulationEnabled',{enabled:false});
      await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
    }
    const p1id=a.data.user.id,p2id=b.data.user.id;
    // Change the visible slider; a local zero gain must not affect a remote
    // mic state or the other participant's playback.
    await fill('input[aria-label="Громкость nova_demo"]','0');
    assert.equal(await evaluate('voice.level('+p1id+').volume'),0);
    await delay(210);
    const quiet=pulse(p1,5);
    await delay(100);
    assert.ok(await peak()<.01,'zero-gain peer silent in actual playback graph');
    await quiet;
    await Promise.all([pulse(p2),until(async()=>await peak()>.03,'other peer still audible',4000)]);
    await fill('input[aria-label="Громкость nova_demo"]','200');
    assert.equal(await evaluate('voice.level('+p1id+').volume'),200);
    await evaluate(`(()=>{[...document.querySelectorAll('.voice-card')].find(x=>x.querySelector('.voice-name')?.textContent==='nova_demo').querySelector('.local-mute').click();})()`);
    assert.equal(await evaluate('voice.level('+p1id+').muted'),true);
    assert.equal(await evaluate('voice.snapshot().participants.find(p=>p.userId==='+p1id+').mic'),true,'local mute must not mute remote participant');
    await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
    await when('!document.querySelector("#notice").textContent','mic toast settled');
    await capture('Takt-Web-Voice-Desktop.png');
    await gesture('.voice-room-controls .playback');
    assert.ok(await evaluate('voice.snapshot().outputMuted&&voice.session.playbackGate.gain.value===0'));
    await gesture('.voice-room-controls button[aria-label="Настройки звука"]');
    await has('#modal','Настройки звука');
    await when('!document.querySelector("select[aria-label=\\"Устройство ввода\\"]").disabled','input devices enumerated');
    const before=await evaluate('window.__gumCalls');
    // Actual selectable synthetic device, when exposed by this Chromium build.
    const device=await evaluate('(()=>{const s=document.querySelector("select[aria-label=\\"Устройство ввода\\"]");return [...s.options].find(o=>o.value)?.value||null;})()');
    assert.ok(device,'fake device exposed for input re-selection');
    await evaluate(`(()=>{const s=document.querySelector('select[aria-label="Устройство ввода"]');s.value=${JSON.stringify(device)};s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
    await when('!voice.snapshot().micOn&&!voice.snapshot().desiredMic&&!voice.snapshot().micPending','input reselect mutes');
    assert.equal(await evaluate('window.__gumCalls'),before,'device selection itself cannot ask for microphone');
    assert.ok(await evaluate('window.__testStreams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    assert.ok(await evaluate('JSON.parse(localStorage.getItem("takt.voice.preferences.v1.'+webId+'")).levels["'+p1id+'"].volume===200'));
    const output=await evaluate(`(()=>{const s=document.querySelector('select[aria-label="Устройство вывода"]');return !s.disabled&&[...s.options].find(o=>o.value)?.value||null;})()`);
    if(output) {
      await evaluate(`(()=>{const s=document.querySelector('select[aria-label="Устройство вывода"]');s.value=${JSON.stringify(output)};s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
      await when(`voice.session.appliedOutput===${JSON.stringify(output)}||voice.prefs.output===""`,'real sink selection or explicit system fallback');
      if(await evaluate('voice.prefs.output!==""'))
        assert.equal(await evaluate('voice.session.ctxSink?voice.session.ctx.sinkId:voice.session.element.sinkId'),output);
      assert.equal(await evaluate('window.__gumCalls'),before,'output choice cannot ask for microphone');
    }
    assert.ok(await evaluate('voice.snapshot().outputMuted&&voice.session.playbackGate.gain.value===0'),'sink change preserves output mute');
    await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true});
    await capture('Takt-Web-Voice-Mobile-Settings.png');
    // Device feature detection must be truthful even on browsers without
    // output selection. Simulate absence in the isolated test page and restore.
    await evaluate(`(()=>{window.__sinkProps=[];
      for(const proto of [AudioContext.prototype,HTMLMediaElement.prototype]){
        window.__sinkProps.push([proto,Object.getOwnPropertyDescriptor(proto,'setSinkId')]);
        Object.defineProperty(proto,'setSinkId',{configurable:true,value:undefined});
      }
      showAudioSettings();
    })()`);
    await when('document.querySelector("#modal").textContent.includes("вывод выбирается в настройках")','unsupported output explicitly shown');
    assert.ok(await evaluate(`document.querySelector('select[aria-label="Устройство вывода"]').disabled`));
    await evaluate(`(()=>{for(const [proto,d] of window.__sinkProps){if(d)Object.defineProperty(proto,'setSinkId',d);else delete proto.setSinkId;}delete window.__sinkProps;showAudioSettings();})()`);
    await click('#modal .icon-button');
    await when('!document.querySelector("#modal").open','settings closed');
    await gesture('.voice-room-controls .playback');
    assert.ok(await evaluate('!voice.snapshot().outputMuted&&voice.session.playbackGate.gain.value===1'));
    await gesture('#open-menu');
    await when('document.querySelector("#drawer").open','mobile drawer visible');
    await evaluate(`(()=>{[...document.querySelectorAll('#drawer .channel-link')].find(x=>x.textContent.trim()==='общий').click();})()`);
    await has('.chat-heading','общий');
    assert.equal(await evaluate('voice.snapshot().phase'),'ready','text navigation must keep voice');
    assert.ok(await evaluate('!document.querySelector("#mobile-voice").hidden'));
    await fill('#chat-message','Голос и текст работают одновременно.');
    await click('.chat-form button[type=submit]');
    await has('.chat-log','Голос и текст работают одновременно.');
    const history=(await call('/api/communities/'+cid+'/channels/'+textid+'/messages',undefined,a.cookie)).data;
    assert.ok(history.messages.some(m=>m.text==='Голос и текст работают одновременно.'));
    await when('!document.querySelector("#notice").textContent','device toast settled');
    await capture('Takt-Web-Voice-Mobile-Chat.png');
    // Return to voice, select system input, explicitly re-enable, then remove
    // membership by an authorized native peer. All fake tracks must end.
    await gesture('#mobile-voice .mobile-voice-open');
    await has('.voice-room-intro','Гостиная');
    await gesture(micSelector);
    await when('voice.snapshot()?.micOn===true','explicit re-enable after device change');
    assert.equal(await evaluate('window.__lastMediaConstraints.audio.deviceId.exact'),device);
    // Simulate unplugging the selected synthetic device in enumerateDevices;
    // no actual OS device is detached or modified.
    await evaluate(`(()=>{const md=navigator.mediaDevices,orig=md.enumerateDevices.bind(md);
      window.__restoreDevices=()=>{md.enumerateDevices=orig;};
      md.enumerateDevices=async()=> (await orig()).filter(d=>d.deviceId!==${JSON.stringify(device)});
      md.dispatchEvent(new Event('devicechange'));
    })()`);
    await when('!voice.snapshot()?.micOn&&!voice.snapshot()?.micPending&&voice.prefs.input===""','selected device disconnect mutes and falls back');
    assert.ok(await evaluate('window.__testStreams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    await evaluate('window.__restoreDevices()');
    await gesture(micSelector);
    await when('voice.snapshot()?.micOn===true','explicit system microphone after synthetic disconnect');
    assert.equal(await evaluate('Boolean(window.__lastMediaConstraints.audio.deviceId)'),false);
    // Positive foreground TX before genuine hidden-page cleanup, then no
    // new packets or device reacquisition after the native peer sees leave.
    const received=()=>p1.received.get(String(webId))||0, prior=received();
    await until(()=>received()>prior+2&&p1.frames.slice(-8).some(x=>nonzero(x,p1)),'fresh nonzero foreground mic frames before hide');
    const callsBeforeHide=await evaluate('window.__gumCalls');
    await evaluate("Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});document.dispatchEvent(new Event('visibilitychange'));");
    await when('document.hidden&&voice.snapshot()===null','hidden tab releases active voice');
    assert.ok(await evaluate('window.__testStreams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    await until(()=>!p1.roster.some(p=>p.userId===webId),'native peers see hidden-tab leave');
    const afterLeave=received();await delay(400);assert.equal(received(),afterLeave,'no outgoing PCMU while hidden after leave');
    await evaluate('delete document.hidden;document.dispatchEvent(new Event("visibilitychange"));');
    await delay(400);assert.equal(received(),afterLeave,'no new PCMU on visible return without explicit rejoin');
    assert.ok(await evaluate('voice.snapshot()===null&&window.__gumCalls==='+callsBeforeHide),'no automatic rejoin or capture after visibility returns');
    // Optional media-element output support can exist while WebKit rejects
    // MediaStream-backed playback. The real audio graph must use the default
    // AudioContext destination rather than failing the entire voice session.
    await evaluate(`(()=>{
      window.__sinkDescriptor=Object.getOwnPropertyDescriptor(AudioContext.prototype,'setSinkId');
      window.__playDescriptor=Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype,'play');
      window.__mediaSinkDescriptor=Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype,'setSinkId');
      Object.defineProperty(AudioContext.prototype,'setSinkId',{configurable:true,value:undefined});
      Object.defineProperty(HTMLMediaElement.prototype,'setSinkId',{configurable:true,value:async()=>{}});
      Object.defineProperty(HTMLMediaElement.prototype,'play',{configurable:true,value:function(){
        if(this.tagName==='AUDIO')return Promise.reject(new DOMException('fixture','NotAllowedError'));
        return window.__playDescriptor.value.call(this);
      }});
    })()`);
    await gesture('.voice-room-controls button.primary');
    await when('voice.snapshot()?.phase==="ready"','explicit rejoin starts muted');
    assert.ok(await evaluate('voice.session.mediaSinkFailed&&voice.session.destination===voice.session.ctx.destination'));
    await has('.voice-room-intro .call-diagnostic','системный выход');
    await evaluate(`(()=>{
      for(const [proto,key,descriptor] of [[AudioContext.prototype,'setSinkId',window.__sinkDescriptor],[HTMLMediaElement.prototype,'play',window.__playDescriptor],[HTMLMediaElement.prototype,'setSinkId',window.__mediaSinkDescriptor]]){
        if(descriptor)Object.defineProperty(proto,key,descriptor);else delete proto[key];
      }
    })()`);
    assert.equal(await evaluate('voice.snapshot().micOn'),false);
    await gesture('#open-menu');
    await when('document.querySelector("#drawer").open','drawer for community switch');
    await gesture('#drawer .rail-community[aria-label="Другой тест"]');
    await has('#content','Другой тест');
    assert.equal(await evaluate('voice.snapshot()'),null,'different community leaves call');
    await until(()=>!p1.roster.some(p=>p.userId===webId),'native peers see switched community');
    await gesture('#open-menu');
    await gesture('#drawer .rail-community[aria-label="Свои · голосовой тест"]');
    await has('#content','Свои · голосовой тест');
    await gesture('#content .voice-join');
    await when('voice.snapshot()?.phase==="ready"','rejoin for logout');
    await gesture('#open-menu');
    await gesture('#drawer #account .profile-button');
    await has('#modal','Моя учётная запись');
    await evaluate(`(()=>{[...document.querySelectorAll('#modal button')].find(x=>x.textContent.trim()==='Выйти на этом устройстве').click();})()`);
    await has('#modal','Завершить сеанс?');
    await click('#modal form button.primary');
    await when('!document.querySelector("#auth").hidden','real logout');
    assert.equal(await evaluate('voice.snapshot()'),null,'logout tears down voice');
    await until(()=>!p1.roster.some(p=>p.userId===webId),'native peers see logout');
    await fill('#username',web.username);await fill('#password',web.password);await click('#submit-auth');
    await has('#content','Свои · голосовой тест');
    await gesture('#content .voice-join');
    await when('voice.snapshot()?.phase==="ready"','explicit rejoin after logout');
    // If the OS grants permission while still hidden, do not keep a track,
    // transmit, or automatically re-enable after returning to the foreground.
    await evaluate('window.__grantWhileHidden=true');
    await gesture(micSelector);
    await when('document.hidden&&voice.snapshot()===null','hidden permission result closes voice');
    assert.ok(await evaluate('window.__testStreams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    await evaluate('delete document.hidden;document.dispatchEvent(new Event("visibilitychange"));');
    await until(()=>!p1.roster.some(p=>p.userId===webId),'hidden grant removed voice peer');
    await gesture('.voice-room-controls button.primary');
    await when('voice.snapshot()?.phase==="ready"','explicit rejoin after hidden grant');
    await gesture(micSelector);
    await when('voice.snapshot()?.micOn===true','explicit mic before revocation');
    await action(a,'member.remove',{communityId:cid,userId:webId});
    await when('voice.snapshot()===null','server revocation tears down voice');
    await until(()=>!p1.roster.some(p=>p.userId===webId),'native peers observe browser removal');
    assert.ok(await evaluate('window.__testStreams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    assert.ok(await evaluate('Object.keys(localStorage).every(k=>k.startsWith("takt.voice.preferences.v1."))'));
    assert.deepEqual(exceptions,[]);
    await send('Browser.close').catch(()=>{});
  } finally {
    debug?.close();
    if(child&&child.exitCode===null){child.kill();await Promise.race([once(child,'exit').catch(()=>{}),delay(3000)]);}
    for(const p of natives)if(p.socket.readyState!==NativeSocket.CLOSED)p.socket.terminate();
    if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}
    store.close();
    if(dirname(realpathSync(profile))===tempRoot&&profile.startsWith(join(tempRoot,'takt-voice-chrome-')))
      rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  }
});

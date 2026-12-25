// Opt-in actual Chromium with a fake native Windows publisher/receiver.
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
const expectV3=process.env.TAKT_EXPECT_V3==='1';
const screenshots=process.env.TAKT_DESKTOP_SCREENSHOTS;
if(screenshots){assert.ok(isAbsolute(screenshots));mkdirSync(screenshots,{recursive:true});}
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=12000) {
  const end=Date.now()+timeout;
  do {const result=await fn();if(result)return result;await delay(40);}while(Date.now()<end);
  throw new Error('Timed out: '+label);
}
for(const mobileEntry of [false,true]) test(
 `real Chromium ${mobileEntry?'fresh mobile touch':'desktop'} attended desktop: fake native receiver, consent + local arm, scoped input and cleanup`,
 {skip:!browser||!expectV3,timeout:150000},async()=>{
  assert.ok(existsSync(browser));
  const tempRoot=realpathSync(tmpdir());
  const profile=mkdtempSync(join(tempRoot,'takt-media-chrome-'));
  const tls=testCertificate();
  const spki=createHash('sha256').update(new X509Certificate(tls.cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
  const store=openAccounts(':memory:');
  const web=creds('mira_demo'),first=creds('nova_demo'),second=creds('kai_demo');
  let server,child,debug,frameTimer;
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
    async function native(account,version) {
      const grant=(await call('/api/communities/'+cid+'/channels/'+chid+'/media-ticket',{version},account.cookie)).data;
      const socket=new NativeSocket(origin.replace('https:','wss:')+'/api/communities/'+cid+'/channels/'+chid+'/media',
        [version===3?'takt.media.jpeg.control.v3':'takt.media.jpeg.v2'],{ca:tls.cert,minVersion:'TLSv1.3',handshakeTimeout:5000,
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
    const p1=await native(a,3),p2=await native(b,2);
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
      const point=await evaluate('(()=>{const el=document.querySelector('+JSON.stringify(selector)+');if(!el||el.disabled)return null;el.scrollIntoView({block:"center"});const r=el.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2};})()');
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
      if(!screenshots)return;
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
    // No physical device is requested by a controller, including after
    // authorization and keyboard focus. The native fake publishes only
    // generated colored JPEG frames, and records structured input messages.
    await evaluate(`(()=>{window.__captureCalls=0;const md=navigator.mediaDevices;
      md.getUserMedia=async()=>{window.__captureCalls++;throw new Error('unexpected capture');};
      Object.defineProperty(md,'getDisplayMedia',{configurable:true,value:async()=>{window.__captureCalls++;throw new Error('unexpected capture');}});
    })()`);
    if(mobileEntry){
      await gesture('#content .open-chat');
      await when('Boolean(document.querySelector("#chat-message"))','fresh mobile chat');
      await gesture('#open-menu');
      await when('document.querySelector("#drawer").open','mobile channel drawer');
      await gesture('#drawer button.voice-link');
    }else await gesture('button.voice-link');
    await when('media.snapshot().phase==="ready"&&media.snapshot().version===3','real negotiated v3 web connection');
    const jpeg=await evaluate(`(()=>{const c=document.createElement('canvas');c.width=320;c.height=180;const ctx=c.getContext('2d');
       return [0,1,2].map(i=>{ctx.fillStyle=['#382c78','#3f4d8c','#265a77'][i];ctx.fillRect(0,0,320,180);ctx.fillStyle='#eed0aa';ctx.fillRect(28+i*50,40,140,85);
       ctx.fillStyle='#11182b';ctx.font='22px sans-serif';ctx.fillText('SYNTHETIC DESKTOP',24,160);
       const raw=Uint8Array.from(atob(c.toDataURL('image/jpeg',.55).split(',')[1]),x=>x.charCodeAt(0));const jpeg=TaktMedia.inspectJpeg(raw,true,'legacy');
       if(!jpeg)throw new Error('invalid test JPEG');return btoa(String.fromCharCode(...jpeg.bytes));});})()`);
    p1.send({type:'start',kind:'screen',width:320,height:180,fps:5,controlCapable:true,profile:'legacy',desktopCapable:true});
    const started=await p1.event('started'),streamId=started.streamId;assert.equal(started.desktopCapable,true);
    await until(()=>p2.streams.some(x=>x.streamId===streamId),'old native sees compatible screen');
    assert.ok(!Object.hasOwn(p2.streams.find(x=>x.streamId===streamId),'desktopCapable'),'old native has unchanged roster');
    let seq=0,frameNo=0;
    const publish=()=>{if(p1.socket.readyState!==NativeSocket.OPEN)return;const data=Buffer.from(jpeg[frameNo++%jpeg.length],'base64'),packet=Buffer.alloc(9+data.length);
      packet[0]=1;packet.writeUInt32BE(streamId,1);packet.writeUInt32BE(seq++,5);data.copy(packet,9);p1.socket.send(packet);};
    publish();frameTimer=setInterval(publish,220);
    const watch='button[data-stream-id="'+streamId+'"]',canvas='[data-peer-stream="'+streamId+'"] canvas.media-frame';
    const requestButton='.desktop-request-button';
    await when('media.snapshot().streams.some(x=>x.streamId==='+streamId+'&&x.desktopCapable)','real desktop-capable metadata');
    await gesture(watch);
    await when('media.snapshot().watchers.some(x=>x.streamId==='+streamId+'&&x.frames>0)','native synthetic screen decoded');
    p2.send({type:'watch',streamId,enabled:true});await p2.event('watching',x=>x.streamId===streamId);
    // Untrusted page.click must never create a desktop request.
    await click(requestButton);await delay(160);
    assert.equal(p1.events.filter(x=>x.type==='desktop.request').length,0);
    await gesture(requestButton);
    const deniedRequest=await p1.event('desktop.request');
    assert.equal(deniedRequest.requesterId,webId);assert.equal(deniedRequest.requesterName,web.username);
    p1.send({type:'desktop.answer',streamId,requestId:deniedRequest.requestId,allow:false});
    await p1.event('desktop.denied',x=>x.requestId===deniedRequest.requestId);
    await when('!media.snapshot().desktopOutgoing&&!media.snapshot().desktopGrant','explicit denial');
    const grantControl=async()=>{
      await when('document.querySelector(".desktop-request-button")&&!document.querySelector(".desktop-request-button").disabled','request available after authoritative roster');
      await gesture(requestButton);
      const req=await p1.event('desktop.request',x=>x.streamId===streamId);
      assert.equal(req.requesterId,webId);
      p1.send({type:'desktop.answer',streamId,requestId:req.requestId,allow:true});
      const grant=await p1.event('desktop.granted',x=>x.requestId===req.requestId);
      assert.equal(grant.expiresIn,60);
      await when('media.snapshot().desktopGrant?.grantId==='+grant.grantId+'&&!media.snapshot().desktopGrant.armed','explicit consent, still unarmed');
      await has('.desktop-control-countdown,.desktop-countdown','Ожидаем');
      return grant;
    };
    const arm=async grant=>{
      p1.send({type:'desktop.arm',streamId,grantId:grant.grantId});
      await p1.event('desktop.armed',x=>x.grantId===grant.grantId);
      await when('media.snapshot().desktopGrant?.armed&&media.snapshot().streams.some(x=>x.streamId==='+streamId+'&&x.desktopArmed)','host separately armed, roster current');
      await has('#desktop-control-countdown','Управление разрешено');
    };
    let activeGrant=await grantControl();
    await gesture(canvas);
    await send('Input.dispatchKeyEvent',{type:'keyDown',key:'a',text:'a',code:'KeyA'});
    await send('Input.dispatchKeyEvent',{type:'keyUp',key:'a',code:'KeyA'});
    await delay(130);
    assert.ok(!p1.events.some(x=>x.type==='desktop.input'),'no input before separate host arm');
    await arm(activeGrant);
    const input=async(type,predicate=()=>true)=>{
      const event=await p1.event('desktop.input',x=>x.grantId===activeGrant.grantId&&x.event.type===type&&predicate(x.event));
      assert.equal(event.controllerId,webId);assert.equal(event.streamId,streamId);
      assert.deepEqual(Object.keys(event).sort(),['controllerId','event','grantId','seq','streamId','type']);
      return event;
    };
    const point=async(fx=.4,fy=.6)=>evaluate('(()=>{const c=document.querySelector('+JSON.stringify(canvas)+');c.scrollIntoView({block:"nearest"});const r=c.getBoundingClientRect();return {x:r.left+r.width*'+fx+',y:r.top+r.height*'+fy+'};})()');
    async function tapAt(p){
      if(mobileEntry){await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[p]});await send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});}
      else {await send('Input.dispatchMouseEvent',{type:'mousePressed',button:'left',clickCount:1,...p});await send('Input.dispatchMouseEvent',{type:'mouseReleased',button:'left',clickCount:1,...p});}
    }
    const actionButton=async label=>{
      const p=await evaluate('(()=>{const b=[...document.querySelectorAll(".desktop-control-panel button")].find(x=>x.textContent.trim()==='+JSON.stringify(label)+');if(!b)return null;b.scrollIntoView({block:"nearest"});const r=b.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2};})()');
      assert.ok(p,'missing control button '+label);await tapAt(p);
    };
    const p=await point();await tapAt(p);
    if(mobileEntry){
      const move=await input('move');
      assert.ok(Math.abs(move.event.x-26214)<2500&&Math.abs(move.event.y-39321)<2500);
      assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.event.type==='click'),'tap selects only');
      await actionButton('Левый клик');const clicked=await input('click',x=>x.button==='left');
      assert.equal(clicked.event.x,move.event.x);assert.equal(clicked.event.y,move.event.y);
      await delay(180);await actionButton('Правый клик');await input('click',x=>x.button==='right');
      await delay(180);await actionButton('Прокрутить ↑');await input('scroll',x=>x.delta===1);
      await delay(180);await actionButton('Касание: прокрутка');
      const swipe=await point(.5,.7);
      await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[swipe]});
      await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[{x:swipe.x,y:swipe.y-55}]});
      await send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
      await input('scroll',x=>x.delta<0);assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.event.type==='click'),'scroll gesture never clicks');
    }else{
      await delay(100);
      assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.event.type==='click'),'first desktop click focuses only');
      await send('Input.dispatchMouseEvent',{type:'mouseMoved',button:'none',...p});
      const move=await input('move');assert.ok(Math.abs(move.event.x-26214)<2500&&Math.abs(move.event.y-39321)<2500);
      await tapAt(p);await input('click',x=>x.button==='left');
      await delay(180);await send('Input.dispatchMouseEvent',{type:'mousePressed',button:'right',clickCount:1,...p});
      await send('Input.dispatchMouseEvent',{type:'mouseReleased',button:'right',clickCount:1,...p});await input('click',x=>x.button==='right');
      await delay(180);await send('Input.dispatchMouseEvent',{type:'mouseWheel',deltaX:0,deltaY:-100,...p});
      await input('scroll',x=>x.delta>0);
      await send('Input.dispatchKeyEvent',{type:'keyDown',key:'a',text:'a',code:'KeyA'});await send('Input.dispatchKeyEvent',{type:'keyUp',key:'a',code:'KeyA'});
      await input('text',x=>x.text==='a');
      await delay(180);await send('Input.dispatchKeyEvent',{type:'keyDown',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39});
      await send('Input.dispatchKeyEvent',{type:'keyUp',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39});
      await input('key',x=>x.key==='ArrowRight');
    }
    // Explicit remote keyboard field; only one trusted typed scalar. No
    // local password, clipboard, multiline text or injected JS event forwarded.
    if(mobileEntry)await delay(350);
    await gesture('.desktop-text-input');
    await when('document.activeElement===document.querySelector(".desktop-text-input")','explicit remote keyboard focused');
    await send('Input.insertText',{text:'Ж'});await input('text',x=>x.text==='Ж');
    await send('Input.insertText',{text:'abc'});await delay(130);
    await evaluate(`(()=>{const e=document.querySelector('.desktop-text-input');e.dispatchEvent(new InputEvent('beforeinput',{inputType:'insertFromPaste',data:'NOT SENT',bubbles:true,cancelable:true}));})()`);
    assert.equal(await evaluate('document.querySelector(".desktop-text-input").value'),'');
    assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.event.type==='text'),'paste and multi-scalar input blocked');
    assert.ok(!p2.events.some(x=>x.type.startsWith('desktop.')),'old peer receives no desktop events');
    // Preserve the focused field and actual canvas even when roster updates.
    await evaluate('window.__controlField=document.querySelector(".desktop-text-input");window.__controlCanvas=document.querySelector('+JSON.stringify(canvas)+');voice.changed();media.changed();');
    assert.ok(await evaluate('document.activeElement===window.__controlField&&window.__controlField.isConnected&&window.__controlCanvas.isConnected&&!!media.snapshot().desktopGrant'));
    assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth'),'mobile control surface no horizontal overflow');
    await capture('Takt-Web-Attended-Control-'+(mobileEntry?'Mobile':'Desktop')+'.png');
    if(!mobileEntry){
      // Real wide-stage chat revokes the native desktop grant before any text focus.
      const beforeGrant=activeGrant.grantId;
      await gesture('.stage-chat-toggle');
      await p1.event('desktop.revoked',x=>x.grantId===beforeGrant);
      await when('activeChat?.aside&&!document.querySelector("#side-chat").hidden&&!media.snapshot().desktopGrant&&!media.viewVisible&&media.snapshot().watchers.some(w=>w.frames>0)','side chat revokes desktop while watching');
      await gesture('#side-chat #chat-message');await send('Input.insertText',{text:'SIDE CHAT ONLY'});
      await gesture('#side-chat .emoji-toggle');await gesture('#side-chat .emoji');
      assert.ok(await evaluate('document.querySelector("#side-chat #chat-message").value.includes("😀")'));
      await delay(150);assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.grantId===beforeGrant),'side-chat input never reaches native');
      await evaluate('showMediaSettings()');await gesture('#modal .line .icon-button');
      assert.ok(await evaluate('activeChat?.aside&&!media.viewVisible&&!media.snapshot().desktopGrant'),'closing settings cannot restore desktop while side chat is open');
      await capture('Takt-Safe-Side-Chat-Desktop.png');
      await gesture('.stage-chat-toggle');
      await when('!activeChat&&document.querySelector("#side-chat").hidden&&media.viewVisible&&!media.snapshot().desktopGrant','explicit side close restores view, not grant');
      await gesture('.stage-chat-toggle');
      await send('Emulation.setDeviceMetricsOverride',{width:1000,height:900,deviceScaleFactor:1,mobile:false});
      await when('!activeChat&&document.querySelector("#side-chat").hidden&&!media.snapshot().desktopGrant','narrow resize safely dismisses side chat');
      await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
      await when('Boolean(document.querySelector(".stage-chat-toggle"))','wide toolbar restored');
      activeGrant=await grantControl();await arm(activeGrant);await gesture('.desktop-text-input');
    }
    // Mere focus loss inside the same room revokes before any local chat.
    await evaluate('document.querySelector(".voice-room-controls button").focus()');
    await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    await when('media.snapshot().desktopGrant===null','same-room focus loss revokes');
    // Outside the card / text navigation means immediate revoke, never a
    // global keyboard hook or input from the local chat composer.
    if(mobileEntry){await gesture('#open-menu');await when('document.querySelector("#drawer").open','channel drawer');}
    await evaluate(`(()=>{const nav=document.querySelector('${mobileEntry?'#drawer':'#navigation'}');[...nav.querySelectorAll('.channel-link')].find(x=>x.textContent.trim()==='общий').click();})()`);
    await has('.chat-heading','общий');
    assert.equal(await evaluate('media.snapshot().desktopGrant'),null);
    await gesture('#chat-message');await send('Input.insertText',{text:'LOCAL CHAT ONLY'});await delay(150);
    assert.ok(!p1.events.some(x=>x.type==='desktop.input'),'no events from local chat or after revoke');
    if(mobileEntry){await gesture('#open-menu');await when('document.querySelector("#drawer").open','return drawer');await gesture('#drawer button.voice-link');}
    else await gesture('button.voice-link');
    await when('media.snapshot().phase==="ready"&&media.snapshot().watchers.some(w=>w.streamId==='+streamId+'&&w.frames>0)','return to current watch');
    activeGrant=await grantControl();await arm(activeGrant);await tapAt(await point());
    // A stalled stream cannot be controlled; no new physical source or
    // buffered events. A fresh grant is required after frame recovery.
    clearInterval(frameTimer);
    await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    await when('media.snapshot().desktopGrant===null','stale frame revokes desktop grant');
    publish();frameTimer=setInterval(publish,220);
    await when('performance.now()-media.session.watchers.get('+streamId+').lastFrameAt<300','fresh screen recovered');
    activeGrant=await grantControl();await arm(activeGrant);await tapAt(await point());
    // Bounded backpressure drops actions, revokes locally, never queues a
    // click behind stale frames. Actual native fake receiver gets only revoke.
    await evaluate('Object.defineProperty(media.session.ws,"bufferedAmount",{configurable:true,get:()=>5000})');
    await actionButton('Левый клик');await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.grantId===activeGrant.grantId&&x.event.type==='click'));
    await evaluate('delete media.session.ws.bufferedAmount');
    await when('media.snapshot().desktopGrant===null','backpressure revoke cleared');
    activeGrant=await grantControl();await arm(activeGrant);await tapAt(await point());
    // Delay delivery of just the real negative watch ACK to the client.
    // A rapid rewatch attempt must not be erased by an older acknowledgement.
    await evaluate(`(()=>{const ws=media.session.ws,receive=ws.onmessage;window.__holdUnwatchAck=null;
      ws.onmessage=e=>{
        if(typeof e.data==='string'){
          const m=JSON.parse(e.data);if(m.type==='watching'&&!m.enabled){window.__holdUnwatchAck=()=>{ws.onmessage=receive;receive.call(ws,e);};return;}
        }receive.call(ws,e);
      };
    })()`);
    await gesture(watch);await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    await when('!media.snapshot().watchers.some(w=>w.streamId==='+streamId+')&&media.snapshot().unwatching.includes('+streamId+')&&!!window.__holdUnwatchAck','unwatch revokes input and pending ACK is visible');
    assert.ok(await evaluate('document.querySelector('+JSON.stringify(watch)+').disabled'));
    await evaluate('media.watch('+streamId+',true)');
    assert.ok(await evaluate('!media.snapshot().watchers.some(w=>w.streamId==='+streamId+')'),'rapid rewatch blocked until authoritative negative ACK');
    await evaluate('window.__holdUnwatchAck();delete window.__holdUnwatchAck');
    await when('!media.snapshot().unwatching.includes('+streamId+')&&!document.querySelector('+JSON.stringify(watch)+').disabled','old watch ACK cleared');
    await gesture(watch);await when('media.snapshot().watchers.some(w=>w.streamId==='+streamId+'&&w.frames>0)','explicit rewatch fresh frames');
    activeGrant=await grantControl();await arm(activeGrant);await tapAt(await point());
    // Expired client deadline refuses actual trusted input, then revokes.
    await evaluate('media.session.desktopGrant.expiresAt=performance.now()-1');await tapAt(await point());
    await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    assert.ok(!p1.events.some(x=>x.type==='desktop.input'&&x.grantId===activeGrant.grantId&&x.event.type==='click'));
    await when('media.snapshot().desktopGrant===null','local expiry cleared');
    activeGrant=await grantControl();await arm(activeGrant);await tapAt(await point());
    await evaluate(`(()=>{Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});document.dispatchEvent(new Event('visibilitychange'));})()`);
    await p1.event('desktop.revoked',x=>x.grantId===activeGrant.grantId);
    await when('media.snapshot().desktopGrant===null&&media.snapshot().phase==="idle"','hidden revokes and disconnects desktop');
    await evaluate('delete document.hidden;document.dispatchEvent(new Event("visibilitychange"));');
    assert.equal(await evaluate('media.snapshot().desktopGrant'),null);assert.equal(await evaluate('window.__captureCalls'),0);
    assert.deepEqual(exceptions,[]);
    await send('Browser.close').catch(()=>{});
  } finally {
    clearInterval(frameTimer);
    debug?.close();
    if(child&&child.exitCode===null){child.kill();await Promise.race([once(child,'exit').catch(()=>{}),delay(3000)]);}
    for(const p of natives)if(p.socket.readyState!==NativeSocket.CLOSED)p.socket.terminate();
    if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}
    store.close();
    if(dirname(realpathSync(profile))===tempRoot&&profile.startsWith(join(tempRoot,'takt-media-chrome-')))
      rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  }
});

// Opt-in actual Chromium friends/profiles/DMs with synthetic accounts.
// Never captures a physical camera, screen, microphone or user account.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomBytes,X509Certificate} from 'node:crypto';
import {spawn} from 'node:child_process';
import {existsSync,mkdtempSync,mkdirSync,readFileSync,realpathSync,rmSync,writeFileSync} from 'node:fs';
import {request} from 'node:https';
import {once} from 'node:events';
import {dirname,isAbsolute,join} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';
import {accountServer,openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

const browser=process.env.TAKT_TEST_BROWSER;

const screenshots=process.env.TAKT_SOCIAL_SCREENSHOTS;
if(screenshots){assert.ok(isAbsolute(screenshots));mkdirSync(screenshots,{recursive:true});}
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=12000) {
  const end=Date.now()+timeout;
  do {const result=await fn();if(result)return result;await delay(40);}while(Date.now()<end);
  throw new Error('Timed out: '+label);
}
for(const mobileEntry of [false,true]) test(
 `real Chromium ${mobileEntry?'fresh mobile touch':'desktop'} social: profile avatar, friendship, private history and revocation`,
 {skip:!browser,timeout:120000},async()=>{
  assert.ok(existsSync(browser));
  const tempRoot=realpathSync(tmpdir());
  const profile=mkdtempSync(join(tempRoot,'takt-social-chrome-'));
  const tls=testCertificate();
  const spki=createHash('sha256').update(new X509Certificate(tls.cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
  let testNow=Math.floor(Date.now()/1000);const store=openAccounts(':memory:',()=>testNow);
  const web=creds('social_alice'),other=creds('social_bob'),third=creds('social_carol');
  let server,child,debug;
  try {
    await store.initialize(web);
    server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const origin='https://127.0.0.1:'+server.address().port;
    async function call(path,body,cookie,status=200) {
      const req=request(origin+path,{ca:tls.cert,minVersion:'TLSv1.3',agent:false,timeout:5000,
        method:body===undefined?'GET':'POST',headers:{...(cookie?{Cookie:cookie}:{}),
          ...(body===undefined?{}:{Origin:origin,'X-Takt':'1','Content-Type':'application/json'})}});
      req.on('timeout',()=>req.destroy(new Error('local HTTPS timeout')));
      const response=once(req,'response');
      req.end(body===undefined?undefined:JSON.stringify(body));
      const [res]=await response;const parts=[];for await(const p of res)parts.push(p);
      const raw=Buffer.concat(parts);assert.equal(res.statusCode,status,'local fixture API failed: '+path+' '+raw.toString('utf8').slice(0,120));
      return {status:res.statusCode,headers:res.headers,raw,data:res.headers['content-type']?.includes('application/json')?JSON.parse(raw):null,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
    }
    const webAccount=await call('/api/login',web),otherAccount=await call('/api/register',other),thirdAccount=await call('/api/register',third);
    const uid=webAccount.data.user.id,bid=otherAccount.data.user.id,cid=thirdAccount.data.user.id;
    const action=async(account,action,params)=>(await call('/api/action',{action,...params},account.cookie)).data;
    await action(webAccount,'community.create',{name:'Social QA'});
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

    await has('#content','Social QA');
    await evaluate("(()=>{window.__captures=0;window.__streams=[];const md=navigator.mediaDevices,original=md.getUserMedia.bind(md);md.getUserMedia=async c=>{window.__captures++;const stream=await original(c);window.__streams.push(stream);return stream;};Object.defineProperty(md,'getDisplayMedia',{configurable:true,value:async()=>{throw new Error('unexpected screen capture');}});})()");
    const openDrawer=async()=>{if(mobileEntry&&!await evaluate('document.querySelector("#drawer").open'))await gesture('#open-menu');};
    const openFriends=async()=>{await openDrawer();await gesture('.friends-nav');await when('social?.loaded&&!social?.dm','friends catalog');};
    const profileEdit=async()=>{await openDrawer();await gesture('#account .profile-button');await gesture('.profile-edit-trigger');await when('!!document.querySelector("#profile-display-name")','profile settings');};
    const contact=(id,r)=>'.contact-card[data-contact-id="'+id+'"][data-relation="'+r+'"]';
    const friendRefresh=async()=>{await when('!document.querySelector(".friends-refresh").disabled','refresh available');await gesture('.friends-refresh');await when('!social.controller&&social.loaded','contacts refreshed');};
    const lookup=async name=>{await fill('#friend-username',name);await gesture('.friend-lookup');await when('!social.lookupController','lookup completed');};
    const png=await evaluate("(()=>{const c=document.createElement('canvas');c.width=14;c.height=10;const x=c.getContext('2d');x.fillStyle='#3949ab';x.fillRect(0,0,14,10);x.fillStyle='#ec9d77';x.fillRect(4,2,6,5);return c.toDataURL('image/png').split(',')[1];})()");
    const file=join(profile,'synthetic-avatar.png'),bad=join(profile,'malformed-avatar.png');writeFileSync(file,Buffer.from(png,'base64'));writeFileSync(bad,Buffer.from('not an image'));
    async function selectFile(path){
      const root=(await send('DOM.getDocument')).root.nodeId;
      const {nodeId}=await send('DOM.querySelector',{nodeId:root,selector:'#avatar-file'});assert.ok(nodeId);
      await send('DOM.setFileInputFiles',{nodeId,files:[path]});
    }
    // Explicit self profile edit; handle remains immutable, hostile-looking text
    // is just literal text throughout the UI.
    await openDrawer();await gesture('#account .profile-button');await gesture('.appearance-trigger');
    await gesture('#modal input[type=checkbox]');
    assert.ok(await evaluate('document.body.classList.contains("dense")'));
    await gesture('#modal input[type=checkbox]');
    assert.ok(await evaluate('!document.body.classList.contains("dense")'));
    await gesture('#modal .line .icon-button');
    await profileEdit();
    const display='Алиса <img src=x onerror=alert(1)>',bio='Синтетический профиль';
    await fill('#profile-display-name',display);await fill('#profile-about',bio);await gesture('.profile-save');
    await has('#profile-status','Профиль сохранён');
    const own=(await call('/api/profile',undefined,webAccount.cookie)).data.profile;
    assert.equal(own.username,web.username);assert.equal(own.displayName,display);assert.equal(own.about,bio);
    assert.equal(await evaluate('document.querySelector(".profile-identity strong").textContent'),display);
    assert.equal(await evaluate('document.querySelectorAll(".profile-identity img").length'),0);
    assert.equal((await call('/api/profiles/'+uid,undefined,thirdAccount.cookie,404)).status,404);
    await selectFile(bad);await has('#avatar-status','JPEG');assert.ok(await evaluate('document.querySelector(".avatar-save").disabled'));
    await selectFile(file);await when('!document.querySelector(".avatar-save").disabled&&Boolean(document.querySelector(".avatar-local-preview"))','local avatar preview');
    assert.equal((await call('/api/profile',undefined,webAccount.cookie)).data.profile.hasAvatar,false,'preview does not upload');
    await gesture('.avatar-save');await has('#avatar-status','Аватар сохранён');
    const saved=(await call('/api/profile',undefined,webAccount.cookie)).data.profile;assert.equal(saved.hasAvatar,true);assert.ok(saved.avatarVersion>0);
    const raw=await call('/api/profiles/'+uid+'/avatar',undefined,webAccount.cookie);
    assert.equal(raw.headers['content-type'],'image/jpeg');assert.equal(raw.headers['cache-control'],'no-store');
    assert.ok(raw.raw.length<=32768&&raw.raw[0]===255&&raw.raw[1]===216);
    assert.equal((await call('/api/profiles/'+uid+'/avatar',undefined,thirdAccount.cookie,404)).status,404);
    await capture('Takt-Social-Profile-'+(mobileEntry?'Mobile':'Desktop')+'.png');
    await gesture('#modal .line .icon-button');
    // Existing opt-in call remains controllable while browsing friends; no
    // automatic mic or extra camera is requested.
    await openDrawer();await gesture('.voice-link');
    await when('voice.snapshot()?.phase==="ready"','explicit voice muted');
    await when('media.snapshot().phase==="ready"||Boolean(document.querySelector("#media-workspace button.primary"))','video connection available'); if(!await evaluate('media.snapshot().phase==="ready"'))await gesture('#media-workspace button.primary');await when('media.snapshot().phase==="ready"','explicit video connection');
    await gesture('.camera-start');await when('media.snapshot().source?.phase==="active"&&media.snapshot().source.sent>=2','synthetic camera active');
    const frames=await evaluate('media.snapshot().source.sent');
    await openFriends();
    await when('voice.snapshot()?.phase==="ready"&&media.snapshot().source?.phase==="active"&&media.snapshot().source.sent>'+String(frames+1),'active explicit call and camera preserved');
    assert.ok(await evaluate('window.__captures===1&&!voice.snapshot().micOn&&!media.snapshot().desktopGrant'));
    if(mobileEntry){await gesture('#mobile-media .media-stop-mobile');await gesture('#mobile-voice .hangup');}
    else {await gesture('#media-strip .media-stop');await gesture('#voice-strip .hangup');}
    await when('voice.snapshot()===null&&media.snapshot().phase==="idle"','call stopped by existing persistent controls');
    assert.ok(await evaluate('window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    // Exact lookup only; never prefix enumeration or implicit friendship.
    await lookup('social_bo');await has('#friend-lookup-result','не найден');
    await lookup('@SOCIAL_BOB');await has('#friend-lookup-result','@social_bob');
    await gesture('#friend-lookup-result .friend-request');await when('Boolean(document.querySelector('+JSON.stringify(contact(bid,'outgoing'))+'))','pending outgoing');
    let incoming=(await call('/api/contacts',undefined,otherAccount.cookie)).data.contacts.find(c=>c.userId===uid);
    assert.equal(incoming.relation,'incoming');assert.equal(incoming.displayName,web.username);assert.equal(incoming.about,'');assert.equal(incoming.hasAvatar,false);
    await action(otherAccount,'contact.accept',{userId:uid});await friendRefresh();
    await when('Boolean(document.querySelector('+JSON.stringify(contact(bid,'friend'))+'))','accepted friend');
    const friendProfile=(await call('/api/profiles/'+uid,undefined,otherAccount.cookie)).data.profile;
    assert.equal(friendProfile.displayName,display);assert.equal(friendProfile.hasAvatar,true);
    assert.equal((await call('/api/profiles/'+uid+'/avatar',undefined,otherAccount.cookie)).headers['cache-control'],'no-store');
    // Incoming request and decline, plus outgoing cancel on another contact.
    await action(thirdAccount,'contact.request',{username:web.username});await friendRefresh();
    await when('Boolean(document.querySelector('+JSON.stringify(contact(cid,'incoming'))+'))','incoming request');
    await gesture(contact(cid,'incoming')+' .contact-decline');
    await when('!social.busy&&!document.querySelector('+JSON.stringify(contact(cid,'incoming'))+')','decline removes request');
    await lookup('social_carol');await gesture('#friend-lookup-result .friend-request');
    await when('Boolean(document.querySelector('+JSON.stringify(contact(cid,'outgoing'))+'))','second outgoing');
    await gesture(contact(cid,'outgoing')+' .contact-cancel');await when('!social.busy&&!document.querySelector('+JSON.stringify(contact(cid,'outgoing'))+')','cancel removes request');
    await capture('Takt-Social-Friends-'+(mobileEntry?'Mobile':'Desktop')+'.png');
    // Real HTTP history paging. Advance only the isolated test clock between
    // batches to honor the per-minute mutation quota while creating fixtures.
    for(let i=0;i<52;i++){
      if(i===25||i===50)testNow+=61;
      await action(otherAccount,'dm.send',{userId:uid,text:'Earlier fixture '+String(i).padStart(2,'0'),clientNonce:randomBytes(16).toString('hex')});
    }
    await gesture(contact(bid,'friend')+' .dm-open');
    await when('social.dm?.loaded&&social.dm.canSend&&social.dm.messages.size===50','latest 50 DMs loaded');
    await gesture('.dm-older');await when('social.dm.messages.size===52&&!social.dm.hasOlder','older messages paged');
    await has('#dm-log','Earlier fixture 00');
    const hostile='<img src=x onerror=alert(2)> Привет!';
    await fill('#dm-message',hostile);await gesture('.dm-send');await has('#dm-send-status','сохранено сервером');await has('#dm-log',hostile);
    const bobHistory=(await call('/api/dms/'+uid+'/messages',undefined,otherAccount.cookie)).data;
    assert.ok(bobHistory.messages.some(m=>m.text===hostile&&m.senderId===uid));
    assert.equal(await evaluate('document.querySelectorAll("#dm-log .message-text img").length'),0);
    // Lose the first real successful send response: same explicit retry nonce,
    // no duplicate. Nothing is queued or sent automatically.
    await evaluate("(()=>{const original=window.fetch.bind(window);window.__realFetch=original;window.__lostOnce=false;window.fetch=async(path,options)=>{const response=await original(path,options);if(path==='/api/action'&&options?.body&&JSON.parse(options.body).action==='dm.send'&&!window.__lostOnce){window.__lostOnce=true;throw new Error('synthetic lost response');}return response;};})()");
    await fill('#dm-message','One idempotent retry');await gesture('.dm-send');await has('#dm-send-status','Повторите');
    const nonce=await evaluate('social.dm.attempt.nonce');assert.ok(/^[a-f0-9]{32}$/.test(nonce));
    await gesture('.dm-send');await has('#dm-send-status','сохранено сервером');
    await evaluate('window.fetch=window.__realFetch');const retried=(await call('/api/dms/'+uid+'/messages',undefined,otherAccount.cookie)).data;
    assert.equal(retried.messages.filter(m=>m.text==='One idempotent retry').length,1);
    await action(otherAccount,'dm.send',{userId:uid,text:'Ответ из другого клиента',clientNonce:randomBytes(16).toString('hex')});
    await when('!document.querySelector(".dm-refresh").disabled','DM refresh available');await gesture('.dm-refresh');await has('#dm-log','Ответ из другого клиента');
    assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth&&document.querySelector("#dm-log").scrollWidth<=document.querySelector("#dm-log").clientWidth+1'));
    assert.equal((await call('/api/dms/'+bid+'/messages',undefined,thirdAccount.cookie,404)).status,404);
    const oldest=bobHistory.messages[0].id;
    assert.equal((await call('/api/dms/'+bid+'/messages/before/'+oldest,undefined,thirdAccount.cookie,404)).status,404);
    await capture('Takt-Social-DM-'+(mobileEntry?'Mobile':'Desktop')+'.png');
    // Revoke friendship remotely while chat is open; authorized existing
    // transcript remains, live private profile/compose access is removed.
    await action(otherAccount,'contact.remove',{userId:uid});
    await when('!document.querySelector(".dm-refresh").disabled','refresh ready after remove');await gesture('.dm-refresh');
    await when('social.dm?.loaded&&!social.dm.canSend&&document.querySelector("#dm-message").disabled','readonly after remote remove');
    await has('#dm-log',hostile);
    assert.equal((await call('/api/action',{action:'dm.send',userId:uid,text:'must not send',clientNonce:randomBytes(16).toString('hex')},otherAccount.cookie,404)).status,404);
    await gesture('.dm-back');await when('social?.loaded&&!social.dm','back to friends');
    assert.equal(await evaluate('document.querySelectorAll(".contact-card[data-contact-id=\\"'+bid+'\\"]").length'),0);
    // Explicit block and unblock; no automatic friendship on unblock.
    await lookup('social_bob');await gesture('#friend-lookup-result .contact-block');await gesture('.social-confirm');
    await when('Boolean(document.querySelector('+JSON.stringify(contact(bid,'blocked'))+'))','block reflected');
    assert.equal((await call('/api/contacts/lookup',{username:web.username},otherAccount.cookie,404)).status,404);
    await gesture(contact(bid,'blocked')+' .contact-unblock');
    await when('!social.busy&&!document.querySelector('+JSON.stringify(contact(bid,'blocked'))+')','unblocked');
    await action(otherAccount,'contact.request',{username:web.username});await friendRefresh();
    await when('Boolean(document.querySelector('+JSON.stringify(contact(bid,'incoming'))+'))','new incoming');
    await gesture(contact(bid,'incoming')+' .contact-accept');
    await when('Boolean(document.querySelector('+JSON.stringify(contact(bid,'friend'))+'))','accepted via browser');
    await gesture(contact(bid,'friend')+' .contact-remove');await gesture('.social-confirm');
    await when('!social.busy&&!document.querySelector('+JSON.stringify(contact(bid,'friend'))+')','browser removes friendship');
    const preserved=(await call('/api/dms/'+uid+'/messages',undefined,otherAccount.cookie)).data;assert.equal(preserved.canSend,false);assert.ok(preserved.messages.some(m=>m.text===hostile));
    await profileEdit();await gesture('.avatar-remove');await has('#avatar-status','Аватар удалён');
    assert.equal((await call('/api/profile',undefined,webAccount.cookie)).data.profile.hasAvatar,false);
    await gesture('#modal .line .icon-button');
    // Explicit logout clears all private social/profile state.
    await openDrawer();await gesture('#account .profile-button');
    await evaluate('Array.from(document.querySelectorAll("#modal button")).find(b=>b.textContent.trim()==="Выйти на этом устройстве").click()');
    await has('#modal','Завершить сеанс');await gesture('#modal form button.primary');
    await when('!document.querySelector("#auth").hidden','logged out');
    assert.ok(await evaluate('social===null&&selfProfile===null&&!document.querySelector("#dm-log")&&window.__captures===1'));
    assert.deepEqual(exceptions,[]);
    await send('Browser.close').catch(()=>{});

  } finally {
    debug?.close();
    if(child&&child.exitCode===null){child.kill();await Promise.race([once(child,'exit').catch(()=>{}),delay(3000)]);}
    if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}
    store.close();
    if(dirname(realpathSync(profile))===tempRoot&&profile.startsWith(join(tempRoot,'takt-social-chrome-')))
      rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  }
});

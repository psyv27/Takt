// Opt-in actual Chromium room catalog/search with synthetic member accounts.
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

const screenshots=process.env.TAKT_ROOM_SCREENSHOTS;
if(screenshots){assert.ok(isAbsolute(screenshots));mkdirSync(screenshots,{recursive:true});}
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
async function until(fn,label,timeout=12000) {
  const end=Date.now()+timeout;
  do {const result=await fn();if(result)return result;await delay(40);}while(Date.now()<end);
  throw new Error('Timed out: '+label);
}
for(const mobileEntry of [false,true]) test(
 `real Chromium ${mobileEntry?'fresh mobile touch':'desktop'} rooms: authorized names, Unicode search, precise selection and lifecycle`,
 {skip:!browser,timeout:120000},async()=>{
  assert.ok(existsSync(browser));
  const tempRoot=realpathSync(tmpdir());
  const profile=mkdtempSync(join(tempRoot,'takt-room-chrome-'));
  const tls=testCertificate();
  const spki=createHash('sha256').update(new X509Certificate(tls.cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
  const store=openAccounts(':memory:');
  const web=creds('room_owner'),other=creds('room_other');
  let server,child,debug;
  const reads=[];
  try {
    await store.initialize(web);
    server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const origin='https://127.0.0.1:'+server.address().port;
    server.prependListener('request',req=>{if(req.method==='GET'&&/^\/api\/communities(?:\/\d+)?$/.test(req.url))reads.push(req.url);});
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
    const webAccount=await call('/api/login',web),otherAccount=await call('/api/register',other);
    const action=async(account,action,params)=>(await call('/api/action',{action,...params},account.cookie)).data;
    const {communityId:c1}=await action(webAccount,'community.create',{name:'İstək · Друзья ТАКТ'});
    const {communityId:c2}=await action(otherAccount,'community.create',{name:'BETA — Игровая компания'});
    const {communityId:privateId}=await action(otherAccount,'community.create',{name:'СЕКРЕТ — закрытая группа'});
    const invite=await action(otherAccount,'invite.create',{communityId:c2});
    await action(webAccount,'invite.accept',{code:invite.code});
    await action(webAccount,'channel.create',{communityId:c1,name:'Общий зал',kind:'text'});
    await action(webAccount,'channel.create',{communityId:c1,name:'ВЕЧЕРНИЙ   ЧАТ',kind:'voice'});
    await action(otherAccount,'channel.create',{communityId:c2,name:'Общий зал',kind:'voice'});
    await action(otherAccount,'channel.create',{communityId:c2,name:'ИГРА  Alpha',kind:'text'});
    await action(otherAccount,'channel.create',{communityId:privateId,name:'Приватная комната',kind:'voice'});
    const one=(await call('/api/communities/'+c1,undefined,webAccount.cookie)).data,two=(await call('/api/communities/'+c2,undefined,webAccount.cookie)).data;
    const c1Text=one.channels.find(c=>c.name==='Общий зал').id,c1Voice=one.channels.find(c=>c.name.startsWith('ВЕЧЕРНИЙ')).id;
    const c2Voice=two.channels.find(c=>c.name==='Общий зал').id,c2Text=two.channels.find(c=>c.name.startsWith('ИГРА')).id;
    const visible=(await call('/api/communities',undefined,webAccount.cookie)).data.communities;
    assert.equal(visible.find(c=>c.id===privateId).role,'admin','owner metadata exists but must never enter member search');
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
    await has('#content','Друзья ТАКТ');
    // Only a later explicit camera action uses Chromium's generated device.
    // Search and selection themselves request neither camera nor microphone.
    await evaluate(`(()=>{window.__captureCalls=0;window.__streams=[];const md=navigator.mediaDevices,original=md.getUserMedia.bind(md);
      md.getUserMedia=async c=>{window.__captureCalls++;const stream=await original(c);window.__streams.push(stream);return stream;};
      Object.defineProperty(md,'getDisplayMedia',{configurable:true,value:async()=>{throw new Error('unexpected display capture');}});
    })()`);
    const openSearch=async()=>{
      if(mobileEntry){await gesture('#open-menu');await when('document.querySelector("#drawer").open','mobile sidebar');}
      await gesture('.room-search-trigger');
      await when('document.querySelector("#modal").open&&!document.querySelector("#room-search-status").textContent.includes("Проверяем")','authorized catalog fetched');
      assert.ok(await evaluate('document.querySelector("#room-search-input").getBoundingClientRect().width>100'));
    };
    const search=async query=>{await fill('#room-search-input',query);};
    const results=()=>evaluate('Array.from(document.querySelectorAll("#room-search-results .room-search-result"),x=>({communityId:x.dataset.communityId,roomId:x.dataset.roomId||null,kind:x.dataset.resultKind,text:x.textContent}))');
    const roomButton=(id,kind)=>'.room-search-result[data-room-id="'+id+'"][data-result-kind="'+kind+'"]';
    const communityButton=id=>'.room-search-result[data-community-id="'+id+'"][data-result-kind="community"]';
    const detailRequests=()=>reads.filter(path=>/^\/api\/communities\/\d+$/.test(path)).length;
    const before=detailRequests();
    await openSearch();
    await search('  друзья   тАкТ  ');
    assert.ok((await results()).some(x=>x.communityId===String(c1)&&x.kind==='community'));
    await search('  istək  ');
    assert.ok((await results()).some(x=>x.communityId===String(c1)&&x.kind==='community'),'Unicode dotted-I and case folding');
    await search('  сЕкРеТ  ');assert.deepEqual(await results(),[],'nonmember admin metadata excluded');
    await has('#room-search-results','Ничего не найдено');
    await search('Приватная комната');assert.deepEqual(await results(),[],'private room not searchable');
    assert.equal(detailRequests(),before,'search filters loaded catalog without detail discovery');
    await gesture('.room-search-clear');assert.equal(await evaluate('document.querySelector("#room-search-input").value'),'');
    await search('beta');
    assert.ok((await results()).some(x=>x.communityId===String(c2)&&x.kind==='community'),'other authorized community name visible');
    assert.ok(!(await results()).some(x=>x.roomId===String(c2Voice)),'unloaded rooms not invented');
    await gesture(communityButton(c2));await has('#content','BETA — Игровая компания');
    await when('currentCommunity?.id==='+c2,'selected actual second community');
    assert.ok(await evaluate('voice.snapshot()===null&&media.snapshot().phase==="idle"&&window.__captureCalls===0'));
    // Both visited channels now have the same name but retain type/context/id.
    await openSearch();await search('  ОБЩИЙ    зал  ');
    let duplicate=await results();assert.equal(duplicate.length,2);
    assert.ok(duplicate.some(x=>x.roomId===String(c1Text)&&x.kind==='text'&&x.text.includes('Друзья ТАКТ')));
    assert.ok(duplicate.some(x=>x.roomId===String(c2Voice)&&x.kind==='voice'&&x.text.includes('Игровая компания')));
    assert.ok(await evaluate('document.querySelector("#room-search-results").scrollWidth<=document.querySelector("#room-search-results").clientWidth+1&&document.documentElement.scrollWidth<=window.innerWidth'));
    await capture('Takt-Room-Catalog-'+(mobileEntry?'Mobile':'Desktop')+'.png');
    await search('  вечЕРНИЙ чат  ');
    assert.equal((await results())[0].roomId,String(c1Voice));
    // Actual keyboard Enter selects a room but never joins voice automatically.
    await gesture('#room-search-input');
    await send('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await send('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await when('voiceView?.channelId==='+c1Voice+'&&!document.querySelector("#modal").open','precise voice preview selected');
    assert.ok(await evaluate('voice.snapshot()===null&&media.snapshot().phase==="idle"&&window.__captureCalls===0'));
    await has('.voice-room-intro','ВЕЧЕРНИЙ');
    assert.ok(await evaluate('Array.from(document.querySelectorAll(".voice-link[aria-current]")).some(x=>x.textContent.includes("ВЕЧЕРНИЙ"))'));
    // Explicitly activate the ordinary voice and video routes, then select the
    // same room from search: the current video DOM never detaches/reacquires.
    await gesture('.voice-room-controls button.primary');
    await when('voice.snapshot()?.phase==="ready"','explicit voice join only');
    await gesture('#media-workspace button.primary');
    await when('media.snapshot().phase==="ready"','explicit media join only');
    await gesture('.camera-start');
    await when('media.snapshot().source?.phase==="active"&&media.snapshot().source.sent>=2','explicit synthetic camera active');
    const videoTime=await evaluate(`(()=>{const v=media.session.source.video;window.__roomVideo=v;window.__detached=0;window.__roomObserver=new MutationObserver(rs=>{for(const r of rs)for(const n of r.removedNodes)if(n===v||(n.nodeType===1&&n.contains(v)))window.__detached++;});
      window.__roomObserver.observe(document.body,{childList:true,subtree:true});return v.currentTime;})()`);
    await openSearch();await search('вечерний чат');await gesture(roomButton(c1Voice,'voice'));
    await when('!document.querySelector("#modal").open&&voiceView?.channelId==='+c1Voice+'&&media.snapshot().source?.phase==="active"&&window.__roomVideo.currentTime>'+String(videoTime+.25),'same room search preserves active source');
    assert.ok(await evaluate('window.__roomVideo===media.session.source.video&&window.__roomVideo.isConnected&&window.__detached===0&&window.__captureCalls===1'));
    await evaluate('window.__roomObserver.disconnect()');
    // Another voice room is only selected, not joined; prior source stops
    // and no previously granted device is automatically enabled.
    await openSearch();await search('общий зал');await gesture(roomButton(c2Voice,'voice'));
    await when('voiceView?.channelId==='+c2Voice+'&&voice.snapshot()===null&&media.snapshot().phase==="idle"','new voice room preview leaves prior call');
    assert.ok(await evaluate('window.__captureCalls===1&&window.__streams.every(s=>s.getTracks().every(t=>t.readyState==="ended"))'));
    // Revocation while the search modal is open is checked again on select.
    // The service owner retains admin metadata, but not member room access.
    await openSearch();await search('ИГРА alpha');assert.ok((await results()).some(x=>x.roomId===String(c2Text)));
    await action(otherAccount,'member.remove',{communityId:c2,userId:webAccount.data.user.id});
    await gesture(roomButton(c2Text,'text'));
    await when('currentCommunity?.id==='+c2+'&&currentCommunity.role==="admin"','fresh access check detects removed membership');
    assert.ok(await evaluate('activeChat===null&&voiceView===null&&!roomCatalog.has('+c2+')'));
    await openSearch();await search('игра alpha');assert.deepEqual(await results(),[],'removed room no longer in catalog');
    await search('ОбЩиЙ зал');duplicate=await results();assert.equal(duplicate.length,1);assert.equal(duplicate[0].roomId,String(c1Text));
    await gesture(roomButton(c1Text,'text'));
    await when('activeChat?.channelId==='+c1Text,'precise actual text room selection');
    await has('.chat-heading','Общий зал');
    assert.ok(await evaluate('voice.snapshot()===null&&media.snapshot().phase==="idle"&&window.__captureCalls===1'));
    assert.ok(!reads.includes('/api/communities/'+privateId),'never fetched nonmember private details');
    // Explicit actual logout clears session-scoped search names and results.
    if(mobileEntry)await gesture('#open-menu');
    await gesture('#account .profile-button');
    await evaluate('Array.from(document.querySelectorAll("#modal button")).find(b=>b.textContent.trim()==="Выйти на этом устройстве").click()');
    await has('#modal','Завершить сеанс?');await gesture('#modal form button.primary');
    await when('!document.querySelector("#auth").hidden','logged out');
    assert.ok(await evaluate('roomCatalog.size===0&&roomSearch===null'));
    assert.deepEqual(exceptions,[]);
    await send('Browser.close').catch(()=>{});
  } finally {
    debug?.close();
    if(child&&child.exitCode===null){child.kill();await Promise.race([once(child,'exit').catch(()=>{}),delay(3000)]);}
    if(server){const done=new Promise(r=>server.close(r));server.closeAllConnections();await done;}
    store.close();
    if(dirname(realpathSync(profile))===tempRoot&&profile.startsWith(join(tempRoot,'takt-room-chrome-')))
      rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  }
});

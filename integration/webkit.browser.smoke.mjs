// Opt-in: TAKT_TEST_PLAYWRIGHT points to an isolated official Playwright package.
// Uses real WebKit (not a user-agent override), only in-memory synthetic accounts
// and loopback HTTPS. Never grants or opens physical media devices.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {isAbsolute} from 'node:path';
import {accountServer,openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

const external=process.env.TAKT_TEST_PLAYWRIGHT;
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
test('real WebKit registration and dual browser WebSocket admission',{skip:!external,timeout:90000},async()=>{
  assert.ok(isAbsolute(external));
  const {webkit}=createRequire(import.meta.url)(external);
  const store=openAccounts(':memory:');
  let server,browser,context;
  const evidence=[];
  try {
    await store.initialize(creds('webkit_owner'));
    server=accountServer(store,{...testCertificate(),origin:'https://127.0.0.1:0'});
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin='https://127.0.0.1:'+server.address().port;
    // Sanitized transport metadata only; never inspect credentials, cookie
    // values, ticket values, bodies or media.
    server.prependListener('request',(req,res)=>{
      if(req.method==='POST'&&(/\/api\/(?:register|login)$|-(?:web-)?ticket$/.test(req.url))){
        const e={kind:req.url.endsWith('voice-web-ticket')?'voice-ticket':req.url.endsWith('media-web-ticket')?'media-ticket':'auth',
          origin:req.headers.origin===origin,marker:req.headers['x-takt']==='1',site:req.headers['sec-fetch-site']||'absent'};
        res.once('finish',()=>e.status=res.statusCode);evidence.push(e);
      }
    });
    server.prependListener('upgrade',req=>{
      const e={kind:req.url.endsWith('/media-web')?'media-wss':'voice-wss',origin:req.headers.origin===origin,
        cookie:typeof req.headers.cookie==='string',site:req.headers['sec-fetch-site']||'absent',
        protocolLines:req.headersDistinct['sec-websocket-protocol']?.length||0};
      evidence.push(e);
    });
    browser=await webkit.launch({headless:true});
    // The generated certificate exception applies only to this ephemeral
    // loopback server, never to production or the system trust store.
    context=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:390,height:844}});
    const page=await context.newPage();
    const exceptions=[];
    page.on('pageerror',e=>exceptions.push(e.name));
    await page.goto(origin,{waitUntil:'domcontentloaded'});
    await page.waitForSelector('#auth:not([hidden])');
    const guest=creds('webkit_guest');
    await page.locator('#switch-auth').click();
    await page.locator('#username').fill(guest.username);
    await page.locator('#password').fill(guest.password);
    await page.locator('#submit-auth').click();
    await page.waitForSelector('#panel:not([hidden])');
    const room=await page.evaluate(async()=>{
      const {communityId}=await api('action',{action:'community.create',name:'WebKit fixture'});
      const c=await api('communities/'+communityId);
      return {communityId,channelId:c.channels.find(x=>x.kind==='voice').id};
    });
    const caps=await page.evaluate(()=>({secure:isSecureContext,media:!!navigator.mediaDevices,
      audioContext:typeof (globalThis.AudioContext||globalThis.webkitAudioContext)==='function',
      worklet:typeof AudioWorkletNode==='function',camera:typeof navigator.mediaDevices?.getUserMedia==='function',
      display:typeof navigator.mediaDevices?.getDisplayMedia==='function',bitmap:typeof createImageBitmap==='function'}));
    assert.ok(caps.secure);console.log('WebKit capabilities',JSON.stringify(caps));
    // Issue both real same-origin, CSRF-bound tickets concurrently and open
    // real browser WebSockets using exact production subprotocols. The
    // desktop WebKit port may lack all WebAudio/capture APIs; admission itself
    // must remain interoperable independently of hardware or driver support.
    const result=await page.evaluate(async({communityId,channelId})=>{
      const base='communities/'+communityId+'/channels/'+channelId+'/';
      const open=async(kind,protocol,prefix)=>{
        const data=await api(base+kind+'-web-ticket',{});
        return new Promise(resolve=>{
          const ws=new WebSocket('wss://'+location.host+'/api/'+base+kind+'-web',[protocol,prefix+data.ticket]);
          let settled=false;
          const finish=(ok,stage)=>{if(settled)return;settled=true;clearTimeout(timer);resolve({ok,stage});};
          const timer=setTimeout(()=>finish(false,'timeout'),10000);
          ws.onmessage=e=>{
            if(typeof e.data!=='string')return;
            const m=JSON.parse(e.data);
            if(m.type==='ready')finish(ws.protocol===protocol,'ready');
            if(m.type==='ping')ws.send(JSON.stringify({type:'pong',n:m.n}));
          };
          ws.onerror=()=>finish(false,'error');ws.onclose=e=>finish(false,'close-'+e.code);
          (globalThis.__fixtureSockets||=[]).push(ws);
        });
      };
      return Promise.all([open('voice','takt.voice.pcmu.v1','takt.voice.ticket.'),
        open('media','takt.media.jpeg.v1','takt.media.ticket.')]);
    },room);
    console.log('WebKit sanitized admission',JSON.stringify({result,evidence}));
    assert.deepEqual(result,[{ok:true,stage:'ready'},{ok:true,stage:'ready'}]);
    assert.deepEqual(exceptions,[]);
    await page.evaluate(()=>{for(const s of globalThis.__fixtureSockets)s.close(1000);});
  }finally{
    if(context)await context.close();
    if(browser)await browser.close();
    if(server){const done=new Promise(resolve=>server.close(resolve));server.closeAllConnections();await done;}
    store.close();
  }
});
// Opt-in: TAKT_TEST_BROWSER must be the path to Chrome or Chromium/Edge.
// Uses a new temporary browser profile, generated TLS key and local service.
// Never accepts a certificate exception for a real server or changes OS trust.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, randomBytes, X509Certificate } from 'node:crypto';
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { dirname, isAbsolute, join } from 'node:path';
import { tmpdir } from 'node:os';
import { setTimeout as delay } from 'node:timers/promises';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

const browser = process.env.TAKT_TEST_BROWSER;
// Optional screenshots are of this isolated, synthetic test database only.
const screenshots = process.env.TAKT_TEST_SCREENSHOTS;
if (screenshots) {
  assert.ok(isAbsolute(screenshots), 'Screenshot directory must be an absolute test path');
  mkdirSync(screenshots, {recursive:true});
}
async function waitFor(check, description, timeout = 12_000) {
  const until = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(75);
  } while (Date.now() < until);
  throw new Error('Timed out: ' + description);
}

test('browser: registration, channels, one-use invite, membership and administration',
  {skip: !browser, timeout: 90_000}, async () => {
    assert.ok(existsSync(browser), 'Browser executable not found');
    const tempRoot = realpathSync(tmpdir());
    const profile = mkdtempSync(join(tempRoot, 'takt-chromium-test-'));
    const tls = testCertificate();
    const spki = createHash('sha256').update(new X509Certificate(tls.cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
    const store = openAccounts(':memory:');
    const owner = {username:'web_owner', password:randomBytes(24).toString('base64url')};
    const creator = {username:'mira_demo', password:randomBytes(24).toString('base64url')};
    const member = {username:'nova_demo', password:randomBytes(24).toString('base64url')};
    let server, child, ws;
    try {
      await store.initialize(owner);
      server = accountServer(store, {...tls, origin:'https://127.0.0.1:0'});
      server.listen(0, '127.0.0.1');
      await once(server, 'listening');
      const origin = `https://127.0.0.1:${server.address().port}`;
      const registerOrigins = [];
      // Inspect only the authentication gate, never credentials, cookies or bodies.
      server.prependListener('request', req => {
        if (req.method === 'POST' && req.url === '/api/register')
          registerOrigins.push({sameOrigin:req.headers.origin===origin, marker:req.headers['x-takt']==='1'});
      });
      let startupDiagnostics = '';
      child = spawn(browser, [
        '--headless=new', '--disable-gpu', '--no-first-run', '--no-default-browser-check',
        '--disable-background-networking', '--disable-sync', '--disable-component-update',
        '--disable-breakpad', '--disable-crash-reporter',
        '--disable-extensions', '--disable-default-apps', '--no-proxy-server',
        '--remote-debugging-address=127.0.0.1', '--remote-debugging-port=0',
        '--user-data-dir=' + profile, '--ignore-certificate-errors-spki-list=' + spki,
        '--window-size=1200,900', origin,
      ], {windowsHide:true, stdio:['ignore','ignore','pipe']});
      child.stderr.on('data', chunk => {
        if (startupDiagnostics.length < 2000) startupDiagnostics += chunk.toString().slice(0, 2000);
      });
      child.on('error', () => {});
      const activePort = join(profile, 'DevToolsActivePort');
      const port = await waitFor(() => {
        if (child.exitCode !== null) throw new Error('Browser exited (' + child.exitCode + '): ' + startupDiagnostics.trim());
        if (!existsSync(activePort)) return null;
        const line = readFileSync(activePort, 'utf8').split(/\r?\n/)[0];
        return /^\d{2,5}$/.test(line) ? line : null;
      }, 'browser debugging port');
      const target = await waitFor(async () => {
        const response = await fetch(`http://127.0.0.1:${port}/json/list`, {signal:AbortSignal.timeout(3000)});
        return (await response.json()).find(page => page.type === 'page' && page.url.startsWith(origin));
      }, 'local Takt tab');
      const debugUrl = new URL(target.webSocketDebuggerUrl);
      assert.equal(debugUrl.hostname,'127.0.0.1');
      ws = new WebSocket(debugUrl.href);
      await new Promise((resolve,reject) => {
        ws.addEventListener('open',resolve,{once:true});
        ws.addEventListener('error',reject,{once:true});
      });
      let nextId = 0;
      const pending = new Map();
      const exceptions = [];
      ws.addEventListener('message', event => {
        const message = JSON.parse(event.data);
        if (message.method === 'Runtime.exceptionThrown') exceptions.push('uncaught web JavaScript exception');
        const entry = pending.get(message.id);
        if (!entry) return;
        pending.delete(message.id);
        clearTimeout(entry.timer);
        if (message.error) entry.reject(new Error('Browser protocol error'));
        else entry.resolve(message.result);
      });
      const send = (method, params = {}) => new Promise((resolve, reject) => {
        const id = ++nextId;
        const timer = setTimeout(() => {pending.delete(id); reject(new Error('Browser command timed out'));}, 5000);
        pending.set(id,{resolve,reject,timer});
        ws.send(JSON.stringify({id,method,params}));
      });
      const evaluate = async expression => {
        const response = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
        if (response.exceptionDetails) throw new Error('Browser evaluation failed');
        return response.result.value;
      };
      await send('Runtime.enable');
      await send('Page.enable');
      const when = (expression, label) => waitFor(() => evaluate(expression), label);
      const visible = selector => when(`!!document.querySelector(${JSON.stringify(selector)}) && !document.querySelector(${JSON.stringify(selector)}).hidden`, selector);
      const hasText = (selector, text) => when(`document.querySelector(${JSON.stringify(selector)})?.textContent.includes(${JSON.stringify(text)})`, selector + ' state');
      const click = selector => evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
      const clickText = async (selector, text) => {
        const found = await evaluate(`(() => {const b = [...document.querySelectorAll(${JSON.stringify(selector)})].find(x=>x.textContent.trim()===${JSON.stringify(text)}); if(!b)return false; b.click(); return true;})()`);
        assert.ok(found,'button not found: ' + text);
      };
      const fill = (selector, value) => evaluate(`document.querySelector(${JSON.stringify(selector)}).value=${JSON.stringify(value)}; void 0`);
      async function auth(credentials, register) {
        await visible('#auth');
        if (register) await click('#switch-auth');
        await fill('#username', credentials.username);
        await fill('#password', credentials.password);
        await click('#submit-auth');
        await visible('#panel');
        await hasText('#account', credentials.username);
      }
      async function logout(credentials) {
        await clickText('#account button .details strong', credentials.username);
        await hasText('#modal','Моя учётная запись');
        await clickText('#modal button','Выйти на этом устройстве');
        await hasText('#modal','Завершить сеанс?');
        await click('#modal form button.primary');
        await visible('#auth');
      }
      async function formWithText(value) {
        await visible('#modal[open]');
        await fill('#modal form input', value);
        await click('#modal form button.primary');
      }

      async function capture(name) {
        if (!screenshots) return;
        await delay(180);
        const image = await send('Page.captureScreenshot',{format:'png',fromSurface:true});
        writeFileSync(join(screenshots,name),Buffer.from(image.data,'base64'));
      }
      async function sendText(text) {
        await fill('#chat-message',text);
        await evaluate('document.querySelector("#chat-message").dispatchEvent(new Event("input",{bubbles:true}))');
        await click('.chat-form button[type=submit]');
        await hasText('.chat-log',text);
      }
      await visible('#auth');
      await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
      await capture('Takt-Web-Login.png');
      await send('Emulation.clearDeviceMetricsOverride');
      // Simulate an already-open document with the former no-referrer policy.
      // WebKit can emit Origin:null for a same-origin POST inheriting it.
      // Verify the production request explicitly overrides the old policy,
      // keeps same-origin/redirect restrictions, and reaches the strict server.
      await evaluate(`(()=>{
        const meta=document.createElement('meta');meta.name='referrer';meta.content='no-referrer';document.head.append(meta);
        const fetchOriginal=window.fetch.bind(window);window.__registrationPolicy=null;
        window.fetch=(input,init)=>{
          if(input==='/api/register'){
            const r=new Request(input,init);
            window.__registrationPolicy={referrerPolicy:r.referrerPolicy,mode:r.mode,credentials:r.credentials,redirect:r.redirect};
          }
          return fetchOriginal(input,init);
        };
      })()`);
      await auth(creator,true);
      assert.deepEqual(await evaluate('window.__registrationPolicy'),{referrerPolicy:'same-origin',mode:'same-origin',credentials:'same-origin',redirect:'error'});
      assert.deepEqual(registerOrigins,[{sameOrigin:true,marker:true}]);
      await hasText('#content','Пока нет сообществ');
      await clickText('#navigation button','Создать сообщество');
      await formWithText('Свои · тест');
      await hasText('#content','Свои · тест');
      // Community creation installs the real default общий and Гостиная channels.
      await hasText('#content','общий');
      for (const channel of ['игры','мемы']) {
        await clickText('#content button','Создать канал');
        await formWithText(channel);
        await hasText('#content',channel);
      }
      await clickText('#content button','Создать канал');
      await evaluate('document.querySelector("#modal select").value="voice"');
      await formWithText('Катка');
      await hasText('#navigation','Катка');
      assert.equal(await evaluate('document.querySelector("button.voice-link")!==null'),true,'web voice channel must be actionable');
      // Exercise a narrow Android-sized viewport before returning to desktop.
      await send('Emulation.setDeviceMetricsOverride',{width:360,height:780,deviceScaleFactor:2,mobile:true});
      await click('#content .open-chat');
      await visible('#chat-message');
      await hasText('.chat-privacy','без сквозного шифрования');
      const sample = 'Salam 🌊 <example> & Привет';
      await sendText(sample);
      await sendText('Привет! Кто сегодня играет?');
      await sendText('Открыл общий чат, проверяем новую тему Takt.');
      assert.ok(await evaluate('document.querySelector(".chat-log").getBoundingClientRect().height>100'));
      // Real narrow layout: navigate via the drawer, preserve an unsent draft
      // across channel switches, and expose unavailable voice honestly.
      await fill('#chat-message','Черновик общего чата');
      await evaluate('document.querySelector("#chat-message").dispatchEvent(new Event("input",{bubbles:true}))');
      await click('#open-menu');
      await visible('#drawer[open]');
      await hasText('#drawer','Голосовые каналы');
      await clickText('#drawer .channel-link','игры');
      await hasText('.chat-heading','игры');
      assert.equal(await evaluate('document.querySelector("#chat-message").value'),'');
      await click('#open-menu');
      await visible('#drawer[open]');
      await clickText('#drawer .channel-link','общий');
      await hasText('.chat-heading','общий');
      assert.equal(await evaluate('document.querySelector("#chat-message").value'),'Черновик общего чата');
      await fill('#chat-message','');
      await evaluate('document.querySelector("#chat-message").dispatchEvent(new Event("input",{bubbles:true}))');
      assert.equal(await evaluate('document.querySelectorAll(".message-text example").length'),0);
      assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth+1'));
      await clickText('#content button','К каналам');
      await hasText('#content','общий');
      await send('Emulation.clearDeviceMetricsOverride');
      await clickText('#content button','Приглашения');
      await clickText('#content button','Пригласить');
      await click('#modal form button.primary');
      await hasText('#modal','Код приглашения');
      const code = await evaluate('document.querySelector("#modal input.code")?.value');
      assert.match(code,/^[a-zA-Z0-9_-]{43}$/);
      await clickText('#modal button','Закрыть');
      await logout(creator);

      await auth(member,true);
      await hasText('#content','Пока нет сообществ');
      await clickText('#navigation button','Создать сообщество');
      await formWithText('Моя тестовая комната');
      await hasText('#content','Моя тестовая комната');
      await clickText('#navigation button','Вступить по коду');
      await formWithText(code);
      await hasText('#content','Свои · тест');
      assert.equal(await evaluate('[...document.querySelectorAll("#content button")].some(b=>b.textContent.trim()==="Создать канал")'),false);
      await click('#content .open-chat');
      await hasText('.chat-log',sample);
      await sendText('Salam! Всё видно, сообщения приходят.');
      await sendText('Проверили мобильное меню и переключение каналов.');
      await send('Emulation.setDeviceMetricsOverride',{width:1536,height:1024,deviceScaleFactor:1,mobile:false});
      await hasText('#members-panel',creator.username);
      await hasText('#members-panel',member.username);
      assert.ok(await evaluate('[".server-rail",".channel-pane","#content","#members-panel"].every(s=>document.querySelector(s).getBoundingClientRect().width>45)'));
      assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth+1'));
      assert.equal(await evaluate('getComputedStyle(document.querySelector("#content")).backgroundColor'),'rgb(34, 36, 51)');
      assert.ok(await evaluate('performance.getEntriesByType("resource").every(r=>new URL(r.name).origin===location.origin)'));
      await when('!document.querySelector("#notice").textContent','transient notification dismissed');
      await capture('Takt-Web-Desktop-Chat.png');
      await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true});
      assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth+1'));
      assert.ok(await evaluate('document.querySelector(".composer").getBoundingClientRect().bottom<=window.innerHeight'));
      assert.equal(await evaluate('getComputedStyle(document.querySelector("#members-panel")).display'),'none');
      await capture('Takt-Web-Mobile-Chat.png');
      await send('Emulation.setDeviceMetricsOverride',{width:320,height:568,deviceScaleFactor:1,mobile:true});
      assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth+1'));
      assert.ok(await evaluate('document.querySelector(".composer").getBoundingClientRect().bottom<=window.innerHeight'));
      await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true});
      await click('.people-toggle');
      await hasText('#modal',creator.username);
      await hasText('#modal',member.username);
      await click('#modal .icon-button');
      await when('!document.querySelector("#modal").open','member dialog closed');
      await click('#open-menu');
      await visible('#drawer[open]');
      await capture('Takt-Web-Mobile-Drawer.png');
      await click('#close-menu');
      await when('!document.querySelector("#drawer").open','drawer closed');
      await send('Emulation.clearDeviceMetricsOverride');
      await clickText('#content button','К каналам');
      await hasText('#content','общий');
      await logout(member);

      await auth(owner,false);
      await clickText('#account button','Администрирование');
      await hasText('#content',member.username);
      assert.equal(await evaluate('document.cookie.includes("__Host-takt")'),false,'HttpOnly session must not be script readable');
      await clickText('#content button','Журнал действий');
      await hasText('#content','Вступление по приглашению');
      assert.deepEqual(exceptions, []);
      await send('Browser.close').catch(() => {});
    } finally {
      ws?.close();
      if (child && child.exitCode === null) {
        child.kill();
        await Promise.race([once(child, 'exit').catch(()=>{}), delay(3000)]);
      }
      if (server) {
        const closing = new Promise(resolve => server.close(resolve));
        server.closeAllConnections();
        await closing;
      }
      store.close();
      // Only this invocation's freshly created profile may be deleted.
      if (dirname(realpathSync(profile)) === tempRoot && profile.startsWith(join(tempRoot,'takt-chromium-test-'))) {
        rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
      }
    }
  });

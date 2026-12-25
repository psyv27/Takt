// Opt-in: TAKT_TEST_BROWSER must be the path to Chrome or Chromium/Edge.
// Uses a new temporary browser profile, generated TLS key and local service.
// Never accepts a certificate exception for a real server or changes OS trust.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, randomBytes, X509Certificate } from 'node:crypto';
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { once } from 'node:events';
import { dirname, join } from 'node:path';
import { tmpdir } from 'node:os';
import { setTimeout as delay } from 'node:timers/promises';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

const browser = process.env.TAKT_TEST_BROWSER;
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
    const creator = {username:'web_creator', password:randomBytes(24).toString('base64url')};
    const member = {username:'web_member', password:randomBytes(24).toString('base64url')};
    let server, child, ws;
    try {
      await store.initialize(owner);
      server = accountServer(store, {...tls, origin:'https://127.0.0.1:0'});
      server.listen(0, '127.0.0.1');
      await once(server, 'listening');
      const origin = `https://127.0.0.1:${server.address().port}`;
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

      await auth(creator,true);
      await hasText('#content','Пока нет сообществ');
      await clickText('#navigation button','Создать сообщество');
      await formWithText('Browser smoke community');
      await hasText('#content','Browser smoke community');
      await clickText('#content button','Создать канал');
      await formWithText('Browser smoke channel');
      await hasText('#content','Browser smoke channel');
      // Exercise a narrow Android-sized viewport before returning to desktop.
      await send('Emulation.setDeviceMetricsOverride',{width:360,height:780,deviceScaleFactor:2,mobile:true});
      await click('#content .open-chat');
      await visible('#chat-message');
      await hasText('.chat-privacy','без сквозного шифрования');
      const sample = 'Salam 🌊 <example> & Привет';
      await fill('#chat-message',sample);
      await evaluate('document.querySelector("#chat-message").dispatchEvent(new Event("input",{bubbles:true}))');
      await click('.chat-form button[type=submit]');
      await hasText('.chat-log',sample);
      assert.equal(await evaluate('document.querySelectorAll(".message-text example").length'),0);
      assert.ok(await evaluate('document.documentElement.scrollWidth<=window.innerWidth+1'));
      await clickText('#content button','К каналам');
      await hasText('#content','Browser smoke channel');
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
      await clickText('#navigation button','Вступить по коду');
      await formWithText(code);
      await hasText('#content','Browser smoke channel');
      assert.equal(await evaluate('[...document.querySelectorAll("#content button")].some(b=>b.textContent.trim()==="Создать канал")'),false);
      await click('#content .open-chat');
      await hasText('.chat-log',sample);
      await clickText('#content button','К каналам');
      await hasText('#content','Browser smoke channel');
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

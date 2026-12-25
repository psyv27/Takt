// Tests the exact entrypoint and environment used by the staging unit.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync, rmdirSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { request } from 'node:https';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';
import { openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

const entry = fileURLToPath(new URL('../accounts/server.mjs', import.meta.url));

async function waitExit(child) {
  if (child.exitCode !== null) return child.exitCode;
  return (await once(child, 'exit'))[0];
}

test('staging CLI fails closed without owner and serves TLS using configured test files', {timeout:25_000}, async () => {
  const dir = mkdtempSync(join(tmpdir(), 'takt-staging-'));
  const dbPath = join(dir,'accounts.sqlite');
  const certPath = join(dir,'cert.pem');
  const keyPath = join(dir,'key.pem');
  const tls = testCertificate();
  const creds = {username:'cli_owner', password:randomBytes(24).toString('base64url')};
  const listener = createServer();
  listener.listen(0,'127.0.0.1');
  await once(listener, 'listening');
  const port = listener.address().port;
  await new Promise(resolve=>listener.close(resolve));
  const origin = `https://127.0.0.1:${port}`;
  let child, store;

  function launch(extraEnv = {}) {
    // Clear inherited test/production configuration before using our private
    // paths, and do not pass passwords or tokens through the command line.
    const env = {...process.env};
    for (const key of Object.keys(env)) if (key.toUpperCase().startsWith('TAKT_ACCOUNTS_')) delete env[key];
    Object.assign(env,{TAKT_ACCOUNTS_DB:dbPath,TAKT_ACCOUNTS_PORT:String(port),
      TAKT_ACCOUNTS_CERT:certPath,TAKT_ACCOUNTS_KEY:keyPath,...extraEnv});
    return spawn(process.execPath,[entry,'serve'],{env,windowsHide:true,stdio:['ignore','pipe','pipe']});
  }
  async function stop() {
    if (child && child.exitCode === null && child.signalCode === null) {
      const exiting = once(child,'exit');
      child.kill();
      const cancel = new AbortController();
      try {
        await Promise.race([exiting,delay(5000,undefined,{signal:cancel.signal}).then(()=>{throw new Error('CLI did not exit');})]);
      } finally { cancel.abort(); }
    }
    child = undefined;
  }
  function call(path, body, cookie) {
    return new Promise((resolve,reject)=>{
      const req = request(origin + path,{ca:tls.cert,agent:false,timeout:2500,method:body?'POST':'GET',
        headers:{...(body?{'Content-Type':'application/json','X-Takt':'1',Origin:origin}:{}),
          ...(cookie?{Cookie:cookie}:{})}},res=>{
        const parts=[];
        res.on('data',part=>parts.push(part));
        res.on('error',reject);
        res.on('end',()=>{
          try { resolve({status:res.statusCode, data:JSON.parse(Buffer.concat(parts)),cookie:res.headers['set-cookie']?.[0].split(';')[0]}); }
          catch(err) { reject(err); }
        });
      });
      req.on('error',reject);
      req.on('timeout',()=>req.destroy(new Error('Request timeout')));
      req.end(body?JSON.stringify(body):undefined);
    });
  }

  try {
    writeFileSync(certPath,tls.cert,{mode:0o600});
    writeFileSync(keyPath,tls.key,{mode:0o600});
    child = launch();
    assert.equal(await waitExit(child),2,'missing database must not auto-initialize');
    await stop();
    store = openAccounts(dbPath);
    store.close(); store = undefined;
    child = launch();
    assert.equal(await waitExit(child),1,'missing owner must prevent listener');
    await stop();
    store = openAccounts(dbPath);
    await store.initialize(creds);
    store.close(); store = undefined;
    child = launch({TAKT_ACCOUNTS_PORT:'80'});
    assert.equal(await waitExit(child),1,'unsupported port must prevent listener');
    await stop();

    child = launch();
    // Wait for the live HTTPS endpoint, not a banner or fixed sleep.
    const deadline = Date.now()+6000;
    let me;
    while(Date.now()<deadline) {
      if(child.exitCode!==null) throw new Error('CLI service exited before listening');
      try { me=await call('/api/me'); break; } catch(err) {
        if(err.code!=='ECONNREFUSED') throw err;
        await delay(75);
      }
    }
    assert.equal(me?.status,401);
    const login=await call('/api/login',creds);
    assert.equal(login.status,200);
    assert.equal(login.data.user.isOwner,true);
    assert.match(login.cookie,/^__Host-takt=[a-zA-Z0-9_-]{43}$/);
    assert.equal((await call('/api/me',undefined,login.cookie)).data.user.username,creds.username);
    assert.equal((await call('/api/logout',{},login.cookie)).status,200);
    assert.equal((await call('/api/me',undefined,login.cookie)).status,401);
  } finally {
    await stop();
    if(store) store.close();
    for(const file of [keyPath,certPath,dbPath,dbPath+'-journal',dbPath+'-wal',dbPath+'-shm']) rmSync(file,{force:true});
    rmdirSync(dir);
  }
});

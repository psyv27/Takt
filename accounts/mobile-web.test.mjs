import { test } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { request } from 'node:https';
import { runInNewContext } from 'node:vm';
import { accountServer, openAccounts } from './service.mjs';
import { testCertificate } from './test-cert.mjs';

test('Android web manifest, exact icons and worker served from the Accounts HTTPS origin', async t => {
  const tls = testCertificate();
  const store = openAccounts(':memory:');
  t.after(() => store.close());
  await store.initialize({username:'mobile_owner',password:randomBytes(24).toString('hex')});
  const server = accountServer(store, {...tls,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(async () => {
    const done = once(server,'close');
    server.close();
    server.closeAllConnections();
    await done;
  });
  const base = 'https://127.0.0.1:' + server.address().port;
  async function get(path, mime, expected = 200) {
    const req = request(base + path,{ca:tls.cert,agent:false,timeout:5000});
    const response = once(req,'response');
    req.on('timeout',() => req.destroy(new Error('Timeout fetching public asset')));
    req.end();
    const [res] = await response;
    const fragments = [];
    for await (const part of res) fragments.push(part);
    assert.equal(res.statusCode,expected,path);
    assert.equal(res.headers['content-type'].split(';')[0],mime);
    assert.equal(res.headers['cache-control'],'no-store');
    assert.equal(res.headers['x-content-type-options'],'nosniff');
    assert.equal(res.headers['set-cookie'],undefined);
    assert.match(res.headers['content-security-policy'],/manifest-src 'self';/);
    assert.match(res.headers['content-security-policy'],/worker-src 'self';/);
    return Buffer.concat(fragments);
  }
  const html = (await get('/','text/html')).toString();
  assert.match(html,/rel="manifest" href="\/manifest\.webmanifest"/);
  assert.match(html,/interactive-widget=resizes-content/);
  const app = (await get('/app.js','text/javascript')).toString();
  assert.match(app,/serviceWorker\.register\('\/sw\.js'/);
  assert.match(app,/beforeinstallprompt/);
  const manifest = JSON.parse(await get('/manifest.webmanifest','application/manifest+json'));
  assert.equal(manifest.display,'standalone');
  assert.equal(manifest.start_url,'/');
  assert.equal(manifest.scope,'/');
  assert.equal(manifest.id,'/');
  assert.equal(manifest.short_name,'Takt');
  for (const size of [192,512]) {
    const icon = manifest.icons.find(icon => icon.sizes === size + 'x' + size && icon.purpose === 'any');
    assert.equal(icon.src,'/takt-' + size + '.png');
    assert.equal(icon.type,'image/png');
    const png = await get(icon.src,icon.type);
    assert.equal(png.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
    assert.equal(png.readUInt32BE(16),size);
    assert.equal(png.readUInt32BE(20),size);
  }
  assert.ok(manifest.icons.some(icon => icon.purpose === 'maskable' && icon.src === '/takt-512.png'));
  const worker = await get('/sw.js','text/javascript');
  assert.deepEqual(worker,readFileSync(new URL('public/sw.js',import.meta.url)));
  await get('/sw.js?extra','application/json',404);
  await get('/messages.mjs','application/json',404);
  await get('/takt-256.png','application/json',404);
});

test('worker bypasses the API, POST and non-root requests and returns a cache-free offline navigation', async () => {
  const origin = 'https://example.test';
  let listener, online = false, requests = 0;
  const worker = readFileSync(new URL('public/sw.js',import.meta.url),'utf8');
  runInNewContext(worker,{
    self:{location:{origin},addEventListener(type,fn) { assert.equal(type,'fetch'); listener = fn; }},
    Response,
    fetch:async (request,options) => {
      requests++;
      assert.equal(request.url,origin + '/');
      assert.equal(options.cache,'no-store');
      if (!online) throw new Error('test offline');
      return new Response('entry page');
    },
  });
  function navigate(url,method='GET',mode='navigate') {
    let value;
    listener({request:{url,method,mode},respondWith(result){ value=result; }});
    return value;
  }
  for (const path of ['/api/me','/api/communities/1/channels/2/messages','/app.js','/?x=1']) {
    assert.equal(navigate(origin+path),undefined);
  }
  assert.equal(navigate(origin+'/','POST'),undefined);
  assert.equal(navigate(origin+'/','GET','cors'),undefined);
  assert.equal(navigate('https://other.test/'),undefined);
  assert.equal(requests,0);
  const fallback = await navigate(origin+'/');
  assert.equal(fallback.status,503);
  assert.equal(fallback.headers.get('cache-control'),'no-store');
  assert.match(await fallback.text(),/href="\/"/);
  online = true;
  assert.equal(await (await navigate(origin+'/')).text(),'entry page');
  assert.equal(requests,2);
});

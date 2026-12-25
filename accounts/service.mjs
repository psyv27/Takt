import { createServer } from 'node:https';
import { readFileSync } from 'node:fs';
import { openStore, fail, fields, RequestError, sessionLifetime } from './identity.mjs';
import { communitySchema, communities } from './communities.mjs';

export const openAccounts = (path, now) => openStore(path, communitySchema, now);
const messages = {
  owner_setup: 'Сначала необходимо настроить владельца сервера.',
  action_limited: 'Слишком много действий. Повторите через минуту.',
  invalid_request: 'Проверьте данные запроса.',
  invalid_username: 'Используйте 3–32 латинские буквы, цифры или знак подчёркивания.',
  invalid_password: 'Пароль должен содержать от 15 до 128 символов без переносов строк и управляющих знаков.',
  name_taken: 'Это имя уже занято.',
  bad_login: 'Не удалось войти. Проверьте имя и пароль.',
  session: 'Войдите в аккаунт заново.',
  forbidden: 'Доступ запрещён.',
  not_found: 'Запись недоступна.',
  limited: 'Слишком много попыток. Повторите через 15 минут.',
  busy: 'Сервис занят. Попробуйте чуть позже.',
  invalid_invite: 'Приглашение недействительно или срок его действия истёк.',
  already_member: 'Вы уже состоите в этом сообществе.',
  limit_reached: 'Достигнут лимит. Удалите ненужные записи и повторите.',
  large: 'Слишком большой запрос.',
  internal: 'Не удалось выполнить запрос.',
};
const assets = new Map([
  ['/', ['index.html','text/html']],
  ['/style.css', ['style.css','text/css']],
  ['/app.js', ['app.js','text/javascript']],
]);
const cookieName = '__Host-takt';
function cookie(req) {
  const prefix = cookieName + '=';
  const entries = (req.headers.cookie ?? '').split(';').map(p => p.trim()).filter(p => p.startsWith(prefix));
  return entries.length === 1 ? entries[0].slice(prefix.length) : undefined;
}
function setSession(res, token) {
  res.setHeader('Set-Cookie', `${cookieName}=${token ?? ''}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=${token ? sessionLifetime : 0}`);
}
function json(res, status, result) {
  res.writeHead(status, {'Content-Type':'application/json; charset=utf-8'});
  res.end(JSON.stringify(result));
}
async function readBody(req) {
  if (!/^application\/json(?:;\s*charset=utf-8)?$/i.test(req.headers['content-type'] ?? '') ||
      req.headers['content-encoding']) fail(415,'invalid_request');
  const max = 4096;
  if (Number(req.headers['content-length']) > max) fail(413, 'large');
  let length = 0;
  const chunks = [];
  for await (const chunk of req.iterator({destroyOnReturn:false})) {
    length += chunk.length;
    if (length > max) fail(413,'large');
    chunks.push(chunk);
  }
  let data;
  try {
    data = JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(Buffer.concat(chunks)));
  } catch { fail(400, 'invalid_request'); }
  if (data === null || typeof data !== 'object' || Array.isArray(data)) fail(400, 'invalid_request');
  return data;
}

export function accountServer(store, {key, cert, origin}) {
  if (!store.ready()) throw new Error('Owner setup required');
  const url = new URL(origin);
  if (url.protocol !== 'https:' || url.origin !== origin) throw new Error('Invalid HTTPS origin');
  const groups = communities(store.db, {fail, audit:store.audit, now:store.now});
  const server = createServer({
    key, cert, minVersion:'TLSv1.3', maxHeaderSize: 8192, handshakeTimeout: 5000,
    headersTimeout: 8000, requestTimeout: 12000, connectionsCheckingInterval: 2000,
    keepAliveTimeout: 3000, requireHostHeader: true,
  }, async (req, res) => {
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('Content-Security-Policy', "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'");
    res.setHeader('Referrer-Policy','no-referrer');
    res.setHeader('X-Content-Type-Options','nosniff');
    res.setHeader('Cross-Origin-Resource-Policy','same-origin');
    res.setHeader('Permissions-Policy','camera=(), microphone=(), display-capture=(), geolocation=()');
    try {
      // Derive the accepted site from startup configuration only. Loopback tests
      // may ask the OS for an ephemeral port; it never comes from a request.
      const host = url.port === '0' ? url.hostname + ':' + req.socket.localPort : url.host;
      if (req.headers.host !== host) fail(403,'forbidden');
      if (req.method === 'GET' && assets.has(req.url)) {
        const [file, mime] = assets.get(req.url);
        const bytes = readFileSync(new URL('public/' + file, import.meta.url));
        res.writeHead(200, {'Content-Type':mime + '; charset=utf-8'});
        return res.end(bytes);
      }
      if (!req.url.startsWith('/api/') || req.url.includes('?')) fail(404, 'not_found');
      const post = req.method === 'POST';
      if (!post && req.method !== 'GET') fail(405, 'invalid_request');
      if (req.headers['sec-fetch-site'] && req.headers['sec-fetch-site'] !== 'same-origin') {
        fail(403, 'forbidden');
      }
      if (post && (req.headers.origin !== 'https://' + host || req.headers['x-takt'] !== '1')) {
        fail(403, 'forbidden');
      }
      const token = cookie(req);
      const data = post ? await readBody(req) : null;
      if (post && ['/api/register','/api/login'].includes(req.url)) {
        const fn = req.url === '/api/register' ? store.register : store.login;
        const session = await fn(data, req.socket.remoteAddress, token);
        setSession(res, session.token);
        return json(res,200,{user:session.user});
      }

      if (post && req.url === '/api/action') store.limitAction(token);
      const result = store.transaction(() => {
        const actor = store.authenticate(token);
        if (!post) {
          if (req.url === '/api/me') return {user: actor};
          if (req.url === '/api/admin') return store.admin(actor);
          if (req.url === '/api/communities') return {communities:groups.list(actor)};
          const match = /^\/api\/communities\/([1-9][0-9]{0,15})$/.exec(req.url);
          if (match) return groups.detail(actor, Number(match[1]));
        } else if (req.url === '/api/logout' || req.url === '/api/logout-all') {
          fields(data);
          store.logout(actor, token, req.url === '/api/logout-all');
          return {ok:true};
        } else if (req.url === '/api/action') {
          const {action, ...params} = data;
          if (typeof action !== 'string') fail(400, 'invalid_request');
          if (action.startsWith('user.')) return store.manage(actor, action, params, groups);
          return groups.perform(actor, action, params);
        }
        fail(404,'not_found');
      });
      if (post && ['/api/logout','/api/logout-all'].includes(req.url)) setSession(res,null);
      json(res, 200, result);
    } catch (err) {
      // Do not log request bodies, URLs, SQL, cookies or secret material.
      if (res.destroyed || res.headersSent) return;
      const known = err instanceof RequestError && Object.hasOwn(messages,err.message);
      const code = known ? err.message : 'internal';
      if (!req.complete) res.setHeader('Connection','close');
      if (code === 'limited') res.setHeader('Retry-After','900');
      if (code === 'action_limited') res.setHeader('Retry-After','60');
      json(res, known ? err.status : 500, {error:code,message:messages[code]});
    }
  });
  server.maxConnections = 100;
  server.maxRequestsPerSocket = 100;
  // Close idle connected sockets as well as timing out incomplete headers,
  // requests and handshakes. An idle peer must not hold a slot forever.
  server.setTimeout(15000);
  return server;
}

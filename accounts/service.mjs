import { createServer } from 'node:https';
import { readFileSync } from 'node:fs';
import { openStore, fail, fields, RequestError, sessionLifetime } from './identity.mjs';
import { communitySchema, communities } from './communities.mjs';
import { messageSchema, textMessages } from './messages.mjs';
import { migrateSocial, socialAccounts } from './social.mjs';
import { communityVoice, ticketPath, webTicketPath, singleVoiceHeader, browserSessionCookie } from './voice.mjs';
import { communityMedia, mediaTicketPath, mediaWebTicketPath } from './media.mjs';

export const openAccounts = (path, now) => openStore(path, communitySchema, messageSchema, now, migrateSocial);
const messages = {
  contact_conflict:'Входящий запрос уже ожидает вашего решения. Примите или отклоните его.',
  lookup_limited:'Слишком много запросов поиска. Попробуйте позже.',
  contact_limited:'Слишком много действий с контактами. Попробуйте позже.',
  profile_limited:'Слишком много изменений профиля. Попробуйте позже.',
  social_read_limited:'Слишком много запросов. Попробуйте позже.',
  dm_full:'Лимит хранения личных сообщений достигнут; старые сообщения сохранены.',
  message_limited: 'Слишком много отправок. Повторите через минуту.',
  history_limited: 'Слишком много запросов истории. Повторите через минуту.',
  nonce_conflict: 'Повторная отправка содержит другой текст.',
  message_expired: 'Сообщение было отправлено ранее, но уже удалено из ограниченной истории.',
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
  voice_busy: 'Ваш аккаунт уже подключён к голосовому каналу.',
  voice_full: 'Голосовой канал заполнен (не более восьми участников).',
  voice_limited: 'Слишком много голосовых подключений. Повторите через минуту.',
  voice_unavailable: 'Голосовой сервис заполнен или недоступен. Попробуйте позже.',
  media_busy: 'Ваш аккаунт уже подключён к медиа-каналу.',
  media_full: 'Достигнут лимит видео или участников.',
  media_limited: 'Слишком много медиа-подключений. Повторите через минуту.',
  media_unavailable: 'Медиа-сервис недоступен. Попробуйте позже.',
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
  ['/voice-web.js', ['voice-web.js','text/javascript']],
  ['/voice-worklet.js', ['voice-worklet.js','text/javascript']],
  ['/media-web.js', ['media-web.js','text/javascript']],
  ['/sw.js', ['sw.js','text/javascript']],
  ['/manifest.webmanifest', ['manifest.webmanifest','application/manifest+json']],
  ['/takt-192.png', ['takt-192.png','image/png']],
  ['/takt-512.png', ['takt-512.png','image/png']],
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
async function readBody(req, max=4096) {
  if (!/^application\/json(?:;\s*charset=utf-8)?$/i.test(req.headers['content-type'] ?? '') ||
      req.headers['content-encoding']) fail(415,'invalid_request');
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
  const chat = textMessages(store.db, {fail, now:store.now});
  const social = socialAccounts(store.db,{fail,now:store.now});
  const voice = communityVoice(store, origin);
  const media = communityMedia(store, origin);
  const server = createServer({
    key, cert, minVersion:'TLSv1.3', maxHeaderSize: 8192, handshakeTimeout: 5000,
    headersTimeout: 8000, requestTimeout: 12000, connectionsCheckingInterval: 2000,
    keepAliveTimeout: 3000, requireHostHeader: true,
  }, async (req, res) => {
    // Origin comes from trusted service startup configuration only; the
    // ephemeral loopback test port is read from the accepted TLS socket.
    const host = url.port === '0' ? url.hostname + ':' + req.socket.localPort : url.host;
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('Content-Security-Policy', "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self' wss://" + host + "; manifest-src 'self'; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'");
    // Fetch mode same-origin POST + no-referrer can cause WebKit to send
    // Origin:null. Keep strict CSRF validation; use same-origin policy, which
    // preserves the browser's own origin without sending external referrers.
    // https://fetch.spec.whatwg.org/#append-a-request-origin-header
    // https://bugs.webkit.org/show_bug.cgi?id=211122
    res.setHeader('Referrer-Policy','same-origin');
    res.setHeader('X-Content-Type-Options','nosniff');
    res.setHeader('Cross-Origin-Resource-Policy','same-origin');
    res.setHeader('Permissions-Policy','camera=(self), microphone=(self), speaker-selection=(self), display-capture=(self), geolocation=()');
    try {
      // Derive the accepted site from startup configuration only. Loopback tests
      // may ask the OS for an ephemeral port; it never comes from a request.
      if (singleVoiceHeader(req,'host') !== host) fail(403,'forbidden');
      if (req.method === 'GET' && assets.has(req.url)) {
        const [file, mime] = assets.get(req.url);
        const bytes = readFileSync(new URL('public/' + file, import.meta.url));
        res.writeHead(200, {'Content-Type':mime === 'image/png' ? mime : mime + '; charset=utf-8'});
        return res.end(bytes);
      }
      if (!req.url.startsWith('/api/') || req.url.includes('?')) fail(404, 'not_found');
      const post = req.method === 'POST';
      if (!post && req.method !== 'GET') fail(405, 'invalid_request');
      if (req.headers['sec-fetch-site'] !== undefined && singleVoiceHeader(req,'sec-fetch-site') !== 'same-origin') {
        fail(403, 'forbidden');
      }
      if (post && (singleVoiceHeader(req,'origin') !== 'https://' + host || singleVoiceHeader(req,'x-takt') !== '1')) {
        fail(403, 'forbidden');
      }
      const webVoiceTicket = post && webTicketPath.exec(req.url);
      const webMediaTicket = post && mediaWebTicketPath.exec(req.url);
      const webTicket = webVoiceTicket || webMediaTicket;
      // Browser-only ticket routes also reject ambiguous duplicate security
      // headers before any authenticated action. Legacy native API unchanged.
      if (webTicket && (singleVoiceHeader(req,'host') !== host ||
          singleVoiceHeader(req,'origin') !== 'https://'+host ||
          singleVoiceHeader(req,'x-takt') !== '1' ||
          (req.headers['sec-fetch-site'] !== undefined &&
           singleVoiceHeader(req,'sec-fetch-site') !== 'same-origin'))) fail(403,'forbidden');
      // Only the exact avatar route has the larger bounded JSON body.
      const avatarPost=post&&req.url==='/api/profile/avatar';
      const lookupPost=post&&req.url==='/api/contacts/lookup';
      const data=post?await readBody(req,avatarPost?44000:4096):null;
      const profileGet=!post&&/^\/api\/profiles\/([1-9][0-9]{0,15})$/.exec(req.url);
      const avatarGet=!post&&/^\/api\/profiles\/([1-9][0-9]{0,15})\/avatar$/.exec(req.url);
      const dmHistory=!post&&/^\/api\/dms\/([1-9][0-9]{0,15})\/messages(?:\/before\/([1-9][0-9]{0,15}))?$/.exec(req.url);
      const socialRead=!post&&(profileGet||avatarGet||dmHistory||['/api/profile','/api/contacts','/api/dms'].includes(req.url));
      const socialAction=post&&req.url==='/api/action'&&typeof data.action==='string'&&
        (data.action==='profile.update'||data.action==='dm.send'||data.action.startsWith('contact.'));
      // New routes require the exact unique session cookie header; no
      // alternate token or credentials in URLs. Existing API unchanged.
      const token=webTicket||avatarPost||lookupPost||socialRead||socialAction?browserSessionCookie(req):cookie(req);
      if (post && ['/api/register','/api/login'].includes(req.url)) {
        const fn = req.url === '/api/register' ? store.register : store.login;
        const session = await fn(data, req.socket.remoteAddress, token);
        voice.revalidateAll(); // sign-in can replace/revoke an older session
        media.revalidateAll();
        setSession(res, session.token);
        return json(res,200,{user:session.user});
      }

      const history = !post && /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/messages$/.exec(req.url);
      const voiceTicket = webVoiceTicket || (post && ticketPath.exec(req.url));
      const mediaTicket = webMediaTicket || (post && mediaTicketPath.exec(req.url));
      if (voiceTicket || mediaTicket) store.limitAction(token);
      if (post && req.url === '/api/action') store.limitAction(token, data.action === 'message.send'||data.action==='dm.send');
      if (history||dmHistory) store.limitHistory(token);
      if(lookupPost)store.limitSocial(token,'lookup');
      if(avatarPost){store.limitAction(token);store.limitSocial(token,'avatar');}
      if(socialRead&&!dmHistory)store.limitSocial(token,'read');
      if(socialAction){
        if(data.action==='profile.update')store.limitSocial(token,'profile');
        else if(data.action==='contact.request'||data.action==='contact.block')store.limitSocial(token,'name-action');
        else if(data.action.startsWith('contact.'))store.limitSocial(token,'contact');
      }
      const result = store.transaction(() => {
        // Automatic foreground polling is not interaction. Keep the idle
        // deadline tied to sign-in, navigation and explicit user actions.
        const actor = store.authenticate(token, !history&&!socialRead);
        if (!post) {
          if (req.url === '/api/me') return {user: actor};
          if (req.url === '/api/admin') return store.admin(actor);
          if (req.url === '/api/communities') return {communities:groups.list(actor)};
          if (history) return chat.history(actor, Number(history[1]), Number(history[2]));
          if(req.url==='/api/profile')return social.profile(actor);
          if(profileGet)return social.profile(actor,Number(profileGet[1]));
          if(avatarGet)return social.avatar(actor,Number(avatarGet[1]));
          if(req.url==='/api/contacts')return social.contacts(actor);
          if(req.url==='/api/dms')return social.conversations(actor);
          if(dmHistory)return social.history(actor,Number(dmHistory[1]),dmHistory[2]===undefined?undefined:Number(dmHistory[2]));
          const match = /^\/api\/communities\/([1-9][0-9]{0,15})$/.exec(req.url);
          if (match) return groups.detail(actor, Number(match[1]));
        } else if(avatarPost){return social.changeAvatar(actor,data);
        } else if(lookupPost){return social.lookup(actor,data);
        } else if (voiceTicket || mediaTicket) {
          // Empty body is the original v1 contract; only an explicit, exact
          // {version:2} opts into quality; media alone supports explicit v3.
          // Every ticket is bound to its negotiated wire version.
          let version=1;
          if(Object.keys(data).length!==0){
            fields(data,'version');
            if(data.version!==2&&!(mediaTicket&&data.version===3))fail(400,'invalid_request');
            version=data.version;
          }
          const match=mediaTicket || voiceTicket;
          return (mediaTicket?media:voice).issue(actor,token,Number(match[1]),Number(match[2]),webTicket?'web':'native',version);
        } else if (req.url === '/api/logout' || req.url === '/api/logout-all') {
          fields(data);
          store.logout(actor, token, req.url === '/api/logout-all');
          return {ok:true};
        } else if (req.url === '/api/action') {
          const {action, ...params} = data;
          if (typeof action !== 'string') fail(400, 'invalid_request');
          if (action === 'message.send') return chat.send(actor, params);
          if(action==='profile.update')return social.updateProfile(actor,params);
          if(action==='dm.send')return social.send(actor,params);
          if(['contact.request','contact.accept','contact.decline','contact.cancel','contact.remove','contact.block','contact.unblock'].includes(action))
            return social.contactAction(actor,action,params);
          if (action.startsWith('user.')) return store.manage(actor, action, params, groups);
          return groups.perform(actor, action, params);
        }
        fail(404,'not_found');
      });
      // Only committed mutations can evict media sessions. Run on this
      // same turn before another WebSocket frame or response can be handled.
      if (post && !voiceTicket && !mediaTicket && (['/api/logout','/api/logout-all'].includes(req.url) ||
          (req.url === '/api/action' && data.action !== 'message.send'&&!socialAction))) {
        voice.revalidateAll();
        media.revalidateAll();
      }
      if (post && ['/api/logout','/api/logout-all'].includes(req.url)) setSession(res,null);
      if(avatarGet){res.writeHead(200,{'Content-Type':'image/jpeg','Content-Length':result.length});return res.end(result);}
      json(res, 200, result);
    } catch (err) {
      // Do not log request bodies, URLs, SQL, cookies or secret material.
      if (res.destroyed || res.headersSent) return;
      const known = err instanceof RequestError && Object.hasOwn(messages,err.message);
      const code = known ? err.message : 'internal';
      if (!req.complete) res.setHeader('Connection','close');
      if (code === 'limited') res.setHeader('Retry-After','900');
      if (['action_limited','message_limited','history_limited','voice_limited','media_limited','contact_limited','profile_limited','social_read_limited'].includes(code)) res.setHeader('Retry-After','60');
      if(code==='lookup_limited')res.setHeader('Retry-After','60');
      json(res, known ? err.status : 500, {error:code,message:messages[code]});
    }
  });
  server.maxConnections = 100;
  server.maxRequestsPerSocket = 100;
  // Close idle connected sockets as well as timing out incomplete headers,
  // requests and handshakes. An idle peer must not hold a slot forever.
  server.setTimeout(15000);
  voice.attach(server,media);
  return server;
}

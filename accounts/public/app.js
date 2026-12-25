'use strict';

const byId = id => document.getElementById(id);
const content = byId('content'), panel = byId('panel'), auth = byId('auth');
const modal = byId('modal'), drawer = byId('drawer'), sidebar = byId('sidebar');
const roster = byId('members-panel'), sideChat=byId('side-chat');
const wideStage=matchMedia('(min-width: 1101px)');
wideStage.addEventListener('change',()=>{if(!wideStage.matches&&activeChat?.aside)dismissSideChat();else if(voiceView&&currentCommunity)renderVoiceRoom();});
const password = byId('password'), username = byId('username');
const roles = {owner:'Владелец', admin:'Администратор', moderator:'Модератор', member:'Участник'};
const dates = new Intl.DateTimeFormat('ru-RU', {dateStyle:'medium', timeStyle:'short'});
const date = seconds => dates.format(new Date(seconds * 1000));
const times = new Intl.DateTimeFormat('ru-RU',{hour:'2-digit',minute:'2-digit'});
function messageTime(seconds) {
  const value = new Date(seconds * 1000), now = new Date();
  return value.getFullYear() === now.getFullYear() && value.getMonth() === now.getMonth() &&
    value.getDate() === now.getDate() ? times.format(value) : date(seconds);
}
let user, communities = [], selected, section, revision = 0, registration = false, toastTimer;
let activeChat = null, currentCommunity = null, voiceView = null, audioUI = null;
let roomSearch=null,communityDirectoryOpen=true; let social=null,selfProfile=null,profileEpoch=0;
const roomCatalog=new Map(); // Names/IDs of authorized loaded rooms only, session memory.
const chatDrafts = new Map(); // Bounded, memory-only; never localStorage/sessionStorage.

// Keep installation optional. The regular HTTPS interface stays usable if the
// browser suppresses the installation prompt or disables service workers.
const installButtons = document.querySelectorAll('.install');
let installPrompt;
function setInstallPrompt(event) {
  installPrompt = event;
  for (const item of installButtons) item.hidden = !event;
}
window.addEventListener('beforeinstallprompt', event => {
  event.preventDefault();
  setInstallPrompt(event);
});
window.addEventListener('appinstalled', () => setInstallPrompt(null));
for (const item of installButtons) item.onclick = async () => {
  const prompt = installPrompt;
  if (!prompt) return;
  setInstallPrompt(null);
  try { await prompt.prompt(); }
  catch { notify('Не удалось начать установку. Откройте меню браузера.'); }
};
if ('serviceWorker' in navigator && window.isSecureContext) {
  navigator.serviceWorker.register('/sw.js', {scope:'/',updateViaCache:'none'}).catch(() => {});
}
window.addEventListener('pageshow', event => {
  // Do not display a restored authenticated view before checking the session.
  if (event.persisted) location.reload();
});

function el(tag, css, ...children) {
  const node = document.createElement(tag);
  node.className = css;
  node.append(...children);
  return node;
}

function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const use = document.createElementNS(svg.namespaceURI, 'use');
  use.setAttribute('href', '#' + name);
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('icon');
  svg.append(use);
  return svg;
}

function button(label, action, css = '', symbol = '') {
  const b = el('button', css);
  b.type = 'button';
  if (symbol) b.append(icon(symbol));
  if (css.includes('icon-button')) {
    b.title = label;
    b.setAttribute('aria-label', label);
  } else b.append(label);
  b.onclick = action;
  return b;
}

function notify(message) {
  clearTimeout(toastTimer);
  byId('notice').textContent = message;
  toastTimer = setTimeout(() => byId('notice').replaceChildren(), 3500);
}

async function api(path, body, signal) {
  const controller = new AbortController();
  const cancel = () => controller.abort();
  const timeout = setTimeout(cancel,20000);
  if (signal?.aborted) cancel();
  else signal?.addEventListener('abort',cancel,{once:true});
  // A stale no-referrer document can serialize Origin:null on same-origin
  // POSTs in WebKit. Explicit same-origin policy retains strict Origin CSRF
  // validation and never forwards a referrer to another origin.
  const options = {credentials:'same-origin', cache:'no-store', mode:'same-origin', referrerPolicy:'same-origin', redirect:'error',
    signal:controller.signal};
  if (body) Object.assign(options, {
    method:'POST', headers:{'Content-Type':'application/json', 'X-Takt':'1'}, body:JSON.stringify(body)
  });
  let response, data;
  try {
    response = await fetch('/api/' + path, options);
    data = await response.json().catch(() => null);
  }
  catch {
    throw new Error(body
      ? 'Не удалось подтвердить результат запроса. Проверьте подключение и обновите данные перед повторной попыткой.'
      : 'Сервер не ответил. Проверьте подключение и повторите попытку.');
  }
  finally {
    clearTimeout(timeout);
    signal?.removeEventListener('abort',cancel);
  }
  if (!response.ok) {
    const error = new Error(data?.message || 'Не удалось выполнить запрос.');
    error.status = response.status;
    error.code = data?.error;
    const retry = response.headers.get('Retry-After');
    if (retry && /^\d+$/.test(retry)) error.retryAfter = Math.min(900,Number(retry));
    throw error;
  }
  if (!data) throw new Error(body
    ? 'Не удалось прочитать ответ сервера. Обновите данные перед повторной попыткой.'
    : 'Не удалось прочитать ответ сервера.');
  return data;
}

const voice = new TaktVoice.VoiceClient({
  api,
  onChange:voiceChanged,
  onNotice:notify,
  onSessionExpired:()=>signOut('Сеанс завершён. Войдите снова.'),
  peerPermissionPending:()=>media.permissionPending(),
});

const media = new TaktMedia.MediaClient({
  api,onChange:mediaChanged,onNotice:notify,
  onSessionExpired:()=>signOut('Сеанс завершён. Войдите снова.'),
  peerPermissionPending:()=>voice.permissionPending(),
});

function showPassword(visible) {
  password.type = visible ? 'text' : 'password';
  const toggle = byId('reveal');
  toggle.setAttribute('aria-label', visible ? 'Скрыть пароль' : 'Показать пароль');
  toggle.replaceChildren(icon(visible ? 'hide' : 'eye'));
}
byId('reveal').onclick = () => showPassword(password.type === 'password');

function authMode(register) {
  registration = register;
  byId('auth-error').replaceChildren();
  byId('auth-title').textContent = register ? 'Регистрация' : 'Вход в Takt';
  byId('username-help').hidden = byId('password-help').hidden = !register;
  password.autocomplete = register ? 'new-password' : 'current-password';
  password.value = '';
  showPassword(false);
  document.querySelector('#submit-auth span').textContent = register ? 'Создать аккаунт' : 'Войти';
  document.querySelector('.switch span').textContent = register ? 'Уже есть аккаунт?' : 'Нет аккаунта?';
  byId('switch-auth').textContent = register ? 'Войти' : 'Зарегистрироваться';
  username.focus();
}
byId('switch-auth').onclick = () => authMode(!registration);

function signOut(reason = '') {
  revision++;
  closeSocial();selfProfile=null;profileEpoch++;closeRoomSearch();roomCatalog.clear();communityDirectoryOpen=true;
  closeChat();
  chatDrafts.clear();
  clearTimeout(toastTimer);
  user = selected = section = currentCommunity = voiceView = audioUI = null;
  voice.accountChanged(null);
  media.accountChanged(null);
  communities = [];
  modal.close();
  modal.replaceChildren();
  drawer.close();
  byId('start').hidden = panel.hidden = true;
  auth.hidden = false;
  for (const id of ['navigation','account','content','notice','members-panel','voice-strip','mobile-voice','media-strip','mobile-media']) byId(id).replaceChildren();
  roster.hidden = byId('voice-strip').hidden = byId('mobile-voice').hidden = byId('media-strip').hidden = byId('mobile-media').hidden = true;
  content.classList.remove('voice-room');
  sideChat.replaceChildren();sideChat.hidden=true;panel.classList.remove('has-roster','split-call');
  username.value = '';
  authMode(false);
  byId('auth-error').textContent = reason;
}

function signIn(account) {
  user = account;
  voice.accountChanged(account.id);
  media.accountChanged(account.id);
  password.value = '';
  byId('start').hidden = auth.hidden = true;
  panel.hidden = false;
  load();
  void refreshSelfProfile(account.id,++profileEpoch);
}

byId('credentials').onsubmit = async event => {
  event.preventDefault();
  const form = event.currentTarget;
  const error = byId('auth-error');
  if (byId('submit-auth').disabled) return;
  const length = [...password.value].length;
  if (length < 15 || length > 128) {
    error.textContent = 'Пароль должен содержать от 15 до 128 символов.';
    password.focus();
    return;
  }
  error.replaceChildren();
  const data = {username:username.value, password:password.value};
  // Avoid leaving a failed or timed-out password visible in the form.
  password.value = '';
  showPassword(false);
  form.setAttribute('aria-busy','true');
  for (const field of form.elements) field.disabled = true;
  try { signIn((await api(registration ? 'register' : 'login', data)).user); }
  catch (e) { error.textContent = e.message; }
  finally {
    data.password = '';
    form.removeAttribute('aria-busy');
    for (const field of form.elements) field.disabled = false;
    if (!auth.hidden) password.focus();
  }
};

byId('open-menu').onclick = () => {
  if (drawer.open) return;
  drawer.append(sidebar);
  drawer.showModal();
};
drawer.onclose = () => { if (!drawer.open) panel.insertBefore(sidebar, content); };
byId('close-menu').onclick = () => drawer.close();
drawer.onclick = event => { if (event.target === drawer) drawer.close(); };
const compact = matchMedia('(max-width: 760px)');
compact.onchange = () => drawer.close();

function dialog(title, ...children) {
  closeRoomSearch();modal.classList.remove('room-search-dialog');audioUI = null;
  if(voiceView)media.setViewVisible(false);
  drawer.close();
  const h = el('h2', '', title);
  h.id = 'modal-title';
  modal.replaceChildren(el('div','line',h,button('Закрыть', () => modal.close(),'icon-button','close')), ...children);
  if (!modal.open) modal.showModal();
}

modal.onclose = () => { if (!modal.open) { closeRoomSearch();audioUI=null; modal.classList.remove('room-search-dialog');modal.replaceChildren(); if(voiceView&&!activeChat?.aside&&!document.hidden)media.setViewVisible(true); } };
modal.oncancel = event => { if (modal.hasAttribute('aria-busy')) event.preventDefault(); };

// All mutations run in a modal so the context cannot change while the request is pending.
function promptAction(title, submit, action, data, {description, field, value = '', kind, danger} = {}) {
  const form = el('form','');
  form.method = 'post';
  if (description) form.append(el('p','description',description));
  const input = el('input','');
  if (field) {
    input.required = true;
    input.autocomplete = 'off';
    input.value = value;
    input.spellcheck = false;
    input.maxLength = action === 'invite.accept' ? 128 : 256;
    form.append(el('label','',field,input));
  }
  const type = el('select','',new Option('Текстовый','text'),new Option('Голосовой','voice'));
  if (kind) form.append(el('label','','Тип канала',type));
  const error = el('p','error');
  error.setAttribute('role','alert');
  const confirm = el('button', danger ? 'danger' : 'primary',submit);
  const cancel = button('Отмена', () => modal.close());
  form.append(error,el('div','actions',cancel,confirm));
  dialog(title,form);
  if (field) { input.focus(); input.select(); }
  else if (danger) cancel.focus();
  else confirm.focus();
  form.onsubmit = async event => {
    event.preventDefault();
    if (confirm.disabled) return;
    if (field && !input.value.trim()) {
      error.textContent = 'Заполните поле «' + field + '».';
      return;
    }
    if (field && action !== 'invite.accept' && [...input.value.trim()].length > 64) {
      error.textContent = 'В названии допускается до 64 символов.';
      return;
    }
    if (action === 'invite.accept' && !/^[A-Za-z0-9_-]{43}$/.test(input.value.trim())) {
      error.textContent = 'Вставьте полный код приглашения из 43 символов.';
      return;
    }
    if (field) data[action === 'invite.accept' ? 'code' : 'name'] = input.value.trim();
    if (kind) data.kind = type.value;
    modal.setAttribute('aria-busy','true');
    const controls = modal.querySelectorAll('button,input,select');
    controls.forEach(c => c.disabled = true);
    error.replaceChildren();
    try {
      if (action === 'logout' || action === 'logout-all') {
        await api(action,{});
        signOut();
        return;
      }
      const result = await api('action',{action,...data});
      if (action === 'invite.create') showCode(result);
      else {
        modal.close();
        notify('Готово');
      }
      const opened = action === 'community.create' || action === 'invite.accept';
      const id = opened ? result.communityId : action === 'community.delete' ? null : selected;
      load(id, opened ? 'channels' : section);
    } catch (e) {
      if (e.status === 401) signOut('Сеанс завершён. Войдите снова.');
      else error.textContent = e.message;
    } finally {
      modal.removeAttribute('aria-busy');
      controls.forEach(c => c.disabled = false);
    }
  };
}

function showCode({code,expiresAt}) {
  const box = el('input','code');
  box.setAttribute('aria-label','Код приглашения');
  box.readOnly = true;
  box.value = code;
  box.onclick = () => box.select();
  const info = el('p','hint','Действует до ' + date(expiresAt));
  const copy = button('Скопировать',async () => {
    box.select();
    try {
      await navigator.clipboard.writeText(box.value);
      info.textContent = 'Код скопирован.';
    } catch { info.textContent = 'Скопируйте выделенный код вручную.'; }
  },'primary','copy');
  dialog('Код приглашения',el('p','description','Передайте код тому, кого хотите пригласить. После закрытия окна посмотреть код снова будет нельзя.'),box,info,
    el('div','actions',button('Закрыть',() => modal.close()),copy));
  copy.focus();
}

const create = () => promptAction('Новое сообщество','Создать','community.create',{}, {field:'Название сообщества'});
const join = () => promptAction('Вступить в сообщество','Вступить','invite.accept',{}, {field:'Код приглашения'});
function avatar(name) {
  const circle = el('span','avatar',[...name][0]?.toUpperCase() || '•');
  // Four local, deterministic accent variants; no fetched avatar or presence.
  circle.dataset.tone = String([...name].reduce((n,c) => (n + c.codePointAt(0)) % 4,0));
  circle.setAttribute('aria-hidden','true');
  return circle;
}
const empty = text => el('p','empty',text);
const textBlock = (title,caption) => el('div','details',el('strong','',title),el('small','',caption));
const row = (...children) => el('div','row',...children);

// Filter only the rows already fetched for this authenticated user. No extra API
// requests are needed; empty matches and the count stay accessible to screen readers.
function listFilter(list, label, placeholder) {
  const items = [...list.children].filter(item => item.dataset.search !== undefined);
  if (!items.length) return;
  const search = el('input','');
  search.type = 'search';
  search.placeholder = placeholder;
  search.autocomplete = 'off';
  const field = el('label','filter-label',label,search);
  const count = el('p','hint filter-count');
  count.setAttribute('role','status');
  const none = empty('Ничего не найдено. Попробуйте изменить запрос.');
  list.append(none);
  function update() {
    const query = foldRoomName(search.value);
    let visible = 0;
    for (const item of items) {
      item.hidden = !foldRoomName(item.dataset.search).includes(query);
      if (!item.hidden) visible++;
    }
    none.hidden = visible > 0;
    count.textContent = `Показано ${visible} из ${items.length}`;
  }
  search.maxLength=256;
  search.oninput = update;
  const clear=button('Очистить',()=>{search.value='';update();search.focus();},'filter-clear');
  update();
  content.append(el('div','filter-bar',field,clear,count));
}

function appearanceDialog() {
  const option=(key,label)=>{const check=el('input','');check.type='checkbox';check.checked=document.body.classList.contains(key);check.onchange=()=>document.body.classList.toggle(key,check.checked);return el('label','processing-row',check,label);};
  dialog('Внешний вид',option('dense','Компактные сообщения'),option('still','Отключить анимацию'),el('small','hint','Настройки действуют до перезагрузки страницы.'));
}

function accountDialog() {
  dialog('Моя учётная запись',
    row(profileAvatar(selfProfile||user),textBlock(profileName(selfProfile||user),'@'+user.username)),
    button('Редактировать профиль',showProfileSettings,'wide profile-edit-trigger','edit'),
    button('Друзья и сообщения',()=>{modal.close();showFriends();},'wide','people'),
    button('Настройки звука',showAudioSettings,'wide','headset'),
    button('Настройки видео',showMediaSettings,'wide','screen'),
    button('Внешний вид',appearanceDialog,'wide appearance-trigger','settings'),
    button('Выйти на этом устройстве',() => promptAction('Завершить сеанс?', 'Выйти','logout',{}),'wide','logout'),
    button('Выйти на всех устройствах',() => promptAction('Завершить все сеансы?', 'Выйти везде','logout-all',{},
      {description:'Вам потребуется снова войти в Takt на каждом устройстве.',danger:true}),'wide warning','logout'));
}


// Social data is scoped to the signed-in account and current screen only.
// The server, never the visible relationship labels, authorizes every action.
const contactRelations=new Set(['none','incoming','outgoing','friend','blocked']);
const validId=n=>Number.isSafeInteger(n)&&n>0;
const validHandle=s=>typeof s==='string'&&/^[A-Za-z0-9_]{3,32}$/.test(s);
const boundedText=(s,max)=>typeof s==='string'&&[...s].length<=max;
const profileName=p=>p?.displayName||p?.username||'Пользователь';
function validProfile(p) {
  return p&&validId(p.userId)&&validHandle(p.username)&&boundedText(p.displayName,64)&&boundedText(p.about,160)&&
    typeof p.hasAvatar==='boolean'&&Number.isSafeInteger(p.avatarVersion)&&p.avatarVersion>=0;
}
function profileAvatar(p) {
  const node=avatar(profileName(p));
  if(validProfile(p)&&p.hasAvatar) {
    const photo=el('img','profile-photo');
    photo.alt='';photo.decoding='async';photo.loading='lazy';
    photo.addEventListener('error',()=>photo.remove(),{once:true});
    // ID only, never a user-controlled URL. Server authorizes this exact GET.
    photo.src='/api/profiles/'+p.userId+'/avatar';
    node.append(photo);
  }
  return node;
}
async function refreshSelfProfile(id,epoch) {
  try {
    const {profile}=await api('profile');
    if(user?.id===id&&epoch===profileEpoch&&validProfile(profile)&&profile.userId===id) {selfProfile=profile;navigation();}
  } catch(e) {if(user?.id===id&&epoch===profileEpoch&&e.status===401)signOut('Сессия истекла. Войдите снова.');}
}
function socialError(e) {
  if(e.status===404)return 'Пользователь или раздел недоступен.';
  if(e.status===403)return 'Доступ ограничен.';
  if(e.status===429)return 'Слишком много запросов. Попробуйте позже.';
  return e.message||'Не удалось выполнить запрос.';
}
function profileFieldError(name,about) {
  const invalid=/[\x00-\x1f\x7f-\x9f\p{Cs}\p{Bidi_Control}\p{Zl}\p{Zp}]/u;
  if([...name].length>64||new TextEncoder().encode(name).length>256||[...about].length>160||new TextEncoder().encode(about).length>640)
    return 'Имя — до 64, о себе — до 160 символов.';
  if(invalid.test(name)||invalid.test(about))return 'В тексте есть недопустимые символы.';
  return '';
}
// Preflight dimensions before asking the decoder to allocate memory. Accept
// JPEG (baseline/progressive original) or PNG; the output is always a static
// clean square JPEG from a fresh canvas, independent of source metadata.
function avatarDimensions(b) {
  const u=new Uint8Array(b),v=new DataView(b);
  if(u.length>=24&&u[0]===137&&u[1]===80&&u[2]===78&&u[3]===71&&u[4]===13&&u[5]===10&&u[6]===26&&u[7]===10&&
    v.getUint32(8)===13&&v.getUint32(12)===0x49484452)return [v.getUint32(16),v.getUint32(20)];
  if(u.length<4||u[0]!==255||u[1]!==216)throw new Error('Выберите файл JPEG или PNG.');
  for(let i=2;i+3<u.length;){
    if(u[i++]!==255)break;while(i<u.length&&u[i]===255)i++;
    const marker=u[i++];if(marker===0xda||marker===0xd9)break;
    if(marker===0x01||(marker>=0xd0&&marker<=0xd7))continue;
    if(i+2>u.length)break;const size=v.getUint16(i);
    if(size<2||i+size>u.length)break;
    if((marker===0xc0||marker===0xc1||marker===0xc2)&&size>=8)
      return [v.getUint16(i+5),v.getUint16(i+3)];
    i+=size;
  }
  throw new Error('Не удалось прочитать размеры изображения.');
}
function readAvatarData(file) {
  return new Promise((resolve,reject)=>{
    const reader=new FileReader();
    reader.onload=()=>resolve(reader.result);
    reader.onerror=()=>reject(new Error('Не удалось открыть файл.'));
    reader.readAsDataURL(file);
  });
}

function cleanAvatarJpeg(base64) {
  const binary=atob(base64),bytes=Uint8Array.from(binary,c=>c.charCodeAt(0));
  if(bytes.length<12||bytes.length>65536||bytes[0]!==255||bytes[1]!==216||bytes.at(-2)!==255||bytes.at(-1)!==217)return null;
  let pos=2,out=binary.slice(0,2),sof=false,jfif=false;
  while(pos<bytes.length-2){
    const start=pos;if(bytes[pos++]!==255)return null;
    while(bytes[pos]===255)pos++;
    const marker=bytes[pos++];if(pos+2>bytes.length-2)return null;
    const len=(bytes[pos]<<8)|bytes[pos+1],end=pos+len;if(len<2||end>bytes.length-2)return null;
    if(marker===0xc0){
      if(sof||len<11||bytes[pos+2]!==8||bytes[pos+3]!==0||bytes[pos+4]!==128||bytes[pos+5]!==0||bytes[pos+6]!==128)return null;
      sof=true;
    }
    if(marker===0xda)return sof?out+binary.slice(start):null;
    if(marker===0xe0&&len===16&&binary.slice(pos+2,pos+7)==='JFIF\x00'&&!jfif&&bytes[pos+14]===0&&bytes[pos+15]===0){
      jfif=true;out+=binary.slice(start,end);
    }else if([0xc0,0xc4,0xdb].includes(marker))out+=binary.slice(start,end);
    else if(!((marker>=0xe0&&marker<=0xef)||marker===0xfe))return null;
    pos=end;
  }
  return null;
}

async function encodeAvatar(file) {
  if(!file||file.size<=0||file.size>4*1024*1024)throw new Error('Файл должен быть не больше 4 МБ.');
  const data=await file.arrayBuffer(),[w,h]=avatarDimensions(data);
  if(!w||!h||w>4096||h>4096||w*h>12*1024*1024)throw new Error('Размер изображения слишком большой (до 4096×4096 и 12 Мп).');
  let source;
  try {
    if(typeof createImageBitmap==='function') {
      try {source=await createImageBitmap(file);}catch {}
    }
    if(!source) {
      // CSP allows data: images, not blob:. No object URL can linger.
      const encoded=await readAvatarData(file);
      if(typeof encoded!=='string'||!/^data:image\/(?:jpeg|png);base64,/i.test(encoded))throw new Error('Файл должен быть JPEG или PNG.');
      source=new Image();source.src=encoded;
      if(source.decode)await source.decode();
      else await new Promise((resolve,reject)=>{source.onload=resolve;source.onerror=reject;});
    }
    const sw=source.naturalWidth||source.width,sh=source.naturalHeight||source.height;
    if(!sw||!sh||sw>4096||sh>4096||sw*sh>12*1024*1024)throw new Error('Некорректный размер изображения.');
    const canvas=document.createElement('canvas');canvas.width=canvas.height=128;
    const ctx=canvas.getContext('2d',{alpha:false});
    if(!ctx)throw new Error('Браузер не поддерживает обработку изображений.');
    ctx.fillStyle='#27283a';ctx.fillRect(0,0,128,128);
    const size=Math.min(sw,sh);
    ctx.drawImage(source,(sw-size)/2,(sh-size)/2,size,size,0,0,128,128);
    for(const q of [.88,.74,.60,.46,.35]) {
      const url=canvas.toDataURL('image/jpeg',q);
      if(!url.startsWith('data:image/jpeg;base64,'))break;
      const cleaned=cleanAvatarJpeg(url.slice(23));
      if(cleaned&&cleaned.length<=32768){const jpeg=btoa(cleaned);return {jpeg,url:'data:image/jpeg;base64,'+jpeg};}
    }
    throw new Error('Не удалось сохранить маленький аватар.');
  } finally {
    if(source?.close)source.close();
    else if(source)source.removeAttribute('src');
  }
}
async function showProfileSettings() {
  if(!user)return;
  const uid=user.id,root=el('div','profile-editor',el('p','loading','Загрузка профиля…'));
  dialog('Мой профиль',root);
  const alive=()=>user?.id===uid&&root.isConnected&&modal.open;
  let p;
  try {
    ({profile:p}=await api('profile'));
    if(!alive())return;
    if(!validProfile(p)||p.userId!==uid)throw new Error('Некорректный профиль.');
  }catch(e){if(alive()) {if(e.status===401)return signOut();root.replaceChildren(el('p','error',socialError(e)));}return;}
  selfProfile=p;navigation();
  const preview=el('div','profile-editor-avatar',profileAvatar(p));
  const file=el('input','avatar-file');file.type='file';file.accept='image/jpeg,image/png';file.id='avatar-file';
  const avatarStatus=el('p','hint');avatarStatus.id='avatar-status';avatarStatus.setAttribute('role','status');
  const upload=button('Сохранить аватар',()=>saveAvatar(false),'primary avatar-save');
  const remove=button('Убрать аватар',()=>saveAvatar(true),'warning avatar-remove');
  upload.disabled=true;remove.disabled=!p.hasAvatar;
  let encoded=null,fileEpoch=0,busy=false;
  const lockClose=value=>{const b=modal.querySelector('.line .icon-button');if(b)b.disabled=value;};
  const repaint=()=>{preview.replaceChildren(profileAvatar(p));remove.disabled=busy||!p.hasAvatar;};
  file.onchange=async()=>{
    if(busy||!alive())return;
    const epoch=++fileEpoch;
    encoded=null;upload.disabled=true;avatarStatus.textContent='';
    const chosen=file.files?.[0];file.value='';
    if(!chosen){repaint();return;}
    avatarStatus.textContent='Обработка изображения…';
    try {
      const result=await encodeAvatar(chosen);
      if(!alive()||epoch!==fileEpoch)return;
      encoded=result.jpeg;
      const img=el('img','avatar-local-preview');img.alt='Предпросмотр нового аватара';img.src=result.url;
      preview.replaceChildren(img);avatarStatus.textContent='Предпросмотр. Фото будет отправлено только после сохранения.';
      upload.disabled=false;
    }catch(e){if(alive()&&epoch===fileEpoch){repaint();avatarStatus.textContent=e.message;}}
  };
  async function saveAvatar(clear) {
    if(busy||!alive()||(!clear&&!encoded))return;
    busy=true;++fileEpoch;file.disabled=upload.disabled=remove.disabled=true;
    modal.setAttribute('aria-busy','true');lockClose(true);
    try {
      const {profile}=await api('profile/avatar',{jpeg:clear?null:encoded});
      if(!alive())return;
      if(!validProfile(profile)||profile.userId!==uid)throw new Error('Некорректный результат.');
      p=selfProfile=profile;encoded=null;repaint();navigation();avatarStatus.textContent=clear?'Аватар удалён.':'Аватар сохранён.';
    }catch(e){if(alive()){if(e.status===401)return signOut();avatarStatus.textContent=socialError(e);}}
    finally {busy=false;if(alive())lockClose(false);modal.removeAttribute('aria-busy');if(alive()){file.disabled=false;upload.disabled=!encoded;remove.disabled=!p.hasAvatar;}}
  }
  const form=el('form','profile-form');
  const name=el('input','');name.id='profile-display-name';name.maxLength=128;name.value=p.displayName;name.autocomplete='off';
  const about=el('textarea','');about.id='profile-about';about.maxLength=320;about.rows=4;about.value=p.about;
  const status=el('p','hint');status.id='profile-status';status.setAttribute('role','status');
  const submit=el('button','primary profile-save','Сохранить профиль');submit.type='submit';
  form.append(el('label','','Отображаемое имя',name),el('p','hint','До 64 символов. Пустое имя вернёт @username.'),
    el('label','','О себе',about),el('p','hint','До 160 символов.'),status,submit);
  form.onsubmit=async e=>{
    e.preventDefault();if(busy||!alive()||submit.disabled)return;
    const displayName=name.value.trim().normalize('NFC'),bio=about.value.trim().normalize('NFC'),problem=profileFieldError(displayName,bio);
    if(problem){status.textContent=problem;return;}
    busy=true;submit.disabled=name.disabled=about.disabled=file.disabled=upload.disabled=remove.disabled=true;modal.setAttribute('aria-busy','true');lockClose(true);
    try {
      const {profile}=await api('action',{action:'profile.update',displayName,about:bio});
      if(!alive())return;
      if(!validProfile(profile)||profile.userId!==uid)throw new Error('Некорректный ответ профиля.');
      p=selfProfile=profile;name.value=p.displayName;about.value=p.about;identityName.textContent=profileName(p);navigation();
      if(!encoded)repaint();status.textContent='Профиль сохранён.';
    }catch(e){if(alive()){if(e.status===401)return signOut();status.textContent=socialError(e);}}
    finally {busy=false;if(alive())lockClose(false);modal.removeAttribute('aria-busy');if(alive()){submit.disabled=name.disabled=about.disabled=file.disabled=false;upload.disabled=!encoded;remove.disabled=!p.hasAvatar;}}
  };
  const identityName=el('strong','',profileName(p));
  root.replaceChildren(el('div','profile-hero',preview,el('div','profile-identity',identityName,
    el('small','','@'+p.username),el('p','hint','Имя пользователя неизменно.'))),
    el('section','profile-avatar-settings',el('label','','Фото профиля',file),el('p','hint','JPEG или PNG, до 4 МБ. Обрезка по центру, 128 × 128; метаданные удаляются.'),
      avatarStatus,el('div','social-actions',upload,remove)),form);
}
function showContactProfile(s,peer) {
  if(!currentSocial(s)||!validId(peer.userId))return;
  const root=el('div','profile-editor',el('p','loading','Загрузка…'));
  dialog('Профиль',root);s.profilePeer={id:peer.userId,root,relation:peer.relation};
  const alive=()=>currentSocial(s)&&root.isConnected&&modal.open;
  void (async()=>{
    try {
      const {profile:p}=await api('profiles/'+peer.userId);
      if(!alive())return;
      if(!validProfile(p)||p.userId!==peer.userId)throw new Error('Некорректный профиль.');
      root.replaceChildren(el('div','profile-hero',profileAvatar(p),el('div','profile-identity',el('strong','',profileName(p)),el('small','','@'+p.username))),
        p.about?el('p','profile-about',p.about):el('p','hint','Нет описания.'));
    }catch(e){if(alive()){if(e.status===401)return signOut();root.replaceChildren(el('p','error',socialError(e)));}}
  })();
}


function currentSocial(s){return social===s&&user?.id===s.accountId;}
function currentDM(d){return d&&currentSocial(d.social)&&d.social.dm===d;}
function closeDM(s) {
  const d=s?.dm;if(!d)return;
  s.dm=null;clearTimeout(d.timer);d.controller?.abort();d.sendController?.abort();
  if(history.state?.taktDm)history.replaceState(null,'');
  d.messages.clear();d.input.value='';d.attempt=null;d.peerProfile=null;d.log.replaceChildren();
  content.classList.remove('chat','dm-chat');
}
function closeSocial() {
  const s=social;if(!s)return;
  social=null;closeDM(s);clearTimeout(s.timer);s.controller?.abort();s.lookupController?.abort();
  s.contacts=[];s.conversations=[];s.lookup=null;s.root?.replaceChildren();
  content.classList.remove('social-view');
}
function validContact(c) {return validProfile(c)&&contactRelations.has(c.relation)&&c.relation!=='none';}
function validLookup(c) {return c&&validId(c.userId)&&validHandle(c.username)&&contactRelations.has(c.relation);}
function validConversation(c) {
  return validLookup(c)&&typeof c.canSend==='boolean'&&typeof c.hasMessages==='boolean'&&
    Number.isSafeInteger(c.lastMessageId)&&c.lastMessageId>=0&&Number.isSafeInteger(c.updatedAt)&&c.updatedAt>=0&&c.updatedAt<8640000000000&&
    (!c.canSend||c.relation==='friend')&&c.hasMessages===(c.lastMessageId>0);
}
const relationName={none:'Нет связи',incoming:'Входящий запрос',outgoing:'Исходящий запрос',friend:'Друг',blocked:'Заблокирован'};
function showFriends() {
  if(!user)return;
  if(modal.open)modal.close();
  closeSocial();revision++;closeChat();voiceView=null;media.setViewVisible(false);
  drawer.close();content.classList.remove('voice-room','chat');
  content.classList.add('social-view');
  const s={accountId:user.id,contacts:[],conversations:[],lookup:null,dm:null,timer:null,controller:null,lookupController:null,
    loaded:false,busy:false,hash:null,retryAt:0};
  social=s;
  const root=el('section','social-shell');s.root=root;
  const status=el('p','hint social-status','Загрузка друзей…');status.id='friends-status';status.setAttribute('role','status');s.status=status;
  const refresh=button('Обновить друзей',()=>refreshSocial(s,true),'icon-button friends-refresh','refresh');s.refresh=refresh;
  const list=el('div','social-lists');s.list=list;
  const form=el('form','friend-lookup-form');
  const query=el('input','');query.id='friend-username';query.placeholder='@username';query.autocomplete='off';query.autocapitalize='none';query.spellcheck=false;query.maxLength=33;query.required=true;
  const find=el('button','primary friend-lookup','Найти');find.type='submit';
  const found=el('div','friend-lookup-result');found.id='friend-lookup-result';found.setAttribute('aria-live','polite');s.found=found;
  form.append(el('label','','Добавить друга по точному @username',query),el('div','friend-lookup-actions',find));
  form.onsubmit=e=>{e.preventDefault();void lookupFriend(s,query,find);};
  query.oninput=()=>{s.lookup=null;s.lookupController?.abort();found.replaceChildren();};
  root.append(el('div','line social-heading',el('div','',el('small','eyebrow','ВАШИ КОНТАКТЫ'),el('h1','','Друзья и сообщения')),refresh),
    el('p','scope','Ищите друзей по точному имени пользователя. Личное сообщение можно отправить только после взаимного принятия запроса.'),
    el('section','social-card friend-add-card',el('h2','','Новый друг'),form,found),status,list);
  content.replaceChildren(root);content.focus({preventScroll:true});navigation();
  void refreshSocial(s,true);
}
async function lookupFriend(s,input,find) {
  if(!currentSocial(s)||s.dm||s.lookupController||s.busy)return;
  const name=input.value.trim().replace(/^@/,'');
  if(!validHandle(name)){s.found.replaceChildren(el('p','error','Введите точное имя: 3–32 латинские буквы, цифры или _.'));return;}
  const controller=new AbortController();s.lookupController=controller;
  s.lookup=null;s.found.replaceChildren(el('p','hint','Поиск…'));find.disabled=true;
  try {
    const {contact}=await api('contacts/lookup',{username:input.value.trim()},controller.signal);
    if(!currentSocial(s)||controller.signal.aborted||s.dm)return;
    if(!validLookup(contact)||contact.userId===s.accountId)throw new Error('Пользователь недоступен.');
    s.lookup=contact;renderLookup(s);
  }catch(e){if(currentSocial(s)&&!controller.signal.aborted&&!s.dm){
    if(e.status===401)return signOut('Сессия истекла. Войдите снова.');
    s.found.replaceChildren(el('p','error',e.status===404?'Пользователь не найден или недоступен.':socialError(e)));
  }}finally {if(s.lookupController===controller)s.lookupController=null;find.disabled=false;}
}
function personRow(peer) {
  const body=el('div','social-person-label',el('strong','',profileName(peer)),el('small','','@'+peer.username));
  if(peer.about)body.append(el('p','social-bio',peer.about));
  return el('div','social-person',profileAvatar(peer),body);
}
function contactActionButton(s,c,label,action,style='',confirmation='') {
  return button(label,()=>{
    const data=['contact.request','contact.block'].includes(action)?{username:c.username}:{userId:c.userId};
    if(confirmation)confirmSocialAction(s,label,confirmation,action,data);
    else void mutateContact(s,action,data);
  },style);
}
function contactActions(s,c,{lookup=false}={}) {
  const actions=el('div','social-actions');
  const add=(...args)=>actions.append(contactActionButton(s,c,...args));
  if(c.relation==='none')add('Отправить запрос','contact.request','primary friend-request');
  if(c.relation==='incoming'){add('Принять','contact.accept','primary contact-accept');add('Отклонить','contact.decline','contact-decline');}
  if(c.relation==='outgoing')add('Отменить запрос','contact.cancel','contact-cancel');
  if(c.relation==='friend'){
    actions.append(button('Написать',()=>showDM(s,c),'primary dm-open','send'));
    if(!lookup)actions.append(button('Профиль',()=>showContactProfile(s,c),'contact-profile'));
    add('Удалить из друзей','contact.remove','warning contact-remove','Переписка сохранится, но новые сообщения будут недоступны до нового взаимного запроса.');
  }
  if(c.relation==='blocked')add('Разблокировать','contact.unblock','contact-unblock');
  else add('Заблокировать','contact.block','warning contact-block','Запросы и новые личные сообщения между вами будут недоступны. Старая переписка сохранится только для участников.');
  return actions;
}
function renderLookup(s) {
  if(!currentSocial(s)||!s.lookup||s.dm)return;
  // Only the minimal exact lookup result; richer profile is separately scoped.
  const c=s.lookup;
  s.found.replaceChildren(el('div','social-lookup-card',personRow(c),el('p','hint',relationName[c.relation]),contactActions(s,c,{lookup:true})));
}
function confirmSocialAction(s,label,description,action,data) {
  if(!currentSocial(s)||s.busy)return;
  const status=el('p','error');status.setAttribute('role','alert');
  const cancel=button('Отмена',()=>modal.close());
  const confirm=button(label,async()=>{
    if(!currentSocial(s)||s.busy)return;
    confirm.disabled=cancel.disabled=true;modal.setAttribute('aria-busy','true');
    try {if(await mutateContact(s,action,data,status))modal.close();}
    finally {modal.removeAttribute('aria-busy');confirm.disabled=cancel.disabled=false;}
  },'danger social-confirm');
  dialog(label,el('p','description',description),status,el('div','actions',cancel,confirm));cancel.focus();
}
async function mutateContact(s,action,data,status=s.status) {
  if(!currentSocial(s)||s.busy)return false;
  s.busy=true;status.textContent='Выполнение…';
  try {
    const result=await api('action',{action,...data});
    if(!currentSocial(s))return false;
    if(result.ok!==true)throw new Error('Не удалось подтвердить действие.');
    // Never keep richer stale profile details after a relationship mutation.
    s.lookup=null;s.found.replaceChildren();s.hash=null;s.contacts=[];s.conversations=[];s.list.replaceChildren();
    s.status.textContent='Готово. Обновление списка…';
    s.controller?.abort();
    return true;
  }catch(e){if(currentSocial(s)){
    if(e.status===401){signOut('Сессия истекла. Войдите снова.');return false;}
    status.textContent=socialError(e);
  }return false;}finally {s.busy=false;if(currentSocial(s)&&!s.dm)void refreshSocial(s,true);}
}
function renderFriendLists(s) {
  if(!currentSocial(s)||s.dm)return;
  const groups=[['friend','Мои друзья'],['incoming','Входящие запросы'],['outgoing','Исходящие запросы'],['blocked','Заблокированные']];
  const nodes=[];
  for(const [relation,label] of groups) {
    const contacts=s.contacts.filter(c=>c.relation===relation);
    const section=el('section','social-card contacts-group',el('h2','',label+' · '+contacts.length));
    section.dataset.relation=relation;
    if(!contacts.length)section.append(empty(relation==='friend'?'Пока нет друзей.':'Список пуст.'));
    for(const c of contacts){
      const item=el('article','contact-card',personRow(c),contactActions(s,c));
      item.dataset.contactId=String(c.userId);item.dataset.relation=relation;section.append(item);
    }
    nodes.push(section);
  }
  const conv=el('section','social-card conversations-group',el('h2','','Личные сообщения · '+s.conversations.length));
  if(!s.conversations.length)conv.append(empty('Нет переписок.'));
  for(const c of s.conversations){
    const p=s.contacts.find(x=>x.userId===c.userId&&x.relation==='friend')||c;
    const caption=c.hasMessages?'Последнее сообщение · '+date(c.updatedAt):'Новая переписка';
    const entry=button(el('div','social-conversation-info',personRow(p),el('small','',caption+(c.canSend?'':' · Только чтение'))),
      ()=>showDM(s,p),'dm-conversation');
    entry.dataset.peerId=String(c.userId);conv.append(entry);
  }
  s.list.replaceChildren(conv,...nodes);
}
function scheduleSocial(s,delay=10000) {
  clearTimeout(s.timer);
  if(currentSocial(s)&&!s.dm&&!document.hidden)s.timer=setTimeout(()=>refreshSocial(s),Math.max(delay,s.retryAt-Date.now()));
}
async function refreshSocial(s,explicit=false) {
  if(!currentSocial(s)||s.dm||document.hidden||s.busy)return;
  if(s.controller){if(explicit&&s.controller.signal.aborted)scheduleSocial(s,250);return;}
  if(Date.now()<s.retryAt)return scheduleSocial(s,0);
  clearTimeout(s.timer);
  const controller=new AbortController();s.controller=controller;s.refresh.disabled=true;
  try {
    const [{contacts},{conversations}]=await Promise.all([api('contacts',null,controller.signal),api('dms',null,controller.signal)]);
    if(!currentSocial(s)||controller.signal.aborted||s.dm)return;
    if(!Array.isArray(contacts)||contacts.length>200||!contacts.every(validContact)||new Set(contacts.map(p=>p.userId)).size!==contacts.length||
      !Array.isArray(conversations)||conversations.length>300||!conversations.every(validConversation)||new Set(conversations.map(p=>p.userId)).size!==conversations.length)
      throw new Error('Не удалось проверить список контактов.');
    const hash=JSON.stringify([contacts,conversations]);
    s.contacts=contacts;s.conversations=conversations;
    if(s.hash!==hash){s.hash=hash;renderFriendLists(s);}
    if(s.lookup){const p=contacts.find(c=>c.userId===s.lookup.userId);if((p?.relation||'none')!==s.lookup.relation){s.lookup=null;s.found.replaceChildren();}}
    if(s.profilePeer?.root.isConnected&&modal.open&&(contacts.find(c=>c.userId===s.profilePeer.id)?.relation||'none')!==s.profilePeer.relation){modal.close();s.profilePeer=null;}
    s.loaded=true;s.retryAt=0;s.status.textContent='Контакты обновлены.';
  }catch(e){
    if(!currentSocial(s)||controller.signal.aborted||s.dm)return;
    if(e.status===401)return signOut('Сессия истекла. Войдите снова.');
    s.contacts=[];s.conversations=[];s.lookup=null;s.found.replaceChildren();s.list.replaceChildren();s.hash=null;
    if(s.profilePeer?.root.isConnected&&modal.open){modal.close();s.profilePeer=null;}
    s.status.textContent=e.status===404?'На этом сервере пока нет раздела друзей.':socialError(e);
    s.retryAt=Date.now()+1000*(e.status===429?Math.max(60,e.retryAfter||0):30);
  }finally {
    if(s.controller===controller)s.controller=null;
    if(currentSocial(s)&&!s.dm){s.refresh.disabled=false;scheduleSocial(s,controller.signal.aborted?0:10000);}
  }
}


function showDM(s,peer) {
  if(!currentSocial(s)||!validLookup(peer)||peer.userId===s.accountId)return;
  if(peer.relation!=='friend'&&!s.conversations.some(c=>c.userId===peer.userId))return;
  closeDM(s);clearTimeout(s.timer);s.controller?.abort();s.lookupController?.abort();
  const d={social:s,peerId:peer.userId,peerName:peer.username,peerProfile:validProfile(peer)?peer:null,
    messages:new Map(),loaded:false,canSend:false,hasOlder:false,denied:false,timer:null,controller:null,
    sendController:null,sending:false,attempt:null,blockedAttempt:false,lastPoll:0,retryAt:0,failures:0};
  s.dm=d;s.lookup=null;s.contacts=[];s.conversations=[];s.list.replaceChildren();s.found.replaceChildren();
  if(!history.state?.taktDm)history.pushState({taktDm:true},'');
  const back=button('К друзьям',()=>showFriends(),'chat-back dm-back');
  const refresh=button('Обновить переписку',()=>refreshDM(d),'icon-button dm-refresh','refresh');d.refresh=refresh;
  const title=el('div','chat-title dm-title',profileAvatar(d.peerProfile||peer),el('div','',el('small','eyebrow','ЛИЧНЫЕ СООБЩЕНИЯ'),el('h1','room-title',profileName(d.peerProfile||peer)),el('small','dm-handle','@'+peer.username)));
  d.title=title;
  const log=el('div','chat-log dm-log');log.id='dm-log';log.tabIndex=0;log.setAttribute('role','log');log.setAttribute('aria-live','polite');
  const older=button('Загрузить предыдущие',()=>refreshDM(d,true),'dm-older');older.hidden=true;d.older=older;
  const entries=el('div','dm-entries',empty('Загрузка сообщений…'));d.entries=entries;d.log=log;
  log.append(older,entries);
  const status=el('p','hint chat-poll-status dm-status','Проверка доступа…');status.id='dm-status';status.setAttribute('role','status');d.status=status;
  const form=el('form','chat-form dm-form');d.form=form;
  const input=el('textarea','');input.id='dm-message';input.rows=2;input.maxLength=1000;input.placeholder='Сообщение для @'+peer.username;input.autocomplete='off';d.input=input;
  const label=el('label','','Личное сообщение');label.htmlFor=input.id;
  const count=el('p','hint');count.id='dm-count';d.count=count;
  const send=el('button','primary send-message dm-send',el('span','send-label','Отправить'),icon('send'));send.type='submit';d.send=send;
  const sendStatus=el('p','hint chat-send-status');sendStatus.id='dm-send-status';sendStatus.setAttribute('role','status');d.sendStatus=sendStatus;
  input.setAttribute('aria-describedby','dm-count dm-send-status dm-status');
  d.emoji=emojiPicker(input,()=>currentDM(d)&&d.canSend&&!d.denied);
  form.append(label,d.emoji.panel,el('div','composer',input,d.emoji.toggle,send),el('div','chat-actions',count,sendStatus));
  form.onsubmit=e=>{e.preventDefault();void sendDM(d);};
  input.oninput=()=>{if(d.attempt&&d.attempt.text!==input.value){d.attempt=null;d.blockedAttempt=false;sendStatus.textContent='';}syncDMForm(d);};
  input.onkeydown=e=>{if((e.ctrlKey||e.metaKey)&&e.key==='Enter'&&!e.isComposing){e.preventDefault();if(!send.disabled)form.requestSubmit();}};
  content.classList.remove('social-view');content.classList.add('chat','dm-chat');
  content.replaceChildren(el('div','line chat-heading',title,el('div','chat-header-actions',back,refresh)),
    el('div','chat-privacy',icon('shield'),el('p','','Только участники переписки могут её читать. TLS защищает передачу; сообщения хранятся на сервере, это не сквозное шифрование.')),
    log,status,form);
  syncDMForm(d);
  content.focus({preventScroll:true});navigation();
  void refreshDM(d);
}
function syncDMForm(d) {
  if(!currentDM(d))return;
  const text=d.input.value.replace(/\r\n/g,'\n'),problem=textError(text);
  const enabled=d.canSend&&!document.hidden&&!d.denied;
  d.input.disabled=!enabled||d.sending;d.emoji?.disable(!enabled||d.sending);
  d.send.disabled=!enabled||d.sending||Boolean(problem)||d.blockedAttempt;
  d.count.textContent=[...text].length+'/500'+(text&&problem?' · '+problem:'');
  d.count.classList.toggle('invalid',Boolean(text&&problem));
  d.input.setAttribute('aria-invalid',String(Boolean(text&&problem)));
  const label=d.sending?'Отправляется…':d.attempt?.text===text?'Повторить отправку':'Отправить';
  d.send.replaceChildren(el('span','send-label',label),icon('send'));
  d.send.setAttribute('aria-label',label);d.send.title=label;
  d.form.setAttribute('aria-busy',String(d.sending));
}
function safeDMMessage(d,m){return validMessage(m)&&[d.peerId,d.social.accountId].includes(m.senderId)&&validHandle(m.username);}
function paintDM(d,forceBottom=false) {
  if(!currentDM(d)||d.denied)return;
  const atBottom=!d.loaded||d.log.scrollHeight-d.log.scrollTop-d.log.clientHeight<55;
  const first=[...d.entries.children].find(n=>n.getBoundingClientRect().bottom>d.log.getBoundingClientRect().top);
  const anchorId=first?.dataset.messageId,anchorTop=first?.getBoundingClientRect().top;
  const ids=[...d.messages.keys()].sort((a,b)=>a-b),existing=new Map([...d.entries.children].map(n=>[Number(n.dataset.messageId),n]));
  for(const [id,node] of existing)if(!d.messages.has(id))node.remove();
  d.entries.querySelector('.empty')?.remove();
  for(const id of ids){
    if(existing.has(id))continue;
    const m=d.messages.get(id),body=el('p','message-text',m.text);body.dir='auto';
    const time=el('time','message-time',messageTime(m.createdAt));time.dateTime=new Date(m.createdAt*1000).toISOString();time.title=date(m.createdAt);
    const item=el('article','message',avatar(m.username),el('div','message-content',el('div','message-meta',el('strong','','@'+m.username),time),body));
    item.dataset.messageId=String(id);item.dataset.tone=item.querySelector('.avatar').dataset.tone;
    if(m.senderId===d.social.accountId)item.classList.add('own');
    const after=[...d.entries.children].find(n=>Number(n.dataset.messageId)>id);
    d.entries.insertBefore(item,after||null);
  }
  if(!ids.length)d.entries.append(empty('Пока нет сообщений. Начните разговор.'));
  d.older.hidden=!d.hasOlder||ids.length>=500;d.older.disabled=Boolean(d.controller);
  if(forceBottom||atBottom)d.log.scrollTop=d.log.scrollHeight;
  else if(anchorId){const anchor=[...d.entries.children].find(n=>n.dataset.messageId===anchorId);if(anchor)d.log.scrollTop+=anchor.getBoundingClientRect().top-anchorTop;}
  d.loaded=true;
}
function clearDMAccess(d,denied=false) {
  if(!currentDM(d))return;
  d.canSend=false;d.sendController?.abort();d.input.value='';d.attempt=null;d.blockedAttempt=false;d.sendStatus.replaceChildren();
  // A nonfriend/history-only response may still grant access to old messages,
  // not to their private current profile fields or avatar.
  if(d.peerProfile){d.peerProfile=null;d.title.replaceChildren(avatar(d.peerName),
    el('div','',el('small','eyebrow','ЛИЧНЫЕ СООБЩЕНИЯ'),el('h1','room-title','@'+d.peerName)));}
  if(denied){
    d.denied=true;clearTimeout(d.timer);d.controller?.abort();d.sendController?.abort();
    d.messages.clear();d.entries.replaceChildren(empty('Переписка недоступна.'));d.older.hidden=true;
    d.status.textContent='Доступ к переписке ограничен.';d.form.hidden=true;d.refresh.disabled=true;
  }else d.sendStatus.textContent='Только чтение. Для новых сообщений нужен взаимный статус друзей.';
  syncDMForm(d);
}
function scheduleDM(d,delay=5000) {
  clearTimeout(d.timer);
  if(currentDM(d)&&!d.denied&&!document.hidden)d.timer=setTimeout(()=>refreshDM(d),Math.max(delay,d.retryAt-Date.now(),d.lastPoll+2000-Date.now()));
}
async function refreshDM(d,older=false) {
  if(!currentDM(d)||d.denied||document.hidden||d.controller)return;
  if(Date.now()<d.retryAt)return scheduleDM(d,0);
  if(!older&&Date.now()<d.lastPoll+2000)return scheduleDM(d,0);
  const ids=[...d.messages.keys()].sort((a,b)=>a-b);
  if(older&&(!ids.length||!d.hasOlder||ids.length>=500))return;
  clearTimeout(d.timer);const controller=new AbortController();d.controller=controller;
  if(!older)d.lastPoll=Date.now();
  d.refresh.disabled=d.older.disabled=true;
  try{
    const path='dms/'+d.peerId+'/messages'+(older?'/before/'+ids[0]:'');
    const data=await api(path,null,controller.signal);
    if(!currentDM(d)||controller.signal.aborted||document.hidden)return;
    if(data.peerId!==d.peerId||typeof data.canSend!=='boolean'||typeof data.hasMore!=='boolean'||!Array.isArray(data.messages)||data.messages.length>50||
      !data.messages.every((m,i,a)=>safeDMMessage(d,m)&&(!i||a[i-1].id<m.id)&&(!older||m.id<ids[0])))throw new Error('Не удалось проверить историю сообщений.');
    if(!d.loaded||older)d.hasOlder=data.hasMore;
    else if(data.hasMore&&d.messages.size<=50)d.hasOlder=true;
    for(const m of data.messages)d.messages.set(m.id,m);
    // Keep at most 500 rendered messages. Explicit earlier pages can reach
    // older history again after opening the conversation afresh.
    const merged=[...d.messages.keys()].sort((a,b)=>a-b);
    if(merged.length>500){
      const drop=merged.slice(0,merged.length-500);
      for(const id of drop)d.messages.delete(id);
      d.hasOlder=true;
    }
    d.canSend=data.canSend;d.failures=0;d.retryAt=0;
    if(!data.canSend)clearDMAccess(d);
    else if(d.sendStatus.textContent.startsWith('Только чтение.'))d.sendStatus.replaceChildren();
    paintDM(d);
    d.status.textContent=(data.canSend?'Переписка обновлена.':'Только чтение: сейчас вы не друзья.')+
      (d.messages.size>=500&&d.hasOlder?' Показано до 500 сообщений за один просмотр.':'');
    syncDMForm(d);
  }catch(e){
    if(!currentDM(d)||controller.signal.aborted)return;
    if(e.status===401)return signOut('Сессия истекла. Войдите снова.');
    if(e.status===403||e.status===404)return clearDMAccess(d,true);
    d.canSend=false;syncDMForm(d);
    const wait=e.status===429?Math.max(60,e.retryAfter||0):Math.min(30,5*2**Math.min(3,d.failures++));
    d.retryAt=Date.now()+wait*1000;d.status.textContent='Не удалось проверить доступ. Повтор через '+wait+' сек.';
  }finally {
    if(d.controller===controller)d.controller=null;
    if(currentDM(d)&&!d.denied){d.refresh.disabled=d.older.disabled=false;scheduleDM(d,controller.signal.aborted?0:5000);}
  }
}
async function sendDM(d) {
  if(!currentDM(d)||d.denied||!d.canSend||d.sending||document.hidden||d.blockedAttempt)return;
  const text=d.input.value.replace(/\r\n/g,'\n');
  if(textError(text))return;
  if(d.attempt?.text!==text)d.attempt={text,nonce:[...crypto.getRandomValues(new Uint8Array(16))].map(n=>n.toString(16).padStart(2,'0')).join('')};
  const attempt=d.attempt,controller=new AbortController();d.sendController=controller;d.sending=true;d.sendStatus.replaceChildren();syncDMForm(d);
  try{
    const result=await api('action',{action:'dm.send',userId:d.peerId,text,clientNonce:attempt.nonce},controller.signal);
    if(!currentDM(d)||d.denied||controller.signal.aborted)return;
    if(result.peerId!==d.peerId||!safeDMMessage(d,result.message)||result.message.senderId!==d.social.accountId||result.message.text!==text)throw new Error('Не удалось подтвердить отправку.');
    d.attempt=null;d.input.value='';d.sendStatus.textContent='Сообщение сохранено сервером.';
    d.messages.set(result.message.id,result.message);
    if(d.messages.size>500){d.messages.delete(Math.min(...d.messages.keys()));d.hasOlder=true;}
    paintDM(d,true);d.controller?.abort();scheduleDM(d,0);
  }catch(e){
    if(!currentDM(d)||d.denied||controller.signal.aborted)return;
    if(e.status===401)return signOut('Сессия истекла. Войдите снова.');
    if(e.status===403||e.status===404){clearDMAccess(d);d.status.textContent='Отправка недоступна. Проверяем доступ…';d.controller?.abort();scheduleDM(d,0);return;}
    if(e.status===409&&['dm_full','nonce_conflict','message_expired'].includes(e.code)){
      d.blockedAttempt=true;d.sendStatus.textContent=e.code==='dm_full'?'Лимит хранения личных сообщений достигнут; старые сообщения сохранены.':socialError(e);
    }else if([400,413,415].includes(e.status)){d.attempt=null;d.sendStatus.textContent=socialError(e);}
    else d.sendStatus.textContent=socialError(e)+' Повторите ту же отправку, чтобы исключить дублирование.';
  }finally {
    d.sending=false;if(d.sendController===controller)d.sendController=null;
    if(currentDM(d))syncDMForm(d);
  }
}
document.addEventListener('visibilitychange',()=>{
  const s=social;if(!s)return;
  if(document.hidden){
    clearTimeout(s.timer);s.controller?.abort();s.lookupController?.abort();
    if(s.dm){clearTimeout(s.dm.timer);s.dm.controller?.abort();s.dm.canSend=false;syncDMForm(s.dm);}
  }else if(s.dm) {s.dm.lastPoll=0;void refreshDM(s.dm);}
  else void refreshSocial(s,true);
});
window.addEventListener('popstate',()=>{if(social?.dm)showFriends();});

// Room lookup is a session-local view of verified memberships and room
// metadata already loaded through the normal selected-community API.
// Server owners' nonmember "admin" metadata never enters this catalog.
function foldRoomName(value) {
  return String(value).normalize('NFKC').toLowerCase().replace(/\u0307/g,'').replace(/\u03c2/g,'σ').replace(/\s+/gu,' ').trim();
}
function memberCommunities(items) {
  return Array.isArray(items)?items.filter(c=>Number.isSafeInteger(c?.id)&&c.id>0&&typeof c.name==='string'&&c.name.length<=256&&
    ['owner','moderator','member'].includes(c.role)).slice(0,100):[];
}
function pruneRoomCatalog(items) {
  const allowed=new Map(memberCommunities(items).map(c=>[c.id,c]));
  for(const [id,entry] of roomCatalog){
    const c=allowed.get(id);
    if(!c)roomCatalog.delete(id);else entry.communityName=c.name;
  }
}
function rememberRoomCatalog(c) {
  if(!user||!memberCommunities([c]).length||!Array.isArray(c.members)||!c.members.some(m=>m.id===user.id)||!Array.isArray(c.channels)){
    if(c?.id)roomCatalog.delete(c.id);return;
  }
  const rooms=c.channels.filter(ch=>Number.isSafeInteger(ch?.id)&&ch.id>0&&typeof ch.name==='string'&&ch.name.length<=256&&['text','voice'].includes(ch.kind))
    .slice(0,100).map(ch=>({id:ch.id,name:ch.name,kind:ch.kind}));
  if(!roomCatalog.has(c.id)&&roomCatalog.size>=100)roomCatalog.delete(roomCatalog.keys().next().value);
  roomCatalog.set(c.id,{communityName:c.name,rooms});
}
function closeRoomSearch() {
  const old=roomSearch;roomSearch=null;
  if(old){old.controller.abort();old.results.replaceChildren();}
}
function currentRoomSearch(s) {
  return roomSearch===s&&modal.open&&user?.id===s.accountId;
}
function roomSearchEntries(s) {
  const rows=[];
  for(const c of s.members){
    rows.push({kind:'community',communityId:c.id,name:c.name,communityName:c.name,caption:'Сообщество · '+roles[c.role]});
    const loaded=roomCatalog.get(c.id);
    if(!loaded)continue;
    for(const ch of loaded.rooms){
      const type=ch.kind==='voice'?'Голосовая комната':'Текстовая комната';
      rows.push({kind:ch.kind,communityId:c.id,roomId:ch.id,name:ch.name,communityName:c.name,caption:type+' · '+c.name});
    }
  }
  return rows;
}
function renderRoomSearch(s) {
  if(!currentRoomSearch(s))return;
  s.results.replaceChildren();
  s.clear.disabled=!s.input.value;
  s.retry.hidden=!s.error;
  if(s.loading){s.status.textContent='Проверяем доступ к вашим сообществам…';return;}
  if(s.error){s.status.textContent='Не удалось проверить доступ. Повторите поиск.';return;}
  const query=foldRoomName(s.input.value),rows=roomSearchEntries(s);
  const matches=rows.filter(r=>foldRoomName(r.kind==='community'?r.name:r.communityName+' '+r.name).includes(query));
  const rank=r=>{
    const name=foldRoomName(r.name);
    return (query?(name===query?0:name.startsWith(query)?1:name.includes(query)?2:3):(r.kind==='community'?0:1))*4+(r.communityId===selected?0:1);
  };
  matches.sort((a,b)=>rank(a)-rank(b)||a.communityId-b.communityId||(a.roomId||0)-(b.roomId||0));
  const visible=matches.slice(0,80),loaded=s.members.filter(c=>roomCatalog.has(c.id)).length;
  s.status.textContent=(query?'Найдено: '+matches.length:'Доступно: '+matches.length)+
    (matches.length>visible.length?' · показано '+visible.length:'')+' · комнаты '+loaded+' из '+s.members.length+' сообществ';
  if(!visible.length){
    s.results.append(empty(query?'Ничего не найдено. Попробуйте другое название.':'Пока нет доступных сообществ.'));
    return;
  }
  for(const entry of visible){
    const action=button(textBlock(entry.name,entry.caption),()=>selectRoomSearch(s,entry),'room-search-result',
      entry.kind==='voice'?'sound':entry.kind==='text'?'hash':'people');
    action.title=entry.name;
    action.dataset.communityId=String(entry.communityId);
    action.dataset.resultKind=entry.kind;
    if(entry.roomId)action.dataset.roomId=String(entry.roomId);
    action.setAttribute('aria-label',entry.kind==='community'?'Открыть сообщество '+entry.name:
      'Открыть '+(entry.kind==='voice'?'голосовую':'текстовую')+' комнату '+entry.name+' в сообществе '+entry.communityName);
    if(entry.communityId===selected&&((entry.kind==='community'&&!activeChat&&!voiceView)||
      entry.roomId&&(activeChat?.channelId===entry.roomId||voiceView?.channelId===entry.roomId)))action.setAttribute('aria-current','page');
    s.results.append(action);
  }
}
async function refreshRoomSearch(s) {
  if(!currentRoomSearch(s))return;
  s.loading=true;s.error=false;s.members=[];renderRoomSearch(s);
  try {
    const data=await api('communities',undefined,s.controller.signal);
    if(!currentRoomSearch(s))return;
    if(!Array.isArray(data.communities))throw new Error('invalid room catalog');
    pruneRoomCatalog(data.communities);s.members=memberCommunities(data.communities);
  }catch(e){
    if(!currentRoomSearch(s))return;
    if(e.status===401){signOut('Сеанс завершён. Войдите снова.');return;}
    s.error=true;
  }
  if(currentRoomSearch(s)){s.loading=false;renderRoomSearch(s);}
}
function showRoomSearch() {
  if(!user)return;
  const input=el('input','');input.type='search';input.id='room-search-input';input.autocomplete='off';input.spellcheck=false;input.maxLength=256;
  input.placeholder='Например: Гостиная, Друзья';
  const status=el('p','hint room-search-status');status.id='room-search-status';status.setAttribute('role','status');
  const results=el('div','room-search-results');results.id='room-search-results';results.setAttribute('aria-label','Результаты поиска комнат');
  const clear=button('Очистить',()=>{input.value='';renderRoomSearch(s);input.focus();},'room-search-clear');
  const retry=button('Повторить',()=>{void refreshRoomSearch(s);},'room-search-retry','refresh');retry.hidden=true;
  const label=el('label','','Название сообщества или комнаты');label.htmlFor=input.id;
  const field=el('div','room-search-field',label,el('div','room-search-input-row',input,clear));
  dialog('Комнаты и поиск',
    el('p','description','Поиск по моим сообществам и комнатам уже открытых сообществ. Чтобы увидеть комнаты другого сообщества, сначала откройте его.'),
    field,status,retry,results);
  modal.classList.add('room-search-dialog');
  const s={accountId:user.id,controller:new AbortController(),input,status,results,clear,retry,members:[],loading:true,error:false};
  roomSearch=s;input.oninput=()=>renderRoomSearch(s);
  input.addEventListener('keydown',e=>{
    const items=[...results.querySelectorAll('button')];
    if((e.key==='ArrowDown'||e.key==='ArrowUp')&&items.length){e.preventDefault();items[e.key==='ArrowDown'?0:items.length-1].focus();}
    else if(e.key==='Enter'&&items.length){e.preventDefault();items[0].click();}
  });
  results.addEventListener('keydown',e=>{
    const items=[...results.querySelectorAll('button')],i=items.indexOf(document.activeElement);
    if(i<0)return;
    if(e.key==='ArrowDown'||e.key==='ArrowUp'||e.key==='Home'||e.key==='End'){
      e.preventDefault();const next=e.key==='Home'?0:e.key==='End'?items.length-1:i+(e.key==='ArrowDown'?1:-1);
      if(next<0)input.focus();else items[Math.min(items.length-1,next)]?.focus();
    }
  });
  renderRoomSearch(s);input.focus();void refreshRoomSearch(s);
}
async function selectRoomSearch(s,entry) {
  if(!currentRoomSearch(s)||!s.members.some(c=>c.id===entry.communityId))return;
  closeRoomSearch();modal.close();
  if(entry.kind==='community'){void load(entry.communityId,'channels');return;}
  const sameVoice=voiceView?.communityId===entry.communityId&&voiceView.channelId===entry.roomId;
  const sameChat=activeChat?.communityId===entry.communityId&&activeChat.channelId===entry.roomId&&!activeChat.denied;
  if(!sameVoice&&!sameChat){void load(entry.communityId,'channels',entry.roomId);return;}
  // Recheck the selected room's membership/detail even on a same-room
  // result, while keeping its live video DOM attached until access changes.
  const ticket=++revision,accountId=user.id;
  const stillViewing=()=>sameVoice?voiceView?.communityId===entry.communityId&&voiceView.channelId===entry.roomId:
    activeChat?.communityId===entry.communityId&&activeChat.channelId===entry.roomId&&!activeChat.denied;
  try{
    const c=await api('communities/'+encodeURIComponent(entry.communityId));
    if(ticket!==revision||user?.id!==accountId||!stillViewing())return;
    const ch=memberCommunities([c]).length&&c.members.some(m=>m.id===accountId)?c.channels.find(x=>x.id===entry.roomId&&x.kind===entry.kind):null;
    if(!ch)throw new Error('room unavailable');
    currentCommunity=c;rememberRoomCatalog(c);
    if(sameVoice){if(activeChat?.aside)closeChat();voiceView={communityId:c.id,channelId:ch.id,name:ch.name};media.setViewVisible(true);renderVoiceRoom();}
    else {const heading=(activeChat?.aside?sideChat:content).querySelector('.chat-heading h1');if(heading)heading.textContent=ch.name;}
    navigation();
  }catch(e){
    if(ticket!==revision||user?.id!==accountId||!stillViewing())return;
    if(e.status===401){signOut('Сеанс завершён. Войдите снова.');return;}
    const call=voice.snapshot(),video=media.snapshot().target;
    if(call?.communityId===entry.communityId&&call.channelId===entry.roomId)voice.leave('Комната больше недоступна.');
    if(video?.communityId===entry.communityId&&video.channelId===entry.roomId)media.disconnect('Комната больше недоступна.');
    roomCatalog.delete(entry.communityId);void load(entry.communityId,'channels');
    notify('Комната больше недоступна.');
  }
}
function openVoicePreview(c,ch) {
  if(ch.kind!=='voice'||!memberCommunities([c]).length||!c.members.some(m=>m.id===user.id))return;
  closeSocial();
  const call=voice.snapshot(),video=media.snapshot().target;
  if(call&&(call.communityId!==c.id||call.channelId!==ch.id))voice.leave();
  if(video&&(video.communityId!==c.id||video.channelId!==ch.id))media.disconnect();
  closeChat();drawer.close();currentCommunity=c;
  voiceView={communityId:c.id,channelId:ch.id,name:ch.name};
  media.setViewVisible(true);renderVoiceRoom();navigation();
  // Selection only. Voice/video joining and capture/control remain separate
  // explicit user actions.
}

function railButton(label,action,visual,css='') {
  const item = el('button','rail-button ' + css,visual);
  item.type = 'button';
  item.setAttribute('aria-label',label);
  item.title = label;
  // Preserve an actual accessible label without taking rail space.
  item.append(el('span','sr-only',label));
  item.onclick = action;
  return item;
}

function memberList(c) {
  const list = el('div','member-list');
  // The Accounts API returns membership and roles, not presence. Never
  // invent online/offline statuses for other users.
  for (const [role,label] of [['owner','Владелец'],['moderator','Модераторы'],['member','Участники']]) {
    const members = c.members.filter(m => m.role === role);
    if (!members.length) continue;
    list.append(el('h3','roster-group',label + ' · ' + members.length));
    for (const m of members) {
      const own = m.id === user.id;
      const circle = avatar(m.username);
      if (own) circle.classList.add('self-avatar');
      list.append(el('div','member-line',circle,textBlock(m.username,own ? 'Вы · ' + roles[m.role] : roles[m.role])));
    }
  }
  if (!c.members.length) list.append(empty('Пока нет участников.'));
  return list;
}

function renderRoster(c) {
  roster.replaceChildren();
  roster.hidden = !c;
  panel.classList.toggle('has-roster',Boolean(c));
  if (!c) return;
  roster.append(el('div','roster-heading',el('h2','','Участники · ' + c.members.length),
    el('small','','Список сообщества')),memberList(c));
}

function navigation() {
  const nav = byId('navigation');
  const previousMenu=nav.querySelector('.channel-scroll'),priorKey=previousMenu?.dataset.communityKey,priorScroll=previousMenu?.scrollTop||0;
  const rail = el('div','server-rail',
    railButton('Сообщества',() => load(selected,'channels'),icon('wave'),'rail-home'),
    railButton('Друзья и личные сообщения',showFriends,icon('people'),'rail-friends'),el('div','rail-divider'));
  rail.setAttribute('role','group');
  rail.setAttribute('aria-label','Список сообществ');
  for (const c of communities) {
    const item = railButton(c.name,() => load(c.id,'channels'),avatar(c.name),'rail-community');
    if (selected === c.id && !administration()) item.setAttribute('aria-current','page');
    rail.append(item);
  }
  rail.append(railButton('Создать сообщество',create,icon('plus'),'rail-add'),
    railButton('Вступить по коду',join,icon('link'),'rail-add'));

  const c = currentCommunity?.id === selected && !administration() ? currentCommunity : null;
  const title = social ? 'Друзья и сообщения' : administration() ? 'Администрирование' : c?.name || communities.find(x => x.id === selected)?.name || 'Сообщества';
  const pane = el('div','channel-pane');
  const headingName=el('h2','room-title',title);headingName.title=title;
  pane.append(el('div','community-heading',headingName),
    el('div','room-search-bar',button('Комнаты / поиск',showRoomSearch,'room-search-trigger','search')),
    el('div','friends-nav-wrap',button('Друзья и сообщения',showFriends,'nav-item friends-nav','people')));
  if(social) pane.querySelector('.friends-nav').setAttribute('aria-current','page');
  const menu = el('div','channel-scroll');
  menu.setAttribute('role','group');
  menu.setAttribute('aria-label','Каналы и настройки');
  menu.dataset.communityKey=String(selected??'')+':'+String(administration());
  const members=memberCommunities(communities);
  if(members.length){
    const directory=el('details','community-directory');directory.open=communityDirectoryOpen;
    directory.append(el('summary','','Мои сообщества · '+members.length));
    const directoryList=el('div','community-directory-list');
    for(const item of members){
      const entry=button(el('span','community-name',item.name),()=>load(item.id,'channels'),'nav-item community-name-link');
      entry.prepend(avatar(item.name));entry.title=item.name;entry.dataset.communityId=String(item.id);
      if(item.id===selected&&!administration())entry.setAttribute('aria-current','page');
      directoryList.append(entry);
    }
    directory.append(directoryList);directory.ontoggle=()=>{if(directory.isConnected)communityDirectoryOpen=directory.open;};menu.append(directory);
  }
  if (c) {
    pane.querySelector('.community-heading').after(el('div','community-banner',icon('horizon')));
    const owner = user.isOwner || c.role === 'owner';
    const manage = owner || c.role === 'moderator';
    const member = c.members.some(m => m.id === user.id);
    const addChannel = () => promptAction('Новый канал','Создать','channel.create',{communityId:c.id},
      {field:'Название канала',kind:true});
    const textChannels = c.channels.filter(ch => ch.kind === 'text');
    const voiceChannels = c.channels.filter(ch => ch.kind === 'voice');
    const textHeader = el('div','channel-heading',el('h3','','Текстовые каналы'));
    if (manage) textHeader.append(button('Создать канал',addChannel,'icon-button compact-icon','plus'));
    menu.append(textHeader);
    for (const ch of textChannels) {
      const item = button(el('span','room-name',ch.name),() => openChat(c,ch),'nav-item channel-link','hash');
      item.title=ch.name;
      if (activeChat?.communityId === c.id && activeChat.channelId === ch.id) item.setAttribute('aria-current','page');
      if (!member) { item.disabled = true; item.title = 'Только для участников сообщества'; }
      menu.append(item);
    }
    if (!textChannels.length) menu.append(el('p','channel-empty','Нет текстовых каналов'));
    menu.append(el('div','channel-heading',el('h3','','Голосовые каналы')));
    const call = voice.snapshot();
    for (const ch of voiceChannels) {
      const item=button(el('span','room-name',ch.name),()=>openVoice(c,ch),'nav-item channel-link voice-link','sound');
      item.title=ch.name;
      item.setAttribute('aria-label','Голосовой канал '+ch.name);
      if (!member) {item.disabled=true;item.title='Только для участников сообщества';}
      if(voiceView?.communityId===c.id&&voiceView.channelId===ch.id)item.setAttribute('aria-current','page');
      if (call?.communityId===c.id&&call.channelId===ch.id) {
        item.setAttribute('aria-current','page');
        item.classList.add('voice-active');
        item.append(el('span','native-tag',call.phase==='ready'?'На связи':'Вход…'));
        menu.append(item);
        for(const peer of call.participants) {
          const row=el('div','voice-peer',avatar(peer.username),el('span','truncate',peer.username));
          if(peer.userId===call.selfId)row.append(icon(call.micOn?'mic':'mic-off'));
          else row.append(button('Громкость '+peer.username,()=>showPersonAudio(peer),'icon-button compact-icon','settings'),
            icon(peer.mic?'mic':'mic-off'));
          menu.append(row);
        }
      } else menu.append(item);
    }
    if (!voiceChannels.length) menu.append(el('p','channel-empty','Нет голосовых каналов'));
    menu.append(el('p','voice-note','Вход в голос с выключенным микрофоном. Включение — только по вашему выбору.'));
    const options = el('div','community-options',el('h3','','Сообщество'));
    const option = (tab,label,symbol) => {
      const item = button(label,() => load(c.id,tab),'nav-item channel-link',symbol);
      if (!activeChat && !voiceView && section === tab) item.setAttribute('aria-current','page');
      options.append(item);
    };
    option('channels','Каналы','grid');
    option('members','Участники','people');
    if (manage) option('invites','Приглашения','link');
    if (owner) option('settings','Настройки','settings');
    menu.append(options);
  } else {
    menu.append(el('p','channel-empty',administration() ? 'Управление пользователями и журналом действий.' :
      'Выберите сообщество слева, создайте новое или вступите по коду приглашения.'));
  }
  const directory=menu.querySelector('.community-directory');if(directory)menu.append(directory);
  pane.append(menu);
  nav.replaceChildren(rail,pane);
  if(menu.dataset.communityKey===priorKey)menu.scrollTop=priorScroll;
  renderRoster(social?null:c);
  const account = byId('account');
  account.replaceChildren();
  if (user.isOwner) {
    const admin = button('Администрирование',() => load(null,'users'),'nav-item','shield');
    if (administration()) admin.setAttribute('aria-current','page');
    account.append(admin);
  }
  const profile = button(textBlock(profileName(selfProfile||user),'@'+user.username),accountDialog,'nav-item profile-button');
  profile.prepend(profileAvatar(selfProfile||user));
  profile.append(icon('settings'));
  account.append(profile);
  renderPersistentVoice();
  renderPersistentMedia();
}

const administration = () => user.isOwner && ['users','audit'].includes(section);

async function load(id = selected, tab = section,roomId=null) {
  closeSocial();
  const ticket = ++revision;
  const call=voice.snapshot();
  if(call && (id!==call.communityId||tab==='users'||tab==='audit'))voice.leave();
  voiceView=null;
  media.setViewVisible(false);
  const video=media.snapshot().target;
  if(video&&(id!==video.communityId||tab==='users'||tab==='audit'))media.disconnect();
  content.classList.remove('voice-room');
  closeChat();
  drawer.close();
  selected = id;
  section = tab;
  currentCommunity = null;
  content.replaceChildren(el('p','loading','Загрузка…'));
  content.focus();
  navigation();
  try {
    const list = await api('communities');
    if (ticket !== revision) return;
    communities = list.communities;
    pruneRoomCatalog(communities);
    // A removed member must not retain an old in-memory draft on navigation.
    const memberIds = new Set(communities.filter(c => c.role !== 'admin').map(c => c.id));
    for (const [key,draft] of chatDrafts) if (!memberIds.has(draft.communityId)) chatDrafts.delete(key);
    if (administration()) {
      const admin = await api('admin');
      if (ticket === revision) renderAdmin(admin);
    } else if (communities.length) {
      if (!communities.some(c => c.id === selected)) {
        selected = communities[0].id;
        section = 'channels';
      }
      const community = await api('communities/' + encodeURIComponent(selected));
      if (ticket === revision) {
        const call=voice.snapshot();
        if(call&&(call.communityId!==community.id||!community.members.some(m=>m.id===user.id)||
            !community.channels.some(ch=>ch.id===call.channelId&&ch.kind==='voice')))voice.leave('Доступ к голосовому каналу закрыт.');
        const video=media.snapshot().target;
        if(video&&(video.communityId!==community.id||!community.members.some(m=>m.id===user.id)||
            !community.channels.some(ch=>ch.id===video.channelId&&ch.kind==='voice')))media.disconnect('Доступ к видео закрыт.');
        renderCommunity(community);
        if(roomId!==null){
          const ch=community.id===id&&community.members.some(m=>m.id===user.id)?community.channels.find(x=>x.id===roomId):null;
          if(!ch)notify('Комната больше недоступна.');
          else if(ch.kind==='voice')openVoicePreview(community,ch);
          else if(ch.kind==='text')openChat(community,ch);
        }
      }
    } else {
      selected = section = null;
      content.replaceChildren(el('section','welcome',icon('wave'),el('h1','','Пока нет сообществ'),
        el('p','description','Создайте своё сообщество или введите код приглашения от друзей.'),
        el('div','actions',button('Создать сообщество',create,'primary','plus'),button('Ввести код',join,'','link'))));
    }
  } catch (e) {
    if (ticket !== revision) return;
    if (e.status === 401) return signOut('Сеанс завершён. Войдите снова.');
    content.replaceChildren(el('div','welcome',el('p','error',e.message), button('Повторить', () => load(),'','refresh')));
  }
  if (ticket === revision) navigation();
}

function heading(title,subtitle,tabs,render) {
  if (!Object.hasOwn(tabs,section)) section = Object.keys(tabs)[0];
  const bar = el('div','tabs');
  for (const [key,label] of Object.entries(tabs)) {
    const tab = button(label,() => { section = key; render(); });
    if (key === section) tab.setAttribute('aria-current','page');
    bar.append(tab);
  }
  content.replaceChildren(el('div','line',el('div','',el('small','eyebrow',subtitle),el('h1','',title)),
    button('Обновить',() => load(),'icon-button','refresh')),bar);
}

function renderCommunity(c) {
  closeChat();
  voiceView=null;media.setViewVisible(false);content.classList.remove('voice-room');
  currentCommunity = c;rememberRoomCatalog(c);
  const owner = user.isOwner || c.role === 'owner';
  const manage = owner || c.role === 'moderator';
  const member = c.members.some(m => m.id === user.id);
  const data = {communityId:c.id};
  const tabs = {channels:'Каналы',members:'Участники'};
  if (manage) tabs.invites = 'Приглашения';
  if (owner) tabs.settings = 'Настройки';
  heading(c.name,user.isOwner ? 'Владелец Takt' : roles[c.role],tabs,() => renderCommunity(c));
  const list = el('div','list');
  const addInvite = button('Пригласить',() => promptAction('Новое приглашение','Создать код','invite.create',data,
    {description:'Код даст доступ к сообществу «' + c.name + '». Срок действия кода — 24 часа.'}),'primary','link');

  if (section === 'channels') {
    const title = el('div','line',el('h2','','Каналы · ' + c.channels.length));
    if (manage) title.append(button('Создать канал',() => promptAction('Новый канал','Создать','channel.create',{...data},
      {field:'Название канала',kind:true}),'primary','plus'));
    content.append(title,el('p','scope',member
      ? 'Откройте текстовый канал для переписки. Голосовой канал можно открыть в браузере. Микрофон при входе выключен.'
      : 'Вы видите метаданные сообщества как владелец Takt. Для чтения и отправки сообщений необходимо состоять в сообществе.'));
    if (!c.channels.length) list.append(empty('В сообществе пока нет каналов.'));
    for (const ch of c.channels) {
      const ids = {...data,channelId:ch.id};
      const voice = ch.kind === 'voice';
      const item = row(el('span','glyph',icon(voice ? 'sound' : 'hash')),textBlock(ch.name,voice ? 'Голосовой' : 'Текстовый'));
      item.classList.add('channel-row');
      if(member)item.dataset.search=ch.name+' '+(voice?'Голосовой':'Текстовый');
      if (!voice && member) item.append(button('Открыть чат',() => openChat(c,ch),'open-chat','arrow'));
      if (voice && member) item.append(button('Войти в голос',()=>openVoice(c,ch),'open-chat voice-join','sound'));
      if (manage) item.append(
        button('Переименовать канал ' + ch.name,() => promptAction('Переименовать канал','Сохранить','channel.rename',{...ids},
          {field:'Название канала',value:ch.name}),'icon-button','edit'),
        button('Удалить канал ' + ch.name,() => promptAction('Удалить канал?','Удалить','channel.delete',ids,
          {description:'Канал «' + ch.name + '» и его история будут удалены без возможности восстановления.',danger:true}),'icon-button warning','trash'));
      list.append(item);
    }
    if(member)listFilter(list,'Поиск комнаты','Название комнаты');
  }
  if (section === 'members') {
    const title = el('div','line',el('h2','','Участники · ' + c.members.length));
    if (manage) title.append(addInvite);
    content.append(title);
    if (!c.members.length) list.append(empty('Пока нет участников.'));
    for (const m of c.members) {
      const ids = {...data,userId:m.id};
      const item = row(avatar(m.username),textBlock(m.username,roles[m.role]));
      item.dataset.search = `${m.username} ${roles[m.role]}`;
      if (owner && m.id !== user.id && ['member','moderator'].includes(m.role)) {
        const role = m.role === 'member' ? 'moderator' : 'member';
        item.append(button('Роль',() => promptAction('Изменить роль?','Сохранить','member.role',{...ids,role},
          {description:'Новая роль для ' + m.username + ' — ' + roles[role].toLowerCase() + '.'}),'','edit'),
          button('Исключить ' + m.username,() => promptAction('Исключить участника?','Исключить','member.remove',ids,
            {description:m.username + ' потеряет доступ к сообществу «' + c.name + '».',danger:true}),'icon-button warning','close'));
      }
      list.append(item);
    }
    listFilter(list,'Поиск участников','Имя пользователя или роль');
  }
  if (section === 'invites') {
    content.append(el('div','line',el('h2','','Приглашения · ' + c.invites.length),addInvite));
    if (!c.invites.length) list.append(empty('Нет приглашений. Создайте код и передайте его будущему участнику.'));
    for (const i of c.invites) {
      const label = 'Приглашение №' + i.id;
      list.append(row(icon('link'),textBlock(label,'Срок действия до ' + date(i.expiresAt)),
        button('Отозвать',() => promptAction('Отозвать приглашение?','Отозвать','invite.revoke',{...data,inviteId:i.id},
          {description:label + ' перестанет действовать.',danger:true}),'warning')));
    }
  }
  if (section === 'settings') {
    list.append(row(textBlock('Название',c.name),button('Изменить',() => promptAction('Переименовать сообщество',
      'Сохранить','community.rename',{...data},{field:'Название сообщества',value:c.name}),'','edit')),
      row(textBlock('Удалить сообщество','Это действие нельзя отменить.'),button('Удалить',() => promptAction('Удалить сообщество?',
        'Удалить','community.delete',data,{description:'Сообщество «' + c.name + '», его каналы, сообщения и приглашения будут удалены.',danger:true}),'warning','trash')));
  }
  content.append(list);
  navigation();
}

// Voice is independent of text navigation within one authorized community.
function voiceChanged(kind) {
  if(!user||panel.hidden)return;
  if(kind==='stats'){
    const call=voice.snapshot(),flow=byId('voice-flow');
    if(call&&flow)flow.textContent=voiceFlow(call);
    return;
  }
  if(kind==='devices') {
    renderPersistentVoice();
    if(audioUI?.input)void refreshAudioDevices(audioUI);
    return;
  }
  navigation();
  if(voiceView && !content.querySelector('input[type=range]:focus'))renderVoiceRoom();
  if(audioUI?.peers && !audioUI.peers.querySelector('input[type=range]:focus'))renderAudioPeers(audioUI.peers);
  if(audioUI?.processing)renderMicProcessing(audioUI);
}
function voiceFlow(call) {
  let text='В сеть: '+call.txFrames+' аудиокадров · принято для звука: '+call.rxFrames;
  text+=' · '+(call.codec==='pcmu16k40'?'Широкополосный 16 кГц':'Совместимый 8 кГц')+' / 40 мс';
  text+=' · '+call.txKbps.toFixed(1)+' ↑ / '+call.rxKbps.toFixed(1)+' ↓ кбит/с';
  if(call.contextSampleRate)text+=' · аудиодвижок '+(call.contextSampleRate/1000).toFixed(1)+' кГц';
  if(call.inputSampleRate)text+=' · ввод '+(call.inputSampleRate/1000).toFixed(1)+' кГц';
  if(call.queuedMs)text+=' · очередь звука до '+call.queuedMs+' мс';
  if(call.txDropped||call.rxDropped)text+=' · пропущено '+call.txDropped+' ↑ / '+call.rxDropped+' ↓';
  if(call.underruns)text+=' · паузы при нехватке кадров: '+call.underruns;
  if(call.txStalled)text+=' · кадры микрофона не поступают: проверьте устройство и включите микрофон снова.';
  else if(!call.micOn)text+=' · для передачи голоса включите микрофон.';
  return text;
}
function micLabel(call) {
  if(call.micPending==='permission'||call.micPending==='enable')return 'Отменить включение микрофона';
  if(call.micPending==='disable')return 'Микрофон выключается';
  return call.micOn?'Выключить микрофон':'Включить микрофон';
}
function micButton(call,css='') {
  const b=button(micLabel(call),()=>{void voice.toggleMic();},'icon-button voice-control '+css,
    call.micOn?'mic':'mic-off');
  b.classList.toggle('mic-muted',!call.micOn);
  b.disabled=call.phase!=='ready'||call.micPending==='disable'||!voice.capabilities().microphone;
  return b;
}
function playbackButton(call) {
  const label=call.outputMuted?'Включить звук собеседников':'Выключить звук собеседников';
  const control=button(label,e=>{if(e.isTrusted&&!document.hidden)voice.togglePlayback();},'icon-button voice-control playback','headset');
  control.disabled=call.phase!=='ready';control.setAttribute('aria-pressed',String(call.outputMuted));return control;
}
function screenButton() {
  const state=media.snapshot(),sharing=state.source?.kind==='screen';
  const control=button(sharing?'Остановить показ экрана':'Показать экран',e=>{
    if(!e.isTrusted||document.hidden||!voiceView||modal.open)return;
    if(sharing)media.stop();else if(!activeChat?.aside)void media.start('screen');
  },'icon-button voice-control quick-screen',sharing?'stop':'screen');
  control.setAttribute('aria-pressed',String(sharing));
  control.disabled=!sharing&&(Boolean(activeChat?.aside)||state.phase!=='ready'||!media.capabilities().screen||state.transition||Boolean(state.source)||state.streams.length>=2||state.streams.some(x=>x.kind==='screen'));
  return control;
}
function endVoiceButton(css='') {
  return button('Отключиться от звонка',()=>{media.disconnect();voice.leave();},'icon-button voice-control hangup '+css,'phone');
}
function revealVoice() {
  const call=voice.snapshot();
  const c=currentCommunity;
  if(!call||!c||c.id!==call.communityId)return;
  const ch=c.channels.find(ch=>ch.id===call.channelId&&ch.kind==='voice');
  if(ch)openVoice(c,ch);
}
function renderPersistentVoice() {
  const strip=byId('voice-strip'), mobile=byId('mobile-voice'), call=voice.snapshot();
  strip.replaceChildren();mobile.replaceChildren();
  strip.hidden=mobile.hidden=!call;
  if(!call)return;
  const label=call.phase==='ready'?'На связи · '+call.participants.length:'Подключение…';
  const open=button(el('span','voice-strip-text',el('strong','',label),el('small','truncate',call.name)),
    revealVoice,'voice-strip-label','sound');
  strip.append(open,el('div','voice-strip-actions',micButton(call),playbackButton(call),
    button('Настройки звука',showAudioSettings,'icon-button voice-control','settings'),endVoiceButton()));
  mobile.append(button('Голос · '+label,revealVoice,'icon-button mobile-voice-open','sound'),
    micButton(call,'mobile-call-control'),endVoiceButton('mobile-call-control'));
}
function openVoice(c,ch) {
  if(ch.kind!=='voice'||!c.members.some(m=>m.id===user.id))return;
  closeSocial();
  closeChat();drawer.close();currentCommunity=c;
  voiceView={communityId:c.id,channelId:ch.id,name:ch.name};
  media.setViewVisible(true);
  renderVoiceRoom();
  media.open({...voiceView,selfId:user.id});
  void voice.join({...voiceView,selfId:user.id});
}
function mediaChanged(type) {
  if(!user||panel.hidden)return;
  if(type==='stats') {
    const state=media.snapshot(),src=state.source,info=byId('media-stats');
    if(src&&info)info.textContent=mediaStats(src);
    for(const watcher of state.watchers){const info=byId('media-viewer-stats-'+watcher.streamId);if(info)info.textContent=viewerStats(watcher);}
    refreshDesktopStatus(state.desktopGrant);return;
  }
  renderPersistentMedia();
  if(voiceView&&currentCommunity) {
    refreshMediaSection();
    content.querySelector('.quick-screen')?.replaceWith(screenButton());
  }
}
function revealMediaRoom() {
  const target=media.snapshot().target,c=currentCommunity;
  if(!target||!c||target.communityId!==c.id)return;
  const ch=c.channels.find(ch=>ch.id===target.channelId&&ch.kind==='voice');
  if(!ch)return;
  closeSocial();closeChat();drawer.close();voiceView={communityId:c.id,channelId:ch.id,name:ch.name};
  media.setViewVisible(true);renderVoiceRoom();
}
const mediaName=k=>k==='screen'?'Экран':'Камера';
function callDiagnostic(message) {
  const p=el('p','call-diagnostic',message);
  p.setAttribute('role','status');return p;
}
const profileLabel=p=>p==='legacy'?'Совместимый':p==='screen'?'Чёткий экран':'Плавное видео';
function viewerStats(w){return 'Получено '+w.frames+' · '+w.actualFps.toFixed(1)+' кадр/с · '+w.kbps.toFixed(0)+' кбит/с'+(w.dropped?' · пропущено '+w.dropped:'');}
function mediaStats(src) {
  return src.phase==='active'?profileLabel(src.profile)+' · '+src.width+'×'+src.height+' · '+src.actualFps.toFixed(1)+' из '+src.effectiveFps+'/'+src.fps+' кадр/с · JPEG '+src.quality+'% · '+src.kbps.toFixed(0)+' кбит/с · отправлено '+src.sent+', пропущено '+src.dropped:
    src.phase==='permission'?'Ожидание разрешения выбора источника…':src.phase==='preview'?'Локальный предпросмотр…':'Сервер подтверждает трансляцию…';
}
function renderPersistentMedia() {
  const strip=byId('media-strip'),mobile=byId('mobile-media'),state=media.snapshot(),src=state.source;
  strip.replaceChildren();mobile.replaceChildren();
  const active=Boolean(src||state.watchers.length||state.incoming||state.outgoing||state.grant||state.desktopGrant||state.desktopOutgoing);
  strip.hidden=mobile.hidden=!active;
  if(!active)return;
  let label=src?(mediaName(src.kind)+(src.phase==='active'?' · трансляция':' · подготовка')):'Видео · просмотр';
  if(state.incoming)label='Запрос указателя: '+state.incoming.requesterName;
  if(state.grant)label='Совместный указатель разрешён';
  if(state.desktopOutgoing)label='Запрос управления ПК';
  if(state.desktopGrant)label=state.desktopGrant.armed?'Управление ПК активно':'Ожидание активации на ПК';
  strip.append(button(label,revealMediaRoom,'media-strip-open',src?.kind==='screen'?'screen':'camera'));
  const actions=el('div','media-strip-actions');
  if(src)actions.append(button('Остановить '+(src.kind==='screen'?'экран':'камеру'),()=>media.stop(),'media-stop','stop'));
  if(state.grant)actions.append(button('Отозвать указатель',()=>media.cancelControl(),'media-stop','pointer'));
  if(state.desktopGrant||state.desktopOutgoing)actions.append(button('Остановить управление',()=>media.cancelDesktop(),'media-stop desktop-stop','stop'));
  strip.append(actions);
  if(src)mobile.append(button('Остановить '+(src.kind==='screen'?'экран':'камеру'),()=>media.stop(),'icon-button media-stop-mobile','stop'));
  if(state.desktopGrant||state.desktopOutgoing)mobile.append(button('Остановить управление',()=>media.cancelDesktop(),'icon-button media-stop-mobile desktop-stop','stop'));
  else if(!src)mobile.append(button(label,revealMediaRoom,'icon-button media-open-mobile','camera'));
}
function showMediaSettings() {
  const state=media.snapshot(),prefs=state.settings;
  const resolution=el('select','',new Option('Авто','0'),new Option('360p','360'),new Option('480p','480'),new Option('540p · 960×540','540'),new Option('720p · 1280×720','720'));
  const rate=el('select','',new Option('Авто','0'),...Array.from({length:12},(_,i)=>new Option((i+1)+' кадр/с',String(i+1))));
  const quality=el('select','',new Option('Авто (подстраивается под сеть)','auto'),new Option('Экономия','low'),
    new Option('Баланс','balanced'),new Option('Выше детализация','high'));
  const profile=el('select','',new Option('Авто · плавная камера / чёткий экран','auto'),new Option('Совместимый со старыми клиентами','legacy'),
    new Option('Плавное видео · до 540p / 12 fps','motion'),new Option('Чёткий экран · до 720p / 8 fps','screen'));
  resolution.id='media-resolution';rate.id='media-fps';quality.id='media-quality';profile.id='media-profile';
  resolution.value=String(prefs.resolution);rate.value=String(prefs.fps);quality.value=prefs.quality;profile.value=prefs.profile;
  const summary=el('p','hint');
  const refresh=()=>{
    const state=media.snapshot();
    for(const o of profile.options)o.disabled=state.version===1&&['motion','screen'].includes(o.value);
    const mode=state.version===1?'legacy':profile.value;
    const maxRes=mode==='legacy'||mode==='motion'?540:720,maxFps=mode==='legacy'?5:mode==='screen'?8:12;
    for(const o of resolution.options)o.disabled=Number(o.value)>maxRes;
    for(const o of rate.options)o.disabled=Number(o.value)>maxFps;
    summary.textContent='Следующая камера: '+state.camera.resolution+'p / '+state.camera.fps+' кадр/с. Экран: '+state.screen.resolution+'p / '+state.screen.fps+' кадр/с.';
  };
  const save=()=>{media.setSettings({profile:profile.value,resolution:Number(resolution.value),fps:Number(rate.value),quality:quality.value});refresh();};
  resolution.onchange=rate.onchange=quality.onchange=profile.onchange=save;
  dialog('Качество видео',
    el('p','description',state.version===1?'Сервер поддерживает только прежний режим: до 540p / 5 кадр/с.':'Новые режимы быстрее или чётче; их видят только обновлённые клиенты. Для всех участников выберите совместимый режим.'),
    el('label','','Разрешение',resolution),el('label','','Частота кадров',rate),el('label','','Сжатие JPEG',quality),el('label','','Профиль',profile),summary,
    el('p','hint','Размер и максимум кадров применяются при следующем включении. Реальные кадры/с и сжатие адаптируются к сети; экран отдаёт приоритет читаемости.'));
  refresh();
}
function syncLocalPreview(surface,preview,src) {
  if(!preview?.video)return;
  const live=preview.video;
  live.className=preview.frame?'media-preview-video':'media-frame';
  live.setAttribute('aria-label','Локальный предпросмотр '+mediaName(src.kind).toLowerCase());
  if(preview.frame){
    preview.frame.className='media-preview-size';preview.frame.setAttribute('aria-hidden','true');
    if(preview.frame.parentNode!==surface)surface.prepend(preview.frame);
  }
  if(live.parentNode!==surface)surface.append(live);
  if(preview.overlay){preview.overlay.className='media-pointer-overlay';if(preview.overlay.parentNode!==surface)surface.append(preview.overlay);}
}
function desktopStatus(grant) {
  const deadline=grant.armed?grant.expiresAt:Math.min(grant.expiresAt,grant.armDeadline);
  const seconds=Math.max(0,Math.ceil((deadline-performance.now())/1000));
  if(!grant.armed)return 'Ожидаем отдельное включение управления на ПК хозяина · '+seconds+' с';
  return 'Управление разрешено · '+seconds+' с · '+(!grant.fresh?'Кадры устарели, ввод остановлен':grant.focused?'Ввод направляется только с этой панели':'Нажмите на кадр или поле ввода, чтобы начать');
}
function refreshDesktopStatus(grant) {
  const status=byId('desktop-control-countdown');if(status&&grant)status.textContent=desktopStatus(grant);
  for(const mode of ['pointer','scroll']){
    const b=byId('desktop-mode-'+mode);if(b&&grant)b.setAttribute('aria-pressed',String(grant.touchMode===mode));
  }
}
function renderDesktopPanel(owner,g) {
  const panel=el('div','desktop-control-panel '+(g.armed?'desktop-active':'desktop-wait'));
  panel.dataset.grantId=String(g.grantId);panel.dataset.armed=String(g.armed);
  const status=el('p','desktop-countdown',desktopStatus(g));status.id='desktop-control-countdown';
  panel.append(el('div','desktop-panel-heading',el('strong','',g.armed?'Управление ПК · '+owner:'Разрешение от '+owner+' получено'),
    button('Остановить управление',()=>media.cancelDesktop(),'media-stop desktop-stop','stop')),status);
  if(!g.armed){
    panel.append(el('p','description','Хозяин Windows должен отдельно включить управление на своём ПК. До этого никакие действия не передаются.'));
    return panel;
  }
  panel.append(el('p','description','Управление только видимым рабочим столом Windows. Первый клик мышью выбирает фокус; следующий клик передаётся. Esc вне поля ввода останавливает управление. Касание телефона выбирает точку, а кнопки выполняют клик.'));
  const modes=el('div','desktop-actions');
  for(const [mode,label] of [['pointer','Касание: выбрать точку'],['scroll','Касание: прокрутка']]){
    const b=button(label,e=>media.desktopAction(g.streamId,'touchMode',mode,e),'desktop-mode');
    b.id='desktop-mode-'+mode;b.setAttribute('aria-pressed',String(g.touchMode===mode));modes.append(b);
  }
  const actions=el('div','desktop-actions');
  for(const [label,type,value] of [['Левый клик','click','left'],['Правый клик','click','right'],['Прокрутить ↑','scroll',1],['Прокрутить ↓','scroll',-1]])
    actions.append(button(label,e=>media.desktopAction(g.streamId,type,value,e),'desktop-action'));
  const keyboard=el('input','desktop-text-input');keyboard.type='text';keyboard.inputMode='text';keyboard.maxLength=2;
  keyboard.autocomplete='off';keyboard.autocapitalize='off';keyboard.spellcheck=false;
  keyboard.setAttribute('autocorrect','off');keyboard.setAttribute('aria-label','Клавиатура удалённого ПК');
  keyboard.placeholder='Нажмите и печатайте по одному символу';
  // A touch scroll/capture gesture can suppress the following compatibility
  // click on mobile Chromium/WebKit. Focus on the explicit trusted tap of
  // this field itself; never acquire keyboard focus on grant or roster update.
  keyboard.addEventListener('pointerdown',e=>{if(e.isTrusted&&e.isPrimary)keyboard.focus({preventScroll:true});});
  const oneScalar=t=>typeof t==='string'&&Array.from(t).length===1&&/^[\p{L}\p{M}\p{N}\p{P}\p{S}\p{Zs}]$/u.test(t);
  // This dedicated visible field remains empty; intended typed scalars are
  // sent immediately only while armed/focused. No clipboard access or paste.
  for(const name of ['paste','drop','cut'])keyboard.addEventListener(name,e=>e.preventDefault());
  keyboard.addEventListener('beforeinput',e=>{
    if(!e.isTrusted){e.preventDefault();return;}
    if(e.isComposing||e.inputType==='insertCompositionText'||/paste|drop|replacement/i.test(e.inputType||'')){e.preventDefault();return;}
    if(!e.cancelable)return; // POS/older browser input event fallback below
    e.preventDefault();
    if(e.inputType==='insertText'&&oneScalar(e.data))media.desktopAction(g.streamId,'text',e.data,e);
    else if(e.inputType==='deleteContentBackward')media.desktopAction(g.streamId,'key','Backspace',e);
    else if(e.inputType==='deleteContentForward')media.desktopAction(g.streamId,'key','Delete',e);
    else if(e.inputType==='insertLineBreak'||e.inputType==='insertParagraph')media.desktopAction(g.streamId,'key','Enter',e);
    keyboard.value='';
  });
  keyboard.addEventListener('input',e=>{
    const value=e.data??keyboard.value;
    if(e.isTrusted&&!e.isComposing&&e.inputType==='insertText'&&oneScalar(value))media.desktopAction(g.streamId,'text',value,e);
    keyboard.value='';
  });
  keyboard.addEventListener('compositionend',()=>{keyboard.value='';});
  keyboard.addEventListener('keydown',e=>{
    if(!e.isTrusted||e.isComposing)return;
    if(e.key==='Escape'){e.preventDefault();media.cancelDesktop('Управление остановлено.');return;}
    if(((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='v')||(e.shiftKey&&e.key==='Insert')){e.preventDefault();return;}
    if(e.ctrlKey||e.metaKey||e.altKey||e.shiftKey||e.repeat)return;
    if(['Enter','Backspace','Delete','ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Home','End','PageUp','PageDown'].includes(e.key)){
      e.preventDefault();media.desktopAction(g.streamId,'key',e.key,e);
    }
  });
  const keys=el('div','desktop-actions desktop-keys');
  for(const [key,label] of [['ArrowLeft','←'],['ArrowUp','↑'],['ArrowDown','↓'],['ArrowRight','→'],['Enter','Enter'],['Backspace','⌫'],['Delete','Del'],['Tab','Tab'],['Escape','Esc на ПК'],['Home','Home'],['End','End'],['PageUp','PgUp'],['PageDown','PgDn']])
    keys.append(button(label,e=>media.desktopAction(g.streamId,'key',key,e),'desktop-action'));
  panel.append(modes,actions,el('label','desktop-key-label','Клавиатура удалённого ПК',keyboard),
    el('p','hint','Набираемые символы сразу передаются. Не вводите пароли или платёжные данные. Вставка, сочетания клавиш и файлы отключены.'),keys);
  return panel;
}
function refreshMediaSection() {
  const old=byId('media-workspace');if(!old)return;
  const state=media.snapshot(),local=old.querySelector('.media-local'),preview=media.localElements(),src=state.source;
  const keepLocal=Boolean(src&&preview?.video&&local?.querySelector('video')===preview.video&&preview.video.isConnected);
  const grant=state.desktopGrant;
  const remote=grant?old.querySelector('[data-peer-stream="'+grant.streamId+'"]'):null;
  const remotePanel=remote?.querySelector('.desktop-control-panel');
  const keepRemote=Boolean(grant&&remote&&remotePanel?.dataset.grantId===String(grant.grantId)&&remotePanel.dataset.armed===String(grant.armed)&&
    remote.querySelector('.media-frame')===media.viewerElement(grant.streamId));
  // A source video and an armed controller card must remain continuously
  // attached. In particular never reparent a focused remote keyboard during
  // a roster or quality update.
  if(!keepLocal&&!keepRemote){old.replaceWith(renderMediaSection());return;}
  const next=renderMediaSection(keepLocal,keepRemote?grant.streamId:0),oldGrid=old.querySelector('.media-grid'),nextGrid=next.querySelector('.media-grid');
  if(!oldGrid||!nextGrid){old.replaceWith(renderMediaSection());return;}
  const preserve=new Map();
  if(keepLocal){
    const desired=nextGrid.querySelector('.media-local');if(!desired){old.replaceWith(renderMediaSection());return;}
    local.querySelector('.media-card-heading').replaceWith(desired.querySelector('.media-card-heading'));
    local.querySelector('.media-info').replaceWith(desired.querySelector('.media-info'));
    syncLocalPreview(local.querySelector('.media-surface'),preview,src);preserve.set(desired,local);
  }
  if(keepRemote){
    const desired=nextGrid.querySelector('[data-peer-stream="'+grant.streamId+'"]');if(!desired){old.replaceWith(renderMediaSection());return;}
    remote.querySelector('.media-card-heading').replaceWith(desired.querySelector('.media-card-heading'));
    remote.querySelector('.media-info').replaceWith(desired.querySelector('.media-info'));
    preserve.set(desired,remote);refreshDesktopStatus(grant);
  }
  for(const card of [...oldGrid.children])if(![...preserve.values()].includes(card))card.remove();
  let anchor=oldGrid.firstChild;
  for(const card of [...nextGrid.children]){
    const stable=preserve.get(card);
    if(stable)anchor=stable.nextSibling;
    else oldGrid.insertBefore(card,anchor);
  }
  const original=[...old.children];let afterGrid=false;
  for(const child of [...next.children]){
    if(child===nextGrid){afterGrid=true;continue;}
    if(afterGrid)old.append(child);else old.insertBefore(child,oldGrid);
  }
  for(const child of original)if(child!==oldGrid)child.remove();
}
function renderMediaSection(preserveLocal=false,preserveRemote=0) {
  const state=media.snapshot(),section=el('section','media-workspace');
  section.id='media-workspace';
  const caps=media.capabilities(),src=state.source;
  const top=el('div','media-heading',el('div','',el('h2','','Видео и демонстрация'),el('small','',state.version>=2?'JPEG · камера до 540p / 12 fps · экран до 720p / 8 fps':'JPEG · до 540p / 5 fps')),
    button('Качество видео',showMediaSettings,'icon-button','settings'));
  const toolbar=el('div','media-toolbar');
  if(state.phase==='connecting')toolbar.append(el('p','hint','Подключение к видео…'));
  else if(state.phase!=='ready')toolbar.append(button('Подключить видео',()=>{if(voiceView)media.open({...voiceView,selfId:user.id});},'primary','camera'));
  else if(src)toolbar.append(button('Остановить '+(src.kind==='screen'?'экран':'камеру'),()=>media.stop(),'media-stop source-stop','stop'));
  else {
    const camera=button('Включить камеру',()=>{void media.start('camera');},'media-start camera-start','camera');
    const screen=button('Показать экран',()=>{void media.start('screen');},'media-start screen-start','screen');
    camera.disabled=!caps.camera||state.transition||state.streams.length>=2;
    screen.disabled=!caps.screen||state.transition||state.streams.length>=2||state.streams.some(x=>x.kind==='screen');
    toolbar.append(camera,screen);
    if(!caps.screen)toolbar.append(el('p','hint','В этом браузере демонстрация экрана не поддерживается.'));
    if(!caps.camera)toolbar.append(el('p','hint','В этом браузере камера недоступна.'));
  }
  if(state.phase==='ready')toolbar.append(button('Выйти из видео',()=>media.disconnect(),'media-leave','close'));
  section.append(top,toolbar);
  if(state.phase==='ready'&&!src&&state.version>=2&&state.settings.profile!=='legacy')section.append(el('p','hint','Улучшенные профили видны только обновлённым клиентам. Для старых клиентов выберите совместимый профиль в настройках качества.'));
  if(src?.phase==='active')section.append(el('p','hint','Кадры отправляются в сервер. Другие участники должны нажать «Смотреть» в этом же канале.'+(src.profile==='legacy'?'':' Этот улучшенный профиль видят только обновлённые клиенты.')));
  if(state.issue)section.append(callDiagnostic(state.issue));
  if(state.phase==='ready'&&!caps.viewer)section.append(callDiagnostic('Этот браузер не умеет показывать JPEG-трансляции.'));
  if(activeChat?.aside)section.append(el('p','hint side-chat-control-note','Указатель и управление выключены, пока открыт боковой чат. Для нового запроса закройте чат.'));
  const grid=el('div','media-grid');
  if(src) {
    const title=el('div','media-card-heading',el('strong','',mediaName(src.kind)+' · Вы'),el('small','',src.phase==='active'?'В эфире':'Подготовка'));
    const preview=media.localElements();
    const surface=el('div','media-surface');
    if(preview?.video) {
      // The encoder canvas sets the transmitted aspect ratio, while the
      // actual visible video and consented pointer remain in the surface.
      if(!preserveLocal)syncLocalPreview(surface,preview,src);
    } else surface.append(el('p','empty','Выберите источник в окне браузера.'));
    const info=el('small','media-info',mediaStats(src));info.id='media-stats';
    grid.append(el('article','media-card media-local',title,surface,info));
  }
  for(const stream of state.streams.filter(x=>x.ownerId!==user?.id)) {
    const owner=state.participants.find(x=>x.userId===stream.ownerId)?.username||'Участник';
    const watcher=state.watchers.find(x=>x.streamId===stream.streamId);
    const title=el('div','media-card-heading',el('strong','',owner+' · '+mediaName(stream.kind)),el('small','',stream.width+'×'+stream.height+' · до '+stream.fps+' кадр/с'));
    const surface=el('div','media-surface media-remote');
    const canvas=media.viewerElement(stream.streamId);
    const desktopGrant=state.desktopGrant?.streamId===stream.streamId?state.desktopGrant:null;
    if(canvas){
      if(preserveRemote!==stream.streamId){canvas.className='media-frame';canvas.setAttribute('aria-label','Трансляция '+owner);surface.append(canvas);}
      if(!watcher?.frames)surface.append(el('p','media-wait','Ожидание первого кадра…'));
    }else surface.append(icon(stream.kind==='screen'?'screen':'camera'),el('p','description','Доступна трансляция'));
    const controls=el('div','media-card-controls');
    const stoppingWatch=state.unwatching.includes(stream.streamId);
    const watch=button(stoppingWatch?'Остановка просмотра…':watcher?'Остановить просмотр':'Смотреть',()=>media.watch(stream.streamId,!watcher),
      watcher?'':'primary',watcher?'stop':'screen');
    watch.disabled=stoppingWatch||(!watcher&&!caps.viewer);
    watch.dataset.streamId=String(stream.streamId);
    controls.append(watch);
    if(watcher&&watcher.phase==='watching'&&stream.kind==='screen'&&stream.controlCapable) {
      const granted=state.grant?.streamId===stream.streamId&&state.grant.role==='viewer';
      const pending=state.outgoing?.streamId===stream.streamId;
      if(granted)controls.append(button('Прекратить указатель',()=>media.cancelControl(),'media-stop','pointer'));
      else {
        const req=button(pending?'Запрос отправлен':'Запросить указатель',()=>media.requestControl(stream.streamId),'pointer-request-button','pointer');
        req.disabled=Boolean(activeChat?.aside||pending||stream.controllerId||stream.desktopControllerId||state.grant||state.outgoing||state.desktopGrant||state.desktopOutgoing);
        controls.append(req);
      }
    }
    if(state.version===3&&stream.desktopCapable&&watcher?.phase==='watching'){
      if(desktopGrant)controls.append(button('Остановить управление',()=>media.cancelDesktop(),'media-stop desktop-stop','stop'));
      else {
        const pending=state.desktopOutgoing?.streamId===stream.streamId;
        const req=button(pending?'Запрос управления отправлен':'Запросить управление ПК · '+owner,e=>media.requestDesktop(stream.streamId,e),'desktop-request-button');
        req.disabled=Boolean(activeChat?.aside||!watcher.frames||pending||stream.controllerId||stream.desktopControllerId||state.grant||state.outgoing||state.desktopGrant||state.desktopOutgoing||state.incoming);
        controls.append(req);
        if(pending)controls.append(button('Отменить запрос',()=>media.cancelDesktop(),'desktop-cancel-request'));
      }
    }
    const info=watcher?el('small','media-info',viewerStats(watcher)):el('small','media-info',profileLabel(stream.profile));
    if(watcher)info.id='media-viewer-stats-'+stream.streamId;
    const card=el('article','media-card',title,surface,info,controls);
    card.dataset.peerStream=String(stream.streamId);
    if(desktopGrant){
      card.append(renderDesktopPanel(owner,desktopGrant));
      if(preserveRemote!==stream.streamId){
        media.bindDesktopScope(stream.streamId,card);
        const overlay=media.desktopOverlayElement(stream.streamId);
        if(overlay){overlay.className='media-pointer-overlay desktop-target-overlay';overlay.setAttribute('aria-hidden','true');surface.append(overlay);}
      }
    }
    grid.append(card);
  }
  if(grid.children.length)section.append(grid);
  else section.append(el('p','media-empty','Пока никто не показывает камеру или экран.'));
  if(state.incoming) {
    const req=state.incoming;
    const allow=button('Разрешить указатель',()=>media.answerControl(true),'primary pointer-allow');
    const deny=button('Отклонить',()=>media.answerControl(false),'pointer-deny');
    deny.disabled=req.answered;allow.disabled=req.answered||Boolean(activeChat?.aside);
    section.append(el('div','pointer-consent',el('strong','',req.requesterName+' запрашивает совместный указатель'),
      el('p','description','Только видимый указатель в вашем предпросмотре, без управления мышью, клавиатурой или ПК. Разрешение действует до двух минут.'),
      el('div','media-card-controls',deny,allow)));
  }
  if(state.grant) {
    const g=state.grant;
    const other=state.participants.find(p=>p.userId===(g.role==='owner'?g.controllerId:g.ownerId))?.username||'Участник';
    section.append(el('div','pointer-consent pointer-active',
      el('strong','',g.role==='owner'?'Указатель разрешён: '+other:'Указатель разрешил '+other),
      el('p','description',g.role==='owner'?'Указатель виден поверх вашего предпросмотра.':'Двигайте указатель по кадру. Клики и клавиатура не передаются.'),
      button('Отозвать разрешение',()=>media.cancelControl(),'media-stop pointer-revoke','pointer')));
  }
  section.append(el('p','media-privacy','Камера и экран включаются только вашим действием. Передача по TLS, без записи в Takt и без сквозного шифрования. Веб-демонстрация принимает только совместный указатель; управление ПК доступно только для отдельного разрешения хозяина Windows.'));
  return section;
}

function personVolume(peer) {
  const current=voice.level(peer.userId);
  const range=el('input','volume-range');
  range.type='range';range.min='0';range.max='200';range.step='5';range.value=String(current.volume);
  range.setAttribute('aria-label','Громкость '+peer.username);
  const value=el('span','volume-value',current.volume+'%');
  const mute=button(current.muted?'Включить звук у себя':'Заглушить у себя',()=>{
    const l=voice.level(peer.userId);
    voice.setLevel(peer.userId,l.volume,!l.muted);
    mute.textContent=!l.muted?'Включить звук у себя':'Заглушить у себя';
    mute.setAttribute('aria-pressed',String(!l.muted));
  },'local-mute');
  mute.setAttribute('aria-pressed',String(current.muted));
  range.oninput=()=>{
    const n=Number(range.value),l=voice.level(peer.userId);
    voice.setLevel(peer.userId,n,l.muted);
    value.textContent=n+'%';
  };
  return el('div','person-volume',el('div','volume-line',range,value),mute);
}
function showPersonAudio(peer) {
  dialog('Громкость · '+peer.username,
    el('p','description','Настройка действует только на этом устройстве и не меняет чужой микрофон.'),
    personVolume(peer));
}
function renderVoiceRoom() {
  if(!voiceView||!currentCommunity)return;
  content.classList.remove('chat');content.classList.add('voice-room');
  const view=voiceView,c=currentCommunity;
  const state=voice.snapshot();
  const call=state?.communityId===view.communityId&&state.channelId===view.channelId?state:null;
  const controls=el('div','voice-room-controls');
  const intro=el('div','voice-room-intro',el('h2','',view.name),el('p','description',
    call?.phase==='ready'?'В голосовом канале · '+call.participants.length:
    call?'Подключаемся к голосу…':'Подключитесь с выключенным микрофоном.'));
  if(call?.phase==='ready')intro.append(el('p','hint voice-mic-state',call.micPending==='permission'?'Ожидание разрешения микрофона…':
    call.micPending==='enable'?'Сервер подтверждает включение…':call.micPending==='disable'?'Микрофон выключается…':
    call.micOn?'Ваш микрофон включён':'Ваш микрофон выключен'));
  if(call?.phase==='ready'){
    const flow=el('p','hint voice-flow',voiceFlow(call));flow.id='voice-flow';
    const stats=el('details','call-stats',el('summary','','Статистика звонка'),flow);
    const previous=content.querySelector('.call-stats');stats.open=previous?previous.open:true;intro.append(stats);
    if(call.outputMuted)intro.append(el('p','hint output-muted-label','Звук собеседников выключен. Микрофон управляется отдельно.'));
  }
  const voiceIssue=voice.issueFor(view);
  if(voiceIssue)intro.append(callDiagnostic(voiceIssue));
  if(call?.micIssue)intro.append(callDiagnostic(call.micIssue));
  if(call?.outputIssue)intro.append(callDiagnostic(call.outputIssue));
  if(call?.phase==='ready'&&!voice.capabilities().microphone)intro.append(callDiagnostic('Микрофон недоступен в этом браузере. Можно слушать участников.'));
  const cards=el('div','voice-cards');
  if(call?.phase==='ready') {
    for(const peer of call.participants) {
      const self=peer.userId===call.selfId, on=self?call.micOn:peer.mic;
      const status=el('span','voice-card-status',icon(on?'mic':'mic-off'),
        on?'Микрофон включён':'Микрофон выключен');
      const card=el('article','voice-card',avatar(peer.username),el('strong','voice-name',peer.username+(self?' · Вы':'')),status);
      card.classList.toggle('mic-on',Boolean(on));
      if(!self)card.append(personVolume(peer));
      cards.append(card);
    }
    controls.append(micButton(call),playbackButton(call),screenButton(),button('Настройки звука',showAudioSettings,'icon-button voice-control','settings'),endVoiceButton());
  } else if(call) controls.append(endVoiceButton());
  else controls.append(button('Подключиться',()=>{void voice.join({...view,selfId:user.id});},'primary','sound'));
  const back=button('К каналам',()=>load(c.id,'channels'),'chat-back');
  const header=el('div','line chat-heading',el('div','chat-title',icon('sound'),
    el('div','',el('small','eyebrow truncate',c.name),el('h1','room-title',view.name))),back);
  const textChannel=c.channels.find(ch=>ch.kind==='text');
  if(textChannel&&wideStage.matches){
    const toggle=button('Чат рядом с эфиром',e=>{if(!e.isTrusted)return;if(activeChat?.aside)dismissSideChat();else openChat(c,textChannel,true);},'icon-button stage-chat-toggle','bubble');
    toggle.setAttribute('aria-expanded',String(Boolean(activeChat?.aside)));toggle.setAttribute('aria-controls','side-chat');header.insertBefore(toggle,back);
  }
  const roomKey=view.communityId+':'+view.channelId;
  const existing=content.querySelector('.voice-room-body'),workspace=byId('media-workspace');
  const previousIntro=existing?.querySelector('.voice-room-intro'),previousCards=existing?.querySelector('.voice-cards');
  const previousControls=existing?.querySelector('.voice-room-controls');
  if(existing?.dataset.roomKey===roomKey&&workspace?.parentNode===existing&&previousIntro&&previousCards&&previousControls) {
    // Voice roster/mute changes must never move the media workspace, including
    // its actual camera/screen video node, through a detached DOM subtree.
    content.querySelector('.chat-heading')?.replaceWith(header);
    previousIntro.replaceWith(intro);previousCards.replaceWith(cards);previousControls.remove();
    if(call)cards.after(controls);else existing.insertBefore(controls,workspace);
    return;
  }
  const body=el('div','voice-room-body',intro,...(!call?[controls]:[]),renderMediaSection(),cards,...(call?[controls]:[]),
    el('p','voice-room-privacy','Голос передаётся через сервер по TLS, без сквозного шифрования. Takt не сохраняет звук.'));
  body.dataset.roomKey=roomKey;content.replaceChildren(header,body);
}
function renderAudioPeers(container) {
  container.replaceChildren();
  const call=voice.snapshot();
  const peers=call?.participants.filter(p=>p.userId!==call.selfId)||[];
  if(!peers.length) {
    container.append(el('p','hint','Настройки громкости участников появятся в голосовом канале.'));
    return;
  }
  for(const p of peers)container.append(el('section','audio-peer-settings',
    el('div','line',avatar(p.username),textBlock(p.username,p.mic?'Микрофон включён':'Микрофон выключен')),personVolume(p)));
}
async function refreshAudioDevices(ui) {
  const devices=await voice.enumerate();
  if(audioUI!==ui||!modal.open)return;
  function options(select,list,selected) {
    const items=[new Option('Системное устройство','')];
    let count=0;
    for(const d of list)items.push(new Option(d.label||('Название скрыто браузером · '+(++count)),d.id));
    if(selected&&!list.some(d=>d.id===selected))items.push(new Option('Сохранённое устройство (доступность не подтверждена)',selected));
    select.replaceChildren(...items);
    select.value=selected;
  }
  options(ui.input,devices.input,devices.inputSelected);
  options(ui.output,devices.output,devices.outputSelected);
  ui.input.disabled=!devices.available;
  ui.output.disabled=!devices.available||!devices.outputSupported;
  ui.choose.hidden=!devices.chooseOutput;
  if(ui.processing)renderMicProcessing(ui);
  ui.status.textContent=devices.available?
    (devices.outputSupported?'Выберите устройство; названия могут появиться только после разрешения браузера.':
      'В этом браузере вывод выбирается в настройках операционной системы.'):
    'Браузер не предоставил список устройств. Используется системное устройство.';
}
function renderMicProcessing(ui){
  const state=voice.processingSettings();
  for(const [key,input] of Object.entries(ui.processing)){
    input.checked=state.requested[key];input.disabled=!state.support[key];
    const status=ui.processingStatus[key];
    status.textContent=!state.support[key]?'Не поддерживается':state.applied&&state.applied[key]!==null?(state.applied[key]?'Активно по данным браузера':'Выключено по данным браузера'):'Применяется при включении микрофона';
  }
}
function showAudioSettings() {
  const input=el('select',''),output=el('select',''),status=el('p','hint','Загрузка списка устройств…');
  input.setAttribute('aria-label','Устройство ввода');output.setAttribute('aria-label','Устройство вывода');
  input.disabled=output.disabled=true;
  const choose=button('Разрешить выбор динамиков',()=>{void voice.chooseOutput();},'wide','sound');
  choose.hidden=true;
  const peers=el('div','audio-peers'),processing={},processingStatus={},processingBox=el('div','mic-processing');
  for(const [key,label] of [['echoCancellation','Подавление эха'],['noiseSuppression','Подавление шума'],['autoGainControl','Автогромкость микрофона']]){
    const checkbox=el('input','');checkbox.type='checkbox';checkbox.setAttribute('aria-label',label);
    const hint=el('small','hint');processing[key]=checkbox;processingStatus[key]=hint;
    checkbox.onchange=()=>voice.setProcessing(key,checkbox.checked);
    processingBox.append(el('label','processing-row',checkbox,el('span','',label,hint)));
  }
  dialog('Настройки звука',el('p','description','Выбор устройства не включает микрофон. После смены ввода микрофон остаётся выключенным до вашего действия.'),
    el('label','','Микрофон',input),el('label','','Динамики / наушники',output),choose,status,
    el('h3','audio-peers-title','Обработка голоса'),processingBox,el('p','hint','Настройки только запрашивают функции браузера; фактическая поддержка зависит от устройства. Изменение выключает активный микрофон до вашего нового нажатия.'),
    el('h3','audio-peers-title','Громкость участников'),peers);
  const ui={input,output,choose,status,peers,processing,processingStatus};audioUI=ui;
  input.onchange=()=>voice.setInput(input.value);
  output.onchange=()=>{void voice.setOutput(output.value);};
  renderAudioPeers(peers);renderMicProcessing(ui);
  void refreshAudioDevices(ui);
}

// Account chats are server-stored plaintext (protected in transit by TLS), not
// the existing E2EE direct relay. Never trust the UI membership check as auth.
const pollInterval = 5000;
const minPollInterval = 2000;
const currentChat = s => activeChat === s && user?.id === s.userId;
const canPoll = s => currentChat(s) && !s.denied && !document.hidden;
const chatKey = (c,ch) => `${c.id}:${ch.id}`;

function closeChat(keepHistory = false) {
  const s = activeChat;
  activeChat = null;
  if (!s) return;
  if(s.aside){sideChat.replaceChildren();sideChat.hidden=true;sideChat.classList.remove('chat');panel.classList.remove('split-call');content.querySelector('.stage-chat-toggle')?.setAttribute('aria-expanded','false');}
  content.classList.remove('chat');
  if (!keepHistory && history.state?.taktChat) history.replaceState(null,'');
  clearTimeout(s.timer);
  s.controller?.abort();
  s.log.replaceChildren();
  s.messages = [];
  s.nodes.clear();
}

function getDraft(c,ch) {
  const key = chatKey(c,ch);
  let draft = chatDrafts.get(key);
  if (draft) chatDrafts.delete(key); // Touch LRU on opening.
  else {
    if (chatDrafts.size >= 16) {
      const oldest = [...chatDrafts].find(([,d]) => !d.sending);
      if (!oldest) return null;
      chatDrafts.delete(oldest[0]);
    }
    draft = {key,communityId:c.id,text:'',attempt:null,blocked:false,sending:false,status:'',error:false};
  }
  chatDrafts.set(key,draft);
  return draft;
}

function textError(text) {
  if (!text || !/[^\s\p{Default_Ignorable_Code_Point}\p{M}]/u.test(text)) return 'Введите непустое сообщение.';
  if (/[\x00-\x08\x0b-\x1f\x7f-\x9f\p{Cs}\p{Bidi_Control}\p{Zl}\p{Zp}]/u.test(text)) return 'В сообщении есть недопустимые символы.';
  if ([...text].length > 500 || new TextEncoder().encode(text).length > 2000) return 'Не более 500 символов и 2000 байт.';
  return '';
}

function emojiPicker(input,allowed) {
  const panel=el('div','emoji-picker');panel.hidden=true;
  const toggle=button('Эмодзи',e=>{if(!e.isTrusted||input.disabled||!allowed())return;panel.hidden=!panel.hidden;toggle.setAttribute('aria-expanded',String(!panel.hidden));},'icon-button emoji-toggle','smile');
  toggle.setAttribute('aria-expanded','false');
  for(const face of ['😀','😂','😊','❤️','👍','🎉','😎','🤔','🔥','💜','😮','🙏']){
    panel.append(button(face,e=>{
      if(!e.isTrusted||input.disabled||!allowed())return;
      const start=input.selectionStart??input.value.length,end=input.selectionEnd??start;
      const next=input.value.slice(0,start)+face+input.value.slice(end);
      if([...next].length>500||new TextEncoder().encode(next).length>2000)return;
      input.setRangeText(face,start,end,'end');input.dispatchEvent(new Event('input',{bubbles:true}));
      panel.hidden=true;toggle.setAttribute('aria-expanded','false');input.focus({preventScroll:true});
    },'emoji'));
  }
  return {panel,toggle,disable(value){toggle.disabled=value;if(value){panel.hidden=true;toggle.setAttribute('aria-expanded','false');}}};
}
function syncDraft(s) {
  if (!currentChat(s) || s.denied) return;
  const d = s.draft;
  if (s.input.value !== d.text) s.input.value = d.text;
  const problem = textError(d.text);
  s.count.textContent = `${[...d.text].length}/500${d.text && problem ? ' · ' + problem : ''}`;
  s.count.classList.toggle('invalid',Boolean(d.text && problem));
  s.input.setAttribute('aria-invalid',String(Boolean(d.text && problem)));
  s.input.disabled = d.sending;s.emoji?.disable(d.sending);
  s.send.disabled = d.sending || Boolean(problem) || d.blocked;
  const retry = d.attempt?.text === d.text;
  const sendLabel = d.sending ? 'Отправляем…' : retry ? 'Повторить отправку' : 'Отправить';
  s.send.replaceChildren(el('span','send-label',sendLabel),icon('send'));
  s.send.setAttribute('aria-label',sendLabel);
  s.send.title = sendLabel;
  s.send.classList.toggle('retry-send',Boolean(retry || d.sending));
  s.sendStatus.textContent = d.status;
  s.sendStatus.classList.toggle('invalid',d.error);
  s.form.setAttribute('aria-busy',String(d.sending));
}

function dismissSideChat() {
  if(!activeChat?.aside)return;
  closeChat();
  if(voiceView&&currentCommunity?.id===voiceView.communityId&&!modal.open&&!document.hidden){media.setViewVisible(true);refreshMediaSection();renderVoiceRoom();}
  navigation();content.querySelector('.stage-chat-toggle')?.focus({preventScroll:true});
}
function openChat(c,ch,aside=false) {
  if(ch.kind!=='text'||!c.members.some(m=>m.id===user.id)||!c.channels.some(x=>x.id===ch.id&&x.kind==='text'))return;
  aside=Boolean(wideStage.matches&&!document.hidden&&!modal.open&&voiceView?.communityId===c.id&&currentCommunity?.id===c.id&&(aside||activeChat?.aside));
  closeSocial();
  if (activeChat?.communityId === c.id && activeChat.channelId === ch.id && Boolean(activeChat.aside)===aside && !activeChat.denied) {
    drawer.close();
    return;
  }
  const draft = getDraft(c,ch);
  if (!draft) return notify('Дождитесь завершения предыдущих отправок.');
  if(!aside){voiceView=null;content.classList.remove('voice-room');}
  // Revoke pointer/desktop before the text panel, focus or keyboard can change.
  media.setViewVisible(false);
  const switching = Boolean(!aside&&activeChat&&history.state?.taktChat);
  closeChat(switching);
  drawer.close();
  // Android's system Back returns to the channel list even after switching
  // between text channels in the sidebar. No channel data enters history.
  if (!aside&&!switching) history.pushState({taktChat:true},'');
  const back=aside?button('Закрыть боковой чат',dismissSideChat,'icon-button','close'):button('К каналам',()=>history.back(),'chat-back');
  const people = button('Участники',() => dialog('Участники · ' + c.members.length,memberList(c)),'icon-button people-toggle','people');
  const refresh = button('Обновить сообщения',() => refreshMessages(s),'icon-button','refresh');
  const log = el('div','chat-log',empty('Загрузка сообщений…'));
  log.setAttribute('role','log');
  log.setAttribute('aria-label','Сообщения канала');
  log.setAttribute('aria-live','polite');
  log.setAttribute('aria-relevant','additions');
  log.tabIndex = 0;
  const pollStatus = el('p','hint chat-poll-status','Загрузка истории…');
  pollStatus.setAttribute('role','status');
  const form = el('form','chat-form');
  form.method = 'post';
  const input = el('textarea','');
  input.id = 'chat-message';
  input.rows = 2;
  input.maxLength = 1000; // 500 scalar values can occupy 1000 UTF-16 code units.
  input.placeholder = 'Написать в #' + ch.name;
  input.autocomplete = 'off';
  input.setAttribute('aria-describedby','chat-count chat-send-status');
  const label = el('label','','Сообщение');
  label.htmlFor = input.id;
  const count = el('p','hint');
  count.id = 'chat-count';
  const send = el('button','primary send-message','Отправить');
  send.type = 'submit';
  const sendStatus = el('p','hint chat-send-status');
  sendStatus.id = 'chat-send-status';
  sendStatus.setAttribute('role','status');
  const emoji=emojiPicker(input,()=>currentChat(s)&&!s.denied);
  form.append(label,emoji.panel,el('div','composer',input,emoji.toggle,send),el('div','chat-actions',count,sendStatus));
  const s = {emoji,aside,communityId:c.id,channelId:ch.id,userId:user.id,draft,log,pollStatus,form,input,count,send,sendStatus,refresh,
    messages:[],nodes:new Map(),loaded:false,denied:false,controller:null,lastPoll:0,retryAt:0,failures:0,timer:null};
  activeChat = s;
  input.oninput = () => {
    if (!currentChat(s)) return;
    draft.text = input.value.replace(/\r\n/g,'\n');
    if (draft.attempt && draft.attempt.text !== draft.text) {
      draft.blocked = false;
      draft.status = 'При изменении текста это будет новое сообщение. Предыдущая отправка могла завершиться.';
      draft.error = false;
    }
    // Preserve caret and Android keyboard composition during input.
    syncDraft(s);
  };
  input.onkeydown = event => {
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      if (!send.disabled) form.requestSubmit();
    }
  };
  form.onsubmit = event => { event.preventDefault(); sendMessage(s); };
  const host=aside?sideChat:content;
  if(aside){panel.classList.add('split-call');sideChat.hidden=false;content.querySelector('.stage-chat-toggle')?.setAttribute('aria-expanded','true');}
  host.classList.add('chat');
  host.replaceChildren(el('div','line chat-heading',el('div','chat-title',icon('hash'),
      el('div','',el('small','eyebrow truncate',c.name),el('h1','room-title',ch.name))),el('div','chat-header-actions',...(aside?[refresh,back]:[button('Поиск комнат',showRoomSearch,'icon-button chat-search','search'),back,people,refresh]))),
    el('div','chat-privacy',icon('shield'),el('p','','TLS защищает передачу. Сервер хранит читаемый текст без сквозного шифрования. Здесь видны последние 50 сообщений.')),
    log,pollStatus,form);
  if(aside){refreshMediaSection();renderVoiceRoom();}
  navigation();
  syncDraft(s);
  if (compact.matches) {
    window.scrollTo(0,0);
    content.focus({preventScroll:true});
  } else input.focus();
  refreshMessages(s);
}

window.addEventListener('popstate', () => {
  if(activeChat?.aside)dismissSideChat();else if(activeChat)load(activeChat.communityId,'channels');
});

function validMessage(m) {
  return m && Number.isSafeInteger(m.id) && m.id > 0 && Number.isSafeInteger(m.senderId) && m.senderId > 0 &&
    typeof m.username === 'string' && typeof m.text === 'string' && !textError(m.text) &&
    Number.isSafeInteger(m.createdAt) && m.createdAt >= 0 && m.createdAt < 8640000000000;
}

function paintMessages(s,messages,forceBottom = false) {
  if (!currentChat(s) || s.denied) return;
  const atBottom = !s.loaded || s.log.scrollHeight - s.log.scrollTop - s.log.clientHeight < 50;
  const anchor = !atBottom && [...s.nodes.values()].find(node => node.getBoundingClientRect().bottom > s.log.getBoundingClientRect().top);
  const anchorTop = anchor && anchor.getBoundingClientRect().top;
  const ids = new Set(messages.map(m => m.id));
  for (const [id,node] of s.nodes) if (!ids.has(id)) { node.remove(); s.nodes.delete(id); }
  s.log.querySelector('.empty')?.remove();
  for (const m of messages) {
    if (s.nodes.has(m.id)) continue;
    const body = el('p','message-text',m.text);
    body.dir = 'auto';
    const time = el('time','message-time',messageTime(m.createdAt));
    time.title = date(m.createdAt);
    time.setAttribute('aria-label',date(m.createdAt));
    time.dateTime = new Date(m.createdAt * 1000).toISOString();
    const item = el('article','message',avatar(m.username),el('div','message-content',el('div','message-meta',el('strong','',m.username),time),body));
    item.dataset.messageId = String(m.id);
    item.dataset.tone = item.querySelector('.avatar').dataset.tone;
    if (m.senderId === s.userId) item.classList.add('own');
    const next = [...s.log.children].find(node => Number(node.dataset.messageId) > m.id);
    s.log.insertBefore(item,next || null);
    s.nodes.set(m.id,item);
  }
  if (!messages.length) s.log.append(empty('Здесь пока нет сообщений. Начните разговор.'));
  s.messages = messages;
  s.loaded = true;
  if (forceBottom || atBottom) s.log.scrollTop = s.log.scrollHeight;
  else if (anchor?.isConnected) s.log.scrollTop += anchor.getBoundingClientRect().top - anchorTop;
}

function denyChat(s) {
  if (!currentChat(s)) return;
  s.denied = true;
  clearTimeout(s.timer);
  s.controller?.abort();
  chatDrafts.delete(s.draft.key);
  s.draft.text = '';
  s.draft.attempt = null;
  s.input.value = '';
  s.messages = [];
  s.nodes.clear();
  s.log.replaceChildren(empty('Канал недоступен или вы больше не состоите в сообществе.'));
  s.pollStatus.textContent = 'Доступ к сообщениям закрыт.';
  s.form.hidden = true;
  s.refresh.disabled = true;
  if(s.aside){const id=s.communityId;closeChat();notify('Боковой чат недоступен. Проверяем доступ к комнате.');void load(id,'channels');return;}
  currentCommunity = null;
  navigation();
}

function schedulePoll(s,delay = pollInterval) {
  clearTimeout(s.timer);
  if (canPoll(s)) s.timer = setTimeout(() => refreshMessages(s),Math.max(delay,s.retryAt-Date.now(),s.lastPoll+minPollInterval-Date.now()));
}

async function refreshMessages(s) {
  if (!canPoll(s) || s.controller) return;
  if (Date.now() < Math.max(s.retryAt,s.lastPoll+minPollInterval)) return schedulePoll(s,0);
  clearTimeout(s.timer);
  const controller = new AbortController();
  s.controller = controller;
  s.lastPoll = Date.now();
  s.refresh.disabled = true;
  try {
    const data = await api(`communities/${s.communityId}/channels/${s.channelId}/messages`,null,controller.signal);
    if (!canPoll(s) || controller.signal.aborted) return;
    if (!Array.isArray(data.messages) || data.messages.length > 50 || !data.messages.every((m,i,a) => validMessage(m) && (!i || a[i-1].id < m.id))) {
      throw new Error('Не удалось прочитать историю сообщений.');
    }
    paintMessages(s,data.messages);
    s.failures = 0;
    s.retryAt = 0;
    s.pollStatus.textContent = 'История обновляется автоматически.';
  } catch (e) {
    if (!currentChat(s) || controller.signal.aborted) return;
    if (e.status === 401) return signOut('Сеанс завершён. Войдите снова.');
    if (e.status === 403 || e.status === 404) return denyChat(s);
    s.failures++;
    const seconds = e.status === 429 ? Math.max(60,e.retryAfter || 0) : Math.min(30,5 * 2 ** Math.min(3,s.failures-1));
    s.retryAt = Date.now() + seconds * 1000;
    s.pollStatus.textContent = `${e.status === 429 ? 'Превышен лимит обновлений.' : 'Не удалось обновить историю.'} ${s.loaded ? 'Показаны ранее загруженные сообщения. ' : ''}Повтор через ${seconds} сек.`;
  } finally {
    if (s.controller === controller) s.controller = null;
    if (currentChat(s) && !s.denied) {
      s.refresh.disabled = false;
      schedulePoll(s,controller.signal.aborted ? 0 : pollInterval);
    }
  }
}

async function sendMessage(s) {
  if (!currentChat(s) || s.denied) return;
  const d = s.draft;
  const text = d.text.replace(/\r\n/g,'\n');
  if (d.sending || d.blocked || textError(text)) return;
  if (d.attempt?.text !== text) {
    const nonce = [...crypto.getRandomValues(new Uint8Array(16))].map(n => n.toString(16).padStart(2,'0')).join('');
    d.attempt = {text,nonce};
  }
  const attempt = d.attempt;
  d.sending = true;
  d.error = false;
  d.status = '';
  syncDraft(s);
  const stillOwnDraft = () => user?.id === s.userId && chatDrafts.get(d.key) === d;
  try {
    const result = await api('action',{action:'message.send',communityId:s.communityId,channelId:s.channelId,text,clientNonce:attempt.nonce});
    if (!stillOwnDraft()) return;
    if (result.communityId !== s.communityId || result.channelId !== s.channelId || !validMessage(result.message) || result.message.senderId !== s.userId || result.message.text !== text) throw new Error('Не удалось подтвердить отправку сообщения.');
    d.text = '';
    d.attempt = null;
    d.status = 'Сообщение отправлено.';
    const visible = activeChat;
    if (visible?.draft === d && !visible.denied) {
      const messages = new Map(visible.messages.map(m => [m.id,m]));
      messages.set(result.message.id,result.message);
      paintMessages(visible,[...messages.values()].sort((a,b) => a.id-b.id).slice(-50),true);
      // A GET started before the send may have stale data. Abort it, then refresh.
      if (visible.controller) visible.controller.abort();
      else schedulePoll(visible,0);
    }
  } catch (e) {
    if (!stillOwnDraft()) return;
    if (e.status === 401) return signOut('Сеанс завершён. Войдите снова.');
    if (e.status === 403 || e.status === 404) {
      if (activeChat?.draft === d) denyChat(activeChat);
      else { chatDrafts.delete(d.key); d.text = ''; d.attempt = null; }
      return;
    }
    d.error = true;
    if (e.status === 409 && ['message_expired','nonce_conflict'].includes(e.code)) {
      d.blocked = true;
      d.status = e.code === 'message_expired'
        ? 'Это сообщение уже было принято, но удалено из ограниченной истории. Повтор заблокирован. Измените текст для нового сообщения.'
        : 'Конфликт идентификатора отправки. Проверьте историю. Измените текст для нового сообщения.';
    } else if (e.status === 400 || e.status === 413 || e.status === 415) {
      d.attempt = null;
      d.status = e.message;
    } else if (e.status === 429) {
      d.status = `Лимит отправки. Повторите тот же текст через ${Math.max(60,e.retryAfter || 0)} сек.`;
    } else {
      d.status = `${e.message} Повторите отправку того же текста: идентификатор останется прежним. Сервер мог уже принять сообщение.`;
    }
  } finally {
    d.sending = false;
    if (activeChat?.draft === d) syncDraft(activeChat);
  }
}

document.addEventListener('visibilitychange',() => {
  const s = activeChat;
  if (!s || s.denied) return;
  if (document.hidden) { clearTimeout(s.timer); s.controller?.abort(); }
  else refreshMessages(s);
});

const events = {
  'community.create':'Создание сообщества','community.rename':'Переименование сообщества','community.delete':'Удаление сообщества',
  'channel.create':'Создание канала','channel.rename':'Переименование канала','channel.delete':'Удаление канала',
  'invite.create':'Создание приглашения','invite.revoke':'Отзыв приглашения','invite.accept':'Вступление по приглашению',
  'member.role':'Изменение роли','member.remove':'Исключение участника','user.disable':'Изменение доступа',
  'user.enable':'Восстановление доступа','user.revoke':'Завершение сеансов','register':'Регистрация','login':'Вход','logout':'Выход',
  'user.register':'Регистрация пользователя','owner.init':'Создание учётной записи владельца',
  'user.logout_all':'Завершение всех сеансов','logout-all':'Завершение всех сеансов'
};

function renderAdmin(admin) {
  heading('Администрирование','Владелец Takt',{users:'Пользователи',audit:'Журнал действий'},() => renderAdmin(admin));
  const list = el('div','list');
  if (section === 'audit') {
    content.append(el('p','scope','Последние 100 событий. Журнал доступен только владельцу Takt.'));
    if (!admin.audit.length) list.append(empty('В журнале пока нет записей.'));
    for (const a of admin.audit) {
      const title = Object.hasOwn(events,a.action) ? events[a.action] : a.action;
      const info = a.target ? `${a.actor} · ID объекта: ${a.target}` : a.actor;
      const item = row(textBlock(title,info),el('small','',date(a.at)));
      item.dataset.search = `${title} ${a.action} ${info} ${date(a.at)}`;
      list.append(item);
    }
    listFilter(list,'Поиск в журнале','Действие, пользователь или ID');
  } else {
    if (!admin.users.length) list.append(empty('Пользователи не найдены.'));
    for (const u of admin.users) {
      const status = u.isOwner ? 'Владелец Takt' : u.disabled ? 'Доступ закрыт' : 'Доступ разрешён';
      const item = row(avatar(u.username),textBlock(u.username,status));
      item.dataset.search = `${u.username} ${status}`;
      if (!u.isOwner && u.id !== user.id) {
        const label = u.disabled ? 'Разблокировать' : 'Заблокировать';
        item.append(button(label,() => promptAction(label + ' пользователя?',label,'user.disable',{userId:u.id,disabled:!u.disabled},
          {description:u.username + (u.disabled ? ' снова сможет входить в Takt.' : ' потеряет доступ к Takt.'),danger:!u.disabled}),u.disabled ? '' : 'warning'),
          button('Завершить сеансы ' + u.username,() => promptAction('Завершить сеансы?','Завершить','user.revoke',{userId:u.id},
            {description:u.username + ' потребуется снова войти на всех устройствах.',danger:true}),'icon-button','logout'));
      }
      list.append(item);
    }
    listFilter(list,'Поиск пользователей','Имя или состояние доступа');
  }
  content.append(list);
}

async function start() {
  const status = el('p','loading','Подключение к Takt…');
  status.setAttribute('role','status');
  byId('start').replaceChildren(status);
  try { signIn((await api('me')).user); }
  catch (e) {
    if (e.status === 401) signOut();
    else byId('start').replaceChildren(el('p','error',e.message),button('Повторить',start,'','refresh'));
  }
}
start();

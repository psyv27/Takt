'use strict';

const byId = id => document.getElementById(id);
const content = byId('content'), panel = byId('panel'), auth = byId('auth');
const modal = byId('modal'), drawer = byId('drawer'), sidebar = byId('sidebar');
const password = byId('password'), username = byId('username');
const roles = {owner:'Владелец', admin:'Администратор', moderator:'Модератор', member:'Участник'};
const dates = new Intl.DateTimeFormat('ru-RU', {dateStyle:'medium', timeStyle:'short'});
const date = seconds => dates.format(new Date(seconds * 1000));
let user, communities = [], selected, section, revision = 0, registration = false, toastTimer;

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

async function api(path, body) {
  const options = {credentials:'same-origin', cache:'no-store', mode:'same-origin', redirect:'error',
    signal:AbortSignal.timeout(20000)};
  if (body) Object.assign(options, {
    method:'POST', headers:{'Content-Type':'application/json', 'X-Takt':'1'}, body:JSON.stringify(body)
  });
  let response;
  try { response = await fetch('/api/' + path, options); }
  catch {
    throw new Error(body
      ? 'Не удалось подтвердить результат запроса. Проверьте подключение и обновите данные перед повторной попыткой.'
      : 'Сервер не ответил. Проверьте подключение и повторите попытку.');
  }
  const data = await response.json().catch(() => null);
  if (!response.ok) {
    const error = new Error(data?.message || 'Не удалось выполнить запрос.');
    error.status = response.status;
    throw error;
  }
  if (!data) throw new Error(body
    ? 'Не удалось прочитать ответ сервера. Обновите данные перед повторной попыткой.'
    : 'Не удалось прочитать ответ сервера.');
  return data;
}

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
  clearTimeout(toastTimer);
  user = selected = section = null;
  communities = [];
  modal.close();
  modal.replaceChildren();
  drawer.close();
  byId('start').hidden = panel.hidden = true;
  auth.hidden = false;
  for (const id of ['navigation','account','content','notice']) byId(id).replaceChildren();
  username.value = '';
  authMode(false);
  byId('auth-error').textContent = reason;
}

function signIn(account) {
  user = account;
  password.value = '';
  byId('start').hidden = auth.hidden = true;
  panel.hidden = false;
  load();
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
  drawer.close();
  const h = el('h2', '', title);
  h.id = 'modal-title';
  modal.replaceChildren(el('div','line',h,button('Закрыть', () => modal.close(),'icon-button','close')), ...children);
  if (!modal.open) modal.showModal();
}

modal.onclose = () => { if (!modal.open) modal.replaceChildren(); };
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
const avatar = name => el('span','avatar',[...name][0]?.toUpperCase() || '•');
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
    const query = search.value.trim().toLocaleLowerCase('ru-RU');
    let visible = 0;
    for (const item of items) {
      item.hidden = !item.dataset.search.toLocaleLowerCase('ru-RU').includes(query);
      if (!item.hidden) visible++;
    }
    none.hidden = visible > 0;
    count.textContent = `Показано ${visible} из ${items.length}`;
  }
  search.oninput = update;
  update();
  content.append(el('div','filter-bar',field,count));
}

function accountDialog() {
  dialog('Моя учётная запись',
    row(avatar(user.username),textBlock(user.username,user.isOwner ? 'Владелец Takt' : 'Пользователь Takt')),
    button('Выйти на этом устройстве',() => promptAction('Завершить сеанс?', 'Выйти','logout',{}),'wide','logout'),
    button('Выйти на всех устройствах',() => promptAction('Завершить все сеансы?', 'Выйти везде','logout-all',{},
      {description:'Вам потребуется снова войти в Takt на каждом устройстве.',danger:true}),'wide warning','logout'));
}

function navigation() {
  const nav = byId('navigation');
  nav.replaceChildren(button('Создать сообщество',create,'primary','plus'),button('Вступить по коду',join,'','link'));
  nav.append(el('h3','',user.isOwner ? 'Все сообщества' : 'Мои сообщества'));
  if (!communities.length) nav.append(el('p','hint','Список пуст'));
  for (const c of communities) {
    const item = button(el('span','truncate',c.name),() => load(c.id,'channels'),'nav-item');
    item.prepend(avatar(c.name));
    if (selected === c.id) item.setAttribute('aria-current','page');
    nav.append(item);
  }
  const account = byId('account');
  account.replaceChildren();
  if (user.isOwner) {
    const admin = button('Администрирование',() => load(null,'users'),'nav-item','shield');
    if (administration()) admin.setAttribute('aria-current','page');
    account.append(admin);
  }
  const profile = button(textBlock(user.username,'Учётная запись'),accountDialog,'nav-item');
  profile.prepend(avatar(user.username));
  profile.append(icon('arrow'));
  account.append(profile);
}

const administration = () => user.isOwner && ['users','audit'].includes(section);

async function load(id = selected, tab = section) {
  const ticket = ++revision;
  drawer.close();
  selected = id;
  section = tab;
  content.replaceChildren(el('p','loading','Загрузка…'));
  content.focus();
  navigation();
  try {
    const list = await api('communities');
    if (ticket !== revision) return;
    communities = list.communities;
    if (administration()) {
      const admin = await api('admin');
      if (ticket === revision) renderAdmin(admin);
    } else if (communities.length) {
      if (!communities.some(c => c.id === selected)) {
        selected = communities[0].id;
        section = 'channels';
      }
      const community = await api('communities/' + encodeURIComponent(selected));
      if (ticket === revision) renderCommunity(community);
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
  const owner = user.isOwner || c.role === 'owner';
  const manage = owner || c.role === 'moderator';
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
    content.append(title,el('p','scope','Здесь можно создавать каналы и управлять их метаданными. Переписка и голосовые комнаты этих сообществ пока не подключены к Takt.'));
    if (!c.channels.length) list.append(empty('В сообществе пока нет каналов.'));
    for (const ch of c.channels) {
      const ids = {...data,channelId:ch.id};
      const voice = ch.kind === 'voice';
      const item = row(el('span','glyph',icon(voice ? 'sound' : 'hash')),textBlock(ch.name,voice ? 'Голосовой' : 'Текстовый'));
      if (manage) item.append(
        button('Переименовать канал ' + ch.name,() => promptAction('Переименовать канал','Сохранить','channel.rename',{...ids},
          {field:'Название канала',value:ch.name}),'icon-button','edit'),
        button('Удалить канал ' + ch.name,() => promptAction('Удалить канал?','Удалить','channel.delete',ids,
          {description:'Канал «' + ch.name + '» будет удалён без возможности восстановления.',danger:true}),'icon-button warning','trash'));
      list.append(item);
    }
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
        'Удалить','community.delete',data,{description:'Сообщество «' + c.name + '», все его каналы и приглашения будут удалены.',danger:true}),'warning','trash')));
  }
  content.append(list);
}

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

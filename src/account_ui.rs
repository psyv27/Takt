//! Separate native account/catalog window. Network operations run on one
//! worker, never on the room/voice UI thread. Guest rooms remain independent.
use crate::{accounts::{Actor, Community, Detail, Error, Origin, Secret, Session}, wide, win::*};
use std::{cell::RefCell, mem::zeroed, ptr::null, sync::mpsc::{self, Receiver, Sender, TryRecvError}};

const WINDOW_WIDTH: i32 = 630;
const WINDOW_HEIGHT: i32 = 542;
const WINDOW_STYLE: u32 = 0x02ca0000; // overlapped, close/minimize; fixed client size
const SERVER: i32 = 101;
const USER: i32 = 102;
const PASSWORD: i32 = 103;
const LOGIN: i32 = 104;
const REGISTER: i32 = 105;
const LOGOUT: i32 = 106;
const LOGOUT_ALL: i32 = 107;
const REFRESH: i32 = 108;
const FORGET: i32 = 109;
const ACTOR: i32 = 110;
const STATUS: i32 = 111;
const GROUPS: i32 = 112;
const CHANNELS: i32 = 113;
const VALUE: i32 = 114;
const CREATE_GROUP: i32 = 115;
const JOIN_GROUP: i32 = 116;
const CREATE_TEXT: i32 = 117;
const CREATE_VOICE: i32 = 118;
const ROLE: i32 = 119;
const USER_LABEL: i32 = 120;
const PASSWORD_LABEL: i32 = 121;
const BG: u32 = 0x0028241b;
const FIELD: u32 = 0x00392b29;
const FG: u32 = 0x00fbf0f2;
const TIMER: usize = 17;

enum Operation {
    Login { origin: Origin, username: String, password: Secret, register: bool },
    Logout(bool), Forget, Refresh, Detail(u64),
    CreateGroup(String), Join(Secret), CreateChannel { group: u64, voice: bool, name: String },
}
enum Update {
    SignedIn, LoggedOut, Forgotten, Communities(Vec<Community>), Detail(Detail),
    GroupChanged, ChannelChanged(u64),
}
struct Reply { user: Option<Actor>, origin: Option<String>, result: Result<Update, Error> }

fn perform(session: &mut Option<Session>, op: Operation) -> Result<Update, Error> {
    match op {
        Operation::Login { origin, username, password, register } => {
            if session.is_some() { return Err(Error::InvalidRequest); }
            *session = Some(Session::login(origin, &username, &password, register)?);
            Ok(Update::SignedIn)
        }
        Operation::Forget => { *session = None; Ok(Update::Forgotten) }
        Operation::Logout(all) => {
            session.as_ref().ok_or(Error::Session)?.logout(all)?;
            *session = None;
            Ok(Update::LoggedOut)
        }
        Operation::Refresh => {
            let s = session.as_ref().ok_or(Error::Session)?;
            s.verify()?;
            Ok(Update::Communities(s.communities()?))
        }
        Operation::Detail(group) => Ok(Update::Detail(session.as_ref().ok_or(Error::Session)?.detail(group)?)),
        Operation::CreateGroup(name) => {
            session.as_ref().ok_or(Error::Session)?.create_community(&name)?;
            Ok(Update::GroupChanged)
        }
        Operation::Join(code) => {
            session.as_ref().ok_or(Error::Session)?.accept_invite(&code)?;
            Ok(Update::GroupChanged)
        }
        Operation::CreateChannel { group, voice, name } => {
            session.as_ref().ok_or(Error::Session)?.create_channel(group, voice, &name)?;
            Ok(Update::ChannelChanged(group))
        }
    }
}
fn worker(ops: Receiver<Operation>, replies: Sender<Reply>) {
    let mut session = None;
    while let Ok(op) = ops.recv() {
        let result = perform(&mut session, op);
        if matches!(&result, Err(Error::Session)) { session = None; }
        let user = session.as_ref().map(|s| s.user.clone());
        let origin = session.as_ref().map(|s| s.origin().text().to_owned());
        if replies.send(Reply { user, origin, result }).is_err() { break; }
    }
}

#[link(name = "user32")]
extern "system" {
    fn IsDialogMessageW(hwnd: H, msg: *mut Msg) -> i32;
    fn GetAncestor(hwnd: H, flags: u32) -> H;
    fn SetForegroundWindow(hwnd: H) -> i32;
    fn DestroyWindow(hwnd: H) -> i32;
}

pub fn owns_message(hwnd: H) -> bool {
    let w = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w));
    w.is_some_and(|w| hwnd == w || unsafe { GetAncestor(hwnd, 2) == w })
}
pub unsafe fn dialog_message(msg: &mut Msg) -> bool {
    let w = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w));
    w.is_some_and(|w| IsDialogMessageW(w, msg) != 0)
}

thread_local! { static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) }; }

fn px(n: i32) -> i32 { (n * system_dpi() + 48) / 96 }
fn system_dpi() -> i32 { unsafe { (GetDpiForSystem() as i32).max(96) } }
unsafe fn control(w: H, font: H, id: i32, class: &str, text: &str, style: u32, x: i32, y: i32, width: i32, height: i32) -> H {
    let hwnd = CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(), 0x50000000 | style,
        px(x), px(y), px(width), px(height), w, id as H, GetModuleHandleW(null()), 0);
    if hwnd != 0 { SendMessageW(hwnd, 0x30, font, 0); }
    hwnd
}
unsafe fn text(w: H, font: H, id: i32, s: &str, x: i32, y: i32, width: i32, height: i32) {
    control(w, font, id, "STATIC", s, 0x80, x, y, width, height); // SS_NOPREFIX
}
unsafe fn entry(w: H, font: H, id: i32, s: &str, password: bool, limit: usize, x: i32, y: i32, width: i32) {
    let hwnd = control(w, font, id, "EDIT", s, 0x00810080 | if password { 0x20 } else { 0 }, x, y, width, 29);
    SendMessageW(hwnd, 0xc5, limit, 0); // EM_SETLIMITTEXT
}
unsafe fn button(w: H, font: H, id: i32, s: &str, x: i32, y: i32, width: i32) {
    control(w, font, id, "BUTTON", s, 0x10000, x, y, width, 29);
}
unsafe fn list(w: H, font: H, id: i32, x: i32, y: i32, width: i32, height: i32) {
    control(w, font, id, "LISTBOX", "", 0x00a10101, x, y, width, height);
}

struct Panel {
    w: H, font: H,
    commands: Sender<Operation>, replies: Receiver<Reply>,
    pending: bool, user: Option<Actor>, groups: Vec<Community>, selected: Option<u64>, can_manage: bool,
}
impl Drop for Panel {
    fn drop(&mut self) { unsafe { DeleteObject(self.font); } }
}
impl Panel {
    unsafe fn new(w: H) -> Option<Self> {
        let (commands, ops) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        std::thread::Builder::new().name("takt-accounts".into()).spawn(move || worker(ops, tx)).ok()?;
        let font = CreateFontW(-px(15), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        text(w,font,0,"Адрес сервиса аккаунтов (HTTPS, TLS 1.3)",18,12,594,22);
        entry(w,font,SERVER,"",false,300,18,35,594);
        text(w,font,USER_LABEL,"Имя аккаунта",18,75,281,22);
        text(w,font,PASSWORD_LABEL,"Пароль (15–128 символов)",315,75,297,22);
        entry(w,font,USER,"",false,32,18,99,281);
        entry(w,font,PASSWORD,"",true,256,315,99,297);
        text(w,font,ACTOR,"",18,79,594,45);
        button(w,font,LOGIN,"Войти",18,137,143);
        button(w,font,REGISTER,"Регистрация",170,137,143);
        button(w,font,LOGOUT,"Выйти",18,137,113);
        button(w,font,LOGOUT_ALL,"Выйти везде",140,137,142);
        button(w,font,REFRESH,"Обновить",291,137,143);
        button(w,font,FORGET,"Забыть локально",443,137,169);
        text(w,font,STATUS,"Введите адрес сервиса. Личные комнаты работают и без аккаунта.",18,177,594,52);
        text(w,font,0,"Сообщества",18,235,281,22);
        text(w,font,0,"Каналы",315,235,297,22);
        text(w,font,ROLE,"",315,258,297,22);
        list(w,font,GROUPS,18,259,281,140);
        list(w,font,CHANNELS,315,281,297,118);
        text(w,font,0,"Название нового сообщества/канала или код приглашения",18,407,594,22);
        entry(w,font,VALUE,"",false,256,18,432,594);
        button(w,font,CREATE_GROUP,"Создать группу",18,468,143);
        button(w,font,JOIN_GROUP,"По приглашению",170,468,143);
        button(w,font,CREATE_TEXT,"Текстовый канал",322,468,143);
        button(w,font,CREATE_VOICE,"Голосовой канал",474,468,138);
        text(w,font,0,"Каталог каналов пока не подключён к голосу и сообщениям. Для общения используйте личную комнату Takt.",18,505,594,34);
        let state = Self { w, font, commands, replies, pending:false, user:None, groups:Vec::new(), selected:None, can_manage:false };
        state.enable_controls();
        Some(state)
    }
    unsafe fn child(&self, id: i32) -> H { GetDlgItem(self.w,id) }
    unsafe fn set(&self, id: i32, s: &str) { SetWindowTextW(self.child(id),wide(s).as_ptr()); }
    unsafe fn read(&self, id: i32) -> String {
        let mut buf = [0u16; 513];
        let n = GetWindowTextW(self.child(id),buf.as_mut_ptr(),buf.len() as i32).max(0) as usize;
        let result = String::from_utf16(&buf[..n]).unwrap_or_default();
        for x in &mut buf { std::ptr::write_volatile(x, 0); }
        result
    }
    unsafe fn clear_edit(&self, id: i32) { self.set(id, ""); SendMessageW(self.child(id),0xcd,0,0); }
    unsafe fn status(&self, s: &str) { self.set(STATUS,s); }
    unsafe fn show(&self,id:i32,on:bool) { ShowWindow(self.child(id), if on { 5 } else { 0 }); }
    unsafe fn enable(&self,id:i32,on:bool) { EnableWindow(self.child(id),on as i32); }
    unsafe fn enable_controls(&self) {
        let signed = self.user.is_some();
        for id in [USER,PASSWORD,USER_LABEL,PASSWORD_LABEL,LOGIN,REGISTER] { self.show(id,!signed); }
        for id in [ACTOR,LOGOUT,LOGOUT_ALL,REFRESH,FORGET] { self.show(id,signed); }
        for id in [SERVER,USER,PASSWORD,LOGIN,REGISTER] { self.enable(id,!signed && !self.pending); }
        for id in [LOGOUT,LOGOUT_ALL,REFRESH,FORGET,GROUPS,CHANNELS,VALUE,CREATE_GROUP,JOIN_GROUP] {
            self.enable(id,signed && !self.pending);
        }
        for id in [CREATE_TEXT,CREATE_VOICE] { self.enable(id,signed && !self.pending && self.can_manage); }
    }
    unsafe fn submit(&mut self, op: Operation, label: &str) {
        if self.pending { return; }
        // Reserve the polling timer before sending the operation. If Windows
        // cannot allocate a timer, do not leave the UI waiting forever.
        if SetTimer(self.w,TIMER,100,0)==0 { self.status("Не удалось запустить запрос. Повторите позже."); return; }
        if self.commands.send(op).is_err() {
            KillTimer(self.w,TIMER); self.status("Служба аккаунтов остановилась. Перезапустите Takt."); return;
        }
        self.pending = true;
        self.status(label);
        self.enable_controls();
    }
    unsafe fn confirm(&self, message: &str) -> bool {
        MessageBoxW(self.w,wide(message).as_ptr(),wide("Takt — аккаунт").as_ptr(),0x24 | 0x100) == 6
    }
    unsafe fn command(&mut self,id:i32,code:usize) {
        if self.pending { return; }
        if id == GROUPS && code == 1 {
            let sel = SendMessageW(self.child(GROUPS),0x188,0,0);
            if let Some(group) = self.groups.get(sel as usize).map(|g| g.id) {
                self.selected = Some(group);
                self.clear_channels();
                self.submit(Operation::Detail(group),"Загрузка каналов…");
            }
            return;
        }
        if code != 0 { return; }
        match id {
            LOGIN | REGISTER if self.user.is_none() => {
                let password = Secret(self.read(PASSWORD));
                self.clear_edit(PASSWORD);
                let origin = match Origin::parse(&self.read(SERVER)) {
                    Ok(o) => o, Err(e) => { self.status(e.message()); return; }
                };
                self.set(SERVER,origin.text());
                self.submit(Operation::Login {origin, username:self.read(USER), password, register:id==REGISTER},"Подключение к аккаунту…");
            }
            LOGOUT => self.submit(Operation::Logout(false),"Завершение сессии…"),
            LOGOUT_ALL if self.confirm("Завершить все сеансы этого аккаунта на всех устройствах?") =>
                self.submit(Operation::Logout(true),"Завершение всех сессий…"),
            FORGET if self.confirm("Удалить локальную сессию? Серверный токен не будет отозван. Используйте это только если сервер недоступен.") =>
                self.submit(Operation::Forget,"Очистка локальной сессии…"),
            REFRESH => self.submit(Operation::Refresh,"Проверка сессии и загрузка сообществ…"),
            CREATE_GROUP => self.submit(Operation::CreateGroup(self.read(VALUE)),"Создание сообщества…"),
            JOIN_GROUP => {
                let code = Secret(self.read(VALUE)); self.clear_edit(VALUE);
                self.submit(Operation::Join(code),"Принятие приглашения…");
            }
            CREATE_TEXT | CREATE_VOICE if self.can_manage => {
                if let Some(group) = self.selected {
                    self.submit(Operation::CreateChannel { group, voice:id==CREATE_VOICE, name:self.read(VALUE) },"Создание канала…");
                }
            }
            _ => {}
        }
    }
    unsafe fn clear_channels(&mut self) {
        self.can_manage = false;
        self.set(ROLE,"");
        SendMessageW(self.child(CHANNELS),0x184,0,0);
    }
    unsafe fn clear_groups(&mut self) {
        self.groups.clear(); self.selected = None;
        SendMessageW(self.child(GROUPS),0x184,0,0);
        self.clear_channels();
    }
    unsafe fn tick(&mut self) {
        let reply = match self.replies.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                KillTimer(self.w,TIMER); self.pending = false; self.user = None; self.clear_groups();
                self.status("Служба аккаунтов остановилась. Перезапустите Takt."); self.enable_controls(); return;
            }
        };
        KillTimer(self.w,TIMER);
        self.pending = false;
        self.user = reply.user;
        if let Some(user) = self.user.as_ref() {
            self.set(ACTOR,&format!("{} — {}\r\nСессия только в памяти Takt",user.username,if user.is_owner { "владелец Takt" } else { "участник" }));
            if let Some(origin) = reply.origin { self.set(SERVER,&origin); }
        } else {
            self.set(ACTOR,""); self.clear_groups(); self.clear_edit(VALUE);
        }
        let mut next = None;
        match reply.result {
            Err(e) => self.status(e.message()),
            Ok(Update::SignedIn) => { next = Some((Operation::Refresh,"Вход выполнен. Загрузка сообществ…")); }
            Ok(Update::LoggedOut) => self.status("Вы вышли из аккаунта. Личные комнаты не затронуты."),
            Ok(Update::Forgotten) => self.status("Локальная сессия удалена. Серверная сессия не отозвана."),
            Ok(Update::Communities(groups)) => {
                let selected = self.selected;
                self.clear_groups(); self.groups = groups;
                for group in &self.groups {
                    SendMessageW(self.child(GROUPS),0x180,0,wide(&group.name).as_ptr() as isize);
                }
                if self.groups.is_empty() { self.status("Нет сообществ. Создайте новое или примите приглашение."); }
                else {
                    let index = self.groups.iter().position(|g| Some(g.id)==selected).unwrap_or(0);
                    SendMessageW(self.child(GROUPS),0x186,index,0);
                    let group = self.groups[index].id;
                    self.selected = Some(group);
                    next = Some((Operation::Detail(group),"Загрузка каналов…"));
                }
            }
            Ok(Update::Detail(detail)) => {
                self.clear_channels();
                self.can_manage = self.user.as_ref().is_some_and(|u| u.is_owner) || matches!(detail.community.role.as_str(),"owner"|"admin"|"moderator");
                let role = match detail.community.role.as_str() {"owner"=>"Владелец", "admin"=>"Администратор", "moderator"=>"Модератор", _=>"Участник"};
                self.set(ROLE,&format!("Роль: {role}"));
                for channel in detail.channels {
                    let marker = if channel.voice { "[голос]" } else { "#" };
                    SendMessageW(self.child(CHANNELS),0x180,0,wide(&format!("{marker} {}", channel.name)).as_ptr() as isize);
                }
                self.status("Каталог сообщества обновлён.");
            }
            Ok(Update::GroupChanged) => {
                self.clear_edit(VALUE); next = Some((Operation::Refresh,"Изменение сохранено. Обновление…"));
            }
            Ok(Update::ChannelChanged(group)) => {
                self.clear_edit(VALUE); next = Some((Operation::Detail(group),"Канал создан. Обновление…"));
            }
        }
        self.enable_controls();
        if let Some((op,label)) = next { self.submit(op,label); }
    }
}

unsafe extern "system" fn procedure(w: H,msg:u32,wp:usize,lp:isize)->isize {
    match msg {
        0x14 => return 1, // WM_ERASEBKGND
        0xf => {
            let mut ps: Paint = zeroed(); let dc = BeginPaint(w,&mut ps);
            SetDCBrushColor(dc,BG); FillRect(dc,&ps.area,GetStockObject(18)); EndPaint(w,&ps); return 0;
        }
        0x133 | 0x134 | 0x138 => { // edit, listbox, static
            let field = matches!(msg,0x133|0x134);
            let bg = if field {FIELD} else {BG};
            SetBkColor(wp,bg); SetTextColor(wp,FG); SetDCBrushColor(wp,bg);
            return GetStockObject(18) as isize;
        }
        0x10 => { // hide so the process-only session stays usable when reopened
            PANEL.with(|p| { if let Ok(panel)=p.try_borrow() { if let Some(a)=panel.as_ref() { a.clear_edit(PASSWORD); a.clear_edit(VALUE); } } });
            ShowWindow(w,0); return 0;
        }
        0x2 => { KillTimer(w,TIMER); PANEL.with(|p| { if let Ok(mut state)=p.try_borrow_mut() { state.take(); } }); return 0; }
        0x111 | 0x113 => {
            PANEL.with(|p| {
                if let Ok(mut state)=p.try_borrow_mut() { if let Some(a)=state.as_mut() {
                    if msg==0x113 && wp==TIMER { a.tick(); }
                    else if msg==0x111 { a.command((wp & 0xffff) as i32,wp>>16); }
                } }
            }); return 0;
        }
        _ => {}
    }
    DefWindowProcW(w,msg,wp,lp)
}

pub unsafe fn open(owner: H) {
    if let Some(w) = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w)) {
        ShowWindow(w,9); SetForegroundWindow(w);
        PANEL.with(|p| { if let Some(panel)=p.borrow_mut().as_mut() { if panel.user.is_some() && !panel.pending {
            panel.submit(Operation::Refresh,"Проверка сессии и загрузка сообществ…");
        } } });
        return;
    }
    let inst = GetModuleHandleW(null());
    let name = wide("TaktAccountsPanel01");
    let class = Class { style:3, proc:procedure, cls:0, win:0, instance:inst, icon:0,
        cursor:LoadCursorW(0,32512), brush:0, menu:null(), name:name.as_ptr() };
    RegisterClassW(&class);
    let mut r = Rect {left:0,top:0,right:px(WINDOW_WIDTH),bottom:px(WINDOW_HEIGHT)};
    AdjustWindowRect(&mut r,WINDOW_STYLE,0);
    let mut owner_rect=Rect::default(); GetWindowRect(owner,&mut owner_rect);
    let width=r.right-r.left; let height=r.bottom-r.top;
    let mut info = MonitorInfo { size:std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
    let area = if GetMonitorInfoW(MonitorFromWindow(owner,2),&mut info)!=0 { info.work }
        else { Rect {left:0,top:0,right:GetSystemMetrics(0),bottom:GetSystemMetrics(1)} };
    let x=(owner_rect.left + (owner_rect.right-owner_rect.left-width)/2).clamp(area.left,(area.right-width).max(area.left));
    let y=(owner_rect.top + (owner_rect.bottom-owner_rect.top-height)/2).clamp(area.top,(area.bottom-height).max(area.top));
    let w = CreateWindowExW(0x00010000,name.as_ptr(),wide("Takt — аккаунт и сообщества").as_ptr(),WINDOW_STYLE,
        x,y,width,height,owner,0,inst,0);
    if w==0 { return; }
    dark_bar(w);
    if let Some(state)=Panel::new(w) {
        PANEL.with(|p| *p.borrow_mut()=Some(state));
        ShowWindow(w,1); SetFocus(GetDlgItem(w,SERVER));
    } else {
        MessageBoxW(w,wide("Не удалось запустить службу аккаунтов.").as_ptr(),wide("Takt").as_ptr(),16);
        DestroyWindow(w);
    }
}

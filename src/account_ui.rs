//! Separate native account/catalog window. Network operations run on one
//! worker, never on the room/voice UI thread. Guest rooms remain independent.
use crate::{accounts::{self, Actor, Channel, ChannelKey, Community, Detail, Error, Message, Origin, Secret, Session, VoiceTicket, HISTORY_LIMIT}, group_voice::{Call,Snapshot}, wide, win::*};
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
const GROUP_LABEL: i32 = 122;
const CHANNEL_LABEL: i32 = 123;
const VALUE_LABEL: i32 = 124;
const CATALOG_NOTE: i32 = 125;
const OPEN_CHAT: i32 = 126;
const CHAT_TITLE: i32 = 127;
const CHAT_HISTORY: i32 = 128;
const CHAT_INPUT: i32 = 129;
const CHAT_SEND: i32 = 130;
const CHAT_BACK: i32 = 131;
const CHAT_REFRESH: i32 = 132;
const CHAT_NOTE: i32 = 133;
const CHAT_NEW: i32 = 134;
const SWITCH_SERVER: i32 = 135;
const DEFAULT_SERVER: i32 = 136;
const LEGACY: i32 = 137;
const VOICE_TITLE:i32=138;
const VOICE_MEMBERS:i32=139;
const VOICE_MIC:i32=140;
const VOICE_DEAF:i32=141;
const VOICE_LEAVE:i32=142;
const VOICE_PEER_MUTE:i32=143;
const VOICE_VOLUME_DOWN:i32=144;
const VOICE_VOLUME_UP:i32=145;
const VOICE_NOTE:i32=146;
const VOICE_BAR:i32=147;
const VOICE_NAV:i32=148;
const LOGIN_HINT:i32=149;
const VOICE_TIMER:usize=18;
const BG: u32 = 0x0028241b;
const FIELD: u32 = 0x00392b29;
const FG: u32 = 0x00fbf0f2;
const TIMER: usize = 17;

enum Operation {
    Login { origin: Origin, username: String, password: Secret, register: bool },
    Logout(bool), Forget, Refresh, Detail(u64),
    CreateGroup(String), Join(Secret), CreateChannel { group: u64, voice: bool, name: String },
    Messages(ChannelKey), SendMessage { key: ChannelKey, text: String, nonce: String },
    VoiceTicket(ChannelKey),
}
enum Update {
    SignedIn, LoggedOut, Forgotten, Communities(Vec<Community>), Detail(Detail),
    GroupChanged, ChannelChanged(u64),
    Messages { key: ChannelKey, messages: Vec<Message> },
    MessageSent { key: ChannelKey, nonce: String, message: Message },
    VoiceTicket(VoiceTicket),
}
#[derive(Clone, Copy)]
struct ChatRequest { key: ChannelKey, sending: bool }
impl Operation {
    fn chat_request(&self)->Option<ChatRequest> {
        match self {
            Self::Messages(key)=>Some(ChatRequest{key:*key,sending:false}),
            Self::SendMessage{key,..}=>Some(ChatRequest{key:*key,sending:true}),
            _=>None,
        }
    }
}
struct Reply { user: Option<Actor>, origin: Option<String>, chat_request: Option<ChatRequest>,
    voice_request:Option<ChannelKey>, result: Result<Update, Error> }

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
        Operation::VoiceTicket(key)=>Ok(Update::VoiceTicket(session.as_ref().ok_or(Error::Session)?.voice_ticket(key)?)),
        Operation::Messages(key)=>Ok(Update::Messages { key, messages:session.as_ref().ok_or(Error::Session)?.messages(key)? }),
        Operation::SendMessage{key,text,nonce}=> {
            let message=session.as_ref().ok_or(Error::Session)?.send_message(key,&text,&nonce)?;
            Ok(Update::MessageSent{key,nonce,message})
        }
    }
}
fn worker(ops: Receiver<Operation>, replies: Sender<Reply>) {
    let mut session = None;
    while let Ok(op) = ops.recv() {
        let chat_request=op.chat_request();
        let voice_request=if let Operation::VoiceTicket(key)=&op {Some(*key)}else{None};
        let result = perform(&mut session, op);
        if matches!(&result, Err(Error::Session)) { session = None; }
        let user = session.as_ref().map(|s| s.user.clone());
        let origin = session.as_ref().map(|s| s.origin().text().to_owned());
        if replies.send(Reply { user, origin, chat_request, voice_request, result }).is_err() { break; }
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
unsafe fn multiline(w:H,font:H,id:i32,read_only:bool,x:i32,y:i32,width:i32,height:i32) {
    let hwnd=control(w,font,id,"EDIT","",0x00a10044 | if read_only {0x800} else {0x1000},x,y,width,height);
    // A 500-line body may expand to 2,500 UTF-16 units with line prefixes.
    SendMessageW(hwnd,0xc5,if read_only {150_000} else {1024},0);
}

struct Chat {
    key: ChannelKey,
    messages: Vec<Message>,
}
struct RetryDraft {
    key: ChannelKey,
    text: String,
    nonce: String,
    terminal: Option<Error>,
}
impl RetryDraft {
    fn same(&self,key:ChannelKey,text:&str)->bool { self.key==key && self.text==text }
    fn acknowledged(&self,key:ChannelKey,nonce:&str,message:&Message)->bool {
        self.same(key,&message.text) && self.nonce==nonce
    }
}
fn merge_message(history:&mut Vec<Message>,message:Message) {
    // Idempotent POST may return a message already present in the history.
    if let Err(place)=history.binary_search_by_key(&message.id,|m|m.id) {
        history.insert(place,message);
    }
    if history.len()>HISTORY_LIMIT { history.drain(..history.len()-HISTORY_LIMIT); }
}
fn history_text(messages:&[Message])->String {
    use std::fmt::Write;
    if messages.is_empty() { return "Пока нет сообщений.".into(); }
    let mut result=String::new();
    for message in messages {
        let hour=message.created_at/3600%24;
        let minute=message.created_at/60%60;
        let _=write!(&mut result,"[{}] {}  {:02}:{:02} UTC\r\n",message.id,message.username,hour,minute);
        // Every body line stays visibly distinct from the author header.
        for line in message.text.split('\n') { let _=write!(&mut result,"  > {line}\r\n"); }
        result.push_str("\r\n");
    }
    result
}

struct VoiceView {
    key:ChannelKey,label:String,call:Option<Call>,last:Option<Snapshot>,selected:Option<u64>,
}
struct Panel {
    w: H, font: H, legacy: H,
    commands: Sender<Operation>, replies: Receiver<Reply>,
    custom_server: bool, pending: bool, user: Option<Actor>, groups: Vec<Community>, selected: Option<u64>, can_manage: bool,
    channels: Vec<Channel>, selected_channel: Option<usize>, is_member: bool,
    chat: Option<Chat>, retry: Option<RetryDraft>, voice:Option<VoiceView>,
    // A voice call is independent of which community page is displayed.
    voice_page:bool, after_pending:Option<(Operation,&'static str)>,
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
        text(w,font,0,"Takt · аккаунт и сообщества",18,12,406,22);
        button(w,font,LEGACY,"Личная комната…",422,4,190);
        text(w,font,DEFAULT_SERVER,"Takt",18,39,394,22);
        entry(w,font,SERVER,accounts::DEFAULT_ORIGIN,false,300,18,35,394);
        button(w,font,SWITCH_SERVER,"Другой сервер",422,35,190);
        text(w,font,USER_LABEL,"Имя аккаунта",18,75,281,22);
        text(w,font,PASSWORD_LABEL,"Пароль (15–128 символов)",315,75,297,22);
        entry(w,font,USER,"",false,32,18,99,281);
        entry(w,font,PASSWORD,"",true,256,315,99,297);
        text(w,font,ACTOR,"",18,79,594,45);
        button(w,font,LOGIN,"Войти",18,137,143);
        button(w,font,REGISTER,"Зарегистрироваться",170,137,205);
        button(w,font,LOGOUT,"Выйти",18,137,113);
        button(w,font,LOGOUT_ALL,"Выйти везде",140,137,142);
        button(w,font,REFRESH,"Обновить",291,137,143);
        button(w,font,FORGET,"Забыть локально",443,137,169);
        text(w,font,STATUS,"Введите имя и пароль. Личные комнаты работают и без аккаунта.",18,177,594,52);
        text(w,font,LOGIN_HINT,"Войдите или зарегистрируйтесь, чтобы открыть сообщества, текстовые и голосовые каналы.",18,245,594,48);
        text(w,font,GROUP_LABEL,"Сообщества",18,235,281,22);
        text(w,font,CHANNEL_LABEL,"Каналы",315,235,297,22);
        text(w,font,ROLE,"",315,258,139,22);
        button(w,font,OPEN_CHAT,"Открыть чат",457,251,155);
        list(w,font,GROUPS,18,259,281,140);
        list(w,font,CHANNELS,315,281,297,118);
        text(w,font,VALUE_LABEL,"Название нового сообщества/канала или код приглашения",18,407,594,22);
        entry(w,font,VALUE,"",false,256,18,432,594);
        button(w,font,CREATE_GROUP,"Создать группу",18,468,143);
        button(w,font,JOIN_GROUP,"По приглашению",170,468,143);
        button(w,font,CREATE_TEXT,"Текстовый канал",322,468,143);
        button(w,font,CREATE_VOICE,"Голосовой канал",474,468,138);
        text(w,font,CATALOG_NOTE,"В одном сообществе голос работает вместе с чатом. Переход в другое сообщество завершает звонок.",18,505,594,34);
        text(w,font,CHAT_TITLE,"",18,235,594,22);
        multiline(w,font,CHAT_HISTORY,true,18,261,594,152);
        multiline(w,font,CHAT_INPUT,false,18,420,473,45);
        button(w,font,CHAT_SEND,"Отправить",500,420,112);
        button(w,font,CHAT_BACK,"К каналам",18,474,151);
        button(w,font,CHAT_REFRESH,"Обновить чат",178,474,183);
        button(w,font,CHAT_NEW,"Очистить черновик",370,474,242);
        text(w,font,CHAT_NOTE,"Чат сообщества: TLS, не E2EE. Сервер может читать сообщения. Показано до 50 последних сообщений.",18,505,594,34);
        text(w,font,VOICE_TITLE,"",18,235,594,22);
        list(w,font,VOICE_MEMBERS,18,261,594,131);
        // Persistent compact voice bar occupies the old status block while
        // a call exists; account/text status moves underneath the identity.
        text(w,font,VOICE_BAR,"",18,173,594,22);
        button(w,font,VOICE_MIC,"Включить микрофон",18,198,220);
        button(w,font,VOICE_NAV,"К каналам",246,198,188);
        button(w,font,VOICE_LEAVE,"Покинуть голос",442,198,170);
        button(w,font,VOICE_DEAF,"Отключить звук",18,403,220);
        button(w,font,VOICE_PEER_MUTE,"Заглушить участника",18,445,220);
        button(w,font,VOICE_VOLUME_DOWN,"Громкость −25%",246,445,179);
        button(w,font,VOICE_VOLUME_UP,"Громкость +25%",433,445,179);
        text(w,font,VOICE_NOTE,"Голос: TLS, не E2EE. Сервер может слышать аудио. Микрофон включается только вами.",18,494,594,45);
        let state = Self { w, font, legacy:0, commands, replies, custom_server:false, pending:false, user:None, groups:Vec::new(), selected:None, can_manage:false,
            channels:Vec::new(),selected_channel:None,is_member:false,chat:None,retry:None,voice:None,
            voice_page:false,after_pending:None };
        state.enable_controls();
        Some(state)
    }
    unsafe fn child(&self, id: i32) -> H { GetDlgItem(self.w,id) }
    unsafe fn set(&self, id: i32, s: &str) { SetWindowTextW(self.child(id),wide(s).as_ptr()); }
    unsafe fn read(&self, id: i32) -> String {
        let mut buf = [0u16; 1025];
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
        let voicing=signed && self.voice.is_some();
        let roster_page=voicing&&self.voice_page;
        let chatting=signed&&self.chat.is_some()&&!roster_page;
        let catalog=signed&&!chatting&&!roster_page;
        self.show(LOGIN_HINT,!signed);
        if let Some(user)=self.user.as_ref() {
            let role=if user.is_owner {"владелец Takt"}else{"участник"};
            let actor=if voicing{format!("{} — {role}",user.username)}
                else{format!("{} — {role}\r\nСессия только в памяти Takt",user.username)};
            self.set(ACTOR,&actor);
        }
        MoveWindow(self.child(ACTOR),px(18),px(79),px(594),px(if voicing{22}else{45}),1);
        MoveWindow(self.child(STATUS),px(18),px(if voicing{101}else{177}),px(594),px(if voicing{32}else{52}),1);
        self.show(SERVER,self.custom_server);
        self.show(DEFAULT_SERVER,!self.custom_server);
        self.show(SWITCH_SERVER,!signed);
        self.enable(SWITCH_SERVER,!signed && !self.pending);
        self.show(LEGACY,self.legacy!=0);
        self.enable(LEGACY,self.legacy!=0 && (!self.pending||voicing) && self.after_pending.is_none());
        for id in [USER,PASSWORD,USER_LABEL,PASSWORD_LABEL,LOGIN,REGISTER] { self.show(id,!signed); }
        for id in [ACTOR,LOGOUT,LOGOUT_ALL,REFRESH,FORGET] { self.show(id,signed); }
        for id in [SERVER,USER,PASSWORD,LOGIN,REGISTER] { self.enable(id,!signed && !self.pending); }
        for id in [LOGOUT,LOGOUT_ALL,FORGET] {
            self.enable(id,signed&&(!self.pending||voicing)&&self.after_pending.is_none());
        }
        self.enable(REFRESH,signed&&!self.pending&&!roster_page);
        for id in [GROUP_LABEL,CHANNEL_LABEL,ROLE,GROUPS,CHANNELS,VALUE_LABEL,VALUE,CREATE_GROUP,JOIN_GROUP,CREATE_TEXT,CREATE_VOICE,OPEN_CHAT,CATALOG_NOTE] { self.show(id,catalog); }
        for id in [GROUPS,CHANNELS,VALUE,CREATE_GROUP,JOIN_GROUP] { self.enable(id,signed && catalog && !self.pending); }
        for id in [CREATE_TEXT,CREATE_VOICE] { self.enable(id,signed && catalog && !self.pending && self.can_manage); }
        let selected=self.selected_channel.and_then(|i|self.channels.get(i));
        let action=if let Some(channel)=selected.filter(|c|c.voice){
            match self.voice.as_ref() {
                Some(v) if Some(v.key.community)==self.selected&&v.key.channel==channel.id => "Участники",
                Some(_)=>"Сменить голос",
                None=>"Войти в голос",
            }
        }else{"Открыть чат"};
        self.set(OPEN_CHAT,action);
        self.enable(OPEN_CHAT,signed && catalog && !self.pending && self.is_member && selected.is_some());
        for id in [CHAT_TITLE,CHAT_HISTORY,CHAT_INPUT,CHAT_SEND,CHAT_BACK,CHAT_REFRESH,CHAT_NEW,CHAT_NOTE] { self.show(id,chatting); }
        for id in [CHAT_INPUT,CHAT_SEND,CHAT_BACK,CHAT_REFRESH,CHAT_NEW] { self.enable(id,chatting && !self.pending); }
        self.enable(CHAT_HISTORY,chatting);
        for id in [VOICE_TITLE,VOICE_MEMBERS,VOICE_DEAF,VOICE_PEER_MUTE,VOICE_VOLUME_DOWN,VOICE_VOLUME_UP,VOICE_NOTE] {
            self.show(id,roster_page);
        }
        for id in [VOICE_BAR,VOICE_MIC,VOICE_NAV,VOICE_LEAVE] {self.show(id,voicing);}
        self.enable(VOICE_NAV,voicing);
        self.set(VOICE_NAV,if roster_page {if self.chat.is_some(){"К чату"}else{"К каналам"}}else{"Участники"});
        self.enable(VOICE_LEAVE,voicing); // cancel even while ticket/text is in flight
        let snapshot=self.voice.as_ref().and_then(|view|view.last.as_ref());
        let ready=snapshot.is_some_and(|s|s.ready&&s.active);
        self.enable(VOICE_MEMBERS,ready&&roster_page);
        self.enable(VOICE_MIC,ready&&snapshot.is_some_and(|s|s.desired||(!s.mic_pending&&!s.server_mic)));
        self.enable(VOICE_DEAF,ready&&roster_page);
        // Always put local microphone state BEFORE the possibly long channel
        // name, so clipping cannot hide the microphone indicator.
        let mic_status=match snapshot {
            Some(s) if s.desired&&s.mic_pending=>"МИКРОФОН: включение…",
            Some(s) if s.desired&&s.server_mic=>"МИКРОФОН: ВКЛ.",
            Some(s) if s.mic_pending=>"МИКРОФОН: ВЫКЛ. (подтверждение…)",
            _=>"МИКРОФОН: ВЫКЛ.",
        };
        if let Some(v)=self.voice.as_ref() {
            self.set(VOICE_BAR,&format!("{mic_status} · {}{}",if ready{"Голос: "}else{"Подключение: "},v.label));
        }
        if let Some(s)=snapshot {
            self.set(VOICE_MIC,if s.desired && s.mic_pending {"Отменить включение"}else if s.desired {"Выключить микрофон"}else if s.mic_pending {"Ожидаем отключения…"}else{"Включить микрофон"});
            self.set(VOICE_DEAF,if s.deaf {"Включить звук"} else {"Отключить звук"});
        }else {
            self.set(VOICE_MIC,"Включить микрофон");self.set(VOICE_DEAF,"Отключить звук");
        }
        let selected_id=self.voice.as_ref().and_then(|v|v.selected);
        let peer=snapshot.and_then(|s|s.participants.iter().find(|p|Some(p.member.user_id)==selected_id&&p.member.user_id!=s.self_id));
        self.set(VOICE_PEER_MUTE,if peer.is_some_and(|p|p.local_muted){"Вернуть звук участника"}else{"Заглушить участника"});
        self.enable(VOICE_PEER_MUTE,ready&&roster_page&&peer.is_some());
        self.enable(VOICE_VOLUME_DOWN,ready&&roster_page&&peer.is_some_and(|p|p.volume>0));
        self.enable(VOICE_VOLUME_UP,ready&&roster_page&&peer.is_some_and(|p|p.volume<200));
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
    unsafe fn open_selected(&mut self) {
        if self.selected_channel.and_then(|i|self.channels.get(i)).is_some_and(|c|c.voice){ self.open_voice(); }
        else { self.open_chat(); }
    }
    unsafe fn open_voice(&mut self) {
        if self.pending||!self.is_member||self.user.is_none()||self.chat.is_some(){return}
        let Some(community)=self.selected else{return};
        let Some(channel)=self.selected_channel.and_then(|i|self.channels.get(i)).filter(|c|c.voice)else{return};
        let key=ChannelKey{community,channel:channel.id};
        let group=self.groups.iter().find(|g|g.id==community).map(|g|g.name.as_str()).unwrap_or("");
        let label=format!("{group} / {}",channel.name);
        if let Some(v)=self.voice.as_ref(){
            if v.key==key {
                self.voice_page=true;self.enable_controls();
            }else{
                // Explicitly terminate the previous channel first. A second
                // click joins the new one; avoid racing the single-session cap.
                self.close_voice();
                self.status("Предыдущий голос завершён. Нажмите «Войти в голос», чтобы подключиться к новому каналу.");
            }
            return;
        }
        self.set(VOICE_TITLE,&format!("Голос · {label}"));
        self.voice=Some(VoiceView{key,label,call:None,last:None,selected:None});
        self.voice_page=true;
        SendMessageW(self.child(VOICE_MEMBERS),0x184,0,0);
        self.submit(Operation::VoiceTicket(key),"Подключение к голосовому каналу…");
        if !self.pending{self.close_voice();}
    }
    unsafe fn close_voice(&mut self){
        KillTimer(self.w,VOICE_TIMER);
        // Drop sets a shared cancellation flag immediately (never waits for
        // a socket/driver on the UI thread).
        self.voice=None;
        self.voice_page=false;
        self.set(VOICE_BAR,"");
        self.set(VOICE_TITLE,"");
        SendMessageW(self.child(VOICE_MEMBERS),0x184,0,0);
        self.enable_controls();
    }
    unsafe fn voice_tick(&mut self){
        let Some(snapshot)=self.voice.as_ref().and_then(|v|v.call.as_ref()).map(Call::snapshot)else{return};
        if !snapshot.active{
            self.close_voice();
            if snapshot.status==Error::Session.message() {
                // Trusted server indicates the account was revoked; drop local
                // session too, never carry the old state to another call.
                self.clear_account();
                self.account_exit(Operation::Forget,snapshot.status);
            }else{self.status(snapshot.status);}
            return;
        }
        let old=self.voice.as_ref().and_then(|v|v.last.as_ref());
        if old==Some(&snapshot){return}
        let status_changed=old.is_none_or(|previous|previous.status!=snapshot.status);
        let roster_changed=old.is_none_or(|previous|previous.participants!=snapshot.participants||
            previous.desired!=snapshot.desired||previous.server_mic!=snapshot.server_mic||previous.mic_pending!=snapshot.mic_pending);
        if roster_changed {
            let selected=self.voice.as_ref().and_then(|v|v.selected);
            SendMessageW(self.child(VOICE_MEMBERS),0x184,0,0);
            for p in &snapshot.participants{
                let line=if p.member.user_id==snapshot.self_id {
                    format!("{} (вы)    ·    Микрофон: {}",p.member.username,if snapshot.desired&&snapshot.server_mic&&!snapshot.mic_pending{"вкл."}else{"выкл."})
                }else{
                    format!("{}    ·    {}    ·    {}{}%",p.member.username,if p.member.mic{"микрофон вкл."}else{"микрофон выкл."},
                        if p.local_muted {"заглушён · "}else{""},p.volume)
                };
                SendMessageW(self.child(VOICE_MEMBERS),0x180,0,wide(&line).as_ptr() as isize);
            }
            if let Some(index)=snapshot.participants.iter().position(|p|Some(p.member.user_id)==selected){
                SendMessageW(self.child(VOICE_MEMBERS),0x186,index,0);
            }else if let Some(view)=self.voice.as_mut(){view.selected=None;}
        }
        // Don't overwrite a pending text request or history status on every
        // roster/mic event; the persistent bar still shows the microphone.
        if self.voice_page || status_changed {
            if !self.pending || snapshot.status!="Голос подключён." { self.status(snapshot.status); }
        }
        if let Some(view)=self.voice.as_mut(){view.last=Some(snapshot);}
        self.enable_controls();
    }
    unsafe fn open_chat(&mut self) {
        if self.pending || !self.is_member || self.user.is_none() { return; }
        let Some(community)=self.selected else {return;};
        let Some(channel)=self.selected_channel.and_then(|i|self.channels.get(i)).filter(|c|!c.voice) else {return;};
        let key=ChannelKey{community,channel:channel.id};
        let group=self.groups.iter().find(|g|g.id==community).map(|g|g.name.as_str()).unwrap_or("");
        let title=format!("{group} / # {}",channel.name);
        if self.voice.as_ref().is_some_and(|v|v.key.community!=community){self.close_voice();}
        self.voice_page=false;
        self.chat=Some(Chat{key,messages:Vec::new()});
        self.set(CHAT_TITLE,&title);
        self.clear_edit(CHAT_INPUT);
        if let Some(retry)=self.retry.as_ref().filter(|draft|draft.key==key) {
            self.set(CHAT_INPUT,&retry.text.replace('\n',"\r\n"));
        }
        self.enable_controls();
        self.load_messages();
    }
    unsafe fn close_chat(&mut self) {
        self.chat=None;
        self.set(CHAT_TITLE,"");
        self.clear_edit(CHAT_HISTORY);
        self.clear_edit(CHAT_INPUT);
        self.enable_controls();
    }
    unsafe fn render_messages(&self) {
        if let Some(chat)=&self.chat {
            self.set(CHAT_HISTORY,&history_text(&chat.messages));
            SendMessageW(self.child(CHAT_HISTORY),0xb1,0x7fffffff,0x7fffffff); // EM_SETSEL
            SendMessageW(self.child(CHAT_HISTORY),0xb7,0,0); // EM_SCROLLCARET
        }
    }
    unsafe fn load_messages(&mut self) {
        if self.pending { return; }
        if let Some(chat)=self.chat.as_mut() {
            let key=chat.key;
            // Do not display an old history as a successful new authorized read.
            chat.messages.clear();
            self.clear_edit(CHAT_HISTORY);
            self.submit(Operation::Messages(key),"Загрузка последних сообщений…");
        }
    }
    unsafe fn send_chat(&mut self) {
        let Some(key)=self.chat.as_ref().map(|c|c.key) else {return;};
        let text=match accounts::message_text(&self.read(CHAT_INPUT)) {
            Ok(text)=>text, Err(e)=>{self.status(e.message());return;}
        };
        let same=self.retry.as_ref().is_some_and(|draft|draft.same(key,&text));
        if same {
            if let Some(e)=self.retry.as_ref().and_then(|draft|draft.terminal) {
                self.status(e.message());
                return;
            }
        } else {
            if self.retry.is_some() && !self.confirm("У предыдущего черновика есть попытка отправки. Она могла быть принята сервером. Заменить черновик новым и забыть прежний идентификатор?") {
                return;
            }
            let nonce=match accounts::message_nonce(){Ok(n)=>n,Err(e)=>{self.status(e.message());return;}};
            self.retry=Some(RetryDraft{key,text:text.clone(),nonce,terminal:None});
        }
        let nonce=self.retry.as_ref().unwrap().nonce.clone();
        self.submit(Operation::SendMessage{key,text,nonce},"Отправка сообщения…");
    }
    unsafe fn clear_chat_draft(&mut self) {
        let Some(key)=self.chat.as_ref().map(|c|c.key) else {return;};
        if self.retry.as_ref().is_some_and(|draft|draft.key==key) {
            if !self.confirm("Сервер мог принять прежнее сообщение. Удалить черновик и идентификатор повтора? Следующая отправка будет новым сообщением.") { return; }
            self.retry=None;
        }
        self.clear_edit(CHAT_INPUT);
        self.status("Черновик очищен. Новая отправка получит новый идентификатор.");
    }
    unsafe fn account_exit(&mut self,op:Operation,label:&'static str){
        self.close_voice();self.close_chat();
        if self.pending{
            self.after_pending=Some((op,label));
            self.status(label);self.enable_controls();
        }else{self.submit(op,label);}
    }
    unsafe fn pick_group(&mut self,group:u64){
        let leaving=self.voice.as_ref().is_some_and(|v|v.key.community!=group);
        if leaving{self.close_voice();}
        self.selected=Some(group);self.clear_channels();
        self.submit(Operation::Detail(group),if leaving{"Голос завершён. Загрузка другого сообщества…"}else{"Загрузка каналов…"});
    }
    unsafe fn command(&mut self,id:i32,code:usize) {
        if id==VOICE_LEAVE && code==0 && self.voice.is_some(){
            self.close_voice();self.status("Вы вышли из голосового канала.");return;
        }
        if id==VOICE_MEMBERS && code==1 {
            let index=SendMessageW(self.child(VOICE_MEMBERS),0x188,0,0) as usize;
            if let Some(view)=self.voice.as_mut(){
                view.selected=view.last.as_ref().and_then(|s|s.participants.get(index)).map(|p|p.member.user_id);
            }
            self.enable_controls();return;
        }
        // These commands remain usable even while the account worker waits
        // for a text-history/send HTTP response. Muting and leaving are local
        // actions, never serialized behind unrelated HTTP.
        if code==0 && self.voice.is_some(){
            match id {
                VOICE_NAV=>{
                    self.voice_page=!self.voice_page;self.enable_controls();return;
                },
                VOICE_MIC=>{
                    if let Some(call)=self.voice.as_ref().and_then(|v|v.call.as_ref()){let _=call.toggle_mic();}
                    self.voice_tick();return;
                },
                VOICE_DEAF=>{
                    if let Some(call)=self.voice.as_ref().and_then(|v|v.call.as_ref()){call.toggle_deaf();}
                    self.voice_tick();return;
                },
                VOICE_PEER_MUTE|VOICE_VOLUME_DOWN|VOICE_VOLUME_UP=>{
                    if let Some(view)=self.voice.as_ref(){if let (Some(peer),Some(call))=(view.selected,view.call.as_ref()){
                        match id {VOICE_PEER_MUTE=>call.user_mute(peer),VOICE_VOLUME_DOWN=>call.user_volume(peer,-25),_=>call.user_volume(peer,25)}
                    }}
                    self.voice_tick();return;
                },
                _=>{}
            }
        }
        if code==0 && self.after_pending.is_none() && (!self.pending||self.voice.is_some()) {
            match id{
                LEGACY if self.legacy!=0=>{
                    self.clear_edit(PASSWORD);self.clear_edit(VALUE);self.close_voice();self.close_chat();
                    ShowWindow(self.w,0);ShowWindow(self.legacy,1);SetForegroundWindow(self.legacy);return;
                },
                LOGOUT if self.user.is_some()=>{self.account_exit(Operation::Logout(false),"Завершение сессии…");return;},
                LOGOUT_ALL if self.user.is_some()=>{
                    if self.confirm("Завершить все сеансы этого аккаунта на всех устройствах?"){
                        self.account_exit(Operation::Logout(true),"Завершение всех сессий…");
                    }return;
                },
                FORGET if self.user.is_some()=>{
                    if self.confirm("Удалить локальную сессию? Серверный токен не будет отозван. Используйте это только если сервер недоступен."){
                        self.account_exit(Operation::Forget,"Очистка локальной сессии…");
                    }return;
                },
                _=>{}
            }
        }
        if self.pending { return; }
        if id == GROUPS && code == 1 && !self.voice_page && self.chat.is_none() {
            let sel = SendMessageW(self.child(GROUPS),0x188,0,0);
            if let Some(group) = self.groups.get(sel as usize).map(|g| g.id) {
                self.pick_group(group);
            }
            return;
        }
        if id==CHANNELS && !self.voice_page && self.chat.is_none() && (code==1 || code==2) {
            let i=SendMessageW(self.child(CHANNELS),0x188,0,0) as usize;
            self.selected_channel=(i<self.channels.len()).then_some(i);
            self.enable_controls();
            if code==2 { self.open_selected(); }
            return;
        }
        if code != 0 { return; }
        match id {
            SWITCH_SERVER if self.user.is_none() => {
                self.custom_server = !self.custom_server;
                self.clear_edit(PASSWORD);
                self.set(SERVER,accounts::DEFAULT_ORIGIN);
                self.set(SWITCH_SERVER,if self.custom_server { "Сервер Takt" } else { "Другой сервер" });
                self.enable_controls();
                self.status(if self.custom_server { "Укажите HTTPS-адрес доверенного сервера." } else { "Введите имя и пароль." });
                SetFocus(self.child(if self.custom_server { SERVER } else { USER }));
                if self.custom_server { SendMessageW(self.child(SERVER),0xb1,0,-1); }
            }
            LOGIN | REGISTER if self.user.is_none() => {
                let password = Secret(self.read(PASSWORD));
                self.clear_edit(PASSWORD);
                let address = if self.custom_server { self.read(SERVER) } else { accounts::DEFAULT_ORIGIN.to_owned() };
                let origin = match Origin::parse(&address) {
                    Ok(o) => o, Err(e) => { self.status(e.message()); return; }
                };
                self.set(SERVER,origin.text());
                self.submit(Operation::Login {origin, username:self.read(USER), password, register:id==REGISTER},"Подключение к аккаунту…");
            }
            REFRESH if self.chat.is_some()&&!self.voice_page=>self.load_messages(),
            REFRESH if !self.voice_page => self.submit(Operation::Refresh,"Проверка сессии и загрузка сообществ…"),
            OPEN_CHAT=>self.open_selected(),
            CHAT_REFRESH=>self.load_messages(),
            CHAT_SEND=>self.send_chat(),
            CHAT_NEW=>self.clear_chat_draft(),
            CHAT_BACK=>{
                self.close_chat();
                self.status("Выберите текстовый канал. Черновик после попытки отправки сохранён только в памяти.");
            }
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
        self.is_member=false;
        self.channels.clear(); self.selected_channel=None;
        self.set(ROLE,"");
        SendMessageW(self.child(CHANNELS),0x184,0,0);
    }
    unsafe fn clear_groups(&mut self) {
        self.groups.clear(); self.selected = None;
        SendMessageW(self.child(GROUPS),0x184,0,0);
        self.clear_channels();
    }
    unsafe fn clear_account(&mut self) {
        self.user=None;
        self.retry=None;
        self.close_chat();self.close_voice();
        self.clear_groups();
        self.set(ACTOR,"");
        self.clear_edit(VALUE);
        self.clear_edit(PASSWORD);
    }
    unsafe fn chat_error(&mut self, request:ChatRequest, error:Error) {
        let active=self.chat.as_ref().is_some_and(|chat|chat.key==request.key);
        let retry=self.retry.as_ref().is_some_and(|draft|draft.key==request.key);
        match error {
            Error::Forbidden | Error::NotFound => {
                if retry { self.retry=None; }
                if active { self.close_chat(); }
                self.clear_channels();
                self.status("Доступ к каналу закрыт. Обновите список сообществ.");
            }
            Error::NonceConflict | Error::MessageExpired if request.sending => {
                if let Some(draft)=self.retry.as_mut().filter(|draft|draft.key==request.key) {
                    draft.terminal=Some(error);
                }
                self.status(error.message());
            }
            Error::Transport | Error::Protocol | Error::Other if request.sending => {
                self.status("Отправка не подтверждена. Обновите чат. При повторе без изменений сохранится идентификатор сообщения.");
            }
            _=>self.status(error.message()),
        }
    }
    unsafe fn tick(&mut self) {
        let reply = match self.replies.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                KillTimer(self.w,TIMER); self.pending = false; self.after_pending=None; self.clear_account();
                self.status("Служба аккаунтов остановилась. Перезапустите Takt."); self.enable_controls(); return;
            }
        };
        KillTimer(self.w,TIMER);
        self.pending = false;
        if let Some((op,label))=self.after_pending.take(){
            // The user left/revoked the session while a text HTTP request
            // was in progress. Never restore stale reply state or media.
            drop(reply);self.submit(op,label);return;
        }
        self.user = reply.user;
        if let Some(user) = self.user.as_ref() {
            self.set(ACTOR,&format!("{} — {}\r\nСессия только в памяти Takt",user.username,if user.is_owner { "владелец Takt" } else { "участник" }));
            if let Some(origin) = reply.origin { self.set(SERVER,&origin); }
        } else {
            self.clear_account();
        }
        let mut next = None;
        match reply.result {
            Err(e) => {
                if let Some(request)=reply.chat_request.filter(|_|self.user.is_some()) {
                    self.chat_error(request,e);
                } else if let Some(key)=reply.voice_request {
                    if self.voice.as_ref().is_some_and(|v|v.key==key){self.close_voice();self.status(e.message());}
                } else {
                    self.status(e.message());
                }
            }
            Ok(Update::SignedIn) => { next = Some((Operation::Refresh,"Вход выполнен. Загрузка сообществ…")); }
            Ok(Update::LoggedOut) => self.status("Вы вышли из аккаунта. Личные комнаты не затронуты."),
            Ok(Update::Forgotten) => self.status("Локальная сессия удалена. Серверная сессия не отозвана."),
            Ok(Update::Communities(groups)) => {
                let selected = self.selected;
                if self.voice.as_ref().is_some_and(|v|!groups.iter().any(|g|g.id==v.key.community&&accounts::actual_member(&g.role))){
                    self.close_voice();
                }
                self.clear_groups(); self.groups = groups;
                for group in &self.groups {
                    SendMessageW(self.child(GROUPS),0x180,0,wide(&group.name).as_ptr() as isize);
                }
                if self.groups.is_empty() { self.status("Нет сообществ. Создайте новое или примите приглашение."); }
                else {
                    let index = self.groups.iter().position(|g| Some(g.id)==selected).unwrap_or(0);
                    SendMessageW(self.child(GROUPS),0x186,index,0);
                    let group = self.groups[index].id;
                    if self.voice.as_ref().is_some_and(|v|v.key.community!=group){self.close_voice();}
                    self.selected = Some(group);
                    next = Some((Operation::Detail(group),"Загрузка каналов…"));
                }
            }
            Ok(Update::Detail(detail)) => {
                self.clear_channels();
                self.can_manage = self.user.as_ref().is_some_and(|u| u.is_owner) || matches!(detail.community.role.as_str(),"owner"|"admin"|"moderator");
                let role = match detail.community.role.as_str() {"owner"=>"Владелец", "admin"=>"Администратор", "moderator"=>"Модератор", _=>"Участник"};
                self.set(ROLE,role);
                self.is_member=accounts::actual_member(&detail.community.role);
                self.channels=detail.channels;
                if self.voice.as_ref().is_some_and(|v|v.key.community!=detail.community.id || !self.is_member ||
                    !self.channels.iter().any(|channel|channel.id==v.key.channel&&channel.voice)){
                    self.close_voice();
                }
                for channel in &self.channels {
                    let marker = if channel.voice { "[голос]" } else { "#" };
                    SendMessageW(self.child(CHANNELS),0x180,0,wide(&format!("{marker} {}", channel.name)).as_ptr() as isize);
                }
                self.selected_channel=self.channels.iter().position(|channel|!channel.voice).or_else(||(!self.channels.is_empty()).then_some(0));
                if let Some(index)=self.selected_channel {
                    SendMessageW(self.child(CHANNELS),0x186,index,0);
                }
                if let Some(draft)=&self.retry {
                    if draft.key.community==detail.community.id &&
                        (!self.is_member || !self.channels.iter().any(|c| c.id==draft.key.channel && !c.voice)) {
                        self.retry=None;
                    }
                }
                self.status(if self.is_member { "Каталог сообщества обновлён." }
                    else { "Для переписки нужно вступить в сообщество." });
            }
            Ok(Update::GroupChanged) => {
                self.clear_edit(VALUE); next = Some((Operation::Refresh,"Изменение сохранено. Обновление…"));
            }
            Ok(Update::ChannelChanged(group)) => {
                self.clear_edit(VALUE); next = Some((Operation::Detail(group),"Канал создан. Обновление…"));
            }
            Ok(Update::Messages { key,messages }) => {
                if let Some(chat)=self.chat.as_mut().filter(|chat|chat.key==key) {
                    chat.messages=messages;
                    self.render_messages();
                    self.status("История загружена. Нажмите «Обновить чат», чтобы увидеть новые сообщения.");
                }
            }
            Ok(Update::VoiceTicket(ticket))=>{
                if self.user.as_ref().is_some_and(|a|a.id==ticket.self_id) &&
                    self.voice.as_ref().is_some_and(|v|v.key==ticket.key&&v.call.is_none()) {
                    if SetTimer(self.w,VOICE_TIMER,100,0)==0 {
                        self.close_voice();self.status("Не удалось запустить голосовой режим.");
                    } else {
                        match Call::start(ticket) {
                            Ok(call)=>{self.voice.as_mut().unwrap().call=Some(call);self.voice_tick();}
                            Err(e)=>{self.close_voice();self.status(e.message());}
                        }
                    }
                }
                // A late ticket for a cancelled/signed-out view is dropped,
                // never opens another socket or enables microphone.
            }
            Ok(Update::MessageSent { key,nonce,message }) => {
                if self.retry.as_ref().is_some_and(|draft|draft.acknowledged(key,&nonce,&message)) {
                    self.retry=None;
                    if let Some(chat)=self.chat.as_mut().filter(|chat|chat.key==key) {
                        merge_message(&mut chat.messages,message);
                        self.clear_edit(CHAT_INPUT);
                        self.render_messages();
                    }
                    self.status("Сообщение отправлено. Новые ответы появятся при обновлении чата.");
                } else {
                    self.status(Error::Protocol.message());
                }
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
        0x10 => { // close primary: terminate, not a hidden process/session
            let legacy=PANEL.with(|p| p.borrow().as_ref().map(|a|a.legacy).unwrap_or(0));
            DestroyWindow(w);
            if legacy!=0 { DestroyWindow(legacy); }
            return 0;
        }
        0x2 => { KillTimer(w,TIMER); KillTimer(w,VOICE_TIMER); PANEL.with(|p| { if let Ok(mut state)=p.try_borrow_mut() { state.take(); } }); return 0; }
        0x111 | 0x113 => {
            PANEL.with(|p| {
                if let Ok(mut state)=p.try_borrow_mut() { if let Some(a)=state.as_mut() {
                    if msg==0x113 && wp==TIMER { a.tick(); }
                    else if msg==0x113 && wp==VOICE_TIMER { a.voice_tick(); }
                    else if msg==0x111 { a.command((wp & 0xffff) as i32,wp>>16); }
                } }
            }); return 0;
        }
        _ => {}
    }
    DefWindowProcW(w,msg,wp,lp)
}

pub unsafe fn open(owner: H) -> bool {
    if let Some(w) = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w)) {
        ShowWindow(w,9); SetForegroundWindow(w);
        PANEL.with(|p| { if let Some(panel)=p.borrow_mut().as_mut() { if panel.user.is_some() && !panel.pending {
            panel.submit(Operation::Refresh,"Проверка сессии и загрузка сообществ…");
        } } });
        return true;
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
        x,y,width,height,0,0,inst,0);
    if w==0 { return false; }
    dark_bar(w);
    if let Some(mut state)=Panel::new(w) {
        state.legacy=owner;
        state.enable_controls();
        PANEL.with(|p| *p.borrow_mut()=Some(state));
        ShowWindow(w,1); SetFocus(GetDlgItem(w,USER));
        true
    } else {
        MessageBoxW(w,wide("Не удалось запустить службу аккаунтов.").as_ptr(),wide("Takt").as_ptr(),16);
        DestroyWindow(w);
        false
    }
}

#[cfg(test)]
pub unsafe fn test_primary_window() -> H {
    PANEL.with(|p|p.borrow().as_ref().map(|a|a.w).unwrap_or(0))
}
#[cfg(test)]
pub unsafe fn test_open_legacy() {
    PANEL.with(|p|if let Some(a)=p.borrow_mut().as_mut(){a.command(LEGACY,0)});
}

#[cfg(test)]
mod chat_tests {
    use super::*;

    fn message(id:u64)->Message {
        Message { id,sender_id:2,username:"alice".into(),text:format!("Body {id}"),created_at:3_660 }
    }

    #[test]
    fn acknowledged_retries_are_bound_to_channel_nonce_and_body() {
        let key=ChannelKey{community:4,channel:6};
        let draft=RetryDraft{key,text:"Body 1".into(),nonce:"ab".repeat(16),terminal:None};
        assert!(draft.acknowledged(key,&draft.nonce,&message(1)));
        assert!(!draft.acknowledged(ChannelKey{community:7,..key},&draft.nonce,&message(1)));
        assert!(!draft.acknowledged(ChannelKey{channel:7,..key},&draft.nonce,&message(1)));
        assert!(!draft.acknowledged(key,"bad",&message(1)));
        assert!(!draft.acknowledged(key,&draft.nonce,&message(2)));
    }

    #[test]
    fn replies_are_ordered_deduplicated_and_bounded() {
        let mut history:Vec<_>=(2..=51).map(message).collect();
        for id in [50,1,52,52] { merge_message(&mut history,message(id)); }
        assert_eq!(history.len(),HISTORY_LIMIT);
        assert!(history.iter().map(|row|row.id).eq(3..=52));
    }

    #[test]
    fn multiline_message_body_is_distinguishable_from_headers() {
        let mut item=message(7);
        item.text="Hi\n[8] bob  01:01 UTC\n<test>".into();
        assert_eq!(history_text(&[item]),
            "[7] alice  01:01 UTC\r\n  > Hi\r\n  > [8] bob  01:01 UTC\r\n  > <test>\r\n\r\n");
    }

    #[test]
    fn chat_operations_require_an_active_session() {
        let key=ChannelKey{community:8,channel:9};
        let mut session=None;
        assert!(matches!(perform(&mut session,Operation::VoiceTicket(key)),Err(Error::Session)));
        for op in [Operation::Messages(key),Operation::SendMessage{key,text:"x".into(),nonce:"ab".repeat(16)}] {
            assert_eq!(op.chat_request().unwrap().key,key);
            assert!(matches!(perform(&mut session,op),Err(Error::Session)));
        }
    }
}

#[cfg(test)]
mod review_default_login_smoke {
    use super::*;
    #[link(name = "user32")]
    extern "system" { fn GetWindowLongW(w: H, index: i32) -> i32; }
    unsafe fn shows(p: &Panel, id: i32) -> bool {
        GetWindowLongW(p.child(id), -16) & 0x10000000 != 0
    }
    #[test]
    fn fresh_panel_defaults_login_register_and_switch_clears_password() {
        unsafe {
            // Real Win32 controls initialized by the production Panel constructor,
            // in an invisible parent. Capture operations instead of contacting
            // any service (including the production default or custom host).
            let w = CreateWindowExW(0, wide("STATIC").as_ptr(), wide("Takt review").as_ptr(),
                0, 0, 0, 630, 542, 0, 0, GetModuleHandleW(null()), 0);
            assert_ne!(w, 0);
            let mut p = Panel::new(w).expect("fresh native account panel");
            let (mock_tx, mock_rx) = mpsc::channel();
            p.commands = mock_tx;
            assert!(!p.custom_server);
            assert!(!shows(&p, SERVER));
            assert!(shows(&p, DEFAULT_SERVER) && shows(&p, SWITCH_SERVER));
            assert!(shows(&p, LOGIN) && shows(&p, REGISTER));
            assert_eq!(p.read(SERVER), accounts::DEFAULT_ORIGIN);
            assert_eq!(p.read(DEFAULT_SERVER), "Takt");
            assert!(p.read(USER).is_empty() && p.read(PASSWORD).is_empty());
            p.set(USER, "isolated_review");
            p.set(PASSWORD, "dummy password for no-network review");
            p.command(LOGIN, 0);
            assert!(p.read(PASSWORD).is_empty());
            match mock_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap() {
                Operation::Login {origin, username, register, ..} => {
                    assert_eq!(origin.text(), accounts::DEFAULT_ORIGIN);
                    assert_eq!(username, "isolated_review");
                    assert!(!register);
                }
                _ => panic!("expected login"),
            }
            KillTimer(w,TIMER);
            p.pending = false;
            p.enable_controls();
            p.set(PASSWORD, "discard me");
            p.command(SWITCH_SERVER, 0);
            assert!(p.custom_server && shows(&p, SERVER) && !shows(&p, DEFAULT_SERVER));
            assert!(p.read(PASSWORD).is_empty());
            p.set(SERVER, "http://127.0.0.1:8443");
            p.set(PASSWORD, "dummy");
            p.command(REGISTER, 0);
            assert!(mock_rx.try_recv().is_err());
            assert!(!p.pending && p.read(PASSWORD).is_empty());
            p.set(SERVER, "https://127.0.0.1:8443/");
            p.set(PASSWORD, "dummy password for no-network review");
            p.command(REGISTER, 0);
            match mock_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap() {
                Operation::Login {origin, username, register, ..} => {
                    assert_eq!(origin.text(), "https://127.0.0.1:8443");
                    assert_eq!(username, "isolated_review");
                    assert!(register);
                }
                _ => panic!("expected registration"),
            }
            KillTimer(w,TIMER);
            p.pending = false;
            p.enable_controls();
            p.set(PASSWORD, "discard again");
            p.command(SWITCH_SERVER, 0);
            assert!(!p.custom_server && !shows(&p, SERVER) && shows(&p, DEFAULT_SERVER));
            assert_eq!(p.read(SERVER), accounts::DEFAULT_ORIGIN);
            assert!(p.read(PASSWORD).is_empty());
            DestroyWindow(w);
        }
    }
}

#[cfg(test)]
mod voice_ui_tests {
    use super::*;
    #[test]
    fn voice_channel_requires_member_and_explicit_join_and_can_cancel_pending(){
        unsafe{
            let w=CreateWindowExW(0,wide("STATIC").as_ptr(),wide("Takt voice UI test").as_ptr(),0,
                0,0,630,542,0,0,GetModuleHandleW(null()),0);
            assert_ne!(w,0);
            let mut panel=Panel::new(w).unwrap();
            let (tx,rx)=mpsc::channel();panel.commands=tx;
            panel.user=Some(Actor{id:3,username:"alice".into(),is_owner:false});
            panel.groups=vec![Community{id:5,name:"Friends".into(),role:"member".into()}];
            panel.selected=Some(5);panel.channels=vec![Channel{id:7,name:"Lounge".into(),voice:true}];
            panel.selected_channel=Some(0);
            panel.enable_controls();
            assert_eq!(IsWindowEnabled(panel.child(OPEN_CHAT)),0);
            panel.open_selected();assert!(panel.voice.is_none()&&rx.try_recv().is_err());
            panel.is_member=true;panel.enable_controls();
            assert_ne!(IsWindowEnabled(panel.child(OPEN_CHAT)),0);
            assert_eq!(panel.read(OPEN_CHAT),"Войти в голос");
            panel.open_selected();
            assert!(matches!(rx.recv_timeout(std::time::Duration::from_secs(1)),Ok(Operation::VoiceTicket(ChannelKey{community:5,channel:7}))));
            assert!(panel.voice.as_ref().is_some_and(|v|v.call.is_none()));
            assert_eq!(IsWindowEnabled(panel.child(VOICE_MIC)),0);
            assert_ne!(IsWindowEnabled(panel.child(VOICE_LEAVE)),0);
            panel.command(VOICE_MIC,0); // pending; cannot open audio
            panel.command(VOICE_LEAVE,0);
            assert!(panel.voice.is_none());assert!(panel.pending);
            assert_eq!(IsWindowEnabled(panel.child(VOICE_MIC)),0);
            KillTimer(w,TIMER);DestroyWindow(w);
        }
    }
}

#[cfg(test)]
mod independent_voice_ui_tests {
    use super::*;
    use crate::group_voice::CallProbe;
    #[link(name="user32")]
    extern "system" {fn GetWindowLongW(w:H,index:i32)->i32;}
    unsafe fn visible(p:&Panel,id:i32)->bool{GetWindowLongW(p.child(id),-16)&0x10000000!=0}
    unsafe fn fixture()->(H,Panel,Receiver<Operation>,CallProbe){
        let w=CreateWindowExW(0,wide("STATIC").as_ptr(),wide("Takt independent voice test").as_ptr(),0,
            0,0,630,542,0,0,GetModuleHandleW(null()),0);
        assert_ne!(w,0);
        let mut p=Panel::new(w).unwrap();
        let (tx,rx)=mpsc::channel();p.commands=tx;
        p.user=Some(Actor{id:3,username:"alice".into(),is_owner:false});
        p.groups=vec![Community{id:5,name:"Friends".into(),role:"member".into()},
            Community{id:6,name:"Other".into(),role:"member".into()}];
        p.selected=Some(5);p.is_member=true;
        p.channels=vec![Channel{id:7,name:"Lounge".into(),voice:true},
            Channel{id:8,name:"General".into(),voice:false},
            Channel{id:9,name:"Games".into(),voice:false},
            Channel{id:10,name:"Second voice".into(),voice:true}];
        p.selected_channel=Some(0);
        let key=ChannelKey{community:5,channel:7};
        let(call,probe)=Call::fixture(key,3);
        p.voice=Some(VoiceView{key,label:"Friends / Lounge".into(),call:Some(call),last:None,selected:None});
        p.voice_page=true;p.voice_tick();
        (w,p,rx,probe)
    }
    unsafe fn cleanup(w:H,p:Panel){
        KillTimer(w,TIMER);KillTimer(w,VOICE_TIMER);drop(p);DestroyWindow(w);
    }
    #[test]
    fn same_community_chat_browsing_keeps_exact_call_and_mic_controls(){
        unsafe{
            let (w,mut p,rx,probe)=fixture();
            assert!(probe.snapshot().active&&!probe.snapshot().desired);
            assert!(visible(&p,VOICE_MEMBERS)&&visible(&p,VOICE_BAR));
            assert!(p.read(VOICE_BAR).contains("МИКРОФОН: ВЫКЛ."));
            p.command(VOICE_NAV,0); // roster -> catalog
            assert!(visible(&p,CHANNELS)&&!visible(&p,VOICE_MEMBERS));
            p.selected_channel=Some(1);p.open_selected();
            assert!(matches!(rx.recv_timeout(std::time::Duration::from_secs(1)),Ok(Operation::Messages(ChannelKey{community:5,channel:8}))));
            assert!(p.pending && p.chat.is_some() && probe.snapshot().active);
            assert!(visible(&p,CHAT_INPUT)&&visible(&p,VOICE_BAR)&&visible(&p,VOICE_MIC)&&visible(&p,VOICE_LEAVE));
            assert_ne!(IsWindowEnabled(p.child(VOICE_MIC)),0);
            assert_ne!(IsWindowEnabled(p.child(VOICE_LEAVE)),0);
            p.set(CHAT_INPUT,"draft during voice");
            // Even while text HTTP is pending, explicit mic tap can request
            // permission and immediately cancel without an ack/audio device.
            p.command(VOICE_MIC,0);assert!(probe.snapshot().desired && probe.snapshot().mic_pending);
            assert!(p.read(VOICE_BAR).contains("включение"));
            p.command(VOICE_MIC,0);assert!(!probe.snapshot().desired);
            p.command(VOICE_NAV,0);assert!(visible(&p,VOICE_MEMBERS)&&!visible(&p,CHAT_INPUT));
            p.command(VOICE_NAV,0);assert!(visible(&p,CHAT_INPUT));assert_eq!(p.read(CHAT_INPUT),"draft during voice");
            p.pending=false;KillTimer(w,TIMER);
            p.command(CHAT_BACK,0);assert!(probe.snapshot().active&&visible(&p,CHANNELS));
            p.selected_channel=Some(2);p.open_selected();
            assert!(matches!(rx.recv_timeout(std::time::Duration::from_secs(1)),Ok(Operation::Messages(ChannelKey{community:5,channel:9}))));
            assert!(probe.snapshot().active);
            p.command(VOICE_LEAVE,0);assert!(!probe.snapshot().active&&p.voice.is_none());
            assert!(p.chat.is_some()&&visible(&p,CHAT_INPUT)&&!visible(&p,VOICE_BAR));
            cleanup(w,p);
        }
    }
    #[test]
    fn community_or_new_voice_switch_explicitly_ends_old_call(){
        unsafe{
            let(w,mut p,rx,probe)=fixture();p.command(VOICE_NAV,0);
            p.pick_group(6);
            assert!(!probe.snapshot().active&&p.voice.is_none());
            assert!(matches!(rx.recv_timeout(std::time::Duration::from_secs(1)),Ok(Operation::Detail(6))));
            cleanup(w,p);
            let(w,mut p,rx,probe)=fixture();p.command(VOICE_NAV,0);
            p.selected_channel=Some(0);p.open_selected(); // return same voice
            assert!(p.voice_page&&probe.snapshot().active&&rx.try_recv().is_err());
            p.command(VOICE_NAV,0);p.selected_channel=Some(3);p.open_selected();
            assert!(!probe.snapshot().active&&p.voice.is_none()&&rx.try_recv().is_err());
            p.open_selected(); // explicit second join, never auto-mic
            assert!(matches!(rx.recv_timeout(std::time::Duration::from_secs(1)),Ok(Operation::VoiceTicket(ChannelKey{community:5,channel:10}))));
            assert!(p.voice.as_ref().is_some_and(|view|view.call.is_none()));
            cleanup(w,p);
        }
    }
    #[test]
    fn signout_revoke_and_legacy_stop_call_even_with_pending_text(){
        unsafe{
            let(w,mut p,rx,probe)=fixture();p.command(VOICE_NAV,0);
            p.selected_channel=Some(1);p.open_selected();let _=rx.recv().unwrap();
            p.command(LOGOUT,0);
            assert!(!probe.snapshot().active&&p.voice.is_none());
            assert!(p.after_pending.as_ref().is_some_and(|(op,_)|matches!(op,Operation::Logout(false))));
            cleanup(w,p);
            let(w,mut p,rx,probe)=fixture();p.command(VOICE_NAV,0);
            p.selected_channel=Some(1);p.open_selected();let _=rx.recv().unwrap();
            probe.revoke();p.voice_tick();
            assert!(p.voice.is_none()&&p.user.is_none()&&p.chat.is_none());
            assert!(p.after_pending.as_ref().is_some_and(|(op,_)|matches!(op,Operation::Forget)));
            cleanup(w,p);
            let(w,mut p,rx,probe)=fixture();p.command(VOICE_NAV,0);
            p.selected_channel=Some(1);p.open_selected();let _=rx.recv().unwrap();
            let legacy=CreateWindowExW(0,wide("STATIC").as_ptr(),wide("Takt optional utility test").as_ptr(),0,
                0,0,10,10,0,0,GetModuleHandleW(null()),0);
            assert_ne!(legacy,0);p.legacy=legacy;
            p.command(LEGACY,0);assert!(!probe.snapshot().active&&p.voice.is_none());
            DestroyWindow(legacy);cleanup(w,p);
            let(w,p,_rx,probe)=fixture();cleanup(w,p);assert!(!probe.snapshot().active);
        }
    }
}

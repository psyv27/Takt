//! Primary native Takt account/community shell. Network operations run on one
//! worker, independent of voice/media UI. Legacy private-room transport is not a UI route.
use crate::{accounts::{self, Actor, Channel, ChannelKey, Community, Detail, Error, Message, Origin, Secret, Session, VoiceTicket, MediaTicket, HISTORY_LIMIT}, group_voice::{Call,Snapshot}, audio::{self,AudioDevice}, wide, win::*};
use std::{cell::RefCell, collections::BTreeMap, mem::zeroed, ptr::null, sync::mpsc::{self, Receiver, Sender, TryRecvError},time::{Instant,Duration}};
use crate::{performance::{self,GameMode,RateMeter,Rates,PaintGate},room_search::{self,Hit}};
#[path="account_theme.rs"] mod theme;
use theme::{Layout,ChatRow};
#[path="account_preferences.rs"] mod preferences;
use preferences::Preferences;
#[path="account_media_ui.rs"] mod media_ui;
use media_ui::MediaUi;
#[path="account_social_ui.rs"] mod social_ui;
use social_ui::Social;

const WINDOW_WIDTH: i32 = 1120;
const WINDOW_HEIGHT: i32 = 720;
const WINDOW_STYLE: u32 = 0x02cf0000; // resizable native shell, no webview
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
// Former personal-room control ID 137 is intentionally unused.
const VOICE_TITLE:i32=138;
const VOICE_MEMBERS:i32=139;
const VOICE_MIC:i32=140;
const VOICE_DEAF:i32=141;
const VOICE_LEAVE:i32=142;
const VOICE_PEER_MUTE:i32=143;
const VOICE_SLIDER:i32=144;
const VOICE_GAIN_TEXT:i32=145;
const VOICE_NOTE:i32=146;
const VOICE_BAR:i32=147;
const VOICE_NAV:i32=148;
const LOGIN_HINT:i32=149;
const VOICE_CHANNELS:i32=150;
const VOICE_CHANNEL_LABEL:i32=151;
const SETTINGS:i32=152;
const SETTINGS_TITLE:i32=153;
const SETTINGS_NOTE:i32=154;
const RAIL_PLUS:i32=155;
const ROSTER_TITLE:i32=156;
const EMPTY_TITLE:i32=157;
const EMPTY_HINT:i32=158;
const LOGIN_TITLE:i32=159;
const CHAT_PROMPT:i32=160;
const VOICE_PEER_TITLE:i32=161;
const AUDIO_TAB:i32=162;
const AUDIO_INPUT_LABEL:i32=163;
const AUDIO_INPUT_LIST:i32=164;
const AUDIO_OUTPUT_LABEL:i32=165;
const AUDIO_OUTPUT_LIST:i32=166;
const AUDIO_RESCAN:i32=167;
const AUDIO_NOTE:i32=168;
const AUDIO_ACCOUNT_TAB:i32=169;
const MEDIA_NAV:i32=170;
const MEDIA_STOP:i32=171;
const MEDIA_STATUS:i32=172;
const MEDIA_TITLE:i32=173;
const MEDIA_CAMERA:i32=174;
const MEDIA_SCREEN:i32=175;
const MEDIA_PROFILE:i32=176;
const MEDIA_INFO:i32=177;
const MEDIA_SOURCES:i32=178;
const MEDIA_PREVIEW:i32=179;
const MEDIA_START:i32=180;
const MEDIA_STREAM_TITLE:i32=181;
const MEDIA_STREAMS:i32=182;
const MEDIA_WATCH:i32=183;
const MEDIA_REQUEST:i32=184;
const MEDIA_ALLOW:i32=185;
const MEDIA_DENY:i32=186;
const MEDIA_REVOKE:i32=187;
const MEDIA_VIEW_TOGGLE:i32=188;
const MEDIA_DESKTOP_REQUEST:i32=189;
const PERF_GAME:i32=190;
const PERF_RAM:i32=191;
const PERF_NET:i32=192;
const GAME_NOTE:i32=193;
const ROOM_SEARCH:i32=194;
const ROOM_TITLE:i32=195;
const ROOM_QUERY:i32=196;
const ROOM_HINT:i32=197;
const ROOM_RESULTS:i32=198;
const ROOM_OPEN:i32=199;
const ROOM_CLOSE:i32=200;
const ROOM_QUERY_LABEL:i32=201;
const SOCIAL_NAV:i32=202;
const SOCIAL_TITLE:i32=203;
const SOCIAL_CLOSE:i32=204;
const SOCIAL_FRIENDS:i32=205;
const SOCIAL_REQUESTS:i32=206;
const SOCIAL_BLOCKED:i32=207;
const SOCIAL_DMS:i32=208;
const SOCIAL_ME:i32=209;
const SOCIAL_LOOK_LABEL:i32=210;
const SOCIAL_LOOKUP:i32=211;
const SOCIAL_FIND:i32=212;
const SOCIAL_LIST:i32=213;
const SOCIAL_SELECTED:i32=214;
const SOCIAL_SELECTED_NOTE:i32=215;
const SOCIAL_PRIMARY:i32=216;
const SOCIAL_SECONDARY:i32=217;
const SOCIAL_TERTIARY:i32=218;
const SOCIAL_BLOCK_ACTION:i32=219;
const SOCIAL_NOTE:i32=220;
const PROFILE_HEADING:i32=221;
const PROFILE_USER:i32=222;
const PROFILE_DISPLAY_LABEL:i32=223;
const PROFILE_DISPLAY:i32=224;
const PROFILE_ABOUT_LABEL:i32=225;
const PROFILE_ABOUT:i32=226;
const PROFILE_ABOUT_VIEW:i32=227;
const PROFILE_SAVE:i32=228;
const PROFILE_AVATAR:i32=229;
const PROFILE_AVATAR_REMOVE:i32=230;
const DM_OLDER:i32=231;
const DM_REFRESH:i32=232;
const DM_PRIVACY:i32=233;
const DM_HISTORY:i32=234;
const DM_INPUT:i32=235;
const DM_SEND:i32=236;
const DM_PROMPT:i32=237;
const LAST_CONTROL:i32=DM_PROMPT;
const VOICE_TIMER:usize=18;
const MEDIA_TIMER:usize=19;
const TIMER: usize = 17;
const PERF_TIMER:usize=20;

enum Operation {
    Login { origin: Origin, username: String, password: Secret, register: bool },
    Logout(bool), Forget, Refresh, Detail(u64),
    CreateGroup(String), Join(Secret), CreateChannel { group: u64, voice: bool, name: String },
    Messages(ChannelKey), SendMessage { key: ChannelKey, text: String, nonce: String },
    VoiceTicket(ChannelKey),MediaTicket(ChannelKey),Social(social_ui::Op),
}
enum Update {
    SignedIn, LoggedOut, Forgotten, Communities(Vec<Community>), Detail(Detail),
    GroupChanged, ChannelChanged(u64),
    Messages { key: ChannelKey, messages: Vec<Message> },
    MessageSent { key: ChannelKey, nonce: String, message: Message },
    VoiceTicket(VoiceTicket),MediaTicket(MediaTicket),Social(social_ui::SocialUpdate),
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
    voice_request:Option<ChannelKey>,media_request:Option<ChannelKey>, result: Result<Update, Error> }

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
        Operation::Social(op)=>Ok(Update::Social(op.perform(session.as_ref().ok_or(Error::Session)?)?)),
        Operation::VoiceTicket(key)=>Ok(Update::VoiceTicket(session.as_ref().ok_or(Error::Session)?.voice_ticket(key)?)),
        Operation::MediaTicket(key)=>Ok(Update::MediaTicket(session.as_ref().ok_or(Error::Session)?.media_ticket(key)?)),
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
        let media_request=if let Operation::MediaTicket(key)=&op{Some(*key)}else{None};
        let result = perform(&mut session, op);
        if matches!(&result, Err(Error::Session)) { session = None; }
        let user = session.as_ref().map(|s| s.user.clone());
        let origin = session.as_ref().map(|s| s.origin().text().to_owned());
        if replies.send(Reply { user, origin, chat_request, voice_request, media_request,result }).is_err() { break; }
    }
}

#[link(name = "user32")]
extern "system" {
    fn IsDialogMessageW(hwnd: H, msg: *mut Msg) -> i32;
    fn GetAncestor(hwnd: H, flags: u32) -> H;
    fn SetForegroundWindow(hwnd: H) -> i32;
    fn DestroyWindow(hwnd: H) -> i32;
    fn GetDlgCtrlID(w:H)->i32;
}

unsafe fn dark_control(w:H){
    static FUNC:std::sync::OnceLock<usize>=std::sync::OnceLock::new();
    let p=*FUNC.get_or_init(||{
        let dll=LoadLibraryExW(wide("uxtheme.dll").as_ptr(),0,0x800);
        if dll==0{0}else{GetProcAddress(dll,c"SetWindowTheme".as_ptr().cast())}
    });
    if p!=0{
        let f:unsafe extern "system" fn(H,*const u16,*const u16)->i32=std::mem::transmute(p);
        f(w,wide("DarkMode_Explorer").as_ptr(),null());
    }
}

pub fn owns_message(hwnd: H) -> bool {
    let w = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w));
    w.is_some_and(|w| hwnd == w || unsafe { GetAncestor(hwnd, 2) == w })
}
pub unsafe fn dialog_message(msg: &mut Msg) -> bool {
    if msg.id==0x100{
        let search_handled=PANEL.with(|p|if let Ok(mut slot)=p.try_borrow_mut(){if let Some(panel)=slot.as_mut(){
            if panel.user.is_some()&&msg.w==0x4b&&GetKeyState(0x11)<0&&GetKeyState(0x12)>=0{panel.open_search();return true}
            if panel.search_open&&msg.w==0x1b{panel.close_search();return true}
            if panel.social.visible()&&msg.w==13&&msg.hwnd==panel.child(SOCIAL_LOOKUP){panel.social_command(SOCIAL_FIND,0);return true}
            if panel.social.visible()&&msg.w==13&&GetKeyState(0x11)<0&&msg.hwnd==panel.child(DM_INPUT){panel.social_command(DM_SEND,0);return true}
            if panel.social.visible()&&msg.w==0x1b{panel.close_social();return true}
            if panel.search_open&&msg.w==13&&(msg.hwnd==panel.child(ROOM_QUERY)||msg.hwnd==panel.child(ROOM_RESULTS)){panel.open_search_hit();return true}
        }false}else{false});if search_handled{return true}
    }
    let handled=PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){return a.media_keyboard(msg)}false}else{false});
    if handled{return true}

    if msg.id==0x100&&msg.w==0x1b{
        let handled=PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){
            if a.media.page||a.media.preview.is_some(){a.media_revoke();a.enable_controls();return true}
        }false}else{false});
        if handled{return true}
    }
    let w = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w));
    w.is_some_and(|w| IsDialogMessageW(w, msg) != 0)
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    // WM_DRAWITEM/WM_CTLCOLOR can be delivered synchronously inside MoveWindow
    // while Panel is already mutably borrowed. Keep the visible palette here.
    static RENDER_CONTEXT:std::cell::Cell<(bool,bool,bool)>=const{std::cell::Cell::new((false,false,false))};
}

fn px(n: i32) -> i32 { (n * system_dpi() + 48) / 96 }
fn system_dpi() -> i32 {
    #[cfg(test)] {let dpi=TEST_DPI.with(|d|d.get());if dpi!=0{return dpi;}}
    unsafe { (GetDpiForSystem() as i32).max(96) }
}
#[cfg(test)]
thread_local!{static TEST_DPI:std::cell::Cell<i32>=const{std::cell::Cell::new(0)};}
unsafe fn control(w: H, font: H, id: i32, class: &str, text: &str, style: u32, x: i32, y: i32, width: i32, height: i32) -> H {
    let hwnd = CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(), 0x50000000 | style,
        px(x), px(y), px(width), px(height), w, id as H, GetModuleHandleW(null()), 0);
    if hwnd != 0 {
        SendMessageW(hwnd,0x30,font,0);
        if matches!(class,"LISTBOX"|"EDIT"){dark_control(hwnd);}
    }
    hwnd
}
unsafe fn text(w: H, font: H, id: i32, s: &str, x: i32, y: i32, width: i32, height: i32) {
    control(w, font, id, "STATIC", s, 0x80, x, y, width, height); // SS_NOPREFIX
}
unsafe fn entry(w: H, font: H, id: i32, s: &str, password: bool, limit: usize, x: i32, y: i32, width: i32) {
    let hwnd = control(w, font, id, "EDIT", s, 0x00010080 | if password { 0x20 } else { 0 }, x, y, width, 29);
    SendMessageW(hwnd, 0xc5, limit, 0); // EM_SETLIMITTEXT
    SendMessageW(hwnd,0xd3,3,(px(8)|(px(8)<<16)) as isize); // EM_SETMARGINS
}
unsafe fn button(w: H, font: H, id: i32, s: &str, x: i32, y: i32, width: i32) {
    control(w, font, id, "BUTTON", s, 0x1000b, x, y, width, 29); // BS_OWNERDRAW
}
unsafe fn list(w: H, font: H, id: i32, x: i32, y: i32, width: i32, height: i32) {
    let hwnd=control(w,font,id,"LISTBOX","",0x00210151,x,y,width,height); // dark owner-drawn LBS_HASSTRINGS
    let item=match id{GROUPS=>59,VOICE_MEMBERS=>47,MEDIA_STREAMS=>34,MEDIA_SOURCES=>34,ROOM_RESULTS=>57,SOCIAL_LIST=>52,AUDIO_INPUT_LIST|AUDIO_OUTPUT_LIST=>30,_=>34};
    SendMessageW(hwnd,0x1a0,0,px(item) as isize);
}
unsafe fn multiline(w:H,font:H,id:i32,read_only:bool,x:i32,y:i32,width:i32,height:i32) {
    if read_only {
        // Owner-drawn variable rows carry bounded ChatRow pointers; the
        // Panel owns each stable allocation until LB_RESETCONTENT.
        control(w,font,id,"LISTBOX","",0x00210121,x,y,width,height);
    }else{
        let hwnd=control(w,font,id,"EDIT","",0x00011044,x,y,width,height);
        SendMessageW(hwnd,0xc5,1024,0);
        SendMessageW(hwnd,0xd3,3,(px(5)|(px(5)<<16)) as isize);
    }
}

#[repr(C)]
struct CommonControls{size:u32,classes:u32}
#[link(name="comctl32")]
extern "system"{fn InitCommonControlsEx(info:*const CommonControls)->i32;}
unsafe fn slider(w:H,font:H,id:i32)->H{
    InitCommonControlsEx(&CommonControls{size:8,classes:4});
    let h=control(w,font,id,"msctls_trackbar32","Громкость участника",0x10010,0,0,100,28);
    dark_control(h);
    SendMessageW(h,0x406,1,(200usize<<16) as isize); // TBM_SETRANGE 0..200
    SendMessageW(h,0x417,0,5); // TBM_SETLINESIZE
    SendMessageW(h,0x415,0,25); // TBM_SETPAGESIZE
    h
}
#[repr(C)]
#[derive(Default,Clone,Copy)]
struct SystemTime{year:u16,month:u16,day_of_week:u16,day:u16,hour:u16,minute:u16,second:u16,millis:u16}
#[repr(C)]
struct FileTime{lo:u32,hi:u32}
#[link(name="kernel32")]
extern "system"{
    fn FileTimeToSystemTime(file:*const FileTime,time:*mut SystemTime)->i32;
    fn SystemTimeToTzSpecificLocalTimeEx(zone:usize,utc:*const SystemTime,local:*mut SystemTime)->i32;
    fn GetLocalTime(time:*mut SystemTime);
}
fn local_message_time(seconds:u64)->(String,(u16,u16,u16)){
    let mut local=SystemTime::default();let mut utc=SystemTime::default();
    let mut today=SystemTime::default();
    let result=seconds.checked_add(11_644_473_600).and_then(|s|s.checked_mul(10_000_000)).is_some_and(|n|unsafe{
        FileTimeToSystemTime(&FileTime{lo:n as u32,hi:(n>>32) as u32},&mut utc)!=0&&
        SystemTimeToTzSpecificLocalTimeEx(0,&utc,&mut local)!=0
    });
    if result{
        unsafe{GetLocalTime(&mut today);}
        let date=(local.year,local.month,local.day);
        let time=if date==(today.year,today.month,today.day){format!("{:02}:{:02}",local.hour,local.minute)}else{
            format!("{:02}.{:02} {:02}:{:02}",local.day,local.month,local.hour,local.minute)
        };
        (time,date)
    }else{
        (format!("{:02}:{:02} UTC",seconds/3600%24,seconds/60%60),(0,0,0))
    }
}
fn grouped_message(previous:Option<&Message>,current:&Message)->bool{
    previous.is_some_and(|p|p.sender_id==current.sender_id&&p.created_at<=current.created_at&&
        current.created_at-p.created_at<=300&&local_message_time(p.created_at).1==local_message_time(current.created_at).1)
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
#[cfg(test)]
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
    w: H, font: H, bold:H,small:H,title_font:H,layout:Layout,
    chat_rows:Vec<Box<ChatRow>>,settings_open:bool,audio_settings:bool,selected_voice:Option<usize>,
    prefs:Preferences,prefs_path:Option<std::path::PathBuf>,prefs_scope:Option<(String,u64)>,
    input_devices:Vec<AudioDevice>,output_devices:Vec<AudioDevice>,
    commands: Sender<Operation>, replies: Receiver<Reply>,
    custom_server: bool, pending: bool, user: Option<Actor>, groups: Vec<Community>, selected: Option<u64>, can_manage: bool,
    channels: Vec<Channel>, selected_channel: Option<usize>, is_member: bool,
    chat: Option<Chat>, retry: Option<RetryDraft>, voice:Option<VoiceView>,
    // A voice call is independent of which community page is displayed.
    voice_page:bool, media:MediaUi,after_pending:Option<(Operation,&'static str)>,
    game_mode:GameMode,game_active:bool,perf_hidden:bool,perf_path:Option<std::path::PathBuf>,meter:RateMeter,
    perf_sample_at:Instant,net_rates:Rates,ram_cached:Option<usize>,paint_gate:PaintGate,
    search_open:bool,search_hits:Vec<Hit>,search_target:Option<Hit>,loaded_catalog:BTreeMap<u64,Vec<Channel>>,social:Social,

}
impl Drop for Panel {
    fn drop(&mut self) { unsafe { for font in [self.font,self.bold,self.small,self.title_font]{DeleteObject(font);} } }
}
impl Panel {
    unsafe fn new(w: H) -> Option<Self> {
        let (commands, ops) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        std::thread::Builder::new().name("takt-accounts".into()).spawn(move || worker(ops, tx)).ok()?;
        let font=theme::font(15,400);let bold=theme::font(15,600);
        let small=theme::font(12,400);let title_font=theme::font(23,700);
        text(w,title_font,LOGIN_TITLE,"Добро пожаловать в Takt",18,12,406,34);
        text(w,font,DEFAULT_SERVER,"Сервер: Takt",18,39,394,22);
        entry(w,font,SERVER,accounts::DEFAULT_ORIGIN,false,300,18,35,394);
        button(w,font,SWITCH_SERVER,"Другой сервер",422,35,190);
        text(w,font,USER_LABEL,"Имя аккаунта",18,75,281,22);
        text(w,font,PASSWORD_LABEL,"Пароль (15–128 символов)",315,75,297,22);
        entry(w,font,USER,"",false,32,18,99,281);
        entry(w,font,PASSWORD,"",true,256,315,99,297);
        text(w,small,ACTOR,"",18,79,594,45);
        button(w,font,LOGIN,"Войти",18,137,143);
        button(w,font,REGISTER,"Зарегистрироваться",170,137,205);
        button(w,font,LOGOUT,"Выйти",18,137,113);
        button(w,font,LOGOUT_ALL,"Выйти везде",140,137,142);
        button(w,font,REFRESH,"Обновить",291,137,143);
        button(w,font,FORGET,"Забыть локально",443,137,169);
        text(w,font,STATUS,"Войдите в аккаунт, чтобы начать.",18,177,594,52);
        text(w,font,LOGIN_HINT,"Войдите или зарегистрируйтесь, чтобы открыть сообщества, текстовые и голосовые каналы.",18,245,594,48);
        control(w,title_font,GROUP_LABEL,"STATIC","Сообщество",0x4080,18,235,281,22); // full accessible title, ellipsis if narrow
        button(w,small,ROOM_SEARCH,"⌕  Комнаты / поиск",0,0,200);
        text(w,title_font,ROOM_TITLE,"Комнаты и каналы",0,0,300,35);
        text(w,small,ROOM_QUERY_LABEL,"Поиск: ваши сообщества · каналы открытых каталогов",0,0,300,20);
        entry(w,font,ROOM_QUERY,"",false,128,0,0,300);
        SendMessageW(GetDlgItem(w,ROOM_QUERY),0x1501,1,wide("Поиск по названию комнаты или канала").as_ptr() as isize);
        text(w,small,ROOM_HINT,"",0,0,300,42);
        list(w,font,ROOM_RESULTS,0,0,300,100);
        button(w,bold,ROOM_OPEN,"Открыть выбранное",0,0,190);
        button(w,small,ROOM_CLOSE,"Закрыть",0,0,90);
        button(w,small,PERF_GAME,"Игровой: Авто",0,0,190);
        text(w,small,PERF_RAM,"ОЗУ Takt: —",0,0,150,25);
        text(w,small,PERF_NET,"Сеть Takt · данные приложения: ↑ 0 Б/с   ↓ 0 Б/с",0,0,350,25);
        text(w,small,GAME_NOTE,"Игровой: Авто-видео ≤4 кадр/с, реже отрисовка. Голос и ручные профили без изменений; при управлении лимит снят.",0,0,300,42);
        text(w,bold,CHANNEL_LABEL,"ТЕКСТОВЫЕ КАНАЛЫ",315,235,297,22);
        text(w,bold,VOICE_CHANNEL_LABEL,"ГОЛОСОВЫЕ КАНАЛЫ",315,235,297,22);
        list(w,font,VOICE_CHANNELS,315,281,297,118);
        button(w,bold,SETTINGS,"⚙",18,466,31);
        button(w,title_font,RAIL_PLUS,"+",18,466,36);
        text(w,title_font,SETTINGS_TITLE,"Настройки сообщества",18,235,594,35);
        text(w,small,SETTINGS_NOTE,"Аккаунт и управление каналами. Доступ зависит от роли.",18,278,594,32);
        text(w,bold,ROSTER_TITLE,"УЧАСТНИКИ",18,235,200,35);
        text(w,title_font,EMPTY_TITLE,"Выберите канал",18,235,594,35);
        text(w,font,EMPTY_HINT,"Выберите текстовый канал или подключитесь к голосу. Новый канал доступен в настройках.",18,280,594,56);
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
        text(w,title_font,CHAT_TITLE,"",18,235,594,35);
        multiline(w,font,CHAT_HISTORY,true,18,261,594,152);
        multiline(w,font,CHAT_INPUT,false,18,420,473,45);
        button(w,bold,CHAT_SEND,"➤",500,420,112);
        button(w,font,CHAT_BACK,"К каналам",18,474,151);
        button(w,small,CHAT_REFRESH,"↻ Чат",178,474,183);
        button(w,font,CHAT_NEW,"Очистить черновик",370,474,242);
        text(w,small,CHAT_NOTE,"TLS · Не E2EE · Сервер читает чат · Последние 50",18,505,594,34);
        text(w,small,CHAT_PROMPT,"Написать сообщение",18,415,250,20);
        text(w,title_font,VOICE_TITLE,"",18,235,594,35);
        list(w,font,VOICE_MEMBERS,18,261,594,131);
        // Persistent compact voice bar occupies the old status block while
        // a call exists; account/text status moves underneath the identity.
        text(w,small,VOICE_BAR,"",18,173,594,36);
        button(w,small,VOICE_MIC,"Микр.: выкл.",18,198,220);
        button(w,small,VOICE_NAV,"К каналам",246,198,188);
        button(w,small,VOICE_LEAVE,"Выйти",442,198,170);
        button(w,small,VOICE_DEAF,"Звук: вкл.",18,403,220);
        button(w,font,VOICE_PEER_MUTE,"Заглушить участника",18,445,220);
        slider(w,font,VOICE_SLIDER);
        text(w,small,VOICE_GAIN_TEXT,"100%",0,0,80,22);
        text(w,bold,VOICE_PEER_TITLE,"Громкость участника",0,0,200,22);
        button(w,small,AUDIO_TAB,"Звук",0,0,90);
        button(w,small,AUDIO_ACCOUNT_TAB,"Аккаунт",0,0,90);
        text(w,bold,AUDIO_INPUT_LABEL,"МИКРОФОН · устройство ввода",0,0,200,22);
        list(w,font,AUDIO_INPUT_LIST,0,0,200,100);
        text(w,bold,AUDIO_OUTPUT_LABEL,"НАУШНИКИ / ДИНАМИКИ · вывод",0,0,200,22);
        list(w,font,AUDIO_OUTPUT_LIST,0,0,200,100);
        button(w,font,AUDIO_RESCAN,"Обновить список устройств",0,0,200);
        text(w,small,AUDIO_NOTE,"Смена микрофона выключает его. Включите вручную. При недоступном выводе используется устройство Windows по умолчанию.",0,0,200,40);
        text(w,small,VOICE_NOTE,"Голос: TLS, не E2EE. Эфир и помощь — «Видео / экран».",18,494,594,45);
        Self::create_media_controls(w,font,bold,small,title_font);
        Self::create_social_controls(w,font,bold,small,title_font);
        let perf_path=performance::settings_path();let game_mode=performance::load(perf_path.as_deref());
        let now=Instant::now();
        let mut state = Self { w, font,bold,small,title_font,layout:Layout::new(WINDOW_WIDTH,WINDOW_HEIGHT),
            chat_rows:Vec::new(),settings_open:false,audio_settings:false,selected_voice:None,prefs:Preferences::default(),prefs_path:None,prefs_scope:None,input_devices:Vec::new(),output_devices:Vec::new(),commands, replies, custom_server:false, pending:false, user:None, groups:Vec::new(), selected:None, can_manage:false,
            channels:Vec::new(),selected_channel:None,is_member:false,chat:None,retry:None,voice:None,
            voice_page:false,media:MediaUi::default(),after_pending:None,
            game_mode,game_active:game_mode.effective(false),perf_hidden:false,perf_path,meter:RateMeter::new(now,performance::ACCOUNT_PAYLOAD.totals()),
            perf_sample_at:now,net_rates:Rates::default(),ram_cached:working_set(),paint_gate:PaintGate::new(),search_open:false,
            search_hits:Vec::new(),search_target:None,loaded_catalog:BTreeMap::new(),social:Social::default() };
        state.relayout();state.enable_controls();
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
    unsafe fn status(&self, s: &str) { self.set(STATUS,s);if self.user.is_some(){self.position_controls();} }
    unsafe fn show(&self,id:i32,on:bool) { ShowWindow(self.child(id), if on { 5 } else { 0 }); }
    unsafe fn enable(&self,id:i32,on:bool) { EnableWindow(self.child(id),on as i32); }
    unsafe fn set_changed(&self,id:i32,value:&str){if self.read(id)!=value{self.set(id,value);}}
    fn saving_video(&self)->bool{self.game_active&&!self.media.assistance_active()}
    unsafe fn refresh_performance_mode(&mut self){
        let background=performance::hidden_or_covered(self.w);
        self.game_active=self.game_mode.effective(background);
        self.perf_hidden=IsIconic(self.w)!=0||self.game_active&&background;
        self.set_changed(PERF_GAME,self.game_mode.label(self.game_active));
        if let Some(p)=&self.media.preview{p.set_conserve(self.saving_video());}
    }
    unsafe fn performance_tick(&mut self,force:bool){
        self.refresh_performance_mode();
        let now=Instant::now();
        let interval=Duration::from_secs(if self.game_active{2}else{1});
        if force||now.duration_since(self.perf_sample_at)>=interval{
            if let Some(rates)=self.meter.sample(now,performance::ACCOUNT_PAYLOAD.totals()){
                self.net_rates=rates;self.perf_sample_at=now;
            }
            // Labels update only when text actually changes; covered/minimized
            // windows retain freshest rates without forcing UI painting.
            if self.user.is_some()&&!self.perf_hidden{
                self.ram_cached=working_set();self.set_changed(PERF_RAM,&performance::ram_label(self.ram_cached));
                self.set_changed(PERF_NET,&performance::net_label(self.net_rates));
            }
        }
    }
    unsafe fn cycle_game(&mut self){
        self.game_mode=self.game_mode.next();
        if performance::save(self.perf_path.as_deref(),self.game_mode).is_err(){self.status("Игровой режим применён, но не удалось сохранить его.");}
        self.performance_tick(true);
    }
    unsafe fn refresh_search(&mut self){
        if !self.search_open{return}
        let query=self.read(ROOM_QUERY);
        self.search_hits=room_search::find(&self.groups,&self.loaded_catalog,&query);
        let list=self.child(ROOM_RESULTS);SendMessageW(list,0x184,0,0);
        for hit in &self.search_hits{SendMessageW(list,0x180,0,wide(&hit.label()).as_ptr() as isize);}
        if !self.search_hits.is_empty(){SendMessageW(list,0x186,0,0);}
        let q=query.trim();
        let visible_query=q.chars().take(32).collect::<String>()+if q.chars().count()>32{"…"}else{""};
        let msg=if self.search_hits.is_empty(){
            if q.is_empty(){"Нет доступных сообществ. Создайте комнату или примите приглашение.".into()}
            else{format!("«{visible_query}» — ничего не найдено. Поиск только по загруженному каталогу.")}
        }else if q.is_empty(){format!("Найдено: {} · Каналы уже открытых сообществ. Enter / Открыть — перейти.",self.search_hits.len())}
        else{format!("«{visible_query}» · Найдено: {}. Enter / Открыть — перейти.",self.search_hits.len())};
        self.set(ROOM_HINT,&msg);
        self.enable(ROOM_OPEN,!self.pending&&!self.search_hits.is_empty());
    }
    unsafe fn open_search(&mut self){
        if self.user.is_none(){return}
        if self.search_open{self.close_search();return}
        self.close_social();
        // Leaving media explicitly still revokes pointer/OS assistance;
        // independent voice and chat stay live in the same community.
        self.leave_media_page();self.settings_open=false;self.voice_page=false;
        self.search_open=true;self.clear_edit(ROOM_QUERY);self.refresh_search();self.enable_controls();
        SetFocus(self.child(ROOM_QUERY));
    }
    unsafe fn close_search(&mut self){
        self.search_open=false;self.search_hits.clear();self.clear_edit(ROOM_QUERY);
        SendMessageW(self.child(ROOM_RESULTS),0x184,0,0);self.enable_controls();
    }
    unsafe fn open_search_hit(&mut self){
        if !self.search_open||self.pending||self.user.is_none(){return}
        let row=SendMessageW(self.child(ROOM_RESULTS),0x188,0,0) as usize;
        let Some(hit)=self.search_hits.get(row).cloned()else{return};
        if !self.groups.iter().any(|g|g.id==hit.group&&accounts::actual_member(&g.role)){self.refresh_search();return}
        self.close_search();
        if let Some(id)=hit.channel{
            if self.selected==Some(hit.group)&&self.is_member{
                if let Some(i)=self.channels.iter().position(|c|c.id==id&&c.voice==hit.voice){
                    self.selected_channel=Some(i);
                    if hit.voice{self.selected_voice=Some(i);self.rebuild_channels();self.status(&format!("Выбран голосовой канал «{}». Подключитесь вручную.",self.channels[i].name));self.enable_controls();}
                    else{self.rebuild_channels();self.open_chat();}
                }else{self.status("Канал больше недоступен. Обновите список.");}
                return
            }
            // Fetch the exact selected community again. Stale cached IDs are
            // never trusted for entry or voice membership.
            self.search_target=Some(hit.clone());self.pick_group(hit.group);
            if !self.pending{self.search_target=None;}
        }else{self.pick_group(hit.group);}
    }
    unsafe fn relayout(&mut self) {
        let mut r=Rect::default();
        if GetClientRect(self.w,&mut r)==0||r.right<=0||r.bottom<=0{return}
        let dpi=system_dpi();
        self.layout=Layout::new((r.right*96/dpi).max(320),(r.bottom*96/dpi).max(360));
        self.position_controls();
        if self.chat.is_some(){self.render_messages();}
        if self.social.dm.is_some(){self.render_dm(true);}
        InvalidateRect(self.w,null(),0);
    }
    unsafe fn position_controls(&self){
        let mut layout=self.layout;
        layout.text_count=self.channels.iter().filter(|c|!c.voice).count();
        layout.voice_count=self.channels.iter().filter(|c|c.voice).count();
        // Keep normal connected/history status compact; wrap errors and
        // other longer instructions rather than cropping them.
        let chars=((layout.main_w-36)/8).max(20) as usize;
        if self.read(STATUS).chars().count()>chars{layout.status_h=42;}
        for id in SERVER..=LAST_CONTROL{
            let child=self.child(id);if child==0{continue}
            let rr=layout.client(id,self.user.is_some(),self.voice.is_some(),self.voice_page);
            MoveWindow(child,px(rr.x),px(rr.y),px(rr.w),px(rr.h),1);
        }
    }
    fn voice_choice(&self)->Option<usize>{
        self.selected_voice.filter(|i|self.channels.get(*i).is_some_and(|c|c.voice))
            .or_else(||self.selected_channel.filter(|i|self.channels.get(*i).is_some_and(|c|c.voice)))
            .or_else(||self.channels.iter().position(|c|c.voice))
    }
    unsafe fn rebuild_channels(&mut self){
        for id in [CHANNELS,VOICE_CHANNELS]{SendMessageW(self.child(id),0x184,0,0);}
        let mut text_row=0; let mut voice_row=0;
        let choice=self.voice_choice();
        for(i,c) in self.channels.iter().enumerate(){
            let id=if c.voice{VOICE_CHANNELS}else{CHANNELS};
            let marker=if c.voice{"◖))"}else{"#"};
            SendMessageW(self.child(id),0x180,0,wide(&format!("{marker}  {}",c.name)).as_ptr() as isize);
            if c.voice{
                if Some(i)==choice{SendMessageW(self.child(id),0x186,voice_row,0);}
                voice_row+=1;
            }else{
                if Some(i)==self.selected_channel{SendMessageW(self.child(id),0x186,text_row,0);}
                text_row+=1;
            }
        }
        self.selected_voice=choice;
    }
    unsafe fn render_idle_roster(&self){
        if self.voice.is_some(){return}
        let roster=self.child(VOICE_MEMBERS);
        SendMessageW(roster,0x184,0,0);
        let Some(user)=self.user.as_ref()else{return};
        let name=format!("{}    ·    Вы",user.username);
        SendMessageW(roster,0x180,0,wide(&name).as_ptr() as isize);
        // Message authors are not presence. Label only actual recent authors.
        let mut seen=vec![user.id];
        if let Some(chat)=self.chat.as_ref(){
            for message in chat.messages.iter().rev(){
                if !seen.contains(&message.sender_id) && seen.len()<8 {
                    seen.push(message.sender_id);
                    let line=format!("{}    ·    Недавний автор",message.username);
                    SendMessageW(roster,0x180,0,wide(&line).as_ptr() as isize);
                }
            }
        }
    }
    unsafe fn enable_controls(&self) {
        let signed=self.user.is_some();
        let voicing=signed&&self.voice.is_some();
        let social_page=signed&&self.social.visible();
        let search_page=signed&&self.search_open&&!social_page;
        let settings=signed&&self.settings_open&&!search_page&&!social_page;
        let audio_page=settings&&self.audio_settings;
        let manage_page=settings&&!audio_page;
        RENDER_CONTEXT.with(|c|c.set((signed,voicing&&(self.voice_page||self.media.page)&&!settings&&!social_page,self.layout.roster>0)));
        let media_page=voicing&&self.media.page&&!settings&&!search_page&&!social_page;
        let roster_page=voicing&&self.voice_page&&!settings&&!media_page&&!search_page&&!social_page;
        let chatting=signed&&self.chat.is_some()&&!roster_page&&!settings&&!media_page&&!search_page&&!social_page;
        let empty=signed&&!chatting&&!roster_page&&!settings&&!media_page&&!search_page&&!social_page;
        self.show(STATUS,!media_page&&!search_page&&!social_page);
        let wide=self.layout.roster>0;
        for id in [LOGIN_TITLE,LOGIN_HINT,DEFAULT_SERVER,SWITCH_SERVER,USER,PASSWORD,USER_LABEL,PASSWORD_LABEL,LOGIN,REGISTER] {
            self.show(id,!signed && (id!=DEFAULT_SERVER||!self.custom_server));
        }
        self.show(SERVER,!signed&&self.custom_server);
        for id in [SERVER,SWITCH_SERVER,USER,PASSWORD,LOGIN,REGISTER]{self.enable(id,!signed&&!self.pending);}
        self.show(STATUS,!media_page&&!search_page&&!social_page);
        for id in [PERF_GAME,PERF_RAM,PERF_NET,ROOM_SEARCH]{self.show(id,signed);}
        self.enable(PERF_GAME,signed);self.enable(ROOM_SEARCH,signed);
        self.set_changed(PERF_GAME,self.game_mode.label(self.game_active));
        self.set_changed(ROOM_SEARCH,if search_page{"← Каналы"}else{"⌕ Комнаты"});
        if signed&&!self.perf_hidden{
            self.set_changed(PERF_RAM,&performance::ram_label(self.ram_cached));
            self.set_changed(PERF_NET,&performance::net_label(self.net_rates));
        }
        for id in [ROOM_TITLE,ROOM_QUERY_LABEL,ROOM_QUERY,ROOM_HINT,ROOM_RESULTS,ROOM_OPEN,ROOM_CLOSE]{self.show(id,search_page);}
        self.enable(ROOM_OPEN,search_page&&!self.pending&&!self.search_hits.is_empty());
        self.show(GAME_NOTE,manage_page);
        for id in [GROUPS,GROUP_LABEL,CHANNEL_LABEL,VOICE_CHANNEL_LABEL,CHANNELS,VOICE_CHANNELS,ACTOR,SETTINGS,RAIL_PLUS] {
            self.show(id,signed);
        }
        for id in [GROUPS,CHANNELS,VOICE_CHANNELS,RAIL_PLUS]{self.enable(id,signed&&!self.pending);}
        self.enable(SETTINGS,signed);
        self.set(GROUP_LABEL,self.selected.and_then(|id|self.groups.iter().find(|g|g.id==id)).map(|g|g.name.as_str()).unwrap_or("Сообщества"));
        if let Some(user)=self.user.as_ref(){self.set_changed(ACTOR,&self.social.own.as_ref().filter(|p|p.user_id==user.id).map(|p|format!("{}\r\n@{}",p.display_name,p.username)).unwrap_or_else(||format!("@{}",user.username)));}
        self.show(SETTINGS_TITLE,settings);
        self.set(SETTINGS_TITLE,if audio_page{"Настройки звука"}else{"Аккаунт и сообщества"});
        for id in [SETTINGS_NOTE,LOGOUT,LOGOUT_ALL,REFRESH,FORGET,ROLE,VALUE_LABEL,VALUE,CREATE_GROUP,JOIN_GROUP,CREATE_TEXT,CREATE_VOICE,CATALOG_NOTE]{
            self.show(id,manage_page);
        }
        for id in [AUDIO_INPUT_LABEL,AUDIO_INPUT_LIST,AUDIO_OUTPUT_LABEL,AUDIO_OUTPUT_LIST,AUDIO_RESCAN,AUDIO_NOTE]{self.show(id,audio_page);}
        self.show(AUDIO_TAB,manage_page);self.show(AUDIO_ACCOUNT_TAB,audio_page);
        for id in [AUDIO_INPUT_LIST,AUDIO_OUTPUT_LIST,AUDIO_RESCAN,AUDIO_TAB,AUDIO_ACCOUNT_TAB]{self.enable(id,settings);}
        for id in [LOGOUT,LOGOUT_ALL,FORGET] {self.enable(id,settings&&(!self.pending||voicing)&&self.after_pending.is_none());}
        for id in [REFRESH,VALUE,CREATE_GROUP,JOIN_GROUP]{self.enable(id,settings&&!self.pending);}
        for id in [CREATE_TEXT,CREATE_VOICE]{self.enable(id,settings&&!self.pending&&self.can_manage);}
        let voice_choice=self.voice_choice().and_then(|i|self.channels.get(i));
        // Retain a fallback text Open control for catalogs containing no voice.
        let selected=voice_choice.or_else(||self.selected_channel.and_then(|i|self.channels.get(i)));
        let action=if let Some(c)=selected.filter(|v|v.voice){
            match self.voice.as_ref(){
                Some(v) if Some(v.key.community)==self.selected&&v.key.channel==c.id=>"Участники",
                Some(_)=>"Сменить голос",None=>"Подключиться"
            }
        }else{"Открыть чат"};
        let already=voice_choice.is_some_and(|c|self.voice.as_ref().is_some_and(|v|v.key.channel==c.id&&Some(v.key.community)==self.selected));
        self.set(OPEN_CHAT,action);self.show(OPEN_CHAT,signed&&selected.is_some()&&!already&&!settings&&!search_page&&!social_page);
        self.enable(OPEN_CHAT,signed&&!self.pending&&self.is_member&&selected.is_some());
        for id in [CHAT_TITLE,CHAT_HISTORY,CHAT_INPUT,CHAT_SEND,CHAT_REFRESH,CHAT_NOTE,CHAT_PROMPT]{self.show(id,chatting);}
        self.show(CHAT_NEW,false);
        self.show(CHAT_BACK,false); // sidebar navigation is always available
        for id in [CHAT_INPUT,CHAT_SEND,CHAT_REFRESH,CHAT_NEW]{self.enable(id,chatting&&!self.pending);}
        self.enable(CHAT_HISTORY,chatting);
        for id in [EMPTY_TITLE,EMPTY_HINT]{self.show(id,empty);}
        if empty{
            let selected_voice=self.selected_channel.and_then(|i|self.channels.get(i)).filter(|c|c.voice);
            self.set(EMPTY_TITLE,&selected_voice.map(|c|format!("Голос · {}",c.name)).unwrap_or_else(||"Выберите канал".into()));
            self.set(EMPTY_HINT,if selected_voice.is_some(){"Нажмите «Подключиться», чтобы войти в выбранный голосовой канал."}
                else{"Выберите текстовый канал или подключитесь к голосу. Новый канал доступен в настройках."});
        }
        for id in [VOICE_TITLE,VOICE_NOTE]{self.show(id,roster_page);}
        self.set(VOICE_NOTE,if wide{"Голос: TLS, не E2EE · Сервер может слышать аудио · Эфир и помощь в «Видео / экран»."}
            else{"Голос: TLS, не E2EE · Сервер может слышать аудио."});
        let show_roster=signed&&(wide||roster_page)&&!media_page;
        self.show(ROSTER_TITLE,show_roster);self.show(VOICE_MEMBERS,show_roster);
        self.set(ROSTER_TITLE,if voicing{"В ГОЛОСЕ"}else{"УЧАСТНИКИ"});

        for id in [VOICE_BAR,VOICE_MIC,VOICE_DEAF,VOICE_NAV,VOICE_LEAVE]{self.show(id,voicing);}
        self.enable(VOICE_NAV,voicing);
        self.set(VOICE_NAV,if roster_page{if self.chat.is_some(){"К чату"}else{"К каналам"}}else{"Участники"});
        self.enable(VOICE_LEAVE,voicing);
        let snapshot=self.voice.as_ref().and_then(|view|view.last.as_ref());
        let ready=snapshot.is_some_and(|s|s.ready&&s.active);
        self.enable(VOICE_MEMBERS,show_roster);
        self.enable(VOICE_MIC,ready&&snapshot.is_some_and(|s|s.desired||(!s.mic_pending&&!s.server_mic)));
        self.enable(VOICE_DEAF,ready);
        let mic_status=match snapshot{
            Some(s) if s.desired&&s.mic_pending=>"МИКРОФОН: включение…",
            Some(s) if s.desired&&s.server_mic=>"МИКРОФОН: ВКЛ.",
            Some(s) if s.mic_pending=>"МИКРОФОН: ВЫКЛ. (ожидание…)",
            _=>"МИКРОФОН: ВЫКЛ."
        };
        if let Some(v)=self.voice.as_ref(){
            let hd=if snapshot.is_some_and(|s|s.ready&&s.codec==crate::voice_protocol::Codec::Wide){" · HD"}else{""};
            self.set(VOICE_BAR,&format!("{mic_status}{hd}\r\n{}{}",if ready{""}else{"Подключение · "},v.label));
        }
        if let Some(s)=snapshot{
            self.set(VOICE_MIC,if s.desired&&s.mic_pending{"Отмена вкл."}else if s.desired{"Микр.: вкл."}else if s.mic_pending{"Ожидание…"}else{"Микр.: выкл."});
            self.set(VOICE_DEAF,if s.deaf{"Звук: выкл."}else{"Звук: вкл."});
        }else{self.set(VOICE_MIC,"Микр.: выкл.");self.set(VOICE_DEAF,"Звук: вкл.");}
        if audio_page{
            if let Some(s)=snapshot.filter(|s|s.ready){
                let rate=|r:Option<u32>|r.map(|n|format!("{n} Гц")).unwrap_or_else(||"выкл.".into());
                self.set(AUDIO_NOTE,&format!("Канал: {} кГц / 40 мс · вход: {} · выход: {} · джиттер ≈{} мс. Смена микрофона выключает его.",
                    s.codec.rate()/1000,rate(s.input_hz),rate(s.output_hz),s.jitter_ms));
            }else{self.set(AUDIO_NOTE,"Смена микрофона выключает его. Включите вручную. При недоступном выводе используется устройство Windows по умолчанию.");}
        }
        let selected_id=self.voice.as_ref().and_then(|v|v.selected);
        let peer=snapshot.and_then(|s|s.participants.iter().find(|p|Some(p.member.user_id)==selected_id&&p.member.user_id!=s.self_id));
        for id in [VOICE_PEER_TITLE,VOICE_PEER_MUTE,VOICE_SLIDER,VOICE_GAIN_TEXT]{
            self.show(id,ready&&show_roster&&peer.is_some());
            self.enable(id,ready&&show_roster&&peer.is_some());
        }
        if let Some(p)=peer{
            self.set(VOICE_PEER_TITLE,&format!("Звук · {}",p.member.username));
            self.set(VOICE_GAIN_TEXT,&format!("{}%",p.volume));
            self.set(VOICE_PEER_MUTE,if p.local_muted{"Включить звук"}else{"Заглушить"});
            SendMessageW(self.child(VOICE_SLIDER),0x405,1,p.volume as isize);
        }
        self.media_controls(voicing,ready);
        self.social_controls(signed);
        self.position_controls();InvalidateRect(self.w,null(),0);
    }
    unsafe fn load_preferences(&mut self,origin:&str,actor:u64){
        if self.prefs_scope.as_ref().is_some_and(|(old,id)|old==origin&&*id==actor){return}
        self.prefs_scope=Some((origin.to_owned(),actor));
        self.prefs_path=preferences::account_path(origin,actor);
        self.prefs=preferences::load(self.prefs_path.as_deref());
    }
    unsafe fn save_preferences(&self){
        if preferences::save(self.prefs_path.as_deref(),&self.prefs).is_err(){
            self.status("Настройки применены, но не удалось сохранить их на этом ПК.");
        }
    }
    unsafe fn refresh_audio_devices(&mut self){
        self.input_devices=audio::devices(true);self.output_devices=audio::devices(false);
        self.render_devices();
    }
    unsafe fn render_devices(&self){
        for (id,list,choice) in [
            (AUDIO_INPUT_LIST,&self.input_devices,self.prefs.route.input.as_deref()),
            (AUDIO_OUTPUT_LIST,&self.output_devices,self.prefs.route.output.as_deref()),
        ]{
            let ctrl=self.child(id);SendMessageW(ctrl,0x184,0,0);
            SendMessageW(ctrl,0x180,0,wide("По умолчанию · Windows").as_ptr() as isize);
            for d in list{SendMessageW(ctrl,0x180,0,wide(&d.name).as_ptr() as isize);}
            let selected=match choice{
                None=>0,
                Some(key)=>list.iter().position(|d|d.key==key).map(|i|i+1).unwrap_or_else(||{
                    SendMessageW(ctrl,0x180,0,wide("Выбранное устройство недоступно").as_ptr() as isize);list.len()+1
                })
            };
            SendMessageW(ctrl,0x186,selected,0);
        }
    }
    unsafe fn choose_audio(&mut self,id:i32,selection:usize){
        let input=id==AUDIO_INPUT_LIST;
        let list=if input{&self.input_devices}else{&self.output_devices};
        let choice=if selection==0{None}else if let Some(d)=list.get(selection-1){Some(d.key.clone())}else{return};
        let current=if input{&mut self.prefs.route.input}else{&mut self.prefs.route.output};
        if *current==choice{return}
        *current=choice;
        if let Some(call)=self.voice.as_ref().and_then(|v|v.call.as_ref()){call.set_route(self.prefs.route.clone());}
        self.status(if input{"Микрофон выбран. Включите его вручную."}else{"Устройство вывода обновлено."});
        self.save_preferences();self.voice_tick();self.enable_controls();
    }
    unsafe fn selected_peer(&self)->Option<u64>{
        let v=self.voice.as_ref()?;let s=v.last.as_ref()?;let peer=v.selected?;
        s.participants.iter().any(|p|p.member.user_id==peer&&peer!=s.self_id).then_some(peer)
    }
    unsafe fn peer_gain(&mut self,volume:u16,save:bool){
        if let Some(peer)=self.selected_peer(){
            if let Some(level)=self.voice.as_ref().and_then(|v|v.call.as_ref()).and_then(|c|c.user_volume(peer,volume)){
                self.prefs.remember(peer,level);if save{self.save_preferences();}
                self.voice_tick();
            }
        }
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
        self.close_social();
        if self.pending||!self.is_member||self.user.is_none(){return}
        let Some(community)=self.selected else{return};
        let Some(channel)=self.selected_channel.and_then(|i|self.channels.get(i)).filter(|c|c.voice)else{return};
        let key=ChannelKey{community,channel:channel.id};
        let group=self.groups.iter().find(|g|g.id==community).map(|g|g.name.as_str()).unwrap_or("");
        let label=format!("{group} / {}",channel.name);
        if let Some(v)=self.voice.as_ref(){
            if v.key==key {
                self.leave_media_page();self.voice_page=true;self.settings_open=false;self.enable_controls();
            }else{
                // Explicitly terminate the previous channel first. A second
                // click joins the new one; avoid racing the single-session cap.
                self.close_voice();
                self.status("Предыдущий голос завершён. Нажмите «Войти в голос», чтобы подключиться к новому каналу.");
            }
            return;
        }
        self.settings_open=false;
        self.set(VOICE_TITLE,&format!("Голос · {label}"));
        self.voice=Some(VoiceView{key,label,call:None,last:None,selected:None});
        self.voice_page=true;
        SendMessageW(self.child(VOICE_MEMBERS),0x184,0,0);
        self.submit(Operation::VoiceTicket(key),"Подключение к голосовому каналу…");
        if !self.pending{self.close_voice();}
    }
    unsafe fn close_voice(&mut self){
        self.close_media();
        KillTimer(self.w,VOICE_TIMER);
        // Drop sets a shared cancellation flag immediately (never waits for
        // a socket/driver on the UI thread).
        self.voice=None;
        self.voice_page=false;
        self.set(VOICE_BAR,"");
        self.set(VOICE_TITLE,"");
        SendMessageW(self.child(VOICE_MEMBERS),0x184,0,0);
        self.render_idle_roster();self.enable_controls();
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
                    format!("{}    ·    {} · {}%",p.member.username,if p.local_muted{"локально выкл."}else if p.member.mic{"микр. вкл."}else{"микр. выкл."},p.volume)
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
            if !self.pending || snapshot.status!=snapshot.codec.ready_status() { self.status(snapshot.status); }
        }
        if let Some(view)=self.voice.as_mut(){view.last=Some(snapshot);}
        self.enable_controls();
    }
    unsafe fn open_chat(&mut self) {
        self.close_social();
        if self.pending || !self.is_member || self.user.is_none() { return; }
        let Some(community)=self.selected else {return;};
        let Some(channel)=self.selected_channel.and_then(|i|self.channels.get(i)).filter(|c|!c.voice) else {return;};
        let key=ChannelKey{community,channel:channel.id};
        let group=self.groups.iter().find(|g|g.id==community).map(|g|g.name.as_str()).unwrap_or("");
        let title=format!("{group} / # {}",channel.name);
        let prompt=format!("Написать в # {}",channel.name);
        if self.voice.as_ref().is_some_and(|v|v.key.community!=community){self.close_voice();}
        self.leave_media_page();self.voice_page=false;self.settings_open=false;
        if self.chat.as_ref().is_some_and(|chat|chat.key==key){self.enable_controls();return;}
        SendMessageW(self.child(CHAT_HISTORY),0x184,0,0);self.chat_rows.clear();
        self.chat=Some(Chat{key,messages:Vec::new()});
        self.set(CHAT_TITLE,&title);
        self.set(CHAT_PROMPT,&prompt);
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
        SendMessageW(self.child(CHAT_HISTORY),0x184,0,0);self.chat_rows.clear();
        self.clear_edit(CHAT_INPUT);
        self.render_idle_roster();self.enable_controls();
    }
    unsafe fn render_messages(&mut self) {
        let list=self.child(CHAT_HISTORY);
        SendMessageW(list,0x184,0,0);
        self.chat_rows.clear();
        if let Some(chat)=&self.chat{
            let mut previous=None;
            for m in &chat.messages{
                let (timestamp,_)=local_message_time(m.created_at);
                let grouped=grouped_message(previous,m);
                previous=Some(m);
                for (i,body) in theme::split_message(&m.text,self.layout.main_w).into_iter().enumerate(){
                    self.chat_rows.push(Box::new(ChatRow{message_id:m.id,username:m.username.clone(),timestamp:timestamp.clone(),
                        body,own:self.user.as_ref().is_some_and(|user|user.id==m.sender_id),continuation:i!=0||grouped}));
                }
            }
            for (i,row) in self.chat_rows.iter().enumerate(){
                SendMessageW(list,0x180,0,(&**row as *const ChatRow) as isize);
                SendMessageW(list,0x1a0,i,theme::measure_row(list,row) as isize);
            }
            if !self.chat_rows.is_empty(){SendMessageW(list,0x197,self.chat_rows.len()-1,0);}
        }
        self.render_idle_roster();
    }
    unsafe fn load_messages(&mut self) {
        if self.pending { return; }
        if let Some(chat)=self.chat.as_mut() {
            let key=chat.key;
            // Do not display an old history as a successful new authorized read.
            chat.messages.clear();
            SendMessageW(self.child(CHAT_HISTORY),0x184,0,0);self.chat_rows.clear();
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
        self.clear_social();
        self.close_voice();self.close_chat();
        if self.pending{
            self.after_pending=Some((op,label));
            self.status(label);self.enable_controls();
        }else{self.submit(op,label);}
    }
    unsafe fn pick_group(&mut self,group:u64){
        self.close_social();
        if self.search_open{self.close_search();}
        if let Some(index)=self.groups.iter().position(|g|g.id==group){SendMessageW(self.child(GROUPS),0x186,index,0);}
        if self.selected==Some(group)&&self.chat.is_some(){
            self.leave_media_page();self.settings_open=false;self.voice_page=false;self.enable_controls();return;
        }
        let leaving=self.voice.as_ref().is_some_and(|v|v.key.community!=group);
        if leaving{self.close_voice();}
        self.close_chat();self.settings_open=false;self.voice_page=false;
        self.selected=Some(group);self.clear_channels();
        self.submit(Operation::Detail(group),if leaving{"Голос завершён. Загрузка другого сообщества…"}else{"Загрузка каналов…"});
    }
    unsafe fn command(&mut self,id:i32,code:usize) {
        if self.social_command(id,code){return}
        if id==PERF_GAME&&code==0&&self.user.is_some(){self.cycle_game();return}
        if id==ROOM_SEARCH&&code==0{self.open_search();return}
        if id==ROOM_CLOSE&&code==0&&self.search_open{self.close_search();return}
        if id==ROOM_QUERY&&code==0x300&&self.search_open{self.refresh_search();return}
        if id==ROOM_RESULTS&&self.search_open&&(code==1||code==2){
            if code==2{self.open_search_hit();}else{self.enable(ROOM_OPEN,!self.pending&&SendMessageW(self.child(ROOM_RESULTS),0x188,0,0)>=0);}return
        }
        if id==ROOM_OPEN&&code==0{self.open_search_hit();return}
        if self.media_command(id,code){return;}
        if id==VOICE_LEAVE && code==0 && self.voice.is_some(){
            self.close_voice();self.status("Вы вышли из голосового канала.");return;
        }
        if id==VOICE_MEMBERS && code==1 {
            let index=SendMessageW(self.child(VOICE_MEMBERS),0x188,0,0) as usize;
            if let Some(view)=self.voice.as_mut(){
                view.selected=view.last.as_ref().and_then(|s|s.participants.get(index).filter(|p|p.member.user_id!=s.self_id)).map(|p|p.member.user_id);
                if view.selected.is_none(){SendMessageW(self.child(VOICE_MEMBERS),0x186,usize::MAX,0);}
            }
            self.enable_controls();return;
        }
        // These commands remain usable even while the account worker waits
        // for a text-history/send HTTP response. Muting and leaving are local
        // actions, never serialized behind unrelated HTTP.
        if code==0 && self.voice.is_some(){
            match id {
                VOICE_NAV=>{
                    self.close_social();
                    if self.search_open{self.close_search();}self.leave_media_page();self.settings_open=false;self.voice_page=!self.voice_page;self.enable_controls();return;
                },
                VOICE_MIC=>{
                    if let Some(call)=self.voice.as_ref().and_then(|v|v.call.as_ref()){let _=call.toggle_mic();}
                    self.voice_tick();return;
                },
                VOICE_DEAF=>{
                    if let Some(call)=self.voice.as_ref().and_then(|v|v.call.as_ref()){call.toggle_deaf();}
                    self.voice_tick();return;
                },
                VOICE_PEER_MUTE=>{
                    if let Some(peer)=self.selected_peer(){
                        if let Some(level)=self.voice.as_ref().and_then(|v|v.call.as_ref()).and_then(|c|c.user_mute(peer)){
                            self.prefs.remember(peer,level);self.save_preferences();
                        }
                    }
                    self.voice_tick();return;
                },
                _=>{}
            }
        }
        if code==0&&self.user.is_some()&&matches!(id,SETTINGS|RAIL_PLUS){
            self.close_social();
            if self.search_open{self.close_search();}self.leave_media_page();
            self.settings_open=if id==RAIL_PLUS{true}else{!self.settings_open};
            self.audio_settings=id==SETTINGS&&self.settings_open;
            if self.audio_settings{self.refresh_audio_devices();}
            self.enable_controls();return;
        }
        if self.settings_open&&self.user.is_some(){
            if id==AUDIO_TAB&&code==0{self.audio_settings=true;self.refresh_audio_devices();self.enable_controls();return}
            if id==AUDIO_ACCOUNT_TAB&&code==0{self.audio_settings=false;self.enable_controls();return}
            if id==AUDIO_RESCAN&&code==0{self.refresh_audio_devices();self.status("Список устройств обновлён.");self.enable_controls();return}
            if self.audio_settings&&matches!(id,AUDIO_INPUT_LIST|AUDIO_OUTPUT_LIST)&&code==1{
                self.choose_audio(id,SendMessageW(self.child(id),0x188,0,0) as usize);return
            }
        }
        if code==0 && self.after_pending.is_none() && (!self.pending||self.voice.is_some()) {
            match id{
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
        if id==CHAT_HISTORY&&code==2{
            let index=SendMessageW(self.child(CHAT_HISTORY),0x188,0,0) as usize;
            if let Some(row)=self.chat_rows.get(index){
                if let Some(message)=self.chat.as_ref().and_then(|chat|chat.messages.iter().find(|m|m.id==row.message_id)){
                    self.status(if copy_invite(self.w,&message.text){"Сообщение скопировано."}else{"Не удалось скопировать сообщение."});
                }
            }
            return
        }
        if self.pending { return; }
        if id == GROUPS && code == 1 {
            let sel = SendMessageW(self.child(GROUPS),0x188,0,0);
            if let Some(group) = self.groups.get(sel as usize).map(|g| g.id) {
                self.pick_group(group);
            }
            return;
        }
        if matches!(id,CHANNELS|VOICE_CHANNELS) && (code==1 || code==2) {
            self.close_social();
            if self.search_open{self.close_search();}
            let row=SendMessageW(self.child(id),0x188,0,0) as usize;
            let voice=id==VOICE_CHANNELS;
            self.selected_channel=self.channels.iter().enumerate().filter(|(_,c)|c.voice==voice).nth(row).map(|(i,_)|i);
            if voice{
                self.selected_voice=self.selected_channel;self.enable_controls();
                if code==2{self.open_voice();}
            }else if self.selected_channel.is_some(){self.open_chat();}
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
            OPEN_CHAT=>{
                if let Some(i)=self.voice_choice(){
                    self.selected_channel=Some(i);self.open_voice();
                }else{self.open_selected();}
            },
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
        self.channels.clear(); self.selected_channel=None;self.selected_voice=None;
        self.set(ROLE,"");
        SendMessageW(self.child(CHANNELS),0x184,0,0);
        SendMessageW(self.child(VOICE_CHANNELS),0x184,0,0);
    }
    unsafe fn clear_groups(&mut self) {
        self.loaded_catalog.clear();
        self.groups.clear(); self.selected = None;
        SendMessageW(self.child(GROUPS),0x184,0,0);
        self.clear_channels();
    }
    unsafe fn clear_account(&mut self) {
        self.clear_social();
        self.user=None;
        self.prefs=Preferences::default();self.prefs_path=None;self.prefs_scope=None;
        self.input_devices.clear();self.output_devices.clear();self.audio_settings=false;
        self.settings_open=false;self.retry=None;self.search_open=false;self.search_target=None;self.search_hits.clear();self.clear_edit(ROOM_QUERY);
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
                self.loaded_catalog.remove(&request.key.community);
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
        let social_request=self.social.pending.take();
        if let Some((op,label))=self.after_pending.take(){
            // The user left/revoked the session while a text HTTP request
            // was in progress. Never restore stale reply state or media.
            drop(reply);self.submit(op,label);return;
        }
        self.user = reply.user;
        if let Some(user) = self.user.as_ref() {
            self.set(ACTOR,&user.username);
            if let Some(origin) = reply.origin { let actor=user.id;self.set(SERVER,&origin);self.load_preferences(&origin,actor); }
        } else {
            self.clear_account();
        }
        let mut next = None;
        match reply.result {
            Err(e) => {
                if let Some(request)=social_request.filter(|_|self.user.is_some()){
                    self.social_reply(request,Err(e));
                }else if let Some(request)=reply.chat_request.filter(|_|self.user.is_some()) {
                    self.chat_error(request,e);
                } else if reply.media_request.is_some(){
                    self.media.ticket_pending=false;self.media.status=e.message().into();
                } else if let Some(key)=reply.voice_request {
                    if self.voice.as_ref().is_some_and(|v|v.key==key){self.close_voice();self.status(e.message());}
                } else {
                    if let Some(hit)=self.search_target.take(){self.loaded_catalog.remove(&hit.group);}
                    self.status(e.message());
                }
            }
            Ok(Update::Social(update))=>{if let Some(request)=social_request.filter(|_|self.user.is_some()){self.social_reply(request,Ok(update));}},
            Ok(Update::SignedIn) => { next = Some((Operation::Refresh,"Вход выполнен. Загрузка сообществ…")); }
            Ok(Update::LoggedOut) => self.status("Вы вышли из аккаунта."),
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
                    if self.chat.as_ref().is_some_and(|v|v.key.community!=group){self.close_chat();}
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
                if self.is_member{self.loaded_catalog.insert(detail.community.id,self.channels.clone());}else{self.loaded_catalog.remove(&detail.community.id);}
                if self.voice.as_ref().is_some_and(|v|v.key.community!=detail.community.id || !self.is_member ||
                    !self.channels.iter().any(|channel|channel.id==v.key.channel&&channel.voice)){
                    self.close_voice();
                }
                if self.chat.as_ref().is_some_and(|v|v.key.community!=detail.community.id||!self.is_member||
                    !self.channels.iter().any(|c|c.id==v.key.channel&&!c.voice)){self.close_chat();}
                self.selected_channel=self.channels.iter().position(|channel|!channel.voice).or_else(||(!self.channels.is_empty()).then_some(0));
                self.selected_voice=self.channels.iter().position(|channel|channel.voice);
                let requested=self.search_target.take().filter(|hit|hit.group==detail.community.id);
                let mut nav_voice=false;let mut nav_missing=false;
                if let Some(hit)=requested.as_ref(){
                    let index=if self.is_member{self.channels.iter().position(|c|Some(c.id)==hit.channel&&c.voice==hit.voice)}else{None};
                    self.selected_channel=index;
                    if let Some(i)=index{if hit.voice{self.selected_voice=Some(i);nav_voice=true;}}
                    else{nav_missing=true;}
                }
                self.rebuild_channels();
                if let Some(draft)=&self.retry {
                    if draft.key.community==detail.community.id &&
                        (!self.is_member || !self.channels.iter().any(|c| c.id==draft.key.channel && !c.voice)) {
                        self.retry=None;
                    }
                }
                self.status(if nav_missing{"Выбранный канал больше недоступен."}else if nav_voice{"Голосовой канал выбран. Подключитесь вручную."}
                    else if self.is_member { "Каналы обновлены." }
                    else { "Для переписки нужно вступить в сообщество." });
                self.render_idle_roster();
                if self.is_member&&!self.settings_open&&!self.voice_page&&!self.search_open&&!self.social.visible()&&!nav_voice&&!nav_missing&&self.chat.is_none()&&
                    self.selected_channel.and_then(|i|self.channels.get(i)).is_some_and(|c|!c.voice) {
                    self.open_chat();
                }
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
            Ok(Update::MediaTicket(ticket))=>{self.media_ticket(ticket);}
            Ok(Update::VoiceTicket(ticket))=>{
                if self.user.as_ref().is_some_and(|a|a.id==ticket.self_id) &&
                    self.voice.as_ref().is_some_and(|v|v.key==ticket.key&&v.call.is_none()) {
                    if SetTimer(self.w,VOICE_TIMER,100,0)==0 {
                        self.close_voice();self.status("Не удалось запустить голосовой режим.");
                    } else {
                        match Call::start(ticket,self.prefs.route.clone(),&self.prefs.levels) {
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
        if self.search_open{self.refresh_search();}
        self.enable_controls();
        if let Some((op,label)) = next { self.submit(op,label); }
    }
}

unsafe extern "system" fn procedure(w: H,msg:u32,wp:usize,lp:isize)->isize {
    match msg {
        0x14 => return 1, // WM_ERASEBKGND
        0xf => {
            let mut ps:Paint=zeroed();let dc=BeginPaint(w,&mut ps);
            PANEL.with(|p|if let Ok(slot)=p.try_borrow(){if let Some(a)=slot.as_ref(){theme::background(a,dc);return;}}
                else{theme::raw_fill(dc,ps.area,theme::MAIN);});
            EndPaint(w,&ps);return 0;
        }
        0x24 if lp!=0=>{
            let info=&mut *(lp as *mut MinMaxInfo);
            let mut r=Rect{left:0,top:0,right:px(760),bottom:px(560)};
            AdjustWindowRect(&mut r,WINDOW_STYLE,0);
            info.min_track=Point{x:r.right-r.left,y:r.bottom-r.top};
            #[cfg(test)] if TEST_DPI.with(|d|d.get())!=0 {info.max_track=Point{x:4096,y:3072};}
            return 0;
        }
        5=>{PANEL.with(|p|if let Ok(mut slot)=p.try_borrow_mut(){if let Some(a)=slot.as_mut(){a.relayout();a.performance_tick(true);a.enable_controls();}});}
        0x2c if lp!=0=>{theme::measure(w,&mut *(lp as *mut theme::Measure));return 1;}
        0x2b if lp!=0=>{
            let item=&*(lp as *const Draw);
            if item.kind==4{theme::button(item,RENDER_CONTEXT.with(|c|c.get()));} // ODT_BUTTON
            else {
                let fonts=PANEL.with(|p|p.try_borrow().ok().and_then(|slot|slot.as_ref().map(|a|(a.bold,a.small))));
                let plain=SendMessageW(item.hwnd,0x31,0,0) as H;
                let (bold,small)=fonts.unwrap_or((plain,plain));
                theme::list(item,bold,small);
            }
            return 1;
        }
        0x132|0x133|0x134|0x135|0x138=>{
            let id=GetDlgCtrlID(lp as H);
            let context=RENDER_CONTEXT.with(|c|c.get());
            let c=theme::control_background(id,context);
            let fg=if matches!(id,STATUS|CHAT_NOTE|VOICE_NOTE|CHANNEL_LABEL|VOICE_CHANNEL_LABEL|ROSTER_TITLE|SETTINGS_NOTE|LOGIN_HINT|CHAT_PROMPT|AUDIO_NOTE|VOICE_GAIN_TEXT|PERF_RAM|PERF_NET|ROOM_HINT|ROOM_QUERY_LABEL|GAME_NOTE|SOCIAL_LOOK_LABEL|SOCIAL_NOTE|SOCIAL_SELECTED_NOTE|PROFILE_USER|PROFILE_DISPLAY_LABEL|PROFILE_ABOUT_LABEL|DM_PRIVACY|DM_PROMPT){theme::MUTED}else{theme::TEXT};
            SetBkColor(wp,theme::rgb(c));SetTextColor(wp,theme::rgb(fg));SetDCBrushColor(wp,theme::rgb(c));
            return GetStockObject(18) as isize;
        }
        0x4e if lp!=0=>{
            let notify=&*(lp as *const theme::Notify);
            if notify.id==VOICE_SLIDER as usize&&notify.code==-12{
                let custom=&*(lp as *const theme::CustomDraw);
                if custom.stage==1{
                    theme::draw_slider(custom,RENDER_CONTEXT.with(|c|c.get()));return 4; // CDRF_SKIPDEFAULT
                }
            }
        }
        0x114 if lp!=0&&GetDlgCtrlID(lp as H)==VOICE_SLIDER=>{
            let gain=SendMessageW(lp as H,0x400,0,0).clamp(0,200) as u16;
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.peer_gain(gain,(wp&0xffff)!=5);}});
            return 0;
        }
        0x200=>{
            let x=(lp as u16 as i16) as i32;let y=((lp>>16) as u16 as i16) as i32;
            PANEL.with(|p|if let Ok(a)=p.try_borrow(){if let Some(a)=a.as_ref(){a.media_pointer(x,y);}});
        }
        0x202|0x205=>{
            let x=(lp as u16 as i16) as i32;let y=((lp>>16) as u16 as i16) as i32;
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.media_click(x,y,msg==0x205);}});
        }
        0x20a=>{
            let mut pt=Point{x:(lp as u16 as i16) as i32,y:((lp>>16) as u16 as i16) as i32};
            if media_ui::screen_to_client(w,&mut pt){PANEL.with(|p|if let Ok(a)=p.try_borrow(){if let Some(a)=a.as_ref(){a.media_scroll(pt.x,pt.y,((wp>>16) as u16 as i16)/120);}});}
        }
        0x1c if wp==0=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){
                if !a.media.host_desktop_waiting_or_active(){a.media_revoke();}
                a.performance_tick(true);
                if a.media.preview.is_some()&&!a.media.publishing(){a.stop_media_capture();}
                a.enable_controls();
            }});
        }
        0x1c if wp!=0=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.performance_tick(true);}});
        }
        0x312 if wp==media_ui::MEDIA_HOTKEY as usize=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.stop_media_capture();}});return 0
        }
        media_ui::MEDIA_ARM_MESSAGE=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.media_arm();}});return 0
        }
        media_ui::MEDIA_OVERRIDE_MESSAGE=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.desktop_local_override();}});return 0
        }
        0x7e|0x218|0x2b1=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.desktop_local_override();}});
        }
        media_ui::MEDIA_STOP_MESSAGE=>{
            PANEL.with(|p|if let Ok(mut a)=p.try_borrow_mut(){if let Some(a)=a.as_mut(){a.stop_media_capture();}});
            return 0
        }
        0x10 => { // close primary: terminate, not a hidden process/session
            DestroyWindow(w);
            return 0;
        }
        0x2 => { RENDER_CONTEXT.with(|c|c.set((false,false,false))); KillTimer(w,TIMER); KillTimer(w,VOICE_TIMER); KillTimer(w,MEDIA_TIMER); KillTimer(w,PERF_TIMER); PANEL.with(|p| { if let Ok(mut state)=p.try_borrow_mut() { state.take(); } }); #[cfg(not(test))] PostQuitMessage(0); return 0; }
        0x111 | 0x113 => {
            PANEL.with(|p| {
                if let Ok(mut state)=p.try_borrow_mut() { if let Some(a)=state.as_mut() {
                    if msg==0x113 && wp==TIMER { a.tick(); }
                    else if msg==0x113 && wp==VOICE_TIMER { a.voice_tick(); }
                    else if msg==0x113 && wp==MEDIA_TIMER { a.media_tick(); }
                    else if msg==0x113 && wp==PERF_TIMER { a.performance_tick(false); a.social_tick(); }
                    else if msg==0x111 { a.command((wp & 0xffff) as i32,wp>>16); }
                } }
            }); return 0;
        }
        _ => {}
    }
    DefWindowProcW(w,msg,wp,lp)
}

pub unsafe fn open() -> bool {
    if let Some(w) = PANEL.with(|p| p.borrow().as_ref().map(|p| p.w)) {
        ShowWindow(w,9); SetForegroundWindow(w);
        PANEL.with(|p| { if let Some(panel)=p.borrow_mut().as_mut() { if panel.user.is_some() && !panel.pending {
            panel.submit(Operation::Refresh,"Проверка сессии и загрузка сообществ…");
        } } });
        return true;
    }
    let inst = GetModuleHandleW(null());
    let name = wide("TaktAccountsPanel01");
    let class = Class { style:3, proc:procedure, cls:0, win:0, instance:inst, icon:crate::ui::app_icon(inst),
        cursor:LoadCursorW(0,32512), brush:0, menu:null(), name:name.as_ptr() };
    RegisterClassW(&class);
    let mut r = Rect {left:0,top:0,right:px(WINDOW_WIDTH),bottom:px(WINDOW_HEIGHT)};
    AdjustWindowRect(&mut r,WINDOW_STYLE,0);
    let mut info = MonitorInfo { size:std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
    let area = if GetMonitorInfoW(MonitorFromWindow(0,1),&mut info)!=0 { info.work }
        else { Rect {left:0,top:0,right:GetSystemMetrics(0),bottom:GetSystemMetrics(1)} };
    let width=(r.right-r.left).min(area.right-area.left);
    let height=(r.bottom-r.top).min(area.bottom-area.top);
    let x=area.left+(area.right-area.left-width)/2;
    let y=area.top+(area.bottom-area.top-height)/2;
    let w = CreateWindowExW(0x00010000,name.as_ptr(),wide("Такт").as_ptr(),WINDOW_STYLE,
        x,y,width,height,0,0,inst,0);
    if w==0 { return false; }
    dark_bar(w);
    if let Some(mut state)=Panel::new(w) {
        state.performance_tick(true);state.enable_controls();
        SetTimer(w,PERF_TIMER,1000,0);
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
            assert_eq!(p.read(DEFAULT_SERVER), "Сервер: Takt");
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
            assert_eq!(panel.read(OPEN_CHAT),"Подключиться");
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
            assert!(visible(&p,VOICE_MEMBERS)&&visible(&p,VOICE_BAR)&&visible(&p,CHANNELS));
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
    fn same_community_chat_keeps_explicit_media_and_stop_then_leave_cancels_it(){
        unsafe{
            use crate::{group_media::MediaCall,media_protocol::{Kind,Person,Roster,Stream},video_capture::{Preview,Profile,Target},screen::Frame};
            use std::sync::Arc;
            let(w,mut p,rx,voice)=fixture();
            let key=p.voice.as_ref().unwrap().key;
            let target=Target::Camera(crate::video_camera::CameraInfo{name:"Synthetic camera".into(),key:"fixture-only".into()});
            let preview=Arc::new(Preview::fixture(target,Profile::Economy,Frame::from_bgrx(320,180,vec![32;320*180*4].into_boxed_slice()).unwrap()));
            let roster=Roster{people:vec![Person{id:3,username:"alice".into()}],streams:vec![Stream{id:7,owner:3,kind:Kind::Camera,width:320,height:180,fps:2,control:false,controller:0,profile:crate::video_codec::WireProfile::Legacy,desktop:false,desktop_controller:0,desktop_armed:false}]};
            let(call,probe)=MediaCall::fixture(key,3,roster,Some(preview.clone()));
            p.media.call=Some(call);p.media.key=Some(key);p.media.page=true;p.media.preview=Some(preview.clone());
            p.media_tick();assert!(probe.snapshot().active&&probe.snapshot().publishing==Some(7)&&visible(&p,MEDIA_STOP));
            p.selected_channel=Some(1);p.open_selected();assert!(matches!(rx.recv().unwrap(),Operation::Messages(_)));
            assert!(!p.media.page&&visible(&p,CHAT_INPUT)&&visible(&p,MEDIA_STOP)&&probe.snapshot().active&&!preview.stopping());
            p.command(MEDIA_STOP,0);assert!(preview.stopping()&&probe.snapshot().publishing.is_none()&&voice.snapshot().active);
            p.command(VOICE_LEAVE,0);assert!(!probe.snapshot().active&&!voice.snapshot().active);
            cleanup(w,p);
        }
    }
    #[test]
    fn authorized_named_search_selects_exact_voice_without_joining_and_preserves_current_call(){
        unsafe{
            let(w,mut p,rx,probe)=fixture();
            p.loaded_catalog.insert(5,p.channels.clone());
            p.loaded_catalog.insert(6,vec![Channel{id:19,name:"Games".into(),voice:false},Channel{id:20,name:"Lounge".into(),voice:true}]);
            p.command(ROOM_SEARCH,0);p.set(ROOM_QUERY,"  SECOND  VOICE ");p.command(ROOM_QUERY,0x300);
            assert_eq!(p.search_hits.len(),1);assert_eq!(p.search_hits[0].channel,Some(10));
            p.command(ROOM_OPEN,0);assert_eq!(p.selected_voice,Some(3));assert!(probe.snapshot().active&&p.voice.is_some());
            assert!(rx.try_recv().is_err()&&!p.search_open);
            p.command(ROOM_SEARCH,0);p.set(ROOM_QUERY,"gaMES");p.command(ROOM_QUERY,0x300);
            let row=p.search_hits.iter().position(|h|h.group==5&&h.channel==Some(9)).unwrap();
            SendMessageW(p.child(ROOM_RESULTS),0x186,row,0);p.command(ROOM_OPEN,0);
            assert!(matches!(rx.recv().unwrap(),Operation::Messages(ChannelKey{community:5,channel:9})));
            assert!(probe.snapshot().active&&p.chat.as_ref().is_some_and(|c|c.key.channel==9));
            p.pending=false;KillTimer(w,TIMER);
            p.command(ROOM_SEARCH,0);p.set(ROOM_QUERY,"louNGE");p.command(ROOM_QUERY,0x300);
            let row=p.search_hits.iter().position(|h|h.group==6&&h.channel==Some(20)).unwrap();
            SendMessageW(p.child(ROOM_RESULTS),0x186,row,0);p.command(ROOM_OPEN,0);
            assert!(matches!(rx.recv().unwrap(),Operation::Detail(6)));assert!(!probe.snapshot().active);
            // Fresh detail (not stale cached channel) authorizes exact navigation.
            let (tx,r)=mpsc::channel();p.replies=r;
            tx.send(Reply{user:p.user.clone(),origin:None,chat_request:None,voice_request:None,media_request:None,
                result:Ok(Update::Detail(Detail{community:p.groups[1].clone(),channels:vec![
                    Channel{id:19,name:"Games".into(),voice:false},Channel{id:20,name:"Lounge".into(),voice:true}]}))}).unwrap();
            p.tick();
            assert_eq!(p.selected,Some(6));assert_eq!(p.selected_voice,Some(1));
            assert!(p.voice.is_none()&&rx.try_recv().is_err()&&p.search_target.is_none());
            cleanup(w,p);
        }
    }
    #[test]
    fn game_mode_applies_to_auto_capture_but_named_assistance_releases_limiter(){
        unsafe{
            use crate::{group_media::MediaCall,media_protocol::{Kind,Person,Roster,Stream,Control,Request},video_capture::{Preview,Profile,Target},screen::Frame};
            use std::sync::Arc;
            let(w,mut p,_rx,voice)=fixture();let key=p.voice.as_ref().unwrap().key;
            let preview=Arc::new(Preview::fixture(Target::Monitor{monitor:0,device:"fixture-only".into(),rect:Rect{left:0,top:0,right:640,bottom:360}},
                Profile::Auto,Frame::from_bgrx(320,180,vec![0;320*180*4].into_boxed_slice()).unwrap()));
            let roster=Roster{people:vec![Person{id:3,username:"alice".into()},Person{id:4,username:"bobby".into()}],
                streams:vec![Stream{id:7,owner:3,kind:Kind::Screen,width:320,height:180,fps:3,control:true,controller:0,profile:crate::video_codec::WireProfile::Legacy,desktop:true,desktop_controller:0,desktop_armed:false}]};
            let(call,probe)=MediaCall::fixture_version(key,3,roster,Some(preview.clone()),3);
            p.media.call=Some(call);p.media.key=Some(key);p.media.page=true;p.media.preview=Some(preview.clone());
            p.game_mode=GameMode::On;p.game_active=true;p.media_tick();assert!(preview.conserving()&&voice.snapshot().active);
            probe.receive(Control::DesktopRequest(Request{stream:7,id:8,requester:4,name:"bobby".into()}));
            p.media_tick();assert!(!preview.conserving()&&p.media.assistance_active()&&visible(&p,MEDIA_ALLOW));
            p.media_revoke();p.media_tick();assert!(preview.conserving());
            p.game_mode=GameMode::Off;p.game_active=false;p.media_tick();assert!(!preview.conserving()&&voice.snapshot().active);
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
    fn signout_and_revoke_stop_call_even_with_pending_text_and_no_legacy_route(){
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
            assert_eq!(p.child(137),0); // formerly reachable Personal Room.
            p.command(137,0);assert!(probe.snapshot().active&&p.voice.is_some()); // stale control ID no-op
            cleanup(w,p);assert!(!probe.snapshot().active);
            let(w,p,_rx,probe)=fixture();cleanup(w,p);assert!(!probe.snapshot().active);
        }
    }
}

#[cfg(test)]
mod approved_theme_render {
    use super::*;
    use crate::voice_protocol::Participant;
    use std::io::Write;
    #[link(name="user32")]
    extern "system" {
        fn GetDC(w:H)->H;
        fn ReleaseDC(w:H,d:H)->i32;
        fn GetWindowLongW(w:H,index:i32)->i32;
        fn MapWindowPoints(from:H,to:H,r:*mut Rect,n:u32)->i32;
    }
    #[link(name="gdi32")]
    extern "system" {
        fn SetViewportOrgEx(d:H,x:i32,y:i32,old:usize)->i32;
        fn SaveDC(d:H)->i32;
        fn RestoreDC(d:H,id:i32)->i32;
        fn GetDIBits(d:H,b:H,start:u32,n:u32,bytes:*mut u8,info:*mut u32,usage:u32)->i32;
        fn GetPixel(d:H,x:i32,y:i32)->u32;
    }
    unsafe fn hidden(w:i32,h:i32,dpi:i32)->H{
        TEST_DPI.with(|d|d.set(dpi));
        let instance=GetModuleHandleW(null());
        let name=wide("TaktApprovedThemeFixture");
        let class=Class{style:3,proc:procedure,cls:0,win:0,instance,icon:0,cursor:LoadCursorW(0,32512),brush:0,menu:null(),name:name.as_ptr()};
        RegisterClassW(&class);
        let mut r=Rect{left:0,top:0,right:px(w),bottom:px(h)};
        AdjustWindowRect(&mut r,WINDOW_STYLE,0);
        let hwnd=CreateWindowExW(0,name.as_ptr(),wide("Takt theme fixture").as_ptr(),WINDOW_STYLE,0,0,
            r.right-r.left,r.bottom-r.top,0,0,instance,0);
        assert_ne!(hwnd,0);
        let p=Panel::new(hwnd).unwrap();p.enable_controls();
        PANEL.with(|a|*a.borrow_mut()=Some(p));hwnd
    }
    unsafe fn synthetic(call:bool,roster_page:bool){
        PANEL.with(|a|{
            let mut slot=a.borrow_mut();let p=slot.as_mut().unwrap();
            p.user=Some(Actor{id:1,username:"alex".into(),is_owner:false});
            p.groups=vec![
                Community{id:1,name:"Свои".into(),role:"member".into()},
                Community{id:2,name:"Игровая".into(),role:"member".into()},
                Community{id:3,name:"Друзья".into(),role:"member".into()},
            ];
            for g in &p.groups{SendMessageW(p.child(GROUPS),0x180,0,wide(&g.name).as_ptr() as isize);}
            SendMessageW(p.child(GROUPS),0x186,0,0);
            p.selected=Some(1);p.is_member=true;p.can_manage=true;
            p.channels=vec![
                Channel{id:2,name:"общий".into(),voice:false},
                Channel{id:3,name:"игры".into(),voice:false},
                Channel{id:4,name:"мемы".into(),voice:false},
                Channel{id:5,name:"Гостиная".into(),voice:true},
                Channel{id:6,name:"Катка".into(),voice:true},
            ];
            p.selected_channel=Some(0);p.selected_voice=Some(3);p.rebuild_channels();
            let fixture_now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
            p.chat=Some(Chat{key:ChannelKey{community:1,channel:2},messages:[
                (2,"mira","Кто сегодня играет?"),
                (3,"murad","Я уже в гостиной. Заходите!"),
                (1,"alex","Через пару минут буду на связи."),
                (2,"mira","Отлично, начинаем вечернюю катку."),
                (3,"murad","Открыл голосовой канал. Чат теперь можно читать, не выходя из звонка."),
                (1,"alex","Очень удобно. Встретимся в голосе."),
                (2,"mira","Готова!"),
                (2,"mira","Запускаю игру 🎮"),
                (3,"murad","Пойдём?"),
            ].iter().enumerate().map(|(i,(sender,user,body))|Message{id:i as u64+1,sender_id:*sender,
                username:(*user).into(),text:(*body).into(),created_at:fixture_now-900+(if i==7{6}else{i}) as u64*60}).collect()});
            p.set(CHAT_TITLE,"# общий");p.set(CHAT_PROMPT,"Написать в # общий");
            p.status("Сегодня · Сообщения сообщества");
            p.set(CHAT_INPUT,"");
            if call{
                let key=ChannelKey{community:1,channel:5};
                let(c,_)=Call::fixture_members(key,1,vec![
                    Participant{user_id:1,stream_id:9,username:"alex".into(),mic:false},
                    Participant{user_id:2,stream_id:11,username:"mira".into(),mic:true},
                    Participant{user_id:3,stream_id:12,username:"murad".into(),mic:false},
                ]);
                p.voice=Some(VoiceView{key,label:"Свои / Гостиная".into(),call:Some(c),last:None,selected:None});
                p.voice_page=roster_page;p.set(VOICE_TITLE,"Гостиная · 3 участника");p.voice_tick();
            }
            p.enable_controls();p.render_messages();p.enable_controls();
        });
    }
    unsafe fn client_bounds(p:&Panel){
        let mut client=Rect::default();GetClientRect(p.w,&mut client);
        for id in SERVER..=LAST_CONTROL{
            let c=p.child(id);
            if c==0||GetWindowLongW(c,-16)&0x10000000==0{continue}
            let mut r=Rect::default();GetWindowRect(c,&mut r);MapWindowPoints(0,p.w,&mut r,2);
            assert!(r.left>=0&&r.top>=0&&r.right<=client.right&&r.bottom<=client.bottom,
                "visible control {id} {r:?} outside {client:?}");
        }
    }
    unsafe fn bitmap(path:Option<&std::path::Path>) {
        PANEL.with(|slot|{
            let state=slot.borrow();let p=state.as_ref().unwrap();client_bounds(p);
            let mut rc=Rect::default();GetClientRect(p.w,&mut rc);
            let x=rc.right;let y=rc.bottom;
            let dc=GetDC(p.w);assert_ne!(dc,0);
            let mem=CreateCompatibleDC(dc);assert_ne!(mem,0);
            let bmp=CreateCompatibleBitmap(dc,x,y);assert_ne!(bmp,0);
            let old=SelectObject(mem,bmp);
            theme::background(p,mem);
            for id in SERVER..=LAST_CONTROL{
                let c=p.child(id);
                if c==0||GetWindowLongW(c,-16)&0x10000000==0{continue}
                let mut r=Rect::default();GetWindowRect(c,&mut r);MapWindowPoints(0,p.w,&mut r,2);
                let button=matches!(id,LOGIN|REGISTER|LOGOUT|LOGOUT_ALL|REFRESH|FORGET|CREATE_GROUP|JOIN_GROUP|
                    CREATE_TEXT|CREATE_VOICE|OPEN_CHAT|CHAT_SEND|CHAT_BACK|CHAT_REFRESH|CHAT_NEW|SWITCH_SERVER|
                    PERF_GAME|ROOM_SEARCH|ROOM_OPEN|ROOM_CLOSE|VOICE_MIC|VOICE_DEAF|VOICE_LEAVE|VOICE_PEER_MUTE|VOICE_NAV|SETTINGS|RAIL_PLUS|
                    AUDIO_TAB|AUDIO_ACCOUNT_TAB|AUDIO_RESCAN|MEDIA_NAV|MEDIA_STOP|MEDIA_CAMERA|MEDIA_SCREEN|MEDIA_PROFILE|MEDIA_PREVIEW|MEDIA_START|MEDIA_WATCH|MEDIA_REQUEST|MEDIA_ALLOW|MEDIA_DENY|MEDIA_REVOKE|MEDIA_VIEW_TOGGLE|MEDIA_DESKTOP_REQUEST|SOCIAL_NAV|SOCIAL_CLOSE|SOCIAL_FRIENDS|SOCIAL_REQUESTS|SOCIAL_BLOCKED|SOCIAL_DMS|SOCIAL_ME|SOCIAL_FIND|SOCIAL_PRIMARY|SOCIAL_SECONDARY|SOCIAL_TERTIARY|SOCIAL_BLOCK_ACTION|PROFILE_SAVE|PROFILE_AVATAR|PROFILE_AVATAR_REMOVE|DM_OLDER|DM_REFRESH|DM_SEND);
                // Simulate the WHITE COLOR_BTNFACE erasure of a real native
                // button before its owner draw; every corner must be replaced.
                if button{theme::raw_fill(mem,r,0xffffff);}
                let saved=SaveDC(mem);SetViewportOrgEx(mem,r.left,r.top,0);
                SendMessageW(c,if id==ROOM_QUERY{0x317}else{0x318},mem,4|8);RestoreDC(mem,saved);
                if button{
                    let expected=theme::rgb(theme::control_background(id,RENDER_CONTEXT.with(|c|c.get())));
                    for (cx,cy) in [(r.left,r.top),(r.right-1,r.top),(r.left,r.bottom-1),(r.right-1,r.bottom-1)]{
                        assert_eq!(GetPixel(mem,cx,cy),expected,"button {id} corner ({cx},{cy})");
                    }
                }
            }
            SelectObject(mem,old);
            if let Some(path)=path{
                let bytes=(x*y*4) as usize;
                let mut header=[40,x as u32,y as u32,0x00200001,0,bytes as u32,0,0,0,0];
                let mut pixels=vec![0u8;bytes];
                assert_ne!(GetDIBits(mem,bmp,0,y as u32,pixels.as_mut_ptr(),header.as_mut_ptr(),0),0);
                let mut f=std::fs::File::create(path).unwrap();f.write_all(b"BM").unwrap();
                for word in [54+bytes as u32,0,54].into_iter().chain(header){f.write_all(&word.to_le_bytes()).unwrap();}
                f.write_all(&pixels).unwrap();
            }
            DeleteObject(bmp);DeleteDC(mem);ReleaseDC(p.w,dc);
        });
    }
    unsafe fn synthetic_devices(p:&mut Panel){
        p.settings_open=true;p.audio_settings=true;
        p.input_devices=vec![
            AudioDevice{key:"headset-mic".into(),name:"Микрофон (USB-гарнитура)".into(),id:3},
            AudioDevice{key:"laptop-mic".into(),name:"Микрофон (Встроенный массив)".into(),id:8},
        ];
        p.output_devices=vec![
            AudioDevice{key:"headset-out".into(),name:"Наушники (USB-гарнитура)".into(),id:4},
            AudioDevice{key:"speakers".into(),name:"Динамики (Встроенный звук)".into(),id:7},
        ];
        p.prefs.route.input=Some("headset-mic".into());p.prefs.route.output=Some("headset-out".into());
        p.render_devices();p.enable_controls();
    }
    fn fixture_frame()->crate::screen::Frame{
        let(w,h)=(320u32,180u32);let mut pixels=vec![0; (w*h*4) as usize];
        for y in 0..h{for x in 0..w{
            let i=((y*w+x)*4) as usize;let tile=(x/40+y/45)%4;
            let rgb=match tile{0=>[70,50,112],1=>[122,76,175],2=>[184,119,90],_=>[53,125,115]};
            pixels[i..i+3].copy_from_slice(&rgb);pixels[i+3]=0;
            if x%40==0||y%45==0{pixels[i..i+3].copy_from_slice(&[25,25,35]);}
        }}
        crate::screen::Frame::from_bgrx(w,h,pixels.into_boxed_slice()).unwrap()
    }
    unsafe fn synthetic_media(p:&mut Panel,mode:u8){
        use crate::{group_media::MediaCall,media_protocol::{Kind,Person,Roster,Stream,Control,Request,Grant,Pointer},video_capture::{Preview,Profile,Target}};
        use std::sync::Arc;
        let key=p.voice.as_ref().unwrap().key;
        let (preview,streams)=if mode==0{
            let target=Target::Camera(crate::video_camera::CameraInfo{name:"Synthetic camera".into(),key:"fixture-only".into()});
            (Some(Arc::new(Preview::fixture(target,Profile::Economy,fixture_frame()))),vec![])
        }else if mode==1||mode==2||mode==4{
            let target=Target::Monitor{monitor:0,device:"Fixture display".into(),rect:Rect{left:0,top:0,right:640,bottom:360}};
            (Some(Arc::new(Preview::fixture(target,Profile::Economy,fixture_frame()))),
                vec![Stream{id:7,owner:1,kind:Kind::Screen,width:320,height:180,fps:2,control:true,controller:0,profile:crate::video_codec::WireProfile::Legacy,desktop:mode>=4,desktop_controller:0,desktop_armed:false}])
        }else{
            (None,vec![Stream{id:7,owner:2,kind:Kind::Screen,width:320,height:180,fps:2,control:true,controller:0,profile:crate::video_codec::WireProfile::Legacy,desktop:mode>=4,desktop_controller:0,desktop_armed:false}])
        };
        let roster=Roster{people:vec![Person{id:1,username:"alex".into()},Person{id:2,username:"mira".into()}],streams};
        let(call,probe)=MediaCall::fixture_version(key,1,roster,if mode==1||mode==2||mode==4{preview.clone()}else{None},if mode>=4{3}else{1});
        p.media.page=true;p.media.key=Some(key);p.media.call=Some(call);p.media.preview=preview;
        p.voice_page=false;p.media.prefer_local=mode!=3&&mode!=5;
        if mode==1||mode==2{
            let request=Request{stream:7,id:8,requester:2,name:"mira".into()};
            probe.receive(Control::Request(request));
            if mode==2{
                assert!(p.media.call.as_ref().unwrap().answer(8,true));
                probe.receive(Control::Granted(Grant{stream:7,id:9,owner:1,controller:2,expires:120}));
                probe.receive(Control::Pointer(Pointer{stream:7,grant:9,seq:0,controller:2,x:34000,y:22000}));
            }
        }else if mode==4{probe.receive(Control::DesktopRequest(Request{stream:7,id:8,requester:2,name:"mira".into()}));}
        else if mode==3||mode==5{probe.remote(7,fixture_frame());p.media.selected_stream=Some(7);}
        p.media_tick();p.enable_controls();
        assert_eq!(p.media.shown_frame().unwrap().dimensions(),(320,180));
    }
    #[test]
    fn native_visual_media_synthetic_layout_and_consent_controls(){
        unsafe{
            let output=std::env::var_os("TAKT_ACCOUNT_RENDER_DIR").map(std::path::PathBuf::from);
            for (name,w,h,dpi,mode) in [
                ("media-camera-preview-125",1120,720,120,0),
                ("media-screen-request-125",1120,720,120,1),
                ("media-pointer-compact-100",780,560,96,2),
                ("media-view-150",1120,720,144,3),
                ("desktop-host-request-125",1120,720,120,4),
                ("desktop-viewer-request-compact",780,560,96,5),
            ]{
                let hwnd=hidden(w,h,dpi);synthetic(true,false);
                PANEL.with(|slot|{
                    let mut a=slot.borrow_mut();let p=a.as_mut().unwrap();synthetic_media(p,mode);
                    client_bounds(p);
                    let visible=|id|GetWindowLongW(p.child(id),-16)&0x10000000!=0;
                    assert!(visible(MEDIA_TITLE)&&visible(MEDIA_NAV)&&visible(VOICE_MIC));
                    assert_eq!(visible(MEDIA_START),mode==0);
                    assert_eq!(visible(MEDIA_STOP),mode!=3&&mode!=5);
                    assert_eq!(visible(MEDIA_ALLOW),mode==1||mode==4);
                    assert_eq!(visible(MEDIA_DESKTOP_REQUEST),mode==5);
                    assert_eq!(visible(MEDIA_REVOKE),mode==2);
                    assert!(!visible(CHAT_HISTORY));
                });
                let path=output.as_ref().map(|d|d.join(format!("{name}.bmp")));
                bitmap(path.as_deref());
                DestroyWindow(hwnd);assert!(PANEL.with(|p|p.borrow().is_none()));
            }
            TEST_DPI.with(|d|d.set(0));
        }
    }
    #[test]
    fn layout_and_native_theme_fixture_at_100_125_150_and_compact(){
        unsafe{
            let output=std::env::var_os("TAKT_ACCOUNT_RENDER_DIR").map(std::path::PathBuf::from);
            for (name,w,h,dpi,signed,call,voice_page,selected,audio_page) in [
                ("login-100",1120,720,96,false,false,false,false,false),
                ("chat-100",1120,720,96,true,false,false,false,false),
                ("chat-call-125",1120,720,120,true,true,false,true,false),
                ("chat-max-125",1536,800,120,true,true,false,true,false),
                ("chat-call-150",1120,720,144,true,true,false,true,false),
                ("voice-100",1120,720,96,true,true,true,true,false),
                ("compact-100",780,560,96,true,true,false,false,false),
                ("compact-roster-100",780,560,96,true,true,true,true,false),
                ("audio-settings-125",1120,720,120,true,true,false,false,true),
                ("compact-audio-100",780,560,96,true,true,false,false,true),
            ]{
                let hwnd=hidden(w,h,dpi);
                if signed{synthetic(call,voice_page);}
                PANEL.with(|slot|{
                    let mut a=slot.borrow_mut();let p=a.as_mut().unwrap();
                    if selected{
                        SendMessageW(p.child(VOICE_MEMBERS),0x186,1,0);p.command(VOICE_MEMBERS,1);
                        p.peer_gain(145,true);
                    }
                    if audio_page{synthetic_devices(p);}
                    client_bounds(p);
                    if name=="chat-max-125"{
                        let mut rc=Rect::default();GetClientRect(hwnd,&mut rc);
                        assert!(rc.right>=1900&&rc.bottom>=990,"max fixture {rc:?}");
                    }
                });
                let path=output.as_ref().map(|dir|dir.join(format!("{name}.bmp")));
                bitmap(path.as_deref());
                DestroyWindow(hwnd);
                assert!(PANEL.with(|p|p.borrow().is_none()));
            }
            TEST_DPI.with(|d|d.set(0));
        }
    }
    #[test]
    fn social_native_profile_friends_dm_at_all_dpi_and_voice_preserved(){
        use crate::accounts::{Profile,Contact,Conversation,Relation,DmPage};
        use social_ui::{Page,Filter,Dm,Request,SocialUpdate};
        unsafe{
            let output=std::env::var_os("TAKT_ACCOUNT_RENDER_DIR").map(std::path::PathBuf::from);
            for (name,w,h,dpi,mode) in [
                ("social-friends-100",1120,720,96,0),("social-profile-125",1120,720,120,1),
                ("social-dm-150",1120,720,144,2),("social-requests-compact",780,560,96,3),
                ("social-dm-readonly-compact",780,560,96,4),("social-profile-compact",780,560,96,1),
            ]{
                let hwnd=hidden(w,h,dpi);synthetic(true,false);
                PANEL.with(|slot|{
                    let mut a=slot.borrow_mut();let p=a.as_mut().unwrap();
                    let key=p.voice.as_ref().unwrap().key;
                    p.set(CHAT_INPUT,"Незаконченный текст сообщества");p.pending=true;
                    p.command(SOCIAL_NAV,0);p.pending=false;
                    let mine=Profile{user_id:1,username:"alex".into(),display_name:"Алексей".into(),about:"Играю с друзьями, люблю кооператив.".into(),has_avatar:true,avatar_version:1};
                    let mira=Profile{user_id:2,username:"mira".into(),display_name:"Мира".into(),about:"Мирные игры и голосовые вечера".into(),has_avatar:true,avatar_version:1};
                    let mut raw=vec![0;128*128*4];for (i,p) in raw.chunks_exact_mut(4).enumerate(){let x=i%128;let y=i/128;p.copy_from_slice(&[100+(x/2)as u8,60+(y/2)as u8,170,0]);}
                    let avatar=std::sync::Arc::new(crate::screen::Frame::from_bgrx(128,128,raw.into_boxed_slice()).unwrap());
                    p.social.own=Some(mine.clone());p.social.cache(1,1,Some(avatar.clone()));p.social.cache(2,1,Some(avatar));
                    p.social.contacts=vec![Contact{profile:mira,relation:Relation::Friend},
                        Contact{profile:Profile{user_id:3,username:"murad".into(),display_name:"Мурад".into(),about:"".into(),has_avatar:false,avatar_version:0},relation:Relation::Friend},
                        Contact{profile:Profile::fallback(4,"leyla".into()),relation:Relation::Incoming},
                        Contact{profile:Profile::fallback(5,"samir".into()),relation:Relation::Outgoing},
                        Contact{profile:Profile::fallback(6,"test_blocked".into()),relation:Relation::Blocked}];
                    p.social.conversations=vec![Conversation{user_id:2,username:"mira".into(),relation:Relation::Friend,can_send:true,has_messages:true,last_message_id:10,updated_at:4}];
                    p.social.catalog_loaded=true;
                    p.social.note="ЛС только для взаимных друзей.".into();
                    match mode{
                        0=>{p.social.page=Some(Page::Contacts(Filter::Friends));p.social.selected=Some(2);p.rebuild_social_list();},
                        1=>{p.social.page=Some(Page::Profile(1));p.present_profile(mine);assert_eq!(p.read(PROFILE_DISPLAY),"Алексей");assert_eq!(p.read(PROFILE_ABOUT),"Играю с друзьями, люблю кооператив.");p.social.note="Фото 128×128 · локальный PNG/JPEG без метаданных.".into();},
                        3=>{p.social.page=Some(Page::Contacts(Filter::Requests));p.social.selected=Some(4);p.rebuild_social_list();},
                        _=>{
                            p.social.page=Some(Page::Dm(2));
                            p.social.dm=Some(Dm{peer:2,username:"mira".into(),display:"Мира".into(),can_send:false,loaded:false,more:false,messages:vec![]});
                            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                            let messages=vec![Message{id:8,sender_id:2,username:"mira".into(),text:"Привет! Сегодня играем?".into(),created_at:now-180},
                                Message{id:9,sender_id:1,username:"alex".into(),text:"Конечно, буду через пять минут.".into(),created_at:now-120},
                                Message{id:10,sender_id:2,username:"mira".into(),text:"Напиши, когда будешь готова 🎮".into(),created_at:now-60}];
                            let page=DmPage{peer_id:2,can_send:mode==2,messages,has_more:true};
                            p.social_reply(Request::DmPage(2,None),Ok(SocialUpdate::DmPage(page.clone(),None)));
                            p.social_reply(Request::DmPage(2,None),Ok(SocialUpdate::DmPage(page,None)));
                            assert_eq!(p.social.dm.as_ref().unwrap().messages.len(),3,"dedupe");
                            p.set(DM_INPUT,if mode==2{"Уже подключаюсь!"}else{""});
                        }
                    }
                    p.enable_controls();
                    let visible=|id|GetWindowLongW(p.child(id),-16)&0x10000000!=0;
                    assert!(visible(SOCIAL_NAV)&&visible(SOCIAL_CLOSE)&&visible(VOICE_MIC)&&visible(VOICE_LEAVE)&&visible(PERF_RAM)&&visible(PERF_NET));
                    assert!(!visible(CHAT_HISTORY)&&!visible(CHAT_INPUT));
                    assert_eq!(p.voice.as_ref().unwrap().key,key);
                    assert_eq!(p.read(CHAT_INPUT),"Незаконченный текст сообщества");
                    if mode==4{assert_eq!(GetWindowLongW(p.child(DM_SEND),-16)&0x08000000,0x08000000);}
                    client_bounds(p);
                });
                let path=output.as_ref().map(|dir|dir.join(format!("{name}.bmp")));
                bitmap(path.as_deref());
                PANEL.with(|slot|{
                    let mut a=slot.borrow_mut();let p=a.as_mut().unwrap();let key=p.voice.as_ref().unwrap().key;
                    p.close_social();assert_eq!(p.voice.as_ref().unwrap().key,key);assert_eq!(p.read(CHAT_INPUT),"Незаконченный текст сообщества");
                    p.clear_social();assert!(p.social.own.is_none()&&p.social.dm.is_none()&&p.social.contacts.is_empty());
                });
                DestroyWindow(hwnd);
                assert!(PANEL.with(|p|p.borrow().is_none()));
            }TEST_DPI.with(|d|d.set(0));
        }
    }
    #[test]
    fn native_named_room_catalog_and_metrics_at_all_dpi(){
        unsafe{
            let output=std::env::var_os("TAKT_ACCOUNT_RENDER_DIR").map(std::path::PathBuf::from);
            for (name,w,h,dpi,query) in [
                ("rooms-100",1120,720,96,""),("rooms-125",1120,720,120,"команда"),("rooms-150",1120,720,144,"игры"),
                ("rooms-compact-100",780,560,96,""),("rooms-no-result-compact",780,560,96,"не найдено"),
            ]{
                let hwnd=hidden(w,h,dpi);synthetic(true,false);
                PANEL.with(|slot|{
                    let mut a=slot.borrow_mut();let p=a.as_mut().unwrap();
                    p.groups[1].name="Игровая команда — вечерние дружеские встречи".into();
                    p.loaded_catalog.insert(1,p.channels.clone());
                    p.loaded_catalog.insert(2,vec![Channel{id:22,name:"Катка друзей".into(),voice:true},Channel{id:23,name:"общий".into(),voice:false}]);
                    p.loaded_catalog.insert(99,vec![Channel{id:99,name:"Невидимый".into(),voice:false}]);
                    p.game_mode=GameMode::On;p.game_active=true;p.net_rates=Rates{up:12480,down:31680};
                    p.ram_cached=working_set();p.open_search();
                    p.set(ROOM_QUERY,query);p.refresh_search();p.enable_controls();client_bounds(p);
                    let visible=|id|GetWindowLongW(p.child(id),-16)&0x10000000!=0;
                    assert!(visible(ROOM_QUERY_LABEL)&&visible(ROOM_QUERY)&&visible(ROOM_RESULTS)&&visible(ROOM_SEARCH)&&visible(PERF_GAME)&&visible(PERF_RAM)&&visible(PERF_NET));
                    assert!(visible(VOICE_MIC)&&visible(VOICE_LEAVE)&&!visible(CHAT_HISTORY));
                    assert_eq!(p.child(137),0);
                    assert!(p.read(PERF_GAME).contains("Вкл.")&&p.read(PERF_RAM).contains("МиБ")&&p.read(PERF_NET).contains("КиБ/с"));
                    assert!(!p.search_hits.iter().any(|h|h.group==99));
                    assert_eq!(p.search_hits.is_empty(),query=="не найдено");
                    if query.trim().is_empty(){assert!(p.search_hits.iter().any(|h|h.name=="Игровая команда — вечерние дружеские встречи"));}else{assert!(p.read(ROOM_HINT).contains(query));}
                    if !p.search_hits.is_empty(){assert_ne!(IsWindowEnabled(p.child(ROOM_OPEN)),0);}else{assert_eq!(IsWindowEnabled(p.child(ROOM_OPEN)),0);}
                    // Actual per-control rectangles never overlap the footer.
                    let h=p.layout.content_h(true);let search=p.layout.client(ROOM_RESULTS,true,true,false);assert!(search.y+search.h<h);
                });
                let path=output.as_ref().map(|d|d.join(format!("{name}.bmp")));bitmap(path.as_deref());
                DestroyWindow(hwnd);assert!(PANEL.with(|p|p.borrow().is_none()));
            }TEST_DPI.with(|d|d.set(0));
        }
    }
    #[test]
    fn native_slider_and_device_selection_are_local_and_mic_safe(){
        unsafe{
            let hwnd=hidden(1120,720,96);synthetic(true,false);
            let track=PANEL.with(|p|{
                let mut slot=p.borrow_mut();let p=slot.as_mut().unwrap();
                assert_eq!(GetWindowLongW(p.child(CHAT_INPUT),-16)&0x00200000,0);
                assert!(p.chat_rows.iter().any(|r|r.continuation)); // same-author grouping or wrapped row
                assert!(p.chat_rows.iter().all(|r|!r.timestamp.ends_with(" UTC")));
                SendMessageW(p.child(VOICE_MEMBERS),0x186,0,0);p.command(VOICE_MEMBERS,1);
                assert_eq!(GetWindowLongW(p.child(VOICE_SLIDER),-16)&0x10000000,0);
                SendMessageW(p.child(VOICE_MEMBERS),0x186,1,0);p.command(VOICE_MEMBERS,1);
                let track=p.child(VOICE_SLIDER);
                assert_ne!(track,0);assert_ne!(GetWindowLongW(track,-16)&0x10000000,0);
                assert_eq!(SendMessageW(track,0x402,0,0),200); // TBM_GETRANGEMAX
                SendMessageW(track,0x405,1,173);track
            });
            SendMessageW(hwnd,0x114,8,track as isize);
            PANEL.with(|p|{
                let mut slot=p.borrow_mut();let p=slot.as_mut().unwrap();
                assert_eq!(p.prefs.levels.get(&2),Some(&(false,173)));
                p.command(VOICE_PEER_MUTE,0);assert_eq!(p.prefs.levels.get(&2),Some(&(true,173)));
                synthetic_devices(p);
                let call=p.voice.as_ref().unwrap().call.as_ref().unwrap();assert!(call.toggle_mic());
                assert!(call.snapshot().desired);
                SendMessageW(p.child(AUDIO_INPUT_LIST),0x186,2,0);p.command(AUDIO_INPUT_LIST,1);
                let state=p.voice.as_ref().unwrap().call.as_ref().unwrap().snapshot();
                assert!(!state.desired&&!state.server_mic);
                assert_eq!(p.prefs.route.input.as_deref(),Some("laptop-mic"));
                SendMessageW(p.child(AUDIO_OUTPUT_LIST),0x186,0,0);p.command(AUDIO_OUTPUT_LIST,1);
                assert!(p.prefs.route.output.is_none());
            });
            DestroyWindow(hwnd);TEST_DPI.with(|d|d.set(0));
        }
    }

}

//! Native HTTPS account client. The OS validates the certificate and hostname;
//! no certificate-ignore flags, automatic redirects, cookie jar, or disk cache.
//! The opaque session cookie lives only in this process and is origin-bound.
use crate::{account_json::{self, Json}, wide};
use std::{ffi::c_void, net::Ipv4Addr, ptr::{null, null_mut}};

const MAX_RESPONSE: usize = 2 * 1024 * 1024;
pub const DEFAULT_ORIGIN: &str = "https://92.5.16.202";
const MAX_ID: u64 = (1u64 << 53) - 1;
type Internet = *mut c_void;

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Internet;
    fn WinHttpConnect(session: Internet, host: *const u16, port: u16, reserved: u32) -> Internet;
    fn WinHttpOpenRequest(connection: Internet, verb: *const u16, path: *const u16, version: *const u16,
        referrer: *const u16, accept: *const *const u16, flags: u32) -> Internet;
    fn WinHttpSetOption(handle: Internet, option: u32, buffer: *const c_void, length: u32) -> i32;
    fn WinHttpSetTimeouts(session: Internet, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpSendRequest(request: Internet, headers: *const u16, header_len: u32, data: *const c_void,
        data_len: u32, total_len: u32, context: usize) -> i32;
    fn WinHttpReceiveResponse(request: Internet, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(request: Internet, level: u32, name: *const u16,
        buf: *mut c_void, length: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(request: Internet, buf: *mut c_void, length: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(handle: Internet) -> i32;
}
#[link(name = "kernel32")]
extern "system" { fn GetLastError() -> u32; }

struct Handle(Internet);
impl Handle {
    fn new(h: Internet) -> Result<Self, Error> {
        if h.is_null() { Err(Error::Transport) } else { Ok(Self(h)) }
    }
    fn option(&self, key: u32, value: u32) -> Result<(), Error> {
        check(unsafe { WinHttpSetOption(self.0, key, (&value as *const u32).cast(), 4) })
    }
}
impl Drop for Handle {
    fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } }
}
fn check(ok: i32) -> Result<(), Error> { if ok == 0 { Err(Error::Transport) } else { Ok(()) } }

// Best-effort in-process clearing of secret buffers. The Windows edit/transport
// internals may retain temporary copies; this is not a claim of memory isolation.
pub struct Secret(pub String);
impl Drop for Secret {
    fn drop(&mut self) {
        unsafe { for b in self.0.as_mut_vec() { std::ptr::write_volatile(b, 0); } }
    }
}
fn wipe_utf16(data: &mut [u16]) {
    for word in data { unsafe { std::ptr::write_volatile(word, 0); } }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Origin { host: String, port: u16, text: String }
impl Origin {
    pub fn parse(input: &str) -> Result<Self, Error> {
        let raw = input.trim();
        let host_port = raw.strip_prefix("https://").ok_or(Error::Origin)?;
        let host_port = host_port.strip_suffix('/').unwrap_or(host_port);
        let (host, port) = if let Some((host, port)) = host_port.split_once(':') {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) { return Err(Error::Origin); }
            (host, port.parse::<u16>().map_err(|_| Error::Origin)?)
        } else { (host_port, 443) };
        // Explicitly restrict the editable origin to an ASCII DNS name or
        // canonical dotted IPv4. No credentials, paths, fragments, or IPv6.
        if port == 0 || host.is_empty() || host.len() > 253 ||
            host.split('.').any(|label| label.is_empty() || label.len() > 63 || label.starts_with('-') ||
                label.ends_with('-') || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
            return Err(Error::Origin);
        }
        if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            let ip = host.parse::<Ipv4Addr>().map_err(|_| Error::Origin)?;
            if ip.to_string() != host { return Err(Error::Origin); }
        } else if host.split('.').last().is_some_and(|label| {
            let lower=label.to_ascii_lowercase();
            label.bytes().all(|b| b.is_ascii_digit()) ||
                lower.strip_prefix("0x").is_some_and(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
        }) {
            return Err(Error::Origin); // block URL parser's ambiguous IPv4 aliases
        }
        let host = host.to_ascii_lowercase();
        // JS's URL.origin strips an explicit default port.
        let text = if port == 443 { format!("https://{host}") } else { format!("https://{host}:{port}") };
        Ok(Self { host, port, text })
    }
    pub fn text(&self) -> &str { &self.text }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Origin, InvalidUsername, InvalidPassword, Transport, Protocol,
    Session, InvalidRequest, NameTaken, BadLogin, Forbidden, NotFound,
    Limited, ActionLimited, MessageLimited, HistoryLimited, Busy, InvalidInvite, AlreadyMember,
    LimitReached, InvalidMessage, Entropy, NonceConflict, MessageExpired, Other,
    VoiceTicket, VoiceBusy, VoiceLimited, VoiceUnavailable, UnsupportedMediaVersion,
    ContactConflict, DmFull, LookupLimited, AvatarInvalid,
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Origin => "Укажите HTTPS-адрес без пути или выберите сервер Takt.",
            Self::InvalidUsername => "Имя: 3–32 латинских буквы, цифры или знак подчёркивания.",
            Self::InvalidPassword => "Пароль: от 15 до 128 символов, без управляющих знаков.",
            Self::Transport => "Нет безопасного HTTPS-соединения. Проверьте адрес, TLS 1.3 и доверие сертификату.",
            Self::Protocol => "Сервер прислал неожиданный ответ. Проверьте версию Accounts API.",
            Self::Session => "Сессия завершена. Войдите снова.",
            Self::InvalidRequest => "Недопустимое значение или запрос.",
            Self::NameTaken => "Имя уже занято.",
            Self::BadLogin => "Не удалось войти. Проверьте имя и пароль.",
            Self::Forbidden => "Недостаточно прав.",
            Self::NotFound => "Ресурс недоступен.",
            Self::Limited => "Слишком много попыток. Повторите через 15 минут.",
            Self::ActionLimited => "Слишком много действий. Повторите через минуту.",
            Self::MessageLimited => "Слишком много сообщений. Повторите через минуту без изменения текста.",
            Self::HistoryLimited => "Слишком много обновлений истории. Повторите через минуту.",
            Self::Busy => "Сервер занят. Повторите чуть позже.",
            Self::InvalidInvite => "Приглашение недействительно или уже использовано.",
            Self::AlreadyMember => "Вы уже участник сообщества.",
            Self::LimitReached => "Достигнут лимит.",
            Self::InvalidMessage => "Введите до 500 символов; пробельный текст и управляющие знаки не допускаются.",
            Self::Entropy => "Не удалось получить случайный идентификатор. Повторите позже.",
            Self::NonceConflict => "Идентификатор уже связан с другим текстом. Не отправляйте сообщение повторно вслепую.",
            Self::MessageExpired => "Сообщение уже было принято, но удалено из ограниченной истории.",
            Self::Other => "Сервер не смог выполнить запрос.",
            Self::VoiceTicket => "Голосовой билет истёк или недействителен. Войдите в канал снова.",
            Self::VoiceBusy => "Вы уже в голосовом канале или канал заполнен.",
            Self::VoiceLimited => "Превышен лимит голосового сервера. Повторите позже.",
            Self::UnsupportedMediaVersion => "Версия медиа не поддерживается.",
            Self::VoiceUnavailable => "Голосовой сервер пока недоступен.",
            Self::ContactConflict => "Состояние дружбы изменилось. Обновите список.",
            Self::DmFull => "Лимит личных сообщений достигнут. Старые сообщения сохранены.",
            Self::LookupLimited => "Слишком много поисков. Повторите позже.",
            Self::AvatarInvalid => "Не удалось подготовить аватар. Выберите PNG/JPEG до 8 МиБ.",
        }
    }
    fn from_response(status: u32, data: &Json) -> Self {
        match (status, data.get("error").and_then(Json::text)) {
            (401, Some("session")) => Self::Session,
            (401, Some("ticket")) => Self::VoiceTicket,
            (409, Some("voice_busy" | "voice_full")) => Self::VoiceBusy,
            (429, Some("voice_limited")) => Self::VoiceLimited,
            (503, Some("voice_unavailable")) => Self::VoiceUnavailable,
            (401, Some("bad_login")) => Self::BadLogin,
            (400, Some("invalid_username")) => Self::InvalidUsername,
            (400, Some("invalid_password")) => Self::InvalidPassword,
            (409, Some("name_taken")) => Self::NameTaken,
            (403, _) => Self::Forbidden,
            (404, _) => Self::NotFound,
            (429, Some("action_limited")) => Self::ActionLimited,
            (429, Some("message_limited")) => Self::MessageLimited,
            (429, Some("history_limited")) => Self::HistoryLimited,
            (429, Some("lookup_limited"|"contact_limited")) => Self::LookupLimited,
            (429, _) => Self::Limited,
            (503, _) => Self::Busy,
            (400, Some("invalid_invite")) => Self::InvalidInvite,
            (409, Some("already_member")) => Self::AlreadyMember,
            (409, Some("contact_conflict")) => Self::ContactConflict,
            (409, Some("dm_full")) => Self::DmFull,
            (409, Some("limit_reached")) => Self::LimitReached,
            (409, Some("nonce_conflict")) => Self::NonceConflict,
            (409, Some("message_expired")) => Self::MessageExpired,
            (400 | 413 | 415, _) => Self::InvalidRequest,
            _ => Self::Other,
        }
    }
}

fn valid_username(s: &str) -> bool {
    (3..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn valid_token(s: &str) -> bool {
    s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn read_session_cookie(header: &str) -> Result<Secret, Error> {
    let mut segments = header.split(';').map(str::trim);
    let token = segments.next().and_then(|s| s.strip_prefix("__Host-takt=")).ok_or(Error::Protocol)?;
    let mut required = 0;
    if !valid_token(token) { return Err(Error::Protocol); }
    for attr in segments {
        let bit = if attr.eq_ignore_ascii_case("Secure") { 1 }
        else if attr.eq_ignore_ascii_case("HttpOnly") { 2 }
        else if attr.eq_ignore_ascii_case("Path=/") { 4 }
        else if attr.eq_ignore_ascii_case("SameSite=Strict") { 8 }
        else if attr.strip_prefix("Max-Age=").is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n>0)) { 16 }
        else { return Err(Error::Protocol); };
        if required & bit != 0 { return Err(Error::Protocol); }
        required |= bit;
    }
    if required != 31 { return Err(Error::Protocol); }
    Ok(Secret(token.to_owned()))
}

fn unsupported_ticket_version(path:&str,body:Option<&str>,status:u32,json:&Json)->bool{
    status==400&&json.get("error").and_then(Json::text)==Some("invalid_request")&&
        ((body==Some(r#"{"version":2}"#)&&(path.ends_with("/voice-ticket")||path.ends_with("/media-ticket")))||
         (body==Some(r#"{"version":3}"#)&&path.ends_with("/media-ticket")))
}
struct Response { json: Json, cookie: Option<Secret> }

fn request(origin: &Origin, path: &str, body: Option<&str>, cookie: Option<&Secret>, want_cookie: bool) -> Result<Response, Error> {
    let max_body=if path=="/api/profile/avatar"{social_api::AVATAR_BODY_LIMIT}else{4096};
    if body.is_some_and(|s| s.len() > max_body) { return Err(Error::InvalidRequest); }
    unsafe {
        // WINHTTP_ACCESS_TYPE_NO_PROXY: use a direct connection rather than
        // auto-detecting/retaining proxy credentials. TLS uses system trust.
        let web = Handle::new(WinHttpOpen(wide("Takt Accounts/1").as_ptr(), 1, null(), null(), 0))?;
        // WINHTTP_OPTION_SECURE_PROTOCOLS / WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3.
        // Older OS builds without this support fail closed.
        web.option(84, 0x2000)?;
        check(WinHttpSetTimeouts(web.0, 5000, 5000, 5000, 10000))?;
        let connection = Handle::new(WinHttpConnect(web.0, wide(&origin.host).as_ptr(), origin.port, 0))?;
        let req = Handle::new(WinHttpOpenRequest(connection.0,
            wide(if body.is_some() { "POST" } else { "GET" }).as_ptr(), wide(path).as_ptr(),
            null(), null(), null(), 0x0080_0000))?; // WINHTTP_FLAG_SECURE
        // WINHTTP_OPTION_DISABLE_FEATURE: cookies, redirects, and auth.
        req.option(63, 1 | 2 | 4)?;
        let mut headers = Secret(String::from("Accept: application/json\r\nCache-Control: no-store\r\n"));
        if body.is_some() {
            headers.0.push_str("Content-Type: application/json\r\nX-Takt: 1\r\nOrigin: ");
            headers.0.push_str(&origin.text);
            headers.0.push_str("\r\n");
        }
        if let Some(token) = cookie {
            headers.0.push_str("Cookie: __Host-takt=");
            headers.0.push_str(&token.0);
            headers.0.push_str("\r\n");
        }
        let mut header = wide(&headers.0);
        let bytes = body.unwrap_or("").as_bytes();
        let sent = WinHttpSendRequest(req.0, header.as_ptr(), (header.len()-1) as u32,
            if bytes.is_empty() { null() } else { bytes.as_ptr().cast() }, bytes.len() as u32,
            bytes.len() as u32, 0);
        wipe_utf16(&mut header);
        drop(headers);
        check(sent)?;
        crate::performance::ACCOUNT_PAYLOAD.sent(bytes.len());
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut status = 0u32;
        let mut len = 4u32;
        check(WinHttpQueryHeaders(req.0, 19 | 0x2000_0000, null(), (&mut status as *mut u32).cast(), &mut len, null_mut()))?;
        // Never follow a redirect or accept an unexpected success status.
        if status != 200 && !(400..=599).contains(&status) { return Err(Error::Protocol); }
        let session_cookie = if want_cookie && status == 200 {
            let mut buf = [0u16; 256];
            let mut len = (buf.len()*2) as u32;
            let mut index = 0;
            let ok = WinHttpQueryHeaders(req.0, 43, null(), buf.as_mut_ptr().cast(), &mut len, &mut index);
            let candidate = if ok != 0 && len % 2 == 0 && len as usize / 2 <= buf.len() {
                let decoded = String::from_utf16(&buf[..len as usize/2]).ok().map(Secret);
                decoded.and_then(|s| read_session_cookie(s.0.trim_end_matches('\0')).ok())
            } else { None };
            wipe_utf16(&mut buf);
            let cookie = candidate.ok_or(Error::Protocol)?;
            // A second Set-Cookie header is outside our protocol.
            let mut extra = [0u16; 256];
            let mut len = (extra.len()*2) as u32;
            let second = WinHttpQueryHeaders(req.0, 43, null(), extra.as_mut_ptr().cast(), &mut len, &mut index);
            let second_error = if second == 0 { GetLastError() } else { 0 };
            wipe_utf16(&mut extra);
            // Only ERROR_WINHTTP_HEADER_NOT_FOUND means there was no more
            // header. In particular, an oversized second cookie is rejected.
            if second != 0 || second_error != 12150 { return Err(Error::Protocol); }
            Some(cookie)
        } else { None };
        let mut data = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read = 0;
            check(WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read))?;
            if read == 0 { break; }
            if read as usize > buf.len() || data.len() + read as usize > MAX_RESPONSE { return Err(Error::Protocol); }
            crate::performance::ACCOUNT_PAYLOAD.received(read as usize);
            data.extend_from_slice(&buf[..read as usize]);
        }
        let parsed = account_json::parse(&data);
        if path.ends_with("/voice-ticket")||path.ends_with("/media-ticket") {
            for b in &mut data { std::ptr::write_volatile(b, 0); }
            for b in &mut buf { std::ptr::write_volatile(b, 0); }
        }
        let json = parsed.ok_or(Error::Protocol)?;
        if status != 200 {
            if unsupported_ticket_version(path,body,status,&json){return Err(Error::UnsupportedMediaVersion)}
            return Err(Error::from_response(status, &json));
        }
        Ok(Response { json, cookie: session_cookie })
    }
}

#[derive(Clone)]
pub struct Actor { pub id: u64, pub username: String, pub is_owner: bool }
#[derive(Clone)]
pub struct Community { pub id: u64, pub name: String, pub role: String }
#[derive(Clone)]
pub struct Channel { pub id: u64, pub name: String, pub voice: bool }
pub struct Detail { pub community: Community, pub channels: Vec<Channel> }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChannelKey { pub community: u64, pub channel: u64 }

pub const MESSAGE_LIMIT: usize = 500;
pub const VOICE_SUBPROTOCOL: &str = "takt.voice.pcmu.v1";
pub const VOICE_SUBPROTOCOL_V2:&str="takt.voice.pcmu16.v2";
pub fn voice_subprotocol(version:u8)->&'static str{if version==2{VOICE_SUBPROTOCOL_V2}else{VOICE_SUBPROTOCOL}}
fn voice_path(key: ChannelKey) -> Result<String, Error> {
    if !valid_id(key.community) || !valid_id(key.channel) { return Err(Error::InvalidRequest); }
    Ok(format!("/api/communities/{}/channels/{}/voice",key.community,key.channel))
}
pub struct VoiceTicket {
    origin: Origin,
    ticket: Secret,
    pub key: ChannelKey,
    pub self_id: u64,
    pub version:u8,
    issued: std::time::Instant,
}
mod voice_ws;
pub use voice_ws::{Incoming as VoiceIncoming, Sender as VoiceSender, connect as voice_connect};
#[cfg(test)]
pub use voice_ws::Receiver as VoiceReceiver;

pub const MEDIA_SUBPROTOCOL:&str="takt.media.jpeg.v1";
pub const MEDIA_SUBPROTOCOL_V2:&str="takt.media.jpeg.v2";
pub const MEDIA_SUBPROTOCOL_V3:&str="takt.media.jpeg.control.v3";
pub fn media_subprotocol(version:u8)->&'static str{match version{3=>MEDIA_SUBPROTOCOL_V3,2=>MEDIA_SUBPROTOCOL_V2,_=>MEDIA_SUBPROTOCOL}}
fn media_path(key:ChannelKey)->Result<String,Error>{
    if !valid_id(key.community)||!valid_id(key.channel){return Err(Error::InvalidRequest)}
    Ok(format!("/api/communities/{}/channels/{}/media",key.community,key.channel))
}
pub struct MediaTicket{origin:Origin,ticket:Secret,pub key:ChannelKey,pub self_id:u64,pub version:u8,issued:std::time::Instant}
mod media_ws;
pub use media_ws::{Incoming as MediaIncoming,Sender as MediaSender,connect as media_connect};
#[cfg(test)] pub use media_ws::Receiver as MediaReceiver;

// Retry with a fresh v1 ticket only after an explicit old-server 400
// invalid_request on the v2 ticket POST. Never downgrade on TLS/auth/rate,
// transport, wrong subprotocol, or malformed success.
fn negotiate_ticket(prefer_v2:bool,post:impl FnMut(&str)->Result<Json,Error>)->Result<(Secret,std::time::Instant,u8),Error>{
    negotiate_ticket_from(if prefer_v2{2}else{1},post)
}
fn negotiate_ticket_from(mut version:u8,mut post:impl FnMut(&str)->Result<Json,Error>)->Result<(Secret,std::time::Instant,u8),Error>{
    let (response,issued)=loop{
        let issued=std::time::Instant::now();
        let response=post(match version{3=>r#"{"version":3}"#,2=>r#"{"version":2}"#,_=>"{}"});
        if version>1&&matches!(response,Err(Error::UnsupportedMediaVersion)){version-=1;continue}
        break (response,issued)
    };
    let Json::Object(mut object)=response? else{return Err(Error::Protocol)};
    let Some(Json::Text(ticket))=object.remove("ticket")else{return Err(Error::Protocol)};
    let ticket=Secret(ticket);
    if !valid_token(&ticket.0)||object.get("expiresIn").and_then(Json::number)!=Some(15)||
        (version>1&&(object.len()!=2||object.get("version").and_then(Json::number)!=Some(u64::from(version))))||
        (version==1&&object.len()!=1){return Err(Error::Protocol)}
    Ok((ticket,issued,version))
}
pub const HISTORY_LIMIT: usize = 50;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Message {
    pub id: u64,
    pub sender_id: u64,
    pub username: String,
    pub text: String,
    pub created_at: u64,
}

pub fn actual_member(role: &str) -> bool { matches!(role, "owner" | "moderator" | "member") }

// The Windows multiline edit represents newlines as CRLF. Preserve other
// whitespace and Unicode exactly; the server also checks invisible-only text.
pub fn message_text(value: &str) -> Result<String, Error> {
    if value.len()>4000 { return Err(Error::InvalidMessage); }
    let text=value.replace("\r\n", "\n");
    if text.trim().is_empty() || text.chars().count()>MESSAGE_LIMIT || text.len()>2000 ||
        text.chars().any(|c| (c.is_control() && !matches!(c,'\n'|'\t')) || matches!(c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return Err(Error::InvalidMessage);
    }
    Ok(text)
}

fn valid_nonce(nonce: &str) -> bool {
    nonce.len()==32 && nonce.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn message_nonce() -> Result<String, Error> {
    use std::fmt::Write;
    let mut bytes=[0u8;16];
    getrandom::fill(&mut bytes).map_err(|_|Error::Entropy)?;
    let mut nonce=String::with_capacity(32);
    for b in bytes { let _=write!(&mut nonce,"{b:02x}"); }
    Ok(nonce)
}

fn valid_id(n: u64) -> bool { (1..=MAX_ID).contains(&n) }
fn message_path(key: ChannelKey) -> Result<String, Error> {
    if !valid_id(key.community) || !valid_id(key.channel) { return Err(Error::InvalidRequest); }
    Ok(format!("/api/communities/{}/channels/{}/messages",key.community,key.channel))
}
fn send_body(key: ChannelKey, value: &str, nonce: &str) -> Result<String, Error> {
    if !valid_id(key.community) || !valid_id(key.channel) || !valid_nonce(nonce) { return Err(Error::InvalidRequest); }
    let text=message_text(value)?;
    let body=format!("{{\"action\":\"message.send\",\"communityId\":{},\"channelId\":{},\"text\":{},\"clientNonce\":\"{nonce}\"}}",
        key.community,key.channel,account_json::quote(&text));
    if body.len()>4096 { return Err(Error::InvalidMessage); }
    Ok(body)
}

fn id(data: &Json) -> Option<u64> { data.get("id")?.number().filter(|n| (1..=MAX_ID).contains(n)) }
fn actor(data: &Json) -> Option<Actor> {
    let data = data.get("user")?;
    let username = data.get("username")?.text()?;
    if !valid_username(username) { return None; }
    Some(Actor { id: id(data)?, username: username.to_owned(), is_owner: data.get("isOwner")?.boolean()? })
}
fn name(data: &Json) -> Option<String> {
    let value = data.get("name")?.text()?;
    if !(1..=64).contains(&value.chars().count()) || value.chars().any(char::is_control) { return None; }
    Some(value.to_owned())
}
fn community(data: &Json) -> Option<Community> {
    let role = data.get("role")?.text()?;
    if !matches!(role, "owner" | "moderator" | "member" | "admin") { return None; }
    Some(Community { id: id(data)?, name: name(data)?, role: role.to_owned() })
}
fn channel(data: &Json) -> Option<Channel> {
    let voice = match data.get("kind")?.text()? { "text" => false, "voice" => true, _ => return None };
    Some(Channel { id:id(data)?, name: name(data)?, voice })
}

fn message(data: &Json) -> Option<Message> {
    let username=data.get("username")?.text()?;
    let text=data.get("text")?.text()?;
    if !valid_username(username) || message_text(text).ok()?.as_str()!=text { return None; }
    Some(Message { id:id(data)?, sender_id:data.get("senderId")?.number().filter(|n|valid_id(*n))?,
        username:username.to_owned(), text:text.to_owned(), created_at:data.get("createdAt")?.number().filter(|n|*n<=MAX_ID)? })
}
fn history(data: &Json) -> Result<Vec<Message>, Error> {
    let values=data.get("messages").and_then(Json::array).ok_or(Error::Protocol)?;
    if values.len()>HISTORY_LIMIT { return Err(Error::Protocol); }
    let msgs=values.iter().map(message).collect::<Option<Vec<_>>>().ok_or(Error::Protocol)?;
    if msgs.windows(2).any(|w| w[0].id>=w[1].id) { return Err(Error::Protocol); }
    Ok(msgs)
}

pub struct Session { origin: Origin, token: Secret, pub user: Actor }
impl Session {
    pub fn login(origin: Origin, username: &str, password: &Secret, register: bool) -> Result<Self, Error> {
        if !valid_username(username) { return Err(Error::InvalidUsername); }
        if !(15..=128).contains(&password.0.chars().count()) || password.0.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}') {
            return Err(Error::InvalidPassword);
        }
        let mut body = Secret(String::with_capacity(2048));
        body.0.push_str("{\"username\":");
        account_json::quote_into(&mut body.0, username);
        body.0.push_str(",\"password\":");
        account_json::quote_into(&mut body.0, &password.0);
        body.0.push('}');
        let result = request(&origin, if register { "/api/register" } else { "/api/login" }, Some(&body.0), None, true)?;
        let user = actor(&result.json).ok_or(Error::Protocol)?;
        if !user.username.eq_ignore_ascii_case(username) || register && user.is_owner { return Err(Error::Protocol); }
        Ok(Self { origin, token: result.cookie.ok_or(Error::Protocol)?, user })
    }
    pub fn origin(&self) -> &Origin { &self.origin }
    fn get(&self, path: &str) -> Result<Json, Error> {
        Ok(request(&self.origin, path, None, Some(&self.token), false)?.json)
    }
    pub fn verify(&self) -> Result<(), Error> {
        let user = actor(&self.get("/api/me")?).ok_or(Error::Protocol)?;
        if user.id != self.user.id || user.is_owner != self.user.is_owner || user.username != self.user.username { return Err(Error::Session); }
        Ok(())
    }
    pub fn logout(&self, all: bool) -> Result<(), Error> {
        let r = request(&self.origin, if all { "/api/logout-all" } else { "/api/logout" }, Some("{}"), Some(&self.token), false)?;
        if r.json.get("ok").and_then(Json::boolean) == Some(true) { Ok(()) } else { Err(Error::Protocol) }
    }
    pub fn communities(&self) -> Result<Vec<Community>, Error> {
        let r = self.get("/api/communities")?;
        r.get("communities").and_then(Json::array).ok_or(Error::Protocol)?
            .iter().map(community).collect::<Option<_>>().ok_or(Error::Protocol)
    }
    pub fn detail(&self, selected: u64) -> Result<Detail, Error> {
        if !(1..=MAX_ID).contains(&selected) { return Err(Error::InvalidRequest); }
        let r = self.get(&format!("/api/communities/{selected}"))?;
        let community = community(&r).ok_or(Error::Protocol)?;
        if community.id != selected { return Err(Error::Protocol); }
        let channels = r.get("channels").and_then(Json::array).ok_or(Error::Protocol)?
            .iter().map(channel).collect::<Option<_>>().ok_or(Error::Protocol)?;
        Ok(Detail { community, channels })
    }
    fn action(&self, body: &str) -> Result<Json, Error> {
        Ok(request(&self.origin, "/api/action", Some(body), Some(&self.token), false)?.json)
    }
    pub fn create_community(&self, value: &str) -> Result<(), Error> {
        if value.trim().is_empty() || value.chars().count() > 64 { return Err(Error::InvalidRequest); }
        let r=self.action(&format!("{{\"action\":\"community.create\",\"name\":{}}}", account_json::quote(value)))?;
        r.get("communityId").and_then(Json::number).filter(|n| (1..=MAX_ID).contains(n)).ok_or(Error::Protocol)?;
        Ok(())
    }
    pub fn accept_invite(&self, code: &Secret) -> Result<(), Error> {
        if !valid_token(code.0.trim()) { return Err(Error::InvalidInvite); }
        let mut body = Secret(String::from("{\"action\":\"invite.accept\",\"code\":"));
        account_json::quote_into(&mut body.0, code.0.trim());
        body.0.push('}');
        let r=self.action(&body.0)?;
        r.get("communityId").and_then(Json::number).filter(|n| (1..=MAX_ID).contains(n)).ok_or(Error::Protocol)?;
        Ok(())
    }
    pub fn create_channel(&self, selected: u64, voice: bool, value: &str) -> Result<(), Error> {
        if !(1..=MAX_ID).contains(&selected) || value.trim().is_empty() || value.chars().count() > 64 { return Err(Error::InvalidRequest); }
        let r=self.action(&format!("{{\"action\":\"channel.create\",\"communityId\":{selected},\"kind\":\"{}\",\"name\":{}}}",
            if voice { "voice" } else { "text" }, account_json::quote(value)))?;
        if r.get("communityId").and_then(Json::number)!=Some(selected) { return Err(Error::Protocol); }
        Ok(())
    }
    fn request_versioned_ticket(&self,path:&str,prefer_v2:bool)->Result<(Secret,std::time::Instant,u8),Error>{
        negotiate_ticket(prefer_v2,|body|request(&self.origin,path,Some(body),Some(&self.token),false).map(|r|r.json))
    }
    fn voice_ticket_mode(&self,key:ChannelKey,prefer_v2:bool)->Result<VoiceTicket,Error>{
        let path=format!("{}-ticket",voice_path(key)?);
        let(ticket,issued,version)=self.request_versioned_ticket(&path,prefer_v2)?;
        Ok(VoiceTicket{origin:self.origin.clone(),ticket,key,self_id:self.user.id,issued,version})
    }
    pub fn voice_ticket(&self,key:ChannelKey)->Result<VoiceTicket,Error>{self.voice_ticket_mode(key,true)}
    #[cfg(test)] pub fn voice_ticket_v1(&self,key:ChannelKey)->Result<VoiceTicket,Error>{self.voice_ticket_mode(key,false)}
    #[cfg(test)] fn media_ticket_mode(&self,key:ChannelKey,prefer_v2:bool)->Result<MediaTicket,Error>{
        let path=format!("{}-ticket",media_path(key)?);
        let(ticket,issued,version)=self.request_versioned_ticket(&path,prefer_v2)?;
        Ok(MediaTicket{origin:self.origin.clone(),ticket,key,self_id:self.user.id,issued,version})
    }
    pub fn media_ticket(&self,key:ChannelKey)->Result<MediaTicket,Error>{
        let path=format!("{}-ticket",media_path(key)?);
        let(ticket,issued,version)=negotiate_ticket_from(3,|body|request(&self.origin,&path,Some(body),Some(&self.token),false).map(|r|r.json))?;
        Ok(MediaTicket{origin:self.origin.clone(),ticket,key,self_id:self.user.id,issued,version})
    }
    #[cfg(test)] pub fn media_ticket_v2(&self,key:ChannelKey)->Result<MediaTicket,Error>{self.media_ticket_mode(key,true)}
    #[cfg(test)] pub fn media_ticket_v1(&self,key:ChannelKey)->Result<MediaTicket,Error>{self.media_ticket_mode(key,false)}
    pub fn messages(&self,key:ChannelKey)->Result<Vec<Message>,Error> {
        history(&self.get(&message_path(key)?)?)
    }
    pub fn send_message(&self,key:ChannelKey,value:&str,nonce:&str)->Result<Message,Error> {
        let text=message_text(value)?;
        let response=self.action(&send_body(key,&text,nonce)?)?;
        if response.get("communityId").and_then(Json::number)!=Some(key.community) ||
            response.get("channelId").and_then(Json::number)!=Some(key.channel) { return Err(Error::Protocol); }
        let m=response.get("message").and_then(message).ok_or(Error::Protocol)?;
        if m.sender_id!=self.user.id || m.username!=self.user.username || m.text!=text { return Err(Error::Protocol); }
        Ok(m)
    }
}

mod social_api;
pub use social_api::{Profile,Contact,Relation,Lookup,Conversation,DmPage,ContactAction,username_lookup,profile_fields};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]fn desktop_media_ticket_v3_explicit_downgrade_only(){
        let invalid=crate::account_json::parse(br#"{"error":"invalid_request"}"#).unwrap();
        let other=crate::account_json::parse(br#"{"error":"session"}"#).unwrap();
        let media="/api/communities/1/channels/2/media-ticket";
        let voice="/api/communities/1/channels/2/voice-ticket";
        assert!(unsupported_ticket_version(media,Some(r#"{"version":3}"#),400,&invalid));
        assert!(unsupported_ticket_version(voice,Some(r#"{"version":2}"#),400,&invalid));
        assert!(unsupported_ticket_version(media,Some(r#"{"version":2}"#),400,&invalid));
        assert!(!unsupported_ticket_version(voice,Some(r#"{"version":3}"#),400,&invalid));
        assert!(!unsupported_ticket_version("/api/action",Some(r#"{"version":3}"#),400,&invalid));
        assert!(!unsupported_ticket_version(media,Some(r#"{"version":3,"x":1}"#),400,&invalid));
        assert!(!unsupported_ticket_version(media,Some(r#"{"version":3}"#),400,&other));
        for status in [401,403,404,409,429,500,503]{assert!(!unsupported_ticket_version(media,Some(r#"{"version":3}"#),status,&invalid));}

        let success=|v:u8|{
            crate::account_json::parse(format!(r#"{{"ticket":"{}","expiresIn":15{} }}"#,"a".repeat(43),if v==1{String::new()}else{format!(r#","version":{v}"#)}).as_bytes()).unwrap()
        };
        let mut seen=vec![];
        let t=negotiate_ticket_from(3,|body|{seen.push(body.to_string());if body==r#"{"version":3}"#{Err(Error::UnsupportedMediaVersion)}else{Ok(success(2))}}).unwrap();
        assert_eq!(t.2,2);assert_eq!(seen,[r#"{"version":3}"#,r#"{"version":2}"#]);
        let mut seen=vec![];assert!(negotiate_ticket_from(3,|body|{seen.push(body.to_string());Err(Error::Transport)}).is_err());assert_eq!(seen.len(),1);
        assert!(negotiate_ticket_from(3,|_|Ok(success(2))).is_err());
    }


    #[test]
    fn origin_is_canonical_and_cannot_inject_headers() {
        assert_eq!(Origin::parse("https://EXAMPLE.test:443/").unwrap().text(), "https://example.test");
        let default = Origin::parse(DEFAULT_ORIGIN).unwrap();
        assert_eq!(default.port, 443);
        assert_eq!(default.text(), DEFAULT_ORIGIN);
        assert_eq!(Origin::parse("https://92.5.16.202:443/").unwrap().text(), DEFAULT_ORIGIN);
        assert_eq!(Origin::parse("https://127.0.0.1:8443").unwrap().text(), "https://127.0.0.1:8443");
        for bad in ["http://localhost", "https://user@localhost", "https://localhost/path", "https://localhost:0",
            "https://localhost?query", "https://localhost#x", "https://127.1", "https://1234", "https://a.12", "https://0x7f000001", "https://0x", "https://a.0X1",
            "https://localhost\r\nCookie: bad", "https://localhost:65536", "https://[::1]", "https://-host", "https://host//"] {
            assert!(Origin::parse(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn only_strict_origin_bound_cookie_is_accepted() {
        let token = "A".repeat(43);
        let good = format!("__Host-takt={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=1234");
        assert_eq!(read_session_cookie(&good).unwrap().0.as_str(), token.as_str());
        for bad in [good.replace("; Secure", ""), good.replace("SameSite=Strict", "SameSite=None"),
            format!("{good}; Domain=test"), good.replace(&token, "abc\r\nCookie"), good.replace("Path=/", "Path=/other"),
            good.replace("Max-Age=1234","Max-Age=0"), good.replace("; Max-Age=1234",""), format!("{good}; Secure")]
        { assert!(read_session_cookie(&bad).is_err()); }
    }
    #[test]
    fn response_shapes_validate_id_actor_and_channel_kind() {
        let j = account_json::parse(br#"{"user":{"id":1,"username":"alice","isOwner":true}}"#).unwrap();
        assert!(actor(&j).unwrap().is_owner);
        let j = account_json::parse(br#"{"id":0,"name":"x","role":"owner"}"#).unwrap();
        assert!(community(&j).is_none());
        let j = account_json::parse(br#"{"id":1,"name":"x","kind":"unexpected"}"#).unwrap();
        assert!(channel(&j).is_none());
        let j = account_json::parse(br#"{"error":"action_limited"}"#).unwrap();
        assert_eq!(Error::from_response(429, &j), Error::ActionLimited);
    }

    #[test]
    fn chat_path_draft_and_nonce_follow_protocol() {
        let key=ChannelKey{community:12,channel:34};
        assert_eq!(message_path(key).unwrap(),"/api/communities/12/channels/34/messages");
        assert!(message_path(ChannelKey{community:0,channel:34}).is_err());
        assert!(message_path(ChannelKey{community:1,channel:MAX_ID+1}).is_err());
        let norm=message_text("  Привет 😃\r\nснова\t!").unwrap();
        assert_eq!(norm,"  Привет 😃\nснова\t!");
        assert!(message_text(&"😃".repeat(500)).is_ok());
        assert!(message_text(&"😃".repeat(501)).is_err());
        for bad in ["", "\t \n", "x\rY", "x\u{0}", "x\u{85}", "x\u{202e}", "x\u{2028}"] {
            assert_eq!(message_text(bad),Err(Error::InvalidMessage));
        }
        let nonce="0a".repeat(16);
        let raw=send_body(key,"quote \" slash \\ \r\n",&nonce).unwrap();
        let j=account_json::parse(raw.as_bytes()).unwrap();
        assert_eq!(j.get("action").and_then(Json::text),Some("message.send"));
        assert_eq!(j.get("communityId").and_then(Json::number),Some(12));
        assert_eq!(j.get("channelId").and_then(Json::number),Some(34));
        assert_eq!(j.get("text").and_then(Json::text),Some("quote \" slash \\ \n"));
        assert_eq!(j.get("clientNonce").and_then(Json::text),Some(nonce.as_str()));
        assert!(send_body(key,"text",&nonce.to_uppercase()).is_err());
        assert!(send_body(key,"text","short").is_err());
        assert!(valid_nonce(&message_nonce().unwrap()));
        assert!(!actual_member("admin"));
        for role in ["owner","moderator","member"] { assert!(actual_member(role)); }
    }

    #[test]
    fn server_history_is_bounded_sorted_and_safe_plain_text() {
        let row=|id|format!(r#"{{"id":{id},"senderId":1,"username":"alice","text":"hi","createdAt":100}}"#);
        let rows=|ids:Vec<u64>|format!(r#"{{"messages":[{}]}}"#,ids.into_iter().map(row).collect::<Vec<_>>().join(","));
        let good=account_json::parse(rows((1..=50).collect()).as_bytes()).unwrap();
        let data=history(&good).unwrap();
        assert_eq!(data.len(),50);
        assert_eq!(data[0].username,"alice");
        assert_eq!(data[49].id,50);
        for bad in [rows(vec![1,1]), rows(vec![2,1]), rows((1..=51).collect()), rows(vec![0])] {
            assert!(history(&account_json::parse(bad.as_bytes()).unwrap()).is_err());
        }
        let bad=account_json::parse(br#"{"id":1,"senderId":1,"username":"bob","text":"x\u0000","createdAt":101}"#).unwrap();
        assert!(message(&bad).is_none());
        for (code,status,expected) in [("nonce_conflict",409,Error::NonceConflict),("message_expired",409,Error::MessageExpired),
            ("message_limited",429,Error::MessageLimited),("history_limited",429,Error::HistoryLimited)] {
            let j=account_json::parse(format!(r#"{{"error":"{code}"}}"#).as_bytes()).unwrap();
            assert_eq!(Error::from_response(status,&j),expected);
        }
    }
    #[test] fn exact_ticket_fallback_and_strict_version(){
        let path="/api/communities/1/channels/2/voice-ticket";
        let invalid=account_json::parse(br#"{"error":"invalid_request"}"#).unwrap();
        assert!(unsupported_ticket_version(path,Some(r#"{"version":2}"#),400,&invalid));
        for status in [401,403,404,413,415,429,503]{assert!(!unsupported_ticket_version(path,Some(r#"{"version":2}"#),status,&invalid));}
        let make=|version:Option<u8>|account_json::parse(format!(r#"{{"ticket":"{}","expiresIn":15{}}}"#,"a".repeat(43),version.map(|v|format!(r#","version":{v}"#)).unwrap_or_default()).as_bytes()).unwrap();
        let mut calls=Vec::new();
        let (_,_,v)=negotiate_ticket(true,|body|{calls.push(body.to_owned());if calls.len()==1{Err(Error::UnsupportedMediaVersion)}else{Ok(make(None))}}).unwrap();
        assert_eq!(v,1);assert_eq!(calls,[r#"{"version":2}"#,"{}"]);
        assert_eq!(negotiate_ticket(true,|_|Ok(make(Some(2)))).unwrap().2,2);
        assert!(matches!(negotiate_ticket(true,|_|Ok(make(None))),Err(Error::Protocol)));
        for err in [Error::InvalidRequest,Error::Session,Error::Limited,Error::Transport,Error::NotFound]{
            let mut n=0;assert!(negotiate_ticket(true,|_|{n+=1;Err(err)}).is_err());assert_eq!(n,1);
        }
    }

}

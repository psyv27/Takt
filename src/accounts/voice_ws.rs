//! Native same-origin RFC6455 upgrade. WinHTTP enforces certificate and
//! hostname verification, masks client frames, and handles WebSocket framing.
//! A one-time media ticket is the only credential given to this module.
use super::*;
use std::{sync::Arc, time::Duration};
const MAX_FRAME: usize = 4096;
const BINARY: u32 = 0;
const BINARY_FRAGMENT: u32 = 1;
const TEXT: u32 = 2;
const TEXT_FRAGMENT: u32 = 3;
const CLOSED: u32 = 4;

#[link(name="winhttp")]
extern "system" {
    fn WinHttpWebSocketCompleteUpgrade(request: Internet, context: usize) -> Internet;
    fn WinHttpWebSocketSend(websocket: Internet, kind: u32, buf: *const c_void, len: u32) -> u32;
    fn WinHttpWebSocketReceive(websocket: Internet, buf: *mut c_void, len: u32, read: *mut u32, kind: *mut u32) -> u32;
    fn WinHttpWebSocketShutdown(websocket: Internet, status: u16, reason: *const c_void, len: u32) -> u32;
    fn WinHttpWebSocketQueryCloseStatus(websocket: Internet, status: *mut u16, reason: *mut c_void, cap: u32, used: *mut u32) -> u32;
}
// https://learn.microsoft.com/windows/win32/winhttp/concurrency-in-winhttp
// WinHTTP supports one concurrent send-side (Send/Shutdown) and one separate
// receive-side operation. The two non-cloneable endpoints below are the only
// way to use the handle. Arc keeps every parent and the socket alive until both
// sides finish. We never use WebSocketClose/CloseHandle during pending calls.
struct Socket {
    websocket: Handle,
    _connection: Handle,
    _session: Handle,
}
unsafe impl Send for Socket {}
unsafe impl Sync for Socket {}
pub struct Sender { inner: Arc<Socket>, shut: bool }
pub struct Receiver { inner: Arc<Socket> }
pub enum Incoming {
    Text(Vec<u8>), Binary(Vec<u8>), Close(&'static str),
}

fn upgrade_status(status:u32)->Error {
    match status {
        401=>Error::VoiceTicket, 403=>Error::Forbidden, 404=>Error::NotFound,
        409=>Error::VoiceBusy, 429=>Error::VoiceLimited, 503=>Error::VoiceUnavailable,
        _=>Error::Protocol,
    }
}
unsafe fn exact_protocol(req:&Handle,protocol:&str)->Result<(),Error> {
    let name=wide("Sec-WebSocket-Protocol");
    let mut value=[0u16;80];
    let mut len=(value.len()*2) as u32;
    let mut index=0;
    check(WinHttpQueryHeaders(req.0,65535,name.as_ptr(),value.as_mut_ptr().cast(),&mut len,&mut index))?;
    if len%2!=0 || len as usize/2>value.len() {return Err(Error::Protocol)}
    let actual=String::from_utf16(&value[..len as usize/2]).map_err(|_|Error::Protocol)?;
    if actual.trim_end_matches('\0')!=protocol {return Err(Error::Protocol)}
    len=(value.len()*2) as u32;
    let duplicate=WinHttpQueryHeaders(req.0,65535,name.as_ptr(),value.as_mut_ptr().cast(),&mut len,&mut index);
    if duplicate!=0 || GetLastError()!=12150 {return Err(Error::Protocol)}
    // The protocol negotiates no extensions (including permessage-deflate).
    // Reject any returned extension header, even empty/oversized; the media
    // parser must never consume compressed or extension-dependent payloads.
    let ext=wide("Sec-WebSocket-Extensions");
    len=(value.len()*2) as u32;
    index=0;
    let negotiated=WinHttpQueryHeaders(req.0,65535,ext.as_ptr(),value.as_mut_ptr().cast(),&mut len,&mut index);
    if negotiated!=0 || GetLastError()!=12150 {return Err(Error::Protocol)}
    Ok(())
}
fn authorization_headers(ticket:&VoiceTicket)->Secret {
    Secret(format!("Authorization: TaktVoice {}\r\nOrigin: {}\r\nX-Takt: 1\r\nSec-WebSocket-Protocol: {}\r\nCache-Control: no-store\r\n",
        ticket.ticket.0,ticket.origin.text(),voice_subprotocol(ticket.version)))
}
pub fn connect(ticket:VoiceTicket)->Result<(Sender,Receiver),Error> {
    if ticket.issued.elapsed()>=Duration::from_secs(15) {return Err(Error::VoiceTicket)}
    let path=voice_path(ticket.key)?;let protocol=voice_subprotocol(ticket.version);
    unsafe {
        let web=Handle::new(WinHttpOpen(wide("Takt Voice/1").as_ptr(),1,null(),null(),0))?;
        web.option(84,0x2000)?; // TLS 1.3 only
        check(WinHttpSetTimeouts(web.0,5000,5000,5000,22000))?;
        let conn=Handle::new(WinHttpConnect(web.0,wide(&ticket.origin.host).as_ptr(),ticket.origin.port,0))?;
        let req=Handle::new(WinHttpOpenRequest(conn.0,wide("GET").as_ptr(),wide(&path).as_ptr(),
            null(),null(),null(),0x0080_0000))?;
        req.option(63,1|2|4)?; // disable cookies, redirects, authentication
        req.option(88,0)?; // never follow redirect
        check(WinHttpSetOption(req.0,114,null(),0))?; // UPGRADE_TO_WEB_SOCKET
        let headers=authorization_headers(&ticket);
        let mut encoded=wide(&headers.0);
        let sent=WinHttpSendRequest(req.0,encoded.as_ptr(),(encoded.len()-1) as u32,null(),0,0,0);
        wipe_utf16(&mut encoded);
        // Header/ticket string buffers are cleared by Secret. Don't carry a
        // parent Account Session or token into either media endpoint.
        drop(headers);
        drop(ticket);
        check(sent)?;
        check(WinHttpReceiveResponse(req.0,null_mut()))?;
        let mut status=0u32;
        let mut len=4u32;
        check(WinHttpQueryHeaders(req.0,19|0x2000_0000,null(),(&mut status as *mut u32).cast(),&mut len,null_mut()))?;
        if status!=101 { return Err(upgrade_status(status)); }
        exact_protocol(&req,protocol)?;
        let websocket=Handle::new(WinHttpWebSocketCompleteUpgrade(req.0,0))?;
        drop(req);
        let inner=Arc::new(Socket{websocket,_connection:conn,_session:web});
        Ok((Sender{inner:inner.clone(),shut:false},Receiver{inner}))
    }
}
impl Sender {
    fn send(&mut self,kind:u32,bytes:&[u8])->Result<(),Error> {
        if self.shut || bytes.len()>MAX_FRAME {return Err(Error::Protocol)}
        if unsafe{WinHttpWebSocketSend(self.inner.websocket.0,kind,bytes.as_ptr().cast(),bytes.len() as u32)}!=0 {
            return Err(Error::Transport)
        }
        crate::performance::ACCOUNT_PAYLOAD.sent(bytes.len());
        Ok(())
    }
    pub fn text(&mut self,msg:&str)->Result<(),Error>{self.send(TEXT,msg.as_bytes())}
    pub fn binary(&mut self,bytes:&[u8])->Result<(),Error>{self.send(BINARY,bytes)}
    pub fn shutdown(&mut self) {
        if !self.shut {
            self.shut=true;
            unsafe { WinHttpWebSocketShutdown(self.inner.websocket.0,1000,null(),0); }
        }
    }
}
impl Drop for Sender { fn drop(&mut self){ self.shutdown(); } }

fn close_reason(code:u16,reason:&[u8])->&'static str {
    match (code,reason) {
        (1000,_)=>"Звонок завершён.",
        (1008,b"session")=>"Сессия завершена. Войдите снова.",
        (1008,b"not_found")=>"Голосовой канал недоступен.",
        (1008,b"limited")=>"Превышен лимит голосового канала.",
        (1008,b"slow")=>"Соединение слишком медленное. Звонок завершён.",
        (1008,b"protocol")|(1009,_)=>"Несовместимый голосовой протокол.",
        (1011,_)=>"Ошибка голосового сервера.",
        _=>"Голосовое соединение закрыто.",
    }
}
impl Receiver {
    pub fn next(&mut self)->Result<Incoming,Error>{
        let mut result=Vec::with_capacity(512);
        let mut text=None;
        let mut buffer=[0u8;MAX_FRAME];
        loop {
            let(mut n,mut kind)=(0u32,0u32);
            let rc=unsafe{WinHttpWebSocketReceive(self.inner.websocket.0,buffer.as_mut_ptr().cast(),
                buffer.len() as u32,&mut n,&mut kind)};
            if rc!=0 {return Err(Error::Transport)}
            if kind==CLOSED {
                let(mut code,mut used)=(0u16,0u32);
                let mut reason=[0u8;123];
                if unsafe{WinHttpWebSocketQueryCloseStatus(self.inner.websocket.0,&mut code,reason.as_mut_ptr().cast(),
                    reason.len() as u32,&mut used)}!=0 || used as usize>reason.len() {
                    return Ok(Incoming::Close("Голосовое соединение закрыто."))
                }
                return Ok(Incoming::Close(close_reason(code,&reason[..used as usize])))
            }
            let is_text=match kind {TEXT|TEXT_FRAGMENT=>true,BINARY|BINARY_FRAGMENT=>false,_=>return Err(Error::Protocol)};
            if text.is_some_and(|previous|previous!=is_text) || n as usize>buffer.len() || result.len()+n as usize>MAX_FRAME {
                return Err(Error::Protocol)
            }
            crate::performance::ACCOUNT_PAYLOAD.received(n as usize);
            text=Some(is_text);
            result.extend_from_slice(&buffer[..n as usize]);
            if kind==TEXT || kind==BINARY {
                return Ok(if is_text {Incoming::Text(result)} else {Incoming::Binary(result)})
            }
            // A zero-length fragment cannot consume unbounded work.
            if n==0 || result.len()==MAX_FRAME {return Err(Error::Protocol)}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn media_headers_are_same_origin_and_ticket_only(){
        let ticket=VoiceTicket{origin:Origin::parse("https://example.test:8443").unwrap(),ticket:Secret("a".repeat(43)),
            key:ChannelKey{community:4,channel:5},self_id:7,version:1,issued:std::time::Instant::now()};
        let header=authorization_headers(&ticket);
        assert!(header.0.starts_with("Authorization: TaktVoice "));
        assert!(header.0.contains("\r\nOrigin: https://example.test:8443\r\n"));
        assert!(header.0.contains("\r\nX-Takt: 1\r\nSec-WebSocket-Protocol: takt.voice.pcmu.v1\r\n"));
        assert!(!header.0.contains("Cookie:"));assert!(!header.0.contains("__Host-takt"));
        assert_eq!(voice_path(ticket.key).unwrap(),"/api/communities/4/channels/5/voice");
    }
    #[test] fn ws_rejections_and_fixed_close_statuses() {
        assert_eq!(upgrade_status(401),Error::VoiceTicket);
        assert_eq!(upgrade_status(409),Error::VoiceBusy);
        assert_eq!(upgrade_status(302),Error::Protocol);
        assert_eq!(close_reason(1008,b"session"),"Сессия завершена. Войдите снова.");
        assert!(!close_reason(999,b"private payload").contains("private payload"));
    }
}

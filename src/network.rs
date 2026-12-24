//! One private LAN or relayed room, a single authenticated guest, ordered records.
//! All operations that can block on the network run away from the UI.
use crate::{
    audio::{self, Speaker, BLOCK},
    crypto::{self, Aes, Secret},
};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        atomic::{
            AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
mod relay;
type Result<T> = io::Result<T>;
const MAX: usize = 2049;
const GREETING: &[u8] = b"TAKT/2-DOT-A2";
const TIMEOUT: Duration = Duration::from_secs(4);
const PING: u8 = 0;
const TEXT: u8 = 1;
const SPEECH: u8 = 2;
const JOIN: u8 = 3;
const ACCEPT: u8 = 4;
const GOODBYE: u8 = 5;
const VOICE_STATE: u8 = 6;
const GAMES_TEXT: u8 = 7;
const GENERAL: u8 = 0;
const GAMES: u8 = 1;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Проверьте приглашение")
}
fn local_ip(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || u32::from(ip) >> 22 == 0x191
}
#[link(name = "iphlpapi")]
extern "system" {
    fn GetIpAddrTable(table: *mut u32, size: *mut u32, sort: i32) -> u32;
}
pub fn addresses() -> Vec<Ipv4Addr> {
    // MIB_IPADDRTABLE consists of a count and six DWORDs per row.
    let mut buf = vec![0u32; 1537];
    let mut n = (buf.len() * 4) as u32;
    let mut ips = Vec::new();
    if unsafe { GetIpAddrTable(buf.as_mut_ptr(), &mut n, 0) } == 0 {
        for row in buf[1..].chunks_exact(6).take(buf[0] as usize) {
            let ip = Ipv4Addr::from(row[0].to_ne_bytes());
            if !ip.is_loopback() && local_ip(ip) && !ips.contains(&ip) {
                ips.push(ip);
            }
        }
    }
    ips.sort_by_key(|ip| ip.is_link_local());
    ips.push(Ipv4Addr::LOCALHOST);
    ips
}
fn invitation(addr: SocketAddrV4, key: &Secret) -> String {
    use std::fmt::Write;
    let mut code = format!("takt2a2/{addr}/");
    for x in key {
        write!(code, "{x:02x}").unwrap();
    }
    code
}
fn parse(s: &str) -> Result<(SocketAddrV4, Secret)> {
    let s = s.trim();
    let (scheme, rest) = s.split_once('/').ok_or_else(invalid)?;
    if scheme != "takt2a2" {
        if scheme.strip_prefix("takt").is_some_and(|v| {
            v.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && v.bytes().all(|b| b.is_ascii_alphanumeric())
        }) {
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "Несовместимая версия приглашения. Установите одинаковую версию Takt (0.2.0-alpha.3) и создайте новое приглашение."));
        }
        return Err(invalid());
    }
    let (a, k) = rest.split_once('/').ok_or_else(invalid)?;
    let addr = a.parse::<SocketAddrV4>().map_err(|_| invalid())?;
    if addr.port() < 1024 || !local_ip(*addr.ip()) || k.len() != 64 || !k.is_ascii() {
        return Err(invalid());
    }
    let mut key = [0; 32];
    for (i, v) in key.iter_mut().enumerate() {
        *v = u8::from_str_radix(&k[2 * i..2 * i + 2], 16).map_err(|_| invalid())?;
    }
    Ok((addr, key))
}

struct Pipe {
    socket: TcpStream,
    cipher: Aes,
}
impl Pipe {
    fn write(&mut self, kind: u8, data: &[u8]) -> Result<usize> {
        if data.len() >= MAX {
            return Err(invalid());
        }
        let mut buf = Vec::with_capacity(1 + data.len());
        buf.push(kind);
        buf.extend_from_slice(data);
        let mut tag = [0; 16];
        let enc = self.cipher.transform(true, &buf, &mut tag)?;
        let mut out = Vec::with_capacity(18 + enc.len());
        out.extend_from_slice(&(enc.len() as u16).to_be_bytes());
        out.extend_from_slice(&enc);
        out.extend_from_slice(&tag);
        self.socket.write_all(&out)?;
        Ok(out.len())
    }
    fn read(&mut self) -> Result<Vec<u8>> {
        let mut size = [0; 2];
        self.socket.read_exact(&mut size)?;
        let n = u16::from_be_bytes(size) as usize;
        if !(1..=MAX).contains(&n) {
            return Err(invalid());
        }
        let mut buf = vec![0; n];
        let mut tag = [0; 16];
        self.socket.read_exact(&mut buf)?;
        self.socket.read_exact(&mut tag)?;
        self.cipher.transform(false, &buf, &mut tag)
    }
}
struct Pair {
    tx: Pipe,
    rx: Pipe,
}
fn authenticate(socket: TcpStream, host: bool, psk: &Secret) -> Result<Pair> {
    authenticate_with_greeting(socket, host, psk, GREETING)
}
fn authenticate_with_greeting(
    mut socket: TcpStream,
    host: bool,
    psk: &Secret,
    greeting: &[u8],
) -> Result<Pair> {
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.set_write_timeout(Some(TIMEOUT))?;
    let mine = crypto::random::<32>()?;
    let mut other = [0; 32];
    socket.write_all(&mine)?;
    socket.read_exact(&mut other)?;
    let (server, client) = if host { (mine, other) } else { (other, mine) };
    // Fixed length random challenges provide a new context even after a failed join.
    let key = |direction: u8| -> Result<Aes> {
        let context = [greeting, &server, &client, &[direction]].concat();
        Aes::new(&crypto::derive(psk, &context)?)
    };
    let mut tx = Pipe {
        socket: socket.try_clone()?,
        cipher: key(host as u8)?,
    };
    let mut rx = Pipe {
        socket,
        cipher: key((!host) as u8)?,
    };
    if host {
        if rx.read()? != [JOIN] {
            return Err(invalid());
        }
        tx.write(ACCEPT, &[])?;
    } else {
        tx.write(JOIN, &[])?;
        if rx.read()? != [ACCEPT] {
            return Err(invalid());
        }
    }
    rx.socket.set_read_timeout(Some(Duration::from_secs(23)))?;
    Ok(Pair { tx, rx })
}
#[derive(Debug)]
pub enum Event {
    Connected,
    RelayReady,
    Message(String),
    ChannelMessage(u8, String),
    RemoteVoice(bool),
    Info(&'static str),
    Ended(&'static str),
}
enum Frame {
    Text(u8, String),
    Sound {
        mic: usize,
        target: u32,
        data: [u8; BLOCK],
    },
    Wake,
    Quit,
}
// Only the playback worker owns WinMM handles; dropping the sender wakes it
// even when the network reader is blocked waiting for its next packet.
struct Playback {
    local: u32,
    peer: u32,
    send: SyncSender<[u8; BLOCK]>,
}
#[derive(Default)]
struct Shared {
    closed: AtomicBool,
    connected: AtomicBool,
    // Odd generations are joined. Leaving and rejoining never reuses the
    // previous generation, so buffered speech cannot spill into a new call.
    voice: AtomicU32,
    peer_voice: AtomicU32,
    playback: Mutex<Option<Playback>>,
    mic: AtomicUsize,
    gate: AtomicBool,
    sent: AtomicU64,
    received: AtomicU64,
    socket: Mutex<Option<TcpStream>>,
}
impl Shared {
    fn stop(&self) {
        self.closed.store(true, SeqCst);
        self.connected.store(false, SeqCst);
        self.mute();
        self.reset_playback();
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    fn open(&self) -> bool {
        !self.closed.load(SeqCst)
    }
    fn mute(&self) {
        // Increment rather than clearing the low bit: an old capture worker
        // must never become current again after mute -> unmute.
        let mut m = self.mic.load(SeqCst);
        while m & 1 != 0 {
            match self
                .mic
                .compare_exchange_weak(m, m.wrapping_add(1), SeqCst, SeqCst)
            {
                Ok(_) => break,
                Err(current) => m = current,
            }
        }
    }
    fn reset_playback(&self) {
        self.playback.lock().unwrap().take();
    }
    fn accepts_speech(&self, local: u32, peer: u32) -> bool {
        self.open()
            && local & 1 != 0
            && peer & 1 != 0
            && self.voice.load(SeqCst) == local
            && self.peer_voice.load(SeqCst) == peer
    }
    fn play(self: &Arc<Self>, local: u32, data: [u8; BLOCK], notes: &SyncSender<Event>) {
        let peer = self.peer_voice.load(SeqCst);
        let mut slot = self.playback.lock().unwrap();
        if !self.accepts_speech(local, peer) {
            return;
        }
        if !slot
            .as_ref()
            .is_some_and(|s| (s.local, s.peer) == (local, peer))
        {
            let (send, frames) = mpsc::sync_channel::<[u8; BLOCK]>(4);
            let shared = self.clone();
            let post = notes.clone();
            thread::spawn(move || {
                let mut output: Option<Speaker> = None;
                while let Ok(block) = frames.recv() {
                    if !shared.accepts_speech(local, peer) {
                        break;
                    }
                    if output.is_none() {
                        output = Speaker::open().ok();
                    }
                    if !shared.accepts_speech(local, peer) {
                        break;
                    }
                    if output.as_mut().is_none_or(|d| d.play(&block).is_err()) {
                        let _ = post.try_send(Event::Info(
                            "Нет звука. Проверьте устройство вывода и кодек GSM.",
                        ));
                        break;
                    }
                }
            });
            *slot = Some(Playback { local, peer, send });
        }
        // A slow output device drops audio, never blocking text/voice status.
        // After a device error do not retry every frame; rejoining retries.
        let _ = slot.as_ref().unwrap().send.try_send(data);
    }
}
pub struct Room {
    pub events: Receiver<Event>,
    frames: SyncSender<Frame>,
    shared: Arc<Shared>,
    notes: SyncSender<Event>,
}
impl Drop for Room {
    fn drop(&mut self) {
        self.shared.stop();
        let _ = self.frames.try_send(Frame::Quit);
    }
}
impl Room {
    pub fn host(ip: Ipv4Addr) -> Result<(Self, String)> {
        if !local_ip(ip) {
            return Err(invalid());
        }
        let sock = TcpListener::bind((ip, 0))?;
        sock.set_nonblocking(true)?;
        let key: Secret = crypto::random()?;
        let code = invitation(SocketAddrV4::new(ip, sock.local_addr()?.port()), &key);
        let room = Self::start(
            move |shared, _| {
                let start = Instant::now();
                while shared.open() && start.elapsed() < Duration::from_secs(300) {
                    match sock.accept() {
                        Ok((stream, SocketAddr::V4(a))) if local_ip(*a.ip()) => {
                            if let Ok(p) = authenticate(stream, true, &key) {
                                return Ok(p);
                            }
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(140))
                        }
                        Err(e) => return Err(e),
                    }
                }
                Err(io::ErrorKind::TimedOut.into())
            },
            true,
        );
        Ok((room, code))
    }
    /// Internet mode. Both clients connect out to a relay; neither opens
    /// an inbound port on the user's computer or needs a VPN.
    pub fn host_relay(address: &str, host_key: &str) -> Result<(Self, String)> {
        let address = relay::RelayAddress::parse(address)?;
        let host_key = relay::PilotKey::parse(host_key)?;
        let id: relay::RoomId = crypto::random()?;
        let key: Secret = crypto::random()?;
        let code = relay::invitation(&address, &id, &key);
        let room = Self::start(
            move |shared, notes| {
                let socket = relay::host(&address, &id, host_key, shared, || {
                    notes
                        .send(Event::RelayReady)
                        .map_err(|_| io::ErrorKind::Interrupted.into())
                })?;
                authenticate_with_greeting(socket, true, &key, relay::GREETING)
                    .map_err(|_| relay::authentication_failure())
            },
            true,
        );
        Ok((room, code))
    }
    pub fn join(code: &str) -> Result<Self> {
        if code.trim().starts_with(relay::LEGACY_PREFIX) {
            return Err(relay::unsupported_invitation());
        }
        if code.trim().starts_with(relay::PREFIX) {
            let (address, id, key) = relay::parse(code)?;
            return Ok(Self::start(
                move |shared, _| {
                    let socket = relay::join(&address, &id, shared)?;
                    authenticate_with_greeting(socket, false, &key, relay::GREETING)
                        .map_err(|_| relay::authentication_failure())
                },
                false,
            ));
        }
        let (addr, key) = parse(code)?;
        Ok(Self::start(
            move |_, _| {
                authenticate(
                    TcpStream::connect_timeout(&addr.into(), Duration::from_secs(7))?,
                    false,
                    &key,
                )
            },
            false,
        ))
    }
    fn start(
        connect: impl FnOnce(&Shared, &SyncSender<Event>) -> Result<Pair> + Send + 'static,
        host: bool,
    ) -> Self {
        let (notes, events) = mpsc::sync_channel(64);
        let (frames, out) = mpsc::sync_channel(8);
        let shared = Arc::new(Shared::default());
        shared.gate.store(true, Relaxed);
        let state = shared.clone();
        let post = notes.clone();
        let wake = frames.clone();
        thread::spawn(move || {
            let p = match connect(&state, &post) {
                Ok(pair) if state.open() => pair,
                result => {
                    let reason = match &result {
                        Err(error) => relay::reason(error),
                        Ok(_) => None,
                    };
                    state.stop();
                    let _ = post.send(Event::Ended(reason.unwrap_or(if host {
                        "Срок приглашения истёк. Создайте комнату снова."
                    } else {
                        "Нет связи. Проверьте код, сеть и доступность комнаты."
                    })));
                    return;
                }
            };
            match p.rx.socket.try_clone() {
                Ok(s) => *state.socket.lock().unwrap() = Some(s),
                Err(_) => {
                    state.stop();
                    let _ = post.send(Event::Ended("Не удалось открыть соединение."));
                    return;
                }
            }
            if !state.open() {
                state.stop();
                return;
            }
            state.sent.store(51, Relaxed);
            state.received.store(51, Relaxed);
            state.connected.store(true, SeqCst);
            if post.send(Event::Connected).is_err() {
                state.stop();
                return;
            }
            let write_state = state.clone();
            let mut tx = p.tx;
            thread::spawn(move || {
                let mut announced = 0;
                while write_state.open() {
                    let pending = out.recv_timeout(Duration::from_secs(7));
                    if !write_state.open() {
                        break;
                    }
                    // Publish the latest voice membership before audio. A full
                    // queue already wakes the writer, so leave cannot be lost.
                    let local = write_state.voice.load(SeqCst);
                    if local != announced {
                        match tx.write(VOICE_STATE, &local.to_be_bytes()) {
                            Ok(n) => {
                                write_state.sent.fetch_add(n as u64, Relaxed);
                            }
                            Err(_) => break,
                        }
                        announced = local;
                    }
                    let r = match pending {
                        Ok(Frame::Text(kind, s)) => tx.write(kind, s.as_bytes()),
                        Ok(Frame::Sound { mic, target, data }) => {
                            if write_state.mic.load(SeqCst) != mic
                                || !write_state.accepts_speech(local, target)
                            {
                                continue;
                            }
                            let mut packet = [0; 4 + BLOCK];
                            packet[..4].copy_from_slice(&target.to_be_bytes());
                            packet[4..].copy_from_slice(&data);
                            tx.write(SPEECH, &packet)
                        }
                        Ok(Frame::Wake) => continue,
                        Ok(Frame::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => tx.write(PING, &[]),
                    };
                    match r {
                        Ok(n) => {
                            write_state.sent.fetch_add(n as u64, Relaxed);
                        }
                        Err(_) => break,
                    }
                }
                write_state.stop();
            });
            let _ = receive(p.rx, &state, &post);
            state.stop();
            let _ = wake.try_send(Frame::Quit);
            let _ = post.send(Event::Ended("Соединение закрыто."));
        });
        Self {
            events,
            frames,
            shared,
            notes,
        }
    }
    #[cfg(test)]
    pub fn send(&self, s: String) -> bool {
        self.send_channel(GENERAL, s)
    }
    pub fn send_channel(&self, channel: u8, s: String) -> bool {
        let kind = match channel {
            GENERAL => TEXT,
            GAMES => GAMES_TEXT,
            _ => return false,
        };
        self.shared.open()
            && self.shared.connected.load(SeqCst)
            && !s.is_empty()
            && s.len() < MAX
            && self.frames.try_send(Frame::Text(kind, s)).is_ok()
    }
    pub fn voice(&self) -> bool {
        self.shared.open()
            && self.shared.connected.load(SeqCst)
            && self.shared.voice.load(SeqCst) & 1 != 0
    }
    pub fn toggle_voice(&self) -> bool {
        if !self.shared.open() || !self.shared.connected.load(SeqCst) {
            return false;
        }
        self.shared.voice.fetch_add(1, SeqCst);
        self.shared.mute(); // every join is listen-only until explicitly unmuted
        self.shared.reset_playback();
        match self.frames.try_send(Frame::Wake) {
            Ok(()) | Err(TrySendError::Full(_)) => self.voice(),
            Err(TrySendError::Disconnected(_)) => {
                self.shared.stop();
                false
            }
        }
    }
    pub fn stats(&self) -> (u64, u64) {
        (
            self.shared.sent.load(Relaxed),
            self.shared.received.load(Relaxed),
        )
    }
    pub fn gating(&self) -> bool {
        self.shared.gate.load(Relaxed)
    }
    pub fn toggle_gate(&self) {
        self.shared.gate.fetch_xor(true, Relaxed);
    }
    pub fn mic(&self) -> bool {
        self.voice() && self.shared.mic.load(SeqCst) & 1 != 0
    }
    pub fn toggle_mic(&self) {
        if !self.voice() {
            return;
        }
        let local = self.shared.voice.load(SeqCst);
        let epoch = self.shared.mic.fetch_add(1, SeqCst).wrapping_add(1);
        if epoch & 1 == 0 {
            return;
        }
        let st = self.shared.clone();
        let q = self.frames.clone();
        let notify = self.notes.clone();
        thread::spawn(move || {
            let active =
                || st.open() && st.voice.load(SeqCst) == local && st.mic.load(SeqCst) == epoch;
            if !active() {
                return;
            }
            let result = audio::capture(
                active,
                || st.gate.load(Relaxed),
                |buf| {
                    let target = st.peer_voice.load(SeqCst);
                    if target & 1 != 0 && active() {
                        let _ = q.try_send(Frame::Sound {
                            mic: epoch,
                            target,
                            data: buf,
                        });
                    }
                },
            );
            if result.is_err()
                && st
                    .mic
                    .compare_exchange(epoch, epoch.wrapping_add(1), SeqCst, SeqCst)
                    .is_ok()
            {
                let _ = notify.try_send(Event::Info(
                    "Нет доступа к микрофону или кодеку GSM. Проверьте настройки звука Windows.",
                ));
            }
        });
    }
}
fn receive(mut pipe: Pipe, st: &Arc<Shared>, post: &SyncSender<Event>) -> Result<()> {
    while st.open() {
        let data = pipe.read()?;
        st.received.fetch_add((18 + data.len()) as u64, Relaxed);
        match data[0] {
            PING if data.len() == 1 => {}
            GOODBYE if data.len() == 1 => break,
            TEXT | GAMES_TEXT if data.len() > 1 => {
                let msg = std::str::from_utf8(&data[1..]).map_err(|_| invalid())?;
                let clean:String=msg.chars().filter(|c|!c.is_control()&&!matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{2028}'|'\u{2029}')).collect();
                let event = if data[0] == TEXT {
                    Event::Message(clean)
                } else {
                    Event::ChannelMessage(GAMES, clean)
                };
                post.send(event).map_err(|_| invalid())?;
            }
            VOICE_STATE if data.len() == 5 => {
                let epoch = u32::from_be_bytes(data[1..].try_into().unwrap());
                if st.peer_voice.swap(epoch, SeqCst) != epoch {
                    st.reset_playback();
                    post.send(Event::RemoteVoice(epoch & 1 != 0))
                        .map_err(|_| invalid())?;
                }
            }
            SPEECH if data.len() == 5 + BLOCK => {
                let target = u32::from_be_bytes(data[1..5].try_into().unwrap());
                st.play(target, data[5..].try_into().unwrap(), post);
            }
            _ => return Err(invalid()),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn next(r: &Room) -> Event {
        r.events.recv_timeout(Duration::from_secs(9)).unwrap()
    }
    #[test]
    fn parse_invite() {
        let key = [5; 32];
        let addr = "100.67.0.1:38742".parse().unwrap();
        assert_eq!(parse(&invitation(addr, &key)).unwrap(), (addr, key));
        let v1 = invitation(addr, &key).replacen("takt2a2/", "takt1/", 1);
        let err = parse(&v1).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        assert!(err.to_string().contains("одинаковую версию"));
        let interim = invitation(addr, &key).replacen("takt2a2/", "takt2/", 1);
        assert_eq!(
            parse(&interim).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert!(parse("takt2a2/1.1.1.1:80/x").is_err());
        assert!(parse(&invitation("8.8.8.8:4000".parse().unwrap(), &key)).is_err());
    }
    #[test]
    fn chat_and_disconnect() {
        let (a, code) = Room::host(Ipv4Addr::LOCALHOST).unwrap();
        let (addr, _) = parse(&code).unwrap();
        let wrong = Room::join(&invitation(addr, &[0; 32])).unwrap();
        assert!(matches!(next(&wrong), Event::Ended(_)));
        let b = Room::join(&code).unwrap();
        assert!(matches!(next(&a), Event::Connected));
        assert!(matches!(next(&b), Event::Connected));
        assert!(!a.mic() && !b.mic() && a.gating());
        assert!(!a.send("я".repeat(MAX)));
        assert!(a.send("Привет, друг!".into()));
        assert!(matches!(next(&b),Event::Message(s) if s=="Привет, друг!"));
        assert!(b.send("Salam 👋".into()));
        assert!(matches!(next(&a),Event::Message(s) if s=="Salam 👋"));
        drop(b);
        assert!(matches!(next(&a), Event::Ended(_)));
    }
    #[test]
    fn channels_and_voice_are_independent() {
        let (a, code) = Room::host(Ipv4Addr::LOCALHOST).unwrap();
        assert!(!a.toggle_voice()); // no authenticated peer yet
        let b = Room::join(&code).unwrap();
        assert!(matches!(next(&a), Event::Connected));
        assert!(matches!(next(&b), Event::Connected));
        assert!(!a.voice() && !b.voice());
        a.toggle_mic(); // a chat-only join must not touch the input device
        assert!(!a.mic());
        assert!(!a.send_channel(2, "unknown".into()));
        assert!(a.send_channel(GAMES, "Играем?".into()));
        assert!(matches!(next(&b), Event::ChannelMessage(GAMES, s) if s == "Играем?"));
        assert!(b.toggle_voice());
        assert!(matches!(next(&a), Event::RemoteVoice(true)));
        assert!(!a.voice() && !b.mic());
        assert!(a.toggle_voice());
        assert!(matches!(next(&b), Event::RemoteVoice(true)));
        assert!(!a.mic());
        assert!(b.send_channel(GENERAL, "Да".into()));
        assert!(matches!(next(&a), Event::Message(s) if s == "Да"));
        assert!(!a.toggle_voice());
        assert!(matches!(next(&b), Event::RemoteVoice(false)));
        assert!(b.voice());
        assert!(a.send_channel(GAMES, "Я в чате".into()));
        assert!(matches!(next(&b), Event::ChannelMessage(GAMES, s) if s == "Я в чате"));
        assert!(a.toggle_voice());
        assert!(matches!(next(&b), Event::RemoteVoice(true)));
        assert!(!a.mic());
        drop(a);
        assert!(matches!(next(&b), Event::Ended(_)));
        assert!(!b.voice());
    }

    #[test]
    fn queued_audio_respects_peer_membership_and_generation_on_the_wire() {
        let (room, code) = Room::host(Ipv4Addr::LOCALHOST).unwrap();
        let (addr, key) = parse(&code).unwrap();
        let mut peer = authenticate(TcpStream::connect(addr).unwrap(), false, &key).unwrap();
        assert!(matches!(next(&room), Event::Connected));
        assert!(room.toggle_voice());
        assert_eq!(peer.rx.read().unwrap(), [VOICE_STATE, 0, 0, 0, 1]);
        // Inject already-encoded blocks at the capture/transport boundary;
        // this test never opens an audio device.
        room.shared.mic.store(1, SeqCst);
        let enqueue = |target| {
            room.frames
                .try_send(Frame::Sound {
                    mic: 1,
                    target,
                    data: [42; BLOCK],
                })
                .is_ok()
        };
        assert!(enqueue(0)); // peer is in chat only
        assert!(room.send("text only".into()));
        assert_eq!(
            peer.rx.read().unwrap(),
            [vec![TEXT], b"text only".to_vec()].concat()
        );

        peer.tx.write(VOICE_STATE, &1u32.to_be_bytes()).unwrap();
        assert!(matches!(next(&room), Event::RemoteVoice(true)));
        assert!(enqueue(1));
        let block = peer.rx.read().unwrap();
        assert_eq!(&block[..5], &[SPEECH, 0, 0, 0, 1]);
        assert_eq!(&block[5..], &[42; BLOCK]);
        peer.tx.write(VOICE_STATE, &2u32.to_be_bytes()).unwrap();
        assert!(matches!(next(&room), Event::RemoteVoice(false)));
        peer.tx.write(VOICE_STATE, &3u32.to_be_bytes()).unwrap();
        assert!(matches!(next(&room), Event::RemoteVoice(true)));
        assert!(enqueue(1)); // old audio must not move to the new call
        assert!(room.send_channel(GAMES, "new call".into()));
        assert_eq!(
            peer.rx.read().unwrap(),
            [vec![GAMES_TEXT], b"new call".to_vec()].concat()
        );

        // A block sent to our old voice generation crosses our local rejoin.
        assert!(!room.toggle_voice());
        assert_eq!(peer.rx.read().unwrap(), [VOICE_STATE, 0, 0, 0, 2]);
        assert!(room.toggle_voice());
        assert_eq!(peer.rx.read().unwrap(), [VOICE_STATE, 0, 0, 0, 3]);
        peer.tx.write(SPEECH, &block[1..]).unwrap();
        peer.tx.write(TEXT, b"still here").unwrap();
        assert!(matches!(next(&room), Event::Message(s) if s == "still here"));
        assert!(room.shared.playback.lock().unwrap().is_none());
        assert!(!room.mic());
    }

    #[test]
    fn stale_or_unsolicited_speech_does_not_open_playback() {
        let st = Arc::new(Shared::default());
        let (post, _) = mpsc::sync_channel(1);
        st.play(0, [0; BLOCK], &post); // neither side in voice
        assert!(st.playback.lock().unwrap().is_none());
        st.voice.store(3, SeqCst);
        st.play(3, [0; BLOCK], &post); // peer not joined
        st.peer_voice.store(1, SeqCst);
        st.play(1, [0; BLOCK], &post); // addressed to an earlier local join
        assert!(st.playback.lock().unwrap().is_none());
        assert!(st.accepts_speech(3, 1));
        st.mic.store(5, SeqCst);
        st.mute();
        assert_eq!(st.mic.load(SeqCst), 6);
        st.stop();
        assert!(!st.accepts_speech(3, 1));
    }

    #[test]
    fn full_writer_queue_preserves_latest_voice_intent() {
        let (frames, out) = mpsc::sync_channel(1);
        let (notes, events) = mpsc::sync_channel(1);
        let shared = Arc::new(Shared::default());
        shared.connected.store(true, SeqCst);
        let r = Room {
            events,
            frames,
            shared,
            notes,
        };
        assert!(r.send("occupy the queue".into()));
        assert!(r.toggle_voice());
        assert!(!r.toggle_voice());
        assert_eq!(r.shared.voice.load(SeqCst), 2);
        assert!(matches!(out.try_recv(), Ok(Frame::Text(TEXT, _))));
        drop(out);
        assert!(!r.toggle_voice()); // disconnected writer cannot claim a join
    }
    #[test]
    fn audio_transport_meter() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let psk = crypto::random().unwrap();
        let rx = thread::spawn(move || {
            let mut p = authenticate(l.accept().unwrap().0, true, &psk).unwrap();
            let mut bytes = 0;
            for _ in 0..1500 {
                let v = p.rx.read().unwrap();
                assert_eq!(v[0], SPEECH);
                assert_eq!(v.len(), 5 + BLOCK);
                bytes += v.len() + 18;
            }
            bytes
        });
        let mut p = authenticate(TcpStream::connect(addr).unwrap(), false, &psk).unwrap();
        let mut frame = [0; 4 + BLOCK];
        frame[..4].copy_from_slice(&1u32.to_be_bytes());
        frame[4..].copy_from_slice(&audio::silent_block());
        let mut bytes = 0;
        for _ in 0..1500 {
            bytes += p.tx.write(SPEECH, &frame).unwrap();
        }
        assert_eq!(rx.join().unwrap(), bytes);
        assert_eq!(bytes, 132000);
        println!("1500 records = {bytes} application bytes");
    }
}

//! One private IPv4 room, a single authenticated guest, ordered records.
//! All operations that can block on the network run away from the UI.
use crate::{
    audio::{self, Speaker, BLOCK},
    crypto::{self, Aes, Secret},
};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
type Result<T> = io::Result<T>;
const MAX: usize = 2049;
const GREETING: &[u8] = b"TAKT/1";
const TIMEOUT: Duration = Duration::from_secs(4);
const PING: u8 = 0;
const TEXT: u8 = 1;
const SPEECH: u8 = 2;
const JOIN: u8 = 3;
const ACCEPT: u8 = 4;
const GOODBYE: u8 = 5;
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
    let mut code = format!("takt1/{addr}/");
    for x in key {
        write!(code, "{x:02x}").unwrap();
    }
    code
}
fn parse(s: &str) -> Result<(SocketAddrV4, Secret)> {
    let (a, k) = s
        .trim()
        .strip_prefix("takt1/")
        .and_then(|t| t.split_once('/'))
        .ok_or_else(invalid)?;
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
fn authenticate(mut socket: TcpStream, host: bool, psk: &Secret) -> Result<Pair> {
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
        let context = [GREETING, &server, &client, &[direction]].concat();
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
    Message(String),
    Info(&'static str),
    Ended(&'static str),
}
enum Frame {
    Message(String),
    Sound(usize, [u8; BLOCK]),
    Quit,
}
#[derive(Default)]
struct Shared {
    closed: AtomicBool,
    mic: AtomicUsize,
    gate: AtomicBool,
    sent: AtomicU64,
    received: AtomicU64,
    socket: Mutex<Option<TcpStream>>,
}
impl Shared {
    fn stop(&self) {
        self.closed.store(true, Relaxed);
        self.mic.fetch_and(!1, Relaxed);
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    fn open(&self) -> bool {
        !self.closed.load(Relaxed)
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
            move |shared| {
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
    pub fn join(code: &str) -> Result<Self> {
        let (addr, key) = parse(code)?;
        Ok(Self::start(
            move |_| {
                authenticate(
                    TcpStream::connect_timeout(&addr.into(), Duration::from_secs(7))?,
                    false,
                    &key,
                )
            },
            false,
        ))
    }
    fn start(connect: impl FnOnce(&Shared) -> Result<Pair> + Send + 'static, host: bool) -> Self {
        let (notes, events) = mpsc::sync_channel(64);
        let (frames, out) = mpsc::sync_channel(8);
        let shared = Arc::new(Shared::default());
        shared.gate.store(true, Relaxed);
        let state = shared.clone();
        let post = notes.clone();
        let wake = frames.clone();
        thread::spawn(move || {
            let p = match connect(&state) {
                Ok(pair) if state.open() => pair,
                _ => {
                    state.stop();
                    let _ = post.send(Event::Ended(if host {
                        "Срок приглашения истёк. Создайте комнату снова."
                    } else {
                        "Нет связи. Проверьте код, сеть и доступность комнаты."
                    }));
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
            if post.send(Event::Connected).is_err() {
                state.stop();
                return;
            }
            let write_state = state.clone();
            let mut tx = p.tx;
            thread::spawn(move || {
                while write_state.open() {
                    let r = match out.recv_timeout(Duration::from_secs(7)) {
                        Ok(Frame::Message(s)) => tx.write(TEXT, s.as_bytes()),
                        Ok(Frame::Sound(epoch, _)) if epoch != write_state.mic.load(Relaxed) => {
                            continue
                        }
                        Ok(Frame::Sound(_, data)) => tx.write(SPEECH, &data),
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
    pub fn send(&self, s: String) -> bool {
        self.shared.open()
            && !s.is_empty()
            && s.len() < MAX
            && self.frames.try_send(Frame::Message(s)).is_ok()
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
        self.shared.mic.load(Relaxed) & 1 != 0
    }
    pub fn toggle_mic(&self) {
        if !self.shared.open() {
            return;
        }
        let epoch = self.shared.mic.fetch_add(1, Relaxed).wrapping_add(1);
        if epoch & 1 == 0 {
            return;
        }
        let st = self.shared.clone();
        let q = self.frames.clone();
        let notify = self.notes.clone();
        thread::spawn(move || {
            let active = || st.open() && st.mic.load(Relaxed) == epoch;
            if !active() {
                return;
            }
            let result = audio::capture(
                active,
                || st.gate.load(Relaxed),
                |buf| {
                    let _ = q.try_send(Frame::Sound(epoch, buf));
                },
            );
            if result.is_err()
                && st
                    .mic
                    .compare_exchange(epoch, epoch.wrapping_add(1), Relaxed, Relaxed)
                    .is_ok()
            {
                let _ = notify.try_send(Event::Info(
                    "Нет доступа к микрофону или кодеку GSM. Проверьте настройки звука Windows.",
                ));
            }
        });
    }
}
fn receive(mut pipe: Pipe, st: &Shared, post: &SyncSender<Event>) -> Result<()> {
    let mut player: Option<Speaker> = None;
    let mut failed = false;
    while st.open() {
        let data = pipe.read()?;
        st.received.fetch_add((18 + data.len()) as u64, Relaxed);
        match data[0] {
            PING if data.len() == 1 => {}
            GOODBYE if data.len() == 1 => break,
            TEXT if data.len() > 1 => {
                let msg = std::str::from_utf8(&data[1..]).map_err(|_| invalid())?;
                let clean:String=msg.chars().filter(|c|!c.is_control()&&!matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{2028}'|'\u{2029}')).collect();
                post.try_send(Event::Message(clean))
                    .map_err(|_| invalid())?;
            }
            SPEECH if data.len() == BLOCK + 1 => {
                if failed {
                    continue;
                }
                if player.is_none() {
                    player = Speaker::open().ok();
                }
                if player
                    .as_mut()
                    .is_none_or(|d| d.play(data[1..].try_into().unwrap()).is_err())
                {
                    failed = true;
                    player = None;
                    let _ = post.try_send(Event::Info(
                        "Нет звука. Проверьте устройство вывода и кодек GSM.",
                    ));
                }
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
        assert!(parse("takt1/1.1.1.1:80/x").is_err());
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
                assert_eq!(v.len(), 66);
                bytes += v.len() + 18;
            }
            bytes
        });
        let mut p = authenticate(TcpStream::connect(addr).unwrap(), false, &psk).unwrap();
        let frame = audio::silent_block();
        let mut bytes = 0;
        for _ in 0..1500 {
            bytes += p.tx.write(SPEECH, &frame).unwrap();
        }
        assert_eq!(rx.join().unwrap(), bytes);
        assert_eq!(bytes, 126000);
        println!("1500 records = {bytes} application bytes");
    }
}

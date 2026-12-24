//! One-to-one rendezvous through a public TCP relay. The relay only receives
//! a random room ID; the independent invitation secret is never sent to it.
//! All text and voice records go through the existing authenticated AES Pipe.
use super::{invalid, Secret, Shared};
use std::{
    error::Error,
    fmt,
    io::{self, Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

const MAGIC: &[u8; 4] = b"TKR1";
const HOST: u8 = b'H';
const JOIN: u8 = b'J';
const REGISTERED: u8 = 0x01;
const PAIRED: u8 = 0x02;
const NOT_FOUND: u8 = 0x03;
const BUSY: u8 = 0x04;
const INVALID: u8 = 0x05;
const REGISTER_WINDOW: Duration = Duration::from_secs(300);
const CONNECT_WINDOW: Duration = Duration::from_secs(8);
const RESPONSE_WINDOW: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(200);
const RETRY_WINDOW: Duration = Duration::from_secs(3);

pub(super) const PREFIX: &str = "takt2r/";
pub(super) const GREETING: &[u8] = b"TAKT/2R";
pub(super) type RoomId = [u8; 16];

#[derive(Debug)]
struct RelayFailure(&'static str);
impl fmt::Display for RelayFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl Error for RelayFailure {}
fn failure(kind: io::ErrorKind, reason: &'static str) -> io::Error {
    io::Error::new(kind, RelayFailure(reason))
}
pub(super) fn reason(error: &io::Error) -> Option<&'static str> {
    error.get_ref()?.downcast_ref::<RelayFailure>().map(|e| e.0)
}
pub(super) fn authentication_failure() -> io::Error {
    failure(
        io::ErrorKind::InvalidData,
        "Не удалось подтвердить защищённое соединение. Проверьте код и версию Takt.",
    )
}
fn relay_unavailable() -> io::Error {
    failure(
        io::ErrorKind::ConnectionRefused,
        "Сервер Takt недоступен. Проверьте адрес, порт и интернет-соединение.",
    )
}
fn cancelled() -> io::Error {
    failure(io::ErrorKind::Interrupted, "Подключение отменено.")
}
fn expired() -> io::Error {
    failure(
        io::ErrorKind::NotFound,
        "Комната не найдена или время приглашения истекло. Попросите новый код.",
    )
}
fn protocol_error() -> io::Error {
    failure(
        io::ErrorKind::InvalidData,
        "Сервер Takt не поддерживает этот способ подключения или версию протокола.",
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RelayAddress {
    host: String,
    port: u16,
}
impl RelayAddress {
    pub(super) fn parse(address: &str) -> io::Result<Self> {
        // We accept only explicit host:port or bracketed IPv6. No URLs,
        // usernames, passwords, paths, query strings or zone identifiers.
        let bad = || {
            failure(
                io::ErrorKind::InvalidInput,
                "Укажите адрес сервера в формате host:port или [IPv6]:port.",
            )
        };
        let address = address.trim();
        let (host, port) = if let Some(rest) = address.strip_prefix('[') {
            let (ip, port) = rest.split_once("]:").ok_or_else(bad)?;
            let parsed = ip.parse::<Ipv6Addr>().map_err(|_| bad())?;
            (parsed.to_string(), port)
        } else {
            let (raw, port) = address.rsplit_once(':').ok_or_else(bad)?;
            let host = raw.strip_suffix('.').unwrap_or(raw);
            // DNS names are limited to normal hostname labels, including
            // ASCII/punycode names, or canonical IPv4. Decimal IP shorthands
            // and ambiguous numeric hostnames are not accepted.
            if let Ok(ip) = host.parse::<Ipv4Addr>() {
                (ip.to_string(), port)
            } else {
                if host.is_empty()
                    || host.len() > 253
                    || host.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                    || !host.split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
                {
                    return Err(bad());
                }
                (raw.to_ascii_lowercase(), port)
            }
        };
        if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let port = port.parse::<u16>().map_err(|_| bad())?;
        if port == 0 {
            return Err(bad());
        }
        Ok(Self { host, port })
    }
    fn resolve(&self) -> io::Result<Vec<SocketAddr>> {
        let addresses = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|_| relay_unavailable())?
            .collect::<Vec<_>>();
        if addresses.is_empty() {
            return Err(relay_unavailable());
        }
        Ok(addresses)
    }
}
impl fmt::Display for RelayAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

fn encode_hex(input: &[u8]) -> String {
    use fmt::Write;
    let mut s = String::with_capacity(input.len() * 2);
    for byte in input {
        write!(&mut s, "{byte:02x}").unwrap();
    }
    s
}
fn decode_hex<const N: usize>(input: &str) -> io::Result<[u8; N]> {
    if input.len() != N * 2 || !input.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&input[i * 2..i * 2 + 2], 16).map_err(|_| invalid())?;
    }
    Ok(out)
}
pub(super) fn invitation(address: &RelayAddress, room: &RoomId, secret: &Secret) -> String {
    format!(
        "{PREFIX}{address}/{}/{}",
        encode_hex(room),
        encode_hex(secret)
    )
}
pub(super) fn parse(code: &str) -> io::Result<(RelayAddress, RoomId, Secret)> {
    let mut parts = code
        .trim()
        .strip_prefix(PREFIX)
        .ok_or_else(invalid)?
        .split('/');
    let address = RelayAddress::parse(parts.next().ok_or_else(invalid)?)?;
    let room = decode_hex(parts.next().ok_or_else(invalid)?)?;
    let secret = decode_hex(parts.next().ok_or_else(invalid)?)?;
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok((address, room, secret))
}
fn check_open(state: &Shared) -> io::Result<()> {
    if state.open() {
        Ok(())
    } else {
        Err(cancelled())
    }
}
fn connect(address: &RelayAddress, state: &Shared) -> io::Result<TcpStream> {
    check_open(state)?;
    let addresses = address.resolve()?;
    let start = Instant::now();
    for addr in addresses.into_iter().take(16) {
        check_open(state)?;
        let remaining = CONNECT_WINDOW.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break;
        }
        let Ok(socket) = TcpStream::connect_timeout(&addr, remaining.min(Duration::from_secs(2)))
        else {
            continue;
        };
        socket.set_nodelay(true).map_err(|_| relay_unavailable())?;
        socket
            .set_read_timeout(Some(POLL))
            .map_err(|_| relay_unavailable())?;
        socket
            .set_write_timeout(Some(RESPONSE_WINDOW))
            .map_err(|_| relay_unavailable())?;
        // While waiting for registration or pairing, Room::drop must be
        // able to close the stream immediately, not after a 5-minute timeout.
        let mut slot = state.socket.lock().unwrap();
        check_open(state)?;
        *slot = Some(socket.try_clone().map_err(|_| relay_unavailable())?);
        return Ok(socket);
    }
    check_open(state)?;
    Err(relay_unavailable())
}
fn handshake(socket: &mut TcpStream, role: u8, room: &RoomId, state: &Shared) -> io::Result<()> {
    check_open(state)?;
    let mut header = [0; 21];
    header[..4].copy_from_slice(MAGIC);
    header[4] = role;
    header[5..].copy_from_slice(room);
    // The invitation secret deliberately is not an input to this function.
    socket.write_all(&header).map_err(|_| relay_unavailable())
}
fn wait_status(socket: &mut TcpStream, state: &Shared, window: Duration) -> io::Result<u8> {
    let start = Instant::now();
    let mut status = [0];
    loop {
        check_open(state)?;
        if start.elapsed() >= window {
            return Err(failure(
                io::ErrorKind::TimedOut,
                "Истекло время ожидания сервера Takt.",
            ));
        }
        match socket.read(&mut status) {
            Ok(1) => return Ok(status[0]),
            Ok(0) => {
                check_open(state)?;
                return Err(failure(
                    io::ErrorKind::ConnectionAborted,
                    "Сервер Takt закрыл соединение.",
                ));
            }
            Ok(_) => unreachable!(),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => {
                check_open(state)?;
                return Err(relay_unavailable());
            }
        }
    }
}
fn status_error(status: u8) -> io::Error {
    match status {
        NOT_FOUND => expired(),
        BUSY => failure(
            io::ErrorKind::WouldBlock,
            "Комната занята или сервер Takt перегружен. Попробуйте ещё раз.",
        ),
        INVALID => failure(
            io::ErrorKind::InvalidData,
            "Сервер Takt отклонил регистрацию комнаты. Создайте новое приглашение.",
        ),
        _ => protocol_error(),
    }
}
pub(super) fn host(
    address: &RelayAddress,
    room: &RoomId,
    state: &Shared,
    ready: impl FnOnce() -> io::Result<()>,
) -> io::Result<TcpStream> {
    let mut socket = connect(address, state)?;
    handshake(&mut socket, HOST, room, state)?;
    let status = wait_status(&mut socket, state, RESPONSE_WINDOW)?;
    if status != REGISTERED {
        return Err(status_error(status));
    }
    check_open(state)?;
    ready()?;
    let status = wait_status(&mut socket, state, REGISTER_WINDOW).map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            expired()
        } else {
            e
        }
    })?;
    if status != PAIRED {
        return Err(status_error(status));
    }
    check_open(state)?;
    Ok(socket)
}
pub(super) fn join(address: &RelayAddress, room: &RoomId, state: &Shared) -> io::Result<TcpStream> {
    let started = Instant::now();
    loop {
        let mut socket = connect(address, state)?;
        handshake(&mut socket, JOIN, room, state)?;
        match wait_status(&mut socket, state, RESPONSE_WINDOW)? {
            PAIRED => {
                check_open(state)?;
                return Ok(socket);
            }
            // Hosts display their invitation before registration completes;
            // retry only this status briefly to cover that race.
            NOT_FOUND if started.elapsed() < RETRY_WINDOW => {
                state.socket.lock().unwrap().take();
                drop(socket);
                thread::sleep(POLL);
                check_open(state)?;
            }
            status => return Err(status_error(status)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_roundtrip_and_strict_address_validation() {
        for address in [
            "relay.example.com:443",
            "LOCALHOST:8443",
            "127.0.0.1:443",
            "[2001:db8::1]:8080",
        ] {
            let address = RelayAddress::parse(address).unwrap();
            let code = invitation(&address, &[7; 16], &[9; 32]);
            assert_eq!(parse(&code).unwrap(), (address, [7; 16], [9; 32]));
            assert!(parse(&format!("{code}/extra")).is_err());
            assert!(parse(&code[..code.len() - 1]).is_err());
            assert!(parse(&code.replace(&"09".repeat(32), &"G9".repeat(32))).is_err());
        }
        for address in [
            "",
            "example.com",
            "example.com:0",
            "example.com:65536",
            "https://example.com:443",
            "someone@example.com:80",
            "example.com /path:80",
            "example.com:443/path",
            "example.com?x:443",
            "-relay.example.com:80",
            "relay..example.com:80",
            "2001:db8::1:80",
            "[fe80::1%eth0]:80",
            "1.2.3.999:80",
        ] {
            assert!(RelayAddress::parse(address).is_err(), "{address}");
        }
    }

    use super::super::{Event, Room};
    use std::{
        net::{Ipv4Addr, Shutdown, TcpListener},
        sync::{Arc, Mutex},
    };

    fn listener() -> TcpListener {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.set_nonblocking(true).unwrap();
        l
    }
    fn accept_header(listener: &TcpListener, role: u8) -> (TcpStream, RoomId) {
        let start = Instant::now();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    assert!(
                        start.elapsed() < Duration::from_secs(12),
                        "relay fixture timed out"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("fixture accept: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        let mut header = [0; 21];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(&header[..4], MAGIC);
        assert_eq!(header[4], role);
        (stream, header[5..].try_into().unwrap())
    }
    fn next(room: &Room) -> Event {
        room.events.recv_timeout(Duration::from_secs(12)).unwrap()
    }
    // Byte-for-byte forwarding only. Record the opaque bytes in memory to
    // prove that the test text/secret don't go in the clear through the relay.
    fn pump(mut from: TcpStream, mut to: TcpStream, trace: Arc<Mutex<Vec<u8>>>) {
        let mut buf = [0; 4096];
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let bytes = &buf[..n];
            let mut trace = trace.lock().unwrap();
            trace.extend_from_slice(bytes);
            drop(trace);
            if to.write_all(bytes).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    }
    fn paired_fixture(listener: TcpListener) -> thread::JoinHandle<(RoomId, Vec<u8>)> {
        thread::spawn(move || {
            let (mut host, id) = accept_header(&listener, HOST);
            host.write_all(&[REGISTERED]).unwrap();
            let (mut guest, joined_id) = accept_header(&listener, JOIN);
            assert_eq!(joined_id, id);
            guest.write_all(&[PAIRED]).unwrap();
            host.write_all(&[PAIRED]).unwrap();
            let a = host.try_clone().unwrap();
            let b = guest.try_clone().unwrap();
            let trace = Arc::new(Mutex::new(Vec::new()));
            let upstream = trace.clone();
            let t = thread::spawn(move || pump(a, b, upstream));
            pump(guest, host, trace.clone());
            t.join().unwrap();
            let trace = Arc::try_unwrap(trace).unwrap().into_inner().unwrap();
            (id, trace)
        })
    }

    #[test]
    fn relayed_rooms_exchange_encrypted_text_and_voice_state() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let fixture = paired_fixture(l);
        let (host, code) = Room::host_relay(&address).unwrap();
        let (_, room_id, secret) = parse(&code).unwrap();
        assert!(matches!(next(&host), Event::RelayReady));
        let guest = Room::join(&code).unwrap();
        assert!(matches!(next(&host), Event::Connected));
        assert!(matches!(next(&guest), Event::Connected));
        let marker = "Relayed plaintext sentinel: never forward this unencrypted";
        assert!(host.send_channel(1, marker.into()));
        assert!(matches!(next(&guest), Event::ChannelMessage(1, s) if s == marker));
        assert!(guest.send_channel(0, "принято".into()));
        assert!(matches!(next(&host), Event::Message(s) if s == "принято"));
        assert!(guest.toggle_voice());
        assert!(matches!(next(&host), Event::RemoteVoice(true)));
        assert!(!host.voice() && !guest.mic());
        drop(guest);
        assert!(matches!(next(&host), Event::Ended(_)));
        drop(host);
        let (observed_id, trace) = fixture.join().unwrap();
        assert_eq!(observed_id, room_id);
        assert!(trace.len() > 64);
        assert!(!trace.windows(marker.len()).any(|w| w == marker.as_bytes()));
        assert!(!trace.windows(secret.len()).any(|w| w == secret));
    }

    #[test]
    fn wrong_relay_secret_is_rejected_end_to_end() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let fixture = paired_fixture(l);
        let (host, code) = Room::host_relay(&address).unwrap();
        assert!(matches!(next(&host), Event::RelayReady));
        let (address, id, mut secret) = parse(&code).unwrap();
        secret[0] ^= 1;
        let guest = Room::join(&invitation(&address, &id, &secret)).unwrap();
        assert!(matches!(next(&host), Event::Ended(s) if s.contains("защищённое соединение")));
        assert!(matches!(next(&guest), Event::Ended(s) if s.contains("защищённое соединение")));
        assert!(!host.voice() && !guest.voice());
        drop(host);
        drop(guest);
        fixture.join().unwrap();
    }

    #[test]
    fn leaving_a_pending_relay_room_closes_the_registration() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let worker = thread::spawn(move || {
            let (mut host, _) = accept_header(&l, HOST);
            host.write_all(&[REGISTERED]).unwrap();
            host.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            match host.read(&mut [0]) {
                Ok(0) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                    ) => {}
                result => panic!("pending connection was not closed: {result:?}"),
            }
        });
        let (host, _) = Room::host_relay(&address).unwrap();
        assert!(matches!(next(&host), Event::RelayReady));
        drop(host);
        worker.join().unwrap();
    }

    #[test]
    fn guest_retries_missing_registration_and_reports_busy() {
        let l = listener();
        let address = RelayAddress::parse(&l.local_addr().unwrap().to_string()).unwrap();
        let worker = thread::spawn(move || {
            let (mut first, id) = accept_header(&l, JOIN);
            first.write_all(&[NOT_FOUND]).unwrap();
            drop(first);
            let (mut retry, same) = accept_header(&l, JOIN);
            assert_eq!(id, same);
            retry.write_all(&[BUSY]).unwrap();
        });
        let guest = Room::join(&invitation(&address, &[1; 16], &[2; 32])).unwrap();
        assert!(matches!(next(&guest), Event::Ended(s) if s.contains("занята")));
        worker.join().unwrap();
    }

    #[test]
    #[ignore = "requires a running isolated relay server at TAKT_RELAY_TEST_ADDR"]
    fn relay_external_roundtrip() {
        let address = std::env::var("TAKT_RELAY_TEST_ADDR")
            .expect("set TAKT_RELAY_TEST_ADDR to the isolated relay server host:port");
        let (host, code) = Room::host_relay(&address).unwrap();
        assert!(matches!(next(&host), Event::RelayReady));
        let guest = Room::join(&code).unwrap();
        assert!(matches!(next(&host), Event::Connected));
        assert!(matches!(next(&guest), Event::Connected));
        assert!(!host.voice() && !guest.voice() && !host.mic() && !guest.mic());
        assert!(host.send_channel(1, "играем".into()));
        assert!(matches!(next(&guest), Event::ChannelMessage(1, s) if s == "играем"));
        assert!(guest.send_channel(0, "да".into()));
        assert!(matches!(next(&host), Event::Message(s) if s == "да"));
        assert!(guest.toggle_voice());
        assert!(matches!(next(&host), Event::RemoteVoice(true)));
        assert!(!host.voice());
        assert!(host.toggle_voice());
        assert!(matches!(next(&guest), Event::RemoteVoice(true)));
        assert!(!host.mic() && !guest.mic());
        assert!(!guest.toggle_voice());
        assert!(matches!(next(&host), Event::RemoteVoice(false)));
        assert!(host.voice());
        assert!(guest.send_channel(0, "я в чате".into()));
        assert!(matches!(next(&host), Event::Message(s) if s == "я в чате"));
        drop(guest);
        assert!(matches!(next(&host), Event::Ended(_)));
        assert!(!host.voice());
    }
}

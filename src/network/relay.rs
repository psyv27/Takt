//! One-to-one rendezvous through a TCP relay. A host proves possession of a
//! pilot admission key by challenge-response; a guest presents only the room ID.
//! Neither the pilot key nor the independent invitation secret is sent.
//! All text and voice records go through the existing authenticated AES Pipe.
use super::{invalid, Secret, Shared};
use crate::crypto;
use std::{
    error::Error,
    fmt,
    io::{self, Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

const MAGIC: &[u8; 4] = b"TKR2";
const HOST: u8 = b'H';
const JOIN: u8 = b'J';
const REGISTERED: u8 = 0x01;
const PAIRED: u8 = 0x02;
const NOT_FOUND: u8 = 0x03;
const BUSY: u8 = 0x04;
const INVALID: u8 = 0x05;
const CHALLENGE: u8 = 0x06;
const UNAUTHORIZED: u8 = 0x07;
const HOST_DOMAIN: &[u8] = b"TAKT-RELAY-HOST/2";
const REGISTER_WINDOW: Duration = Duration::from_secs(300);
const CONNECT_WINDOW: Duration = Duration::from_secs(8);
const RESPONSE_WINDOW: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(200);
const RETRY_WINDOW: Duration = Duration::from_secs(3);

pub(super) const PREFIX: &str = "takt2r2/";
pub(super) const LEGACY_PREFIX: &str = "takt2r/";
pub(super) const GREETING: &[u8] = b"TAKT/2R2";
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
pub(super) fn unsupported_invitation() -> io::Error {
    failure(
        io::ErrorKind::Unsupported,
        "Это старое интернет-приглашение Takt. Обновите приложение и запросите новый код.",
    )
}
fn invalid_host_key() -> io::Error {
    failure(
        io::ErrorKind::InvalidInput,
        "Для создания интернет-комнаты нужен ключ хоста: ровно 64 шестнадцатеричных символа.",
    )
}
fn unauthorized() -> io::Error {
    failure(
        io::ErrorKind::PermissionDenied,
        "Сервер Takt не принял ключ хоста. Проверьте ключ доступа к закрытому тесту.",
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
// Not Debug/Clone: this credential is only needed until the host proves
// possession. Do not accidentally include it in invitations or errors.
pub(super) struct PilotKey(Secret);
impl PilotKey {
    pub(super) fn parse(input: &str) -> io::Result<Self> {
        decode_hex(input.trim())
            .map(Self)
            .map_err(|_| invalid_host_key())
    }
}
impl Drop for PilotKey {
    fn drop(&mut self) {
        // Best-effort clearing of this owned buffer. Does not claim the caller's
        // text field or other transient OS/stack copies have been erased.
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
fn admission_proof(key: &PilotKey, room: &RoomId, challenge: &[u8; 32]) -> io::Result<Secret> {
    let mut context = [0u8; HOST_DOMAIN.len() + 16 + 32];
    let domain_end = HOST_DOMAIN.len();
    context[..domain_end].copy_from_slice(HOST_DOMAIN);
    context[domain_end..domain_end + 16].copy_from_slice(room);
    context[domain_end + 16..].copy_from_slice(challenge);
    crypto::derive(&key.0, &context).map_err(|_| authentication_failure())
}
pub(super) fn invitation(address: &RelayAddress, room: &RoomId, secret: &Secret) -> String {
    format!(
        "{PREFIX}{address}/{}/{}",
        encode_hex(room),
        encode_hex(secret)
    )
}
pub(super) fn parse(code: &str) -> io::Result<(RelayAddress, RoomId, Secret)> {
    if code.trim().starts_with(LEGACY_PREFIX) {
        return Err(unsupported_invitation());
    }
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
fn wait_bytes(
    socket: &mut TcpStream,
    state: &Shared,
    out: &mut [u8],
    window: Duration,
) -> io::Result<()> {
    let start = Instant::now();
    let mut received = 0;
    while received < out.len() {
        check_open(state)?;
        if start.elapsed() >= window {
            return Err(failure(
                io::ErrorKind::TimedOut,
                "Истекло время ожидания сервера Takt.",
            ));
        }
        match socket.read(&mut out[received..]) {
            Ok(0) => {
                check_open(state)?;
                return Err(failure(
                    io::ErrorKind::ConnectionAborted,
                    "Сервер Takt закрыл соединение.",
                ));
            }
            Ok(n) => received += n,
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
    check_open(state)
}
fn wait_status(socket: &mut TcpStream, state: &Shared, window: Duration) -> io::Result<u8> {
    let mut status = [0];
    wait_bytes(socket, state, &mut status, window)?;
    Ok(status[0])
}
fn status_error(status: u8) -> io::Error {
    match status {
        NOT_FOUND => expired(),
        UNAUTHORIZED => unauthorized(),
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
    key: PilotKey,
    state: &Shared,
    ready: impl FnOnce() -> io::Result<()>,
) -> io::Result<TcpStream> {
    let mut socket = connect(address, state)?;
    handshake(&mut socket, HOST, room, state)?;
    let status = wait_status(&mut socket, state, RESPONSE_WINDOW)?;
    // A server must challenge the host. No fallback to TKR1 registration.
    if status != CHALLENGE {
        return Err(status_error(status));
    }
    let mut challenge = [0; 32];
    wait_bytes(&mut socket, state, &mut challenge, RESPONSE_WINDOW)?;
    let proof = admission_proof(&key, room, &challenge)?;
    drop(key);
    check_open(state)?;
    socket.write_all(&proof).map_err(|_| relay_unavailable())?;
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

    // Public synthetic fixture key; never used by the production relay.
    const TEST_HOST_KEY: Secret = [0x11; 32];
    fn fixture_key() -> String {
        encode_hex(&TEST_HOST_KEY)
    }

    #[test]
    fn host_key_parser_and_challenge_vector() {
        let key = PilotKey::parse(&"AB".repeat(32)).unwrap();
        assert_eq!(key.0, [0xab; 32]);
        let key = PilotKey::parse(&format!(" {} ", "11".repeat(32))).unwrap();
        let proof = admission_proof(&key, &[0x22; 16], &[0x33; 32]).unwrap();
        // Independent HMAC-SHA256 test vector for the fixed domain+ID+challenge.
        assert_eq!(
            encode_hex(&proof),
            "f70ca75ec17f526a873a67a278edd1f320407efe64f24e35716b88bc85c0b87f"
        );
        for bad in ["", "123", &"x".repeat(64), &"1".repeat(63), &"1".repeat(65)] {
            let error = PilotKey::parse(bad).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains("64"));
        }
        let address = RelayAddress::parse("localhost:7443").unwrap();
        let error = Room::host_relay(&address.to_string(), "bad-private-value")
            .err()
            .unwrap();
        assert!(!error.to_string().contains("bad-private-value"));
    }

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
            assert!(code.starts_with("takt2r2/"));
            let legacy = code.replacen(PREFIX, LEGACY_PREFIX, 1);
            assert_eq!(
                parse(&legacy).unwrap_err().kind(),
                io::ErrorKind::Unsupported
            );
            assert_eq!(
                Room::join(&legacy).err().unwrap().kind(),
                io::ErrorKind::Unsupported
            );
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
    fn challenge_fixture(host: &mut TcpStream) -> [u8; 32] {
        // Deliver the challenge in fragments with a gap exceeding POLL.
        // Proof must be over all bytes, not a partial challenge.
        let challenge = [0x33; 32];
        host.write_all(&[CHALLENGE]).unwrap();
        host.write_all(&challenge[..11]).unwrap();
        thread::sleep(Duration::from_millis(250));
        host.write_all(&challenge[11..]).unwrap();
        let mut proof = [0; 32];
        host.read_exact(&mut proof).unwrap();
        proof
    }
    fn expected_fixture_proof(id: &RoomId, key: &Secret) -> [u8; 32] {
        let context = [b"TAKT-RELAY-HOST/2".as_slice(), id, &[0x33; 32]].concat();
        crypto::derive(key, &context).unwrap()
    }
    fn admit_fixture(host: &mut TcpStream, id: &RoomId) {
        assert_eq!(
            challenge_fixture(host),
            expected_fixture_proof(id, &TEST_HOST_KEY)
        );
        host.write_all(&[REGISTERED]).unwrap();
    }

    fn paired_fixture(listener: TcpListener) -> thread::JoinHandle<(RoomId, Vec<u8>)> {
        thread::spawn(move || {
            let (mut host, id) = accept_header(&listener, HOST);
            admit_fixture(&mut host, &id);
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
        let (host, code) = Room::host_relay(&address, &fixture_key()).unwrap();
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
        assert!(!code.contains(&fixture_key()));
        assert!(!trace
            .windows(TEST_HOST_KEY.len())
            .any(|w| w == TEST_HOST_KEY));
        assert!(!trace.windows(marker.len()).any(|w| w == marker.as_bytes()));
        assert!(!trace.windows(secret.len()).any(|w| w == secret));
    }

    #[test]
    fn wrong_pilot_key_is_rejected_without_room_readiness() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let worker = thread::spawn(move || {
            let (mut host, id) = accept_header(&l, HOST);
            let proof = challenge_fixture(&mut host);
            assert_eq!(proof, expected_fixture_proof(&id, &[0x44; 32]));
            assert_ne!(proof, expected_fixture_proof(&id, &TEST_HOST_KEY));
            host.write_all(&[UNAUTHORIZED]).unwrap();
        });
        let wrong = "44".repeat(32);
        let (room, code) = Room::host_relay(&address, &wrong).unwrap();
        assert!(!code.contains(&wrong));
        match next(&room) {
            Event::Ended(message) => {
                assert!(message.contains("не принял ключ хоста"));
                assert!(!message.contains(&wrong));
            }
            event => panic!("unauthenticated room became active: {event:?}"),
        }
        assert!(!room.voice());
        worker.join().unwrap();
    }

    #[test]
    fn old_relay_cannot_bypass_admission_with_registered_status() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let worker = thread::spawn(move || {
            let (mut host, _) = accept_header(&l, HOST);
            host.write_all(&[REGISTERED]).unwrap();
        });
        let (room, _) = Room::host_relay(&address, &fixture_key()).unwrap();
        assert!(matches!(next(&room), Event::Ended(s) if s.contains("версию протокола")));
        worker.join().unwrap();
    }

    #[test]
    fn wrong_relay_secret_is_rejected_end_to_end() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let fixture = paired_fixture(l);
        let (host, code) = Room::host_relay(&address, &fixture_key()).unwrap();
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
    fn cancelling_host_during_fragmented_challenge_sends_no_proof() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let (sent, received) = std::sync::mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let (mut host, _) = accept_header(&l, HOST);
            host.write_all(&[CHALLENGE, 0x33, 0x33]).unwrap();
            sent.send(()).unwrap();
            host.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            match host.read(&mut [0]) {
                Ok(0) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                    ) => {}
                result => panic!("cancelled challenge connection was not closed: {result:?}"),
            }
        });
        let (host, _) = Room::host_relay(&address, &fixture_key()).unwrap();
        received.recv_timeout(Duration::from_secs(12)).unwrap();
        drop(host);
        worker.join().unwrap();
    }

    #[test]
    fn leaving_a_pending_relay_room_closes_the_registration() {
        let l = listener();
        let address = l.local_addr().unwrap().to_string();
        let worker = thread::spawn(move || {
            let (mut host, id) = accept_header(&l, HOST);
            admit_fixture(&mut host, &id);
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
        let (host, _) = Room::host_relay(&address, &fixture_key()).unwrap();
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
    #[ignore = "requires an isolated relay at TAKT_RELAY_TEST_ADDR and TAKT_RELAY_HOST_KEY"]
    fn relay_external_roundtrip() {
        let address = std::env::var("TAKT_RELAY_TEST_ADDR")
            .expect("set TAKT_RELAY_TEST_ADDR to the isolated relay server host:port");
        let key = std::env::var("TAKT_RELAY_HOST_KEY")
            .expect("set TAKT_RELAY_HOST_KEY to the isolated relay admission key");
        let (host, code) = Room::host_relay(&address, &key).unwrap();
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

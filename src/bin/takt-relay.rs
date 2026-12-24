//! Takt's dedicated two-peer TCP rendezvous / relay for a private pilot.
//!
//! TKR2 + b'H' or b'J' + 16-byte room identifier. Only authenticated hosts may
//! register rooms: HMAC-SHA-256 over a fresh server challenge binds proof to the
//! identifier. Guests need only the unguessable room identifier. Neither role
//! sends a pilot key or an application encryption key to the server.
//! Room identifiers are routing metadata, not application authentication keys.
//! Both endpoints still authenticate and encrypt application data end to end.
//! No arbitrary forwarding destination, disk persistence or payload logging.
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    net::{IpAddr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

type RoomId = [u8; 16];
type HostKey = [u8; 32];
type HostMac = Hmac<Sha256>;
const REGISTERED: u8 = 0x01;
const PAIRED: u8 = 0x02;
const MISSING: u8 = 0x03;
const BUSY: u8 = 0x04;
const INVALID: u8 = 0x05;
const CHALLENGE: u8 = 0x06;
const UNAUTHORIZED: u8 = 0x07;
const HOST_CONTEXT: &[u8] = b"TAKT-RELAY-HOST/2";
const HEADER_MAGIC: &[u8; 4] = b"TKR2";
const HOST_KEY_ENV: &str = "TAKT_RELAY_HOST_KEY";
const DEFAULT_BIND: &str = "127.0.0.1:7443";

#[derive(Clone, Copy)]
struct Limits {
    ttl: Duration,
    handshake: Duration,
    idle: Duration,
    sockets: usize,
    per_ip: usize,
    pending: usize,
    paired: usize,
    bytes_per_second: u64,
    burst_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(5 * 60),
            handshake: Duration::from_secs(5),
            idle: Duration::from_secs(45),
            sockets: 128,
            per_ip: 12,
            pending: 64,
            paired: 48,
            bytes_per_second: 1_000_000, // 8 decimal Mbps per direction
            burst_bytes: 512 * 1024,
        }
    }
}

// IPv4-mapped IPv6 should share the same quota. Group native IPv6 clients
// by /64 so rotating addresses on one ordinary subnet doesn't bypass quota.
fn quota_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                let prefix = u128::from(v) & (u128::MAX << 64);
                IpAddr::V6(Ipv6Addr::from(prefix))
            }
        }
        v4 => v4,
    }
}

#[derive(Default)]
struct Counts {
    total: usize,
    ips: HashMap<IpAddr, usize>,
}

struct Quota {
    limits: Limits,
    counts: Mutex<Counts>,
}

struct Permit {
    quota: Arc<Quota>,
    ip: IpAddr,
}

impl Quota {
    fn acquire(self: &Arc<Self>, ip: IpAddr) -> Option<Permit> {
        let ip = quota_key(ip);
        let mut counts = self.counts.lock().unwrap();
        if counts.total >= self.limits.sockets
            || counts.ips.get(&ip).copied().unwrap_or(0) >= self.limits.per_ip
        {
            return None;
        }
        counts.total += 1;
        *counts.ips.entry(ip).or_default() += 1;
        Some(Permit {
            quota: self.clone(),
            ip,
        })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut counts = self.quota.counts.lock().unwrap();
        counts.total -= 1;
        if let Some(n) = counts.ips.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                counts.ips.remove(&self.ip);
            }
        }
    }
}

// Keep each accepted socket's permit alive through rendezvous and forwarding,
// even when ownership of the guest moves from its worker to the host's.
struct Peer {
    stream: TcpStream,
    _permit: Permit,
}

enum RoomState {
    Pending {
        expires: Instant,
        handoff: mpsc::SyncSender<Peer>,
    },
    Paired,
}

struct Room {
    generation: u64,
    state: RoomState,
}

#[derive(Default)]
struct Registry {
    sequence: u64,
    rooms: HashMap<RoomId, Room>,
}

struct Relay {
    limits: Limits,
    host_key: HostKey,
    quota: Arc<Quota>,
    rooms: Mutex<Registry>,
}

// Idempotent teardown, including a host disappearing before a guest arrives.
// A delayed destructor cannot remove a new registration for the same ID.
struct Registration {
    relay: Arc<Relay>,
    id: RoomId,
    generation: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut registry = self.relay.rooms.lock().unwrap();
        if registry
            .rooms
            .get(&self.id)
            .is_some_and(|r| r.generation == self.generation)
        {
            registry.rooms.remove(&self.id);
        }
    }
}

impl Relay {
    fn new(limits: Limits, host_key: HostKey) -> Arc<Self> {
        Arc::new(Self {
            limits,
            host_key,
            quota: Arc::new(Quota {
                limits,
                counts: Mutex::new(Counts::default()),
            }),
            rooms: Mutex::new(Registry::default()),
        })
    }

    fn serve(self: &Arc<Self>, listener: TcpListener) -> io::Result<()> {
        loop {
            match listener.accept() {
                Ok((socket, addr)) => self.accept(socket, addr.ip()),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn accept(self: &Arc<Self>, mut stream: TcpStream, ip: IpAddr) {
        // Windows accept may inherit a nonblocking listener's mode (unlike
        // Linux). Workers and pumps rely on blocking reads and socket deadlines.
        if stream.set_nonblocking(false).is_err() {
            return;
        }
        let Some(permit) = self.quota.acquire(ip) else {
            // Bounded even if an over-quota socket refuses to read. No worker is
            // created and no state allocated for it.
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let _ = stream.write_all(&[BUSY]);
            let _ = stream.shutdown(Shutdown::Both);
            return;
        };
        let relay = self.clone();
        // Thread use is bounded by admission plus one pump per active pair.
        // If the OS cannot start the worker, dropping the closure frees permit
        // and closes the socket; no persistent state has been registered yet.
        let _ = thread::Builder::new()
            .name("takt-peer".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                relay.handle(Peer {
                    stream,
                    _permit: permit,
                })
            });
    }

    fn handle(self: &Arc<Self>, mut peer: Peer) {
        let s = &mut peer.stream;
        if s.set_nodelay(true).is_err() {
            return;
        }
        // A single absolute budget for the header, challenge and proof, not
        // a fresh timeout for each stage or byte. Admission quota is already
        // held. In particular no unauthenticated host reaches register().
        let deadline = Instant::now() + self.limits.handshake;
        match read_header(s, deadline) {
            Ok((b'H', id)) => {
                if authenticate_host(s, &self.host_key, &id, deadline).is_ok() {
                    self.host(peer, id);
                } else {
                    let _ = reply(s, UNAUTHORIZED);
                }
            }
            Ok((b'J', id)) => self.join(peer, id),
            _ => {
                let _ = reply(s, INVALID);
            }
        }
    }

    fn register(
        self: &Arc<Self>,
        id: RoomId,
    ) -> Result<(Registration, mpsc::Receiver<Peer>, Instant), u8> {
        let mut registry = self.rooms.lock().unwrap();
        let now = Instant::now();
        // Periodic worker timeout cleans these up even without new requests.
        registry.rooms.retain(|_, room| {
            !matches!(
                room.state,
                RoomState::Pending { expires, .. } if expires <= now
            )
        });
        if registry.rooms.contains_key(&id) {
            return Err(INVALID);
        }
        if registry
            .rooms
            .values()
            .filter(|r| matches!(r.state, RoomState::Pending { .. }))
            .count()
            >= self.limits.pending
        {
            return Err(BUSY);
        }
        let generation = registry.sequence.checked_add(1).ok_or(BUSY)?;
        registry.sequence = generation;
        let expires = now + self.limits.ttl;
        let (handoff, receiver) = mpsc::sync_channel(1);
        registry.rooms.insert(
            id,
            Room {
                generation,
                state: RoomState::Pending { expires, handoff },
            },
        );
        let registration = Registration {
            relay: self.clone(),
            id,
            generation,
        };
        Ok((registration, receiver, expires))
    }

    fn host(self: &Arc<Self>, mut peer: Peer, id: RoomId) {
        let (_registration, receiver, expires) = match self.register(id) {
            Ok(r) => r,
            Err(code) => {
                let _ = reply(&mut peer.stream, code);
                return;
            }
        };
        // The room is visible before acknowledging registration, so immediate
        // guest arrival cannot race the status byte. Only this worker writes
        // the host socket, keeping REGISTERED before PAIRED.
        if reply(&mut peer.stream, REGISTERED).is_err() {
            return;
        }
        match wait_guest(&mut peer.stream, receiver, expires) {
            Ok(guest) => {
                let _ = relay_pair(peer, guest, self.limits);
            }
            Err(Some(code)) => {
                let _ = reply(&mut peer.stream, code);
            }
            Err(None) => {}
        }
    }

    fn join(&self, peer: Peer, id: RoomId) {
        // Move the socket to the host worker in the same atomic transition that
        // claims this identifier. Return errors (and retain guest ownership)
        // outside the registry lock. No network I/O while holding the lock.
        let rejected = self.claim(id, peer);
        if let Err((code, mut peer)) = rejected {
            let _ = reply(&mut peer.stream, code);
        }
    }

    fn claim(&self, id: RoomId, guest: Peer) -> Result<(), (u8, Peer)> {
        let mut registry = self.rooms.lock().unwrap();
        let now = Instant::now();
        let Some(room) = registry.rooms.get(&id) else {
            return Err((MISSING, guest));
        };
        match &room.state {
            RoomState::Pending { expires, .. } if *expires <= now => {
                registry.rooms.remove(&id);
                return Err((MISSING, guest));
            }
            RoomState::Paired => return Err((BUSY, guest)),
            RoomState::Pending { .. } => {}
        }
        if registry
            .rooms
            .values()
            .filter(|r| matches!(r.state, RoomState::Paired))
            .count()
            >= self.limits.paired
        {
            return Err((BUSY, guest));
        }
        let room = registry
            .rooms
            .get_mut(&id)
            .expect("room checked with lock held");
        let RoomState::Pending { handoff, .. } = &room.state else {
            unreachable!()
        };
        match handoff.try_send(guest) {
            Ok(()) => {
                room.state = RoomState::Paired;
                Ok(())
            }
            Err(mpsc::TrySendError::Disconnected(guest)) => {
                registry.rooms.remove(&id);
                Err((MISSING, guest))
            }
            Err(mpsc::TrySendError::Full(guest)) => Err((BUSY, guest)),
        }
    }
}

// Error/status reply is best-effort and bounded independently of the
// handshake deadline. This allows a timeout to report 0x07 without renewing
// the time in which a host may respond with its proof.
fn reply(stream: &mut TcpStream, code: u8) -> io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_millis(100)))?;
    stream.write_all(&[code])
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

fn read_exact_until(
    stream: &mut TcpStream,
    mut bytes: &mut [u8],
    deadline: Instant,
) -> io::Result<()> {
    while !bytes.is_empty() {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(bytes) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => bytes = &mut bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    remaining(deadline).map(|_| ())
}

fn write_all_until(stream: &mut TcpStream, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        match stream.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    remaining(deadline).map(|_| ())
}

fn read_header(stream: &mut TcpStream, deadline: Instant) -> io::Result<(u8, RoomId)> {
    let mut header = [0; 21];
    read_exact_until(stream, &mut header, deadline)?;
    if &header[..4] != HEADER_MAGIC || !matches!(header[4], b'H' | b'J') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut id = [0; 16];
    id.copy_from_slice(&header[5..]);
    Ok((header[4], id))
}

fn host_mac(key: &HostKey, id: &RoomId, challenge: &[u8; 32]) -> HostMac {
    // RustCrypto HMAC accepts arbitrary key lengths; HostKey is fixed to 32.
    let mut mac = HostMac::new_from_slice(key).expect("32-byte HMAC key");
    mac.update(HOST_CONTEXT);
    mac.update(id);
    mac.update(challenge);
    mac
}

fn authenticate_host(
    stream: &mut TcpStream,
    key: &HostKey,
    id: &RoomId,
    deadline: Instant,
) -> io::Result<()> {
    let mut challenge = [0; 32];
    // OS CSPRNG via getrandom. Failure is fail-closed, not a fallback nonce.
    getrandom::fill(&mut challenge).map_err(|_| io::Error::other("challenge unavailable"))?;
    let mut message = [0; 33];
    message[0] = CHALLENGE;
    message[1..].copy_from_slice(&challenge);
    write_all_until(stream, &message, deadline)?;
    let mut proof = [0; 32];
    read_exact_until(stream, &mut proof, deadline)?;
    // RustCrypto's verify_slice compares MACs in constant time. Never log
    // either the supplied proof or key, and never compare raw MACs with ==.
    host_mac(key, id, &challenge)
        .verify_slice(&proof)
        .map_err(|_| io::ErrorKind::PermissionDenied.into())
}

fn wait_guest(
    host: &mut TcpStream,
    receiver: mpsc::Receiver<Peer>,
    expires: Instant,
) -> Result<Peer, Option<u8>> {
    // Pending host writes no application bytes before receiving PAIRED. Use a
    // short read timeout and peek so a cancelled invitation frees its slot
    // promptly; never drain authentic application traffic.
    loop {
        match receiver.try_recv() {
            Ok(guest) => return Ok(guest),
            Err(mpsc::TryRecvError::Disconnected) => return Err(Some(MISSING)),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let left = expires.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Some(MISSING));
        }
        if host
            .set_read_timeout(Some(left.min(Duration::from_millis(100))))
            .is_err()
        {
            return Err(None);
        }
        match host.peek(&mut [0; 1]) {
            Ok(0) => return Err(None),
            Ok(_) => return Err(Some(INVALID)),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(_) => return Err(None),
        }
    }
}

fn relay_pair(mut host: Peer, mut guest: Peer, limits: Limits) -> io::Result<()> {
    // Use short socket waits for cooperative teardown, preserving the logical
    // idle limit inside each pump. On Winsock, shutdown on a cloned socket can
    // leave a concurrent blocking recv waiting for its timeout.
    let poll = limits.idle.min(Duration::from_millis(200));
    for s in [&host.stream, &guest.stream] {
        s.set_read_timeout(Some(poll))?;
        s.set_write_timeout(Some(poll))?;
    }
    let host_write = host.stream.try_clone()?;
    let guest_read = guest.stream.try_clone()?;

    // No application data may reach either endpoint until BOTH status bytes
    // have been written. From here on, bytes are opaque to the relay.
    host.stream.write_all(&[PAIRED])?;
    guest.stream.write_all(&[PAIRED])?;

    // Each direction has one bounded buffer. No unbounded queuing under slow
    // receivers. EOF, I/O error or idle timeout tears down BOTH directions;
    // no stranded worker waits for an idle or disconnected peer.
    let stop = Arc::new(AtomicBool::new(false));
    let reverse_stop = stop.clone();
    let reverse = thread::Builder::new()
        .name("takt-pump".into())
        .stack_size(256 * 1024)
        .spawn(move || pump(guest_read, host_write, limits, &reverse_stop))?;
    pump(&mut host.stream, &mut guest.stream, limits, &stop);
    let _ = reverse.join();
    Ok(())
}

// Monotonic token bucket. Fixed-point nanobyte credit avoids rounding away
// short bursts. A pump can reserve a little future time, then sleeps before
// forwarding; bounded buffers create TCP backpressure rather than extra queues.
struct Pacer {
    rate: u128,
    capacity: u128,
    credit: u128,
    updated: Instant,
}

impl Pacer {
    const SCALE: u128 = 1_000_000_000;

    fn new(rate: u64, burst: u64, now: Instant) -> Self {
        let capacity = u128::from(burst) * Self::SCALE;
        Self {
            rate: u128::from(rate.max(1)),
            capacity,
            credit: capacity,
            updated: now,
        }
    }

    fn reserve(&mut self, now: Instant, bytes: usize) -> Duration {
        let base = now.max(self.updated);
        let elapsed = now.saturating_duration_since(self.updated).as_nanos();
        self.credit = self
            .credit
            .saturating_add(elapsed.saturating_mul(self.rate))
            .min(self.capacity);
        let cost = bytes as u128 * Self::SCALE;
        if cost <= self.credit {
            self.credit -= cost;
            self.updated = base;
        } else {
            let debt = cost - self.credit;
            self.credit = 0;
            // Round upward: a reservation must never grant bytes too early.
            let nanos = debt.div_ceil(self.rate);
            self.updated = base + Duration::from_nanos(nanos.try_into().unwrap_or(u64::MAX));
        }
        self.updated.saturating_duration_since(now)
    }
}

fn retryable_wait(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

// Continue from the actual written offset on a short socket timeout, with a
// logical inactivity deadline and immediate cancellation. Do not replay bytes.
fn forward(dst: &mut TcpStream, mut bytes: &[u8], idle: Duration, stop: &AtomicBool) -> bool {
    let mut last_progress = Instant::now();
    while !bytes.is_empty() && !stop.load(Ordering::Relaxed) {
        match dst.write(bytes) {
            Ok(0) => return false,
            Ok(n) => {
                bytes = &bytes[n..];
                last_progress = Instant::now();
            }
            Err(e) if retryable_wait(&e) && last_progress.elapsed() < idle => continue,
            Err(_) => return false,
        }
    }
    bytes.is_empty()
}

fn pump<S: std::borrow::BorrowMut<TcpStream>, D: std::borrow::BorrowMut<TcpStream>>(
    mut src: S,
    mut dst: D,
    limits: Limits,
    stop: &AtomicBool,
) {
    let src = src.borrow_mut();
    let dst = dst.borrow_mut();
    let mut pacer = Pacer::new(limits.bytes_per_second, limits.burst_bytes, Instant::now());
    let mut buffer = [0u8; 16 * 1024];
    let mut last_progress = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        match src.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                let until = Instant::now() + pacer.reserve(Instant::now(), n);
                while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                    thread::sleep(
                        until
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(100)),
                    );
                }
                if !forward(dst, &buffer[..n], limits.idle, stop) {
                    break;
                }
                last_progress = Instant::now();
            }
            Err(e) if retryable_wait(&e) && last_progress.elapsed() < limits.idle => continue,
            Err(_) => break,
        }
    }
    stop.store(true, Ordering::Relaxed);
    let _ = src.shutdown(Shutdown::Both);
    let _ = dst.shutdown(Shutdown::Both);
}

enum KeySource {
    File(PathBuf),
    Environment,
    InsecureLocalTest,
}

enum Invocation {
    Help,
    Run {
        addr: SocketAddr,
        key_source: KeySource,
    },
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Invocation, &'static str> {
    let mut bind = None;
    let mut file = None;
    let mut insecure_test = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Invocation::Help),
            Some("--host-key-file") if file.is_none() => {
                file = Some(PathBuf::from(
                    args.next().ok_or("missing host key file path")?,
                ));
            }
            Some("--insecure-local-test") if !insecure_test => insecure_test = true,
            Some(s) if !s.starts_with('-') && bind.is_none() => {
                bind = Some(
                    s.parse::<SocketAddr>()
                        .map_err(|_| "invalid bind address")?,
                );
            }
            _ => return Err("invalid or repeated argument"),
        }
    }
    let addr = bind.unwrap_or_else(|| DEFAULT_BIND.parse().expect("default address"));
    let key_source = if insecure_test {
        if file.is_some() || !addr.ip().is_loopback() {
            return Err("--insecure-local-test requires a loopback bind and no host key file");
        }
        KeySource::InsecureLocalTest
    } else if let Some(path) = file {
        KeySource::File(path)
    } else {
        KeySource::Environment
    };
    Ok(Invocation::Run { addr, key_source })
}

fn parse_host_key(bytes: &[u8]) -> Result<HostKey, &'static str> {
    const BAD_KEY: &str = "host key must contain exactly 64 hexadecimal characters (not all zero)";
    if bytes.len() > 1024 {
        return Err(BAD_KEY);
    }
    let mut key = [0; 32];
    let mut digits = bytes.iter().copied().filter(|b| !b.is_ascii_whitespace());
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    for byte in &mut key {
        let hi = digits.next().and_then(nibble).ok_or(BAD_KEY)?;
        let lo = digits.next().and_then(nibble).ok_or(BAD_KEY)?;
        *byte = hi << 4 | lo;
    }
    if digits.next().is_some() || key.iter().all(|&b| b == 0) {
        return Err(BAD_KEY);
    }
    Ok(key)
}

fn read_key_file(path: PathBuf) -> Result<HostKey, &'static str> {
    // Do not print the filename, data or underlying OS error, since a mistaken
    // invocation might contain the actual key in its filename argument.
    const BAD_FILE: &str = "cannot read host key file (expected a small regular file)";
    if !std::fs::metadata(&path).map_err(|_| BAD_FILE)?.is_file() {
        return Err(BAD_FILE);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| BAD_FILE)?
        .take(1025)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD_FILE)?;
    parse_host_key(&bytes)
}

fn load_key(source: KeySource) -> Result<HostKey, &'static str> {
    match source {
        KeySource::File(path) => read_key_file(path),
        KeySource::Environment => {
            let value = env::var(HOST_KEY_ENV).map_err(|_| {
                "host key missing or invalid; supply --host-key-file or TAKT_RELAY_HOST_KEY"
            })?;
            parse_host_key(value.as_bytes())
        }
        KeySource::InsecureLocalTest => {
            // The all-zero key is a publicly documented test fixture and may
            // never be used for external listening. TKR2 still authenticates
            // the response in this mode, exercising the real wire protocol.
            if env::var_os(HOST_KEY_ENV).is_some() {
                return Err("remove TAKT_RELAY_HOST_KEY before using --insecure-local-test");
            }
            Ok([0; 32])
        }
    }
}

fn main() -> ExitCode {
    let (addr, key_source) = match parse_args(env::args_os().skip(1)) {
        Ok(Invocation::Help) => {
            println!("Usage: takt-relay [bind-address:port] [--host-key-file <path> | --insecure-local-test]\nDefault: {DEFAULT_BIND}\nHost key: 64 hexadecimal characters in file or TAKT_RELAY_HOST_KEY environment variable.\nExplicit loopback-only test mode uses an all-zero test key; never expose it.");
            return ExitCode::SUCCESS;
        }
        Ok(Invocation::Run { addr, key_source }) => (addr, key_source),
        Err(message) => {
            eprintln!("Relay configuration error: {message}");
            return ExitCode::FAILURE;
        }
    };
    let host_key = match load_key(key_source) {
        Ok(key) => key,
        Err(message) => {
            eprintln!("Relay configuration error: {message}");
            return ExitCode::FAILURE;
        }
    };
    // Validate admission key BEFORE binding, including for localhost.
    let listener = match TcpListener::bind(addr) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("Relay cannot bind ({:?})", e.kind());
            return ExitCode::FAILURE;
        }
    };
    let actual = listener.local_addr().unwrap_or(addr);
    println!("Takt relay listening on {actual}");
    if let Err(e) = Relay::new(Limits::default(), host_key).serve(listener) {
        eprintln!("Relay listener stopped ({:?})", e.kind());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const TEST_KEY: HostKey = [0x5a; 32]; // public fixture, never deployment key

    struct TestServer {
        address: SocketAddr,
        relay: Arc<Relay>,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl TestServer {
        fn start(limits: Limits) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = stop.clone();
            let relay = Relay::new(limits, TEST_KEY);
            let accept_relay = relay.clone();
            let thread = thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, addr)) => accept_relay.accept(stream, addr.ip()),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => panic!("accept failed: {e}"),
                    }
                }
            });
            Self {
                address,
                relay,
                stop,
                thread: Some(thread),
            }
        }

        fn socket(&self) -> TcpStream {
            let stream = TcpStream::connect(self.address).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
        }

        fn send_header(&self, role: u8, id: RoomId) -> TcpStream {
            let mut stream = self.socket();
            let mut header = HEADER_MAGIC.to_vec();
            header.push(role);
            header.extend_from_slice(&id);
            stream.write_all(&header).unwrap();
            stream
        }

        fn connect(&self, role: u8, id: RoomId) -> TcpStream {
            let mut stream = self.send_header(role, id);
            if role == b'H' {
                let challenge = read_challenge(&mut stream);
                let proof = host_mac(&TEST_KEY, &id, &challenge).finalize().into_bytes();
                stream.write_all(&proof).unwrap();
            }
            stream
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.thread.take().unwrap().join().unwrap();
        }
    }

    fn byte(stream: &mut TcpStream) -> u8 {
        let mut data = [0; 1];
        stream.read_exact(&mut data).unwrap();
        data[0]
    }

    fn read_challenge(stream: &mut TcpStream) -> [u8; 32] {
        assert_eq!(byte(stream), CHALLENGE);
        let mut challenge = [0; 32];
        stream.read_exact(&mut challenge).unwrap();
        challenge
    }

    fn eventually(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() {
            assert!(Instant::now() < deadline, "condition not reached");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn forwards_opaque_payloads_both_directions_and_disconnect_cleans_up() {
        let server = TestServer::start(Limits::default());
        let id = [17; 16];
        let mut host = server.connect(b'H', id);
        assert_eq!(byte(&mut host), REGISTERED);
        let mut guest = server.connect(b'J', id);
        assert_eq!(byte(&mut host), PAIRED);
        assert_eq!(byte(&mut guest), PAIRED);
        let payload = [0xfe, 0, 0x80, 0x01, 0x02, 0x03];
        host.write_all(&payload).unwrap();
        let mut got = [0; 6];
        guest.read_exact(&mut got).unwrap();
        assert_eq!(got, payload);
        let reply = vec![0xa5; 70_000]; // spans multiple pump buffers
        guest.write_all(&reply).unwrap();
        let mut got = vec![0; reply.len()];
        host.read_exact(&mut got).unwrap();
        assert_eq!(got, reply);
        host.shutdown(Shutdown::Both).unwrap();
        assert_eq!(guest.read(&mut [0; 1]).unwrap(), 0);
        eventually(|| server.relay.rooms.lock().unwrap().rooms.is_empty());
        eventually(|| server.relay.quota.counts.lock().unwrap().total == 0);
    }

    #[test]
    fn invalid_header_and_missing_room() {
        let server = TestServer::start(Limits::default());
        let mut bad = server.socket();
        bad.write_all(&[0; 21]).unwrap();
        assert_eq!(byte(&mut bad), INVALID);
        let mut role = server.connect(b'X', [1; 16]);
        assert_eq!(byte(&mut role), INVALID);
        let mut absent = server.connect(b'J', [2; 16]);
        assert_eq!(byte(&mut absent), MISSING);
    }

    #[test]
    fn duplicate_host_and_third_peer_refused() {
        let server = TestServer::start(Limits::default());
        let id = [3; 16];
        let mut host = server.connect(b'H', id);
        assert_eq!(byte(&mut host), REGISTERED);
        assert_eq!(byte(&mut server.connect(b'H', id)), INVALID);
        let mut guest = server.connect(b'J', id);
        assert_eq!(byte(&mut host), PAIRED);
        assert_eq!(byte(&mut guest), PAIRED);
        assert_eq!(byte(&mut server.connect(b'H', id)), INVALID);
        assert_eq!(byte(&mut server.connect(b'J', id)), BUSY);
    }

    #[test]
    fn ttl_and_pending_host_cancellation() {
        let server = TestServer::start(Limits {
            ttl: Duration::from_millis(250),
            ..Limits::default()
        });
        let id = [4; 16];
        let mut host = server.connect(b'H', id);
        assert_eq!(byte(&mut host), REGISTERED);
        assert_eq!(byte(&mut host), MISSING);
        assert_eq!(byte(&mut server.connect(b'J', id)), MISSING);
        let mut replacement = server.connect(b'H', id);
        assert_eq!(byte(&mut replacement), REGISTERED);
        replacement.shutdown(Shutdown::Both).unwrap();
        eventually(|| server.relay.rooms.lock().unwrap().rooms.is_empty());
        assert_eq!(byte(&mut server.connect(b'J', id)), MISSING);
    }

    #[test]
    fn room_limits_preserve_pending_invitation_when_pair_capacity_full() {
        let server = TestServer::start(Limits {
            pending: 1,
            paired: 1,
            ..Limits::default()
        });
        let mut host_a = server.connect(b'H', [5; 16]);
        assert_eq!(byte(&mut host_a), REGISTERED);
        assert_eq!(byte(&mut server.connect(b'H', [6; 16])), BUSY);
        let mut guest_a = server.connect(b'J', [5; 16]);
        assert_eq!(byte(&mut host_a), PAIRED);
        assert_eq!(byte(&mut guest_a), PAIRED);
        let mut host_b = server.connect(b'H', [6; 16]);
        assert_eq!(byte(&mut host_b), REGISTERED);
        assert_eq!(byte(&mut server.connect(b'J', [6; 16])), BUSY);
        host_a.shutdown(Shutdown::Both).unwrap();
        eventually(|| server.relay.rooms.lock().unwrap().rooms.len() == 1);
        let mut guest_b = server.connect(b'J', [6; 16]);
        assert_eq!(byte(&mut host_b), PAIRED);
        assert_eq!(byte(&mut guest_b), PAIRED);
    }

    #[test]
    fn per_ip_admission_and_release() {
        let server = TestServer::start(Limits {
            sockets: 8,
            per_ip: 1,
            ..Limits::default()
        });
        let mut host = server.connect(b'H', [7; 16]);
        assert_eq!(byte(&mut host), REGISTERED);
        assert_eq!(byte(&mut server.socket()), BUSY);
        host.shutdown(Shutdown::Both).unwrap();
        eventually(|| server.relay.quota.counts.lock().unwrap().total == 0);
        assert_eq!(byte(&mut server.connect(b'H', [7; 16])), REGISTERED);
    }

    #[test]
    fn global_admission_and_ipv6_quota_normalization() {
        let relay = Relay::new(
            Limits {
                sockets: 2,
                per_ip: 1,
                ..Limits::default()
            },
            TEST_KEY,
        );
        let quota = &relay.quota;
        let a = quota.acquire("::ffff:127.0.0.1".parse().unwrap()).unwrap();
        assert!(quota.acquire("127.0.0.1".parse().unwrap()).is_none());
        let b = quota.acquire("2001:db8::1".parse().unwrap()).unwrap();
        assert!(quota.acquire("2001:db8::2".parse().unwrap()).is_none());
        assert!(quota.acquire("127.0.0.2".parse().unwrap()).is_none());
        drop(a);
        assert!(quota.acquire("127.0.0.2".parse().unwrap()).is_some());
        drop(b);
        assert!(quota.counts.lock().unwrap().ips.is_empty());
    }

    #[test]
    fn slow_incomplete_header_times_out_and_frees_quota() {
        let server = TestServer::start(Limits {
            handshake: Duration::from_millis(150),
            per_ip: 1,
            ..Limits::default()
        });
        let mut slow = server.socket();
        slow.write_all(b"T").unwrap();
        assert_eq!(byte(&mut slow), INVALID);
        eventually(|| server.relay.quota.counts.lock().unwrap().total == 0);
        assert_eq!(byte(&mut server.connect(b'H', [8; 16])), REGISTERED);
    }

    #[test]
    fn idle_pair_times_out() {
        let server = TestServer::start(Limits {
            idle: Duration::from_millis(250),
            ..Limits::default()
        });
        let mut host = server.connect(b'H', [9; 16]);
        assert_eq!(byte(&mut host), REGISTERED);
        let mut guest = server.connect(b'J', [9; 16]);
        assert_eq!(byte(&mut host), PAIRED);
        assert_eq!(byte(&mut guest), PAIRED);
        assert_eq!(host.read(&mut [0; 1]).unwrap(), 0);
        assert_eq!(guest.read(&mut [0; 1]).unwrap(), 0);
        eventually(|| server.relay.rooms.lock().unwrap().rooms.is_empty());
    }

    #[test]
    fn pacer_allows_burst_then_reserves_time_and_caps_recovery() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut p = Pacer::new(1000, 500, t);
        assert_eq!(p.reserve(t, 500), Duration::ZERO);
        assert_eq!(p.reserve(t, 100), ms(100));
        assert_eq!(p.reserve(t + ms(100), 100), ms(100));
        assert_eq!(p.reserve(t + ms(300), 100), Duration::ZERO);
        assert_eq!(p.reserve(t + ms(5000), 500), Duration::ZERO);
        assert_eq!(p.reserve(t + ms(5000), 1), ms(1));
    }

    #[test]
    fn actual_forwarding_obeys_configured_rate() {
        let server = TestServer::start(Limits {
            bytes_per_second: 2000,
            burst_bytes: 300,
            ..Limits::default()
        });
        let mut host = server.connect(b'H', [10; 16]);
        assert_eq!(byte(&mut host), REGISTERED);
        let mut guest = server.connect(b'J', [10; 16]);
        assert_eq!(byte(&mut host), PAIRED);
        assert_eq!(byte(&mut guest), PAIRED);
        let started = Instant::now();
        let payload = [42; 1300];
        host.write_all(&payload).unwrap();
        let mut got = [0; 1300];
        guest.read_exact(&mut got).unwrap();
        assert_eq!(got, payload);
        assert!(started.elapsed() >= Duration::from_millis(450));
    }

    #[test]
    fn exact_host_mac_interoperability_vector() {
        let key: HostKey = std::array::from_fn(|i| i as u8);
        let id: RoomId = std::array::from_fn(|i| i as u8);
        let challenge: [u8; 32] = std::array::from_fn(|i| 0xa0 + i as u8);
        let expected: [u8; 32] = [
            0x81, 0xb7, 0xbe, 0x2d, 0xc8, 0xcd, 0x75, 0x93, 0x77, 0x49, 0x79, 0x93, 0x53, 0xc8,
            0x44, 0x8f, 0xed, 0x62, 0x28, 0x62, 0xaf, 0x4c, 0x7d, 0xca, 0xbc, 0x81, 0xad, 0x3d,
            0x5f, 0x2b, 0x38, 0x5e,
        ];
        assert!(host_mac(&key, &id, &challenge)
            .verify_slice(&expected)
            .is_ok());
        let mut invalid = expected;
        invalid[31] ^= 1;
        assert!(host_mac(&key, &id, &challenge)
            .verify_slice(&invalid)
            .is_err());
    }

    #[test]
    fn wrong_key_cannot_register_room_and_guest_needs_no_key() {
        let server = TestServer::start(Limits::default());
        let id = [11; 16];
        let mut host = server.send_header(b'H', id);
        let challenge = read_challenge(&mut host);
        let proof = host_mac(&[0x77; 32], &id, &challenge)
            .finalize()
            .into_bytes();
        host.write_all(&proof).unwrap();
        assert_eq!(byte(&mut host), UNAUTHORIZED);
        assert!(server.relay.rooms.lock().unwrap().rooms.is_empty());
        assert_eq!(byte(&mut server.connect(b'J', id)), MISSING);
        let mut authorized = server.connect(b'H', id);
        assert_eq!(byte(&mut authorized), REGISTERED);
        let mut guest = server.connect(b'J', id);
        assert_eq!(byte(&mut authorized), PAIRED);
        assert_eq!(byte(&mut guest), PAIRED);
    }

    #[test]
    fn missing_proof_times_out_and_releases_admission() {
        let server = TestServer::start(Limits {
            handshake: Duration::from_millis(200),
            per_ip: 1,
            ..Limits::default()
        });
        let id = [12; 16];
        let mut host = server.send_header(b'H', id);
        let _ = read_challenge(&mut host);
        assert_eq!(byte(&mut host), UNAUTHORIZED);
        eventually(|| server.relay.quota.counts.lock().unwrap().total == 0);
        assert_eq!(byte(&mut server.connect(b'J', id)), MISSING);
        assert_eq!(byte(&mut server.connect(b'H', id)), REGISTERED);
    }

    #[test]
    fn captured_proof_cannot_be_replayed_on_new_challenge() {
        let server = TestServer::start(Limits::default());
        let id = [13; 16];
        let mut host = server.send_header(b'H', id);
        let first = read_challenge(&mut host);
        let proof = host_mac(&TEST_KEY, &id, &first).finalize().into_bytes();
        host.write_all(&proof).unwrap();
        assert_eq!(byte(&mut host), REGISTERED);
        host.shutdown(Shutdown::Both).unwrap();
        eventually(|| server.relay.rooms.lock().unwrap().rooms.is_empty());
        let mut attacker = server.send_header(b'H', id);
        let second = read_challenge(&mut attacker);
        assert_ne!(first, second);
        attacker.write_all(&proof).unwrap();
        assert_eq!(byte(&mut attacker), UNAUTHORIZED);
        assert!(server.relay.rooms.lock().unwrap().rooms.is_empty());
    }

    #[test]
    fn old_protocol_and_invalid_role_are_rejected() {
        let server = TestServer::start(Limits::default());
        let mut old = server.socket();
        let mut header = [0; 21];
        header[..5].copy_from_slice(b"TKR1H");
        old.write_all(&header).unwrap();
        assert_eq!(byte(&mut old), INVALID);
        assert_eq!(byte(&mut server.connect(b'?', [0; 16])), INVALID);
    }

    #[test]
    fn key_syntax_and_safe_invocation() {
        let encoded = b"00112233445566778899AaBbCcDdEeFf00112233445566778899AABBCCDDEEFF\n";
        let expected = [
            0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
            0xff,
        ];
        let key = parse_host_key(encoded).unwrap();
        assert_eq!(&key[..16], &expected);
        assert_eq!(&key[16..], &expected);
        assert!(parse_host_key(&[b'0'; 64]).is_err());
        assert!(parse_host_key(&[b'g'; 64]).is_err());
        assert!(parse_host_key(&[b'a'; 63]).is_err());
        assert!(parse_host_key(&[b'a'; 65]).is_err());
        assert!(parse_host_key(&[b'a'; 1025]).is_err());
        let parse = |args: &[&str]| parse_args(args.iter().map(OsString::from));
        assert!(matches!(
            parse(&[]).unwrap(),
            Invocation::Run {
                key_source: KeySource::Environment,
                ..
            }
        ));
        assert!(parse(&["0.0.0.0:7443", "--insecure-local-test"]).is_err());
        assert!(parse(&["[::]:7443", "--insecure-local-test"]).is_err());
        assert!(parse(&["--host-key-file", "test-key", "--insecure-local-test"]).is_err());
        assert!(parse(&["--host-key-file"]).is_err());
        let Invocation::Run { addr, key_source } = parse(&[
            "0.0.0.0:7443",
            "--host-key-file",
            "/etc/takt-relay/host.key",
        ])
        .unwrap() else {
            panic!("expected service config");
        };
        assert_eq!(addr, "0.0.0.0:7443".parse().unwrap());
        assert!(matches!(key_source, KeySource::File(_)));
        assert!(matches!(
            parse(&["127.0.0.1:0", "--insecure-local-test"]).unwrap(),
            Invocation::Run {
                key_source: KeySource::InsecureLocalTest,
                ..
            }
        ));
    }
}

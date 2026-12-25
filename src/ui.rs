//! A native, event-driven UI. No renderer process and no idle animation.
use crate::{
    network::{self, Event, Room},
    wide,
    win::*,
};
use std::{
    cell::RefCell,
    mem::zeroed,
    net::Ipv4Addr,
    ptr::null,
    sync::OnceLock,
    time::{Duration, Instant},
};
const W: i32 = 1010;
const HGT: i32 = 630;
const STYLE: u32 = 0x02cf0000; // WS_CLIPCHILDREN | WS_OVERLAPPEDWINDOW
const BASE: u32 = 0x22242f;
const PANEL: u32 = 0x1b1c28;
const FIELD: u32 = 0x292b39;
const SOFT: u32 = 0x343647;
const WHITE: u32 = 0xf2f0fb;
const SUB: u32 = 0xc3c0d4;
const FAINT: u32 = 0x9996af;
const MINT: u32 = 0x9185fd;
const INK: u32 = 0x141324;
const PINE: u32 = 0x3e385d;
const PEACH: u32 = 0xf6a58f;
const NET: i32 = 10;
const CREATE: i32 = 11;
const CODE: i32 = 12;
const JOIN: i32 = 13;
const LEAVE: i32 = 14;
const MIC: i32 = 15;
const GATE: i32 = 16;
const LOG: i32 = 17;
const INPUT: i32 = 18;
const SEND: i32 = 19;
const CLEAR: i32 = 20;
const GENERAL: i32 = 21;
const GAMES: i32 = 22;
const VOICE: i32 = 23;
const GAMING: i32 = 24;
const RELAY_ADDR: i32 = 25;
const HOST_KEY: i32 = 26;
const ACCOUNTS: i32 = 27;
// Allow pasted leading/trailing whitespace; validate exactly 64 hex characters.
const HOST_KEY_LIMIT: usize = 128;
const RELAY_LIMIT: usize = 300;
const INVITE_LIMIT: usize = 1024;
const CHANNEL_NAMES: [&str; 2] = ["общий", "игры"];
static DPI: OnceLock<i32> = OnceLock::new();
fn px(n: i32) -> i32 {
    (n * DPI.get().copied().unwrap_or(96) + 48) / 96
}
fn rgb(c: u32) -> u32 {
    (c & 255) << 16 | c & 0xff00 | c >> 16
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        left: px(x),
        top: px(y),
        right: px(x + w),
        bottom: px(y + h),
    }
}
unsafe fn font(size: i32, weight: i32) -> H {
    CreateFontW(
        -px(size),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide("Segoe UI").as_ptr(),
    )
}
unsafe fn fill(d: H, r: Rect, c: u32) {
    SetDCBrushColor(d, rgb(c));
    FillRect(d, &r, GetStockObject(18));
}
unsafe fn round(d: H, r: Rect, radius: i32, c: u32) {
    let b = SelectObject(d, GetStockObject(18));
    let pen = SelectObject(d, GetStockObject(8));
    SetDCBrushColor(d, rgb(c));
    RoundRect(
        d,
        r.left,
        r.top,
        r.right,
        r.bottom,
        px(radius * 2),
        px(radius * 2),
    );
    SelectObject(d, b);
    SelectObject(d, pen);
}
unsafe fn label(d: H, f: H, t: &str, mut r: Rect, c: u32, align: u32) {
    let old = SelectObject(d, f);
    SetBkMode(d, 1);
    SetTextColor(d, rgb(c));
    DrawTextW(
        d,
        wide(t).as_ptr(),
        -1,
        &mut r,
        0x800 | 0x20 | 4 | align | 0x8000,
    );
    SelectObject(d, old);
}
unsafe fn wave(d: H, cx: i32, cy: i32, small: bool, color: u32) {
    let heights: &[i32] = if small {
        &[8, 17, 26, 13, 7]
    } else {
        &[6, 12, 22, 13, 34, 46, 25, 60, 39, 16, 28, 14, 8]
    };
    for (i, h) in heights.iter().enumerate() {
        let x = cx + (i as i32 - heights.len() as i32 / 2) * if small { 5 } else { 8 };
        round(
            d,
            rect(x - 2, cy - h / 2, if small { 3 } else { 5 }, *h),
            2,
            color,
        );
    }
}
// Static, resource-free landscape in the accepted violet mountain palette.
// No animation, decoded image cache, or background renderer.
unsafe fn landscape(d: H, x: i32, y: i32, w: i32, h: i32) {
    for (i, c) in [0x414069, 0x55517e, 0x706090, 0x90729f, 0xad85ad, 0xc596b4]
        .iter()
        .enumerate()
    {
        let t = i as i32 * h / 6;
        let b = (i as i32 + 1) * h / 6;
        fill(d, rect(x, y + t, w, b - t), *c);
    }
    round(d, rect(x + w * 78 / 100, y + 7, 15, 15), 8, 0xf5d7ce);
    let brush = SelectObject(d, GetStockObject(18));
    let pen = SelectObject(d, GetStockObject(8));
    for (color, contour) in [
        (
            0x665c91,
            &[
                (0, 60),
                (12, 43),
                (20, 49),
                (39, 20),
                (47, 31),
                (56, 9),
                (74, 42),
                (88, 22),
                (100, 41),
            ][..],
        ),
        (
            0x443e6c,
            &[
                (0, 51),
                (10, 58),
                (22, 34),
                (31, 44),
                (42, 29),
                (55, 59),
                (70, 37),
                (83, 50),
                (100, 28),
            ][..],
        ),
        (
            0x28283f,
            &[
                (0, 68),
                (12, 60),
                (23, 72),
                (40, 60),
                (54, 82),
                (66, 70),
                (80, 78),
                (94, 53),
                (100, 61),
            ][..],
        ),
    ] {
        let mut pts = [Point::default(); 12];
        let mut n = 0;
        for &(u, v) in contour {
            pts[n] = Point {
                x: px(x + w * u / 100),
                y: px(y + h * v / 100),
            };
            n += 1;
        }
        pts[n] = Point {
            x: px(x + w),
            y: px(y + h),
        };
        pts[n + 1] = Point {
            x: px(x),
            y: px(y + h),
        };
        SetDCBrushColor(d, rgb(color));
        Polygon(d, pts.as_ptr(), (n + 2) as i32);
    }
    SelectObject(d, brush);
    SelectObject(d, pen);
}
unsafe fn app_icon(inst: H) -> H {
    let mask = [0u8; 128];
    let mut colors = [0u32; 1024];
    for y in 0..32 {
        for x in 0..32 {
            let mut c = 0xff393453;
            for (i, h) in [8, 16, 24, 14, 6].iter().enumerate() {
                if x >= 5 + i * 5 && x < 8 + i * 5 && y >= 16 - h / 2 && y < 16 + h / 2 {
                    c = 0xffab9fff;
                }
            }
            colors[(31 - y) * 32 + x] = c;
        }
    }
    CreateIcon(inst, 32, 32, 1, 32, mask.as_ptr(), colors.as_ptr().cast())
}
unsafe fn get(w: H) -> String {
    let mut buf = [0u16; 2049];
    let n = GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize])
}
unsafe fn button(i: &Draw) {
    let d = i.dc;
    let text = get(i.hwnd);
    let id = i.id as i32;
    let enabled = i.state & 4 == 0;
    let active = matches!(id, CREATE | SEND | JOIN);
    let selected = matches!(id, GENERAL | GAMES) && text.starts_with("›");
    let lit =
        selected || id == VOICE && text.starts_with("Выйти") || id == MIC && text.contains("вкл.");

    let (bg, fg) = if !enabled {
        (0x272834, FAINT)
    } else if i.state & 1 != 0 {
        (PINE, 0xd7d0ff)
    } else if active {
        (MINT, INK)
    } else if id == LEAVE {
        (0x432f38, PEACH)
    } else if lit || id == GATE && text.ends_with("вкл.") {
        (PINE, 0xd7d0ff)
    } else if id == CLEAR {
        (PANEL, SUB)
    } else {
        (SOFT, WHITE)
    };
    fill(d, i.rect, if matches!(id, GAMING | ACCOUNTS) { BASE } else { PANEL });
    round(d, i.rect, 8, bg);
    let f = SendMessageW(i.hwnd, 0x31, 0, 0) as H;
    if matches!(id, GENERAL | GAMES) {
        let mut r = i.rect;
        r.left += px(11);
        label(d, f, &text, r, fg, 0);
    } else {
        label(d, f, &text, i.rect, fg, 1);
    }
    if i.state & 16 != 0 && i.state & 0x200 == 0 {
        let mut r = i.rect;
        r.left += 4;
        r.top += 4;
        r.right -= 4;
        r.bottom -= 4;
        DrawFocusRect(d, &r);
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Idle,
    Waiting,
    Dialing,
    Connected,
}
// Default to Internet even without a configured service. The UI never invents
// a public relay or silently falls back to the LAN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Connection {
    #[default]
    Internet,
    Local,
}
impl Connection {
    fn label(self) -> &'static str {
        match self {
            Self::Internet => "Через интернет",
            Self::Local => "Локальная сеть",
        }
    }
}
fn connection_from_invitation(code: &str) -> Connection {
    if code.trim().starts_with("takt2r2/") || code.trim().starts_with("takt2r/") {Connection::Internet} else {Connection::Local}
}
fn choose_relay_default(runtime: Option<&str>, compiled: Option<&str>) -> String {
    runtime.into_iter().chain(compiled).map(str::trim)
        .find(|s| !s.is_empty() && s.len() <= RELAY_LIMIT)
        .unwrap_or_default().to_owned()
}
fn default_relay() -> String {
    let runtime = std::env::var("TAKT_RELAY_ADDR").ok();
    choose_relay_default(runtime.as_deref(), option_env!("TAKT_RELAY_ADDR"))
}
fn valid_host_key(key: &str) -> bool {
    let key = key.trim();
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Gaming {
    Off,
    On,
    #[default]
    Auto,
}
impl Gaming {
    fn next(self) -> Self {
        match self {
            Self::Auto => Self::On,
            Self::On => Self::Off,
            Self::Off => Self::Auto,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто",
            Self::On => "Вкл.",
            Self::Off => "Выкл.",
        }
    }
}
#[derive(Default)]
struct Channel {
    history: String,
    draft: String,
    unread: u16,
    // None follows new messages. Some preserves the first visible line.
    first_line: Option<i32>,
}
impl Channel {
    fn push(&mut self, who: &str, text: &str) {
        if self.history.len() > 24000 {
            let start = self
                .history
                .char_indices()
                .find(|(i, c)| *i >= 8000 && *c == '\n')
                .map(|(i, _)| i + 1)
                .unwrap_or(self.history.len());
            let removed = self.history[..start]
                .bytes()
                .filter(|b| *b == b'\n')
                .count() as i32;
            self.first_line = self.first_line.map(|n| (n - removed).max(0));
            self.history.drain(..start);
        }
        use std::fmt::Write;
        let _ = write!(self.history, "{who}    {text}\r\n\r\n");
    }
}
#[derive(Clone, Copy)]
struct Layout {
    width: i32,
    height: i32,
    left: i32,
    right: i32,
    top: i32,
    footer: i32,
}
impl Layout {
    fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            left: if width >= 870 { 244 } else { 172 },
            right: if width >= 835 { 172 } else { 0 },
            top: 54,
            footer: height - 34,
        }
    }
    fn rail(&self) -> i32 {
        if self.width >= 870 {
            43
        } else {
            0
        }
    }
    fn banner(&self) -> i32 {
        if self.height >= 544 {
            60
        } else {
            0
        }
    }
    fn center(&self) -> (i32, i32) {
        (self.left + 16, self.width - self.left - self.right - 32)
    }
    fn slot(&self, id: i32, connected: bool) -> Rect {
        let Self {
            left, footer, top, ..
        } = *self;
        let (cx, cw) = self.center();
        let x = self.rail() + 12;
        let sw = left - self.rail() - 24;
        let compact = self.height < 480;
        let section = (if compact { 13 } else { 23 }) + self.banner();
        let voice_y = top + section + 107;
        let (a, b, w, h) = match id {
            GAMING => (self.width - 219, 11, 204, 32),
            ACCOUNTS => (self.width - 326, 11, 98, 32),
            NET => (x, top + 29, sw, 26),
            RELAY_ADDR => (x + 6, top + 81, sw - 12, 23),
            HOST_KEY => (x + 6, top + 131, sw - 12, 23),
            CREATE => (x, top + 162, sw, 31),
            CODE => (x + 6, top + 229, sw - 12, 23),
            JOIN => (x, top + 261, sw, 34),
            LEAVE => (x, if connected { footer - 44 } else { top + 261 }, sw, 33),
            GENERAL => (x, top + section + 21, sw, 32),
            GAMES => (x, top + section + 57, sw, 32),
            VOICE => (x, voice_y + 24, sw, 33),
            MIC => (x, voice_y + 61, sw, 31),
            GATE => (x, voice_y + 96, sw, 29),
            CLEAR => (cx + cw - 86, top + 12, 86, 30),
            LOG => (cx, top + 60, cw, footer - top - 119),
            INPUT => (cx + 9, footer - 43, cw - 122, 24),
            SEND => (cx + cw - 98, footer - 50, 98, 37),
            _ => (0, 0, 0, 0),
        };
        rect(a, b, w.max(1), h.max(1))
    }
}
struct App {
    w: H,
    fonts: [H; 5],
    mode: Mode,
    room: Option<Room>,
    ips: Vec<Ipv4Addr>,
    ip: usize,
    hosting: Connection,
    active_connection: Option<Connection>,
    relay_ready: bool,
    invite: String,
    channels: [Channel; 2],
    channel: usize,
    remote_voice: bool,
    hotkey: bool,
    started: Instant,
    last_update: Instant,
    stats: (u64, u64),
    copied: bool,
    layout: Layout,
    gaming: Gaming,
    deferred: bool,
    covered: bool,
    timer_ms: u32,
}
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
impl Drop for App {
    fn drop(&mut self) {
        for f in self.fonts {
            unsafe {
                DeleteObject(f);
            }
        }
    }
}
impl App {
    unsafe fn child(&self, id: i32) -> H {
        GetDlgItem(self.w, id)
    }
    unsafe fn title(&self, id: i32, s: &str) {
        SetWindowTextW(self.child(id), wide(s).as_ptr());
    }
    unsafe fn invalidate(&self) {
        InvalidateRect(self.w, null(), 0);
    }
    unsafe fn show(&self, id: i32, on: bool) {
        ShowWindow(self.child(id), if on { 5 } else { 0 });
    }
    unsafe fn enable(&self, id: i32, on: bool) {
        EnableWindow(self.child(id), on as i32);
    }
    unsafe fn control(&self, id: i32, s: &str, r: Rect, fi: usize) {
        let (class, style) = match id {
            LOG => ("EDIT", 0x04 | 0x40 | 0x800 | 0x200000),
            INPUT | RELAY_ADDR => ("EDIT", 0x80),
            CODE | HOST_KEY => ("EDIT", 0x80 | 0x20),
            _ => ("BUTTON", 0x0b),
        };
        let c = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(s).as_ptr(),
            0x40010000 | style,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            self.w,
            id as H,
            GetModuleHandleW(null()),
            0,
        );
        assert_ne!(c, 0);
        SendMessageW(c, 0x30, self.fonts[fi], 0);
        if let Some(limit) = match id {
            CODE => Some(INVITE_LIMIT), RELAY_ADDR => Some(RELAY_LIMIT),
            HOST_KEY => Some(HOST_KEY_LIMIT), INPUT => Some(500), _ => None,
        } { SendMessageW(c, 0xc5, limit, 0); }
        if id == RELAY_ADDR {
            // EM_SETCUEBANNER on the native single-line edit (Win10/11).
            SendMessageW(c, 0x1501, 0, wide("домен:порт").as_ptr() as isize);
        } else if id == HOST_KEY {
            SendMessageW(c, 0x1501, 0, wide("64 hex-символа").as_ptr() as isize);
        }
    }
    unsafe fn new(w: H) -> Self {
        let a = Self {
            w,
            fonts: [
                font(13, 400),
                font(14, 600),
                font(16, 400),
                font(18, 600),
                font(24, 700),
            ],
            mode: Mode::Idle,
            room: None,
            ips: network::addresses(),
            ip: 0,
            hosting: Connection::Internet,
            active_connection: None,
            relay_ready: false,
            invite: String::new(),
            channels: Default::default(),
            channel: 0,
            remote_voice: false,
            hotkey: false,
            started: Instant::now(),
            last_update: Instant::now(),
            stats: (0, 0),
            copied: false,
            layout: Layout::new(W, HGT),
            gaming: Gaming::Auto,
            deferred: false,
            covered: false,
            timer_ms: 0,
        };
        for (id, s, fi) in [
            (NET, "", 1),
            (RELAY_ADDR, "", 0),
            (HOST_KEY, "", 0),
            (CREATE, "Создать комнату", 1),
            (CODE, "", 2),
            (JOIN, "Войти", 1),
            (LEAVE, "Выйти из комнаты", 1),
            (MIC, "Микрофон: выкл.", 1),
            (GATE, "Тишина: вкл.", 0),
            (LOG, "", 2),
            (INPUT, "", 2),
            (SEND, "Отправить", 1),
            (CLEAR, "Очистить", 0),
            (GENERAL, "# общий", 1),
            (GAMES, "# игры", 1),
            (VOICE, "Войти в голос", 1),
            (GAMING, "", 1),
            (ACCOUNTS, "К аккаунту", 1),
        ] {
            a.control(id, s, a.layout.slot(id, false), fi);
        }
        a.title(RELAY_ADDR, &default_relay());
        // The optional private-room key is entered explicitly in legacy mode.
        a
    }
    fn selected(&self) -> &Channel {
        &self.channels[self.channel]
    }
    unsafe fn capture_scroll(&mut self) {
        if self.deferred || self.selected().history.is_empty() {
            return;
        }
        let log = self.child(LOG);
        let mut si = ScrollInfo {
            size: std::mem::size_of::<ScrollInfo>() as u32,
            mask: 7,
            ..Default::default()
        };
        if GetScrollInfo(log, 1, &mut si) != 0 {
            self.channels[self.channel].first_line =
                if si.pos.saturating_add(si.page.saturating_sub(1) as i32) >= si.max {
                    None
                } else {
                    Some(SendMessageW(log, 0xce, 0, 0) as i32)
                };
        }
    }
    unsafe fn sync_log(&self) {
        let c = self.selected();
        self.title(LOG, &c.history);
        self.show(LOG, !c.history.is_empty());
        self.show(CLEAR, !c.history.is_empty());
        let log = self.child(LOG);
        if let Some(line) = c.first_line {
            let cur = SendMessageW(log, 0xce, 0, 0);
            SendMessageW(log, 0xb6, 0, line as isize - cur);
        } else {
            SendMessageW(log, 0xb1, 0x7fffffff, 0x7fffffff);
            SendMessageW(log, 0xb7, 0, 0);
        }
    }
    unsafe fn pick_channel(&mut self, id: usize) {
        if id >= self.channels.len() || id == self.channel {
            return;
        }
        self.capture_scroll();
        self.channels[self.channel].draft = get(self.child(INPUT));
        self.channel = id;
        self.channels[id].unread = 0;
        self.title(INPUT, &self.selected().draft);
        self.sync_log();
        self.refresh();
        SetFocus(self.child(INPUT));
        SendMessageW(self.child(INPUT), 0xb1, 0x7fffffff, 0x7fffffff);
    }
    unsafe fn reset_history(&mut self) {
        let c = &mut self.channels[self.channel];
        c.history.clear();
        c.first_line = None;
        c.unread = 0;
        if !self.deferred {
            self.sync_log();
            self.invalidate();
        }
    }
    unsafe fn line_in(&mut self, id: usize, who: &str, text: &str) {
        if id >= 2 {
            return;
        }
        if id == self.channel {
            self.capture_scroll()
        }
        let c = &mut self.channels[id];
        c.push(who, text);
        if id != self.channel {
            c.unread = c.unread.saturating_add(1)
        }
        if !self.deferred {
            if id == self.channel {
                self.sync_log();
                self.invalidate();
            } else {
                self.channel_buttons();
            }
        }
    }
    unsafe fn line(&mut self, who: &str, text: &str) {
        self.line_in(self.channel, who, text);
    }
    unsafe fn channel_buttons(&self) {
        for (i, id) in [GENERAL, GAMES].iter().enumerate() {
            let marker = if self.channel == i { "›  " } else { "" };
            let count = self.channels[i].unread;
            let unread = if count > 0 {
                format!("   ·   {}", count.min(99))
            } else {
                String::new()
            };
            self.title(*id, &format!("{marker}# {}{unread}", CHANNEL_NAMES[i]));
        }
    }
    unsafe fn resize(&mut self) {
        let mut r = Rect::default();
        if IsIconic(self.w) != 0
            || GetClientRect(self.w, &mut r) == 0
            || r.right < 1
            || r.bottom < 1
        {
            return;
        }
        let dpi = DPI.get().copied().unwrap_or(96);
        self.layout = Layout::new(
            (r.right * 96 + dpi / 2) / dpi,
            (r.bottom * 96 + dpi / 2) / dpi,
        );
        self.position();
        self.invalidate();
    }
    unsafe fn position(&self) {
        for id in NET..=ACCOUNTS {
            let r = self.layout.slot(id, self.mode == Mode::Connected);
            MoveWindow(
                self.child(id),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                1,
            );
        }
    }
    fn invite_ready(&self) -> bool {
        self.mode == Mode::Waiting && !self.invite.is_empty()
            && (self.active_connection == Some(Connection::Local) || self.relay_ready)
    }
    unsafe fn refresh(&mut self) {
        if self.deferred {
            return;
        }
        let idle = self.mode == Mode::Idle;
        let linked = self.mode == Mode::Connected;
        let voice = self.room.as_ref().is_some_and(Room::voice);
        let mic = self.room.as_ref().is_some_and(Room::mic);
        for id in [NET, CREATE] {
            self.show(id, !linked);
        }
        for id in [JOIN, CODE] {
            self.show(id, idle);
        }
        for id in [RELAY_ADDR, HOST_KEY] {
            self.show(id, idle && self.hosting == Connection::Internet);
            self.enable(id, idle && self.hosting == Connection::Internet);
        }
        for id in [MIC, GATE, INPUT, SEND, GENERAL, GAMES, VOICE] {
            self.show(id, linked);
        }
        self.show(LEAVE, !idle);
        self.show(GAMING, true);
        self.show(ACCOUNTS, true);
        self.show(LOG, !self.selected().history.is_empty());
        self.show(CLEAR, !self.selected().history.is_empty());
        self.enable(NET, idle);
        self.enable(CREATE, idle || self.invite_ready());
        for id in [MIC, GATE] {
            self.enable(id, linked && voice);
        }
        self.enable(SEND, linked);
        self.enable(VOICE, linked);
        let shown_connection = self.active_connection.unwrap_or(self.hosting);
        let net_label = if idle && shown_connection == Connection::Local {
            let addr = self.ips[self.ip];
            if addr.is_loopback() {"Только этот ПК  ▾".to_owned()}
            else {format!("{addr}  ▾")}
        } else {format!("{}{}", shown_connection.label(), if idle {"  ▾"} else {""})};
        self.title(NET, &net_label);
        self.title(
            CREATE,
            match self.mode {
                Mode::Idle => "Создать комнату",
                Mode::Waiting if !self.invite_ready() => "Связь с сервером…",
                Mode::Waiting if self.copied => "Код скопирован  ✓",
                Mode::Waiting => "Скопировать код",
                Mode::Dialing => "Подключение…",
                Mode::Connected => "Подключено",
            },
        );
        self.title(
            LEAVE,
            if linked {
                "Покинуть комнату"
            } else {
                "Отмена"
            },
        );
        self.title(
            VOICE,
            if voice {
                "Выйти из голоса"
            } else {
                "Войти в голос"
            },
        );
        self.title(
            MIC,
            if mic {
                "Микрофон: вкл."
            } else {
                "Микрофон: выкл."
            },
        );
        self.title(
            GATE,
            if self.room.as_ref().is_none_or(Room::gating) {
                "Пропуск тишины: вкл."
            } else {
                "Пропуск тишины: выкл."
            },
        );
        self.title(GAMING, &format!("Игровой режим: {}", self.gaming.label()));
        self.channel_buttons();
        self.invalidate();
    }
    unsafe fn set_timer(&mut self, ms: u32) {
        if self.timer_ms == ms {
            return;
        }
        if ms == 0 {
            KillTimer(self.w, 1);
        } else {
            SetTimer(self.w, 1, ms, 0);
        }
        self.timer_ms = ms;
    }
    unsafe fn consider_background(&mut self, probe: bool) {
        let minimized = IsIconic(self.w) != 0;
        if !minimized && (probe || self.gaming == Gaming::Off) {
            self.covered = self.gaming != Gaming::Off && fullscreen_elsewhere(self.w);
        }
        let sleep = minimized || (self.gaming != Gaming::Off && self.covered);
        if sleep && !self.deferred {
            self.capture_scroll();
        }
        let restore = self.deferred && !sleep;
        self.deferred = sleep;
        if self.room.is_some() {
            self.set_timer(if sleep || self.gaming == Gaming::On {
                350
            } else {
                120
            });
        } else {
            // No room normally means no timer. If a full-screen peer covered an
            // idle window, watch only until it is uncovered, even without focus.
            self.set_timer(if sleep && !minimized { 1000 } else { 0 });
        }
        if restore {
            self.position();
            self.sync_log();
            self.refresh();
        }
    }
    unsafe fn start(&mut self, r: Room, mode: Mode) {
        self.room = Some(r);
        self.mode = mode;
        self.relay_ready = false;
        self.stats = (0, 0);
        self.channels = Default::default();
        self.channel = 0;
        self.remote_voice = false;
        // Keep a guest's code in the hidden password edit until successful
        // authentication so a transient connection error can be retried.
        if mode != Mode::Dialing {
            self.title(CODE, "");
        }
        self.title(INPUT, "");
        self.sync_log();
        self.copied = false;
        self.set_timer(120);
        self.position();
        self.refresh();
        if mode == Mode::Waiting {
            SetFocus(self.child(if self.invite_ready() {CREATE} else {LEAVE}));
        }
    }
    unsafe fn finish(&mut self, msg: &str) {
        if self.hotkey {
            UnregisterHotKey(self.w, 1);
            self.hotkey = false;
        }
        self.room.take();
        self.set_timer(if self.deferred && IsIconic(self.w) == 0 {
            1000
        } else {
            0
        });
        self.invite.clear();
        self.mode = Mode::Idle;
        self.active_connection = None;
        self.relay_ready = false;
        self.remote_voice = false;
        self.title(INPUT, "");
        self.line("Такт", msg);
        if !self.deferred {
            self.position();
            self.refresh();
            if GetForegroundWindow() == self.w {
                SetFocus(self.child(CREATE));
            }
        }
    }
    unsafe fn tick(&mut self) {
        let sample = self.last_update.elapsed() >= Duration::from_secs(1);
        if sample {
            self.last_update = Instant::now();
        }
        self.consider_background(sample);
        // Drain a bounded batch, so a busy peer cannot monopolise the UI thread.
        for _ in 0..64 {
            let Some(event) = self.room.as_ref().and_then(|r| r.events.try_recv().ok()) else {
                break;
            };
            match event {
                Event::RelayReady => {
                    if self.mode == Mode::Waiting && self.active_connection == Some(Connection::Internet) {
                        self.relay_ready = true;
                        self.refresh();
                        if !self.deferred && GetForegroundWindow()==self.w {
                            SetFocus(self.child(CREATE));
                        }
                    }
                }
                Event::Connected => {
                    self.mode = Mode::Connected;
                    self.started = Instant::now();
                    self.invite.clear();
                    self.title(CODE, "");
                    self.hotkey = RegisterHotKey(self.w, 1, 0x4003, 0x4d) != 0;
                    self.line_in(
                        0,
                        "Такт",
                        "Друг в комнате. Для разговора нажмите «Войти в голос».",
                    );
                    if !self.deferred {
                        self.position();
                        self.refresh();
                        if GetForegroundWindow() == self.w {
                            SetFocus(self.child(INPUT));
                        }
                    }
                }
                Event::Message(s) => self.line_in(0, "Друг", &s),
                Event::ChannelMessage(id, s) => self.line_in(id as usize, "Друг", &s),
                Event::RemoteVoice(on) => {
                    self.remote_voice = on;
                    if !self.deferred {
                        self.invalidate();
                    }
                }
                Event::Info(s) => {
                    self.line("Такт", s);
                    self.refresh();
                }
                Event::Ended(s) => {
                    self.finish(s);
                    return;
                }
            }
        }
        if sample && !self.deferred && self.gaming != Gaming::On {
            if let Some(room) = &self.room {
                self.stats = room.stats();
            }
            let l = self.layout;
            InvalidateRect(self.w, &rect(0, l.footer, l.width, 34), 0);
        }
    }
    unsafe fn select_ip(&mut self) {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        let ips = network::addresses();
        AppendMenuW(menu, if self.hosting == Connection::Internet {8} else {0}, 1,
                    wide("Через интернет (сервер)").as_ptr());
        AppendMenuW(menu, 0x800, 0, null()); // MF_SEPARATOR
        for (i, ip) in ips.iter().enumerate() {
            let name = if ip.is_loopback() {
                "Тест: только этот ПК".into()
            } else {
                format!("Локальная сеть: {ip}")
            };
            AppendMenuW(
                menu,
                if self.hosting == Connection::Local && self.ips[self.ip] == *ip { 8 } else { 0 },
                i + 2,
                wide(&name).as_ptr(),
            );
        }
        let mut pos = Point {
            x: px(self.layout.rail() + 12),
            y: px(self.layout.top + 55),
        };
        ClientToScreen(self.w, &mut pos);
        let item = TrackPopupMenu(menu, 0x102, pos.x, pos.y, 0, self.w, null());
        DestroyMenu(menu);
        if item == 1 {
            self.hosting = Connection::Internet;
            self.refresh();
        } else if item >= 2 && ((item - 2) as usize) < ips.len() {
            self.hosting = Connection::Local;
            self.ip = (item - 2) as usize;
            self.ips = ips;
            self.refresh();
        }
    }
    unsafe fn return_to_accounts(&mut self) {
        // Never leave a hidden legacy microphone/call active while displaying
        // communities. The user explicitly rejoins if they return to legacy.
        if self.room.is_some() { self.finish("Личная комната завершена при переходе к аккаунту."); }
        self.title(HOST_KEY, "");
        ShowWindow(self.w,0);
        if !crate::account_ui::open(self.w) { ShowWindow(self.w,1); }
    }
    unsafe fn command(&mut self, id: i32) {
        if IsWindowEnabled(self.child(id)) == 0 {
            return;
        }
        match id {
            ACCOUNTS => self.return_to_accounts(),
            NET if self.mode == Mode::Idle => self.select_ip(),
            CREATE if self.mode == Mode::Idle => {
                let result = match self.hosting {
                    Connection::Internet => {
                        let address = get(self.child(RELAY_ADDR));
                        if address.trim().is_empty() {
                            self.line("Такт", "Для создания комнаты через интернет нужен адрес запущенного сервера Takt (домен:порт). Если у вас уже есть приглашение друга, просто нажмите «Войти».");
                            SetFocus(self.child(RELAY_ADDR));
                            return;
                        }
                        let key = get(self.child(HOST_KEY));
                        if key.trim().is_empty() {
                            self.line("Такт", "Для создания комнаты нужен ключ организатора сервера (64 шестнадцатеричных символа). Гостям нужен только код приглашения.");
                            SetFocus(self.child(HOST_KEY));
                            return;
                        }
                        if !valid_host_key(&key) {
                            self.line("Такт", "Неверный формат ключа организатора: требуется ровно 64 символа 0–9 или A–F. Проверьте ключ.");
                            SetFocus(self.child(HOST_KEY));
                            return;
                        }
                        Room::host_relay(address.trim(), key.trim())
                    }
                    Connection::Local => Room::host(self.ips[self.ip]),
                };
                match result {
                    Ok((room, code)) => {
                        self.active_connection = Some(self.hosting);
                        self.invite = code;
                        self.start(room, Mode::Waiting);
                    }
                    Err(e) => self.line("Такт", &format!("Не удалось создать комнату: {e}")),
                }
            }
            CREATE if self.invite_ready() => {
                self.copied = copy_invite(self.w, &self.invite);
                if !self.copied {
                    self.line("Такт", "Буфер обмена занят. Попробуйте ещё раз.");
                }
                self.refresh();
            }
            JOIN if self.mode == Mode::Idle => {
                let code = get(self.child(CODE));
                match Room::join(&code) {
                    Ok(room) => {
                        self.active_connection = Some(connection_from_invitation(&code));
                        self.start(room, Mode::Dialing);
                    }
                    Err(e) => {
                        self.line("Такт", &e.to_string());
                        SetFocus(self.child(CODE));
                        SendMessageW(self.child(CODE), 0xb1, 0, -1);
                    }
                }
            }
            LEAVE if self.mode != Mode::Idle => self.finish("Вы вышли из комнаты."),
            SEND if self.mode == Mode::Connected => {
                let s = get(self.child(INPUT));
                let text = s.trim();
                if !text.is_empty() {
                    if self
                        .room
                        .as_ref()
                        .unwrap()
                        .send_channel(self.channel as u8, text.to_owned())
                    {
                        self.title(INPUT, "");
                        self.channels[self.channel].draft.clear();
                        self.line("Вы", text);
                    } else {
                        self.line("Такт", "Отправка задерживается. Попробуйте ещё раз.");
                    }
                }
                SetFocus(self.child(INPUT));
            }
            MIC if self.mode == Mode::Connected => {
                self.room.as_ref().unwrap().toggle_mic();
                self.refresh();
            }
            GATE if self.mode == Mode::Connected => {
                self.room.as_ref().unwrap().toggle_gate();
                self.refresh();
            }
            GENERAL | GAMES if self.mode == Mode::Connected => {
                self.pick_channel(usize::from(id == GAMES))
            }
            VOICE if self.mode == Mode::Connected => {
                let r = self.room.as_ref().unwrap();
                let was = r.voice();
                if r.toggle_voice() == was {
                    self.line(
                        "Такт",
                        "Не удалось изменить состояние голоса. Попробуйте снова.",
                    );
                }
                self.refresh();
            }
            GAMING => {
                self.gaming = self.gaming.next();
                self.consider_background(true);
                self.refresh();
            }
            CLEAR => self.reset_history(),
            _ => {}
        }
    }

    unsafe fn paint(&self, d: H, footer_only: bool) {
        let [small, mid, _body, section, title] = self.fonts;
        let l = self.layout;
        let (cx, cw) = l.center();
        let text = |f, s: &str, x, y, w, h, c, a| label(d, f, s, rect(x, y, w, h), c, a);
        let linked = self.mode == Mode::Connected;
        let voice = self.room.as_ref().is_some_and(Room::voice);
        if !footer_only {
            fill(d, rect(0, 0, l.width, l.height), BASE);
            round(d, rect(13, 10, 35, 34), 10, PINE);
            wave(d, 31, 27, true, MINT);
            text(title, "Такт", 58, 9, 86, 36, WHITE, 0);
            let status = match self.mode {
                Mode::Idle => "Не в комнате",
                Mode::Dialing => "Подключение…",
                Mode::Waiting if !self.invite_ready() => "Подключаем сервер",
                Mode::Waiting => "Ждём друга",
                Mode::Connected if l.right == 0 && self.remote_voice => "Друг в голосе",
                Mode::Connected if l.right == 0 => "Друг в чате",
                Mode::Connected => "Свои · 2 участника",
            };
            text(
                mid,
                status,
                150,
                11,
                l.width - 488,
                32,
                if linked { MINT } else { SUB },
                0,
            );
            fill(d, rect(0, l.top, l.left, l.footer - l.top), PANEL);
            let rail = l.rail();
            let sx = rail + 14;
            let sw = l.left - rail - 28;
            if rail > 0 {
                fill(d, rect(0, l.top, rail, l.footer - l.top), 0x151520);
                round(d, rect(6, l.top + 12, 31, 31), 12, PINE);
                wave(d, 21, l.top + 27, true, MINT);
                fill(d, rect(10, l.top + 52, 23, 1), SOFT);
                round(d, rect(6, l.top + 65, 31, 31), 10, 0x4c426d);
                text(mid, "С", 6, l.top + 65, 31, 31, WHITE, 1);
                round(d, rect(0, l.top + 71, 3, 18), 2, MINT);
            }

            fill(d, rect(0, l.top - 1, l.width, 1), SOFT);
            if linked {
                let sec = (if l.height < 480 { 13 } else { 23 }) + l.banner();
                if l.banner() > 0 {
                    landscape(d, rail, l.top, l.left - rail, l.banner());
                }
                text(
                    small,
                    "ТЕКСТОВЫЕ КАНАЛЫ",
                    sx,
                    l.top + sec - 3,
                    sw,
                    22,
                    SUB,
                    0,
                );
                text(
                    small,
                    "ГОЛОС · ГОСТИНАЯ",
                    sx,
                    l.top + sec + 104,
                    sw,
                    22,
                    SUB,
                    0,
                );
                if l.footer > l.top + sec + 280 {
                    let hot = if self.hotkey {
                        "Ctrl + Alt + M · микрофон"
                    } else {
                        "Голос по желанию"
                    };
                    text(small, hot, sx, l.top + sec + 236, sw, 24, FAINT, 0);
                }
            } else {
                text(small, if self.mode == Mode::Idle {"СОЗДАТЬ КОМНАТУ"} else {"ПОДКЛЮЧЕНИЕ"},
                    sx, l.top+8, sw, 22, SUB, 0);
                if self.mode == Mode::Idle {
                    if self.hosting == Connection::Internet {
                        text(small, "Адрес сервера Takt", sx, l.top+57, sw, 20, SUB, 0);
                        round(d,rect(rail+12,l.top+76,l.left-rail-24,32),6,FIELD);
                        text(small, "Ключ организатора", sx, l.top+108, sw, 20, SUB, 0);
                        round(d,rect(rail+12,l.top+126,l.left-rail-24,32),6,FIELD);
                    } else {
                        text(small, "Одна сеть или VPN", sx, l.top+65, sw, 24, SUB, 0);
                    }
                    text(small, "ВХОД ПО КОДУ ДРУГА", sx, l.top+203, sw, 20, SUB, 0);
                    round(d,rect(rail+12,l.top+224,l.left-rail-24,32),6,FIELD);
                } else {
                    text(small, if self.mode == Mode::Waiting && self.invite_ready() {"Поделитесь кодом лично"}
                        else if self.mode == Mode::Waiting {"Подключаем сервер…"} else {"Проверяем приглашение"},
                         sx, l.top+82, sw, 30, SUB, 0);
                }
            }
            let channel = if linked {
                format!("# {}", CHANNEL_NAMES[self.channel])
            } else {
                "Личная комната".into()
            };
            text(section, &channel, cx, l.top + 10, cw - 91, 32, WHITE, 0);
            fill(d, rect(cx, l.top + 50, cw, 1), SOFT);
            if self.selected().history.is_empty() {
                let middle = (l.top + l.footer) / 2 - 32;
                wave(d, cx + cw / 2, middle - 22, true, MINT);
                let (head, hint) = match self.mode {
                    Mode::Idle => (
                        "Комната для двоих",
                        "Создайте комнату или войдите по коду друга.",
                    ),
                    Mode::Waiting if !self.invite_ready() =>
                        ("Подключаем сервер", "Подождите подтверждения сервера."),
                    Mode::Waiting if self.active_connection == Some(Connection::Internet) =>
                        ("Комната через интернет", "Скопируйте приглашение, отправьте его другу лично."),
                    Mode::Waiting => ("Ждём друга", "Передайте код другу в личном сообщении."),
                    Mode::Dialing => ("Подключаемся", "Проверяем сеть и приглашение."),
                    Mode::Connected => ("Пока тихо", "Напишите первое сообщение в этом канале."),
                };
                text(section, head, cx, middle, cw, 28, WHITE, 1);
                text(small, hint, cx, middle + 31, cw, 24, SUB, 1);
            }
            round(
                d,
                rect(cx, l.footer - 51, if linked { cw - 107 } else { cw }, 39),
                8,
                FIELD,
            );
            if !linked {
                text(
                    small,
                    "Чат откроется после подключения",
                    cx + 10,
                    l.footer - 50,
                    cw - 20,
                    37,
                    FAINT,
                    0,
                );
            }
            if l.right > 0 {
                let rx = l.width - l.right;
                fill(d, rect(rx, l.top, l.right, l.footer - l.top), PANEL);
                text(
                    small,
                    if linked {
                        "В КОМНАТЕ — 2"
                    } else {
                        "НА ЭТОМ ПК"
                    },
                    rx + 14,
                    l.top + 11,
                    l.right - 28,
                    27,
                    SUB,
                    0,
                );
                for (row, name, detail, on) in [
                    (
                        0,
                        "Вы",
                        if voice {
                            "В голосе"
                        } else if linked {
                            "В чате"
                        } else {
                            "На этом ПК"
                        },
                        true,
                    ),
                    (
                        1,
                        "Друг",
                        if self.remote_voice {
                            "В голосе"
                        } else {
                            "В чате"
                        },
                        linked,
                    ),
                ] {
                    if !on {
                        continue;
                    }
                    let y = l.top + 54 + row * 60;
                    round(
                        d,
                        rect(rx + 14, y + 5, 30, 30),
                        15,
                        if row == 0 { PINE } else { SOFT },
                    );
                    text(
                        mid,
                        if row == 0 { "Я" } else { "Д" },
                        rx + 14,
                        y + 5,
                        30,
                        30,
                        if row == 0 { MINT } else { PEACH },
                        1,
                    );
                    text(mid, name, rx + 52, y, l.right - 60, 21, WHITE, 0);
                    text(small, detail, rx + 52, y + 20, l.right - 60, 19, SUB, 0);
                }
                if l.height > 460 {
                    text(
                        small,
                        "Показ экрана: позже",
                        rx + 14,
                        l.footer - 39,
                        l.right - 20,
                        28,
                        FAINT,
                        0,
                    );
                }
            }
        }
        fill(d, rect(0, l.footer, l.width, 34), BASE);
        fill(d, rect(0, l.footer, l.width, 1), SOFT);
        if self.gaming == Gaming::On {
            text(
                small,
                "Игровой режим · счётчики приостановлены",
                14,
                l.footer + 2,
                l.width - 28,
                30,
                SUB,
                0,
            );
        } else {
            text(
                small,
                &format!(
                    "ОЗУ  {:.1} МиБ    ·    ↑ {}    ↓ {}",
                    memory() as f64 / 1048576.,
                    units(self.stats.0),
                    units(self.stats.1)
                ),
                14,
                l.footer + 2,
                l.width - 160,
                30,
                SUB,
                0,
            );
            let sec = self.started.elapsed().as_secs();
            let info = if linked {
                match self.active_connection {
                    Some(Connection::Internet) => format!("Интернет  {}:{:02}", sec / 60, sec % 60),
                    _ => format!("Локально  {}:{:02}", sec / 60, sec % 60),
                }
            } else {"Нет соединения".into()};
            text(
                small,
                &info,
                l.width - 135,
                l.footer + 2,
                121,
                30,
                if linked { MINT } else { FAINT },
                2,
            );
        }
    }
}
fn units(b: u64) -> String {
    if b < 1000 {
        format!("{b} Б")
    } else if b < 1000000 {
        format!("{:.1} кБ", b as f64 / 1000.)
    } else {
        format!("{:.2} МБ", b as f64 / 1000000.)
    }
}
// Compare the foreground window only with our own monitor; a game on a second
// screen must not put a visible chat pane on this screen to sleep.
unsafe fn fullscreen_elsewhere(w: H) -> bool {
    let fg = GetForegroundWindow();
    if fg == 0 || fg == w || fg == GetShellWindow() {
        return false;
    }
    let monitor = MonitorFromWindow(w, 2);
    if MonitorFromWindow(fg, 2) != monitor {
        return false;
    }
    let mut cn = [0u16; 32];
    let n = GetClassNameW(fg, cn.as_mut_ptr(), cn.len() as i32);
    let class = &cn[..n.max(0) as usize];
    if ["WorkerW", "Progman", "Shell_TrayWnd"]
        .iter()
        .any(|s| class.iter().copied().eq(s.encode_utf16()))
    {
        return false;
    }
    let mut info = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        ..Default::default()
    };
    let mut r = Rect::default();
    if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(fg, &mut r) == 0 {
        return false;
    }
    let m = info.monitor;
    r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}
unsafe extern "system" fn proc(w: H, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        2 => {
            PostQuitMessage(0);
            return 0;
        }
        0x14 => return 1,
        0x133 | 0x138 => {
            let c = if lp as H == GetDlgItem(w, LOG) {
                BASE
            } else {
                FIELD
            };
            SetTextColor(wp, rgb(WHITE));
            SetBkColor(wp, rgb(c));
            SetDCBrushColor(wp, rgb(c));
            return GetStockObject(18) as isize;
        }
        0x2b if lp != 0 => {
            button(&*(lp as *const Draw));
            return 1;
        }
        0x10 => { // closing advanced legacy utility returns to account primary
            APP.with(|a| if let Ok(mut slot)=a.try_borrow_mut() {if let Some(app)=slot.as_mut() {
                app.return_to_accounts();
            }});
            return 0;
        }
        0x24 if lp != 0 => {
            let info = &mut *(lp as *mut MinMaxInfo);
            let mut r = rect(0, 0, 555, 392);
            AdjustWindowRect(&mut r, STYLE, 0);
            info.min_track = Point {
                x: r.right - r.left,
                y: r.bottom - r.top,
            };
            return 0;
        }
        5 | 6 => {
            APP.with(|s| {
                if let Ok(mut slot) = s.try_borrow_mut() {
                    if let Some(a) = slot.as_mut() {
                        a.consider_background(true);
                        if msg == 5 && !a.deferred {
                            a.resize();
                        }
                    }
                }
            });
        }
        0x111 | 0x113 | 0x312 => {
            APP.with(|a| {
                if let Ok(mut slot) = a.try_borrow_mut() {
                    if let Some(app) = slot.as_mut() {
                        match msg {
                            0x113 => app.tick(),
                            0x312 if wp == 1 => app.command(MIC),
                            0x111 if wp >> 16 == 0 => app.command(wp as i32),
                            _ => {}
                        }
                    }
                }
            });
            return 0;
        }
        15 => {
            let mut ps: Paint = zeroed();
            let dc = BeginPaint(w, &mut ps);
            APP.with(|a| {
                if let Ok(slot) = a.try_borrow() {
                    if let Some(app) = slot.as_ref() {
                        if !app.deferred {
                            // Paint only the invalid region; child controls clip it and
                            // no monitor-sized offscreen bitmap is kept or allocated.
                            app.paint(dc, ps.area.top >= px(app.layout.footer));
                        }
                    }
                }
            });
            EndPaint(w, &ps);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(w, msg, wp, lp)
}
unsafe fn create() -> H {
    SetProcessDPIAware();
    DPI.get_or_init(|| (GetDpiForSystem() as i32).max(96));
    let inst = GetModuleHandleW(null());
    let name = wide("TaktPrivateChat02");
    let class = Class {
        style: 3,
        proc,
        cls: 0,
        win: 0,
        instance: inst,
        icon: app_icon(inst),
        cursor: LoadCursorW(0, 32512),
        brush: 0,
        menu: null(),
        name: name.as_ptr(),
    };
    RegisterClassW(&class);
    let style = STYLE;
    let mut r = rect(0, 0, W, HGT);
    AdjustWindowRect(&mut r, style, 0);
    let mut work = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        ..Default::default()
    };
    let area = if GetMonitorInfoW(MonitorFromWindow(0, 1), &mut work) != 0 {
        work.work
    } else {
        Rect {
            left: 0,
            top: 0,
            right: GetSystemMetrics(0),
            bottom: GetSystemMetrics(1),
        }
    };
    let (width, height) = (
        (r.right - r.left).min(area.right - area.left),
        (r.bottom - r.top).min(area.bottom - area.top),
    );
    let w = CreateWindowExW(
        0,
        name.as_ptr(),
        wide("Такт · Личная комната (дополнительно)").as_ptr(),
        style,
        area.left + (area.right - area.left - width) / 2,
        area.top + (area.bottom - area.top - height) / 2,
        width,
        height,
        0,
        0,
        inst,
        0,
    );
    if w == 0 {
        return 0;
    }
    dark_bar(w);
    let mut a = App::new(w);
    a.resize();
    a.refresh();
    APP.with(|state| *state.borrow_mut() = Some(a));
    w
}
pub fn run() {
    unsafe {
        let w = create();
        if w == 0 {
            MessageBoxW(
                0,
                wide("Не удалось открыть окно. Требуется Windows 10 или 11 x64.").as_ptr(),
                wide("Такт").as_ptr(),
                16,
            );
            return;
        }
        // Account/community login is the actual startup screen. The legacy
        // room exists hidden only as an explicit advanced utility.
        if !crate::account_ui::open(w) {
            MessageBoxW(0,wide("Не удалось открыть окно аккаунта Takt.").as_ptr(),wide("Takt").as_ptr(),16);
            return;
        }
        let mut m: Msg = zeroed();
        while GetMessageW(&mut m, 0, 0, 0) > 0 {
            // The native account window has its own tab order; do not route
            // its keyboard input to the private-room controls.
            if crate::account_ui::owns_message(m.hwnd) {
                if !crate::account_ui::dialog_message(&mut m) {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                continue;
            }
            if m.id == 0x100 {
                let focus = GetFocus();
                if m.w == 9 {
                    SetFocus(GetNextDlgTabItem(w, focus, (GetKeyState(16) < 0) as i32));
                    continue;
                }
                if m.w == 13 {
                    let id = if focus == GetDlgItem(w, INPUT) {
                        SEND
                    } else if focus == GetDlgItem(w, CODE) {
                        JOIN
                    } else if focus == GetDlgItem(w, RELAY_ADDR) || focus == GetDlgItem(w, HOST_KEY) {
                        CREATE
                    } else {
                        0
                    };
                    if id != 0 {
                        SendMessageW(w, 0x111, id as usize, 0);
                    } else if focus != w && focus != GetDlgItem(w, LOG) {
                        SendMessageW(focus, 0xf5, 0, 0);
                    }
                    continue;
                }
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        APP.with(|a| a.borrow_mut().take());
    }
}
#[cfg(test)]
#[path = "ui_tests.rs"]
mod tests;

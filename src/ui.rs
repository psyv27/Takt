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
const W: i32 = 810;
const HGT: i32 = 562;
const BASE: u32 = 0x111720;
const PANEL: u32 = 0x19222f;
const FIELD: u32 = 0x101822;
const SOFT: u32 = 0x263447;
const WHITE: u32 = 0xeff4fa;
const SUB: u32 = 0xa7b8cc;
const FAINT: u32 = 0x798fa6;
const MINT: u32 = 0x6ee5c8;
const INK: u32 = 0x0a312c;
const PINE: u32 = 0x183e3e;
const PEACH: u32 = 0xffab99;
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
const SCREEN: i32 = 20;
const CLEAR: i32 = 21;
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
unsafe fn app_icon(inst: H) -> H {
    let mask = [0u8; 128];
    let mut colors = [0u32; 1024];
    for y in 0..32 {
        for x in 0..32 {
            let mut c = 0xff183e3e;
            for (i, h) in [8, 16, 24, 14, 6].iter().enumerate() {
                if x >= 5 + i * 5 && x < 8 + i * 5 && y >= 16 - h / 2 && y < 16 + h / 2 {
                    c = 0xff6ee5c8;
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
    let active = matches!(id, CREATE | SEND | JOIN) || id == MIC && text.starts_with("Выключить");
    let (bg, fg) = if !enabled {
        (0x223041, FAINT)
    } else if i.state & 1 != 0 {
        (PINE, MINT)
    } else if active {
        (MINT, INK)
    } else if id == LEAVE {
        (0x432f38, PEACH)
    } else if id == GATE && text.ends_with("вкл.") {
        (PINE, MINT)
    } else if id == CLEAR {
        (PANEL, SUB)
    } else {
        (SOFT, WHITE)
    };
    fill(d, i.rect, if id == SCREEN { BASE } else { PANEL });
    round(d, i.rect, 8, bg);
    let f = SendMessageW(i.hwnd, 0x31, 0, 0) as H;
    label(d, f, &text, i.rect, fg, 1);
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
struct App {
    w: H,
    fonts: [H; 5],
    mode: Mode,
    room: Option<Room>,
    ips: Vec<Ipv4Addr>,
    ip: usize,
    invite: String,
    history: String,
    hotkey: bool,
    started: Instant,
    last_update: Instant,
    stats: (u64, u64),
    copied: bool,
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
            INPUT => ("EDIT", 0x80),
            CODE => ("EDIT", 0x80 | 0x20),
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
        if id == INPUT || id == CODE {
            SendMessageW(c, 0xc5, if id == CODE { 160 } else { 500 }, 0);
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
                font(25, 700),
            ],
            mode: Mode::Idle,
            room: None,
            ips: network::addresses(),
            ip: 0,
            invite: String::new(),
            history: String::new(),
            hotkey: false,
            started: Instant::now(),
            last_update: Instant::now(),
            stats: (0, 0),
            copied: false,
        };
        a.control(SCREEN, "Экран и управление   ↗", rect(568, 18, 218, 40), 1);
        a.control(NET, "", rect(44, 148, 228, 34), 1);
        a.control(CREATE, "Создать комнату", rect(44, 192, 228, 40), 1);
        a.control(CODE, "", rect(54, 285, 122, 22), 2);
        a.control(JOIN, "Войти", rect(196, 276, 76, 38), 1);
        a.control(LEAVE, "Выйти", rect(44, 276, 228, 38), 1);
        a.control(MIC, "Включить микрофон", rect(44, 398, 228, 40), 1);
        a.control(GATE, "Пропуск тишины   ·   вкл.", rect(44, 448, 228, 34), 1);
        a.control(CLEAR, "Очистить", rect(668, 109, 98, 32), 0);
        a.control(LOG, "", rect(330, 167, 436, 250), 2);
        a.control(INPUT, "", rect(340, 450, 290, 23), 2);
        a.control(SEND, "Отправить", rect(654, 440, 112, 42), 1);
        a
    }
    unsafe fn reset_history(&mut self) {
        self.history.clear();
        self.title(LOG, "");
        self.show(LOG, false);
        self.show(CLEAR, false);
        self.invalidate();
    }
    unsafe fn line(&mut self, who: &str, text: &str) {
        if self.history.len() > 24000 {
            let start = self
                .history
                .char_indices()
                .find(|(i, c)| *i >= 8000 && *c == '\n')
                .map(|v| v.0 + 1)
                .unwrap_or(self.history.len());
            self.history.drain(..start);
        }
        self.history.push_str(&format!("{who}    {text}\r\n\r\n"));
        self.title(LOG, &self.history);
        self.show(LOG, true);
        self.show(CLEAR, true);
        let log = self.child(LOG);
        SendMessageW(log, 0xb1, 0x7fffffff, 0x7fffffff);
        SendMessageW(log, 0xb7, 0, 0);
        self.invalidate();
    }
    unsafe fn refresh(&mut self) {
        let idle = self.mode == Mode::Idle;
        let linked = self.mode == Mode::Connected;
        for id in [NET, CREATE, MIC, GATE, SCREEN, SEND] {
            self.show(id, true);
        }
        for id in [JOIN, CODE] {
            self.show(id, idle);
        }
        self.show(LEAVE, !idle);
        self.show(INPUT, linked);
        self.show(LOG, !self.history.is_empty());
        self.show(CLEAR, !self.history.is_empty());
        self.enable(NET, idle);
        self.enable(CREATE, idle || self.mode == Mode::Waiting);
        for id in [MIC, GATE, SEND] {
            self.enable(id, linked);
        }
        let addr = self.ips[self.ip];
        self.title(
            NET,
            &if addr.is_loopback() {
                "Только этот ПК     ▾".to_owned()
            } else {
                format!("{addr}      ▾")
            },
        );
        self.title(
            CREATE,
            match self.mode {
                Mode::Idle => "Создать комнату",
                Mode::Waiting if self.copied => "Код скопирован  ✓",
                Mode::Waiting => "Скопировать код",
                Mode::Dialing => "Подключение…",
                Mode::Connected => "Подключено  ·  2 из 2",
            },
        );
        self.title(
            LEAVE,
            if linked {
                "Завершить звонок"
            } else {
                "Отмена"
            },
        );
        let enabled = self.room.as_ref().is_some_and(Room::mic);
        self.title(
            MIC,
            if enabled {
                "Выключить микрофон"
            } else {
                "Включить микрофон"
            },
        );
        self.title(
            GATE,
            if self.room.as_ref().is_none_or(Room::gating) {
                "Пропуск тишины   ·   вкл."
            } else {
                "Пропуск тишины   ·   выкл."
            },
        );
        self.invalidate();
    }
    unsafe fn start(&mut self, r: Room, mode: Mode) {
        self.room = Some(r);
        self.mode = mode;
        self.stats = (0, 0);
        self.reset_history();
        self.title(CODE, "");
        self.title(INPUT, "");
        self.copied = false;
        SetTimer(self.w, 1, 150, 0);
        self.refresh();
        if mode == Mode::Waiting {
            SetFocus(self.child(CREATE));
        }
    }
    unsafe fn finish(&mut self, msg: &str) {
        if self.hotkey {
            UnregisterHotKey(self.w, 1);
            self.hotkey = false;
        }
        KillTimer(self.w, 1);
        self.room.take();
        self.invite.clear();
        self.mode = Mode::Idle;
        self.title(INPUT, "");
        self.line("Такт", msg);
        self.refresh();
        SetFocus(self.child(CREATE));
    }
    unsafe fn tick(&mut self) {
        while let Some(event) = self.room.as_ref().and_then(|r| r.events.try_recv().ok()) {
            match event {
                Event::Connected => {
                    self.mode = Mode::Connected;
                    self.started = Instant::now();
                    self.invite.clear();
                    self.hotkey = RegisterHotKey(self.w, 1, 0x4003, 0x4d) != 0;
                    self.line("Такт", "Вы вдвоём. Микрофон выключен.");
                    self.refresh();
                    SetFocus(self.child(INPUT));
                }
                Event::Message(s) => self.line("Друг", &s),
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
        if self.last_update.elapsed() >= Duration::from_secs(1) {
            self.last_update = Instant::now();
            if let Some(room) = &self.room {
                self.stats = room.stats();
            }
            if IsIconic(self.w) == 0 {
                InvalidateRect(self.w, &rect(0, 508, W, 54), 0);
            }
        }
    }
    unsafe fn select_ip(&mut self) {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        let ips = network::addresses();
        for (i, ip) in ips.iter().enumerate() {
            let name = if ip.is_loopback() {
                "Только этот ПК".into()
            } else {
                ip.to_string()
            };
            AppendMenuW(
                menu,
                if self.ips[self.ip] == *ip { 8 } else { 0 },
                i + 1,
                wide(&name).as_ptr(),
            );
        }
        let mut pos = Point {
            x: px(44),
            y: px(182),
        };
        ClientToScreen(self.w, &mut pos);
        let item = TrackPopupMenu(menu, 0x102, pos.x, pos.y, 0, self.w, null());
        DestroyMenu(menu);
        if item > 0 && item as usize <= ips.len() {
            self.ip = (item - 1) as usize;
            self.ips = ips;
            self.refresh();
        }
    }
    unsafe fn command(&mut self, id: i32) {
        if IsWindowEnabled(self.child(id)) == 0 {
            return;
        }
        match id {
            NET if self.mode == Mode::Idle => self.select_ip(),
            CREATE if self.mode == Mode::Idle => match Room::host(self.ips[self.ip]) {
                Ok((room, code)) => {
                    self.invite = code;
                    self.start(room, Mode::Waiting);
                }
                Err(_) => self.line(
                    "Такт",
                    "Не удалось открыть комнату. Выберите другой адрес сети.",
                ),
            },
            CREATE if self.mode == Mode::Waiting => {
                self.copied = copy_invite(self.w, &self.invite);
                if !self.copied {
                    self.line("Такт", "Буфер обмена занят. Попробуйте ещё раз.");
                }
                self.refresh();
            }
            JOIN if self.mode == Mode::Idle => {
                let code = get(self.child(CODE));
                match Room::join(&code) {
                    Ok(room) => self.start(room, Mode::Dialing),
                    Err(_) => {
                        self.line("Такт", "Вставьте полное приглашение из приложения друга.");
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
                    if self.room.as_ref().unwrap().send(text.to_owned()) {
                        self.title(INPUT, "");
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
            CLEAR => self.reset_history(),
            _ => {}
        }
    }

    unsafe fn paint(&self, d: H, footer: bool) {
        let [small, mid, body, section, title] = self.fonts;
        let text = |f, s: &str, x, y, w, h, c, a| label(d, f, s, rect(x, y, w, h), c, a);
        if !footer {
            fill(d, rect(0, 0, W, HGT), BASE);
            round(d, rect(24, 18, 42, 42), 12, PINE);
            wave(d, 45, 39, true, MINT);
            text(title, "Такт", 78, 16, 78, 44, WHITE, 0);
            let (status, lit) = match self.mode {
                Mode::Idle => ("Нет соединения", false),
                Mode::Waiting => ("Ждём друга", true),
                Mode::Dialing => ("Звоним…", true),
                Mode::Connected if self.room.as_ref().is_some_and(Room::mic) => {
                    ("На связи  ·  Микрофон включён", true)
                }
                Mode::Connected => ("На связи  ·  Микрофон выключен", true),
            };
            round(d, rect(164, 35, 8, 8), 4, if lit { MINT } else { FAINT });
            text(
                mid,
                status,
                182,
                21,
                260,
                34,
                if lit { MINT } else { SUB },
                0,
            );
            fill(d, rect(24, 76, 762, 1), SOFT);
            for (x, y, w, h) in [(24, 96, 268, 238), (24, 348, 268, 152), (308, 96, 478, 404)] {
                round(d, rect(x, y, w, h), 14, PANEL);
            }
            text(section, "Комната", 44, 107, 122, 32, WHITE, 0);
            text(small, "Сеть  ·  IPv4", 155, 111, 117, 26, SUB, 2);
            if self.mode == Mode::Idle {
                text(small, "Или вставьте код друга", 44, 240, 226, 28, SUB, 0);
                round(d, rect(44, 276, 142, 38), 7, FIELD);
            } else {
                let msg = match self.mode {
                    Mode::Waiting => "Код действует 5 минут",
                    Mode::Dialing => "Проверяем приглашение",
                    _ => "Личная комната",
                };
                text(small, msg, 44, 240, 228, 28, SUB, 1);
            }
            text(section, "Голос", 44, 360, 98, 30, WHITE, 0);
            let hot = if self.hotkey {
                "Ctrl + Alt + M"
            } else if self.mode == Mode::Connected {
                "GSM  ·  13 кбит/с"
            } else {
                "Микрофон выкл."
            };
            text(small, hot, 135, 361, 137, 30, SUB, 2);
            text(section, "Чат", 330, 109, 120, 32, WHITE, 0);
            fill(d, rect(328, 151, 438, 1), SOFT);
            if self.history.is_empty() {
                wave(
                    d,
                    547,
                    238,
                    false,
                    if self.mode == Mode::Idle {
                        0x427572
                    } else {
                        MINT
                    },
                );
                let (headline, first, second) = match self.mode {
                    Mode::Idle => (
                        "Разговор на двоих",
                        "Подключитесь к одной сети Wi-Fi или VPN.",
                        "Создайте комнату или введите код друга.",
                    ),
                    Mode::Waiting if self.ips[self.ip].is_loopback() => (
                        "Тест на одном компьютере",
                        "Откройте второе окно Такта на этом ПК.",
                        "Скопируйте код и вставьте его во второе окно.",
                    ),
                    Mode::Waiting => (
                        "Пригласите друга",
                        "Скопируйте код и отправьте его лично другу.",
                        "Кто получит код, тот сможет войти.",
                    ),
                    Mode::Dialing => (
                        "Подключаемся",
                        "Оба устройства должны быть в одной сети.",
                        "Проверьте, что комната ещё открыта.",
                    ),
                    Mode::Connected => (
                        "Вы на связи",
                        "Сообщения хранятся только в этом окне.",
                        "Для отправки нажмите Enter.",
                    ),
                };
                text(section, headline, 322, 281, 450, 30, WHITE, 1);
                text(body, first, 322, 317, 450, 25, SUB, 1);
                text(body, second, 322, 342, 450, 25, SUB, 1);
            }
            round(d, rect(328, 440, 314, 42), 8, FIELD);
            if self.mode != Mode::Connected {
                text(
                    mid,
                    "Чат откроется после входа",
                    341,
                    444,
                    290,
                    34,
                    FAINT,
                    0,
                );
            }
        }
        fill(d, rect(0, 508, W, 54), BASE);
        let mb = memory() as f64 / 1048576.0;
        text(
            small,
            &format!("Память   {mb:.1} МиБ"),
            26,
            513,
            162,
            31,
            SUB,
            0,
        );
        let net = format!("↑  {}     ↓  {}", units(self.stats.0), units(self.stats.1));
        text(small, &net, 192, 513, 237, 31, SUB, 0);
        let tag = if self.mode == Mode::Connected {
            let sec = self.started.elapsed().as_secs();
            format!(
                "{}:{:02}     ·     GSM  13 кбит/с     ·     AES-256-GCM",
                sec / 60,
                sec % 60
            )
        } else {
            "Голос и чат  ·  Прямое соединение".to_owned()
        };
        text(
            small,
            &tag,
            419,
            513,
            365,
            31,
            if self.mode == Mode::Connected {
                MINT
            } else {
                SUB
            },
            2,
        );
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
unsafe fn screen(w: H) {
    let info="Откроется отдельная программа «Быстрая поддержка» Windows.\n\n1. Помощник выбирает «Помочь кому-нибудь» и сообщает другу шестизначный код.\n\n2. Друг вводит код и разрешает показ экрана. Для управления мышью и клавиатурой потребуется ещё одно разрешение.\n\n3. По окончании нажмите «Выйти» в «Быстрой поддержке». Закрытие Такта не прерывает этот сеанс.\n\nДавайте доступ только знакомому человеку. Открыть программу?";
    if MessageBoxW(
        w,
        wide(info).as_ptr(),
        wide("Экран и управление").as_ptr(),
        0x141,
    ) != 1
    {
        return;
    }
    let rc = ShellExecuteW(
        w,
        wide("open").as_ptr(),
        wide("ms-quick-assist:").as_ptr(),
        null(),
        null(),
        1,
    );
    if rc <= 32 {
        MessageBoxW(w,wide("Нажмите Ctrl + Win + Q. Если приложение отсутствует, установите «Быструю поддержку» из Microsoft Store.").as_ptr(),wide("Быстрая поддержка").as_ptr(),0x40);
    }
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
                PANEL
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
        0x111 if wp >> 16 == 0 && wp as i32 == SCREEN => {
            screen(w);
            return 0;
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
                        if ps.area.top >= px(508) {
                            app.paint(dc, true);
                        } else {
                            let mem = CreateCompatibleDC(dc);
                            let bm = CreateCompatibleBitmap(dc, px(W), px(HGT));
                            if bm != 0 && mem != 0 {
                                let old = SelectObject(mem, bm);
                                app.paint(mem, false);
                                BitBlt(dc, 0, 0, px(W), px(HGT), mem, 0, 0, 0x00cc0020);
                                SelectObject(mem, old);
                            } else {
                                app.paint(dc, false);
                            }
                            DeleteObject(bm);
                            DeleteDC(mem);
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
    let name = wide("TaktPrivateChat01");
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
    let style = 0x02ca0000; // WS_CLIPCHILDREN | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
    let mut r = rect(0, 0, W, HGT);
    AdjustWindowRect(&mut r, style, 0);
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    let w = CreateWindowExW(
        0,
        name.as_ptr(),
        wide("Такт  ·  Голос и чат").as_ptr(),
        style,
        ((GetSystemMetrics(0) - width) / 2).max(0),
        ((GetSystemMetrics(1) - height) / 2).max(0),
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
        ShowWindow(w, 1);
        SetFocus(GetDlgItem(w, CREATE));
        let mut m: Msg = zeroed();
        while GetMessageW(&mut m, 0, 0, 0) > 0 {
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

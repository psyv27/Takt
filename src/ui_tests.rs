//! Exercise only the app's own hidden window, using the loopback interface.
//! Set TAKT_TEST_RENDER to a directory for optional offscreen layout checks.
use super::*;
use std::{io::Write, thread};
#[link(name = "user32")]
extern "system" {
    fn DestroyWindow(w: H) -> i32;
    fn GetDC(w: H) -> H;
    fn ReleaseDC(w: H, d: H) -> i32;
    fn MapWindowPoints(from: H, to: H, rect: *mut Rect, n: u32) -> i32;
    fn GetWindowLongW(w: H, index: i32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn SetViewportOrgEx(d: H, x: i32, y: i32, previous: usize) -> i32;
    fn SaveDC(d: H) -> i32;
    fn RestoreDC(d: H, saved: i32) -> i32;
    fn GetDIBits(d: H, b: H, start: u32, n: u32, bytes: *mut u8, info: *mut u32, usage: u32)
        -> i32;
}
unsafe fn render(name: &str) {
    let Ok(dir) = std::env::var("TAKT_TEST_RENDER") else {
        return;
    };
    APP.with(|a| {
        let slot = a.borrow();
        let app = slot.as_ref().unwrap();
        let (x, y) = (px(app.layout.width), px(app.layout.height));
        let dc = GetDC(app.w);
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, x, y);
        let old = SelectObject(mem, bmp);
        app.paint(mem, false);
        for id in NET..=ACCOUNTS {
            let ctrl = app.child(id);
            if GetWindowLongW(ctrl, -16) & 0x10000000 == 0 {
                continue;
            }
            let mut rc: Rect = zeroed();
            GetWindowRect(ctrl, &mut rc);
            MapWindowPoints(0, app.w, &mut rc, 2);
            let saved = SaveDC(mem);
            SetViewportOrgEx(mem, rc.left, rc.top, 0);
            SendMessageW(ctrl, 0x318, mem, 4 | 8);
            RestoreDC(mem, saved);
        }
        SetViewportOrgEx(mem, 0, 0, 0);
        SelectObject(mem, old);
        let size = (4 * x * y) as usize;
        let mut info = [
            40,
            x as u32,
            y as u32,
            0x00200001,
            0,
            size as u32,
            0,
            0,
            0,
            0,
        ];
        let mut bytes = vec![0; size];
        assert_ne!(
            GetDIBits(
                mem,
                bmp,
                0,
                y as u32,
                bytes.as_mut_ptr(),
                info.as_mut_ptr(),
                0
            ),
            0
        );
        let path = std::path::Path::new(&dir).join(format!("{name}.bmp"));
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(b"BM").unwrap();
        for v in [54 + size as u32, 0, 54].into_iter().chain(info) {
            f.write_all(&v.to_le_bytes()).unwrap();
        }
        f.write_all(&bytes).unwrap();
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(app.w, dc);
    });
}
unsafe fn wait(w: H, check: impl Fn(&App) -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        SendMessageW(w, 0x113, 1, 0);
        if APP.with(|a| check(a.borrow().as_ref().unwrap())) {
            return;
        }
        assert!(Instant::now() < until, "UI event timeout");
        thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn room_lifecycle() {
    unsafe {
        let w = create();
        assert_ne!(w, 0, "{}", std::io::Error::last_os_error());
        let action = |i: i32| {
            SendMessageW(w, 0x111, i as usize, 0);
        };
        render("start");
        APP.with(|a| {
            let mut state = a.borrow_mut();
            let app = state.as_mut().unwrap();
            assert_eq!(app.hosting, Connection::Internet);
            app.mode=Mode::Waiting;
            app.active_connection=Some(Connection::Internet);
            app.invite="test fixture".into();
            app.refresh();
            assert!(!app.invite_ready());
            assert_eq!(IsWindowEnabled(app.child(CREATE)),0);
            app.relay_ready=true;
            app.refresh();
            assert!(app.invite_ready());
            assert_ne!(IsWindowEnabled(app.child(CREATE)),0);
            app.mode=Mode::Idle;
            app.active_connection=None;
            app.invite.clear();
            app.relay_ready=false;
            app.refresh();
            assert_ne!(IsWindowEnabled(app.child(RELAY_ADDR)),0);
            // No public default is invented: an empty host setting yields
            // actionable feedback and doesn't try to connect or fall back to LAN.
            app.title(RELAY_ADDR, "");
            app.command(CREATE);
            assert!(app.room.is_none() && app.mode == Mode::Idle);
            assert!(app.channels[0].history.contains("нужен адрес"));
            // No key or a malformed key must never start a public host session.
            // Synthetic placeholders only; never read/debug a real user's secret.
            app.title(RELAY_ADDR, "example.test:4100");
            app.title(HOST_KEY, "");
            app.command(CREATE);
            assert!(app.room.is_none() && app.mode == Mode::Idle);
            assert!(app.channels[0].history.contains("нужен ключ организатора"));
            app.title(HOST_KEY, "invalid-key-fixture");
            app.command(CREATE);
            assert!(app.room.is_none() && app.mode == Mode::Idle);
            assert!(app.channels[0].history.contains("Неверный формат ключа"));
            assert!(!app.channels[0].history.contains("invalid-key-fixture"));
            assert_ne!(GetWindowLongW(app.child(HOST_KEY), -16) & 0x20, 0);
            assert_ne!(SendMessageW(app.child(HOST_KEY), 0xd2, 0, 0),0); // EM_GETPASSWORDCHAR
            app.title(HOST_KEY, "");
            app.title(RELAY_ADDR, "");
            // Enter/paste a full-length code without truncating it in the UI.
            let long_code = format!("takt2r2/{host}:65535/{}/{}", "a".repeat(32), "b".repeat(64), host="a".repeat(253));
            assert_eq!(SendMessageW(app.child(CODE),0xd5,0,0),INVITE_LIMIT as isize);
            app.title(CODE, "");
            SendMessageW(app.child(CODE),0xc2,0,wide(&long_code).as_ptr() as isize);
            assert_eq!(get(app.child(CODE)),long_code);
            app.title(CODE, "");
            app.hosting = Connection::Local;
            app.ip = app.ips.len() - 1;
            app.gaming = Gaming::Off;
            app.refresh();
        });
        action(CREATE);
        render("waiting");
        let invitation = APP.with(|a| a.borrow().as_ref().unwrap().invite.clone());
        let guest = Room::join(&invitation).unwrap();
        wait(w, |a| a.mode == Mode::Connected);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Connected)
        ));
        assert!(!guest.mic());
        assert!(guest.send("Привет! Ты меня слышишь?".into()));
        wait(w, |a| a.channels[0].history.contains("Привет"));
        assert_eq!(IsWindowEnabled(GetDlgItem(w, MIC)), 0);
        SendMessageW(w, 0x312, 1, 0); // global hotkey cannot enable a mic outside voice
        assert!(APP.with(|s| !s.borrow().as_ref().unwrap().room.as_ref().unwrap().mic()));
        SetWindowTextW(GetDlgItem(w, INPUT), wide("Да, всё отлично!").as_ptr());
        action(SEND);
        assert!(
            matches!(guest.events.recv_timeout(Duration::from_secs(5)),Ok(Event::Message(s)) if s=="Да, всё отлично!")
        );
        // A remote message must stay in its channel while another draft is open.
        SetWindowTextW(GetDlgItem(w, INPUT), wide("черновик общего").as_ptr());
        action(GAMES);
        assert!(get(GetDlgItem(w, INPUT)).is_empty());
        SetWindowTextW(GetDlgItem(w, INPUT), wide("черновик игр").as_ptr());
        assert!(guest.send("Сообщение общего".into()));
        wait(w, |a| a.channels[0].unread == 1);
        assert!(!get(GetDlgItem(w, LOG)).contains("Сообщение общего"));
        assert!(guest.send_channel(1, "Уже в игре".into()));
        wait(w, |a| a.channels[1].history.contains("Уже в игре"));
        action(GENERAL);
        assert_eq!(get(GetDlgItem(w, INPUT)), "черновик общего");
        assert!(get(GetDlgItem(w, LOG)).contains("Сообщение общего"));
        action(GAMES);
        assert_eq!(get(GetDlgItem(w, INPUT)), "черновик игр");
        action(SEND);
        assert!(matches!(guest.events.recv_timeout(Duration::from_secs(5)),
                         Ok(Event::ChannelMessage(1,s)) if s=="черновик игр"));
        action(VOICE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::RemoteVoice(true))
        ));
        assert_ne!(IsWindowEnabled(GetDlgItem(w, MIC)), 0);
        assert!(APP.with(|s| !s.borrow().as_ref().unwrap().room.as_ref().unwrap().mic()));
        action(GATE);
        render("joined");
        assert!(APP.with(|a| !a.borrow().as_ref().unwrap().room.as_ref().unwrap().gating()));
        action(VOICE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::RemoteVoice(false))
        ));
        assert_eq!(IsWindowEnabled(GetDlgItem(w, MIC)), 0);
        assert!(APP.with(|s| s.borrow().as_ref().unwrap().channels[1]
            .history
            .contains("Уже в игре")));
        action(GAMING);
        action(GAMING); // Off -> Auto -> On
        assert!(APP.with(|s| {
            let binding = s.borrow();
            let a = binding.as_ref().unwrap();
            a.gaming == Gaming::On && a.timer_ms == 350
        }));
        assert!(guest.send_channel(1, "Ещё в комнате".into()));
        wait(w, |a| a.channels[1].history.contains("Ещё в комнате"));
        action(CLEAR);
        assert!(APP.with(|s| {
            let binding = s.borrow();
            let a = binding.as_ref().unwrap();
            a.channels[1].history.is_empty() && !a.channels[0].history.is_empty()
        }));
        action(LEAVE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Ended(_))
        ));
        let (host, code) = Room::host(Ipv4Addr::LOCALHOST).unwrap();
        APP.with(|s| {
            let mut state=s.borrow_mut(); let app=state.as_mut().unwrap();
            app.hosting=Connection::Internet;
            app.title(RELAY_ADDR,"");
            app.title(HOST_KEY,"");
            app.refresh();
        });
        // Guest route comes from the invitation, not the selected hosting
        // transport or empty hosting server address.
        SetWindowTextW(GetDlgItem(w, CODE), wide(&code).as_ptr());
        action(JOIN);
        wait(w, |a| a.mode == Mode::Connected && a.active_connection == Some(Connection::Local));
        drop(host);
        wait(w, |a| a.mode == Mode::Idle);
        DestroyWindow(w);
        APP.with(|a| a.borrow_mut().take());
    }
}

#[test]
fn channels_bound_history_at_line_and_unicode_boundaries() {
    let mut channel = Channel::default();
    let text = "аб😄".repeat(50);
    for _ in 0..300 {
        channel.push("Вы", &text);
    }
    assert!(channel.history.len() <= 24000 + text.len() + 32);
    assert!(channel.history.ends_with("\r\n\r\n"));
    assert!(channel.history.contains(&text));
}

#[test]
fn controls_fit_each_responsive_layout() {
    for (w, h) in [
        (555, 392),
        (730, 450),
        (850, 530),
        (910, 544),
        (1010, 630),
        (1650, 920),
    ] {
        let l = Layout::new(w, h);
        for id in NET..=ACCOUNTS {
          for connected in [true, false] {
            let r = l.slot(id, connected);
            assert!(
                r.left >= 0 && r.top >= 0 && r.right <= px(w) && r.bottom <= px(h),
                "control {id}: {r:?} outside {w}x{h}"
            );
          }
        }
        assert!(l.slot(NET,false).bottom < l.slot(RELAY_ADDR,false).top);
        assert!(l.slot(RELAY_ADDR,false).bottom < l.slot(HOST_KEY,false).top);
        assert!(l.slot(HOST_KEY,false).bottom < l.slot(CREATE,false).top);
        assert!(l.slot(JOIN,false).bottom < px(l.footer));
        assert!(l.slot(CREATE,false).bottom < l.slot(CODE,false).top);
        assert!(l.slot(CODE,false).bottom < l.slot(JOIN,false).top);
        assert!(l.slot(GATE, true).bottom < l.slot(LEAVE, true).top);
        assert!(l.slot(LOG, true).bottom < l.slot(INPUT, true).top);
        assert!(l.slot(INPUT, true).right < l.slot(SEND, true).left);
        assert!(l.slot(ACCOUNTS,true).right < l.slot(GAMING,true).left);
    }
}


#[test]
fn internet_is_default_and_guest_route_is_invitation_selected() {
    assert_eq!(Connection::default(), Connection::Internet);
    assert_eq!(choose_relay_default(None,None), "");
    assert_eq!(choose_relay_default(Some(" "),Some("example.test:4100")), "example.test:4100");
    assert_eq!(choose_relay_default(Some(" local.example.test:9000 "),Some("example.test:4100")), "local.example.test:9000");
    assert_eq!(choose_relay_default(Some(&"x".repeat(RELAY_LIMIT+1)),None), "");
    assert_eq!(connection_from_invitation(" takt2r2/example.test:1234/r/s "), Connection::Internet);
    assert_eq!(connection_from_invitation("takt2r/example.test:1234/r/s"), Connection::Internet);
    assert!(valid_host_key(&"aB12".repeat(16)));
    assert!(valid_host_key(&format!("  {}\n", "c".repeat(64))));
    assert!(!valid_host_key(""));
    assert!(!valid_host_key(&"a".repeat(63)));
    assert!(!valid_host_key(&"a".repeat(65)));
    assert!(!valid_host_key(&"х".repeat(32)));
    assert!(!valid_host_key(&"g".repeat(64)));
    assert_eq!(connection_from_invitation("takt2/127.0.0.1:1234/x"), Connection::Local);
}

/// Reproducible idle probe of the hidden native UI process, not a game benchmark.
/// Run alone: cargo test --release hidden_idle_metrics -- --ignored --nocapture
#[test]
#[ignore = "local resource measurement; run alone"]
fn hidden_idle_metrics() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcessTimes(process: usize, start: *mut u64, end: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    unsafe fn cpu_ticks() -> u64 {
        let (mut start, mut end, mut kernel, mut user) = (0, 0, 0, 0);
        assert_ne!(GetProcessTimes(usize::MAX, &mut start, &mut end, &mut kernel, &mut user), 0);
        kernel + user // 100-ns units
    }
    unsafe {
        let w = create();
        assert_ne!(w, 0);
        assert_eq!(APP.with(|s| s.borrow().as_ref().unwrap().timer_ms), 0);
        let ws_before = memory();
        let cpu_before = cpu_ticks();
        let t = Instant::now();
        thread::sleep(Duration::from_secs(3));
        let seconds = t.elapsed().as_secs_f64();
        let cpu = (cpu_ticks() - cpu_before) as f64 / 10_000_000.0 / seconds * 100.0;
        println!("hidden-ui idle/no-room: WS {:.2} -> {:.2} MiB, CPU {:.3}% of one core over {:.3}s (test harness process)", ws_before as f64 / 1048576.0, memory() as f64 / 1048576.0, cpu, seconds);
        DestroyWindow(w);
        APP.with(|s| s.borrow_mut().take());
    }
}

/// Exercise the actual Win32 host/join UI with an isolated production relay.
#[test]
#[ignore = "requires an isolated pilot relay at TAKT_RELAY_TEST_ADDR and its TAKT_RELAY_HOST_KEY"]
fn internet_ui_external_roundtrip() {
    let addr = std::env::var("TAKT_RELAY_TEST_ADDR").expect("test relay host:port");
    let key = std::env::var("TAKT_RELAY_HOST_KEY").expect("test relay host key");
    assert!(valid_host_key(&key), "test relay host key must be 64 hexadecimal characters");
    unsafe {
        let w = create();
        assert_ne!(w, 0, "{}", std::io::Error::last_os_error());
        let action = |id: i32| {
            SendMessageW(w, 0x111, id as usize, 0);
        };
        APP.with(|s| {
            let mut slot = s.borrow_mut();
            let app = slot.as_mut().unwrap();
            app.gaming = Gaming::Off;
            assert_eq!(app.hosting, Connection::Internet);
        });
        SetWindowTextW(GetDlgItem(w, RELAY_ADDR), wide(&addr).as_ptr());
        SetWindowTextW(GetDlgItem(w, HOST_KEY), wide(key.trim()).as_ptr());
        action(CREATE);
        assert!(APP.with(|s| {
            let slot = s.borrow();
            let app = slot.as_ref().unwrap();
            app.mode == Mode::Waiting && !app.invite_ready()
        }));
        assert_eq!(IsWindowEnabled(GetDlgItem(w, CREATE)), 0);
        wait(w, |app| app.invite_ready());
        assert_ne!(IsWindowEnabled(GetDlgItem(w, CREATE)), 0);
        let code = APP.with(|s| s.borrow().as_ref().unwrap().invite.clone());
        assert!(code.starts_with("takt2r2/"));
        assert!(!code.contains(key.trim()), "host authorization must be absent from guest invitation");
        let guest = Room::join(&code).unwrap();
        wait(w, |app| app.mode == Mode::Connected);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Connected)
        ));
        assert_eq!(IsWindowEnabled(GetDlgItem(w, MIC)), 0);
        action(GAMES);
        SetWindowTextW(GetDlgItem(w, INPUT), wide("relay UI").as_ptr());
        action(SEND);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::ChannelMessage(1, msg)) if msg == "relay UI"
        ));
        action(VOICE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::RemoteVoice(true))
        ));
        assert!(APP.with(|s| !s.borrow().as_ref().unwrap().room.as_ref().unwrap().mic()));
        action(VOICE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::RemoteVoice(false))
        ));
        action(LEAVE);
        assert!(matches!(
            guest.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Ended(_))
        ));
        let (host, code) = Room::host_relay(&addr, key.trim()).unwrap();
        assert!(matches!(
            host.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::RelayReady)
        ));
        // Joining an Internet invitation must not need host configuration.
        SetWindowTextW(GetDlgItem(w, RELAY_ADDR), wide("").as_ptr());
        SetWindowTextW(GetDlgItem(w, HOST_KEY), wide("").as_ptr());
        SetWindowTextW(GetDlgItem(w, CODE), wide(&code).as_ptr());
        action(JOIN);
        wait(w, |app| app.mode == Mode::Connected && app.active_connection == Some(Connection::Internet));
        assert!(matches!(
            host.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Connected)
        ));
        assert!(host.send_channel(0, "hello from host".into()));
        wait(w, |app| app.channels[0].history.contains("hello from host"));
        drop(host);
        wait(w, |app| app.mode == Mode::Idle);
        DestroyWindow(w);
        APP.with(|s| s.borrow_mut().take());
    }
}

// The same startup entry used by run(), with real native windows and no API
// requests. Opening the advanced utility never shows both windows together.
#[test]
fn accounts_primary_startup_and_legacy_return() {
    #[link(name="user32")]
    extern "system" {fn IsWindowVisible(w:H)->i32;}
    unsafe {
        let legacy=create();
        assert_ne!(legacy,0);
        assert_eq!(IsWindowVisible(legacy),0);
        assert!(crate::account_ui::open(legacy));
        let accounts=crate::account_ui::test_primary_window();
        assert_ne!(accounts,0);
        assert_ne!(IsWindowVisible(accounts),0);
        assert_eq!(IsWindowVisible(legacy),0);
        assert!(get(GetDlgItem(legacy,HOST_KEY)).is_empty());
        crate::account_ui::test_open_legacy();
        assert_eq!(IsWindowVisible(accounts),0);
        assert_ne!(IsWindowVisible(legacy),0);
        SendMessageW(legacy,0x111,ACCOUNTS as usize,0);
        assert_ne!(IsWindowVisible(accounts),0);
        assert_eq!(IsWindowVisible(legacy),0);
        SendMessageW(accounts,0x10,0,0);
        APP.with(|a|a.borrow_mut().take());
    }
}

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
        for id in NET..=GAMING {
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
        SetWindowTextW(GetDlgItem(w, CODE), wide(&code).as_ptr());
        action(JOIN);
        wait(w, |a| a.mode == Mode::Connected);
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
        for id in NET..=GAMING {
            let r = l.slot(id, true);
            assert!(
                r.left >= 0 && r.top >= 0 && r.right <= px(w) && r.bottom <= px(h),
                "control {id}: {r:?} outside {w}x{h}"
            );
        }
        assert!(l.slot(GATE, true).bottom < l.slot(LEAVE, true).top);
        assert!(l.slot(LOG, true).bottom < l.slot(INPUT, true).top);
        assert!(l.slot(INPUT, true).right < l.slot(SEND, true).left);
    }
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

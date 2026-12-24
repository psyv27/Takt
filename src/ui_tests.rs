//! Exercise only the app's own hidden window, using the loopback interface.
//! Set TAKT_TEST_RENDER to a directory for optional offscreen layout checks.
use super::*;
use std::{io::Write, thread};
#[link(name = "user32")]
extern "system" {
    fn DestroyWindow(w: H) -> i32;
    fn GetDC(w: H) -> H;
    fn ReleaseDC(w: H, d: H) -> i32;
    fn GetWindowRect(w: H, r: *mut Rect) -> i32;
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
        let (x, y) = (px(W), px(HGT));
        let dc = GetDC(app.w);
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, x, y);
        let old = SelectObject(mem, bmp);
        app.paint(mem, false);
        for id in NET..=CLEAR {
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
        wait(w, |a| a.history.contains("Привет"));
        SetWindowTextW(GetDlgItem(w, INPUT), wide("Да, всё отлично!").as_ptr());
        action(SEND);
        assert!(
            matches!(guest.events.recv_timeout(Duration::from_secs(5)),Ok(Event::Message(s)) if s=="Да, всё отлично!")
        );
        action(GATE);
        render("joined");
        assert!(APP.with(|a| !a.borrow().as_ref().unwrap().room.as_ref().unwrap().gating()));
        action(CLEAR);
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

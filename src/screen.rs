//! Foundations for a future screen-sharing session. No socket, capture worker,
//! keyboard/mouse access or implicit recording. The only OS capture API below
//! requests local confirmation for ONE preview; it never saves or sends it.
use std::{sync::Mutex, time::Duration};

#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub enum Resolution { P360, P480, P720, P1080 }

impl Resolution {
    pub fn bounds(self) -> (u32, u32) {
        match self {
            Self::P360 => (640, 360), Self::P480 => (854, 480),
            Self::P720 => (1280, 720), Self::P1080 => (1920, 1080),
        }
    }

    /// Fit inside this profile's landscape bounding box, preserving aspect
    /// ratio, never upscaling. A portrait source is letterboxed by the viewer.
    fn fit(self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 { return None; }
        let (mw, mh) = self.bounds();
        let (w, h) = (u64::from(width), u64::from(height));
        let ow = w.min(u64::from(mw)).min((w * u64::from(mh) / h).max(1));
        let oh = h.min(u64::from(mh)).min((h * u64::from(mw) / w).max(1));
        Some((ow as u32, oh as u32))
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Quality {
    resolution: Resolution, fps: u8, kbps: u32,
}

impl Quality {
    pub fn manual(resolution: Resolution, fps: u8, kbps: u32) -> Result<Self, &'static str> {
        if !matches!(fps, 5 | 10 | 15 | 30 | 60) { return Err("Недопустимая частота кадров"); }
        if !(64..=50_000).contains(&kbps) { return Err("Лимит видео: от 64 до 50 000 кбит/с"); }
        Ok(Self { resolution, fps, kbps })
    }
    pub fn resolution(self) -> Resolution { self.resolution }
    pub fn fps(self) -> u8 { self.fps }
    pub fn kbps(self) -> u32 { self.kbps }
}

// Decimal video payload budgets (kbps), not combined room traffic or measured throughput.
const LADDER: [Quality; 6] = [
    Quality { resolution: Resolution::P360, fps: 5, kbps: 200 },
    Quality { resolution: Resolution::P360, fps: 10, kbps: 350 },
    Quality { resolution: Resolution::P480, fps: 15, kbps: 700 },
    Quality { resolution: Resolution::P720, fps: 15, kbps: 1200 },
    Quality { resolution: Resolution::P720, fps: 30, kbps: 1800 },
    Quality { resolution: Resolution::P1080, fps: 30, kbps: 4000 },
];

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Preset { Economy, Weak, Balanced, High }

impl Preset {
    const fn index(self) -> usize {
        match self { Self::Economy => 1, Self::Weak => 2, Self::Balanced => 4, Self::High => 5 }
    }
    pub const fn quality(self) -> Quality { LADDER[self.index()] }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Mode { Auto { maximum: Preset }, Fixed(Preset), Manual(Quality) }
impl Default for Mode {
    fn default() -> Self { Self::Auto { maximum: Preset::Balanced } }
}

/// Supply video-only budgets AFTER reserving audio, chat and transport overhead.
/// None means video paused. This policy does not estimate bandwidth, encode
/// frames, enforce output byte pacing, or lower the stored user preference.
pub struct Controller {
    mode: Mode, rung: Option<usize>, last: Option<Duration>, good_since: Option<Duration>,
}

impl Controller {
    pub fn new(mode: Mode) -> Self {
        Self { mode, rung: None, last: None, good_since: None }
    }

    /// Monotonic sample time. A gap (>3s) or backwards clock restarts warm-up.
    /// Poll regularly; the sender must also suspend on stale/missing telemetry.
    pub fn observe(&mut self, now: Duration, sender_kbps: u32, viewer_kbps: u32) -> Option<Quality> {
        let budget = sender_kbps.min(viewer_kbps);
        let max = match self.mode {
            Mode::Auto { maximum } => maximum.index(),
            Mode::Fixed(p) => return (budget >= p.quality().kbps).then_some(p.quality()),
            Mode::Manual(q) => return (budget >= q.kbps).then_some(q),
        };
        if self.last.is_none_or(|t| now < t || now - t > Duration::from_secs(3)) {
            self.rung = None;
            self.good_since = None;
        }
        self.last = Some(now);
        let target = LADDER[..=max].iter().rposition(|q| q.kbps <= budget);
        match (self.rung, target) {
            (_, None) => { self.rung = None; self.good_since = None; }
            (None, Some(_)) => { self.rung = Some(0); self.good_since = None; }
            (Some(r), Some(t)) if t <= r => { self.rung = Some(t); self.good_since = None; }
            (Some(r), Some(_)) => {
                let since = *self.good_since.get_or_insert(now);
                if now.saturating_sub(since) >= Duration::from_secs(4) {
                    self.rung = Some(r + 1);
                    self.good_since = None;
                }
            }
        }
        self.rung.map(|r| LADDER[r])
    }
}

const MAX_RAW: usize = 1920 * 1080 * 4;
/// Packed top-down BGRX8, with a checked size; alpha is not used.
pub struct Frame { width: u32, height: u32, pixels: Box<[u8]> }
impl Frame {
    pub fn from_bgrx(width: u32, height: u32, pixels: Box<[u8]>) -> Option<Self> {
        if width == 0 || width > 1920 || height == 0 || height > 1080 { return None; }
        let need = width as usize * height as usize * 4;
        if need > MAX_RAW || pixels.len() != need { return None; }
        Some(Self { width, height, pixels })
    }
    pub fn dimensions(&self) -> (u32, u32) { (self.width, self.height) }
    pub fn pixels(&self) -> &[u8] { &self.pixels }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Session(u64);
#[derive(Default)]
struct Slot { epoch: u64, active: bool, latest: Option<Frame> }

/// The producer never waits for an encoder or a consumer: replacement drops the
/// previous raw frame. Stopping removes queued data; delayed work cannot inject
/// a frame into a later session. Do NOT treat this local ID as network authority.
#[derive(Default)]
pub struct LatestFrame(Mutex<Slot>);
impl LatestFrame {
    pub fn start(&self) -> Option<Session> {
        let mut s = self.0.lock().ok()?;
        s.active = false;
        s.latest = None;
        s.epoch = s.epoch.checked_add(1)?;
        s.active = true;
        Some(Session(s.epoch))
    }
    pub fn publish(&self, session: Session, frame: Frame) -> bool {
        let Ok(mut s) = self.0.try_lock() else { return false };
        if !s.active || s.epoch != session.0 { return false; }
        s.latest = Some(frame);
        true
    }
    pub fn take(&self, session: Session) -> Option<Frame> {
        let mut s = self.0.lock().ok()?;
        if !s.active || s.epoch != session.0 { return None; }
        s.latest.take()
    }
    pub fn stop(&self, session: Session) {
        if let Ok(mut s) = self.0.lock() {
            if s.epoch == session.0 { s.active = false; s.latest = None; }
        }
    }
}

#[cfg(windows)]
pub mod preview {
    use super::{Frame, Resolution};
    use std::{ffi::c_void, io, ptr, slice};

    // Bounded, one-shot preview for a single-monitor Windows session.
    // The release UI does not call this. Never expose it as a remote command.
    // Microsoft docs: CreateDIBSection (including GdiFlush before CPU access),
    // StretchBlt. Protected content / exclusive fullscreen can appear blank.
    type H = usize;
    #[link(name="user32")]
    extern "system" {
        fn GetDC(window: H) -> H;
        fn ReleaseDC(window: H, dc: H) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn MessageBoxW(owner: H, text: *const u16, title: *const u16, style: u32) -> i32;
    }
    #[repr(C)]
    struct BitmapInfo {
        size: u32, width: i32, height: i32, planes: u16, bits: u16,
        compression: u32, image_size: u32, xppm: i32, yppm: i32,
        used: u32, important: u32, colors: [u32; 1],
    }
    #[link(name="gdi32")]
    extern "system" {
        fn GetDeviceCaps(dc: H, index: i32) -> i32;
        fn CreateCompatibleDC(dc: H) -> H;
        fn DeleteDC(dc: H) -> i32;
        fn CreateDIBSection(dc: H, info: *const BitmapInfo, usage: u32, bits: *mut *mut c_void, section: H, offset: u32) -> H;
        fn SelectObject(dc: H, object: H) -> H;
        fn DeleteObject(object: H) -> i32;
        fn StretchBlt(dst: H, dx: i32, dy: i32, dw: i32, dh: i32, src: H, sx: i32, sy: i32, sw: i32, sh: i32, op: u32) -> i32;
        fn GdiFlush() -> i32;
    }
    struct Desktop(H);
    impl Drop for Desktop { fn drop(&mut self) { unsafe { ReleaseDC(0, self.0); } } }
    struct MemoryDC(H);
    impl Drop for MemoryDC { fn drop(&mut self) { unsafe { DeleteDC(self.0); } } }
    struct Bitmap(H);
    impl Drop for Bitmap { fn drop(&mut self) { unsafe { DeleteObject(self.0); } } }
    struct Selection(H, H);
    impl Drop for Selection { fn drop(&mut self) { unsafe { SelectObject(self.0, self.1); } } }

    /// Requests confirmation (No by default) before touching the display DC.
    /// Capture exactly one primary-monitor frame for local preview, then release
    /// all OS handles. No network, background activity, file or clipboard writes.
    pub fn capture_once(owner: H, resolution: Resolution) -> io::Result<Option<Frame>> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let text = wide("Снять один кадр всего основного экрана для локального предпросмотра? В кадр могут попасть личные окна и уведомления. Ничего не будет сохранено или отправлено.");
        let title = wide("Takt · Пробный кадр");
        unsafe {
            if GetSystemMetrics(80) != 1 {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "Прототип поддерживает один монитор"));
            }
            // MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2; IDYES == 6.
            match MessageBoxW(owner, text.as_ptr(), title.as_ptr(), 0x124) {
                6 => {}, 0 => return Err(io::Error::last_os_error()), _ => return Ok(None),
            }
            if GetSystemMetrics(80) != 1 {
                return Err(io::Error::other("Конфигурация мониторов изменилась"));
            }
            let src = GetDC(0);
            if src == 0 { return Err(io::Error::last_os_error()); }
            let src = Desktop(src);
            let (sw, sh) = (GetDeviceCaps(src.0, 8), GetDeviceCaps(src.0, 10));
            if sw <= 0 || sh <= 0 { return Err(io::Error::other("Неизвестный размер экрана")); }
            let (w, h) = resolution.fit(sw as u32, sh as u32).ok_or_else(|| io::Error::other("Недопустимый размер"))?;
            let n = w as usize * h as usize * 4;
            let dc = CreateCompatibleDC(src.0);
            if dc == 0 { return Err(io::Error::last_os_error()); }
            let dc = MemoryDC(dc);
            let info = BitmapInfo {
                size: 40, width: w as i32, height: -(h as i32), planes: 1, bits: 32,
                compression: 0, image_size: n as u32, xppm: 0, yppm: 0, used: 0,
                important: 0, colors: [0],
            };
            let mut bits = ptr::null_mut();
            let bitmap = CreateDIBSection(src.0, &info, 0, &mut bits, 0, 0);
            if bitmap == 0 { return Err(io::Error::last_os_error()); }
            let bitmap = Bitmap(bitmap);
            if bits.is_null() { return Err(io::Error::other("Нет буфера кадра")); }
            ptr::write_bytes(bits.cast::<u8>(), 0, n);
            let old = SelectObject(dc.0, bitmap.0);
            if old == 0 || old == usize::MAX { return Err(io::Error::last_os_error()); }
            // Drops before bitmap: never delete a bitmap still selected into a DC.
            let _selection = Selection(dc.0, old);
            if StretchBlt(dc.0, 0, 0, w as i32, h as i32, src.0, 0, 0, sw, sh, 0x00cc0020) == 0
                || GdiFlush() == 0 { return Err(io::Error::other("Не удалось получить кадр")); }
            let bytes = Box::<[u8]>::from(slice::from_raw_parts(bits.cast::<u8>(), n));
            Frame::from_bgrx(w, h, bytes).map(Some).ok_or_else(|| io::Error::other("Некорректный кадр"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_custom_validation() {
        assert_eq!(Preset::Weak.quality(), Quality::manual(Resolution::P480, 15, 700).unwrap());
        assert_eq!(Preset::Economy.quality().kbps(), 350);
        assert_eq!(Preset::Balanced.quality().resolution(), Resolution::P720);
        assert_eq!(Preset::High.quality().fps(), 30);
        assert!(Quality::manual(Resolution::P720, 5, 350).is_ok());
        assert!(Quality::manual(Resolution::P720, 60, 50_000).is_ok());
        for (fps, kbps) in [(0, 700), (59, 700), (30, 63), (30, u32::MAX)] {
            assert!(Quality::manual(Resolution::P360, fps, kbps).is_err());
        }
    }

    #[test]
    fn manual_never_silently_changes_or_exceeds_viewer_budget() {
        let q = Quality::manual(Resolution::P720, 5, 400).unwrap();
        let mut c = Controller::new(Mode::Manual(q));
        assert_eq!(c.observe(Duration::ZERO, 1000, 399), None);
        assert_eq!(c.observe(Duration::ZERO, 400, 1000), Some(q));
        assert_eq!(c.observe(Duration::ZERO, 399, 1000), None);
        let mut fixed = Controller::new(Mode::Fixed(Preset::Weak));
        assert_eq!(fixed.observe(Duration::ZERO, 700, 700), Some(Preset::Weak.quality()));
    }

    #[test]
    fn auto_recovers_gradually_downgrades_immediately_and_caps_at_preference() {
        let mut c = Controller::new(Mode::Auto { maximum: Preset::Weak });
        for s in 0..=16 {
            let result = c.observe(Duration::from_secs(s), 9000, 9000);
            assert_eq!(result, Some(LADDER[if s < 5 { 0 } else if s < 10 { 1 } else { 2 }]));
        }
        assert_eq!(c.observe(Duration::from_secs(17), 350, 9000), Some(LADDER[1]));
        assert_eq!(c.observe(Duration::from_secs(18), 350, 199), None);
        assert_eq!(c.observe(Duration::from_secs(30), 4000, 4000), Some(LADDER[0]));
        assert_eq!(c.observe(Duration::ZERO, 4000, 4000), Some(LADDER[0]));
    }

    #[test]
    fn frame_dimensions_and_rotation_are_bounded() {
        assert_eq!(Resolution::P720.fit(2560, 1440), Some((1280, 720)));
        assert_eq!(Resolution::P720.fit(900, 1600), Some((405, 720)));
        assert_eq!(Resolution::P1080.fit(1, 8), Some((1, 8)));
        assert_eq!(Resolution::P1080.fit(u32::MAX, 1), Some((1920, 1)));
        assert_eq!(Resolution::P480.fit(0, 1), None);
        assert!(Frame::from_bgrx(4, 4, vec![0; 63].into()).is_none());
        assert!(Frame::from_bgrx(1921, 1, vec![].into()).is_none());
    }

    #[test]
    fn producer_replaces_older_frame_and_stop_revokes_delayed_work() {
        let f = |v| Frame::from_bgrx(1, 1, vec![v; 4].into()).unwrap();
        let pipe = LatestFrame::default();
        let a = pipe.start().unwrap();
        assert!(pipe.publish(a, f(1)));
        assert!(pipe.publish(a, f(2)));
        let last = pipe.take(a).unwrap();
        assert_eq!(last.dimensions(), (1, 1));
        assert_eq!(last.pixels(), &[2; 4]);
        assert!(pipe.take(a).is_none());
        assert!(pipe.publish(a, f(3)));
        pipe.stop(a);
        assert!(pipe.take(a).is_none());
        let b = pipe.start().unwrap();
        assert!(!pipe.publish(a, f(4)));
        pipe.stop(a);
        assert!(pipe.publish(b, f(5)));
        assert!(pipe.take(a).is_none());
        assert_eq!(pipe.take(b).unwrap().pixels(), &[5; 4]);
    }
}

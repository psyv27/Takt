//! Minimal x64 bindings for the parts of Win32 used by this client.
#![allow(non_snake_case)]
use crate::wide;
use std::ffi::c_void;
pub type H = usize;
#[repr(C)]
pub struct Class {
    pub style: u32,
    pub proc: unsafe extern "system" fn(H, u32, usize, isize) -> isize,
    pub cls: i32,
    pub win: i32,
    pub instance: H,
    pub icon: H,
    pub cursor: H,
    pub brush: H,
    pub menu: *const u16,
    pub name: *const u16,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
#[repr(C)]
pub struct Msg {
    pub hwnd: H,
    pub id: u32,
    pub w: usize,
    pub l: isize,
    pub time: u32,
    pub point: Point,
    pub private: u32,
}
#[repr(C)]
pub struct Paint {
    pub dc: H,
    pub erase: i32,
    pub area: Rect,
    pub restore: i32,
    pub inc: i32,
    pub reserved: [u8; 32],
}
#[repr(C)]
pub struct Draw {
    pub kind: u32,
    pub id: u32,
    pub item: u32,
    pub action: u32,
    pub state: u32,
    pub hwnd: H,
    pub dc: H,
    pub rect: Rect,
    pub data: usize,
}
#[repr(C)]
pub struct Memory {
    pub size: u32,
    pub faults: u32,
    pub peak: usize,
    pub resident: usize,
    pub other: [usize; 6],
}
#[repr(C)]
#[derive(Default)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub max_size: Point,
    pub max_position: Point,
    pub min_track: Point,
    pub max_track: Point,
}
#[repr(C)]
#[derive(Default)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    pub work: Rect,
    pub flags: u32,
}
#[repr(C)]
#[derive(Default)]
pub struct ScrollInfo {
    pub size: u32,
    pub mask: u32,
    pub min: i32,
    pub max: i32,
    pub page: u32,
    pub pos: i32,
    pub track: i32,
}
#[link(name = "user32")]
extern "system" {
    pub fn SetProcessDPIAware() -> i32;
    pub fn GetDpiForSystem() -> u32;
    pub fn GetSystemMetrics(i: i32) -> i32;
    pub fn RegisterClassW(class: *const Class) -> u16;
    pub fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        id: H,
        instance: H,
        param: usize,
    ) -> H;
    pub fn LoadCursorW(inst: H, name: usize) -> H;
    pub fn CreateIcon(
        inst: H,
        w: i32,
        h: i32,
        planes: u8,
        bits: u8,
        mask: *const u8,
        colors: *const u8,
    ) -> H;
    pub fn MoveWindow(w: H, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
    pub fn GetClientRect(w: H, rect: *mut Rect) -> i32;
    pub fn GetWindowRect(w: H, rect: *mut Rect) -> i32;
    pub fn GetForegroundWindow() -> H;
    pub fn GetShellWindow() -> H;
    pub fn GetClassNameW(w: H, cls: *mut u16, len: i32) -> i32;
    pub fn MonitorFromWindow(w: H, flags: u32) -> H;
    pub fn GetMonitorInfoW(monitor: H, info: *mut MonitorInfo) -> i32;
    pub fn GetScrollInfo(w: H, bar: i32, info: *mut ScrollInfo) -> i32;
    pub fn ShowWindow(w: H, action: i32) -> i32;
    pub fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: i32) -> i32;
    pub fn GetMessageW(msg: *mut Msg, w: H, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    pub fn DefWindowProcW(w: H, msg: u32, wp: usize, lp: isize) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SendMessageW(w: H, msg: u32, wp: usize, lp: isize) -> isize;
    pub fn SetWindowTextW(w: H, text: *const u16) -> i32;
    pub fn GetWindowTextW(w: H, text: *mut u16, n: i32) -> i32;
    pub fn GetDlgItem(w: H, id: i32) -> H;
    pub fn GetFocus() -> H;
    pub fn SetFocus(w: H) -> H;
    pub fn GetKeyState(k: i32) -> i16;
    pub fn EnableWindow(w: H, on: i32) -> i32;
    pub fn IsWindowEnabled(w: H) -> i32;
    pub fn IsIconic(w: H) -> i32;
    pub fn BeginPaint(w: H, paint: *mut Paint) -> H;
    pub fn EndPaint(w: H, paint: *const Paint) -> i32;
    pub fn InvalidateRect(w: H, r: *const Rect, erase: i32) -> i32;
    pub fn FillRect(dc: H, r: *const Rect, b: H) -> i32;
    pub fn DrawTextW(dc: H, t: *const u16, n: i32, rect: *mut Rect, format: u32) -> i32;
    pub fn DrawFocusRect(dc: H, r: *const Rect) -> i32;
    pub fn SetTimer(w: H, id: usize, ms: u32, proc: usize) -> usize;
    pub fn KillTimer(w: H, id: usize) -> i32;
    pub fn RegisterHotKey(w: H, id: i32, mods: u32, key: u32) -> i32;
    pub fn UnregisterHotKey(w: H, id: i32) -> i32;
    pub fn MessageBoxW(owner: H, text: *const u16, title: *const u16, style: u32) -> i32;
    pub fn OpenClipboard(owner: H) -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(format: u32, data: H) -> H;
    pub fn CloseClipboard() -> i32;
    pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
    pub fn CreatePopupMenu() -> H;
    pub fn AppendMenuW(menu: H, flags: u32, id: usize, label: *const u16) -> i32;
    pub fn TrackPopupMenu(
        menu: H,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        w: H,
        rect: *const Rect,
    ) -> i32;
    pub fn DestroyMenu(menu: H) -> i32;
    pub fn ClientToScreen(w: H, p: *mut Point) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    pub fn Polygon(d: H, points: *const Point, count: i32) -> i32;
    pub fn CreateFontW(
        h: i32,
        w: i32,
        e: i32,
        o: i32,
        wt: i32,
        i: u32,
        u: u32,
        s: u32,
        c: u32,
        op: u32,
        cp: u32,
        q: u32,
        p: u32,
        name: *const u16,
    ) -> H;
    pub fn SetTextColor(d: H, c: u32) -> u32;
    pub fn SetBkColor(d: H, c: u32) -> u32;
    pub fn SetBkMode(d: H, m: i32) -> i32;
    pub fn SetDCBrushColor(d: H, c: u32) -> u32;
    pub fn GetStockObject(i: i32) -> H;
    pub fn SelectObject(d: H, o: H) -> H;
    pub fn DeleteObject(o: H) -> i32;
    pub fn RoundRect(d: H, x: i32, y: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    #[cfg(test)]
    pub fn CreateCompatibleDC(d: H) -> H;
    #[cfg(test)]
    pub fn CreateCompatibleBitmap(d: H, w: i32, h: i32) -> H;
    #[cfg(test)]
    pub fn DeleteDC(d: H) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> H;
    pub fn K32GetProcessMemoryInfo(proc: H, info: *mut Memory, n: u32) -> i32;
    pub fn GlobalAlloc(flags: u32, len: usize) -> H;
    pub fn GlobalLock(h: H) -> *mut c_void;
    pub fn GlobalUnlock(h: H) -> i32;
    pub fn GlobalFree(h: H) -> H;
    pub fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    pub fn GetProcAddress(library: usize, name: *const u8) -> usize;
}
pub unsafe fn dark_bar(w: H) {
    let lib = LoadLibraryExW(wide("dwmapi.dll").as_ptr(), 0, 0x800);
    if lib == 0 {
        return;
    }
    let p = GetProcAddress(lib, c"DwmSetWindowAttribute".as_ptr().cast());
    if p == 0 {
        return;
    }
    let set: unsafe extern "system" fn(H, u32, *const i32, u32) -> i32 = std::mem::transmute(p);
    set(w, 20, &1, 4);
    set(w, 35, &0x24201e, 4);
}
pub unsafe fn copy_invite(w: H, text: &str) -> bool {
    if OpenClipboard(w) == 0 {
        return false;
    }
    let put = |fmt: u32, data: &[u8]| -> bool {
        let h = GlobalAlloc(2, data.len());
        if h == 0 {
            return false;
        }
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            GlobalFree(h);
            return false;
        }
        p.copy_from_nonoverlapping(data.as_ptr(), data.len());
        GlobalUnlock(h);
        if SetClipboardData(fmt, h) == 0 {
            GlobalFree(h);
            false
        } else {
            true
        }
    };
    let v = wide(text);
    let result = EmptyClipboard() != 0
        && put(
            13,
            std::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 2),
        );
    if result {
        let f =
            RegisterClipboardFormatW(wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr());
        if f != 0 {
            put(f, &0u32.to_ne_bytes());
        }
    }
    CloseClipboard();
    result
}
pub unsafe fn working_set() -> Option<usize> {
    let mut m: Memory = std::mem::zeroed();
    let n = std::mem::size_of::<Memory>() as u32;
    m.size = n;
    (K32GetProcessMemoryInfo(usize::MAX, &mut m, n)!=0).then_some(m.resident)
}
pub unsafe fn memory() -> usize {working_set().unwrap_or(0)}

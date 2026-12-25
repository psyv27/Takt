//! 40 ms / 320 PCM samples per GSM 6.10 block. All devices are thread-local.
use std::{
    io,
    mem::{size_of, zeroed},
    ptr::{addr_of, null, read_volatile},
};
pub const BLOCK: usize = 65;
pub const SAMPLES: usize = 320;
pub type Pcm = [i16; SAMPLES];
const PCM_BYTES: u32 = size_of::<Pcm>() as u32;
#[repr(C, packed)]
struct Format {
    tag: u16,
    channels: u16,
    hz: u32,
    avg: u32,
    align: u16,
    bits: u16,
    extra: u16,
    samples: u16,
}
static PCM: Format = Format {
    tag: 1,
    channels: 1,
    hz: 8000,
    avg: 16000,
    align: 2,
    bits: 16,
    extra: 0,
    samples: 0,
};
static GSM: Format = Format {
    tag: 0x31,
    channels: 1,
    hz: 8000,
    avg: 1625,
    align: 65,
    bits: 0,
    extra: 2,
    samples: 320,
};
#[repr(C, packed)]
struct Header {
    size: u32,
    status: u32,
    user: usize,
    src: *const u8,
    len: u32,
    used: u32,
    src_user: usize,
    dst: *mut u8,
    cap: u32,
    written: u32,
    dst_user: usize,
    reserve: [u32; 15],
}
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(library: usize, name: *const u8) -> usize;
}
// The system codec is optional on Windows N. Load it once from System32.
macro_rules! acm {
 ($(fn $name:ident($($arg:ident:$ty:ty),*)->u32;)*) => {$(
 #[allow(non_snake_case)]
 unsafe fn $name($($arg:$ty),*)->u32 {
 static ADDRESS:std::sync::OnceLock<usize>=std::sync::OnceLock::new();
 let address=*ADDRESS.get_or_init(||{
 let lib=acm_dll();
 if lib==0{0}else{GetProcAddress(lib,concat!(stringify!($name),"\0").as_ptr())}
 });
 if address==0{return 6;}
 let f:unsafe extern "system" fn($($ty),*)->u32=std::mem::transmute(address);
 f($($arg),*)
 }
 )*}
}
fn acm_dll() -> usize {
    static DLL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *DLL.get_or_init(|| unsafe { LoadLibraryExW(crate::wide("msacm32.dll").as_ptr(), 0, 0x800) })
}
acm! {
 fn acmStreamOpen(handle:*mut usize,driver:usize,src:*const Format,dst:*const Format,filter:usize,callback:usize,instance:usize,flags:u32)->u32;
 fn acmStreamPrepareHeader(h:usize,p:*mut Header,f:u32)->u32;
 fn acmStreamConvert(h:usize,p:*mut Header,f:u32)->u32;
 fn acmStreamUnprepareHeader(h:usize,p:*mut Header,f:u32)->u32;
 fn acmStreamClose(h:usize,f:u32)->u32;
}
fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("Ошибка звука Windows ({code})")))
    }
}
struct Codec(usize);
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe {
            acmStreamClose(self.0, 0);
        }
    }
}
impl Codec {
    fn open(encode: bool) -> io::Result<Self> {
        let (a, b) = if encode { (&PCM, &GSM) } else { (&GSM, &PCM) };
        let mut h = 0;
        check(unsafe { acmStreamOpen(&mut h, 0, a, b, 0, 0, 0, 4) })?;
        Ok(Self(h))
    }
    // ACM is opened in synchronous mode, so both buffers live through unprepare.
    fn convert(&mut self, src: &[u8], dst: &mut [u8]) -> io::Result<()> {
        let mut p: Header = unsafe { zeroed() };
        p.size = size_of::<Header>() as u32;
        p.src = src.as_ptr();
        p.len = src.len() as u32;
        p.dst = dst.as_mut_ptr();
        p.cap = dst.len() as u32;
        unsafe {
            check(acmStreamPrepareHeader(self.0, &mut p, 0))?;
            let ret = acmStreamConvert(self.0, &mut p, 4);
            check(acmStreamUnprepareHeader(self.0, &mut p, 0))?;
            check(ret)?;
        }
        if p.written as usize != dst.len() || p.used as usize != src.len() {
            return Err(io::Error::other("Неполный кадр GSM"));
        }
        Ok(())
    }
    fn encode(&mut self, src: &Pcm) -> io::Result<[u8; BLOCK]> {
        let mut data = [0; BLOCK];
        self.convert(
            unsafe { std::slice::from_raw_parts(src.as_ptr().cast(), PCM_BYTES as usize) },
            &mut data,
        )?;
        Ok(data)
    }
    fn decode(&mut self, src: &[u8; BLOCK], dst: &mut Pcm) -> io::Result<()> {
        self.convert(src, unsafe {
            std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast(), PCM_BYTES as usize)
        })
    }
}

#[repr(C)]
struct WaveHeader {
    data: *mut i16,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}
const HSIZE: u32 = size_of::<WaveHeader>() as u32;
#[link(name = "winmm")]
extern "system" {
    fn waveInOpen(
        h: *mut usize,
        id: u32,
        fmt: *const Format,
        cb: usize,
        ctx: usize,
        flags: u32,
    ) -> u32;
    fn waveInPrepareHeader(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveInUnprepareHeader(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveInAddBuffer(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveInStart(h: usize) -> u32;
    fn waveInReset(h: usize) -> u32;
    fn waveInClose(h: usize) -> u32;
    fn waveOutOpen(
        h: *mut usize,
        id: u32,
        fmt: *const Format,
        cb: usize,
        ctx: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveOutUnprepareHeader(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveOutWrite(h: usize, p: *mut WaveHeader, size: u32) -> u32;
    fn waveOutReset(h: usize) -> u32;
    fn waveOutClose(h: usize) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(attr: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
}
// Stable allocations. WinMM borrows each slot until WHDR_DONE or reset.
struct Slot {
    hdr: std::cell::UnsafeCell<WaveHeader>,
    pcm: std::cell::UnsafeCell<Pcm>,
}
struct Device {
    input: bool,
    h: usize,
    ev: usize,
    slots: Vec<Box<Slot>>,
    index: usize,
    codec: Option<Codec>,
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            if self.h != 0 {
                if self.input {
                    waveInReset(self.h);
                } else {
                    waveOutReset(self.h);
                }
                for b in self.slots.drain(..) {
                    let p = b.hdr.get();
                    let rc = if self.input {
                        waveInUnprepareHeader(self.h, p, HSIZE)
                    } else {
                        waveOutUnprepareHeader(self.h, p, HSIZE)
                    };
                    // Never release a buffer while a malfunctioning driver still owns it.
                    if rc != 0 {
                        std::mem::forget(b);
                    }
                }
                if self.input {
                    waveInClose(self.h);
                } else {
                    waveOutClose(self.h);
                }
            }
            if self.ev != 0 {
                CloseHandle(self.ev);
            }
        }
    }
}
impl Device {
    fn new(input: bool, gsm: bool) -> io::Result<Self> {
        // The mixed account output queues at most three 40-ms blocks; keep
        // the legacy and microphone ring size unchanged.
        let slot_count=if gsm||input{5}else{3};
        let mut dev = Self {
            input,
            h: 0,
            ev: 0,
            slots: Vec::with_capacity(slot_count),
            index: 0,
            codec: if gsm { Some(Codec::open(input)?) } else { None },
        };
        unsafe {
            if input {
                dev.ev = CreateEventW(0, 0, 0, null());
                if dev.ev == 0 {
                    return Err(io::Error::last_os_error());
                }
                check(waveInOpen(&mut dev.h, u32::MAX, &PCM, dev.ev, 0, 0x50000))?;
            } else {
                check(waveOutOpen(&mut dev.h, u32::MAX, &PCM, 0, 0, 0))?;
            }
            for _ in 0..slot_count {
                let b: Box<Slot> = Box::new(zeroed());
                let p = b.hdr.get();
                (*p).data = b.pcm.get().cast();
                (*p).len = PCM_BYTES;
                check(if input {
                    waveInPrepareHeader(dev.h, p, HSIZE)
                } else {
                    waveOutPrepareHeader(dev.h, p, HSIZE)
                })?;
                dev.slots.push(b);
                if input {
                    check(waveInAddBuffer(dev.h, p, HSIZE))?;
                }
            }
            if input {
                check(waveInStart(dev.h))?;
            }
        }
        Ok(dev)
    }
    fn advance(&mut self) {
        self.index = (self.index + 1) % self.slots.len();
    }
}
// Approximately -45 dBFS. Retain the ends of words for 320 ms.
#[derive(Default)]
struct Gate {
    tail: u8,
}
impl Gate {
    fn active(&mut self, pcm: &Pcm) -> bool {
        let power: i64 = pcm.iter().map(|&x| i64::from(x) * i64::from(x)).sum();
        if power > 180 * 180 * SAMPLES as i64 {
            self.tail = 8;
            true
        } else if self.tail > 0 {
            self.tail -= 1;
            true
        } else {
            false
        }
    }
}
// Keep the legacy GSM API and expose a separate codec-free PCM path for
// account voice. Both preserve the pre-device cancellation check.
pub fn capture(
    enabled: impl Fn() -> bool,
    gate_on: impl Fn() -> bool,
    mut send: impl FnMut([u8; BLOCK]),
) -> io::Result<()> {
    capture_frames(true, enabled, gate_on, |samples, codec| {
        send(codec.as_mut().ok_or_else(|| io::Error::other("Нет кодека GSM"))?.encode(samples)?);
        Ok(())
    })
}
pub fn capture_pcm(
    enabled: impl Fn() -> bool,
    gate_on: impl Fn() -> bool,
    mut send: impl FnMut(Pcm),
) -> io::Result<()> {
    capture_frames(false, enabled, gate_on, |samples, _| {send(*samples); Ok(())})
}
fn capture_frames(
    gsm: bool,
    enabled: impl Fn() -> bool,
    gate_on: impl Fn() -> bool,
    mut send: impl FnMut(&Pcm, &mut Option<Codec>) -> io::Result<()>,
) -> io::Result<()> {
    if !enabled() {
        return Ok(());
    }
    let mut d = Device::new(true, gsm)?;
    let mut gate = Gate::default();
    while enabled() {
        let s = &d.slots[d.index];
        let p = s.hdr.get();
        unsafe {
            if read_volatile(addr_of!((*p).flags)) & 1 == 0 {
                if WaitForSingleObject(d.ev, 150) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                continue;
            }
            if (*p).recorded == PCM_BYTES {
                let samples = &*s.pcm.get();
                if (!gate_on() || gate.active(samples)) && enabled() {
                    send(samples, &mut d.codec)?;
                }
            }
            if !enabled() {
                break;
            }
            (*p).recorded = 0;
            check(waveInAddBuffer(d.h, p, HSIZE))?;
        }
        d.advance();
    }
    Ok(())
}
pub struct Speaker(Device);
impl Speaker {
    pub fn open() -> io::Result<Self> {
        Device::new(false, true).map(Self)
    }
    pub fn play(&mut self, data: &[u8; BLOCK]) -> io::Result<()> {
        let d = &mut self.0;
        let s = &d.slots[d.index];
        let p = s.hdr.get();
        unsafe {
            if read_volatile(addr_of!((*p).flags)) & 16 != 0 {
                return Ok(());
            }
            d.codec.as_mut().ok_or_else(|| io::Error::other("Нет кодека GSM"))?.decode(data, &mut *s.pcm.get())?;
            check(waveOutWrite(d.h, p, HSIZE))?;
        }
        d.advance();
        Ok(())
    }
}
// One output device for the already mixed account voice PCM. Each slot
// belongs to WinMM until returned, never overwrite an in-flight buffer.
pub struct PcmSpeaker(Device);
impl PcmSpeaker {
    pub fn open() -> io::Result<Self> { Device::new(false, false).map(Self) }
    pub fn play(&mut self, data: &Pcm) -> io::Result<()> {
        let d = &mut self.0;
        let s = &d.slots[d.index];
        let p = s.hdr.get();
        unsafe {
            if read_volatile(addr_of!((*p).flags)) & 16 != 0 { return Ok(()); }
            *s.pcm.get() = *data;
            check(waveOutWrite(d.h, p, HSIZE))?;
        }
        d.advance();
        Ok(())
    }
}
#[cfg(test)]
pub fn silent_block() -> [u8; BLOCK] {
    Codec::open(true).unwrap().encode(&[0; SAMPLES]).unwrap()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_capture_does_not_open_a_device() {
        capture(
            || false,
            || panic!("no gating before joining"),
            |_| panic!("no sound"),
        )
        .unwrap();
    }

    #[test]
    fn cancelled_pcm_capture_does_not_open_a_device() {
        capture_pcm(||false, ||panic!("gate before capture"), |_|panic!("unexpected audio")).unwrap();
    }
    #[test]
    fn gsm_system_codec() {
        let mut enc = Codec::open(true).unwrap();
        let mut dec = Codec::open(false).unwrap();
        let mut output = [0i16; SAMPLES];
        for _ in 0..1000 {
            let block = enc.encode(&[0; SAMPLES]).unwrap();
            assert_eq!(block.len(), 65);
            dec.decode(&block, &mut output).unwrap();
        }
        assert!(output.iter().all(|x| x.unsigned_abs() < 128));
    }
    #[test]
    fn gate_blocks_silence_and_preserves_tail() {
        let mut g = Gate::default();
        assert!(!g.active(&[0; SAMPLES]));
        assert!(g.active(&[300; SAMPLES]));
        for _ in 0..8 {
            assert!(g.active(&[0; SAMPLES]));
        }
        assert!(!g.active(&[0; SAMPLES]));
    }
}

// WAVE_FORMAT_QUERY only checks the default devices' format support.
// No audio device is opened and no sound is recorded or played here.
#[test]
fn report_device_formats() {
    unsafe {
        let input = waveInOpen(std::ptr::null_mut(), u32::MAX, &PCM, 0, 0, 1);
        let output = waveOutOpen(std::ptr::null_mut(), u32::MAX, &PCM, 0, 0, 1);
        println!("WinMM query (0 = supported) mic: {input}, playback: {output}");
    }
}

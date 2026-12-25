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
    fn waveInGetNumDevs()->u32;
    fn waveOutGetNumDevs()->u32;
    fn waveInGetDevCapsW(id:usize,caps:*mut WaveCaps,size:u32)->u32;
    fn waveOutGetDevCapsW(id:usize,caps:*mut WaveCaps,size:u32)->u32;
    fn waveInMessage(id:usize,message:u32,p1:usize,p2:usize)->u32;
    fn waveOutMessage(id:usize,message:u32,p1:usize,p2:usize)->u32;
    fn waveInGetID(handle:usize,id:*mut u32)->u32;
    fn waveOutGetID(handle:usize,id:*mut u32)->u32;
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
// WinMM endpoint IDs are stable across reboot and ordinary USB unplug/replug
// (Microsoft Core Audio "Endpoint ID Strings", mmddk.h). Enumerating and
// querying driver metadata does not open a recording/playback device.
#[repr(C)]
struct WaveCaps { manufacturer:u16,product:u16,version:u32,name:[u16;32],formats:u32,channels:u16,pad:u16,support:u32 }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AudioDevice { pub key:String,pub name:String,pub id:u32 }
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct AudioRoute { pub input:Option<String>, pub output:Option<String> }
const MAPPER:u32=u32::MAX;
unsafe fn message(input:bool,id:u32,m:u32,p1:usize,p2:usize)->u32{
    if input{waveInMessage(id as usize,m,p1,p2)}else{waveOutMessage(id as usize,m,p1,p2)}
}
unsafe fn endpoint(input:bool,id:u32)->Option<String>{
    // Prefer MMDevice endpoint ID; fall back to device-interface identifier.
    for (size_code,id_code) in [(0x812,0x811),(0x80d,0x80c)]{
        let mut bytes=0u32;
        if message(input,id,size_code,(&mut bytes as *mut u32) as usize,0)!=0 || !(2..=4096).contains(&bytes)||bytes%2!=0{continue}
        let mut buf=vec![0u16;bytes as usize/2];
        if message(input,id,id_code,buf.as_mut_ptr() as usize,bytes as usize)!=0{continue}
        let end=buf.iter().position(|x|*x==0).unwrap_or(buf.len());
        if let Ok(text)=String::from_utf16(&buf[..end]){
            if !text.is_empty(){return Some(format!("{id_code:x}:{}",text.to_lowercase()))}
        }
    }
    None
}
pub fn devices(input:bool)->Vec<AudioDevice>{
    unsafe {
        let count=if input{waveInGetNumDevs()}else{waveOutGetNumDevs()};
        let mut list=Vec::new();
        for id in 0..count.min(128){
            let mut c:WaveCaps=zeroed();
            let size=if input{size_of::<WaveCaps>()-4}else{size_of::<WaveCaps>()};
            let rc=if input{waveInGetDevCapsW(id as usize,&mut c,size as u32)}else{waveOutGetDevCapsW(id as usize,&mut c,size as u32)};
            if rc!=0{continue}
            let name=String::from_utf16_lossy(&c.name[..c.name.iter().position(|x|*x==0).unwrap_or(c.name.len())]);
            let name=if name.trim().is_empty(){format!("Устройство {}",id+1)}else{name};
            let key=endpoint(input,id).unwrap_or_else(||format!("caps:{:04x}:{:04x}:{}",c.manufacturer,c.product,name.to_lowercase()));
            list.push(AudioDevice{key,name,id});
        }
        // Ambiguous fallback identifiers must not silently select the wrong mic.
        let mut counts=std::collections::BTreeMap::new();
        for d in &list{*counts.entry(d.key.clone()).or_insert(0usize)+=1;}
        list.retain(|d|counts.get(&d.key)==Some(&1));
        list
    }
}
fn choose(list:&[AudioDevice],key:Option<&str>,preferred:Option<u32>)->Option<AudioDevice>{
    match key{
        Some(k)=>list.iter().find(|d|d.key==k).cloned(),
        None=>preferred.and_then(|id|list.iter().find(|d|d.id==id)).cloned(),
    }
}
fn default_id(input:bool)->Option<u32>{
    unsafe{let mut id=MAPPER;let mut flags=0u32;
        if message(input,MAPPER,0x2015,(&mut id as *mut u32) as usize,(&mut flags as *mut u32) as usize)==0&&id!=MAPPER{Some(id)}else{None}}
}
#[derive(Clone)]
struct Target { id:u32,key:Option<String>,default:bool }
fn target(input:bool,choice:Option<&str>)->io::Result<Target>{
    let list=devices(input);
    if let Some(d)=choose(&list,choice,default_id(input)){
        Ok(Target{id:d.id,key:Some(d.key),default:choice.is_none()})
    }else if choice.is_none(){
        // If the default has no stable identity, use the preferred numeric ID,
        // never substitute a different explicit input selection.
        let preferred=default_id(input);
        if input&&preferred.is_none(){return Err(io::Error::other("Микрофон Windows по умолчанию недоступен"))}
        Ok(Target{id:preferred.unwrap_or(MAPPER),key:None,default:true})
    }else{Err(io::Error::other("Выбранное аудиоустройство недоступно"))}
}
fn still_present(input:bool,t:&Target)->bool{
    if t.default{
        let Some(now)=default_id(input)else{return t.id==MAPPER&&t.key.is_none()};
        if now!=t.id{return false}
    }
    t.key.as_ref().is_none_or(|k|devices(input).iter().any(|d|d.id==t.id&&&d.key==k))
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
        Self::open_target(input,gsm,&Target{id:MAPPER,key:None,default:false},||true)
    }
    fn open_target(input:bool,gsm:bool,target:&Target,enabled:impl Fn()->bool)->io::Result<Self> {
        if !enabled(){return Err(io::Error::other("Отменено"))}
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
                check(waveInOpen(&mut dev.h, target.id, &PCM, dev.ev, 0, 0x50000))?;
            } else {
                check(waveOutOpen(&mut dev.h, target.id, &PCM, 0, 0, 0))?;
            }
            // Verify actual selected endpoint before recording starts or PCM
            // reaches a speaker, including a device-index hotplug race.
            if target.key.is_some(){
                let mut id=MAPPER;
                check(if input{waveInGetID(dev.h,&mut id)}else{waveOutGetID(dev.h,&mut id)})?;
                if id!=target.id||!still_present(input,target){return Err(io::Error::other("Аудиоустройство изменилось"))}
            }
            if !enabled(){return Err(io::Error::other("Отменено"))}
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
                if !enabled(){return Err(io::Error::other("Отменено"))}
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
    capture_frames(true, None, enabled, gate_on, |samples, codec| {
        send(codec.as_mut().ok_or_else(|| io::Error::other("Нет кодека GSM"))?.encode(samples)?);
        Ok(())
    })
}
#[cfg(test)]
pub fn capture_pcm(
    enabled: impl Fn() -> bool,
    gate_on: impl Fn() -> bool,
    send: impl FnMut(Pcm),
) -> io::Result<()> {
    capture_pcm_on(None,enabled,gate_on,send)
}
#[cfg(test)]
pub fn capture_pcm_on(choice:Option<&str>,enabled:impl Fn()->bool,gate_on:impl Fn()->bool,mut send:impl FnMut(Pcm))->io::Result<()>{
    capture_frames(false,Some(choice),enabled,gate_on,|samples,_|{send(*samples);Ok(())})
}
fn capture_frames(
    gsm: bool,
    choice:Option<Option<&str>>,
    enabled: impl Fn() -> bool,
    gate_on: impl Fn() -> bool,
    mut send: impl FnMut(&Pcm, &mut Option<Codec>) -> io::Result<()>,
) -> io::Result<()> {
    if !enabled() {
        return Ok(());
    }
    let selected=choice.map(|c|target(true,c)).transpose()?;
    if !enabled(){return Ok(())}
    let mut d = match &selected{
        Some(t)=>Device::open_target(true,gsm,t,&enabled)?,
        None=>Device::new(true,gsm)?,
    };
    let mut checked=std::time::Instant::now();
    let mut gate = Gate::default();
    while enabled() {
        if checked.elapsed()>=std::time::Duration::from_millis(750){
            checked=std::time::Instant::now();
            if selected.as_ref().is_some_and(|t|!still_present(true,t)){
                return Err(io::Error::other("Микрофон отключён. Выберите устройство и включите микрофон снова."));
            }
        }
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
// Versioned account voice uses a separate, stable variable-rate PCM ring.
// Keep the private legacy GSM 8 kHz path untouched. Native 16k preferred for
// wideband; allow common device rates through the explicit FIR resampler.
use crate::audio_resample::{DcBlocker,Resampler};
pub type VoicePcm=Vec<i16>;
fn voice_format(rate:u32)->Format{
    Format{tag:1,channels:1,hz:rate,avg:rate*2,align:2,bits:16,extra:0,samples:0}
}
fn rate_candidates(network:u32,input:bool)->[u32;5]{
    if network==16000||input{[16000,48000,44100,32000,8000]}
    else{[8000,16000,48000,44100,32000]}
}
struct VoiceSlot{hdr:std::cell::UnsafeCell<WaveHeader>,pcm:std::cell::UnsafeCell<Box<[i16]>>}
struct VoiceDevice{input:bool,h:usize,ev:usize,slots:Vec<Box<VoiceSlot>>,index:usize,rate:u32}
impl Drop for VoiceDevice{
    fn drop(&mut self){unsafe{
        if self.h!=0{
            if self.input{waveInReset(self.h);}else{waveOutReset(self.h);}
            for b in self.slots.drain(..){
                let rc=if self.input{waveInUnprepareHeader(self.h,b.hdr.get(),HSIZE)}else{waveOutUnprepareHeader(self.h,b.hdr.get(),HSIZE)};
                if rc!=0{std::mem::forget(b);}
            }
            if self.input{waveInClose(self.h);}else{waveOutClose(self.h);}
        }
        if self.ev!=0{CloseHandle(self.ev);}
    }}
}
impl VoiceDevice{
    fn open(input:bool,t:&Target,network:u32,enabled:&impl Fn()->bool)->io::Result<Self>{
        if !enabled(){return Err(io::Error::other("Отменено"))}
        let slot_count=if input{4}else{2}; // ≤80 ms queued account playback
        let mut d=Self{input,h:0,ev:0,slots:Vec::with_capacity(slot_count),index:0,rate:0};
        unsafe{
            // Query format capability only; no device is opened before the
            // user/roster capture gate and target validation.
            for rate in rate_candidates(network,input){
                let fmt=voice_format(rate);
                let rc=if input{waveInOpen(std::ptr::null_mut(),t.id,&fmt,0,0,1)}
                    else{waveOutOpen(std::ptr::null_mut(),t.id,&fmt,0,0,1)};
                if rc==0{d.rate=rate;break}
            }
            if d.rate==0{return Err(io::Error::other("Нет поддерживаемого формата PCM"))}
            if !enabled(){return Err(io::Error::other("Отменено"))}
            let fmt=voice_format(d.rate);
            if input{
                d.ev=CreateEventW(0,0,0,null());if d.ev==0{return Err(io::Error::last_os_error())}
                check(waveInOpen(&mut d.h,t.id,&fmt,d.ev,0,0x50000))?;
            }else{check(waveOutOpen(&mut d.h,t.id,&fmt,0,0,0))?;}
            if t.key.is_some(){
                let mut id=MAPPER;
                check(if input{waveInGetID(d.h,&mut id)}else{waveOutGetID(d.h,&mut id)})?;
                if id!=t.id||!still_present(input,t){return Err(io::Error::other("Аудиоустройство изменилось"))}
            }
            if !enabled(){return Err(io::Error::other("Отменено"))}
            let samples=(d.rate*40/1000) as usize;
            for _ in 0..slot_count{
                let b=Box::new(VoiceSlot{hdr:std::cell::UnsafeCell::new(zeroed()),pcm:std::cell::UnsafeCell::new(vec![0i16;samples].into_boxed_slice())});
                let p=b.hdr.get();(*p).data=(&mut *b.pcm.get()).as_mut_ptr();(*p).len=(samples*2) as u32;
                check(if input{waveInPrepareHeader(d.h,p,HSIZE)}else{waveOutPrepareHeader(d.h,p,HSIZE)})?;
                d.slots.push(b);
                if input{check(waveInAddBuffer(d.h,p,HSIZE))?;}
            }
            if input{
                if !enabled(){return Err(io::Error::other("Отменено"))}
                check(waveInStart(d.h))?;
            }
        }
        Ok(d)
    }
    fn advance(&mut self){self.index=(self.index+1)%self.slots.len();}
}
pub fn capture_voice_on(choice:Option<&str>,network:u32,enabled:impl Fn()->bool,mut on_rate:impl FnMut(u32),mut send:impl FnMut(VoicePcm))->io::Result<()>{
    if !enabled(){return Ok(())}
    let selected=target(true,choice)?;
    if !enabled(){return Ok(())}
    let mut d=VoiceDevice::open(true,&selected,network,&enabled)?;
    let mut resample=Resampler::new(d.rate,network).ok_or_else(||io::Error::other("Неверный формат PCM"))?;
    on_rate(d.rate);let mut dc=DcBlocker::new(network);
    let mut checked=std::time::Instant::now();let mut tail=0u8;
    while enabled(){
        if checked.elapsed()>=std::time::Duration::from_millis(750){
            checked=std::time::Instant::now();
            if !still_present(true,&selected){return Err(io::Error::other("Микрофон отключён"))}
        }
        let slot=&d.slots[d.index];let p=slot.hdr.get();
        unsafe{
            if read_volatile(addr_of!((*p).flags))&1==0{
                if WaitForSingleObject(d.ev,100)==u32::MAX{return Err(io::Error::last_os_error())}
                continue
            }
            if (*p).recorded==(*p).len&&enabled(){
                let samples=&*slot.pcm.get();
                if let Some(mut frame)=resample.process(samples){
                    dc.process(&mut frame);
                    let power: i64=frame.iter().map(|&x|i64::from(x)*i64::from(x)).sum();
                    let active=if power>180*180*frame.len() as i64{tail=8;true}else if tail>0{tail-=1;true}else{false};
                    if active&&enabled(){send(frame);}
                }
            }
            if !enabled(){break}
            (*p).recorded=0;check(waveInAddBuffer(d.h,p,HSIZE))?;
        }
        d.advance();
    }
    Ok(())
}
pub struct VoiceSpeaker{d:VoiceDevice,target:Target,resample:Resampler}
impl VoiceSpeaker{
    pub fn open_on(choice:Option<&str>,network:u32)->io::Result<Self>{
        let t=target(false,choice)?;let d=VoiceDevice::open(false,&t,network,&||true)?;
        let resample=Resampler::new(network,d.rate).ok_or_else(||io::Error::other("Неверный формат PCM"))?;
        Ok(Self{d,target:t,resample})
    }
    pub fn available(&self)->bool{still_present(false,&self.target)}
    pub fn rate(&self)->u32{self.d.rate}
    pub fn play(&mut self,pcm:&[i16])->io::Result<bool>{
        let d=&mut self.d;let slot=&d.slots[d.index];let p=slot.hdr.get();
        unsafe{
            if read_volatile(addr_of!((*p).flags))&16!=0{
                // No stale backlog; resampler history must not bridge a gap.
                self.resample.reset();return Ok(false)
            }
            let samples=self.resample.process(pcm).ok_or_else(||io::Error::other("Неверный PCM кадр"))?;
            (&mut *slot.pcm.get()).copy_from_slice(&samples);
            check(waveOutWrite(d.h,p,HSIZE))?;
        }
        d.advance();Ok(true)
    }
}
#[test]fn account_voice_cancelled_prevents_any_device_open(){
    capture_voice_on(Some("fixture-not-device"),16000,||false,|_|panic!("opened"),|_|panic!("captured")).unwrap();
    assert_eq!(rate_candidates(16000,true)[0],16000);
    // WAVE_FORMAT_QUERY: no capture/playback, only default capability.
    unsafe{for rate in [8000,16000,48000]{
        let f=voice_format(rate);
        let i=waveInOpen(std::ptr::null_mut(),MAPPER,&f,0,0,1);
        let o=waveOutOpen(std::ptr::null_mut(),MAPPER,&f,0,0,1);
        println!("WinMM PCM {rate} Hz metadata query (0=supported): in {i}, out {o}");
    }}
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

#[test]
fn device_selection_is_stable_and_missing_input_does_not_switch() {
    let list=vec![AudioDevice{key:"headset".into(),name:"Headset".into(),id:7},AudioDevice{key:"desk".into(),name:"Desk".into(),id:2}];
    assert_eq!(choose(&list,Some("headset"),Some(2)).unwrap().id,7);
    assert_eq!(choose(&list,None,Some(2)).unwrap().id,2);
    assert!(choose(&list,Some("unplugged"),Some(2)).is_none());
    capture_pcm_on(Some("not-a-real-device"),||false,||panic!("gate"),|_|panic!("capture")).unwrap();
    // Read only metadata, not device names or audio.
    let (inputs,outputs)=(devices(true),devices(false));
    println!("WinMM stable device metadata available: {} input, {} output (no device opened)",inputs.len(),outputs.len());
    assert_eq!(size_of::<WaveCaps>(),84);
}

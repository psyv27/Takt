//! Local Takt-only performance controls and counters. Application payload
//! bytes, not physical adapter/link/TLS overhead, and no packet/secret content.
use std::{sync::atomic::{AtomicU64,Ordering},time::{Duration,Instant},path::{Path,PathBuf},fs,io::{self,Read,Write},os::windows::ffi::OsStrExt};
use crate::win::{self,H,Rect,MonitorInfo};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum GameMode{Off,On,#[default] Auto}
impl GameMode{
    pub fn next(self)->Self{match self{Self::Auto=>Self::On,Self::On=>Self::Off,Self::Off=>Self::Auto}}
    pub fn effective(self,background:bool)->bool{match self{Self::Off=>false,Self::On=>true,Self::Auto=>background}}
    pub fn label(self,active:bool)->&'static str{match (self,active){
        (Self::Auto,true)=>"Игровой: Авто • активен",(Self::Auto,false)=>"Игровой режим: Авто",
        (Self::On,_)=>"Игровой режим: Вкл.",(Self::Off,_)=>"Игровой режим: Выкл."}}
    fn storage(self)->&'static str{match self{Self::Off=>"off",Self::On=>"on",Self::Auto=>"auto"}}
    fn parse(s:&str)->Option<Self>{match s.trim(){"off"=>Some(Self::Off),"on"=>Some(Self::On),"auto"=>Some(Self::Auto),_=>None}}
}
pub fn settings_path()->Option<PathBuf>{
    #[cfg(test)] {None}
    #[cfg(not(test))] {std::env::var_os("LOCALAPPDATA").map(|p|PathBuf::from(p).join("Takt").join("performance-v1.txt"))}
}
pub fn load(path:Option<&Path>)->GameMode{
    let Some(path)=path else{return GameMode::default()};let mut text=String::new();
    if fs::File::open(path).and_then(|f|f.take(33).read_to_string(&mut text)).is_ok()&&text.len()<=32{
        GameMode::parse(&text).unwrap_or_default()
    }else{GameMode::default()}
}
#[link(name="kernel32")] extern "system"{fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
fn native(path:&Path)->Vec<u16>{path.as_os_str().encode_wide().chain([0]).collect()}
pub fn save(path:Option<&Path>,mode:GameMode)->io::Result<()>{
    let Some(path)=path else{return Ok(())};
    fs::create_dir_all(path.parent().ok_or(io::Error::other("settings directory"))?)?;
    let tmp=path.with_extension(format!("tmp-{}",std::process::id()));
    let result=(||{let mut f=fs::File::create(&tmp)?;
        writeln!(f,"{}",mode.storage())?;f.sync_all()?;drop(f);
        if unsafe{MoveFileExW(native(&tmp).as_ptr(),native(path).as_ptr(),1|8)}==0{return Err(io::Error::last_os_error())}Ok(())})();
    if result.is_err(){let _=fs::remove_file(&tmp);}result
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct Totals{pub up:u64,pub down:u64}
pub struct Traffic{up:AtomicU64,down:AtomicU64}
impl Traffic{
    pub const fn new()->Self{Self{up:AtomicU64::new(0),down:AtomicU64::new(0)}}
    pub fn sent(&self,n:usize){self.up.fetch_add(n as u64,Ordering::Relaxed);}
    pub fn received(&self,n:usize){self.down.fetch_add(n as u64,Ordering::Relaxed);}
    pub fn totals(&self)->Totals{Totals{up:self.up.load(Ordering::Relaxed),down:self.down.load(Ordering::Relaxed)}}
}
pub static ACCOUNT_PAYLOAD:Traffic=Traffic::new();
#[derive(Clone,Copy,Debug,Default,PartialEq)]
pub struct Rates{pub up:u64,pub down:u64}
pub struct RateMeter{last:Totals,at:Instant}
impl RateMeter{
    pub fn new(at:Instant,last:Totals)->Self{Self{last,at}}
    pub fn sample(&mut self,at:Instant,total:Totals)->Option<Rates>{
        let elapsed=at.saturating_duration_since(self.at);
        if elapsed<Duration::from_millis(250){return None}
        let rate=|current:u64,prior:u64| (u128::from(current.wrapping_sub(prior))*1_000_000_000/elapsed.as_nanos()).min(u128::from(u64::MAX)) as u64;
        let out=Rates{up:rate(total.up,self.last.up),down:rate(total.down,self.last.down)};
        self.last=total;self.at=at;Some(out)
    }
}
pub fn format_rate(n:u64)->String{
    if n<1024{format!("{n} Б/с")}else if n<1024*1024{format!("{:.1} КиБ/с",n as f64/1024.)}else{format!("{:.1} МиБ/с",n as f64/1048576.)}
}
pub fn ram_label(bytes:Option<usize>)->String{
    match bytes{Some(n)=>format!("ОЗУ Takt: {:.1} МиБ",n as f64/1048576.),None=>"ОЗУ Takt: —".into()}
}
pub fn net_label(r:Rates)->String{format!("Сеть Takt · данные приложения: ↑ {}   ↓ {}",format_rate(r.up),format_rate(r.down))}
/// Slower local drawing only, while preserving a dirty latest-frame latch.
/// Critical media/permission state and ordinary Win32 controls are never gated.
pub struct PaintGate{dirty:bool,last:Option<Instant>}
impl PaintGate{
    pub fn new()->Self{Self{dirty:false,last:None}}
    pub fn update(&mut self,now:Instant,changed:bool,conserve:bool,hidden:bool,assistance:bool)->bool{
        self.dirty|=changed;
        if !self.dirty{return false}
        if hidden&&!assistance{return false}
        if conserve&&!assistance&&self.last.is_some_and(|t|now.duration_since(t)<Duration::from_millis(125)){return false}
        self.dirty=false;self.last=Some(now);true
    }
}
/// Auto only: background when minimized, or covered by a fullscreen window
/// on this monitor. Never inspect process title/executable or modify another app.
pub unsafe fn hidden_or_covered(w:H)->bool{
    if win::IsIconic(w)!=0{return true}
    let fg=win::GetForegroundWindow();
    if fg==0||fg==w||fg==win::GetShellWindow(){return false}
    let monitor=win::MonitorFromWindow(w,2);
    if monitor==0||win::MonitorFromWindow(fg,2)!=monitor{return false}
    let mut class=[0u16;32];let n=win::GetClassNameW(fg,class.as_mut_ptr(),class.len() as i32).max(0) as usize;
    if ["WorkerW","Progman","Shell_TrayWnd","Shell_SecondaryTrayWnd"].iter().any(|s|class[..n].iter().copied().eq(s.encode_utf16())){return false}
    let mut info=MonitorInfo{size:std::mem::size_of::<MonitorInfo>() as u32,..Default::default()};
    let mut r=Rect::default();
    if win::GetMonitorInfoW(monitor,&mut info)==0||win::GetWindowRect(fg,&mut r)==0{return false}
    let m=info.monitor;r.left<=m.left&&r.top<=m.top&&r.right>=m.right&&r.bottom>=m.bottom
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn exact_payload_rates_and_idle_and_working_set(){
        let counter=Traffic::new();let now=Instant::now();let mut meter=RateMeter::new(now,counter.totals());
        // Simulate independent audio/visual/HTTP workers, lengths only.
        std::thread::scope(|s|{for (up,down) in [(645,657),(10240,20480),(127,300)]{
            let c=&counter;s.spawn(move||{c.sent(up);c.received(down);});
        }});
        assert_eq!(meter.sample(now+Duration::from_secs(2),counter.totals()),Some(Rates{up:5506,down:10718}));
        assert_eq!(meter.sample(now+Duration::from_secs(3),counter.totals()),Some(Rates::default()));
        assert_eq!(format_rate(1024),"1.0 КиБ/с");assert_eq!(ram_label(Some(2*1048576)),"ОЗУ Takt: 2.0 МиБ");
        let ram=unsafe{crate::win::working_set()}.expect("working-set API");assert!(ram>0);
        println!("Takt test process working set: {:.2} MiB; exact synthetic application rate and idle zero verified",ram as f64/1048576.);
    }
    #[test]fn mode_is_persistent_and_repaint_is_bounded_but_assistance_exempt(){
        assert!(!GameMode::Off.effective(true));assert!(GameMode::On.effective(false));assert!(!GameMode::Auto.effective(false));assert!(GameMode::Auto.effective(true));
        let dir=std::env::temp_dir().join(format!("takt-perf-{}-test",std::process::id()));let f=dir.join("mode");
        save(Some(&f),GameMode::On).unwrap();assert_eq!(load(Some(&f)),GameMode::On);
        save(Some(&f),GameMode::Off).unwrap();assert_eq!(load(Some(&f)),GameMode::Off);
        fs::write(&f,"bad").unwrap();assert_eq!(load(Some(&f)),GameMode::Auto);fs::remove_file(&f).unwrap();fs::remove_dir(&dir).unwrap();
        let now=Instant::now();let (mut normal,mut game,mut assist,mut hidden)=(PaintGate::new(),PaintGate::new(),PaintGate::new(),PaintGate::new());
        let mut counts=[0;4];for n in 0..100{
            let t=now+Duration::from_millis(33*n);
            for (i,(gate,on,hide,help)) in [(&mut normal,false,false,false),(&mut game,true,false,false),(&mut assist,true,false,true),(&mut hidden,true,true,false)].into_iter().enumerate(){
                counts[i]+=usize::from(gate.update(t,true,on,hide,help));
            }
        }
        assert_eq!(counts,[100,25,100,0]);assert!(hidden.update(now+Duration::from_secs(4),false,true,false,false));
        println!("Synthetic 3.3 s frame paints: normal {}, game {}, assistance {}, covered {}",counts[0],counts[1],counts[2],counts[3]);
    }
}

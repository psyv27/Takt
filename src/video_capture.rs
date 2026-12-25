//! Explicitly selected Windows capture target. Enumeration is metadata-only.
//! A window is rendered directly with PrintWindow; never read the desktop
//! rectangle as fallback for a window (which would reveal other applications).
use crate::{screen::Frame,video_camera::{self,CameraInfo,CameraReader},video_codec,win::{H,Rect,Point}};
use std::{ffi::c_void,ptr::{null,null_mut},slice,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};

#[derive(Clone,Debug)]
pub enum Target{
    Camera(CameraInfo),
    Monitor{monitor:H,device:String,rect:Rect},
    Window{window:H,pid:u32,class:String,title:String,width:u32,height:u32},
}
impl Target{
    pub fn label(&self)->String{match self{
        Self::Camera(c)=>c.name.clone(),
        Self::Monitor{device,rect,..}=>format!("Экран {} · {}×{}",device.trim_start_matches(r"\\.\DISPLAY"),rect.right-rect.left,rect.bottom-rect.top),
        Self::Window{title,..}=>format!("Окно · {title}"),
    }}
    /// Recheck monitor count, native physical bounds and original display identity.
    pub fn single_full_monitor(&self)->Option<Rect>{
        let Target::Monitor{monitor,device,rect}=self else{return None};
        unsafe{
            if crate::win::GetSystemMetrics(80)!=1||rect.left!=0||rect.top!=0||
                rect.right!=crate::win::GetSystemMetrics(0)||rect.bottom!=crate::win::GetSystemMetrics(1){return None}
            let (d,r)=monitor_info(*monitor)?;
            (&d==device&&same_rect(r,*rect)).then_some(r)
        }
    }
    pub fn camera(&self)->bool{matches!(self,Self::Camera(_))}
    pub fn size(&self)->Option<(u32,u32)>{match self{Self::Camera(_)=>None,Self::Monitor{rect,..}=>rect_size(*rect),Self::Window{width,height,..}=>Some((*width,*height))}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Profile{Auto,Economy,Balanced,High,Compatibility}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Plan{pub width:u32,pub height:u32,pub fps:u8,pub kbps:u32,pub wire:video_codec::WireProfile}
impl Profile{
    pub fn next(self,version:u8)->Self{
        if version==1{return match self{Self::Economy=>Self::Compatibility,_=>Self::Economy}}
        match self{Self::Auto=>Self::Economy,Self::Economy=>Self::Balanced,Self::Balanced=>Self::High,Self::High=>Self::Compatibility,Self::Compatibility=>Self::Auto}
    }
    pub fn plan(self,version:u8,camera:bool)->Plan{
        use video_codec::WireProfile::*;
        let(w,h,fps,kbps,wire)=match (self,version,camera){
            (Self::Economy,_,_)=>(320,180,3,256,Legacy),
            (Self::Compatibility,_,_)|(_,1,_)=>(640,360,5,620,Legacy),
            (Self::Auto,_,_)=>(640,360,8,960,Motion),
            (Self::Balanced,_,_)=>(854,480,10,1150,Motion),
            (Self::High,_,true)=>(960,540,12,1240,Motion),
            (Self::High,_,false)=>(1280,720,8,1240,Screen),
        };
        Plan{width:w,height:h,fps,kbps,wire}
    }
    pub fn title(self,version:u8)->&'static str{
        if version==1&&self!=Self::Economy{return "Совместимость";}
        match self{Self::Auto=>"Авто · 360p/8",Self::Economy=>"Эконом · 180p/3",Self::Balanced=>"Плавно · 480p/10",Self::High=>"Детали · до 720p",Self::Compatibility=>"Совместимость"}
    }
    pub fn label(self,version:u8,camera:bool)->String{
        let p=self.plan(version,camera);
        format!("до {}p/{} кадр/с · {} кбит/с · {}",p.height,p.fps,p.kbps,if p.wire==video_codec::WireProfile::Legacy{"совместимо со старыми"}else{"только новые клиенты"})
    }
}
fn fit_plan(w:u32,h:u32,p:Plan)->Option<(u32,u32)>{
    let (bw,bh)=if h>w{(p.height,p.width)}else{(p.width,p.height)};
    let size=video_codec::fit(w,h,bw,bh)?;
    p.wire.dimensions(size.0,size.1).then_some(size)
}
#[repr(C)] struct MonitorEx{size:u32,monitor:Rect,work:Rect,flags:u32,device:[u16;32]}
#[repr(C)] struct BitmapInfo{size:u32,width:i32,height:i32,planes:u16,bits:u16,compression:u32,image_size:u32,xppm:i32,yppm:i32,used:u32,important:u32,colors:[u32;1]}
#[link(name="user32")]
extern "system"{
    fn EnumDisplayMonitors(dc:H,clip:*const Rect,cb:unsafe extern "system" fn(H,H,*mut Rect,isize)->i32,data:isize)->i32;
    fn EnumWindows(cb:unsafe extern "system" fn(H,isize)->i32,data:isize)->i32;
    fn IsWindow(w:H)->i32;
    fn IsWindowVisible(w:H)->i32;
    fn IsHungAppWindow(w:H)->i32;
    fn IsIconic(w:H)->i32;
    fn GetWindowRect(w:H,r:*mut Rect)->i32;
    fn GetWindowThreadProcessId(w:H,pid:*mut u32)->u32;
    fn GetWindowTextW(w:H,s:*mut u16,len:i32)->i32;
    fn GetClassNameW(w:H,s:*mut u16,len:i32)->i32;
    fn GetWindowDisplayAffinity(w:H,affinity:*mut u32)->i32;
    fn PrintWindow(w:H,dc:H,flags:u32)->i32;
    fn GetDC(w:H)->H;
    fn ReleaseDC(w:H,dc:H)->i32;
    fn FillRect(dc:H,r:*const Rect,b:H)->i32;
}
#[link(name="kernel32")]
extern "system"{fn GetCurrentProcessId()->u32;}
#[link(name="gdi32")]
extern "system"{
    fn CreateCompatibleDC(dc:H)->H;
    fn DeleteDC(dc:H)->i32;
    fn CreateDIBSection(dc:H,info:*const BitmapInfo,usage:u32,bits:*mut *mut c_void,section:H,offset:u32)->H;
    fn CreateCompatibleBitmap(dc:H,w:i32,h:i32)->H;
    fn SelectObject(dc:H,o:H)->H;
    fn DeleteObject(o:H)->i32;
    fn StretchBlt(dst:H,dx:i32,dy:i32,dw:i32,dh:i32,src:H,sx:i32,sy:i32,sw:i32,sh:i32,rop:u32)->i32;
    fn SetStretchBltMode(dc:H,mode:i32)->i32;
    fn SetBrushOrgEx(dc:H,x:i32,y:i32,old:*mut Point)->i32;
    fn GdiFlush()->i32;
    fn GetStockObject(id:i32)->H;
}
fn rect_size(r:Rect)->Option<(u32,u32)>{
    let w=r.right.checked_sub(r.left)?;let h=r.bottom.checked_sub(r.top)?;
    (w>0&&h>0&&w<=8192&&h<=8192).then_some((w as u32,h as u32))
}
fn same_rect(a:Rect,b:Rect)->bool{a.left==b.left&&a.top==b.top&&a.right==b.right&&a.bottom==b.bottom}
fn read_utf16(buf:&[u16])->String{String::from_utf16_lossy(&buf[..buf.iter().position(|v|*v==0).unwrap_or(buf.len())])}
unsafe fn monitor_info(m:H)->Option<(String,Rect)>{
    let mut info:MonitorEx=std::mem::zeroed();info.size=std::mem::size_of::<MonitorEx>() as u32;
    if crate::win::GetMonitorInfoW(m,(&mut info as *mut MonitorEx).cast())==0{return None}
    rect_size(info.monitor)?;Some((read_utf16(&info.device),info.monitor))
}
unsafe fn window_info(w:H)->Option<(u32,String,String,u32,u32)>{
    if IsWindow(w)==0||IsWindowVisible(w)==0||IsIconic(w)!=0||IsHungAppWindow(w)!=0{return None}
    let mut pid=0u32;GetWindowThreadProcessId(w,&mut pid);
    if pid==0||pid==GetCurrentProcessId(){return None}
    let mut title=[0u16;512];let mut class=[0u16;128];
    if GetWindowTextW(w,title.as_mut_ptr(),title.len() as i32)<=0||GetClassNameW(w,class.as_mut_ptr(),class.len() as i32)<=0{return None}
    let (title,class)=(read_utf16(&title),read_utf16(&class));
    if title.trim().is_empty()||matches!(class.as_str(),"Shell_TrayWnd"|"Progman"|"WorkerW"|"Windows.UI.Core.CoreWindow"){return None}
    let mut affinity=0; if GetWindowDisplayAffinity(w,&mut affinity)!=0&&affinity!=0{return None}
    let mut r=Rect::default();if GetWindowRect(w,&mut r)==0{return None}
    let (w,h)=rect_size(r)?;
    if w<96||h<96||w>4096||h>2160||w*h>8_847_360{return None}
    Some((pid,class,title,w,h))
}
unsafe extern "system" fn monitor_cb(m:H,_dc:H,_rect:*mut Rect,data:isize)->i32{
    let list=&mut *(data as *mut Vec<Target>);if list.len()>=16{return 0}
    if let Some((device,rect))=monitor_info(m){list.push(Target::Monitor{monitor:m,device,rect});}1
}
unsafe extern "system" fn window_cb(w:H,data:isize)->i32{
    let list=&mut *(data as *mut Vec<Target>);if list.len()>=80{return 0}
    if let Some((pid,class,title,width,height))=window_info(w){list.push(Target::Window{window:w,pid,class,title,width,height});}1
}
pub fn screens()->Vec<Target>{
    unsafe{let mut list=Vec::new();let data=(&mut list as *mut Vec<Target>) as isize;
        EnumDisplayMonitors(0,null(),monitor_cb,data);EnumWindows(window_cb,data);list}
}
pub fn cameras()->Result<Vec<Target>,&'static str>{Ok(video_camera::list()?.into_iter().map(Target::Camera).collect())}
struct DC(H);impl Drop for DC{fn drop(&mut self){unsafe{DeleteDC(self.0);}}}
struct Desk(H);impl Drop for Desk{fn drop(&mut self){unsafe{ReleaseDC(0,self.0);}}}
struct Bitmap(H);impl Drop for Bitmap{fn drop(&mut self){unsafe{DeleteObject(self.0);}}}
struct Select(H,H);impl Drop for Select{fn drop(&mut self){unsafe{SelectObject(self.0,self.1);}}}
unsafe fn dc(src:H)->Option<DC>{let h=CreateCompatibleDC(src);(h!=0).then_some(DC(h))}
unsafe fn select(d:H,b:H)->Option<Select>{let old=SelectObject(d,b);(old!=0&&old!=usize::MAX).then_some(Select(d,old))}
unsafe fn scaled_frame(src:H,sx:i32,sy:i32,sw:u32,sh:u32,w:u32,h:u32,rop:u32)->Option<Frame>{
    if !video_codec::dimensions_ok(w,h){return None}
    let dst=dc(src)?;let n=(w*h*4) as usize;
    let info=BitmapInfo{size:40,width:w as i32,height:-(h as i32),planes:1,bits:32,compression:0,image_size:n as u32,xppm:0,yppm:0,used:0,important:0,colors:[0]};
    let mut bits=null_mut();let b=CreateDIBSection(src,&info,0,&mut bits,0,0);
    if b==0{return None}let b=Bitmap(b);if bits.is_null(){return None}
    std::ptr::write_bytes(bits.cast::<u8>(),0,n);
    let _selection=select(dst.0,b.0)?;
    SetStretchBltMode(dst.0,4);SetBrushOrgEx(dst.0,0,0,null_mut());
    if StretchBlt(dst.0,0,0,w as i32,h as i32,src,sx,sy,sw as i32,sh as i32,rop)==0||GdiFlush()==0{return None}
    Frame::from_bgrx(w,h,Box::from(slice::from_raw_parts(bits.cast::<u8>(),n)))
}
fn capture_screen(target:&Target,size:(u32,u32))->Result<Frame,&'static str>{
    unsafe{
        let source=GetDC(0);if source==0{return Err("Экран недоступен.")}
        let desk=Desk(source);
        let frame=match target{
            Target::Monitor{monitor,device,rect}=>{
                let (name,now)=monitor_info(*monitor).ok_or("Выбранный экран отключён.")?;
                if &name!=device||!same_rect(now,*rect){return Err("Конфигурация экрана изменилась. Выберите экран снова.")}
                let (sw,sh)=rect_size(now).ok_or("Нет размера экрана.")?;
                let frame=scaled_frame(desk.0,now.left,now.top,sw,sh,size.0,size.1,0x40cc0020);
                if !monitor_info(*monitor).is_some_and(|(d,r)|&d==device&&same_rect(r,*rect)){return Err("Конфигурация экрана изменилась. Захват остановлен.")}
                frame
            }
            Target::Window{window,pid,class,title,width,height}=>{
                let (np,nc,nt,w,h)=window_info(*window).ok_or("Выбранное окно закрыто или свёрнуто.")?;
                if (np,&nc,&nt,w,h)!=(*pid,class,title,*width,*height){return Err("Выбранное окно изменилось. Выберите его снова.")}
                let d=dc(desk.0).ok_or("Не удалось подготовить окно.")?;
                let b=CreateCompatibleBitmap(desk.0,w as i32,h as i32);
                if b==0{return Err("Не удалось подготовить окно.")}
                let b=Bitmap(b);let _sel=select(d.0,b.0).ok_or("Не удалось подготовить окно.")?;
                FillRect(d.0,&Rect{left:0,top:0,right:w as i32,bottom:h as i32},GetStockObject(4)); // BLACK_BRUSH
                if PrintWindow(*window,d.0,2)==0{return Err("Приложение не разрешает захват окна.")}
                // Revalidate target after the call (including title, dimensions,
                // identity, visibility) before the pixels can leave this worker.
                let valid=window_info(*window).is_some_and(|(np,nc,nt,nw,nh)|(np,&nc,&nt,nw,nh)==(*pid,class,title,*width,*height));
                if !valid{return Err("Выбранное окно изменилось. Захват остановлен.")}
                scaled_frame(d.0,0,0,w,h,size.0,size.1,0x00cc0020)
            }
            Target::Camera(_)=>None,
        };
        frame.ok_or("Не удалось получить кадр. Захват остановлен.")
    }
}
#[derive(Default)]
struct Slot{latest:Option<Arc<Frame>>,done:bool,error:Option<&'static str>,fps_x10:u32,captured:Option<Instant>}
pub struct Preview{cancel:Arc<AtomicBool>,slot:Arc<Mutex<Slot>>,pub plan:Plan,pub target:Target,auto_profile:bool,conserve:Arc<AtomicBool>}
impl Preview{
    /// Local button only; caller must have selected target and shown the
    /// capture disclosure. No network here. A stopped generation cannot
    /// publish a late frame even if a driver completes slowly.
    pub fn start(target:Target,profile:Profile,version:u8)->Result<Self,&'static str>{
        let plan=profile.plan(version,target.camera());
        let cancel=Arc::new(AtomicBool::new(false));let slot=Arc::new(Mutex::new(Slot::default()));
        let c=cancel.clone();let s=slot.clone();let t=target.clone();let conserve=Arc::new(AtomicBool::new(false));let savings=conserve.clone();
        thread::Builder::new().name("takt-video-capture".into()).spawn(move||{
            let result=produce(&t,plan,&c,&s,&savings);
            let mut state=s.lock().unwrap();state.latest=None;state.done=true;
            if !c.load(Ordering::Acquire){state.error=result.err();}
        }).map_err(|_|"Не удалось запустить захват.")?;
        Ok(Self{cancel,slot,plan,target,auto_profile:profile==Profile::Auto,conserve})
    }
    #[cfg(test)]
    pub fn fixture(target:Target,profile:Profile,frame:Frame)->Self{
        Self{cancel:Arc::new(AtomicBool::new(false)),slot:Arc::new(Mutex::new(Slot{latest:Some(Arc::new(frame)),done:false,error:None,fps_x10:0,captured:Some(Instant::now())})),plan:profile.plan(1,target.camera()),target,auto_profile:profile==Profile::Auto,conserve:Arc::new(AtomicBool::new(false))}
    }
    /// Manual presets keep their declared cadence; Auto may save capture work.
    pub fn set_conserve(&self,on:bool){self.conserve.store(on&&self.auto_profile,Ordering::Release);}
    pub fn conserving(&self)->bool{self.conserve.load(Ordering::Acquire)}
    pub fn stop(&self){self.cancel.store(true,Ordering::Release);self.slot.lock().unwrap().latest=None;}
    pub fn frame(&self)->Option<Arc<Frame>>{
        if self.cancel.load(Ordering::Acquire){return None}
        self.slot.lock().unwrap().latest.clone()
    }
    pub fn frame_time(&self)->Option<(Arc<Frame>,Instant)>{
        if self.stopping(){return None}let s=self.slot.lock().unwrap();Some((s.latest.clone()?,s.captured?))
    }
    pub fn recent(&self)->bool{!self.stopping()&&self.slot.lock().unwrap().captured.is_some_and(|t|t.elapsed()<=Duration::from_millis(1100))}
    pub fn fps_x10(&self)->u32{self.slot.lock().unwrap().fps_x10}
    pub fn done(&self)->bool{self.slot.lock().unwrap().done}
    pub fn error(&self)->Option<&'static str>{self.slot.lock().unwrap().error}
    pub fn stopping(&self)->bool{self.cancel.load(Ordering::Acquire)}
}
impl Drop for Preview{fn drop(&mut self){self.stop();}}
fn capture_period(fps:u8,conserve:bool)->Duration{Duration::from_secs_f64(1.0/f64::from(if conserve{fps.min(4)}else{fps}.max(1)))}
fn produce(target:&Target,plan:Plan,cancel:&AtomicBool,slot:&Mutex<Slot>,conserve:&AtomicBool)->Result<(),&'static str>{
    let camera=if let Target::Camera(info)=target{Some(CameraReader::open(info,(plan.width,plan.height),plan.fps,cancel)?)}else{None};
    let mut size=target.size().and_then(|(sw,sh)|fit_plan(sw,sh,plan));
    let mut period=capture_period(plan.fps,conserve.load(Ordering::Acquire));
    let mut next=Instant::now();let mut measure=next;let mut frames=0u32;let mut fps_x10=0;
    while !cancel.load(Ordering::Acquire){
        let frame=if let Some(camera)=&camera{
            let Some(raw)=camera.next(cancel)?else{break};
            let (rw,rh)=raw.dimensions();let (ow,oh)=*size.get_or_insert(fit_plan(rw,rh,plan).ok_or("Неверный размер камеры.")?);
            if (rw,rh)==(ow,oh){raw}else{video_codec::resize(&raw,ow,oh).ok_or("Ошибка масштабирования камеры.")?}
        }else{capture_screen(target,size.ok_or("Неверный размер источника.")?)?};
        if cancel.load(Ordering::Acquire){break}
        frames+=1;let now=Instant::now();if now.duration_since(measure)>=Duration::from_secs(1){
            fps_x10=(frames as f64*10.0/now.duration_since(measure).as_secs_f64()).round() as u32;
            frames=0;measure=now;
        }
        if let Ok(mut s)=slot.try_lock(){if !cancel.load(Ordering::Acquire){s.latest=Some(Arc::new(frame));s.fps_x10=fps_x10;s.captured=Some(now);}}
        let wanted=capture_period(plan.fps,conserve.load(Ordering::Acquire));
        if wanted!=period{period=wanted;next=now+period;}else{next+=period;if now>next+period{next=now+period;}}
        // Accurate 8/10/12 fps scheduling, without burst catch-up or a busy loop.
        while !cancel.load(Ordering::Acquire){
            // Resume full cadence immediately when permission/control needs
            // responsive frames, rather than finish a long game-mode sleep.
            let wanted=capture_period(plan.fps,conserve.load(Ordering::Acquire));
            if wanted<period{period=wanted;next=next.min(now+period);}
            let remaining=next.saturating_duration_since(Instant::now());if remaining==Duration::ZERO{break}
            thread::sleep(remaining.min(Duration::from_millis(8)));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn automatic_game_mode_reduces_capture_work_without_changing_plan(){
        let plan=Profile::Auto.plan(2,false);assert_eq!(plan.fps,8);
        assert_eq!(capture_period(plan.fps,false),Duration::from_millis(125));
        assert_eq!(capture_period(plan.fps,true),Duration::from_millis(250));
        let f=Frame::from_bgrx(320,180,vec![0;320*180*4].into_boxed_slice()).unwrap();
        let t=Target::Monitor{monitor:0,device:"fixture".into(),rect:Rect{left:0,top:0,right:640,bottom:360}};
        let auto=Preview::fixture(t.clone(),Profile::Auto,f);
        auto.set_conserve(true);assert!(auto.conserving());auto.set_conserve(false);assert!(!auto.conserving());
        let manual=Preview::fixture(t,Profile::High,Frame::from_bgrx(320,180,vec![0;320*180*4].into_boxed_slice()).unwrap());
        manual.set_conserve(true);assert!(!manual.conserving());
        println!("Auto capture scheduling: 8 -> 4 fps; manual profile unchanged, control can resume immediately.");
    }
    #[test]fn measured_synthetic_auto_capture_budget(){
        let plan=Profile::Auto.plan(2,false);
        let run=|on|{let step=capture_period(plan.fps,on);let start=Instant::now();let mut next=start;let mut n=0u32;
            while start.elapsed()<Duration::from_secs(2){
                let frame=crate::video_quality::synthetic_moving(320,180,n);
                assert!(video_codec::encode(&frame,55).is_some());n+=1;
                next+=step;thread::sleep(next.saturating_duration_since(Instant::now()));
            }n};
        let normal=run(false);let game=run(true);
        println!("Native synthetic capture/encode in 2s: normal {normal}, game {game}; no hardware capture.");
        assert!(normal>=12&&game>=6&&game*3<=normal*2);
    }
    #[test]fn metadata_no_capture_and_profile_caps(){
        // Metadata only, never call Preview::start/capture_screen here.
        let targets=screens();println!("Screen/window chooser metadata count: {} (no captures)",targets.len());
        for p in [Profile::Auto,Profile::Economy,Profile::Balanced,Profile::High,Profile::Compatibility]{
            for version in [1,2]{for camera in [false,true]{
                let p=p.plan(version,camera);
                assert!(p.wire.dimensions(p.width,p.height)&&p.fps<=p.wire.max_fps()&&p.kbps*1000/8<=p.wire.rate());
                if version==1{assert_eq!(p.wire,video_codec::WireProfile::Legacy);}
                if camera{assert_ne!(p.wire,video_codec::WireProfile::Screen);}
            }}

        }
        assert_eq!(rect_size(Rect{left:-1920,top:0,right:0,bottom:1080}),Some((1920,1080)));
    }
}

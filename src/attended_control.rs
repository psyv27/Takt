//! Attended, locally armed control of ONE ordinary foreground application.
//! No service, elevation, hooks, credential reads, clipboard or background input.
//! The network worker never calls SendInput. Raw Input reports physical activity
//! only while armed; we discard notifications without reading their contents.
use crate::{media_protocol::DesktopEvent,win::{self,H,Point,Rect}};
use std::{ffi::c_void,mem::{size_of,zeroed},ptr::null_mut,sync::atomic::{AtomicBool,Ordering}};

#[repr(C)] struct RawDevice{page:u16,usage:u16,flags:u32,target:H}
#[repr(C)] struct GuiInfo{size:u32,flags:u32,active:H,focus:H,capture:H,menu:H,move_size:H,caret:H,area:Rect}
#[repr(C)] #[derive(Clone,Copy)] struct Mouse{dx:i32,dy:i32,data:u32,flags:u32,time:u32,extra:usize}
#[repr(C)] #[derive(Clone,Copy)] struct Key{vk:u16,scan:u16,flags:u32,time:u32,extra:usize}
#[repr(C)] #[derive(Clone,Copy)] union InputData{mouse:Mouse,key:Key}
#[repr(C)] #[derive(Clone,Copy)] struct Input{kind:u32,data:InputData}
const MARKER:usize=0x54414b545f4c4f43;
#[link(name="user32")] extern "system"{
    fn RegisterRawInputDevices(dev:*const RawDevice,count:u32,size:u32)->i32;
    fn GetRegisteredRawInputDevices(dev:*mut RawDevice,count:*mut u32,size:u32)->u32;
    fn PeekMessageW(msg:*mut win::Msg,w:H,min:u32,max:u32,remove:u32)->i32;
    fn OpenInputDesktop(flags:u32,inherit:i32,access:u32)->H;
    fn CloseDesktop(d:H)->i32;
    fn GetThreadDesktop(thread:u32)->H;
    fn GetUserObjectInformationW(h:H,index:i32,buf:*mut c_void,n:u32,needed:*mut u32)->i32;
    fn GetWindowThreadProcessId(w:H,pid:*mut u32)->u32;
    fn GetGUIThreadInfo(thread:u32,info:*mut GuiInfo)->i32;
    fn GetAncestor(w:H,flags:u32)->H;
    fn IsWindow(w:H)->i32;
    fn IsWindowVisible(w:H)->i32;
    fn IsHungAppWindow(w:H)->i32;
    fn GetWindowLongPtrW(w:H,index:i32)->isize;
    fn GetWindowDisplayAffinity(w:H,affinity:*mut u32)->i32;
    fn WindowFromPoint(p:Point)->H;
    fn GetAsyncKeyState(key:i32)->i16;
    fn SendInput(n:u32,input:*const Input,size:i32)->u32;
    fn SetWinEventHook(min:u32,max:u32,module:H,callback:unsafe extern "system" fn(H,u32,H,i32,i32,u32,u32),pid:u32,thread:u32,flags:u32)->H;
    fn UnhookWinEvent(hook:H)->i32;
}
#[link(name="kernel32")] extern "system"{
    fn GetCurrentProcessId()->u32;
    fn GetCurrentThreadId()->u32;
    fn GetCurrentProcess()->H;
    fn OpenProcess(access:u32,inherit:i32,pid:u32)->H;
    fn CloseHandle(h:H)->i32;
    fn WaitForSingleObject(h:H,millis:u32)->u32;
    fn QueryFullProcessImageNameW(h:H,flags:u32,name:*mut u16,size:*mut u32)->i32;
    fn GetProcessInformation(h:H,class:u32,data:*mut c_void,size:u32)->i32;
    fn ProcessIdToSessionId(pid:u32,session:*mut u32)->i32;
    fn WTSGetActiveConsoleSessionId()->u32;
}
#[link(name="advapi32")] extern "system"{
    fn OpenProcessToken(process:H,access:u32,token:*mut H)->i32;
    fn GetTokenInformation(token:H,class:u32,data:*mut c_void,len:u32,needed:*mut u32)->i32;
    fn IsValidSid(sid:*const c_void)->i32;
    fn EqualSid(a:*const c_void,b:*const c_void)->i32;
    fn GetSidSubAuthorityCount(sid:*const c_void)->*const u8;
    fn GetSidSubAuthority(sid:*const c_void,n:u32)->*const u32;
}
// Portable Rust's minimal Windows import libraries do not include these
// two system DLLs. Load ONLY from System32, with exact typed exports.
type WtsQuery=unsafe extern "system" fn(H,u32,u32,*mut *mut c_void,*mut u32)->i32;
type WtsFree=unsafe extern "system" fn(*mut c_void);
type DwmQuery=unsafe extern "system" fn(H,u32,*mut c_void,u32)->i32;
unsafe fn wts_functions()->Option<(WtsQuery,WtsFree)>{
    static F:std::sync::OnceLock<Option<(usize,usize)>>=std::sync::OnceLock::new();
    let (q,f)=(*F.get_or_init(||{
        let d=win::LoadLibraryExW(crate::wide("wtsapi32.dll").as_ptr(),0,0x800);
        if d==0{return None}
        let q=win::GetProcAddress(d,c"WTSQuerySessionInformationW".as_ptr().cast());
        let f=win::GetProcAddress(d,c"WTSFreeMemory".as_ptr().cast());
        (q!=0&&f!=0).then_some((q,f))
    }))?;
    Some((std::mem::transmute(q),std::mem::transmute(f)))
}
unsafe fn dwm_query()->Option<DwmQuery>{
    static F:std::sync::OnceLock<usize>=std::sync::OnceLock::new();
    let f=*F.get_or_init(||{
        let d=win::LoadLibraryExW(crate::wide("dwmapi.dll").as_ptr(),0,0x800);
        if d==0{0}else{win::GetProcAddress(d,c"DwmGetWindowAttribute".as_ptr().cast())}
    });
    if f==0{None}else{Some(std::mem::transmute(f))}
}

struct Owned(H);impl Drop for Owned{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
fn same_rect(a:Rect,b:Rect)->bool{(a.left,a.top,a.right,a.bottom)==(b.left,b.top,b.right,b.bottom)}
fn contains(r:Rect,p:Point)->bool{p.x>=r.left&&p.x<r.right&&p.y>=r.top&&p.y<r.bottom}
fn inside_rect(outer:Rect,r:Rect)->bool{r.right>r.left&&r.bottom>r.top&&r.left>=outer.left&&r.top>=outer.top&&r.right<=outer.right&&r.bottom<=outer.bottom}
fn screen_point(r:Rect,x:u16,y:u16)->Option<Point>{
    let dx=r.right.checked_sub(r.left)?.checked_sub(1)?;let dy=r.bottom.checked_sub(r.top)?.checked_sub(1)?;
    if dx<=0||dy<=0{return None}
    Some(Point{x:r.left+(i64::from(x)*i64::from(dx)/65535) as i32,y:r.top+(i64::from(y)*i64::from(dy)/65535) as i32})
}
unsafe fn name_of(w:H)->String{let mut b=[0u16;256];let n=win::GetClassNameW(w,b.as_mut_ptr(),b.len() as i32);if n<=0{String::new()}else{String::from_utf16_lossy(&b[..n as usize]).to_ascii_lowercase()}}
unsafe fn desktop_name(d:H)->Option<String>{
    if d==0{return None}let mut b=[0u16;128];let mut n=0;
    if GetUserObjectInformationW(d,2,b.as_mut_ptr().cast(),(b.len()*2) as u32,&mut n)==0||n<2||n as usize>b.len()*2{return None}
    Some(String::from_utf16_lossy(&b[..(n as usize/2)-1]))
}
unsafe fn session_active()->bool{
    let mut session=0;if ProcessIdToSessionId(GetCurrentProcessId(),&mut session)==0||session==0||session!=WTSGetActiveConsoleSessionId(){return false}
    let mut buf=null_mut();let mut size=0;
    let Some((query,free))=wts_functions()else{return false};
    if query(0,session,8,&mut buf,&mut size)==0||buf.is_null(){return false}
    let active=size>=4&&*(buf.cast::<u32>())==0;free(buf);
    if !active{return false}
    // The input desktop must be accessible without switching desktops.
    let d=OpenInputDesktop(0,0,0x0001);if d==0{return false}let interactive=desktop_name(d).as_deref()==Some("Default");CloseDesktop(d);
    interactive&&desktop_name(GetThreadDesktop(GetCurrentThreadId())).as_deref()==Some("Default")
}
unsafe fn token(proc:H)->Option<Owned>{let mut t=0;(OpenProcessToken(proc,8,&mut t)!=0&&t!=0).then_some(Owned(t))}
unsafe fn token_data(t:H,class:u32)->Option<Vec<usize>>{
    let mut needed=0;GetTokenInformation(t,class,null_mut(),0,&mut needed);
    if needed==0||needed>4096{return None}
    let mut b=vec![0usize;(needed as usize).div_ceil(size_of::<usize>())];
    (GetTokenInformation(t,class,b.as_mut_ptr().cast(),(b.len()*size_of::<usize>()) as u32,&mut needed)!=0).then_some(b)
}
unsafe fn dword(t:H,class:u32)->Option<u32>{
    let mut val=0u32;let mut n=0;
    (GetTokenInformation(t,class,(&mut val as *mut u32).cast(),4,&mut n)!=0&&n==4).then_some(val)
}
unsafe fn sid(b:&[usize])->Option<*const c_void>{
    let p=(*b.first()?) as *const c_void;
    if p.is_null()||IsValidSid(p)==0{return None}Some(p)
}
unsafe fn normal_token(t:H)->bool{
    if dword(t,20)!=Some(0)||dword(t,26)!=Some(0){return false}
    let Some(b)=token_data(t,25)else{return false};let Some(s)=sid(&b)else{return false};
    let n=GetSidSubAuthorityCount(s);if n.is_null()||*n==0{return false}
    let rid=GetSidSubAuthority(s,u32::from(*n)-1);!rid.is_null()&&(0x2000..0x3000).contains(&*rid)
}
fn unsafe_process(name:&str)->bool{
    let leaf=name.rsplit(['\\','/']).next().unwrap_or("").to_ascii_lowercase();
    leaf.is_empty()||matches!(leaf.as_str(),
        "explorer.exe"|"cmd.exe"|"powershell.exe"|"pwsh.exe"|"powershell_ise.exe"|"windowsterminal.exe"|"wt.exe"|
        "conhost.exe"|"openconsole.exe"|"taskmgr.exe"|"regedit.exe"|"runas.exe"|"mmc.exe"|"control.exe"|
        "systemsettings.exe"|"applicationframehost.exe"|"shellexperiencehost.exe"|"startmenuexperiencehost.exe"|
        "searchhost.exe"|"searchapp.exe"|"textinputhost.exe"|"credentialuibroker.exe"|"consent.exe"|"logonui.exe"|
        "lockapp.exe"|"winlogon.exe"|"services.exe"|"msiexec.exe"|"rundll32.exe"|"mshta.exe"|"wscript.exe"|"cscript.exe"|
        "ssh.exe"|"putty.exe"|"wsl.exe"|"ubuntu.exe"|"bash.exe"|"mintty.exe"|"wezterm-gui.exe"|"alacritty.exe"|
        "securityhealthsystray.exe"|"securityhealthhost.exe"|"sechealthui.exe"|"mstsc.exe"|"msrdc.exe")
}
unsafe fn ordinary_process(pid:u32)->bool{
    if pid==0||pid==GetCurrentProcessId(){return false}
    let Some(own)=token(GetCurrentProcess())else{return false};if !normal_token(own.0){return false}
    let process=OpenProcess(0x1000,0,pid);if process==0{return false}let process=Owned(process);
    let mut protection=0u32;
    if GetProcessInformation(process.0,7,(&mut protection as *mut u32).cast(),4)==0||protection!=0xffff_fffe{return false}
    let Some(other)=token(process.0)else{return false};if !normal_token(other.0)||dword(other.0,12)!=dword(own.0,12){return false}
    let (Some(a),Some(b))=(token_data(own.0,1),token_data(other.0,1))else{return false};
    let (Some(a),Some(b))=(sid(&a),sid(&b))else{return false};if EqualSid(a,b)==0{return false}
    let mut n=1024u32;let mut path=[0u16;1024];
    if QueryFullProcessImageNameW(process.0,0,path.as_mut_ptr(),&mut n)==0||n==0||n as usize>path.len(){return false}
    !unsafe_process(&String::from_utf16_lossy(&path[..n as usize]))
}
unsafe fn safe_window(w:H)->bool{
    if w==0||IsWindow(w)==0||IsWindowVisible(w)==0||win::IsIconic(w)!=0||IsHungAppWindow(w)!=0||w==win::GetShellWindow(){return false}
    let class=name_of(w);
    if class.is_empty()||matches!(class.as_str(),"shell_traywnd"|"shell_secondarytraywnd"|"progman"|"workerw"|"consolewindowclass"|"cascadia_hosting_window_class"|"credential dialog xaml host"|"windows.ui.core.corewindow"){return false}
    let Some(query)=dwm_query()else{return false};let mut cloak=0u32;if query(w,14,(&mut cloak as *mut u32).cast(),4)!=0||cloak!=0{return false}
    let mut affinity=0;
    if GetWindowDisplayAffinity(w,&mut affinity)!=0{return affinity==0}
    // Windows documents failure on unlayered windows; a layered window for
    // which the policy cannot be queried is not eligible.
    GetWindowLongPtrW(w,-20)&0x80000==0
}
unsafe fn overlay_visible(w:H,screen:Rect)->bool{
    let mut r=Rect::default();
    if w==0||IsWindow(w)==0||IsWindowVisible(w)==0||GetWindowLongPtrW(w,-20)&8==0||win::GetWindowRect(w,&mut r)==0||!inside_rect(screen,r){return false}
    let y=(r.top+r.bottom)/2;
    [r.left+5,(r.left+r.right)/2,r.right-5].into_iter().all(|x|GetAncestor(WindowFromPoint(Point{x,y}),2)==w)
}
unsafe fn no_modifiers()->bool{
    // Only modifier/button state, never ordinary key values or data.
    [1,2,4,5,6,0x10,0x11,0x12,0x5b,0x5c].into_iter().all(|k|GetAsyncKeyState(k)>=0)
}
unsafe fn raw_pending(w:H)->bool{let mut msg:win::Msg=zeroed();PeekMessageW(&mut msg,w,0xfe,0xff,0)!=0}
static LOCAL_ACTIVITY:AtomicBool=AtomicBool::new(false);
/// Called for raw input/device-change notification, with no payload access.
#[cfg_attr(test,allow(dead_code))] pub fn local_activity(){LOCAL_ACTIVITY.store(true,Ordering::Release);}
fn devices(w:H,flags:u32)->[RawDevice;2]{[RawDevice{page:1,usage:2,flags,target:w},RawDevice{page:1,usage:6,flags,target:w}]}
unsafe extern "system" fn foreground_changed(_hook:H,_event:u32,_window:H,_object:i32,_child:i32,_thread:u32,_time:u32){
    // No foreground/window metadata retained: any focus transition means
    // the owner must request/arm a new permission.
    local_activity();
}
struct Override{window:H,foreground:H}
impl Override{
    unsafe fn activate(w:H)->Option<Self>{
        // Register only during this local arm, not while sharing generally.
        LOCAL_ACTIVITY.store(false,Ordering::Release);
        let d=devices(w,0x100|0x2000);
        if RegisterRawInputDevices(d.as_ptr(),2,size_of::<RawDevice>() as u32)==0{return None}
        let hook=SetWinEventHook(3,3,0,foreground_changed,0,0,0); // out-of-context notification only
        let guard=Self{window:w,foreground:hook};(hook!=0&&guard.valid()).then_some(guard)
    }
    unsafe fn valid(&self)->bool{
        if self.foreground==0||LOCAL_ACTIVITY.load(Ordering::Acquire)||raw_pending(self.window){return false}
        let mut n=0;if GetRegisteredRawInputDevices(null_mut(),&mut n,size_of::<RawDevice>() as u32)==u32::MAX||!(2..=64).contains(&n){return false}
        let mut list:Vec<RawDevice>=(0..n).map(|_|RawDevice{page:0,usage:0,flags:0,target:0}).collect();
        let got=GetRegisteredRawInputDevices(list.as_mut_ptr(),&mut n,size_of::<RawDevice>() as u32);
        got!=u32::MAX&&got as usize<=list.len()&&[2,6].into_iter().all(|u|list[..got as usize].iter().any(|d|d.page==1&&d.usage==u&&d.target==self.window&&d.flags&0x2100==0x2100))
    }
}
impl Drop for Override{fn drop(&mut self){unsafe{if self.foreground!=0{UnhookWinEvent(self.foreground);}let d=devices(0,1);RegisterRawInputDevices(d.as_ptr(),2,size_of::<RawDevice>() as u32);}}}

#[derive(Clone,Copy)]
struct Bound{root:H,pid:u32,thread:u32,screen:Rect}
impl Bound{
    unsafe fn select(screen:Rect,indicator:H)->Option<Self>{
        if win::GetSystemMetrics(80)!=1||screen.left!=0||screen.top!=0||screen.right!=win::GetSystemMetrics(0)||screen.bottom!=win::GetSystemMetrics(1)||
            !session_active()||!overlay_visible(indicator,screen)||!no_modifiers(){return None}
        let root=win::GetForegroundWindow();if !safe_window(root)||GetAncestor(root,2)!=root{return None}
        let mut pid=0;let thread=GetWindowThreadProcessId(root,&mut pid);if thread==0||!ordinary_process(pid){return None}
        let b=Self{root,pid,thread,screen};b.check(indicator,screen).then_some(b)
    }
    unsafe fn info(&self)->Option<GuiInfo>{
        let mut g:GuiInfo=zeroed();g.size=size_of::<GuiInfo>() as u32;
        if GetGUIThreadInfo(self.thread,&mut g)==0||g.active!=self.root||g.flags&0x1e!=0||g.capture!=0||g.menu!=0||g.move_size!=0{return None}
        Some(g)
    }
    unsafe fn check(&self,indicator:H,screen:Rect)->bool{
        if !same_rect(self.screen,screen)||win::GetSystemMetrics(80)!=1||screen.right!=win::GetSystemMetrics(0)||screen.bottom!=win::GetSystemMetrics(1)||
            win::GetForegroundWindow()!=self.root||!session_active()||!overlay_visible(indicator,screen)||!no_modifiers()||!safe_window(self.root){return false}
        let mut pid=0;if GetWindowThreadProcessId(self.root,&mut pid)!=self.thread||pid!=self.pid||!ordinary_process(pid){return false}
        let Some(info)=self.info()else{return false};
        if info.focus!=0{let mut focus_pid=0;GetWindowThreadProcessId(info.focus,&mut focus_pid);
            if focus_pid!=self.pid||GetAncestor(info.focus,2)!=self.root||password(info.focus){return false}}
        true
    }
    unsafe fn point(&self,x:u16,y:u16)->bool{
        let Some(p)=screen_point(self.screen,x,y)else{return false};let mut client=Rect::default();
        if win::GetClientRect(self.root,&mut client)==0{return false}
        let(mut tl,mut br)=(Point{x:client.left,y:client.top},Point{x:client.right,y:client.bottom});
        if win::ClientToScreen(self.root,&mut tl)==0||win::ClientToScreen(self.root,&mut br)==0{return false}
        let r=Rect{left:tl.x,top:tl.y,right:br.x,bottom:br.y};// Win32 absolute coordinates and DPI rounding can differ by a
        // pixel. Require the full immediate neighbourhood inside the same
        // approved visible app/normal child; never target a boundary.
        for dy in -1..=1{for dx in -1..=1{
            let q=Point{x:p.x+dx,y:p.y+dy};if !contains(r,q)||!contains(self.screen,q){return false}
            let w=WindowFromPoint(q);if w==0||GetAncestor(w,2)!=self.root{return false}
            let mut pid=0;GetWindowThreadProcessId(w,&mut pid);if pid!=self.pid||password(w){return false}
        }}true
    }
    unsafe fn keyboard(&self,text:bool)->bool{
        let Some(g)=self.info()else{return false};let focus=g.focus;
        if focus==0||GetAncestor(focus,2)!=self.root||password(focus){return false}
        let mut pid=0;GetWindowThreadProcessId(focus,&mut pid);if pid!=self.pid{return false}
        // Text is intentionally limited to known ordinary native edit controls.
        // Custom widgets (web password fields/embedded terminals) cannot be
        // reliably examined without reading their private contents.
        let class=name_of(focus);let edit=class=="edit"||class.starts_with("richedit")||class.starts_with("windowsforms10.edit.")||class.starts_with("windowsforms10.richedit");
        if text{edit}else{edit||class=="button"||class.starts_with("windowsforms10.button.")||class=="listbox"||class=="combobox"}
    }
}
unsafe fn password(w:H)->bool{let c=name_of(w);(c=="edit"||c.starts_with("richedit")||c.starts_with("windowsforms10.edit")||c.starts_with("windowsforms10.richedit"))&&GetWindowLongPtrW(w,-16)&0x20!=0}

/// One local lease, bound to the selected HWND/PID and monitor. Dropping it
/// removes raw-input registration. Must be owned by the Win32 UI thread.
pub struct Guard{bound:Bound,indicator:H,over:Override,process:Owned}
impl Guard{
    pub fn can_offer(screen:Rect,indicator:H)->bool{unsafe{
        win::GetSystemMetrics(80)==1&&screen.left==0&&screen.top==0&&screen.right==win::GetSystemMetrics(0)&&screen.bottom==win::GetSystemMetrics(1)&&
            session_active()&&overlay_visible(indicator,screen)&&token(GetCurrentProcess()).is_some_and(|t|normal_token(t.0))
    }}
    pub fn arm(screen:Rect,indicator:H)->Option<Self>{unsafe{
        let bound=Bound::select(screen,indicator)?;
        let process=OpenProcess(0x1000|0x0010_0000,0,bound.pid);
        if process==0{return None}let process=Owned(process);
        if WaitForSingleObject(process.0,0)!=258{return None}
        let over=Override::activate(indicator)?;
        let g=Self{bound,indicator,over,process};g.valid(screen).then_some(g)
    }}
    pub fn valid(&self,screen:Rect)->bool{unsafe{WaitForSingleObject(self.process.0,0)==258&&self.over.valid()&&self.bound.check(self.indicator,screen)}}
    /// Local approval, exact current lease, fresh capture and ack are checked
    /// by caller. This method rechecks local window/session and point/focus.
    pub fn apply(&self,screen:Rect,event:DesktopEvent)->bool{
        if !event.valid()||!self.valid(screen){return false}
        unsafe{
            if let Some((x,y))=event.pos(){if !self.bound.point(x,y){return matches!(event,DesktopEvent::Move(..))}}
            else if !self.bound.keyboard(matches!(event,DesktopEvent::Text(_))){return false}
            let batch=build_inputs(event);
            if !self.valid(screen){return false}
            if let Some((x,y))=event.pos(){if !self.bound.point(x,y){return matches!(event,DesktopEvent::Move(..))}}
            else if !self.bound.keyboard(matches!(event,DesktopEvent::Text(_))){return false}
            if !self.over.valid()||win::GetForegroundWindow()!=self.bound.root{return false}
            let n=SendInput(batch.len() as u32,batch.as_ptr(),size_of::<Input>() as i32) as usize;
            if n!=batch.len(){
                // A partial pair may leave ONE down event. Release precisely
                // that event, never release an unrelated physical key/button.
                if n>0&&n<batch.len(){if let Some(release)=paired_release(batch[n-1]){
                    SendInput(1,&release,size_of::<Input>() as i32);
                }}
                return false
            }
            true
        }
    }
}
fn mouse(x:i32,y:i32,data:u32,flags:u32)->Input{Input{kind:0,data:InputData{mouse:Mouse{dx:x,dy:y,data,flags,time:0,extra:MARKER}}}}
fn key(vk:u16,scan:u16,flags:u32)->Input{Input{kind:1,data:InputData{key:Key{vk,scan,flags,time:0,extra:MARKER}}}}
fn build_inputs(event:DesktopEvent)->Vec<Input>{
    let mut out=Vec::with_capacity(4);
    if let Some((x,y))=event.pos(){out.push(mouse(i32::from(x),i32::from(y),0,0xc001));}
    match event{
        DesktopEvent::Move(..)=>{},
        DesktopEvent::Click(_,_,right)=>{let (down,up)=if right{(8,16)}else{(2,4)};out.push(mouse(0,0,0,down));out.push(mouse(0,0,0,up));}
        DesktopEvent::Scroll(_,_,d)=>out.push(mouse(0,0,(i32::from(d)*120) as u32,0x800)),
        DesktopEvent::Text(c)=>{let mut b=[0u16;2];for &mut u in c.encode_utf16(&mut b){out.push(key(0,u,4));out.push(key(0,u,6));}}
        DesktopEvent::Key(k)=>{let vk=k.virtual_key();let flag=if matches!(vk,0x21..=0x28|0x2e){1}else{0};out.push(key(vk,0,flag));out.push(key(vk,0,flag|2));}
    }out
}
fn paired_release(i:Input)->Option<Input>{unsafe{
    if i.kind==0{let m=i.data.mouse;match m.flags{2=>Some(mouse(0,0,0,4)),8=>Some(mouse(0,0,0,16)),_=>None}}
    else{let k=i.data.key;if k.flags&2==0{Some(key(k.vk,k.scan,k.flags|2))}else{None}}
}}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::media_protocol::Nav;
    #[test]fn bounded_coordinates_and_balanced_batches(){
        let r=Rect{left:0,top:0,right:1920,bottom:1080};
        let p=screen_point(r,65535,65535).unwrap();assert_eq!((p.x,p.y),(1919,1079));
        assert!(screen_point(Rect::default(),0,0).is_none());
        for e in [DesktopEvent::Click(123,456,false),DesktopEvent::Click(1,2,true),DesktopEvent::Text('Я'),DesktopEvent::Text('😎'),DesktopEvent::Key(Nav::ArrowLeft),DesktopEvent::Scroll(0,0,-3),DesktopEvent::Move(1,2)]{
            let inputs=build_inputs(e);assert!(!inputs.is_empty()&&inputs.len()<=4);assert!(paired_release(*inputs.last().unwrap()).is_none());
            for i in inputs.iter().take(inputs.len()-1){if let Some(up)=paired_release(*i){assert!(paired_release(up).is_none());}}
        }
        assert_eq!(size_of::<Input>(),40);
        assert!(unsafe_process(r"C:\Windows\System32\cmd.exe"));assert!(unsafe_process("WINDOWSTERMINAL.EXE"));
        assert!(!unsafe_process("Takt-CI-Target.exe"));
        assert!(DesktopEvent::Text('Я').valid()&&DesktopEvent::Text('😎').valid()&&!DesktopEvent::Text('\n').valid()&&!DesktopEvent::Text('\u{202e}').valid());
    }
    // Hosted synthetic fixture diagnostics only. Print flags and policy-
    // relevant token integrity values, never account/SID names, titles, HWNDs,
    // paths, screen pixels, keys or app data. No changes to production guard.
    unsafe fn integrity_rid(t:H)->Option<u32>{
        let b=token_data(t,25)?;let s=sid(&b)?;
        let n=GetSidSubAuthorityCount(s);if n.is_null()||*n==0{return None}
        let rid=GetSidSubAuthority(s,u32::from(*n)-1);if rid.is_null(){None}else{Some(*rid)}
    }
    unsafe fn diagnose_token(label:&str,t:Option<&Owned>){
        let Some(t)=t else{println!("DESKTOP_DIAG {label} token_open=false");return};
        let t=t.0;let mut linked=0;let mut used=0;
        let linked_available=GetTokenInformation(t,19,(&mut linked as *mut H).cast(),size_of::<H>() as u32,&mut used)!=0&&
            used==size_of::<H>() as u32&&linked!=0;
        let linked_normal=if linked_available{let l=Owned(linked);normal_token(l.0)}else{false};
        println!("DESKTOP_DIAG {label} token_open=true normal={} integrity_rid={:?} elevation={:?} ui_access={:?} linked available={} normal={}",
            normal_token(t),integrity_rid(t),dword(t,20),dword(t,26),linked_available,linked_normal);
    }
    unsafe fn diagnose_hosted_eligibility(hwnd:H,target_pid:u32,target_process:H){
        let own=token(GetCurrentProcess());let other=token(target_process);
        diagnose_token("own",own.as_ref());diagnose_token("target",other.as_ref());
        let same_user=match(&own,&other){
            (Some(a),Some(b))=>match(token_data(a.0,1),token_data(b.0,1)){
                (Some(a),Some(b))=>match(sid(&a),sid(&b)){(Some(a),Some(b))=>EqualSid(a,b)!=0,_=>false},_=>false},_=>false};
        let same_token_session=match(&own,&other){
            (Some(a),Some(b))=>dword(a.0,12).zip(dword(b.0,12)).is_some_and(|(a,b)|a==b),_=>false};
        let mut own_session=0;let mut target_session=0;
        let own_session_ok=ProcessIdToSessionId(GetCurrentProcessId(),&mut own_session)!=0;
        let target_session_ok=ProcessIdToSessionId(target_pid,&mut target_session)!=0;
        let console=WTSGetActiveConsoleSessionId();
        let mut state=None;
        if own_session_ok{if let Some((q,f))=wts_functions(){
            let mut buf=null_mut();let mut bytes=0;
            if q(0,own_session,8,&mut buf,&mut bytes)!=0&&!buf.is_null(){
                if bytes>=4{state=Some(*(buf.cast::<u32>()));}f(buf);
            }
        }}
        let input=OpenInputDesktop(0,0,0x0001);let input_default=if input!=0{let yes=desktop_name(input).as_deref()==Some("Default");CloseDesktop(input);yes}else{false};
        let thread_default=desktop_name(GetThreadDesktop(GetCurrentThreadId())).as_deref()==Some("Default");
        println!("DESKTOP_DIAG session_active={} own_session_query={} own_nonzero={} console_available={} own_on_console={} target_session_query={} same_process_session={} same_token_session={} WTS_state={:?} input_open={} input_default={} thread_default={}",
            session_active(),own_session_ok,own_session_ok&&own_session!=0,console!=u32::MAX,own_session_ok&&own_session==console,
            target_session_ok,own_session_ok&&target_session_ok&&own_session==target_session,same_token_session,state,input!=0,input_default,thread_default);
        let mut protection=0u32;let protection_ok=GetProcessInformation(target_process,7,(&mut protection as *mut u32).cast(),4)!=0;
        println!("DESKTOP_DIAG process same_user={} protection_query={} protection_none={} ordinary_process={} foreground_exact={} monitor_count={} single_monitor={}",
            same_user,protection_ok,protection_ok&&protection==0xffff_fffe,ordinary_process(target_pid),win::GetForegroundWindow()==hwnd,
            win::GetSystemMetrics(80),win::GetSystemMetrics(80)==1);
        let mut cloak=0u32;
        let dwm_query_ok=dwm_query().is_some_and(|q|q(hwnd,14,(&mut cloak as *mut u32).cast(),4)==0);
        let mut affinity=0;
        let affinity_ok=GetWindowDisplayAffinity(hwnd,&mut affinity)!=0;
        let class=name_of(hwnd);
        let excluded_class=matches!(class.as_str(),"shell_traywnd"|"shell_secondarytraywnd"|"progman"|"workerw"|"consolewindowclass"|"cascadia_hosting_window_class"|"credential dialog xaml host"|"windows.ui.core.corewindow");
        println!("DESKTOP_DIAG window safe={} exists={} visible={} iconic={} hung={} shell={} class_nonempty={} class_excluded={} DWM_query={} cloaked={} affinity_query={} protected_affinity={} layered={}",
            safe_window(hwnd),IsWindow(hwnd)!=0,IsWindowVisible(hwnd)!=0,win::IsIconic(hwnd)!=0,IsHungAppWindow(hwnd)!=0,hwnd==win::GetShellWindow(),
            !class.is_empty(),excluded_class,dwm_query_ok,dwm_query_ok&&cloak!=0,affinity_ok,affinity_ok&&affinity!=0,GetWindowLongPtrW(hwnd,-20)&0x80000!=0);
    }
    unsafe fn diagnose_hosted_arm(hwnd:H,pid:u32,screen:Rect,indicator:H){
        let mut thread_pid=0;let thread=GetWindowThreadProcessId(hwnd,&mut thread_pid);
        let mut info:GuiInfo=zeroed();info.size=size_of::<GuiInfo>() as u32;
        let info_ok=thread!=0&&GetGUIThreadInfo(thread,&mut info)!=0;
        let mut focus_pid=0;if info_ok&&info.focus!=0{GetWindowThreadProcessId(info.focus,&mut focus_pid);}
        let sync_proc=OpenProcess(0x1000|0x0010_0000,0,pid);
        let sync_alive=if sync_proc!=0{let p=Owned(sync_proc);WaitForSingleObject(p.0,0)==258}else{false};
        let mut registered_count=0;
        let reg_query=GetRegisteredRawInputDevices(null_mut(),&mut registered_count,size_of::<RawDevice>() as u32)!=u32::MAX;
        println!("DESKTOP_DIAG arm foreground_exact={} root_exact={} same_target_pid={} overlay_visible={} no_modifiers={} can_offer={} bound_select={} process_sync_open={} process_alive={} gui_ok={} gui_active_root={} gui_flags={:#x} capture={} menu={} move_size={} focus_present={} focus_root={} focus_same_pid={} focus_password={} local_activity={} raw_pending={} raw_query={} registered_count={}",
            win::GetForegroundWindow()==hwnd,GetAncestor(hwnd,2)==hwnd,thread_pid==pid,
            overlay_visible(indicator,screen),no_modifiers(),Guard::can_offer(screen,indicator),Bound::select(screen,indicator).is_some(),
            sync_proc!=0,sync_alive,info_ok,info_ok&&info.active==hwnd,info.flags,info.capture!=0,info.menu!=0,info.move_size!=0,
            info.focus!=0,info.focus!=0&&GetAncestor(info.focus,2)==hwnd,info.focus!=0&&focus_pid==pid,
            info.focus!=0&&password(info.focus),LOCAL_ACTIVITY.load(Ordering::Acquire),raw_pending(indicator),reg_query,registered_count);
    }
    #[test]
    #[ignore="disposable GitHub-hosted Windows interactive fixture only; never personal desktop"]
    fn isolated_windows_desktop_input_actual(){
        use crate::{account_json,wide};
        use std::{path::PathBuf,thread,time::{Duration,Instant},ptr::null};
        for (k,value) in [("GITHUB_ACTIONS","true"),("RUNNER_ENVIRONMENT","github-hosted"),("RUNNER_OS","Windows"),
                          ("GITHUB_REF","refs/heads/feature/group-voice-ci"),("TAKT_DESKTOP_INPUT_CI","1")]{
            assert_eq!(std::env::var(k).as_deref().ok(),Some(value),"Hosted disposable fixture required");
        }
        let path=PathBuf::from(std::env::var_os("TAKT_DESKTOP_TARGET_STATE").expect("fixture state"));
        let title=std::env::var("TAKT_DESKTOP_TARGET_TITLE").expect("fixture title");
        let target_pid:u32=std::env::var("TAKT_DESKTOP_TARGET_PID").unwrap().parse().unwrap();
        let expected_exe=PathBuf::from(std::env::var_os("TAKT_DESKTOP_TARGET_EXE").expect("fixture executable"));
        let root=PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("hosted temp")).canonicalize().unwrap();
        let state_path=path.canonicalize().unwrap();let exe_path=expected_exe.canonicalize().unwrap();
        let dir=state_path.parent().unwrap();
        assert_eq!(exe_path.parent(),Some(dir));assert_eq!(dir.parent(),Some(root.as_path()));
        assert!(dir.file_name().and_then(|x|x.to_str()).is_some_and(|n|n.starts_with("takt-desktop-input-")&&n.len()=="takt-desktop-input-".len()+32));
        assert_eq!(exe_path.file_name().and_then(|n|n.to_str()),Some("Takt-CI-Target.exe"));
        assert!(title.starts_with("Takt CI synthetic input target ")&&path.file_name().and_then(|n|n.to_str())==Some("target.json"));
        let read=||account_json::parse(std::fs::read(&path).expect("fixture state").as_slice()).expect("fixture JSON");
        let first=read();let num=|j:&account_json::Json,k:&str|j.get(k).and_then(account_json::Json::number).expect("numeric fixture state");
        let hwnd=num(&first,"hwnd") as H;
        assert!(hwnd!=0&&num(&first,"pid")==u64::from(target_pid)&&first.get("title").and_then(account_json::Json::text)==Some(title.as_str()));
        let display=unsafe{win::SetProcessDPIAware();Rect{left:0,top:0,right:win::GetSystemMetrics(0),bottom:win::GetSystemMetrics(1)}};
        unsafe{
            let mut pid=0;GetWindowThreadProcessId(hwnd,&mut pid);
            let mut buf=vec![0u16;256];let n=win::GetWindowTextW(hwnd,buf.as_mut_ptr(),buf.len() as i32);
            assert!(pid==target_pid&&n>0&&String::from_utf16_lossy(&buf[..n as usize])==title);
            let process=OpenProcess(0x1000,0,target_pid);assert_ne!(process,0);let process=Owned(process);
            let mut len=1024u32;let mut file=[0u16;1024];assert_ne!(QueryFullProcessImageNameW(process.0,0,file.as_mut_ptr(),&mut len),0);
            let actual=PathBuf::from(String::from_utf16_lossy(&file[..len as usize])).canonicalize().unwrap();
            assert!(actual.to_string_lossy().eq_ignore_ascii_case(&exe_path.to_string_lossy()));
            diagnose_hosted_eligibility(hwnd,target_pid,process.0);
            if !session_active()||!ordinary_process(target_pid)||win::GetForegroundWindow()!=hwnd||win::GetSystemMetrics(80)!=1||!safe_window(hwnd){
                println!("DESKTOP_INPUT_UNAVAILABLE: hosted desktop is not eligible; no input attempted");return
            }
            unsafe extern "system" fn proc(w:H,msg:u32,wp:usize,lp:isize)->isize{
                if matches!(msg,0xfe|0xff){local_activity();}
                if msg==0x21{return 3}
                win::DefWindowProcW(w,msg,wp,lp)
            }
            let class_name=wide("TaktHostedSyntheticInputIndicator");
            let instance=win::GetModuleHandleW(null());
            let class=win::Class{style:3,proc,cls:0,win:0,instance,icon:0,cursor:win::LoadCursorW(0,32512),brush:win::GetStockObject(0),menu:null(),name:class_name.as_ptr()};
            assert_ne!(win::RegisterClassW(&class),0);
            let banner=win::CreateWindowExW(0x08000000|0x80|8,class_name.as_ptr(),wide("CI attended control synthetic fixture").as_ptr(),0x80800000,
                display.right-320,8,300,40,0,0,instance,0);
            assert_ne!(banner,0);
            #[link(name="user32")]extern "system"{fn DestroyWindow(w:H)->i32;}
            struct Banner(H);impl Drop for Banner{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
            let banner=Banner(banner);win::ShowWindow(banner.0,4);
            let Some(g)=Guard::arm(display,banner.0)else{
                diagnose_hosted_arm(hwnd,target_pid,display,banner.0);
                println!("DESKTOP_INPUT_UNAVAILABLE: production arm refused; no input attempted");return
            };
            assert_eq!((g.bound.root,g.bound.pid),(hwnd,target_pid));assert!(g.valid(display));
            let coords=|x:&str,y:&str|{
                let x=num(&first,x);let y=num(&first,y);
                assert!(x<(display.right as u64)&&y<(display.bottom as u64));
                ((x*65535/(display.right as u64-1)) as u16,(y*65535/(display.bottom as u64-1)) as u16)
            };
            let wait=|test:&dyn Fn(&account_json::Json)->bool|{
                let end=Instant::now()+Duration::from_secs(4);
                while Instant::now()<end{
                    if let Ok(bytes)=std::fs::read(&path){if let Some(j)=account_json::parse(&bytes){if test(&j){return true}}}
                    thread::sleep(Duration::from_millis(25));
                }false
            };
            let (x,y)=coords("buttonX","buttonY");
            assert!(g.bound.point(x,y)&&g.apply(display,DesktopEvent::Click(x,y,false)));
            assert!(wait(&|j|num(j,"clicks")==1),"synthetic button not clicked");
            let (x,y)=coords("textX","textY");
            assert!(g.valid(display)&&g.bound.point(x,y)&&g.apply(display,DesktopEvent::Click(x,y,false)));
            thread::sleep(Duration::from_millis(120));
            assert!(g.valid(display));
            for c in ['T','я','k','t']{
                assert!(g.apply(display,DesktopEvent::Text(c)));thread::sleep(Duration::from_millis(80));
            }
            assert!(wait(&|j|j.get("text").and_then(account_json::Json::text)==Some("Tяkt")),"synthetic edit did not receive exact text");
            // Locally revoked guard must refuse every subsequent event before
            // SendInput. Simulates raw override without injecting physical input.
            local_activity();assert!(!g.valid(display)&&!g.apply(display,DesktopEvent::Text('x')));
            thread::sleep(Duration::from_millis(150));assert_eq!(read().get("text").and_then(account_json::Json::text),Some("Tяkt"));
            drop(g);drop(banner);
            println!("DESKTOP_INPUT_VERIFIED: actual guarded mouse click and Unicode text on dedicated synthetic target; local override blocked further input");
        }
    }

}

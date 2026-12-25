//! Media Foundation camera enumeration (metadata only) and explicit capture.
//! Async source reader has one outstanding sample and a cancellable wait. No
//! audio stream is selected. No files, camera activation from network, or
//! fallback to an unselected device.
use crate::{screen::Frame,video_codec::{Guid,P,Com,method,library,proc}};
use std::{ptr::null_mut,slice,sync::{Arc,Mutex,Condvar,OnceLock,atomic::{AtomicBool,AtomicU32,Ordering}},time::{Duration,Instant}};
const SOURCE_TYPE:Guid=Guid(0xc60ac5fe,0x252a,0x478f,[0xa0,0xef,0xbc,0x8f,0xa5,0xf7,0xca,0xd3]);
const VIDEO_CAPTURE:Guid=Guid(0x8ac3587a,0x4ae7,0x42d8,[0x99,0xe0,0x0a,0x60,0x13,0xee,0xf9,0x0f]);
const FRIENDLY:Guid=Guid(0x60d0e559,0x52f8,0x4fa2,[0xbb,0xce,0xac,0xdb,0x34,0xa8,0xec,1]);
const SYMBOLIC:Guid=Guid(0x58f0aad8,0x22bf,0x4f8a,[0xbb,0x3d,0xd2,0xc4,0x97,0x8c,0x6e,0x2f]);
const ASYNC_CALLBACK:Guid=Guid(0x1e3dbeac,0xbb43,0x4c35,[0xb5,7,0xcd,0x64,0x44,0x64,0xc9,0x65]);
const VIDEO_PROCESS:Guid=Guid(0xfb394f3d,0xccf1,0x42ee,[0xbb,0xb3,0xf9,0xb8,0x45,0xd5,0x68,0x1d]);
const MAJOR:Guid=Guid(0x48eba18e,0xf8c9,0x4687,[0xbf,0x11,0x0a,0x74,0xc9,0xf9,0x6a,0x8f]);
const SUBTYPE:Guid=Guid(0xf7e34c9a,0x42e8,0x4714,[0xb7,0x4b,0xcb,0x29,0xd7,0x2c,0x35,0xe5]);
const SIZE:Guid=Guid(0x1652c33d,0xd6b2,0x4012,[0xb8,0x34,0x72,3,8,0x49,0xa3,0x7d]);
const RATE:Guid=Guid(0xc459a2e8,0x3d2c,0x4e44,[0xb1,0x32,0xfe,0xe5,0x15,0x6c,0x7b,0xb0]);
const STRIDE:Guid=Guid(0x644b4e48,0x1e02,0x4516,[0xb0,0xeb,0xc0,0x1c,0xa9,0xd4,0x9a,0xc6]);
const MEDIA_SOURCE:Guid=Guid(0x279a808d,0xaec7,0x40c8,[0x9c,0x6b,0xa6,0xb4,0x92,0xc7,0x8a,0x66]);
const CALLBACK:Guid=Guid(0xdeec8d99,0xfa1d,0x4d82,[0x84,0xc2,0x2c,0x89,0x69,0x94,0x48,0x67]);
const UNKNOWN:Guid=Guid(0,0,0,[0xc0,0,0,0,0,0,0,0x46]);
const VIDEO:Guid=Guid(0x73646976,0,0x10,[0x80,0,0,0xaa,0,0x38,0x9b,0x71]);
const RGB32:Guid=Guid(22,0,0x10,[0x80,0,0,0xaa,0,0x38,0x9b,0x71]);
const FIRST_VIDEO:u32=0xffff_fffc;
const ALL_STREAMS:u32=0xffff_fffe;
pub type CameraError=&'static str;

#[link(name="ole32")]
extern "system"{
    fn CoInitializeEx(p:P,flags:u32)->i32;
    fn CoUninitialize();
    fn CoTaskMemFree(p:P);
}
macro_rules! mf {
    ($lib:literal; $(fn $name:ident($($arg:ident:$ty:ty),*)->i32;)*)=>{$(
        #[allow(non_snake_case)]
        unsafe fn $name($($arg:$ty),*)->i32{
            static F:OnceLock<usize>=OnceLock::new();
            let address=*F.get_or_init(||{let lib=library($lib);proc(lib,concat!(stringify!($name),"\0").as_bytes())});
            if address==0{return -1}
            let f:unsafe extern "system" fn($($ty),*)->i32=std::mem::transmute(address);f($($arg),*)
        }
    )*}
}
mf!("mfplat.dll";
    fn MFStartup(version:u32,flags:u32)->i32;
    fn MFShutdown()->i32;
    fn MFCreateAttributes(out:*mut P,n:u32)->i32;
    fn MFCreateMediaType(out:*mut P)->i32;
);
mf!("mf.dll";fn MFEnumDeviceSources(attr:P,out:*mut *mut P,n:*mut u32)->i32;);
mf!("mfreadwrite.dll";fn MFCreateSourceReaderFromMediaSource(source:P,attr:P,out:*mut P)->i32;);
macro_rules! invoke{
    ($obj:expr,$idx:expr,($($ty:ty),*) $(,$arg:expr)*)=>{{let obj=$obj;
        let f:unsafe extern "system" fn(P,$($ty),*)->i32=std::mem::transmute(method(obj,$idx));f(obj,$($arg),*)}};
}
fn ok(hr:i32)->Result<(),CameraError>{if hr>=0{Ok(())}else{Err("Камера Windows недоступна или формат не поддерживается.")}}
struct Platform{uninit:bool}
impl Platform{
    fn start()->Result<Self,CameraError>{unsafe{
        let hr=CoInitializeEx(null_mut(),0);
        if hr<0&&hr!=0x80010106u32 as i32{return Err("Не удалось инициализировать камеру Windows.")}
        if MFStartup(0x20070,1)<0{if hr>=0{CoUninitialize()}return Err("Media Foundation недоступна (Windows N: установите Media Feature Pack).")}
        Ok(Self{uninit:hr>=0})
    }}
}
impl Drop for Platform{fn drop(&mut self){unsafe{MFShutdown();if self.uninit{CoUninitialize();}}}}
fn attrs(n:u32)->Result<Com,CameraError>{unsafe{let mut p=null_mut();ok(MFCreateAttributes(&mut p,n))?;Com::new(p).ok_or("Нет атрибутов камеры.")}}
unsafe fn guid(p:P,k:&Guid,v:&Guid)->Result<(),CameraError>{ok(invoke!(p,24,(*const Guid,*const Guid),k,v))}
unsafe fn number(p:P,k:&Guid,v:u32)->Result<(),CameraError>{ok(invoke!(p,21,(*const Guid,u32),k,v))}
unsafe fn number64(p:P,k:&Guid,v:u64)->Result<(),CameraError>{ok(invoke!(p,22,(*const Guid,u64),k,v))}
unsafe fn get64(p:P,k:&Guid)->Option<u64>{let mut v=0;let rc=invoke!(p,8,(*const Guid,*mut u64),k,&mut v);(rc>=0).then_some(v)}
unsafe fn get32(p:P,k:&Guid)->Option<u32>{let mut v=0;let rc=invoke!(p,7,(*const Guid,*mut u32),k,&mut v);(rc>=0).then_some(v)}
unsafe fn string(p:P,k:&Guid)->Option<String>{
    let mut data:*mut u16=null_mut();let mut n=0u32;
    let rc=invoke!(p,13,(*const Guid,*mut *mut u16,*mut u32),k,&mut data,&mut n);
    let result=if rc>=0&&!data.is_null()&&(1..=4096).contains(&n){String::from_utf16(slice::from_raw_parts(data,n as usize)).ok()}else{None};
    if !data.is_null(){CoTaskMemFree(data.cast())}result
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct CameraInfo{pub name:String,pub key:String}
unsafe fn activations()->Result<Vec<(CameraInfo,Com)>,CameraError>{
    let a=attrs(1)?;guid(a.0,&SOURCE_TYPE,&VIDEO_CAPTURE)?;
    let mut array:*mut P=null_mut();let mut n=0u32;ok(MFEnumDeviceSources(a.0,&mut array,&mut n))?;
    let mut result=Vec::new();
    if n>0&&array.is_null(){return Err("Не удалось прочитать список камер.")}
    if !array.is_null(){
        // API owns exactly n returned activation objects; release all even
        // though the UI only lists a bounded subset.
        for i in 0..n as usize{
            let Some(p)=Com::new(*array.add(i))else{continue};
            if result.len()<32{
                if let (Some(name),Some(key))=(string(p.0,&FRIENDLY),string(p.0,&SYMBOLIC)){
                    result.push((CameraInfo{name,key},p));
                }
            }
        }
        CoTaskMemFree(array.cast());
    }
    Ok(result)
}
pub fn list()->Result<Vec<CameraInfo>,CameraError>{
    let _platform=Platform::start()?;
    unsafe{Ok(activations()?.into_iter().map(|(info,_)|info).collect())}
}
#[derive(Clone,Copy)] struct Spec{w:u32,h:u32,stride:i32}
unsafe fn copy_sample(sample:P,spec:Spec)->Option<Frame>{
    if sample.is_null()||spec.w==0||spec.h==0||spec.w>1920||spec.h>1920||spec.w*spec.h>1920*1080{return None}
    let mut p=null_mut();
    if invoke!(sample,41,(*mut P),&mut p)<0{return None}
    let buffer=Com::new(p)?;
    let(mut data,mut max,mut current):(P,u32,u32)=(null_mut(),0,0);
    if invoke!(buffer.0,3,(*mut P,*mut u32,*mut u32),&mut data,&mut max,&mut current)<0{return None}
    let stride=spec.stride.unsigned_abs() as usize;let row=spec.w as usize*4;let needed=stride.checked_mul(spec.h as usize);
    let result=(||{
        if data.is_null()||stride<row||stride>spec.w as usize*8||needed?>current as usize||current>max{return None}
        let mut pixels=vec![0u8;row*spec.h as usize];
        for y in 0..spec.h as usize{
            let sy=if spec.stride<0{spec.h as usize-1-y}else{y};
            let src=slice::from_raw_parts(data.cast::<u8>().add(sy*stride),row);
            pixels[y*row..(y+1)*row].copy_from_slice(src);
        }
        Frame::from_bgrx(spec.w,spec.h,pixels.into_boxed_slice())
    })();
    invoke!(buffer.0,4,());result
}
struct CallbackState{
    alive:AtomicBool,spec:Mutex<Option<Spec>>,reply:Mutex<Option<Result<Option<Frame>,CameraError>>>,changed:Condvar,
}
#[repr(C)] struct ReaderCallback{vtable:*const Vtable,refs:AtomicU32,state:Arc<CallbackState>}
#[repr(C)] struct Vtable{
    query:unsafe extern "system" fn(*mut ReaderCallback,*const Guid,*mut P)->i32,
    add:unsafe extern "system" fn(*mut ReaderCallback)->u32,
    release:unsafe extern "system" fn(*mut ReaderCallback)->u32,
    sample:unsafe extern "system" fn(*mut ReaderCallback,i32,u32,u32,i64,P)->i32,
    flush:unsafe extern "system" fn(*mut ReaderCallback,u32)->i32,
    event:unsafe extern "system" fn(*mut ReaderCallback,u32,P)->i32,
}
unsafe extern "system" fn query(this:*mut ReaderCallback,iid:*const Guid,out:*mut P)->i32{
    if out.is_null(){return 0x80004003u32 as i32}
    *out=null_mut();
    if !iid.is_null()&&(*iid==UNKNOWN||*iid==CALLBACK){*out=this.cast();add(this);0}else{0x80004002u32 as i32}
}
unsafe extern "system" fn add(this:*mut ReaderCallback)->u32{(*this).refs.fetch_add(1,Ordering::Relaxed)+1}
unsafe extern "system" fn release(this:*mut ReaderCallback)->u32{
    let n=(*this).refs.fetch_sub(1,Ordering::AcqRel)-1;if n==0{drop(Box::from_raw(this))}n
}
unsafe extern "system" fn sample(this:*mut ReaderCallback,hr:i32,_stream:u32,flags:u32,_time:i64,p:P)->i32{
    let state=&(*this).state;
    if !state.alive.load(Ordering::Acquire){return 0}
    let result=if hr<0||flags&(1|2|0x10|0x20)!=0{Err("Камера отключилась или изменила формат.")}
        else if p.is_null(){Ok(None)}
        else if let Some(spec)=*state.spec.lock().unwrap(){copy_sample(p,spec).map(Some).ok_or("Некорректный формат изображения камеры.")}
        else{Err("Некорректный формат камеры.")};
    if state.alive.load(Ordering::Acquire){*state.reply.lock().unwrap()=Some(result);state.changed.notify_all();}
    0
}
unsafe extern "system" fn flush(this:*mut ReaderCallback,_stream:u32)->i32{(&(*this).state).changed.notify_all();0}
unsafe extern "system" fn event(_: *mut ReaderCallback,_:u32,_:P)->i32{0}
static CALLBACK_VT:Vtable=Vtable{query,add,release,sample,flush,event};
struct Source(Com);
impl Drop for Source{fn drop(&mut self){unsafe{invoke!(self.0.0,12,());}}} // IMFMediaSource::Shutdown
pub struct CameraReader{reader:Com,source:Source,state:Arc<CallbackState>,_platform:Platform}
impl CameraReader{
    pub fn open(info:&CameraInfo,want:(u32,u32),desired_fps:u8,cancel:&AtomicBool)->Result<Self,CameraError>{
        if cancel.load(Ordering::Acquire){return Err("Камера отменена.")}
        let platform=Platform::start()?;
        unsafe{
            let (_,activate)=activations()?.into_iter().find(|(d,_)|d.key==info.key).ok_or("Выбранная камера отключена.")?;
            if cancel.load(Ordering::Acquire){return Err("Камера отменена.")}
            let mut source=null_mut();ok(invoke!(activate.0,33,(*const Guid,*mut P),&MEDIA_SOURCE,&mut source))?;
            let source=Source(Com::new(source).ok_or("Камера не открылась.")?);
            if cancel.load(Ordering::Acquire){return Err("Камера отменена.")}
            let state=Arc::new(CallbackState{alive:AtomicBool::new(true),spec:Mutex::new(None),reply:Mutex::new(None),changed:Condvar::new()});
            let callback=Com(Box::into_raw(Box::new(ReaderCallback{vtable:&CALLBACK_VT,refs:AtomicU32::new(1),state:state.clone()})).cast());
            let a=attrs(2)?;number(a.0,&VIDEO_PROCESS,1)?;
            ok(invoke!(a.0,27,(*const Guid,P),&ASYNC_CALLBACK,callback.0))?;
            let mut reader=null_mut();ok(MFCreateSourceReaderFromMediaSource(source.0.0,a.0,&mut reader))?;
            let reader=Com::new(reader).ok_or("Не удалось создать источник видео.")?;
            ok(invoke!(reader.0,4,(u32,i32),ALL_STREAMS,0))?;
            ok(invoke!(reader.0,4,(u32,i32),FIRST_VIDEO,1))?;
            // Bounded native size preference; never allocate >1080p camera frames.
            let mut best:Option<(u64,Com,u64,Option<u64>)>=None;
            for i in 0..128u32{
                let mut p=null_mut();if invoke!(reader.0,5,(u32,u32,*mut P),FIRST_VIDEO,i,&mut p)<0{break}
                let Some(t)=Com::new(p)else{continue};let Some(size)=get64(t.0,&SIZE)else{continue};
                let(w,h)=((size>>32) as u32,size as u32);
                if w==0||h==0||w>1920||h>1920||w*h>1920*1080{continue}
                let rate=get64(t.0,&RATE);
                let native_fps=rate.map(|r|if r as u32>0{(r>>32) as u32/(r as u32)}else{0}).unwrap_or(0);
                let slow=u32::from(desired_fps).saturating_sub(native_fps);
                let score=u64::from(w.abs_diff(want.0))+u64::from(h.abs_diff(want.1))*2+u64::from(slow)*1000;
                if best.as_ref().is_none_or(|b|score<b.0){best=Some((score,t,size,rate));}
            }
            let (_,native,size,rate)=best.ok_or("Нет поддерживаемого формата камеры.")?;
            if cancel.load(Ordering::Acquire){return Err("Камера отменена.")}
            ok(invoke!(reader.0,7,(u32,*mut u32,P),FIRST_VIDEO,null_mut(),native.0))?;
            let mut out=null_mut();ok(MFCreateMediaType(&mut out))?;
            let out=Com::new(out).ok_or("Нет формата камеры.")?;
            guid(out.0,&MAJOR,&VIDEO)?;guid(out.0,&SUBTYPE,&RGB32)?;number64(out.0,&SIZE,size)?;
            if let Some(rate)=rate{number64(out.0,&RATE,rate)?;}
            ok(invoke!(reader.0,7,(u32,*mut u32,P),FIRST_VIDEO,null_mut(),out.0))?;
            let mut got=null_mut();ok(invoke!(reader.0,6,(u32,*mut P),FIRST_VIDEO,&mut got))?;
            let got=Com::new(got).ok_or("Нет итогового формата камеры.")?;
            let size=get64(got.0,&SIZE).ok_or("Нет размера видео.")?;
            let(w,h)=((size>>32) as u32,size as u32);
            if w==0||h==0||w>1920||h>1920||w*h>1920*1080{return Err("Слишком большой формат камеры.")}
            let stride=get32(got.0,&STRIDE).map(|v|v as i32).unwrap_or(-(w as i32*4));
            *state.spec.lock().unwrap()=Some(Spec{w,h,stride});
            if cancel.load(Ordering::Acquire){return Err("Камера отменена.")}
            Ok(Self{reader,source,state,_platform:platform})
        }
    }
    pub fn next(&self,cancel:&AtomicBool)->Result<Option<Frame>,CameraError>{
        let deadline=Instant::now()+Duration::from_secs(4);
        while !cancel.load(Ordering::Acquire){
            unsafe{ok(invoke!(self.reader.0,9,(u32,u32,*mut u32,*mut u32,*mut i64,*mut P),FIRST_VIDEO,0,null_mut(),null_mut(),null_mut(),null_mut()))?;}
            let mut reply=self.state.reply.lock().unwrap();
            while reply.is_none()&&!cancel.load(Ordering::Acquire)&&Instant::now()<deadline{
                reply=self.state.changed.wait_timeout(reply,Duration::from_millis(80)).unwrap().0;
            }
            if cancel.load(Ordering::Acquire){return Ok(None)}
            match reply.take(){Some(Ok(Some(frame)))=>return Ok(Some(frame)),Some(Ok(None)) if Instant::now()<deadline=>continue,Some(Err(e))=>return Err(e),_=>return Err("Камера не прислала кадр.")}
        }
        Ok(None)
    }
}
impl Drop for CameraReader{
    fn drop(&mut self){
        self.state.alive.store(false,Ordering::Release);self.state.changed.notify_all();
        unsafe{invoke!(self.reader.0,10,(u32),FIRST_VIDEO);let _=&self.source;}
    }
}
#[cfg(test)]
#[test]
fn camera_metadata_only(){
    match list(){Ok(list)=>println!("Media Foundation camera metadata count: {} (none activated)",list.len()),Err(e)=>println!("Camera metadata unavailable: {e}")}
}

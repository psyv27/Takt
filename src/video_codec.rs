//! Native GDI+ baseline JPEG codec. No file I/O, third-party codecs, camera,
//! screen or network access. Validate metadata before allocating decode buffers.
use crate::screen::Frame;
use std::{ffi::c_void,ptr::null_mut,slice,sync::OnceLock};

pub const MAX_JPEG:usize=49_152;
pub const MAX_DIM:u32=960;
pub const MAX_PIXELS:u32=518_400;
pub fn dimensions_ok(w:u32,h:u32)->bool{w>0&&h>0&&w<=MAX_DIM&&h<=MAX_DIM&&w.checked_mul(h).is_some_and(|n|n<=MAX_PIXELS)}
pub fn jpeg_dimensions(bytes:&[u8])->Option<(u32,u32)> {
    if !(12..=MAX_JPEG).contains(&bytes.len())||bytes[..2]!=[0xff,0xd8]||bytes[bytes.len()-2..]!=[0xff,0xd9]{return None}
    let mut i=2;let mut dims=None;
    // Baseline only; component count 1 or 3, 8-bit. Require SOS and EOI.
    while i+2<bytes.len(){
        if bytes[i]!=0xff{return None}
        while i<bytes.len()&&bytes[i]==0xff{i+=1}
        let marker=*bytes.get(i)?;i+=1;
        if matches!(marker,0xe1..=0xef|0xfe){return None}
        if marker==0xda{return dims}
        if matches!(marker,0|0xd8|0xd9|0xd0..=0xd7){return None}
        let len=u16::from_be_bytes(bytes.get(i..i+2)?.try_into().ok()?) as usize;
        if len<2||i.checked_add(len)?>bytes.len()-2{return None}
        if marker==0xc0{
            if dims.is_some()||len<11||bytes[i+2]!=8{return None}
            let h=u16::from_be_bytes(bytes[i+3..i+5].try_into().ok()?) as u32;
            let w=u16::from_be_bytes(bytes[i+5..i+7].try_into().ok()?) as u32;
            let n=bytes[i+7];if !matches!(n,1|3)||len!=8+usize::from(n)*3||!dimensions_ok(w,h){return None}
            dims=Some((w,h));
        }else if matches!(marker,0xc1..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf|0xcc|0xdc){return None}
        i+=len;
    }
    None
}
#[repr(C)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Guid(pub u32,pub u16,pub u16,pub [u8;8]);
pub type P=*mut c_void;
#[link(name="kernel32")]
extern "system"{
    fn LoadLibraryExW(name:*const u16,file:usize,flags:u32)->usize;
    fn GetProcAddress(lib:usize,name:*const u8)->usize;
    fn GlobalLock(h:usize)->P;
    fn GlobalUnlock(h:usize)->i32;
    fn GlobalSize(h:usize)->usize;
}
#[link(name="ole32")]
extern "system"{
    fn CreateStreamOnHGlobal(h:usize,free:i32,stream:*mut P)->i32;
    fn GetHGlobalFromStream(stream:P,h:*mut usize)->i32;
}
pub unsafe fn library(name:&str)->usize{LoadLibraryExW(crate::wide(name).as_ptr(),0,0x800)}
pub unsafe fn proc(lib:usize,name:&[u8])->usize{if lib==0{0}else{GetProcAddress(lib,name.as_ptr())}}
pub unsafe fn method(p:P,index:usize)->usize{*(*(p as *const *const usize)).add(index)}
pub struct Com(pub P);
impl Com{
    pub fn new(p:P)->Option<Self>{(!p.is_null()).then_some(Self(p))}
}
impl Drop for Com{
    fn drop(&mut self){unsafe{let release:unsafe extern "system" fn(P)->u32=std::mem::transmute(method(self.0,2));release(self.0);}}
}
macro_rules! gdip {
    ($(fn $name:ident($($arg:ident:$ty:ty),*)->i32;)*)=>{$(
        #[allow(non_snake_case)]
        unsafe fn $name($($arg:$ty),*)->i32{
            static F:OnceLock<usize>=OnceLock::new();
            let address=*F.get_or_init(||proc(gdi_library(),concat!(stringify!($name),"\0").as_bytes()));
            if address==0{return 1}
            let f:unsafe extern "system" fn($($ty),*)->i32=std::mem::transmute(address);f($($arg),*)
        }
    )*}
}
fn gdi_library()->usize{static DLL:OnceLock<usize>=OnceLock::new();*DLL.get_or_init(||unsafe{library("gdiplus.dll")})}
#[repr(C)] struct Startup{version:u32,debug:usize,background:i32,external:i32}
#[repr(C)] struct Param{guid:Guid,count:u32,kind:u32,value:P}
#[repr(C)] struct Params{count:u32,param:Param}
#[repr(C)] struct Rect{x:i32,y:i32,w:i32,h:i32}
#[repr(C)] struct BitmapData{w:u32,h:u32,stride:i32,format:i32,scan:P,reserved:usize}
const RGB32:i32=0x22009;
const JPEG:Guid=Guid(0x557cf401,0x1a04,0x11d3,[0x9a,0x73,0,0,0xf8,0x1e,0xf3,0x2e]);
const QUALITY:Guid=Guid(0x1d5be4b5,0xfa4a,0x452d,[0x9c,0xdd,0x5d,0xb3,0x51,0x05,0xe7,0xeb]);
gdip!{
    fn GdiplusStartup(token:*mut usize,input:*const Startup,output:P)->i32;
    fn GdipCreateBitmapFromScan0(w:i32,h:i32,stride:i32,fmt:i32,scan:*const u8,out:*mut P)->i32;
    fn GdipSaveImageToStream(image:P,stream:P,clsid:*const Guid,params:*const Params)->i32;
    fn GdipLoadImageFromStream(stream:P,image:*mut P)->i32;
    fn GdipGetImageWidth(image:P,w:*mut u32)->i32;
    fn GdipGetImageHeight(image:P,h:*mut u32)->i32;
    fn GdipBitmapLockBits(image:P,rect:*const Rect,flags:u32,format:i32,data:*mut BitmapData)->i32;
    fn GdipBitmapUnlockBits(image:P,data:*mut BitmapData)->i32;
    fn GdipDisposeImage(image:P)->i32;
}
fn started()->bool{
    static TOKEN:OnceLock<usize>=OnceLock::new();
    *TOKEN.get_or_init(||unsafe{let mut token=0;let input=Startup{version:1,debug:0,background:0,external:1};
        if GdiplusStartup(&mut token,&input,null_mut())==0{token}else{0}})!=0
}
struct Image(P);
impl Drop for Image{fn drop(&mut self){unsafe{GdipDisposeImage(self.0);}}}
unsafe fn stream()->Option<Com>{let mut p=null_mut();if CreateStreamOnHGlobal(0,1,&mut p)<0{return None}Com::new(p)}
unsafe fn seek(s:P,origin:u32)->Option<u64>{
    let f:unsafe extern "system" fn(P,i64,u32,*mut u64)->i32=std::mem::transmute(method(s,5));
    let mut pos=0;if f(s,0,origin,&mut pos)<0{None}else{Some(pos)}
}
pub fn encode(frame:&Frame,quality:u32)->Option<Vec<u8>>{
    let (w,h)=frame.dimensions();if !dimensions_ok(w,h)||!started(){return None}
    unsafe{
        let mut image=null_mut();
        if GdipCreateBitmapFromScan0(w as i32,h as i32,w as i32*4,RGB32,frame.pixels().as_ptr(),&mut image)!=0||image.is_null(){return None}
        let image=Image(image);let s=stream()?;let mut q=quality.clamp(15,85);
        let params=Params{count:1,param:Param{guid:QUALITY,count:1,kind:4,value:(&mut q as *mut u32).cast()}};
        if GdipSaveImageToStream(image.0,s.0,&JPEG,&params)!=0{return None}
        let n=seek(s.0,2)? as usize;if !(12..=MAX_JPEG).contains(&n){return None}
        let mut global=0;if GetHGlobalFromStream(s.0,&mut global)<0||GlobalSize(global)<n{return None}
        let bytes=GlobalLock(global);if bytes.is_null(){return None}
        let data=slice::from_raw_parts(bytes.cast::<u8>(),n).to_vec();GlobalUnlock(global);
        (jpeg_dimensions(&data)==Some((w,h))).then_some(data)
    }
}
pub fn decode(bytes:&[u8],expected:(u32,u32))->Option<Frame>{
    if jpeg_dimensions(bytes)!=Some(expected)||!started(){return None}
    unsafe{
        let s=stream()?;let write:unsafe extern "system" fn(P,*const u8,u32,*mut u32)->i32=std::mem::transmute(method(s.0,4));
        let mut n=0;if write(s.0,bytes.as_ptr(),bytes.len() as u32,&mut n)<0||n as usize!=bytes.len(){return None}
        seek(s.0,0)?;
        let mut p=null_mut();if GdipLoadImageFromStream(s.0,&mut p)!=0||p.is_null(){return None}
        let image=Image(p);let(mut w,mut h)=(0,0);
        if GdipGetImageWidth(image.0,&mut w)!=0||GdipGetImageHeight(image.0,&mut h)!=0||(w,h)!=expected{return None}
        let rect=Rect{x:0,y:0,w:w as i32,h:h as i32};let mut bmp:BitmapData=std::mem::zeroed();
        if GdipBitmapLockBits(image.0,&rect,1,RGB32,&mut bmp)!=0{return None}
        let result=if bmp.w==w&&bmp.h==h&&!bmp.scan.is_null()&&bmp.stride.unsigned_abs()>=w*4&&bmp.stride.unsigned_abs()<=MAX_DIM*8{
            let mut data=vec![0u8;(w*h*4) as usize];
            for y in 0..h as usize{
                let src=slice::from_raw_parts(bmp.scan.cast::<u8>().offset(y as isize*bmp.stride as isize),w as usize*4);
                let off=y*w as usize*4;data[off..off+src.len()].copy_from_slice(src);
            }
            Frame::from_bgrx(w,h,data.into_boxed_slice())
        }else{None};
        GdipBitmapUnlockBits(image.0,&mut bmp);result
    }
}
pub fn fit(w:u32,h:u32,max_w:u32,max_h:u32)->Option<(u32,u32)>{
    if w==0||h==0||max_w==0||max_h==0{return None}
    let scale=(f64::from(max_w)/f64::from(w)).min(f64::from(max_h)/f64::from(h)).min(1.0);
    let size=((f64::from(w)*scale).floor().max(1.0) as u32,(f64::from(h)*scale).floor().max(1.0) as u32);
    dimensions_ok(size.0,size.1).then_some(size)
}
pub fn resize(frame:&Frame,w:u32,h:u32)->Option<Frame>{
    if !dimensions_ok(w,h){return None}
    let (sw,sh)=frame.dimensions();let mut data=vec![0u8;(w*h*4) as usize];
    for y in 0..h{let sy=y*sh/h;for x in 0..w{let sx=x*sw/w;let a=((sy*sw+sx)*4) as usize;let b=((y*w+x)*4) as usize;
        data[b..b+4].copy_from_slice(&frame.pixels()[a..a+4]);
    }}
    Frame::from_bgrx(w,h,data.into_boxed_slice())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn synthetic_baseline_jpeg_roundtrip_and_limits(){
        let mut pixels=vec![0u8;320*180*4];for (i,p) in pixels.chunks_exact_mut(4).enumerate(){p[0]=(i%320) as u8;p[1]=(i/320) as u8;p[2]=100;}
        let frame=Frame::from_bgrx(320,180,pixels.into_boxed_slice()).unwrap();
        let jpeg=encode(&frame,45).expect("native GDI+ encoder");
        assert_eq!(jpeg_dimensions(&jpeg),Some((320,180)));assert!(jpeg.len()<MAX_JPEG);
        let decoded=decode(&jpeg,(320,180)).unwrap();assert_eq!(decoded.dimensions(),(320,180));
        assert!(decode(&jpeg,(960,540)).is_none());assert!(jpeg_dimensions(&jpeg[..jpeg.len()-1]).is_none());
        assert!(!dimensions_ok(961,540));assert!(!dimensions_ok(960,960));
        assert_eq!(fit(1920,1080,960,540),Some((960,540)));
    }
}

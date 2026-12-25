//! Native GDI+ baseline JPEG codec. No file I/O, third-party codecs, camera,
//! screen or network access. Validate metadata before allocating decode buffers.
use crate::screen::Frame;
use std::{ffi::c_void,ptr::null_mut,slice,sync::OnceLock};

pub const MAX_JPEG:usize=98_304;
pub const MAX_DIM:u32=1280;
pub const MAX_PIXELS:u32=921_600;
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum WireProfile{#[default] Legacy,Motion,Screen}
impl WireProfile{
    pub fn text(self)->&'static str{match self{Self::Legacy=>"legacy",Self::Motion=>"motion",Self::Screen=>"screen"}}
    pub fn parse(s:&str)->Option<Self>{match s{"legacy"=>Some(Self::Legacy),"motion"=>Some(Self::Motion),"screen"=>Some(Self::Screen),_=>None}}
    pub fn limits(self)->(u32,u32,u8,usize,u32){
        match self{
            Self::Legacy=>(960,518_400,5,49_152,80*1024),
            Self::Motion=>(960,518_400,12,65_536,160*1024),
            Self::Screen=>(1280,921_600,8,98_304,160*1024),
        }
    }
    pub fn dimensions(self,w:u32,h:u32)->bool{
        let(dim,area,_,_,_)=self.limits();w>0&&h>0&&w<=dim&&h<=dim&&w.checked_mul(h).is_some_and(|a|a<=area)
    }
    pub fn max_jpeg(self)->usize{self.limits().3}
    pub fn max_fps(self)->u8{self.limits().2}
    pub fn rate(self)->u32{self.limits().4}
}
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
    fn GdipGetImageType(image:P,kind:*mut u32)->i32;
    fn GdipGetImageGraphicsContext(image:P,out:*mut P)->i32;
    fn GdipSetInterpolationMode(graphics:P,mode:i32)->i32;
    fn GdipGraphicsClear(graphics:P,color:u32)->i32;
    fn GdipDrawImageRectRectI(graphics:P,image:P,x:i32,y:i32,w:i32,h:i32,sx:i32,sy:i32,sw:i32,sh:i32,unit:i32,attrs:P,cb:usize,data:P)->i32;
    fn GdipDeleteGraphics(graphics:P)->i32;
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
/// Decode ONLY a bounded/preflighted user-selected local JPEG/PNG and draw
/// a centered square directly into a fresh 128×128 32-bit bitmap. Source
/// metadata, paths and original pixels never go into the emitted JPEG.
pub fn crop_local_avatar(bytes:&[u8],expected:(u32,u32))->Option<Frame>{
    let(w,h)=expected;
    if bytes.len()>8*1024*1024||w==0||h==0||w>4096||h>4096||w.checked_mul(h)?>12_000_000||!started(){return None}
    unsafe{
        let stream=stream()?;let write:unsafe extern "system" fn(P,*const u8,u32,*mut u32)->i32=std::mem::transmute(method(stream.0,4));
        let mut n=0;if write(stream.0,bytes.as_ptr(),bytes.len() as u32,&mut n)<0||n as usize!=bytes.len(){return None}
        seek(stream.0,0)?;let mut p=null_mut();
        if GdipLoadImageFromStream(stream.0,&mut p)!=0||p.is_null(){return None}let image=Image(p);
        let(mut iw,mut ih,mut kind)=(0,0,0);
        if GdipGetImageType(image.0,&mut kind)!=0||kind!=1||GdipGetImageWidth(image.0,&mut iw)!=0||GdipGetImageHeight(image.0,&mut ih)!=0||(iw,ih)!=expected{return None}
        let mut output=null_mut();let side=128i32;
        if GdipCreateBitmapFromScan0(side,side,0,RGB32,std::ptr::null(),&mut output)!=0||output.is_null(){return None}
        let out=Image(output);let mut graphics=null_mut();
        if GdipGetImageGraphicsContext(out.0,&mut graphics)!=0||graphics.is_null(){return None}
        struct Graphics(P);impl Drop for Graphics{fn drop(&mut self){unsafe{GdipDeleteGraphics(self.0);}}}
        let g=Graphics(graphics);
        let crop=w.min(h);let sx=(w-crop)/2;let sy=(h-crop)/2;
        if GdipSetInterpolationMode(g.0,7)!=0||GdipGraphicsClear(g.0,0xff222433)!=0||
            GdipDrawImageRectRectI(g.0,image.0,0,0,side,side,sx as i32,sy as i32,crop as i32,crop as i32,2,null_mut(),0,null_mut())!=0{return None}
        drop(g);
        let rect=Rect{x:0,y:0,w:side,h:side};let mut bmp:BitmapData=std::mem::zeroed();
        if GdipBitmapLockBits(out.0,&rect,1,RGB32,&mut bmp)!=0{return None}
        let result=if bmp.w==128&&bmp.h==128&&!bmp.scan.is_null()&&(512..=1024).contains(&bmp.stride.unsigned_abs()){
            let mut data=vec![0u8;128*128*4];
            for y in 0..128usize{let src=slice::from_raw_parts(bmp.scan.cast::<u8>().offset(y as isize*bmp.stride as isize),512);
                data[y*512..(y+1)*512].copy_from_slice(src);}
            Frame::from_bgrx(128,128,data.into_boxed_slice())
        }else{None};
        GdipBitmapUnlockBits(out.0,&mut bmp);result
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
    // Pixel-area averaging, not point sampling. Preserve fine camera detail
    // without introducing aliasing when reducing a native 1080p source.
    let denom=u64::from(sw)*u64::from(sh);
    for y in 0..h{
        let y0=y*sh;let y1=(y+1)*sh;
        for x in 0..w{
            let x0=x*sw;let x1=(x+1)*sw;let mut sum=[0u64;3];
            for sy in y0/h..y1.div_ceil(h){
                let wy=y1.min((sy+1)*h)-y0.max(sy*h);
                for sx in x0/w..x1.div_ceil(w){
                    let wx=x1.min((sx+1)*w)-x0.max(sx*w);let weight=u64::from(wx)*u64::from(wy);
                    let a=((sy*sw+sx)*4) as usize;
                    for k in 0..3{sum[k]+=u64::from(frame.pixels()[a+k])*weight;}
                }
            }
            let b=((y*w+x)*4) as usize;
            for k in 0..3{data[b+k]=((sum[k]+denom/2)/denom) as u8;}
        }
    }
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
        assert!(!WireProfile::Legacy.dimensions(961,540));assert!(!WireProfile::Motion.dimensions(960,960));
        assert!(WireProfile::Screen.dimensions(720,1280));assert!(!WireProfile::Screen.dimensions(1280,721));
        assert_eq!(fit(1920,1080,960,540),Some((960,540)));
    }
    #[test]fn area_scaling_removes_checker_alias_and_preserves_portrait(){
        let mut raw=vec![0u8;8*8*4];
        for y in 0..8{for x in 0..8{let p=(y*8+x)*4;let v=if (x+y)%2==0{0}else{255};raw[p..p+3].fill(v);}}
        let frame=Frame::from_bgrx(8,8,raw.into_boxed_slice()).unwrap();
        let small=resize(&frame,4,4).unwrap();assert!(small.pixels().chunks_exact(4).all(|v|v[0]==128&&v[1]==128&&v[2]==128));
        let portrait=Frame::from_bgrx(720,1280,vec![80;720*1280*4].into_boxed_slice()).unwrap();
        let jpeg=encode(&portrait,65).unwrap();assert_eq!(jpeg_dimensions(&jpeg),Some((720,1280)));
        assert!(decode(&jpeg,(720,1280)).is_some());
    }

}

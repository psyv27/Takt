//! Explicit local file selection only. No URL, camera, clipboard or scanning
//! directories. Bounded JPEG/PNG header preflight and removal of ancillary
//! metadata before calling the native codec; emitted square JPEG only.
use crate::{video_codec,screen::Frame,win::H};
use std::{fs::File,io::Read,path::{Path,PathBuf,Component,Prefix}};
pub const SIDE:u32=128;
pub const MAX_AVATAR:usize=32768;
const MAX_FILE:usize=8*1024*1024;
fn dims(w:u32,h:u32)->Option<(u32,u32)>{(w>0&&h>0&&w<=4096&&h<=4096&&w.checked_mul(h)?<=12_000_000).then_some((w,h))}
fn u32be(b:&[u8])->Option<u32>{Some(u32::from_be_bytes(b.try_into().ok()?))}
/// Keep only structural PNG chunks and transparency; reject animated PNG,
/// unsupported dimensions and extra bytes. Skip all metadata/ICC/text chunks.
fn png(raw:&[u8])->Option<(Vec<u8>,(u32,u32))>{
    if raw.get(..8)?!=b"\x89PNG\r\n\x1a\n"{return None}
    let mut out=raw[..8].to_vec();let mut at=8;let mut size=None;let mut idat=false;let mut ended=false;
    while at+12<=raw.len(){
        let n=u32be(raw.get(at..at+4)?)? as usize;
        let end=at.checked_add(n)?.checked_add(12)?;
        if end>raw.len(){return None}
        let kind=raw.get(at+4..at+8)?;let data=raw.get(at+8..at+8+n)?;
        match kind{
            b"IHDR"=>{if at!=8||n!=13{return None}
                size=dims(u32be(data.get(..4)?)?,u32be(data.get(4..8)?)?);
                if size.is_none()||data[10]!=0||data[11]!=0||data[12]>1{return None}
                out.extend_from_slice(&raw[at..end]);}
            b"PLTE"|b"tRNS"=>{if size.is_none()||idat{return None}out.extend_from_slice(&raw[at..end]);}
            b"IDAT"=>{if size.is_none()||n==0{return None}idat=true;out.extend_from_slice(&raw[at..end]);}
            b"IEND"=>{if n!=0||!idat||end!=raw.len(){return None}out.extend_from_slice(&raw[at..end]);ended=true;break}
            b"acTL"|b"fcTL"|b"fdAT"=>return None,
            _=>{if size.is_none()||kind[0]&0x20==0{return None}} // unknown critical chunk
        }
        at=end;
    }
    if ended{Some((out,size?))}else{None}
}
/// Strip image APP/COM chunks throughout a bounded JPEG (baseline/progressive
/// allowed as *local* input, fresh baseline output). Parse entropy boundaries
/// without treating stuffed bytes/restart markers as ordinary headers.
fn jpeg(raw:&[u8])->Option<(Vec<u8>,(u32,u32))>{
    if raw.get(..2)?!=[0xff,0xd8]{return None}
    let mut out=vec![0xff,0xd8];let mut at=2;let mut size=None;let mut scan=false;let mut scans=0u16;
    while at<raw.len(){
        if scan{
            let start=at;
            loop{
                while *raw.get(at)?!=0xff{at+=1;}
                let marker_at=at;let mut cursor=at+1;
                while *raw.get(cursor)?==0xff{cursor+=1;}
                let tag=*raw.get(cursor)?;
                if tag==0||matches!(tag,0xd0..=0xd7){at=cursor+1;continue}
                out.extend_from_slice(&raw[start..marker_at]);at=marker_at;scan=false;break
            }
        }
        if *raw.get(at)?!=0xff{return None}
        while *raw.get(at)?==0xff{at+=1}
        let tag=*raw.get(at)?;at+=1;
        if tag==0xd9{
            if at!=raw.len()||scans==0{return None}out.extend_from_slice(&[0xff,0xd9]);return Some((out,size?))
        }
        if matches!(tag,0|0xd8|0xd0..=0xd7){return None}
        let n=u16::from_be_bytes(raw.get(at..at+2)?.try_into().ok()?) as usize;
        let end=at.checked_add(n)?;if n<2||end>raw.len(){return None}
        let b=raw.get(at+2..end)?;
        match tag{
            0xc0|0xc1|0xc2=>{
                if size.is_some()||b.len()<6||b[0]!=8||!matches!(b[5],1|3)||b.len()!=6+usize::from(b[5])*3{return None}
                size=dims(u16::from_be_bytes(b[3..5].try_into().ok()?) as u32,u16::from_be_bytes(b[1..3].try_into().ok()?) as u32);
                if size.is_none(){return None}
            }
            0xda=>{if size.is_none()||scans>=64{return None}scans+=1;scan=true;}
            0xc4|0xdb|0xdd=>{},
            0xe0..=0xef|0xfe=>{at=end;continue}
            _=>return None
        }
        out.extend_from_slice(&[0xff,tag]);out.extend_from_slice(&raw[at..end]);at=end;
    }None
}
pub fn prepare_bytes(raw:&[u8])->Option<(Vec<u8>,Frame)>{
    if raw.is_empty()||raw.len()>MAX_FILE{return None}
    let(bytes,size)=if raw.starts_with(b"\x89PNG"){png(raw)?}else{jpeg(raw)?};
    let frame=video_codec::crop_local_avatar(&bytes,size)?;
    for q in [82,70,58,45,30,18]{
        if let Some(encoded)=video_codec::encode(&frame,q).filter(|v|valid_avatar(v)){return Some((encoded,frame))}
    }None
}
pub fn valid_avatar(bytes:&[u8])->bool{
    if bytes.len()>MAX_AVATAR||video_codec::jpeg_dimensions(bytes)!=Some((SIDE,SIDE)){return false}
    let Some((stripped,size))=jpeg(bytes)else{return false};
    if size!=(SIDE,SIDE){return false}
    // Only a minimal first JFIF segment (no thumbnail) may be removed.
    // Extra APP/COM data anywhere, including after SOS, is rejected before
    // native decode. The service additionally checks entropy/Huffman tables.
    if bytes==stripped{return true}
    bytes.get(2..6)==Some(&[0xff,0xe0,0,16])&&bytes.get(6..11)==Some(b"JFIF\0")&&
        bytes.get(11)==Some(&1)&&bytes.get(12).is_some_and(|v|*v<=2)&&
        bytes.get(13).is_some_and(|v|*v<=2)&&bytes.get(18..20)==Some(&[0,0])&&
        bytes.get(20..)==stripped.get(2..)
}
pub fn decode_avatar(bytes:&[u8])->Option<Frame>{valid_avatar(bytes).then(||video_codec::decode(bytes,(SIDE,SIDE))).flatten()}
#[link(name="kernel32")] extern "system"{fn GetDriveTypeW(root:*const u16)->u32;}
fn local_disk(p:&Path)->bool{
    let Some(Component::Prefix(prefix))=p.components().next()else{return false};
    let raw=match prefix.kind(){Prefix::Disk(n)|Prefix::VerbatimDisk(n)=>n,_=>return false};
    p.is_absolute()&&unsafe{matches!(GetDriveTypeW([u16::from(raw),58,92,0].as_ptr()),2|3)}
}
pub fn prepare_file(path:&Path)->Result<(Vec<u8>,Frame),&'static str>{
    if !local_disk(path){return Err("Выберите локальный файл PNG или JPEG.")}
    let real=path.canonicalize().map_err(|_|"Файл недоступен.")?;
    if !local_disk(&real){return Err("Сетевые пути недоступны.")}
    let file=File::open(real).map_err(|_|"Не удалось открыть выбранный файл.")?;
    let meta=file.metadata().map_err(|_|"Файл недоступен.")?;
    if !meta.is_file()||meta.len()>MAX_FILE as u64{return Err("Файл изображения должен быть не более 8 МиБ.")}
    let mut bytes=Vec::with_capacity(meta.len() as usize);
    file.take((MAX_FILE+1) as u64).read_to_end(&mut bytes).map_err(|_|"Не удалось прочитать выбранный файл.")?;
    prepare_bytes(&bytes).ok_or("Нужно обычное PNG/JPEG до 4096 px и 12 Мп. Не удалось подготовить аватар.")
}
#[repr(C)]
struct OpenFileName{size:u32,owner:H,instance:H,filter:*const u16,custom_filter:*mut u16,max_custom:u32,filter_index:u32,file:*mut u16,max_file:u32,
    file_title:*mut u16,max_file_title:u32,initial_dir:*const u16,title:*const u16,flags:u32,file_offset:u16,file_extension:u16,default_ext:*const u16,
    cust_data:isize,hook:usize,template:*const u16,reserved:usize,reserved_flags:u32,flags_ex:u32}
/// The only acquisition path for an avatar file. No default browsing of
/// files is performed by Takt; the owner explicitly selects one.
pub unsafe fn choose(owner:H)->Option<PathBuf>{
    use std::{ptr::{null,null_mut},os::windows::ffi::OsStringExt};
    static PROC:std::sync::OnceLock<usize>=std::sync::OnceLock::new();
    let address=*PROC.get_or_init(||{let dll=video_codec::library("comdlg32.dll");video_codec::proc(dll,b"GetOpenFileNameW\0")});
    if address==0{return None}
    let dialog:unsafe extern "system" fn(*mut OpenFileName)->i32=std::mem::transmute(address);
    let filter:Vec<u16>="Изображения PNG / JPEG\0*.png;*.jpg;*.jpeg\0PNG\0*.png\0JPEG\0*.jpg;*.jpeg\0\0".encode_utf16().collect();
    let title=crate::wide("Выберите изображение аватара (128×128)");
    let mut file=[0u16;32768];
    let mut info=OpenFileName{size:std::mem::size_of::<OpenFileName>() as u32,owner,instance:0,filter:filter.as_ptr(),custom_filter:null_mut(),max_custom:0,filter_index:1,
        file:file.as_mut_ptr(),max_file:file.len() as u32,file_title:null_mut(),max_file_title:0,initial_dir:null(),title:title.as_ptr(),
        flags:0x80000|0x1000|0x800|0x8|0x4|0x0200_0000, // EXPLORER, FILEMUSTEXIST, PATHMUSTEXIST, NOCHANGEDIR, HIDEREADONLY, DONTADDTORECENT
        file_offset:0,file_extension:0,default_ext:null(),cust_data:0,hook:0,template:null(),reserved:0,reserved_flags:0,flags_ex:0};
    if dialog(&mut info)==0{return None}
    let end=file.iter().position(|n|*n==0)?;
    if end==0{return None}let path=PathBuf::from(std::ffi::OsString::from_wide(&file[..end]));local_disk(&path).then_some(path)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn avatar_crop_encode_removes_metadata_and_rejects_unbounded(){
        let mut data=vec![0;320*160*4];
        for y in 0..160{for x in 0..320{let i=(y*320+x)*4;data[i..i+3].copy_from_slice(if x<80||x>=240{&[255,0,0]}else{&[25,200,40]});}}
        let src=Frame::from_bgrx(320,160,data.into_boxed_slice()).unwrap();
        let encoded=video_codec::encode(&src,75).unwrap();
        let mut with_metadata=encoded[..2].to_vec();with_metadata.extend_from_slice(&[0xff,0xe1,0,10,b'P',b'R',b'I',b'V',b'A',b'T',b'E',b'!']);with_metadata.extend_from_slice(&encoded[2..]);
        let(jpeg,frame)=prepare_bytes(&with_metadata).expect("native crop/clean encode");
        assert!(valid_avatar(&jpeg)&&decode_avatar(&jpeg).is_some()&&!jpeg.windows(8).any(|w|w==b"PRIVATE!"));
        assert_eq!(frame.dimensions(),(128,128));let px=&frame.pixels()[64*128*4+64*4..][..3];assert!(px[1]>150&&px[0]<80);
        assert!(prepare_bytes(&with_metadata[..with_metadata.len()-1]).is_none());
        assert!(prepare_bytes(&vec![0;MAX_FILE+1]).is_none());
        assert!(prepare_bytes(b"https://example.test/avatar.jpg").is_none());
        assert!(!local_disk(Path::new(r"\\server\share\avatar.png")));
    }
    #[test]fn png_alpha_fixture_crops_to_clean_jpeg(){
        let png:Vec<u8>=vec![137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,4,0,0,0,2,8,6,0,0,0,127,168,125,99,0,0,0,16,116,69,88,116,67,111,109,109,101,110,116,0,80,82,73,86,65,84,69,33,176,160,91,235,0,0,0,18,73,68,65,84,120,156,99,224,170,184,243,31,25,51,160,11,0,0,52,141,18,233,11,131,38,228,0,0,0,0,73,69,78,68,174,66,96,130];
        let(jpeg,frame)=prepare_bytes(&png).expect("native PNG decode/resize");
        assert!(valid_avatar(&jpeg));assert_eq!(frame.dimensions(),(128,128));
        assert!(!jpeg.windows(8).any(|w|w==b"PRIVATE!"));
        let mut bad=jpeg[..jpeg.len()-2].to_vec();bad.extend_from_slice(&[0xff,0xfe,0,4,1,2,0xff,0xd9]);
        assert!(!valid_avatar(&bad));
    }
}

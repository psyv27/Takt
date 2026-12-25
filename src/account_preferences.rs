//! Local-only account audio preferences. Stable device IDs and per-peer
//! levels; no passwords, cookies, tickets, chat records, or account names.
use crate::audio::AudioRoute;
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,io::{self,Read,Write},path::{Path,PathBuf},os::windows::ffi::OsStrExt};

const MAX_FILE:u64=96*1024;
const MAX_PEERS:usize=512;
#[derive(Default,Clone,Debug,PartialEq,Eq)]
pub struct Preferences{
    pub route:AudioRoute,
    pub levels:BTreeMap<u64,(bool,u16)>,
}
fn hex(bytes:&[u8])->String{
    use std::fmt::Write as _;
    let mut s=String::with_capacity(bytes.len()*2);
    for b in bytes{let _=write!(s,"{b:02x}");}s
}
fn unhex(text:&str)->Option<String>{
    if text.len()>8192||text.len()%2!=0{return None}
    let n=|b:u8|match b{b'0'..=b'9'=>Some(b-b'0'),b'a'..=b'f'=>Some(b-b'a'+10),_=>None};
    let bytes=text.as_bytes().chunks_exact(2).map(|a|Some((n(a[0])?<<4)|n(a[1])?)).collect::<Option<Vec<_>>>()?;
    let value=String::from_utf8(bytes).ok()?;
    (!value.is_empty()&&!value.contains('\0')).then_some(value)
}
fn encode(p:&Preferences)->String{
    use std::fmt::Write as _;
    let mut text=String::from("takt-audio-v1\n");
    if let Some(input)=&p.route.input{let _=writeln!(text,"input {}",hex(input.as_bytes()));}
    if let Some(output)=&p.route.output{let _=writeln!(text,"output {}",hex(output.as_bytes()));}
    for (id,(mute,gain)) in p.levels.iter().take(MAX_PEERS){
        let _=writeln!(text,"peer {id} {} {}",u8::from(*mute),gain.min(&200));
    }
    text
}
fn decode(text:&str)->Option<Preferences>{
    let mut lines=text.lines();
    if lines.next()? !="takt-audio-v1"{return None}
    let mut prefs=Preferences::default();
    for line in lines.take(MAX_PEERS+2){
        let mut words=line.split_ascii_whitespace();
        match words.next(){
            Some("input")=>prefs.route.input=Some(unhex(words.next()?)?),
            Some("output")=>prefs.route.output=Some(unhex(words.next()?)?),
            Some("peer")=>{
                let id=words.next()?.parse::<u64>().ok()?;
                let mute=match words.next()?{"0"=>false,"1"=>true,_=>return None};
                let gain=words.next()?.parse::<u16>().ok()?;
                if id==0||id>9_007_199_254_740_991||gain>200||prefs.levels.len()>=MAX_PEERS{return None}
                prefs.levels.insert(id,(mute,gain));
            }
            _=>return None,
        }
        if words.next().is_some(){return None}
    }
    Some(prefs)
}
fn filename(origin:&str,actor:u64)->String{
    let mut h=Sha256::new();
    h.update(b"Takt local audio preferences v1\0");h.update(origin.as_bytes());h.update(actor.to_le_bytes());
    format!("{}.txt",hex(&h.finalize()))
}
pub fn account_path(origin:&str,actor:u64)->Option<PathBuf>{
    #[cfg(test)] {let _=(origin,actor);None} // Test UI never changes real settings.
    #[cfg(not(test))] {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            .map(|path|path.join("Takt").join("audio").join(filename(origin,actor)))
    }
}
pub fn load(path:Option<&Path>)->Preferences{
    let Some(path)=path else{return Preferences::default()};
    let mut text=String::new();
    if let Ok(file)=fs::File::open(path){
        if file.take(MAX_FILE+1).read_to_string(&mut text).is_ok()&&text.len() as u64<=MAX_FILE{
            return decode(&text).unwrap_or_default()
        }
    }
    Preferences::default()
}
#[link(name="kernel32")]
extern "system"{fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
fn native(path:&Path)->Vec<u16>{path.as_os_str().encode_wide().chain([0]).collect()}
pub fn save(path:Option<&Path>,prefs:&Preferences)->io::Result<()>{
    let Some(path)=path else{return Ok(())};
    let Some(dir)=path.parent()else{return Err(io::Error::other("settings directory"))};
    fs::create_dir_all(dir)?;
    let tmp=path.with_extension(format!("tmp-{}",std::process::id()));
    let result=(||{
        let mut file=fs::File::create(&tmp)?;
        file.write_all(encode(prefs).as_bytes())?;file.sync_all()?;drop(file);
        if unsafe{MoveFileExW(native(&tmp).as_ptr(),native(path).as_ptr(),1|8)}==0{
            return Err(io::Error::last_os_error())
        }
        Ok(())
    })();
    if result.is_err(){let _=fs::remove_file(&tmp);}
    result
}
impl Preferences{
    pub fn remember(&mut self,id:u64,level:(bool,u16)){
        if id==0||id>9_007_199_254_740_991{return}
        if self.levels.len()>=MAX_PEERS&&!self.levels.contains_key(&id){
            if let Some(old)=self.levels.keys().next().copied(){self.levels.remove(&old);}
        }
        self.levels.insert(id,(level.0,level.1.min(200)));
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn preferences_roundtrip_and_scope(){
        let mut p=Preferences::default();
        p.route.input=Some("endpoint: 🎧".into());p.route.output=Some("speaker".into());
        p.remember(42,(true,192));
        assert_eq!(decode(&encode(&p)),Some(p.clone()));
        assert_ne!(filename("https://one",42),filename("https://two",42));
        assert_ne!(filename("https://one",42),filename("https://one",43));
        assert!(decode("takt-audio-v1\npeer 4 0 201\n").is_none());
        assert!(decode("takt-audio-v1\npeer 0 0 100\n").is_none());
        let file=std::env::temp_dir().join(format!("takt-audio-pref-{}-test.txt",std::process::id()));
        save(Some(&file),&p).unwrap();assert_eq!(load(Some(&file)),p);
        p.route.input=None;save(Some(&file),&p).unwrap();assert_eq!(load(Some(&file)),p);
        fs::remove_file(file).unwrap();
    }
}

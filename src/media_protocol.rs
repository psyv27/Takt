//! Strict account visual media v1 contract. IDs and dimensions are bounded,
//! pointer coordinates are annotations only; there are deliberately no OS
//! input kinds, clipboard, keyboard, button or arbitrary message hooks.
use crate::{account_json::{self,Json},accounts::{ChannelKey,Error},video_codec};
pub use crate::video_codec::WireProfile;
const MAX_ID:u64=(1<<53)-1;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Kind{Camera,Screen}
impl Kind{pub fn text(self)->&'static str{match self{Self::Camera=>"camera",Self::Screen=>"screen"}}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Person{pub id:u64,pub username:String}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Stream{pub id:u32,pub owner:u64,pub kind:Kind,pub width:u32,pub height:u32,pub fps:u8,pub control:bool,pub controller:u64,pub profile:WireProfile}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Roster{pub people:Vec<Person>,pub streams:Vec<Stream>}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Format{pub kind:Kind,pub width:u32,pub height:u32,pub fps:u8,pub control:bool,pub profile:WireProfile}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Request{pub stream:u32,pub id:u64,pub requester:u64,pub name:String}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Grant{pub stream:u32,pub id:u64,pub owner:u64,pub controller:u64,pub expires:u32}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Pointer{pub stream:u32,pub grant:u64,pub seq:u32,pub controller:u64,pub x:u16,pub y:u16}
pub enum Control{
    Ready{key:ChannelKey,self_id:u64,roster:Roster,version:u8},Roster(Roster),Ping(u32),
    Started{stream:u32,format:Format},Stopped(u32),Watching{stream:u32,enabled:bool},
    Request(Request),Pending{stream:u32,id:u64},Granted(Grant),Denied{stream:u32,id:u64},Revoked{stream:u32,id:u64},
    Pointer(Pointer),Error(&'static str),
}
fn keys(j:&Json,n:usize)->bool{matches!(j,Json::Object(o) if o.len()==n)}
fn num(j:&Json,k:&str)->Option<u64>{j.get(k)?.number()}
fn id(j:&Json,k:&str)->Option<u64>{num(j,k).filter(|n|(1..=MAX_ID).contains(n))}
fn u32num(j:&Json,k:&str)->Option<u32>{u32::try_from(num(j,k)?).ok()}
fn grant_id(j:&Json,k:&str)->Option<u64>{u32num(j,k).filter(|n|*n>0).map(u64::from)}
fn stream_id(j:&Json)->Option<u32>{u32num(j,"streamId").filter(|n|*n>0)}
fn name(j:&Json,k:&str)->Option<String>{
    let s=j.get(k)?.text()?;((3..=32).contains(&s.len())&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')).then(||s.to_owned())
}
fn kind(j:&Json)->Option<Kind>{match j.get("kind")?.text()?{"camera"=>Some(Kind::Camera),"screen"=>Some(Kind::Screen),_=>None}}
fn format(j:&Json,control:bool,version:u8)->Option<Format>{
    let kind=kind(j)?;let width=u32num(j,"width")?;let height=u32num(j,"height")?;let fps=u8::try_from(num(j,"fps")?).ok()?;
    let profile=if version==2{WireProfile::parse(j.get("profile")?.text()?)?}else{WireProfile::Legacy};
    (profile.dimensions(width,height)&&(1..=profile.max_fps()).contains(&fps)&&
        (!control||kind==Kind::Screen)&&(profile!=WireProfile::Screen||kind==Kind::Screen)).then_some(Format{kind,width,height,fps,control,profile})
}
fn roster(j:&Json,version:u8)->Option<Roster>{
    let people=j.get("participants")?.array()?;
    if people.is_empty()||people.len()>8{return None}
    let people=people.iter().map(|p|{if !keys(p,2){return None}Some(Person{id:id(p,"userId")?,username:name(p,"username")?})}).collect::<Option<Vec<_>>>()?;
    if people.windows(2).any(|w|w[0].id>=w[1].id){return None}
    let streams=j.get("streams")?.array()?;
    if streams.len()>2{return None}
    let streams=streams.iter().map(|s|{
        if !keys(s,if version==2{9}else{8}){return None}
        let control=s.get("controlCapable")?.boolean()?;let f=format(s,control,version)?;
        let owner=id(s,"ownerId")?;let controller=num(s,"controllerId")?;
        if !people.iter().any(|p|p.id==owner)||controller!=0&&(!control||controller==owner||!people.iter().any(|p|p.id==controller)){return None}
        Some(Stream{id:stream_id(s)?,owner,kind:f.kind,width:f.width,height:f.height,fps:f.fps,control,controller,profile:f.profile})
    }).collect::<Option<Vec<_>>>()?;
    if streams.windows(2).any(|w|w[0].id>=w[1].id)||streams.iter().enumerate().any(|(i,s)|streams[..i].iter().any(|p|p.owner==s.owner||p.kind==Kind::Screen&&s.kind==Kind::Screen)){return None}
    Some(Roster{people,streams})
}
fn reason(j:&Json)->Option<()>{let s=j.get("reason")?.text()?;(!s.is_empty()&&s.len()<=32&&s.bytes().all(|b|b.is_ascii_lowercase()||b==b'_')).then_some(())}
pub fn control_for(version:u8,bytes:&[u8])->Result<Control,Error>{
    fn parse(version:u8,bytes:&[u8])->Option<Control>{
        if bytes.len()>4096{return None}let j=account_json::parse(bytes)?;
        Some(match j.get("type")?.text()?{
            "ready" if keys(&j,8)&&num(&j,"version")==Some(u64::from(version))&&j.get("codec")?.text()==Some(if version==2{"jpeg2"}else{"jpeg1"})=>{
                let self_id=id(&j,"selfId")?;let r=roster(&j,version)?;
                if !r.people.iter().any(|p|p.id==self_id){return None}
                Control::Ready{key:ChannelKey{community:id(&j,"communityId")?,channel:id(&j,"channelId")?},self_id,roster:r,version}
            }
            "roster" if keys(&j,3)=>Control::Roster(roster(&j,version)?),
            "ping" if keys(&j,2)=>Control::Ping(u32num(&j,"n")?),
            "started" if keys(&j,if version==2{7}else{6})=>Control::Started{stream:stream_id(&j)?,format:format(&j,false,version)?},
            "stopped" if keys(&j,2)=>Control::Stopped(stream_id(&j)?),
            "watching" if keys(&j,3)=>Control::Watching{stream:stream_id(&j)?,enabled:j.get("enabled")?.boolean()?},
            "control.request" if keys(&j,5)=>Control::Request(Request{stream:stream_id(&j)?,id:grant_id(&j,"requestId")?,requester:id(&j,"requesterId")?,name:name(&j,"requesterName")?}),
            "control.pending" if keys(&j,3)=>Control::Pending{stream:stream_id(&j)?,id:grant_id(&j,"requestId")?},
            "control.granted" if keys(&j,6)&&num(&j,"expiresIn")==Some(120)=>Control::Granted(Grant{stream:stream_id(&j)?,id:grant_id(&j,"grantId")?,owner:id(&j,"ownerId")?,controller:id(&j,"controllerId")?,expires:120}),
            "control.denied" if keys(&j,4)=>{reason(&j)?;Control::Denied{stream:stream_id(&j)?,id:grant_id(&j,"requestId")?}},
            "control.revoked" if keys(&j,4)=>{reason(&j)?;Control::Revoked{stream:stream_id(&j)?,id:grant_id(&j,"grantId")?}},
            "input" if keys(&j,7)=>Control::Pointer(Pointer{stream:stream_id(&j)?,grant:grant_id(&j,"grantId")?,seq:u32num(&j,"seq")?,controller:id(&j,"controllerId")?,x:u16::try_from(num(&j,"x")?).ok()?,y:u16::try_from(num(&j,"y")?).ok()?}),
            "error" if keys(&j,2)=>Control::Error(match j.get("code")?.text()?{
                "media_busy"|"media_full"=>"Видеотрансляция уже занята.",
                "media_unavailable"=>"Видеосервис недоступен.",
                "not_found"=>"Трансляция завершилась.",
                "not_granted"=>"Указатель не разрешён.",
                "invalid_request"=>"Запрос трансляции отклонён.",
                "limited"=>"Слишком много запросов видео.",
                _=>return None
            }),
            _=>return None,
        })
    }
    if !matches!(version,1|2){return Err(Error::Protocol)}
    parse(version,bytes).ok_or(Error::Protocol)
}
#[cfg(test)] pub fn control(bytes:&[u8])->Result<Control,Error>{control_for(1,bytes)}
pub fn start_for(version:u8,f:Format)->String{
    if version==2{format!(r#"{{"type":"start","kind":"{}","width":{},"height":{},"fps":{},"controlCapable":{},"profile":"{}"}}"#,f.kind.text(),f.width,f.height,f.fps,f.control,f.profile.text())}
    else{format!(r#"{{"type":"start","kind":"{}","width":{},"height":{},"fps":{},"controlCapable":{}}}"#,f.kind.text(),f.width,f.height,f.fps,f.control)}
}
#[cfg(test)] pub fn start(f:Format)->String{start_for(1,f)}
pub fn stop(stream:u32)->String{format!(r#"{{"type":"stop","streamId":{stream}}}"#)}
pub fn watch(stream:u32,enabled:bool)->String{format!(r#"{{"type":"watch","streamId":{stream},"enabled":{enabled}}}"#)}
pub fn request(stream:u32)->String{format!(r#"{{"type":"control.request","streamId":{stream}}}"#)}
pub fn answer(r:&Request,allow:bool)->String{format!(r#"{{"type":"control.answer","streamId":{},"requestId":{},"allow":{allow}}}"#,r.stream,r.id)}
pub fn revoke(g:Grant)->String{format!(r#"{{"type":"control.revoke","streamId":{},"grantId":{}}}"#,g.stream,g.id)}
pub fn pointer(g:Grant,seq:u32,x:u16,y:u16)->String{format!(r#"{{"type":"input","streamId":{},"grantId":{},"seq":{seq},"x":{x},"y":{y}}}"#,g.stream,g.id)}
pub fn client_frame_for(profile:WireProfile,stream:u32,seq:u32,jpeg:&[u8])->Option<Vec<u8>>{
    if stream==0||jpeg.len()>profile.max_jpeg()||!video_codec::jpeg_dimensions(jpeg).is_some_and(|(w,h)|profile.dimensions(w,h)){return None}
    let mut out=Vec::with_capacity(9+jpeg.len());out.push(1);out.extend_from_slice(&stream.to_be_bytes());out.extend_from_slice(&seq.to_be_bytes());out.extend_from_slice(jpeg);Some(out)
}
#[cfg(test)] pub fn client_frame(stream:u32,seq:u32,jpeg:&[u8])->Option<Vec<u8>>{client_frame_for(WireProfile::Legacy,stream,seq,jpeg)}
pub struct Frame<'a>{pub owner:u64,pub stream:u32,pub seq:u32,pub jpeg:&'a [u8]}
pub fn frame(bytes:&[u8])->Option<Frame<'_>>{
    if bytes.len()<29||bytes.len()>17+video_codec::MAX_JPEG||bytes[0]!=2{return None}
    let owner=u64::from_be_bytes(bytes[1..9].try_into().ok()?);let stream=u32::from_be_bytes(bytes[9..13].try_into().ok()?);
    if !(1..=MAX_ID).contains(&owner)||stream==0{return None}
    let jpeg=&bytes[17..];video_codec::jpeg_dimensions(jpeg)?;
    Some(Frame{owner,stream,seq:u32::from_be_bytes(bytes[13..17].try_into().ok()?),jpeg})
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn strict_media_contract_and_pointer_only(){
        let ok=br#"{"type":"ready","version":1,"communityId":4,"channelId":5,"selfId":1,"codec":"jpeg1","participants":[{"userId":1,"username":"alice"},{"userId":2,"username":"bobby"}],"streams":[{"streamId":9,"ownerId":2,"kind":"screen","width":640,"height":360,"fps":3,"controlCapable":true,"controllerId":0}]}"#;
        assert!(matches!(control(ok),Ok(Control::Ready{key:ChannelKey{community:4,channel:5},self_id:1,..})));
        assert!(control(br#"{"type":"input","streamId":1,"grantId":3,"seq":2,"controllerId":5,"x":65536,"y":20}"#).is_err());
        assert!(control(br#"{"type":"input","streamId":1,"grantId":3,"seq":2,"controllerId":5,"x":10,"y":20,"key":"A"}"#).is_err());
        assert!(matches!(control(br#"{"type":"input","streamId":1,"grantId":3,"seq":2,"controllerId":5,"x":65535,"y":20}"#),Ok(Control::Pointer(_))));
        let f=Format{kind:Kind::Screen,width:640,height:360,fps:3,control:true,profile:WireProfile::Legacy};
        assert_eq!(start(f),r#"{"type":"start","kind":"screen","width":640,"height":360,"fps":3,"controlCapable":true}"#);
    }
    #[test]fn v2_profile_fields_and_caps_are_exact(){
        let ack=br#"{"type":"started","streamId":7,"kind":"screen","width":1280,"height":720,"fps":8,"profile":"screen"}"#;
        assert!(matches!(control_for(2,ack),Ok(Control::Started{format:Format{profile:WireProfile::Screen,..},..})));
        assert!(control_for(1,ack).is_err());
        let missing=br#"{"type":"started","streamId":7,"kind":"screen","width":640,"height":360,"fps":5}"#;
        assert!(control_for(2,missing).is_err());
        assert!(control_for(2,br#"{"type":"started","streamId":7,"kind":"camera","width":1280,"height":720,"fps":8,"profile":"screen"}"#).is_err());
        assert!(control_for(2,br#"{"type":"started","streamId":7,"kind":"camera","width":960,"height":540,"fps":13,"profile":"motion"}"#).is_err());
        let f=Format{kind:Kind::Camera,width:960,height:540,fps:12,control:false,profile:WireProfile::Motion};
        assert!(start_for(2,f).contains(r#""profile":"motion""#));
    }

}

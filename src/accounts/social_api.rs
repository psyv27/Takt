//! Exact same-origin social API, no enumeration, remote URL or reusable
//! credential outside the existing one-account worker. Responses fail closed
//! on malformed IDs, unrelated participants, or oversized lists/images.
use super::*;
use std::collections::BTreeSet;
pub(super) const AVATAR_BODY_LIMIT:usize=((crate::avatar_file::MAX_AVATAR+2)/3)*4+32;
const CONTACT_LIMIT:usize=200;
const DM_LIMIT:usize=300;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Relation{None,Incoming,Outgoing,Friend,Blocked}
impl Relation{
    fn parse(s:&str)->Option<Self>{Some(match s{"none"=>Self::None,"incoming"=>Self::Incoming,"outgoing"=>Self::Outgoing,"friend"=>Self::Friend,"blocked"=>Self::Blocked,_=>return None})}
    pub fn label(self)->&'static str{match self{Self::None=>"Не в друзьях",Self::Incoming=>"Входящий запрос",Self::Outgoing=>"Исходящий запрос",Self::Friend=>"Друг",Self::Blocked=>"Заблокирован"}}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Profile{pub user_id:u64,pub username:String,pub display_name:String,pub about:String,pub has_avatar:bool,pub avatar_version:u64}
impl Profile{pub fn fallback(user_id:u64,username:String)->Self{Self{user_id,display_name:username.clone(),username,about:String::new(),has_avatar:false,avatar_version:0}}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Contact{pub profile:Profile,pub relation:Relation}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Lookup{pub user_id:u64,pub username:String,pub relation:Relation}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Conversation{pub user_id:u64,pub username:String,pub relation:Relation,pub can_send:bool,pub has_messages:bool,pub last_message_id:u64,pub updated_at:u64}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct DmPage{pub peer_id:u64,pub can_send:bool,pub messages:Vec<Message>,pub has_more:bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ContactAction{Request,Block,Accept,Decline,Cancel,Remove,Unblock}
impl ContactAction{
    pub fn text(self)->&'static str{match self{Self::Request=>"contact.request",Self::Block=>"contact.block",Self::Accept=>"contact.accept",Self::Decline=>"contact.decline",Self::Cancel=>"contact.cancel",Self::Remove=>"contact.remove",Self::Unblock=>"contact.unblock"}}
    fn is_name(self)->bool{matches!(self,Self::Request|Self::Block)}
}
fn keys(j:&Json,n:usize)->bool{matches!(j,Json::Object(o)if o.len()==n)}
fn uid(j:&Json)->Option<u64>{j.get("userId")?.number().filter(|n|valid_id(*n))}
fn number(j:&Json,k:&str)->Option<u64>{j.get(k)?.number().filter(|n|*n<=MAX_ID)}
fn username(j:&Json)->Option<String>{let s=j.get("username")?.text()?;valid_username(s).then(||s.to_owned())}
pub fn username_lookup(s:&str)->Result<&str,Error>{
    let s=s.trim();let s=s.strip_prefix('@').unwrap_or(s);
    valid_username(s).then_some(s).ok_or(Error::InvalidUsername)
}
fn plain(s:&str,scalars:usize,bytes:usize)->bool{
    s.len()<=bytes&&s.chars().count()<=scalars&&!s.chars().any(|c|c.is_control()||matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub fn profile_fields(display:&str,about:&str)->Result<(String,String),Error>{
    if !plain(display,64,256)||!plain(about,160,640){return Err(Error::InvalidRequest)}
    Ok((display.trim().to_owned(),about.trim().to_owned()))
}
fn profile(j:&Json)->Option<Profile>{
    let user_id=uid(j)?;let username=username(j)?;let display_name=j.get("displayName")?.text()?;let about=j.get("about")?.text()?;
    if display_name.trim().is_empty()||!plain(display_name,64,256)||!plain(about,160,640){return None}
    let has_avatar=j.get("hasAvatar")?.boolean()?;let avatar_version=number(j,"avatarVersion")?;
    if has_avatar&&avatar_version==0{return None}
    Some(Profile{user_id,username,display_name:display_name.into(),about:about.into(),has_avatar,avatar_version})
}
fn response_profile(j:&Json,peer:u64)->Result<Profile,Error>{
    if !keys(j,1){return Err(Error::Protocol)}
    let p=j.get("profile").filter(|p|keys(p,6)).and_then(profile).ok_or(Error::Protocol)?;
    (p.user_id==peer).then_some(p).ok_or(Error::Protocol)
}
fn relation(j:&Json)->Option<Relation>{Relation::parse(j.get("relation")?.text()?)}
fn contacts(j:&Json,own:u64)->Result<Vec<Contact>,Error>{
    let list=j.get("contacts").and_then(Json::array).filter(|a|keys(j,1)&&a.len()<=CONTACT_LIMIT).ok_or(Error::Protocol)?;
    let mut seen=BTreeSet::new();let mut result=Vec::with_capacity(list.len());
    for row in list{
        if !keys(row,7){return Err(Error::Protocol)}
        let p=profile(row).filter(|p|p.user_id!=own&&seen.insert(p.user_id)).ok_or(Error::Protocol)?;
        let relation=relation(row).filter(|r|*r!=Relation::None).ok_or(Error::Protocol)?;
        // The server intentionally masks blocked/unshared profiles; do not
        // use their private avatar flag/name even if a bad response exposes it.
        let p=if relation==Relation::Blocked{Profile::fallback(p.user_id,p.username)}else{p};
        result.push(Contact{profile:p,relation});
    }Ok(result)
}
fn lookup(j:&Json,own:u64,query:&str)->Result<Lookup,Error>{
    let row=j.get("contact").filter(|r|keys(j,1)&&keys(r,3)).ok_or(Error::Protocol)?;
    let user_id=uid(row).filter(|id|*id!=own).ok_or(Error::Protocol)?;
    let username=username(row).filter(|s|s.eq_ignore_ascii_case(query)).ok_or(Error::Protocol)?;
    let relation=relation(row).ok_or(Error::Protocol)?;
    Ok(Lookup{user_id,username,relation})
}
fn conversations(j:&Json,own:u64)->Result<Vec<Conversation>,Error>{
    let rows=j.get("conversations").and_then(Json::array).filter(|a|keys(j,1)&&a.len()<=DM_LIMIT).ok_or(Error::Protocol)?;
    let mut seen=BTreeSet::new();let mut out=Vec::with_capacity(rows.len());
    for row in rows{
        if !keys(row,7){return Err(Error::Protocol)}
        let user_id=uid(row).filter(|id|*id!=own&&seen.insert(*id)).ok_or(Error::Protocol)?;
        let username=username(row).ok_or(Error::Protocol)?;let relation=relation(row).ok_or(Error::Protocol)?;
        let can_send=row.get("canSend").and_then(Json::boolean).ok_or(Error::Protocol)?;
        let has_messages=row.get("hasMessages").and_then(Json::boolean).ok_or(Error::Protocol)?;
        let last_message_id=number(row,"lastMessageId").ok_or(Error::Protocol)?;let updated_at=number(row,"updatedAt").ok_or(Error::Protocol)?;
        if can_send&&relation!=Relation::Friend||has_messages!=(last_message_id!=0)||!has_messages&&updated_at!=0{return Err(Error::Protocol)}
        out.push(Conversation{user_id,username,relation,can_send,has_messages,last_message_id,updated_at});
    }Ok(out)
}
fn dm_page(j:&Json,own:u64,peer:u64,before:Option<u64>)->Result<DmPage,Error>{
    if !keys(j,4)||number(j,"peerId")!=Some(peer){return Err(Error::Protocol)}
    let can_send=j.get("canSend").and_then(Json::boolean).ok_or(Error::Protocol)?;
    let has_more=j.get("hasMore").and_then(Json::boolean).ok_or(Error::Protocol)?;
    let values=j.get("messages").and_then(Json::array).ok_or(Error::Protocol)?;
    if values.iter().any(|m|!keys(m,5)){return Err(Error::Protocol)}
    let messages=history(j)?;
    if (messages.is_empty()&&has_more)||messages.iter().any(|m|m.sender_id!=own&&m.sender_id!=peer||before.is_some_and(|id|m.id>=id)){return Err(Error::Protocol)}
    Ok(DmPage{peer_id:peer,can_send,messages,has_more})
}
fn dm_path(peer:u64,before:Option<u64>)->Result<String,Error>{
    if !valid_id(peer)||before.is_some_and(|id|!valid_id(id)){return Err(Error::InvalidRequest)}
    let base=format!("/api/dms/{peer}/messages");Ok(if let Some(id)=before{format!("{base}/before/{id}")}else{base})
}
fn ok(j:&Json)->Result<(),Error>{(keys(j,1)&&j.get("ok").and_then(Json::boolean)==Some(true)).then_some(()).ok_or(Error::Protocol)}
fn base64(data:&[u8])->String{
    const DIGITS:&[u8]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out=String::with_capacity(data.len().div_ceil(3)*4);
    for b in data.chunks(3){let a=b[0];let c=*b.get(1).unwrap_or(&0);let d=*b.get(2).unwrap_or(&0);
        for v in [a>>2,((a&3)<<4)|(c>>4),((c&15)<<2)|(d>>6),d&63].into_iter().enumerate(){
            out.push(if (v.0==2&&b.len()==1)||(v.0==3&&b.len()<3){'='}else{DIGITS[v.1 as usize] as char});
        }
    }out
}
fn avatar_body(jpeg:Option<&[u8]>)->Result<String,Error>{
    match jpeg{
        None=>Ok(r#"{"jpeg":null}"#.into()),
        Some(jpeg)=>{if !crate::avatar_file::valid_avatar(jpeg){return Err(Error::AvatarInvalid)}
            Ok(format!(r#"{{"jpeg":"{}"}}"#,base64(jpeg)))}
    }
}
fn avatar_bytes(session:&Session,peer:u64)->Result<Vec<u8>,Error>{
    if !valid_id(peer){return Err(Error::InvalidRequest)}
    unsafe{
        let origin=&session.origin;let path=format!("/api/profiles/{peer}/avatar");
        let web=Handle::new(WinHttpOpen(wide("Takt Accounts/1").as_ptr(),1,null(),null(),0))?;
        web.option(84,0x2000)?;check(WinHttpSetTimeouts(web.0,5000,5000,5000,5000))?;
        let connection=Handle::new(WinHttpConnect(web.0,wide(&origin.host).as_ptr(),origin.port,0))?;
        let req=Handle::new(WinHttpOpenRequest(connection.0,wide("GET").as_ptr(),wide(&path).as_ptr(),null(),null(),null(),0x0080_0000))?;
        req.option(63,1|2|4)?;
        let headers=Secret(format!("Accept: image/jpeg\r\nCache-Control: no-store\r\nCookie: __Host-takt={}\r\n",session.token.0));
        let mut w=wide(&headers.0);let sent=WinHttpSendRequest(req.0,w.as_ptr(),(w.len()-1) as u32,null(),0,0,0);
        wipe_utf16(&mut w);drop(headers);check(sent)?;check(WinHttpReceiveResponse(req.0,null_mut()))?;
        let mut status=0u32;let mut n=4u32;
        check(WinHttpQueryHeaders(req.0,19|0x2000_0000,null(),(&mut status as *mut u32).cast(),&mut n,null_mut()))?;
        if status!=200&&!(400..=599).contains(&status){return Err(Error::Protocol)}
        if status==200{
            let mut ct=[0u16;64];let mut len=(ct.len()*2) as u32;let mut index=0;
            check(WinHttpQueryHeaders(req.0,1,null(),ct.as_mut_ptr().cast(),&mut len,&mut index))?;
            if len%2!=0||len as usize>ct.len()*2||!String::from_utf16_lossy(&ct[..len as usize/2]).trim_end_matches('\0').eq_ignore_ascii_case("image/jpeg"){return Err(Error::Protocol)}
            len=(ct.len()*2) as u32;
            if WinHttpQueryHeaders(req.0,1,null(),ct.as_mut_ptr().cast(),&mut len,&mut index)!=0||GetLastError()!=12150{return Err(Error::Protocol)}
        }
        let max=if status==200{crate::avatar_file::MAX_AVATAR}else{4096};
        let mut buf=[0u8;8192];let mut data=Vec::new();
        loop{let mut n=0;check(WinHttpReadData(req.0,buf.as_mut_ptr().cast(),buf.len() as u32,&mut n))?;
            if n==0{break}if n as usize>buf.len()||data.len()+n as usize>max{return Err(Error::Protocol)}
            crate::performance::ACCOUNT_PAYLOAD.received(n as usize);data.extend_from_slice(&buf[..n as usize]);}
        if status!=200{if let Some(j)=account_json::parse(&data){return Err(Error::from_response(status,&j))}return Err(if status==404{Error::NotFound}else{Error::Protocol})}
        crate::avatar_file::valid_avatar(&data).then_some(data).ok_or(Error::Protocol)
    }
}
impl Session{
    pub fn my_profile(&self)->Result<Profile,Error>{
        let p=response_profile(&self.get("/api/profile")?,self.user.id)?;
        (p.username==self.user.username).then_some(p).ok_or(Error::Protocol)
    }
    pub fn profile(&self,peer:u64)->Result<Profile,Error>{
        if !valid_id(peer){return Err(Error::InvalidRequest)}
        response_profile(&self.get(&format!("/api/profiles/{peer}"))?,peer)
    }
    pub fn update_profile(&self,display:&str,about:&str)->Result<Profile,Error>{
        let (display,about)=profile_fields(display,about)?;
        let body=format!(r#"{{"action":"profile.update","displayName":{},"about":{}}}"#,account_json::quote(&display),account_json::quote(&about));
        let p=response_profile(&self.action(&body)?,self.user.id)?;
        (p.username==self.user.username).then_some(p).ok_or(Error::Protocol)
    }
    pub fn update_avatar(&self,jpeg:Option<&[u8]>)->Result<Profile,Error>{
        let body=avatar_body(jpeg)?;
        let p=response_profile(&request(&self.origin,"/api/profile/avatar",Some(&body),Some(&self.token),false)?.json,self.user.id)?;
        (p.username==self.user.username&&p.has_avatar==jpeg.is_some()).then_some(p).ok_or(Error::Protocol)
    }
    pub fn avatar(&self,peer:u64)->Result<crate::screen::Frame,Error>{
        crate::avatar_file::decode_avatar(&avatar_bytes(self,peer)?).ok_or(Error::Protocol)
    }
    pub fn contacts(&self)->Result<Vec<Contact>,Error>{contacts(&self.get("/api/contacts")?,self.user.id)}
    pub fn lookup_contact(&self,query:&str)->Result<Lookup,Error>{
        let query=username_lookup(query)?;
        let body=format!(r#"{{"username":{}}}"#,account_json::quote(query));
        lookup(&request(&self.origin,"/api/contacts/lookup",Some(&body),Some(&self.token),false)?.json,self.user.id,query)
    }
    pub fn contact_action(&self,action:ContactAction,username:&str,peer:u64)->Result<(),Error>{
        let body=if action.is_name(){
            let name=username_lookup(username)?;
            if name.eq_ignore_ascii_case(&self.user.username){return Err(Error::InvalidRequest)}
            format!(r#"{{"action":"{}","username":{}}}"#,action.text(),account_json::quote(name))
        }else{if !valid_id(peer)||peer==self.user.id{return Err(Error::InvalidRequest)}
            format!(r#"{{"action":"{}","userId":{peer}}}"#,action.text())};
        ok(&self.action(&body)?)
    }
    pub fn conversations(&self)->Result<Vec<Conversation>,Error>{conversations(&self.get("/api/dms")?,self.user.id)}
    pub fn dm_page(&self,peer:u64,before:Option<u64>)->Result<DmPage,Error>{
        if peer==self.user.id{return Err(Error::InvalidRequest)}
        dm_page(&self.get(&dm_path(peer,before)?)?,self.user.id,peer,before)
    }
    pub fn dm_send(&self,peer:u64,text:&str,nonce:&str)->Result<Message,Error>{
        if peer==self.user.id||!valid_id(peer)||!valid_nonce(nonce){return Err(Error::InvalidRequest)}
        let text=message_text(text)?;
        let body=format!(r#"{{"action":"dm.send","userId":{peer},"text":{},"clientNonce":"{nonce}"}}"#,account_json::quote(&text));
        if body.len()>4096{return Err(Error::InvalidMessage)}
        let response=self.action(&body)?;
        if !keys(&response,2)||number(&response,"peerId")!=Some(peer){return Err(Error::Protocol)}
        let m=response.get("message").filter(|j|keys(j,5)).and_then(message).ok_or(Error::Protocol)?;
        (m.sender_id==self.user.id&&m.username==self.user.username&&m.text==text).then_some(m).ok_or(Error::Protocol)
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn strict_social_contract_and_participant_validation(){
        let p=account_json::parse(br#"{"profile":{"userId":3,"username":"alice","displayName":"Alice","about":"","hasAvatar":false,"avatarVersion":4}}"#).unwrap();
        assert!(response_profile(&p,3).is_ok());assert!(response_profile(&p,5).is_err());
        let bad=account_json::parse(br#"{"profile":{"userId":3,"username":"alice","displayName":"Alice","about":"","hasAvatar":true,"avatarVersion":0}}"#).unwrap();
        assert!(response_profile(&bad,3).is_err());
        assert_eq!(username_lookup(" @Alice ").unwrap(),"Alice");assert!(username_lookup("Ali ce").is_err());
        assert!(profile_fields("  Я ","  Привет ").is_ok());assert!(profile_fields("a","x\nz").is_err());
        let response=account_json::parse(br#"{"peerId":2,"canSend":false,"messages":[{"id":5,"senderId":1,"username":"alice","text":"hello","createdAt":4}],"hasMore":false}"#).unwrap();
        assert!(dm_page(&response,1,2,None).is_ok());assert!(dm_page(&response,1,3,None).is_err());assert!(dm_page(&response,4,2,None).is_err());
        assert!(dm_page(&response,1,2,Some(5)).is_err());
        assert_eq!(dm_path(2,Some(5)).unwrap(),"/api/dms/2/messages/before/5");assert!(dm_path(0,None).is_err());
        assert_eq!(base64(b"abcde"),"YWJjZGU=");assert_eq!(avatar_body(None).unwrap(),r#"{"jpeg":null}"#);
        assert!(avatar_body(Some(b"not jpeg")).is_err());
        let disabled=account_json::parse(br#"{"conversations":[{"userId":2,"username":"disabled","relation":"friend","canSend":false,"hasMessages":true,"lastMessageId":5,"updatedAt":4}]}"#).unwrap();
        assert!(!conversations(&disabled,1).unwrap()[0].can_send);
        let unauthorized=account_json::parse(br#"{"conversations":[{"userId":2,"username":"disabled","relation":"none","canSend":true,"hasMessages":true,"lastMessageId":5,"updatedAt":4}]}"#).unwrap();
        assert!(conversations(&unauthorized,1).is_err());
    }

    #[test]
    #[ignore="isolated trusted TLS fixture with synthetic accounts; never local/live"]
    fn isolated_winhttp_social_profile_contacts_dm_roundtrip(){
        let var=|k:&str|std::env::var(k).unwrap();
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        assert!(matches!(std::env::var("GITHUB_ACTIONS").as_deref(),Ok("true")));
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        assert_ne!(a.user.id,b.user.id);
        assert_eq!(a.my_profile().unwrap().username,a.user.username);
        let profile=a.update_profile("Алекс · Test","Synthetic CI profile").unwrap();assert_eq!(profile.display_name,"Алекс · Test");
        let mut pixels=vec![0;128*128*4];
        for (i,p) in pixels.chunks_exact_mut(4).enumerate(){p.copy_from_slice(&[(i%128) as u8,(i/128) as u8,180,0]);}
        let frame=crate::screen::Frame::from_bgrx(128,128,pixels.into_boxed_slice()).unwrap();
        let jpeg=crate::video_codec::encode(&frame,75).unwrap();assert!(crate::avatar_file::valid_avatar(&jpeg));
        let updated=a.update_avatar(Some(&jpeg)).unwrap();assert!(updated.has_avatar&&updated.avatar_version>0);
        assert_eq!(avatar_bytes(&a,a.user.id).unwrap(),jpeg);assert_eq!(a.avatar(a.user.id).unwrap().dimensions(),(128,128));
        let found=b.lookup_contact(&format!("@{}",a.user.username.to_ascii_uppercase())).unwrap();
        assert_eq!(found.user_id,a.user.id);assert_eq!(found.relation,Relation::None);
        b.contact_action(ContactAction::Request,&a.user.username,a.user.id).unwrap();
        assert!(a.contacts().unwrap().iter().any(|c|c.profile.user_id==b.user.id&&c.relation==Relation::Incoming));
        a.contact_action(ContactAction::Accept,&b.user.username,b.user.id).unwrap();
        assert_eq!(b.profile(a.user.id).unwrap().display_name,"Алекс · Test");assert_eq!(b.avatar(a.user.id).unwrap().dimensions(),(128,128));
        assert!(a.conversations().unwrap().iter().any(|c|c.user_id==b.user.id&&c.can_send));
        let nonce=message_nonce().unwrap();let m=a.dm_send(b.user.id,"Synthetic private test",&nonce).unwrap();
        assert_eq!(a.dm_send(b.user.id,&m.text,&nonce).unwrap().id,m.id);
        let page=b.dm_page(a.user.id,None).unwrap();assert!(page.can_send&&page.messages.iter().any(|x|x.id==m.id&&x.sender_id==a.user.id));
        let back=b.dm_send(a.user.id,"Synthetic reply",&message_nonce().unwrap()).unwrap();
        assert!(a.dm_page(b.user.id,None).unwrap().messages.iter().any(|x|x.id==back.id&&x.sender_id==b.user.id));
        a.contact_action(ContactAction::Remove,&b.user.username,b.user.id).unwrap();
        assert!(!b.dm_page(a.user.id,None).unwrap().can_send);
        assert!(a.dm_send(b.user.id,"Denied",&message_nonce().unwrap()).is_err());
        assert!(a.dm_send(b.user.id,&m.text,&nonce).is_err());
        a.contact_action(ContactAction::Block,&b.user.username,b.user.id).unwrap();
        let readonly=b.dm_page(a.user.id,None).unwrap();assert!(!readonly.can_send&&readonly.messages.iter().any(|x|x.id==m.id));
        assert!(b.lookup_contact(&a.user.username).is_err());
        a.contact_action(ContactAction::Unblock,&b.user.username,b.user.id).unwrap();
        assert!(!a.dm_page(b.user.id,None).unwrap().can_send);
        let removed=a.update_avatar(None).unwrap();assert!(!removed.has_avatar&&removed.avatar_version>updated.avatar_version);
        assert!(a.avatar(a.user.id).is_err());println!("Native TLS social profile/avatar, exact lookup, mutual friend, DM nonce retry, readonly history and block verified");
    }
}

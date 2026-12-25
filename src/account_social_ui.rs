//! Native social pane. Account worker stays the only HTTPS owner; voice and
//! community drafts remain independent, and navigation never joins media.
use super::*;
use crate::{accounts::{Profile,Contact,Conversation,Relation,Lookup,ContactAction,DmPage},screen::Frame};
use std::{sync::Arc,path::PathBuf,collections::BTreeMap};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Request{Own,Catalog,Lookup,Action,Profile(u64),Edit,AvatarEdit,AvatarFetch(u64,u64),DmPage(u64,Option<u64>),DmSend(u64)}
pub(super) enum Op{
    Own,Catalog,Lookup(String),Action(ContactAction,String,u64),Profile(u64),
    Edit(String,String),AvatarUpload(PathBuf),AvatarRemove,AvatarFetch(u64,u64),
    DmPage(u64,Option<u64>),DmSend(u64,String,String),
}
impl Op{
    pub fn request(&self)->Request{match self{
        Self::Own=>Request::Own,Self::Catalog=>Request::Catalog,Self::Lookup(_)=>Request::Lookup,Self::Action(..)=>Request::Action,
        Self::Profile(id)=>Request::Profile(*id),Self::Edit(..)=>Request::Edit,Self::AvatarUpload(_)|Self::AvatarRemove=>Request::AvatarEdit,
        Self::AvatarFetch(id,ver)=>Request::AvatarFetch(*id,*ver),Self::DmPage(id,before)=>Request::DmPage(*id,*before),Self::DmSend(id,..)=>Request::DmSend(*id)
    }}
    pub fn perform(self,s:&Session)->Result<SocialUpdate,Error>{
        Ok(match self{
            Self::Own=>SocialUpdate::Profile(s.my_profile()?),
            Self::Catalog=>SocialUpdate::Catalog(s.contacts()?,s.conversations()?),
            Self::Lookup(query)=>SocialUpdate::Lookup(s.lookup_contact(&query)?),
            Self::Action(action,username,id)=>{s.contact_action(action,&username,id)?;SocialUpdate::Changed},
            Self::Profile(id)=>SocialUpdate::Profile(s.profile(id)?),
            Self::Edit(display,about)=>SocialUpdate::Profile(s.update_profile(&display,&about)?),
            Self::AvatarUpload(path)=>{let(jpeg,frame)=crate::avatar_file::prepare_file(&path).map_err(|_|Error::AvatarInvalid)?;
                SocialUpdate::AvatarEdited(s.update_avatar(Some(&jpeg))?,Some(Arc::new(frame)))},
            Self::AvatarRemove=>SocialUpdate::AvatarEdited(s.update_avatar(None)?,None),
            Self::AvatarFetch(id,ver)=>SocialUpdate::Avatar(id,ver,Arc::new(s.avatar(id)?)),
            Self::DmPage(id,before)=>SocialUpdate::DmPage(s.dm_page(id,before)?,before),
            Self::DmSend(id,text,nonce)=>{let message=s.dm_send(id,&text,&nonce)?;SocialUpdate::DmSent(id,nonce,message)},
        })
    }
}
pub(super) enum SocialUpdate{
    Profile(Profile),Catalog(Vec<Contact>,Vec<Conversation>),Lookup(Lookup),Changed,
    AvatarEdited(Profile,Option<Arc<Frame>>),Avatar(u64,u64,Arc<Frame>),
    DmPage(DmPage,Option<u64>),DmSent(u64,String,Message),
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Filter{Friends,Requests,Blocked,Dms}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Page{Contacts(Filter),Profile(u64),Dm(u64)}
#[derive(Clone)]
pub(super) struct Row{pub id:u64,pub username:String,pub display:String,pub relation:Relation,pub avatar:bool,pub version:u64,pub detail:String}
impl Row{
    fn from_contact(c:&Contact)->Self{
        Self{id:c.profile.user_id,username:c.profile.username.clone(),display:c.profile.display_name.clone(),relation:c.relation,
            avatar:c.profile.has_avatar,version:c.profile.avatar_version,detail:c.relation.label().into()}
    }
    fn from_lookup(l:&Lookup)->Self{Self{id:l.user_id,username:l.username.clone(),display:l.username.clone(),relation:l.relation,avatar:false,version:0,detail:l.relation.label().into()}}
    fn label(&self)->String{format!("{}\n@{} · {}",self.display,self.username,self.detail)}
}
struct Attempt{text:String,nonce:String,terminal:Option<Error>}
pub(super) struct Dm{
    pub peer:u64,pub username:String,pub display:String,pub can_send:bool,pub loaded:bool,pub more:bool,
    pub messages:Vec<Message>,
}
pub(super) struct Social{
    pub page:Option<Page>,pub own:Option<Profile>,pub profile:Option<Profile>,
    pub contacts:Vec<Contact>,pub conversations:Vec<Conversation>,pub lookup:Option<Lookup>,
    pub rows:Vec<Row>,pub selected:Option<u64>,pub dm:Option<Dm>,pub dm_rows:Vec<Box<ChatRow>>,
    avatars:BTreeMap<(u64,u64),Arc<Frame>>,avatar_failed:BTreeMap<(u64,u64),Instant>,
    drafts:BTreeMap<u64,String>,attempts:BTreeMap<u64,Attempt>,
    pub pending:Option<Request>,own_attempted:bool,supported:bool,pub(super) catalog_loaded:bool,
    pub note:String,last_poll:Instant,poll_needed:bool,return_filter:Filter,retry_after:Option<Instant>,
}
impl Default for Social{
    fn default()->Self{Self{page:None,own:None,profile:None,contacts:vec![],conversations:vec![],lookup:None,rows:vec![],selected:None,dm:None,dm_rows:vec![],
        avatars:BTreeMap::new(),avatar_failed:BTreeMap::new(),drafts:BTreeMap::new(),attempts:BTreeMap::new(),pending:None,own_attempted:false,supported:true,catalog_loaded:false,
        note:"Ваши друзья и личные сообщения.".into(),last_poll:Instant::now(),poll_needed:false,return_filter:Filter::Friends,retry_after:None}}
}
impl Social{
    pub fn visible(&self)->bool{self.page.is_some()}
    pub fn avatar(&self,id:u64,ver:u64)->Option<&Arc<Frame>>{self.avatars.get(&(id,ver))}
    pub fn displayed_avatar(&self,id:u64)->Option<&Arc<Frame>>{
        self.own.as_ref().filter(|p|p.user_id==id&&p.has_avatar).or(self.profile.as_ref().filter(|p|p.user_id==id&&p.has_avatar))
            .or_else(||self.contacts.iter().find(|c|c.profile.user_id==id&&c.profile.has_avatar).map(|c|&c.profile))
            .and_then(|p|self.avatar(id,p.avatar_version))
    }
    pub fn selected(&self)->Option<&Row>{self.rows.iter().find(|r|Some(r.id)==self.selected)}
    pub(super) fn cache(&mut self,id:u64,version:u64,frame:Option<Arc<Frame>>){
        self.avatars.retain(|(uid,_),_|*uid!=id);
        if let Some(frame)=frame{
            while self.avatars.len()>=24{
                let own=self.own.as_ref().map(|p|p.user_id);
                let Some(key)=self.avatars.keys().find(|(u,_)|Some(*u)!=own).copied()else{break};self.avatars.remove(&key);
            }self.avatars.insert((id,version),frame);
        }
        self.avatar_failed.retain(|(uid,_),_|*uid!=id);
    }
    fn prune_avatars(&mut self){
        let own=self.own.as_ref();let contacts=&self.contacts;let profile=self.profile.as_ref().filter(|p|self.page==Some(Page::Profile(p.user_id)));
        self.avatars.retain(|(id,version),_|own.is_some_and(|p|p.user_id==*id&&p.has_avatar&&p.avatar_version==*version)||
            profile.is_some_and(|p|p.user_id==*id&&p.has_avatar&&p.avatar_version==*version)||
            contacts.iter().any(|c|c.relation!=Relation::Blocked&&c.profile.user_id==*id&&c.profile.has_avatar&&c.profile.avatar_version==*version));
    }
    pub(super) fn rebuild_rows(&mut self,filter:Filter){
        self.rows=if filter==Filter::Dms{
            self.conversations.iter().map(|c|{
                let p=self.contacts.iter().find(|p|p.profile.user_id==c.user_id&&p.relation==Relation::Friend&&c.relation==Relation::Friend).map(|p|&p.profile);
                Row{id:c.user_id,username:c.username.clone(),display:p.map(|p|p.display_name.clone()).unwrap_or(c.username.clone()),
                    relation:c.relation,avatar:p.is_some_and(|p|p.has_avatar),version:p.map(|p|p.avatar_version).unwrap_or(0),
                    detail:if c.can_send{if c.has_messages{"Личные сообщения"}else{"Новая беседа"}}else{"История · только чтение"}.into()}
            }).collect()
        }else{
            self.contacts.iter().filter(|c|match filter{Filter::Friends=>c.relation==Relation::Friend,Filter::Requests=>matches!(c.relation,Relation::Incoming|Relation::Outgoing),Filter::Blocked=>c.relation==Relation::Blocked,_=>false}).map(Row::from_contact).collect()
        };
        if let Some(l)=&self.lookup{
            if let Some(p)=self.contacts.iter().find(|x|x.profile.user_id==l.user_id){
                if !self.rows.iter().any(|r|r.id==l.user_id){self.rows.insert(0,Row::from_contact(p));}
            }else if !self.rows.iter().any(|r|r.id==l.user_id){self.rows.insert(0,Row::from_lookup(l));}
        }
        if !self.rows.iter().any(|r|Some(r.id)==self.selected){self.selected=self.rows.first().map(|r|r.id);}
    }
    pub fn profile_current(&self,id:u64)->Option<&Profile>{
        self.own.as_ref().filter(|p|p.user_id==id)
            .or(self.profile.as_ref().filter(|p|p.user_id==id))
            .or_else(||if self.page==Some(Page::Profile(id)){None}else{self.contacts.iter().find(|c|c.profile.user_id==id&&c.relation!=Relation::Blocked).map(|c|&c.profile)})
    }
    fn remember_draft(&mut self,peer:u64,value:String){
        if value.is_empty(){self.drafts.remove(&peer);return}
        if self.drafts.len()>=32&&!self.drafts.contains_key(&peer){if let Some(old)=self.drafts.keys().next().copied(){self.drafts.remove(&old);}}
        self.drafts.insert(peer,value);
    }
    fn merge_dm(dm:&mut Dm,page:DmPage,before:bool){
        let incoming_first=page.messages.first().map(|m|m.id);
        let old_first=dm.messages.first().map(|m|m.id);
        for m in page.messages{if let Err(i)=dm.messages.binary_search_by_key(&m.id,|p|p.id){dm.messages.insert(i,m);}}
        // Server hard cap 500 retained messages; preserve every loaded page,
        // and do not prune real user history on routine polling.
        if dm.messages.len()>500{let n=dm.messages.len()-500;dm.messages.drain(..n);dm.more=true;}
        else if before||!dm.loaded||incoming_first.is_some_and(|id|old_first.is_none_or(|old|id<=old)){dm.more=page.has_more;}
        dm.can_send=page.can_send;dm.loaded=true;
    }
}

impl Panel{
    pub(super) unsafe fn create_social_controls(w:H,font:H,bold:H,small:H,title:H){
        button(w,small,SOCIAL_NAV,"Друзья / ЛС",0,0,100);
        text(w,title,SOCIAL_TITLE,"Друзья и ЛС",0,0,300,35);
        button(w,small,SOCIAL_CLOSE,"К каналам",0,0,90);
        for(id,label) in [(SOCIAL_FRIENDS,"Друзья"),(SOCIAL_REQUESTS,"Запросы"),(SOCIAL_BLOCKED,"Блок"),(SOCIAL_DMS,"Личные"),(SOCIAL_ME,"Профиль")]{button(w,small,id,label,0,0,100);}
        text(w,small,SOCIAL_LOOK_LABEL,"Добавить по точному @username (без общего поиска)",0,0,300,23);
        entry(w,font,SOCIAL_LOOKUP,"",false,33,0,0,300);
        button(w,bold,SOCIAL_FIND,"Найти",0,0,100);
        list(w,font,SOCIAL_LIST,0,0,300,120);
        text(w,bold,SOCIAL_SELECTED,"",0,0,300,24);
        text(w,small,SOCIAL_SELECTED_NOTE,"",0,0,300,25);
        for id in [SOCIAL_PRIMARY,SOCIAL_SECONDARY,SOCIAL_TERTIARY,SOCIAL_BLOCK_ACTION]{button(w,small,id,"",0,0,100);}
        text(w,small,SOCIAL_NOTE,"",0,0,340,34);
        text(w,bold,PROFILE_HEADING,"",0,0,320,28);
        text(w,small,PROFILE_USER,"",0,0,320,24);
        text(w,small,PROFILE_DISPLAY_LABEL,"Отображаемое имя (до 64 символов)",0,0,300,24);
        entry(w,font,PROFILE_DISPLAY,"",false,128,0,0,300);
        text(w,small,PROFILE_ABOUT_LABEL,"О себе · до 160 символов",0,0,300,24);
        entry(w,font,PROFILE_ABOUT,"",false,320,0,0,300);
        text(w,font,PROFILE_ABOUT_VIEW,"",0,0,300,80);
        button(w,bold,PROFILE_SAVE,"Сохранить профиль",0,0,170);
        button(w,small,PROFILE_AVATAR,"Фото PNG/JPEG",0,0,110);
        button(w,small,PROFILE_AVATAR_REMOVE,"Удалить фото",0,0,110);
        button(w,small,DM_OLDER,"Предыдущие",0,0,130);
        button(w,small,DM_REFRESH,"Обновить",0,0,110);
        text(w,small,DM_PRIVACY,"Личные сообщения · TLS, не E2EE · сервер читает текст",0,0,300,24);
        multiline(w,font,DM_HISTORY,true,0,0,300,120);
        text(w,small,DM_PROMPT,"Написать личное сообщение",0,0,300,20);
        multiline(w,font,DM_INPUT,false,0,0,300,40);
        button(w,bold,DM_SEND,"➤",0,0,60);
    }
    pub(super) unsafe fn social_controls(&self,signed:bool){
        let s=&self.social;
        self.show(SOCIAL_NAV,signed);self.enable(SOCIAL_NAV,signed);
        let visible=signed&&s.visible();
        let catalog=visible&&matches!(s.page,Some(Page::Contacts(_)));
        let profile=visible&&matches!(s.page,Some(Page::Profile(_)));
        let dm=visible&&matches!(s.page,Some(Page::Dm(_)));
        self.show(SOCIAL_TITLE,visible);self.show(SOCIAL_CLOSE,visible);self.enable(SOCIAL_CLOSE,visible);
        self.set_changed(SOCIAL_CLOSE,if catalog{"К каналам"}else{"К друзьям"});
        self.set_changed(SOCIAL_NAV,if visible{"← Друзья / ЛС"}else{"Друзья / ЛС"});
        self.show(SOCIAL_NOTE,visible);self.set_changed(SOCIAL_NOTE,&s.note);
        let filter=if let Some(Page::Contacts(f))=s.page{f}else{Filter::Friends};
        let selected=s.selected();
        self.set_changed(SOCIAL_TITLE,&match s.page{
            Some(Page::Contacts(_))=>"Друзья и ЛС".into(),
            Some(Page::Profile(id))=>if self.user.as_ref().is_some_and(|u|u.id==id){"Мой профиль".into()}else{"Профиль участника".into()},
            Some(Page::Dm(_))=>s.dm.as_ref().map(|d|format!("{} · @{}",d.display,d.username)).unwrap_or("Личные сообщения".into()),
            _=>"Друзья и ЛС".into(),
        });
        for (id,f,caption) in [(SOCIAL_FRIENDS,Filter::Friends,"Друзья"),(SOCIAL_REQUESTS,Filter::Requests,"Запросы"),(SOCIAL_BLOCKED,Filter::Blocked,"Блок"),(SOCIAL_DMS,Filter::Dms,"Личные")]{
            self.show(id,catalog);self.enable(id,catalog);self.set_changed(id,&if f==filter{format!("• {caption}")}else{caption.into()});
        }
        self.show(SOCIAL_ME,catalog);self.enable(SOCIAL_ME,catalog);
        for id in [SOCIAL_LOOK_LABEL,SOCIAL_LOOKUP,SOCIAL_FIND,SOCIAL_LIST]{self.show(id,catalog);}
        self.enable(SOCIAL_LOOKUP,catalog);self.enable(SOCIAL_FIND,catalog&&!self.pending&&s.supported);self.enable(SOCIAL_LIST,catalog);
        self.show(SOCIAL_SELECTED,catalog&&selected.is_some());self.show(SOCIAL_SELECTED_NOTE,catalog&&selected.is_some());
        if let Some(r)=selected{self.set_changed(SOCIAL_SELECTED,&format!("{} · @{}",r.display,r.username));self.set_changed(SOCIAL_SELECTED_NOTE,&r.detail);}
        let actions=if catalog{selected.map(|r|if filter==Filter::Dms&&s.lookup.as_ref().is_none_or(|l|l.user_id!=r.id){
            [Some("Открыть ЛС"),(r.relation==Relation::Friend).then_some("Профиль"),None,None]
        }else{match r.relation{
            Relation::Friend=>[Some("Открыть ЛС"),Some("Профиль"),Some("Удалить"),Some("Блокировать")],
            Relation::Incoming=>[Some("Принять"),Some("Отклонить"),Some("Профиль"),Some("Блокировать")],
            Relation::Outgoing=>[Some("Отменить"),Some("Профиль"),None,Some("Блокировать")],
            Relation::Blocked=>[Some("Разблокировать"),None,None,None],
            Relation::None=>[Some("Добавить"),None,None,Some("Блокировать")],
        }}).unwrap_or([None;4])}else{[None;4]};
        for(id,action) in [SOCIAL_PRIMARY,SOCIAL_SECONDARY,SOCIAL_TERTIARY,SOCIAL_BLOCK_ACTION].into_iter().zip(actions){
            self.show(id,action.is_some());self.enable(id,action.is_some()&&!self.pending&&s.supported&&(s.catalog_loaded||s.lookup.is_some()));self.set_changed(id,action.unwrap_or(""));
        }
        let prof=s.page.and_then(|page|if let Page::Profile(id)=page{s.profile_current(id)}else{None});
        let mine=prof.is_some_and(|p|self.user.as_ref().is_some_and(|u|u.id==p.user_id));
        for id in [PROFILE_HEADING,PROFILE_USER]{self.show(id,profile);}
        if let Some(p)=prof{self.set_changed(PROFILE_HEADING,&p.display_name);self.set_changed(PROFILE_USER,&format!("@{}",p.username));}
        else{self.set_changed(PROFILE_HEADING,"Загрузка профиля…");self.set_changed(PROFILE_USER,"");}
        for id in [PROFILE_DISPLAY_LABEL,PROFILE_DISPLAY,PROFILE_ABOUT_LABEL,PROFILE_ABOUT,PROFILE_SAVE,PROFILE_AVATAR,PROFILE_AVATAR_REMOVE]{
            self.show(id,profile&&mine);self.enable(id,profile&&mine&&!self.pending&&s.supported);
        }
        self.enable(PROFILE_AVATAR_REMOVE,profile&&mine&&prof.is_some_and(|p|p.has_avatar)&&!self.pending);
        self.show(PROFILE_ABOUT_VIEW,profile&&!mine);
        self.set_changed(PROFILE_ABOUT_VIEW,prof.map(|p|if p.about.is_empty(){"Нет описания."}else{p.about.as_str()}).unwrap_or(""));
        for id in [DM_OLDER,DM_REFRESH,DM_PRIVACY,DM_HISTORY,DM_INPUT,DM_SEND,DM_PROMPT]{self.show(id,dm);}
        let can_send=dm&&s.dm.as_ref().is_some_and(|d|d.loaded&&d.can_send);
        self.enable(DM_INPUT,can_send);self.enable(DM_SEND,can_send&&!self.pending);
        self.enable(DM_OLDER,dm&&!self.pending&&s.dm.as_ref().is_some_and(|d|d.more&&!d.messages.is_empty()));
        self.enable(DM_REFRESH,dm&&!self.pending);
        self.set_changed(DM_PROMPT,if can_send{"Написать личное сообщение"}else{"История · только чтение до подтверждённой дружбы"});
    }
    unsafe fn submit_social(&mut self,op:Op,label:&str)->bool{
        if self.pending||self.user.is_none(){return false}
        let request=op.request();
        if SetTimer(self.w,TIMER,100,0)==0{self.social.note="Не удалось запустить запрос.".into();self.enable_controls();return false}
        if self.commands.send(Operation::Social(op)).is_err(){KillTimer(self.w,TIMER);self.social.note="Служба аккаунтов остановилась.".into();self.enable_controls();return false}
        self.pending=true;self.social.pending=Some(request);
        if self.social.visible()&&!matches!(request,Request::AvatarFetch(..)){self.social.note=label.into();}
        self.enable_controls();true
    }
    unsafe fn store_dm_draft(&mut self){
        if let Some(Page::Dm(peer))=self.social.page{
            let text=self.read(DM_INPUT);self.social.remember_draft(peer,text);
        }
    }
    pub(super) unsafe fn close_social(&mut self){
        if !self.social.visible(){return}
        self.store_dm_draft();self.social.page=None;self.social.profile=None;self.social.lookup=None;
        self.social.dm=None;SendMessageW(self.child(DM_HISTORY),0x184,0,0);self.social.dm_rows.clear();
        self.clear_edit(DM_INPUT);self.social.prune_avatars();self.enable_controls();
    }
    pub(super) unsafe fn clear_social(&mut self){
        SendMessageW(self.child(DM_HISTORY),0x184,0,0);SendMessageW(self.child(SOCIAL_LIST),0x184,0,0);
        self.clear_edit(DM_INPUT);self.clear_edit(SOCIAL_LOOKUP);self.clear_edit(PROFILE_DISPLAY);self.clear_edit(PROFILE_ABOUT);self.social=Social::default();
    }
    unsafe fn open_social(&mut self){
        if self.user.is_none(){return}
        if self.social.visible(){self.close_social();return}
        if self.search_open{self.close_search();}
        self.leave_media_page();self.settings_open=false;self.voice_page=false;
        // Existing explicitly published share maintains persistent visible
        // red stop; leaving visual page revokes pointer/OS assistance.
        self.social.page=Some(Page::Contacts(Filter::Friends));self.social.note=if self.social.supported{"Выберите друга, запрос или найдите точное имя."}else{"Друзья и профили недоступны на этой версии сервера."}.into();
        self.social.lookup=None;self.social.selected=None;self.rebuild_social_list();self.enable_controls();
        self.social.poll_needed=true;self.social_tick();
    }
    unsafe fn select_filter(&mut self,filter:Filter){
        self.store_dm_draft();self.social.page=Some(Page::Contacts(filter));self.social.return_filter=filter;
        self.social.profile=None;self.social.lookup=None;self.social.selected=None;self.social.dm=None;
        SendMessageW(self.child(DM_HISTORY),0x184,0,0);self.social.dm_rows.clear();self.clear_edit(SOCIAL_LOOKUP);
        self.rebuild_social_list();self.enable_controls();self.social.poll_needed=true;
    }
    pub(super) unsafe fn rebuild_social_list(&mut self){
        let Some(Page::Contacts(f))=self.social.page else{return};self.social.rebuild_rows(f);
        let list=self.child(SOCIAL_LIST);let top=SendMessageW(list,0x18e,0,0).max(0) as usize;
        SendMessageW(list,0x184,0,0);for row in &self.social.rows{SendMessageW(list,0x180,0,wide(&row.label()).as_ptr() as isize);}
        if let Some(i)=self.social.rows.iter().position(|r|Some(r.id)==self.social.selected){SendMessageW(list,0x186,i,0);}
        if !self.social.rows.is_empty(){SendMessageW(list,0x197,top.min(self.social.rows.len()-1),0);}
        InvalidateRect(list,null(),0);
    }
    unsafe fn open_profile(&mut self,id:u64){
        self.store_dm_draft();self.social.profile=None;
        self.social.page=Some(Page::Profile(id));self.social.note="Загрузка профиля…".into();
        self.clear_edit(PROFILE_DISPLAY);self.clear_edit(PROFILE_ABOUT);
        if let Some(p)=self.social.profile_current(id).cloned(){self.present_profile(p);}
        self.enable_controls();self.social.poll_needed=true;self.social_tick();
    }
    pub(super) unsafe fn present_profile(&mut self,p:Profile){
        let own=self.user.as_ref().is_some_and(|u|u.id==p.user_id);
        if own{self.social.own=Some(p.clone());}
        if self.social.page==Some(Page::Profile(p.user_id)){
            self.social.profile=Some(p.clone());if own{self.set(PROFILE_DISPLAY,&p.display_name);self.set(PROFILE_ABOUT,&p.about);}
        }
        self.social.prune_avatars();
    }
    unsafe fn open_dm(&mut self,row:Row){
        self.store_dm_draft();self.social.page=Some(Page::Dm(row.id));self.social.profile=None;
        self.social.dm=Some(Dm{peer:row.id,username:row.username,display:row.display,can_send:false,loaded:false,more:false,messages:vec![]});
        SendMessageW(self.child(DM_HISTORY),0x184,0,0);self.social.dm_rows.clear();self.clear_edit(DM_INPUT);
        if let Some(text)=self.social.drafts.get(&row.id){self.set(DM_INPUT,text);}
        else if let Some(attempt)=self.social.attempts.get(&row.id){self.set(DM_INPUT,&attempt.text.replace('\n',"\r\n"));}
        self.social.note="Загрузка личной истории…".into();self.enable_controls();
        if !self.submit_social(Op::DmPage(row.id,None),"Загрузка личной истории…"){self.social.poll_needed=true;}
    }

    pub(super) unsafe fn render_dm(&mut self,prepend:bool){
        let list=self.child(DM_HISTORY);let old_top=SendMessageW(list,0x18e,0,0).max(0) as usize;
        let old_count=self.social.dm_rows.len();let old_visible=old_top+1>=old_count.saturating_sub(12);
        let anchor=self.social.dm_rows.get(old_top).map(|r|r.message_id);
        SendMessageW(list,0x184,0,0);self.social.dm_rows.clear();
        if let Some(dm)=&self.social.dm{
            let mut previous=None;
            for m in &dm.messages{
                let(timestamp,_)=local_message_time(m.created_at);let grouped=grouped_message(previous,m);previous=Some(m);
                let own=self.user.as_ref().is_some_and(|u|u.id==m.sender_id);
                let name=if own{self.social.own.as_ref().map(|p|p.display_name.clone()).unwrap_or(m.username.clone())}
                    else if dm.can_send{dm.display.clone()}else{m.username.clone()};
                for(i,body)in theme::split_message(&m.text,self.layout.main_w).into_iter().enumerate(){
                    self.social.dm_rows.push(Box::new(ChatRow{message_id:m.id,username:name.clone(),timestamp:timestamp.clone(),body,own,continuation:i!=0||grouped}));
                }
            }
        }
        for(i,row)in self.social.dm_rows.iter().enumerate(){SendMessageW(list,0x180,0,(&**row as *const ChatRow)as isize);SendMessageW(list,0x1a0,i,theme::measure_row(list,row)as isize);}
        if !self.social.dm_rows.is_empty(){
            let index=if prepend||!old_visible{anchor.and_then(|id|self.social.dm_rows.iter().position(|r|r.message_id==id)).unwrap_or(0)}
                else{self.social.dm_rows.len()-1};SendMessageW(list,0x197,index,0);
        }
    }
    unsafe fn send_dm(&mut self){
        let Some(dm)=self.social.dm.as_ref().filter(|d|d.loaded&&d.can_send)else{return};
        if self.pending||self.social.page!=Some(Page::Dm(dm.peer)){return}let peer=dm.peer;
        let text=match accounts::message_text(&self.read(DM_INPUT)){Ok(v)=>v,Err(e)=>{self.social.note=e.message().into();self.enable_controls();return}};
        let same=self.social.attempts.get(&peer).is_some_and(|a|a.text==text);
        if same{if let Some(e)=self.social.attempts.get(&peer).and_then(|a|a.terminal){self.social.note=e.message().into();self.enable_controls();return}}
        else{
            if self.social.attempts.contains_key(&peer)&&!self.confirm("Предыдущее личное сообщение могло быть доставлено. Отправить новый текст как новое сообщение?"){return}
            let nonce=match accounts::message_nonce(){Ok(n)=>n,Err(e)=>{self.social.note=e.message().into();self.enable_controls();return}};
            if self.social.attempts.len()>=32&&!self.social.attempts.contains_key(&peer){self.social.note="Завершите прежние неподтверждённые отправки.".into();self.enable_controls();return;}
            self.social.attempts.insert(peer,Attempt{text:text.clone(),nonce,terminal:None});
        }
        let nonce=self.social.attempts[&peer].nonce.clone();
        self.social.remember_draft(peer,text.clone());self.submit_social(Op::DmSend(peer,text,nonce),"Отправка личного сообщения…");
    }
    unsafe fn act_contact(&mut self,row:Row,action:ContactAction){
        if self.pending{return}
        let confirmed=match action{
            ContactAction::Remove=>self.confirm(&format!("Удалить @{} из друзей? История ЛС сохранится только для чтения.",row.username)),
            ContactAction::Block=>self.confirm(&format!("Заблокировать @{}? Новые личные сообщения и запросы будут недоступны.",row.username)),
            ContactAction::Unblock=>self.confirm(&format!("Разблокировать @{}? Дружба автоматически не восстановится.",row.username)),
            _=>true,
        };
        if confirmed{self.submit_social(Op::Action(action,row.username,row.id),"Обновление контакта…");}
    }
    pub(super) unsafe fn social_command(&mut self,id:i32,code:usize)->bool{
        if !(SOCIAL_NAV..=LAST_CONTROL).contains(&id){return false}
        if id==SOCIAL_NAV&&code==0{self.open_social();return true}
        if !self.social.visible(){return true}
        if id==SOCIAL_LIST&&(code==1||code==2){
            let i=SendMessageW(self.child(id),0x188,0,0) as usize;
            self.social.selected=self.social.rows.get(i).map(|r|r.id);self.enable_controls();
            if code==2&&!self.pending{self.social_command(SOCIAL_PRIMARY,0);}return true
        }
        if code!=0{return true}
        match id{
            SOCIAL_CLOSE=>if matches!(self.social.page,Some(Page::Contacts(_))){self.close_social();}else{self.select_filter(self.social.return_filter);},
            SOCIAL_FRIENDS=>self.select_filter(Filter::Friends),
            SOCIAL_REQUESTS=>self.select_filter(Filter::Requests),
            SOCIAL_BLOCKED=>self.select_filter(Filter::Blocked),
            SOCIAL_DMS=>self.select_filter(Filter::Dms),
            SOCIAL_ME=>if let Some(id)=self.user.as_ref().map(|u|u.id){self.open_profile(id);},
            SOCIAL_FIND=>if !self.pending{let query=self.read(SOCIAL_LOOKUP);match accounts::username_lookup(&query){
                Ok(name)=>{self.submit_social(Op::Lookup(name.into()),"Точный поиск имени…");},
                Err(e)=>{self.social.note=e.message().into();self.enable_controls();}
            }},
            SOCIAL_PRIMARY|SOCIAL_SECONDARY|SOCIAL_TERTIARY|SOCIAL_BLOCK_ACTION=>{
                let Some(row)=self.social.selected().cloned()else{return true};
                if self.pending||!self.social.catalog_loaded&&self.social.lookup.is_none(){return true}
                let dm_list=self.social.page==Some(Page::Contacts(Filter::Dms))&&self.social.lookup.as_ref().is_none_or(|l|l.user_id!=row.id);
                if dm_list{
                    if id==SOCIAL_PRIMARY{self.open_dm(row);}
                    else if id==SOCIAL_SECONDARY&&row.relation==Relation::Friend{self.open_profile(row.id);}
                }else if id==SOCIAL_BLOCK_ACTION&&row.relation!=Relation::Blocked{self.act_contact(row,ContactAction::Block);}
                else{match(row.relation,id){
                    (Relation::Friend,SOCIAL_PRIMARY)=>self.open_dm(row),
                    (Relation::Friend,SOCIAL_SECONDARY)|(Relation::Incoming,SOCIAL_TERTIARY)|(Relation::Outgoing,SOCIAL_SECONDARY)=>self.open_profile(row.id),
                    (Relation::Friend,SOCIAL_TERTIARY)=>self.act_contact(row,ContactAction::Remove),
                    (Relation::Incoming,SOCIAL_PRIMARY)=>self.act_contact(row,ContactAction::Accept),
                    (Relation::Incoming,SOCIAL_SECONDARY)=>self.act_contact(row,ContactAction::Decline),
                    (Relation::Outgoing,SOCIAL_PRIMARY)=>self.act_contact(row,ContactAction::Cancel),
                    (Relation::Blocked,SOCIAL_PRIMARY)=>self.act_contact(row,ContactAction::Unblock),
                    (Relation::None,SOCIAL_PRIMARY)=>self.act_contact(row,ContactAction::Request),_=>{}
                }}
            }
            PROFILE_SAVE|PROFILE_AVATAR|PROFILE_AVATAR_REMOVE=>{
                if self.pending||!self.user.as_ref().is_some_and(|u|self.social.page==Some(Page::Profile(u.id))&&self.social.own.is_some()){return true}
                match id{
                    PROFILE_SAVE=>{let name=self.read(PROFILE_DISPLAY);let about=self.read(PROFILE_ABOUT);
                        match accounts::profile_fields(&name,&about){
                            Ok((name,about))=>{self.submit_social(Op::Edit(name,about),"Сохранение профиля…");},
                            Err(_)=>{self.social.note="Имя до 64, описание до 160 символов (одна строка).".into();self.enable_controls();}
                        }}
                    PROFILE_AVATAR=>if let Some(path)=crate::avatar_file::choose(self.w){
                        self.submit_social(Op::AvatarUpload(path),"Подготовка выбранного фото 128×128…");
                    },
                    PROFILE_AVATAR_REMOVE=>if self.confirm("Удалить аватар профиля?"){
                        self.submit_social(Op::AvatarRemove,"Удаление аватара…");
                    },_=>{}
                }
            }
            DM_SEND=>self.send_dm(),
            DM_REFRESH|DM_OLDER=>{
                if let Some(d)=self.social.dm.as_ref(){
                    let peer=d.peer;let before=if id==DM_OLDER{if !d.more{return true}d.messages.first().map(|m|m.id)}else{None};
                    self.submit_social(Op::DmPage(peer,before),"Обновление личной истории…");
                }
            }
            _=>{}
        }true
    }

    pub(super) unsafe fn social_reply(&mut self,request:Request,result:Result<SocialUpdate,Error>){
        self.social.pending=None;self.social.last_poll=Instant::now();
        let update=match result{
            Err(e)=>{
                if matches!(e,Error::HistoryLimited|Error::LookupLimited|Error::ActionLimited|Error::Limited|Error::MessageLimited){self.social.retry_after=Some(Instant::now()+Duration::from_secs(60));}
                match request{
                    Request::Own if matches!(e,Error::Transport|Error::Protocol|Error::Busy)=>{self.social.own_attempted=false;self.social.retry_after=Some(Instant::now()+Duration::from_secs(30));self.social.note=e.message().into();}
                    Request::Own|Request::Catalog if e==Error::NotFound=>{self.social.supported=false;self.social.note="Друзья и профили недоступны на этой версии сервера.".into();}
                    Request::AvatarFetch(id,ver)=>{if self.social.avatar_failed.len()>=64{if let Some(key)=self.social.avatar_failed.keys().next().copied(){self.social.avatar_failed.remove(&key);}}self.social.avatar_failed.insert((id,ver),Instant::now());return}
                    Request::DmSend(peer)=>{
                        if let Some(d)=self.social.dm.as_mut().filter(|d|d.peer==peer){if matches!(e,Error::Forbidden|Error::NotFound|Error::ContactConflict){d.can_send=false;}}
                        if let Some(a)=self.social.attempts.get_mut(&peer){if matches!(e,Error::NonceConflict|Error::MessageExpired|Error::DmFull|Error::LimitReached){a.terminal=Some(e);}}
                        self.social.note=if matches!(e,Error::Transport|Error::Protocol|Error::Other){"Отправка не подтверждена. Повтор того же текста использует прежний идентификатор.".into()}
                            else if matches!(e,Error::DmFull|Error::LimitReached){"Лимит ЛС достигнут; старые сообщения сохранены.".into()}else{e.message().into()};
                        self.social.poll_needed=true;
                    }
                    Request::DmPage(peer,_)=>{
                        if let Some(d)=self.social.dm.as_mut().filter(|d|d.peer==peer){d.can_send=false;
                            if matches!(e,Error::Forbidden|Error::NotFound){d.messages.clear();d.more=false;d.loaded=false;self.render_dm(false);}}
                        self.social.note=e.message().into();
                    }
                    Request::Lookup=>{self.social.lookup=None;self.rebuild_social_list();self.social.note=if e==Error::NotFound{"Пользователь недоступен или не найден.".into()}else{e.message().into()};}
                    Request::Profile(id)=>{self.social.profile=None;self.social.cache(id,0,None);self.social.contacts.retain(|c|c.profile.user_id!=id);if self.social.page==Some(Page::Profile(id)){self.social.page=Some(Page::Contacts(self.social.return_filter));self.rebuild_social_list();self.social.note="Профиль недоступен.".into();self.social.poll_needed=true;}}
                    _=>{self.social.note=e.message().into();if e==Error::ContactConflict{self.social.poll_needed=true;}}
                }return
            },
            Ok(update)=>update
        };
        match update{
            SocialUpdate::Profile(p)=>{
                let mine=self.user.as_ref().is_some_and(|u|u.id==p.user_id);
                let current=mine||self.social.page==Some(Page::Profile(p.user_id));
                if current{self.present_profile(p);self.social.supported=true;self.social.note=if request==Request::Edit{"Профиль сохранён.".into()}else if self.social.visible(){"Профиль доступен.".into()}else{self.social.note.clone()};}
            }
            SocialUpdate::Catalog(contacts,conversations)=>{
                self.social.contacts=contacts;self.social.conversations=conversations;self.social.catalog_loaded=true;self.social.supported=true;
                self.social.lookup=None;self.social.prune_avatars();self.rebuild_social_list();
                if let Some(d)=self.social.dm.as_mut(){
                    if let Some(c)=self.social.conversations.iter().find(|c|c.user_id==d.peer){if !c.can_send{d.can_send=false;d.display=d.username.clone();}}
                    else{d.can_send=false;d.display=d.username.clone();}
                }
                if matches!(self.social.page,Some(Page::Contacts(_))){self.social.note="Список обновлён. ЛС доступны взаимным друзьям.".into();}
            }
            SocialUpdate::Lookup(found)=>{
                if matches!(self.social.page,Some(Page::Contacts(_))){
                    self.social.selected=Some(found.user_id);self.social.lookup=Some(found);self.rebuild_social_list();
                    self.social.note="Точное совпадение найдено.".into();
                }
            }
            SocialUpdate::Changed=>{
                self.social.lookup=None;self.social.poll_needed=true;self.social.catalog_loaded=false;self.social.contacts.clear();self.social.conversations.clear();self.social.profile=None;self.social.prune_avatars();self.rebuild_social_list();self.social.note="Действие выполнено. Обновление списка…".into();
            }
            SocialUpdate::AvatarEdited(profile,frame)=>{
                let(id,ver)=(profile.user_id,profile.avatar_version);
                let form=(self.social.page==Some(Page::Profile(id))).then(||(self.read(PROFILE_DISPLAY),self.read(PROFILE_ABOUT)));
                self.present_profile(profile);self.social.cache(id,ver,frame);
                if let Some((name,about))=form{self.set(PROFILE_DISPLAY,&name);self.set(PROFILE_ABOUT,&about);}
                self.social.note="Аватар обновлён.".into();
            }
            SocialUpdate::Avatar(id,version,frame)=>{
                if self.social.profile_current(id).is_some_and(|p|p.has_avatar&&p.avatar_version==version){self.social.cache(id,version,Some(frame));}
            }
            SocialUpdate::DmPage(page,before)=>{
                let peer=page.peer_id;
                if self.social.page==Some(Page::Dm(peer)){
                    if let Some(d)=self.social.dm.as_mut().filter(|d|d.peer==peer){
                        let changed=before.is_some()||d.can_send!=page.can_send||!d.loaded||
                            page.messages.iter().any(|m|d.messages.binary_search_by_key(&m.id,|p|p.id).is_err());
                        if !page.can_send{d.display=d.username.clone();
                            self.social.contacts.retain(|c|c.profile.user_id!=peer||c.relation!=Relation::Friend);
                            self.social.avatars.retain(|(id,_),_|*id!=peer);
                        }
                        Social::merge_dm(d,page,before.is_some());
                        self.social.note=if d.can_send{"Личная история обновляется автоматически.".into()}else{"Только чтение: отправка доступна взаимным друзьям.".into()};
                        if changed{self.render_dm(before.is_some());}
                        if let Some(e)=self.social.attempts.get(&peer).and_then(|a|a.terminal){self.social.note=e.message().into();}
                    }
                }
            }
            SocialUpdate::DmSent(peer,nonce,message)=>{
                if self.social.attempts.get(&peer).is_some_and(|a|a.nonce==nonce&&a.text==message.text){
                    self.social.attempts.remove(&peer);
                    if self.social.drafts.get(&peer).is_some_and(|s|accounts::message_text(s).ok().as_deref()==Some(&message.text)){
                        self.social.drafts.remove(&peer);
                    }
                    if self.social.page==Some(Page::Dm(peer)){
                        if accounts::message_text(&self.read(DM_INPUT)).ok().as_deref()==Some(&message.text){self.clear_edit(DM_INPUT);}
                        if let Some(d)=self.social.dm.as_mut(){
                            if let Err(i)=d.messages.binary_search_by_key(&message.id,|m|m.id){d.messages.insert(i,message);}
                            self.render_dm(false);
                        }
                        self.social.note="Сообщение принято сервером.".into();
                    }
                }
            }
        }
        InvalidateRect(self.w,null(),0);
    }
    /// Timer coexists with voice/media timers. No automatic sends, capture
    /// or network URLs. Refresh only own profile or visible social page.
    pub(super) unsafe fn social_tick(&mut self){
        if self.pending||self.user.is_none()||self.after_pending.is_some(){return}
        let now=Instant::now();
        if self.social.retry_after.is_some_and(|t|now<t){return}
        if !self.social.own_attempted{
            self.social.own_attempted=true;
            if !self.submit_social(Op::Own,"Загрузка профиля…"){self.social.own_attempted=false;}
            return
        }
        if !self.social.supported{return}
        let poll=self.social.poll_needed;let elapsed=now.duration_since(self.social.last_poll);
        let op=match self.social.page{
            Some(Page::Contacts(_)) if poll||elapsed>Duration::from_secs(10)&&self.social.lookup.is_none()=>Some(Op::Catalog),
            Some(Page::Profile(id)) if poll=>Some(if self.user.as_ref().is_some_and(|u|u.id==id){Op::Own}else{Op::Profile(id)}),
            Some(Page::Dm(id)) if poll||elapsed>Duration::from_secs(5)=>Some(Op::DmPage(id,None)),
            _=>None,
        };
        if let Some(op)=op{
            self.social.poll_needed=false;let label=match op.request(){Request::DmPage(..)=>"Обновление личной истории…",Request::Catalog=>"Обновление контактов…",_=>"Загрузка профиля…"};
            self.submit_social(op,label);return
        }
        // Only own avatar and focused profile/selected contact. Bounded cache
        // with cooldown; no eager directory of images or unscoped fetch.
        let wanted=match self.social.page{
            Some(Page::Profile(id))=>self.social.profile_current(id).cloned(),
            Some(Page::Contacts(_))=>self.social.selected().and_then(|r|self.social.profile_current(r.id)).cloned(),
            _=>self.social.own.clone(),
        };
        if let Some(p)=wanted.filter(|p|p.has_avatar&&self.social.avatar(p.user_id,p.avatar_version).is_none()&&
            self.social.avatar_failed.get(&(p.user_id,p.avatar_version)).is_none_or(|t|t.elapsed()>Duration::from_secs(60))){
            self.submit_social(Op::AvatarFetch(p.user_id,p.avatar_version),"Загрузка аватара…");
        }
    }
}

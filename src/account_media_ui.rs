//! Account shell integration. Only explicit local UI actions open camera,
//! preview screen/window, publish, subscribe, or approve/arm named assistance.
use super::*;
use crate::{group_media::{MediaCall,Snapshot as MediaSnapshot},video_capture::{self,Preview,Profile,Target},media_protocol::{Kind,DesktopEvent,Nav},attended_control::Guard,screen::Frame};
use std::sync::Arc;

pub struct MediaUi{
    pub page:bool,pub key:Option<ChannelKey>,pub ticket_pending:bool,pub call:Option<MediaCall>,
    pub snapshot:Option<MediaSnapshot>,pub profile:Profile,pub preview:Option<Arc<Preview>>,
    pub preview_frame:Option<Arc<Frame>>,pub chooser:bool,pub sources:Vec<Target>,
    pub source:Option<usize>,pub selected_stream:Option<u32>,pub stream_rows:Vec<u32>,
    pub prefer_local:bool,pub status:String,pub preview_fps:u32,pub overlay:H,#[cfg_attr(test,allow(dead_code))] pub overlay_text:String,pub hotkey_owner:H,
    pub desktop_guard:Option<Guard>,pub viewer_high:Option<u16>,
}
impl Default for MediaUi{
    fn default()->Self{Self{page:false,key:None,ticket_pending:false,call:None,snapshot:None,profile:Profile::Auto,preview:None,
        preview_frame:None,chooser:false,sources:Vec::new(),source:None,selected_stream:None,stream_rows:Vec::new(),prefer_local:true,
        status:"Камера и экран выключены.".into(),preview_fps:0,overlay:0,overlay_text:String::new(),hotkey_owner:0,desktop_guard:None,viewer_high:None}}
}
impl MediaUi{
    pub fn version(&self)->u8{self.snapshot.as_ref().map(|s|s.version).unwrap_or(2)}
    pub fn ready(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.active&&s.ready)}
    pub fn publishing(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.publishing.is_some()||s.starting||s.stopping)}
    pub fn assistance_active(&self)->bool{
        self.desktop_guard.is_some()||self.snapshot.as_ref().is_some_and(|s|s.request.is_some()||s.pending||s.grant.is_some()||
            s.desktop_request.is_some()||s.desktop_pending||s.desktop_grant.is_some())
    }
    pub fn host_desktop_waiting_or_active(&self)->bool{
        self.snapshot.as_ref().is_some_and(|s|s.desktop_owner_wait||s.desktop_grant.is_some_and(|g|g.grant.owner==s.self_id))
    }
    fn viewer_desktop(&self)->bool{self.page&&!self.chooser&&!self.showing_local()&&self.snapshot.as_ref().is_some_and(|s|s.remote_fresh&&s.desktop_grant.is_some_and(|g|g.armed&&g.grant.controller==s.self_id&&s.watched==Some(g.grant.stream)))}
    pub fn live(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.publishing.is_some())}
    pub fn shown_frame(&self)->Option<&Arc<Frame>>{
        if self.chooser{return None}
        if self.prefer_local{self.preview_frame.as_ref().or_else(||self.snapshot.as_ref()?.remote.as_ref())}
        else{self.snapshot.as_ref().and_then(|s|s.remote.as_ref()).or(self.preview_frame.as_ref())}
    }
    pub fn showing_local(&self)->bool{self.shown_frame().is_some_and(|f|self.preview_frame.as_ref().is_some_and(|local|Arc::ptr_eq(local,f)))}
}
impl Drop for MediaUi{
    fn drop(&mut self){self.desktop_guard=None;if let Some(p)=self.preview.as_ref(){p.stop();}self.call=None;if self.hotkey_owner!=0{unsafe{UnregisterHotKey(self.hotkey_owner,MEDIA_HOTKEY);}}if self.overlay!=0{unsafe{DestroyWindow(self.overlay);}}}
}
pub const MEDIA_STOP_MESSAGE:u32=0x8000+91;
pub const MEDIA_HOTKEY:i32=0x6d31;
pub const MEDIA_ARM_MESSAGE:u32=0x8000+92;
pub const MEDIA_OVERRIDE_MESSAGE:u32=0x8000+93;
#[link(name="user32")]extern "system"{fn ScreenToClient(w:H,p:*mut Point)->i32;}
pub unsafe fn screen_to_client(w:H,p:&mut Point)->bool{ScreenToClient(w,p)!=0}

#[cfg(not(test))]
mod overlay{
    use super::*;
    #[link(name="user32")]
    extern "system"{
        fn SetWindowLongPtrW(w:H,index:i32,value:isize)->isize;
        fn GetWindowLongPtrW(w:H,index:i32)->isize;
        fn PostMessageW(w:H,msg:u32,wp:usize,lp:isize)->i32;
        fn SetWindowPos(w:H,after:H,x:i32,y:i32,cx:i32,cy:i32,flags:u32)->i32;
    }
    unsafe extern "system" fn proc(w:H,msg:u32,wp:usize,lp:isize)->isize{
        match msg{
            0x14=>return 1,
            0x21=>return 3, // MA_NOACTIVATE, never steal game/application focus
            0xfe|0xff=>{
                // No GetRawInputData, key identity, event contents, or positions.
                // Any notification while registered ends actual input immediately.
                crate::attended_control::local_activity();
                let owner=GetWindowLongPtrW(w,-21) as H;
                if owner!=0{PostMessageW(owner,MEDIA_OVERRIDE_MESSAGE,0,0);}
                return DefWindowProcW(w,msg,wp,lp)
            }
            0x202|0x10=>{
                let owner=GetWindowLongPtrW(w,-21) as H;
                if owner!=0{
                    let mut r=Rect::default();GetClientRect(w,&mut r);
                    let x=(lp as u16 as i16) as i32;
                    if msg==0x10||x>=r.right-px(76){PostMessageW(owner,MEDIA_STOP_MESSAGE,0,0);}
                    else if x>=r.right-px(176)&&r.right>px(400){PostMessageW(owner,MEDIA_ARM_MESSAGE,0,0);}
                }return 0
            }
            0xf=>{
                let mut ps:Paint=zeroed();let d=BeginPaint(w,&mut ps);
                let mut r=Rect::default();GetClientRect(w,&mut r);
                let mut text=[0u16;256];let n=GetWindowTextW(w,text.as_mut_ptr(),text.len() as i32).max(0) as usize;
                let title=String::from_utf16_lossy(&text[..n]);let desktop=r.right>px(400);
                theme::raw_fill(d,r,if desktop{0x672739}else{theme::SIDE});
                let stop=Rect{left:r.right-px(73),top:px(3),right:r.right-px(3),bottom:r.bottom-px(3)};
                theme::raw_round(d,stop,0x943c51,6);
                let f=theme::font(12,600);
                let mut right=stop.left;
                if desktop{
                    let arm=Rect{left:stop.left-px(99),right:stop.left-px(4),..stop};
                    theme::raw_round(d,arm,if title.starts_with("ВКЛЮЧИТЕ"){0x5b69dc}else{0x993347},6);
                    theme::label(d,f,if title.starts_with("ВКЛЮЧИТЕ"){"Включить"}else{"Отозвать"},arm,theme::TEXT,1);
                    right=arm.left;
                }
                theme::label(d,f,&title,Rect{left:px(8),right:right-px(4),..r},theme::TEXT,0);
                theme::label(d,f,"Стоп",stop,theme::TEXT,1);DeleteObject(f);
                EndPaint(w,&ps);return 0
            }
            _=>{}
        }
        DefWindowProcW(w,msg,wp,lp)
    }
    pub unsafe fn resize(w:H,owner:H,desktop:bool){
        let mut info=MonitorInfo{size:std::mem::size_of::<MonitorInfo>() as u32,..Default::default()};
        let area=if GetMonitorInfoW(MonitorFromWindow(owner,2),&mut info)!=0{info.work}else{Rect{left:0,top:0,right:GetSystemMetrics(0),bottom:GetSystemMetrics(1)}};
        let width=px(if desktop{574}else{260}).min((area.right-area.left-px(16)).max(px(260)));
        SetWindowPos(w,usize::MAX,area.right-width-px(12),area.top+px(12),width,px(39),0x10|0x40);
    }
    pub unsafe fn create(owner:H)->H{
        let instance=GetModuleHandleW(null());let name=wide("TaktMediaStopIndicator");
        let class=Class{style:3,proc,cls:0,win:0,instance,icon:0,cursor:LoadCursorW(0,32512),brush:0,menu:null(),name:name.as_ptr()};
        RegisterClassW(&class);
        let mut info=MonitorInfo{size:std::mem::size_of::<MonitorInfo>() as u32,..Default::default()};
        let area=if GetMonitorInfoW(MonitorFromWindow(owner,2),&mut info)!=0{info.work}
            else{Rect{left:0,top:0,right:GetSystemMetrics(0),bottom:GetSystemMetrics(1)}};
        // Unowned topmost tool window: stays visible when the account shell
        // is minimized, never accepts keyboard input or captures mouse.
        let w=CreateWindowExW(0x08000000|0x80|8,name.as_ptr(),wide("Takt · Эфир").as_ptr(),0x80800000,
            area.right-px(272),area.top+px(12),px(260),px(36),0,0,instance,0);
        if w!=0{SetWindowLongPtrW(w,-21,owner as isize);ShowWindow(w,4);}
        w
    }
}
impl Panel{
    pub(super) unsafe fn create_media_controls(w:H,font:H,bold:H,small:H,title_font:H){
        button(w,small,MEDIA_NAV,"Видео / экран",0,0,100);
        button(w,small,MEDIA_STOP,"Стоп",0,0,80);
        text(w,small,MEDIA_STATUS,"",0,0,220,24);
        text(w,title_font,MEDIA_TITLE,"Видео и трансляция",0,0,300,35);
        button(w,bold,MEDIA_CAMERA,"Камера",0,0,100);
        button(w,bold,MEDIA_SCREEN,"Экран / окно",0,0,100);
        button(w,small,MEDIA_PROFILE,"Авто · 360p",0,0,100);
        text(w,small,MEDIA_INFO,"",0,0,350,42);
        list(w,font,MEDIA_SOURCES,0,0,300,100);
        button(w,bold,MEDIA_PREVIEW,"Предпросмотр",0,0,150);
        button(w,bold,MEDIA_START,"Начать эфир",0,0,150);
        text(w,bold,MEDIA_STREAM_TITLE,"ТРАНСЛЯЦИИ",0,0,180,30);
        list(w,font,MEDIA_STREAMS,0,0,200,100);
        button(w,font,MEDIA_WATCH,"Смотреть",0,0,100);
        button(w,small,MEDIA_REQUEST,"Указатель",0,0,160);
        button(w,small,MEDIA_DESKTOP_REQUEST,"Управление ПК",0,0,160);
        button(w,small,MEDIA_ALLOW,"Разрешить",0,0,100);
        button(w,small,MEDIA_DENY,"Отклонить",0,0,100);
        button(w,small,MEDIA_REVOKE,"Отозвать указатель",0,0,180);
        button(w,small,MEDIA_VIEW_TOGGLE,"Мой кадр",0,0,120);
    }
    pub(super) unsafe fn media_controls(&self,voicing:bool,voice_ready:bool){
        let m=&self.media;let page=voicing&&m.page&&!self.settings_open&&!self.search_open&&!self.social.visible();
        self.show(MEDIA_NAV,voicing);self.enable(MEDIA_NAV,voice_ready);
        self.set(MEDIA_NAV,if page{"К чату"}else{"Видео / экран"});
        let capturing=m.preview.is_some()||m.publishing();
        self.show(MEDIA_STOP,voicing&&capturing);self.enable(MEDIA_STOP,capturing);
        self.show(MEDIA_STATUS,voicing&&capturing);
        let status=if m.host_desktop_waiting_or_active(){"● УПРАВЛЕНИЕ ПК"}else if m.preview.as_ref().is_some_and(|p|p.stopping())||m.snapshot.as_ref().is_some_and(|s|s.stopping){"Остановка видео…"}else if m.live(){"● В ЭФИРЕ"}
            else if m.snapshot.as_ref().is_some_and(|s|s.starting){"Подключение эфира…"}else{"Локальный предпросмотр"};
        self.set(MEDIA_STATUS,&if m.live()&&m.hotkey_owner!=0{format!("{status} · Ctrl+Shift+F9")}else{status.into()});
        for id in [MEDIA_TITLE,MEDIA_CAMERA,MEDIA_SCREEN,MEDIA_PROFILE,MEDIA_INFO,MEDIA_STREAM_TITLE,MEDIA_STREAMS]{self.show(id,page);}
        for id in [MEDIA_CAMERA,MEDIA_SCREEN]{self.enable(id,page&&m.ready()&&m.preview.as_ref().is_none_or(|p|p.done())&&!m.publishing());}
        self.enable(MEDIA_PROFILE,page&&m.ready()&&!capturing);
        self.set(MEDIA_PROFILE,m.profile.title(m.version()));
        let detail=if let Some(s)=m.snapshot.as_ref().and_then(|s|s.desktop_request.as_ref()){
            format!("{} просит управлять мышью и клавиатурой. Только после вашего отдельного включения, до 60 секунд.",s.name)
        }else if let Some(g)=m.snapshot.as_ref().and_then(|s|s.desktop_grant){
            let secs=g.deadline.saturating_duration_since(std::time::Instant::now()).as_secs();
            if m.snapshot.as_ref().is_some_and(|s|s.self_id==g.grant.owner){
                if g.armed{format!("УПРАВЛЕНИЕ ПК · {secs} с. Любой локальный ввод отменяет. Ctrl+Shift+F9 — стоп. Только выбранное окно.")}
                else{String::from("Выберите обычное приложение на экране. Нажмите Включить на красной панели (не в Takt).")}
            }else if g.armed{format!("Управление · {secs} с. Щёлкните по видео для ввода. Esc — отключить. Текст только в обычных полях.")}
            else{"Владелец ещё не включил управление локально.".into()}
        }else if m.snapshot.as_ref().is_some_and(|s|s.desktop_pending){"Ожидаем ответа владельца на управление.".into()}
        else if let Some(s)=m.snapshot.as_ref().and_then(|s|s.request.as_ref()){
            format!("{} просит указатель. Только видимая аннотация, без управления ПК.",s.name)
        }else if let Some(g)=m.snapshot.as_ref().and_then(|s|s.grant){
            let name=m.snapshot.as_ref().and_then(|s|s.roster.people.iter().find(|p|p.id==g.controller)).map(|p|p.username.as_str()).unwrap_or("Участник");
            format!("Указатель: {name} · Esc отзывает только указатель. Мышь ПК не управляется.")
        }else{
            let camera=m.preview.as_ref().map(|p|p.target.camera()).or_else(||m.source.and_then(|i|m.sources.get(i)).map(|t|t.camera())).unwrap_or(false);
            let plan=m.profile.plan(m.version(),camera);
            let fmt_fps=|n:u32|format!("{}.{:01}",n/10,n%10);
            if m.showing_local()&&m.live(){
                if let Some(tx)=m.snapshot.as_ref().and_then(|s|s.tx){
                    let (w,h)=m.preview_frame.as_ref().map(|f|f.dimensions()).unwrap_or((plan.width,plan.height));
                    format!("Эфир {w}×{h} · {} / {} кадр/с · {} кбит/с JPEG · Q{} · пропущено {}/с · TLS, не E2EE",
                        fmt_fps(tx.fps_x10),plan.fps,tx.kbps,tx.quality,tx.dropped)
                }else{format!("В эфире · {} · измерение качества…",m.profile.label(m.version(),camera))}
            }else if !m.showing_local()&&m.snapshot.as_ref().is_some_and(|s|s.watched.is_some()){
                let s=m.snapshot.as_ref().unwrap();
                let stream=s.roster.streams.iter().find(|v|Some(v.id)==s.watched);
                if let (Some(v),Some(rx))=(stream,s.rx){
                    format!("Просмотр {}×{} · {} / {} кадр/с · {} кбит/с JPEG · TLS, не E2EE",v.width,v.height,fmt_fps(rx.fps_x10),v.fps,rx.kbps)
                }else{"Просмотр · измерение качества…".into()}
            }else if m.preview.is_some()&&m.preview_fps>0{
                format!("Локально {} кадр/с · {} · ничего не отправляется",fmt_fps(m.preview_fps),m.profile.label(m.version(),camera))
            }else{format!("{} · {} · TLS, не E2EE",m.status,m.profile.label(m.version(),camera))}
        };
        let detail=if m.preview.as_ref().is_some_and(|p|p.conserving())&&!m.assistance_active(){
            format!("Игровой · Авто ≤4 кадр/с. {detail}")
        }else{detail};
        self.set(MEDIA_INFO,&detail);
        self.show(MEDIA_SOURCES,page&&m.chooser);
        self.enable(MEDIA_SOURCES,page&&m.chooser);
        self.show(MEDIA_PREVIEW,page&&m.chooser);
        self.enable(MEDIA_PREVIEW,page&&m.chooser&&m.source.is_some()&&m.preview.as_ref().is_none_or(|p|p.done()));
        self.show(MEDIA_START,page&&!m.chooser&&m.preview.is_some()&&!m.publishing());
        self.enable(MEDIA_START,page&&m.ready()&&m.preview_frame.is_some()&&!m.publishing()&&m.preview.as_ref().is_some_and(|p|!p.stopping()));
        let watched=m.snapshot.as_ref().and_then(|s|s.watched);
        self.show(MEDIA_WATCH,page&&m.selected_stream.is_some());
        self.enable(MEDIA_WATCH,page&&m.ready()&&m.selected_stream.is_some());
        self.set(MEDIA_WATCH,if watched.is_some()&&watched==m.selected_stream{"Закрыть просмотр"}else{"Смотреть"});
        let pending=m.snapshot.as_ref().is_some_and(|s|s.pending);
        let grant=m.snapshot.as_ref().and_then(|s|s.grant);
        let request=m.snapshot.as_ref().and_then(|s|s.request.as_ref());
        let desktop_request=m.snapshot.as_ref().and_then(|s|s.desktop_request.as_ref());
        let desktop_busy=m.snapshot.as_ref().is_some_and(|s|s.desktop_pending||s.desktop_request.is_some()||s.desktop_grant.is_some());
        let desktop_eligible=m.snapshot.as_ref().is_some_and(|s|s.remote_fresh&&s.watched.is_some_and(|id|s.roster.streams.iter().any(|v|v.id==id&&v.desktop&&v.desktop_controller==0&&v.controller==0)));
        let requestable=m.snapshot.as_ref().is_some_and(|s|s.watched.is_some_and(|id|s.roster.streams.iter().any(|v|v.id==id&&v.kind==Kind::Screen&&v.control)));
        self.show(MEDIA_REQUEST,page&&requestable&&request.is_none()&&grant.is_none()&&!pending&&!desktop_busy&&!m.showing_local());
        self.show(MEDIA_DESKTOP_REQUEST,page&&desktop_eligible&&request.is_none()&&grant.is_none()&&!pending&&!desktop_busy&&!m.showing_local());
        self.enable(MEDIA_DESKTOP_REQUEST,page&&desktop_eligible&&!desktop_busy);
        self.enable(MEDIA_REQUEST,page&&requestable&&!pending);
        self.show(MEDIA_ALLOW,page&&(request.is_some()||desktop_request.is_some())&&m.showing_local()&&m.live());
        self.show(MEDIA_DENY,page&&(request.is_some()||desktop_request.is_some()));
        self.enable(MEDIA_ALLOW,page&&(request.is_some()||desktop_request.is_some())&&m.showing_local()&&m.live());
        self.enable(MEDIA_DENY,page&&(request.is_some()||desktop_request.is_some()));
        self.show(MEDIA_REVOKE,page&&(grant.is_some()||pending||desktop_busy&&desktop_request.is_none()));
        self.enable(MEDIA_REVOKE,page&&(grant.is_some()||pending||desktop_busy));
        self.set(MEDIA_REVOKE,if desktop_busy{"Отключить управление"}else{"Отозвать указатель"});
        let both=m.preview_frame.is_some()&&m.snapshot.as_ref().is_some_and(|s|s.remote.is_some());
        self.show(MEDIA_VIEW_TOGGLE,page&&both&&!m.chooser);self.enable(MEDIA_VIEW_TOGGLE,page&&both);
        self.set(MEDIA_VIEW_TOGGLE,if m.prefer_local{"Трансляция"}else{"Мой кадр"});
    }
    unsafe fn sync_overlay(&mut self){
        #[cfg(not(test))]
        {
            let active=self.media.preview.is_some();
            if active{
                if self.media.overlay==0{self.media.overlay=overlay::create(self.w);}
                // Register only this emergency shortcut while capturing.
                // No keyboard hook, logging or injection. Release with capture.
                if self.media.hotkey_owner==0&&RegisterHotKey(self.w,MEDIA_HOTKEY,0x4000|2|4,0x78)!=0{self.media.hotkey_owner=self.w;}
                // Fail closed if the visible independent stop indicator could
                // not be created. Never publish an unindicated background share.
                if self.media.overlay==0{
                    if let Some(p)=&self.media.preview{p.stop();}
                    if let Some(c)=&self.media.call{c.stop_publish();}
                    self.media.status="Не удалось показать индикатор захвата. Видео остановлено.".into();return
                }
                let desktop=self.media.snapshot.as_ref().and_then(|s|s.desktop_grant.filter(|g|g.grant.owner==s.self_id).map(|g|(g,s)));
                let mut is_desktop=false;
                let name=if let Some((g,s))=desktop{
                    is_desktop=true;
                    let participant=s.roster.people.iter().find(|p|p.id==g.grant.controller).map(|p|p.username.as_str()).unwrap_or("участник");
                    let short=if participant.len()>20{format!("{}…",&participant[..20])}else{participant.to_owned()};
                    let remain=if g.armed{g.deadline}else{g.arm_deadline}.saturating_duration_since(std::time::Instant::now()).as_secs();
                    if g.armed{format!("УПРАВЛЕНИЕ ПК · {remain} с · {short}")}
                    else if g.arm_sent{format!("ОЖИДАНИЕ · {remain} с · {short}")}
                    else{format!("ВКЛЮЧИТЕ · {remain} с · {short}")}
                }else if self.media.preview.as_ref().is_some_and(|p|p.stopping()){"Takt · Остановка…".into()}
                    else if self.media.live(){"Takt ● В эфире".into()}else{"Takt · Предпросмотр".into()};
                if is_desktop&&self.media.hotkey_owner==0{self.desktop_local_override();return}

                if self.media.overlay_text!=name{
                    overlay::resize(self.media.overlay,self.w,is_desktop);
                    self.media.overlay_text=name.clone();SetWindowTextW(self.media.overlay,wide(&name).as_ptr());
                    InvalidateRect(self.media.overlay,null(),0);
                }
            }else{
                if self.media.hotkey_owner!=0{UnregisterHotKey(self.media.hotkey_owner,MEDIA_HOTKEY);self.media.hotkey_owner=0;}
                if self.media.overlay!=0{DestroyWindow(self.media.overlay);self.media.overlay=0;self.media.overlay_text.clear();}
            }
        }
    }
    pub(super) unsafe fn close_media(&mut self){
        self.media.desktop_guard=None;self.media.viewer_high=None;
        KillTimer(self.w,MEDIA_TIMER);
        if let Some(p)=&self.media.preview{p.stop();}
        if let Some(call)=&self.media.call{call.revoke();call.stop_publish();}
        let profile=self.media.profile;let mut next=MediaUi::default();next.profile=profile;self.media=next;
    }
    pub(super) unsafe fn leave_media_page(&mut self){
        if !self.media.page{return}
        self.media.desktop_guard=None;self.media.viewer_high=None;
        self.media.page=false;self.media.chooser=false;self.media.sources.clear();self.media.source=None;
        if self.media.call.is_none(){self.media.ticket_pending=false;self.media.key=None;}
        if let Some(c)=&self.media.call{c.revoke();c.watch(None);}
        self.media.prefer_local=true;
        // A local-only camera preview must never stay on unseen. Explicitly
        // published streams may stay live across same-community text browsing,
        // with persistent red status and stop just above voice controls.
        if self.media.preview.is_some()&&!self.media.publishing(){self.stop_media_capture();}
    }
    pub(super) unsafe fn media_revoke(&mut self){
        self.media.desktop_guard=None;self.media.viewer_high=None;
        let had=self.media.snapshot.as_ref().is_some_and(|s|s.grant.is_some()||s.request.is_some()||s.pending);
        if let Some(call)=&self.media.call{call.revoke();}
        if self.media.page&&had{self.media.status="Указатель отозван.".into();}
    }
    pub(super) unsafe fn stop_media_capture(&mut self){
        self.media.desktop_guard=None;self.media.viewer_high=None;
        if let Some(p)=&self.media.preview{p.stop();}
        if let Some(c)=&self.media.call{c.stop_publish();c.revoke();}
        self.media.preview_frame=None;self.media.chooser=false;
        self.media.status="Остановка захвата…".into();self.sync_overlay();self.enable_controls();
    }
    unsafe fn open_media(&mut self){
        self.close_social();
        if self.search_open{self.close_search();}
        if self.media.page{self.leave_media_page();self.voice_page=self.chat.is_none();self.enable_controls();return}
        let Some(v)=self.voice.as_ref().filter(|v|v.last.as_ref().is_some_and(|s|s.active&&s.ready))else{return};
        let key=v.key;
        self.media.page=true;self.settings_open=false;self.voice_page=false;
        if self.media.call.is_none()&&!self.media.ticket_pending{
            if self.pending{self.media.status="Дождитесь ответа чата, затем снова откройте видео.".into();}
            else{
                self.media.key=Some(key);self.media.ticket_pending=true;self.submit(Operation::MediaTicket(key),"Подключение к видео…");
                if !self.pending{self.media.ticket_pending=false;}
            }
        }
        self.enable_controls();
    }
    pub(super) unsafe fn media_ticket(&mut self,ticket:MediaTicket){
        if !self.media.ticket_pending||!self.media.page||self.media.key!=Some(ticket.key)||
            !self.user.as_ref().is_some_and(|u|u.id==ticket.self_id)||
            !self.voice.as_ref().is_some_and(|v|v.key==ticket.key&&v.last.as_ref().is_some_and(|s|s.ready&&s.active)){return}
        self.media.ticket_pending=false;
        match MediaCall::start(ticket){
            Ok(call)=>{
                if SetTimer(self.w,MEDIA_TIMER,33,0)==0{self.media.status="Не удалось запустить таймер видео.".into();drop(call);}
                else{self.media.call=Some(call);self.media.status="Подключение к видео…".into();}
            },
            Err(e)=>self.media.status=e.message().into()
        }
        self.enable_controls();
    }
    unsafe fn choose_sources(&mut self,camera:bool){
        if !self.media.page||!self.media.ready()||self.media.preview.as_ref().is_some_and(|p|!p.done())||self.media.publishing(){return}
        self.media_revoke();self.media.chooser=true;self.media.preview=None;self.media.preview_frame=None;
        let result=if camera{video_capture::cameras()}else{Ok(video_capture::screens())};
        let failed=result.as_ref().err().copied();
        self.media.sources=result.unwrap_or_default();
        self.media.source=None;
        let list=self.child(MEDIA_SOURCES);SendMessageW(list,0x184,0,0);
        for target in &self.media.sources{SendMessageW(list,0x180,0,wide(&target.label()).as_ptr() as isize);}
        if !self.media.sources.is_empty(){self.media.status=if camera{"Выберите камеру. Пока камера не включена."}else{"Выберите экран или окно. Пока ничего не захватывается."}.into();}
        else if let Some(error)=failed{self.media.status=error.into();}
        else if camera{self.media.status="Камеры не найдены или недоступны.".into();}
        else{self.media.status="Нет доступных экранов или окон.".into();}
        self.enable_controls();
    }
    unsafe fn start_preview(&mut self){
        if !self.media.page||!self.media.chooser||!self.media.ready(){return}
        let Some(target)=self.media.source.and_then(|i|self.media.sources.get(i)).cloned()else{return};
        let disclosure=if target.camera(){"Включить выбранную камеру для локального предпросмотра? Кадры пока не отправляются."}
            else{"Показать выбранный экран или окно только вам? Кадры пока не отправляются. Содержимое может включать личные данные."};
        if !self.confirm(disclosure){return}
        if self.media.preview.as_ref().is_some_and(|p|!p.done()){return}
        match Preview::start(target,self.media.profile,self.media.version()){
            Ok(preview)=>{preview.set_conserve(self.saving_video());self.media.preview=Some(Arc::new(preview));self.media.preview_frame=None;self.media.chooser=false;
                self.media.prefer_local=true;self.media.status="Локальный предпросмотр · ничего не отправляется.".into();}
            Err(e)=>{self.media.status=e.into();}
        }
        self.sync_overlay();self.enable_controls();
    }
    pub(super) unsafe fn media_command(&mut self,id:i32,code:usize)->bool{
        if !(MEDIA_NAV..=MEDIA_DESKTOP_REQUEST).contains(&id){return false}
        if id==MEDIA_NAV&&code==0{self.open_media();return true}
        if id==MEDIA_STOP&&code==0{self.stop_media_capture();return true}
        if !self.media.page{return true}
        if code==1&&id==MEDIA_SOURCES{
            let row=SendMessageW(self.child(id),0x188,0,0) as usize;
            self.media.source=(row<self.media.sources.len()).then_some(row);self.enable_controls();return true
        }
        if code==1&&id==MEDIA_STREAMS{
            let row=SendMessageW(self.child(id),0x188,0,0) as usize;
            self.media.selected_stream=self.media.stream_rows.get(row).copied().filter(|id|self.media.snapshot.as_ref().is_some_and(|s|s.roster.streams.iter().any(|v|v.id==*id&&v.owner!=s.self_id)));
            if self.media.selected_stream.is_none(){SendMessageW(self.child(id),0x186,usize::MAX,0);}
            self.enable_controls();return true
        }
        if code!=0{return true}
        match id{
            MEDIA_CAMERA=>self.choose_sources(true),
            MEDIA_SCREEN=>self.choose_sources(false),
            MEDIA_PROFILE=>{if self.media.preview.is_none()&&!self.media.publishing(){self.media.profile=self.media.profile.next(self.media.version());self.enable_controls();}},
            MEDIA_PREVIEW=>self.start_preview(),
            MEDIA_START=>{
                let Some(preview)=self.media.preview.clone().filter(|p|p.frame().is_some()&&!p.stopping())else{return true};
                if self.confirm("Начать эфир? Участники этого голосового канала смогут смотреть выбранный источник. Сервер может видеть видео. Звук рабочего стола не передаётся."){
                    let eligible=self.media.version()==3&&preview.target.single_full_monitor().is_some_and(|r|Guard::can_offer(r,self.media.overlay))&&self.media.overlay!=0&&self.media.hotkey_owner!=0;
                    let allow_requests=eligible&&self.confirm("Разрешить участникам только ЗАПРАШИВАТЬ управление мышью и клавиатурой? Потребуется отдельное подтверждение имени и локальное включение для выбранного обычного приложения. Не показывайте пароли или приватные данные. Esc / Ctrl+Shift+F9 — остановка.");
                    if self.media.call.as_ref().is_some_and(|call|call.publish(preview,allow_requests)){
                        self.media.status="Ожидание начала эфира…".into();
                    }else{self.media.status="Не удалось начать эфир. Проверьте подключение.".into();}
                }
                self.enable_controls();
            }
            MEDIA_WATCH=>{
                if let Some(id)=self.media.selected_stream{
                    let was=self.media.snapshot.as_ref().and_then(|s|s.watched)==Some(id);
                    if let Some(call)=&self.media.call{call.watch(if was{None}else{Some(id)});}
                    self.media.prefer_local=was;self.media.chooser=false;self.enable_controls();
                }
            }
            MEDIA_REQUEST=>{if let Some(c)=&self.media.call{c.request();}self.enable_controls();}
            MEDIA_DESKTOP_REQUEST=>{if let Some(c)=&self.media.call{c.desktop_request();}self.enable_controls();}
            MEDIA_ALLOW|MEDIA_DENY=>{
                if let Some(r)=self.media.snapshot.as_ref().and_then(|s|s.desktop_request.clone()){
                    let allow=id==MEDIA_ALLOW&&self.media.showing_local()&&self.media.live()&&self.media.overlay!=0&&self.media.hotkey_owner!=0&&
                        self.media.preview.as_ref().is_some_and(|p|p.target.single_full_monitor().is_some_and(|r|Guard::can_offer(r,self.media.overlay))&&p.recent())&&
                        self.confirm(&format!("{} получит возможность двигать мышь, щёлкать, прокручивать и вводить текст в выбранном обычном приложении до 60 секунд.\n\nТолько если вы отдельно включите на красной панели после выбора окна. Любой ваш физический ввод отменяет управление. Не оставляйте ПК. Ctrl+Shift+F9 — немедленный стоп. Нет доступа к системным/защищённым окнам, буферу, файлам или сочетаниям клавиш. Разрешить запрос?",r.name));
                    if let Some(c)=&self.media.call{c.desktop_answer(r.id,allow);self.media.snapshot=Some(c.snapshot());}
                    self.enable_controls();return true
                }
                let request=self.media.snapshot.as_ref().and_then(|s|s.request.clone());
                if let Some(r)=request{
                    let allow=id==MEDIA_ALLOW&&self.media.showing_local()&&self.media.live()&&self.confirm(&format!("Разрешить {} показать указатель на вашем эфире на 2 минуты? Это только визуальная аннотация, без клавиатуры, мыши, файлов или доступа к компьютеру.",r.name));
                    if let Some(c)=&self.media.call{c.answer(r.id,allow);}
                }self.enable_controls();
            }
            MEDIA_REVOKE=>{self.media_revoke();self.enable_controls();}
            MEDIA_VIEW_TOGGLE=>{self.media.prefer_local=!self.media.prefer_local;self.media_revoke();self.enable_controls();}
            _=>{}
        }
        true
    }
    pub(super) unsafe fn media_tick(&mut self){
        let mut controls=false;let mut frame_changed=false;
        if let Some(p)=self.media.preview.as_ref(){
            let frame=p.frame();let changed=match (&frame,&self.media.preview_frame){(Some(a),Some(b))=>!Arc::ptr_eq(a,b),(None,None)=>false,_=>true};
            if changed{
                controls|=frame.is_some()!=self.media.preview_frame.is_some();
                self.media.preview_frame=frame;frame_changed=true;
            }
            let fps=p.fps_x10();if fps!=self.media.preview_fps{self.media.preview_fps=fps;controls=true;}
            if p.done(){
                let error=p.error();self.media.preview=None;self.media.preview_frame=None;self.media.preview_fps=0;
                if let Some(c)=&self.media.call{c.stop_publish();}
                self.media.status=error.unwrap_or("Захват остановлен.").into();controls=true;
            }
        }
        if let Some(snapshot)=self.media.call.as_ref().map(MediaCall::snapshot){
            if !snapshot.active{
                let revoked=snapshot.status==Error::Session.message();
                self.close_media();self.status(snapshot.status);
                if revoked{self.clear_account();self.account_exit(Operation::Forget,snapshot.status);}
                else{self.enable_controls();}
                return
            }
            if self.media.snapshot.as_ref().is_none_or(|old|old.sequence!=snapshot.sequence){
                let roster_changed=self.media.snapshot.as_ref().is_none_or(|old|old.roster!=snapshot.roster);
                let status_changed=self.media.snapshot.as_ref().is_none_or(|old|old.status!=snapshot.status);
                controls|=roster_changed||status_changed||self.media.snapshot.as_ref().is_none_or(|old|
                    old.ready!=snapshot.ready||old.watched!=snapshot.watched||old.publishing!=snapshot.publishing||
                    old.starting!=snapshot.starting||old.stopping!=snapshot.stopping||old.pending!=snapshot.pending||
                    old.request!=snapshot.request||old.grant!=snapshot.grant||old.tx!=snapshot.tx||old.rx!=snapshot.rx||
                    old.desktop_request!=snapshot.desktop_request||old.desktop_pending!=snapshot.desktop_pending||old.desktop_grant!=snapshot.desktop_grant||old.remote_fresh!=snapshot.remote_fresh);
                frame_changed|=self.media.snapshot.as_ref().is_none_or(|old|old.pointer!=snapshot.pointer||
                    match (&old.remote,&snapshot.remote){(Some(a),Some(b))=>!Arc::ptr_eq(a,b),(None,None)=>false,_=>true});
                if status_changed{self.media.status=snapshot.status.into();}
                if snapshot.ready&&snapshot.version==1&&self.media.preview.is_none()&&
                    !matches!(self.media.profile,Profile::Economy|Profile::Compatibility){
                    self.media.profile=Profile::Compatibility;self.media.status="Сервер v1 · режим совместимости.".into();controls=true;
                }
                if roster_changed{
                    let list=self.child(MEDIA_STREAMS);SendMessageW(list,0x184,0,0);self.media.stream_rows.clear();
                    for stream in &snapshot.roster.streams{
                        let username=if stream.owner==snapshot.self_id{"Вы"}else{snapshot.roster.people.iter().find(|p|p.id==stream.owner).map(|p|p.username.as_str()).unwrap_or("Участник")};
                        let label=format!("● {} · {}",if stream.kind==Kind::Camera{"Камера"}else{"Экран"},username);
                        SendMessageW(list,0x180,0,wide(&label).as_ptr() as isize);self.media.stream_rows.push(stream.id);
                    }
                    if let Some(i)=self.media.selected_stream.and_then(|id|self.media.stream_rows.iter().position(|x|*x==id)){SendMessageW(list,0x186,i,0);}
                    else{self.media.selected_stream=None;}
                }
                if (!self.media.page||!self.media.prefer_local)&&snapshot.request.is_some(){
                    if let (Some(c),Some(r))=(&self.media.call,&snapshot.request){c.answer(r.id,false);}
                }
                if (!self.media.page||!self.media.prefer_local)&&snapshot.desktop_request.is_some(){
                    if let (Some(c),Some(r))=(&self.media.call,&snapshot.desktop_request){c.desktop_answer(r.id,false);}
                }
                let hidden_preview=!self.media.page&&self.media.preview.is_some()&&snapshot.publishing.is_none()&&!snapshot.starting&&!snapshot.stopping;
                self.media.snapshot=Some(snapshot);
                if hidden_preview{self.stop_media_capture();}
            }
        }
        let assist=self.media.assistance_active();
        if let Some(p)=&self.media.preview{p.set_conserve(self.game_active&&!assist);}
        self.sync_overlay();
        // No OS input worker: only the locally armed UI can consume a fresh
        // event, with exact grant, roster acknowledgement and visible indicator.
        let desktop=self.media.snapshot.as_ref().and_then(|s|s.desktop_grant.filter(|g|g.grant.owner==s.self_id));
        if let Some(g)=desktop{
            if let Some(guard)=self.media.desktop_guard.as_ref(){
                let screen=self.media.preview.as_ref().filter(|p|p.recent()).and_then(|p|p.target.single_full_monitor());
                let ok=screen.is_some_and(|r|guard.valid(r))&&self.media.page&&self.media.prefer_local&&self.media.hotkey_owner!=0&&
                    std::time::Instant::now()<g.deadline;
                let roster_armed=self.media.snapshot.as_ref().is_some_and(|s|s.roster.streams.iter().any(|v|v.id==g.grant.stream&&v.desktop_armed&&v.desktop_controller==g.grant.controller));
                if !ok||g.armed&&roster_armed&&!self.media.call.as_ref().is_some_and(|c|c.desktop_consume(g.grant,|event|guard.apply(screen.unwrap(),event))){
                    self.desktop_local_override();controls=true;
                }
            }else if g.arm_sent||g.armed{self.desktop_local_override();controls=true;}
        }else{self.media.desktop_guard=None;}
        if controls{self.enable_controls();}
        else if self.media.page&&!self.settings_open&&!self.search_open&&
            self.paint_gate.update(Instant::now(),frame_changed,self.game_active,self.perf_hidden,assist){
            let r=self.layout.media_canvas().raw();InvalidateRect(self.w,&r,0);
        }
    }
    pub(super) unsafe fn desktop_local_override(&mut self){
        if !self.media.host_desktop_waiting_or_active()&&self.media.desktop_guard.is_none(){return}
        self.media.desktop_guard=None;self.media.viewer_high=None;
        if let Some(c)=&self.media.call{c.desktop_revoke();self.media.snapshot=Some(c.snapshot());}
        self.media.status="Управление ПК отключено локально.".into();self.enable_controls();
    }
    pub(super) unsafe fn media_arm(&mut self){
        let Some(g)=self.media.snapshot.as_ref().and_then(|s|s.desktop_grant.filter(|g|g.grant.owner==s.self_id))else{return};
        if g.armed||g.arm_sent||self.media.desktop_guard.is_some(){self.desktop_local_override();return}
        if !self.media.page||!self.media.prefer_local||self.media.overlay==0||self.media.hotkey_owner==0||std::time::Instant::now()>=g.arm_deadline{self.desktop_local_override();return}
        let screen=self.media.preview.as_ref().filter(|p|p.recent()).and_then(|p|p.target.single_full_monitor());
        let guard=screen.and_then(|r|Guard::arm(r,self.media.overlay));
        if let Some(guard)=guard{
            if self.media.call.as_ref().is_some_and(|c|c.desktop_arm(g.grant)){
                self.media.desktop_guard=Some(guard);
                self.media.snapshot=self.media.call.as_ref().map(MediaCall::snapshot);
                self.sync_overlay();self.enable_controls();return
            }
        }
        self.desktop_local_override();self.media.status="Нельзя включить: выберите обычное незаблокированное приложение, не Takt или системное окно.".into();self.status(&self.media.status.clone());
    }
    fn media_xy(&self,x:i32,y:i32)->Option<(u16,u16)>{
        if !self.media.page||self.media.showing_local()||self.media.chooser{return None}
        let frame=self.media.shown_frame()?;
        let r=theme::media_image_rect(self.layout,frame.dimensions())?;
        if x<r.left||x>=r.right||y<r.top||y>=r.bottom{return None}
        Some((((x-r.left) as u64*65535/(r.right-r.left-1).max(1) as u64) as u16,
            ((y-r.top) as u64*65535/(r.bottom-r.top-1).max(1) as u64) as u16))
    }
    pub(super) unsafe fn media_pointer(&self,x:i32,y:i32){
        if let Some((xx,yy))=self.media_xy(x,y){if let Some(c)=&self.media.call{
            if self.media.viewer_desktop(){c.desktop_submit(DesktopEvent::Move(xx,yy));}
            else{c.pointer(xx,yy);}
        }}
    }
    pub(super) unsafe fn media_click(&mut self,x:i32,y:i32,right:bool){
        if !self.media.viewer_desktop(){return}
        if let Some((xx,yy))=self.media_xy(x,y){
            SetFocus(self.w);self.media.viewer_high=None;
            if let Some(c)=&self.media.call{c.desktop_submit(DesktopEvent::Click(xx,yy,right));}
        }
    }
    pub(super) unsafe fn media_scroll(&self,x:i32,y:i32,delta:i16){
        if delta==0||!self.media.viewer_desktop(){return}
        if let Some((xx,yy))=self.media_xy(x,y){if let Some(c)=&self.media.call{c.desktop_submit(DesktopEvent::Scroll(xx,yy,delta.clamp(-3,3) as i8));}}
    }
    pub(super) unsafe fn media_keyboard(&mut self,msg:&Msg)->bool{
        if !self.media.viewer_desktop()||msg.hwnd!=self.w||GetFocus()!=self.w{self.media.viewer_high=None;return false}
        // Never send system combinations or modifiers; Shift only affects
        // Windows' normal Unicode WM_CHAR translation locally.
        let blocked=[0x11,0x12,0x5b,0x5c].into_iter().any(|k|GetKeyState(k)<0);
        if blocked{return matches!(msg.id,0x100..=0x109)}
        let event=if msg.id==0x100{
            let k=match msg.w{0x1b=>{self.media_revoke();self.enable_controls();return true},13=>Nav::Enter,9=>Nav::Tab,8=>Nav::Backspace,0x2e=>Nav::Delete,
                0x26=>Nav::ArrowUp,0x28=>Nav::ArrowDown,0x25=>Nav::ArrowLeft,0x27=>Nav::ArrowRight,0x24=>Nav::Home,0x23=>Nav::End,0x21=>Nav::PageUp,0x22=>Nav::PageDown,_=>{TranslateMessage(msg);return true}};
            DesktopEvent::Key(k)
        }else if msg.id==0x102{
            let u=msg.w as u16;
            let c=if (0xd800..=0xdbff).contains(&u){self.media.viewer_high=Some(u);return true}
            else if (0xdc00..=0xdfff).contains(&u){
                let Some(high)=self.media.viewer_high.take()else{return true};
                let Some(c)=char::decode_utf16([high,u]).next().and_then(Result::ok)else{return true};c
            }else{self.media.viewer_high=None;let Some(c)=char::from_u32(u32::from(u))else{return true};c};
            DesktopEvent::Text(c)
        }else{return matches!(msg.id,0x104..=0x107)};
        if event.valid(){if let Some(call)=&self.media.call{call.desktop_submit(event);}}
        true
    }
}

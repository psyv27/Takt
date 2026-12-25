//! Account shell integration. Only explicit local UI actions open camera,
//! preview screen/window, publish, subscribe or approve a named pointer.
use super::*;
use crate::{group_media::{MediaCall,Snapshot as MediaSnapshot},video_capture::{self,Preview,Profile,Target},media_protocol::Kind,screen::Frame};
use std::sync::Arc;

pub struct MediaUi{
    pub page:bool,pub key:Option<ChannelKey>,pub ticket_pending:bool,pub call:Option<MediaCall>,
    pub snapshot:Option<MediaSnapshot>,pub profile:Profile,pub preview:Option<Arc<Preview>>,
    pub preview_frame:Option<Arc<Frame>>,pub chooser:bool,pub sources:Vec<Target>,
    pub source:Option<usize>,pub selected_stream:Option<u32>,pub stream_rows:Vec<u32>,
    pub prefer_local:bool,pub status:String,pub preview_fps:u32,pub overlay:H,#[cfg_attr(test,allow(dead_code))] pub overlay_text:String,pub hotkey_owner:H,
}
impl Default for MediaUi{
    fn default()->Self{Self{page:false,key:None,ticket_pending:false,call:None,snapshot:None,profile:Profile::Auto,preview:None,
        preview_frame:None,chooser:false,sources:Vec::new(),source:None,selected_stream:None,stream_rows:Vec::new(),prefer_local:true,
        status:"Камера и экран выключены.".into(),preview_fps:0,overlay:0,overlay_text:String::new(),hotkey_owner:0}}
}
impl MediaUi{
    pub fn version(&self)->u8{self.snapshot.as_ref().map(|s|s.version).unwrap_or(2)}
    pub fn ready(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.active&&s.ready)}
    pub fn publishing(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.publishing.is_some()||s.starting||s.stopping)}
    pub fn live(&self)->bool{self.snapshot.as_ref().is_some_and(|s|s.publishing.is_some())}
    pub fn shown_frame(&self)->Option<&Arc<Frame>>{
        if self.chooser{return None}
        if self.prefer_local{self.preview_frame.as_ref().or_else(||self.snapshot.as_ref()?.remote.as_ref())}
        else{self.snapshot.as_ref().and_then(|s|s.remote.as_ref()).or(self.preview_frame.as_ref())}
    }
    pub fn showing_local(&self)->bool{self.shown_frame().is_some_and(|f|self.preview_frame.as_ref().is_some_and(|local|Arc::ptr_eq(local,f)))}
}
impl Drop for MediaUi{
    fn drop(&mut self){if let Some(p)=self.preview.as_ref(){p.stop();}self.call=None;if self.hotkey_owner!=0{unsafe{UnregisterHotKey(self.hotkey_owner,MEDIA_HOTKEY);}}if self.overlay!=0{unsafe{DestroyWindow(self.overlay);}}}
}
pub const MEDIA_STOP_MESSAGE:u32=0x8000+91;
pub const MEDIA_HOTKEY:i32=0x6d31;
#[cfg(not(test))]
mod overlay{
    use super::*;
    #[link(name="user32")]
    extern "system"{
        fn SetWindowLongPtrW(w:H,index:i32,value:isize)->isize;
        fn GetWindowLongPtrW(w:H,index:i32)->isize;
        fn PostMessageW(w:H,msg:u32,wp:usize,lp:isize)->i32;
    }
    unsafe extern "system" fn proc(w:H,msg:u32,wp:usize,lp:isize)->isize{
        match msg{
            0x14=>return 1,
            0x21=>return 3, // MA_NOACTIVATE, never steal game/application focus
            0x202|0x10=>{
                let owner=GetWindowLongPtrW(w,-21) as H;
                if owner!=0{PostMessageW(owner,MEDIA_STOP_MESSAGE,0,0);}
                return 0
            }
            0xf=>{
                let mut ps:Paint=zeroed();let d=BeginPaint(w,&mut ps);
                let mut r=Rect::default();GetClientRect(w,&mut r);
                theme::raw_fill(d,r,theme::SIDE);
                let stop=Rect{left:r.right-px(67),top:px(3),right:r.right-px(3),bottom:r.bottom-px(3)};
                theme::raw_round(d,stop,0x943c51,6);
                let mut text=[0u16;128];let n=GetWindowTextW(w,text.as_mut_ptr(),text.len() as i32).max(0) as usize;
                let f=theme::font(12,600);
                theme::label(d,f,&String::from_utf16_lossy(&text[..n]),Rect{left:px(8),right:stop.left-px(4),..r},theme::TEXT,0);
                theme::label(d,f,"СТОП",stop,theme::TEXT,1);DeleteObject(f);
                EndPaint(w,&ps);return 0
            }
            _=>{}
        }
        DefWindowProcW(w,msg,wp,lp)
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
        button(w,small,MEDIA_REQUEST,"Запросить указатель",0,0,160);
        button(w,small,MEDIA_ALLOW,"Разрешить",0,0,100);
        button(w,small,MEDIA_DENY,"Отклонить",0,0,100);
        button(w,small,MEDIA_REVOKE,"Отозвать указатель",0,0,180);
        button(w,small,MEDIA_VIEW_TOGGLE,"Мой кадр",0,0,120);
    }
    pub(super) unsafe fn media_controls(&self,voicing:bool,voice_ready:bool){
        let m=&self.media;let page=voicing&&m.page&&!self.settings_open;
        self.show(MEDIA_NAV,voicing);self.enable(MEDIA_NAV,voice_ready);
        self.set(MEDIA_NAV,if page{"К чату"}else{"Видео / экран"});
        let capturing=m.preview.is_some()||m.publishing();
        self.show(MEDIA_STOP,voicing&&capturing);self.enable(MEDIA_STOP,capturing);
        self.show(MEDIA_STATUS,voicing&&capturing);
        let status=if m.preview.as_ref().is_some_and(|p|p.stopping())||m.snapshot.as_ref().is_some_and(|s|s.stopping){"Остановка видео…"}else if m.live(){"● В ЭФИРЕ"}
            else if m.snapshot.as_ref().is_some_and(|s|s.starting){"Подключение эфира…"}else{"Локальный предпросмотр"};
        self.set(MEDIA_STATUS,&if m.live()&&m.hotkey_owner!=0{format!("{status} · Ctrl+Shift+F9")}else{status.into()});
        for id in [MEDIA_TITLE,MEDIA_CAMERA,MEDIA_SCREEN,MEDIA_PROFILE,MEDIA_INFO,MEDIA_STREAM_TITLE,MEDIA_STREAMS]{self.show(id,page);}
        for id in [MEDIA_CAMERA,MEDIA_SCREEN]{self.enable(id,page&&m.ready()&&m.preview.as_ref().is_none_or(|p|p.done())&&!m.publishing());}
        self.enable(MEDIA_PROFILE,page&&m.ready()&&!capturing);
        self.set(MEDIA_PROFILE,m.profile.title(m.version()));
        let detail=if let Some(s)=m.snapshot.as_ref().and_then(|s|s.request.as_ref()){
            format!("{} просит указатель. Только видимая аннотация, без управления ПК.",s.name)
        }else if let Some(g)=m.snapshot.as_ref().and_then(|s|s.grant){
            let name=m.snapshot.as_ref().and_then(|s|s.roster.people.iter().find(|p|p.id==g.controller)).map(|p|p.username.as_str()).unwrap_or("Участник");
            format!("Указатель: {name} · Esc отзывает разрешение. Управление ПК недоступно.")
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
        let requestable=m.snapshot.as_ref().is_some_and(|s|s.watched.is_some_and(|id|s.roster.streams.iter().any(|v|v.id==id&&v.kind==Kind::Screen&&v.control)));
        self.show(MEDIA_REQUEST,page&&requestable&&request.is_none()&&grant.is_none()&&!pending&&!m.showing_local());
        self.enable(MEDIA_REQUEST,page&&requestable&&!pending);
        self.show(MEDIA_ALLOW,page&&request.is_some()&&m.showing_local()&&m.live());
        self.show(MEDIA_DENY,page&&request.is_some());
        self.enable(MEDIA_ALLOW,page&&request.is_some()&&m.showing_local()&&m.live());
        self.enable(MEDIA_DENY,page&&request.is_some());
        self.show(MEDIA_REVOKE,page&&(grant.is_some()||pending));
        self.enable(MEDIA_REVOKE,page&&(grant.is_some()||pending));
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
                let name=if self.media.preview.as_ref().is_some_and(|p|p.stopping()){"Takt · Остановка…"}
                    else if self.media.live(){"Takt ● В ЭФИРЕ"}else{"Takt · Предпросмотр"};
                if self.media.overlay_text!=name{
                    self.media.overlay_text=name.into();SetWindowTextW(self.media.overlay,wide(name).as_ptr());
                    InvalidateRect(self.media.overlay,null(),0);
                }
            }else{
                if self.media.hotkey_owner!=0{UnregisterHotKey(self.media.hotkey_owner,MEDIA_HOTKEY);self.media.hotkey_owner=0;}
                if self.media.overlay!=0{DestroyWindow(self.media.overlay);self.media.overlay=0;self.media.overlay_text.clear();}
            }
        }
    }
    pub(super) unsafe fn close_media(&mut self){
        KillTimer(self.w,MEDIA_TIMER);
        if let Some(p)=&self.media.preview{p.stop();}
        if let Some(call)=&self.media.call{call.revoke();call.stop_publish();}
        let profile=self.media.profile;let mut next=MediaUi::default();next.profile=profile;self.media=next;
    }
    pub(super) unsafe fn leave_media_page(&mut self){
        if !self.media.page{return}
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
        let had=self.media.snapshot.as_ref().is_some_and(|s|s.grant.is_some()||s.request.is_some()||s.pending);
        if let Some(call)=&self.media.call{call.revoke();}
        if self.media.page&&had{self.media.status="Указатель отозван.".into();}
    }
    pub(super) unsafe fn stop_media_capture(&mut self){
        if let Some(p)=&self.media.preview{p.stop();}
        if let Some(c)=&self.media.call{c.stop_publish();c.revoke();}
        self.media.preview_frame=None;self.media.chooser=false;
        self.media.status="Остановка захвата…".into();self.sync_overlay();self.enable_controls();
    }
    unsafe fn open_media(&mut self){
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
            Ok(preview)=>{self.media.preview=Some(Arc::new(preview));self.media.preview_frame=None;self.media.chooser=false;
                self.media.prefer_local=true;self.media.status="Локальный предпросмотр · ничего не отправляется.".into();}
            Err(e)=>{self.media.status=e.into();}
        }
        self.sync_overlay();self.enable_controls();
    }
    pub(super) unsafe fn media_command(&mut self,id:i32,code:usize)->bool{
        if !(MEDIA_NAV..=LAST_CONTROL).contains(&id){return false}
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
                    if self.media.call.as_ref().is_some_and(|call|call.publish(preview)){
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
            MEDIA_ALLOW|MEDIA_DENY=>{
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
                    old.request!=snapshot.request||old.grant!=snapshot.grant||old.tx!=snapshot.tx||old.rx!=snapshot.rx);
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
                let hidden_preview=!self.media.page&&self.media.preview.is_some()&&snapshot.publishing.is_none()&&!snapshot.starting&&!snapshot.stopping;
                self.media.snapshot=Some(snapshot);
                if hidden_preview{self.stop_media_capture();}
            }
        }
        self.sync_overlay();
        if controls{self.enable_controls();}
        else if frame_changed&&self.media.page&&!self.settings_open{
            let r=self.layout.media_canvas().raw();InvalidateRect(self.w,&r,0);
        }
    }
    pub(super) unsafe fn media_pointer(&self,x:i32,y:i32){
        if !self.media.page||self.media.showing_local()||self.media.chooser{return}
        let Some(frame)=self.media.shown_frame()else{return};
        let Some(r)=theme::media_image_rect(self.layout,frame.dimensions())else{return};
        if x<r.left||x>=r.right||y<r.top||y>=r.bottom{return}
        let xx=((x-r.left) as u64*65535/(r.right-r.left-1).max(1) as u64) as u16;
        let yy=((y-r.top) as u64*65535/(r.bottom-r.top-1).max(1) as u64) as u16;
        if let Some(c)=&self.media.call{c.pointer(xx,yy);}
    }
}

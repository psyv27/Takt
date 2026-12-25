//! Native media transport, separate from low-latency voice. One local
//! source, one watched remote frame, bounded controls and latest-only JPEG.
//! All capture stems from explicit UI preview; no server action can start it.
use crate::{accounts::{self,ChannelKey,Error,MediaTicket,MediaSender,MediaIncoming},media_protocol::{self as wire,Control,Format,Kind,Request,Grant,Pointer,Stream,Roster,DesktopGrant,DesktopEvent,DesktopInput},screen::Frame,video_capture::Preview,video_codec::{self,WireProfile},video_quality::{Adaptive,Stats,Window}};
use std::{collections::VecDeque,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};

const MAX_COMMANDS:usize=20;
const DESKTOP_FRESH:Duration=Duration::from_millis(1100);
const INPUT_FRESH:Duration=Duration::from_millis(200);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DesktopStatus{pub grant:DesktopGrant,pub deadline:Instant,pub arm_deadline:Instant,pub armed:bool,pub arm_sent:bool}
#[derive(Default)]
struct DesktopState{
    request:Option<(Request,Instant)>,approved:Option<(Request,Instant)>,
    pending:Option<(u32,Option<u64>,Instant)>,grant:Option<DesktopStatus>,
    received:VecDeque<(DesktopInput,Instant)>,outgoing:VecDeque<(DesktopGrant,u32,DesktopEvent,Instant)>,
    last_seq:Option<u32>,next_seq:u32,last_move:Option<Instant>,sent_frame:Option<Instant>,rate:VecDeque<(Instant,DesktopEvent)>,
}
impl DesktopState{
    fn engaged(&self)->bool{self.request.is_some()||self.approved.is_some()||self.pending.is_some()||self.grant.is_some()}
    fn reset_permission(&mut self){self.request=None;self.approved=None;self.pending=None;self.grant=None;self.received.clear();self.outgoing.clear();self.last_seq=None;self.next_seq=0;self.last_move=None;self.rate.clear();}
    fn frame_fresh(&self)->bool{self.sent_frame.is_some_and(|t|t.elapsed()<=DESKTOP_FRESH)}
}
const READY_TIMEOUT:Duration=Duration::from_secs(8);
const PING_TIMEOUT:Duration=Duration::from_secs(20);
const FRAME_AGE:Duration=Duration::from_secs(5);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Phase{Idle,Starting{format:Format,cancelled:bool},Live{stream:u32,format:Format},Stopping(u32)}
#[derive(Clone)]
pub struct Snapshot{
    pub active:bool,pub ready:bool,pub self_id:u64,pub roster:Roster,pub status:&'static str,
    pub publishing:Option<u32>,pub starting:bool,pub stopping:bool,
    pub watched:Option<u32>,pub remote:Option<Arc<Frame>>,
    pub request:Option<Request>,pub pending:bool,pub grant:Option<Grant>,pub pointer:Option<(u16,u16)>,
    pub sequence:u64,pub version:u8,pub tx:Option<Stats>,pub rx:Option<Stats>,
    pub desktop_request:Option<Request>,pub desktop_pending:bool,pub desktop_owner_wait:bool,pub desktop_grant:Option<DesktopStatus> ,pub remote_fresh:bool,
}
struct State{
    key:ChannelKey,self_id:u64,ready:bool,roster:Roster,status:&'static str,sequence:u64,version:u8,tx:Option<Stats>,rx:Option<Stats>,
    started:Instant,last_ping:Instant,commands:VecDeque<String>,pongs:VecDeque<u32>,
    phase:Phase,source:Option<Arc<Preview>>,generation:u64,
    watch_wanted:Option<u32>,watched:Option<u32>,remote:Option<(Arc<Frame>,Instant)>,last_remote:Option<u32>,
    request:Option<(Request,Instant)>,approved:Option<Request>,pending:Option<(u32,Option<u64>,Instant)>,
    desktop:DesktopState,grant:Option<(Grant,Instant)>,pointer:Option<(Pointer,Instant)>,last_pointer:Option<u32>,input_seq:u32,last_input:Option<Instant>,
}
impl State{
    #[cfg(test)] fn new(key:ChannelKey,id:u64)->Self{Self::new_version(key,id,1)}
    fn new_version(key:ChannelKey,id:u64,version:u8)->Self{
        let now=Instant::now();
        Self{key,self_id:id,ready:false,version,tx:None,rx:None,roster:Roster{people:vec![],streams:vec![]},status:"Подключение к видео…",sequence:0,
            started:now,last_ping:now,commands:VecDeque::with_capacity(MAX_COMMANDS),pongs:VecDeque::with_capacity(4),
            phase:Phase::Idle,source:None,generation:0,watch_wanted:None,watched:None,remote:None,last_remote:None,
            request:None,approved:None,pending:None,desktop:DesktopState::default(),grant:None,pointer:None,last_pointer:None,input_seq:0,last_input:None}
    }
    fn changed(&mut self){self.sequence=self.sequence.wrapping_add(1);}
    fn status(&mut self,status:&'static str){self.status=status;self.changed();}
    fn enqueue(&mut self,msg:String)->bool{
        if self.commands.len()>=MAX_COMMANDS{false}else{self.commands.push_back(msg);true}
    }
    // Safety controls supersede queued pointer/normal controls; if the queue
    // is saturated stop the whole media connection rather than lose revoke.
    fn critical(&mut self,msg:String)->Result<(),Error>{self.enqueue(msg).then_some(()).ok_or(Error::Protocol)}
    fn live(&self)->Option<(u32,Format)>{if let Phase::Live{stream,format}=self.phase{Some((stream,format))}else{None}}
    fn stream(&self,id:u32)->Option<&Stream>{self.roster.streams.iter().find(|s|s.id==id)}
    fn snapshot(&self,active:bool)->Snapshot{
        Snapshot{active,ready:self.ready,self_id:self.self_id,roster:self.roster.clone(),status:self.status,
            publishing:self.live().map(|p|p.0),starting:matches!(self.phase,Phase::Starting{..}),
            stopping:matches!(self.phase,Phase::Stopping(_)),
            watched:self.watched,remote:self.remote.as_ref().filter(|(_,at)|at.elapsed()<FRAME_AGE).map(|(f,_)|f.clone()),
            request:self.request.as_ref().map(|(r,_)|r.clone()),pending:self.pending.is_some(),
            grant:self.grant.filter(|(_,at)|Instant::now()<*at).map(|(g,_)|g),
            pointer:self.pointer.filter(|(_,at)|at.elapsed()<Duration::from_secs(2)).map(|(p,_)|(p.x,p.y)),sequence:self.sequence,version:self.version,tx:self.tx,rx:self.rx,
            desktop_request:self.desktop.request.as_ref().map(|(r,_)|r.clone()),desktop_pending:self.desktop.pending.is_some()||self.desktop.approved.is_some(),desktop_owner_wait:self.desktop.approved.is_some(),
            desktop_grant:self.desktop.grant.filter(|g|Instant::now()<g.deadline),
            remote_fresh:self.remote.as_ref().is_some_and(|(_,at)|at.elapsed()<=DESKTOP_FRESH)}
    }
    fn clear_desktop(&mut self)->Result<(),Error>{
        let incoming=self.desktop.request.take();
        let grant=self.desktop.grant;
        self.desktop.reset_permission();
        if let Some(g)=grant{self.critical(wire::desktop_revoke(g.grant))?;}
        if let Some((r,_))=incoming{self.critical(wire::desktop_answer(&r,false))?;}
        self.changed();Ok(())
    }
    fn owner_desktop_ready(&self,g:DesktopGrant)->bool{
        self.ready&&g.owner==self.self_id&&self.live().is_some_and(|(id,f)|id==g.stream&&f.desktop)&&
            self.source.as_ref().is_some_and(|p|p.recent())&&self.desktop.frame_fresh()&&
            self.stream(g.stream).is_some_and(|s|s.owner==g.owner&&s.desktop&&s.desktop_controller==g.controller&&s.desktop_armed)
    }
    fn viewer_desktop_ready(&self,g:DesktopGrant)->bool{
        self.ready&&g.controller==self.self_id&&self.watched==Some(g.stream)&&
            self.remote.as_ref().is_some_and(|(_,t)|t.elapsed()<=DESKTOP_FRESH)&&
            self.stream(g.stream).is_some_and(|s|s.owner==g.owner&&s.desktop&&s.desktop_controller==g.controller&&s.desktop_armed)
    }
    fn clear_assistance(&mut self)->Result<(),Error>{
        self.clear_desktop()?;
        // Local state is removed before notifying peers/server.
        let incoming=self.request.take();self.approved=None;self.pending=None;self.pointer=None;self.last_pointer=None;
        if let Some((g,_))=self.grant.take(){self.critical(wire::revoke(g))?;}
        if let Some((r,_))=incoming{self.critical(wire::answer(&r,false))?;}
        self.changed();Ok(())
    }
    fn stop_stream(&mut self)->Result<(),Error>{
        self.generation=self.generation.wrapping_add(1);self.source=None;self.tx=None;self.desktop.sent_frame=None;
        self.clear_assistance()?;
        match self.phase{
            Phase::Starting{format,..}=>self.phase=Phase::Starting{format,cancelled:true},
            Phase::Live{stream,..}=>{self.phase=Phase::Stopping(stream);self.critical(wire::stop(stream))?;}
            _=>{}
        }
        self.status("Передача видео остановлена.");Ok(())
    }
    fn watch(&mut self,stream:Option<u32>)->Result<(),Error>{
        if !self.ready||self.watch_wanted==stream{return Ok(())}
        if stream.is_some_and(|id|self.stream(id).is_none_or(|s|s.owner==self.self_id)){return Ok(())}
        self.clear_assistance()?;
        let old=self.watch_wanted.take();self.watched=None;self.remote=None;self.last_remote=None;self.rx=None;
        if let Some(old)=old{self.critical(wire::watch(old,false))?;}
        if let Some(id)=stream{self.critical(wire::watch(id,true))?;}
        self.watch_wanted=stream;self.status(if stream.is_some(){"Подключение к трансляции…"}else{"Просмотр остановлен."});Ok(())
    }
    fn apply_roster(&mut self,r:Roster)->Result<(),Error>{
        if !r.people.iter().any(|p|p.id==self.self_id){return Err(Error::Protocol)}
        let lost=self.watch_wanted.is_some_and(|id|!r.streams.iter().any(|s|s.id==id));
        if lost{self.watch_wanted=None;self.watched=None;self.remote=None;self.last_remote=None;self.clear_assistance()?;}
        if let Some((g,_))=self.grant{
            if !r.streams.iter().any(|s|s.id==g.stream&&s.owner==g.owner&&s.controller==g.controller) {
                self.grant=None;self.pointer=None;self.last_pointer=None;self.input_seq=0;self.changed();
            }
        }
        if let Some(g)=self.desktop.grant{
            if !r.streams.iter().any(|s|s.id==g.grant.stream&&s.owner==g.grant.owner&&s.desktop&&s.desktop_controller==g.grant.controller&&(!g.armed||s.desktop_armed)){
                self.clear_desktop()?;
            }
        }
        if self.desktop.request.as_ref().is_some_and(|(q,_)|!r.people.iter().any(|p|p.id==q.requester)){self.desktop.request=None;}
        if let Some((r0,_))=&self.request{if !r.people.iter().any(|p|p.id==r0.requester){self.request=None;}}
        if let Phase::Live{stream,..}=self.phase{
            if !r.streams.iter().any(|s|s.id==stream&&s.owner==self.self_id){
                self.phase=Phase::Idle;self.source=None;self.generation=self.generation.wrapping_add(1);self.clear_assistance()?;
            }
        }
        self.roster=r;self.changed();Ok(())
    }
    fn receive(&mut self,c:Control)->Result<(),Error>{
        match c{
            Control::Ready{key,self_id,roster,version}=>{
                if self.ready||key!=self.key||self_id!=self.self_id||version!=self.version{return Err(Error::Protocol)}
                self.ready=true;self.last_ping=Instant::now();self.apply_roster(roster)?;self.status("Видео готово.");
            }
            Control::Ping(n)=>{
                if !self.ready||self.pongs.len()>=4{return Err(Error::Protocol)}
                self.last_ping=Instant::now();self.pongs.push_back(n);
            }
            Control::Roster(r)=>{if !self.ready{return Err(Error::Protocol)}self.apply_roster(r)?;}
            Control::Started{stream,format}=>{
                let Phase::Starting{format:f,cancelled}=self.phase else{return Err(Error::Protocol)};
                if (format.kind,format.width,format.height,format.fps,format.profile,format.desktop)!=(f.kind,f.width,f.height,f.fps,f.profile,f.desktop){return Err(Error::Protocol)}
                if cancelled||self.source.is_none(){self.phase=Phase::Stopping(stream);self.critical(wire::stop(stream))?;}
                else{self.phase=Phase::Live{stream,format:f};self.status("В эфире · видео доступно участникам.");}
            }
            Control::Stopped(id)=>{
                if matches!(self.phase,Phase::Stopping(s) if s==id){self.phase=Phase::Idle;self.status("Трансляция завершена.");}
            }
            Control::Watching{stream,enabled}=>{
                if enabled&&self.watch_wanted==Some(stream){self.watched=Some(stream);self.last_remote=None;self.status("Просмотр трансляции.");}
                else if !enabled&&self.watched==Some(stream){self.watched=None;self.remote=None;self.last_remote=None;self.changed();}
            }
            Control::Request(r)=>{
                let valid=self.live().is_some_and(|(id,f)|id==r.stream&&f.kind==Kind::Screen&&f.control)&&
                    self.roster.people.iter().any(|p|p.id==r.requester&&p.username==r.name)&&r.requester!=self.self_id;
                if !valid||self.desktop.engaged()||self.request.is_some()||self.approved.is_some()||self.grant.is_some(){
                    self.critical(wire::answer(&r,false))?;
                }else{self.request=Some((r,Instant::now()+Duration::from_secs(15)));self.status("Поступил запрос указателя.");}
            }
            Control::Pending{stream,id}=>{
                if let Some((wanted,_,deadline))=self.pending{if wanted==stream{self.pending=Some((stream,Some(id),deadline));self.changed();}}
            }
            Control::Granted(g)=>{
                let owner_ok=g.owner==self.self_id&&self.live().is_some_and(|(s,f)|s==g.stream&&f.control&&f.kind==Kind::Screen)&&
                    self.approved.as_ref().is_some_and(|r|r.stream==g.stream&&r.requester==g.controller);
                let viewer_ok=g.controller==self.self_id&&self.watched==Some(g.stream)&&self.pending.is_some_and(|(s,_,_)|s==g.stream)&&
                    self.stream(g.stream).is_some_and(|s|s.owner==g.owner&&s.control&&s.kind==Kind::Screen);
                self.approved=None;self.pending=None;
                if (owner_ok||viewer_ok)&&!self.desktop.engaged(){
                    self.grant=Some((g,Instant::now()+Duration::from_secs(u64::from(g.expires))));self.pointer=None;self.last_pointer=None;self.input_seq=0;self.last_input=None;
                    self.status("Указатель разрешён · только аннотация.");
                }else{self.critical(wire::revoke(g))?;}
            }
            Control::Denied{stream,id}=>{
                let matches=self.request.as_ref().is_some_and(|(r,_)|r.stream==stream&&r.id==id)||
                    self.approved.as_ref().is_some_and(|r|r.stream==stream&&r.id==id)||
                    self.pending.is_some_and(|(s,r,_)|s==stream&&(r==Some(id)||r.is_none()));
                if matches{self.request=None;self.approved=None;self.pending=None;self.status("Запрос указателя отклонён или истёк.");}
            }
            Control::Revoked{stream,id}=>{
                if self.grant.is_some_and(|(g,_)|g.stream==stream&&g.id==id){
                    self.grant=None;self.pointer=None;self.last_pointer=None;self.status("Указатель отозван.");
                }
            }
            Control::Pointer(p)=>{
                if self.grant.is_some_and(|(g,at)|Instant::now()<at&&g.owner==self.self_id&&g.controller==p.controller&&g.stream==p.stream&&g.id==p.grant)&&
                    self.live().is_some_and(|(stream,f)|stream==p.stream&&f.kind==Kind::Screen&&f.control)&&
                    self.last_pointer.is_none_or(|old|p.seq>old){
                    self.last_pointer=Some(p.seq);self.pointer=Some((p,Instant::now()));self.changed();
                }
            }
            Control::DesktopRequest(r)=>{
                let valid=self.version==3&&self.live().is_some_and(|(id,f)|id==r.stream&&f.desktop)&&
                    self.source.as_ref().is_some_and(|p|p.recent())&&self.desktop.frame_fresh()&&
                    r.requester!=self.self_id&&self.roster.people.iter().any(|p|p.id==r.requester&&p.username==r.name);
                if !valid||self.desktop.engaged()||self.request.is_some()||self.approved.is_some()||self.pending.is_some()||self.grant.is_some(){
                    self.critical(wire::desktop_answer(&r,false))?;
                }else{self.desktop.request=Some((r,Instant::now()+Duration::from_secs(15)));self.status("Запрос управления мышью и клавиатурой.");}
            }
            Control::DesktopPending{stream,id}=>{
                if let Some((wanted,_,at))=self.desktop.pending{if wanted==stream{self.desktop.pending=Some((stream,Some(id),at));self.changed();}}
            }
            Control::DesktopGranted(g)=>{
                let now=Instant::now();
                let owner=g.owner==self.self_id&&self.live().is_some_and(|(s,f)|s==g.stream&&f.desktop)&&
                    self.desktop.approved.as_ref().is_some_and(|(r,at)|now<*at&&r.id==g.request&&r.stream==g.stream&&r.requester==g.controller);
                let viewer=g.controller==self.self_id&&self.watched==Some(g.stream)&&
                    self.desktop.pending.is_some_and(|(s,r,at)|now<at&&s==g.stream&&r==Some(g.request))&&
                    self.stream(g.stream).is_some_and(|s|s.desktop&&s.owner==g.owner);
                self.desktop.approved=None;self.desktop.pending=None;
                if (owner||viewer)&&self.desktop.grant.is_none()&&self.grant.is_none(){
                    self.desktop.grant=Some(DesktopStatus{grant:g,deadline:now+Duration::from_secs(60),arm_deadline:now+Duration::from_secs(12),armed:false,arm_sent:false});
                    self.desktop.last_seq=None;self.desktop.next_seq=0;self.desktop.received.clear();self.desktop.outgoing.clear();self.status("Ожидаем локальное включение управления.");
                }else{self.critical(wire::desktop_revoke(g))?;}
            }
            Control::DesktopArmed{stream,id,owner,controller,remaining}=>{
                let now=Instant::now();
                if let Some(mut g)=self.desktop.grant{
                    if (g.grant.stream,g.grant.id,g.grant.owner,g.grant.controller)==(stream,id,owner,controller)&&
                        now<g.arm_deadline&&now<g.deadline&&(owner!=self.self_id||g.arm_sent)&&!g.armed{
                        g.deadline=g.deadline.min(now+Duration::from_secs(u64::from(remaining)));g.armed=true;self.desktop.grant=Some(g);self.status("Управление разрешено до окончания таймера.");
                    }else{self.clear_desktop()?;}
                }
            }
            Control::DesktopDenied{stream,id}=>{
                let matches=self.desktop.request.as_ref().is_some_and(|(r,_)|r.stream==stream&&r.id==id)||
                    self.desktop.approved.as_ref().is_some_and(|(r,_)|r.stream==stream&&r.id==id)||
                    self.desktop.pending.is_some_and(|(s,r,_)|s==stream&&r.is_none_or(|r|r==id));
                if matches{self.desktop.reset_permission();self.status("Запрос управления отклонён или истёк.");}
            }
            Control::DesktopRevoked{stream,id}=>{
                if self.desktop.grant.is_some_and(|s|s.grant.stream==stream&&s.grant.id==id){
                    self.desktop.reset_permission();self.status("Управление отключено.");
                }
            }
            Control::DesktopInput(input)=>{
                if self.desktop.grant.is_some_and(|g|g.armed&&Instant::now()<g.deadline&&g.grant.stream==input.stream&&
                    g.grant.id==input.grant&&g.grant.controller==input.controller&&self.owner_desktop_ready(g.grant))&&
                    self.desktop.last_seq.is_none_or(|n|input.seq>n)&&input.event.valid(){
                    self.desktop.last_seq=Some(input.seq);
                    // Never replay delayed motion; preserve ordered actions or revoke if overloaded.
                    if matches!(input.event,DesktopEvent::Move(..))&&self.desktop.received.back().is_some_and(|(i,_)|matches!(i.event,DesktopEvent::Move(..))){self.desktop.received.pop_back();}
                    if self.desktop.received.len()>=6{self.clear_desktop()?;}
                    else{self.desktop.received.push_back((input,Instant::now()));}
                }else if self.desktop.grant.is_some_and(|g|g.grant.id==input.grant&&g.grant.stream==input.stream){self.clear_desktop()?;}
            }
            Control::Error(e)=>{
                if matches!(self.phase,Phase::Starting{..}){self.phase=Phase::Idle;self.source=None;}
                self.pending=None;self.approved=None;self.clear_desktop()?;self.status(e);
            }
        }
        Ok(())
    }
    fn purge(&mut self)->Result<(),Error>{
        let now=Instant::now();
        if self.source.as_ref().is_some_and(|p|p.done()||p.stopping()){self.stop_stream()?;}
        if self.request.as_ref().is_some_and(|(_,at)|now>=*at){if let Some((r,_))=self.request.take(){self.critical(wire::answer(&r,false))?;}self.changed();}
        if self.pending.is_some_and(|(_,_,at)|now>=at){self.pending=None;self.changed();}
        if self.grant.is_some_and(|(_,at)|now>=at){self.clear_assistance()?;self.status("Разрешение указателя истекло.");}
        if self.desktop.request.as_ref().is_some_and(|(_,at)|now>=*at){self.clear_desktop()?;}
        if self.desktop.approved.as_ref().is_some_and(|(_,at)|now>=*at)||self.desktop.pending.is_some_and(|(_,_,at)|now>=at){self.clear_desktop()?;}
        if self.desktop.grant.is_some_and(|g|now>=g.deadline||!g.armed&&now>=g.arm_deadline||
            (g.grant.owner==self.self_id&&(!self.desktop.frame_fresh()||self.source.as_ref().is_none_or(|p|!p.recent())))||
            (g.grant.controller==self.self_id&&self.remote.as_ref().is_none_or(|(_,t)|t.elapsed()>DESKTOP_FRESH))){self.clear_desktop()?;self.status("Управление завершено: истёк срок или пропали свежие кадры.");}
        if self.remote.as_ref().is_some_and(|(_,at)|at.elapsed()>=FRAME_AGE){self.remote=None;self.rx=None;self.changed();}
        if self.pointer.is_some_and(|(_,at)|at.elapsed()>=Duration::from_secs(2)){self.pointer=None;self.changed();}
        Ok(())
    }
}
struct Shared{alive:AtomicBool,state:Mutex<State>}
impl Shared{
    fn active(&self)->bool{self.alive.load(Ordering::Acquire)}
    fn stop(&self,status:&'static str){
        if self.alive.swap(false,Ordering::AcqRel){
            let mut s=self.state.lock().unwrap();if let Some(src)=s.source.take(){src.stop()}
            s.phase=Phase::Idle;s.remote=None;s.pointer=None;s.grant=None;s.request=None;s.pending=None;s.commands.clear();s.desktop.reset_permission();s.desktop.sent_frame=None;s.status(status);
        }
    }
}
pub struct MediaCall{shared:Arc<Shared>}
impl MediaCall{
    pub fn start(ticket:MediaTicket)->Result<Self,Error>{
        let shared=Arc::new(Shared{alive:AtomicBool::new(true),state:Mutex::new(State::new_version(ticket.key,ticket.self_id,ticket.version))});
        let worker=shared.clone();thread::Builder::new().name("takt-media".into()).spawn(move||run(ticket,worker)).map_err(|_|Error::Transport)?;
        Ok(Self{shared})
    }
    pub fn snapshot(&self)->Snapshot{self.shared.state.lock().unwrap().snapshot(self.shared.active())}
    pub fn publish(&self,source:Arc<Preview>,desktop_requested:bool)->bool{
        if !self.shared.active()||source.stopping(){return false}
        let Some(frame)=source.frame()else{return false};let (width,height)=frame.dimensions();let plan=source.plan;
        let mut format=Format{kind:if source.target.camera(){Kind::Camera}else{Kind::Screen},width,height,fps:plan.fps,control:!source.target.camera(),profile:plan.wire,desktop:false};
        let mut s=self.shared.state.lock().unwrap();
        if !s.ready||s.phase!=Phase::Idle||!plan.wire.dimensions(width,height)||
            (s.version==1&&plan.wire!=WireProfile::Legacy){return false}
        let version=s.version;
        format.desktop=version==3&&desktop_requested&&source.target.single_full_monitor().is_some();
        if desktop_requested&&!format.desktop{return false}
        if !s.enqueue(wire::start_for(version,format)){return false}
        s.generation=s.generation.wrapping_add(1);s.source=Some(source);s.desktop.sent_frame=None;s.phase=Phase::Starting{format,cancelled:false};s.status("Ожидание разрешения начать эфир…");true
    }
    pub fn stop_publish(&self){let result=self.shared.state.lock().unwrap().stop_stream();if result.is_err(){self.shared.stop("Видео остановлено.");}}
    pub fn watch(&self,stream:Option<u32>){let result=self.shared.state.lock().unwrap().watch(stream);if result.is_err(){self.shared.stop("Видео отключено.");}}
    pub fn request(&self)->bool{
        let mut s=self.shared.state.lock().unwrap();let Some(stream)=s.watched else{return false};
        if !self.shared.active()||s.desktop.engaged()||s.pending.is_some()||s.grant.is_some()||s.stream(stream).is_none_or(|v|!v.control||v.kind!=Kind::Screen){return false}
        if !s.enqueue(wire::request(stream)){return false}s.pending=Some((stream,None,Instant::now()+Duration::from_secs(15)));s.status("Ожидание ответа владельца.");true
    }
    pub fn answer(&self,id:u64,allow:bool)->bool{
        let mut s=self.shared.state.lock().unwrap();
        let Some((r,deadline))=s.request.take()else{return false};
        if r.id!=id||Instant::now()>=deadline||!s.live().is_some_and(|(stream,f)|stream==r.stream&&f.control){
            s.changed();return false
        }
        if !s.enqueue(wire::answer(&r,allow)){drop(s);self.shared.stop("Видео отключено.");return false}
        if allow{s.approved=Some(r);}
        s.status(if allow{"Ожидание разрешения указателя…"}else{"Указатель запрещён."});true
    }
    pub fn revoke(&self){let result=self.shared.state.lock().unwrap().clear_assistance();if result.is_err(){self.shared.stop("Видео отключено.");}}
    pub fn desktop_request(&self)->bool{
        let mut s=self.shared.state.lock().unwrap();let Some(stream)=s.watched else{return false};
        if !self.shared.active()||s.version!=3||s.desktop.engaged()||s.pending.is_some()||s.grant.is_some()||
            s.stream(stream).is_none_or(|v|!v.desktop||v.desktop_controller!=0||v.controller!=0)||
            s.remote.as_ref().is_none_or(|(_,t)|t.elapsed()>DESKTOP_FRESH){return false}
        if !s.enqueue(wire::desktop_request(stream)){return false}
        s.desktop.pending=Some((stream,None,Instant::now()+Duration::from_secs(15)));s.status("Запрос управления отправлен.");true
    }
    pub fn desktop_answer(&self,request_id:u64,allow:bool)->bool{
        let mut s=self.shared.state.lock().unwrap();let Some((r,deadline))=s.desktop.request.take()else{return false};
        if r.id!=request_id||Instant::now()>=deadline{s.changed();return false}
        let allow=allow&&self.shared.active()&&s.live().is_some_and(|(id,f)|id==r.stream&&f.desktop)&&s.desktop.frame_fresh()&&
            s.source.as_ref().is_some_and(|p|p.recent()&&p.target.single_full_monitor().is_some());
        if !s.enqueue(wire::desktop_answer(&r,allow)){drop(s);self.shared.stop("Видео завершено.");return false}
        if allow{s.desktop.approved=Some((r,deadline));}
        s.status(if allow{"Включите управление локально на красной панели."}else{"Запрос управления отклонён."});allow
    }
    pub fn desktop_arm(&self,grant:DesktopGrant)->bool{
        let mut s=self.shared.state.lock().unwrap();let Some(mut g)=s.desktop.grant else{return false};
        if !self.shared.active()||g.grant!=grant||g.armed||g.arm_sent||grant.owner!=s.self_id||Instant::now()>=g.arm_deadline||
            !s.live().is_some_and(|(id,f)|id==grant.stream&&f.desktop)||!s.desktop.frame_fresh()||
            !s.source.as_ref().is_some_and(|p|p.recent()&&p.target.single_full_monitor().is_some()){return false}
        if !s.enqueue(wire::desktop_arm(grant)){return false}
        g.arm_sent=true;s.desktop.grant=Some(g);s.changed();true
    }
    pub fn desktop_revoke(&self){let result=self.shared.state.lock().unwrap().clear_desktop();if result.is_err(){self.shared.stop("Видео завершено.");}}
    pub fn desktop_submit(&self,event:DesktopEvent)->bool{
        let mut s=self.shared.state.lock().unwrap();let Some(g)=s.desktop.grant else{return false};
        if !self.shared.active()||!g.armed||Instant::now()>=g.deadline||!s.viewer_desktop_ready(g.grant)||!event.valid(){return false}
        let now=Instant::now();
        if matches!(event,DesktopEvent::Move(..))&&s.desktop.last_move.is_some_and(|t|now.duration_since(t)<Duration::from_millis(45)){return false}
        while s.desktop.rate.front().is_some_and(|(t,_)|now.duration_since(*t)>=Duration::from_secs(1)){s.desktop.rate.pop_front();}
        let same=|e:DesktopEvent|match event{DesktopEvent::Move(..)=>matches!(e,DesktopEvent::Move(..)),DesktopEvent::Text(_)=>matches!(e,DesktopEvent::Text(_)),_=>!matches!(e,DesktopEvent::Move(..)|DesktopEvent::Text(_))};
        let cap=match event{DesktopEvent::Move(..)=>22,DesktopEvent::Text(_)=>20,_=>8};
        if s.desktop.outgoing.len()>=5||s.desktop.rate.len()>=40||s.desktop.rate.iter().filter(|(_,e)|same(*e)).count()>=cap{
            if event.action(){let result=s.clear_desktop();drop(s);if result.is_err(){self.shared.stop("Видео завершено.");}}
            return false
        }
        let seq=s.desktop.next_seq;let Some(next)=seq.checked_add(1)else{return false};
        s.desktop.next_seq=next;
        if matches!(event,DesktopEvent::Move(..)){
            s.desktop.last_move=Some(now);
            if s.desktop.outgoing.back().is_some_and(|(_,_,e,_)|matches!(e,DesktopEvent::Move(..))){s.desktop.outgoing.pop_back();}
        }
        s.desktop.rate.push_back((now,event));s.desktop.outgoing.push_back((g.grant,seq,event,now));true
    }
    /// UI thread only. One fresh input at a time; the transport never injects.
    /// Revalidate exact lease + stream + current frames under lock just before
    /// calling the local bound-window adapter. Any adapter refusal revokes.
    pub fn desktop_consume(&self,g:DesktopGrant,mut apply:impl FnMut(DesktopEvent)->bool)->bool{
        let mut s=self.shared.state.lock().unwrap();
        if !self.shared.active()||!s.desktop.grant.is_some_and(|d|d.grant==g&&d.armed&&Instant::now()<d.deadline)||!s.owner_desktop_ready(g){return false}
        let mut valid=true;
        for _ in 0..3{
            let Some((i,at))=s.desktop.received.pop_front()else{break};
            if at.elapsed()>INPUT_FRESH||!self.shared.active()||!s.owner_desktop_ready(g)||!apply(i.event){valid=false;break}
        }
        if !valid{
            let result=s.clear_desktop();drop(s);if result.is_err(){self.shared.stop("Видео завершено.");}
        }
        valid
    }
    pub fn pointer(&self,x:u16,y:u16)->bool{
        let mut s=self.shared.state.lock().unwrap();
        let Some((g,at))=s.grant else{return false};
        if !self.shared.active()||g.controller!=s.self_id||s.watched!=Some(g.stream)||Instant::now()>=at||
            s.last_input.is_some_and(|t|t.elapsed()<Duration::from_millis(80)){return false}
        let seq=s.input_seq;let Some(next)=seq.checked_add(1)else{return false};
        // Drop pointer updates under pressure, never evict stop/revoke.
        if s.commands.len()>=4||!s.enqueue(wire::pointer(g,seq,x,y)){return false}
        s.input_seq=next;s.last_input=Some(Instant::now());true
    }
}
#[cfg(test)]
pub struct MediaProbe(Arc<Shared>);
#[cfg(test)]
impl MediaProbe{
    pub fn snapshot(&self)->Snapshot{self.0.state.lock().unwrap().snapshot(self.0.active())}
    pub fn receive(&self,c:Control){self.0.state.lock().unwrap().receive(c).unwrap();}
    pub fn remote(&self,stream:u32,frame:Frame){
        let mut s=self.0.state.lock().unwrap();s.watch_wanted=Some(stream);s.watched=Some(stream);s.remote=Some((Arc::new(frame),Instant::now()));s.changed();
    }
}
#[cfg(test)]
impl MediaCall{
    pub fn fixture(key:ChannelKey,self_id:u64,roster:Roster,preview:Option<Arc<Preview>>)->(Self,MediaProbe){
        Self::fixture_version(key,self_id,roster,preview,1)
    }
    pub fn fixture_version(key:ChannelKey,self_id:u64,roster:Roster,preview:Option<Arc<Preview>>,version:u8)->(Self,MediaProbe){
        let mut state=State::new_version(key,self_id,version);state.receive(Control::Ready{key,self_id,roster,version}).unwrap();
        if let Some(preview)=preview{
            let stream=state.roster.streams.iter().find(|s|s.owner==self_id).expect("fixture own stream");
            let f=Format{kind:stream.kind,width:stream.width,height:stream.height,fps:stream.fps,control:stream.control,profile:stream.profile,desktop:stream.desktop};
            state.desktop.sent_frame=Some(Instant::now());state.phase=Phase::Live{stream:stream.id,format:f};state.source=Some(preview);state.status("В эфире · видео доступно участникам.");
        }
        let shared=Arc::new(Shared{alive:AtomicBool::new(true),state:Mutex::new(state)});
        (Self{shared:shared.clone()},MediaProbe(shared))
    }
}
impl Drop for MediaCall{fn drop(&mut self){self.shared.stop("Видео отключено.");}}
fn send_loop(mut sender:MediaSender,shared:Arc<Shared>){
    let mut generation=0u64;let mut seq=0u32;let mut next=Instant::now();
    let mut last_frame:Option<Arc<Frame>>=None;let mut adaptive:Option<Adaptive>=None;let mut stats=Window::new();
    let result=(||->Result<(),Error>{
        while shared.active(){
            let (pongs,commands,desktop_out,live,expired)={
                let mut s=shared.state.lock().unwrap();s.purge()?;
                let expired=(!s.ready&&s.started.elapsed()>READY_TIMEOUT)||(s.ready&&s.last_ping.elapsed()>PING_TIMEOUT);
                let pongs=s.pongs.drain(..).collect::<Vec<_>>();let commands=s.commands.drain(..).collect::<Vec<_>>();
                let live=s.live().and_then(|(id,f)|s.source.as_ref().cloned().map(|src|(id,f,s.generation,src)));
                let desktop_out=s.desktop.outgoing.drain(..).collect::<Vec<_>>();
                (pongs,commands,desktop_out,live,expired)
            };
            if expired{return Err(Error::Transport)}
            for n in pongs{if shared.active(){sender.text(&format!(r#"{{"type":"pong","n":{n}}}"#))?;}}
            for cmd in commands{
                if cmd.starts_with("{\"type\":\"input\""){
                    let s=shared.state.lock().unwrap();if !s.grant.is_some_and(|(g,at)|g.controller==s.self_id&&Instant::now()<at){continue}
                }
                if shared.active(){sender.text(&cmd)?;}
            }
            for (grant,seq,event,at) in desktop_out{
                let valid={let s=shared.state.lock().unwrap();shared.active()&&at.elapsed()<=INPUT_FRESH&&
                    s.desktop.grant.is_some_and(|g|g.grant==grant&&g.armed&&Instant::now()<g.deadline)&&s.viewer_desktop_ready(grant)};
                if valid{sender.text(&wire::desktop_input(grant,seq,event))?;}
                else if event.action(){
                    let mut s=shared.state.lock().unwrap();if s.desktop.grant.is_some_and(|g|g.grant==grant){s.clear_desktop()?;}
                }
            }
            if let Some((stream,format,epoch,source))=live{
                if generation!=epoch{
                    generation=epoch;seq=0;last_frame=None;adaptive=Some(Adaptive::new(source.plan));next=Instant::now();stats=Window::new();
                }
                let a=adaptive.as_mut().ok_or(Error::Protocol)?;
                if Instant::now()>=next{
                    if let Some((frame,captured))=source.frame_time().filter(|(f,_)|last_frame.as_ref().is_none_or(|old|!Arc::ptr_eq(old,f))){
                        last_frame=Some(frame.clone());let tick=Instant::now();
                        if let Some(encoded)=a.encode(&frame){
                            let allowed={let s=shared.state.lock().unwrap();
                                shared.active()&&s.generation==epoch&&s.live()==Some((stream,format))&&!source.stopping()&&s.commands.is_empty()&&s.pongs.is_empty()};
                            if allowed{
                                let packet=wire::client_frame_for(format.profile,stream,seq,&encoded.jpeg).ok_or(Error::Protocol)?;
                                sender.binary(&packet)?;
                                {let mut s=shared.state.lock().unwrap();if s.generation==epoch&&s.live()==Some((stream,format)){s.desktop.sent_frame=Some(captured);}}
                                seq=seq.checked_add(1).ok_or(Error::Protocol)?;
                                stats.frame(encoded.jpeg.len(),encoded.quality,encoded.elapsed);
                                // Pace from completed write. Never burst or
                                // accumulate old frames under network pressure.
                                next=(tick+a.period()).max(Instant::now()+a.byte_delay(encoded.jpeg.len()));
                            }else{stats.drop_frame();next=Instant::now()+a.period();}
                        }else{stats.drop_frame();next=Instant::now()+a.period();}
                    }
                }
                if let Some(metrics)=stats.poll(){
                    let mut s=shared.state.lock().unwrap();if s.generation==epoch&&s.live()==Some((stream,format)){s.tx=Some(metrics);s.changed();}
                }
            }else{last_frame=None;adaptive=None;}
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    })();
    if let Err(e)=result{shared.stop(e.message());}
    sender.shutdown();
}
fn run(ticket:MediaTicket,shared:Arc<Shared>){
    if !shared.active(){return}
    let (send,mut recv)=match accounts::media_connect(ticket){Ok(v)=>v,Err(e)=>{shared.stop(e.message());return}};
    if !shared.active(){drop(send);return}
    shared.state.lock().unwrap().started=Instant::now();
    let s=shared.clone();let writer=thread::Builder::new().name("takt-media-send".into()).spawn(move||send_loop(send,s));
    let Ok(writer)=writer else{shared.stop("Не удалось запустить видео.");return};
    let version=shared.state.lock().unwrap().version;let mut rx_stats=Window::new();let mut rx_stream=None;
    while shared.active(){
        let incoming=recv.next();if !shared.active(){break}
        let result=match incoming{
            Ok(MediaIncoming::Text(bytes))=>wire::control_for(version,&bytes).and_then(|c|shared.state.lock().unwrap().receive(c)),
            Ok(MediaIncoming::Binary(bytes))=>{
                if let Some(f)=wire::frame(&bytes){
                    // Decode outside the state lock, revalidate exact watched
                    // stream/incarnation and sequence after JPEG processing.
                    let expected={let s=shared.state.lock().unwrap();
                        s.stream(f.stream).filter(|st|s.watched==Some(f.stream)&&st.owner==f.owner&&f.owner!=s.self_id&&s.last_remote.is_none_or(|n|f.seq>n)).map(|st|((st.width,st.height),st.profile))};
                    if let Some((size,profile))=expected{
                        if f.jpeg.len()>profile.max_jpeg(){shared.stop("Кадр превышает лимит профиля.");break}
                        let began=Instant::now();
                        if let Some(frame)=video_codec::decode(f.jpeg,size){
                            let mut s=shared.state.lock().unwrap();
                            if s.watched==Some(f.stream)&&s.stream(f.stream).is_some_and(|st|st.owner==f.owner&&(st.width,st.height)==size)&&s.last_remote.is_none_or(|n|f.seq>n){
                                s.remote=Some((Arc::new(frame),Instant::now()));s.last_remote=Some(f.seq);
                                if rx_stream!=Some(f.stream){rx_stream=Some(f.stream);rx_stats=Window::new();s.rx=None;}
                                rx_stats.frame(f.jpeg.len(),0,began.elapsed());
                                if let Some(metrics)=rx_stats.poll(){s.rx=Some(metrics);}
                                s.changed();
                            }
                        }else{shared.stop("Некорректный кадр видео.");break}
                    }
                    Ok(())
                }else{Err(Error::Protocol)}
            }
            Ok(MediaIncoming::Close(reason))=>{shared.stop(reason);break},
            Err(e)=>Err(e),
        };
        if let Err(e)=result{shared.stop(e.message());break}
    }
    shared.stop("Видео отключено.");drop(recv);let _=writer.join();
}
#[cfg(test)]
mod tests{
    use super::*;
    fn roster()->Roster{Roster{people:vec![wire::Person{id:1,username:"alice".into()},wire::Person{id:2,username:"bobby".into()}],
        streams:vec![Stream{id:7,owner:1,kind:Kind::Screen,width:320,height:180,fps:2,control:true,controller:0,profile:crate::video_codec::WireProfile::Legacy,desktop:false,desktop_controller:0,desktop_armed:false}]}}
    #[test]fn pointer_requires_current_local_consent_and_stops_immediately(){
        let key=ChannelKey{community:1,channel:2};let mut s=State::new(key,1);
        s.receive(Control::Ready{key,self_id:1,roster:roster(),version:1}).unwrap();
        let f=Format{kind:Kind::Screen,width:320,height:180,fps:2,control:true,profile:crate::video_codec::WireProfile::Legacy,desktop:false};
        s.phase=Phase::Live{stream:7,format:f};
        let g=Grant{stream:7,id:9,owner:1,controller:2,expires:120};
        s.receive(Control::Granted(g)).unwrap();assert!(s.grant.is_none());assert!(s.commands.pop_back().unwrap().contains("revoke"));
        let r=Request{stream:7,id:8,requester:2,name:"bobby".into()};
        s.receive(Control::Request(r.clone())).unwrap();assert!(s.request.is_some()&&s.grant.is_none());
        let (request,_)=s.request.take().unwrap();s.approved=Some(request); // explicit UI answer
        s.receive(Control::Granted(g)).unwrap();assert!(s.grant.is_some());
        let p=Pointer{stream:7,grant:9,seq:1,controller:2,x:300,y:500};
        s.receive(Control::Pointer(p)).unwrap();assert_eq!(s.pointer.unwrap().0,p);
        s.receive(Control::Pointer(Pointer{seq:0,..p})).unwrap();assert_eq!(s.pointer.unwrap().0,p);
        s.stop_stream().unwrap();assert!(s.grant.is_none()&&s.pointer.is_none()&&s.source.is_none());
        s.receive(Control::Pointer(Pointer{seq:2,..p})).unwrap();assert!(s.pointer.is_none());
    }
    #[test]fn desktop_exact_local_lease_and_mock_adapter_fail_closed(){
        use crate::video_capture::{Target,Profile};
        use crate::win::Rect;
        let key=ChannelKey{community:1,channel:2};let mut r=roster();r.streams[0].desktop=true;
        let src=Arc::new(Preview::fixture(Target::Monitor{monitor:0,device:"synthetic".into(),rect:Rect{left:0,top:0,right:640,bottom:360}},Profile::Economy,
            Frame::from_bgrx(320,180,vec![0;320*180*4].into_boxed_slice()).unwrap()));
        let (call,probe)=MediaCall::fixture_version(key,1,r.clone(),Some(src),3);
        let q=Request{stream:7,id:8,requester:2,name:"bobby".into()};
        let g=DesktopGrant{stream:7,request:8,id:9,owner:1,controller:2};
        let input=DesktopInput{stream:7,grant:9,seq:0,controller:2,event:DesktopEvent::Click(100,200,false)};
        let mut applied=vec![];
        // Unsolicited grant and input are rejected; no adapter is called.
        probe.receive(Control::DesktopGranted(g));assert!(probe.snapshot().desktop_grant.is_none());
        probe.receive(Control::DesktopInput(input));assert!(!call.desktop_consume(g,|e|{applied.push(e);true}));
        probe.receive(Control::DesktopRequest(q.clone()));assert_eq!(probe.snapshot().desktop_request,Some(q.clone()));
        // The production UI has two separate gates. A pure fixture models
        // explicit approval, then local arm; no Win32 API is invoked.
        {let mut s=probe.0.state.lock().unwrap();let q=s.desktop.request.take().unwrap();s.desktop.approved=Some(q);}
        probe.receive(Control::DesktopGranted(g));assert!(!probe.snapshot().desktop_grant.unwrap().armed);
        assert!(!call.desktop_consume(g,|e|{applied.push(e);true}));assert!(applied.is_empty());
        r.streams[0].desktop_controller=2;probe.receive(Control::Roster(r.clone()));
        // A forged armed message without local arm is revoked.
        probe.receive(Control::DesktopArmed{stream:7,id:9,owner:1,controller:2,remaining:58});
        assert!(probe.snapshot().desktop_grant.is_none());
        probe.receive(Control::DesktopRequest(q.clone()));
        {let mut s=probe.0.state.lock().unwrap();s.desktop.approved=s.desktop.request.take();}
        probe.receive(Control::DesktopGranted(g));
        {let mut s=probe.0.state.lock().unwrap();s.desktop.grant.as_mut().unwrap().arm_sent=true;}
        probe.receive(Control::DesktopArmed{stream:7,id:9,owner:1,controller:2,remaining:55});
        r.streams[0].desktop_armed=true;probe.receive(Control::Roster(r.clone()));
        probe.receive(Control::DesktopInput(input));
        assert!(call.desktop_consume(g,|e|{applied.push(e);true}));assert_eq!(applied,[input.event]);
        // Wrong grant, stale replay and wrong identity cannot inject.
        probe.receive(Control::DesktopInput(DesktopInput{grant:77,seq:1,..input}));assert!(call.desktop_consume(g,|e|{applied.push(e);true}));
        assert_eq!(applied.len(),1);
        probe.receive(Control::DesktopInput(DesktopInput{seq:1,event:DesktopEvent::Text('x'),..input}));
        // Simulated OS guard rejection (local override/focus/topology etc.)
        // clears lease and queued input before another adapter invocation.
        assert!(!call.desktop_consume(g,|_|false));assert!(probe.snapshot().desktop_grant.is_none());
        probe.receive(Control::DesktopInput(DesktopInput{seq:2,..input}));
        assert!(!call.desktop_consume(g,|_|panic!("revoked input applied")));
        assert!(probe.0.state.lock().unwrap().desktop.received.is_empty());
    }
    #[test]fn desktop_expiry_stale_capture_and_disconnect_flush(){
        let key=ChannelKey{community:1,channel:2};let mut r=roster();r.streams[0].desktop=true;r.streams[0].desktop_controller=2;r.streams[0].desktop_armed=true;
        let (call,probe)=MediaCall::fixture_version(key,2,r,None,3);
        probe.remote(7,Frame::from_bgrx(320,180,vec![0;320*180*4].into_boxed_slice()).unwrap());
        let g=DesktopGrant{stream:7,request:8,id:9,owner:1,controller:2};
        let now=Instant::now();
        {let mut s=probe.0.state.lock().unwrap();s.desktop.grant=Some(DesktopStatus{grant:g,deadline:now+Duration::from_secs(60),arm_deadline:now+Duration::from_secs(12),armed:true,arm_sent:false});}
        assert!(call.desktop_submit(DesktopEvent::Text('a')));
        {let mut s=probe.0.state.lock().unwrap();s.remote.as_mut().unwrap().1=now-Duration::from_secs(2);s.purge().unwrap();
            assert!(s.desktop.grant.is_none()&&s.desktop.outgoing.is_empty());}
        assert!(!call.desktop_submit(DesktopEvent::Text('a')));
        {let mut s=probe.0.state.lock().unwrap();s.desktop.grant=Some(DesktopStatus{grant:g,deadline:now-Duration::from_secs(1),arm_deadline:now,armed:true,arm_sent:false});s.purge().unwrap();assert!(s.desktop.grant.is_none());}
        drop(call);assert!(!probe.snapshot().active&&probe.snapshot().desktop_grant.is_none());
    }
    #[test]fn cancelled_start_never_sends_frames_and_late_ack_stops(){
        let key=ChannelKey{community:1,channel:2};let mut s=State::new(key,1);
        s.receive(Control::Ready{key,self_id:1,roster:Roster{people:roster().people,streams:vec![]},version:1}).unwrap();
        let f=Format{kind:Kind::Camera,width:320,height:180,fps:2,control:false,profile:crate::video_codec::WireProfile::Legacy,desktop:false};
        s.phase=Phase::Starting{format:f,cancelled:false};s.stop_stream().unwrap();
        s.receive(Control::Started{stream:44,format:f}).unwrap();assert_eq!(s.phase,Phase::Stopping(44));assert!(s.source.is_none());
        assert!(s.commands.iter().any(|c|c.contains(r#""streamId":44"#)));
    }
}

#[cfg(test)]
mod external_wire_test {
    use super::*;
    use crate::accounts::{Origin,Secret,Session,MediaReceiver};
    fn var(name:&str)->String{std::env::var(name).expect("set the isolated voice test fixture environment")}
    fn next_control(tx:&mut MediaSender,rx:&mut MediaReceiver,accept:impl FnMut(Control)->bool){next_control_for(1,tx,rx,accept);}
    fn next_control_for(version:u8,tx:&mut MediaSender,rx:&mut MediaReceiver,mut accept:impl FnMut(Control)->bool){
        for _ in 0..32{
            match rx.next().unwrap(){
                MediaIncoming::Text(bytes)=>match wire::control_for(version,&bytes).unwrap(){
                    Control::Ping(n)=>tx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap(),
                    other=>if accept(other){return},
                },
                MediaIncoming::Binary(_)=>{},
                MediaIncoming::Close(_)=>panic!("fixture media session closed before acknowledgement"),
            }
        }
        panic!("fixture media acknowledgement not received")
    }
    #[test]
    #[ignore="requires isolated trusted account/media server with two test accounts, no hardware capture"]
    fn isolated_winhttp_media_ticket_and_synthetic_jpeg_pointer_roundtrip(){
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        let key=ChannelKey{community:var("TAKT_VOICE_TEST_COMMUNITY").parse().unwrap(),channel:var("TAKT_VOICE_TEST_CHANNEL").parse().unwrap()};
        let http_before=crate::performance::ACCOUNT_PAYLOAD.totals();
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        assert_ne!(a.user.id,b.user.id);
        let http_after=crate::performance::ACCOUNT_PAYLOAD.totals();
        assert!(http_after.up>http_before.up&&http_after.down>http_before.down);
        println!("Native account HTTP bodies counted: up {} B, down {} B (headers/TLS excluded)",http_after.up-http_before.up,http_after.down-http_before.down);
        let (mut atx,mut arx)=accounts::media_connect(a.media_ticket_v1(key).unwrap()).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Ready{key:k,self_id,..}if k==key&&self_id==a.user.id));
        let (mut btx,mut brx)=accounts::media_connect(b.media_ticket_v1(key).unwrap()).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Ready{key:k,self_id,..}if k==key&&self_id==b.user.id));
        let fmt=Format{kind:Kind::Screen,width:320,height:180,fps:3,control:true,profile:crate::video_codec::WireProfile::Legacy,desktop:false};
        atx.text(&wire::start(fmt)).unwrap();let mut stream=0;
        next_control(&mut atx,&mut arx,|c|match c{Control::Started{stream:id,format}=>{assert_eq!((format.kind,format.width,format.height,format.fps),(fmt.kind,fmt.width,fmt.height,fmt.fps));stream=id;true},_=>false});
        assert_ne!(stream,0);
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Roster(r)if r.streams.iter().any(|s|s.id==stream&&s.owner==a.user.id&&s.control)));
        btx.text(&wire::watch(stream,true)).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:true}if id==stream));
        let mut raw=vec![0u8;320*180*4];for (i,p) in raw.chunks_exact_mut(4).enumerate(){p[0]=(i%320) as u8;p[1]=(i/320) as u8;p[2]=160;}
        let jpeg=video_codec::encode(&Frame::from_bgrx(320,180,raw.into_boxed_slice()).unwrap(),45).unwrap();
        let wire_before=crate::performance::ACCOUNT_PAYLOAD.totals();
        atx.binary(&wire::client_frame(stream,0,&jpeg).unwrap()).unwrap();
        let mut got=false;
        for _ in 0..24 {
            match brx.next().unwrap(){
                MediaIncoming::Binary(bytes)=>{let f=wire::frame(&bytes).unwrap();assert_eq!((f.owner,f.stream,f.seq),(a.user.id,stream,0));
                    assert_eq!(f.jpeg,jpeg);assert!(video_codec::decode(f.jpeg,(320,180)).is_some());got=true;break}
                MediaIncoming::Text(bytes)=>if let Control::Ping(n)=wire::control(&bytes).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap();},
                MediaIncoming::Close(_)=>panic!("fixture media receiver closed"),
            }
        }
        assert!(got);
        let wire_after=crate::performance::ACCOUNT_PAYLOAD.totals();
        assert!(wire_after.up-wire_before.up>=(jpeg.len()+9) as u64&&wire_after.down-wire_before.down>=(jpeg.len()+17) as u64);
        println!("Native visual WSS payload counted: up {} B, down {} B",wire_after.up-wire_before.up,wire_after.down-wire_before.down);
        btx.text(&wire::request(stream)).unwrap();let mut request=None;
        next_control(&mut atx,&mut arx,|c|match c{
            Control::Request(r)=>{assert_eq!((r.stream,r.requester,&r.name),(stream,b.user.id,&b.user.username));request=Some(r);true},_=>false
        });
        let request=request.unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Pending{stream:id,id:r}if id==stream&&r==request.id));
        atx.text(&wire::answer(&request,true)).unwrap();
        let mut grant=None;
        next_control(&mut atx,&mut arx,|c|match c{Control::Granted(g)=>{assert_eq!((g.stream,g.owner,g.controller),(stream,a.user.id,b.user.id));grant=Some(g);true},_=>false});
        let grant=grant.unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Granted(g)if g==grant));
        btx.text(&wire::pointer(grant,0,12345,54321)).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Pointer(p)if p.stream==stream&&p.grant==grant.id&&p.controller==b.user.id&&p.seq==0&&p.x==12345&&p.y==54321));
        atx.text(&wire::revoke(grant)).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Revoked{stream:id,id:g}if id==stream&&g==grant.id));
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Revoked{stream:id,id:g}if id==stream&&g==grant.id));
        btx.text(&wire::watch(stream,false)).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:false}if id==stream));
        atx.text(&wire::stop(stream)).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Stopped(id)if id==stream));
        atx.shutdown();btx.shutdown();let _=a.logout(false);let _=b.logout(false);
    }
    #[test]
    #[ignore="requires trusted isolated v3 media server with two fixture accounts; synthetic frames and input events only"]
    fn isolated_winhttp_media_v3_desktop_control_roundtrip(){
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        let key=ChannelKey{community:var("TAKT_VOICE_TEST_COMMUNITY").parse().unwrap(),channel:var("TAKT_VOICE_TEST_CHANNEL").parse().unwrap()};
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        let at=a.media_ticket(key).unwrap();let bt=b.media_ticket(key).unwrap();assert_eq!((at.version,bt.version),(3,3));
        let (mut atx,mut arx)=accounts::media_connect(at).unwrap();
        next_control_for(3,&mut atx,&mut arx,|c|matches!(c,Control::Ready{version:3,..}));
        let (mut btx,mut brx)=accounts::media_connect(bt).unwrap();
        next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::Ready{version:3,..}));
        let fmt=Format{kind:Kind::Screen,width:320,height:180,fps:3,control:true,desktop:true,profile:crate::video_codec::WireProfile::Legacy};
        atx.text(&wire::start_for(3,fmt)).unwrap();let mut stream=0;
        next_control_for(3,&mut atx,&mut arx,|c|match c{Control::Started{stream:id,format}=>{assert!(format.desktop);stream=id;true},_=>false});
        next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::Roster(r)if r.streams.iter().any(|s|s.id==stream&&s.desktop)));
        btx.text(&wire::watch(stream,true)).unwrap();next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:true}if id==stream));
        let jpeg=video_codec::encode(&crate::video_quality::synthetic_moving(320,180,0),40).unwrap();
        atx.binary(&wire::client_frame_for(fmt.profile,stream,0,&jpeg).unwrap()).unwrap();
        loop{match brx.next().unwrap(){MediaIncoming::Binary(data)=>{assert_eq!(wire::frame(&data).unwrap().jpeg,jpeg);break},
            MediaIncoming::Text(data)=>if let Control::Ping(n)=wire::control_for(3,&data).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap();},_=>panic!("viewer closed")}}
        btx.text(&wire::desktop_request(stream)).unwrap();let mut q=None;
        next_control_for(3,&mut atx,&mut arx,|c|match c{Control::DesktopRequest(r)=>{assert_eq!((r.requester,&r.name),(b.user.id,&b.user.username));q=Some(r);true},_=>false});
        let q=q.unwrap();next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::DesktopPending{stream:id,id:r}if id==stream&&r==q.id));
        // Test account explicitly accepts, then separate local-arm wire step.
        // No actual SendInput, hardware, or desktop is touched by this test.
        atx.text(&wire::desktop_answer(&q,true)).unwrap();let mut g=None;
        next_control_for(3,&mut atx,&mut arx,|c|match c{Control::DesktopGranted(grant)=>{assert_eq!((grant.request,grant.owner,grant.controller),(q.id,a.user.id,b.user.id));g=Some(grant);true},_=>false});
        let g=g.unwrap();next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::DesktopGranted(x)if x==g));
        btx.text(&wire::desktop_input(g,0,DesktopEvent::Click(100,200,false))).unwrap(); // pre-arm, suppressed
        btx.text(&wire::watch(stream,true)).unwrap();next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:true}if id==stream));
        atx.text(&wire::desktop_arm(g)).unwrap();
        next_control_for(3,&mut atx,&mut arx,|c|match c{Control::DesktopInput(_)=>panic!("pre-arm input forwarded"),Control::DesktopArmed{id,..}=>id==g.id,_=>false});
        next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::DesktopArmed{id,..}if id==g.id));
        for (seq,event) in [(1,DesktopEvent::Click(12345,54321,false)),(2,DesktopEvent::Scroll(12345,54321,-2)),(3,DesktopEvent::Text('Я')),(4,DesktopEvent::Key(wire::Nav::ArrowLeft))]{
            btx.text(&wire::desktop_input(g,seq,event)).unwrap();
            next_control_for(3,&mut atx,&mut arx,|c|matches!(c,Control::DesktopInput(p)if p.stream==stream&&p.grant==g.id&&p.controller==b.user.id&&p.seq==seq&&p.event==event));
        }
        atx.text(&wire::desktop_revoke(g)).unwrap();
        next_control_for(3,&mut atx,&mut arx,|c|matches!(c,Control::DesktopRevoked{id,..}if id==g.id));
        next_control_for(3,&mut btx,&mut brx,|c|matches!(c,Control::DesktopRevoked{id,..}if id==g.id));
        btx.text(&wire::desktop_input(g,5,DesktopEvent::Text('x'))).unwrap();
        atx.text(&wire::stop(stream)).unwrap();
        next_control_for(3,&mut atx,&mut arx,|c|match c{Control::DesktopInput(_)=>panic!("revoked input forwarded"),Control::Stopped(id)=>id==stream,_=>false});
        atx.shutdown();btx.shutdown();let _=a.logout(false);let _=b.logout(false);
    }
    #[test]
    #[ignore="requires trusted isolated v2 media server with two fixture accounts"]
    fn isolated_winhttp_media_v2_moving_hd_and_legacy_visibility_roundtrip(){
        use crate::{video_capture::Profile,video_quality::{Adaptive,synthetic_moving}};
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        let key=ChannelKey{community:var("TAKT_VOICE_TEST_COMMUNITY").parse().unwrap(),channel:var("TAKT_VOICE_TEST_CHANNEL").parse().unwrap()};
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        let at=a.media_ticket_v2(key).unwrap();let bt=b.media_ticket_v2(key).unwrap();
        assert_eq!((at.version,bt.version),(2,2));
        let(mut atx,mut arx)=accounts::media_connect(at).unwrap();
        next_control_for(2,&mut atx,&mut arx,|c|matches!(c,Control::Ready{key:k,self_id,version:2,..}if k==key&&self_id==a.user.id));
        let(mut btx,mut brx)=accounts::media_connect(bt).unwrap();
        next_control_for(2,&mut btx,&mut brx,|c|matches!(c,Control::Ready{key:k,self_id,version:2,..}if k==key&&self_id==b.user.id));
        let plan=Profile::High.plan(2,false);
        let fmt=Format{kind:Kind::Screen,width:plan.width,height:plan.height,fps:plan.fps,control:true,profile:plan.wire,desktop:false};
        atx.text(&wire::start_for(2,fmt)).unwrap();let mut stream=0;
        next_control_for(2,&mut atx,&mut arx,|c|match c{Control::Started{stream:id,format}=>{
            assert_eq!((format.width,format.height,format.fps,format.profile),(1280,720,8,WireProfile::Screen));stream=id;true},_=>false});
        next_control_for(2,&mut btx,&mut brx,|c|matches!(c,Control::Roster(r)if r.streams.iter().any(|s|s.id==stream&&s.profile==WireProfile::Screen)));
        btx.text(&wire::watch(stream,true)).unwrap();
        next_control_for(2,&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:true}if id==stream));
        let begin=Instant::now();let mut seq=0u32;let mut adaptive=Adaptive::new(plan);let mut bytes=0usize;let mut n=0u32;
        while begin.elapsed()<Duration::from_secs(5){
            let tick=Instant::now();let frame=synthetic_moving(plan.width,plan.height,n);n+=1;
            let Some(coded)=adaptive.encode(&frame)else{thread::sleep(adaptive.period());continue};
            atx.binary(&wire::client_frame_for(fmt.profile,stream,seq,&coded.jpeg).unwrap()).unwrap();
            loop{match brx.next().unwrap(){
                MediaIncoming::Binary(data)=>{let f=wire::frame(&data).unwrap();assert_eq!((f.owner,f.stream,f.seq),(a.user.id,stream,seq));
                    assert_eq!(f.jpeg,coded.jpeg);assert!(video_codec::decode(f.jpeg,(1280,720)).is_some());break}
                MediaIncoming::Text(data)=>if let Control::Ping(i)=wire::control_for(2,&data).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{i}}}"#)).unwrap();},
                _=>panic!("v2 viewer closed"),
            }}
            seq+=1;bytes+=coded.jpeg.len();
            thread::sleep(adaptive.delay(coded.jpeg.len()).saturating_sub(tick.elapsed()));
        }
        let secs=begin.elapsed().as_secs_f64();println!("Native WSS 720p moving fixture: {seq} frames, {:.2} fps, {:.1} kbps, {secs:.2}s",f64::from(seq)/secs,bytes as f64*8.0/secs/1000.0);
        assert!(seq>=8);
        btx.shutdown();drop(btx);drop(brx);
        next_control_for(2,&mut atx,&mut arx,|c|matches!(c,Control::Roster(r)if !r.people.iter().any(|p|p.id==b.user.id)));
        let(mut btx,mut brx)=accounts::media_connect(b.media_ticket_v1(key).unwrap()).unwrap();
        next_control_for(1,&mut btx,&mut brx,|c|match c{Control::Ready{roster,..}=>{assert!(roster.streams.is_empty());true},_=>false});
        atx.text(&wire::stop(stream)).unwrap();next_control_for(2,&mut atx,&mut arx,|c|matches!(c,Control::Stopped(id)if id==stream));
        let f=Format{kind:Kind::Screen,width:640,height:360,fps:5,control:true,profile:WireProfile::Legacy,desktop:false};
        atx.text(&wire::start_for(2,f)).unwrap();let mut shared_stream=0;
        next_control_for(2,&mut atx,&mut arx,|c|match c{Control::Started{stream:id,format}=>{assert_eq!(format.profile,WireProfile::Legacy);shared_stream=id;true},_=>false});
        next_control_for(1,&mut btx,&mut brx,|c|matches!(c,Control::Roster(r)if r.streams.iter().any(|s|s.id==shared_stream&&s.profile==WireProfile::Legacy)));
        btx.text(&wire::watch(shared_stream,true)).unwrap();
        next_control_for(1,&mut btx,&mut brx,|c|matches!(c,Control::Watching{stream:id,enabled:true}if id==shared_stream));
        let jpeg=video_codec::encode(&synthetic_moving(640,360,1),40).unwrap();
        atx.binary(&wire::client_frame_for(WireProfile::Legacy,shared_stream,0,&jpeg).unwrap()).unwrap();
        loop{match brx.next().unwrap(){
            MediaIncoming::Binary(data)=>{let f=wire::frame(&data).unwrap();assert_eq!(f.stream,shared_stream);assert_eq!(f.jpeg,jpeg);break}
            MediaIncoming::Text(data)=>if let Control::Ping(i)=wire::control_for(1,&data).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{i}}}"#)).unwrap();},
            _=>panic!("legacy viewer closed"),
        }}
        atx.shutdown();btx.shutdown();let _=a.logout(false);let _=b.logout(false);
    }

}

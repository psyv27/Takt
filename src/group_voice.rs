//! Account group voice. The UI owns a cancellable call, not an account
//! credential; one media writer and one receive worker share a WinHTTP socket.
//! Audio workers are bounded and never capture until a user click is accepted
//! by the authoritative roster. Legacy private rooms remain independent.
use crate::{
    accounts::{self,ChannelKey,Error,VoiceIncoming,VoiceTicket,VoiceSender},
    audio::{self,AudioRoute,VoiceSpeaker}, voice_protocol::{self,Codec,Control,Mixer,Participant,MAX_AUDIO_AGE},
};
use std::{
    collections::{BTreeMap,VecDeque},
    sync::{Arc,Condvar,Mutex,atomic::{AtomicBool,Ordering::SeqCst},mpsc::{self,Receiver,SyncSender}},
    thread,time::{Duration,Instant},
};

const FRAME:Duration=Duration::from_millis(40);
const VOICE_TIMEOUT:Duration=Duration::from_secs(20);
const READY_TIMEOUT:Duration=Duration::from_secs(8);
const MIC_TIMEOUT:Duration=Duration::from_secs(5);

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ParticipantView {
    pub member:Participant, pub local_muted:bool,pub volume:u16,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Snapshot {
    pub active:bool,pub ready:bool,pub desired:bool,pub server_mic:bool,pub mic_pending:bool,
    pub self_id:u64,pub participants:Vec<ParticipantView>,pub deaf:bool,pub status:&'static str,
    pub codec:Codec,pub input_hz:Option<u32>,pub output_hz:Option<u32>,pub jitter_ms:u32,
}
struct State {
    self_id:u64,self_stream:Option<u32>,key:ChannelKey,roster:Vec<Participant>,
    desired:bool,server_mic:bool,inflight:Option<(bool,Instant)>,epoch:u64,
    route:AudioRoute,output_epoch:u64,mixer:Mixer,codec:Codec,input_hz:Option<u32>,output_hz:Option<u32>,last_ping:Instant,ready_started:Instant,pongs:VecDeque<u32>,status:&'static str,
}
impl State {
    #[cfg(test)] fn new(key:ChannelKey,self_id:u64)->Self{Self::new_version(key,self_id,Codec::Narrow)}
    fn new_version(key:ChannelKey,self_id:u64,codec:Codec)->Self{
        Self{self_id,self_stream:None,key,roster:Vec::new(),desired:false,server_mic:false,
            inflight:None,epoch:0,route:AudioRoute::default(),output_epoch:0,mixer:Mixer::new(codec),codec,input_hz:None,output_hz:None,last_ping:Instant::now(),ready_started:Instant::now(),
            pongs:VecDeque::with_capacity(4),status:"Подключение к голосовому каналу…"}
    }
    fn set_route(&mut self,route:AudioRoute){
        if self.route.input!=route.input{
            self.mute_now();
            self.status="Микрофон изменён. Включите его вручную.";
        }
        if self.route.output!=route.output{
            self.output_epoch=self.output_epoch.wrapping_add(1);self.output_hz=None;
            self.mixer.clear();
        }
        self.route=route;
    }
    fn ready(&self)->bool{self.self_stream.is_some()}
    fn allowed(&self)->bool{self.ready()&&self.desired&&self.server_mic&&self.inflight.is_none()}
    fn mute_now(&mut self){self.desired=false;self.input_hz=None;self.epoch=self.epoch.wrapping_add(1);}
    fn want_mic(&mut self)->bool {
        if self.desired {self.mute_now();return true}
        // If a previous enable is still in flight, mute locally now and wait
        // for its ack followed by the disabled ack before any new enable.
        if !self.ready()||self.server_mic||self.inflight.is_some(){return false}
        self.desired=true; self.epoch=self.epoch.wrapping_add(1); self.status=self.codec.ready_status(); true
    }
    fn mic_command(&mut self)->Option<bool>{
        if !self.ready()||self.inflight.is_some()||self.desired==self.server_mic{return None}
        self.inflight=Some((self.desired,Instant::now()));
        Some(self.desired)
    }
    fn accept_roster(&mut self,roster:Vec<Participant>)->Result<(),Error>{
        let Some(self_stream)=self.self_stream else{return Err(Error::Protocol)};
        let me=roster.iter().find(|p|p.user_id==self.self_id&&p.stream_id==self_stream).ok_or(Error::Protocol)?;
        let changed=me.mic!=self.server_mic;
        if changed && me.mic && !self.inflight.is_some_and(|(want,_)|want) {
            // The server may not enable a local device without our own
            // outstanding explicit command.
            return Err(Error::Protocol)
        }
        if changed && !me.mic && !self.inflight.is_some_and(|(want,_)|!want) {
            // A policy/server-forced mute cannot auto-unmute.
            self.mute_now();
        }
        self.server_mic=me.mic;
        if self.inflight.is_some_and(|(want,_)|want==me.mic) {self.inflight=None;}
        self.mixer.roster(&roster,self.self_id);
        self.roster=roster;
        Ok(())
    }
    fn receive(&mut self,message:Control)->Result<(),Error>{
        match message {
            Control::Ready{key,self_id,self_stream,participants,codec}=>{
                if self.ready()||key!=self.key||self_id!=self.self_id||codec!=self.codec{return Err(Error::Protocol)}
                self.self_stream=Some(self_stream);self.last_ping=Instant::now();
                self.accept_roster(participants)?;
                self.status=self.codec.ready_status();
            }
            Control::Roster(roster)=>self.accept_roster(roster)?,
            Control::Ping(n)=>{
                if !self.ready()||self.pongs.len()>=4{return Err(Error::Protocol)}
                self.last_ping=Instant::now();self.pongs.push_back(n);
            }
        }
        Ok(())
    }
    fn snapshot(&self,active:bool)->Snapshot{
        let participants=self.roster.iter().map(|m|{
            let (local_muted,volume)=self.mixer.local(m.user_id).unwrap_or((false,100));
            ParticipantView{member:m.clone(),local_muted,volume}
        }).collect();
        Snapshot{active,ready:self.ready(),desired:self.desired,server_mic:self.server_mic,
            mic_pending:self.inflight.is_some()||self.desired!=self.server_mic,
            self_id:self.self_id,participants,deaf:self.mixer.deaf(),status:self.status,codec:self.codec,input_hz:self.input_hz,output_hz:self.output_hz,jitter_ms:self.mixer.jitter_ms()}
    }
}
struct Shared {
    alive:AtomicBool,state:Mutex<State>,changed:Condvar,
}
impl Shared {
    fn running(&self)->bool{self.alive.load(SeqCst)}
    fn stop(&self,status:&'static str) {
        if self.alive.swap(false,SeqCst) {
            let mut s=self.state.lock().unwrap();s.mute_now();s.server_mic=false;s.output_hz=None;s.mixer.clear();s.status=status;
        }
        self.changed.notify_all();
    }
    fn can_capture(&self,epoch:u64)->bool{
        if !self.running(){return false}
        let state=self.state.lock().unwrap();
        self.running()&&state.epoch==epoch&&state.allowed()
    }
}
pub struct Call {shared:Arc<Shared>}
impl Call {
    pub fn start(ticket:VoiceTicket,route:AudioRoute,levels:&BTreeMap<u64,(bool,u16)>)->Result<Self,Error>{
        let mut state=State::new_version(ticket.key,ticket.self_id,Codec::from_version(ticket.version));state.route=route;state.mixer.apply_levels(levels);
        let shared=Arc::new(Shared{alive:AtomicBool::new(true),state:Mutex::new(state),changed:Condvar::new()});
        let worker=shared.clone();
        thread::Builder::new().name("takt-group-voice".into()).spawn(move||run(ticket,worker)).map_err(|_|Error::Transport)?;
        Ok(Self{shared})
    }
    pub fn snapshot(&self)->Snapshot{self.shared.state.lock().unwrap().snapshot(self.shared.running())}
    pub fn toggle_mic(&self)->bool {
        if !self.shared.running(){return false}
        let ok=self.shared.state.lock().unwrap().want_mic();
        self.shared.changed.notify_all();ok
    }
    pub fn toggle_deaf(&self){
        let mut state=self.shared.state.lock().unwrap();
        let next=!state.mixer.deaf();state.mixer.set_deaf(next);if next{state.output_hz=None;}
        self.shared.changed.notify_all();
    }
    pub fn user_mute(&self,id:u64)->Option<(bool,u16)>{self.shared.state.lock().unwrap().mixer.mute(id)}
    pub fn user_volume(&self,id:u64,gain:u16)->Option<(bool,u16)>{self.shared.state.lock().unwrap().mixer.set_volume(id,gain)}
    pub fn set_route(&self,route:AudioRoute){
        self.shared.state.lock().unwrap().set_route(route);self.shared.changed.notify_all();
    }
}
impl Drop for Call {
    fn drop(&mut self){self.shared.stop("Вы вышли из голосового канала.")}
}
#[cfg(test)]
pub struct CallProbe(Arc<Shared>);
#[cfg(test)]
impl CallProbe {
    pub fn snapshot(&self)->Snapshot {self.0.state.lock().unwrap().snapshot(self.0.running())}
    pub fn revoke(&self){self.0.stop(Error::Session.message());}
}
#[cfg(test)]
impl Call {
    // A real Call handle and state, but no network, threads, or audio devices.
    // The probe establishes that UI navigation preserves/drops this exact call.
    pub fn fixture(key:ChannelKey,self_id:u64)->(Self,CallProbe){
        Self::fixture_members(key,self_id,vec![Participant{user_id:self_id,stream_id:9,username:"alice".into(),mic:false}])
    }
    pub fn fixture_members(key:ChannelKey,self_id:u64,participants:Vec<Participant>)->(Self,CallProbe){
        let mut state=State::new(key,self_id);
        state.receive(Control::Ready{key,self_id,self_stream:9,participants,codec:Codec::Narrow}).unwrap();
        let shared=Arc::new(Shared{alive:AtomicBool::new(true),state:Mutex::new(state),changed:Condvar::new()});
        (Self{shared:shared.clone()},CallProbe(shared))
    }
}
type Captured=(u64,Instant,Vec<u8>);

fn capture_worker(shared:Arc<Shared>,out:SyncSender<Captured>){
    while shared.running(){
        let mut state=shared.state.lock().unwrap();
        while shared.running()&&!state.allowed(){ state=shared.changed.wait(state).unwrap(); }
        if !shared.running(){break}
        let epoch=state.epoch;let choice=state.route.input.clone();let codec=state.codec;drop(state);
        let result=audio::capture_voice_on(choice.as_deref(),codec.rate(),||shared.can_capture(epoch),|rate|{
            let mut s=shared.state.lock().unwrap();
            if s.epoch==epoch&&s.allowed(){s.input_hz=Some(rate);}
        },|pcm|{
            if shared.can_capture(epoch){
                if let Some(encoded)=voice_protocol::encode_samples(codec,&pcm){let _=out.try_send((epoch,Instant::now(),encoded));}
            }
        });
        if result.is_err() {
            let mut s=shared.state.lock().unwrap();
            if s.epoch==epoch {
                s.mute_now();s.status="Микрофон недоступен. Проверьте настройки звука и включите его вручную.";
            }
            shared.changed.notify_all();
        }
    }
}
fn playback_worker(shared:Arc<Shared>){
    let mut speaker:Option<VoiceSpeaker>=None;
    let mut last_sound=Instant::now();let mut checked=Instant::now();
    let mut retry_at=Instant::now();let mut generation=0;let mut next_tick=Instant::now();
    while shared.running(){
        let start=Instant::now();
        let (deaf,pcm,epoch,choice,codec)={
            let mut s=shared.state.lock().unwrap();
            (s.mixer.deaf(),s.mixer.mix(),s.output_epoch,s.route.output.clone(),s.codec)
        };
        if generation!=epoch{
            speaker=None;generation=epoch;retry_at=start;checked=start;
        }
        if deaf{speaker=None;}
        if checked.elapsed()>=Duration::from_secs(1){
            checked=start;
            if speaker.as_ref().is_some_and(|s|!s.available()){speaker=None;retry_at=start;}
        }
        if let Some(pcm)=pcm {
            if shared.running()&&start>=retry_at {
                if speaker.is_none(){
                    speaker=VoiceSpeaker::open_on(choice.as_deref(),codec.rate()).ok();
                    if speaker.is_none()&&choice.is_some(){
                        speaker=VoiceSpeaker::open_on(None,codec.rate()).ok();
                        if speaker.is_some(){shared.state.lock().unwrap().status="Вывод недоступен. Используется устройство Windows по умолчанию.";}
                    }
                }
                // Never deliver an old frame to a replacement route.
                let current={let s=shared.state.lock().unwrap();s.output_epoch==epoch&&!s.mixer.deaf()};
                if !current{speaker=None;}
                else if let Some(s)=speaker.as_mut(){
                    {let mut state=shared.state.lock().unwrap();if state.output_epoch==epoch{state.output_hz=Some(s.rate());}}
                    if s.play(&pcm).is_err(){speaker=None;}
                }
                if speaker.is_none()&&current{
                    retry_at=start+Duration::from_secs(2);
                    shared.state.lock().unwrap().status="Не удалось воспроизвести звук. Проверьте устройство вывода в настройках.";
                }
            }
            last_sound=start;
        }else if start.duration_since(last_sound)>=Duration::from_secs(1){speaker=None;}
        if speaker.is_none(){let mut s=shared.state.lock().unwrap();if s.output_epoch==epoch{s.output_hz=None;}}
        // Stable frame clock avoids accumulating render/mix scheduling drift;
        // don't burst catch-up after a stalled driver.
        next_tick+=FRAME;let now=Instant::now();
        if now>next_tick+FRAME{next_tick=now;}
        let remaining=next_tick.saturating_duration_since(now);
        if remaining>Duration::ZERO{thread::sleep(remaining)}
    }
}
fn writer(mut socket:VoiceSender,shared:Arc<Shared>,captured:Receiver<Captured>){
    let mut seq=Some(0u32);
    let result=(||->Result<(),Error>{
        while shared.running(){
            let (pongs,mic,expired)={
                let mut s=shared.state.lock().unwrap();
                let expired=(!s.ready()&&s.ready_started.elapsed()>READY_TIMEOUT)||
                    (s.ready()&&s.last_ping.elapsed()>VOICE_TIMEOUT)||
                    s.inflight.is_some_and(|(_,at)|at.elapsed()>MIC_TIMEOUT);
                let pongs=s.pongs.drain(..).collect::<Vec<_>>();
                (pongs,s.mic_command(),expired)
            };
            if expired {return Err(Error::Transport)}
            for n in pongs {socket.text(&format!("{{\"type\":\"pong\",\"n\":{n}}}"))?;}
            if let Some(want)=mic {
                socket.text(if want {r#"{"type":"mic","enabled":true}"#}else{r#"{"type":"mic","enabled":false}"#})?;
            }
            if let Ok((epoch,at,audio))=captured.recv_timeout(Duration::from_millis(20)){
                // Before sending a block, service any just-arrived controls.
                let can_send={
                    let s=shared.state.lock().unwrap();
                    shared.running()&&s.epoch==epoch&&s.allowed()&&s.pongs.is_empty()&&at.elapsed()<=MAX_AUDIO_AGE
                };
                if can_send{
                    let current=seq.ok_or(Error::Protocol)?;
                    let codec=shared.state.lock().unwrap().codec;
                    socket.binary(&voice_protocol::client_frame_for(codec,current,&audio)?)?;
                    seq=current.checked_add(1);
                }
            }
        }
        Ok(())
    })();
    if let Err(e)=result {shared.stop(e.message());}
    socket.shutdown();
}
fn run(ticket:VoiceTicket,shared:Arc<Shared>){
    if !shared.running(){return}
    let (send,mut recv)=match accounts::voice_connect(ticket) {
        Ok(pair)=>pair,Err(e)=>{shared.stop(e.message());return}
    };
    if !shared.running(){drop(send);return}
    shared.state.lock().unwrap().ready_started=Instant::now();
    let (audio_tx,audio_rx)=mpsc::sync_channel(2);
    let st=shared.clone();
    let writer=thread::Builder::new().name("takt-voice-send".into()).spawn(move||writer(send,st,audio_rx));
    let Ok(writer)=writer else{shared.stop("Не удалось запустить голос.");return};
    let st=shared.clone();
    let capture=thread::Builder::new().name("takt-voice-capture".into()).spawn(move||capture_worker(st,audio_tx));
    let st=shared.clone();
    let playback=thread::Builder::new().name("takt-voice-play".into()).spawn(move||playback_worker(st));
    if capture.is_err()||playback.is_err(){shared.stop("Не удалось запустить обработку звука.");}
    while shared.running(){
        // A blocking receive is isolated from the UI and the send side.
        let next=recv.next();
        if !shared.running(){break}
        let result=match next{
            Ok(VoiceIncoming::Text(bytes))=>voice_protocol::control(&bytes).and_then(|c|shared.state.lock().unwrap().receive(c)),
            Ok(VoiceIncoming::Binary(bytes))=>{
                let mut s=shared.state.lock().unwrap();
                if !s.ready(){Err(Error::Protocol)}else{voice_protocol::remote_frame_for(s.codec,&bytes).map(|f|s.mixer.push(f))}
            },
            Ok(VoiceIncoming::Close(reason))=>{shared.stop(reason);break},
            Err(e)=>Err(e),
        };
        if let Err(e)=result{shared.stop(e.message());break}
        shared.changed.notify_all();
    }
    shared.stop("Голосовое соединение закрыто.");
    drop(recv);
    let _=writer.join();
    if let Ok(capture)=capture{let _=capture.join();}
    if let Ok(playback)=playback{let _=playback.join();}
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state()->State{State::new(ChannelKey{community:4,channel:5},1)}
    fn me(mic:bool)->Vec<Participant>{vec![Participant{user_id:1,stream_id:8,username:"alice".into(),mic}]}
    fn connect(s:&mut State){s.receive(Control::Ready{key:s.key,self_id:1,self_stream:8,participants:me(false),codec:Codec::Narrow}).unwrap()}
    #[test]
    fn changing_input_revokes_pending_or_active_capture_epoch_and_requires_click(){
        let mut s=State::new(ChannelKey{community:1,channel:2},1);
        s.receive(Control::Ready{key:s.key,self_id:1,self_stream:9,participants:vec![Participant{user_id:1,stream_id:9,username:"alice".into(),mic:false}],codec:Codec::Narrow}).unwrap();
        assert!(s.want_mic());assert_eq!(s.mic_command(),Some(true));
        let old=s.epoch;
        s.set_route(AudioRoute{input:Some("headset".into()),output:None});
        assert_ne!(s.epoch,old);assert!(!s.desired&&!s.allowed());
        s.accept_roster(vec![Participant{user_id:1,stream_id:9,username:"alice".into(),mic:true}]).unwrap();
        assert!(!s.allowed());assert_eq!(s.mic_command(),Some(false));
        s.accept_roster(vec![Participant{user_id:1,stream_id:9,username:"alice".into(),mic:false}]).unwrap();
        assert!(!s.allowed());assert!(s.want_mic());
        let mic_epoch=s.epoch;
        s.set_route(AudioRoute{input:Some("headset".into()),output:Some("speakers".into())});
        assert_eq!(s.epoch,mic_epoch);assert!(s.desired);assert_eq!(s.output_epoch,1);
    }
    #[test]fn explicit_unmute_requires_ack_and_cancel_is_immediate(){
        let mut s=state();assert!(!s.want_mic());connect(&mut s);
        assert!(!s.allowed());assert!(s.want_mic());assert!(!s.allowed());assert_eq!(s.mic_command(),Some(true));
        assert!(!s.allowed());s.accept_roster(me(false)).unwrap();assert!(!s.allowed());
        s.accept_roster(me(true)).unwrap();assert!(s.allowed());
        assert!(s.want_mic());assert!(!s.allowed());assert!(!s.want_mic());
        assert_eq!(s.mic_command(),Some(false));s.accept_roster(me(false)).unwrap();
        assert!(s.want_mic());assert!(!s.allowed());
    }
    #[test]fn cancel_pending_enable_cannot_resurrect_with_stale_ack(){
        let mut s=state();connect(&mut s);assert!(s.want_mic());assert_eq!(s.mic_command(),Some(true));
        assert!(s.want_mic());assert!(!s.allowed());assert!(!s.want_mic());
        assert_eq!(s.mic_command(),None);s.accept_roster(me(true)).unwrap();assert!(!s.allowed());
        assert_eq!(s.mic_command(),Some(false));s.accept_roster(me(false)).unwrap();
        assert!(!s.allowed());assert!(s.want_mic());assert_eq!(s.mic_command(),Some(true));assert!(!s.allowed());
    }
    #[test]fn forged_enable_and_wrong_session_are_rejected(){
        let mut s=state();connect(&mut s);assert!(s.accept_roster(me(true)).is_err());
        assert!(s.accept_roster(vec![]).is_err());
        let mut wrong=state();
        assert!(wrong.receive(Control::Ready{key:ChannelKey{community:9,channel:5},self_id:1,self_stream:8,participants:me(false),codec:Codec::Narrow}).is_err());
    }
}

#[cfg(test)]
mod external_wire_test {
    use super::*;
    use crate::accounts::{Origin,Secret,Session,VoiceReceiver};
    fn var(name:&str)->String{std::env::var(name).expect("set the isolated voice test fixture environment")}
    fn next_control(tx:&mut VoiceSender,rx:&mut VoiceReceiver,mut accept:impl FnMut(Control)->bool){
        for _ in 0..24{
            match rx.next().unwrap(){
                VoiceIncoming::Text(bytes)=>match voice_protocol::control(&bytes).unwrap(){
                    Control::Ping(n)=>tx.text(&format!("{{\"type\":\"pong\",\"n\":{n}}}")).unwrap(),
                    other=>if accept(other){return},
                },
                VoiceIncoming::Binary(_)=>{},
                VoiceIncoming::Close(_)=>panic!("fixture voice session closed before acknowledgement"),
            }
        }
        panic!("fixture voice acknowledgement not received")
    }
    /// Requires a *trusted HTTPS isolated test service* and two fixture accounts
    /// already in the same voice channel. Synthetic bytes only; no mic/speaker.
    #[test]
    #[ignore="requires an isolated trusted account/voice server, fixture accounts and community/channel IDs"]
    fn isolated_winhttp_voice_ticket_and_synthetic_wire_roundtrip(){
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        let key=ChannelKey{community:var("TAKT_VOICE_TEST_COMMUNITY").parse().unwrap(),channel:var("TAKT_VOICE_TEST_CHANNEL").parse().unwrap()};
        let http_before=crate::performance::ACCOUNT_PAYLOAD.totals();
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        assert_ne!(a.user.id,b.user.id);
        let http_after=crate::performance::ACCOUNT_PAYLOAD.totals();
        assert!(http_after.up>http_before.up&&http_after.down>http_before.down);
        println!("Native account HTTP bodies counted: up {} B, down {} B (headers/TLS excluded)",http_after.up-http_before.up,http_after.down-http_before.down);
        let (mut atx,mut arx)=accounts::voice_connect(a.voice_ticket_v1(key).unwrap()).unwrap();
        let mut stream=0;
        next_control(&mut atx,&mut arx,|c|match c{
            Control::Ready{key:k,self_id,self_stream,participants,codec:Codec::Narrow}=>{assert_eq!(k,key);assert_eq!(self_id,a.user.id);
                assert!(participants.iter().any(|m|m.user_id==self_id&&!m.mic));stream=self_stream;true},
            _=>false,
        });
        let (mut btx,mut brx)=accounts::voice_connect(b.voice_ticket_v1(key).unwrap()).unwrap();
        next_control(&mut btx,&mut brx,|c|match c{
            Control::Ready{key:k,self_id,participants,..}=>{assert_eq!(k,key);assert_eq!(self_id,b.user.id);
                assert!(participants.iter().any(|m|m.user_id==self_id&&!m.mic));true},
            _=>false,
        });
        atx.text(r#"{"type":"mic","enabled":true}"#).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Roster(roster) if roster.iter().any(|m|m.user_id==a.user.id&&m.mic)));
        let data=voice_protocol::encode_pcm(&[1234;audio::SAMPLES]);
        let wire_before=crate::performance::ACCOUNT_PAYLOAD.totals();
        atx.binary(&voice_protocol::client_frame(0,data)).unwrap();
        let mut received=false;
        for _ in 0..24{
            match brx.next().unwrap(){
                VoiceIncoming::Binary(bytes)=>{let f=voice_protocol::remote_frame(&bytes).unwrap();
                    assert_eq!((f.user_id,f.stream_id,f.seq),(a.user.id,stream,0));assert_eq!(f.audio,data);received=true;break},
                VoiceIncoming::Text(bytes)=>if let Control::Ping(n)=voice_protocol::control(&bytes).unwrap(){
                    btx.text(&format!("{{\"type\":\"pong\",\"n\":{n}}}")).unwrap();
                },
                VoiceIncoming::Close(_)=>panic!("fixture receiver closed"),
            }
        }
        assert!(received);
        let wire_after=crate::performance::ACCOUNT_PAYLOAD.totals();
        assert!(wire_after.up-wire_before.up>=325&&wire_after.down-wire_before.down>=337);
        println!("Native voice WSS payload counted: up {} B, down {} B",wire_after.up-wire_before.up,wire_after.down-wire_before.down);
        atx.text(r#"{"type":"mic","enabled":false}"#).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Roster(roster) if roster.iter().any(|m|m.user_id==a.user.id&&!m.mic)));
        atx.shutdown();btx.shutdown();
        let _=a.logout(false);let _=b.logout(false);
    }
    #[test]
    #[ignore="requires isolated trusted v2 voice server and two fixture accounts"]
    fn isolated_winhttp_voice_v2_mixed_wideband_roundtrip(){
        let origin=Origin::parse(&var("TAKT_VOICE_TEST_ORIGIN")).unwrap();
        let key=ChannelKey{community:var("TAKT_VOICE_TEST_COMMUNITY").parse().unwrap(),channel:var("TAKT_VOICE_TEST_CHANNEL").parse().unwrap()};
        let a=Session::login(origin.clone(),&var("TAKT_VOICE_TEST_USER_A"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_A")),false).unwrap();
        let b=Session::login(origin,&var("TAKT_VOICE_TEST_USER_B"),&Secret(var("TAKT_VOICE_TEST_PASSWORD_B")),false).unwrap();
        let at=a.voice_ticket(key).unwrap();assert_eq!(at.version,2);
        let bt=b.voice_ticket(key).unwrap();assert_eq!(bt.version,2);
        let(mut atx,mut arx)=accounts::voice_connect(at).unwrap();let mut stream=0;
        next_control(&mut atx,&mut arx,|c|match c{Control::Ready{codec:Codec::Wide,self_stream,..}=>{stream=self_stream;true},_=>false});
        let(mut btx,mut brx)=accounts::voice_connect(bt).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Ready{codec:Codec::Wide,..}));
        atx.text(r#"{"type":"mic","enabled":true}"#).unwrap();
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Roster(r)if r.iter().any(|m|m.user_id==a.user.id&&m.mic)));
        let samples=crate::audio_resample::sine(16000,6000.0,125);
        // Exact same-version wire round trip, one 40-ms packet every 40 ms.
        let mut received=Vec::new();
        let begin=Instant::now();
        for(seq,pcm) in samples.chunks_exact(640).enumerate(){
            let encoded=voice_protocol::encode_samples(Codec::Wide,pcm).unwrap();
            atx.binary(&voice_protocol::client_frame_for(Codec::Wide,seq as u32,&encoded).unwrap()).unwrap();
            loop{match brx.next().unwrap(){
                VoiceIncoming::Binary(bytes)=>{let f=voice_protocol::remote_frame_for(Codec::Wide,&bytes).unwrap();assert_eq!((f.user_id,f.stream_id,f.seq),(a.user.id,stream,seq as u32));assert_eq!(f.audio,encoded);received.extend(f.audio);break}
                VoiceIncoming::Text(bytes)=>if let Control::Ping(n)=voice_protocol::control(&bytes).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap();},
                _=>panic!("wide receiver closed"),
            }}
            thread::sleep((begin+FRAME*(seq as u32+1)).saturating_duration_since(Instant::now()));
        }
        assert_eq!(received.len(),80_000);
        btx.shutdown();drop(btx);drop(brx);
        next_control(&mut atx,&mut arx,|c|matches!(c,Control::Roster(r)if !r.iter().any(|m|m.user_id==b.user.id)));
        let(mut btx,mut brx)=accounts::voice_connect(b.voice_ticket_v1(key).unwrap()).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Ready{codec:Codec::Narrow,..}));
        let encoded=voice_protocol::encode_samples(Codec::Wide,&samples[..640]).unwrap();
        atx.binary(&voice_protocol::client_frame_for(Codec::Wide,125,&encoded).unwrap()).unwrap();
        loop{match brx.next().unwrap(){
            VoiceIncoming::Binary(bytes)=>{let f=voice_protocol::remote_frame_for(Codec::Narrow,&bytes).unwrap();assert_eq!((f.user_id,f.stream_id,f.seq),(a.user.id,stream,125));assert_eq!(f.audio.len(),320);break}
            VoiceIncoming::Text(bytes)=>if let Control::Ping(n)=voice_protocol::control(&bytes).unwrap(){btx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap();},
            _=>panic!("legacy receiver closed"),
        }}
        btx.text(r#"{"type":"mic","enabled":true}"#).unwrap();
        next_control(&mut btx,&mut brx,|c|matches!(c,Control::Roster(r)if r.iter().any(|m|m.user_id==b.user.id&&m.mic)));
        let narrow=crate::audio_resample::sine(8000,1800.0,1);
        btx.binary(&voice_protocol::client_frame_for(Codec::Narrow,0,&voice_protocol::encode_samples(Codec::Narrow,&narrow).unwrap()).unwrap()).unwrap();
        loop{match arx.next().unwrap(){
            VoiceIncoming::Binary(bytes)=>{let f=voice_protocol::remote_frame_for(Codec::Wide,&bytes).unwrap();assert_eq!(f.user_id,b.user.id);assert_eq!(f.audio.len(),640);assert!(f.audio.iter().any(|&x|x!=0xff&&x!=0x7f));break}
            VoiceIncoming::Text(bytes)=>if let Control::Ping(n)=voice_protocol::control(&bytes).unwrap(){atx.text(&format!(r#"{{"type":"pong","n":{n}}}"#)).unwrap();},
            _=>panic!("wide receiver closed"),
        }}
        atx.shutdown();btx.shutdown();let _=a.logout(false);let _=b.logout(false);
    }

}

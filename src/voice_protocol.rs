//! Account voice v1/v2 wire format and a bounded, codec-only mixer. No device or
//! network is opened by this module, so its tests exercise synthetic samples.
use crate::{account_json::{self,Json}, accounts::{ChannelKey,Error}, audio::VoicePcm};
use std::{collections::{BTreeMap,VecDeque},time::{Duration,Instant}};

pub const MAX_PARTICIPANTS:usize=8;
#[cfg(test)] pub const AUDIO_BYTES:usize=320;
#[cfg(test)] const CLIENT_BYTES:usize=325;
#[cfg(test)] const SERVER_BYTES:usize=337;
#[cfg(test)] use crate::audio::{Pcm,SAMPLES};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum Codec{#[default] Narrow,Wide}
impl Codec{
    pub fn from_version(v:u8)->Self{if v==2{Self::Wide}else{Self::Narrow}}
    pub fn rate(self)->u32{if self==Self::Wide{16000}else{8000}}
    pub fn samples(self)->usize{(self.rate()*40/1000) as usize}
    pub fn ready_status(self)->&'static str{if self==Self::Wide{"Голос HD · 16 кГц"}else{"Голос · 8 кГц (совместимость)"}}
}
const MAX_ID:u64=(1u64<<53)-1;
const JITTER:usize=3;
pub const MAX_AUDIO_AGE:Duration=Duration::from_millis(120);

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Participant {
    pub user_id:u64, pub stream_id:u32, pub username:String, pub mic:bool,
}
pub enum Control {
    Ready{key:ChannelKey,self_id:u64,self_stream:u32,participants:Vec<Participant>,codec:Codec},
    Roster(Vec<Participant>), Ping(u32),
}
fn legal_id(id:u64)->bool { (1..=MAX_ID).contains(&id) }
fn id(data:&Json,name:&str)->Option<u64> { data.get(name)?.number().filter(|x|legal_id(*x)) }
fn number32(data:&Json,name:&str)->Option<u32> { u32::try_from(data.get(name)?.number()?).ok() }
fn stream(data:&Json,name:&str)->Option<u32> { number32(data,name).filter(|x|*x!=0) }
fn keys(data:&Json,count:usize)->bool {matches!(data,Json::Object(o) if o.len()==count)}
fn member(data:&Json)->Option<Participant> {
    if !keys(data,4){return None}
    let username=data.get("username")?.text()?;
    if !(3..=32).contains(&username.len()) || !username.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){return None}
    Some(Participant{user_id:id(data,"userId")?,stream_id:stream(data,"streamId")?,
        username:username.to_owned(),mic:data.get("mic")?.boolean()?})
}
fn participants(data:&Json)->Option<Vec<Participant>> {
    let raw=data.get("participants")?.array()?;
    if raw.is_empty() || raw.len()>MAX_PARTICIPANTS{return None}
    let roster=raw.iter().map(member).collect::<Option<Vec<_>>>()?;
    if roster.windows(2).any(|w|w[0].user_id>=w[1].user_id) ||
        roster.iter().enumerate().any(|(i,p)|roster[..i].iter().any(|q|q.stream_id==p.stream_id)) {return None;}
    Some(roster)
}
pub fn control(bytes:&[u8])->Result<Control,Error>{
    fn parse(bytes:&[u8])->Option<Control>{
        if bytes.len()>4096{return None}
        let data=account_json::parse(bytes)?;
        match data.get("type")?.text()? {
            "ready" if keys(&data,8)=>{
                let codec=match (data.get("version")?.number()?,data.get("codec")?.text()?){
                    (1,"pcmu8k40")=>Codec::Narrow,(2,"pcmu16k40")=>Codec::Wide,_=>return None,
                };
                let self_id=id(&data,"selfId")?;
                let self_stream=stream(&data,"selfStreamId")?;
                let roster=participants(&data)?;
                if !roster.iter().any(|m| m.user_id==self_id && m.stream_id==self_stream && !m.mic){return None;}
                Some(Control::Ready{key:ChannelKey{community:id(&data,"communityId")?,channel:id(&data,"channelId")?},
                    self_id,self_stream,participants:roster,codec})
            }
            "roster" if keys(&data,2)=>Some(Control::Roster(participants(&data)?)),
            "ping" if keys(&data,2)=>Some(Control::Ping(number32(&data,"n")?)),
            _=>None,
        }
    }
    parse(bytes).ok_or(Error::Protocol)
}
pub struct RemoteFrame {
    pub user_id:u64,pub stream_id:u32,pub seq:u32,pub audio:Vec<u8>,
}
pub fn remote_frame_for(codec:Codec,bytes:&[u8])->Result<RemoteFrame,Error>{
    if bytes.len()!=17+codec.samples()||bytes[0]!=2{return Err(Error::Protocol)}
    let user_id=u64::from_be_bytes(bytes[1..9].try_into().unwrap());
    let stream_id=u32::from_be_bytes(bytes[9..13].try_into().unwrap());
    if !legal_id(user_id)||stream_id==0{return Err(Error::Protocol)}
    Ok(RemoteFrame{user_id,stream_id,seq:u32::from_be_bytes(bytes[13..17].try_into().unwrap()),audio:bytes[17..].to_vec()})
}
pub fn client_frame_for(codec:Codec,seq:u32,audio:&[u8])->Result<Vec<u8>,Error>{
    if audio.len()!=codec.samples(){return Err(Error::Protocol)}
    let mut data=Vec::with_capacity(5+audio.len());data.push(1);data.extend_from_slice(&seq.to_be_bytes());data.extend_from_slice(audio);Ok(data)
}
#[cfg(test)] pub fn remote_frame(bytes:&[u8])->Result<RemoteFrame,Error>{remote_frame_for(Codec::Narrow,bytes)}
#[cfg(test)] pub fn client_frame(seq:u32,audio:[u8;AUDIO_BYTES])->[u8;CLIENT_BYTES]{
    client_frame_for(Codec::Narrow,seq,&audio).unwrap().try_into().unwrap()
}
fn encode(sample:i16)->u8 {
    let sign=if sample<0{0x80}else{0};
    let value=i32::from(sample).abs().min(32635)+132;
    let exponent=(24-value.leading_zeros()).min(7);
    let mantissa=(value>>(exponent+3))&15;
    !(sign|((exponent as u8)<<4)|(mantissa as u8))
}
fn decode(encoded:u8)->i16 {
    let u=!encoded;
    let magnitude=(((i32::from(u&15)<<3)+132)<<((u>>4)&7))-132;
    if u&0x80!=0 {(-magnitude) as i16} else {magnitude as i16}
}
pub fn encode_samples(codec:Codec,pcm:&[i16])->Option<Vec<u8>>{
    (pcm.len()==codec.samples()).then(||pcm.iter().copied().map(encode).collect())
}
fn decode_samples(codec:Codec,g711:&[u8])->Option<VoicePcm>{
    (g711.len()==codec.samples()).then(||g711.iter().copied().map(decode).collect())
}
#[cfg(test)] pub fn encode_pcm(pcm:&Pcm)->[u8;AUDIO_BYTES] {
    let mut frame=[0;AUDIO_BYTES]; for (n,&sample) in frame.iter_mut().zip(pcm){*n=encode(sample)} frame
}

struct Track {
    stream:u32, server_mic:bool, muted:bool, gain:u16,
    last_seq:Option<u32>, frames:VecDeque<(Instant,VoicePcm)>,
    last_arrival:Option<Instant>,jitter_ms:f32,primed:bool,
}
impl Track {
    fn new(member:&Participant)->Self {
        Self{stream:member.stream_id,server_mic:member.mic,muted:false,gain:100,last_seq:None,frames:VecDeque::with_capacity(JITTER),last_arrival:None,jitter_ms:0.0,primed:false}
    }
}
#[derive(Default)]
pub struct Mixer {
    tracks:BTreeMap<u64,Track>,
    // Stable account user IDs, not temporary socket stream IDs. Bound
    // retained settings to prevent arbitrary growth over long calls.
    levels:BTreeMap<u64,(bool,u16)>,
    deaf:bool,codec:Codec,
}
impl Mixer {
    pub fn new(codec:Codec)->Self{Self{codec,..Self::default()}}
    pub fn jitter_ms(&self)->u32{self.tracks.values().map(|t|(t.jitter_ms/5.0).round() as u32*5).max().unwrap_or(0)}
    pub fn roster(&mut self,members:&[Participant],self_id:u64){
        self.tracks.retain(|id,_|members.iter().any(|m|m.user_id==*id&&*id!=self_id));
        for member in members.iter().filter(|m|m.user_id!=self_id) {
            let level=self.levels.get(&member.user_id).copied();
            let track=self.tracks.entry(member.user_id).or_insert_with(||{
                let mut t=Track::new(member);
                if let Some((muted,gain))=level{t.muted=muted;t.gain=gain;}
                t
            });
            if track.stream!=member.stream_id {
                track.stream=member.stream_id;track.last_seq=None;track.frames.clear();track.last_arrival=None;track.jitter_ms=0.0;track.primed=false;
            }
            if track.server_mic!=member.mic{track.frames.clear();track.last_arrival=None;track.primed=false;}
            track.server_mic=member.mic;
        }
    }
    pub fn push(&mut self,frame:RemoteFrame){self.push_at(frame,Instant::now());}
    fn push_at(&mut self,frame:RemoteFrame,now:Instant){
        let Some(track)=self.tracks.get_mut(&frame.user_id)else{return};
        if track.stream!=frame.stream_id || !track.server_mic || track.last_seq.is_some_and(|last|frame.seq<=last){return}
        let Some(decoded)=decode_samples(self.codec,&frame.audio)else{return};
        if let (Some(previous),Some(at))=(track.last_seq,track.last_arrival){
            if frame.seq==previous.saturating_add(1)&&now.duration_since(at)<Duration::from_millis(160)&&now.duration_since(at)>Duration::from_millis(4){
                let variation=(now.duration_since(at).as_secs_f32()*1000.0-40.0).abs();
                track.jitter_ms=track.jitter_ms*0.875+variation*0.125;
            }
        }
        track.last_seq=Some(frame.seq);track.last_arrival=Some(now);
        if self.deaf||track.muted||track.gain==0{return}
        if track.frames.len()==JITTER{track.frames.pop_front();}
        track.frames.push_back((now,decoded));
    }
    pub fn clear(&mut self){for track in self.tracks.values_mut(){track.frames.clear();track.primed=false;}}
    pub fn set_deaf(&mut self,deaf:bool){self.deaf=deaf;self.clear();}
    pub fn deaf(&self)->bool{self.deaf}
    pub fn local(&self,user_id:u64)->Option<(bool,u16)> {
        self.tracks.get(&user_id).map(|t|(t.muted,t.gain))
    }
    pub fn apply_levels(&mut self,levels:&BTreeMap<u64,(bool,u16)>){
        self.levels=levels.iter().take(512).map(|(id,(m,g))|(*id,(*m,(*g).min(200)))).collect();
        for (id,t) in &mut self.tracks{
            let (m,g)=self.levels.get(id).copied().unwrap_or((false,100));
            t.muted=m;t.gain=g;t.frames.clear();t.primed=false;
        }
    }
    fn remember(&mut self,id:u64,level:(bool,u16)){
        if self.levels.len()>=512&&!self.levels.contains_key(&id){
            if let Some(old)=self.levels.keys().find(|k|!self.tracks.contains_key(k)).copied(){self.levels.remove(&old);}
        }
        if self.levels.len()<512||self.levels.contains_key(&id){self.levels.insert(id,level);}
    }
    pub fn mute(&mut self,user_id:u64)->Option<(bool,u16)>{
        let t=self.tracks.get_mut(&user_id)?;
        t.muted=!t.muted;t.frames.clear();t.primed=false;let level=(t.muted,t.gain);
        self.remember(user_id,level);Some(level)
    }
    pub fn set_volume(&mut self,user_id:u64,gain:u16)->Option<(bool,u16)>{
        let t=self.tracks.get_mut(&user_id)?;
        t.gain=gain.min(200);if t.gain==0{t.frames.clear();t.primed=false;}
        let level=(t.muted,t.gain);self.remember(user_id,level);Some(level)
    }
    #[cfg(test)]
    pub fn volume(&mut self,user_id:u64,delta:i16){
        if let Some((_,gain))=self.local(user_id){
            self.set_volume(user_id,(i32::from(gain)+i32::from(delta)).clamp(0,200) as u16);
        }
    }
    // At most one 40-ms block per sender per output block, bounded saturating
    // accumulation. A late sender is simply silent, never stalls others.
    pub fn mix(&mut self)->Option<VoicePcm>{self.mix_at(Instant::now())}
    fn mix_at(&mut self,now:Instant)->Option<VoicePcm>{
        if self.deaf{return None}
        let mut mixed=vec![0i32;self.codec.samples()];let mut played=false;
        for track in self.tracks.values_mut(){
            if track.muted||track.gain==0||!track.server_mic{track.frames.clear();continue}
            while track.frames.front().is_some_and(|(at,_)|now.duration_since(*at)>MAX_AUDIO_AGE){
                track.frames.pop_front();
            }
            if track.frames.is_empty(){track.primed=false;continue}
            // Wideband starts with a two-frame target; narrowband adds one
            // frame only under measured jitter. Bound wait to 40 ms,
            // independent per talker: never delay other speakers.
            if !track.primed&&(self.codec==Codec::Wide||track.jitter_ms>10.0)&&track.frames.len()==1&&
                track.frames.front().is_some_and(|(at,_)|now.duration_since(*at)<Duration::from_millis(40)){continue}
            let Some((_,block))=track.frames.pop_front()else{continue};
            track.primed=true;
            played=true;
            for (m,s) in mixed.iter_mut().zip(block){*m+=i32::from(s)*i32::from(track.gain)/100;}
        }
        played.then(||mixed.into_iter().map(|s|s.clamp(i16::MIN as i32,i16::MAX as i32) as i16).collect())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pc_mu_golden_values(){
        for (pcm,wire) in [(0,0xff),(1,0xff),(-1,0x7f),(1000,0xce),(-1000,0x4e),(32767,0x80),(-32768,0)]{
            assert_eq!(encode(pcm),wire);
        }
        assert_eq!(decode(0xff),0);assert_eq!(decode(0x7f),0);
        assert_eq!(decode(0x80),32124);assert_eq!(decode(0),-32124);
        assert_eq!(decode(0xce),988);assert_eq!(decode(0x4e),-988);
    }
    #[test] fn strict_roster_and_ready_schema() {
        let ready=br#"{"type":"ready","version":1,"communityId":4,"channelId":5,"selfId":2,"selfStreamId":12,"codec":"pcmu8k40","participants":[{"userId":2,"streamId":12,"username":"alice","mic":false},{"userId":3,"streamId":22,"username":"bob","mic":true}]}"#;
        assert!(matches!(control(ready).unwrap(),Control::Ready{key:ChannelKey{community:4,channel:5},self_id:2,self_stream:12,..}));
        assert!(control(br#"{"type":"roster","participants":[{"userId":2,"streamId":12,"username":"alice","mic":false},{"userId":2,"streamId":22,"username":"bob","mic":true}]}"#).is_err());
        assert!(control(br#"{"type":"roster","participants":[{"userId":2,"streamId":12,"username":"alice","mic":false},{"userId":3,"streamId":12,"username":"bob","mic":true}]}"#).is_err());
        assert!(control(br#"{"type":"ping","n":4294967296}"#).is_err());
        assert!(control(br#"{"type":"ping","n":1,"extra":true}"#).is_err());
        assert!(matches!(control(br#"{"type":"ping","n":0}"#).unwrap(),Control::Ping(0)));
    }
    #[test] fn wire_audio_lengths_and_safe_ids(){
        let out=client_frame(0x0102_0304,[0xff;AUDIO_BYTES]);
        assert_eq!(out.len(),325);assert_eq!(&out[..5],&[1,1,2,3,4]);
        let mut packet=[0xff;SERVER_BYTES];packet[0]=2;packet[1..9].copy_from_slice(&4u64.to_be_bytes());
        packet[9..13].copy_from_slice(&8u32.to_be_bytes());packet[13..17].copy_from_slice(&0u32.to_be_bytes());
        let got=remote_frame(&packet).unwrap();assert_eq!((got.user_id,got.stream_id,got.seq),(4,8,0));
        assert!(remote_frame(&packet[..336]).is_err()); packet[9..13].fill(0);
        assert!(remote_frame(&packet).is_err());
    }
    fn p(id:u64,stream:u32,mic:bool)->Participant{Participant{user_id:id,stream_id:stream,username:"alice".into(),mic}}
    fn f(id:u64,stream:u32,seq:u32,pcm:i16)->RemoteFrame{RemoteFrame{user_id:id,stream_id:stream,seq,audio:encode_pcm(&[pcm;SAMPLES]).to_vec()}}
    #[test] fn wideband_five_seconds_and_mixed_narrow_voice_preserve_gain_and_wire_lengths(){
        use crate::audio_resample::{Resampler,sine,rms};
        let mut m=Mixer::new(Codec::Wide);
        m.roster(&[p(1,1,false),p(2,2,true),p(3,3,true)],1);
        m.set_volume(2,150);m.set_volume(3,50);
        let wide=sine(16000,6000.0,125);let narrow=sine(8000,1800.0,125);
        let mut up=Resampler::new(8000,16000).unwrap();
        let mut mixed=Vec::new();let mut only_wide=Vec::new();
        for(seq,(wide,narrow)) in wide.chunks_exact(640).zip(narrow.chunks_exact(320)).enumerate(){
            let a=encode_samples(Codec::Wide,wide).unwrap();
            let b=encode_samples(Codec::Wide,&up.process(narrow).unwrap()).unwrap();
            let up_wire=client_frame_for(Codec::Wide,seq as u32,&a).unwrap();
            assert_eq!(up_wire.len(),645);assert!(client_frame_for(Codec::Narrow,seq as u32,&a).is_err());
            let mut down=vec![2];down.extend_from_slice(&2u64.to_be_bytes());down.extend_from_slice(&2u32.to_be_bytes());down.extend_from_slice(&(seq as u32).to_be_bytes());down.extend_from_slice(&a);
            assert_eq!(down.len(),657);assert!(remote_frame_for(Codec::Narrow,&down).is_err());
            m.push(remote_frame_for(Codec::Wide,&down).unwrap());m.push(RemoteFrame{user_id:3,stream_id:3,seq:seq as u32,audio:b});
            // Synthetic packets arrive on a regular 40ms logical grid.
            for t in m.tracks.values_mut(){t.jitter_ms=0.0;t.primed=true;}
            mixed.extend(m.mix().unwrap());
            only_wide.extend(decode_samples(Codec::Wide,&a).unwrap());
        }
        assert_eq!(mixed.len(),80000);assert!(rms(&only_wide)>7000.0);assert!(rms(&mixed)>11000.0);
        assert_eq!(m.local(2),Some((false,150)));assert_eq!(m.local(3),Some((false,50)));
        let ready=br#"{"type":"ready","version":2,"communityId":4,"channelId":5,"selfId":2,"selfStreamId":12,"codec":"pcmu16k40","participants":[{"userId":2,"streamId":12,"username":"alice","mic":false}]}"#;
        assert!(matches!(control(ready),Ok(Control::Ready{codec:Codec::Wide,..})));
    }
    #[test] fn wideband_two_frame_jitter_continuity_bounded_and_no_replay(){
        let mut m=Mixer::new(Codec::Wide);m.roster(&[p(1,1,false),p(2,2,true)],1);
        let base=Instant::now();let delays=[4u64,18,35,6,25,10,42,5];
        let mut next=0usize;let mut played=Vec::new();let mut min_started=false;let mut underruns=0;let mut max_queue=0;
        let mut max_age=0u128;
        for tick in 0..130u64{
            let now=base+Duration::from_millis(tick*40);
            while next<125{
                let at=base+Duration::from_millis(next as u64*40+delays[next%delays.len()]);
                if at>now{break}
                let mut audio=vec![0xff;640];audio[0]=next as u8;
                m.push_at(RemoteFrame{user_id:2,stream_id:2,seq:next as u32,audio},at);next+=1;
            }
            let q=&m.tracks[&2].frames;max_queue=max_queue.max(q.len());
            if let Some((at,_))=q.front(){max_age=max_age.max(now.duration_since(*at).as_millis());}
            if let Some(out)=m.mix_at(now){
                let seq=(0u8..125).find(|&n|decode(n)==out[0]).expect("unique synthetic packet marker");
                played.push(seq);min_started=true;
            }else if min_started&&played.len()<125{underruns+=1;}
        }
        println!("Native modeled 5s wide jitter: {} unique frames, {} underruns after startup, peak {} queued/{}ms",played.len(),underruns,max_queue,max_age);
        assert_eq!(played,(0..125u8).collect::<Vec<_>>());assert_eq!(underruns,0);
        assert!(max_queue<=3&&max_age<=120);
        // Replayed sequence, mute, expired gap never resurrects old audio.
        let stale=base+Duration::from_secs(6);
        m.push_at(RemoteFrame{user_id:2,stream_id:2,seq:124,audio:vec![0;640]},stale);
        assert!(m.mix_at(stale).is_none());
        m.push_at(RemoteFrame{user_id:2,stream_id:2,seq:125,audio:vec![0;640]},stale);
        assert!(m.mix_at(stale+Duration::from_millis(121)).is_none());
        m.mute(2);m.push_at(RemoteFrame{user_id:2,stream_id:2,seq:126,audio:vec![0;640]},stale);
        assert!(m.mix_at(stale).is_none());
    }
    #[test] fn local_levels_survive_roster_removal_and_stream_incarnation(){
        let mut m=Mixer::default();m.roster(&[p(1,1,false),p(2,7,true)],1);
        assert_eq!(m.set_volume(2,250),Some((false,200)));
        assert_eq!(m.mute(2),Some((true,200)));
        m.roster(&[p(1,1,false)],1);
        m.roster(&[p(1,1,false),p(2,9,true)],1);
        assert_eq!(m.local(2),Some((true,200)));
        assert_eq!(m.mute(2),Some((false,200)));
        m.push(f(2,9,0,32767));assert_eq!(m.mix().unwrap(),[32767;SAMPLES]);
        assert_eq!(m.set_volume(2,0),Some((false,0)));
        m.push(f(2,9,1,8000));assert!(m.mix().is_none());
        assert_eq!(m.set_volume(1,50),None);
        let prefs=BTreeMap::from([(2,(true,65))]);
        let mut next=Mixer::default();next.apply_levels(&prefs);next.roster(&[p(2,10,true)],1);
        assert_eq!(next.local(2),Some((true,65)));
    }
    #[test] fn mix_clamps_and_drops_stale_muted_removed_or_self_streams(){
        let mut m=Mixer::default();m.roster(&[p(1,1,true),p(2,4,true),p(3,5,true)],1);
        for id in [2,3]{m.push(f(id,id as u32+2,0,32767));}
        assert_eq!(m.mix().unwrap(),[32767;SAMPLES]);
        m.push(f(1,1,0,1000));m.push(f(2,3,1,1000));m.push(f(2,4,0,1000));assert!(m.mix().is_none());
        for n in 1..=5{m.push(f(2,4,n,1000));}
        assert_eq!(m.tracks[&2].frames.len(),JITTER);
        m.roster(&[p(1,1,true),p(2,4,false)],1);assert!(m.mix().is_none());
        m.push(f(2,4,7,1000));assert!(m.mix().is_none());m.roster(&[p(2,8,true)],1);
        m.push(f(2,4,8,1000));m.push(f(2,8,0,1000));assert_eq!(m.mix().unwrap(),[988;SAMPLES]);
        m.mute(2);m.push(f(2,8,1,1000));assert!(m.mix().is_none());m.mute(2);
        m.volume(2,-50);m.push(f(2,8,2,1000));assert_eq!(m.mix().unwrap(),[494;SAMPLES]);
        m.set_deaf(true);m.push(f(2,8,3,1000));assert!(m.mix().is_none());
        m.set_deaf(false);assert!(m.mix().is_none());
        m.push(f(2,8,4,1000));m.tracks.get_mut(&2).unwrap().frames.front_mut().unwrap().0=Instant::now()-Duration::from_millis(170);
        assert!(m.mix().is_none());
    }
}

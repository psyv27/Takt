//! Actual JPEG size/encode-time adaptation and pacing for native media.
//! Resolution is declared per stream; no silent mid-stream dimension change.
//! Reduce JPEG quality and actual cadence when detail exceeds budget, preserve
//! latest-only frames; never queue old media behind voice or controls.
use crate::{screen::Frame,video_capture::Plan,video_codec::{self,WireProfile}};
use std::time::{Duration,Instant};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Stats{pub fps_x10:u32,pub kbps:u32,pub quality:u32,pub dropped:u32,pub codec_ms:u32}
pub struct Window{start:Instant,frames:u32,bytes:u64,dropped:u32,quality:u32,codec_ms:u64}
impl Window{
    pub fn new()->Self{Self{start:Instant::now(),frames:0,bytes:0,dropped:0,quality:0,codec_ms:0}}
    pub fn frame(&mut self,bytes:usize,quality:u32,elapsed:Duration){
        self.frames+=1;self.bytes+=bytes as u64;self.quality=quality;self.codec_ms+=elapsed.as_millis() as u64;
    }
    pub fn drop_frame(&mut self){self.dropped=self.dropped.saturating_add(1);}
    pub fn poll(&mut self)->Option<Stats>{
        let now=Instant::now();let elapsed=now.duration_since(self.start);
        if elapsed<Duration::from_secs(1){return None}
        let secs=elapsed.as_secs_f64();
        let s=Stats{fps_x10:(f64::from(self.frames)*10.0/secs).round() as u32,
            kbps:(self.bytes as f64*8.0/1000.0/secs).round() as u32,
            quality:self.quality,dropped:self.dropped,codec_ms:(self.codec_ms/u64::from(self.frames.max(1))) as u32};
        *self=Self::new();Some(s)
    }
}
pub struct Encoded{pub jpeg:Vec<u8>,pub quality:u32,pub elapsed:Duration}
pub struct Adaptive{plan:Plan,quality:u32,rate:u32,period:Duration}
impl Adaptive{
    pub fn new(plan:Plan)->Self{
        let rate=(plan.kbps*1000/8).min(plan.wire.rate().saturating_sub(1024)).max(8000);
        Self{plan,rate,quality:if plan.wire==WireProfile::Screen{75}else{62},period:Duration::from_secs_f64(1.0/f64::from(plan.fps))}
    }
    pub fn period(&self)->Duration{self.period}
    pub fn byte_delay(&self,bytes:usize)->Duration{
        Duration::from_micros(((bytes as u64+25)*1_000_000).div_ceil(u64::from(self.rate)))
    }
    #[cfg(test)] pub fn delay(&self,bytes:usize)->Duration{self.period.max(self.byte_delay(bytes))}
    pub fn encode(&mut self,frame:&Frame)->Option<Encoded>{
        if !self.plan.wire.dimensions(frame.dimensions().0,frame.dimensions().1){return None}
        let begin=Instant::now();
        let mut q=self.quality;
        let mut jpeg=video_codec::encode(frame,q).filter(|b|b.len()<=self.plan.wire.max_jpeg());
        if jpeg.is_none(){
            q=q.saturating_sub(16).max(15);
            // At most two encodes per fresh frame; if the encoder itself
            // already consumed the interval, drop rather than block controls.
            if q!=self.quality&&begin.elapsed()<self.period{jpeg=video_codec::encode(frame,q).filter(|b|b.len()<=self.plan.wire.max_jpeg());}
        }
        self.quality=q;
        let Some(jpeg)=jpeg else{self.quality=self.quality.saturating_sub(8).max(15);return None};
        let target=(self.rate/u32::from(self.plan.fps)) as usize;
        if jpeg.len()>target*115/100{
            // Screen detail has priority over extra frames, but motion should
            // converge more quickly toward its target cadence.
            let screen=self.plan.wire==WireProfile::Screen;
            let floor=if screen{34}else{15};
            let step=if jpeg.len()>target*3/2{if screen{9}else{14}}else if screen{4}else{6};
            if self.quality>floor{self.quality=self.quality.saturating_sub(step).max(floor);}
        }else if jpeg.len()<target*80/100&&begin.elapsed()<self.period*3/4{
            self.quality=(self.quality+2).min(85);
        }
        Some(Encoded{jpeg,quality:q,elapsed:begin.elapsed()})
    }
}
#[cfg(test)]
pub fn synthetic_moving(w:u32,h:u32,n:u32)->Frame{
        let mut raw=vec![0u8;(w*h*4) as usize];
        for y in 0..h{for x in 0..w{
            let i=((y*w+x)*4) as usize;
            let bars=(x/32+y/24)%6;
            let moving=x.abs_diff((w/5+n*17)%w)<w/8&&y.abs_diff((h/3+n*9)%h)<h/10;
            let textlike=(x%73<48&&y%27<2)&&y>40;
            let rgb=if moving{[35,200,245]}else if textlike{[220,230,235]}else{[55+bars as u8*12,65+bars as u8*10,90+bars as u8*15]};
            raw[i..i+3].copy_from_slice(&rgb);
        }}
        Frame::from_bgrx(w,h,raw.into_boxed_slice()).unwrap()
    }
#[cfg(test)]
mod tests{
    use super::*;
    use crate::video_capture::Profile;
    #[test]fn five_seconds_real_native_moving_motion_and_screen_quality(){
        // Actual GDI+ encode AND decode moving synthetic frames for each
        // profile for ≥5s wall time; no device or desktop is touched.
        for (profile,camera,min_frames) in [(Profile::Auto,true,28),(Profile::Balanced,true,18),(Profile::High,false,12)]{
            let plan=profile.plan(2,camera);let mut adaptive=Adaptive::new(plan);
            let begin=Instant::now();let mut n=0u32;let mut sent=0;let mut bytes=0usize;let mut drops=0;
            let mut min_q=85;let mut max_q=0;let mut codec=Duration::ZERO;
            while begin.elapsed()<Duration::from_secs(5){
                let tick=Instant::now();let frame=synthetic_moving(plan.width,plan.height,n);n+=1;
                let delay=if let Some(encoded)=adaptive.encode(&frame){
                    assert!(encoded.jpeg.len()<=plan.wire.max_jpeg());
                    let decoded=video_codec::decode(&encoded.jpeg,(plan.width,plan.height)).unwrap();
                    assert_eq!(decoded.dimensions(),frame.dimensions());sent+=1;bytes+=encoded.jpeg.len();
                    min_q=min_q.min(encoded.quality);max_q=max_q.max(encoded.quality);codec+=encoded.elapsed;
                    adaptive.delay(encoded.jpeg.len())
                }else{drops+=1;adaptive.period()};
                std::thread::sleep(delay.saturating_sub(tick.elapsed()));
            }
            let secs=begin.elapsed().as_secs_f64();let kbps=bytes as f64*8.0/secs/1000.0;
            println!("Native synthetic {} {}x{}: {:.2}s, {} frames {:.2} fps, {:.1} kbps, Q {}–{}, {} dropped, avg encode {:.1}ms",plan.wire.text(),plan.width,plan.height,secs,sent,sent as f64/secs,kbps,min_q,max_q,drops,codec.as_secs_f64()*1000.0/sent.max(1) as f64);
            assert!(sent>=min_frames,"moving fixture delivered {sent} frames");
            assert!(kbps<=f64::from(plan.kbps)*1.03);
            assert!(sent as f64/secs<=f64::from(plan.fps)+0.3);
        }
    }
}

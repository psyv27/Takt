//! Stateful short polyphase windowed-sinc resampler for account voice.
//! 40 ms blocks have an integral sample count at all supported Windows rates.
//! Causal 48-tap Blackman filter provides anti-aliasing on downsampling and
//! anti-imaging on upsampling. History crosses frame boundaries; direct
//! matching-rate PCM is bit-exact. No devices or I/O.
const TAPS:usize=48;
const PHASES:usize=256;
const RATES:[u32;5]=[8000,16000,32000,44100,48000];
pub struct Resampler{
    input:u32,output:u32,kernels:Vec<[f32;TAPS]>,history:[i16;TAPS],
}
impl Resampler{
    pub fn new(input:u32,output:u32)->Option<Self>{
        if !RATES.contains(&input)||!RATES.contains(&output){return None}
        let mut kernels=Vec::new();
        if input!=output{
            // Relative to source sample rate; keep transition before Nyquist
            // of the lower rate, while retaining 5–6 kHz in 16 kHz voice.
            let cutoff=0.455*f64::from(output.min(input))/f64::from(input);
            kernels.reserve_exact(PHASES);
            for phase in 0..PHASES{
                let frac=phase as f64/PHASES as f64;
                let mut h=[0f32;TAPS];let mut sum=0f64;
                for (i,v) in h.iter_mut().enumerate(){
                    let t=(TAPS-1) as f64/2.0-i as f64-frac;
                    let x=2.0*cutoff*t;
                    let sinc=if x.abs()<1e-9{1.0}else{(std::f64::consts::PI*x).sin()/(std::f64::consts::PI*x)};
                    let a=2.0*std::f64::consts::PI*i as f64/(TAPS-1) as f64;
                    let window=0.42-0.5*a.cos()+0.08*(2.0*a).cos();
                    let k=2.0*cutoff*sinc*window;
                    *v=k as f32;sum+=k;
                }
                for v in &mut h{*v/=sum as f32;}kernels.push(h);
            }
        }
        Some(Self{input,output,kernels,history:[0;TAPS]})
    }
    pub fn in_samples(&self)->usize{(self.input*40/1000) as usize}
    pub fn out_samples(&self)->usize{(self.output*40/1000) as usize}
    pub fn reset(&mut self){self.history.fill(0);}
    pub fn process(&mut self,input:&[i16])->Option<Vec<i16>>{
        if input.len()!=self.in_samples(){return None}
        if self.input==self.output{return Some(input.to_vec())}
        let mut out=Vec::with_capacity(self.out_samples());
        for j in 0..self.out_samples(){
            let position=j as u64*u64::from(self.input);
            let base=(position/u64::from(self.output)) as isize;
            let frac=(position%u64::from(self.output))*PHASES as u64/u64::from(self.output);
            let kernel=&self.kernels[frac as usize];
            let mut sum=0f32;
            for (i,&k) in kernel.iter().enumerate(){
                let n=base-i as isize;
                let sample=if n<0{self.history[(TAPS as isize+n) as usize]}else{input[n as usize]};
                sum+=f32::from(sample)*k;
            }
            out.push(sum.round().clamp(i16::MIN as f32,i16::MAX as f32) as i16);
        }
        let n=input.len();self.history.copy_from_slice(&input[n-TAPS..]);
        Some(out)
    }
}
/// Gentle 25 Hz high-pass. Removes DC/very low rumble while preserving
/// wideband speech harmonics. Not acoustic echo cancellation, AI denoise, or
/// an automatic level control. State resets on explicit mic device change.
pub struct DcBlocker{previous:f32,last:f32,pole:f32}
impl DcBlocker{
    pub fn new(rate:u32)->Self{Self{previous:0.0,last:0.0,pole:(-2.0*std::f32::consts::PI*25.0/rate as f32).exp()}}
    pub fn process(&mut self,samples:&mut [i16]){
        for sample in samples{
            let x=f32::from(*sample);
            let y=x-self.previous+self.pole*self.last;
            self.previous=x;self.last=y;
            *sample=y.round().clamp(i16::MIN as f32,i16::MAX as f32) as i16;
        }
    }
}
#[cfg(test)]
pub fn rms(samples:&[i16])->f64{(samples.iter().map(|&s|f64::from(s).powi(2)).sum::<f64>()/samples.len() as f64).sqrt()}
#[cfg(test)]
pub fn sine(rate:u32,hz:f64,blocks:usize)->Vec<i16>{
    (0..(rate as usize*40/1000*blocks)).map(|n|(12000.0*(2.0*std::f64::consts::PI*hz*n as f64/rate as f64).sin()).round() as i16).collect()
}
#[cfg(test)]
mod tests{
    use super::*;
    fn run(input:u32,output:u32,hz:f64)->Vec<i16>{
        let mut r=Resampler::new(input,output).unwrap();
        let n=r.in_samples();let samples=sine(input,hz,125);
        let mut out=Vec::new();for b in samples.chunks_exact(n){out.extend(r.process(b).unwrap())}
        assert_eq!(out.len(),output as usize*5);out
    }
    #[test]fn wideband_preserves_above_4khz_and_narrowband_is_anti_aliased_for_five_seconds(){
        let wanted=run(48000,16000,6000.0);
        let alias=run(48000,16000,12000.0);
        let narrow=run(16000,8000,6000.0);
        let narrow_voice=run(16000,8000,1800.0);
        let mixed=run(8000,16000,1800.0);
        let wide_out=run(16000,48000,6000.0);
        let r=|v:&Vec<i16>|rms(&v[640..]);
        println!("5s resample RMS: wide 6k {:.0}, alias 12k {:.1}, narrow rejected 6k {:.1}, narrow 1.8k {:.0}, mixed {:.0}, wide playback {:.0}",r(&wanted),r(&alias),r(&narrow),r(&narrow_voice),r(&mixed),r(&wide_out));
        assert!(r(&wanted)>6500.0&&r(&wide_out)>6500.0);
        assert!(r(&alias)<350.0&&r(&narrow)<350.0);
        assert!(r(&narrow_voice)>7000.0&&r(&mixed)>7000.0);
        let native=run(16000,16000,5900.0);
        assert_eq!(native,sine(16000,5900.0,125));
        assert!(r(&run(44100,16000,5500.0))>6500.0);
    }
    #[test]fn reset_erases_history_and_wrong_frame_rejected(){
        let mut r=Resampler::new(16000,8000).unwrap();
        assert!(r.process(&[5;320]).is_none());r.process(&[20000;640]).unwrap();r.reset();
        assert!(r.process(&[0;640]).unwrap().iter().all(|n|*n==0));
    }
    #[test]fn dc_blocker_removes_offset_without_losing_wideband(){
        let mut f=DcBlocker::new(16000);let mut dc=vec![6000;16000];f.process(&mut dc);
        assert!(dc[15000..].iter().all(|s|s.unsigned_abs()<5));
        let mut high=sine(16000,6000.0,125);let original=rms(&high);let mut f=DcBlocker::new(16000);f.process(&mut high);
        assert!(rms(&high)>original*0.95);
    }

}

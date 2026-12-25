'use strict';

// G.711 mu-law mono with negotiated 40 ms packets: 320 samples at 8 kHz
// for legacy clients, or 640 samples at 16 kHz for wideband voice.
const FORMATS=Object.freeze({pcmu8k40:{rate:8000,frame:320,prebuffer:1},pcmu16k40:{rate:16000,frame:640,prebuffer:2}});
const formatFor=codec=>Object.hasOwn(FORMATS,codec)?FORMATS[codec]:FORMATS.pcmu8k40;
const MAX_AGE=0.16;
const MAX_PEERS=7;
const QUEUE=3;

function pcmuEncode(value) {
  let sample=Math.max(-32768,Math.min(32767,Math.round(value*32768)));
  const sign=sample<0?0x80:0;
  sample=Math.min(32635,Math.abs(sample))+0x84;
  let exp=7;
  for(let mask=0x4000;exp>0&&!(sample&mask);mask>>=1)exp--;
  return (~(sign|(exp<<4)|((sample>>(exp+3))&15)))&255;
}
function pcmuDecode(byte) {
  const v=(~byte)&255;
  const n=(((v&15)<<3)+0x84)<<((v>>4)&7);
  return (v&0x80?0x84-n:n-0x84)/32768;
}

// Fixed 25-tap Hann-windowed low-pass for the wideband input path. A
// fractional interval integrator then gives the exact negotiated sample rate.
// No per-sample allocation or unbounded device buffer.
class BandLimit {
  constructor(rate) {
    const taps=25,cutoff=Math.min(.45,.44*rate/sampleRate),mid=(taps-1)/2;
    this.kernel=new Float32Array(taps);this.history=new Float32Array(taps);
    let sum=0;
    for(let i=0;i<taps;i++){
      const x=i-mid,w=.5-.5*Math.cos(2*Math.PI*i/(taps-1));
      const h=(x===0?2*cutoff:Math.sin(2*Math.PI*cutoff*x)/(Math.PI*x))*w;
      this.kernel[i]=h;sum+=h;
    }
    for(let i=0;i<taps;i++)this.kernel[i]/=sum;
    this.reset();
  }
  reset(){this.pos=0;this.initial=false;this.history.fill(0);}
  next(value){
    if(!this.initial){this.history.fill(value);this.initial=true;}
    const n=this.history.length;this.history[this.pos]=value;let j=this.pos,total=0;
    for(let i=0;i<n;i++){total+=this.kernel[i]*this.history[j];if(--j<0)j=n-1;}
    this.pos=(this.pos+1)%n;return total;
  }
}

class TaktCapture extends AudioWorkletProcessor {
  constructor(options={}) {
    super();
    this.format=formatFor(options.processorOptions?.codec);
    this.filter=this.format.rate===16000&&sampleRate>this.format.rate*1.1?new BandLimit(this.format.rate):null;
    this.enabled=false;this.credit=false;this.generation=0;this.reset();
    this.port.onmessage=({data:m})=>{
      if(m?.type==='start'&&Number.isSafeInteger(m.generation)){
        this.reset();this.generation=m.generation;this.enabled=true;this.credit=true;
      }else if(m?.type==='stop'){
        this.enabled=false;this.credit=false;this.reset();
      }else if(m?.type==='credit'&&m.generation===this.generation&&this.enabled)this.credit=true;
    };
  }
  reset(){
    this.samples=new Uint8Array(this.format.frame);this.used=0;this.phase=0;this.sum=0;this.dropped=0;
    this.filter?.reset();
  }
  process(inputs,outputs){
    for(const bus of outputs)for(const channel of bus)channel.fill(0);
    if(!this.enabled)return true;
    const mono=inputs[0]?.[0];if(!mono?.length)return true;
    const width=sampleRate/this.format.rate;
    for(const raw of mono){
      const input=Number.isFinite(raw)?Math.max(-1,Math.min(1,raw)):0;
      const value=this.filter?this.filter.next(input):input;
      let remaining=1;
      while(remaining>1e-8){
        const part=Math.min(remaining,width-this.phase);
        this.sum+=value*part;this.phase+=part;remaining-=part;
        if(this.phase>=width-1e-8){
          this.samples[this.used++]=pcmuEncode(this.sum/width);this.phase=this.sum=0;
          if(this.used===this.format.frame){
            // One outstanding worklet packet. Dropped live audio cannot queue
            // or replay when main/UI/network is busy.
            if(this.credit){
              this.credit=false;const encoded=this.samples;
              this.port.postMessage({type:'frame',generation:this.generation,data:encoded,dropped:this.dropped},[encoded.buffer]);
              this.samples=new Uint8Array(this.format.frame);
            }else this.dropped=Math.min(0xffffffff,this.dropped+1);
            this.used=0;
          }
        }
      }
    }
    return true;
  }
}

function validId(id){return Number.isSafeInteger(id)&&id>0;}
function validStream(id){return Number.isInteger(id)&&id>0&&id<=0xffffffff;}
class TaktPlayback extends AudioWorkletProcessor {
  constructor(options={}){
    super();
    this.format=formatFor(options.processorOptions?.codec);this.configured=false;this.started=false;
    this.peers=new Map();this.underruns=0;this.dropped=0;this.reportAt=0;
    this.port.onmessage=({data:m})=>{
      // Initial format arrives on the same ordered port before any roster or
      // audio. A running mixer never changes codec under queued frames.
      if(m?.type==='format'&&!this.started&&!this.configured&&Object.hasOwn(FORMATS,m.codec)){
        this.format=formatFor(m.codec);this.configured=true;
      }else if(m?.type==='roster'){
        this.started=true;this.updateRoster(m.peers);this.port.postMessage({type:'roster-ack'});
      }else if(m?.type==='frame'){
        this.queueFrame(m);this.port.postMessage({type:'frame-ack'});
      }else if(m?.type==='clear')this.peers.clear();
    };
  }
  updateRoster(rows){
    if(!Array.isArray(rows)||rows.length>MAX_PEERS)return;
    const next=new Map();
    for(const row of rows){
      if(!validId(row?.userId)||!validStream(row.streamId)||typeof row.mic!=='boolean'||
         !Number.isFinite(row.gain)||row.gain<0||row.gain>2||next.has(row.userId))continue;
      let p=this.peers.get(row.userId);
      if(!p||p.streamId!==row.streamId||!row.mic||row.gain===0||!p.mic||p.gain===0)
        p={streamId:row.streamId,queue:[],packet:null,pos:0,lastSeq:-1,primed:false,lastSample:0,fade:0};
      p.mic=row.mic;p.gain=row.gain;next.set(row.userId,p);
    }
    this.peers=next;
  }
  queueFrame(m){
    const p=this.peers.get(m.userId);
    if(!p||!p.mic||p.gain===0||m.streamId!==p.streamId||!Number.isInteger(m.seq)||m.seq<0||
       m.seq>0xffffffff||m.seq<=p.lastSeq||!(m.data instanceof Uint8Array)||
       m.data.length!==this.format.frame||!Number.isFinite(m.at)||currentTime-m.at>MAX_AGE)return;
    p.lastSeq=m.seq;
    const pcm=new Float32Array(this.format.frame);
    for(let i=0;i<this.format.frame;i++)pcm[i]=pcmuDecode(m.data[i]);
    if(p.queue.length>=QUEUE){p.queue.shift();this.dropped++;}
    p.queue.push({pcm,at:currentFrame});
  }
  sample(p,frame){
    const age=sampleRate*MAX_AGE,n=this.format.frame,wide=this.format.rate===16000;
    if(p.packet&&frame-p.packet.at>=age){
      p.packet=null;p.pos=0;p.primed=false;p.lastSample=0;p.fade=0;this.dropped++;
    }
    while(!p.packet&&p.queue.length&&frame-p.queue[0].at>=age){p.queue.shift();this.dropped++;}
    if(!p.packet){
      // Wideband prebuffers one extra 40ms packet after startup/underrun.
      // A 4ms scalar fade softens the gap; never replay prior speech.
      if(!p.primed&&p.queue.length>=this.format.prebuffer){p.primed=true;p.fade=0;}
      if(p.primed&&p.queue.length)p.packet=p.queue.shift();
      else if(p.primed){p.primed=false;p.pos=0;this.underruns++;p.fade=wide?Math.max(1,Math.floor(sampleRate*.004)):0;}
      if(!p.packet){
        p.pos=0;
        if(p.fade>0){const v=p.lastSample*p.fade/Math.max(1,Math.floor(sampleRate*.004));p.fade--;return v;}
        return 0;
      }
    }
    const i=Math.min(n-1,Math.floor(p.pos)),f=p.pos-i;
    const a=p.packet.pcm[i],b=p.packet.pcm[Math.min(n-1,i+1)],v=(a+(b-a)*f)*p.gain;
    p.lastSample=v;p.pos+=this.format.rate/sampleRate;
    if(p.pos>=n){p.pos-=n;p.packet=null;}
    return v;
  }
  process(_inputs,outputs){
    const out=outputs[0]?.[0];if(!out)return true;
    for(let i=0;i<out.length;i++){
      let mixed=0;
      for(const p of this.peers.values())if(p.mic&&p.gain>0)mixed+=this.sample(p,currentFrame+i);
      out[i]=Math.max(-1,Math.min(1,mixed));
    }
    if(currentFrame>=this.reportAt){
      this.reportAt=currentFrame+sampleRate;let queuedMs=0;
      for(const p of this.peers.values())queuedMs=Math.max(queuedMs,40*p.queue.length+(p.packet?40:0));
      this.port.postMessage({type:'quality',underruns:this.underruns,dropped:this.dropped,queuedMs});
    }
    return true;
  }
}
registerProcessor('takt-capture',TaktCapture);
registerProcessor('takt-playback',TaktPlayback);
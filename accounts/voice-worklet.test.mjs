import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createContext,runInContext} from 'node:vm';

const code=readFileSync(new URL('public/voice-worklet.js',import.meta.url),'utf8');
function harness(rate=48000) {
  const processors=new Map();
  class Processor {
    constructor(){this.port={messages:[],postMessage(m){this.messages.push(m);},onmessage:null};}
  }
  const context=createContext({AudioWorkletProcessor:Processor,registerProcessor:(name,p)=>processors.set(name,p),
    sampleRate:rate,currentFrame:0,currentTime:0,Uint8Array,Float32Array});
  runInContext(code,context);
  return {context,create:(name,codec)=>new (processors.get(name))({processorOptions:{codec}}),
    send:(p,data)=>p.port.onmessage({data}),
    advance(n){context.currentFrame+=n;context.currentTime=context.currentFrame/rate;}};
}
test('PCMU standard vectors, exact 40ms resampling and one-credit capture',()=>{
  for(const rate of [44100,48000,96000]) {
    const h=harness(rate);
    assert.equal(runInContext('pcmuEncode(0)',h.context),0xff);
    assert.equal(runInContext('pcmuEncode(1)',h.context),0x80);
    assert.equal(runInContext('pcmuEncode(-1)',h.context),0x00);
    assert.equal(runInContext('pcmuDecode(0xff)',h.context),0);
    const p=h.create('takt-capture');
    h.send(p,{type:'start',generation:7});
    const n=rate*0.04;
    p.process([[new Float32Array(n).fill(.25)]],[[new Float32Array(n)]]);
    assert.equal(p.port.messages.length,1);
    const first=p.port.messages[0];
    assert.equal(first.data.length,320);assert.equal(first.generation,7);
    assert.ok(first.data.every(x=>x!==0xff&&x!==0x7f),'nonzero synthetic input encoded');
    p.process([[new Float32Array(n).fill(.25)]],[[new Float32Array(n)]]);
    assert.equal(p.port.messages.length,1,'no credit, no queued packet');
    h.send(p,{type:'credit',generation:6});
    p.process([[new Float32Array(n).fill(.25)]],[[new Float32Array(n)]]);
    assert.equal(p.port.messages.length,1,'stale credit not accepted');
    h.send(p,{type:'credit',generation:7});
    p.process([[new Float32Array(n).fill(.25)]],[[new Float32Array(n)]]);
    assert.equal(p.port.messages.length,2);
    h.send(p,{type:'stop'});
    p.process([[new Float32Array(n).fill(.9)]],[[new Float32Array(n)]]);
    assert.equal(p.port.messages.length,2,'stop emits nothing');
  }
});
test('bounded playback mix applies per-person gain, local mute, stream identity and stale drop',()=>{
  const h=harness(),p=h.create('takt-playback');
  const peers=[{userId:2,streamId:5,mic:true,gain:2},{userId:3,streamId:6,mic:true,gain:1}];
  h.send(p,{type:'roster',peers});
  const frame=(userId,streamId,seq,at=h.context.currentTime,byte=0x80)=>
    h.send(p,{type:'frame',userId,streamId,seq,at,data:new Uint8Array(320).fill(byte)});
  for(let i=0;i<6;i++)frame(2,5,i);
  assert.equal(p.peers.get(2).queue.length,3);
  frame(3,6,0);
  const out=new Float32Array(128);
  p.process([],[[out]]);
  assert.ok(out.every(x=>x===1),'mixed levels saturate, no overflow');
  h.send(p,{type:'roster',peers:[{...peers[0],gain:0},{...peers[1],gain:0}]});
  p.process([],[[out]]);
  assert.ok(out.every(x=>x===0),'local mute clears queued/current frames');
  h.send(p,{type:'roster',peers:[{...peers[0],streamId:11,gain:.5}]});
  frame(2,5,7); // stale stream
  frame(2,11,1,h.context.currentTime-.2); // stale packet
  p.process([],[[out]]);
  assert.ok(out.every(x=>x===0));
  frame(2,11,2);
  p.process([],[[out]]);
  assert.ok(out.every(x=>x>.45&&x<.5),'50% remote gain');
  h.advance(48000*.25);
  p.process([],[[out]]);
  assert.ok(out.every(x=>x===0),'old current/queued speech dropped');
});

test('wideband captures real 5.5 kHz content at 44.1/48/96 kHz with bounded credit',()=>{
  for(const rate of [44100,48000,96000]){
    const h=harness(rate),p=h.create('takt-capture','pcmu16k40');
    const decode=runInContext('pcmuDecode',h.context);
    h.send(p,{type:'start',generation:3});
    const samples=Float32Array.from({length:rate*.04},(_,i)=>.22*Math.sin(2*Math.PI*5500*i/rate));
    p.process([[samples]],[[new Float32Array(samples.length)]]);
    assert.equal(p.port.messages.length,1);
    const data=p.port.messages[0].data;
    assert.equal(data.length,640);
    let sin=0,cos=0;
    for(let i=0;i<data.length;i++){const v=decode(data[i]),phase=2*Math.PI*5500*i/16000;sin+=v*Math.sin(phase);cos+=v*Math.cos(phase);}
    const magnitude=2*Math.hypot(sin,cos)/data.length;
    assert.ok(magnitude>.06,'real high-band tone survived bounded decimation');
    p.process([[samples]],[[new Float32Array(samples.length)]]);
    assert.equal(p.port.messages.length,1,'one outstanding frame only');
    h.send(p,{type:'credit',generation:3});
    p.process([[samples]],[[new Float32Array(samples.length)]]);
    assert.equal(p.port.messages.length,2);assert.equal(p.port.messages[1].dropped,1);
  }
});
test('wideband playback primes two packets, caps queue and reports underrun without stale replay',()=>{
  const h=harness(),p=h.create('takt-playback','pcmu16k40');
  h.send(p,{type:'roster',peers:[{userId:2,streamId:5,mic:true,gain:1}]});
  const frame=seq=>h.send(p,{type:'frame',userId:2,streamId:5,seq,at:h.context.currentTime,data:new Uint8Array(640).fill(0x80)});
  frame(0);
  let out=new Float32Array(128);p.process([],[[out]]);
  assert.ok(out.every(x=>x===0),'not yet primed');
  frame(1);p.process([],[[out]]);assert.ok(out.some(x=>x>.9),'two packets prime playback');
  for(let i=2;i<7;i++)frame(i);
  assert.equal(p.peers.get(2).queue.length,3,'bounded queue');
  h.advance(48000*.25);p.process([],[[out]]);
  assert.ok(out.every(x=>x===0),'stale speech never replayed');
  frame(7);frame(8);
  for(let i=0;i<34;i++){p.process([],[[out]]);h.advance(out.length);}
  assert.ok(p.underruns>0);assert.ok(out.every(x=>Math.abs(x)<.01),'gap fades to silence');
  h.send(p,{type:'clear'});p.process([],[[out]]);assert.ok(out.every(x=>x===0));
});
'use strict';

// G.711 μ-law, 8 kHz mono, exactly 320 samples (40 ms) per Takt packet.
const FRAME = 320;
const RATE = 8000;
const MAX_AGE = 0.16; // never replay speech queued for longer than 160 ms
const MAX_PEERS = 7;
const QUEUE = 3;

function pcmuEncode(value) {
  let sample = Math.max(-32768,Math.min(32767,Math.round(value * 32768)));
  const sign = sample < 0 ? 0x80 : 0;
  sample = Math.min(32635,Math.abs(sample)) + 0x84;
  let exp = 7;
  for (let mask = 0x4000; exp > 0 && !(sample & mask); mask >>= 1) exp--;
  return (~(sign | (exp << 4) | ((sample >> (exp + 3)) & 15))) & 255;
}
function pcmuDecode(byte) {
  const v = (~byte) & 255;
  const n = (((v & 15) << 3) + 0x84) << ((v >> 4) & 7);
  return (v & 0x80 ? 0x84 - n : n - 0x84) / 32768;
}

class TaktCapture extends AudioWorkletProcessor {
  constructor() {
    super();
    this.enabled = false;
    this.credit = false;
    this.generation = 0;
    this.reset();
    this.port.onmessage = ({data:m}) => {
      if (m?.type === 'start' && Number.isSafeInteger(m.generation)) {
        this.reset();
        this.generation = m.generation;
        this.enabled = true;
        this.credit = true;
      } else if (m?.type === 'stop') {
        this.enabled = false;
        this.credit = false;
        this.reset();
      } else if (m?.type === 'credit' && m.generation === this.generation && this.enabled) {
        this.credit = true;
      }
    };
  }
  reset() {
    this.samples = new Uint8Array(FRAME);
    this.used = 0;
    this.phase = 0;
    this.sum = 0;
  }
  process(inputs,outputs) {
    for (const bus of outputs) for (const channel of bus) channel.fill(0); // never play local mic
    if (!this.enabled) return true;
    const mono = inputs[0]?.[0];
    if (!mono?.length) return true;
    // Integrate fractional source intervals to average before decimation.
    // Handles 44.1/48/96 kHz without an unbounded sample buffer.
    const width = sampleRate / RATE;
    for (const raw of mono) {
      const value = Number.isFinite(raw) ? Math.max(-1,Math.min(1,raw)) : 0;
      let remaining = 1;
      while (remaining > 1e-8) {
        const part = Math.min(remaining,width-this.phase);
        this.sum += value * part;
        this.phase += part;
        remaining -= part;
        if (this.phase >= width - 1e-8) {
          this.samples[this.used++] = pcmuEncode(this.sum / width);
          this.phase = this.sum = 0;
          if (this.used === FRAME) {
            // At most one outstanding worklet -> main packet. If the UI or
            // network stalls, discard live audio rather than enqueueing it.
            if (this.credit) {
              this.credit = false;
              const encoded = this.samples;
              this.port.postMessage({type:'frame',generation:this.generation,data:encoded},[encoded.buffer]);
              this.samples = new Uint8Array(FRAME);
            }
            this.used = 0;
          }
        }
      }
    }
    return true;
  }
}

function validId(id) { return Number.isSafeInteger(id) && id > 0; }
function validStream(id) { return Number.isInteger(id) && id > 0 && id <= 0xffffffff; }
class TaktPlayback extends AudioWorkletProcessor {
  constructor() {
    super();
    this.peers = new Map();
    this.port.onmessage = ({data:m}) => {
      if (m?.type === 'roster') {
        this.updateRoster(m.peers);
        this.port.postMessage({type:'roster-ack'});
      } else if (m?.type === 'frame') {
        this.queueFrame(m);
        this.port.postMessage({type:'frame-ack'});
      } else if (m?.type === 'clear') this.peers.clear();
    };
  }
  updateRoster(rows) {
    if (!Array.isArray(rows) || rows.length > MAX_PEERS) return;
    const next = new Map();
    for (const row of rows) {
      if (!validId(row?.userId) || !validStream(row.streamId) || typeof row.mic !== 'boolean' ||
          !Number.isFinite(row.gain) || row.gain < 0 || row.gain > 2 || next.has(row.userId)) continue;
      let p = this.peers.get(row.userId);
      if (!p || p.streamId !== row.streamId || !row.mic || row.gain === 0 || !p.mic || p.gain === 0) {
        p = {streamId:row.streamId,queue:[],packet:null,pos:0,lastSeq:-1};
      }
      p.mic = row.mic;
      p.gain = row.gain;
      next.set(row.userId,p);
    }
    this.peers = next;
  }
  queueFrame(m) {
    const p = this.peers.get(m.userId);
    if (!p || !p.mic || p.gain === 0 || m.streamId !== p.streamId ||
        !Number.isInteger(m.seq) || m.seq < 0 || m.seq > 0xffffffff || m.seq <= p.lastSeq ||
        !(m.data instanceof Uint8Array) || m.data.length !== FRAME || !Number.isFinite(m.at) ||
        currentTime-m.at > MAX_AGE) return;
    p.lastSeq = m.seq;
    const pcm = new Float32Array(FRAME);
    for (let i=0;i<FRAME;i++) pcm[i] = pcmuDecode(m.data[i]);
    // Drop the oldest queued audio on overflow. The current packet and
    // queue together can never hold more than 160 ms per speaker.
    if (p.queue.length >= QUEUE) p.queue.shift();
    p.queue.push({pcm,at:currentFrame});
  }
  sample(p,frame) {
    const age = sampleRate * MAX_AGE;
    if (p.packet && frame-p.packet.at >= age) { p.packet=null; p.pos=0; }
    while (!p.packet && p.queue.length) {
      const next = p.queue.shift();
      if (frame-next.at < age) p.packet=next;
    }
    if (!p.packet) { p.pos=0; return 0; }
    const i = Math.min(FRAME-1,Math.floor(p.pos));
    const f = p.pos - i;
    const a = p.packet.pcm[i], b = p.packet.pcm[Math.min(FRAME-1,i+1)];
    const value = (a + (b-a)*f) * p.gain;
    p.pos += RATE/sampleRate;
    if (p.pos >= FRAME) {
      p.pos -= FRAME;
      p.packet = null;
    }
    return value;
  }
  process(_inputs,outputs) {
    const out = outputs[0]?.[0];
    if (!out) return true;
    for (let i=0;i<out.length;i++) {
      let mixed=0;
      for (const p of this.peers.values()) if (p.mic && p.gain > 0) mixed += this.sample(p,currentFrame+i);
      out[i] = Math.max(-1,Math.min(1,mixed)); // saturated sum, never integer wrap
    }
    return true;
  }
}
registerProcessor('takt-capture',TaktCapture);
registerProcessor('takt-playback',TaktPlayback);

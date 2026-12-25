// Account-scoped group voice over the existing HTTPS origin; no media is
// persisted. TLS protects transport, not against the operator of this server.
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { STATUS_CODES } from 'node:http';
import { performance } from 'node:perf_hooks';
import { WebSocketServer, WebSocket } from 'ws';
import { fail, RequestError } from './identity.mjs';

const voiceProtocols = new Map([[1,'takt.voice.pcmu.v1'],[2,'takt.voice.pcmu16.v2']]);
const protocolVersion = value => value===voiceProtocols.get(1)?1:value===voiceProtocols.get(2)?2:0;
const sampleBytes = version => version===2?640:320;
const browserProtocolPrefix = 'takt.voice.ticket.';
const maxRoom = 8, maxPeers = 16, maxTickets = 64, maxRateUsers = 512;
const ticketLifetime = 15, ticketRateWindow = 60, ticketRateMax = 10;
const maxPayload = 4096, audioHigh = 8192, controlHigh = 16384;
// Two full eight-person rooms: 16*7*25*(657+4) = 1,850,800 B/s.
// Reserve full voice capacity; visual traffic has its own lower ceiling.
const audioEgressBytes = 1875000, audioEgressBurst = 128*1024;
const sessionPattern = /^[A-Za-z0-9_-]{43}$/;
const voicePath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/voice$/;
export const ticketPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/voice-ticket$/;
const webVoicePath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/voice-web$/;
export const webTicketPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/voice-web-ticket$/;
const hash = value => createHash('sha256').update(value, 'ascii').digest('hex');
const validId = id => Number.isSafeInteger(id) && id > 0;
const roomKey = (cid, chid) => cid + ':' + chid;
const u32 = n => Number.isInteger(n) && n >= 0 && n <= 0xffffffff;
const bucket = (burst, rate) => ({tokens:burst, burst, rate, at:performance.now()});
function take(b,amount=1) {
  const now = performance.now();
  b.tokens = Math.min(b.burst, b.tokens + Math.max(0, now-b.at) * b.rate / 1000);
  b.at = now;
  if (b.tokens < amount) return false;
  b.tokens-=amount;
  return true;
}
export function singleVoiceHeader(req, name) {
  const values = req.headersDistinct[name];
  return values?.length === 1 ? values[0] : undefined;
}
// Require a unique Cookie header and a unique session cookie name. Neither
// cookie nor the ticket protocol token is retained beyond upgrade processing.
export function browserSessionCookie(req) {
  const cookie = singleVoiceHeader(req,'cookie');
  if (typeof cookie !== 'string') return;
  let session, seen = false;
  for (const raw of cookie.split(';')) {
    const part = raw.trim(), equals = part.indexOf('=');
    const name = (equals < 0 ? part : part.slice(0,equals)).trim();
    if (name !== '__Host-takt') continue;
    if (seen || !part.startsWith('__Host-takt=')) return;
    seen = true;
    session = part.slice('__Host-takt='.length);
    if (!sessionPattern.test(session)) return;
  }
  return session;
}
function browserToken(offer) {
  if (typeof offer !== 'string' || !offer.startsWith(browserProtocolPrefix)) return;
  const token = offer.slice(browserProtocolPrefix.length);
  return sessionPattern.test(token) ? token : undefined;
}
const trimOws = value => value.replace(/^[ \t]+|[ \t]+$/g,'');
function browserOfferVersion(offers) {
  if (typeof offers !== 'string') return 0;
  const entries = offers.split(',').map(trimOws);
  return entries.length===2 && browserToken(entries[1]) ? protocolVersion(entries[0]) : 0;
}

// G.711 waveform conversion only for mixed-version rooms. Same-version
// payloads are byte-exact. No sample history, assembly or replay queue.
const pcmuDecode = Int16Array.from({length:256},(_,byte)=>{
  const u=(~byte)&255, magnitude=(((u&15)<<3)+132)<<((u>>4)&7);
  return (u&128)?132-magnitude:magnitude-132;
});
function pcmuEncode(sample) {
  let value=Math.round(sample);
  const sign=value<0?128:0;
  value=Math.min(Math.abs(value),32635)+132;
  let exponent=7;
  for(let mask=0x4000;exponent>0&&!(value&mask);mask>>=1)exponent--;
  return (~(sign|(exponent<<4)|((value>>(exponent+3))&15)))&255;
}
// 23-tap Hamming-windowed low-pass (3.4kHz at 16kHz). A bounded
// per-packet edge clamp excludes previous speaker/mute/stream history.
const lowPass = Float64Array.from({length:23},(_,i)=>{
  const x=i-11, cutoff=3400/16000;
  return (x===0?2*cutoff:Math.sin(2*Math.PI*cutoff*x)/(Math.PI*x))*(0.54-0.46*Math.cos(2*Math.PI*i/22));
});
const gain=lowPass.reduce((a,b)=>a+b,0);
for(let i=0;i<lowPass.length;i++)lowPass[i]/=gain;
function convertPcmu(input,version,out) {
  if(version===1) {
    for(let i=0;i<320;i++) {
      out[2*i]=input[i];
      out[2*i+1]=pcmuEncode((pcmuDecode[input[i]]+pcmuDecode[input[Math.min(i+1,319)]])/2);
    }
  } else {
    const samples=Int16Array.from(input,b=>pcmuDecode[b]);
    for(let i=0;i<320;i++) {
      let sum=0;
      for(let j=0;j<23;j++)sum+=samples[Math.max(0,Math.min(639,2*i+j-11))]*lowPass[j];
      out[i]=pcmuEncode(sum);
    }
  }
}
function sameSession(cookie, record) {
  return typeof cookie === 'string' && timingSafeEqual(
    Buffer.from(hash(cookie),'hex'), Buffer.from(record.sessionHash,'hex'));
}
function closeReason(err) {
  if (err instanceof RequestError && err.message === 'session') return 'session';
  if (err instanceof RequestError && err.message === 'not_found') return 'not_found';
  return 'internal';
}
function rejectUpgrade(socket, status, code) {
  const bytes = Buffer.from(JSON.stringify({error:code}));
  if (!socket.destroyed && socket.writable) {
    socket.end('HTTP/1.1 ' + status + ' ' + (STATUS_CODES[status] ?? 'Error') +
      '\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/json; charset=utf-8' +
      '\r\nContent-Length: ' + bytes.length + '\r\n\r\n' + bytes.toString('utf8'));
    const timer = setTimeout(() => socket.destroy(), 1000);
    timer.unref();
  }
}

// This object only belongs to one Accounts service process. Runtime state is
// deliberately bounded and ephemeral (including admission and roster state).
export function communityVoice(store, origin) {
  const url = new URL(origin);
  const active = new Map(); // authenticated userId -> peer
  const rooms = new Map(); // verified communityId:channelId -> Set(peer)
  const tickets = new Map(); // ticket SHA-256 -> session hash and exact target
  const rates = new Map();
  const egress=bucket(audioEgressBurst,audioEgressBytes);
  let nextStream = 1, stopped = false, timer;
  const wss = new WebSocketServer({
    noServer:true, clientTracking:false, autoPong:false, perMessageDeflate:false, maxPayload,
    handleProtocols: protocols => {
      // ws receives the ordered, parsed protocol set; select only the
      // canonical identifier, NEVER echo the admission token.
      const offers=[...protocols];
      return protocolVersion(offers[0]) &&
        (offers.length===1 || (offers.length===2 && browserToken(offers[1]))) ? offers[0] : false;
    },
  });

  // Global owner can administrate but cannot silently join a voice channel.
  // Match the established community text rule: actual enabled membership.
  function authorize(actor, cid, chid) {
    if (!validId(actor.id) || !validId(cid) || !validId(chid)) fail(400, 'invalid_request');
    const permitted = store.db.prepare(`SELECT 1 FROM channels c
      JOIN community_members m ON m.community_id=c.community_id
      JOIN users u ON u.id=m.user_id AND u.disabled=0
      WHERE c.community_id=? AND c.id=? AND c.kind='voice' AND m.user_id=?`)
      .get(cid, chid, actor.id);
    if (!permitted) fail(404, 'not_found');
  }
  function capacity(userId, key) {
    if (active.has(userId)) fail(409, 'voice_busy');
    if ((rooms.get(key)?.size ?? 0) >= maxRoom) fail(409, 'voice_full');
    if (stopped || active.size >= maxPeers || nextStream > 0xffffffff) fail(503, 'voice_unavailable');
  }
  function expired(ticket) {
    return store.now() >= ticket.expiresAt || performance.now() >= ticket.deadline;
  }
  function prune() {
    const at = performance.now();
    for (const [k,v] of tickets) if (expired(v)) tickets.delete(k);
    for (const [id,v] of rates) if (at >= v.until) rates.delete(id);
  }
  function issue(actor, token, cid, chid, transport='native', version=1) {
    // API caller authenticated actor within the current SQLite transaction.
    if (!store.db.isTransaction) throw new Error('Voice ticket needs a transaction');
    if ((transport !== 'native' && transport !== 'web') || !voiceProtocols.has(version)) fail(400,'invalid_request');
    authorize(actor, cid, chid);
    const key = roomKey(cid, chid);
    capacity(actor.id,key);
    prune();
    const at = performance.now();
    let rate = rates.get(actor.id);
    if (!rate) {
      if (rates.size >= maxRateUsers) fail(503, 'voice_unavailable');
      rate = {count:0, until:at + ticketRateWindow * 1000};
      rates.set(actor.id, rate);
    }
    if (rate.count >= ticketRateMax) fail(429,'voice_limited');
    rate.count++;
    // Each account may hold only its latest pending ticket.
    for (const [k,v] of tickets) if (v.userId === actor.id) tickets.delete(k);
    if (tickets.size >= maxTickets) fail(503, 'voice_unavailable');
    const ticket = randomBytes(32).toString('base64url');
    tickets.set(hash(ticket), {
      sessionHash:hash(token), userId:actor.id, cid, chid, key, transport, version,
      expiresAt:store.now()+ticketLifetime, deadline:at+ticketLifetime*1000,
    });
    return {ticket,expiresIn:ticketLifetime,...(version===2?{version:2}:{})};
  }
  function validateRecord(record, touch = false) {
    const actor = store.authenticateHash(record.sessionHash,touch);
    if (actor.id !== record.userId) fail(401,'session');
    authorize(actor,record.cid,record.chid);
    return actor;
  }
  function participants(key) {
    return [...(rooms.get(key) ?? [])]
      .sort((a,b)=>a.userId-b.userId)
      .map(p=>({userId:p.userId,streamId:p.streamId,username:p.username,mic:p.mic}));
  }
  function current(peer) { return active.get(peer.userId) === peer; }
  function closeSocket(peer, code, reason, immediate = false) {
    if (peer.ws.readyState === WebSocket.CLOSED) return;
    if (immediate || peer.ws.bufferedAmount > controlHigh) {
      peer.ws.terminate();
      return;
    }
    try { peer.ws.close(code,reason); }
    catch { peer.ws.terminate(); }
    setTimeout(() => {
      if (peer.ws.readyState !== WebSocket.CLOSED) peer.ws.terminate();
    }, 1000).unref();
  }
  // Remove from routing before any socket close or roster notification. No
  // subsequent event can forward from/to an evicted peer, even if close stalls.
  function detach(peer) {
    if (!current(peer)) return false;
    active.delete(peer.userId);
    const set = rooms.get(peer.key);
    set.delete(peer);
    if (!set.size) rooms.delete(peer.key);
    return true;
  }
  function evict(peer, code=1008, reason='protocol', immediate=false, announce=true) {
    if (!detach(peer)) return;
    closeSocket(peer,code,reason,immediate);
    if (announce) publish(peer.key);
  }
  function send(peer, payload, binary = false) {
    if (!current(peer) || peer.ws.readyState !== WebSocket.OPEN) return false;
    if (peer.ws.bufferedAmount + Buffer.byteLength(payload) > controlHigh) return false;
    try {
      peer.ws.send(payload,{binary,compress:false}, error => {
        if (error) evict(peer,1011,'internal',true);
      });
      return true;
    } catch {
      return false;
    }
  }
  // Full snapshots avoid drift. If any recipient cannot accept a control
  // frame, remove it and publish a corrected snapshot to all remaining peers.
  function publish(key, except) {
    for (;;) {
      const set = rooms.get(key);
      if (!set?.size) return;
      const body = JSON.stringify({type:'roster',participants:participants(key)});
      let removed = false;
      for (const peer of set) {
        if (peer === except) continue;
        if (!send(peer,body)) {
          evict(peer,1008,'slow',true,false);
          removed = true;
        }
      }
      if (!removed) return;
      except = undefined;
    }
  }
  function control(peer, data) {
    if (!take(peer.controls)) return evict(peer,1008,'limited');
    let body;
    try { body = JSON.parse(data.toString('utf8')); }
    catch { return evict(peer,1008,'protocol'); }
    if (!body || typeof body !== 'object' || Array.isArray(body) ||
        Object.keys(body).length !== 2) return evict(peer,1008,'protocol');
    if (body.type === 'pong' && Object.hasOwn(body,'n') && u32(body.n)) {
      if (!peer.ping || peer.ping.n !== body.n) return evict(peer,1008,'protocol');
      peer.ping = null;
      peer.nextPing = performance.now()+10000;
      return;
    }
    if (body.type !== 'mic' || !Object.hasOwn(body,'enabled') ||
        typeof body.enabled !== 'boolean') return evict(peer,1008,'protocol');
    try { store.transaction(() => validateRecord(peer,true)); }
    catch (error) {
      const reason=closeReason(error);
      return evict(peer,reason==='internal'?1011:1008,reason,peer.ws.bufferedAmount>0);
    }
    // Explicit mic controls are the only media-side user interaction
    // that refreshes the session's idle deadline. Audio/pong never does.
    peer.mic = body.enabled;
    publish(peer.key);
  }
  function audio(peer,data) {
    if (data.length !== 5+sampleBytes(peer.version) || data[0] !== 1) return evict(peer,1008,'protocol');
    if (!take(peer.audio)) return evict(peer,1008,'limited');
    const seq = data.readUInt32BE(1);
    if (seq <= peer.lastSeq) return evict(peer,1008,'protocol');
    peer.lastSeq = seq;
    if (!peer.mic) return; // no speech while muted, even from a modified client
    // At most two allocations and one conversion per input frame.
    const packets=new Map(), input=data.subarray(5);
    function packet(version) {
      if(packets.has(version))return packets.get(version);
      const out=Buffer.allocUnsafe(17+sampleBytes(version));
      out[0]=2;out.writeBigUInt64BE(BigInt(peer.userId),1);
      out.writeUInt32BE(peer.streamId,9);out.writeUInt32BE(seq,13);
      if(version===peer.version)input.copy(out,17);
      else convertPcmu(input,peer.version,out.subarray(17));
      packets.set(version,out);return out;
    }
    const destinations=[...(rooms.get(peer.key)??[])].filter(p=>p!==peer);
    for(let n=0;n<destinations.length;n++) {
      const dest=destinations[(n+seq%destinations.length)%destinations.length];
      if(!current(peer))break;
      if(!current(dest))continue;
      if(dest.ws.bufferedAmount>controlHigh){evict(dest,1008,'slow',true);continue;}
      const length=17+sampleBytes(dest.version);
      // Fanout-accounted ceiling; never delay or queue speech. Normal
      // full-capacity 25fps voice fits this budget; excess bursts drop.
      if(dest.ws.bufferedAmount+length>audioHigh||!take(egress,length+4))continue;
      if(!send(dest,packet(dest.version),true))evict(dest,1008,'slow',true);
    }
  }
  function attachPeer(ws, record, actor) {
    const peer = {
      ...record, ws, username:actor.username, streamId:nextStream++, mic:false,
      lastSeq:-1, audio:bucket(8,25), controls:bucket(8,4),
      ping:null, pingNumber:0, nextPing:performance.now()+10000,
    };
    active.set(peer.userId,peer);
    if (!rooms.has(peer.key)) rooms.set(peer.key,new Set());
    rooms.get(peer.key).add(peer);
    ws.on('message',(data,isBinary) => {
      if (!current(peer)) return;
      if (!Buffer.isBuffer(data)) return evict(peer,1008,'protocol');
      if (isBinary) audio(peer,data); else control(peer,data);
    });
    // RFC pings/pongs bypass the application message event. Bound them too;
    // automatic pong is disabled so a frame flood cannot build a reply queue.
    ws.on('ping',data=>{
      if (!current(peer)) return;
      if (!take(peer.controls)) return evict(peer,1008,'limited');
      if (ws.bufferedAmount+data.length+2 > controlHigh)
        return evict(peer,1008,'slow',true);
      try { ws.pong(data,false,err=>{if(err)evict(peer,1011,'internal',true);}); }
      catch { evict(peer,1011,'internal',true); }
    });
    ws.on('pong',()=>{
      if (current(peer) && !take(peer.controls)) evict(peer,1008,'limited');
    });
    ws.on('error',()=>{
      // ws may already be sending 1009 for oversized input. Don't abort it.
      if (!detach(peer)) return;
      if (ws.readyState === WebSocket.OPEN) closeSocket(peer,1011,'internal');
      else setTimeout(()=>{if(ws.readyState!==WebSocket.CLOSED) ws.terminate();},1000).unref();
      publish(peer.key);
    });
    ws.on('close',()=>{
      if (detach(peer)) publish(peer.key);
    });
    const ready = JSON.stringify({
      type:'ready',version:peer.version,communityId:peer.cid,channelId:peer.chid,
      selfId:peer.userId,selfStreamId:peer.streamId,codec:peer.version===2?'pcmu16k40':'pcmu8k40',
      participants:participants(peer.key),
    });
    if (!send(peer,ready)) return evict(peer,1011,'internal',true);
    publish(peer.key,peer);
  }
  function upgrade(req,socket,head) {
    socket.on('error',()=>{}); // fixed failures only; never print request data
    try {
      if (stopped) fail(503,'voice_unavailable');
      const host = url.port === '0' ? url.hostname+':'+req.socket.localPort : url.host;
      // Exact site binding precedes ticket consumption. A malicious site
      // must not be able to use OR burn someone else's ticket.
      if (singleVoiceHeader(req,'host') !== host ||
          singleVoiceHeader(req,'origin') !== 'https://'+host ||
          (req.headers['sec-fetch-site'] !== undefined &&
           singleVoiceHeader(req,'sec-fetch-site') !== 'same-origin')) fail(403,'forbidden');
      const webMatch = req.method === 'GET' && webVoicePath.exec(req.url);
      const nativeMatch = req.method === 'GET' && voicePath.exec(req.url);
      const web = Boolean(webMatch);
      const match = webMatch || nativeMatch;
      if (!match) fail(404,'not_found');
      const cid = Number(match[1]), chid = Number(match[2]);
      if (!validId(cid) || !validId(chid)) fail(400,'invalid_request');
      let record, offeredVersion;
      if (web) {
        const values = req.headersDistinct['sec-websocket-protocol'] ?? [];
        const offers = singleVoiceHeader(req,'sec-websocket-protocol');
        offeredVersion = browserOfferVersion(offers);
        // Consume all identifiable credentials in a syntactically malformed
        // offer as well. A rejected/duplicate/reordered attempt cannot retry.
        // Header size is already capped by the HTTPS server.
        const candidates = new Set(values.flatMap(value=>value.split(','))
          .map(p=>browserToken(trimOws(p))).filter(Boolean));
        for (const token of candidates) {
          const digest = hash(token);
          const pending = tickets.get(digest);
          tickets.delete(digest);
          if (offeredVersion) record=pending;
        }
        if (!offeredVersion || req.headers.authorization !== undefined ||
            req.headers['x-takt'] !== undefined) fail(400,'invalid_request');
      } else {
        if (singleVoiceHeader(req,'x-takt') !== '1') fail(403,'forbidden');
        const raw = singleVoiceHeader(req,'authorization');
        if (typeof raw !== 'string' || !raw.startsWith('TaktVoice ') ||
            !sessionPattern.test(raw.slice(10))) fail(401,'session');
        const digest = hash(raw.slice(10));
        record = tickets.get(digest);
        tickets.delete(digest);
        offeredVersion=protocolVersion(singleVoiceHeader(req,'sec-websocket-protocol'));
      }
      if (!record || expired(record) || record.cid !== cid || record.chid !== chid ||
          record.transport !== (web?'web':'native') || (offeredVersion && record.version!==offeredVersion)) fail(401,'session');
      // A second login of the same user is NOT the same session. Browser
      // admission requires this exact cookie's session hash, constant-time.
      if (web && !sameSession(browserSessionCookie(req),record)) fail(401,'session');
      if (record.revoked) fail(record.revoked==='session'?401:record.revoked==='not_found'?404:503, record.revoked==='internal'?'voice_unavailable':record.revoked);
      const wsKey = singleVoiceHeader(req,'sec-websocket-key');
      if (!offeredVersion ||
          singleVoiceHeader(req,'upgrade')?.toLowerCase() !== 'websocket' ||
          !singleVoiceHeader(req,'connection')?.toLowerCase().split(',').some(s=>s.trim()==='upgrade') ||
          singleVoiceHeader(req,'sec-websocket-version') !== '13' ||
          typeof wsKey !== 'string' || !/^[A-Za-z0-9+/]{22}==$/.test(wsKey) ||
          (!web && req.headers.cookie !== undefined)) fail(400,'invalid_request');
      // No await: consume, recheck access/capacity and attach are synchronous
      // on the same service loop, preserving the revocation ordering.
      const actor = store.transaction(() => validateRecord(record));
      capacity(actor.id,record.key);
      wss.handleUpgrade(req,socket,head,ws=>attachPeer(ws,record,actor));
    } catch (error) {
      const known = error instanceof RequestError;
      rejectUpgrade(socket,known?error.status:500,known?error.message:'internal');
    }
  }
  // Called synchronously after account/group mutation commits. Watchdog also
  // handles idle/absolute expiry, database-worker changes and ping liveness.
  function revalidateAll() {
    if (stopped) return;
    prune();
    for (const record of tickets.values()) {
      if (record.revoked) continue;
      try { validateRecord(record); }
      catch (error) { record.revoked=closeReason(error); }
    }
    for (const peer of active.values()) {
      try { validateRecord(peer); }
      catch (error) {
        const reason=closeReason(error);
        evict(peer,reason==='internal'?1011:1008,reason,peer.ws.bufferedAmount>0);
      }
    }
  }
  function sweep() {
    revalidateAll();
    const at = performance.now();
    for (const peer of active.values()) {
      if (peer.ping) {
        if (at - peer.ping.sent >= 20000) evict(peer,1008,'slow');
      } else if (at >= peer.nextPing) {
        const n = peer.pingNumber++ >>> 0;
        peer.ping = {n,sent:at};
        if (!send(peer,JSON.stringify({type:'ping',n}))) evict(peer,1008,'slow',true);
      }
    }
  }
  function attach(server,media) {
    // Each authorized channel has an independent WSS transport. Route exact
    // media paths first, preserving native/web voice paths and audio limits.
    server.on('upgrade',(req,socket,head)=>{
      if(media?.matches(req.url))media.upgrade(req,socket,head);
      else upgrade(req,socket,head);
    });
    media?.startWatchdog();
    timer=setInterval(sweep,1000);
    timer.unref();
    // HTTP closeAllConnections() does not close upgraded WebSockets.
    const close=server.close;
    server.close=function(...args) {
      media?.shutdown();
      shutdown();
      return close.apply(this,args);
    };
  }
  function shutdown() {
    if (stopped) return;
    stopped=true;
    clearInterval(timer);
    tickets.clear();
    rates.clear();
    for (const peer of active.values()) evict(peer,1000,'',true,false);
    wss.close();
  }
  return {issue,attach,revalidateAll,shutdown};
}

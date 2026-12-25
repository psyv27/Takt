// Independent camera/screen JPEG room over the existing Accounts HTTPS origin.
// No recording or OS input: optional assistance is pointer annotation only.
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { STATUS_CODES } from 'node:http';
import { performance } from 'node:perf_hooks';
import { WebSocketServer, WebSocket } from 'ws';
import { fail, RequestError } from './identity.mjs';

const mediaProtocols=new Map([[1,'takt.media.jpeg.v1'],[2,'takt.media.jpeg.v2'],[3,'takt.media.jpeg.control.v3']]);
const protocolVersion=value=>value===mediaProtocols.get(1)?1:value===mediaProtocols.get(2)?2:value===mediaProtocols.get(3)?3:0;
const browserProtocolPrefix = 'takt.media.ticket.';
const maxRoom = 8, maxPeers = 16, maxTickets = 64, maxRateUsers = 512;
const ticketLifetime = 15, ticketRateWindow = 60, ticketRateMax = 10;
// The v1 limits remain unchanged, including websocket parser maxPayload.
const profiles=new Map([
  ['legacy',{edge:960,area:518400,fps:5,maxFrame:49152,bytes:80*1024}],
  ['motion',{edge:960,area:518400,fps:12,maxFrame:65536,bytes:160*1024}],
  ['screen',{edge:1280,area:921600,fps:8,maxFrame:98304,bytes:160*1024}],
]);
const maxFrameFor=version=>version>=2?98304:49152;
const frameHighFor=peer=>peer.version>=2?98331:65536;
const controlHighFor=peer=>peer.version>=2?114688:98304;
const maxStreams=2, aggregateBytes=768*1024;
const maxControl=1024;
const sessionPattern = /^[A-Za-z0-9_-]{43}$/;
const mediaPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/media$/;
export const mediaTicketPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/media-ticket$/;
const webMediaPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/media-web$/;
export const mediaWebTicketPath = /^\/api\/communities\/([1-9][0-9]{0,15})\/channels\/([1-9][0-9]{0,15})\/media-web-ticket$/;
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
function singleVoiceHeader(req, name) {
  const values = req.headersDistinct[name];
  return values?.length === 1 ? values[0] : undefined;
}
// Require a unique Cookie header and a unique session cookie name. Neither
// cookie nor the ticket protocol token is retained beyond upgrade processing.
function browserSessionCookie(req) {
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
export function communityMedia(store, origin) {
  const url = new URL(origin);
  const active = new Map(); // authenticated userId -> peer
  const rooms = new Map(); // verified communityId:channelId -> Set(peer)
  const tickets = new Map(); // ticket SHA-256 -> session hash and exact target
  const rates = new Map();
  const streams=new Map();
  const publishing=new Set(), dirty=new Set();
  const egress=bucket(256*1024,aggregateBytes);
  let nextStream=1,nextRequest=1,nextGrant=1,stopped=false,timer;
  const sockets=new Map([...mediaProtocols].map(([version,canonical])=>[version,new WebSocketServer({
    noServer:true, clientTracking:false, autoPong:false, perMessageDeflate:false,
    maxPayload:maxFrameFor(version)+9,
    handleProtocols:protocols=>{
      // Select only the exact ticket-bound canonical version, never the
      // admission token. The v1 WS parser retains its lower payload cap.
      const offers=[...protocols];
      return offers[0]===canonical &&
        (offers.length===1 || (offers.length===2 && browserToken(offers[1]))) ? canonical : false;
    },
  })]));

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
    if (active.has(userId)) fail(409, 'media_busy');
    if ((rooms.get(key)?.size ?? 0) >= maxRoom) fail(409, 'media_full');
    if (stopped || active.size >= maxPeers) fail(503, 'media_unavailable');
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
    if (!store.db.isTransaction) throw new Error('Media ticket needs a transaction');
    if ((transport !== 'native' && transport !== 'web') || !mediaProtocols.has(version)) fail(400,'invalid_request');
    authorize(actor, cid, chid);
    const key = roomKey(cid, chid);
    capacity(actor.id,key);
    prune();
    const at = performance.now();
    let rate = rates.get(actor.id);
    if (!rate) {
      if (rates.size >= maxRateUsers) fail(503, 'media_unavailable');
      rate = {count:0, until:at + ticketRateWindow * 1000};
      rates.set(actor.id, rate);
    }
    if (rate.count >= ticketRateMax) fail(429,'media_limited');
    rate.count++;
    // Each account may hold only its latest pending ticket.
    for (const [k,v] of tickets) if (v.userId === actor.id) tickets.delete(k);
    if (tickets.size >= maxTickets) fail(503, 'media_unavailable');
    const ticket = randomBytes(32).toString('base64url');
    tickets.set(hash(ticket), {
      sessionHash:hash(token), userId:actor.id, cid, chid, key, transport, version,
      expiresAt:store.now()+ticketLifetime, deadline:at+ticketLifetime*1000,
    });
    return {ticket,expiresIn:ticketLifetime,...(version>=2?{version}:{})};
  }
  function validateRecord(record, touch = false) {
    const actor = store.authenticateHash(record.sessionHash,touch);
    if (actor.id !== record.userId) fail(401,'session');
    authorize(actor,record.cid,record.chid);
    return actor;
  }
  // Sender dimensions are declared once per start, then verified against
  // actual SOF0. Only baseline single-scan JPEG without arbitrary metadata is
  // accepted; the server never decodes raster pixels or stores image bytes.
  function dimensions(width,height,limits) {
    return Number.isInteger(width) && Number.isInteger(height) &&
      width>0 && height>0 && width<=limits.edge && height<=limits.edge && width*height<=limits.area;
  }
  function jpeg(data,width,height,maxFrame) {
    if (data.length<32 || data.length>maxFrame || data[0]!==0xff || data[1]!==0xd8 ||
        data.at(-2)!==0xff || data.at(-1)!==0xd9) return false;
    let pos=2, ids=null, quant=false,huffman=false;
    while (pos<data.length-2) {
      if(data[pos++]!==0xff)return false;
      while(data[pos]===0xff)pos++;
      const marker=data[pos++];
      if(pos+2>data.length)return false;
      const len=data.readUInt16BE(pos);
      if(len<2||pos+len>data.length-2)return false;
      const body=data.subarray(pos+2,pos+len);
      pos+=len;
      if(marker===0xe0) {
        // JFIF with no embedded thumbnail. No EXIF/ICC/custom APP blocks.
        if(body.length!==14||body.subarray(0,5).toString('latin1')!=='JFIF\x00'||
           body[7]>2||body[12]!==0||body[13]!==0)return false;
      } else if(marker===0xee) {
        // Fixed Adobe color-transform marker used by some baseline encoders.
        if(body.length!==12||body.subarray(0,5).toString('ascii')!=='Adobe'||body[11]>2)return false;
      } else if(marker===0xdb) {
        if(!body.length||body.length%65!==0)return false;
        for(let n=0;n<body.length;n+=65) {
          if(body[n]>3||body.subarray(n+1,n+65).includes(0))return false;
        }
        quant=true;
      } else if(marker===0xc4) {
        let n=0;
        while(n<body.length) {
          if(n+17>body.length||(body[n]>>4)>1||(body[n]&15)>3)return false;
          let total=0;for(let i=1;i<=16;i++)total+=body[n+i];
          if(!total||total>256||n+17+total>body.length)return false;
          n+=17+total;
        }
        if(!n)return false;huffman=true;
      } else if(marker===0xc0) {
        if(ids||body.length<9||body[0]!==8||
           body.readUInt16BE(1)!==height||body.readUInt16BE(3)!==width)return false;
        const count=body[5];
        if((count!==1&&count!==3)||body.length!==6+3*count)return false;
        ids=new Set();
        for(let n=6;n<body.length;n+=3) {
          const h=body[n+1]>>4,v=body[n+1]&15;
          if(ids.has(body[n])||h<1||h>4||v<1||v>4||body[n+2]>3)return false;
          ids.add(body[n]);
        }
      } else if(marker===0xdd) {
        if(body.length!==2)return false;
      } else if(marker===0xda) {
        if(!ids||!quant||!huffman||body.length<6||body[0]!==ids.size||
           body.length!==4+2*ids.size)return false;
        const selectors=new Set();
        for(let n=1;n<1+2*ids.size;n+=2) {
          if(!ids.has(body[n])||selectors.has(body[n])||(body[n+1]>>4)>3||(body[n+1]&15)>3)return false;
          selectors.add(body[n]);
        }
        if(body.at(-3)!==0||body.at(-2)!==63||body.at(-1)!==0)return false;
        let entropy=false;
        while(pos<data.length) {
          if(data[pos++]!==0xff){entropy=true;continue;}
          while(data[pos]===0xff)pos++;
          const next=data[pos++];
          if(next===0){entropy=true;continue;}
          if(next>=0xd0&&next<=0xd7)continue;
          return next===0xd9&&entropy&&pos===data.length;
        }
        return false;
      } else return false;
    }
    return false;
  }
  function fields(data,...keys) {
    return data && typeof data==='object' && !Array.isArray(data) &&
      Object.keys(data).length===keys.length && keys.every(k=>Object.hasOwn(data,k));
  }
  function positiveU32(n) { return u32(n)&&n>0; }
  function nowDeadline(seconds) {
    return {expiresAt:store.now()+seconds,deadline:performance.now()+seconds*1000};
  }
  function visibleTo(peer,source) {
    return source?.owner.key===peer.key&&(peer.version>=2||source.profile==='legacy');
  }
  function snapshot(peer) {
    const participants=[...(rooms.get(peer.key)??[])].sort((a,b)=>a.userId-b.userId)
      .map(p=>({userId:p.userId,username:p.username}));
    const visible=[...streams.values()].filter(s=>visibleTo(peer,s))
      .sort((a,b)=>a.streamId-b.streamId)
      .map(s=>({streamId:s.streamId,ownerId:s.owner.userId,kind:s.kind,width:s.width,height:s.height,
        fps:s.fps,controlCapable:s.controlCapable,controllerId:s.grant?.mode==='pointer'?s.grant.controller.userId:0,
        ...(peer.version>=2?{profile:s.profile}:{}),
        ...(peer.version===3?{desktopCapable:s.desktopCapable,
          desktopControllerId:s.grant?.mode==='desktop'?s.grant.controller.userId:0,
          desktopArmed:s.grant?.mode==='desktop'&&s.grant.armed===true}:{})}));
    return {participants,streams:visible};
  }
  function current(peer){return active.get(peer.userId)===peer;}
  function send(peer,payload,binary=false) {
    if(!current(peer)||peer.ws.readyState!==WebSocket.OPEN||
       peer.ws.bufferedAmount+Buffer.byteLength(payload)>controlHighFor(peer))return false;
    try {
      peer.ws.send(payload,{binary,compress:false},err=>{if(err)evict(peer,1011,'internal',true);});
      return true;
    } catch {return false;}
  }
  function notice(peer,obj) {
    if(!current(peer))return false;
    if(send(peer,JSON.stringify(obj)))return true;
    evict(peer,1008,'slow',true);
    return false;
  }
  function error(peer,code){notice(peer,{type:'error',code});}
  function closeSocket(peer,code,reason,immediate=false) {
    if(peer.ws.readyState===WebSocket.CLOSED)return;
    if(immediate||peer.ws.bufferedAmount>controlHighFor(peer)){peer.ws.terminate();return;}
    try{peer.ws.close(code,reason);}catch{peer.ws.terminate();}
    setTimeout(()=>{if(peer.ws.readyState!==WebSocket.CLOSED)peer.ws.terminate();},1000).unref();
  }
  function publish(key) {
    if(publishing.has(key)){dirty.add(key);return;}
    publishing.add(key);
    try {
      do {
        dirty.delete(key);
        const set=rooms.get(key);
        if(!set?.size)break;
        const bodies=new Map();
        for(const peer of set) {
          if(!bodies.has(peer.version))bodies.set(peer.version,JSON.stringify({type:'roster',...snapshot(peer)}));
          if(!send(peer,bodies.get(peer.version)))evict(peer,1008,'slow',true);
        }
      }while(dirty.has(key));
    } finally {publishing.delete(key);dirty.delete(key);}
  }
  function deny(source,reason) {
    const pending=source.pending;
    if(!pending)return;
    source.pending=null;
    const msg={type:pending.mode==='desktop'?'desktop.denied':'control.denied',
      streamId:source.streamId,requestId:pending.requestId,reason};
    notice(source.owner,msg);notice(pending.requester,msg);
  }
  function revoke(source,reason) {
    const grant=source.grant;
    if(!grant)return;
    source.grant=null; // invalidate before notifications or any subsequent input
    const desktop=grant.mode==='desktop';
    const msg={type:desktop?'desktop.revoked':'control.revoked',streamId:source.streamId,grantId:grant.grantId,reason};
    // Terminate an owner with queued data on desktop revocation rather than
    // put the invalidation behind potentially stale input. In-flight network
    // bytes cannot be recalled; owner also enforces a local grant deadline.
    if(desktop&&current(source.owner)&&source.owner.ws.bufferedAmount>0)evict(source.owner,1008,'slow',true);
    else notice(source.owner,msg);
    notice(grant.controller,msg);
  }
  function stopSource(source,reason) {
    if(streams.get(source.streamId)!==source)return false;
    streams.delete(source.streamId);
    source.owner.source=null;
    for(const peer of rooms.get(source.owner.key)??[])peer.watching.delete(source.streamId);
    deny(source,reason);revoke(source,reason);
    return true;
  }
  function detach(peer,reason) {
    if(!current(peer))return false;
    active.delete(peer.userId);
    const set=rooms.get(peer.key);
    set.delete(peer);
    if(!set.size)rooms.delete(peer.key);
    if(peer.source)stopSource(peer.source,reason);
    for(const source of streams.values()) {
      if(source.pending?.requester===peer)deny(source,reason);
      if(source.grant?.controller===peer)revoke(source,reason);
    }
    peer.watching.clear();
    return true;
  }
  function evict(peer,code=1008,reason='protocol',immediate=false,announce=true) {
    if(!detach(peer,['session','not_found','internal'].includes(reason)?'access':'left'))return;
    closeSocket(peer,code,reason,immediate);
    if(announce)publish(peer.key);
  }
  function checkActor(peer,touch=true) {
    try{store.transaction(()=>validateRecord(peer,touch));return true;}
    catch(err){
      const reason=closeReason(err);
      evict(peer,reason==='internal'?1011:1008,reason,peer.ws.bufferedAmount>0);
      return false;
    }
  }
  function target(peer,id) {
    const source=streams.get(id);
    return visibleTo(peer,source)?source:undefined;
  }
  function start(peer,body) {
    const v2=peer.version>=2,v3=peer.version===3,profile=v2?body.profile:'legacy',limits=profiles.get(profile);
    const desktopCapable=v3?body.desktopCapable:false;
    const keys=['type','kind','width','height','fps','controlCapable'];
    if(v2)keys.push('profile');
    if(v3)keys.push('desktopCapable');
    if(!fields(body,...keys)||!limits||!['camera','screen'].includes(body.kind)||
       (profile==='screen'&&body.kind!=='screen')||!dimensions(body.width,body.height,limits)||
       !Number.isInteger(body.fps)||body.fps<1||body.fps>limits.fps||
       typeof body.controlCapable!=='boolean'||(body.kind!=='screen'&&body.controlCapable)||
       typeof desktopCapable!=='boolean'||(desktopCapable&&(peer.transport!=='native'||body.kind!=='screen'||!body.controlCapable)))
      return error(peer,'invalid_request');
    if(peer.source)return error(peer,'media_busy');
    if(!checkActor(peer))return;
    const ownRoom=[...streams.values()].filter(s=>s.owner.key===peer.key);
    if(streams.size>=maxStreams||ownRoom.length>=2||
       (body.kind==='screen'&&ownRoom.some(s=>s.kind==='screen')))return error(peer,'media_full');
    if(nextStream>0xffffffff)return error(peer,'media_unavailable');
    const source={owner:peer,streamId:nextStream++,kind:body.kind,width:body.width,height:body.height,
      fps:body.fps,controlCapable:body.controlCapable,desktopCapable,lastSeq:-1,profile,limits,
      frames:bucket(2,body.fps),bytes:bucket(2*limits.maxFrame,limits.bytes),
      egress:bucket(128*1024,aggregateBytes),deliveryCursor:0,pending:null,grant:null};
    peer.source=source;streams.set(source.streamId,source);
    notice(peer,{type:'started',streamId:source.streamId,kind:source.kind,width:source.width,height:source.height,fps:source.fps,
      ...(v2?{profile}:{}),...(v3?{desktopCapable}:{})});
    publish(peer.key);
  }
  function stop(peer,body) {
    if(!fields(body,'type','streamId')||!positiveU32(body.streamId))return error(peer,'invalid_request');
    if(peer.source?.streamId!==body.streamId)return error(peer,'not_granted');
    if(!checkActor(peer))return;
    stopSource(peer.source,'stopped');
    notice(peer,{type:'stopped',streamId:body.streamId});
    publish(peer.key);
  }
  function watch(peer,body) {
    if(!fields(body,'type','streamId','enabled')||!positiveU32(body.streamId)||typeof body.enabled!=='boolean')
      return error(peer,'invalid_request');
    const source=target(peer,body.streamId);
    if(!source||source.owner===peer)return error(peer,'not_found');
    if(!checkActor(peer))return;
    if(body.enabled) {
      if(notice(peer,{type:'watching',streamId:body.streamId,enabled:true}))
        peer.watching.add(body.streamId);
    } else {
      peer.watching.delete(body.streamId);
      if(source.pending?.requester===peer)deny(source,'unwatch');
      if(source.grant?.controller===peer){revoke(source,'unwatch');publish(peer.key);}
      notice(peer,{type:'watching',streamId:body.streamId,enabled:false});
    }
  }
  const assistPrefix=mode=>mode==='desktop'?'desktop':'control';
  function desktopBusy(peer,except) {
    // Do not allow a peer to remotely control or be controlled by two
    // independent desktop grants (including pending/unarmed requests).
    for(const source of streams.values()) {
      if(source===except)continue;
      if(source.pending?.mode==='desktop'&&(source.owner===peer||source.pending.requester===peer))return true;
      if(source.grant?.mode==='desktop'&&(source.owner===peer||source.grant.controller===peer))return true;
    }
    return false;
  }
  function grantExpiryReason(grant) {
    if(expired(grant))return 'expired';
    if(grant.mode==='desktop'&&!grant.armed&&expired(grant.armUntil))return 'unarmed';
    return null;
  }
  function requestControl(peer,body,mode='pointer') {
    if(!fields(body,'type','streamId')||!positiveU32(body.streamId))return error(peer,'invalid_request');
    const source=target(peer,body.streamId),desktop=mode==='desktop';
    if(!source)return error(peer,'not_found');
    if(source.owner===peer||source.kind!=='screen'||!source.controlCapable||!peer.watching.has(source.streamId)||
       (desktop&&(peer.version!==3||source.owner.version!==3||source.owner.transport!=='native'||!source.desktopCapable)))
      return error(peer,'not_granted');
    if(!checkActor(peer)||!checkActor(source.owner,false))return;
    if(source.pending&&expired(source.pending))deny(source,'expired');
    const reason=source.grant&&grantExpiryReason(source.grant);
    if(reason){revoke(source,reason);publish(peer.key);}
    if(!current(peer)||!current(source.owner)||streams.get(source.streamId)!==source||!peer.watching.has(source.streamId))return;
    if(source.pending||source.grant||(desktop&&(desktopBusy(peer,source)||desktopBusy(source.owner,source))))
      return error(peer,'media_busy');
    if(nextRequest>0xffffffff)return error(peer,'media_unavailable');
    const requestId=nextRequest++,prefix=assistPrefix(mode);
    source.pending={requestId,requester:peer,mode,...nowDeadline(15)};
    if(!notice(peer,{type:prefix+'.pending',streamId:source.streamId,requestId}))return;
    notice(source.owner,{type:prefix+'.request',streamId:source.streamId,requestId,
      requesterId:peer.userId,requesterName:peer.username});
  }
  function answerControl(peer,body,mode='pointer') {
    if(!fields(body,'type','streamId','requestId','allow')||!positiveU32(body.streamId)||
       !positiveU32(body.requestId)||typeof body.allow!=='boolean')return error(peer,'invalid_request');
    const source=peer.source;
    if(source?.streamId!==body.streamId||source.pending?.requestId!==body.requestId||source.pending.mode!==mode)
      return error(peer,'not_granted');
    if(!checkActor(peer))return;
    const pending=source.pending;
    if(expired(pending)){deny(source,'expired');return;}
    if(!current(pending.requester)||!pending.requester.watching.has(source.streamId)){
      deny(source,'unwatch');return;
    }
    if(!body.allow){deny(source,'declined');return;}
    if(!checkActor(pending.requester,false))return;
    if(source.pending!==pending||!current(peer)||streams.get(source.streamId)!==source)return;
    const desktop=mode==='desktop';
    if(desktop&&(!source.desktopCapable||peer.version!==3||peer.transport!=='native'||pending.requester.version!==3||
      desktopBusy(peer,source)||desktopBusy(pending.requester,source))){deny(source,'declined');return;}
    if(nextGrant>0xffffffff){deny(source,'declined');return error(peer,'media_unavailable');}
    source.pending=null;
    const grantId=nextGrant++,expiresIn=desktop?60:120;
    source.grant={grantId,controller:pending.requester,mode,lastSeq:-1,...nowDeadline(expiresIn),
      ...(desktop?{armed:false,armUntil:nowDeadline(12)}:{})};
    const msg={type:assistPrefix(mode)+'.granted',streamId:source.streamId,grantId,ownerId:peer.userId,
      controllerId:pending.requester.userId,expiresIn,...(desktop?{requestId:pending.requestId}:{})};
    if(notice(peer,msg)&&source.grant?.grantId===grantId)notice(pending.requester,msg);
    publish(peer.key);
  }
  function armDesktop(peer,body) {
    if(!fields(body,'type','streamId','grantId')||!positiveU32(body.streamId)||!positiveU32(body.grantId))
      return error(peer,'invalid_request');
    const source=peer.source,grant=source?.grant;
    if(!grant||grant.mode!=='desktop'||grant.grantId!==body.grantId||source.streamId!==body.streamId||grant.armed||
       peer.version!==3||peer.transport!=='native'||!source.desktopCapable)return error(peer,'not_granted');
    const reason=grantExpiryReason(grant);
    if(reason){revoke(source,reason);publish(peer.key);return;}
    if(!current(grant.controller)||!grant.controller.watching.has(source.streamId)){
      revoke(source,'unwatch');publish(peer.key);return;
    }
    if(!checkActor(peer)||!checkActor(grant.controller,false)||source.grant!==grant||!current(peer))return;
    const expiresIn=Math.floor(Math.min(grant.expiresAt-store.now(),(grant.deadline-performance.now())/1000));
    if(expiresIn<1){revoke(source,'expired');publish(peer.key);return;}
    grant.armed=true;
    const msg={type:'desktop.armed',streamId:source.streamId,grantId:grant.grantId,
      ownerId:peer.userId,controllerId:grant.controller.userId,expiresIn};
    if(notice(peer,msg)&&source.grant===grant)notice(grant.controller,msg);
    publish(peer.key);
  }
  function revokeControl(peer,body,mode='pointer') {
    if(!fields(body,'type','streamId','grantId')||!positiveU32(body.streamId)||!positiveU32(body.grantId))
      return error(peer,'invalid_request');
    const source=target(peer,body.streamId), grant=source?.grant;
    if(!grant||grant.mode!==mode||grant.grantId!==body.grantId||(source.owner!==peer&&grant.controller!==peer))
      return error(peer,'not_granted');
    revoke(source,source.owner===peer?'owner':'controller');
    publish(peer.key);
  }
  function pointer(peer,body) {
    if(!take(peer.pointerIngress))return evict(peer,1008,'limited');
    if(!take(peer.pointer))return; // latest-only annotation, never queue
    if(!fields(body,'type','streamId','grantId','seq','x','y')||!positiveU32(body.streamId)||
       !positiveU32(body.grantId)||!u32(body.seq)||!Number.isInteger(body.x)||body.x<0||body.x>65535||
       !Number.isInteger(body.y)||body.y<0||body.y>65535) return error(peer,'invalid_request');
    const source=target(peer,body.streamId),grant=source?.grant;
    if(!grant||grant.mode!=='pointer'||grant.grantId!==body.grantId||grant.controller!==peer||!peer.watching.has(source.streamId))return;
    if(expired(grant)){revoke(source,'expired');publish(peer.key);return;}
    if(body.seq<=grant.lastSeq)return;
    grant.lastSeq=body.seq;
    // There is no keyboard, button, clipboard, file or OS event in this format.
    notice(source.owner,{type:'input',streamId:source.streamId,grantId:grant.grantId,
      seq:body.seq,x:body.x,y:body.y,controllerId:peer.userId});
  }
  // A valid desktop event is a small, exact typed value. No held state,
  // modifiers, executable/command/clipboard/file payload or arbitrary string.
  const desktopKeys=new Set(['Enter','Tab','Backspace','Delete','Escape','ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Home','End','PageUp','PageDown']);
  const coordinate=n=>Number.isInteger(n)&&n>=0&&n<=65535;
  const printable=/^[\p{L}\p{M}\p{N}\p{P}\p{S}\p{Zs}]$/u;
  function desktopEvent(event) {
    if(!event||typeof event!=='object'||Array.isArray(event))return;
    switch(event.type){
      case 'move':
        if(fields(event,'type','x','y')&&coordinate(event.x)&&coordinate(event.y))
          return {type:'move',x:event.x,y:event.y};break;
      case 'click':
        if(fields(event,'type','x','y','button')&&coordinate(event.x)&&coordinate(event.y)&&['left','right'].includes(event.button))
          return {type:'click',x:event.x,y:event.y,button:event.button};break;
      case 'scroll':
        if(fields(event,'type','x','y','delta')&&coordinate(event.x)&&coordinate(event.y)&&
           Number.isInteger(event.delta)&&event.delta!==0&&Math.abs(event.delta)<=3)
          return {type:'scroll',x:event.x,y:event.y,delta:event.delta};break;
      case 'text':
        if(fields(event,'type','text')&&typeof event.text==='string'&&Array.from(event.text).length===1&&printable.test(event.text))
          return {type:'text',text:event.text};break;
      case 'key':
        if(fields(event,'type','key')&&desktopKeys.has(event.key))return {type:'key',key:event.key};break;
    }
  }
  // The raw JSON is already parsed/size-bounded. Detect duplicate keys
  // (including escaped spellings) in desktop commands to avoid ambiguity.
  // Existing pointer and older media JSON parsing are left unchanged.
  function duplicateKeys(raw) {
    const scopes=[];
    for(let i=0;i<raw.length;i++){
      if(raw[i]==='{')scopes.push(new Set());
      else if(raw[i]==='}')scopes.pop();
      else if(raw[i]==='"'){
        const start=i;
        for(i++;i<raw.length;i++){
          if(raw[i]==='\\')i++;
          else if(raw[i]==='"')break;
        }
        let j=i+1;
        while(j<raw.length&&/\s/u.test(raw[j]))j++;
        if(raw[j]===':'&&scopes.length){
          const key=JSON.parse(raw.slice(start,i+1)),scope=scopes.at(-1);
          if(scope.has(key))return true;
          scope.add(key);
        }
      }
    }
    return false;
  }
  function desktopInput(peer,body,raw) {
    const source=positiveU32(body.streamId)?target(peer,body.streamId):null,grant=source?.grant;
    const matching=grant?.mode==='desktop'&&grant.grantId===body.grantId&&grant.controller===peer&&
      peer.version===3&&source.desktopCapable&&current(source.owner)&&peer.watching.has(source.streamId);
    // A hard ingress budget bounds parsing/validation work. Ordinary motion
    // has a second softer rate limit; abusive flood terminates the peer.
    if(!take(peer.desktopIngress)){
      if(matching){revoke(source,'limited');publish(peer.key);}
      return evict(peer,1008,'limited');
    }
    if(duplicateKeys(raw)||!fields(body,'type','streamId','grantId','seq','event')||!positiveU32(body.streamId)||
       !positiveU32(body.grantId)||!u32(body.seq))return error(peer,'invalid_request');
    const event=desktopEvent(body.event);
    if(!event)return error(peer,'invalid_request');
    if(!matching)return; // wrong person/source/version/mode grants no information
    const reason=grantExpiryReason(grant);
    if(reason){revoke(source,reason);publish(peer.key);return;}
    if(body.seq<=grant.lastSeq)return;
    // Burn the sequence even if not armed or rate-dropped; no replay of
    // pre-arm or dropped input after the owner's later intervention.
    grant.lastSeq=body.seq;
    if(!grant.armed)return;
    const movement=event.type==='move';
    if(movement&&!take(peer.desktopMove))return;
    if(!movement&&!take(event.type==='text'?peer.desktopText:peer.desktopAction)){
      revoke(source,'limited');publish(peer.key);return;
    }
    // Exact live membership and session checked for BOTH peers on each
    // forwarded event without refreshing idle activity. No app-side queue.
    if(!checkActor(peer,false)||!checkActor(source.owner,false)||
       !current(peer)||!current(source.owner)||streams.get(source.streamId)!==source||source.grant!==grant||
       !peer.watching.has(source.streamId))return;
    const after=grantExpiryReason(grant);
    if(after){revoke(source,after);publish(peer.key);return;}
    // Never queue remote actions behind slow display/media/control writes.
    // Movement may drop, but clicks/scroll/keys/text fail closed on backlog.
    if(source.owner.ws.bufferedAmount>0){
      if(!movement){revoke(source,'limited');publish(peer.key);}
      return;
    }
    if(!notice(source.owner,{type:'desktop.input',streamId:source.streamId,grantId:grant.grantId,
      seq:body.seq,event,controllerId:peer.userId}))return;
  }
  function control(peer,data) {
    if(data.length>maxControl)return evict(peer,1009,'protocol');
    let body;const raw=data.toString('utf8');
    try{body=JSON.parse(raw);}catch{return evict(peer,1008,'protocol');}
    if(!body||typeof body!=='object'||Array.isArray(body))return evict(peer,1008,'protocol');
    if(body.type==='input')return pointer(peer,body);
    if(body.type==='desktop.input'&&peer.version===3)return desktopInput(peer,body,raw);
    if(!take(peer.controls))return evict(peer,1008,'limited');
    if(typeof body.type==='string'&&body.type.startsWith('desktop.')&&(peer.version!==3||duplicateKeys(raw)))
      return error(peer,'invalid_request');
    switch(body.type) {
      case 'pong':
        if(!fields(body,'type','n')||!u32(body.n)||!peer.ping||peer.ping.n!==body.n)
          return evict(peer,1008,'protocol');
        peer.ping=null;peer.nextPing=performance.now()+10000;return;
      case 'start':return start(peer,body);
      case 'stop':return stop(peer,body);
      case 'watch':return watch(peer,body);
      case 'control.request':return requestControl(peer,body);
      case 'control.answer':return answerControl(peer,body);
      case 'control.revoke':return revokeControl(peer,body);
      case 'desktop.request':return requestControl(peer,body,'desktop');
      case 'desktop.answer':return answerControl(peer,body,'desktop');
      case 'desktop.arm':return armDesktop(peer,body);
      case 'desktop.revoke':return revokeControl(peer,body,'desktop');
      default:return error(peer,'invalid_request');
    }
  }
  function frame(peer,data) {
    if(!take(peer.ingress)||!take(peer.ingressBytes,data.length))return evict(peer,1008,'limited');
    if(data.length<10||data.length>maxFrameFor(peer.version)+9||data[0]!==1)return evict(peer,1008,'protocol');
    const id=data.readUInt32BE(1),seq=data.readUInt32BE(5),source=peer.source;
    // Stale or foreign IDs cannot send a frame, even between stop/restart.
    if(!source||id!==source.streamId||seq<=source.lastSeq)return;
    source.lastSeq=seq;
    const image=data.subarray(9);
    if(image.length>source.limits.maxFrame)return evict(peer,1009,'protocol');
    if(!take(source.frames)||!take(source.bytes,image.length))return;
    if(!jpeg(image,source.width,source.height,source.limits.maxFrame))return evict(peer,1008,'protocol');
    const viewers=[...(rooms.get(peer.key)??[])].filter(p=>p!==peer&&visibleTo(p,source)&&p.watching.has(id));
    if(!viewers.length)return;
    const out=Buffer.allocUnsafe(17+image.length);
    out[0]=2;out.writeBigUInt64BE(BigInt(peer.userId),1);out.writeUInt32BE(id,9);out.writeUInt32BE(seq,13);
    image.copy(out,17);
    // Share bandwidth fairly across active sources, then across viewers.
    // Advance only after successful delivery: using sequence modulus would
    // starve some viewers when periodic frames are consistently rate-dropped.
    source.egress.rate=aggregateBytes/Math.max(1,streams.size);
    const start=source.deliveryCursor%viewers.length;
    for(let n=0;n<viewers.length;n++) {
      const i=(n+start)%viewers.length,dest=viewers[i];
      if(!current(peer)||streams.get(id)!==source)break;
      if(!current(dest)||!visibleTo(dest,source)||!dest.watching.has(id))continue;
      if(dest.ws.bufferedAmount>controlHighFor(dest)){evict(dest,1008,'slow',true);continue;}
      const wireBytes=out.length+(out.length>65535?10:4);
      if(dest.ws.bufferedAmount+wireBytes>frameHighFor(dest)||!take(source.egress,wireBytes))continue;
      if(!take(egress,wireBytes)){
        source.egress.tokens=Math.min(source.egress.burst,source.egress.tokens+wireBytes);
        continue;
      }
      if(!send(dest,out,true))evict(dest,1008,'slow',true);
      else source.deliveryCursor=(i+1)%viewers.length;
    }
  }
  function attachPeer(ws,record,actor) {
    const peer={...record,ws,username:actor.username,source:null,watching:new Set(),
      controls:bucket(12,6),pointerIngress:bucket(16,60),pointer:bucket(8,30),
      desktopIngress:bucket(16,40),desktopMove:bucket(8,25),desktopAction:bucket(4,8),desktopText:bucket(8,20),
      ingress:bucket(8,record.version>=2?16:12),
      ingressBytes:bucket(2*maxFrameFor(record.version),record.version>=2?200*1024:160*1024),
      ping:null,pingNumber:0,nextPing:performance.now()+10000};
    active.set(peer.userId,peer);
    if(!rooms.has(peer.key))rooms.set(peer.key,new Set());
    rooms.get(peer.key).add(peer);
    ws.on('message',(data,binary)=>{
      if(!current(peer))return;
      if(!Buffer.isBuffer(data))return evict(peer,1008,'protocol');
      if(binary)frame(peer,data);else control(peer,data);
    });
    ws.on('ping',data=>{
      if(!current(peer))return;
      if(!take(peer.controls))return evict(peer,1008,'limited');
      if(ws.bufferedAmount+data.length+2>controlHighFor(peer))return evict(peer,1008,'slow',true);
      try{ws.pong(data,false,err=>{if(err)evict(peer,1011,'internal',true);});}catch{evict(peer,1011,'internal',true);}
    });
    ws.on('pong',()=>{if(current(peer)&&!take(peer.controls))evict(peer,1008,'limited');});
    ws.on('error',()=>{
      if(!detach(peer,'left'))return;
      if(ws.readyState===WebSocket.OPEN)closeSocket(peer,1011,'internal');
      else setTimeout(()=>{if(ws.readyState!==WebSocket.CLOSED)ws.terminate();},1000).unref();
      publish(peer.key);
    });
    ws.on('close',()=>{if(detach(peer,'left'))publish(peer.key);});
    if(!notice(peer,{type:'ready',version:peer.version,communityId:peer.cid,channelId:peer.chid,
      selfId:peer.userId,codec:peer.version>=2?'jpeg2':'jpeg1',...snapshot(peer)}))return;
    publish(peer.key);
  }
  function upgrade(req,socket,head) {
    socket.on('error',()=>{}); // fixed failures only; never print request data
    try {
      if (stopped) fail(503,'media_unavailable');
      const host = url.port === '0' ? url.hostname+':'+req.socket.localPort : url.host;
      // Exact site binding precedes ticket consumption. A malicious site
      // must not be able to use OR burn someone else's ticket.
      if (singleVoiceHeader(req,'host') !== host ||
          singleVoiceHeader(req,'origin') !== 'https://'+host ||
          (req.headers['sec-fetch-site'] !== undefined &&
           singleVoiceHeader(req,'sec-fetch-site') !== 'same-origin')) fail(403,'forbidden');
      const webMatch = req.method === 'GET' && webMediaPath.exec(req.url);
      const nativeMatch = req.method === 'GET' && mediaPath.exec(req.url);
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
        if (typeof raw !== 'string' || !raw.startsWith('TaktMedia ') ||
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
      if (record.revoked) fail(record.revoked==='session'?401:record.revoked==='not_found'?404:503, record.revoked==='internal'?'media_unavailable':record.revoked);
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
      sockets.get(record.version).handleUpgrade(req,socket,head,ws=>attachPeer(ws,record,actor));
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
    for(const source of streams.values()) {
      if(source.pending&&expired(source.pending))deny(source,'expired');
      const reason=source.grant&&grantExpiryReason(source.grant);
      if(reason){revoke(source,reason);publish(source.owner.key);}
    }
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
  function matches(path){return mediaPath.test(path)||webMediaPath.test(path);}
  function startWatchdog(){timer=setInterval(sweep,1000);timer.unref();}
  function shutdown() {
    if(stopped)return;
    stopped=true;clearInterval(timer);tickets.clear();rates.clear();
    for(const peer of active.values())evict(peer,1000,'',true,false);
    for(const wss of sockets.values())wss.close();
  }
  return {issue,matches,upgrade,startWatchdog,revalidateAll,shutdown};
}

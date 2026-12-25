// Black-box voice acceptance. Runs on loopback with a disposable database,
// ephemeral certificate, synthetic PCMU packets and test-only identities.
// No production endpoint, device capture or persistent audio is involved.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { createRequire } from 'node:module';
import { mkdtempSync, rmSync, rmdirSync, existsSync, readFileSync } from 'node:fs';
import { once } from 'node:events';
import { request } from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { accountServer, openAccounts } from '../accounts/service.mjs';
import { testCertificate } from '../accounts/test-cert.mjs';

const requireAccounts = createRequire(new URL('../accounts/package.json', import.meta.url));
const { WebSocket } = requireAccounts('ws');
const protocol = 'takt.voice.pcmu.v1';
const mediaPath = (group, channel) => '/api/communities/' + group + '/channels/' + channel;
const audioPayload = Buffer.alloc(320);
Buffer.from('synthetic-pcmu-contract-test-not-an-audio-recording').copy(audioPayload);
for (let i = 54; i < audioPayload.length; i++) audioPayload[i] = i & 255;

function audio(seq) {
  const data = Buffer.alloc(325);
  data[0] = 1;
  data.writeUInt32BE(seq, 1);
  audioPayload.copy(data, 5);
  return data;
}
function validateRoster(rows) {
  assert.ok(Array.isArray(rows) && rows.length > 0 && rows.length <= 8);
  let previous = 0;
  const streams = new Set();
  for (const row of rows) {
    assert.ok(Number.isSafeInteger(row.userId) && row.userId > previous);
    assert.ok(Number.isInteger(row.streamId) && row.streamId > 0 && row.streamId <= 0xffffffff);
    assert.ok(!streams.has(row.streamId));
    assert.match(row.username,/^[A-Za-z0-9_]{3,32}$/);
    assert.equal(typeof row.mic,'boolean');
    previous=row.userId; streams.add(row.streamId);
  }
}
function isPeer(row, id, mic) {
  return row.userId === id && (mic === undefined || row.mic === mic);
}

class Peer {
  constructor(socket) {
    this.socket = socket;
    this.controls = [];
    this.audio = [];
    this.closed = null;
    this.opened = false;
    this.failure = false;
    socket.on('open', () => { this.opened = true; });
    socket.on('message', (data, isBinary) => {
      if (isBinary) {
        this.audio.push(Buffer.from(data));
        return;
      }
      try {
        const msg = JSON.parse(data.toString('utf8'));
        if (msg.type === 'ping') {
          assert.ok(Number.isInteger(msg.n) && msg.n >= 0 && msg.n <= 0xffffffff);
          socket.send(JSON.stringify({type:'pong', n:msg.n}));
        } else {
          if (msg.type === 'ready' || msg.type === 'roster') validateRoster(msg.participants);
          this.controls.push(msg);
        }
      } catch { this.failure = true; }
    });
    socket.on('close', (code, reason) => { this.closed = {code, reason:reason.toString()}; });
    socket.on('error', () => { this.failure = true; });
  }
  async waitFor(fn, description, timeout = 3500) {
    const until = performance.now() + timeout;
    for (;;) {
      const result = fn();
      if (result !== undefined && result !== false) return result;
      assert.ok(!this.failure, 'voice test connection failed: ' + description);
      assert.ok(performance.now() < until, 'voice test timeout: ' + description);
      await delay(10);
    }
  }
  async control(predicate, description) {
    return this.waitFor(() => {
      const i = this.controls.findIndex(predicate);
      return i >= 0 ? this.controls.splice(i,1)[0] : undefined;
    }, description);
  }
  async roster(predicate, description) {
    return this.control(m => m.type === 'roster' && predicate(m.participants), description);
  }
  async frame(from, streamId, seq) {
    const data = await this.waitFor(() => this.audio.find(b => b.length === 337 &&
      b[0] === 2 && b.readBigUInt64BE(1) === BigInt(from) &&
      b.readUInt32BE(9) === streamId && b.readUInt32BE(13) === seq), 'relayed audio');
    assert.deepEqual(data.subarray(17), audioPayload);
    return data;
  }
  mic(enabled) { this.socket.send(JSON.stringify({type:'mic',enabled})); }
  send(seq) { this.socket.send(audio(seq)); }
  async waitClosed() {
    return this.waitFor(() => this.closed ?? undefined, 'voice disconnect');
  }
  async leave() {
    if (this.socket.readyState === WebSocket.OPEN) this.socket.close(1000);
    else if (!this.closed) this.socket.terminate();
    await this.waitClosed();
  }
}

test('group voice WSS contract: one-use admission, three concurrent accounts, room isolation and revocation',
  {timeout:90_000}, async () => {
  const tls = testCertificate();
  const dir = mkdtempSync(join(tmpdir(), 'takt-voice-contract-'));
  const db = join(dir, 'accounts.sqlite');
  const credentials = username => ({username,password:randomBytes(24).toString('base64url')});
  const owner = credentials('voice_admin');
  let time = 1_800_200_000;
  let store, server, base;
  const sockets = new Set();

  async function requestJson(path, {cookie, body, status=200, headers={}}={}) {
    const post = body !== undefined;
    const req = request(base + path, {
      ca:tls.cert, rejectUnauthorized:true, agent:false, method:post?'POST':'GET',
      timeout:5000, headers:{
        ...(cookie ? {Cookie:cookie} : {}),
        ...(post ? {'Content-Type':'application/json','X-Takt':'1',Origin:base} : {}),
        ...headers,
      },
    });
    req.on('timeout',()=>req.destroy(new Error('Voice test HTTPS timeout')));
    const received = once(req,'response');
    req.end(post?JSON.stringify(body):undefined);
    const [res] = await received;
    const chunks = [];
    for await (const chunk of res) chunks.push(chunk);
    const value = JSON.parse(Buffer.concat(chunks));
    assert.equal(res.statusCode,status,path + ' (' + (value.error ?? 'ok') + ')');
    assert.equal(res.headers['cache-control'],'no-store');
    return {value,cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
  }
  const signIn = (body, register=false) => requestJson(register?'/api/register':'/api/login',{body});
  const act = async (cookie,action,params) => (await requestJson('/api/action',{cookie,body:{action,...params}})).value;
  const detail = async (cookie,group) => (await requestJson('/api/communities/'+group,{cookie})).value;
  async function ticket(cookie, group, channel, status=200) {
    const {value}=await requestJson(mediaPath(group,channel)+'/voice-ticket',{cookie,body:{},status});
    if (status!==200) return value;
    assert.deepEqual(Object.keys(value).sort(),['expiresIn','ticket']);
    assert.match(value.ticket,/^[A-Za-z0-9_-]{43}$/);
    assert.equal(value.expiresIn,15);
    return value.ticket;
  }
  function ws(token,group,channel,headers={}) {
    const socket = new WebSocket(base.replace('https:','wss:') + mediaPath(group,channel) + '/voice',
      protocol, {ca:tls.cert, rejectUnauthorized:true, followRedirects:false, perMessageDeflate:false,
        handshakeTimeout:5000, maxPayload:4096, headers:{
          Origin:base,'X-Takt':'1',Authorization:'TaktVoice '+token,...headers,
        },
      });
    sockets.add(socket);
    socket.once('close',()=>sockets.delete(socket));
    return socket;
  }
  async function expectRejected(token,group,channel,status,headers={}) {
    const socket=ws(token,group,channel,headers);
    const actual=await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{socket.terminate();reject(new Error('Rejected upgrade timed out'));},5000);
      let done=false;
      const finish=(fn,value)=>{
        if (done) return;
        done=true;clearTimeout(timer);fn(value);
      };
      socket.on('error',()=>finish(reject,new Error('Upgrade did not yield expected HTTP rejection')));
      socket.once('open',()=>{finish(reject,new Error('Unauthorized upgrade was accepted'));socket.terminate();});
      socket.once('unexpected-response',(_req,res)=>{
        finish(resolve,res.statusCode);
        res.resume();
        socket.terminate();
      });
    });
    assert.equal(actual,status,'Rejected WSS status');
  }
  async function connect(token,group,channel,id) {
    const p=new Peer(ws(token,group,channel));
    await p.waitFor(()=>p.opened,'WebSocket open');
    assert.equal(p.socket.protocol,protocol);
    const ready=await p.control(m=>m.type==='ready','ready');
    assert.equal(ready.version,1);
    assert.equal(ready.communityId,group);
    assert.equal(ready.channelId,channel);
    assert.equal(ready.selfId,id);
    assert.equal(ready.codec,'pcmu8k40');
    assert.ok(Number.isInteger(ready.selfStreamId) && ready.selfStreamId>0 && ready.selfStreamId<=0xffffffff);
    const self=ready.participants.find(m=>isPeer(m,id,false));
    assert.ok(self);
    assert.equal(self.streamId,ready.selfStreamId);
    p.id=id;p.streamId=ready.selfStreamId;p.ready=ready;
    return p;
  }
  async function joinVoice(user,group,channel) {
    return connect(await ticket(user.cookie,group,channel),group,channel,user.value.user.id);
  }
  async function invite(ownerCookie,userCookie,group) {
    const {code}=await act(ownerCookie,'invite.create',{communityId:group});
    await act(userCookie,'invite.accept',{code});
  }
  async function switchMic(p,on,watchers) {
    p.mic(on);
    await Promise.all(watchers.map(q=>q.roster(rows=>rows.some(x=>isPeer(x,p.id,on)),'mic roster acknowledgement')));
  }

  try {
    store=openAccounts(db,()=>time);
    await store.initialize(owner);
    server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');
    base='https://127.0.0.1:'+server.address().port;
    const admin=await signIn(owner);
    const a=await signIn(credentials('voice_alpha'),true);
    const b=await signIn(credentials('voice_beta'),true);
    const c=await signIn(credentials('voice_gamma'),true);
    const d=await signIn(credentials('voice_other'),true);
    const {communityId:group}=await act(a.cookie,'community.create',{name:'Voice integration'});
    const {communityId:otherGroup}=await act(d.cookie,'community.create',{name:'Other voice room'});
    const initial=(await detail(a.cookie,group)).channels;
    const text=initial.find(x=>x.kind==='text').id;
    const voice=initial.find(x=>x.kind==='voice').id;
    await act(a.cookie,'channel.create',{communityId:group,name:'Second voice',kind:'voice'});
    const alt=(await detail(a.cookie,group)).channels.find(x=>x.name==='Second voice').id;
    const otherVoice=(await detail(d.cookie,otherGroup)).channels.find(x=>x.kind==='voice').id;
    await invite(a.cookie,b.cookie,group);
    await invite(a.cookie,c.cookie,group);

    // Neither global metadata access nor a logged-in outsider grants voice.
    assert.equal((await detail(admin.cookie,group)).id,group);
    await ticket(admin.cookie,group,voice,404);
    await ticket(d.cookie,group,voice,404);
    await ticket(a.cookie,group,text,404);
    await ticket(undefined,group,voice,401);
    // A ticket obtained before membership revocation must not become usable
    // again when the same account is subsequently re-invited.
    await invite(a.cookie,d.cookie,group);
    const revokedPending=await ticket(d.cookie,group,voice);
    await act(a.cookie,'member.remove',{communityId:group,userId:d.value.user.id});
    await invite(a.cookie,d.cookie,group);
    await expectRejected(revokedPending,group,voice,404);
    await requestJson(mediaPath(group,voice)+'/voice-ticket',{cookie:a.cookie,body:{},status:403,
      headers:{Origin:'https://not-takt.invalid'}});
    const invalid='A'.repeat(43);
    await expectRejected(invalid,group,voice,401);
    await expectRejected(await ticket(a.cookie,group,voice),group,alt,401);
    const expired=await ticket(a.cookie,group,voice);
    time+=16;
    await expectRejected(expired,group,voice,401);
    await expectRejected(await ticket(a.cookie,group,voice),group,voice,403,{Origin:'https://not-takt.invalid'});
    const oneUse=await ticket(a.cookie,group,voice);
    let pa=await connect(oneUse,group,voice,a.value.user.id);
    await expectRejected(oneUse,group,voice,401);
    await ticket(a.cookie,group,voice,409);
    const pb=await joinVoice(b,group,voice);
    const pc=await joinVoice(c,group,voice);
    const pd=await joinVoice(d,otherGroup,otherVoice);
    assert.equal(pc.ready.participants.length,3);
    assert.ok(pc.ready.participants.every(x=>!x.mic));
    for (const peer of [pa,pb]) {
      await peer.roster(rows=>rows.length===3 && rows.every(x=>!x.mic),'three muted members');
    }
    await switchMic(pa,true,[pa,pb,pc]);
    pa.send(0);
    await Promise.all([pb.frame(pa.id,pa.streamId,0),pc.frame(pa.id,pa.streamId,0)]);
    await delay(100);
    assert.equal(pa.audio.length,0,'sender must not receive its own audio');
    assert.equal(pd.audio.length,0,'separate channel must not receive audio');

    // Three distinct accounts can talk simultaneously; the server labels each
    // packet with the authenticated sender and that socket's stream incarnation.
    await switchMic(pb,true,[pa,pb,pc]);
    await switchMic(pc,true,[pa,pb,pc]);
    pa.send(1);pb.send(0);pc.send(0);
    await Promise.all([
      pa.frame(pb.id,pb.streamId,0),pa.frame(pc.id,pc.streamId,0),
      pb.frame(pa.id,pa.streamId,1),pb.frame(pc.id,pc.streamId,0),
      pc.frame(pa.id,pa.streamId,1),pc.frame(pb.id,pb.streamId,0),
    ]);
    assert.ok([pa,pb,pc].every(p=>p.audio.every(f=>f.readBigUInt64BE(1)!==BigInt(p.id))));
    assert.equal(pd.audio.length,0);

    // Sustained simultaneous synthetic traffic at approximately the actual
    // 40 ms packet cadence, not just a one-off frame. All 3 local receivers
    // must continue to receive their other two sources without mixing here.
    const beforeSustained=[pa.audio.length,pb.audio.length,pc.audio.length];
    for (let seq=2;seq<=26;seq++) {
      pa.send(seq);pb.send(seq-1);pc.send(seq-1);
      await delay(42);
    }
    await Promise.all([
      pa.frame(pb.id,pb.streamId,25),pa.frame(pc.id,pc.streamId,25),
      pb.frame(pa.id,pa.streamId,26),pb.frame(pc.id,pc.streamId,25),
      pc.frame(pa.id,pa.streamId,26),pc.frame(pb.id,pb.streamId,25),
    ]);
    assert.deepEqual([pa.audio.length,pb.audio.length,pc.audio.length].map((n,i)=>n-beforeSustained[i]),[50,50,50]);
    assert.equal(pd.audio.length,0);

    // Server-side mute is enforceable even for a nonconforming client.
    await switchMic(pa,false,[pa,pb,pc]);
    const beforeMuted=[pb.audio.length,pc.audio.length];
    pa.send(27);
    await delay(150);
    assert.deepEqual([pb.audio.length,pc.audio.length],beforeMuted);
    const originalStream=pa.streamId;
    await pa.leave();
    pa=await joinVoice(a,group,voice);
    assert.notEqual(pa.streamId,originalStream);
    await switchMic(pa,true,[pa,pb,pc]);

    // Membership removal commits before response; no later audio may reach
    // that socket. Account itself remains valid; joining fails until invited.
    await act(a.cookie,'member.remove',{communityId:group,userId:pb.id});
    await pb.waitClosed();
    await pc.roster(rows=>!rows.some(x=>isPeer(x,pb.id)),'member removed');
    const removedFrames=pb.audio.length;
    pa.send(0);await pc.frame(pa.id,pa.streamId,0);
    await delay(100);
    assert.equal(pb.audio.length,removedFrames);
    await requestJson('/api/me',{cookie:b.cookie});
    await ticket(b.cookie,group,voice,404);
    await invite(a.cookie,b.cookie,group);
    const pb2=await joinVoice(b,group,voice);
    assert.notEqual(pb2.streamId,pb.streamId);

    // Session revocation and channel deletion close live voice immediately.
    await act(admin.cookie,'user.revoke',{userId:pc.id});
    await pc.waitClosed();
    await requestJson('/api/me',{cookie:c.cookie,status:401});
    await ticket(c.cookie,group,voice,401);
    await act(a.cookie,'channel.delete',{communityId:group,channelId:voice});
    await Promise.all([pa.waitClosed(),pb2.waitClosed()]);
    await ticket(a.cookie,group,voice,404);
    // Automatic heartbeat cannot extend the idle account session.
    time+=30*60+1;
    await pd.waitClosed();
    await requestJson('/api/me',{cookie:d.cookie,status:401});

    assert.equal(store.db.prepare('PRAGMA integrity_check').get().integrity_check,'ok');
    assert.equal(store.db.prepare('PRAGMA foreign_key_check').all().length,0);
    for (const path of [db,db+'-wal',db+'-journal']) {
      if (existsSync(path)) assert.ok(!readFileSync(path).includes(audioPayload),
        'synthetic voice frame persisted to database');
    }
  } finally {
    for (const socket of sockets) socket.terminate();
    if (server) {
      const closing=new Promise((resolve,reject)=>server.close(err=>err?reject(err):resolve()));
      server.closeAllConnections();
      await closing;
    }
    if (store) store.close();
    for (const suffix of ['','-journal','-wal','-shm']) rmSync(db+suffix,{force:true});
    rmdirSync(dir);
  }
});

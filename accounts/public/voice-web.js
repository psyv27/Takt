'use strict';

// Browser-only admission and peer audio. No audio, ticket, session cookie,
// room membership or messages are written to persistent browser storage.
(() => {
  const PROTOCOL = 'takt.voice.pcmu.v1';
  const PREFIX = 'takt.voice.ticket.';
  const TICKET = /^[A-Za-z0-9_-]{43}$/;
  const PREFERENCES = 'takt.voice.preferences.v1.';
  const MAX_LOCAL_PEERS = 64;
  const MAX_POSTED = 16;
  const AUDIO_HIGH = 3 * 325; // at most 120 ms queued uplink
  const CONTROL_HIGH = 16384;
  const HANDSHAKE_MS = 12000;
  const MIC_ACK_MS = 5000;
  const AC = globalThis.AudioContext || globalThis.webkitAudioContext;
  const validId = n => Number.isSafeInteger(n) && n > 0;
  const u32 = n => Number.isInteger(n) && n >= 0 && n <= 0xffffffff;
  const deviceId = n => typeof n === 'string' && n.length <= 512 && !/[\u0000-\u001f\u007f]/u.test(n);
  const normalDevice = n => deviceId(n) && n !== 'default' ? n : '';
  const defaultPrefs = () => ({input:'',output:'',levels:new Map()});
  const canContextSink = () => typeof AC?.prototype.setSinkId === 'function';
  const canMediaSink = () => typeof globalThis.HTMLMediaElement?.prototype.setSinkId === 'function';
  const canChooseOutput = () => typeof navigator.mediaDevices?.selectAudioOutput === 'function';
  const stopStream = s => { for (const track of s?.getTracks() || []) try { track.enabled=false; track.stop(); } catch {} };
  const safely = (fn) => { try { fn(); } catch {} };
  function bounded(operation,ms=5000) {
    let timer;
    return Promise.race([Promise.resolve(operation),new Promise((_,reject)=>{
      timer=setTimeout(()=>reject(new Error('audio operation timed out')),ms);
    })]).finally(()=>clearTimeout(timer));
  }
  const keys = (o,...k) => o && typeof o === 'object' && !Array.isArray(o) &&
    Object.keys(o).length === k.length && k.every(x=>Object.hasOwn(o,x));

  function loadPrefs(id) {
    const prefs = defaultPrefs();
    try {
      const raw = localStorage.getItem(PREFERENCES+id);
      if (!raw || raw.length>32768) return prefs;
      const data = JSON.parse(raw);
      prefs.input = normalDevice(data?.input);
      prefs.output = normalDevice(data?.output);
      if (data?.levels && typeof data.levels==='object' && !Array.isArray(data.levels)) {
        for (const [id,entry] of Object.entries(data.levels).slice(0,MAX_LOCAL_PEERS)) {
          const n=Number(id);
          if (!validId(n) || String(n)!==id || !entry || !Number.isInteger(entry.volume) ||
              entry.volume<0 || entry.volume>200 || typeof entry.muted!=='boolean') continue;
          prefs.levels.set(n,{volume:entry.volume,muted:entry.muted});
        }
      }
    } catch {}
    return prefs;
  }
  function participantList(items,selfId,streamId) {
    if (!Array.isArray(items) || !items.length || items.length>8) return null;
    const ids=new Set(), streams=new Set(), out=[];
    for (const p of items) {
      if (!keys(p,'userId','streamId','username','mic') || !validId(p.userId) ||
          !u32(p.streamId) || p.streamId===0 || typeof p.username!=='string' ||
          !/^[a-z0-9_]{3,32}$/i.test(p.username) || typeof p.mic!=='boolean' ||
          ids.has(p.userId) || streams.has(p.streamId)) return null;
      ids.add(p.userId); streams.add(p.streamId);
      out.push({userId:p.userId,streamId:p.streamId,username:p.username,mic:p.mic});
    }
    return out.some(p=>p.userId===selfId && p.streamId===streamId) ? out : null;
  }

  class VoiceClient {
    constructor({api,onChange,onNotice,onSessionExpired}) {
      this.api=api;
      this.onChange=onChange;
      this.onNotice=onNotice;
      this.onSessionExpired=onSessionExpired;
      this.account=null;
      this.prefs=defaultPrefs();
      this.session=null;
      this.generation=0;
      this.deviceCheck=0;
      navigator.mediaDevices?.addEventListener('devicechange',()=>{void this.checkDevices();});
      document.addEventListener('visibilitychange',()=>{
        if (document.hidden && this.session) this.leave('Голос отключён: вкладка скрыта.');
      });
      window.addEventListener('pagehide',()=>this.leave());
      window.addEventListener('beforeunload',()=>this.leave());
    }
    accountChanged(id) {
      if (this.account===id) return;
      this.leave();
      this.account=validId(id)?id:null;
      this.prefs=this.account?loadPrefs(this.account):defaultPrefs();
      this.deviceCheck++;
    }
    save() {
      if (!this.account) return;
      try {
        localStorage.setItem(PREFERENCES+this.account,JSON.stringify({
          input:this.prefs.input,output:this.prefs.output,levels:Object.fromEntries(this.prefs.levels)
        }));
      } catch {} // Private browsing can deny storage; keep session-local preferences.
    }
    get levelDefaults() { return {volume:100,muted:false}; }
    level(userId) { return {...(this.prefs.levels.get(userId)||this.levelDefaults)}; }
    setLevel(userId,volume,muted) {
      if (!validId(userId) || userId===this.account || !Number.isFinite(volume) || typeof muted!=='boolean') return;
      const entry={volume:Math.max(0,Math.min(200,Math.round(volume))),muted};
      this.prefs.levels.delete(userId);
      if (entry.volume!==100 || entry.muted) {
        if(this.prefs.levels.size>=MAX_LOCAL_PEERS) this.prefs.levels.delete(this.prefs.levels.keys().next().value);
        this.prefs.levels.set(userId,entry);
      }
      this.save();
      if(this.session) this.updateMixer(this.session);
    }
    snapshot() {
      const s=this.session;
      return s?{communityId:s.communityId,channelId:s.channelId,name:s.name,phase:s.phase,
        selfId:s.selfId,selfStreamId:s.selfStreamId,micOn:s.captureActive,desiredMic:s.desiredMic,
        micPending:s.micPending,participants:s.participants.map(p=>({...p}))}:null;
    }
    changed(kind='state') { this.onChange?.(kind); }
    current(s) { return this.session===s && this.account===s.selfId; }
    async enumerate() {
      const result={input:[],output:[],inputSelected:this.prefs.input,outputSelected:this.prefs.output,
        outputSupported:canContextSink()||canMediaSink(),chooseOutput:canChooseOutput(),available:false};
      if (!navigator.mediaDevices?.enumerateDevices) return result;
      try {
        const devices=await navigator.mediaDevices.enumerateDevices();
        result.available=true;
        for (const d of devices) {
          const list=d.kind==='audioinput'?result.input:d.kind==='audiooutput'?result.output:null;
          if (!list || !d.deviceId || d.deviceId==='default' || !deviceId(d.deviceId) ||
              list.some(x=>x.id===d.deviceId)) continue;
          // Never invent device names before permission. The absence of a
          // label is intentional browser privacy, not an identification.
          list.push({id:d.deviceId,label:d.label || null});
        }
      } catch {}
      return result;
    }
    setInput(id) {
      if(!deviceId(id)) return;
      id=normalDevice(id);
      if(this.prefs.input===id) return;
      this.prefs.input=id;
      this.save();
      const s=this.session;
      if(s && (s.desiredMic || s.captureActive || s.micPending)) {
        this.mute(s);
        this.onNotice?.('Микрофон изменён. Включите его снова, когда будете готовы.');
      }
      this.changed('devices');
    }
    async setOutput(id) {
      if(!deviceId(id)) return;
      id=normalDevice(id);
      if(!canContextSink()&&!canMediaSink()) {
        this.prefs.output=''; this.save();
        this.onNotice?.('Этот браузер использует устройство вывода, выбранное в системе.');
        this.changed('devices'); return;
      }
      this.prefs.output=id;
      this.save();
      const s=this.session;
      if(s?.ctx) await this.applyOutput(s,id);
      this.changed('devices');
    }
    async chooseOutput() {
      if(!canChooseOutput()) return;
      try {
        const chosen=await navigator.mediaDevices.selectAudioOutput();
        if(chosen && deviceId(chosen.deviceId)) await this.setOutput(chosen.deviceId);
      } catch { this.onNotice?.('Устройство вывода не изменено.'); }
    }
    applyOutput(s,id) {
      if(!this.current(s))return Promise.resolve(false);
      const request=++s.sinkRequest;
      const apply=async()=>{
        if(!this.current(s))return false;
        if(request!==s.sinkRequest)return true;
        const sink=s.ctxSink?s.ctx:s.mediaSink?s.element:null;
        if(!sink) {
          if(id) {this.prefs.output='';this.save();this.onNotice?.('Выбор динамиков не поддерживается: используется системное устройство.');}
          return true;
        }
        // Chromium can briefly suspend its context while changing the sink.
        // A user-authorized device change is not a hidden-tab event. Bound
        // the transition, resume playback, and otherwise fail closed.
        s.sinkChanging=true;
        const switchSink=async value=>{
          await bounded(sink.setSinkId(value));
          if(!this.current(s))return false;
          if(s.ctx.state!=='running')await bounded(s.ctx.resume());
          if(s.mediaSink&&s.element.paused)await bounded(s.element.play());
          if(s.ctx.state!=='running')throw new Error('output not running');
          return this.current(s);
        };
        try {
          try {
            if(!(await switchSink(id)))return false;
            if(request===s.sinkRequest)s.appliedOutput=id;
            return true;
          } catch {
            if(!this.current(s))return false;
            if(request!==s.sinkRequest)return true;
            try {
              if(!(await switchSink('')))return false;
              if(request!==s.sinkRequest)return true;
              s.appliedOutput='';
              this.prefs.output='';this.save();
              this.onNotice?.('Выбранный вывод недоступен. Используется системное устройство.');
              this.changed('devices');
              return true;
            } catch {
              if(this.current(s)&&request===s.sinkRequest)this.fail(s,'Не удалось восстановить вывод звука.');
              return this.current(s);
            }
          }
        } finally {
          s.sinkChanging=false;
          if(this.current(s)&&request===s.sinkRequest&&s.phase==='ready'&&s.ctx.state!=='running')
            this.fail(s,'Вывод звука приостановлен. Подключитесь снова.');
        }
      };
      s.sinkChain=(s.sinkChain||Promise.resolve()).then(apply,apply);
      return s.sinkChain;
    }
    async checkDevices() {
      const account=this.account, check=++this.deviceCheck;
      if(!account) return;
      const devices=await this.enumerate();
      if(account!==this.account||check!==this.deviceCheck||!devices.available)return;
      const s=this.session;
      const inputLost=Boolean(this.prefs.input && !devices.input.some(d=>d.id===this.prefs.input));
      if(inputLost) {
        this.prefs.input='';
        if(s && (s.desiredMic || s.captureActive || s.micPending)) {
          this.mute(s);
          this.onNotice?.('Микрофон отключён. Выберите устройство и включите микрофон снова.');
        }
      }
      if(this.prefs.output && !devices.output.some(d=>d.id===this.prefs.output)) {
        this.prefs.output='';
        if(s) await this.applyOutput(s,'');
        this.onNotice?.('Устройство вывода отключено. Используется системное.');
      }
      if(this.account===account) {this.save();this.changed('devices');}
    }
    async join({communityId,channelId,name,selfId}) {
      if(!validId(communityId)||!validId(channelId)||selfId!==this.account) return;
      if(this.session?.communityId===communityId&&this.session.channelId===channelId) return;
      // New AudioContext and resume occur synchronously in the channel click,
      // before any permission or network await. Never auto-reconnect a call.
      const previous=this.leave();
      if (!AC || !globalThis.AudioWorkletNode || !navigator.mediaDevices?.getUserMedia ||
          !globalThis.isSecureContext || document.hidden) {
        this.onNotice?.('Голос требует защищённой активной вкладки и поддерживаемого браузера.');
        return;
      }
      const s={communityId,channelId,name,selfId,phase:'connecting',participants:[],selfStreamId:null,
        desiredMic:false,micPending:null,captureActive:false,seq:0,generation:++this.generation,
        captureGeneration:0,media:null,ctx:null,ws:null,timer:null,micTimer:null,
        lastSeq:new Map(),posted:0,mixerDirty:false,mixerPending:false,sinkRequest:0,
        abort:new AbortController()};
      this.session=s;
      s.timer=setTimeout(()=>this.fail(s,'Не удалось подготовить голосовое соединение.'),20000);
      this.changed();
      try {
        const ctx=new AC({latencyHint:'interactive'});
        s.ctx=ctx;
        if(!ctx.audioWorklet) throw new Error('AudioWorklet недоступен.');
        ctx.onstatechange=()=>{
          if(this.current(s)&&s.phase==='ready'&&ctx.state!=='running'&&!s.sinkChanging)
            this.fail(s,'Звук приостановлен браузером. Подключитесь снова.');
        };
        s.ctxSink=typeof ctx.setSinkId==='function';
        s.mediaSink=!s.ctxSink && canMediaSink();
        let mediaPlay=Promise.resolve();
        if(s.mediaSink) {
          s.destination=ctx.createMediaStreamDestination();
          s.element=new Audio();
          s.element.srcObject=s.destination.stream;
          s.element.autoplay=true;
          mediaPlay=s.element.play().then(()=>true,()=>false);
        } else s.destination=ctx.destination;
        const setup=Promise.all([ctx.resume(),ctx.audioWorklet.addModule('/voice-worklet.js'),previous]);
        await setup;
        if(!this.current(s)) return;
        if(ctx.state!=='running') throw new Error('Браузер не разрешил воспроизведение звука.');
        s.playback=new AudioWorkletNode(ctx,'takt-playback',{numberOfInputs:0,numberOfOutputs:1,outputChannelCount:[1]});
        s.playback.port.onmessage=({data:m})=>{
          if(!this.current(s))return;
          if(m?.type==='frame-ack') s.posted=Math.max(0,s.posted-1);
          if(m?.type==='roster-ack') {s.mixerPending=false;if(s.mixerDirty)this.updateMixer(s);}
        };
        s.playback.onprocessorerror=()=>this.fail(s,'Ошибка воспроизведения голоса.');
        s.playback.connect(s.destination);
        if(s.mediaSink && !(await mediaPlay))throw new Error('Playback blocked');
        if(!(await this.applyOutput(s,this.prefs.output))||!this.current(s))return;
        // A settings change during setup may have queued a newer sink.
        while(this.current(s)) { const latest=s.sinkChain; if(!(await latest)||!this.current(s))return; if(latest===s.sinkChain)break; }
        const data=await this.api('communities/'+communityId+'/channels/'+channelId+'/voice-web-ticket',{},s.abort.signal);
        if(!this.current(s))return;
        if(!data || typeof data.ticket!=='string'||!TICKET.test(data.ticket)||data.expiresIn!==15)
          throw new Error('Голосовой сервер вернул неверный билет.');
        // The one-use ticket is sent solely in the secondary subprotocol;
        // ambient secure HttpOnly cookie and Origin are sent by the browser.
        const ws=new WebSocket('wss://'+location.host+'/api/communities/'+communityId+'/channels/'+channelId+'/voice-web',
          [PROTOCOL,PREFIX+data.ticket]);
        data.ticket='';
        s.ws=ws;
        ws.binaryType='arraybuffer';
        clearTimeout(s.timer);
        s.timer=setTimeout(()=>this.fail(s,'Голосовой сервер не ответил.'),HANDSHAKE_MS);
        ws.onopen=()=>{if(this.current(s)&&ws.protocol!==PROTOCOL)this.fail(s,'Неверный голосовой протокол.');};
        ws.onmessage=e=>this.receive(s,e);
        ws.onerror=()=>this.fail(s,'Голосовое соединение не удалось. Повторите подключение.');
        ws.onclose=e=>{
          if(!this.current(s))return;
          const expired=e.reason==='session';
          this.fail(s,expired?'Сеанс завершён.':e.reason==='not_found'?'Доступ к голосовому каналу закрыт.':'Голосовое соединение завершено.');
          if(expired)this.onSessionExpired?.();
        };
      } catch(e) {
        if(this.current(s)) {
          const expired=e?.status===401;
          // Only controlled user-facing errors; never include WebSocket
          // protocols, URLs, browser stack traces or device IDs.
          let message='Не удалось подключить голос. Проверьте браузер и повторите.';
          if(expired)message='Сеанс завершён.';
          else if(e?.status===409)message='Аккаунт уже в голосе или канал заполнен.';
          else if(e?.status===403||e?.status===404)message='Доступ к голосовому каналу закрыт.';
          this.fail(s,message);
          if(expired)this.onSessionExpired?.();
        }
      }
    }
    sendControl(s,body) {
      if(!this.current(s)||s.ws?.readyState!==WebSocket.OPEN||s.ws.bufferedAmount>CONTROL_HIGH) {
        this.fail(s,'Голосовое соединение перегружено.');return false;
      }
      try { s.ws.send(JSON.stringify(body));return true; }
      catch {this.fail(s,'Голосовое соединение завершено.');return false;}
    }
    receive(s,event) {
      if(!this.current(s))return;
      if(document.hidden) { this.leave('Голос отключён: вкладка скрыта.');return; }
      if(typeof event.data==='string') {
        if(event.data.length>4096)return this.fail(s,'Неверный ответ голосового сервера.');
        let m;
        try {m=JSON.parse(event.data);} catch{return this.fail(s,'Неверный ответ голосового сервера.');}
        if(s.phase==='connecting') {
          if(!keys(m,'type','version','communityId','channelId','selfId','selfStreamId','codec','participants') ||
             m.type!=='ready'||m.version!==1||m.communityId!==s.communityId||m.channelId!==s.channelId||
             m.selfId!==s.selfId||!u32(m.selfStreamId)||m.selfStreamId===0||m.codec!=='pcmu8k40'||
             s.ws.protocol!==PROTOCOL) return this.fail(s,'Неверный голосовой протокол.');
          const peers=participantList(m.participants,s.selfId,m.selfStreamId);
          if(!peers||peers.find(p=>p.userId===s.selfId).mic) return this.fail(s,'Неверное начальное состояние голоса.');
          clearTimeout(s.timer);
          s.selfStreamId=m.selfStreamId;
          s.phase='ready';
          this.onNotice?.('');
          this.applyRoster(s,peers);
          return;
        }
        if(keys(m,'type','n')&&m.type==='ping'&&u32(m.n)) {this.sendControl(s,{type:'pong',n:m.n});return;}
        if(keys(m,'type','participants')&&m.type==='roster') {
          const peers=participantList(m.participants,s.selfId,s.selfStreamId);
          if(!peers)return this.fail(s,'Неверный список участников голосового канала.');
          this.applyRoster(s,peers);
          return;
        }
        return this.fail(s,'Неверный ответ голосового сервера.');
      }
      if(s.phase!=='ready'||!(event.data instanceof ArrayBuffer)||event.data.byteLength!==337)
        return this.fail(s,'Неверный голосовой пакет.');
      const v=new DataView(event.data);
      if(v.getUint8(0)!==2)return this.fail(s,'Неверный голосовой пакет.');
      const big=v.getBigUint64(1,false);
      if(big>BigInt(Number.MAX_SAFE_INTEGER))return this.fail(s,'Неверный голосовой пакет.');
      const userId=Number(big),streamId=v.getUint32(9,false),seq=v.getUint32(13,false);
      const peer=s.participants.find(p=>p.userId===userId&&p.streamId===streamId);
      if(!peer||userId===s.selfId||!peer.mic)return; // late roster/stream data is dropped
      const last=s.lastSeq.get(userId);
      if(last?.streamId===streamId&&seq<=last.seq)return;
      s.lastSeq.set(userId,{streamId,seq});
      const gain=this.level(userId);
      if(gain.muted||gain.volume===0||s.posted>=MAX_POSTED||s.ctx.state!=='running'||
          performance.now()-event.timeStamp>160)return;
      // Exactly one 320-byte copy, and no more than MAX_POSTED unacknowledged
      // messages to the audio thread. Never buffer voice for replay.
      const data=new Uint8Array(event.data.slice(17));
      s.posted++;
      try {s.playback.port.postMessage({type:'frame',userId,streamId,seq,at:s.ctx.currentTime,data},[data.buffer]);}
      catch {this.fail(s,'Ошибка воспроизведения голоса.');}
    }
    updateMixer(s) {
      if(!this.current(s)||!s.playback)return;
      s.mixerDirty=true;
      if(s.mixerPending)return;
      s.mixerPending=true;s.mixerDirty=false;
      const peers=s.participants.filter(p=>p.userId!==s.selfId).map(p=>{
        const l=this.level(p.userId);
        return {userId:p.userId,streamId:p.streamId,mic:p.mic,gain:l.muted?0:l.volume/100};
      });
      try {s.playback.port.postMessage({type:'roster',peers});}
      catch {this.fail(s,'Ошибка воспроизведения голоса.');}
    }
    applyRoster(s,peers) {
      if(!this.current(s))return;
      const own=peers.find(p=>p.userId===s.selfId);
      for(const [id,last] of s.lastSeq) if(!peers.some(p=>p.userId===id&&p.streamId===last.streamId))s.lastSeq.delete(id);
      s.participants=peers;
      this.updateMixer(s);
      if(own.mic && s.desiredMic && s.micPending==='enable' && s.media) {
        clearTimeout(s.micTimer);s.micPending=null;
        try {this.startCapture(s);}
        catch {this.fail(s,'Не удалось начать захват микрофона.');}
      } else if(!own.mic && s.micPending==='disable') {
        clearTimeout(s.micTimer);s.micPending=null;
      } else if(!own.mic && s.captureActive) {
        this.stopCapture(s);
        s.desiredMic=false;s.micPending=null;
      } else if(own.mic && !s.desiredMic && s.micPending!=='disable') {
        // Never capture merely because the server reports true.
        this.mute(s);
      }
      this.changed();
    }
    async toggleMic() {
      const s=this.session;
      if(!s||s.phase!=='ready')return;
      if(s.desiredMic||s.captureActive||s.micPending==='permission'||s.micPending==='enable') {this.mute(s);return;}
      if(s.micPending)return;
      s.desiredMic=true;s.micPending='permission';
      const generation=++s.captureGeneration;
      this.changed();
      const selected=this.prefs.input;
      let stream;
      try {
        stream=await navigator.mediaDevices.getUserMedia({video:false,audio:{
          channelCount:{ideal:1},echoCancellation:true,noiseSuppression:true,autoGainControl:true,
          ...(selected?{deviceId:{exact:selected}}:{})
        }});
        const tracks=stream.getAudioTracks();
        for(const t of stream.getTracks()) t.enabled=false;
        if(!this.current(s)||!s.desiredMic||s.captureGeneration!==generation||document.hidden) {stopStream(stream);return;}
        if(tracks.length!==1||tracks[0].readyState!=='live')throw new Error('No audio track');
        s.media=stream;
        s.micPending='enable';
        tracks[0].addEventListener('ended',()=>{
          if(this.current(s)&&s.media===stream) {
            this.mute(s);this.onNotice?.('Микрофон отключён. Включите его снова после выбора устройства.');
          }
        },{once:true});
        if(this.sendControl(s,{type:'mic',enabled:true}))this.awaitMic(s);
        this.changed();
      } catch(e) {
        stopStream(stream);
        if(!this.current(s)||s.captureGeneration!==generation)return;
        this.stopCapture(s);
        s.desiredMic=false;s.micPending=null;
        if(selected&&(e?.name==='NotFoundError'||e?.name==='OverconstrainedError')) {
          this.prefs.input='';this.save();
          this.onNotice?.('Выбранный микрофон недоступен. Выбран системный; включите микрофон снова.');
        } else this.onNotice?.('Доступ к микрофону не получен. Вы остались с выключенным микрофоном.');
        this.changed();
      }
    }
    awaitMic(s) {
      clearTimeout(s.micTimer);
      s.micTimer=setTimeout(()=>this.fail(s,'Сервер не подтвердил состояние микрофона.'),MIC_ACK_MS);
    }
    startCapture(s) {
      if(!this.current(s)||!s.desiredMic||!s.media||s.ctx.state!=='running'||document.hidden)
        throw new Error('Capture not permitted');
      const generation=s.captureGeneration;
      s.source=s.ctx.createMediaStreamSource(s.media);
      s.capture=new AudioWorkletNode(s.ctx,'takt-capture',{numberOfInputs:1,numberOfOutputs:1,
        outputChannelCount:[1],channelCount:1,channelCountMode:'explicit'});
      s.silent=s.ctx.createGain();s.silent.gain.value=0;
      s.capture.port.onmessage=({data:m})=>{
        if(!this.current(s)||!s.captureActive||!s.desiredMic||m?.type!=='frame'||m.generation!==generation||
           !(m.data instanceof Uint8Array)||m.data.byteLength!==320)return;
        // Drop audio under pressure instead of buffering or retrying it.
        if(s.ws.readyState===WebSocket.OPEN&&s.ws.bufferedAmount+325<=AUDIO_HIGH&&!document.hidden) {
          if(s.seq>0xffffffff)return this.fail(s,'Переподключитесь к голосовому каналу.');
          const packet=new Uint8Array(325);
          packet[0]=1;
          new DataView(packet.buffer).setUint32(1,s.seq++,false);
          packet.set(m.data,5);
          try{s.ws.send(packet);}catch{return this.fail(s,'Голосовое соединение завершено.');}
        }
        if(this.current(s)&&s.captureActive)s.capture.port.postMessage({type:'credit',generation});
      };
      s.capture.onprocessorerror=()=>this.fail(s,'Ошибка захвата микрофона.');
      s.source.connect(s.capture);s.capture.connect(s.silent);s.silent.connect(s.destination);
      s.captureActive=true;
      // Explicit permission was granted and the authoritative roster ack is
      // now true. Only at this point do we enable and process the track.
      s.capture.port.postMessage({type:'start',generation});
      for(const t of s.media.getAudioTracks())t.enabled=true;
      this.onNotice?.('');
    }
    stopCapture(s) {
      s.captureActive=false;
      s.captureGeneration++;
      const stream=s.media;s.media=null;
      stopStream(stream);
      if(s.capture) {
        const node=s.capture;s.capture=null;
        safely(()=>node.port.postMessage({type:'stop'}));
        node.port.onmessage=null;
        safely(()=>node.port.close());safely(()=>node.disconnect());
      }
      if(s.source){safely(()=>s.source.disconnect());s.source=null;}
      if(s.silent){safely(()=>s.silent.disconnect());s.silent=null;}
    }
    mute(s) {
      if(!this.current(s))return;
      const needsAck=s.micPending==='enable'||s.micPending==='disable'||s.captureActive||
        s.participants.some(p=>p.userId===s.selfId&&p.mic);
      s.desiredMic=false;
      this.stopCapture(s);
      clearTimeout(s.micTimer);
      if(needsAck && s.micPending!=='disable') {
        s.micPending='disable';
        if(this.sendControl(s,{type:'mic',enabled:false}))this.awaitMic(s);
      } else if(s.micPending==='disable')this.awaitMic(s);
      else s.micPending=null;
      this.changed();
    }
    fail(s,message) {if(this.current(s))this.leave(message);}
    leave(message='') {
      const s=this.session;
      if(!s)return Promise.resolve();
      this.session=null;this.generation++;
      clearTimeout(s.timer);clearTimeout(s.micTimer);s.abort.abort();
      this.stopCapture(s);
      if(s.playback) {
        safely(()=>s.playback.port.postMessage({type:'clear'}));
        s.playback.port.onmessage=null;
        safely(()=>s.playback.port.close());safely(()=>s.playback.disconnect());
      }
      s.lastSeq.clear();s.participants=[];
      if(s.element) {safely(()=>s.element.pause());s.element.srcObject=null;}
      if(s.mediaSink)stopStream(s.destination?.stream);
      if(s.ctx) {s.ctx.onstatechange=null;try {void s.ctx.close().catch(()=>{});}catch {}}
      let close=Promise.resolve();
      if(s.ws) {
        const ws=s.ws;
        ws.onmessage=ws.onopen=ws.onerror=ws.onclose=null;
        // Close a connecting/ready socket; only wait briefly before another
        // explicitly selected room. No audio or ticket survives teardown.
        if(ws.readyState!==WebSocket.CLOSED) {
          close=new Promise(resolve=>{
            const timer=setTimeout(resolve,1000);
            ws.addEventListener('close',()=>{clearTimeout(timer);resolve();},{once:true});
            safely(()=>ws.close(1000));
          });
        }
      }
      this.changed();
      if(message)this.onNotice?.(message);
      return close;
    }
  }
  globalThis.TaktVoice=Object.freeze({VoiceClient});
})();

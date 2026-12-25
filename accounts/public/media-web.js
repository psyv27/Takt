'use strict';

// Visual media uses a separate, same-origin, account-scoped WSS session.
// All camera/display frames and collaboration pointers are ephemeral.
(() => {
  const LEGACY=Object.freeze({version:1,codec:'jpeg1',protocol:'takt.media.jpeg.v1'}),ENHANCED=Object.freeze({version:2,codec:'jpeg2',protocol:'takt.media.jpeg.v2'});
  const PREFIX='takt.media.ticket.',MAX_WATCH=2;
  const PROFILES=Object.freeze({legacy:{edge:960,area:518400,fps:5,jpeg:49152,rate:75*1024},motion:{edge:960,area:518400,fps:12,jpeg:65536,rate:150*1024},screen:{edge:1280,area:921600,fps:8,jpeg:98304,rate:150*1024}});
  const validProfile=(p,k)=>Object.hasOwn(PROFILES,p)&&(p!=='screen'||k==='screen');
  const maxBuffer=p=>PROFILES[p].jpeg+32768;
  const TICKET=/^[A-Za-z0-9_-]{43}$/;
  const validId=n=>Number.isSafeInteger(n)&&n>0;
  const u32=n=>Number.isInteger(n)&&n>=0&&n<=0xffffffff;
  const nonzero=n=>u32(n)&&n>0;
  const u16=n=>Number.isInteger(n)&&n>=0&&n<=65535;
  const kind=k=>k==='camera'||k==='screen';
  const dimensions=(w,h,p='legacy')=>Object.hasOwn(PROFILES,p)&&Number.isInteger(w)&&Number.isInteger(h)&&w>0&&h>0&&w<=PROFILES[p].edge&&h<=PROFILES[p].edge&&w*h<=PROFILES[p].area;
  const fps=(n,p='legacy')=>Object.hasOwn(PROFILES,p)&&Number.isInteger(n)&&n>=1&&n<=PROFILES[p].fps;
  const keys=(o,...k)=>o&&typeof o==='object'&&!Array.isArray(o)&&Object.keys(o).length===k.length&&k.every(x=>Object.hasOwn(o,x));
  const stopStream=s=>{for(const t of s?.getTracks()||[])try{t.enabled=false;t.stop();}catch{}};
  const safe=(fn)=>{try{fn();}catch{}};
  async function playPreview(video) {
    let timer;
    try {
      await Promise.race([video.play(),new Promise((_,reject)=>{timer=setTimeout(()=>reject(new Error('preview timeout')),6000);})]);
    } finally {clearTimeout(timer);}
    if(video.videoWidth>0&&video.videoHeight>0)return;
    await new Promise((resolve,reject)=>{
      const clear=()=>{clearTimeout(timeout);video.removeEventListener('loadedmetadata',check);video.removeEventListener('resize',check);};
      const check=()=>{if(video.videoWidth>0&&video.videoHeight>0){clear();resolve();}};
      const timeout=setTimeout(()=>{clear();reject(new Error('preview dimensions timeout'));},3000);
      video.addEventListener('loadedmetadata',check);video.addEventListener('resize',check);check();
    });
  }
  // Older browser decoders may not expose createImageBitmap (or may reject
  // this JPEG path). The bounded, previously inspected image stays entirely
  // in memory, uses the existing CSP data: image allowance, and never fetches
  // an external URL. One decoder per stream is still enforced by receiveFrame.
  async function decodeJpeg(bytes) {
    if(typeof globalThis.createImageBitmap==='function') {
      try {return await createImageBitmap(new Blob([bytes],{type:'image/jpeg'}));}catch{}
    }
    if(typeof globalThis.Image!=='function')throw new Error('JPEG decoder unavailable');
    let binary='';
    for(let i=0;i<bytes.length;i+=8192)binary+=String.fromCharCode(...bytes.subarray(i,i+8192));
    return new Promise((resolve,reject)=>{
      const img=new Image();
      const clear=()=>{clearTimeout(timer);img.onload=img.onerror=null;};
      const fail=()=>{clear();img.removeAttribute('src');reject(new Error('JPEG decode failed'));};
      const timer=setTimeout(fail,1000);
      img.onload=()=>{clear();resolve(img);};img.onerror=fail;
      img.src='data:image/jpeg;base64,'+btoa(binary);
    });
  }
  const ERRORS={
    media_busy:'На этом аккаунте уже работает видео.',media_full:'Достигнут лимит видео: две трансляции, одна демонстрация.',
    media_unavailable:'Видео сейчас недоступно.',not_found:'Трансляция или канал недоступны.',
    not_granted:'Указатель не разрешён.',invalid_request:'Запрос видео не принят.',limited:'Слишком много запросов. Повторите позже.'
  };
  const PRESETS={360:[640,360],480:[854,480],540:[960,540],720:[1280,720]};
  const QUALITY={low:.36,balanced:.55,high:.72};
  function fit(width,height,resolution,profile='legacy') {
    if(!Number.isFinite(width)||!Number.isFinite(height)||width<1||height<1)return null;
    const base=PRESETS[resolution]||PRESETS[480], bounds=width>=height?base:[base[1],base[0]];
    if(!Object.hasOwn(PROFILES,profile))return null;
    const limits=PROFILES[profile];
    const scale=Math.min(1,bounds[0]/width,bounds[1]/height,limits.edge/width,limits.edge/height,Math.sqrt(limits.area/(width*height)));
    const w=Math.max(1,Math.floor(width*scale)),h=Math.max(1,Math.floor(height*scale));
    return dimensions(w,h,profile)?{width:w,height:h}:null;
  }
  // Inspect the bounded JPEG before decoding. Only baseline SOF0, no
  // EXIF/comment metadata. Browser encoder metadata is removed before upload.
  function inspectJpeg(bytes,strip=false,profile='legacy') {
    if(!Object.hasOwn(PROFILES,profile)||!(bytes instanceof Uint8Array)||bytes.length<12||bytes.length>PROFILES[profile].jpeg+(strip?8192:0)||bytes[0]!==255||bytes[1]!==216||
       bytes.at(-2)!==255||bytes.at(-1)!==217)return null;
    const parts=[bytes.subarray(0,2)];
    let at=2,w=0,h=0,sof=0,sos=false,quant=false,huffman=false;
    while(at+3<bytes.length) {
      const start=at;
      if(bytes[at++]!==255)return null;
      while(bytes[at]===255)at++;
      const marker=bytes[at++];
      if(marker===0xda) {
        if(!sof||!quant||!huffman||at+2>bytes.length)return null;
        const n=(bytes[at]<<8)|bytes[at+1];
        if(n<2||at+n>=bytes.length-1)return null;
        // A single baseline scan: no APP/COM or extra scans hidden after
        // SOS. Escaped 0xff and standard restart markers are the only
        // markers allowed before the final end-of-image.
        let pos=at+n,entropy=false,ended=false;
        while(pos<bytes.length) {
          if(bytes[pos++]!==255){entropy=true;continue;}
          while(bytes[pos]===255)pos++;
          const next=bytes[pos++];
          if(next===0){entropy=true;continue;}
          if(next>=0xd0&&next<=0xd7)continue;
          ended=next===0xd9&&entropy&&pos===bytes.length;break;
        }
        if(!ended)return null;
        parts.push(bytes.subarray(start));
        sos=true;break;
      }
      if(marker===0xd8||marker===0xd9||marker===0||marker===1||(marker>=0xd0&&marker<=0xd7)||at+2>bytes.length)return null;
      const n=(bytes[at]<<8)|bytes[at+1],end=at+n;
      if(n<2||end>bytes.length-2)return null;
      if(marker===0xc0) {
        if(sof++||n<8||bytes[at+2]!==8)return null;
        h=(bytes[at+3]<<8)|bytes[at+4];w=(bytes[at+5]<<8)|bytes[at+6];
        if(!dimensions(w,h,profile)||![1,3].includes(bytes[at+7])||n!==8+3*bytes[at+7])return null;
      } else if(marker===0xdb)quant=true;
      else if(marker===0xc4)huffman=true;
      else if(marker!==0xdd&&marker!==0xfe&&!(marker>=0xe0&&marker<=0xef))return null;
      const app=marker>=0xe0&&marker<=0xef, comment=marker===0xfe;
      const jfif=marker===0xe0&&n===16&&bytes[at+2]===74&&bytes[at+3]===70&&bytes[at+4]===73&&bytes[at+5]===70&&bytes[at+6]===0&&bytes[at+14]===0&&bytes[at+15]===0;
      const adobe=marker===0xee&&n===14&&bytes[at+2]===65&&bytes[at+3]===100&&bytes[at+4]===111&&bytes[at+5]===98&&bytes[at+6]===101;
      if((app&&!jfif&&!adobe)||comment) {if(!strip)return null;}
      else parts.push(bytes.subarray(start,end));
      at=end;
    }
    if(!sos||!sof)return null;
    if(!strip)return {width:w,height:h,bytes};
    const length=parts.reduce((n,p)=>n+p.length,0);
    if(length>PROFILES[profile].jpeg)return null;
    const clean=new Uint8Array(length);let offset=0;
    for(const p of parts){clean.set(p,offset);offset+=p.length;}
    return {width:w,height:h,bytes:clean};
  }
  function validRoster(participants,streams,selfId,version=1) {
    if(!Array.isArray(participants)||participants.length<1||participants.length>32||!Array.isArray(streams)||streams.length>2)return null;
    const ids=new Set(),owners=new Set(),streamIds=new Set(),people=[],sources=[];
    for(const p of participants) {
      if(!keys(p,'userId','username')||!validId(p.userId)||ids.has(p.userId)||typeof p.username!=='string'||!/^[a-z0-9_]{3,32}$/i.test(p.username))return null;
      ids.add(p.userId);people.push({userId:p.userId,username:p.username});
    }
    if(!ids.has(selfId))return null;
    let screens=0;
    for(const s of streams) {
      const profile=version===2?s.profile:'legacy';
      const shape=version===2?keys(s,'streamId','ownerId','kind','width','height','fps','controlCapable','controllerId','profile'):keys(s,'streamId','ownerId','kind','width','height','fps','controlCapable','controllerId');
      if(!shape||!validProfile(profile,s.kind)||
         !nonzero(s.streamId)||streamIds.has(s.streamId)||!ids.has(s.ownerId)||owners.has(s.ownerId)||!kind(s.kind)||
         !dimensions(s.width,s.height,profile)||!fps(s.fps,profile)||typeof s.controlCapable!=='boolean'||
         (s.kind==='camera'&&s.controlCapable)||
         !(s.controllerId===0||(s.controlCapable&&ids.has(s.controllerId)&&s.controllerId!==s.ownerId)))return null;
      if(s.kind==='screen'&&++screens>1)return null;
      owners.add(s.ownerId);streamIds.add(s.streamId);
      sources.push({...s,profile});
    }
    return {participants:people,streams:sources};
  }
  const settingsDefault=()=>({profile:'auto',resolution:0,fps:0,quality:'auto'});
  function effectiveSettings(which,settings,version){
    let profile=version===1?'legacy':settings.profile==='auto'?(which==='screen'?'screen':'motion'):settings.profile;
    if(profile==='screen'&&which!=='screen')profile='motion';
    if(!validProfile(profile,which))profile='legacy';
    const resolution=Math.min(profile==='screen'?720:540,settings.resolution||(profile==='screen'?720:profile==='motion'?360:480));
    const rate=Math.min(PROFILES[profile].fps,settings.fps||(profile==='screen'?6:profile==='motion'?8:3));
    return {profile,resolution,fps:rate,quality:QUALITY[settings.quality]||(profile==='screen'?.72:.58)};
  }
  function statusError(code){return ERRORS[code]||'Запрос видео не принят.';}

  class MediaClient {
    constructor({api,onChange,onNotice,onSessionExpired,peerPermissionPending=()=>false}) {
      this.api=api;this.onChange=onChange;this.onNotice=onNotice;this.onSessionExpired=onSessionExpired;this.peerPermissionPending=peerPermissionPending;
      this.account=null;this.target=null;this.session=null;this.phase='idle';this.viewVisible=false;
      this.settings=settingsDefault();this.generation=0;this.issue='';
      document.addEventListener('visibilitychange',()=>this.visibilityChanged());
      window.addEventListener('pagehide',()=>this.disconnect());
      window.addEventListener('beforeunload',()=>this.disconnect());
    }
    permissionPending() {
      const s=this.session;
      return Boolean(this.phase==='ready'&&s?.source?.phase==='permission'&&!s.source.stream);
    }
    canKeepPermissionSocket(s) {
      return this.phase==='ready'&&(this.permissionPending()||(!s.source&&!s.stopPending&&!s.cancelledStart&&this.peerPermissionPending()));
    }
    visibilityChanged() {
      const s=this.session;if(!s)return;
      if(!document.hidden) {
        if(s.permissionHidden&&performance.now()>=s.permissionHiddenUntil){this.disconnect('Окно разрешений было открыто слишком долго. Подключите видео снова.');return;}
        s.permissionHidden=false;clearTimeout(s.permissionHiddenTimer);return;
      }
      // Permit only a short mobile chooser transition, before any stream
      // exists. A true hidden capture is always stopped immediately.
      if(this.canKeepPermissionSocket(s)) {
        if(!s.permissionHidden){
          s.permissionHidden=true;s.permissionHiddenUntil=performance.now()+8000;
          for(const id of [...s.watchers.keys()])this.removeWatcher(s,id,true);
          if(s.grant)this.revoke(s,true);
          s.permissionHiddenTimer=setTimeout(()=>{
            if(this.current(s)&&document.hidden)this.disconnect('Разрешение видео ожидалось в скрытой вкладке. Откройте Takt и подключите видео снова.');
          },8000);
          this.changed();
        }
      } else this.disconnect('Видео отключено: вкладка скрыта.');
    }
    accountChanged(id) {
      if(this.account===id)return;
      this.disconnect();this.account=validId(id)?id:null;this.settings=settingsDefault();this.issue='';
    }
    changed(type='state'){this.onChange?.(type);}
    current(s){return this.session===s&&this.account===s.selfId;}
    capabilities() {
      return {camera:typeof navigator.mediaDevices?.getUserMedia==='function'&&isSecureContext,
        screen:typeof navigator.mediaDevices?.getDisplayMedia==='function'&&isSecureContext,
        viewer:typeof globalThis.createImageBitmap==='function'||typeof globalThis.Image==='function'};
    }
    snapshot() {
      const s=this.session,src=s?.source;
      return {target:this.target?{...this.target}:null,phase:this.phase,issue:this.issue,version:s?.format.version||0,settings:{...this.settings},
        camera:effectiveSettings('camera',this.settings,s?.format.version||1),screen:effectiveSettings('screen',this.settings,s?.format.version||1),
        source:src?{kind:src.kind,phase:src.phase,streamId:src.streamId||null,width:src.width||0,height:src.height||0,
          profile:src.profile||'legacy',fps:src.fps||0,effectiveFps:src.effectiveFps||0,actualFps:src.actualFps||0,kbps:src.kbps||0,
          sent:src.sent||0,dropped:src.dropped||0,quality:Math.round((src.quality||0)*100)}:null,
        transition:Boolean(s?.cancelledStart||s?.stopPending),
        participants:s?.participants.map(p=>({...p}))||[],streams:s?.streams.map(p=>({...p}))||[],
        watchers:s?[...s.watchers].map(([streamId,w])=>({streamId,phase:w.phase,frames:w.frames,actualFps:w.actualFps||0,kbps:w.kbps||0,dropped:w.dropped||0})):[],
        incoming:s?.incoming?{...s.incoming}:null,outgoing:s?.outgoing?{...s.outgoing}:null,
        grant:s?.grant?{streamId:s.grant.streamId,grantId:s.grant.grantId,ownerId:s.grant.ownerId,
          controllerId:s.grant.controllerId,role:s.grant.role,expiresAt:s.grant.expiresAt}:null};
    }
    setSettings({profile,resolution,fps:rate,quality}) {
      if(profile==='auto'||Object.hasOwn(PROFILES,profile))this.settings.profile=profile;
      if(resolution===0||Object.hasOwn(PRESETS,resolution))this.settings.resolution=Number(resolution);
      if(rate===0||Number.isInteger(rate)&&rate>=1&&rate<=12)this.settings.fps=rate;
      if(quality==='auto'||Object.hasOwn(QUALITY,quality))this.settings.quality=quality;
      const src=this.session?.source;
      if(src?.phase==='active'){src.quality=QUALITY[this.settings.quality]||(src.profile==='screen'?.72:.58);src.autoQuality=this.settings.quality==='auto';src.maxQuality=src.autoQuality?(src.profile==='screen'?.88:.78):src.quality;}
      this.changed();
    }
    open(target) {
      if(!target||target.selfId!==this.account||!validId(target.communityId)||!validId(target.channelId))return;
      if(this.target?.communityId===target.communityId&&this.target.channelId===target.channelId&&
          (this.phase==='ready'||this.phase==='connecting'))return;
      this.disconnect();
      this.target={communityId:target.communityId,channelId:target.channelId,selfId:target.selfId,name:String(target.name||'')};
      void this.connect();
    }
    retry(){if(this.target&&this.phase!=='ready'&&this.phase!=='connecting')void this.connect();}
    async ticket(s){
      const path='communities/'+s.communityId+'/channels/'+s.channelId+'/media-web-ticket';
      let data,format=ENHANCED;
      try{data=await this.api(path,{version:2},s.abort.signal);}
      catch(e){if(!this.current(s)||e?.status!==400||e?.code!=='invalid_request')throw e;format=LEGACY;data=await this.api(path,{},s.abort.signal);}
      const shape=format.version===2?keys(data,'ticket','expiresIn','version')&&data.version===2:keys(data,'ticket','expiresIn');
      if(!shape||typeof data.ticket!=='string'||!TICKET.test(data.ticket)||data.expiresIn!==15)throw new Error('invalid media ticket');
      s.format=format;return data;
    }
    async connect() {
      const t=this.target;
      if(!t||t.selfId!==this.account)return;
      if(document.hidden||!isSecureContext){this.phase='failed';this.issue=document.hidden?'Откройте вкладку и подключите видео снова.':'Видео требует защищённую страницу HTTPS.';this.changed();return;}
      this.issue='';this.phase='connecting';
      const s={...t,participants:[],streams:[],watchers:new Map(),source:null,ws:null,abort:new AbortController(),
        generation:++this.generation,grant:null,incoming:null,outgoing:null,nextRequestTimer:null,
        format:LEGACY,budget:0,budgetAt:performance.now(),stopPending:null,cancelledStart:null};
      this.session=s;this.changed();
      try {
        const data=await this.ticket(s);
        if(!this.current(s))return;
        const ws=new WebSocket('wss://'+location.host+'/api/communities/'+t.communityId+'/channels/'+t.channelId+'/media-web',
          [s.format.protocol,PREFIX+data.ticket]);
        data.ticket='';
        s.ws=ws;ws.binaryType='arraybuffer';
        s.readyTimer=setTimeout(()=>this.fail(s,'Видео-сервер не ответил.'),12000);
        ws.onopen=()=>{if(this.current(s)&&ws.protocol!==s.format.protocol)this.fail(s,'Неверный видео-протокол.');};
        ws.onmessage=e=>this.receive(s,e);
        ws.onerror=()=>this.fail(s,'Не удалось открыть защищённое видео-соединение (WSS). Проверьте сеть и подключитесь снова.');
        ws.onclose=e=>{
          if(!this.current(s))return;
          const expired=e.reason==='session';
          this.fail(s,expired?'Сеанс завершён.':e.reason==='not_found'?'Доступ к видео закрыт.':'Видео-соединение завершено.');
          if(expired)this.onSessionExpired?.();
        };
      }catch(e){
        if(this.current(s)){const expired=e?.status===401;let message='Не удалось получить разрешение на видео. Проверьте сеть и подключитесь снова.';
          if(expired)message='Сеанс завершён.';
          else if(e?.status===403||e?.status===404)message='Доступ к этому видео-каналу закрыт.';
          else if(e?.status===409)message=e.code==='media_busy'?'Этот аккаунт уже подключён к видео в другой вкладке или приложении. Выйдите из прежнего видео-сеанса.':e.code==='media_full'?'Видео-канал заполнен.':'Видео-сеанс уже занят или канал заполнен.';
          else if(e?.status===429)message='Слишком много попыток подключения. Подождите и попробуйте снова.';
          else if(e?.status===503)message='Видео-сервис временно недоступен.';
          this.fail(s,message);
          if(expired)this.onSessionExpired?.();}
      }
    }
    send(s,body) {
      if(!this.current(s)||s.ws?.readyState!==WebSocket.OPEN||s.ws.bufferedAmount>maxBuffer(s.source?.profile||'legacy')){
        this.fail(s,'Видео-соединение перегружено.');return false;
      }
      try{s.ws.send(JSON.stringify(body));return true;}catch{this.fail(s,'Видео-соединение завершено.');return false;}
    }
    receive(s,event) {
      if(!this.current(s))return;
      if(document.hidden){
        if(!s.permissionHidden||performance.now()>=s.permissionHiddenUntil||!this.canKeepPermissionSocket(s)){this.disconnect('Видео отключено: вкладка скрыта.');return;}
        if(typeof event.data!=='string')return;
      }
      if(typeof event.data!=='string')return this.receiveFrame(s,event);
      if(event.data.length>8192)return this.fail(s,'Неверный ответ видео-сервера.');
      let m;try{m=JSON.parse(event.data);}catch{return this.fail(s,'Неверный ответ видео-сервера.');}
      if(this.phase==='connecting'){
        if(!keys(m,'type','version','communityId','channelId','selfId','codec','participants','streams')||
           m.type!=='ready'||m.version!==s.format.version||m.communityId!==s.communityId||m.channelId!==s.channelId||
           m.selfId!==s.selfId||m.codec!==s.format.codec||s.ws.protocol!==s.format.protocol)return this.fail(s,'Неверный видео-протокол.');
        const roster=validRoster(m.participants,m.streams,s.selfId,s.format.version);
        if(!roster)return this.fail(s,'Неверный список видео-участников.');
        clearTimeout(s.readyTimer);this.phase='ready';this.issue='';s.statsTimer=setInterval(()=>this.updateStats(s),1000);this.applyRoster(s,roster);return;
      }
      if(keys(m,'type','n')&&m.type==='ping'&&u32(m.n)){this.send(s,{type:'pong',n:m.n});return;}
      if(keys(m,'type','participants','streams')&&m.type==='roster') {
        const roster=validRoster(m.participants,m.streams,s.selfId,s.format.version);
        if(!roster)return this.fail(s,'Неверный список трансляций.');
        return this.applyRoster(s,roster);
      }
      if(m.type==='started'){
        const profile=s.format.version===2?m.profile:'legacy';
        const shape=s.format.version===2?keys(m,'type','streamId','kind','width','height','fps','profile'):keys(m,'type','streamId','kind','width','height','fps');
        if(shape&&nonzero(m.streamId)&&kind(m.kind)&&validProfile(profile,m.kind)&&dimensions(m.width,m.height,profile)&&fps(m.fps,profile))return this.started(s,{...m,profile});
        return this.fail(s,'Видео-сервер подтвердил неверный поток.');
      }
      if(keys(m,'type','streamId')&&m.type==='stopped'&&nonzero(m.streamId)){
        if(s.stopPending===m.streamId){s.stopPending=null;clearTimeout(s.stopTimer);}
        this.changed();return;
      }
      if(keys(m,'type','streamId','enabled')&&m.type==='watching'&&nonzero(m.streamId)&&typeof m.enabled==='boolean'){
        const w=s.watchers.get(m.streamId);if(w&&m.enabled)w.phase='watching';
        if(!m.enabled&&w)this.removeWatcher(s,m.streamId,false);
        this.changed();return;
      }
      if(keys(m,'type','code')&&m.type==='error'&&typeof m.code==='string'&&Object.hasOwn(ERRORS,m.code)){
        if(s.source?.phase==='starting')this.stopLocal(s,false);
        if(s.cancelledStart){s.cancelledStart=null;clearTimeout(s.startTimer);}
        if(s.stopPending){s.stopPending=null;clearTimeout(s.stopTimer);}
        for(const [id,w] of s.watchers)if(w.phase==='pending')this.removeWatcher(s,id,false);
        if(s.outgoing){s.outgoing=null;clearTimeout(s.outTimer);}
        if(s.incoming?.answered){s.incoming=null;clearTimeout(s.inTimer);}
        this.issue=statusError(m.code);this.onNotice?.(this.issue);this.changed();return;
      }
      if(this.assistance(s,m))return;
      this.fail(s,'Неверный ответ видео-сервера.');
    }
    applyRoster(s,roster) {
      if(!this.current(s))return;
      s.participants=roster.participants;s.streams=roster.streams;
      if(s.source?.phase==='active'&&!s.streams.some(x=>x.streamId===s.source.streamId&&x.ownerId===s.selfId))this.stopLocal(s,false);
      for(const [id] of s.watchers)if(!s.streams.some(x=>x.streamId===id))this.removeWatcher(s,id,false);
      if(s.grant&&!s.streams.some(x=>x.streamId===s.grant.streamId&&x.controllerId===s.grant.controllerId))this.clearGrant(s);
      if(s.incoming&&!s.participants.some(x=>x.userId===s.incoming.requesterId)){s.incoming=null;clearTimeout(s.inTimer);}
      if(s.outgoing&&!s.streams.some(x=>x.streamId===s.outgoing.streamId)){s.outgoing=null;clearTimeout(s.outTimer);}
      this.changed();
    }
    async start(which) {
      const s=this.session,caps=this.capabilities();
      if(!s||this.phase!=='ready'||s.source||s.cancelledStart||s.stopPending||!kind(which)||!caps[which])return;
      const effective=effectiveSettings(which,this.settings,s.format.version);
      const src={kind:which,phase:'permission',generation:++this.generation,stream:null,video:null,canvas:null,overlay:null,
        ...effective,effectiveFps:effective.fps,autoQuality:this.settings.quality==='auto',maxQuality:this.settings.quality==='auto'?(effective.profile==='screen'?.88:.78):effective.quality,timer:null,streamId:null,sent:0,dropped:0,bytesSent:0,seq:0,pressure:0,stable:0};
      this.issue='';s.source=src;this.changed();
      let stream,stage='permission';
      try {
        const size=PRESETS[src.resolution];
        // Invoke the capture/chooser immediately in the user's click. No mic
        // or system audio is requested by the visual feature.
        if(which==='screen')stream=await navigator.mediaDevices.getDisplayMedia({video:{frameRate:{ideal:src.fps}},audio:false});
        else stream=await navigator.mediaDevices.getUserMedia({video:{width:{ideal:size[0]},height:{ideal:size[1]},frameRate:{ideal:src.fps}},audio:false});
        if(!this.current(s)||s.source!==src){stopStream(stream);return;}
        if(document.hidden){stopStream(stream);this.disconnect('Разрешение получено в скрытой вкладке. Откройте Takt и включите источник снова.');return;}
        clearTimeout(s.permissionHiddenTimer);s.permissionHidden=false;
        for(const t of stream.getAudioTracks()){t.stop();stream.removeTrack(t);}
        const tracks=stream.getVideoTracks();
        if(tracks.length!==1||tracks[0].readyState!=='live')throw new Error('no video');
        src.stream=stream;stage='preview';
        tracks[0].addEventListener('ended',()=>{if(this.current(s)&&s.source===src){this.stopLocal(s,true);this.issue='Источник видео остановлен.';this.onNotice?.(this.issue);this.changed();}},{once:true});
        const video=document.createElement('video');
        video.defaultMuted=true;video.muted=true;video.playsInline=true;video.setAttribute('muted','');video.setAttribute('playsinline','');
        // Explicit play is intentional: WebKit can suspend detached autoplay
        // video. Keep the live preview attached while this room is visible.
        video.srcObject=stream;src.video=video;
        src.phase='preview';this.changed();
        await playPreview(video);
        if(!this.current(s)||s.source!==src)return;
        const fitted=fit(video.videoWidth,video.videoHeight,src.resolution,src.profile);
        if(!fitted)throw new Error('invalid preview');
        Object.assign(src,fitted);
        src.canvas=document.createElement('canvas');src.canvas.width=src.width;src.canvas.height=src.height;
        src.overlay=document.createElement('canvas');src.overlay.width=src.width;src.overlay.height=src.height;
        src.phase='starting';
        if(!this.send(s,{type:'start',kind:src.kind,width:src.width,height:src.height,fps:src.fps,controlCapable:src.kind==='screen',...(s.format.version===2?{profile:src.profile}:{})}))return;
        s.startTimer=setTimeout(()=>this.fail(s,'Видео-сервер не подтвердил трансляцию.'),6000);
        this.changed();
      }catch(e){
        stopStream(stream);
        if(this.current(s)&&s.source===src){
          if(document.hidden){this.disconnect('Видео не включено в скрытой вкладке. Откройте Takt и попробуйте снова.');return;}
          clearTimeout(s.permissionHiddenTimer);s.permissionHidden=false;
          this.stopLocal(s,false);
          this.issue=stage==='preview'?'Браузер не запустил предпросмотр. Проверьте разрешения и включите источник снова.':
            e?.name==='NotAllowedError'||e?.name==='SecurityError'?(which==='camera'?'Доступ к камере запрещён. Разрешите камеру для Takt в настройках браузера.':'Выбор экрана отменён или запрещён браузером. Нажмите «Показать экран» и выберите источник.'):
            e?.name==='NotFoundError'?(which==='camera'?'Камера не найдена. Подключите камеру и попробуйте снова.':'Источник экрана не найден.'):
            e?.name==='NotReadableError'||e?.name==='AbortError'?'Источник видео недоступен или занят другой программой. Попробуйте снова.':
            'Не удалось включить источник видео. Проверьте устройство и разрешения браузера.';
          this.onNotice?.(this.issue);this.changed();
        }
      }
    }
    started(s,m) {
      const src=s.source;
      if(!src&&s.cancelledStart&&s.cancelledStart.kind===m.kind) {
        clearTimeout(s.startTimer);s.cancelledStart=null;
        this.requestStop(s,m.streamId);this.changed();return;
      }
      if(!src||src.phase!=='starting'||src.kind!==m.kind||src.width!==m.width||src.height!==m.height||src.fps!==m.fps||src.profile!==m.profile)
        return this.fail(s,'Видео-сервер подтвердил неверный поток.');
      clearTimeout(s.startTimer);
      src.streamId=m.streamId;src.phase='active';src.lastStats=performance.now();src.seq=0;
      s.budget=PROFILES[src.profile].jpeg+9;s.budgetAt=performance.now();
      this.changed();void this.encode(s,src);
    }
    replenish(s,src) {
      const limits=PROFILES[src.profile],now=performance.now();
      s.budget=Math.min(limits.jpeg+9,s.budget+Math.max(0,now-s.budgetAt)*limits.rate/1000);s.budgetAt=now;
    }
    adapt(src,poor,size=0,elapsed=0) {
      const limits=PROFILES[src.profile],target=limits.rate/Math.max(1,src.effectiveFps);
      if(poor){
        src.stable=0;src.pressure++;
        // Screen readability prefers fewer frames over heavy JPEG artifacts;
        // camera motion first reduces compression quality, then frame rate.
        if(src.profile==='screen'&&src.effectiveFps>2&&src.pressure>=2){
          src.effectiveFps--;src.pressure=0;
        }else if(src.autoQuality&&src.quality>.32){
          src.quality=Math.max(.28,src.quality-.045);
        }else if(src.effectiveFps>1&&src.pressure>=2){
          src.effectiveFps--;src.pressure=0;
        }else if(src.autoQuality)src.quality=Math.max(.20,src.quality-.025);
        return;
      }
      src.pressure=0;src.stable++;
      if(src.autoQuality&&size<target*.70&&src.stable%3===0)src.quality=Math.min(src.maxQuality,src.quality+.015);
      if(src.stable>=8&&src.effectiveFps<src.fps&&
         size*1.15<limits.rate/(src.effectiveFps+1)&&elapsed<.7*1000/(src.effectiveFps+1)){
        src.effectiveFps++;src.stable=0;
      }
    }
    updateStats(s) {
      if(!this.current(s)||document.hidden)return;
      const now=performance.now(),src=s.source;
      if(src?.phase==='active') {
        const elapsed=Math.max(1,now-src.lastStats);
        src.actualFps=(src.sent-(src.statsSent||0))*1000/elapsed;
        src.kbps=(src.bytesSent-(src.statsBytes||0))*8/elapsed;
        src.statsSent=src.sent;src.statsBytes=src.bytesSent;src.lastStats=now;
      }
      for(const w of s.watchers.values()){
        const elapsed=Math.max(1,now-w.lastStats);
        w.actualFps=(w.frames-(w.statsFrames||0))*1000/elapsed;
        w.kbps=(w.bytes-(w.statsBytes||0))*8/elapsed;
        w.statsFrames=w.frames;w.statsBytes=w.bytes;w.lastStats=now;
      }
      this.changed('stats');
    }
    async encode(s,src) {
      if(!this.current(s)||s.source!==src||src.phase!=='active'||document.hidden)return;
      const began=performance.now(),limits=PROFILES[src.profile],period=1000/src.effectiveFps;
      let sent=false,size=0,encodeElapsed=0;
      try {
        if(s.ws?.readyState!==WebSocket.OPEN)return this.fail(s,'Видео-соединение завершено.');
        if(src.video.paused) {
          // Resume only the same, already-authorized stream; never reacquire
          // a device or ticket. Repeated interruption ends the source.
          if(src.lastResumeAt&&began-src.lastResumeAt<5000)throw new Error('preview paused');
          src.lastResumeAt=began;await playPreview(src.video);
          if(!this.current(s)||s.source!==src||document.hidden)return;
        }
        this.replenish(s,src);
        if(s.ws.bufferedAmount<=32768&&s.budget>=4096&&src.video.readyState>=2) {
          const ctx=src.canvas.getContext('2d',{alpha:false});
          const vw=src.video.videoWidth,vh=src.video.videoHeight;
          if(vw<1||vh<1)throw new Error('source unavailable');
          const scale=Math.min(src.width/vw,src.height/vh),dw=vw*scale,dh=vh*scale;
          ctx.fillStyle='#0d101c';ctx.fillRect(0,0,src.width,src.height);
          ctx.imageSmoothingEnabled=true;ctx.imageSmoothingQuality='high';
          ctx.drawImage(src.video,(src.width-dw)/2,(src.height-dh)/2,dw,dh);
          let blob=await new Promise(resolve=>src.canvas.toBlob(resolve,'image/jpeg',src.quality));
          if(!this.current(s)||s.source!==src||document.hidden)return;
          // One bounded re-encode only. Metadata and all binary frames are
          // still checked against the exact negotiated JPEG profile.
          if(blob&&blob.size>limits.jpeg){
            src.quality=Math.max(.20,src.quality-.13);
            blob=await new Promise(resolve=>src.canvas.toBlob(resolve,'image/jpeg',src.quality));
          }
          if(!this.current(s)||s.source!==src||document.hidden)return;
          if(blob&&blob.size<=limits.jpeg+8192){
            const raw=new Uint8Array(await blob.arrayBuffer());
            if(!this.current(s)||s.source!==src||document.hidden)return;
            const parsed=inspectJpeg(raw,true,src.profile),jpeg=parsed?.bytes;
            this.replenish(s,src);encodeElapsed=performance.now()-began;
            if(jpeg&&jpeg.length<=limits.jpeg&&parsed.width===src.width&&parsed.height===src.height&&
               s.budget>=jpeg.length+9&&s.ws.bufferedAmount+jpeg.length+9<=maxBuffer(src.profile)&&
               encodeElapsed<Math.max(250,period*2)){
              if(src.seq>0xffffffff){this.stopLocal(s,true);this.changed();return;}
              const packet=new Uint8Array(9+jpeg.length);packet[0]=1;
              const v=new DataView(packet.buffer);v.setUint32(1,src.streamId,false);v.setUint32(5,src.seq++,false);
              packet.set(jpeg,9);s.ws.send(packet);s.budget-=packet.length;src.sent++;src.bytesSent+=packet.length;
              src.lastSendAt=performance.now();size=packet.length;sent=true;
            }
          }
        }
        if(!sent)src.dropped++;
        this.adapt(src,!sent||encodeElapsed>period,size,encodeElapsed);
      }catch{if(this.current(s)&&s.source===src){this.stopLocal(s,true);this.issue='Видео приостановлено браузером или устройством. Включите источник снова.';this.onNotice?.(this.issue);this.changed();}return;}
      if(!this.current(s)||s.source!==src||document.hidden)return;
      // Never send a burst of overdue frames: also pace from the last actual
      // send. A single encoder and bounded byte bucket share the server cap.
      const now=performance.now(),delay=1000/src.effectiveFps;
      src.timer=setTimeout(()=>{void this.encode(s,src);},Math.max(1,delay-(now-began),src.lastSendAt?src.lastSendAt+delay-now:0));
    }
    stop(){const s=this.session;if(s){this.issue='';this.stopLocal(s,true);this.changed();}}
    requestStop(s,id) {
      s.stopPending=id;
      if(this.send(s,{type:'stop',streamId:id}))s.stopTimer=setTimeout(()=>this.fail(s,'Видео-сервер не подтвердил остановку.'),6000);
    }
    stopLocal(s,send) {
      const src=s.source;if(!src)return;
      s.source=null;
      clearTimeout(src.timer);
      stopStream(src.stream);if(src.video){safe(()=>src.video.pause());src.video.srcObject=null;}
      if(src.canvas){src.canvas.width=0;src.canvas.height=0;}if(src.overlay){src.overlay.width=0;src.overlay.height=0;}
      if(s.grant?.role==='owner')this.revoke(s,send);
      if(s.incoming){s.incoming=null;clearTimeout(s.inTimer);}
      if(send&&src.streamId)this.requestStop(s,src.streamId);
      else if(send&&src.phase==='starting')s.cancelledStart={kind:src.kind};
      else clearTimeout(s.startTimer);
    }
    localElements(){const src=this.session?.source;return src?.video?{video:src.video,frame:src.canvas,overlay:src.overlay}:null;}
    watch(streamId,enabled) {
      const s=this.session;if(!s||this.phase!=='ready'||!nonzero(streamId))return;
      if(!enabled){this.removeWatcher(s,streamId,true);this.changed();return;}
      if(!this.capabilities().viewer||s.watchers.has(streamId)||s.watchers.size>=MAX_WATCH)return;
      const info=s.streams.find(x=>x.streamId===streamId&&x.ownerId!==s.selfId);
      if(!info)return;
      const canvas=document.createElement('canvas');canvas.width=info.width;canvas.height=info.height;
      const watcher={phase:'pending',canvas,info,decoding:false,lastSeq:-1,frames:0,dropped:0,bytes:0,lastStats:performance.now(),decodeFailures:0};
      canvas.addEventListener('pointermove',e=>this.pointerMove(s,watcher,e));
      this.issue='';s.watchers.set(streamId,watcher);if(!this.send(s,{type:'watch',streamId,enabled:true}))return;
      this.changed();
    }
    removeWatcher(s,id,send) {
      const w=s.watchers.get(id);if(!w)return;
      if(s.grant?.streamId===id&&s.grant.role==='viewer')this.revoke(s,send);
      if(s.outgoing?.streamId===id){s.outgoing=null;clearTimeout(s.outTimer);}
      s.watchers.delete(id);w.canvas.width=0;w.canvas.height=0;
      if(send)this.send(s,{type:'watch',streamId:id,enabled:false});
    }
    viewerElement(id){return this.session?.watchers.get(id)?.canvas||null;}
    async receiveFrame(s,event) {
      if(this.phase!=='ready'||!(event.data instanceof ArrayBuffer)||event.data.byteLength<=17||event.data.byteLength>17+PROFILES[s.format.version===2?'screen':'legacy'].jpeg)
        return this.fail(s,'Неверный видео-пакет.');
      const v=new DataView(event.data);
      if(v.getUint8(0)!==2)return this.fail(s,'Неверный видео-пакет.');
      const big=v.getBigUint64(1,false);if(big>BigInt(Number.MAX_SAFE_INTEGER))return this.fail(s,'Неверный видео-пакет.');
      const ownerId=Number(big),streamId=v.getUint32(9,false),seq=v.getUint32(13,false);
      const w=s.watchers.get(streamId),info=s.streams.find(x=>x.streamId===streamId&&x.ownerId===ownerId);
      if(!w||!info||w.phase!=='watching'||seq<=w.lastSeq)return;
      w.lastSeq=seq;
      if(event.data.byteLength>17+PROFILES[info.profile].jpeg)return this.fail(s,'Неверный размер видео-кадра.');
      w.bytes+=event.data.byteLength;
      if(w.decoding||performance.now()-event.timeStamp>500){w.dropped++;return;}
      const parsed=inspectJpeg(new Uint8Array(event.data,17),false,info.profile);
      if(!parsed||parsed.width!==info.width||parsed.height!==info.height){w.dropped++;return;}
      w.decoding=true;
      let bitmap;
      try {
        bitmap=await decodeJpeg(parsed.bytes);
        if(!this.current(s)||s.watchers.get(streamId)!==w||(bitmap.naturalWidth||bitmap.width)!==info.width||(bitmap.naturalHeight||bitmap.height)!==info.height)return;
        w.canvas.getContext('2d',{alpha:false}).drawImage(bitmap,0,0);
        const recovered=w.decodeFailures>=3;
        if(w.frames++===0||recovered){if(recovered)this.issue='';this.changed('first-frame');}
        w.decodeFailures=0;
      }catch{w.dropped++;if(this.current(s)&&s.watchers.get(streamId)===w&&++w.decodeFailures===3){this.issue='Кадры поступают, но браузер не смог декодировать видео. Остановите просмотр и попробуйте снова.';this.changed();}}finally{if(typeof bitmap?.close==='function')bitmap.close();else bitmap?.removeAttribute('src');w.decoding=false;}
    }
    setViewVisible(visible) {
      this.viewVisible=Boolean(visible);
      const s=this.session;
      if(!visible&&s?.grant)this.revoke(s,true);
      if(!visible&&s?.outgoing){s.outgoing=null;clearTimeout(s.outTimer);this.changed();}
    }
    requestControl(streamId) {
      const s=this.session;
      if(!s||this.phase!=='ready'||!this.viewVisible||s.outgoing||s.grant)return;
      const info=s.streams.find(x=>x.streamId===streamId&&x.kind==='screen'&&x.controlCapable&&x.ownerId!==s.selfId&&!x.controllerId);
      if(!info||s.watchers.get(streamId)?.phase!=='watching')return;
      s.outgoing={streamId,requestId:null};
      if(this.send(s,{type:'control.request',streamId}))s.outTimer=setTimeout(()=>{if(this.current(s)){s.outgoing=null;this.changed();}},15500);
      this.changed();
    }
    answerControl(allow) {
      const s=this.session,p=s?.incoming;
      if(!s||!p||p.answered||typeof allow!=='boolean')return;
      if(allow&&(!this.viewVisible||s.source?.streamId!==p.streamId||s.source?.kind!=='screen'||s.source.phase!=='active'))return;
      p.answered=true;p.allow=allow;
      this.send(s,{type:'control.answer',streamId:p.streamId,requestId:p.requestId,allow});
      this.changed();
    }
    cancelControl(){const s=this.session;if(s?.grant)this.revoke(s,true);}
    clearGrant(s) {
      s.grant=null;clearTimeout(s.grantTimer);clearTimeout(s.pointerTimer);
      const overlay=s.source?.overlay;if(overlay)overlay.getContext('2d').clearRect(0,0,overlay.width,overlay.height);
      this.changed();
    }
    revoke(s,send) {
      const g=s.grant;if(!g)return;
      this.clearGrant(s);
      if(send)this.send(s,{type:'control.revoke',streamId:g.streamId,grantId:g.grantId});
    }
    assistance(s,m) {
      if(keys(m,'type','streamId','requestId','requesterId','requesterName')&&m.type==='control.request'&&nonzero(m.streamId)&&nonzero(m.requestId)&&validId(m.requesterId)&&typeof m.requesterName==='string') {
        const peer=s.participants.find(p=>p.userId===m.requesterId&&p.username===m.requesterName);
        if(!peer||peer.userId===s.selfId||s.source?.streamId!==m.streamId||s.source.kind!=='screen'||s.source.phase!=='active')return true;
        s.incoming={streamId:m.streamId,requestId:m.requestId,requesterId:m.requesterId,requesterName:peer.username,answered:false,allow:false};
        clearTimeout(s.inTimer);s.inTimer=setTimeout(()=>{if(this.current(s)){s.incoming=null;this.changed();}},15500);
        this.onNotice?.(peer.username+' запрашивает совместный указатель. Откройте предпросмотр.');
        this.changed();return true;
      }
      if(keys(m,'type','streamId','requestId')&&m.type==='control.pending'&&nonzero(m.streamId)&&nonzero(m.requestId)){
        if(s.outgoing?.streamId===m.streamId)s.outgoing.requestId=m.requestId;
        this.changed();return true;
      }
      if(keys(m,'type','streamId','requestId','reason')&&m.type==='control.denied'&&nonzero(m.streamId)&&nonzero(m.requestId)&&typeof m.reason==='string'){
        if(s.outgoing?.requestId===m.requestId||s.outgoing?.streamId===m.streamId){s.outgoing=null;clearTimeout(s.outTimer);}
        if(s.incoming?.requestId===m.requestId){s.incoming=null;clearTimeout(s.inTimer);}
        this.onNotice?.('Запрос совместного указателя отклонён или истёк.');this.changed();return true;
      }
      if(keys(m,'type','streamId','grantId','ownerId','controllerId','expiresIn')&&m.type==='control.granted'&&
         nonzero(m.streamId)&&nonzero(m.grantId)&&validId(m.ownerId)&&validId(m.controllerId)&&m.expiresIn===120){
        const role=m.ownerId===s.selfId?'owner':m.controllerId===s.selfId?'viewer':null;
        if(!role)return false;
        const info=s.streams.find(x=>x.streamId===m.streamId&&x.ownerId===m.ownerId&&x.kind==='screen'&&x.controlCapable);
        const allowed=Boolean(info&&this.viewVisible)&&(role==='owner'?
          s.incoming?.streamId===m.streamId&&s.incoming.requesterId===m.controllerId&&s.incoming.allow&&s.source?.streamId===m.streamId:
          s.outgoing?.streamId===m.streamId&&s.watchers.get(m.streamId)?.phase==='watching');
        s.incoming=s.outgoing=null;clearTimeout(s.inTimer);clearTimeout(s.outTimer);
        if(!allowed){this.send(s,{type:'control.revoke',streamId:m.streamId,grantId:m.grantId});this.changed();return true;}
        s.grant={streamId:m.streamId,grantId:m.grantId,ownerId:m.ownerId,controllerId:m.controllerId,role,
          expiresAt:performance.now()+120000,seq:0,lastSeq:-1,lastAt:0};
        clearTimeout(s.grantTimer);s.grantTimer=setTimeout(()=>{if(this.current(s))this.revoke(s,true);},120000);
        this.changed();return true;
      }
      if(keys(m,'type','streamId','grantId','reason')&&m.type==='control.revoked'&&nonzero(m.streamId)&&nonzero(m.grantId)&&typeof m.reason==='string'){
        if(s.grant?.grantId===m.grantId&&s.grant.streamId===m.streamId)this.clearGrant(s);
        return true;
      }
      if(keys(m,'type','streamId','grantId','controllerId','seq','x','y')&&m.type==='input'&&nonzero(m.streamId)&&nonzero(m.grantId)&&validId(m.controllerId)&&u32(m.seq)&&u16(m.x)&&u16(m.y)){
        const g=s.grant;
        if(!g||g.role!=='owner'||g.grantId!==m.grantId||g.streamId!==m.streamId||g.controllerId!==m.controllerId||m.seq<=g.lastSeq||!this.viewVisible||performance.now()>=g.expiresAt)return true;
        g.lastSeq=m.seq;
        this.drawPointer(s,m.x,m.y);return true;
      }
      return false;
    }
    pointerMove(s,w,e) {
      const g=s.grant,now=performance.now();
      if(!this.current(s)||!this.viewVisible||!e.isTrusted||!g||g.role!=='viewer'||g.streamId!==w.info.streamId||
         now>=g.expiresAt||now-g.lastAt<50||w.phase!=='watching'||!w.frames||s.ws?.bufferedAmount>16384)return;
      const rect=w.canvas.getBoundingClientRect();
      if(rect.width<=0||rect.height<=0||e.clientX<rect.left||e.clientX>rect.right||e.clientY<rect.top||e.clientY>rect.bottom)return;
      const x=Math.round(Math.max(0,Math.min(1,(e.clientX-rect.left)/rect.width))*65535);
      const y=Math.round(Math.max(0,Math.min(1,(e.clientY-rect.top)/rect.height))*65535);
      if(g.seq>0xffffffff){this.revoke(s,true);return;}
      g.lastAt=now;
      this.send(s,{type:'input',streamId:g.streamId,grantId:g.grantId,seq:g.seq++,x,y});
    }
    drawPointer(s,x,y) {
      const overlay=s.source?.overlay;if(!overlay)return;
      const ctx=overlay.getContext('2d'),w=overlay.width,h=overlay.height;
      ctx.clearRect(0,0,w,h);
      const px=x/65535*w,py=y/65535*h;
      ctx.lineWidth=2;ctx.strokeStyle='#fff';ctx.fillStyle='#9187ff';
      ctx.beginPath();ctx.arc(px,py,7,0,Math.PI*2);ctx.fill();ctx.stroke();
      ctx.beginPath();ctx.moveTo(px-11,py);ctx.lineTo(px+11,py);ctx.moveTo(px,py-11);ctx.lineTo(px,py+11);ctx.stroke();
      clearTimeout(s.pointerTimer);s.pointerTimer=setTimeout(()=>ctx.clearRect(0,0,w,h),900);
    }
    fail(s,message) {
      if(!this.current(s))return;
      const target=this.target;this.disconnect('',true);this.target=target;this.phase='failed';this.issue=message;this.changed();this.onNotice?.(message);
    }
    disconnect(message='',preserve=false) {
      const s=this.session;this.session=null;
      this.phase='idle';this.issue=message;if(!preserve)this.target=null;
      if(s){
        s.abort.abort();clearInterval(s.statsTimer);for(const t of [s.readyTimer,s.startTimer,s.stopTimer,s.grantTimer,s.pointerTimer,s.inTimer,s.outTimer,s.permissionHiddenTimer])clearTimeout(t);
        this.stopLocal(s,false);for(const id of [...s.watchers.keys()])this.removeWatcher(s,id,false);
        if(s.ws){s.ws.onmessage=s.ws.onopen=s.ws.onerror=s.ws.onclose=null;safe(()=>s.ws.close(1000));}
      }
      this.changed();if(message)this.onNotice?.(message);
    }
  }
  globalThis.TaktMedia=Object.freeze({MediaClient,inspectJpeg,fit});
})();

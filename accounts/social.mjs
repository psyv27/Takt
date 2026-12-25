// Private social data on the existing authenticated Accounts HTTPS origin.
// Server-readable TLS (not end-to-end encryption). No media or message text
// is logged. Core user_version=2 stays compatible with Build21 rollback.
import {createHash} from 'node:crypto';

const schema = `
  CREATE TABLE takt_social_version(
    id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL CHECK(version=1)
  ) STRICT;
  INSERT INTO takt_social_version(id,version) VALUES(1,1);
  CREATE TABLE social_profiles(
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    display_name TEXT NOT NULL CHECK(length(display_name)<=64 AND length(CAST(display_name AS BLOB))<=256),
    about TEXT NOT NULL CHECK(length(about)<=160 AND length(CAST(about AS BLOB))<=640),
    avatar BLOB CHECK(avatar IS NULL OR length(avatar) BETWEEN 32 AND 32768),
    avatar_version INTEGER NOT NULL CHECK(avatar_version BETWEEN 0 AND 9007199254740991),
    CHECK(avatar IS NULL OR avatar_version>0)
  ) STRICT;
  CREATE TABLE social_contacts(
    lo INTEGER NOT NULL REFERENCES users(id), hi INTEGER NOT NULL REFERENCES users(id),
    requester_id INTEGER NOT NULL REFERENCES users(id),
    accepted INTEGER NOT NULL CHECK(accepted IN (0,1)),
    PRIMARY KEY(lo,hi), CHECK(lo<hi AND requester_id IN(lo,hi))
  ) STRICT;
  CREATE INDEX social_contacts_hi ON social_contacts(hi,lo);
  CREATE TABLE social_blocks(
    blocker_id INTEGER NOT NULL REFERENCES users(id),
    blocked_id INTEGER NOT NULL REFERENCES users(id),
    PRIMARY KEY(blocker_id,blocked_id), CHECK(blocker_id<>blocked_id)
  ) STRICT;
  CREATE INDEX social_blocks_target ON social_blocks(blocked_id,blocker_id);
  CREATE TABLE social_dm_messages(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lo INTEGER NOT NULL REFERENCES users(id), hi INTEGER NOT NULL REFERENCES users(id),
    sender_id INTEGER NOT NULL REFERENCES users(id),
    nonce_hash BLOB NOT NULL CHECK(length(nonce_hash)=32),
    text TEXT NOT NULL CHECK(length(text) BETWEEN 1 AND 500 AND length(CAST(text AS BLOB))<=2000),
    created_at INTEGER NOT NULL CHECK(created_at>=0),
    CHECK(lo<hi AND sender_id IN(lo,hi)), UNIQUE(lo,hi,sender_id,nonce_hash)
  ) STRICT;
  CREATE INDEX social_dm_pair ON social_dm_messages(lo,hi,id DESC);
  CREATE INDEX social_dm_hi ON social_dm_messages(hi,lo,id DESC);
`;

// Called inside the core schema transaction, including on a fresh DB and
// on v1->v2 migration. Unknown/partial feature schema fails closed. Old
// Build21 supports core v2 and leaves these additive tables untouched.
export function migrateSocial(db) {
  if(!db.isTransaction)throw new Error('Social schema requires transaction');
  const marker=db.prepare("SELECT type FROM sqlite_master WHERE name='takt_social_version'").get();
  if(!marker){db.exec(schema);return;}
  if(marker.type!=='table')throw new Error('Unsupported social schema');
  const rows=db.prepare('SELECT id,version FROM takt_social_version').all();
  if(rows.length!==1||rows[0].id!==1||rows[0].version!==1)throw new Error('Unsupported social schema');
  for(const [table,columns] of [
    ['social_profiles','user_id,display_name,about,avatar,avatar_version'],
    ['social_contacts','lo,hi,requester_id,accepted'],
    ['social_blocks','blocker_id,blocked_id'],
    ['social_dm_messages','id,lo,hi,sender_id,nonce_hash,text,created_at']
  ]){
    if(db.prepare("SELECT type FROM sqlite_master WHERE name=?").get(table)?.type!=='table')
      throw new Error('Incomplete social schema');
    db.prepare('SELECT '+columns+' FROM '+table+' LIMIT 0').all();
  }
}
const MAX_AVATAR=32768, MAX_AVATAR_TOTAL=32*1024*1024;
const MAX_CONTACTS=100, MAX_OUTGOING=20, MAX_INCOMING=50, MAX_BLOCKS=100, MAX_BLOCK_ROWS=10000, MAX_PAIRS=10000;
const MAX_DM_PAIR=500, MAX_DM_TOTAL=10000, MAX_DM_PEERS=200, PAGE=50;
const validId=n=>Number.isSafeInteger(n)&&n>0;
const ordered=(a,b)=>[Math.min(a,b),Math.max(a,b)];
const nonceHash=nonce=>createHash('sha256').update(nonce,'ascii').digest();
const keys=(o,...names)=>o&&typeof o==='object'&&!Array.isArray(o)&&Object.keys(o).length===names.length&&names.every(k=>Object.hasOwn(o,k));
const visible=/[^\s\p{Default_Ignorable_Code_Point}\p{M}]/u;
const unsafe=/[\p{Cc}\p{Cs}\p{Zl}\p{Zp}\p{Bidi_Control}]/u;
function normalizedName(raw) {
  if(typeof raw!=='string'||raw.length>40)return;
  const name=raw.trim().replace(/^@/,'');
  return /^[A-Za-z0-9_]{3,32}$/.test(name)?name.toLowerCase():undefined;
}
function profileText(raw,limit,bytes,about=false) {
  if(typeof raw!=='string'||!raw.isWellFormed()||unsafe.test(raw)||raw.length>bytes*2)return;
  const value=raw.trim().normalize('NFC');
  if([...value].length>limit||Buffer.byteLength(value,'utf8')>bytes||(value&&!visible.test(value)))return;
  return value;
}
function dmText(raw) {
  if(typeof raw!=='string'||!raw.isWellFormed())return;
  const text=raw.replace(/\r\n/g,'\n');
  if([...text].length>500||Buffer.byteLength(text,'utf8')>2000||unsafe.test(text.replace(/[\t\n]/g,''))||!visible.test(text))return;
  return text;
}

// Strict bounded baseline 128x128 JPEG subset. Check marker lengths,
// quantization and canonical Huffman tables, SOF/SOS shape and every
// entropy-coded block through EOI. No raster decode, EXIF/ICC/COM,
// embedded thumbnail, progressive/multiple scans or restart markers.
export function validAvatarJpeg(data) {
  if(!Buffer.isBuffer(data)||data.length<32||data.length>MAX_AVATAR||
     data[0]!==255||data[1]!==216||data.at(-2)!==255||data.at(-1)!==217)return false;
  let pos=2, comps=null, jfif=false;
  const quant=new Set(),huffman=new Map();
  function entropy(start,scan) {
    const maxH=Math.max(...comps.map(c=>c.h)),maxV=Math.max(...comps.map(c=>c.v));
    if(comps.some(c=>maxH%c.h||maxV%c.v||!quant.has(c.q))||
       comps.reduce((s,c)=>s+c.h*c.v,0)>10||(comps.length===1&&(maxH!==1||maxV!==1)))return false;
    const bytes=new Uint8Array(data.length-start);let n=0;
    for(let i=start;i<data.length-2;i++){
      const v=data[i];
      if(v===255){if(i+1>=data.length-2||data[++i]!==0)return false;}
      bytes[n++]=v;
    }
    if(!n)return false;
    let bit=0;
    const read=()=>bit<n*8?(bytes[bit>>3]>>(7-(bit++&7)))&1:-1;
    const symbol=table=>{
      let code=0;
      for(let len=1;len<=16;len++){
        const b=read();if(b<0)return -1;
        code=(code<<1)|b;
        if(table[len].has(code))return table[len].get(code);
      }
      return -1;
    };
    const skip=count=>{if(bit+count>n*8)return false;bit+=count;return true;};
    const blocks=Math.ceil(128/(8*maxH))*Math.ceil(128/(8*maxV));
    for(let mcu=0;mcu<blocks;mcu++)for(const c of scan){
      for(let i=0;i<c.h*c.v;i++){
        const dc=symbol(c.dc);
        if(dc<0||dc>11||!skip(dc))return false;
        let k=1;
        while(k<64){
          const ac=symbol(c.ac);if(ac<0)return false;
          if(ac===0)break;
          if(ac===240){k+=16;if(k>64)return false;continue;}
          const run=ac>>4,size=ac&15;k+=run;
          if(!size||size>10||k>=64||!skip(size))return false;
          k++;
        }
      }
    }
    // Only the JPEG-required all-one alignment bits may remain.
    if(n*8-bit>7)return false;
    while(bit<n*8)if(read()!==1)return false;
    return true;
  }
  while(pos<data.length-2){
    if(data[pos++]!==255)return false;
    while(data[pos]===255)pos++;
    const marker=data[pos++];
    if(pos+2>data.length-2)return false;
    const len=data.readUInt16BE(pos);
    if(len<2||pos+len>data.length-2)return false;
    const b=data.subarray(pos+2,pos+len);pos+=len;
    if(marker===0xe0){
      if(jfif||b.length!==14||b.subarray(0,5).toString('latin1')!=='JFIF\x00'||
         b[5]!==1||b[6]>2||b[7]>2||b[12]!==0||b[13]!==0)return false;
      jfif=true;
    }else if(marker===0xdb){
      if(!b.length||b.length%65!==0)return false;
      for(let n=0;n<b.length;n+=65){
        const q=b[n];if(q>3||quant.has(q)||b.subarray(n+1,n+65).includes(0))return false;
        quant.add(q);
      }
    }else if(marker===0xc4){
      let i=0;
      while(i<b.length){
        if(i+17>b.length)return false;
        const key=b[i++],type=key>>4,id=key&15;
        if(type>1||id>3||huffman.has(key))return false;
        const counts=b.subarray(i,i+16);i+=16;
        const total=counts.reduce((a,c)=>a+c,0);
        if(!total||total>256||i+total>b.length)return false;
        const table=Array.from({length:17},()=>new Map()),seen=new Set();let code=0;
        for(let n=1;n<=16;n++){
          for(let j=0;j<counts[n-1];j++){
            // The all-one word is reserved for entropy padding.
            if(code>=(1<<n)-1)return false;
            const symbol=b[i++];
            if(seen.has(symbol)||(type===0?symbol>11:((symbol&15)>10||((symbol&15)===0&&symbol!==0&&symbol!==240))))return false;
            seen.add(symbol);table[n].set(code++,symbol);
          }
          code<<=1;
        }
        huffman.set(key,table);
      }
      if(!i)return false;
    }else if(marker===0xc0){
      if(comps||b.length<9||b[0]!==8||b.readUInt16BE(1)!==128||b.readUInt16BE(3)!==128)return false;
      const count=b[5];if((count!==1&&count!==3)||b.length!==6+3*count)return false;
      comps=[];const ids=new Set();
      for(let i=6;i<b.length;i+=3){
        const id=b[i],h=b[i+1]>>4,v=b[i+1]&15,q=b[i+2];
        if(ids.has(id)||h<1||h>4||v<1||v>4||q>3)return false;
        ids.add(id);comps.push({id,h,v,q});
      }
    }else if(marker===0xda){
      if(!comps||b.length<6||b[0]!==comps.length||b.length!==4+2*comps.length||
         b.at(-3)!==0||b.at(-2)!==63||b.at(-1)!==0)return false;
      const scan=[],ids=new Set();
      for(let i=1;i<1+2*comps.length;i+=2){
        const c=comps.find(x=>x.id===b[i]),dc=huffman.get(b[i+1]>>4),ac=huffman.get(16+(b[i+1]&15));
        if(!c||ids.has(c.id)||!dc||!ac)return false;
        ids.add(c.id);scan.push({...c,dc,ac});
      }
      return entropy(pos,scan);
    }else return false;
  }
  return false;
}


export function socialAccounts(db,{fail,now}) {
  const one=(sql,...args)=>db.prepare(sql).get(...args);
  const rows=(sql,...args)=>db.prepare(sql).all(...args);
  const run=(sql,...args)=>db.prepare(sql).run(...args);
  const invalid=()=>fail(400,'invalid_request');
  const missing=()=>fail(404,'not_found');
  const capacity=()=>fail(409,'limit_reached');
  const dmFull=()=>fail(409,'dm_full');
  const ensureTx=()=>{if(!db.isTransaction)throw new Error('Social action requires transaction');};
  function user(id) {
    if(!validId(id))invalid();
    return one('SELECT id,username,disabled FROM users WHERE id=?',id);
  }
  function byName(raw) {
    const name=normalizedName(raw);
    if(!name)fail(400,'invalid_username');
    return one('SELECT id,username,disabled FROM users WHERE username=?',name);
  }
  function pair(a,b) {
    return one('SELECT lo,hi,requester_id,accepted FROM social_contacts WHERE lo=? AND hi=?',...ordered(a,b));
  }
  const ownBlock=(a,b)=>!!one('SELECT 1 FROM social_blocks WHERE blocker_id=? AND blocked_id=?',a,b);
  const eitherBlock=(a,b)=>ownBlock(a,b)||ownBlock(b,a);
  function shared(a,b) {
    return !!one('SELECT 1 FROM community_members a JOIN community_members b ON a.community_id=b.community_id WHERE a.user_id=? AND b.user_id=? LIMIT 1',a,b);
  }
  function relation(a,b) {
    if(ownBlock(a,b))return 'blocked';
    if(ownBlock(b,a))return 'none'; // don't reveal another user's block
    const r=pair(a,b);
    return !r?'none':r.accepted?'friend':r.requester_id===a?'outgoing':'incoming';
  }
  function hasHistory(a,b){
    return !!one('SELECT 1 FROM social_dm_messages WHERE lo=? AND hi=? LIMIT 1',...ordered(a,b));
  }
  function profileValue(target,mask=false) {
    const base={userId:target.id,username:target.username,displayName:target.username,
      about:'',hasAvatar:false,avatarVersion:0};
    if(mask)return base;
    const p=one('SELECT display_name,about,avatar IS NOT NULL AS has_avatar,avatar_version FROM social_profiles WHERE user_id=?',target.id);
    return p?{...base,displayName:p.display_name||target.username,about:p.about,
      hasAvatar:Boolean(p.has_avatar),avatarVersion:p.avatar_version}:base;
  }
  function profile(actor,id=actor.id) {
    ensureTx();
    const target=user(id);
    if(!target||target.disabled)missing();
    if(actor.id===id)return {profile:profileValue(target)};
    if(eitherBlock(actor.id,id))missing();
    const r=pair(actor.id,id);
    if(r?.accepted||shared(actor.id,id))return {profile:profileValue(target)};
    if(r)return {profile:profileValue(target,true)};
    missing();
  }
  function updateProfile(actor,data) {
    ensureTx();
    if(!keys(data,'displayName','about'))invalid();
    const display=profileText(data.displayName,64,256),about=profileText(data.about,160,640);
    if(display===undefined||about===undefined)invalid();
    run(`INSERT INTO social_profiles(user_id,display_name,about,avatar,avatar_version)
      VALUES(?,?,?,NULL,0) ON CONFLICT(user_id) DO UPDATE SET display_name=excluded.display_name,about=excluded.about`,
      actor.id,display,about);
    return profile(actor);
  }
  function changeAvatar(actor,data) {
    ensureTx();
    if(!keys(data,'jpeg'))invalid();
    let bytes=null;
    if(data.jpeg!==null){
      if(typeof data.jpeg!=='string')invalid();
      if(data.jpeg.length>Math.ceil(MAX_AVATAR/3)*4)fail(413,'large');
      if(!/^[A-Za-z0-9+/]+={0,2}$/.test(data.jpeg)||data.jpeg.length%4!==0)invalid();
      bytes=Buffer.from(data.jpeg,'base64');
      if(bytes.length>MAX_AVATAR)fail(413,'large');
      if(bytes.toString('base64')!==data.jpeg||!validAvatarJpeg(bytes))invalid();
    }
    const old=one('SELECT avatar,avatar_version FROM social_profiles WHERE user_id=?',actor.id);
    if((!bytes&&!old?.avatar)||(bytes&&old?.avatar&&bytes.equals(Buffer.from(old.avatar))))return profile(actor);
    const version=(old?.avatar_version??0)+1;
    if(!validId(version))capacity();
    if(bytes){
      const total=one('SELECT coalesce(sum(length(avatar)),0) n FROM social_profiles').n;
      if(total-(old?.avatar?.byteLength??0)+bytes.length>MAX_AVATAR_TOTAL)capacity();
    }
    run(`INSERT INTO social_profiles(user_id,display_name,about,avatar,avatar_version)
      VALUES(?,'','',?,?) ON CONFLICT(user_id) DO UPDATE SET avatar=excluded.avatar,avatar_version=excluded.avatar_version`,
      actor.id,bytes,version);
    return profile(actor);
  }
  function avatar(actor,id) {
    if(!profile(actor,id).profile.hasAvatar)missing();
    const value=one('SELECT avatar FROM social_profiles WHERE user_id=?',id)?.avatar;
    if(!value)missing();
    return Buffer.from(value);
  }
  function lookup(actor,data) {
    ensureTx();
    if(!keys(data,'username'))invalid();
    const target=byName(data.username);
    if(!target||target.id===actor.id||target.disabled||ownBlock(target.id,actor.id))missing();
    return {contact:{userId:target.id,username:target.username,relation:relation(actor.id,target.id)}};
  }
  function contacts(actor) {
    ensureTx();
    const ids=rows(`SELECT CASE WHEN lo=? THEN hi ELSE lo END id FROM social_contacts WHERE lo=? OR hi=?
      UNION SELECT blocked_id id FROM social_blocks WHERE blocker_id=? ORDER BY id`,actor.id,actor.id,actor.id,actor.id);
    return {contacts:ids.map(({id})=>{
      const target=user(id),rel=relation(actor.id,id);
      const mask=target.disabled||rel==='blocked'||(rel!=='friend'&&!shared(actor.id,id));
      return {...profileValue(target,mask),relation:rel};
    })};
  }
  const totalPairs=id=>one('SELECT count(*) n FROM social_contacts WHERE lo=? OR hi=?',id,id).n;
  const outgoing=id=>one('SELECT count(*) n FROM social_contacts WHERE requester_id=? AND accepted=0',id).n;
  const incoming=id=>one('SELECT count(*) n FROM social_contacts WHERE (lo=? OR hi=?) AND requester_id<>? AND accepted=0',id,id,id).n;
  function contactAction(actor,action,data) {
    ensureTx();
    const id=actor.id;
    if(action==='contact.request'||action==='contact.block'){
      if(!keys(data,'username'))invalid();
      const target=byName(data.username);
      if(!target||target.id===id)missing();
      const other=target.id,p=pair(id,other),[lo,hi]=ordered(id,other);
      if(action==='contact.request'){
        if(target.disabled||eitherBlock(id,other))missing();
        if(p){
          if(p.accepted||p.requester_id===id)return {ok:true};
          fail(409,'contact_conflict'); // reverse request is never acceptance
        }
        if(totalPairs(id)>=MAX_CONTACTS||totalPairs(other)>=MAX_CONTACTS||outgoing(id)>=MAX_OUTGOING||
           incoming(other)>=MAX_INCOMING||one('SELECT count(*) n FROM social_contacts').n>=MAX_PAIRS)capacity();
        run('INSERT INTO social_contacts(lo,hi,requester_id,accepted) VALUES(?,?,?,0)',lo,hi,id);
      }else {
        if(ownBlock(id,other))return {ok:true};
        // A known peer can be blocked after disabling/blocking the actor;
        // unknown blocked/disabled users stay hidden.
        if((target.disabled||ownBlock(other,id))&&!p&&!hasHistory(id,other))missing();
        if(one('SELECT count(*) n FROM social_blocks WHERE blocker_id=?',id).n>=MAX_BLOCKS||one('SELECT count(*) n FROM social_blocks').n>=MAX_BLOCK_ROWS)capacity();
        run('INSERT INTO social_blocks(blocker_id,blocked_id) VALUES(?,?)',id,other);
        run('DELETE FROM social_contacts WHERE lo=? AND hi=?',lo,hi);
      }
      return {ok:true};
    }
    if(!keys(data,'userId')||!validId(data.userId)||data.userId===id)invalid();
    const other=data.userId,[lo,hi]=ordered(id,other),p=pair(id,other);
    if(action==='contact.unblock'){
      if(!ownBlock(id,other))missing();
      run('DELETE FROM social_blocks WHERE blocker_id=? AND blocked_id=?',id,other);
      return {ok:true};
    }
    if(!p)missing();
    switch(action){
      case 'contact.accept':
        if(user(other)?.disabled!==0||eitherBlock(id,other)||(!p.accepted&&p.requester_id!==other))missing();
        if(!p.accepted)run('UPDATE social_contacts SET accepted=1 WHERE lo=? AND hi=?',lo,hi);
        break;
      case 'contact.decline':
        if(p.accepted||p.requester_id!==other)missing();
        run('DELETE FROM social_contacts WHERE lo=? AND hi=?',lo,hi);break;
      case 'contact.cancel':
        if(p.accepted||p.requester_id!==id)missing();
        run('DELETE FROM social_contacts WHERE lo=? AND hi=?',lo,hi);break;
      case 'contact.remove':
        if(!p.accepted)missing();
        run('DELETE FROM social_contacts WHERE lo=? AND hi=?',lo,hi);break;
      default:invalid();
    }
    return {ok:true};
  }

  function canSend(actor,peer) {
    return Boolean(peer&&peer.id!==actor.id&&!peer.disabled&&pair(actor.id,peer.id)?.accepted&&!eitherBlock(actor.id,peer.id));
  }
  const projection='m.id,m.sender_id AS senderId,u.username,m.text,m.created_at AS createdAt';
  const from='FROM social_dm_messages m JOIN users u ON u.id=m.sender_id';
  function conversations(actor) {
    ensureTx();
    const id=actor.id;
    const past=rows(`SELECT CASE WHEN lo=? THEN hi ELSE lo END peer,max(id) last
      FROM social_dm_messages WHERE lo=? OR hi=? GROUP BY peer`,id,id,id);
    const byPeer=new Map(past.map(x=>[x.peer,x.last]));
    for(const {peer} of rows('SELECT CASE WHEN lo=? THEN hi ELSE lo END peer FROM social_contacts WHERE accepted=1 AND (lo=? OR hi=?)',id,id,id)){
      if(!byPeer.has(peer))byPeer.set(peer,0);
    }
    return {conversations:[...byPeer.entries()].sort((a,b)=>b[1]-a[1]||a[0]-b[0]).map(([peerId,last])=>{
      const peer=user(peerId),rel=relation(id,peerId);
      const updatedAt=last?one('SELECT created_at FROM social_dm_messages WHERE id=?',last).created_at:0;
      return {userId:peerId,username:peer.username,relation:rel,canSend:canSend(actor,peer),
        hasMessages:Boolean(last),lastMessageId:last,updatedAt};
    })};
  }
  function history(actor,peerId,before) {
    ensureTx();
    const peer=user(peerId);
    if(!peer||peerId===actor.id)missing();
    const [lo,hi]=ordered(actor.id,peerId),allowed=canSend(actor,peer);
    if(!allowed&&!hasHistory(actor.id,peerId))missing();
    let result;
    if(before!==undefined){
      if(!validId(before))invalid();
      if(!one('SELECT 1 FROM social_dm_messages WHERE lo=? AND hi=? AND id=?',lo,hi,before))missing();
      result=rows('SELECT '+projection+' '+from+' WHERE m.lo=? AND m.hi=? AND m.id<? ORDER BY m.id DESC LIMIT ?',lo,hi,before,PAGE+1);
    }else result=rows('SELECT '+projection+' '+from+' WHERE m.lo=? AND m.hi=? ORDER BY m.id DESC LIMIT ?',lo,hi,PAGE+1);
    return {peerId,canSend:allowed,messages:result.slice(0,PAGE).reverse().map(x=>({...x})),hasMore:result.length>PAGE};
  }
  const historyPeers=id=>one(`SELECT count(*) n FROM(
    SELECT hi AS peer FROM social_dm_messages WHERE lo=? GROUP BY hi
    UNION SELECT lo AS peer FROM social_dm_messages WHERE hi=? GROUP BY lo)`,id,id).n;
  function send(actor,data) {
    ensureTx();
    if(!keys(data,'userId','text','clientNonce')||!validId(data.userId))invalid();
    const peerId=data.userId,peer=user(peerId);
    if(!canSend(actor,peer))missing(); // authorize before checking any nonce
    if(typeof data.clientNonce!=='string'||!/^[a-f0-9]{32}$/.test(data.clientNonce))invalid();
    const text=dmText(data.text);if(text===undefined)invalid();
    const [lo,hi]=ordered(actor.id,peerId),nonce=nonceHash(data.clientNonce);
    const receipt=one('SELECT id,text FROM social_dm_messages WHERE lo=? AND hi=? AND sender_id=? AND nonce_hash=?',lo,hi,actor.id,nonce);
    const byId=id=>({...one('SELECT '+projection+' '+from+' WHERE m.id=?',id)});
    if(receipt){
      if(receipt.text!==text)fail(409,'nonce_conflict');
      return {peerId,message:byId(receipt.id)};
    }
    const count=one('SELECT count(*) n FROM social_dm_messages WHERE lo=? AND hi=?',lo,hi).n;
    // Never prune prior private messages to make space. An exact existing
    // authorized retry above succeeds even at full quota.
    if(count>=MAX_DM_PAIR||one('SELECT count(*) n FROM social_dm_messages').n>=MAX_DM_TOTAL||
       (!count&&(historyPeers(actor.id)>=MAX_DM_PEERS||historyPeers(peerId)>=MAX_DM_PEERS)))dmFull();
    const id=run('INSERT INTO social_dm_messages(lo,hi,sender_id,nonce_hash,text,created_at) VALUES(?,?,?,?,?,?)',
      lo,hi,actor.id,nonce,text,now()).lastInsertRowid;
    return {peerId,message:byId(id)};
  }
  return {profile,updateProfile,changeAvatar,avatar,lookup,contacts,contactAction,conversations,history,send};
}

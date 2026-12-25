// Independent real HTTPS acceptance: profiles, private avatar bytes, explicit
// contacts and retained two-party DMs. All identities/images are synthetic.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {mkdtempSync, rmSync, realpathSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,dirname,basename} from 'node:path';
import {once} from 'node:events';
import {request} from 'node:https';
import {accountServer, openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';

// Generated synthetic 128×128 color circle, baseline JPEG, JFIF only.
const avatar64='/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAkGBggGBQkIBwgKCQkKDRYODQwMDRoTFBAWHxwhIB8cHh4jJzIqIyUvJR4eKzssLzM1ODg4ISo9QTw2QTI3ODX/2wBDAQkKCg0LDRkODhk1JB4kNTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTU1NTX/wAARCACAAIADASIAAhEBAxEB/8QAGQABAQEBAQEAAAAAAAAAAAAAAAUGBAEC/8QAMhAAAgEDAgMEBwkAAAAAAAAAAAECAwQRBSEGMUESkaGxFSI1U2Fx0RYyQnOCkqKywf/EABkBAQEBAQEBAAAAAAAAAAAAAAACAQMEBf/EABkRAQEBAQEBAAAAAAAAAAAAAAABAhExEv/aAAwDAQACEQMRAD8AxwAPvgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAGj0nSYW9KNavFSrSSaUl9zr3lZzdVlvE600K4uIqdRqjFt7ST7XcUI8OWyiu1Vqt43aaS8iqDvMSJ7Uv7OWvvK37l9DhueH69GDnRnGsorOMYk/kjRAXGadrEyi4ycZJpp4afNHhqdR0unfU24qMKy3U8c/gzLyi4ycZJpp4afNHDWflUvXgAJaAAAAAAAApaFaK4vXUmm40UpLD/Fnb/e40pK4cilY1JYWXUab68kVT04nIi+gALYAAAQeIrRQqQuYJ+u+zN52zjbwz3F44dcinpNVtJtOLWem6I3OwnrLAA8zoAAAAAAAA0fDns+f5r8kVDO8P3MaN3OlOUYqqlhvrJcl4s0R6cXuUX0ABbAAADh1v2RW/T/ZHcROI7mLVO3jKLafbmuq2282Ru8hPUMAHmdAAAAAAAAHsZOMlKLaaeU1zRqNL1GF9QUZPFaC9dPr8UZY9jJxkpRbTTymuaKzr5ZZ1tgQbTiKUIqN1B1N3mccJ93IoR1yxcU3WcW1ycHleB3m5UcruBw+mrH3/APCX0OK54jTg421KSbW0542fyF3IcqnfX1OwodupvJ7RgucmZOrVnXqyqVZOU5PLbFWrOvVlUqycpyeW2fBx1r6XJwABDQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB//9k=';
const avatar=Buffer.from(avatar64,'base64');
const nonce=()=>randomBytes(16).toString('hex');
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
const sortedKeys=(obj,keys)=>assert.deepEqual(Object.keys(obj).sort(),[...keys].sort());

test('social HTTPS: explicit mutual friends, scoped avatars, private durable paged DMs, block and lookup quota', {timeout:90_000}, async()=>{
  const root=realpathSync(tmpdir());
  const dir=mkdtempSync(join(root,'takt-social-contract-'));
  const path=join(dir,'accounts.sqlite');
  const tls=testCertificate();
  const owner=creds('social_admin'), alice=creds('social_alice'), bob=creds('social_bob');
  const carol=creds('social_carol'), outsider=creds('social_outside'), limiter=creds('social_limiter');
  let now=1_800_200_000, store, server, base;
  async function start(first=false){
    store=openAccounts(path,()=>now);
    if(first)await store.initialize(owner);
    assert.ok(store.ready());
    assert.equal(store.db.prepare('PRAGMA user_version').get().user_version,2);
    server=accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');
    base='https://127.0.0.1:'+server.address().port;
  }
  async function stop(){
    if(server){const closing=new Promise((resolve,reject)=>server.close(e=>e?reject(e):resolve()));server.closeAllConnections();await closing;server=undefined;}
    if(store){store.close();store=undefined;}
  }
  async function http(route,{cookie,body,status=200,raw=false,origin,fetchSite}={}){
    const post=body!==undefined;
    const req=request(base+route,{ca:tls.cert,agent:false,method:post?'POST':'GET',timeout:7000,
      headers:{...(cookie?{Cookie:cookie}:{}),...(post?{'Content-Type':'application/json','X-Takt':'1',Origin:origin??base}:{}),
        ...(fetchSite?{'Sec-Fetch-Site':fetchSite}:{})}});
    req.on('timeout',()=>req.destroy(new Error('Request timed out')));
    const response=once(req,'response');req.end(post?JSON.stringify(body):undefined);
    const [res]=await response;const chunks=[];for await(const chunk of res)chunks.push(chunk);
    const bytes=Buffer.concat(chunks);const value=raw&&res.statusCode===200?bytes:JSON.parse(bytes);
    assert.ok((Array.isArray(status)?status:[status]).includes(res.statusCode),route+' status '+res.statusCode+' '+(value?.error??''));
    assert.equal(res.headers['cache-control'],'no-store');
    if(raw&&res.statusCode===200)assert.equal(res.headers['content-type'],'image/jpeg');
    return {value,cookie:res.headers['set-cookie']?.[0].split(';')[0]};
  }
  const login=(credentials,register=false)=>http(register?'/api/register':'/api/login',{body:credentials});
  const act=async(cookie,action,params={},status=200)=>(await http('/api/action',{cookie,status,body:{action,...params}})).value;
  const get=async(cookie,route,status=200,raw=false)=>(await http(route,{cookie,status,raw})).value;
  const lookup=async(cookie,username,status=200)=>(await http('/api/contacts/lookup',{cookie,status,body:{username}})).value;
  const prof=(cookie,uid,status=200)=>get(cookie,uid?'/api/profiles/'+uid:'/api/profile',status);
  const contacts=cookie=>get(cookie,'/api/contacts');
  const contact=(cookie,uid)=>contacts(cookie).then(r=>r.contacts.find(x=>x.userId===uid));
  const send=(cookie,uid,text,clientNonce=nonce(),status=200)=>act(cookie,'dm.send',{userId:uid,text,clientNonce},status);
  const history=(cookie,uid,status=200,before)=>get(cookie,'/api/dms/'+uid+'/messages'+(before?'/before/'+before:''),status);
  const upload=async(cookie,jpeg,status=200)=>(await http('/api/profile/avatar',{cookie,status,body:{jpeg}})).value;
  const profileKeys=['userId','username','displayName','about','hasAvatar','avatarVersion'];
  const messageKeys=['id','senderId','username','text','createdAt'];
  try{
    await start(true);
    const admin=await login(owner),a=await login(alice,true),b=await login(bob,true),c=await login(carol,true),d=await login(outsider,true),l=await login(limiter,true);
    const [aid,bid,cid,did]=[a,b,c,d].map(x=>x.value.user.id);
    assert.ok(aid!==bid&&bid!==cid&&cid!==did);
    for(const x of [a,b,c]){const p=(await prof(x.cookie)).profile;sortedKeys(p,profileKeys);assert.equal(p.userId,x.value.user.id);assert.equal(p.username,x.value.user.username);assert.equal(p.displayName,p.username);assert.equal(p.about,'');assert.equal(p.hasAvatar,false);}
    await prof(undefined,aid,401);await prof(d.cookie,aid,404);await prof(admin.cookie,aid,404);
    await get(d.cookie,'/api/profiles/'+aid+'/avatar',404);
    const p=(await act(a.cookie,'profile.update',{displayName:'Алиса Social',about:'Synthetic short description'})).profile;
    assert.equal(p.userId,aid);assert.equal(p.username,alice.username);assert.equal(p.displayName,'Алиса Social');assert.equal(p.about,'Synthetic short description');
    await act(a.cookie,'profile.update',{displayName:'x'.repeat(65),about:''},400);
    await act(a.cookie,'profile.update',{displayName:'Bad\u202Ename',about:''},400);
    await http('/api/action',{cookie:a.cookie,body:{action:'profile.update',displayName:'foreign',about:''},origin:'https://example.invalid',status:403});
    await http('/api/profile/avatar',{cookie:a.cookie,body:{jpeg:avatar64},fetchSite:'cross-site',status:403});
    const withAvatar=(await upload(a.cookie,avatar64)).profile;
    assert.equal(withAvatar.hasAvatar,true);assert.ok(withAvatar.avatarVersion>p.avatarVersion);
    assert.deepEqual(await get(a.cookie,'/api/profiles/'+aid+'/avatar',200,true),avatar);
    const exif=Buffer.concat([avatar.subarray(0,2),Buffer.from([0xff,0xe1,0,8,0x45,0x78,0x69,0x66,0,0]),avatar.subarray(2)]);
    await upload(a.cookie,exif.toString('base64'),400);
    await upload(a.cookie,avatar64.slice(0,-4),400);
    await upload(a.cookie,'data:image/jpeg;base64,'+avatar64,400);
    await upload(a.cookie,Buffer.alloc(33000).toString('base64'),[400,413]);
    assert.deepEqual(await get(a.cookie,'/api/profiles/'+aid+'/avatar',200,true),avatar);

    // Actual shared membership grants profile/avatar, not DM authority.
    const group=(await act(a.cookie,'community.create',{name:'Synthetic social integration'})).communityId;
    const invitation=(await act(a.cookie,'invite.create',{communityId:group})).code;
    await act(c.cookie,'invite.accept',{code:invitation});
    assert.equal((await prof(c.cookie,aid)).profile.displayName,'Алиса Social');
    assert.deepEqual(await get(c.cookie,'/api/profiles/'+aid+'/avatar',200,true),avatar);
    await prof(admin.cookie,aid,404);await send(c.cookie,aid,'Shared group does not allow DM',nonce(),404);
    await history(c.cookie,aid,404);
    const chan=(await get(a.cookie,'/api/communities/'+group)).channels.find(x=>x.kind==='text').id;
    await act(a.cookie,'message.send',{communityId:group,channelId:chan,text:'Old community message stays',clientNonce:nonce()});

    const found=(await lookup(a.cookie,'SOCIAL_BOB')).contact;
    sortedKeys(found,['userId','username','relation']);assert.equal(found.userId,bid);assert.equal(found.username,bob.username);assert.equal(found.relation,'none');
    await history(a.cookie,bid,404);await send(a.cookie,bid,'Not accepted',nonce(),404);
    assert.deepEqual(await act(a.cookie,'contact.request',{username:bob.username}),{ok:true});
    assert.equal((await contact(a.cookie,bid)).relation,'outgoing');assert.equal((await contact(b.cookie,aid)).relation,'incoming');
    const pending=await contact(b.cookie,aid);assert.equal(pending.displayName,alice.username);assert.equal(pending.about,'');assert.equal(pending.hasAvatar,false);
    sortedKeys(pending,[...profileKeys,'relation']);
    const pendingProfile=(await prof(b.cookie,aid)).profile;sortedKeys(pendingProfile,profileKeys);assert.equal(pendingProfile.displayName,alice.username);assert.equal(pendingProfile.about,'');assert.equal(pendingProfile.hasAvatar,false);assert.equal(pendingProfile.avatarVersion,0);
    await get(b.cookie,'/api/profiles/'+aid+'/avatar',404);
    await act(b.cookie,'contact.request',{username:alice.username},409);
    await act(a.cookie,'contact.accept',{userId:bid},404);
    await act(b.cookie,'contact.accept',{userId:aid});
    assert.equal((await contact(a.cookie,bid)).relation,'friend');assert.equal((await contact(b.cookie,aid)).relation,'friend');
    assert.equal((await prof(b.cookie,aid)).profile.displayName,'Алиса Social');
    assert.deepEqual(await get(b.cookie,'/api/profiles/'+aid+'/avatar',200,true),avatar);
    const empty=(await get(a.cookie,'/api/dms')).conversations.find(x=>x.userId===bid);
    sortedKeys(empty,['userId','username','relation','canSend','hasMessages','lastMessageId','updatedAt']);
    assert.deepEqual({hasMessages:empty.hasMessages,lastMessageId:empty.lastMessageId,updatedAt:empty.updatedAt,canSend:empty.canSend},
      {hasMessages:false,lastMessageId:0,updatedAt:0,canSend:true});

    const n=nonce(),first=await send(a.cookie,bid,'First private synthetic message',n);
    sortedKeys(first,['peerId','message']);sortedKeys(first.message,messageKeys);assert.equal(first.peerId,bid);assert.equal(first.message.senderId,aid);
    assert.deepEqual(await send(a.cookie,bid,'First private synthetic message',n),first);
    await send(a.cookie,bid,'Changed text for same nonce',n,409);
    const expected=[first.message];
    for(let i=1;i<=54;i++){
      if(i%15===0)now+=61;
      const sender=i%2?b:a,peerId=i%2?aid:bid;
      expected.push((await send(sender.cookie,peerId,'Synthetic retained '+i,nonce())).message);
    }
    const latest=await history(a.cookie,bid);
    sortedKeys(latest,['peerId','canSend','messages','hasMore']);assert.equal(latest.peerId,bid);assert.equal(latest.canSend,true);assert.equal(latest.hasMore,true);
    assert.deepEqual(latest.messages,expected.slice(-50));
    const older=await history(a.cookie,bid,200,latest.messages[0].id);
    assert.equal(older.hasMore,false);assert.deepEqual(older.messages,expected.slice(0,5));
    assert.deepEqual((await history(b.cookie,aid)).messages,latest.messages);
    await history(admin.cookie,bid,404);await history(d.cookie,aid,404);
    await history(undefined,bid,401);
    assert.equal((await get(a.cookie,'/api/dms')).conversations.find(x=>x.userId===bid).lastMessageId,expected.at(-1).id);

    // An administrative suspension revokes sessions and future sends without
    // deleting the accepted relation or the two participants' retained history.
    // Clients must not assume relation=friend implies canSend=true.
    await act(admin.cookie,'user.disable',{userId:bid,disabled:true});
    await prof(a.cookie,bid,404);
    await send(a.cookie,bid,'Suspended peer send',nonce(),404);
    await history(b.cookie,aid,401);
    const suspended=(await get(a.cookie,'/api/dms')).conversations.find(x=>x.userId===bid);
    assert.equal(suspended.relation,'friend');assert.equal(suspended.canSend,false);
    const suspendedHistory=await history(a.cookie,bid);
    assert.equal(suspendedHistory.canSend,false);assert.deepEqual(suspendedHistory.messages,latest.messages);
    await act(admin.cookie,'user.disable',{userId:bid,disabled:false});
    b.cookie=(await login(bob)).cookie;
    assert.equal((await history(a.cookie,bid)).canSend,true);
    assert.deepEqual((await history(b.cookie,aid)).messages,latest.messages);
    // Blocking does not disclose the blocker, nor remove either participant's
    // existing history. It revokes profile/avatar access and all future sends.
    await act(b.cookie,'contact.block',{username:alice.username});
    assert.equal((await contact(b.cookie,aid)).relation,'blocked');
    assert.equal(await contact(a.cookie,bid),undefined);
    await lookup(a.cookie,bob.username,404);
    await prof(a.cookie,bid,404);await prof(b.cookie,aid,404);
    await get(b.cookie,'/api/profiles/'+aid+'/avatar',404);
    await send(a.cookie,bid,'Blocked send',nonce(),404);
    await send(b.cookie,aid,'Blocker send',nonce(),404);
    assert.equal((await history(a.cookie,bid)).canSend,false);
    assert.equal((await history(b.cookie,aid)).canSend,false);
    assert.deepEqual((await history(a.cookie,bid)).messages,latest.messages);
    assert.deepEqual((await history(b.cookie,aid)).messages,latest.messages);
    const dm=(await get(a.cookie,'/api/dms')).conversations.find(x=>x.userId===bid);
    assert.equal(dm.relation,'none');assert.equal(dm.canSend,false);
    await act(b.cookie,'contact.unblock',{userId:aid});
    assert.equal((await history(a.cookie,bid)).canSend,false); // no implicit restoration
    await act(a.cookie,'contact.request',{username:bob.username});
    await act(b.cookie,'contact.accept',{userId:aid});
    assert.equal((await history(a.cookie,bid)).canSend,true);
    await act(a.cookie,'contact.remove',{userId:bid});
    assert.equal((await history(a.cookie,bid)).canSend,false);
    assert.deepEqual((await history(a.cookie,bid)).messages,latest.messages);

    // Decline and cancel are directional, each leaves no relationship.
    await act(c.cookie,'contact.request',{username:outsider.username});
    await act(d.cookie,'contact.decline',{userId:cid});
    assert.equal(await contact(c.cookie,did),undefined);
    await act(c.cookie,'contact.request',{username:outsider.username});
    await act(c.cookie,'contact.cancel',{userId:did});
    assert.equal(await contact(d.cookie,cid),undefined);
    assert.equal((await upload(a.cookie,null)).profile.hasAvatar,false);
    await get(a.cookie,'/api/profiles/'+aid+'/avatar',404);
    const reset=(await act(a.cookie,'profile.update',{displayName:'',about:''})).profile;
    assert.equal(reset.displayName,alice.username);assert.equal(reset.about,'');

    // Failed exact lookups consume persistent account-scoped quota across
    // sessions/restarts; a different cookie cannot enumerate faster.
    now+=61;
    for(let i=0;i<10;i++)await lookup(l.cookie,'missing_'+i,404);
    await lookup(l.cookie,'missing_10',429);
    const otherLogin=await login(limiter);
    await lookup(otherLogin.cookie,'missing_11',429);
    await stop();await start();
    await lookup(otherLogin.cookie,'missing_12',429);
    now+=61;
    await lookup(otherLogin.cookie,'missing_13',404);
    assert.equal((await prof(a.cookie)).profile.username,alice.username);
    assert.equal((await prof(a.cookie)).profile.displayName,alice.username);
    assert.deepEqual((await history(a.cookie,bid)).messages,latest.messages);
    assert.deepEqual((await history(a.cookie,bid,200,latest.messages[0].id)).messages,expected.slice(0,5));
    assert.equal((await get(a.cookie,'/api/communities/'+group+'/channels/'+chan+'/messages')).messages[0].text,'Old community message stays');
    assert.equal(store.db.prepare('PRAGMA quick_check').get().quick_check,'ok');
    assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
    await http('/api/logout',{cookie:a.cookie,body:{}});
    await history(a.cookie,bid,401);
  }finally{
    try{await stop();}finally{
      const resolved=realpathSync(dir);
      assert.equal(dirname(resolved),root);assert.ok(basename(resolved).startsWith('takt-social-contract-'));
      rmSync(resolved,{recursive:true,force:true,maxRetries:5,retryDelay:100});
    }
  }
});

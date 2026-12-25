// Opt-in real old Build21 → new social → old Build21 → new social rollback.
 // The old runtime is an explicitly selected, clean exact checkout; never a live DB.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync, realpathSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,dirname,basename} from 'node:path';
import {pathToFileURL} from 'node:url';
import {once} from 'node:events';
import {request} from 'node:https';
import {randomBytes} from 'node:crypto';
import {accountServer,openAccounts} from '../accounts/service.mjs';
import {testCertificate} from '../accounts/test-cert.mjs';
const oldTree=process.env.TAKT_SOCIAL_OLD_TREE;
const oldSha='369521736a5682c4a3cb50a9eb1fb813e48ea1a8';
const creds=username=>({username,password:randomBytes(24).toString('base64url')});
const nonce=()=>randomBytes(16).toString('hex');
test('exact Build21 rollback and re-upgrade keep old and new social/community data',{skip:!oldTree,timeout:45_000},async()=>{
  const old=realpathSync(oldTree);
  const git=(...args)=>execFileSync('git',['-C',old,...args],{encoding:'utf8',windowsHide:true,timeout:5000}).trim();
  assert.equal(git('rev-parse','HEAD'),oldSha);assert.equal(git('status','--porcelain','--untracked-files=no'),'');
  const previous=await import(pathToFileURL(join(old,'accounts','service.mjs')).href);
  const root=realpathSync(tmpdir()),dir=mkdtempSync(join(root,'takt-social-old-rollback-')),file=join(dir,'synthetic.sqlite');
  const tls=testCertificate(),owner=creds('rollback_admin'),alice=creds('rollback_alice'),bob=creds('rollback_bob');
  let now=1_800_300_000,store,server,base,appId;
  async function start(api,first=false){
    store=api.openAccounts(file,()=>now);if(first)await store.initialize(owner);
    assert.ok(store.ready());
    assert.equal(store.db.prepare('PRAGMA user_version').get().user_version,2);
    const id=store.db.prepare('PRAGMA application_id').get().application_id;
    if(appId===undefined)appId=id;else assert.equal(id,appId);
    server=api.accountServer(store,{...tls,origin:'https://127.0.0.1:0'});
    server.listen(0,'127.0.0.1');await once(server,'listening');base='https://127.0.0.1:'+server.address().port;
  }
  async function stop(){
    if(server){const closed=new Promise((resolve,reject)=>server.close(err=>err?reject(err):resolve()));server.closeAllConnections();await closed;server=undefined;}
    if(store){store.close();store=undefined;}
  }
  async function http(route,{cookie,body,status=200}={}){
    const post=body!==undefined;
    const req=request(base+route,{ca:tls.cert,agent:false,method:post?'POST':'GET',timeout:5000,
      headers:{...(cookie?{Cookie:cookie}:{}),...(post?{'Content-Type':'application/json','X-Takt':'1',Origin:base}:{})}});
    req.on('timeout',()=>req.destroy(new Error('Request timed out')));
    const received=once(req,'response');req.end(post?JSON.stringify(body):undefined);
    const [res]=await received;const chunks=[];for await(const chunk of res)chunks.push(chunk);
    const value=JSON.parse(Buffer.concat(chunks));
    assert.equal(res.statusCode,status,route+' '+(value.error??'ok'));assert.equal(res.headers['cache-control'],'no-store');
    return {value,cookie:res.headers['set-cookie']?.[0].split(';')[0]};
  }
  const act=async(cookie,action,params={},status=200)=>(await http('/api/action',{cookie,status,body:{action,...params}})).value;
  const get=async(cookie,route,status=200)=>(await http(route,{cookie,status})).value;
  const v21=previous,latest={openAccounts,accountServer};
  try{
    await start(v21,true);
    const a=await http('/api/register',{body:alice}),b=await http('/api/register',{body:bob});
    const aid=a.value.user.id,bid=b.value.user.id;
    const group=(await act(a.cookie,'community.create',{name:'Synthetic rollback community'})).communityId;
    const code=(await act(a.cookie,'invite.create',{communityId:group})).code;
    await act(b.cookie,'invite.accept',{code});
    const chan=(await get(a.cookie,'/api/communities/'+group)).channels.find(ch=>ch.kind==='text').id;
    const channelPath='/api/communities/'+group+'/channels/'+chan+'/messages';
    const before=(await act(a.cookie,'message.send',{communityId:group,channelId:chan,text:'Before social migration',clientNonce:nonce()})).message;
    await get(a.cookie,'/api/profile',404);
    await stop();now+=1;
    await start(latest);
    assert.deepEqual((await get(b.cookie,channelPath)).messages,[before]);
    await act(a.cookie,'profile.update',{displayName:'Rollback profile',about:'Synthetic retained description'});
    await act(a.cookie,'contact.request',{username:bob.username});await act(b.cookie,'contact.accept',{userId:aid});
    const dmNonce=nonce();
    const dm=(await act(a.cookie,'dm.send',{userId:bid,text:'Direct before rollback',clientNonce:dmNonce})).message;
    const dm2=(await act(b.cookie,'dm.send',{userId:aid,text:'Reply before rollback',clientNonce:nonce()})).message;
    assert.deepEqual((await get(a.cookie,'/api/dms/'+bid+'/messages')).messages,[dm,dm2]);
    await stop();now+=1;
    // Actual prior released service, same database. No backup restore, no
    // schema downgrade/rewrite, and new community activity during rollback.
    await start(v21);
    assert.equal((await get(a.cookie,'/api/me')).user.id,aid);
    assert.deepEqual((await get(b.cookie,channelPath)).messages,[before]);
    await get(a.cookie,'/api/profile',404);
    const during=(await act(b.cookie,'message.send',{communityId:group,channelId:chan,text:'During old Build21 rollback',clientNonce:nonce()})).message;
    await stop();now+=1;
    await start(latest);
    assert.deepEqual((await get(a.cookie,channelPath)).messages,[before,during]);
    assert.equal((await get(a.cookie,'/api/profile')).profile.displayName,'Rollback profile');
    assert.equal((await get(b.cookie,'/api/profile')).profile.username,bob.username);
    const contacts=(await get(a.cookie,'/api/contacts')).contacts;
    assert.equal(contacts.find(c=>c.userId===bid).relation,'friend');
    assert.deepEqual((await get(b.cookie,'/api/dms/'+aid+'/messages')).messages,[dm,dm2]);
    assert.deepEqual((await act(a.cookie,'dm.send',{userId:bid,text:'Direct before rollback',clientNonce:dmNonce})).message,dm);
    const after=(await act(a.cookie,'dm.send',{userId:bid,text:'After re-upgrade',clientNonce:nonce()})).message;
    assert.deepEqual((await get(a.cookie,'/api/dms/'+bid+'/messages')).messages,[dm,dm2,after]);
    assert.equal(store.db.prepare('PRAGMA quick_check').get().quick_check,'ok');assert.deepEqual(store.db.prepare('PRAGMA foreign_key_check').all(),[]);
  }finally{
    try{await stop();}finally{const resolved=realpathSync(dir);assert.equal(dirname(resolved),root);assert.ok(basename(resolved).startsWith('takt-social-old-rollback-'));rmSync(resolved,{recursive:true,force:true,maxRetries:5,retryDelay:100});}
  }
});

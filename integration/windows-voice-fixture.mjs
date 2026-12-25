// Disposable hosted-Windows CI fixture for native WinHTTP TLS/WSS integration.
// Never runs on a developer machine or public Accounts host.
import { randomBytes } from 'node:crypto';
import { request } from 'node:https';
import { once } from 'node:events';
import { readFileSync, writeFileSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { openAccounts, accountServer } from '../accounts/service.mjs';

if (process.env.GITHUB_ACTIONS !== 'true' || process.env.RUNNER_ENVIRONMENT !== 'github-hosted' ||
    process.env.RUNNER_OS !== 'Windows' || process.env.GITHUB_REF !== 'refs/heads/feature/group-voice-ci') {
  throw new Error('Disposable GitHub-hosted Windows CI only');
}
if (process.argv.length !== 3) throw new Error('Expected a CI temporary directory');
const dir=process.argv[2];
const ca=readFileSync(join(dir,'root.pem'));
const key=readFileSync(join(dir,'leaf.key'));
const cert=readFileSync(join(dir,'fullchain.pem'));
const store=openAccounts(':memory:');
const account=(username)=>({username,password:randomBytes(24).toString('base64url')});
let server;
try {
  await store.initialize(account('winvoice_fixture_owner'));
  server=accountServer(store,{key,cert,origin:'https://127.0.0.1:0'});
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const origin='https://127.0.0.1:'+server.address().port;
  async function api(path,cookie,body) {
    const post=body!==undefined;
    const req=request(origin+path,{ca,rejectUnauthorized:true,agent:false,method:post?'POST':'GET',
      timeout:5000,headers:{...(cookie?{Cookie:cookie}:{}),...(post?{
        'Content-Type':'application/json','X-Takt':'1',Origin:origin}:{}),
      }});
    req.on('timeout',()=>req.destroy(new Error('Fixture HTTPS timeout')));
    const received=once(req,'response');
    req.end(post?JSON.stringify(body):undefined);
    const [res]=await received;
    const chunks=[];
    for await(const chunk of res) chunks.push(chunk);
    if(res.statusCode!==200) throw new Error('Fixture setup API failed: '+res.statusCode);
    return {value:JSON.parse(Buffer.concat(chunks)),cookie:res.headers['set-cookie']?.[0]?.split(';')[0]};
  }
  const a=account('winvoice_alpha'),b=account('winvoice_beta');
  const aa=await api('/api/register',null,a),bb=await api('/api/register',null,b);
  const act=async(cookie,action,params)=>(await api('/api/action',cookie,{action,...params})).value;
  const {communityId}=await act(aa.cookie,'community.create',{name:'Native WinHTTP voice fixture'});
  const {code}=await act(aa.cookie,'invite.create',{communityId});
  await act(bb.cookie,'invite.accept',{code});
  const {value:detail}=await api('/api/communities/'+communityId,aa.cookie);
  const channelId=detail.channels.find(c=>c.kind==='voice')?.id;
  if(!Number.isSafeInteger(channelId)||channelId<1) throw new Error('Fixture voice channel absent');
  // Only random disposable test login data, on the ephemeral runner outside Git.
  writeFileSync(join(dir,'fixture.tmp'),JSON.stringify({origin,communityId,channelId,a,b}),{flag:'wx',mode:0o600});
  renameSync(join(dir,'fixture.tmp'),join(dir,'fixture.json'));
  // A runaway CI job cannot leave this in-memory server running indefinitely.
  setTimeout(()=>{server.close();store.close();process.exit(0);},180_000).unref();
} catch(error) {
  if(server){server.close();server.closeAllConnections();}
  store.close();
  // Fixed message: never print request bodies, test passwords or tickets.
  console.error('Native WinHTTP test fixture failed');
  process.exitCode=1;
}

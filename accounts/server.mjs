import { existsSync, readFileSync } from 'node:fs';
import { X509Certificate } from 'node:crypto';
import { BlockList, isIPv4 } from 'node:net';
import { isAbsolute } from 'node:path';
import { Writable } from 'node:stream';
import { createInterface } from 'node:readline/promises';
import { once } from 'node:events';
import { accountServer, openAccounts } from './service.mjs';
import { RequestError } from './identity.mjs';

const usage = 'Нужны TAKT_ACCOUNTS_DB и команда init-owner <имя> или serve. Подробности в deploy/ACCOUNTS.md.';
// Exclude private, shared, local, documentation, benchmark and reserved networks.
const nonPublic = new BlockList();
for (const cidr of [
  '0.0.0.0/8','10.0.0.0/8','100.64.0.0/10','127.0.0.0/8','169.254.0.0/16',
  '172.16.0.0/12','192.0.0.0/24','192.0.2.0/24','192.88.99.0/24','192.168.0.0/16',
  '198.18.0.0/15','198.51.100.0/24','203.0.113.0/24','224.0.0.0/4','240.0.0.0/4',
]) {
  const [network, prefix] = cidr.split('/');
  nonPublic.addSubnet(network, Number(prefix));
}

export function listenConfig(env) {
  const publicIp = env.TAKT_ACCOUNTS_PUBLIC_IPV4;
  if (publicIp !== undefined) {
    if (!isIPv4(publicIp) || nonPublic.check(publicIp)) throw new Error('Invalid public IPv4');
    if (env.TAKT_ACCOUNTS_LAN_IPV4 !== undefined) throw new Error('Conflicting listen modes');
    if ((env.TAKT_ACCOUNTS_PORT ?? '443') !== '443') throw new Error('Invalid public port');
    // Behind cloud NAT the public address is not assigned to a local interface.
    return {host:'0.0.0.0', port:443, origin:'https://' + publicIp};
  }
  const portText = env.TAKT_ACCOUNTS_PORT ?? '8443';
  const port = Number(portText);
  if (!/^[1-9][0-9]{3,4}$/.test(portText) || port < 1024 || port > 65535) {
    throw new Error('Invalid port');
  }
  const lan = env.TAKT_ACCOUNTS_LAN_IPV4;
  if (lan !== undefined) {
    if (!isIPv4(lan)) throw new Error('Invalid LAN address');
    const [a,b] = lan.split('.').map(Number);
    if (!(a===10 || (a===172 && b>=16 && b<=31) || (a===192 && b===168))) {
      throw new Error('Invalid LAN address');
    }
  }
  const host = lan ?? '127.0.0.1';
  return {host,port,origin:'https://' + host + ':' + port};
}

export function checkCertificate(cert, host) {
  const leaf = new X509Certificate(cert);
  const now = Date.now();
  if (leaf.checkIP(host) !== host || !(leaf.validFromDate.getTime() <= now && now < leaf.validToDate.getTime())) {
    throw new Error('TLS certificate validity or IP SAN mismatch');
  }
}
async function setup(store, username) {
  if (store.ready()) throw new Error('Already initialized');
  if (!process.stdin.isTTY || !process.stderr.isTTY) throw new Error('Interactive terminal required');
  const rl = createInterface({
    input: process.stdin, terminal:true, historySize:0,
    output: new Writable({write(_chunk,_encoding,done) {done();}}),
  });
  const cancel = new AbortController();
  rl.on('SIGINT', () => cancel.abort());
  async function secret(prompt) {
    process.stderr.write(prompt);
    const value = await rl.question('', {signal:cancel.signal});
    process.stderr.write('\n');
    return value;
  }
  try {
    const password = await secret('Личный пароль владельца (15–128 символов, ввод скрыт)  ');
    const repeat = await secret('Повторите пароль  ');
    if (password !== repeat) throw new RequestError(400, 'password_mismatch');
    await store.initialize({username,password});
    console.log('Владелец создан. Для входа используйте обычную форму.');
  } finally { rl.close(); }
}

async function main() {
  if (process.platform !== 'win32') process.umask(0o077);
  const args = process.argv.slice(2);
  const dbPath = process.env.TAKT_ACCOUNTS_DB;
  const initialize = args.length === 2 && args[0] === 'init-owner';
  if (!dbPath || !isAbsolute(dbPath) || (!initialize &&
    (args.length !== 1 || args[0] !== 'serve' || !existsSync(dbPath)))) {
    console.error(usage);
    process.exitCode=2;
    return;
  }
  const config = initialize ? null : listenConfig(process.env);
  const store = openAccounts(dbPath);
  let running = false;
  try {
    if (initialize) return await setup(store,args[1]);
    const {host, port, origin} = config;
    const cert = readFileSync(process.env.TAKT_ACCOUNTS_CERT);
    checkCertificate(cert,new URL(origin).hostname);
    const server = accountServer(store, {
      key:readFileSync(process.env.TAKT_ACCOUNTS_KEY),
      cert, origin,
    });
    server.listen(port,host);
    await once(server,'listening');
    running = true;
    console.log('Takt Accounts  ' + origin);
    const stop = () => {
      server.close(() => store.close());
      server.closeAllConnections();
    };
    process.once('SIGINT',stop);
    process.once('SIGTERM',stop);
  } finally { if (!running) store.close(); }
}

if (import.meta.main) main().catch(err => {
  const reason = err instanceof RequestError ? err.message : 'setup';
  console.error('Takt Accounts — ошибка (' + reason + '). Проверьте путь к базе, наличие владельца, терминал, IPv4, сертификат с IP SAN и порт.');
  process.exitCode = 1;
});

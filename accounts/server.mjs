import { existsSync, readFileSync } from 'node:fs';
import { isAbsolute } from 'node:path';
import { Writable } from 'node:stream';
import { createInterface } from 'node:readline/promises';
import { once } from 'node:events';
import { accountServer, openAccounts } from './service.mjs';
import { RequestError } from './identity.mjs';

if (process.platform !== 'win32') process.umask(0o077);
const usage = 'Нужны TAKT_ACCOUNTS_DB и команда init-owner <имя> или serve. Подробности в accounts/README.md.';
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
  const args = process.argv.slice(2);
  const dbPath = process.env.TAKT_ACCOUNTS_DB;
  const initialize = args.length === 2 && args[0] === 'init-owner';
  if (!dbPath || !isAbsolute(dbPath) || (!initialize &&
    (args.length !== 1 || args[0] !== 'serve' || !existsSync(dbPath)))) {
    console.error(usage);
    process.exitCode=2;
    return;
  }
  const store = openAccounts(dbPath);
  let running = false;
  try {
    if (initialize) return await setup(store,args[1]);
    const port = Number(process.env.TAKT_ACCOUNTS_PORT ?? '8443');
    if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Invalid port');
    const origin = 'https://127.0.0.1:' + port;
    const server = accountServer(store, {
      key:readFileSync(process.env.TAKT_ACCOUNTS_KEY),
      cert:readFileSync(process.env.TAKT_ACCOUNTS_CERT), origin,
    });
    server.listen(port,'127.0.0.1');
    await once(server,'listening');
    running = true;
    console.log('Локальная панель Takt  ' + origin);
    const stop = () => {
      server.close(() => store.close());
      server.closeAllConnections();
    };
    process.once('SIGINT',stop);
    process.once('SIGTERM',stop);
  } finally { if (!running) store.close(); }
}

main().catch(err => {
  const reason = err instanceof RequestError ? err.message : 'setup';
  console.error('Takt Accounts — ошибка (' + reason + '). Проверьте путь к базе, наличие владельца, терминал, сертификат и порт.');
  process.exitCode = 1;
});

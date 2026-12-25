import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, rmdirSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { listenConfig, checkCertificate } from './server.mjs';
import { testCertificate } from './test-cert.mjs';

test('phone staging: loopback by default, one explicitly selected private IP and matching origin', () => {
  assert.deepEqual(listenConfig({}), {host:'127.0.0.1',port:8443,origin:'https://127.0.0.1:8443'});
  for (const host of ['10.0.0.1','172.16.1.3','172.31.254.8','192.168.0.4']) {
    assert.deepEqual(listenConfig({TAKT_ACCOUNTS_LAN_IPV4:host,TAKT_ACCOUNTS_PORT:'9443'}),
      {host,port:9443,origin:'https://' + host + ':9443'});
  }
  for (const host of ['', '0.0.0.0','::','::ffff:10.0.0.1','127.0.0.1','172.15.255.255',
    '172.32.0.1','192.169.0.1','169.254.1.1','203.0.113.1','192.168.001.02',
    '10.0.0.1:8443','10.0.0.1/24','10.0.0.1,10.0.0.2','10.0.0.1 ','localhost']) {
    assert.throws(()=>listenConfig({TAKT_ACCOUNTS_LAN_IPV4:host}),/Invalid LAN address/);
  }
  for (const port of ['', '0','1023','65536','0x2100','1e4','8443 ','+8443']) {
    assert.throws(()=>listenConfig({TAKT_ACCOUNTS_PORT:port}),/Invalid port/);
  }
});

test('public HTTPS: explicit public IP, fixed port and canonical origin behind NAT', () => {
  const env = {TAKT_ACCOUNTS_PUBLIC_IPV4:'92.5.16.202'};
  const expected = {host:'0.0.0.0',port:443,origin:'https://92.5.16.202'};
  assert.deepEqual(listenConfig(env),expected);
  assert.deepEqual(listenConfig({...env,TAKT_ACCOUNTS_PORT:'443'}),expected);
  assert.throws(()=>listenConfig({...env,TAKT_ACCOUNTS_LAN_IPV4:'10.0.0.1'}),/Conflicting/);
  for (const port of ['', '8443','0443','443 ']) {
    assert.throws(()=>listenConfig({...env,TAKT_ACCOUNTS_PORT:port}),/Invalid public port/);
  }
  for (const ip of ['', 'localhost','::','0.0.0.0','127.0.0.1','10.0.0.1','100.127.0.1',
    '169.254.169.254','172.31.0.1','192.0.0.1','192.0.2.1','192.88.99.1','192.168.1.1',
    '198.19.1.1','198.51.100.1','203.0.113.1','224.0.0.1','255.255.255.255',
    '92.5.16.202:443','92.5.16.202/24','92.5.16.202 ','https://92.5.16.202']) {
    assert.throws(()=>listenConfig({TAKT_ACCOUNTS_PUBLIC_IPV4:ip}),/Invalid public IPv4/);
  }
});

test('a loopback TLS certificate cannot serve a LAN or public IP', () => {
  const {cert} = testCertificate();
  assert.doesNotThrow(()=>checkCertificate(cert,'127.0.0.1'));
  assert.throws(()=>checkCertificate(cert,'192.168.0.4'),/IP SAN mismatch/);
  assert.throws(()=>checkCertificate(cert,'92.5.16.202'),/IP SAN mismatch/);
});

test('real CLI rejects invalid bind configuration before opening or migrating SQLite', () => {
  const temp = mkdtempSync(join(tmpdir(),'takt-listener-'));
  const db = join(temp,'empty.sqlite');
  try {
    writeFileSync(db,'',{mode:0o600});
    const env = {...process.env};
    for (const key of Object.keys(env)) if (key.toUpperCase().startsWith('TAKT_ACCOUNTS_')) delete env[key];
    for (const host of ['0.0.0.0','203.0.113.1','localhost']) {
      // An empty, owner-less database and no TLS credentials ensure this
      // test can never expose a listener even if validation regresses.
      const child = spawnSync(process.execPath,[fileURLToPath(new URL('./server.mjs',import.meta.url)),'serve'],{
        env:{...env,TAKT_ACCOUNTS_DB:db,TAKT_ACCOUNTS_LAN_IPV4:host},
        windowsHide:true,timeout:5000,encoding:'utf8',
      });
      assert.equal(child.status,1);
      assert.equal(child.stdout,'');
      assert.match(child.stderr,/IPv4/);
      assert.equal(statSync(db).size,0);
    }
  } finally {
    rmSync(db,{force:true});
    rmdirSync(temp);
  }
});

// Private test fixture. Never installs a certificate or edits the OS trust store.
import { mkdtempSync, readFileSync, rmSync, rmdirSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { execFileSync } from 'node:child_process';

export function testCertificate() {
  const cwd = mkdtempSync(join(tmpdir(), 'takt-tls-'));
  const keyFile = join(cwd, 'key.pem');
  const certFile = join(cwd, 'cert.pem');
  const run = (program, args) => execFileSync(program,args,{
    cwd, windowsHide:true, stdio:'ignore',timeout:15000,
  });
  try {
    if (process.platform === 'win32') {
      run('pwsh.exe',['-NoProfile','-NonInteractive','-Command',`
        $ErrorActionPreference='Stop'
        $rsa = [System.Security.Cryptography.RSA]::Create(2048)
        try {
          $req = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
              'CN=Takt test only', $rsa, [System.Security.Cryptography.HashAlgorithmName]::SHA256,
              [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
          $san = [System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
          $san.AddIpAddress([System.Net.IPAddress]::Loopback)
          $req.CertificateExtensions.Add($san.Build())
          $now = [DateTimeOffset]::UtcNow
          $cert = $req.CreateSelfSigned($now.AddMinutes(-1), $now.AddHours(1))
          [IO.File]::WriteAllText((Join-Path (Get-Location) 'key.pem'),$rsa.ExportPkcs8PrivateKeyPem())
          [IO.File]::WriteAllText((Join-Path (Get-Location) 'cert.pem'),$cert.ExportCertificatePem())
          $cert.Dispose()
        } finally { $rsa.Dispose() }
      `]);
    } else {
      run('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-sha256','-days','1',
        '-subj','/CN=Takt test only','-addext','subjectAltName=IP:127.0.0.1',
        '-keyout',keyFile,'-out',certFile]);
    }
    return {key:readFileSync(keyFile),cert:readFileSync(certFile)};
  } finally {
    rmSync(keyFile,{force:true});
    rmSync(certFile,{force:true});
    rmdirSync(cwd);
  }
}

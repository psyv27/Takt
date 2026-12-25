# Run ONLY on the disposable GitHub-hosted Windows development CI runner.
# Never import this temporary test CA into a user's machine.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REF -ne 'refs/heads/feature/group-voice-ci') {
    throw 'Native WinHTTP trust fixture may run only on disposable group-voice GitHub-hosted Windows CI.'
}
$repo=(Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
# Assert explicit coverage before installing temporary trust or starting any
# server. A green exit with zero selected tests must not count as a wire smoke.
$cargo=(Get-Command cargo.exe -ErrorAction Stop).Source
$listed=@(& $cargo test --release --locked --bin takt isolated_winhttp_ -- --ignored --list)
if($LASTEXITCODE){throw 'Native wire test enumeration failed'}
$expected=@(
    'group_media::external_wire_test::isolated_winhttp_media_ticket_and_synthetic_jpeg_pointer_roundtrip: test',
    'group_media::external_wire_test::isolated_winhttp_media_v2_moving_hd_and_legacy_visibility_roundtrip: test',
    'group_media::external_wire_test::isolated_winhttp_media_v3_desktop_control_roundtrip: test',
    'group_voice::external_wire_test::isolated_winhttp_voice_ticket_and_synthetic_wire_roundtrip: test',
    'group_voice::external_wire_test::isolated_winhttp_voice_v2_mixed_wideband_roundtrip: test',
    'accounts::social_api::tests::isolated_winhttp_social_profile_contacts_dm_roundtrip: test'
)
if(@($listed | Where-Object { $_ -like '*isolated_winhttp_*: test' }).Count -ne $expected.Count){throw 'Unexpected native wire test count'}
foreach($name in $expected){if($name -cnotin $listed){throw 'Missing required native voice, media, or social wire test'}}
Write-Host 'CI fixture: all six native v1/v2/v3 voice/media and social tests selected.'
$tempRoot=(Resolve-Path -LiteralPath $env:RUNNER_TEMP).ProviderPath.TrimEnd('\')
$dir=Join-Path $tempRoot ('takt-winhttp-voice-'+[Guid]::NewGuid().ToString('N'))
if(Test-Path -LiteralPath $dir){throw 'Fixture directory must be new'}
New-Item -ItemType Directory -Path $dir | Out-Null
$store=$null;$rootCert=$null;$trustCert=$null;$leafCert=$null;$rootKey=$null;$leafKey=$null
$fixture=$null;$installed=$false
$names=@('ORIGIN','COMMUNITY','CHANNEL','USER_A','PASSWORD_A','USER_B','PASSWORD_B')
try {
    # A fresh, short-lived CA and a server-auth leaf for IPv4 loopback only.
    # The CA key never goes to disk or leaves this ephemeral process.
    $rootKey=[System.Security.Cryptography.RSA]::Create(2048)
    $leafKey=[System.Security.Cryptography.RSA]::Create(2048)
    $sha=[System.Security.Cryptography.HashAlgorithmName]::SHA256
    $padding=[System.Security.Cryptography.RSASignaturePadding]::Pkcs1
    $rootReq=[System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
        'CN=Takt CI Temporary Voice '+[Guid]::NewGuid().ToString('N'),$rootKey,$sha,$padding)
    $rootReq.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($true,$true,0,$true))
    $rootReq.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new(
        [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::KeyCertSign,$true))
    $now=[DateTimeOffset]::UtcNow
    $rootCert=$rootReq.CreateSelfSigned($now.AddMinutes(-2),$now.AddMinutes(25))
    $leafReq=[System.Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=Takt CI Loopback',$leafKey,$sha,$padding)
    $leafReq.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($false,$false,0,$true))
    $leafReq.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new(
        [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::DigitalSignature,$true))
    $eku=[System.Security.Cryptography.OidCollection]::new()
    [void]$eku.Add([System.Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.1'))
    $leafReq.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($eku,$false))
    $san=[System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
    $san.AddIpAddress([System.Net.IPAddress]::Loopback)
    $leafReq.CertificateExtensions.Add($san.Build())
    $serial=[System.Security.Cryptography.RandomNumberGenerator]::GetBytes(16)
    $leafCert=$leafReq.Create($rootCert,$now.AddMinutes(-1),$now.AddMinutes(20),$serial)
    [IO.File]::WriteAllText((Join-Path $dir 'root.pem'),$rootCert.ExportCertificatePem())
    [IO.File]::WriteAllText((Join-Path $dir 'fullchain.pem'),$leafCert.ExportCertificatePem()+[Environment]::NewLine+$rootCert.ExportCertificatePem())
    [IO.File]::WriteAllText((Join-Path $dir 'leaf.key'),$leafKey.ExportPkcs8PrivateKeyPem())
    # Clone only the public certificate; never put a CA private key into a store.
    $trustCert=[System.Security.Cryptography.X509Certificates.X509Certificate2]::new(
        $rootCert.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert))
    if($trustCert.HasPrivateKey){throw 'Unexpected private key on public CA copy'}
    $rootCert.Dispose();$rootCert=$null
    $leafCert.Dispose();$leafCert=$null
    $rootKey.Dispose();$rootKey=$null
    $leafKey.Dispose();$leafKey=$null

    # Install only this exact ephemeral public CA on the disposable runner,
    # never disable TLS/hostname checks. Remove it in finally even on failure.
    $store=[System.Security.Cryptography.X509Certificates.X509Store]::new(
        [System.Security.Cryptography.X509Certificates.StoreName]::Root,
        [System.Security.Cryptography.X509Certificates.StoreLocation]::LocalMachine)
    $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
    if(@($store.Certificates | Where-Object Thumbprint -eq $trustCert.Thumbprint).Count){throw 'Temporary CA already existed'}
    # Mark our add attempt before calling Add; cleanup can remove a partially
    # added copy even if Add itself fails.
    $installed=$true
    # The hosted runner is disposable and administrative. A machine store
    # import via its built-in certutil avoids the CurrentUser trust prompt;
    # bound it so an unexpected dialog cannot block CI indefinitely.
    Write-Host 'CI fixture: created temporary loopback certificate.'
    $cer=Join-Path $dir 'root.cer'
    [IO.File]::WriteAllBytes($cer,$trustCert.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert))
    $certutil=(Get-Command certutil.exe -ErrorAction Stop).Source
    $ci=[Diagnostics.ProcessStartInfo]::new($certutil)
    $ci.UseShellExecute=$false;$ci.CreateNoWindow=$true
    foreach($arg in @('-f','-addstore','Root',$cer)){$ci.ArgumentList.Add($arg)}
    $install=[Diagnostics.Process]::Start($ci)
    try{
        if(!$install.WaitForExit(20000)){$install.Kill($true);$install.WaitForExit();throw 'Temporary hosted-runner CA import timed out'}
        if($install.ExitCode){throw 'Temporary hosted-runner CA import failed'}
    }finally{$install.Dispose()}
    # Reopen to observe the separate certutil process's exact store change.
    $store.Close()
    $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
    if(@($store.Certificates | Where-Object Thumbprint -eq $trustCert.Thumbprint).Count -ne 1){throw 'Temporary CA installation failed'}
    Write-Host 'CI fixture: trusted temporary public CA on disposable runner only.'

    $node=(Get-Command node.exe -ErrorAction Stop).Source
    $info=[Diagnostics.ProcessStartInfo]::new($node)
    $info.UseShellExecute=$false;$info.CreateNoWindow=$true
    $info.WorkingDirectory=$repo
    $info.ArgumentList.Add((Join-Path $repo 'integration/windows-voice-fixture.mjs'))
    $info.ArgumentList.Add($dir)
    $fixture=[Diagnostics.Process]::Start($info)
    if($null -eq $fixture){throw 'Fixture server would not start'}
    $statePath=Join-Path $dir 'fixture.json'
    for($i=0;$i -lt 200 -and !(Test-Path -LiteralPath $statePath);$i++){
        if($fixture.HasExited){throw 'Fixture server exited during setup'}
        Start-Sleep -Milliseconds 100
    }
    if(!(Test-Path -LiteralPath $statePath)){throw 'Fixture setup timed out'}
    $state=Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    if($state.origin -notmatch '^https://127\.0\.0\.1:[1-9][0-9]{0,4}$'){throw 'Fixture not loopback'}
    $env:TAKT_VOICE_TEST_ORIGIN=$state.origin
    $env:TAKT_VOICE_TEST_COMMUNITY=[string]$state.communityId
    $env:TAKT_VOICE_TEST_CHANNEL=[string]$state.channelId
    $env:TAKT_VOICE_TEST_USER_A=$state.a.username
    $env:TAKT_VOICE_TEST_PASSWORD_A=$state.a.password
    $env:TAKT_VOICE_TEST_USER_B=$state.b.username
    $env:TAKT_VOICE_TEST_PASSWORD_B=$state.b.password
    # Actual production WinHTTP client, trusted TLS, synthetic PCMU and JPEG only.
    # Bound the child test so a native driver/socket cannot hold trust open.
    Write-Host 'CI fixture: local Accounts fixture ready; starting all six native WinHTTP v1/v2/v3 voice/media and social tests.'
    $testInfo=[Diagnostics.ProcessStartInfo]::new($cargo)
    $testInfo.UseShellExecute=$false;$testInfo.CreateNoWindow=$true
    $testInfo.WorkingDirectory=$repo
    foreach($arg in @('test','--release','--locked','--bin','takt','isolated_winhttp_','--','--ignored','--test-threads=1')){$testInfo.ArgumentList.Add($arg)}
    $testProcess=[Diagnostics.Process]::Start($testInfo)
    try {
        if(!$testProcess.WaitForExit(90000)){$testProcess.Kill($true);$testProcess.WaitForExit();throw 'Native WinHTTP fixture timed out'}
        if($testProcess.ExitCode){throw 'Native WinHTTP voice/media fixture tests failed'}
    } finally {$testProcess.Dispose()}
    Write-Host 'CI fixture: all six native WinHTTP v1/v2/v3 voice/media and social tests passed.'
} finally {
    try {
        foreach($name in $names){Remove-Item -LiteralPath ('Env:TAKT_VOICE_TEST_'+$name) -ErrorAction SilentlyContinue}
        if($null -ne $fixture){
            try {
                if(!$fixture.HasExited){$fixture.Kill();$fixture.WaitForExit()}
            } finally {$fixture.Dispose()}
        }
    } finally {
        # Always remove trust even if the child process failed to stop.
        try {
            if($installed){
                # Reopen in case the bounded import subprocess failed after
                # touching the machine store; remove only our exact root.
                $store.Close()
                $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
                if(@($store.Certificates | Where-Object Thumbprint -eq $trustCert.Thumbprint).Count){
                    $store.Remove($trustCert)
                }
                if(@($store.Certificates | Where-Object Thumbprint -eq $trustCert.Thumbprint).Count){throw 'Temporary CI CA cleanup failed'}
                Write-Host 'CI fixture: temporary CA removed.'
            }
        } finally {
            if($null -ne $store){$store.Close()}
            foreach($obj in @($trustCert,$leafCert,$rootCert,$leafKey,$rootKey)){if($null -ne $obj){$obj.Dispose()}}
            if(Test-Path -LiteralPath $dir){
                $actual=(Resolve-Path -LiteralPath $dir).ProviderPath
                if(!$actual.StartsWith($tempRoot+'\takt-winhttp-voice-',[StringComparison]::OrdinalIgnoreCase)){throw 'Unsafe fixture cleanup path'}
                Remove-Item -LiteralPath $actual -Recurse -Force
            }
        }
    }
}

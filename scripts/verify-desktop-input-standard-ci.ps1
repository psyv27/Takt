# One bounded fallback on the disposable GitHub-hosted CI runner only.
# Both fixture-owned processes run as a temporary standard local account.
# No UAC, desktop/window-station ACL, logon-policy or production-guard change.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FixtureDir,
    [Parameter(Mandatory)][string]$TargetTitle,
    [Parameter(Mandatory)][string]$Repo,
    [Parameter(Mandatory)][string]$CargoExe
)
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
   $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REF -ne 'refs/heads/feature/group-voice-ci'){
    throw 'Standard input fixture may run only on the disposable hosted CI branch.'
}
$root=(Resolve-Path -LiteralPath $env:RUNNER_TEMP).ProviderPath.TrimEnd('\')
$dir=(Resolve-Path -LiteralPath $FixtureDir).ProviderPath
if((Split-Path -Parent $dir) -ine $root -or (Split-Path -Leaf $dir) -notmatch '^takt-desktop-input-[0-9a-f]{32}$' -or
   $TargetTitle -notmatch '^Takt CI synthetic input target [0-9a-f]{32}$'){
    throw 'Unexpected standard fixture identity.'
}
if((Get-Item -LiteralPath $dir).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Fixture link not allowed'}
$targetExe=Join-Path $dir 'Takt-CI-Target.exe'
$testExe=Join-Path $dir 'Takt-CI-Tests.exe'
$state=Join-Path $dir 'target.json'
$result=Join-Path $dir 'standard-result.json'
$helper=Join-Path $dir 'standard-run.ps1'
$phase=Join-Path $dir 'standard-phase.txt'
foreach($path in @($testExe,$state,$result,$helper,$phase)){if(Test-Path -LiteralPath $path){throw 'Unexpected standard fixture file'}}
if(!(Test-Path -LiteralPath $targetExe -PathType Leaf)){throw 'Synthetic target missing'}
# Locate only the exact already-built Cargo test harness for this checkout.
$repo=(Resolve-Path -LiteralPath $Repo).ProviderPath
$artifactRoot=(Resolve-Path -LiteralPath (Join-Path $repo 'target/release')).ProviderPath.TrimEnd('\')
Push-Location -LiteralPath $repo
try{
    $lines=@(& $CargoExe test --release --locked --bin takt --no-run --message-format=json)
    if($LASTEXITCODE){throw 'Could not locate the exact native test harness'}
}finally{Pop-Location}
$executables=@(foreach($line in $lines){
    if($line -is [string] -and $line.StartsWith('{')){
        $item=$line|ConvertFrom-Json
        if($item.reason -eq 'compiler-artifact' -and $item.target.name -eq 'takt' -and $item.profile.test -eq $true -and $item.executable){$item.executable}
    }
})
if($executables.Count -ne 1){throw 'Expected exactly one native test executable'}
$native=(Resolve-Path -LiteralPath $executables[0]).ProviderPath
if(!$native.StartsWith($artifactRoot+'\',[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetExtension($native) -ine '.exe'){
    throw 'Unexpected native test executable path'
}
Copy-Item -LiteralPath $native -Destination $testExe
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'desktop-input-standard-child-ci.ps1') -Destination $helper
[IO.File]::WriteAllText($phase,'waiting')
$user=$null;$secure=$null;$process=$null;$name=$null;$accountAttempted=$false
try{
    # Random ephemeral account, never administrator, never logged or reused.
    $name='taktqa'+[Guid]::NewGuid().ToString('N').Substring(0,12)
    if(Get-LocalUser -Name $name -ErrorAction SilentlyContinue){throw 'Unexpected pre-existing fixture account'}
    $secret=[Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(24))+'aA1!'
    $secure=ConvertTo-SecureString -String $secret -AsPlainText -Force
    $secret=$null
    try{
        $accountAttempted=$true
        $user=New-LocalUser -Name $name -Password $secure -AccountExpires (Get-Date).AddMinutes(10) -Description 'Disposable Takt CI synthetic input fixture' -UserMayNotChangePassword
        $usersSid=[Security.Principal.SecurityIdentifier]::new('S-1-5-32-545')
        $adminsSid=[Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
        if(!(Get-LocalGroupMember -SID $usersSid|Where-Object {$_.SID -eq $user.SID})){Add-LocalGroupMember -SID $usersSid -Member $user}
        if(Get-LocalGroupMember -SID $adminsSid|Where-Object {$_.SID -eq $user.SID}){throw 'Fixture user unexpectedly administrative'}
        # Grant access only to this exact temporary fixture directory, not the
        # desktop, its window station, or any other runner/user files.
        $acl=Get-Acl -LiteralPath $dir
        $flags=[Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [Security.AccessControl.InheritanceFlags]::ObjectInherit
        $rule=[Security.AccessControl.FileSystemAccessRule]::new($user.SID,[Security.AccessControl.FileSystemRights]::Modify,
            $flags,[Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow)
        [void]$acl.AddAccessRule($rule);Set-Acl -LiteralPath $dir -AclObject $acl
        $cred=[Management.Automation.PSCredential]::new('.\'+$name,$secure)
        $shell=Join-Path $PSHOME 'pwsh.exe'
        $launchArgs=@('-NoProfile','-NonInteractive','-File',('"'+$helper+'"'),'-FixtureDir',('"'+$dir+'"'),'-TargetTitle',('"'+$TargetTitle+'"'))
        $ciEnv=@{GITHUB_ACTIONS='true';RUNNER_ENVIRONMENT='github-hosted';RUNNER_OS='Windows';GITHUB_REF='refs/heads/feature/group-voice-ci';RUNNER_TEMP=$root}
    }catch{
        Write-Host 'DESKTOP_STANDARD_UNAVAILABLE: ordinary test-account setup refused; no input attempted.'
        return
    }
    try{$process=Start-Process -FilePath $shell -Credential $cred -WorkingDirectory $dir -ArgumentList $launchArgs -UseNewEnvironment -Environment $ciEnv -WindowStyle Hidden -PassThru}
    catch{
        if(Test-Path -LiteralPath $state){throw 'Ordinary-account launch outcome uncertain; do not claim verification'}
        Write-Host 'DESKTOP_STANDARD_UNAVAILABLE: supported ordinary-account launch refused; no input attempted.';return
    }
    if(!$process.WaitForExit(75000)){
        $process.Kill($true);$process.WaitForExit()
        if([IO.File]::ReadAllText($phase) -in @('waiting','prepared','target')){
            Write-Host 'DESKTOP_STANDARD_UNAVAILABLE: ordinary fixture preparation timed out before native test; no input attempted.';return
        }
        throw 'Standard native fixture timed out; outcome not verified'
    }
    if(!(Test-Path -LiteralPath $result)){
        # The child advances this durable marker before the native harness.
        # Preparation-only failures cannot have attempted OS input.
        if([IO.File]::ReadAllText($phase) -in @('waiting','prepared','target')){
            Write-Host 'DESKTOP_STANDARD_UNAVAILABLE: ordinary interactive fixture failed to initialize before native test; no input attempted.';return
        }
        throw 'Standard native fixture finished without a result marker; outcome not verified'
    }
    if($process.ExitCode -ne 0){throw 'Ordinary fixture child returned failure; do not claim verification'}
    $r=Get-Content -LiteralPath $result -Raw|ConvertFrom-Json
    if($r.log){Write-Host ([string]$r.log)}
    if($r.status -eq 'verified' -and $r.log -match 'DESKTOP_INPUT_VERIFIED'){Write-Host 'DESKTOP_STANDARD_VERIFIED: actual guarded synthetic mouse and keyboard on ordinary disposable account.'}
    elseif($r.status -eq 'unavailable'){Write-Host "DESKTOP_STANDARD_UNAVAILABLE: $($r.detail)"}
    else{throw 'Ordinary native fixture failed; do not claim verification'}
}finally{
    try{
        if($null -ne $process){try{if(!$process.HasExited){$process.Kill($true);$process.WaitForExit()}}finally{$process.Dispose()}}
        # If the child crashed before its own finally, clean only processes
        # whose executable is in this exact unique disposable fixture.
        foreach($expected in @($targetExe,$testExe)){
            foreach($leftover in @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($expected)) -ErrorAction SilentlyContinue)){
                try{
                    if($leftover.HasExited){continue}
                    $actual=$leftover.Path
                    if(!$actual){throw 'Cannot prove leftover fixture process identity'}
                    if([IO.Path]::GetFullPath($actual).Equals($expected,[StringComparison]::OrdinalIgnoreCase)){
                        $leftover.Kill($true);$leftover.WaitForExit()
                    }
                }finally{$leftover.Dispose()}
            }
        }
    }finally{
        try{
            if($accountAttempted){
                if($null -eq $user){$user=Get-LocalUser -Name $name -ErrorAction SilentlyContinue}
                if($null -ne $user){
                    if($user.Name -ne $name -or $user.Description -ne 'Disposable Takt CI synthetic input fixture'){throw 'Unexpected temporary account identity; refuse cleanup'}
                    $sid=$user.SID
                    if(Get-LocalUser -SID $sid -ErrorAction SilentlyContinue){Remove-LocalUser -SID $sid}
                    if(Get-LocalUser -SID $sid -ErrorAction SilentlyContinue){throw 'Temporary local fixture account not removed'}
                    Write-Host 'CI fixture: temporary standard local account removed.'
                }
            }
        }finally{if($null -ne $secure){$secure.Dispose()}}
    }
}

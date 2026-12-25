# Test-only child; copied into the exact disposable fixture directory.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$FixtureDir,[Parameter(Mandatory)][string]$TargetTitle)
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
   $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REF -ne 'refs/heads/feature/group-voice-ci'){
    throw 'Standard fixture child may run only on the disposable hosted CI branch.'
}
$dir=(Resolve-Path -LiteralPath $FixtureDir).ProviderPath
$root=[IO.Path]::GetFullPath($env:RUNNER_TEMP).TrimEnd('\')
if((Split-Path -Parent $dir) -ine $root -or (Split-Path -Leaf $dir) -notmatch '^takt-desktop-input-[0-9a-f]{32}$' -or
   $TargetTitle -notmatch '^Takt CI synthetic input target [0-9a-f]{32}$' -or
   ((Get-Item -LiteralPath $dir).Attributes -band [IO.FileAttributes]::ReparsePoint)){
    throw 'Unexpected standard fixture identity.'
}
$result=Join-Path $dir 'standard-result.json'
$phase=Join-Path $dir 'standard-phase.txt'
[IO.File]::WriteAllText($phase,'prepared')
$target=$null;$test=$null;$status='unavailable';$detail='Standard fixture not initialized; no input attempted';$log=''
try{
    $identity=[Security.Principal.WindowsIdentity]::GetCurrent()
    try{
        $principal=[Security.Principal.WindowsPrincipal]::new($identity)
        if($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){
            $detail='Standard fixture process still administrative; no input attempted';return
        }
    }finally{$identity.Dispose()}
    $state=Join-Path $dir 'target.json'
    $exe=Join-Path $dir 'Takt-CI-Target.exe'
    $testExe=Join-Path $dir 'Takt-CI-Tests.exe'
    if(Test-Path -LiteralPath $state){$status='failed';$detail='Unexpected prior synthetic target state';return}
    $info=[Diagnostics.ProcessStartInfo]::new($exe);$info.UseShellExecute=$false;$info.CreateNoWindow=$false;$info.WorkingDirectory=$dir
    $info.ArgumentList.Add($state);$info.ArgumentList.Add($TargetTitle)
    [IO.File]::WriteAllText($phase,'target')
    try{$target=[Diagnostics.Process]::Start($info)}catch{$detail='Ordinary target launch unavailable; no input attempted';return}
    for($i=0;$i -lt 80 -and !(Test-Path -LiteralPath $state);$i++){
        if($target.HasExited){break};Start-Sleep -Milliseconds 100
    }
    if(!(Test-Path -LiteralPath $state)){$detail='Ordinary target cannot initialize interactive window; no input attempted';return}
    $targetIdentity=Get-Content -LiteralPath $state -Raw|ConvertFrom-Json
    if($targetIdentity.title -cne $TargetTitle -or [int]$targetIdentity.pid -ne $target.Id -or [long]$targetIdentity.hwnd -le 0){
        $status='failed';$detail='Ordinary synthetic target identity mismatch';return
    }
    $env:TAKT_DESKTOP_INPUT_CI='1';$env:TAKT_DESKTOP_TARGET_STATE=$state
    $env:TAKT_DESKTOP_TARGET_TITLE=$TargetTitle;$env:TAKT_DESKTOP_TARGET_PID=[string]$target.Id;$env:TAKT_DESKTOP_TARGET_EXE=$exe
    $testInfo=[Diagnostics.ProcessStartInfo]::new($testExe);$testInfo.UseShellExecute=$false
    $testInfo.CreateNoWindow=$true;$testInfo.WorkingDirectory=$dir
    $testInfo.RedirectStandardOutput=$true;$testInfo.RedirectStandardError=$true
    foreach($arg in @('isolated_windows_desktop_input_actual','--ignored','--nocapture','--test-threads=1')){$testInfo.ArgumentList.Add($arg)}
    $status='failed';$detail='Ordinary native harness failed or timed out'
    [IO.File]::WriteAllText($phase,'native')
    $test=[Diagnostics.Process]::Start($testInfo)
    $stdout=$test.StandardOutput.ReadToEndAsync();$stderr=$test.StandardError.ReadToEndAsync()
    if(!$test.WaitForExit(50000)){$test.Kill($true);$test.WaitForExit();return}
    $out=$stdout.GetAwaiter().GetResult();$err=$stderr.GetAwaiter().GetResult()
    $log=$out+[Environment]::NewLine+$err
    if($test.ExitCode -ne 0){return}
    if($out -match 'DESKTOP_INPUT_VERIFIED' -and $out -match '1 passed; 0 failed'){
        $status='verified';$detail='Actual production-guarded synthetic mouse and keyboard verified'
    }elseif($out -match 'DESKTOP_INPUT_UNAVAILABLE' -and $out -notmatch 'DESKTOP_INPUT_VERIFIED'){
        $status='unavailable';$detail='Production guard refused ordinary hosted desktop; no input attempted'
    }else{$detail='Exact native marker absent'}
}catch{
    if($null -ne $test){$status='failed';$detail='Ordinary native fixture execution failed'}
    else{$detail='Standard fixture preparation unavailable; no input attempted'}
}finally{
    foreach($process in @($test,$target)){
        if($null -ne $process){
            try{if(!$process.HasExited){$process.Kill($true);$process.WaitForExit()}}
            catch{$status='failed';$detail='Fixture process cleanup failed'}
            finally{$process.Dispose()}
        }
    }
    $body=@{status=$status;detail=$detail;log=$log}|ConvertTo-Json -Depth 3 -Compress
    [IO.File]::WriteAllText($result,$body,[Text.UTF8Encoding]::new($false))
}

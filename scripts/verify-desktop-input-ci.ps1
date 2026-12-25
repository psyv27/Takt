# Hosted CI only. Never run actual OS input tests on a personal desktop.
# The dedicated disposable runner's own Default desktop is used, with one
# synthetic standard WinForms target (not an external or real user's app).
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
   $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REF -ne 'refs/heads/feature/group-voice-ci'){
    throw 'Actual desktop-input fixture may run only on a disposable group-voice GitHub-hosted Windows runner.'
}
$repo=(Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
$tempRoot=(Resolve-Path -LiteralPath $env:RUNNER_TEMP).ProviderPath.TrimEnd('\')
$dir=Join-Path $tempRoot ('takt-desktop-input-'+[Guid]::NewGuid().ToString('N'))
if(Test-Path -LiteralPath $dir){throw 'Unexpected fixture directory'}
New-Item -ItemType Directory -Path $dir | Out-Null
$target=$null;$child=$null
try{
    # Stock .NET Framework compiler on Windows. If unavailable, the actual
    # injection fixture cannot be run; protocol and mock safety tests remain.
    $csc=Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if(!(Test-Path -LiteralPath $csc)){Write-Host 'DESKTOP_INPUT_UNAVAILABLE: stock target compiler absent; no input attempted.';return}
    $src=Join-Path $dir 'SyntheticTarget.cs';$exe=Join-Path $dir 'Takt-CI-Target.exe';$state=Join-Path $dir 'target.json'
    $title='Takt CI synthetic input target '+[Guid]::NewGuid().ToString('N')
    # Only this fixture-owned window records its own synthetic button click
    # count and textbox value. It does not capture any outside input, install
    # hooks, read clipboard, record screenshots, or contact a network.
    $code=@"
using System;
using System.Drawing;
using System.Windows.Forms;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;
using System.Runtime.InteropServices;

sealed class Target : Form {
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    readonly string statePath, uniqueTitle;
    readonly TextBox field=new TextBox();
    readonly Button button=new Button();
    int clicks=0;
    public Target(string path,string title){
        statePath=path;uniqueTitle=title;Text=title;ClientSize=new Size(640,360);
        StartPosition=FormStartPosition.CenterScreen;TopMost=true;
        field.Location=new Point(40,40);field.Width=360;field.Font=new Font(FontFamily.GenericSansSerif,16);
        button.Location=new Point(40,112);button.Size=new Size(210,64);button.Text="Synthetic click target";
        var label=new Label();label.Location=new Point(40,210);label.Size=new Size(530,65);label.Text="Disposable automated input fixture only. No real user data.";
        Controls.Add(field);Controls.Add(button);Controls.Add(label);
        button.Click+=(sender,args)=>{clicks++;Save();};
        field.TextChanged+=(sender,args)=>Save();
        Shown+=(sender,args)=>{Activate();field.Focus();Save();};
    }
    void Save(){
        if(!IsHandleCreated)return;
        var bp=button.PointToScreen(new Point(button.Width/2,button.Height/2));
        var ep=field.PointToScreen(new Point(field.Width/2,field.Height/2));
        var data=new {pid=Process.GetCurrentProcess().Id,hwnd=Handle.ToInt64(),title=uniqueTitle,buttonX=bp.X,buttonY=bp.Y,textX=ep.X,textY=ep.Y,clicks=clicks,text=field.Text};
        var json=new JavaScriptSerializer().Serialize(data);var temp=statePath+".new";
        File.WriteAllText(temp,json,new UTF8Encoding(false));
        if(File.Exists(statePath))File.Replace(temp,statePath,null);else File.Move(temp,statePath);
    }
    [STAThread] static void Main(string[] args){
        if(args.Length!=2)return;SetProcessDPIAware();Application.EnableVisualStyles();Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new Target(args[0],args[1]));
    }
}
"@
    [IO.File]::WriteAllText($src,$code,[Text.UTF8Encoding]::new($false))
    & $csc '/nologo' '/target:winexe' "/out:$exe" '/r:System.Windows.Forms.dll' '/r:System.Drawing.dll' '/r:System.Web.Extensions.dll' $src
    if($LASTEXITCODE -or !(Test-Path -LiteralPath $exe)){throw 'Synthetic target compiler failed'}
    $info=[Diagnostics.ProcessStartInfo]::new($exe);$info.UseShellExecute=$false;$info.CreateNoWindow=$false;$info.WorkingDirectory=$dir
    $info.ArgumentList.Add($state);$info.ArgumentList.Add($title)
    $target=[Diagnostics.Process]::Start($info)
    for($i=0;$i -lt 100 -and !(Test-Path -LiteralPath $state);$i++){
        if($target.HasExited){break}
        Start-Sleep -Milliseconds 100
    }
    if(!(Test-Path -LiteralPath $state)){Write-Host 'DESKTOP_INPUT_UNAVAILABLE: hosted target window not initialized; no input attempted.';return}
    $identity=Get-Content -LiteralPath $state -Raw | ConvertFrom-Json
    if($identity.title -cne $title -or [int]$identity.pid -ne $target.Id -or [long]$identity.hwnd -le 0){throw 'Target fixture identity mismatch'}
    $cargo=(Get-Command cargo.exe -ErrorAction Stop).Source
    Push-Location -LiteralPath $repo
    try{
        $list=@(& $cargo test --release --locked --bin takt isolated_windows_desktop_input_actual -- --ignored --list)
        if($LASTEXITCODE -or @($list | Where-Object {$_ -like '*isolated_windows_desktop_input_actual: test'}).Count -ne 1){throw 'Actual native input test was not selected exactly once'}
        $env:TAKT_DESKTOP_INPUT_CI='1';$env:TAKT_DESKTOP_TARGET_STATE=$state;$env:TAKT_DESKTOP_TARGET_TITLE=$title;$env:TAKT_DESKTOP_TARGET_PID=[string]$target.Id;$env:TAKT_DESKTOP_TARGET_EXE=$exe
        $testInfo=[Diagnostics.ProcessStartInfo]::new($cargo);$testInfo.UseShellExecute=$false;$testInfo.CreateNoWindow=$true;$testInfo.WorkingDirectory=$repo
        $testInfo.RedirectStandardOutput=$true;$testInfo.RedirectStandardError=$true
        foreach($arg in @('test','--release','--locked','--bin','takt','isolated_windows_desktop_input_actual','--','--ignored','--nocapture','--test-threads=1')){$testInfo.ArgumentList.Add($arg)}
        $child=[Diagnostics.Process]::Start($testInfo);$stdout=$child.StandardOutput.ReadToEndAsync();$stderr=$child.StandardError.ReadToEndAsync()
        if(!$child.WaitForExit(60000)){$child.Kill($true);$child.WaitForExit();throw 'Disposable native input verification timed out'}
        $out=$stdout.GetAwaiter().GetResult();$err=$stderr.GetAwaiter().GetResult()
        Write-Host $out;Write-Host $err
        if($child.ExitCode){throw 'Native actual input verification failed'}
        if($out -match 'DESKTOP_INPUT_VERIFIED'){
            Write-Host 'CI fixture: actual guarded mouse/keyboard synthetic target verified on disposable runner.'
        }elseif($out -match 'DESKTOP_INPUT_UNAVAILABLE'){
            Write-Host 'CI fixture: hosted desktop eligibility unavailable; no injection attempted (mock and wire tests separate).'
            # Exactly one bounded supported retry only when elevation is the
            # diagnosed blocker and the disposable interactive desktop exists.
            if($out -match 'DESKTOP_DIAG own.*elevation=Some\(1\).*linked available=false' -and
               $out -match 'DESKTOP_DIAG target.*elevation=Some\(1\).*linked available=false' -and
               $out -match 'DESKTOP_DIAG session_active=true.*input_default=true.*thread_default=true' -and
               $out -match 'DESKTOP_DIAG process.*same_user=true.*protection_none=true.*foreground_exact=true.*single_monitor=true' -and
               $out -match 'DESKTOP_DIAG window safe=true'){
                if(!$target.HasExited){$target.Kill($true);$target.WaitForExit()}
                $target.Dispose();$target=$null
                $child.Dispose();$child=$null
                if(Test-Path -LiteralPath $state){Remove-Item -LiteralPath $state -Force}
                $partial=Join-Path $dir 'target.json.new';if(Test-Path -LiteralPath $partial){Remove-Item -LiteralPath $partial -Force}
                & (Join-Path $PSScriptRoot 'verify-desktop-input-standard-ci.ps1') -FixtureDir $dir -TargetTitle $title -Repo $repo -CargoExe $cargo
            }
        }else{throw 'Actual input result marker absent; do not claim a verification'}
    }finally{Pop-Location}
}finally{
    foreach($name in @('TAKT_DESKTOP_INPUT_CI','TAKT_DESKTOP_TARGET_STATE','TAKT_DESKTOP_TARGET_TITLE','TAKT_DESKTOP_TARGET_PID','TAKT_DESKTOP_TARGET_EXE')){
        Remove-Item -LiteralPath ('Env:'+$name) -ErrorAction SilentlyContinue
    }
    if($null -ne $child){try{if(!$child.HasExited){$child.Kill($true);$child.WaitForExit()}}finally{$child.Dispose()}}
    if($null -ne $target){try{if(!$target.HasExited){$target.Kill($true);$target.WaitForExit()}}finally{$target.Dispose()}}
    if(Test-Path -LiteralPath $dir){$actual=(Resolve-Path -LiteralPath $dir).ProviderPath
        if(!$actual.StartsWith($tempRoot+'\takt-desktop-input-',[StringComparison]::OrdinalIgnoreCase)){throw 'Unsafe fixture cleanup path'}
        Remove-Item -LiteralPath $actual -Recurse -Force
    }
}

# Run from any current directory. No network access, installs or live server.
[CmdletBinding()]
param(
    [string]$NodePath,
    [string]$CargoPath,
    [switch]$RequireClientBuild
)

$ErrorActionPreference = 'Stop'
# Keep native exit-code handling consistent on Windows PowerShell and pwsh.
$PSNativeCommandUseErrorActionPreference = $false
$root = Split-Path -Parent $PSScriptRoot
$originalPath = $env:PATH

function Find-TestNode {
    $paths = if ($NodePath) { @($NodePath) } else {
        @(Get-Command node -CommandType Application -All -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty Source -Unique)
    }
    foreach ($path in $paths) {
        try {
            $versionText = (& $path --version 2>$null)
            if ($LASTEXITCODE -eq 0 -and $versionText -match '^v(\d+\.\d+\.\d+)$' -and
                [version]$Matches[1] -ge [version]'24.15.0') {
                return $path
            }
        } catch { continue }
    }
    throw 'Node.js 24.15.0+ not found. Set -NodePath to its executable; no automatic installation.'
}

$node = Find-TestNode
Push-Location -LiteralPath $root
try {
    Write-Host "Accounts tests: $(& $node --version)"
    & $node --check (Join-Path $root 'accounts/public/app.js')
    if ($LASTEXITCODE -ne 0) { throw 'Web UI JavaScript syntax check failed' }
    $tests = @(
        Get-ChildItem -LiteralPath (Join-Path $root 'accounts') -Filter '*.test.mjs' -File
        Get-ChildItem -LiteralPath (Join-Path $root 'integration') -Filter '*.test.mjs' -File
    ) | Sort-Object FullName | Select-Object -ExpandProperty FullName
    if (!$tests) { throw 'No accounts tests found' }
    & $node --test @tests
    if ($LASTEXITCODE -ne 0) { throw 'Accounts tests failed' }

    # Portable toolchains can be selected explicitly; no permanent PATH edits
    # or downloading/installing tools in this verification script.
    $cargo = if ($CargoPath) {
        $path = Get-Item -LiteralPath $CargoPath
        if ($path -isnot [IO.FileInfo] -or $path.Extension -ne '.exe') {
            throw 'CargoPath must identify an existing Windows cargo.exe.'
        }
        $env:PATH = $path.DirectoryName + [IO.Path]::PathSeparator + $originalPath
        $path.FullName
    } else {
        (Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue).Source
    }
    if (!$cargo) {
        $message = 'Rust client/relay NOT VERIFIED: cargo is unavailable. No executable was built.'
        if ($RequireClientBuild) { throw $message }
        Write-Warning $message
        return
    }
    Write-Host 'Rust client and relay (using the existing dependency cache only)'
    & $cargo --version
    if ($LASTEXITCODE -ne 0) { throw 'Cargo toolchain cannot start' }
    & $cargo test --release --offline --locked -- --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed' }
    & $cargo build --release --offline --locked --bins
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
    Write-Host 'Standard Rust tests and release build passed. Ignored/hardware tests remain separate.'
} finally {
    $env:PATH = $originalPath
    Pop-Location
}

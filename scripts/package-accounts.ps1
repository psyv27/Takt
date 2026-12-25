# Offline Accounts deployment archive. Does not include local DBs, secrets,
# test fixtures, Git metadata, Node runtime or unrelated relay/client files.
# Run npm ci --prefix accounts --ignore-scripts --omit=optional first.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[A-Za-z0-9](?:[A-Za-z0-9._-]{0,62}[A-Za-z0-9])?$')]
    [string] $Release,

    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string] $OutputDirectory
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($Release.Contains('..')) { throw 'Release must not contain consecutive dots.' }

Add-Type -AssemblyName System.IO.Compression
$utf8 = [Text.UTF8Encoding]::new($false)
$repo = (Get-Item -LiteralPath (Split-Path -Parent $PSScriptRoot)).FullName
$workspace = (Get-Item -LiteralPath (Split-Path -Parent $repo)).FullName
$temp = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName

function Test-WithRoot([string] $Path, [string] $Root) {
    $base = $Root.TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
    if ([string]::Equals($Path, $base, [StringComparison]::OrdinalIgnoreCase)) { return $true }
    return $Path.StartsWith(($base + [IO.Path]::DirectorySeparatorChar), [StringComparison]::OrdinalIgnoreCase)
}

# Explicit existing filesystem directory. Reject reparse points so a link cannot
# redirect output into a protected or unintended directory outside the workspace.
$out = Get-Item -LiteralPath $OutputDirectory
if ($out -isnot [IO.DirectoryInfo]) { throw 'OutputDirectory must be an existing filesystem directory.' }
$out = $out.FullName
$root = if (Test-WithRoot $out $workspace) { $workspace } elseif (Test-WithRoot $out $temp) { $temp } else { $null }
if (-not $root) { throw 'OutputDirectory must be inside the Takt workspace or system temporary directory.' }

function Assert-PlainPath([string] $Path, [string] $Root) {
    if (-not (Test-WithRoot $Path $Root)) { throw 'Path is outside the expected root.' }
    $item = Get-Item -LiteralPath $Path
    while ($true) {
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw "Reparse point not allowed: $($item.FullName)"
        }
        if ([string]::Equals($item.FullName, $Root, [StringComparison]::OrdinalIgnoreCase)) { break }
        if ($item.Name -in @('.git', '.agents', '.codex', '.aws')) {
            throw 'Protected workspace directory is not an output or source path.'
        }
        $parent = if ($item -is [IO.DirectoryInfo]) { $item.Parent } else { $item.Directory }
        if ($null -eq $parent -or -not (Test-WithRoot $parent.FullName $Root)) {
            throw 'Cannot resolve path inside the expected root.'
        }
        $item = $parent
    }
}
Assert-PlainPath $out $root

# Keep the manifest and ZIP entry order stable across runs. Add new runtime files
# deliberately here when the service requires them; never use recursive globs.
$allow = @(
    'accounts/communities.mjs',
    'accounts/identity.mjs',
    'accounts/messages.mjs',
    'accounts/social.mjs',
    'accounts/media.mjs',
    'accounts/package.json',
    'accounts/package-lock.json',
    'accounts/node_modules/ws/browser.js',
    'accounts/node_modules/ws/index.js',
    'accounts/node_modules/ws/LICENSE',
    'accounts/node_modules/ws/package.json',
    'accounts/node_modules/ws/README.md',
    'accounts/node_modules/ws/wrapper.mjs',
    'accounts/node_modules/ws/lib/buffer-util.js',
    'accounts/node_modules/ws/lib/constants.js',
    'accounts/node_modules/ws/lib/event-target.js',
    'accounts/node_modules/ws/lib/extension.js',
    'accounts/node_modules/ws/lib/limiter.js',
    'accounts/node_modules/ws/lib/permessage-deflate.js',
    'accounts/node_modules/ws/lib/receiver.js',
    'accounts/node_modules/ws/lib/sender.js',
    'accounts/node_modules/ws/lib/stream.js',
    'accounts/node_modules/ws/lib/subprotocol.js',
    'accounts/node_modules/ws/lib/validation.js',
    'accounts/node_modules/ws/lib/websocket-server.js',
    'accounts/node_modules/ws/lib/websocket.js',
    'accounts/public/app.js',
    'accounts/public/index.html',
    'accounts/public/manifest.webmanifest',
    'accounts/public/style.css',
    'accounts/public/sw.js',
    'accounts/public/media-web.js',
    'accounts/public/voice-web.js',
    'accounts/public/voice-worklet.js',
    'accounts/public/takt-192.png',
    'accounts/public/takt-512.png',
    'accounts/server.mjs',
    'accounts/service.mjs',
    'accounts/voice.mjs',
    'deploy/ACCOUNTS.md',
    'deploy/ANDROID.md',
    'deploy/backup-accounts.sh',
    'deploy/takt-accounts.service'
)

# Refuse packaging stale or unpinned dependency trees. npm ci verifies the
# registry tarball integrity against package-lock.json before packaging.
$package = Get-Content -LiteralPath (Join-Path $repo 'accounts/package.json') -Raw | ConvertFrom-Json
$lock = Get-Content -LiteralPath (Join-Path $repo 'accounts/package-lock.json') -Raw | ConvertFrom-Json -AsHashtable
$installed = Get-Content -LiteralPath (Join-Path $repo 'accounts/node_modules/ws/package.json') -Raw | ConvertFrom-Json
$locked = $lock.packages['node_modules/ws']
if ($package.dependencies.ws -cne $locked.version -or $installed.version -cne $locked.version -or
    $locked.integrity -notmatch '^sha512-[A-Za-z0-9+/]+={0,2}$' -or
    $locked.resolved -cne ("https://registry.npmjs.org/ws/-/ws-" + $locked.version + ".tgz")) {
    throw 'Run npm ci --prefix accounts --ignore-scripts --omit=optional from the pinned lockfile.'
}

$baseName = "Takt-Accounts-$Release.zip"
$zipPath = Join-Path $out $baseName
$hashPath = "$zipPath.sha256"
if ((Test-Path -LiteralPath $zipPath) -or (Test-Path -LiteralPath $hashPath)) {
    throw 'Release archive or its checksum already exists. Choose a new release/output directory.'
}

function Get-Digest([byte[]] $Bytes) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($sha.ComputeHash($Bytes)).Replace('-', '').ToLowerInvariant() }
    finally { $sha.Dispose() }
}

# In-memory staging is small and requires no temporary plaintext staging tree.
# Hash the same read of each exact file that will be archived.
$staged = [ordered]@{}
$records = @(
    foreach ($path in $allow) {
        $item = Get-Item -LiteralPath (Join-Path $repo $path)
        if ($item -isnot [IO.FileInfo]) { throw "Expected a runtime file: $path" }
        Assert-PlainPath $item.FullName $repo
        [byte[]] $bytes = [IO.File]::ReadAllBytes($item.FullName)
        $staged[$path] = $bytes
        [ordered]@{ path = $path; bytes = $bytes.LongLength; sha256 = (Get-Digest $bytes) }
    }
)
$manifest = [ordered]@{
    format = 1
    release = $Release
    files = $records
}
$staged['manifest.json'] = $utf8.GetBytes(($manifest | ConvertTo-Json -Depth 5) + "`n")

$stamp = [DateTimeOffset]::new(2000, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
$buffer = [IO.MemoryStream]::new()
try {
    $archive = [IO.Compression.ZipArchive]::new($buffer, [IO.Compression.ZipArchiveMode]::Create, $true)
    try {
        foreach ($path in $staged.Keys) {
            $entry = $archive.CreateEntry($path, [IO.Compression.CompressionLevel]::Optimal)
            $entry.LastWriteTime = $stamp
            $stream = $entry.Open()
            try {
                $bytes = $staged[$path]
                $stream.Write($bytes, 0, $bytes.Length)
            } finally { $stream.Dispose() }
        }
    } finally { $archive.Dispose() }

    # Reopen the generated ZIP and verify exact allowlist, no duplicate entries,
    # and the byte length/hash for every runtime file against the embedded manifest.
    $buffer.Position = 0
    $reader = [IO.Compression.ZipArchive]::new($buffer, [IO.Compression.ZipArchiveMode]::Read, $true)
    try {
        if ($reader.Entries.Count -ne $staged.Count) { throw 'ZIP entry count mismatch.' }
        foreach ($path in $staged.Keys) {
            $matches = @($reader.Entries | Where-Object { $_.FullName -ceq $path })
            if ($matches.Count -ne 1) { throw "Missing/duplicate ZIP entry: $path" }
            $entry = $matches[0]
            $content = [IO.MemoryStream]::new()
            try {
                $stream = $entry.Open()
                try { $stream.CopyTo($content) } finally { $stream.Dispose() }
                [byte[]] $actual = $content.ToArray()
            } finally { $content.Dispose() }
            if ($actual.LongLength -ne $staged[$path].LongLength -or
                (Get-Digest $actual) -ne (Get-Digest $staged[$path])) {
                throw "ZIP data mismatch: $path"
            }
            if ($path -ceq 'manifest.json') {
                $embedded = $utf8.GetString($actual) | ConvertFrom-Json
                if ($embedded.format -ne 1 -or $embedded.release -cne $Release -or $embedded.files.Count -ne $allow.Count) {
                    throw 'ZIP manifest invalid.'
                }
                foreach ($record in $embedded.files) {
                    if ($record.path -cnotin $allow) { throw 'ZIP manifest contains an unexpected file.' }
                    if ($record.bytes -ne $staged[$record.path].LongLength -or
                        $record.sha256 -cne (Get-Digest $staged[$record.path])) {
                        throw "ZIP manifest hash/size mismatch: $($record.path)"
                    }
                }
            }
        }
    } finally { $reader.Dispose() }
    [byte[]] $zip = $buffer.ToArray()
} finally { $buffer.Dispose() }

$digest = Get-Digest $zip
$hashBytes = $utf8.GetBytes("$digest  $baseName`n")
$createdZip = $createdHash = $false
try {
    # CreateNew is an atomic no-overwrite guard, even if another process creates
    # either final filename after the initial existence check.
    $output = [IO.File]::Open($zipPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    $createdZip = $true
    try { $output.Write($zip, 0, $zip.Length) } finally { $output.Dispose() }
    $output = [IO.File]::Open($hashPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    $createdHash = $true
    try { $output.Write($hashBytes, 0, $hashBytes.Length) } finally { $output.Dispose() }
    if ((Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant() -cne $digest -or
        [IO.File]::ReadAllText($hashPath, $utf8) -cne $utf8.GetString($hashBytes)) {
        throw 'Saved ZIP or checksum verification failed.'
    }
} catch {
    # Only our own newly created files, never anything found before this run.
    if ($createdHash) { Remove-Item -LiteralPath $hashPath -ErrorAction SilentlyContinue }
    if ($createdZip) { Remove-Item -LiteralPath $zipPath -ErrorAction SilentlyContinue }
    throw
}

[pscustomobject]@{
    Release = $Release
    Archive = $zipPath
    Checksum = $hashPath
    SHA256 = $digest
    RuntimeAndDeployFiles = $allow.Count
}

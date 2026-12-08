<#
.SYNOPSIS
  W2's update attacks (plans/WINDOWS-INSTALLER-PLAN.md, "Spikes"): tampered feeds against the
  installed development build's own check and download, each expected refused, and the
  untouched feed as the control, expected accepted.

.DESCRIPTION
  Runs `AK820 Agent.exe --update-probe OUT` (a development build only) with AK820_UPDATE_FEED
  pointing at a copy of the dev feed, altered one way per case. The probe is the app's real
  update::check() and update::download(): everything before the handoff to Update.exe, which
  no case should reach. Nothing is installed: an accepted control's package and kept proof are
  removed afterwards.

  Two kinds of case:
  - an attacker's, who controls the feed but not the update key: the bytes changed, the
    signature changed or missing, another key's signature, the index lying, a delta, another
    release's package under this one's name;
  - the key holder's mistake, a manifest signed with the development key that is internally
    wrong: another package id or channel, an older package relabelled newer, a member added,
    a member twice, an executable unsigned or another publisher's. These exercise the checks
    behind the signature.

  Needs: the installed app a development build older than the feed's newest package, and the
  development key (ak820-agent\windows-app\dist\dev-update-key.env, made by -Dev runs).

.EXAMPLE
  pwsh scripts\w2-update-attacks.ps1
#>
param(
    [string]$Feed,
    [string]$App = (Join-Path $env:LOCALAPPDATA "AK820Agent\current\AK820 Agent.exe")
)
$ErrorActionPreference = "Stop"
$Root = Split-Path $PSScriptRoot -Parent
$AppDir = Join-Path $Root "ak820-agent\windows-app"
if (-not $Feed) { $Feed = Join-Path $AppDir "dist\dev\feed" }
$Tool = Join-Path $AppDir "target\release\ak820-release-tool.exe"
$DevKey = Join-Path $AppDir "dist\dev-update-key.env"
$Work = Join-Path $AppDir "dist\w2"
$Unsigned = Join-Path $Root "ak820-agent\target\debug\ak820-agent.exe"
$Foreign = "C:\Program Files\Git\git-bash.exe"   # Authenticode-signed by another publisher
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

foreach ($p in $Feed, $App, $Tool, $DevKey, $Unsigned, $Foreign) { if (-not (Test-Path $p)) { throw "missing: $p" } }
$IndexName = "releases.win.json"
$ManName = "releases.win.manifest.json"
$SigName = "releases.win.manifest.sig"
$index = Get-Content (Join-Path $Feed $IndexName) -Raw | ConvertFrom-Json
$newest = $index.Assets | Sort-Object { [Management.Automation.SemanticVersion]$_.Version } | Select-Object -Last 1
$older = $index.Assets | Sort-Object { [Management.Automation.SemanticVersion]$_.Version } | Select-Object -Last 2 | Select-Object -First 1
$installed = ([xml](Get-Content (Join-Path (Split-Path $App) "sq.version"))).package.metadata.version
if ([Management.Automation.SemanticVersion]$newest.Version -le [Management.Automation.SemanticVersion]$installed) {
    throw "the feed's newest ($($newest.Version)) isn't newer than the installed ${installed}: pack a newer -DevVersion first"
}
Write-Host "installed $installed; feed's newest $($newest.Version); the older package used for relabelling $($older.Version)"
$env:AK820_UPDATE_KEY = ((Get-Content $DevKey) -replace '^AK820_UPDATE_KEY=', '').Trim()
$Proofs = Join-Path $env:LOCALAPPDATA "ak820pro\app\manifests"
$Packages = Join-Path $env:LOCALAPPDATA "AK820Agent\packages"

function New-Case([string]$name) {
    $d = Join-Path $Work $name
    Remove-Item -Recurse -Force $d -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $d | Out-Null
    foreach ($f in $IndexName, $ManName, $SigName, $newest.FileName, $older.FileName) { Copy-Item (Join-Path $Feed $f) $d }
    return $d
}
function Invoke-Probe([string]$dir) {
    $out = Join-Path $dir "probe.txt"
    Remove-Item $out -ErrorAction SilentlyContinue
    $env:AK820_UPDATE_FEED = $dir
    try { Start-Process -FilePath $App -ArgumentList "--update-probe", "`"$out`"" -Wait }
    finally { Remove-Item env:AK820_UPDATE_FEED }
    if (-not (Test-Path $out)) { return "no outcome written" }
    return (Get-Content $out -Raw).Trim()
}
function Edit-Bytes([string]$path, [int]$at) {
    $b = [IO.File]::ReadAllBytes($path)
    $b[$at] = $b[$at] -bxor 0x01
    [IO.File]::WriteAllBytes($path, $b)
}
function Save-Json($obj, [string]$path) {
    [IO.File]::WriteAllText($path, ($obj | ConvertTo-Json -Depth 12 -Compress), [Text.UTF8Encoding]::new($false))
}
function Set-Signed([string]$dir) {
    & $Tool sign (Join-Path $dir $ManName) (Join-Path $dir $SigName) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "signing the case's manifest failed" }
}
function Get-Sha([string]$path) { (Get-FileHash $path -Algorithm SHA256).Hash.ToLower() }
# A copy of the newest package with its archive changed by $edit, under $name in $dir.
function New-Package([string]$dir, [string]$name, [scriptblock]$edit) {
    $p = Join-Path $dir $name
    if ($name -ne $newest.FileName) { Copy-Item (Join-Path $Feed $newest.FileName) $p -Force }
    $z = [IO.Compression.ZipFile]::Open($p, [IO.Compression.ZipArchiveMode]::Update)
    try { & $edit $z } finally { $z.Dispose() }
    return $p
}
function Set-Entry($z, [string]$entry, [string]$from) {
    $old = $z.GetEntry($entry)
    if ($old) { $old.Delete() }
    [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $from, $entry) | Out-Null
}
# The case's manifest made from the case's own package by the release tool (so the entry
# matches the bytes), signed with the development key: the key holder's mistake.
function Set-ManifestFrom([string]$dir, [string]$pkg) {
    $prev = Join-Path $dir "prev.json"
    $m = Get-Content (Join-Path $dir $ManName) -Raw | ConvertFrom-Json
    $m.packages = @($m.packages | Where-Object { $_.fileName -ne (Split-Path -Leaf $pkg) })
    Save-Json $m $prev
    & $Tool manifest (Join-Path $dir $ManName) $prev $pkg | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "the release tool refused the case's package" }
    Set-Signed $dir
    # the index entry to match
    $ix = Get-Content (Join-Path $dir $IndexName) -Raw | ConvertFrom-Json
    foreach ($a in $ix.Assets) {
        if ($a.FileName -eq (Split-Path -Leaf $pkg)) { $a.Size = (Get-Item $pkg).Length; $a.SHA256 = (Get-Sha $pkg).ToUpper() }
    }
    Save-Json $ix (Join-Path $dir $IndexName)
}

$cases = [ordered]@{
    # ── an attacker's, without the key ──
    "manifest-byte"     = { param($d) Edit-Bytes (Join-Path $d $ManName) 40 }
    # every line: the file carries older manifests' lines too, and any one that verifies would do
    "signature-byte"    = { param($d) $s = Join-Path $d $SigName
                            $lines = @(Get-Content $s | ForEach-Object { if ($_ -like "ed25519 *") { $i = $_.LastIndexOf(' ') + 5
                                $c = if ($_[$i] -eq 'a') { 'b' } else { 'a' }; $_.Substring(0, $i) + $c + $_.Substring($i + 1) } else { $_ } })
                            Set-Content $s ($lines -join "`n") -NoNewline }
    "signature-missing" = { param($d) Remove-Item (Join-Path $d $SigName) }
    "signature-empty"   = { param($d) Set-Content (Join-Path $d $SigName) "" -NoNewline }
    "another-key"       = { param($d) $k = & $Tool keygen; $saved = $env:AK820_UPDATE_KEY
                            $env:AK820_UPDATE_KEY = (($k | Where-Object { $_ -like "AK820_UPDATE_KEY=*" }) -replace '^AK820_UPDATE_KEY=', '').Trim()
                            try { Set-Signed $d } finally { $env:AK820_UPDATE_KEY = $saved } }
    "index-unlisted"    = { param($d) $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Version = "9.9.9"; Save-Json $ix (Join-Path $d $IndexName) }
    "index-size"        = { param($d) $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = $a.Size + 1; Save-Json $ix (Join-Path $d $IndexName) }
    "index-delta"       = { param($d) $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $x = $ix.Assets[0].PSObject.Copy(); $x.Type = "Delta"; $x.FileName = "AK820Agent-9.9.9-delta.nupkg"
                            $ix.Assets = @($ix.Assets) + $x; Save-Json $ix (Join-Path $d $IndexName) }
    "package-byte"      = { param($d) $p = Join-Path $d $newest.FileName; Edit-Bytes $p ((Get-Item $p).Length - 100) }
    "package-relabel"   = { param($d) Copy-Item (Join-Path $d $older.FileName) (Join-Path $d $newest.FileName) -Force }
    # ── the key holder's mistake, signed with the development key ──
    # The release tool refuses to sign a manifest for another id or channel (it parses before it
    # signs); the feed then carries the original's signature over changed bytes.
    "another-id"        = { param($d) $m = Get-Content (Join-Path $d $ManName) -Raw | ConvertFrom-Json; $m.packageId = "SomeoneElse"
                            Save-Json $m (Join-Path $d $ManName); & $Tool sign (Join-Path $d $ManName) (Join-Path $d "unused.sig") 2>&1 | Out-Null
                            if ($LASTEXITCODE -eq 0) { throw "the release tool signed another package id" } }
    "another-channel"   = { param($d) $m = Get-Content (Join-Path $d $ManName) -Raw | ConvertFrom-Json; $m.channel = "osx"
                            Save-Json $m (Join-Path $d $ManName); & $Tool sign (Join-Path $d $ManName) (Join-Path $d "unused.sig") 2>&1 | Out-Null
                            if ($LASTEXITCODE -eq 0) { throw "the release tool signed another channel" } }
    "older-relabelled"  = { param($d) $m = Get-Content (Join-Path $d $ManName) -Raw | ConvertFrom-Json
                            $old = $m.packages | Where-Object fileName -eq $older.FileName; $new = $m.packages | Where-Object fileName -eq $newest.FileName
                            $new.size = $old.size; $new.sha256 = $old.sha256; $new.members = $old.members
                            Save-Json $m (Join-Path $d $ManName); Set-Signed $d
                            Copy-Item (Join-Path $d $older.FileName) (Join-Path $d $newest.FileName) -Force
                            $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = $old.size; Save-Json $ix (Join-Path $d $IndexName) }
    "member-added"      = { param($d) $p = New-Package $d $newest.FileName { param($z) $t = New-TemporaryFile; Set-Content $t "extra"; Set-Entry $z "lib/app/extra.txt" $t; Remove-Item $t }
                            $m = Get-Content (Join-Path $d $ManName) -Raw | ConvertFrom-Json
                            $e = $m.packages | Where-Object fileName -eq $newest.FileName; $e.size = (Get-Item $p).Length; $e.sha256 = Get-Sha $p
                            Save-Json $m (Join-Path $d $ManName); Set-Signed $d
                            $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = (Get-Item $p).Length; Save-Json $ix (Join-Path $d $IndexName) }
    "member-twice"      = { param($d) $p = New-Package $d $newest.FileName { param($z)
                                $src = New-TemporaryFile; $e = $z.GetEntry("lib/app/ak820.exe"); [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $src, $true)
                                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $src, "lib/app/AK820.exe") | Out-Null; Remove-Item $src }
                            $m = Get-Content (Join-Path $d $ManName) -Raw | ConvertFrom-Json
                            $e = $m.packages | Where-Object fileName -eq $newest.FileName; $e.size = (Get-Item $p).Length; $e.sha256 = Get-Sha $p
                            Save-Json $m (Join-Path $d $ManName); Set-Signed $d
                            $ix = Get-Content (Join-Path $d $IndexName) -Raw | ConvertFrom-Json
                            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = (Get-Item $p).Length; Save-Json $ix (Join-Path $d $IndexName) }
    "exe-unsigned"      = { param($d) $p = New-Package $d $newest.FileName { param($z) Set-Entry $z "lib/app/ak820-agent.exe" $Unsigned }
                            Set-ManifestFrom $d $p }
    "exe-other-signer"  = { param($d) $p = New-Package $d $newest.FileName { param($z) Set-Entry $z "lib/app/ak820-agent.exe" $Foreign }
                            Set-ManifestFrom $d $p }
}

New-Item -ItemType Directory -Force $Work | Out-Null
$results = @()
foreach ($name in $cases.Keys) {
    $d = New-Case $name
    & $cases[$name] $d
    $r = Invoke-Probe $d
    # refused, and nothing of it left behind: no package in Velopack's folder, no kept proof
    $left = @((Join-Path $Packages $newest.FileName), (Join-Path $Proofs "$($newest.Version).json")) | Where-Object { Test-Path $_ }
    $ok = ($r -like "refused*") -and -not $left
    if ($left) { $r += " (left behind: $($left -join ', '))"; $left | Remove-Item }
    $results += [pscustomobject]@{ Case = $name; Pass = $ok; Outcome = $r }
    Write-Host ("{0,-18} {1}  {2}" -f $name, $(if ($ok) { "refused" } else { "NOT REFUSED" }), $r)
}
# the control last: the untouched feed accepted, then its traces removed
$d = New-Case "control"
$r = Invoke-Probe $d
$ok = $r -like "accepted $($newest.Version) *"
$results += [pscustomobject]@{ Case = "control"; Pass = $ok; Outcome = $r }
Write-Host ("{0,-18} {1}  {2}" -f "control", $(if ($ok) { "accepted" } else { "NOT ACCEPTED" }), $r)
foreach ($f in "$($newest.Version).json", "$($newest.Version).sig") { Remove-Item (Join-Path $Proofs $f) -ErrorAction SilentlyContinue }
Remove-Item (Join-Path $Packages $newest.FileName) -ErrorAction SilentlyContinue
$results | ConvertTo-Json | Set-Content (Join-Path $Work "results.json")
$failed = @($results | Where-Object { -not $_.Pass })
if ($failed) { Write-Host "FAILED: $($failed.Case -join ', ')"; exit 1 }
Write-Host "all $($results.Count) cases as expected"

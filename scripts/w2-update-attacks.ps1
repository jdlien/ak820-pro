<#
.SYNOPSIS
  W2's update attacks (plans/WINDOWS-INSTALLER-PLAN.md, "Spikes"): tampered feeds against the
  installed development build's own check and download, each expected refused for its own
  reason, and the untouched feed as the control, expected accepted.

.DESCRIPTION
  Runs `AK820 Agent.exe --update-probe OUT` (a development build only) with AK820_UPDATE_FEED
  pointing at a copy of the dev feed, altered one way per case. The probe is the app's real
  update::check() and update::download(): everything before the handoff to Update.exe, which no
  case reaches. Nothing is installed. A case passes only when the refusal is the one intended
  (its stage and its reason, so an earlier unrelated refusal can't pass it) and nothing of it is
  left behind: no package or .partial in Velopack's folder, no kept proof, no scratch folder.

  Two kinds of case:
  - an attacker's, who controls the feed but not the update key: bytes changed, the signature
    changed or missing, another key's signature, the index lying, a delta, another release's
    package under this one's name;
  - the key holder's mistake, signed with the development key: another package id or channel
    (signed raw by examples/w2_sign_raw.rs, past the release tool's own refusal), an older
    package relabelled newer, a member added, a member twice, an executable unsigned or another
    publisher's. These reach the checks behind the signature.

  Not covered here (codex, the code's fourth verify): HTTPS redirects and cut downloads (the
  probe reads a folder), Velopack's own checks, the apply and restart, the last rehash before
  the handoff, expired or rotated certificates, a client skipping a key's introduction.

  Needs: the installed app a signed development build (FullSpec Systems) older than the feed's
  newest package, and the development key (ak820-agent\windows-app\dist\dev-update-key.env).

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
$Foreign = "C:\Program Files\Git\git-bash.exe"
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

# ── Preconditions ──────────────────────────────────────────────────────────
Push-Location $AppDir
try {
    cargo build --release --quiet --bin ak820-release-tool --example w2_sign_raw
    if ($LASTEXITCODE -ne 0) { throw "building the tools failed" }
} finally { Pop-Location }
$SignRaw = Join-Path $AppDir "target\release\examples\w2_sign_raw.exe"
foreach ($p in $Feed, $App, $Tool, $SignRaw, $DevKey, $Unsigned, $Foreign) { if (-not (Test-Path $p)) { throw "missing: $p" } }
$own = Get-AuthenticodeSignature $App
if ($own.Status -ne "Valid" -or $own.SignerCertificate.GetNameInfo("SimpleName", $false) -cne "FullSpec Systems") {
    throw "the installed app isn't signed by FullSpec Systems: the executable cases would test nothing (install a -Dev -Sign build)"
}
if ((Get-AuthenticodeSignature $Unsigned).Status -ne "NotSigned") { throw "$Unsigned isn't unsigned" }
$f = Get-AuthenticodeSignature $Foreign
if ($f.Status -ne "Valid" -or $f.SignerCertificate.GetNameInfo("SimpleName", $false) -eq "FullSpec Systems") { throw "$Foreign isn't validly signed by another publisher" }
$IndexName = "releases.win.json"
$ManName = "releases.win.manifest.json"
$SigName = "releases.win.manifest.sig"
$index = Get-Content (Join-Path $Feed $IndexName) -Raw | ConvertFrom-Json
$sorted = @($index.Assets | Sort-Object { [Management.Automation.SemanticVersion]$_.Version })
$newest = $sorted[-1]
$older = $sorted[-2]
$installed = ([xml](Get-Content (Join-Path (Split-Path $App) "sq.version"))).package.metadata.version
if ([Management.Automation.SemanticVersion]$newest.Version -le [Management.Automation.SemanticVersion]$installed) {
    throw "the feed's newest ($($newest.Version)) isn't newer than the installed ${installed}: pack a newer -DevVersion first"
}
if ((Get-FileHash (Join-Path $Feed $older.FileName)).Hash -eq (Get-FileHash (Join-Path $Feed $newest.FileName)).Hash) { throw "the two newest packages are the same bytes" }
Write-Host "installed $installed (signed); the feed's newest $($newest.Version); relabelled from $($older.Version)"
$env:AK820_UPDATE_KEY = ((Get-Content $DevKey) -replace '^AK820_UPDATE_KEY=', '').Trim()
$Proofs = Join-Path $env:LOCALAPPDATA "ak820pro\app\manifests"
$Scratch = Join-Path $env:LOCALAPPDATA "ak820pro\app\verify"
$Packages = Join-Path $env:LOCALAPPDATA "AK820Agent\packages"
# What a case may leave behind; none of it may exist before the run (nothing of ours is deleted).
$Traces = @(
    (Join-Path $Packages $newest.FileName), (Join-Path $Packages "$($newest.FileName).partial"),
    (Join-Path $Proofs "$($newest.Version).json"), (Join-Path $Proofs "$($newest.Version).sig"),
    (Join-Path $Proofs "$($newest.Version).json.tmp"), (Join-Path $Proofs "$($newest.Version).sig.tmp"), $Scratch
)
$pre = @($Traces | Where-Object { Test-Path $_ })
if ($pre) { throw "already there before the run (not ours to delete): $($pre -join ', ')" }

# ── Helpers ────────────────────────────────────────────────────────────────
function New-Case([string]$name) {
    $d = Join-Path $Work $name
    Remove-Item -Recurse -Force $d -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $d | Out-Null
    foreach ($x in $IndexName, $ManName, $SigName, $newest.FileName, $older.FileName) { Copy-Item (Join-Path $Feed $x) $d }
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
function Read-Json([string]$path) { Get-Content $path -Raw | ConvertFrom-Json }
function Save-Json($obj, [string]$path) {
    [IO.File]::WriteAllText($path, ($obj | ConvertTo-Json -Depth 12 -Compress), [Text.UTF8Encoding]::new($false))
}
function Set-Signed([string]$dir) {
    & $Tool sign (Join-Path $dir $ManName) (Join-Path $dir $SigName) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "signing the case's manifest failed" }
}
function Set-SignedRaw([string]$dir) {
    & $SignRaw (Join-Path $dir $ManName) (Join-Path $dir $SigName)
    if ($LASTEXITCODE -ne 0) { throw "signing the case's manifest raw failed" }
}
function Get-Sha([string]$path) { (Get-FileHash $path -Algorithm SHA256).Hash.ToLower() }
function Edit-Package([string]$dir, [scriptblock]$edit) {
    $p = Join-Path $dir $newest.FileName
    $z = [IO.Compression.ZipFile]::Open($p, [IO.Compression.ZipArchiveMode]::Update)
    try { & $edit $z } finally { $z.Dispose() }
    return $p
}
function Set-Entry($z, [string]$entry, [string]$from) {
    $old = $z.GetEntry($entry)
    if ($old) { $old.Delete() }
    [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $from, $entry) | Out-Null
}
# The newest package's entry and index row given the case package's size and hash (members
# unchanged), re-signed: an outer entry that matches while the inside doesn't.
function Set-Outer([string]$dir, [string]$pkg) {
    $m = Read-Json (Join-Path $dir $ManName)
    $e = $m.packages | Where-Object fileName -eq $newest.FileName
    $e.size = (Get-Item $pkg).Length; $e.sha256 = Get-Sha $pkg
    Save-Json $m (Join-Path $dir $ManName); Set-Signed $dir
    $ix = Read-Json (Join-Path $dir $IndexName)
    $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = (Get-Item $pkg).Length
    Save-Json $ix (Join-Path $dir $IndexName)
}
# The newest package's entry made by the release tool from the case's package (so it matches
# the bytes, members and all), re-signed: only what's behind the manifest can refuse it.
function Set-ManifestFrom([string]$dir, [string]$pkg) {
    $prev = Join-Path $dir "prev.json"
    $m = Read-Json (Join-Path $dir $ManName)
    $m.packages = @($m.packages | Where-Object { $_.fileName -ne $newest.FileName })
    Save-Json $m $prev
    & $Tool manifest (Join-Path $dir $ManName) $prev $pkg | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "the release tool refused the case's package" }
    Set-Signed $dir
    $ix = Read-Json (Join-Path $dir $IndexName)
    $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = (Get-Item $pkg).Length
    Save-Json $ix (Join-Path $dir $IndexName)
}

# ── The cases: how each is made, and the refusal it must meet ──────────────
$cases = [ordered]@{
    "manifest-byte" = @{ Expect = "refused at check: the update manifest's signature doesn't verify"
        Make = { param($d) Edit-Bytes (Join-Path $d $ManName) 40 } }
    # every line: the file carries older manifests' lines too, and any one that verified would do
    "signature-byte" = @{ Expect = "refused at check: the update manifest's signature doesn't verify"
        Make = { param($d) $s = Join-Path $d $SigName
            $lines = @(Get-Content $s | ForEach-Object { if ($_ -like "ed25519 *") { $i = $_.LastIndexOf(' ') + 5
                $c = if ($_[$i] -eq 'a') { 'b' } else { 'a' }; $_.Substring(0, $i) + $c + $_.Substring($i + 1) } else { $_ } })
            Set-Content $s ($lines -join "`n") -NoNewline } }
    "signature-missing" = @{ Expect = "refused at check: releases.win.manifest.sig:"
        Make = { param($d) Remove-Item (Join-Path $d $SigName) } }
    "signature-empty" = @{ Expect = "refused at check: the update manifest isn't signed by a key this build trusts"
        Make = { param($d) Set-Content (Join-Path $d $SigName) "" -NoNewline } }
    "another-key" = @{ Expect = "refused at check: the update manifest isn't signed by a key this build trusts"
        Make = { param($d) $k = & $Tool keygen; $saved = $env:AK820_UPDATE_KEY
            $env:AK820_UPDATE_KEY = (($k | Where-Object { $_ -like "AK820_UPDATE_KEY=*" }) -replace '^AK820_UPDATE_KEY=', '').Trim()
            try { Set-Signed $d } finally { $env:AK820_UPDATE_KEY = $saved } } }
    "index-unlisted" = @{ Expect = "refused at check: version 9.9.9 isn't in the signed manifest"
        Make = { param($d) $ix = Read-Json (Join-Path $d $IndexName)
            ($ix.Assets | Where-Object FileName -eq $newest.FileName).Version = "9.9.9"; Save-Json $ix (Join-Path $d $IndexName) } }
    "index-size" = @{ Expect = "refused at check: the feed's package isn't the one the signed manifest lists"
        Make = { param($d) $ix = Read-Json (Join-Path $d $IndexName)
            $a = $ix.Assets | Where-Object FileName -eq $newest.FileName; $a.Size = $a.Size + 1; Save-Json $ix (Join-Path $d $IndexName) } }
    "index-delta" = @{ Expect = "refused at check: the feed lists a delta package"
        Make = { param($d) $ix = Read-Json (Join-Path $d $IndexName)
            $x = $ix.Assets[0].PSObject.Copy(); $x.Type = "Delta"; $x.FileName = "AK820Agent-9.9.9-delta.nupkg"
            $ix.Assets = @($ix.Assets) + $x; Save-Json $ix (Join-Path $d $IndexName) } }
    # Replay: the feed as it was before the newest (a genuine older manifest, signed, and its
    # index) served again: nothing newer than the install, so nothing offered, never a downgrade.
    "replay-older-feed" = @{ Expect = "up-to-date"
        Make = { param($d) $m = Read-Json (Join-Path $d $ManName)
            $m.packages = @($m.packages | Where-Object { [Management.Automation.SemanticVersion]$_.version -le [Management.Automation.SemanticVersion]$installed })
            Save-Json $m (Join-Path $d $ManName); Set-Signed $d
            $ix = Read-Json (Join-Path $d $IndexName)
            $ix.Assets = @($ix.Assets | Where-Object { [Management.Automation.SemanticVersion]$_.Version -le [Management.Automation.SemanticVersion]$installed })
            Save-Json $ix (Join-Path $d $IndexName) } }
    # The current signed manifest, but an index stopped at an older version: nothing offered.
    "replay-older-index" = @{ Expect = "up-to-date"
        Make = { param($d) $ix = Read-Json (Join-Path $d $IndexName)
            $ix.Assets = @($ix.Assets | Where-Object { [Management.Automation.SemanticVersion]$_.Version -le [Management.Automation.SemanticVersion]$installed })
            Save-Json $ix (Join-Path $d $IndexName) } }
    "package-byte" = @{ Expect = "refused at download: the downloaded package isn't the one the manifest lists"
        Make = { param($d) $p = Join-Path $d $newest.FileName; Edit-Bytes $p ((Get-Item $p).Length - 100) } }
    "package-relabel" = @{ Expect = "refused at download: the downloaded package isn't the one the manifest lists"
        Make = { param($d) Copy-Item (Join-Path $d $older.FileName) (Join-Path $d $newest.FileName) -Force } }
    # ── the key holder's mistakes ──
    "another-id" = @{ Expect = "refused at check: the update manifest is for SomeoneElse/win"
        Make = { param($d) $m = Read-Json (Join-Path $d $ManName); $m.packageId = "SomeoneElse"
            Save-Json $m (Join-Path $d $ManName)
            & $Tool sign (Join-Path $d $ManName) (Join-Path $d "tool.sig") 2>&1 | Out-Null
            if ($LASTEXITCODE -eq 0) { throw "the release tool signed another package id" }
            Set-SignedRaw $d } }
    "another-channel" = @{ Expect = "refused at check: the update manifest is for AK820Agent/osx"
        Make = { param($d) $m = Read-Json (Join-Path $d $ManName); $m.channel = "osx"
            Save-Json $m (Join-Path $d $ManName)
            & $Tool sign (Join-Path $d $ManName) (Join-Path $d "tool.sig") 2>&1 | Out-Null
            if ($LASTEXITCODE -eq 0) { throw "the release tool signed another channel" }
            Set-SignedRaw $d } }
    "older-relabelled" = @{ Expect = "refused at download: the package says it is AK820Agent $($older.Version)"
        Make = { param($d) $m = Read-Json (Join-Path $d $ManName)
            $old = $m.packages | Where-Object fileName -eq $older.FileName; $new = $m.packages | Where-Object fileName -eq $newest.FileName
            $new.size = $old.size; $new.sha256 = $old.sha256; $new.members = $old.members
            Save-Json $m (Join-Path $d $ManName); Set-Signed $d
            Copy-Item (Join-Path $d $older.FileName) (Join-Path $d $newest.FileName) -Force
            $ix = Read-Json (Join-Path $d $IndexName)
            ($ix.Assets | Where-Object FileName -eq $newest.FileName).Size = $old.size; Save-Json $ix (Join-Path $d $IndexName) } }
    "member-added" = @{ Expect = "refused at download: the package's files aren't the manifest's"
        Make = { param($d) $p = Edit-Package $d { param($z) $t = New-TemporaryFile; Set-Content $t "extra"; Set-Entry $z "lib/app/extra.txt" $t; Remove-Item $t }
            Set-Outer $d $p } }
    "member-renamed" = @{ Expect = "refused at download: the package's files aren't the manifest's"
        Make = { param($d) $p = Edit-Package $d { param($z)
                $t = New-TemporaryFile; [IO.Compression.ZipFileExtensions]::ExtractToFile($z.GetEntry("lib/app/ak820.exe"), $t, $true)
                $z.GetEntry("lib/app/ak820.exe").Delete(); Set-Entry $z "lib/app/ak820-cli.exe" $t; Remove-Item $t }
            Set-Outer $d $p } }
    "member-twice" = @{ Expect = "refused at download: the package holds lib/app/ak820.exe twice (ignoring case)"
        Make = { param($d) $p = Edit-Package $d { param($z)
                $t = New-TemporaryFile; [IO.Compression.ZipFileExtensions]::ExtractToFile($z.GetEntry("lib/app/ak820.exe"), $t, $true)
                Set-Entry $z "lib/app/AK820.exe" $t; Remove-Item $t }
            Set-Outer $d $p } }
    "member-mixed" = @{ Expect = "refused at download: lib/app/ak820-agent.exe in the package isn't the manifest's"
        Make = { param($d) $t = New-TemporaryFile
            $zo = [IO.Compression.ZipFile]::OpenRead((Join-Path $d $older.FileName))
            try { [IO.Compression.ZipFileExtensions]::ExtractToFile($zo.GetEntry("lib/app/ak820-agent.exe"), $t, $true) } finally { $zo.Dispose() }
            $p = Edit-Package $d { param($z) Set-Entry $z "lib/app/ak820-agent.exe" $t }
            Remove-Item $t; Set-Outer $d $p } }
    "exe-unsigned" = @{ Expect = "refused at download: "; Also = "ak820-agent.exe isn't signed"
        Make = { param($d) $p = Edit-Package $d { param($z) Set-Entry $z "lib/app/ak820-agent.exe" $Unsigned }; Set-ManifestFrom $d $p } }
    "exe-other-signer" = @{ Expect = "refused at download: "; Also = "ak820-agent.exe is signed by `"Johannes Schindelin`", not `"FullSpec Systems`""
        Make = { param($d) $p = Edit-Package $d { param($z) Set-Entry $z "lib/app/ak820-agent.exe" $Foreign }; Set-ManifestFrom $d $p } }
}

# ── Run ────────────────────────────────────────────────────────────────────
New-Item -ItemType Directory -Force $Work | Out-Null
$results = @()
foreach ($name in $cases.Keys) {
    $c = $cases[$name]
    $d = New-Case $name
    & $c.Make $d
    $r = Invoke-Probe $d
    $left = @($Traces | Where-Object { Test-Path $_ })
    # the stage and reason at the start (Expect), and a reason after a path where there is one (Also)
    $ok = $(if ($c.Expect -eq "up-to-date") { $r -eq "up-to-date" } else { $r.StartsWith($c.Expect) -and (-not $c.Also -or $r.Contains($c.Also)) }) -and -not $left
    $note = if ($left) { " (left behind: $($left -join ', '))" } else { "" }
    $left | ForEach-Object { Remove-Item -Recurse -Force $_ }
    $results += [pscustomobject]@{ Case = $name; Pass = $ok; Expect = $c.Expect; Outcome = $r + $note }
    Write-Host ("{0,-18} {1}  {2}{3}" -f $name, $(if ($ok) { "as intended" } else { "FAILED" }), $r, $note)
}
# the control last: the untouched feed accepted, then its traces removed (none existed before)
$d = New-Case "control"
$r = Invoke-Probe $d
$ok = $r -like "accepted $($newest.Version) *"
$results += [pscustomobject]@{ Case = "control"; Pass = $ok; Expect = "accepted"; Outcome = $r }
Write-Host ("{0,-18} {1}  {2}" -f "control", $(if ($ok) { "accepted" } else { "FAILED" }), $r)
@($Traces | Where-Object { Test-Path $_ }) | ForEach-Object { Remove-Item -Recurse -Force $_ }
$results | ConvertTo-Json | Set-Content (Join-Path $Work "results.json")
$failed = @($results | Where-Object { -not $_.Pass })
if ($failed) { Write-Host "FAILED: $($failed.Case -join ', ')"; exit 1 }
Write-Host "all $($results.Count) cases as expected"

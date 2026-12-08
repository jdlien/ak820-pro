<#
.SYNOPSIS
  AK820 Agent for Windows: build, sign, pack, the signed update manifest, and the upload
  (plans/WINDOWS-INSTALLER-PLAN.md, "The release"). After Blaze Viewer's script.

.DESCRIPTION
  -Dev           an unsigned package for testing on this PC, in ak820-agent\windows-app\dist\dev\.
                 Its manifest is signed by a local development key (made on first use, never
                 committed), which only a -Dev build of the app trusts; such a build also reads
                 AK820_UPDATE_FEED (a local folder) for testing an update offline. Never uploads.
  (no switch)    a release, from a checkout at the tag: every executable and Setup.exe signed by
                 Azure Trusted Signing, the manifest signed by JD's update key, the feed's
                 published manifest extended (never replaced), and with -Upload, published to
                 https://downloads.jdlien.com/ak820-agent/win/ over SFTP and fetched back.
  -NewUpdateKey  JD's step, once: makes the Ed25519 update key. The private half goes into
                 .env.release (and from there into JD's password manager); the public half into
                 ak820-agent\packaging\windows\update-keys.txt, to commit. Refuses if a key exists.

  Credentials come from .env.release at the repository's root (KEY=VALUE, gitignored, checked
  with `git check-ignore` before it is read), into this process's environment only:
  AZURE_TENANT_ID / AZURE_CLIENT_ID / AZURE_CLIENT_SECRET (or `az login`) for signing, and
  AK820_UPDATE_KEY for the manifest. Nothing secret is ever put on a command line or printed.

.EXAMPLE
  pwsh scripts\release-windows.ps1 -Dev
  pwsh scripts\release-windows.ps1 -Dev -DevVersion 0.5.1-dev.2
  pwsh scripts\release-windows.ps1 -Upload
#>
param(
    [switch]$Dev,
    [string]$DevVersion,
    # -Dev -Sign: sign the test package with Azure Trusted Signing (the credentials in .env.release)
    # and run the signing inventory, still with the local test key; it proves signing before a release.
    [switch]$Sign,
    [switch]$NewUpdateKey,
    [switch]$Upload,
    [string]$Endpoint = "https://wus.codesigning.azure.net/",
    [string]$AccountName = "jdlien-signing",
    [string]$ProfileName = "jdlien-public-trust",
    [string]$ReleaseKey = (Join-Path $HOME ".ssh\ak820_release_ed25519")
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Agent = Join-Path $Root "ak820-agent"
$AppDir = Join-Path $Agent "windows-app"
$KeysFile = Join-Path $Agent "packaging\windows\update-keys.txt"
$Icon = Join-Path $Agent "packaging\windows\AK820Agent.ico"
$FeedUrl = "https://downloads.jdlien.com/ak820-agent/win/"
$Signer = "CN=FullSpec Systems"
$PackId = "AK820Agent"

function Step($m) { Write-Host "==> $m" -ForegroundColor Cyan }
function Note($m) { Write-Host "    $m" }
function Invoke-Checked {
    param([string]$What, [scriptblock]$Run)
    & $Run
    if ($LASTEXITCODE -ne 0) { throw "$What failed (exit $LASTEXITCODE)" }
}

# .env.release as data, into this process only.
function Read-EnvRelease {
    $f = Join-Path $Root ".env.release"
    if (-not (Test-Path $f)) { return $false }
    & git -C $Root check-ignore -q -- ".env.release"
    if ($LASTEXITCODE -ne 0) { throw ".env.release isn't ignored by git; add it to .gitignore before putting secrets in it" }
    foreach ($line in Get-Content $f) {
        if ($line -match '^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)=(.*)$') {
            Set-Item -Path "env:$($Matches[1])" -Value $Matches[2].Trim().Trim('"')
        }
    }
    return $true
}

function Build-Tool {
    Push-Location $AppDir
    try { Invoke-Checked "building the release tool" { cargo build --release --locked --bin ak820-release-tool } }
    finally { Pop-Location }
    return (Join-Path $AppDir "target\release\ak820-release-tool.exe")
}

# ── -NewUpdateKey ───────────────────────────────────────────────────────────
if ($NewUpdateKey) {
    $envFile = Join-Path $Root ".env.release"
    if (Test-Path $envFile) {
        if ((Get-Content $envFile) -match '^\s*AK820_UPDATE_KEY=') { throw ".env.release already holds AK820_UPDATE_KEY: an update key is made once" }
    }
    $tool = Build-Tool
    $out = & $tool keygen
    if ($LASTEXITCODE -ne 0) { throw "keygen failed" }
    $priv = ($out | Where-Object { $_ -like "AK820_UPDATE_KEY=*" })
    $pub = ($out | Where-Object { $_ -like "public *" }) -replace '^public ', ''
    if (-not $priv -or -not $pub) { throw "keygen printed no key" }
    if (-not (Test-Path $envFile)) { New-Item -ItemType File $envFile | Out-Null }
    & git -C $Root check-ignore -q -- ".env.release"
    if ($LASTEXITCODE -ne 0) { throw ".env.release isn't ignored by git: not writing a key into it" }
    Add-Content -Path $envFile -Value $priv
    Add-Content -Path $KeysFile -Value $pub
    Step "a new update key"
    Note "the private half is in .env.release (AK820_UPDATE_KEY): copy it into your password manager now"
    Note "the public half is in $KeysFile, to commit: $pub"
    exit 0
}

# ── 0. Mode, credentials, the key ──────────────────────────────────────────
$Mode = if ($Dev) { "dev" } else { "release" }
if ($Dev -and $Upload) { throw "-Dev never uploads" }
$Dist = Join-Path $AppDir "dist\$Mode"
$Stage = Join-Path $Dist "stage"
$Out = Join-Path $Dist "feed"
New-Item -ItemType Directory -Force $Dist, $Out | Out-Null
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Stage | Out-Null
$tool = Build-Tool

if ($Dev) {
    if ($Sign -and -not (Read-EnvRelease)) { throw "-Sign needs the Azure values in .env.release" }
    # A local key, for this PC's tests only (after .env.release, which it overrides).
    $devKey = Join-Path (Join-Path $AppDir "dist") "dev-update-key.env"
    if (-not (Test-Path $devKey)) {
        $k = & $tool keygen
        if ($LASTEXITCODE -ne 0) { throw "keygen failed" }
        ($k | Where-Object { $_ -like "AK820_UPDATE_KEY=*" }) | Set-Content $devKey -Encoding ascii
    }
    $env:AK820_UPDATE_KEY = ((Get-Content $devKey) -replace '^AK820_UPDATE_KEY=', '').Trim()
    $env:AK820_UPDATE_TEST_KEY = (& $tool public).Trim()
    $TrustedKey = $env:AK820_UPDATE_TEST_KEY
} else {
    Remove-Item env:AK820_UPDATE_TEST_KEY -ErrorAction SilentlyContinue
    if (-not (Read-EnvRelease)) { throw "no .env.release: a release needs the signing credentials and the update key" }
    if ([string]::IsNullOrEmpty($env:AK820_UPDATE_KEY)) { throw "AK820_UPDATE_KEY isn't in .env.release (scripts\release-windows.ps1 -NewUpdateKey, once)" }
    $pub = (& $tool public).Trim()
    if (-not ((Get-Content $KeysFile) -contains $pub)) { throw "the key in .env.release isn't one update-keys.txt trusts" }
    $TrustedKey = $null
}

# ── 1. Provenance (a release) and the version ──────────────────────────────
$agentVersion = ((cargo metadata --no-deps --format-version 1 --manifest-path (Join-Path $Agent "Cargo.toml") | ConvertFrom-Json).packages | Where-Object name -eq "ak820-agent").version
$appVersion = ((cargo metadata --no-deps --format-version 1 --manifest-path (Join-Path $AppDir "Cargo.toml") | ConvertFrom-Json).packages | Where-Object name -eq "ak820-agent-app").version
if ($agentVersion -ne $appVersion) { throw "the agent ($agentVersion) and the app ($appVersion) disagree on the version" }
if ($Dev) {
    $Version = if ($DevVersion) { $DevVersion } else { "$appVersion-dev.$(Get-Date -Format yyyyMMddHHmm)" }
} else {
    $Version = $appVersion
    $dirty = git -C $Root status --porcelain
    if ($dirty) { throw "the tree isn't clean:`n$dirty" }
    $tag = git -C $Root describe --exact-match --tags HEAD 2>$null
    if ($LASTEXITCODE -ne 0 -or $tag -ne "v$Version") { throw "HEAD isn't the tag v$Version (it is: $tag)" }
    foreach ($inputs in "ak820-agent", "scripts", ".github", "site", "deps.lock") {
        $u = git -C $Root ls-files --others --exclude-standard -- $inputs
        if ($u) { throw "untracked files in the release's inputs:`n$u" }
    }
}
Step "AK820 Agent $Version ($Mode)"

# ── 2. Test and build ──────────────────────────────────────────────────────
$env:AK820_REQUIRE_RESOURCES = "1"
Push-Location $Agent
try {
    Invoke-Checked "the agent's tests" { cargo test --locked --quiet }
    Invoke-Checked "building the agent" { cargo build --release --locked }
} finally { Pop-Location }
Push-Location $AppDir
try {
    Invoke-Checked "the app's tests" { cargo test --locked --quiet }
    Invoke-Checked "building the app" { cargo build --release --locked --bin ak820-agent-app }
} finally { Pop-Location }
if (-not $Dev) {
    Push-Location $Agent; $s = git status --porcelain -- Cargo.lock; Pop-Location
    if ($s) { throw "Cargo.lock changed during the build" }
}

# ── 3. The three executables: x64, their subsystem, no VC++ runtime ────────
function Test-Pe([string]$path, [int]$subsystem) {
    $b = [IO.File]::ReadAllBytes($path)
    $pe = [BitConverter]::ToInt32($b, 0x3C)
    if ([BitConverter]::ToUInt16($b, $pe + 4) -ne 0x8664) { throw "$path isn't x64" }
    $sub = [BitConverter]::ToUInt16($b, $pe + 24 + 68)
    if ($sub -ne $subsystem) { throw "$path's subsystem is $sub, not $subsystem" }
    $text = [Text.Encoding]::ASCII.GetString($b)
    if ($text -match 'VCRUNTIME1|MSVCP1|ucrtbased') { throw "$path imports the VC++ runtime" }
}
$exes = @(
    @{ Src = Join-Path $Agent "target\release\ak820-agent.exe"; Name = "ak820-agent.exe"; Sub = 2 },
    @{ Src = Join-Path $Agent "target\release\ak820.exe"; Name = "ak820.exe"; Sub = 3 },
    @{ Src = Join-Path $AppDir "target\release\ak820-agent-app.exe"; Name = "AK820 Agent.exe"; Sub = 2 }
)
foreach ($e in $exes) {
    Test-Pe $e.Src $e.Sub
    Copy-Item $e.Src (Join-Path $Stage $e.Name)
}
Note "staged: $(( $exes | ForEach-Object { $_.Name }) -join ', ')"

# ── 4. Signing and vpk ─────────────────────────────────────────────────────
$SignArgs = @()
if (-not $Dev -or $Sign) {
    $haveEnv = -not [string]::IsNullOrEmpty($env:AZURE_CLIENT_SECRET)
    $haveAz = $false
    if (-not $haveEnv -and (Get-Command az -ErrorAction SilentlyContinue)) { az account show *> $null; $haveAz = ($LASTEXITCODE -eq 0) }
    if (-not ($haveEnv -or $haveAz)) { throw "a release must be signed: no AZURE_CLIENT_SECRET in .env.release and no az login" }
    $meta = Join-Path $env:TEMP "ak820-trusted-signing.json"
    @{ Endpoint = $Endpoint; CodeSigningAccountName = $AccountName; CertificateProfileName = $ProfileName } | ConvertTo-Json | Set-Content $meta -Encoding ascii
    $SignArgs = @("--azureTrustedSignFile", $meta)
}
$packArgs = @(
    "pack",
    "--packId", $PackId,
    "--packVersion", $Version,
    "--packDir", $Stage,
    "--mainExe", "AK820 Agent.exe",
    "--packTitle", "AK820 Agent",
    "--packAuthors", "JD Lien",
    "--icon", $Icon,
    "--delta", "None",
    "--shortcuts", "StartMenuRoot",
    "--channel", "win",
    "--outputDir", $Out
) + $SignArgs
Step "vpk pack"
Invoke-Checked "vpk pack" { vpk @packArgs }
$Package = Join-Path $Out "$PackId-$Version-full.nupkg"
$Setup = Join-Path $Out "$PackId-win-Setup.exe"
foreach ($f in $Package, $Setup, (Join-Path $Out "releases.win.json")) { if (-not (Test-Path $f)) { throw "vpk made no $f" } }

# ── 5. The signing inventory (a release, or -Dev -Sign) ───────────────────────
if (-not $Dev -or $Sign) {
    $scratch = Join-Path $Dist "inventory"
    Remove-Item -Recurse -Force $scratch -ErrorAction SilentlyContinue
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($Package, $scratch)
    $signed = @(Get-Item $Setup) + @(Get-ChildItem $scratch -Recurse -Include *.exe, *.dll)
    foreach ($f in $signed) {
        $s = Get-AuthenticodeSignature $f.FullName
        if ($s.Status -ne "Valid") { throw "$($f.Name): signature $($s.Status)" }
        if ($s.SignerCertificate.Subject -notlike "$Signer*") { throw "$($f.Name): signed by $($s.SignerCertificate.Subject)" }
        if (-not $s.TimeStamperCertificate) { throw "$($f.Name): no timestamp" }
    }
    Note "every executable signed by $Signer, timestamped ($($signed.Count))"
    Remove-Item -Recurse -Force $scratch
}

# ── 6. The signed update manifest, cumulative ──────────────────────────────
$Manifest = Join-Path $Out "releases.win.manifest.json"
$Sig = Join-Path $Out "releases.win.manifest.sig"
$Previous = Join-Path $Dist "previous.manifest.json"
Remove-Item $Previous -ErrorAction SilentlyContinue
if ($Dev) {
    # vpk clears releases.win.* out of its output folder, so the dev feed's running manifest
    # lives beside it, as the published one does on the server.
    $kept = Join-Path $Dist "published.manifest.json"
    $keptSig = Join-Path $Dist "published.manifest.sig"
    if (Test-Path $kept) {
        Invoke-Checked "verifying the previous dev manifest" { & $tool verify $kept $keptSig $TrustedKey }
        Copy-Item $kept $Previous
    }
} else {
    # The published one, verified: a confirmed absence (404) is the first release; anything
    # else that fails stops here.
    $prevSig = Join-Path $Dist "previous.manifest.sig"
    try {
        Invoke-WebRequest "$FeedUrl$(Split-Path -Leaf $Manifest)" -OutFile $Previous -MaximumRedirection 0 -UseBasicParsing | Out-Null
        Invoke-WebRequest "$FeedUrl$(Split-Path -Leaf $Sig)" -OutFile $prevSig -MaximumRedirection 0 -UseBasicParsing | Out-Null
        Invoke-Checked "verifying the published manifest" { & $tool verify $Previous $prevSig }
    } catch [Microsoft.PowerShell.Commands.HttpResponseException] {
        if ($_.Exception.Response.StatusCode.value__ -ne 404) { throw }
        Note "no published manifest yet: this is the first release"
        Remove-Item $Previous -ErrorAction SilentlyContinue
    }
}
$manifestArgs = @("manifest", $Manifest)
if (Test-Path $Previous) { $manifestArgs += $Previous }
$manifestArgs += $Package
Invoke-Checked "the manifest" { & $tool @manifestArgs }
Invoke-Checked "signing the manifest" { & $tool sign $Manifest $Sig }
if ($Dev) {
    Invoke-Checked "verifying the manifest" { & $tool verify $Manifest $Sig $TrustedKey }
    Copy-Item $Manifest $kept -Force
    Copy-Item $Sig $keptSig -Force
} else { Invoke-Checked "verifying the manifest" { & $tool verify $Manifest $Sig } }

# ── 7. Sums ────────────────────────────────────────────────────────────────
$Sums = Join-Path $Out "sha256sums-windows-installer.txt"
$published = @($Package, $Setup, $Manifest, $Sig, (Join-Path $Out "releases.win.json"))
($published | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), (Split-Path -Leaf $_) }) | Set-Content $Sums -Encoding ascii
Step "packed"
Note "installer: $Setup"
Note "feed:      $Out"
if ($Dev) {
    Note "$(if ($Sign) { "signed" } else { "unsigned" }). To test an update offline, install this, pack a newer -DevVersion, then start the"
    Note "installed app with AK820_UPDATE_FEED=$Out"
}

# ── 8. Upload (a release, -Upload) ─────────────────────────────────────────
if (-not $Upload) { exit 0 }
if (-not (Test-Path $ReleaseKey)) { throw "no release key at $ReleaseKey" }
# A published package is never replaced with other bytes: absent (404) uploads, the same bytes
# skip, anything else stops.
function Get-Published([string]$name) {
    try {
        $r = Invoke-WebRequest "$FeedUrl$name" -MaximumRedirection 0 -UseBasicParsing
        $tmp = New-TemporaryFile; [IO.File]::WriteAllBytes($tmp, $r.Content)
        $h = (Get-FileHash $tmp -Algorithm SHA256).Hash; Remove-Item $tmp; return $h
    } catch [Microsoft.PowerShell.Commands.HttpResponseException] {
        if ($_.Exception.Response.StatusCode.value__ -eq 404) { return $null }
        throw
    }
}
$batch = New-Object System.Collections.Generic.List[string]
$pkgName = Split-Path -Leaf $Package
$have = Get-Published $pkgName
if ($null -eq $have) { $batch.Add("put `"$Package`" `"$pkgName`"") }
elseif ($have -ne (Get-FileHash $Package -Algorithm SHA256).Hash) { throw "$pkgName is published with other bytes: never replaced" }
else { Note "$pkgName is already published, the same bytes" }
$batch.Add("put `"$Setup`" `"$(Split-Path -Leaf $Setup)`"")
foreach ($f in $Manifest, $Sig, (Join-Path $Out "releases.win.json")) {
    $n = Split-Path -Leaf $f
    $batch.Add("put `"$f`" `"$n.uploading`"")
    $batch.Add("rename `"$n.uploading`" `"$n`"")
}
$batchFile = Join-Path $Dist "upload.sftp"
$batch | Set-Content $batchFile -Encoding ascii
Step "uploading"
Invoke-Checked "sftp" { sftp -F none -i $ReleaseKey -o IdentitiesOnly=yes -o User=ak820-release -b $batchFile jdlien.com:/win/ }

# ── 9. Fetched back ────────────────────────────────────────────────────────
foreach ($f in $published) {
    $n = Split-Path -Leaf $f
    $h = Get-Published $n
    if ($h -ne (Get-FileHash $f -Algorithm SHA256).Hash) { throw "$n as served isn't what was uploaded" }
}
Step "published: $FeedUrl"

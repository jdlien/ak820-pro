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
    # A release with no manifest published yet: the one time a new history may start.
    [switch]$FirstRelease,
    # Upload the set an interrupted -Upload run prepared (dist\release\feed), without building or
    # packing again: vpk's output isn't byte-for-byte repeatable, and a published package is
    # never replaced.
    [switch]$Resume,
    [string]$Endpoint = "https://wus.codesigning.azure.net/",
    [string]$AccountName = "jdlien-signing",
    [string]$ProfileName = "jdlien-public-trust",
    [string]$ReleaseKey = (Join-Path $HOME ".ssh\ak820_release_ed25519"),
    # MSYS2, for the flasher's MinGW build (its MINGW64 environment, with mingw-w64-x86_64-hidapi)
    [string]$Msys = "C:\msys64"
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Agent = Join-Path $Root "ak820-agent"
$AppDir = Join-Path $Agent "windows-app"
$KeysFile = Join-Path $Agent "packaging\windows\update-keys.txt"
$Icon = Join-Path $Agent "packaging\windows\AK820Agent.ico"
$FeedUrl = "https://downloads.jdlien.com/ak820-agent/win/"
$SignerName = "FullSpec Systems"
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

# One run of this script at a time on this PC, in every mode (-NewUpdateKey and -Dev too), from
# before anything shared is touched (the staging folder, the helper, target\release) through the
# last rename (codex, the code's verify, 6, and its second and third verifies, 6): a dev build
# between a release's build and its staging would put an executable trusting the development
# key into the release. Held until this process exits; run the script as its own process
# (pwsh scripts\release-windows.ps1), never dot-sourced into a session that outlives it.
$Publisher = [Threading.Mutex]::new($false, 'Global\ak820pro-publisher')
try { $held = $Publisher.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held = $true }
if (-not $held) { throw "another run of release-windows.ps1 is going on this PC" }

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
# The mode decides the environment before anything is built: a release never
# carries a development key (codex, the code's review, 12).
if (-not $Dev) { Remove-Item env:AK820_UPDATE_TEST_KEY -ErrorAction SilentlyContinue }
if ($Dev -and $Resume) { throw "-Resume is for a release's upload" }
$tool = Build-Tool
# A file of the feed fetched raw to a path, or $null for a confirmed absence (404); any other
# failure, a redirect included, throws.
function Get-Remote([string]$name, [string]$dest) {
    try {
        Invoke-WebRequest "$FeedUrl$name" -OutFile $dest -MaximumRedirection 0 -UseBasicParsing | Out-Null
        return $dest
    } catch [Microsoft.PowerShell.Commands.HttpResponseException] {
        if ($_.Exception.Response.StatusCode.value__ -eq 404) { return $null }
        throw
    }
}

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
    $env:AK820_UPDATE_TEST_KEY = (& $tool public | Select-Object -First 1).Trim()
    if ($LASTEXITCODE -ne 0) { throw "the dev key's public half" }
    $TrustedKey = $env:AK820_UPDATE_TEST_KEY
} else {
    if (-not (Read-EnvRelease)) { throw "no .env.release: a release needs the signing credentials and the update key" }
    # After the last import of the environment, before the app's build: a release never carries
    # the development key, from wherever it came, not even empty: option_env! is Some("") for an
    # empty value, which would turn on the probe and the folder feed (codex, the code's fourth and
    # fifth verifies). Present at all is refused.
    foreach ($v in "AK820_UPDATE_TEST_KEY", "AK820_UPDATE_FEED") {
        if (Test-Path "env:$v") { throw "$v is present after reading .env.release (even empty, a release build must not see it)" }
    }
    if ([string]::IsNullOrEmpty($env:AK820_UPDATE_KEY)) { throw "AK820_UPDATE_KEY isn't in .env.release (scripts\release-windows.ps1 -NewUpdateKey, once)" }
    $pubs = @(& $tool public)
    if ($LASTEXITCODE -ne 0 -or $pubs.Count -eq 0) { throw "AK820_UPDATE_KEY in .env.release doesn't read" }
    foreach ($p in $pubs) {
        if (-not ((Get-Content $KeysFile) -contains $p.Trim())) { throw "a key in .env.release isn't one update-keys.txt trusts" }
    }
    $TrustedKey = $null
}

# ── 1. Provenance (a release) and the version ──────────────────────────────
function Get-CrateVersion([string]$manifest, [string]$name) {
    $json = cargo metadata --no-deps --format-version 1 --locked --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed for $manifest" }
    $v = (($json | ConvertFrom-Json).packages | Where-Object name -eq $name).version
    if (-not $v) { throw "no version for $name" }
    return $v
}
$agentVersion = Get-CrateVersion (Join-Path $Agent "Cargo.toml") "ak820-agent"
$appVersion = Get-CrateVersion (Join-Path $AppDir "Cargo.toml") "ak820-agent-app"
if ($agentVersion -ne $appVersion) { throw "the agent ($agentVersion) and the app ($appVersion) disagree on the version" }
if ($Dev) {
    $Version = if ($DevVersion) { $DevVersion } else { "$appVersion-dev.$(Get-Date -Format yyyyMMddHHmm)" }
} else {
    $Version = $appVersion
    $dirty = git -C $Root status --porcelain
    if ($LASTEXITCODE -ne 0) { throw "git status failed" }
    if ($dirty) { throw "the tree isn't clean:`n$dirty" }
    $tag = git -C $Root describe --exact-match --tags HEAD 2>$null
    if ($LASTEXITCODE -ne 0 -or $tag -ne "v$Version") { throw "HEAD isn't the tag v$Version (it is: $tag)" }
    foreach ($inputs in "ak820-agent", "scripts", ".github", "site", "deps.lock") {
        $u = git -C $Root ls-files --others --exclude-standard -- $inputs
        if ($LASTEXITCODE -ne 0) { throw "git ls-files failed" }
        if ($u) { throw "untracked files in the release's inputs:`n$u" }
    }
}
Step "AK820 Agent $Version ($Mode)"

$Package = Join-Path $Out "$PackId-$Version-full.nupkg"
$Setup = Join-Path $Out "$PackId-win-Setup.exe"
$Manifest = Join-Path $Out "releases.win.manifest.json"
$Sig = Join-Path $Out "releases.win.manifest.sig"
$Index = Join-Path $Out "releases.win.json"
$Sums = Join-Path $Out "sha256sums-windows-installer.txt"
$Base = Join-Path $Out "base.manifest.sha256"
if ($Resume) {
    # The set an interrupted run prepared, checked as it was then, and against the feed as it
    # is now (codex, the code's second verify, 5): every file there; the manifest signed by the
    # committed keys, listing this package by its bytes; the index listing it; the sums naming
    # exactly the five files and matching them; and the published manifest still the one this
    # set extended (or already this set's own), never a later history it would overwrite.
    foreach ($f in $Package, $Setup, $Manifest, $Sig, $Index, $Sums, $Base) { if (-not (Test-Path $f)) { throw "-Resume: no prepared $f" } }
    Invoke-Checked "verifying the prepared manifest" { & $tool verify $Manifest $Sig }
    $pkgName = Split-Path -Leaf $Package
    $pkgHash = (Get-FileHash $Package -Algorithm SHA256).Hash
    $m = Get-Content $Manifest -Raw | ConvertFrom-Json
    $entry = @($m.packages | Where-Object { $_.fileName -eq $pkgName -and $_.version -eq $Version })
    if ($entry.Count -ne 1 -or $entry[0].sha256 -ne $pkgHash -or $entry[0].size -ne (Get-Item $Package).Length) {
        throw "-Resume: the prepared manifest doesn't list $pkgName as these bytes"
    }
    $ix = Get-Content $Index -Raw | ConvertFrom-Json
    if (@($ix.Assets | Where-Object { $_.FileName -eq $pkgName -and $_.Version -eq $Version -and $_.SHA256 -eq $pkgHash }).Count -ne 1) {
        throw "-Resume: the prepared index doesn't list $pkgName as these bytes"
    }
    $want = @($Package, $Setup, $Manifest, $Sig, $Index | ForEach-Object { Split-Path -Leaf $_ }) | Sort-Object
    $lines = @(Get-Content $Sums | Where-Object { $_ })
    $named = @($lines | ForEach-Object { ($_ -split '\s+', 2)[1] }) | Sort-Object
    if (($named -join '|') -cne ($want -join '|')) { throw "-Resume: the sums don't name exactly the prepared files" }
    foreach ($line in $lines) {
        $hash, $name = $line -split '\s+', 2
        if ((Get-FileHash (Join-Path $Out $name) -Algorithm SHA256).Hash.ToLower() -ne $hash) { throw "-Resume: $name isn't what was prepared" }
    }
    $base = (Get-Content $Base -Raw).Trim()
    $now = Join-Path $Dist "current.manifest.json"
    $nowSig = Join-Path $Dist "current.manifest.sig"
    Remove-Item $now, $nowSig -ErrorAction SilentlyContinue
    if (Get-Remote (Split-Path -Leaf $Manifest) $now) {
        $nowHash = (Get-FileHash $now -Algorithm SHA256).Hash
        if ($nowHash -eq (Get-FileHash $Manifest -Algorithm SHA256).Hash) {
            Note "the published manifest is already this set's"
        } elseif ($nowHash -eq $base) {
            if (-not (Get-Remote (Split-Path -Leaf $Sig) $nowSig)) { throw "-Resume: the published manifest has no signature: stopping" }
            Invoke-Checked "verifying the published manifest" { & $tool verify $now $nowSig }
        } else {
            throw "-Resume: the published manifest is neither the one this set extended nor this set's own: another release came first. Build again"
        }
    } elseif ($base -ne "none") {
        throw "-Resume: no manifest is published, but this set extended one"
    }
    $published = @($Package, $Setup, $Manifest, $Sig, $Index, $Sums)
    Step "resuming the upload of $Version"
} else {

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
    $s = git -C $Root status --porcelain -- "ak820-agent/Cargo.lock" "ak820-agent/windows-app/Cargo.lock"
    if ($LASTEXITCODE -ne 0) { throw "git status failed" }
    if ($s) { throw "a Cargo.lock changed during the build:`n$s" }
}

# ── 3. The executables: x64, their subsystem, no VC++ runtime ──────────────
function Test-Pe([string]$path, [int]$subsystem) {
    $b = [IO.File]::ReadAllBytes($path)
    $pe = [BitConverter]::ToInt32($b, 0x3C)
    if ([BitConverter]::ToUInt16($b, $pe + 4) -ne 0x8664) { throw "$path isn't x64" }
    $sub = [BitConverter]::ToUInt16($b, $pe + 24 + 68)
    if ($sub -ne $subsystem) { throw "$path's subsystem is $sub, not $subsystem" }
    $text = [Text.Encoding]::ASCII.GetString($b)
    if ($text -match 'VCRUNTIME1|MSVCP1|ucrtbased') { throw "$path imports the VC++ runtime" }
}
# The flasher for firmware updates (plans/FIRMWARE-UPDATE-PLAN.md, F4): our fork of
# SonixFlasherC at deps.lock's pin (a -Dev build may use another commit, and says so), built
# static in MSYS2's MINGW64 environment, its version the one the agent drives (FLASHER_VERSION
# in windows\fw_hw.rs). GPLv3: its licence and hidapi's go into the package beside it.
function Build-Flasher {
    $fork = Join-Path $Root "SonixFlasherC"
    if (-not (Test-Path (Join-Path $fork "sonixflasher.c"))) { throw "no SonixFlasherC clone at $fork (run setup.sh)" }
    $pinLine = Get-Content (Join-Path $Root "deps.lock") | Where-Object { $_ -match '^SonixFlasherC\s' }
    $pin = ($pinLine -split '\s+')[3]
    $head = (git -C $fork rev-parse HEAD)
    if ($LASTEXITCODE -ne 0) { throw "git rev-parse in $fork failed" }
    $dirty = git -C $fork status --porcelain --untracked-files=no
    if ($LASTEXITCODE -ne 0) { throw "git status in $fork failed" }
    if ($dirty) { throw "SonixFlasherC has local changes:`n$dirty" }
    if ($head.Trim() -ne $pin) {
        if (-not $Dev) { throw "SonixFlasherC is at $head, not deps.lock's pin $pin" }
        Note "SonixFlasherC at $($head.Trim()), not deps.lock's pin $pin (a -Dev build only)"
    }
    $want = [regex]::Match((Get-Content (Join-Path $Agent "src\platform\windows\fw_hw.rs") -Raw), 'pub const FLASHER_VERSION: &str = "([^"]+)"').Groups[1].Value
    if (-not $want) { throw "no FLASHER_VERSION in src\platform\windows\fw_hw.rs" }
    $bash = Join-Path $Msys "usr\bin\bash.exe"
    if (-not (Test-Path $bash)) { throw "no MSYS2 at $Msys (-Msys)" }
    # Built from the commit itself, exported clean, with the Makefile named: nothing untracked in
    # the clone (an old GNUmakefile, a stray object) can reach the binary (codex, F4's first round).
    $commit = $head.Trim()
    # A fresh folder each run, never one a run before left (a locked leftover object could survive
    # a cleanup that failed quietly: codex, F4's second round).
    $build = Join-Path ([IO.Path]::GetTempPath()) "ak820-flasher-$commit-$([Guid]::NewGuid().ToString('N'))"
    $zip = "$build.zip"
    if ((Test-Path $build) -or (Test-Path $zip)) { throw "$build is already there" }
    git -C $fork archive --format=zip -o $zip $commit
    if ($LASTEXITCODE -ne 0) { throw "git archive of $commit failed" }
    Expand-Archive $zip $build
    Remove-Item $zip
    $unix = "/" + $build.Substring(0, 1).ToLower() + $build.Substring(2).Replace('\', '/')
    $was = $env:MSYSTEM
    $env:MSYSTEM = "MINGW64"
    try {
        # mingw64 first on PATH (CLAUDE.md: the xpack toolchain's DLLs make its gcc fail silently)
        # its output to the console, never into this function's return value
        & $bash -lc "export PATH=/mingw64/bin:`$PATH; cd '$unix' && OS=Windows_NT make -f Makefile" | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "building the flasher failed" }
        $hidapi = (& $bash -lc "pacman -Q mingw-w64-x86_64-hidapi" | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or -not $hidapi) { throw "pacman doesn't name the hidapi the flasher links" }
    } finally { $env:MSYSTEM = $was }
    $exe = Join-Path $build "sonixflasher.exe"
    # Exactly the banner and exit status the agent checks (fw_hw.rs is_our_fork): .12 exits 1, as its usage does.
    $said = (& $exe --version 2>&1 | Out-String).Trim()
    $status = $LASTEXITCODE
    if ($said -cne "sonixflasher $want (hidapi)" -or $status -ne 1) { throw "the flasher says '$said' (exit $status), not 'sonixflasher $want (hidapi)' (exit 1)" }
    Note "flasher: $said, from $commit; $hidapi"
    # Where its source is: the GPL's offer, beside its licence and hidapi's.
    $source = @(
        "sonixflasher.exe is our fork of SonixFlasherC, licensed under the GNU GPL version 3 (sonixflasher-LICENSE.txt)."
        ""
        "Its source is at https://github.com/jdlien/SonixFlasherC, commit $commit (branch ak820pro)."
        "It was built from that commit in MSYS2's MINGW64 environment with: OS=Windows_NT make -f Makefile"
        "It is linked statically with hidapi from MSYS2's package $hidapi"
        "(source: https://github.com/libusb/hidapi; its BSD licence is hidapi-LICENSE.txt)."
    ) -join "`r`n"
    Set-Content -Path (Join-Path $Stage "sonixflasher-SOURCE.txt") -Value $source -Encoding utf8NoBOM
    return $exe
}
$flasher = Build-Flasher
$exes = @(
    @{ Src = Join-Path $Agent "target\release\ak820-agent.exe"; Name = "ak820-agent.exe"; Sub = 2 },
    @{ Src = Join-Path $Agent "target\release\ak820.exe"; Name = "ak820.exe"; Sub = 3 },
    @{ Src = Join-Path $AppDir "target\release\ak820-agent-app.exe"; Name = "AK820 Agent.exe"; Sub = 2 },
    @{ Src = $flasher; Name = "sonixflasher.exe"; Sub = 3 }
)
foreach ($e in $exes) {
    Test-Pe $e.Src $e.Sub
    Copy-Item $e.Src (Join-Path $Stage $e.Name)
}
# Package the same focused Lighting and GIF editors opened by the native rows.
$editorDir = Join-Path $Root "desktop"
Push-Location $editorDir
try {
    & npm ci --no-audit --no-fund
    if ($LASTEXITCODE -ne 0) { throw "installing editor dependencies failed (Node 22.12+ required)" }
    & npm run build
    if ($LASTEXITCODE -ne 0) { throw "building the editor failed" }
    $env:AK820_PACKAGE_CLI = Join-Path $Agent "target\release\ak820.exe"
    & node tools/package-editor.cjs win32
    if ($LASTEXITCODE -ne 0) { throw "packaging the editor failed" }
} finally {
    Remove-Item Env:AK820_PACKAGE_CLI -ErrorAction SilentlyContinue
    Pop-Location
}
Copy-Item (Join-Path $editorDir "dist\AK820 Agent Editor-win32-x64") (Join-Path $Stage "editor") -Recurse
Copy-Item (Join-Path $Root "SonixFlasherC\LICENSE") (Join-Path $Stage "sonixflasher-LICENSE.txt")
Copy-Item (Join-Path $Msys "mingw64\share\licenses\hidapi\LICENSE-bsd.txt") (Join-Path $Stage "hidapi-LICENSE.txt")
Note "staged: $(( $exes | ForEach-Object { $_.Name }) -join ', '), the flasher's and hidapi's licences, and where the flasher's source is"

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
# The release's notes, shown in the app's "ready to install" dialog: windows-app\release-notes\
# <version>.md for a release (required), the release's own for a dev build when there is one.
$notesFile = Join-Path $AppDir "release-notes\$appVersion.md"
if (Test-Path $notesFile) {
    $packArgs += @("--releaseNotes", $notesFile)
    Note "release notes: $notesFile"
} elseif (-not $Dev) {
    throw "no release notes at $notesFile"
}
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
        # the same exact identity the app requires (trust.rs's EXPECTED_SIGNER)
        $name = $s.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false)
        if ($name -cne $SignerName) { throw "$($f.Name): signed by $name, not $SignerName" }
        if (-not $s.TimeStamperCertificate) { throw "$($f.Name): no timestamp" }
    }
    Note "every executable signed by $SignerName, timestamped ($($signed.Count))"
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
    # The published one, verified. Only a confirmed absence of the manifest itself, with
    # -FirstRelease said, starts a new history; a manifest without its signature stops here
    # (codex, the code's review, 8).
    $prevSig = Join-Path $Dist "previous.manifest.sig"
    Remove-Item $prevSig -ErrorAction SilentlyContinue
    if (Get-Remote (Split-Path -Leaf $Manifest) $Previous) {
        if (-not (Get-Remote (Split-Path -Leaf $Sig) $prevSig)) { throw "the published manifest has no signature: stopping" }
        Invoke-Checked "verifying the published manifest" { & $tool verify $Previous $prevSig }
        if ($FirstRelease) { throw "-FirstRelease, but a manifest is published" }
    } elseif ($FirstRelease) {
        Note "no published manifest: the first release (-FirstRelease)"
    } else {
        throw "no manifest is published; if this is the first release, say -FirstRelease"
    }
}
$manifestArgs = @("manifest", $Manifest)
if (Test-Path $Previous) { $manifestArgs += $Previous }
# Which history this set extends, for -Resume: the published manifest's hash, or "none".
if (-not $Dev) {
    $(if (Test-Path $Previous) { (Get-FileHash $Previous -Algorithm SHA256).Hash } else { "none" }) | Set-Content $Base -Encoding ascii
}
$manifestArgs += $Package
Invoke-Checked "the manifest" { & $tool @manifestArgs }
# The new signature file carries the published manifest's own lines (see the upload's order).
$carry = @()
if ($Dev) { if (Test-Path $keptSig) { $carry = @($keptSig) } }
elseif (Test-Path $Previous) { $carry = @($prevSig) }
Invoke-Checked "signing the manifest" { & $tool sign $Manifest $Sig @carry }
if ($Dev) {
    Invoke-Checked "verifying the manifest" { & $tool verify $Manifest $Sig $TrustedKey }
    Copy-Item $Manifest $kept -Force
    Copy-Item $Sig $keptSig -Force
} else { Invoke-Checked "verifying the manifest" { & $tool verify $Manifest $Sig } }

# ── 7. Sums ────────────────────────────────────────────────────────────────
$summed = @($Package, $Setup, $Manifest, $Sig, $Index)
# LF line ends, so `sha256sum -c` reads it on a Mac or Linux too (v0.6.0's had CRLF)
$sumLines = $summed | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), (Split-Path -Leaf $_) }
[IO.File]::WriteAllText($Sums, (($sumLines -join "`n") + "`n"), [Text.ASCIIEncoding]::new())
$published = $summed + @($Sums)
Step "packed"
Note "installer: $Setup"
Note "feed:      $Out"
if ($Dev) {
    Note "$(if ($Sign) { "signed" } else { "unsigned" }). To test an update offline, install this, pack a newer -DevVersion, then start the"
    Note "installed app with AK820_UPDATE_FEED=$Out"
}

}   # the build (or -Resume)

# ── 8. Upload (a release, -Upload) ─────────────────────────────────────────
if (-not $Upload) { exit 0 }
if (-not (Test-Path $ReleaseKey)) { throw "no release key at $ReleaseKey" }
# The hash of a published file, fetched raw; $null for a confirmed absence.
function Get-PublishedHash([string]$name) {
    $tmp = Join-Path $Dist "readback.tmp"
    Remove-Item $tmp -ErrorAction SilentlyContinue
    if (-not (Get-Remote $name $tmp)) { return $null }
    $h = (Get-FileHash $tmp -Algorithm SHA256).Hash
    Remove-Item $tmp
    return $h
}
# Windows' own OpenSSH, by its full path: run from Git Bash, `sftp` is MSYS2's, which reads a
# backslash in a batch file's quoted path as an escape and drops it (v0.6.2's first upload
# stopped at its first put, nothing sent). The batch's paths use forward slashes too, which
# either reads the same.
$Sftp = Join-Path $env:SystemRoot "System32\OpenSSH\sftp.exe"
function Invoke-Sftp([string[]]$lines, [string]$what) {
    if (-not (Test-Path $Sftp)) { throw "no Windows OpenSSH sftp at $Sftp" }
    $batchFile = Join-Path $Dist "upload.sftp"
    $lines | Set-Content $batchFile -Encoding ascii
    Invoke-Checked $what { & $Sftp -F none -i $ReleaseKey -o IdentitiesOnly=yes -o User=ak820-release -b $batchFile jdlien.com:/win/ }
}
# A package is immutable: absent, it is published; the same bytes, skipped; other bytes, the
# run stops. Everything goes up under a fixed temporary name first (a cut upload never shows
# partial bytes under a real name, and the next run's put overwrites the leftover: the account
# can't delete), is checked as served, and only then renamed into place (codex, the code's
# review, 10, and its verify, 6). The order of the renames keeps every moment consistent: the
# package, the installer and the sums; then the signature file, which also carries the old
# manifest's lines, so the old manifest still verifies; then the manifest; the index last.
$order = New-Object System.Collections.Generic.List[string]
$pkgName = Split-Path -Leaf $Package
$have = Get-PublishedHash $pkgName
if ($null -eq $have) { $order.Add($Package) }
elseif ($have -ne (Get-FileHash $Package -Algorithm SHA256).Hash) { throw "$pkgName is published with other bytes: never replaced" }
else { Note "$pkgName is already published, the same bytes" }
foreach ($f in $Setup, $Sums, $Sig, $Manifest, $Index) { $order.Add($f) }
Step "uploading"
Invoke-Sftp @($order | ForEach-Object { "put `"$($_ -replace '\\', '/')`" `"$(Split-Path -Leaf $_).uploading`"" }) "sftp (staging)"
foreach ($f in $order) {
    $n = Split-Path -Leaf $f
    if ((Get-PublishedHash "$n.uploading") -ne (Get-FileHash $f -Algorithm SHA256).Hash) { throw "$n.uploading as served isn't what was put: nothing renamed" }
}
Invoke-Sftp @($order | ForEach-Object { $n = Split-Path -Leaf $_; "rename `"$n.uploading`" `"$n`"" }) "sftp (publishing)"

# ── 9. Fetched back ────────────────────────────────────────────────────────
foreach ($f in $published) {
    $n = Split-Path -Leaf $f
    $h = Get-PublishedHash $n
    if ($h -ne (Get-FileHash $f -Algorithm SHA256).Hash) { throw "$n as served isn't what was uploaded" }
}
Step "published: $FeedUrl"

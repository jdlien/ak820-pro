<#
.SYNOPSIS
  W1 (plans/WINDOWS-INSTALLER-PLAN.md): build the stub app at a version, stage it
  as "AK820 Agent.exe" beside the real daemon and CLI, and vpk pack it, unsigned,
  into a local feed. Not the release pipeline.

.EXAMPLE
  pwsh ak820-agent/spikes/w1-velopack/pack.ps1 -Version 0.0.1
  # install: dist\feed\AK820AgentW1-win-Setup.exe --silent
  pwsh ak820-agent/spikes/w1-velopack/pack.ps1 -Version 0.0.2
  # update: & "$env:LOCALAPPDATA\AK820AgentW1\current\AK820 Agent.exe" --check-update <feed>
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
$Here = $PSScriptRoot
$Agent = Resolve-Path (Join-Path $Here '../..')
$Stage = Join-Path $Here 'dist\stage'
$Feed = Join-Path $Here 'dist\feed'

$env:W1_VERSION = $Version
Push-Location $Here
try { cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'stub build failed' } } finally { Pop-Location }
Push-Location $Agent
try { cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'agent build failed' } } finally { Pop-Location }

if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force $Stage, $Feed | Out-Null
Copy-Item (Join-Path $Here 'target\release\w1stub.exe') (Join-Path $Stage 'AK820 Agent.exe')
Copy-Item (Join-Path $Agent 'target\release\ak820-agent.exe'), (Join-Path $Agent 'target\release\ak820.exe') $Stage

vpk pack --packId AK820AgentW1 --packVersion $Version --packDir $Stage --mainExe 'AK820 Agent.exe' `
    --packTitle 'AK820 Agent W1 spike' --packAuthors 'JD Lien' `
    --icon (Join-Path $Agent 'packaging\windows\AK820Agent.ico') --delta None --outputDir $Feed
if ($LASTEXITCODE -ne 0) { throw 'vpk pack failed' }
Get-ChildItem $Feed | Select-Object Name, Length | Format-Table -AutoSize

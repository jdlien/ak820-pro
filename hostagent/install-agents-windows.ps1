<#
.SYNOPSIS
    Install the AK820 Pro host agents as per-user Scheduled Tasks.

.DESCRIPTION
    The Windows counterpart of install-agents.sh (which installs macOS
    LaunchAgents). These are the fallback: since 2026-09-06 the Rust daemon
    (ak820-agent; `ak820 install --clock`, task \ak820pro\AK820Pro-agent) does
    both jobs, and this installer refuses while it owns the clock.

    Two tasks, both running as the logged-in user:

      timekeeper   syncs the board clock; every ~5 min, on wake, and whenever
                   the board re-enumerates. Logs to
                   %LOCALAPPDATA%\ak820pro\ak820pro-timekeeper.log
      nowplaying   pushes the current track to the LCD, read from SMTC
                   (Windows' own media-session API). Logs to
                   %LOCALAPPDATA%\ak820pro\ak820pro-nowplaying.log

    Both run as the INTERACTIVE user, not as SYSTEM, and only while someone is
    logged on. That is a requirement, not a convenience: SMTC sessions belong to
    a user session, so a SYSTEM task would see no media at all.

    They launch via pythonw.exe so no console window flashes on every logon;
    that also means stdout goes nowhere, which is why both agents take a
    --log/-log path.

    Runs as a normal user -- no elevation. Tasks live under \ak820pro\.

.PARAMETER Status
    Show whether each task is registered, its state, and the last run result.

.PARAMETER Uninstall
    Remove both tasks. Leaves the log files alone.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File hostagent\install-agents-windows.ps1
    powershell -ExecutionPolicy Bypass -File hostagent\install-agents-windows.ps1 -Status
    powershell -ExecutionPolicy Bypass -File hostagent\install-agents-windows.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [switch]$Status,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'

$Root     = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$Folder   = '\ak820pro\'
$LogDir   = Join-Path $env:LOCALAPPDATA 'ak820pro'
$PythonW  = Join-Path $Root 'venv-win\Scripts\pythonw.exe'

$Agents = @(
    @{
        Name   = 'AK820Pro-timekeeper'
        Script = Join-Path $Root 'hostagent\ak820-timekeeper.py'
        Args   = @()          # writes its own log path internally
        Desc   = 'AK820 Pro: keep the keyboard LCD clock in sync with this PC.'
    },
    @{
        Name   = 'AK820Pro-nowplaying'
        Script = Join-Path $Root 'hostagent\nowplaying-windows.py'
        Args   = @('--log', (Join-Path $LogDir 'ak820pro-nowplaying.log'))
        Desc   = 'AK820 Pro: push the currently playing track to the keyboard LCD.'
    }
)

function Get-AgentTask($name) {
    Get-ScheduledTask -TaskPath $Folder -TaskName $name -ErrorAction SilentlyContinue
}

# --- AK820 Agent (the app) and the lifecycle mutex ---------------------------
# plans/WINDOWS-INSTALLER-PLAN.md, "The installers": this installer takes the
# user's lifecycle mutex for each whole operation, as the app and `ak820
# install` do, and its install refuses while any part of an app install is
# there. A Task Scheduler query that fails is told apart from a missing task.
$Sid = ([Security.Principal.WindowsIdentity]::GetCurrent()).User.Value

function Get-TaskOrNull([string]$path, [string]$name) {
    $svc = New-Object -ComObject Schedule.Service
    $svc.Connect()
    try { $folder = $svc.GetFolder($path) }
    catch { if ($_.Exception.HResult -in 0x80070002, 0x80070003) { return $null } else { throw } }
    try { return $folder.GetTask($name) }
    catch { if ($_.Exception.HResult -in 0x80070002, 0x80070003) { return $null } else { throw } }
}

function Test-NamedMutex([string]$name) {
    try { [Threading.Mutex]::OpenExisting($name).Dispose(); return $true }
    catch [Threading.WaitHandleCannotBeOpenedException] { return $false }
    catch [UnauthorizedAccessException] { return $true }   # another account's holder
}

function Get-AppInstall {
    $found = @()
    if (Get-TaskOrNull '\' "AK820Agent-app-$Sid") { $found += "the AK820 Agent app's agent task is registered" }
    if (Test-Path (Join-Path $env:LOCALAPPDATA 'AK820Agent')) { $found += "AK820 Agent is installed (%LOCALAPPDATA%\AK820Agent)" }
    $appDir = Join-Path $env:LOCALAPPDATA 'ak820pro\app\'
    $daemons = Get-CimInstance Win32_Process -Filter "Name='ak820-agent.exe'" |
        Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($appDir, [StringComparison]::OrdinalIgnoreCase) }
    if ($daemons) { $found += "the AK820 Agent app's agent is running (pid $(($daemons | ForEach-Object ProcessId) -join ', '))" }
    return $found
}

# Stop the Python agents' processes (by their command lines) and the
# ak820ctl.exe children each started (by parent pid, created after it), and
# confirm they are gone. A child that outlives its parent finishes by setting
# the clock, so it is waited for too.
function Stop-PythonAgents {
    $procs = @(Get-CimInstance Win32_Process | Where-Object {
        $_.CommandLine -and ($_.CommandLine -match 'ak820-timekeeper\.py|nowplaying-windows\.py') })
    $children = @(foreach ($p in $procs) {
        Get-CimInstance Win32_Process -Filter "Name='ak820ctl.exe' AND ParentProcessId=$($p.ProcessId)" |
            Where-Object { $_.CreationDate -ge $p.CreationDate }
    })
    foreach ($p in $procs + $children) {
        $h = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
        if ($h) {
            $null = $h.Handle   # hold the process: its pid can't be reused while this lives
            Stop-Process -InputObject $h -Force -ErrorAction SilentlyContinue
            if (-not $h.WaitForExit(10000)) { throw "$($p.Name) (pid $($p.ProcessId)) did not exit" }
            "stopped $($p.Name) (pid $($p.ProcessId))"
        }
    }
}

$Lifecycle = $null
if (-not $Status) {
    $Lifecycle = [Threading.Mutex]::new($false, "Global\ak820pro-lifecycle-$Sid")
    try {
        if (-not $Lifecycle.WaitOne(2000)) {
            throw "busy: AK820 Agent, ak820 install or another installer is switching the agent right now"
        }
    } catch [Threading.AbandonedMutexException] { }   # its holder died: ours now
}
try {

if ($Status) {
    $rust = Get-AgentTask 'AK820Pro-agent'
    if ($rust) {
        $rustArgs = ($rust.Actions | ForEach-Object { $_.Arguments }) -join ' '
        $owns = if ($rustArgs -match '(^|\s)"?--clock"?(\s|$)') { 'owns the clock too (--clock)' } else { 'owns now-playing; the clock is the timekeeper''s' }
        "{0,-22} {1,-10} the Rust daemon: {2}" -f 'AK820Pro-agent', $rust.State, $owns
    }
    foreach ($a in $Agents) {
        $t = Get-AgentTask $a.Name
        if (-not $t) {
            "{0,-22} NOT INSTALLED" -f $a.Name
            continue
        }
        $info = Get-ScheduledTaskInfo -TaskPath $Folder -TaskName $a.Name
        "{0,-22} {1,-10} last run {2}  result 0x{3:X}" -f `
            $a.Name, $t.State, $info.LastRunTime, $info.LastTaskResult
    }
    ""
    "logs in $LogDir"
    Get-ChildItem $LogDir -Filter 'ak820pro-*.log' -ErrorAction SilentlyContinue |
        ForEach-Object { "  {0,-34} {1,8} bytes  {2}" -f $_.Name, $_.Length, $_.LastWriteTime }
    return
}

if ($Uninstall) {
    # Always allowed (the app's migration): disable, stop and confirm, then
    # unregister, all under the lifecycle mutex.
    foreach ($a in $Agents) {
        if (Get-TaskOrNull $Folder $a.Name) { Disable-ScheduledTask -TaskPath $Folder -TaskName $a.Name | Out-Null }
    }
    Stop-PythonAgents
    foreach ($a in $Agents) {
        if (Get-TaskOrNull $Folder $a.Name) {
            Unregister-ScheduledTask -TaskPath $Folder -TaskName $a.Name -Confirm:$false
            "removed $($a.Name)"
        } else {
            "$($a.Name) was not installed"
        }
    }
    "log files left in $LogDir"
    return
}

# --- AK820 Agent (the app) ---------------------------------------------------
# The app's agent owns the keyboard and the clock; the Python agents never run
# beside it. Its way back is the app's switch, off, then Settings > Apps.
$app = Get-AppInstall
if ($app) {
    throw ("AK820 Agent is here: " + ($app -join '; ') + ". The Python agents never run beside it. " +
           "Switch the agent off in the AK820 Agent window and uninstall the app first.")
}

# --- the Rust daemon --------------------------------------------------------
# `ak820 install` registers \ak820pro\AK820Pro-agent, which owns now-playing
# and, with --clock, the clock. Exactly one process may write the clock: two
# silently corrupt each other's learners. So this installer refuses to put the
# Python timekeeper beside a daemon that owns the clock. The way back is the
# other order: a plain `ak820 install` (without --clock) FIRST, so the daemon
# stops writing the clock, then this installer.
$RustAgent = Get-AgentTask 'AK820Pro-agent'
if ($RustAgent) {
    $rustArgs = ($RustAgent.Actions | ForEach-Object { $_.Arguments }) -join ' '
    if ($rustArgs -match '(^|\s)"?--clock"?(\s|$)') {
        throw ("AK820Pro-agent (the Rust daemon) owns the clock: its task runs with --clock. " +
               "Registering the Python timekeeper beside it would run two clock writers. " +
               "Run a plain 'ak820 install' (without --clock) FIRST, then this installer.")
    }
    "AK820Pro-agent (the Rust daemon) is registered and owns now-playing: AK820Pro-nowplaying will start, find the daemon holding its mutex, and exit. Expected."
}

# --- install ---------------------------------------------------------------
if (-not (Test-Path $PythonW)) {
    throw "no pythonw.exe at $PythonW -- run ./setup.sh from the MSYS2 MinGW 64-bit shell first."
}
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

foreach ($a in $Agents) {
    if (-not (Test-Path $a.Script)) { throw "missing agent script: $($a.Script)" }

    $argLine = ('"{0}"' -f $a.Script)
    if ($a.Args.Count) { $argLine += ' ' + ($a.Args -join ' ') }

    $action = New-ScheduledTaskAction -Execute $PythonW -Argument $argLine -WorkingDirectory $Root
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
    # InteractiveToken: the agent must live in the user's own session. SMTC
    # media sessions are per-session, so a task running as SYSTEM or with
    # "run whether user is logged on or not" sees no media whatsoever.
    $principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" `
                                            -LogonType Interactive -RunLevel Limited
    # ExecutionTimeLimit 0 = never kill it; these are loops, not jobs. Restart
    # on failure covers a board unplugged at the wrong moment. Battery settings
    # are explicit because the defaults stop the task on battery, which would
    # silently kill the clock sync on a laptop.
    $settings = New-ScheduledTaskSettingsSet `
        -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
        -StartWhenAvailable -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit (New-TimeSpan -Seconds 0) `
        -MultipleInstances IgnoreNew

    if (Get-TaskOrNull $Folder $a.Name) {
        Disable-ScheduledTask -TaskPath $Folder -TaskName $a.Name | Out-Null
        Unregister-ScheduledTask -TaskPath $Folder -TaskName $a.Name -Confirm:$false
    }
    Register-ScheduledTask -TaskPath $Folder -TaskName $a.Name `
        -Action $action -Trigger $trigger -Principal $principal -Settings $settings `
        -Description $a.Desc | Out-Null
    "installed $($a.Name)"
}

""
"Starting them now so you do not have to log out and back in:"
foreach ($a in $Agents) {
    Start-ScheduledTask -TaskPath $Folder -TaskName $a.Name
    "  started $($a.Name)"
}
""
"Check with:  -Status      Logs: $LogDir"

} finally {
    if ($Lifecycle) { try { $Lifecycle.ReleaseMutex() } catch { }; $Lifecycle.Dispose() }
}

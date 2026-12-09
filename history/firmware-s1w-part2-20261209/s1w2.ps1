# S1-W part two: the installed agent starts the fork's harmless --test-writer
# (the shared agent's writer_tests: requests\<id>.writer-test, honoured while
# firmware\writer-tests\allow exists), then its task is torn down mid-run.
# TEARDOWN: stop (Stop-ScheduledTask, then Start-ScheduledTask), kill
# (TerminateProcess on the agent, then Start-ScheduledTask), or none (the
# control: the launcher reaps it). Prints the evidence; the verdict is the
# agent's own reconcile line.
param([Parameter(Mandatory)][string]$Id, [ValidateSet("stop", "kill", "none")][string]$Teardown = "stop")
$ErrorActionPreference = "Stop"
$root = Join-Path $env:LOCALAPPDATA "ak820pro\firmware"
$inbox = Join-Path $root "requests"
$tests = Join-Path $root "writer-tests"
$log = Join-Path $env:LOCALAPPDATA "ak820pro\ak820-agent.log"
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$task = "AK820Agent-app-$sid"
New-Item -ItemType Directory -Force $inbox, $tests | Out-Null
if (-not (Test-Path (Join-Path $tests "allow"))) { New-Item -ItemType File (Join-Path $tests "allow") | Out-Null }
function Stamp { (Get-Date).ToString("HH:mm:ss.fff") }
$before = (Get-Content $log).Count
New-Item -ItemType File (Join-Path $inbox "$Id.writer-test") | Out-Null
"$(Stamp) asked for writer test $Id"
$dir = Join-Path $tests $Id
$t0 = Get-Date
while (-not (Test-Path (Join-Path $dir "writer.json"))) {
    if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "no writer.json in 20 s" }
    Start-Sleep -Milliseconds 200
}
$w = Get-Content (Join-Path $dir "writer.json") -Raw | ConvertFrom-Json
$launcher = (Get-Content (Join-Path $dir "launcher")).Trim()
"$(Stamp) writer PID $($w.pid) started $($w.start_sec).$($w.start_usec); launcher (agent) $launcher; job: $((Get-Content (Join-Path $dir 'job') -ErrorAction SilentlyContinue))"
Start-Sleep -Seconds 5
$agentPid = [int]($launcher -split ' ')[0]
switch ($Teardown) {
    "stop" { "$(Stamp) Stop-ScheduledTask $task"; Stop-ScheduledTask -TaskName $task }
    "kill" { "$(Stamp) killing agent PID $agentPid"; Stop-Process -Id $agentPid -Force }
    "none" { "$(Stamp) no teardown" }
}
if ($Teardown -ne "none") {
    $t0 = Get-Date
    while (Get-Process -Id $agentPid -ErrorAction SilentlyContinue) {
        if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "the agent didn't go" }
        Start-Sleep -Milliseconds 200
    }
    "$(Stamp) agent PID $agentPid gone; writer PID $($w.pid) alive: $([bool](Get-Process -Id $w.pid -ErrorAction SilentlyContinue))"
    Start-Sleep -Seconds 2
    "$(Stamp) Start-ScheduledTask $task"
    Start-ScheduledTask -TaskName $task
}
$t0 = Get-Date
while (-not (Test-Path (Join-Path $dir "reconciled"))) {
    if (((Get-Date) - $t0).TotalSeconds -gt 120) { throw "not reconciled in 120 s" }
    Start-Sleep -Milliseconds 500
}
"$(Stamp) reconciled"
"--- the agent's log since:"
Get-Content $log | Select-Object -Skip $before | Where-Object { $_ -match "writer test|firmware|started|stop" }
"--- evidence:"
Get-ChildItem $dir | Select-Object Name, Length | Format-Table | Out-String
Get-Content (Join-Path $dir "writer-result.json") -Raw
if (Test-Path (Join-Path $dir "exit-status")) { "exit-status: $(Get-Content (Join-Path $dir 'exit-status'))" } else { "no exit-status (the launcher didn't reap it)" }
if (Test-Path (Join-Path $dir "survived")) { "survived: $(Get-Content (Join-Path $dir 'survived'))" }
"reconciled: $(Get-Content (Join-Path $dir 'reconciled'))"

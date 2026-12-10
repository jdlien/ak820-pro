# Black in update mode by the owner's own Fn+Esc, with no update running:
# sent back to its firmware with nothing erased (our fork's --reboot-only at
# the location and exact arrival `ak820 usb` reports, the device tree, no HID
# opened), a cold start of the MCU. The second half of
# ../firmware-f4-black-20261209/reset-black.ps1, without its jump (the daily
# build has none). Waits up to $WaitS for update mode; fails (exit 1) unless
# the keyboard comes back at the location it left from.
param([Parameter(Mandatory)][string]$Location, [int]$WaitS = 600)
$ErrorActionPreference = "Stop"
$Root = "C:\Users\jdlien\code\ak820-pro"
$Ak820 = Join-Path $Root "ak820-agent\target\debug\ak820.exe"
function Stamp { (Get-Date).ToString("HH:mm:ss.fff") }
# Always arrays: PowerShell unwraps a single line returned from a function
# (codex, F4's fourth round).
function Rows([string]$kind) { , @(& $Ak820 usb | Where-Object { $_ -like "$kind`t*" }) }
$t0 = Get-Date
do {
    $modes = Rows "update-mode"
    if ($modes.Count -eq 1) { break }
    if ($modes.Count -gt 1) { throw "ak820 usb lists $($modes.Count) update-mode devices" }
    if (((Get-Date) - $t0).TotalSeconds -gt $WaitS) { throw "no update mode after $WaitS s" }
    Start-Sleep -Milliseconds 300
} while ($true)
$fields = $modes[0] -split "`t"
$loc, $arrival = $fields[1], $fields[2]
if ($loc -ne $Location) { throw "update mode is at $loc, not the keyboard's $Location" }
if ($arrival -notmatch '^\d+$') { throw "update mode's arrival isn't a number: '$arrival'" }
"$(Stamp) update mode at the keyboard's location, arrival $arrival"
Start-Sleep -Seconds 1
& (Join-Path $Root "SonixFlasherC\sonixflasher.exe") --vidpid 0c45/7140 --location $loc --reboot-only --registry-id $arrival
if ($LASTEXITCODE -ne 0) { throw "--reboot-only exited $LASTEXITCODE" }
$t0 = Get-Date
do {
    $kb = Rows "keyboard"
    if ($kb.Count -eq 1 -and ($kb[0] -split "`t")[1] -eq $Location) { break }
    if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "the keyboard not back at $Location after 20 s" }
    Start-Sleep -Milliseconds 200
} while ($true)
"$(Stamp) the keyboard is back on its firmware, at its location"

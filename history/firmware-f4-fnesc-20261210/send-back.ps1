# Black in update mode by the owner's own Fn+Esc, with no update running:
# sent back to its firmware with nothing erased (our fork's --reboot-only at
# the location and exact arrival `ak820 usb` reports, the device tree, no HID
# opened), a cold start of the MCU. The second half of
# ../firmware-f4-black-20261209/reset-black.ps1, without its jump (the daily
# build has none). Waits up to $WaitS for update mode to appear.
param([int]$WaitS = 600)
$ErrorActionPreference = "Stop"
$Root = "C:\Users\jdlien\code\ak820-pro"
$Ak820 = Join-Path $Root "ak820-agent\target\debug\ak820.exe"
function Stamp { (Get-Date).ToString("HH:mm:ss.fff") }
function Modes { @(& $Ak820 usb | Where-Object { $_ -like "update-mode`t*" }) }
$t0 = Get-Date
do {
    $line = Modes
    if ($line.Count -eq 1) { break }
    if ($line.Count -gt 1) { throw "ak820 usb lists $($line.Count) update-mode devices" }
    if (((Get-Date) - $t0).TotalSeconds -gt $WaitS) { throw "no update mode after $WaitS s" }
    Start-Sleep -Milliseconds 300
} while ($true)
$loc, $arrival = ($line[0] -split "`t")[1, 2]
"$(Stamp) update mode at $loc, arrival $arrival"
Start-Sleep -Seconds 1
& (Join-Path $Root "SonixFlasherC\sonixflasher.exe") --vidpid 0c45/7140 --location $loc --reboot-only --registry-id $arrival
if ($LASTEXITCODE -ne 0) { throw "--reboot-only exited $LASTEXITCODE" }
$t0 = Get-Date
while (@(& $Ak820 usb | Where-Object { $_ -like "keyboard`t*" }).Count -ne 1) {
    if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "the keyboard not back after 20 s" }
    Start-Sleep -Milliseconds 200
}
"$(Stamp) the keyboard is back on its firmware"

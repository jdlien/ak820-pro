# Restart black's MCU with no hands (the Windows twin of reset-white.sh): the
# dev build's raw-HID jump into the ROM bootloader (ak820bootloader.py, which
# opens the board by the Configuration Manager's path), then our fork's
# --reboot-only (nothing erased) at the bootloader's location path and
# arrival time, read from the device tree (Get-PnpDevice: no HID opened).
# The settings come back from the emulated EEPROM, as after a power cut.
# The agent must be paused.
$ErrorActionPreference = "Stop"
$Root = "C:\Users\jdlien\code\ak820-pro"
function Stamp { (Get-Date).ToString("HH:mm:ss.fff") }
function Usb([string]$pid_) {
    Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -like "USB\VID_0C45&PID_$pid_\*" }
}
& (Join-Path $Root "venv-win\Scripts\python.exe") (Join-Path $Root "hostagent\ak820bootloader.py")
if ($LASTEXITCODE -ne 0) { throw "the jump failed ($LASTEXITCODE)" }
$t0 = Get-Date
do {
    $b = @(Usb "7140")
    if ($b.Count -eq 1) { break }
    if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "no single 0C45:7140 after 20 s ($($b.Count))" }
    Start-Sleep -Milliseconds 200
} while ($true)
# The location and arrival exactly as the fork reads them (`ak820 usb`, the
# device tree): Get-PnpDeviceProperty's date drops the FILETIME's last digit,
# and the fork rightly refused that (12-09, the first run of this script).
$line = @(& (Join-Path $Root "ak820-agent\target\debug\ak820.exe") usb | Where-Object { $_ -like "update-mode`t*" })
if ($line.Count -ne 1) { throw "ak820 usb lists $($line.Count) update-mode devices" }
$loc, $arrival = ($line[0] -split "`t")[1, 2]
"$(Stamp) bootloader at $loc, arrival $arrival"
& (Join-Path $Root "SonixFlasherC\sonixflasher.exe") --vidpid 0c45/7140 --location $loc --reboot-only --registry-id $arrival
if ($LASTEXITCODE -ne 0) { throw "--reboot-only exited $LASTEXITCODE" }
$t0 = Get-Date
while (@(Usb "8009").Count -ne 1) {
    if (((Get-Date) - $t0).TotalSeconds -gt 20) { throw "QMK not back after 20 s" }
    Start-Sleep -Milliseconds 200
}
"$(Stamp) QMK back"

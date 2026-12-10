param([string]$Title = "Update Keyboard Firmware", [int]$Button = 100)
# Presses a task dialog's button as a click would (TDM_CLICK_BUTTON), the
# dialog found by its title.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class C {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
}
"@
$h = [C]::FindWindow("#32770", $Title)
if ($h -eq [IntPtr]::Zero) { Write-Output "no dialog titled '$Title'"; exit 1 }
[C]::SendMessage($h, 0x466, [IntPtr]$Button, [IntPtr]::Zero) | Out-Null
Write-Output "$((Get-Date).ToString('HH:mm:ss.fff')) pressed button $Button"

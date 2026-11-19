# Screenshot the live app window on Windows.
# Usage: powershell -ExecutionPolicy Bypass -File scripts/ui-shot.ps1 -Out target/ui-shots/task1.png [-Wait 3]
param(
    [string]$ProcessName = "organizer-desktop",
    [string]$Out = "target/ui-shots/shot.png",
    [int]$Wait = 3
)

Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinDpi {
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
}
"@

# -4 = DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
[void][WinDpi]::SetProcessDpiAwarenessContext([IntPtr](-4))

$proc = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $proc) {
    Write-Error "no window found for process '$ProcessName'"
    exit 1
}

$hwnd = $proc.MainWindowHandle
[void][WinDpi]::SetForegroundWindow($hwnd)
# HWND_TOPMOST = -1, SWP_NOMOVE|SWP_NOSIZE|SWP_SHOWWINDOW = 0x0002|0x0001|0x0040
[void][WinDpi]::SetWindowPos($hwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0043)
Start-Sleep -Seconds $Wait

$rect = New-Object WinDpi+RECT
[void][WinDpi]::GetWindowRect($hwnd, [ref]$rect)
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
if ($w -le 0 -or $h -le 0) {
    Write-Error "window has no visible size"
    exit 1
}

$dir = Split-Path -Parent $Out
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }

$bmp = New-Object System.Drawing.Bitmap($w, $h)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)))
$bmp.Save((Resolve-Path -LiteralPath $dir).Path + "\" + (Split-Path -Leaf $Out), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()

# HWND_NOTOPMOST = -2
[void][WinDpi]::SetWindowPos($hwnd, [IntPtr](-2), 0, 0, 0, 0, 0x0043)
Write-Output ("captured {0}x{1} to {2}" -f $w, $h, $Out)

# Resize the Folder Organizer window (DPI aware) for layout screenshots.
# Usage: powershell -ExecutionPolicy Bypass -File scripts/window-resize.ps1 -Width 980 -Height 640
param(
    [string]$ProcessName = "organizer-desktop",
    [int]$Width = 1240,
    [int]$Height = 840
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinSize {
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")]
    public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
}
"@

# -4 = DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
[void][WinSize]::SetProcessDpiAwarenessContext([IntPtr](-4))

$proc = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $proc) {
    Write-Error "no window found for process '$ProcessName'"
    exit 1
}

$hwnd = $proc.MainWindowHandle
$rect = New-Object WinSize+RECT
[void][WinSize]::GetWindowRect($hwnd, [ref]$rect)
[void][WinSize]::MoveWindow($hwnd, $rect.Left, $rect.Top, $Width, $Height, $true)
Start-Sleep -Milliseconds 700

[void][WinSize]::GetWindowRect($hwnd, [ref]$rect)
Write-Output ("window now {0}x{1}" -f ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top))

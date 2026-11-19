# Foreground window title, and an ESC sender for the native folder picker.
# Usage:
#   powershell -File scripts\foreground-window.ps1 -Title
#   powershell -File scripts\foreground-window.ps1 -SendEsc
param([switch]$Title, [switch]$SendEsc)

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class FgWin {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder text, int count);
    public static string Title() {
        var sb = new StringBuilder(512);
        GetWindowTextW(GetForegroundWindow(), sb, 512);
        return sb.ToString();
    }
}
"@

if ($Title) { Write-Output ([FgWin]::Title()) }
if ($SendEsc) {
    $shell = New-Object -ComObject WScript.Shell
    # Give the dialog a moment to take focus, then cancel it.
    Start-Sleep -Milliseconds 400
    $shell.SendKeys("{ESC}")
    Write-Output "esc-sent"
}

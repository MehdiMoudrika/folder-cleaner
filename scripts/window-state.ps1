# Is the "Folder Organizer" top-level window visible?
# Prints "visible", "hidden" or "absent". Used by the Task 2 checks because
# the webview capability list deliberately has no window:allow-is-visible.
param([string]$Title = "Folder Organizer")

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class WinVis {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    public static string State(string title) {
        string found = "absent";
        bool sawTitle = false;
        EnumWindows((h, l) => {
            var sb = new StringBuilder(512);
            GetWindowTextW(h, sb, 512);
            if (sb.ToString() == title) {
                sawTitle = true;
                if (IsWindowVisible(h)) { found = "visible"; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found == "absent" && sawTitle ? "hidden" : found;
    }
}
"@

Write-Output ([WinVis]::State($Title))

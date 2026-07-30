param(
    [Parameter(Mandatory = $true)]
    [string]$Executable,
    [int]$TimeoutSeconds = 8
)

$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class QuotaDockWindowProbe
{
    public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct Rect
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int count);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hwnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);

    [DllImport("user32.dll")]
    public static extern IntPtr GetWindow(IntPtr hwnd, uint command);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string className, string windowName);

    public static IntPtr FindVisibleWindow(string expectedTitle)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, _) =>
        {
            if (!IsWindowVisible(hwnd))
                return true;
            var text = new StringBuilder(256);
            GetWindowText(hwnd, text, text.Capacity);
            if (text.ToString() == expectedTitle)
            {
                found = hwnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@

if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) {
    throw "Executable not found: $Executable"
}

$started = Start-Process -FilePath $Executable -PassThru
try {
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    $strip = [IntPtr]::Zero
    while ([DateTime]::UtcNow -lt $deadline) {
        $strip = [QuotaDockWindowProbe]::FindVisibleWindow('QuotaDock Status')
        if ($strip -ne [IntPtr]::Zero) {
            break
        }
        Start-Sleep -Milliseconds 200
    }

    if ($strip -eq [IntPtr]::Zero) {
        throw 'FAIL: QuotaDock started without a visible fixed taskbar strip.'
    }

    $taskbar = [QuotaDockWindowProbe]::FindWindow('Shell_TrayWnd', $null)
    if ($taskbar -eq [IntPtr]::Zero) {
        throw 'FAIL: Windows taskbar was not found.'
    }

    $stripRect = New-Object QuotaDockWindowProbe+Rect
    $taskbarRect = New-Object QuotaDockWindowProbe+Rect
    [void][QuotaDockWindowProbe]::GetWindowRect($strip, [ref]$stripRect)
    [void][QuotaDockWindowProbe]::GetWindowRect($taskbar, [ref]$taskbarRect)

    $width = $stripRect.Right - $stripRect.Left
    $height = $stripRect.Bottom - $stripRect.Top
    $intersectsTaskbar =
        $stripRect.Left -lt $taskbarRect.Right -and
        $stripRect.Right -gt $taskbarRect.Left -and
        $stripRect.Top -lt $taskbarRect.Bottom -and
        $stripRect.Bottom -gt $taskbarRect.Top

    if (-not $intersectsTaskbar) {
        throw "FAIL: fixed strip does not intersect the taskbar. Strip=$($stripRect.Left),$($stripRect.Top),$($stripRect.Right),$($stripRect.Bottom) Taskbar=$($taskbarRect.Left),$($taskbarRect.Top),$($taskbarRect.Right),$($taskbarRect.Bottom)"
    }
    # An owned window always stays above its owner when the taskbar is clicked.
    $owner = [QuotaDockWindowProbe]::GetWindow($strip, 4) # GW_OWNER
    if ($owner.ToInt64() -ne $taskbar.ToInt64()) {
        throw "FAIL: fixed strip is not owned by the Windows taskbar and may disappear behind it. Owner=$($owner.ToInt64()) Taskbar=$($taskbar.ToInt64())"
    }
    # Width varies from one enabled provider (about 140px) to three (about 390px).
    if ($width -lt 100 -or $width -gt 450 -or $height -lt 24 -or $height -gt 80) {
        throw "FAIL: unexpected fixed-strip size ${width}x${height}."
    }

    "PASS: visible taskbar strip ${width}x${height} at $($stripRect.Left),$($stripRect.Top)."
}
finally {
    if (-not $started.HasExited) {
        Stop-Process -Id $started.Id -Force
        $started.WaitForExit()
    }
}

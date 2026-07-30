<#
.SYNOPSIS
  把 QuotaDock 的某个窗口原样截下来，不管它被谁挡着。

.DESCRIPTION
  用 PrintWindow(PW_RENDERFULLCONTENT) 直接让窗口自己渲染一遍，
  因此不需要把它调到最前面，也就不会去抢用户的焦点、打乱 Z 序。

  CopyFromScreen 在这里不好用：详情窗与设置窗都是 skip_taskbar 的，
  常常被别的窗口盖住，截出来是别人的内容。

.EXAMPLE
  .\window-shot.ps1 -Title QuotaDock      # 详情窗
  .\window-shot.ps1 -Title 设置            # 设置窗

.NOTES
  本文件带 BOM：PowerShell 5.1 会把无 BOM 的 UTF-8 当成 ANSI，中文注释
  会导致语法错误。
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$Title,
  [string]$OutDir = "$env:TEMP\quotadock-winverify"
)

[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class QdWin {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

  // 认 Tauri 的窗口类，避免撞上同名的别家窗口
  public static IntPtr Find(uint targetPid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == targetPid && IsWindowVisible(h)) {
        var c = new StringBuilder(256); GetClassNameW(h, c, 256);
        var t = new StringBuilder(256); GetWindowTextW(h, t, 256);
        var windowClass = c.ToString();
        if ((windowClass == "Tauri Window" || windowClass == "QuotaDock.NativeTaskbar")
            && t.ToString().Contains(title)) { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@

[QdWin]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$proc = Get-Process quotadock-shell -ErrorAction Stop
$h = [QdWin]::Find([uint32]$proc.Id, $Title)
if ($h -eq [IntPtr]::Zero) { throw "没有找到标题含「$Title」的窗口（应用在跑吗？窗口开着吗？）" }

$r = New-Object QdWin+RECT
[QdWin]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.Right - $r.Left; $ht = $r.Bottom - $r.Top

$bmp = New-Object System.Drawing.Bitmap($w, $ht)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$dc = $g.GetHdc()
$ok = [QdWin]::PrintWindow($h, $dc, 2)   # PW_RENDERFULLCONTENT
$g.ReleaseHdc($dc)
if (-not $ok) { throw "PrintWindow 失败" }

$safe = ($Title -replace '[^\w\-]', '_')
$path = "$OutDir\window-$safe.png"
$bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
Write-Output ("{0}  {1}x{2}" -f $path, $w, $ht)

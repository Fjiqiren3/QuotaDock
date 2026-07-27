<#
.SYNOPSIS
  截下通知区域里的 QuotaDock 图标，并把它摊成字符网格。

.DESCRIPTION
  用来回答一个具体问题：**图标到屏幕上有没有被 Windows 缩放过。**

  肉眼看 16×16 的截图判断不了，但把屏幕上的像素和渲染器的输出都摊成
  字符网格就能逐格对。渲染器那一侧用
  `cargo run --example preview_tray` 生成 target/tray-preview/ascii-16.txt。

  被缩放过的图形状必然对不上：1 像素的笔画会摊成半透明的灰边，
  而不是保持实心。

.NOTES
  PowerShell 5.1 读 .ps1 时，没有 BOM 的 UTF-8 文件会被按系统 ANSI 代码页
  解析，中文注释会直接导致语法错误。本文件带 BOM，别用会去掉 BOM 的编辑器保存。
#>
[CmdletBinding()]
param(
  [string]$OutDir = "$env:TEMP\quotadock-winverify",
  # 图标在溢出面板里第几格（从 0 开始，按行优先）。默认取最后一格——
  # 新装的程序一般排在最后。
  [int]$Cell = -1
)

[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class QdShot {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr c, string cls, string n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

[QdShot]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# 展开通知区域的溢出面板。
#
# 点击是**切换**：面板已经开着时再点一下会把它关掉。所以先看状态再决定点不点，
# 否则连着跑两次这个脚本，第二次必然扑空。
function Get-Overflow {
  $h = [QdShot]::FindWindow("NotifyIconOverflowWindow", $null)
  if ($h -ne [IntPtr]::Zero -and [QdShot]::IsWindowVisible($h)) { return $h }
  return [IntPtr]::Zero
}

$ovf = Get-Overflow
if ($ovf -eq [IntPtr]::Zero) {
  $tray   = [QdShot]::FindWindow("Shell_TrayWnd", $null)
  $notify = [QdShot]::FindWindowEx($tray, [IntPtr]::Zero, "TrayNotifyWnd", $null)
  $chev   = [QdShot]::FindWindowEx($notify, [IntPtr]::Zero, "Button", $null)
  if ($chev -eq [IntPtr]::Zero) { throw "找不到通知区域的溢出按钮" }

  $r = New-Object QdShot+RECT
  [QdShot]::GetWindowRect($chev, [ref]$r) | Out-Null
  [QdShot]::SetCursorPos([int](($r.Left + $r.Right) / 2), [int](($r.Top + $r.Bottom) / 2)) | Out-Null
  Start-Sleep -Milliseconds 250
  [QdShot]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
  [QdShot]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)

  for ($i = 0; $i -lt 15 -and $ovf -eq [IntPtr]::Zero; $i++) {
    Start-Sleep -Milliseconds 200
    $ovf = Get-Overflow
  }
}
if ($ovf -eq [IntPtr]::Zero) { throw "溢出面板没弹出来" }
$o = New-Object QdShot+RECT
[QdShot]::GetWindowRect($ovf, [ref]$o) | Out-Null
$w = $o.Right - $o.Left; $h = $o.Bottom - $o.Top
Write-Output ("溢出面板 {0},{1} {2}x{3}" -f $o.Left, $o.Top, $w, $h)

$bmp = New-Object System.Drawing.Bitmap($w, $h)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($o.Left, $o.Top, 0, 0, $bmp.Size)
$bmp.Save("$OutDir\overflow.png", [System.Drawing.Imaging.ImageFormat]::Png)

# 放大 8 倍、最近邻，肉眼才看得清点阵；插值会把要看的东西抹掉
$big = New-Object System.Drawing.Bitmap(($w * 8), ($h * 8))
$g2 = [System.Drawing.Graphics]::FromImage($big)
$g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
$g2.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
$g2.DrawImage($bmp, 0, 0, ($w * 8), ($h * 8))
$big.Save("$OutDir\overflow-8x.png", [System.Drawing.Imaging.ImageFormat]::Png)

# 面板是 40px 一格的网格，图标在格内居中。
#
# 注意用 Math::Floor 而不是 [int] 转换：PowerShell 的 [int] 是**四舍五入**，
# [int](15/4) 得到 4 而不是 3，算出来的行号会越界。
$cols = [Math]::Floor($w / 40); $rows = [Math]::Floor($h / 40)
$bg = $bmp.GetPixel(4, 4)

function Test-CellEmpty([int]$x0, [int]$y0) {
  for ($y = 0; $y -lt 16; $y++) {
    for ($x = 0; $x -lt 16; $x++) {
      $p = $bmp.GetPixel($x0 + $x, $y0 + $y)
      $d = [Math]::Abs($p.R - $bg.R) + [Math]::Abs($p.G - $bg.G) + [Math]::Abs($p.B - $bg.B)
      if ($d -gt 12) { return $false }
    }
  }
  return $true
}

# 默认取**最后一个非空格**：面板按行优先填，尾部通常有空格子，
# 直接取最后一格会落在空白上（而且越界）。
$idx = -1
if ($Cell -ge 0) {
  $idx = $Cell
} else {
  for ($i = $cols * $rows - 1; $i -ge 0; $i--) {
    $tx = ($i % $cols) * 40 + 12
    $ty = [Math]::Floor($i / $cols) * 40 + 12
    if (-not (Test-CellEmpty $tx $ty)) { $idx = $i; break }
  }
}
if ($idx -lt 0 -or $idx -ge $cols * $rows) { throw "溢出面板里没找到图标（$idx）" }

$cx = ($idx % $cols) * 40 + 12
$cy = [Math]::Floor($idx / $cols) * 40 + 12
Write-Output ("第 {0} 格（{1}列×{2}行），窗口内偏移 {3},{4}：" -f $idx, $cols, $rows, $cx, $cy)
for ($y = 0; $y -lt 16; $y++) {
  $line = ""
  for ($x = 0; $x -lt 16; $x++) {
    $p = $bmp.GetPixel($cx + $x, $cy + $y)
    $d = [Math]::Abs($p.R - $bg.R) + [Math]::Abs($p.G - $bg.G) + [Math]::Abs($p.B - $bg.B)
    if ($d -gt 150) { $line += "#" } elseif ($d -gt 12) { $line += "+" } else { $line += "." }
  }
  Write-Output $line
}
Write-Output ""
Write-Output "图片在 $OutDir"

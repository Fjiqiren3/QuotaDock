# 阶段 B.5 资源测量 —— Windows 版（PROJECT_PLAN.md §8.3、§13 阶段 B.5）
#
#   .\measure.ps1 -Bin ..\..\apps\desktop\src-tauri\target\release\quotadock-shell.exe
#
# 与 Linux 版（measure.sh）测同样的三个阶段，判据也相同，只有三处平台差异：
#
#   1. 进程树按 ParentProcessId 递归，而不是 ps --ppid
#   2. 内存看 WorkingSet64（RSS 在 Windows 上的对应物）
#   3. WebView2 的子进程叫 msedgewebview2.exe，不是 WebKitWebProcess
#
# 和 Linux 版一样按**进程树**汇总：只测主进程会漏掉 WebView2 的浏览器进程，
# 把不合格的方案测成合格——这正是本检查点要防的误判。

param(
    [Parameter(Mandatory = $true)][string]$Bin
)

$ErrorActionPreference = 'Stop'

# §8.3 的阈值。Windows 的空闲阈值比 Linux 严（40 vs 60 MB）。
$IdleLimitMB = 40
$PeakLimitMB = 200

if (-not (Test-Path $Bin)) {
    Write-Error "找不到可执行文件：$Bin"
    exit 2
}

function Get-Descendants([int]$RootPid) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
    $result = @($RootPid)
    $frontier = @($RootPid)
    while ($frontier.Count -gt 0) {
        $kids = $all | Where-Object { $frontier -contains $_.ParentProcessId } |
                Select-Object -ExpandProperty ProcessId
        $kids = @($kids | Where-Object { $result -notcontains $_ })
        if ($kids.Count -eq 0) { break }
        $result += $kids
        $frontier = $kids
    }
    $result
}

function Sample([int]$RootPid, [string]$Label) {
    $total = 0
    $lines = @()
    foreach ($procId in Get-Descendants $RootPid) {
        $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
        if ($null -eq $p) { continue }
        $mb = [math]::Round($p.WorkingSet64 / 1MB)
        $total += $mb
        $lines += ('      {0,-7} {1,-28} {2,6} MB' -f $procId, $p.ProcessName, $mb)
    }
    Write-Host ('  {0,-24} {1,6} MB' -f $Label, $total)
    $lines | ForEach-Object { Write-Host $_ }
    $total
}

Write-Host '阶段 B.5 资源测量（Windows）'
Write-Host "被测：$Bin"
Write-Host ''

# 用重定向的 stdin 驱动开关窗，全程无人值守。
# 靠人点托盘无法保证时序可控可重复，而测量恰恰要求这一点。
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = (Resolve-Path $Bin).Path
$psi.RedirectStandardInput = $true
$psi.UseShellExecute = $false
$proc = [System.Diagnostics.Process]::Start($psi)

try {
    Write-Host '等待启动稳定（15 秒）…'
    Start-Sleep -Seconds 15
    Write-Host '阶段 1 —— 启动后，窗口未打开'
    $idleBefore = Sample $proc.Id '空闲 RSS'
    Write-Host ''

    Write-Host '打开详情窗…'
    $proc.StandardInput.WriteLine('toggle')
    $proc.StandardInput.Flush()
    Start-Sleep -Seconds 8
    Write-Host '阶段 2 —— 窗口打开中'
    $peak = Sample $proc.Id '峰值 RSS'
    Write-Host ''

    Write-Host '关闭详情窗，静置 60 秒等待资源回收…'
    $proc.StandardInput.WriteLine('toggle')
    $proc.StandardInput.Flush()
    Start-Sleep -Seconds 60
    Write-Host '阶段 3 —— 窗口关闭后'
    $idleAfter = Sample $proc.Id '空闲 RSS'
    Write-Host ''
}
finally {
    try { $proc.StandardInput.WriteLine('quit'); $proc.StandardInput.Flush() } catch {}
    Start-Sleep -Seconds 2
    if (-not $proc.HasExited) { $proc.Kill() }
}

Write-Host '════════════════════════════════════════'
Write-Host ('  启动后空闲   {0,5} MB' -f $idleBefore)
Write-Host ('  窗口打开峰值 {0,5} MB' -f $peak)
Write-Host ('  关闭后空闲   {0,5} MB' -f $idleAfter)
Write-Host '────────────────────────────────────────'

$verdict = 0

if ($idleAfter -gt $IdleLimitMB) {
    Write-Host "  ✗ 空闲 RSS ${idleAfter}MB 超出阈值 ${IdleLimitMB}MB"
    Write-Host '    按 §18.12，这会推翻「Linux 局部降级」的判断：'
    Write-Host '    三端都不该用 WebView 画详情窗。'
    $verdict = 1
} else {
    Write-Host "  ✓ 空闲 RSS ${idleAfter}MB 在阈值 ${IdleLimitMB}MB 内"
    Write-Host '    §18.12 的判断成立：Tauri 路线保留，只需考虑 Linux 局部降级。'
}

if ($idleAfter -gt ($idleBefore + 30)) {
    $delta = $idleAfter - $idleBefore
    Write-Host "  ✗ 关闭窗口后比启动时高 ${delta}MB —— WebView 很可能未被销毁"
    Write-Host '    检查上面阶段 3 的进程列表里是否还有 msedgewebview2。'
    $verdict = 1
} else {
    $delta = $idleAfter - $idleBefore
    Write-Host "  ✓ 关闭窗口后回到启动水位（差 ${delta}MB）"
}

if ($peak -gt $PeakLimitMB) {
    Write-Host "  ! 峰值 ${peak}MB 超出参考值 ${PeakLimitMB}MB（记录，不否决）"
}

Write-Host '════════════════════════════════════════'
Write-Host ''
Write-Host '把上面「════」之间的内容贴回对话即可 —— 只有内存数字与进程名，'
Write-Host '不含任何账号数据。'
exit $verdict

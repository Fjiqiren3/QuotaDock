#!/usr/bin/env bash
#
# 阶段 B.5 资源测量（PROJECT_PLAN.md §8.3、§13 阶段 B.5）。
#
#   ./measure.sh <可执行文件路径>
#
# 回答一个问题：**关闭窗口后 WebView 是否真的被销毁。**
#
# 为什么按进程树汇总而不是只看主进程：
#   WebKitGTK 会派生 WebKitNetworkProcess 与 WebKitWebProcess 子进程，
#   内存大头在子进程里。只测主进程会把不合格的方案测成合格——
#   这正是本检查点要防的那类误判。
#
# 采样三个阶段，第三阶段与第一阶段的差值就是答案：
#   1. 启动后，窗口未打开
#   2. 窗口打开中
#   3. 窗口关闭后静置

set -uo pipefail

BIN="${1:-}"
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    echo "用法：$0 <可执行文件路径>" >&2
    exit 2
fi

# §8.3 的阈值。只有空闲 RSS 有否决权。
readonly IDLE_LIMIT_MB=60
readonly PEAK_LIMIT_MB=250

# 进程树里的**进程** PID，逐层递归。
#
# 刻意不用 `pstree -p`：它的输出里含线程 ID，而每个线程的
# /proc/TID/status 报的是整个进程的 RSS——按线程累加会把同一份内存
# 重复计数几十倍，测出几十 GB 的荒谬数字。`ps --ppid` 只列进程。
descendants() {
    local root=$1 kid
    echo "$root"
    for kid in $(ps -o pid= --ppid "$root" 2>/dev/null); do
        descendants "$kid"
    done
}

# 进程树的 RSS 总和（MB），含全部子进程。
tree_rss_mb() {
    local total=0 pid rss
    for pid in $(descendants "$1"); do
        rss=$(awk '/^VmRSS:/{print $2}' "/proc/$pid/status" 2>/dev/null)
        [[ -n "${rss:-}" ]] && total=$((total + rss))
    done
    echo $((total / 1024))
}

# 采样。
#
# 可读输出走 **stderr**，只有数值走 stdout——否则 `$(sample ...)` 会把
# 进程列表一并吞掉，人就看不到 WebKitWebProcess 到底还在不在，
# 而那恰恰是本次测量要回答的问题。
sample() {
    local root=$1 label=$2 pid rss name
    local mb
    mb=$(tree_rss_mb "$root")
    printf '  %-24s %6s MB\n' "$label" "$mb" >&2
    for pid in $(descendants "$root"); do
        rss=$(awk '/^VmRSS:/{print $2}' "/proc/$pid/status" 2>/dev/null)
        name=$(tr -d '\0' <"/proc/$pid/comm" 2>/dev/null)
        [[ -n "${name:-}" ]] && printf '      %-7s %-28s %6s MB\n' \
            "$pid" "$name" "$(( ${rss:-0} / 1024 ))" >&2
    done
    echo "$mb"
}

echo "阶段 B.5 资源测量"
echo "被测：$BIN"
echo

# 用 FIFO 驱动被测程序的 stdin，全程无人值守。
# 靠人点托盘无法保证时序可控可重复，而测量恰恰要求这一点。
FIFO=$(mktemp -u)
mkfifo "$FIFO"
exec 3<>"$FIFO"
rm -f "$FIFO"

"$BIN" <&3 &
APP=$!
trap 'echo quit >&3 2>/dev/null; sleep 1; kill "$APP" 2>/dev/null' EXIT

echo "等待启动稳定（15 秒）…"
sleep 15
echo "阶段 1 —— 启动后，窗口未打开"
IDLE_BEFORE=$(sample "$APP" "空闲 RSS")
echo

echo "打开详情窗…"
echo toggle >&3
sleep 8
echo "阶段 2 —— 窗口打开中"
PEAK=$(sample "$APP" "峰值 RSS")
echo

echo "关闭详情窗，静置 60 秒等待资源回收…"
echo toggle >&3
sleep 60
echo "阶段 3 —— 窗口关闭后"
IDLE_AFTER=$(sample "$APP" "空闲 RSS")
echo

echo "════════════════════════════════════════"
printf '  启动后空闲   %5s MB\n' "$IDLE_BEFORE"
printf '  窗口打开峰值 %5s MB\n' "$PEAK"
printf '  关闭后空闲   %5s MB\n' "$IDLE_AFTER"
echo "────────────────────────────────────────"

verdict=0

# 关键判定：关闭后是否回到接近初始的水位。
if (( IDLE_AFTER > IDLE_LIMIT_MB )); then
    echo "  ✗ 空闲 RSS ${IDLE_AFTER}MB 超出阈值 ${IDLE_LIMIT_MB}MB"
    echo "    按 §8.3，这一条有否决权：详情窗需降级为原生绘制。"
    verdict=1
else
    echo "  ✓ 空闲 RSS ${IDLE_AFTER}MB 在阈值 ${IDLE_LIMIT_MB}MB 内"
fi

# 关闭后若仍显著高于启动时，说明 WebView 没被真正销毁。
if (( IDLE_AFTER > IDLE_BEFORE + 30 )); then
    echo "  ✗ 关闭窗口后比启动时高 $((IDLE_AFTER - IDLE_BEFORE))MB —— WebView 很可能未被销毁"
    echo "    检查上面阶段 3 的进程列表里是否还有 WebKitWebProcess。"
    verdict=1
else
    echo "  ✓ 关闭窗口后回到启动水位（差 $((IDLE_AFTER - IDLE_BEFORE))MB）"
fi

if (( PEAK > PEAK_LIMIT_MB )); then
    echo "  ! 峰值 ${PEAK}MB 超出参考值 ${PEAK_LIMIT_MB}MB（记录，不否决）"
fi

echo "════════════════════════════════════════"
exit $verdict

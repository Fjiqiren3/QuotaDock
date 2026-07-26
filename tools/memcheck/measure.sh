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

# 进程树的 RSS 总和（MB），含全部子进程。
tree_rss_mb() {
    local root=$1 total=0 pid
    for pid in $(pstree -p "$root" 2>/dev/null | grep -oE '\([0-9]+\)' | tr -d '()'); do
        local rss
        rss=$(awk '/^VmRSS:/{print $2}' "/proc/$pid/status" 2>/dev/null)
        [[ -n "${rss:-}" ]] && total=$((total + rss))
    done
    echo $((total / 1024))
}

# 列出进程树里的成员，用于确认 WebKit 子进程是否还在。
tree_members() {
    local root=$1 pid
    for pid in $(pstree -p "$root" 2>/dev/null | grep -oE '\([0-9]+\)' | tr -d '()'); do
        local name
        name=$(tr -d '\0' <"/proc/$pid/comm" 2>/dev/null)
        [[ -n "${name:-}" ]] && echo "      $pid  $name"
    done
}

sample() {
    local root=$1 label=$2
    local mb
    mb=$(tree_rss_mb "$root")
    printf '  %-24s %5s MB\n' "$label" "$mb"
    tree_members "$root"
    echo "$mb"
}

command -v pstree >/dev/null || {
    echo "缺少 pstree（apt install psmisc）" >&2
    exit 2
}

echo "阶段 B.5 资源测量"
echo "被测：$BIN"
echo

"$BIN" &
APP=$!
trap 'kill "$APP" 2>/dev/null' EXIT

echo "等待启动稳定（15 秒）…"
sleep 15
echo "阶段 1 —— 启动后，窗口未打开"
IDLE_BEFORE=$(sample "$APP" "空闲 RSS" | tail -1)
echo

echo ">>> 请点击托盘图标打开详情窗，然后按回车"
read -r
sleep 5
echo "阶段 2 —— 窗口打开中"
PEAK=$(sample "$APP" "峰值 RSS" | tail -1)
echo

echo ">>> 请关闭窗口，然后按回车"
read -r
echo "静置 60 秒，等待资源回收…"
sleep 60
echo "阶段 3 —— 窗口关闭后"
IDLE_AFTER=$(sample "$APP" "空闲 RSS" | tail -1)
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

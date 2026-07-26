# 阶段 B.5 资源测量结果

对应 [PROJECT_PLAN.md](../../PROJECT_PLAN.md) §8.3、§13 阶段 B.5。

测量日期 2026-07-26。工具：`tools/memcheck/measure.sh`。

## 环境

| | |
| --- | --- |
| 系统 | WSL2 / Ubuntu 24.04（WSLg 提供 `DISPLAY` 与 `WAYLAND_DISPLAY`） |
| WebKitGTK | 2.52.3 |
| Tauri | 2.11.5 |
| 构建 | `cargo build --release` |
| 渲染 | **软件渲染**（GPU 加速初始化失败，见下文「结果的适用边界」） |

被测外壳为 `apps/desktop`：托盘 + 一个可开关的窗口，前端是静态 HTML，
无框架。关窗走 `destroy()` 而非 `hide()`。

## 结果

RSS 按**进程树**汇总（含 WebKit 子进程）。

| 状态 | 默认 | `WEBKIT_DISABLE_COMPOSITING_MODE=1` |
| --- | --- | --- |
| 从未打开过窗口 | 48 MB | 47 MB |
| 窗口打开时 | 459 MB | 364 MB |
| **关窗后稳态** | **221 MB** | **219 MB** |

进程构成：

```
窗口打开时     quotadock-shell     174 MB
               WebKitWebProcess    236 MB
               WebKitNetworkProc    47 MB

关窗 60 秒后   quotadock-shell     170 MB      ← 涨上去没还回来
               WebKitNetworkProc    47 MB      ← 常驻不退出
               （WebKitWebProcess 已消失）
```

## 是固定开销，不是泄漏

四个开关周期完全持平：

```
周期 0（未开窗）           48 MB
周期 1   开窗 459 MB → 关窗 221 MB
周期 2   开窗 459 MB → 关窗 221 MB
周期 3   开窗 460 MB → 关窗 221 MB
周期 4   开窗 460 MB → 关窗 221 MB
```

这一点很重要：稳态 221 MB 不会随使用增长，长时间挂机不会越来越糟。
但它也意味着**这个开销无法通过等待或再优化销毁时机来消除**——
静置 60 秒与静置 12 秒的数字相同。

## 判定

按 §8.3 的阈值表：

| 指标 | 实测 | 阈值 | 结果 |
| --- | --- | --- | --- |
| 空闲 RSS（Linux） | 221 MB | ≤ 60 MB | ✗ **超出 3.7 倍，触发否决** |
| 窗口打开峰值 | 459 MB | ≤ 250 MB | ✗ 超出（记录，不否决） |

「关闭窗口后 WebView 确实被销毁」这条退出标准是**部分满足**：

- ✅ `WebKitWebProcess`（内容进程，236 MB）确实被销毁。
- ❌ `WebKitNetworkProcess`（47 MB）常驻不退出。
- ❌ 主进程在首次开窗后多出约 122 MB 且不归还。

也就是说 §8.3 第 1 条约束「空闲时不得常驻 WebView」在 Tauri + WebKitGTK 上
**只能做到一半**：内容进程可以按需销毁，但 WebKit 在主进程内的分配与网络
进程无法通过 Tauri 的公开 API 释放。

## 结果的适用边界

**这些数字只代表 Linux/WebKitGTK，不能外推到另外两端。**

1. **只测了一端。** Windows 用 WebView2、macOS 用 WKWebView，进程模型与
   内存归还行为都不同。而按 18.2 的决策，首个 GUI 平台恰恰是 Windows。
2. **软件渲染。** WSLg 环境下 GPU 加速初始化失败（`libEGL`/`MESA` 报错），
   退回软件渲染。真机 Linux 有硬件加速时数字可能更低——但**不会低到 60 MB**，
   因为 47 MB 的网络进程与主进程的 122 MB 增量与渲染路径无关。
3. 未测硬件加速可用的原生 Linux 桌面。

## 对 §8.2 论据的影响

§8.2 选择 Tauri 的理由之一是「使用系统 WebView，常驻体积通常低于捆绑完整
Chromium 的方案」。就 Linux 的**稳态空闲**而言，221 MB 已进入 Electron 托盘
应用的区间（通常 150–250 MB），这条论据在 Linux 上不再成立。

但 Tauri 的其它理由不受影响：Rust 核心三端共享、托盘/自启/打包/更新生态、
安装体积远小于 Electron。**这是一个针对「Linux 详情窗用什么绘制」的局部
结论，不是对整体技术路线的否定。**

## 待决

§8.3 预先写定的应对是「把详情窗降级为原生绘制」。但该规则是按三端测量
设计的，现在只有一端的数据，且失败的这一端不是首个开发平台。

选项与建议见 PROJECT_PLAN.md §18.12。

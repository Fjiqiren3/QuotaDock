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

## Windows 实测（2026-07-26）

WebView2，Windows 真机，同一套外壳与判据（`tools/memcheck/measure.ps1`）。

| 状态 | Linux / WebKitGTK | Windows / WebView2 |
| --- | --- | --- |
| 从未打开过窗口 | 48 MB | **17 MB** |
| 窗口打开时 | 459 MB | 339 MB |
| **关窗后稳态** | **221 MB** ✗ | **27 MB** ✓ |
| **关窗后相对启动的增量** | **+173 MB** | **+10 MB** |
| 阈值 | ≤ 60 MB | ≤ 40 MB |

**结论：问题是 WebKitGTK 特有的，不是 WebView 方案的通病。**

WebView2 关窗后几乎全数归还（+10 MB），说明 §8.3 第 1 条约束
「空闲时不得常驻 WebView」在 Windows 上**完全成立**；WebKitGTK 留下
+173 MB，那条约束在 Linux 上只能做到一半。

峰值 339 MB 超出 200 MB 参考值，按 8.3 记录但不否决——峰值只在用户主动
打开详情窗时出现，且关窗即回落。

## 结果的适用边界

1. **macOS 未测。** 用 WKWebView，进程模型又是另一套。按 18.2 首个 GUI
   平台是 Windows，Linux 已测，macOS 待有真机时补，不阻塞当前决策。
2. **Linux 侧是软件渲染。** WSLg 环境下 GPU 加速初始化失败（`libEGL`/`MESA`
   报错），退回软件渲染。真机 Linux 有硬件加速时数字可能更低——但**不会低到
   60 MB**，因为 47 MB 的网络进程与主进程的 122 MB 增量与渲染路径无关。
   禁用合成后峰值从 459 降到 364 MB，而关窗后驻留纹丝不动（219 MB），
   这一点已经验证过。

## 对 §8.2 论据的影响

§8.2 选择 Tauri 的理由之一是「使用系统 WebView，常驻体积通常低于捆绑完整
Chromium 的方案」。这条论据：

- **在 Windows 上完全成立**：27 MB 稳态空闲，远低于 Electron 托盘应用的
  150–250 MB 区间。
- **在 Linux 上不成立**：221 MB 已经落在那个区间里。

Tauri 的其它理由不受影响：Rust 核心三端共享、托盘/自启/打包/更新生态、
安装体积远小于 Electron。**这是一个针对「Linux 上用什么画窗口」的局部结论，
不是对整体技术路线的否定。**

## 一个必须注意的推论

主进程那 122 MB 增量是**开过任意窗口之后**出现的，与是哪个窗口无关。
因此在 Linux 上，用户**只要打开过一次设置窗**，空闲驻留就会永久升到
220 MB 左右——需要处理的不只是详情窗。

这一点决定了 Linux 侧的应对必须覆盖全部窗口，而不是只改详情窗。
选项与决策见 PROJECT_PLAN.md §18.13。

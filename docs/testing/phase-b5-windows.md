# 阶段 B.5：在 Windows 上测量

对应 [PROJECT_PLAN.md](../../PROJECT_PLAN.md) §8.3、§18.12。

Linux 的结果见 [phase-b5-results.md](phase-b5-results.md)：关窗后稳态 221 MB，
超出 60 MB 阈值 3.7 倍。按 §18.12 判为**有条件否决**——只有一端数据，
而失败的这端不是首个开发平台。

**这份测量决定该判断是否成立。** 推翻条件写得很明确：
Windows 实测空闲 RSS 超过 40 MB。

## 为什么必须在真机上做

不能在 WSL 里交叉编译后测：

- 交叉编译 Tauri 到 Windows 需要 MSVC 工具链，在 WSL 里搭不起来。
- 更根本的是，**数字必须在真实 Windows 会话里采**。WebView2 的进程模型、
  内存归还行为都依赖真实的 Windows 图形栈，跨环境测出来的数字不作数。

## 一、准备环境（一次性）

### Rust

```powershell
winget install Rustlang.Rustup
```

Tauri 在 Windows 上用 MSVC 工具链，rustup 会提示安装
**Visual Studio Build Tools** 并勾选「使用 C++ 的桌面开发」。
装完重开一个终端让 PATH 生效。

MSRV 是 1.89（见 §15），`rustup default stable` 拿到的版本足够新。

### WebView2 运行时

Windows 11 与近几年的 Windows 10 已预装。检查：

```powershell
Get-ChildItem 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F01xxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}' -ErrorAction SilentlyContinue
```

查不到就装 **Evergreen Bootstrapper**：<https://developer.microsoft.com/microsoft-edge/webview2/>

## 二、取代码

WSL 里的仓库在 Windows 侧可以直接访问：

```powershell
cd \\wsl$\Ubuntu\home\weijianlin\QuotaDock
```

但跨文件系统编译会慢很多，**建议复制一份到 Windows 本地盘再编译**：

```powershell
robocopy \\wsl$\Ubuntu\home\weijianlin\QuotaDock C:\src\QuotaDock /E /XD target node_modules .git
cd C:\src\QuotaDock
```

排除 `target` 是必须的——Linux 的构建产物在 Windows 上没用还会干扰。

## 三、构建

```powershell
cd C:\src\QuotaDock\apps\desktop\src-tauri
cargo build --release --features custom-protocol
```

首次编译要拉依赖并编译 Tauri，约几分钟。

> **`--features custom-protocol` 不能省。** Tauri 判断「开发还是发布」
> 看的是这个特性而不是 `--release`；不带它编出来的二进制窗口会去连
> `localhost:5173`，显示浏览器的「无法访问此页面」。
> 托盘那部分完全正常，所以只测托盘的话发现不了——阶段 D 就是这么踩到的，
> 见 `phase-d-windows.md` 第一节。现在 `main.rs` 里有编译期断言挡着，
> 漏了会直接编译失败。
>
> 本文档原先写的是不带特性的 `cargo build --release`，因此阶段 B.5 与
> 阶段 C 在 Windows 上跑的都是开发模式的二进制。那两次测的是托盘与
> 内存占用，结论不受影响；**窗口内容是阶段 D 才第一次真正验证的**。

注意外壳**刻意不在主 workspace 里**（见根 `Cargo.toml` 的 `exclude`），
所以要 `cd` 进 `src-tauri` 再编译，不能在仓库根目录 `cargo build --workspace`。

## 四、测量

```powershell
cd C:\src\QuotaDock\tools\memcheck
.\measure.ps1 -Bin ..\..\apps\desktop\src-tauri\target\release\quotadock-shell.exe
```

如果被执行策略拦住：

```powershell
powershell -ExecutionPolicy Bypass -File .\measure.ps1 -Bin ..\..\apps\desktop\src-tauri\target\release\quotadock-shell.exe
```

全程约 90 秒，无人值守——脚本通过 stdin 驱动开关窗，不需要你点托盘。
期间会看到一个托盘图标出现又消失，属正常。

## 五、把结果贴回来

脚本最后会打印一段 `════` 包起来的汇总，**只有内存数字与进程名，
不含任何账号数据**，可以直接贴。

判定会自动给出，两种走向：

| 结果 | 含义 | 下一步 |
| --- | --- | --- |
| 空闲 ≤ 40 MB | §18.12 的判断成立 | Tauri 路线保留，只需考虑 **Linux 局部降级**（§4.2 本来就写了「平台一致，呈现不强求相同」） |
| 空闲 > 40 MB | 判断被推翻 | 三端都不该用 WebView 画详情窗，详情窗改原生绘制，Tauri 退回只做托盘/打包/更新外壳 |

另外留意阶段 3 的进程列表里还有没有 `msedgewebview2`——
Linux 上 `WebKitWebProcess` 确实被销毁了，但网络进程常驻；
WebView2 的进程模型不同，这一条要单独看。

## 顺带一提

如果你手上没有 macOS，那一端可以推迟：按 18.2 首个 GUI 平台是 Windows，
Linux 已测。macOS 的数据在阶段 C 有真机可测时再补，不阻塞当前决策。

<p align="center">
  <img src="docs/assets/quotadock-icon.png" width="128" alt="QuotaDock 图标" />
</p>

<h1 align="center">QuotaDock</h1>

<p align="center">把 AI 套餐额度放在 Windows 任务栏里。</p>

<p align="center">
  <a href="https://github.com/xiaojian94xiaojian/QuotaDock/releases/latest">下载 Windows 版</a>
  · <a href="#使用方法">使用方法</a>
  · <a href="#本地构建">本地构建</a>
  · <a href="LICENSE">Apache-2.0</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?logo=windows&logoColor=white" alt="Windows 10 / 11" />
  <img src="https://img.shields.io/badge/version-1.0.0-00A6A6" alt="版本 1.0.0" />
  <img src="https://img.shields.io/badge/license-Apache--2.0-F69800" alt="Apache-2.0" />
</p>

QuotaDock 是一款 Windows 桌面工具：在任务栏常驻显示常用 AI 服务的套餐额度与账户余额，无需打开网页或终端即可查看。数据由你的电脑直接向服务商查询，凭据仅保存在 Windows 凭据管理器中。目前支持 **Kimi Code**、**DeepSeek** 和 **智谱 Coding Plan**。

## 预览

可在设置中切换两种任务栏样式；仅显示你启用的厂商。

| 横向血条 | 双层圆环 |
| --- | --- |
| ![横向血条样式](docs/assets/taskbar-bars.png) | ![双层圆环样式](docs/assets/taskbar-rings.png) |
| Kimi / 智谱显示 5h、7d 已用比例；DeepSeek 显示余额。 | 以双层圆环显示 5h、7d 已用比例，支持 Windows DPI 缩放。 |

## 功能

- 固定显示在 Windows 任务栏，透明背景，点击任务栏后仍会自动恢复显示。
- Kimi Code、智谱 Coding Plan：显示 5 小时与 7 天额度的**已使用比例**；悬浮可查看重置时间。
- DeepSeek：显示账户余额。
- 可切换横向血条或双层圆环样式；圆环线宽会随 Windows 缩放比例同步调整。
- 可选择“合并厂商悬浮信息”：停在任一厂商区域即可查看全部已启用厂商。
- 右键任务栏额度条可立即刷新、打开设置或退出。
- 可设置 5–1440 分钟的刷新间隔，默认 10 分钟；启用厂商后立即刷新一次。
- 独立托盘图标，可选择软件图标、百分比数字或仅状态。
- 首次启动会自动打开设置；未配置厂商时点击任务栏额度条也会进入设置。

## 使用方法

1. 从 [Releases](https://github.com/xiaojian94xiaojian/QuotaDock/releases/latest) 下载并解压 `QuotaDock-1.0.0-Windows-x64.zip`，运行其中的 `QuotaDock.exe`。
2. 第一次启动会打开“设置”；在“厂商”页勾选需要的服务并填写 API Key。
3. 在“常规”页选择任务栏样式、刷新间隔和悬浮提示行为。
4. 点击右下角“确定”关闭设置。额度条会固定在任务栏通知区域左侧。

右键额度条可手动刷新；左键点击已配置的额度条可打开详情。

## 隐私与数据

- 不需要 QuotaDock 账号，也没有中转服务器。
- 请求从本机直接发送给服务商接口。
- API Key / Token 只保存到 Windows Credential Manager；应用不会把它们写入配置文件、日志或诊断信息。
- 不收集提示词、对话、代码或遥测数据。

## 兼容性与说明

- 当前正式支持 Windows 10 / 11（x64）。
- Kimi Code 的额度接口并非公开文档接口，可能随服务端变动；可在设置中单独关闭。
- 智谱的 5 小时窗口未提供重置时间时，界面会明确显示“接口未提供”。
- macOS 与 Linux 的核心逻辑已保留，但桌面外壳尚未作为发布版本提供。

## 本地构建

环境：Rust stable、Node.js 20+、Windows 10/11 与 WebView2 Runtime。

```powershell
git clone https://github.com/xiaojian94xiaojian/QuotaDock.git
cd QuotaDock\apps\desktop
npm ci
npm run build
cd src-tauri
cargo build --release --features custom-protocol
```

产物位于 `apps/desktop/src-tauri/target/release/quotadock-shell.exe`。

运行测试：

```powershell
cargo test --workspace
cd apps\desktop
npm test -- --run
cd src-tauri
cargo test
```

## 开源许可

[Apache License 2.0](LICENSE)。

## 致谢

QuotaDock 使用 Rust、Tauri 2、React 与 Direct2D / DirectWrite 构建。

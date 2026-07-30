# QuotaDock

> 把 AI 额度放在系统栏里。

常驻系统栏的 AI 服务额度与余额助手。1.0 首发平台为 **Windows**，
不打开网页或控制台就能查看多个 AI 服务的套餐额度、账户余额和重置时间。

## 当前状态

**Windows 桌面壳与固定任务栏额度条已实现（2026-07-28）。**

Windows 启动后会在通知区域左侧固定显示已勾选厂商：Kimi 与智谱显示
5h/7d 已使用比例，DeepSeek 显示余额。悬停厂商列可查看重置时间。
窗口宽度随启用厂商数量变化；托盘图标保留为详情、设置、刷新和退出入口。

1.0 **不发布 Linux 桌面应用**：阶段 B.5 实测 WebKitGTK 关窗后仍驻留 221 MB
（Windows/WebView2 仅 27 MB），详见
[phase-b5-results.md](docs/testing/phase-b5-results.md) 与 PROJECT_PLAN.md §18.13。
移出的是发布，不是开发——开发机与 CI 的核心测试仍在 Linux 上。

三家厂商的接口契约均已用真实凭据实测确认（阶段 0）。技术路线
Rust + Tauri 2 + React/TS 已批准（§18.1）并通过阶段 B.5 的内存检查点验证。
共享核心已完成，桌面界面开发中。

完整规划见 [PROJECT_PLAN.md](PROJECT_PLAN.md)，阶段 0 结论见其第 7 节，
决策记录见第 18 节。

## 结构

```text
crates/                统一 workspace，无一依赖 GUI
  quota-core/          数据模型、错误分类、刷新调度、缓存
  quota-providers/     三家厂商的响应分类与解析。不发起网络请求。
  quota-secrets/       凭据存储抽象。平台后端在 feature 后面，默认关闭。
apps/desktop/          Tauri 外壳，**刻意排除在主 workspace 之外**
docs/
  architecture/        数据模型、厂商接口与错误语义清单
  product/             三端界面草图
  testing/             阶段 0 实测指南
fixtures/              去敏后的接口响应样本 + provenance 清单
tools/phase0-probe/    阶段 0 探测器与接口金丝雀（Node，零依赖）
tools/memcheck/        阶段 B.5 的资源测量脚本
```

两条贯穿始终的分层：

- **`quota-providers` 的输入是已经拿到的响应而不是 URL**，因此全部解析逻辑
  都能仅凭 fixture 测试——无需网络、无需凭据、无需桌面会话。
- **桌面外壳不在主 workspace 里**，它需要 WebKitGTK / GTK 等系统依赖而核心
  crate 一个都不需要。于是 `cargo test --workspace` 在任何机器上都能跑，
  包括没有图形环境的 CI。

```bash
cargo test --workspace        # 56 项，无需任何系统依赖
cargo run -p quota-providers --example diag   # 逐份验证 fixture
```

构建桌面外壳需要额外的系统依赖，见
[PROJECT_PLAN.md §15](PROJECT_PLAN.md)。

## 本地优先

- 不需要 QuotaDock 账号，没有中转服务器。
- 额度请求由你的电脑直接发往厂商接口。
- API Key / Token 只保存在操作系统的安全凭据存储中
  （Windows Credential Manager / macOS Keychain / Linux Secret Service）。
- 不收集提示词、对话或代码内容，默认不启用遥测。

## 数据来源与公开程度

| 厂商 | 数据 | 接口公开程度 |
| --- | --- | --- |
| DeepSeek | 账户余额 | 官方文档在册 |
| 智谱 Coding Plan | 5 小时 / 周额度 | 无 API 文档，但厂商发布了使用同一接口的官方插件 |
| Kimi Code | 5 小时 / 7 天额度 | **未公开接口**，来自社区逆向，可能随时失效 |

三家凭据均为静态 API Key，不涉及 OAuth 或 token 刷新。
智谱的 5 小时窗口不提供重置时间，界面上会显示为「接口未提供」而不是留空或推算。

Kimi Code 的数据来源为非公开接口，可在设置中单独关闭。若厂商后续提供官方接口，
将优先切换。详见 PROJECT_PLAN.md 第 7 节。

## 运行阶段 0 探测

用于实测三家接口的鉴权方式与响应结构，产出 fixture。需要你自己的凭据。

```bash
cd tools/phase0-probe
cp .env.example .env      # 填入你自己的 key
node probe.mjs
```

详见 [docs/testing/phase0.md](docs/testing/phase0.md)。

测试：

```bash
node --test tools/phase0-probe/sanitize.test.mjs    # 脱敏与凭据防泄漏
node --test tools/phase0-probe/providers.test.mjs   # 错误分类器与窗口分析契约
node tools/phase0-probe/canary.mjs                  # 接口金丝雀：fixture 是否仍匹配现实
```

前两项不需要凭据。金丝雀需要凭据，无凭据时跳过而非失败。

探测工具不会打印、不会落盘、不会提交任何凭据。原始响应写入被 `.gitignore`
排除的 `raw/` 目录，只有脱敏后的 fixture 才会进入 `fixtures/`。

## 许可证

待定。见 PROJECT_PLAN.md §18.10（当前建议 Apache-2.0，尚未确认）。

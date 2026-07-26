# QuotaDock

> 把 AI 额度放在系统栏里。

跨平台（Windows / macOS / Linux）的 AI 服务额度与余额助手。常驻系统栏，
不打开网页或控制台就能查看多个 AI 服务的套餐额度、账户余额和重置时间。

## 当前状态

**阶段 0 已完成（2026-07-26）。下一步是阶段 A：需求与架构冻结。**

三家厂商的接口契约均已用真实凭据实测确认，产出 11 份实测 fixture 与 52 项契约测试。
桌面应用尚未开始编码，技术路线（Rust + Tauri 2）仍是待批准的建议方案。

完整规划见 [PROJECT_PLAN.md](PROJECT_PLAN.md)，阶段 0 结论见其第 7 节。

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

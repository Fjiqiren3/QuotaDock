# QuotaDock 产品与工程计划

> 文档状态：实施中
> 当前阶段：Windows 1.0 固定任务栏额度条
> 最后更新：2026-07-28
> 项目目录：`/home/weijianlin/QuotaDock`

## 1. 文档目的

本文用于在开始编码前明确 QuotaDock 的产品形态、平台边界、建议技术路线、
安全要求、开发阶段和验收标准。

除“已确定事项”外，其余内容都可以在正式初始化项目之前调整。当前项目不应因为
本文档而被视为已经选定框架或进入实现阶段。

本版新增第 7 节「厂商接口现状」，记录 2026-07-26 的公开信息侦察结论。该节内容
是后续范围与架构判断的事实依据，其中标注为「待实测」的部分必须在阶段 0 内确认。

## 2. 已确定事项

- 产品名称为 **QuotaDock**。
- 产品定位为跨平台 AI 服务额度与余额助手。
- 目标系统包括 Windows、macOS 和 Linux。
- 首批数据提供商包括：
  - Kimi Code
  - DeepSeek
  - 智谱 Coding Plan
- API Key/Token 只能保存在本机系统安全凭据存储中。
- 不建设云端账户，不上传 API Key/Token，不收集用户提示词。
- 现有 TrafficMonitor 插件继续独立维护，不直接改造成跨平台应用。
- 正式编码前先确认产品形态、技术路线和阶段边界。

### 2.1 技术与范围决策（2026-07-26 确认）

以下 11 项由第 18 节的建议转入，理由见该节。

**技术路线**

- 采用 **Rust + Tauri 2 + React/TypeScript**，附带 8.3 的两条硬约束
  （空闲不常驻 WebView；阶段 B.5 的内存检查点具有否决权）。
- 三家凭据均为**静态 API Key**，`quota-secrets` 不实现 token 刷新流程。
  依据是阶段 0 实测，见 7.2。

**开发顺序**

- 先做无 GUI 核心（阶段 B），首个 GUI 平台为 **Windows**。

**1.0 范围**

- macOS 菜单栏固定显示**一个主厂商**，点击查看全部。不做轮播。
- **Windows 任务栏贴靠额度条是 1.0 默认形态**（2026-07-28 修订，
  取代 18.4 的原结论）；通知区域图标保留为操作入口和降级路径。
- **1.0 不发布 Linux 桌面应用**（2026-07-26 修订，取代原「只承诺 Ubuntu
  24.04 GNOME 与 KDE Plasma」）。理由见 18.13。
  注意：移出的是发布，不是开发与测试——开发机与 CI 仍在 Linux 上。
- **1.0 首发只有 Windows**，macOS 推迟到有真机可验证时再发（2026-07-27，
  见 18.16）。同样地，移出的是发布不是代码——macOS 路径继续在 CI 里编译。
- **不做**从现有 TrafficMonitor 插件的自动凭据迁移；可提供一次性手动导入。
- **不做自动更新**，1.0 只提供版本检查与下载页跳转。
- 详情窗保持展示厂商图标与名称；发布前确认各厂商品牌资产使用条款。

**发布**

- Windows 首发格式 **NSIS**。
- macOS 首发 **Universal** 构建。
- 许可证 **Apache-2.0**。

## 3. 产品愿景

QuotaDock 是一个常驻系统栏的小型工具，让用户无需打开网页或控制台，就能快速查看
多个 AI 服务的套餐额度、账户余额和重置时间。

产品标语暂定：

> QuotaDock — 把 AI 额度放在系统栏里。

核心体验：

1. 用户配置各厂商凭据并选择需要显示的厂商。
2. QuotaDock 在后台按设定间隔查询额度。
3. 系统栏显示紧凑摘要。
4. 点击系统栏项目后显示完整详情和错误状态。
5. 所有凭据和设置均保存在本机。

## 4. 产品原则

### 4.1 系统栏优先

QuotaDock 首先是一个系统栏工具，不是传统仪表盘。默认不打开大型主窗口，不长期占用
任务栏或 Dock。

### 4.2 平台一致，呈现不强求相同

三端共享相同的数据含义、设置和安全规则，但根据操作系统使用不同的最佳呈现方式。
不把 Windows 的三列任务栏布局原样复制到 macOS 菜单栏或所有 Linux 面板。

### 4.3 本地优先

- 不需要 QuotaDock 账号。
- 不建设中转服务器。
- 额度请求由用户电脑直接发往厂商接口。
- 不默认启用遥测。
- 日志不得记录完整凭据、Authorization 请求头或接口原始敏感响应。

### 4.4 失败时明确说明

不得用 `0%` 冒充“接口失败”或“没有数据”。至少区分：

- 正常数据
- 尚未配置凭据
- 正在刷新
- 接口未返回对应额度
- 凭据失效或权限不足
- 网络或代理错误
- 厂商服务异常
- 本地安全存储不可用
- 配置不完整（站点选择错误、缺少组织/项目标识等）

最后一条来自实际接口行为。实测发现的情况比预想更极端：**智谱的额度端点在任何
错误下都返回 HTTP 200**，包括凭据无效与完全不带 Authorization 头，真实错误码在
响应体的 `code` 字段里。

因此本节的失败态判定**不得基于 HTTP 状态码**，必须由各厂商适配器自己的分类器给出。
把 HTTP 200 当成功会让鉴权失败被渲染成 `0%`，这正是本节禁止的行为。
三家的差异与完整要求见 7.3。

**这条规则有具体的现实依据，不是假想风险。** 现有 AIQuotaMonitor 插件的
`ToQuotaRow()` 就是这样写的：

```cpp
if (!hasLimit && !hasUsed) return false;   // 两者都缺才拒绝
row.limit = hasLimit ? limit : 0;          // 缺其一就填 0
row.used  = hasUsed  ? used  : 0;
// 配合 QuotaRow::UsedPercent()：if (limit <= 0) return 0;
```

于是「接口少给一个字段」会安静地显示成 `0%`，与「确实没用额度」无法区分。
QuotaDock 的解析层必须把缺失表达为 `Option::None` 并向上冒泡成结构化错误，
在任何一层都不得代入 0。相关测试见 14.1。

### 4.5 小而稳定

第一版不加入与“快速查看额度”无关的功能。优先降低常驻内存、CPU 占用、网络请求量
和维护复杂度。

## 5. 各平台产品形态

### 5.1 共同交互

所有平台至少提供：

- 系统栏入口
- 紧凑状态摘要
- 点击打开的额度详情
- 设置窗口
- 手动刷新
- 最后成功刷新时间
- 开机启动开关
- 退出应用

详情窗口统一展示：

- 厂商图标与名称
- 短窗口已使用百分比（接口支持时）
- 长窗口已使用百分比（接口支持时）
- 账户余额（接口支持时）
- 额度重置时间（**接口支持时**；智谱 5 小时窗口不提供，见 7.4.1）
- 最后成功更新时间
- 当前错误及建议操作

窗口周期的具体长度由各厂商定义，不在通用模型中写死为 5 小时和 7 天。理由见 7.4。

### 5.1.1 紧凑摘要的呈现介质按平台能力定义

“紧凑摘要”是需求，不是实现方式。三端能力差异很大，必须逐端确定介质：

| 平台 | 可用介质 | 结论 |
| --- | --- | --- |
| macOS | 菜单栏项目支持文字标题 | 直接显示主厂商文字摘要 |
| Windows | 任务栏可承载贴靠的无边框窗口 | 固定多厂商额度条；通知区域图标作为操作入口 |
| Linux | StatusNotifierItem 的文字在 GNOME 下基本不显示，KDE 可显示 tooltip | 图标 + tooltip，文字视桌面环境能力启用 |

阶段 A 的退出标准必须逐端写明所选介质。不得笼统承诺“所有平台都显示紧凑文字”。

### 5.2 Windows

默认模式：

- 固定任务栏额度条，显示类似现有 TrafficMonitor 插件的多厂商布局。
- 采用贴靠任务栏的无边框窗口，不注入 `explorer.exe`。
- 每个已勾选厂商占一列；Kimi/智谱显示 5h、7d 已使用比例，
  DeepSeek 显示余额。
- 悬停厂商列显示额度、重置时间或明确的失败状态。
- 窗口宽度随启用厂商数量变化；通知区域图标保留详情、设置、刷新和退出。
- 1.0 发布前补齐多显示器、高 DPI、自动隐藏、任务栏位置变化和 Explorer
  重启验证矩阵。

不在第一版中承诺：

- 修改 Windows 系统任务栏内部结构。
- 注入 Explorer 进程。
- Windows 更新后仍保持非公开接口兼容。

### 5.3 macOS —— 不在 1.0 首发（2026-07-27）

**代码路径已就位但未在真机验证过，因此推迟发布，见 18.16。**
以下内容保留，作为拿到 Mac 后的起点。


默认模式：

- 使用菜单栏项目。
- 菜单栏仅显示一个“主厂商”的紧凑额度，或只显示状态图标。
- 点击后显示包含所有已启用厂商的 Popover。
- 默认不在 Dock 中显示常驻图标。

不建议在菜单栏同时常驻三组完整额度，因为宽度过大，会挤占系统状态项目和应用菜单。

建议结论：**固定显示一个用户指定的主厂商，点击查看全部**。不采用多厂商轮播，
轮播会把“看一眼”变成“等一会儿”，与 3.节的核心体验冲突。

### 5.4 Linux —— 移出 1.0（2026-07-26）

**1.0 不发布 Linux 桌面应用。** 决策与理由见 18.13，实测数据见
`docs/testing/phase-b5-results.md`。

必须区分清楚：**移出的是「发布 Linux 桌面应用」，不是「在 Linux 上开发与测试」。**

- 开发机是 WSL，核心 crate 的构建与测试继续在 Linux 上进行。
- CI 的核心测试继续跑在 Ubuntu runner 上——那条恰恰验证了 §9.1 的分层
  要求（核心层不依赖 GUI 与桌面会话）。
- 阶段 0 的探测器与金丝雀也继续在 Linux 上运行。

以下内容保留，作为 1.0 之后重新评估时的起点：

首批支持范围（届时重新确认）：

- Ubuntu 24.04 GNOME
- KDE Plasma
- Wayland
- X11

默认模式设想：

- 使用 StatusNotifier/AppIndicator 能力提供托盘入口。
- 点击或菜单打开详情窗口。
- 如果桌面环境支持面板文字，可显示紧凑额度。
- 如果不支持托盘或文字，自动退回迷你悬浮窗口。

Linux 不承诺所有桌面环境呈现完全一致。支持列表必须按“发行版 + 桌面环境 +
显示协议”记录验证结果。

## 6. 1.0 功能范围

### 6.1 必须实现

- Kimi Code 短窗口与长窗口额度及重置时间（接口可得性见 7.2）。
- DeepSeek 账户余额。
- 智谱 Coding Plan 短窗口与长窗口额度及重置时间。
- 厂商启用/停用。
- 厂商排序。
- 主厂商选择。
- **厂商站点/区域选择（国内站与国际站）**。新增项，理由见 7.5。
- 刷新间隔设置。
- 手动刷新。
- 系统栏紧凑摘要（介质按 5.1.1 定义；1.0 只需 Windows 与 macOS 两端）。
- 完整详情窗口。
- 各平台系统安全凭据存储。
- **单实例锁**。新增项：常驻托盘应用若无单实例保护，重复启动会产生多个图标与重复请求。
- 开机启动。
- 深色和浅色主题适配。
- 中文与英文界面。
- 代理支持：环境变量代理 + 手动配置代理，并给出明确的代理错误。
- 最后一次成功数据的本地缓存。
- 应用版本和更新入口。
- **诊断信息导出**：一键复制已脱敏的诊断文本（版本、系统、各厂商最近一次请求的
  状态码与错误类别、解析失败字段名）。用于降低问题反馈成本。

### 6.2 明确不做

- QuotaDock 云端账户。
- 跨设备同步。
- 历史消耗曲线。
- 消耗预测或账单预测。
- 多账号切换。
- 团队额度管理。
- 手机端。
- 浏览器插件。
- 自动购买套餐或充值。
- 自动读取浏览器 Cookie。
- 提示词、对话或代码内容采集。
- Windows Explorer 进程注入。
- “支持所有 Linux 发行版”的宣传。
- **Linux 桌面应用**（1.0 不发布，见 5.4 与 18.13）。
- 自动更新（1.0 只做版本检查与跳转下载页，理由见 18.9）。

### 6.3 1.0 后候选

- 多账号。
- 历史趋势。
- 低余额或高使用率通知。
- 自定义厂商适配器。
- **Linux 桌面应用**。移出 1.0 的原因是 WebKitGTK 的常驻内存，
  不是需求不成立；回归条件见 18.13。
- Waybar 模块。
- GNOME Shell 扩展。
- KDE Plasma Widget。
- 自动更新与完整签名发布流程。
- 从现有 TrafficMonitor 插件自动迁移凭据。

这些内容不得提前进入 1.0，除非重新确认范围。

## 7. 厂商接口现状

> 侦察日期：2026-07-26。
>
> 信息来源分三类，本节逐条标注：
>
> - **实测**：由 `tools/phase0-probe` 实际请求得到。所有错误态（无效凭据、缺少
>   Authorization 头）都不需要真实凭据即可实测，因此这部分结论已经确定。
>   对应 fixture 见 `fixtures/`，provenance 记录在 `fixtures/MANIFEST.json`。
> - **现有实现**：来自本人已在生产使用的 AIQuotaMonitor TrafficMonitor 插件源码
>   （`src/AIQuotaMonitor.cpp`、`src/UsageParser.cpp`）。该插件长期正常工作，
>   因此其端点、鉴权写法与字段解析属于**可信的一手证据**，可信度高于公开二手资料。
> - **待实测**：需要真实凭据的成功路径。必须在阶段 0 内确认。

### 7.1 汇总

| 厂商 | 端点 | 鉴权 | 公开程度 | 合规风险 |
| --- | --- | --- | --- | --- |
| DeepSeek | `GET /user/balance` | `Bearer <API_KEY>` | 官方文档在册 | 低 |
| 智谱 Coding Plan | `GET /api/monitor/usage/quota/limit` | 裸 key 或 `Bearer`，**两者皆可** | 无 API 文档，但厂商自己发布了使用该接口的官方插件 | 低 |
| Kimi Code | `GET /coding/v1/usages` | `Bearer <sk-kimi-*>`，**静态 Key，无需刷新** | 未公开，社区逆向 | 中 |

三家成功路径与错误路径均已用真实凭据实测通过，四个站点全部可达（含国际站 `api.z.ai`）。

鉴权写法来自现有插件的端点表，三条都是生产验证过的：

```cpp
// AIQuotaMonitor.cpp  —— 第三个字段是 bearerPrefix
constexpr Endpoint kKimiEndpoint    { L"api.kimi.com",       L"/coding/v1/usages",                true,  Kimi     };
constexpr Endpoint kDeepSeekEndpoint{ L"api.deepseek.com",   L"/user/balance",                    true,  DeepSeek };
constexpr Endpoint kZhipuEndpoint   { L"open.bigmodel.cn",   L"/api/monitor/usage/quota/limit",   false, Zhipu    };
// 请求头： "Authorization: " + (bearerPrefix ? "Bearer " : "") + apiKey
```

**智谱用裸 key，另外两家用 `Bearer `。** 这解决了原「Authorization 头格式待实测」一项。
探测器仍会两种写法都试，用于确认智谱是否也接受 `Bearer` 形式（对错误提示文案有影响）。

### 7.2 各厂商细节

**DeepSeek — 已确认**

- `GET https://api.deepseek.com/user/balance`
- `Authorization: Bearer <API_KEY>`
- 响应：

```jsonc
{
  "is_available": true,
  "balance_infos": [
    { "currency": "CNY",        // 枚举 CNY | USD
      "total_balance": "110.00",     // 字符串，非数字
      "granted_balance": "10.00",    // 未过期赠金
      "topped_up_balance": "100.00" }// 充值余额
  ]
}
```

- 注意：金额是**字符串**，必须按十进制解析，不得转 `f64` 后参与显示与比较。
  现有插件也是全程按字符串保存，未做数值化。
- 该接口只有余额，没有窗口额度。与 6.1 的写法一致。
- **`balance_infos` 可能含多个币种条目。** 现有插件的选择策略是：优先取 `CNY`，
  没有则取第一条。QuotaDock 应把币种选择做成显式行为而不是隐式取首项，
  并在 UI 上标明当前显示的是哪个币种。
- 现有插件在 `currency` 或 `total_balance` 为空时报错而不是显示 0，这一点应保留。

DeepSeek 错误态（**已实测**）：状态码语义正常，但同一端点有两种响应通道。

| 情形 | HTTP | 响应体 | fixture |
| --- | --- | --- | --- |
| 凭据无效 | 401 | JSON：`{"error":{"message","type","param","code"}}` | `deepseek/error-invalid-key.json` |
| 不带 Authorization 头 | 401 | **纯文本** `Authentication Fails (governor)` | `deepseek/error-missing-auth.txt` |

两点后果：

1. 适配器**不得假设错误响应一定是 JSON**。缺少凭据时返回的是纯文本，
   直接 `serde_json::from_str` 会得到解析错误而不是鉴权错误，若把解析失败
   笼统归为「接口变化」就会误导用户。
2. 401 的 JSON 响应体会**回显凭据末尾字符**（形如 `Your api key: ****xxxx is invalid`）。
   fixture 生成必须做掩码归一化，日志同理。

**智谱 Coding Plan — 错误态已实测，成功路径待实测**

- 国内：`GET https://open.bigmodel.cn/api/monitor/usage/quota/limit`
- 国际：`GET https://api.z.ai/api/monitor/usage/quota/limit`
- 响应大致形状：

```jsonc
{
  "code": 200,
  "success": true,
  "data": {
    "planName": "...",
    "level": "...",
    "limits": [
      { "type": "TOKENS_LIMIT",      // 或 TIME_LIMIT（月度 MCP/联网检索次数）
        "nextResetTime": 1753500000000,  // epoch 毫秒
        "percentage": 16,
        "usageDetails": [ /* ... */ ] }
    ]
  }
}
```

实测响应（`fixtures/zhipu/success-cn.json`，已脱敏）：

```jsonc
{
  "code": 200,
  "msg": "操作成功",
  "success": true,
  "data": {
    "level": "lite",                    // 套餐层级。注意不是 planName
    "limits": [
      // 三个条目的字段集各不相同，字段数 4 / 5 / 9
      { "type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 25 },
      { "type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 25,
        "nextResetTime": 1768464000000 },
      { "type": "TIME_LIMIT",   "unit": 5, "number": 1, "percentage": 25,
        "usage": 250, "currentValue": 250, "remaining": 750,
        "nextResetTime": 1768464000000,
        "usageDetails": [ { "modelCode": "search-prime", "usage": 250 }, /* ... */ ] }
    ]
  }
}
```

- 窗口由条目上的 **`unit` + `number` 两个整数字段**决定，二者是 `type` 的同级字段。
  编码见 7.4。**不得按数组下标硬编码。**
- **⚠ 5 小时窗口不带 `nextResetTime`。** 只有周窗口与 `TIME_LIMIT` 带。
  这是产品级约束，见 7.8。
- **三个条目的字段集不同**（4 / 5 / 9 个字段）。解析器必须逐条按 `type` 与 `unit`
  判断，不得假设同构，也不得按下标取值。
- `TOKENS_LIMIT` 只给 `percentage`（已使用百分比），不给原始 token 数；
  `TIME_LIMIT` 反而给 `usage` / `currentValue` / `remaining` 原始计数
  以及按 `modelCode` 分项的 `usageDetails`（`search-prime` / `web-reader` / `zread`）。
- 套餐层级在 `data.level`（实测值 `"lite"`），**没有 `planName` 字段**。
- 成功时 `msg` 为 `"操作成功"`，与错误时同名字段共用，仍不可用于判断语义。
- `data` 可能缺失，此时 `limits` 直接挂在根对象上。现有插件有这条回退逻辑，
  解析器必须照做。
- 1.0 只展示 `TOKENS_LIMIT` 的两个窗口；`TIME_LIMIT`（月度 MCP/联网检索次数）不展示。
- ✅ Authorization：**裸 key 与 `Bearer <key>` 两种写法都可用**，返回结构完全一致。
  现有插件用裸 key。QuotaDock 采用裸 key 与现有实现保持一致，
  但 401 提示文案不必引导用户检查前缀——两种都不会因前缀而失败。
- 参考实现：智谱官方 Claude Code 插件仓库 `zai-org/zai-coding-plugins`
  的 `glm-plan-usage`。厂商自己提供同类查询，说明程序化读取自身额度属于预期用法。

智谱错误态（**已实测，两个站点行为一致**）：

| 情形 | HTTP | `body.code` | `body.msg` | fixture |
| --- | --- | --- | --- | --- |
| 凭据无效或过期 | **200** | `401` | 令牌已过期或验证不正确 | `zhipu/error-invalid-key-{cn,global}.json` |
| 不带 Authorization 头 | **200** | `1001` | Header 中未收到 Authorization 参数 | `zhipu/error-missing-auth-{cn,global}.json` |

这是本次侦察最重要的发现，详见 7.3。另外两点：

- `body.msg` **按站点本地化**（国内站中文、国际站英文）。适配器不得解析 msg 判断语义，
  只能依据 `code`。msg 仅可用于诊断日志。
- `body.code` 是**数字**。与 Kimi 的字符串 code 冲突，见下。

**Kimi Code — 端点与错误态已实测，凭据类型是主要变数**

- `GET https://api.kimi.com/coding/v1/usages`
- `Authorization: Bearer <token>`、`Accept: application/json`
- 响应：

```jsonc
{
  "usage": {                       // 推测为长窗口（订阅激活日起每 7 天）
    "limit": "100",
    "remaining": "74",
    "resetTime": "2026-02-11T17:32:50.757941Z"   // ISO8601 UTC
  },
  "limits": [
    { "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },  // 300 分钟 = 5 小时
      "detail": { "limit": "100", "remaining": "85", "resetTime": "..." } }
  ],
  "user": { "membership": { "level": "LEVEL_INTERMEDIATE" } }
}
```

- ✅ **凭据类型已实测确认为说法 B：静态 `sk-kimi-*` API Key，直接作 Bearer 可用。**
  `quota-secrets` 采用静态 Key 模型，**不需要 token 刷新流程**。
  两条独立证据：
  1. 用 Kimi Code 控制台的 `sk-kimi-*` key（72 字符）请求返回 HTTP 200。
  2. **接口在成功响应里自报鉴权方式**：`authentication.method == "METHOD_API_KEY"`、
     `authentication.scope == "FEATURE_CODING"`。
  说法 A（OAuth + `auth.kimi.com` 刷新）在本项目场景下不成立，
  `~/.kimi/credentials/kimi-code.json` 那条路径仅适用于 kimi CLI 登录用户，
  不是本接口的唯一凭据来源。
- 实测响应比社区资料记载的丰富得多，除 `usage` / `limits` / `user` 外还有
  `parallel.limit`（并发上限）、`authentication`、`subType`、`totalQuota`、
  `boosterWallet`（加油包钱包，含币种与金额）、`domain`。
  1.0 只消费 `usage` 与 `limits`，其余字段按 12 节的规则**原样保留、不解析**。
- `usage` 实测同时提供 `limit` / `used` / `remaining` 三者，
  因此 `used = limit - remaining` 的推导只是兜底路径，不是主路径。
  `limits[].detail` 只给 `limit` / `remaining`，此时才需要推导。
- 注意区分两类额度：本端点是 **Kimi Code 订阅套餐额度**；
  `GET https://api.moonshot.ai/v1/users/me/balance` 是 **Moonshot 开放平台 API 余额**
  （`available_balance` / `voucher_balance` / `cash_balance`，单位 USD），两者互不相通。
  1.0 只做前者，避免在 UI 上混淆。
- **窗口映射已由现有插件确认**：顶层 `usage` 对应**长窗口（7 天）**；
  短窗口是 `limits[]` 中 `WindowSeconds == 5 小时` 的那一条。
  现有插件**按实际时长匹配，不按数组下标**，QuotaDock 必须照做——
  `limits` 的顺序与条目数都没有保证。
- 其它由现有插件确认的解析细节：
  - `detail` 可能缺失，此时字段直接挂在 limit 条目上，需回退。
  - 额度值可能给 `used`，也可能只给 `remaining`，后者需按 `used = limit - remaining` 推导。
  - **重置时间的字段名不稳定**，现有插件依次尝试
    `reset_at` / `resetAt` / `reset_time` / `resetTime` 四种写法。
  - 条目可能带 `name` 或 `title` 作为显示名。
  - `limit` / `remaining` 在 JSON 里是字符串型数字，现有插件做了字符串到整数的强制转换。

Kimi 错误态（**已实测**）：状态码语义正常（真 401），但同一端点有两种错误体形态。

| 情形 | HTTP | 响应体 | fixture |
| --- | --- | --- | --- |
| token 无效 | 401 | gRPC 风格：`{"code":"unauthenticated","details":[{"debug":{"reason":"REASON_INVALID_AUTH_TOKEN"}}]}` | `kimi/error-invalid-token.json` |
| 不带 Authorization 头 | 401 | OpenAI 风格：`{"error":{"message","type"}}` | `kimi/error-missing-auth.json` |

- 两种形态没有公共字段，适配器必须都能解析，不能只认其中一种。
- **`code` 在 Kimi 是字符串**（`"unauthenticated"`），在智谱是数字（`401` / `1001` / `200`）。
  共用一个 `code: i64` 的错误结构会在 Kimi 上反序列化失败。见 7.3。

### 7.3 错误表达方式三家不一致（已实测）

> 本节替换了早先「智谱团队版缺 org/project 时返回 200 + 空 limits」的记载。
> 实测表明真实情况覆盖面更广：**智谱这个端点在任何错误下都返回 HTTP 200**，
> 与是否团队版、是否带 org/project 无关。

| 厂商 | 鉴权失败时的 HTTP | 错误信息载体 | 能否用状态码分类 |
| --- | --- | --- | --- |
| DeepSeek | 401 | JSON 或**纯文本**（取决于失败原因） | 可以 |
| Kimi Code | 401 | 两种不同形态的 JSON | 可以 |
| 智谱 Coding Plan | **200** | `body.code` | **不可以** |

由此产生四条硬性要求：

1. **每个厂商适配器自带错误分类器。** 不得在核心层共用一套
   「`status >= 200 && status < 300` 即成功」的判断。对智谱而言这个判断恒为真，
   会把鉴权失败当成成功，进而渲染成 `0%` 或空白——正是 4.4 明令禁止的行为。
2. **不得假设错误响应是 JSON。** DeepSeek 缺 Authorization 头时返回纯文本。
   解析失败必须与鉴权失败区分开，不能笼统归为「接口变化」。
3. **不得解析 `msg` / `message` 文本判断语义。** 智谱的 msg 按站点本地化，
   国内站中文、国际站英文。文本只能进诊断日志。
4. **`code` 字段的类型跨厂商不一致。** 智谱是数字，Kimi 是字符串。
   反序列化时各自定义类型，不共用。

**智谱的空 limits 情形依然成立且依然重要**：当 `code=200` 且 `success=true`
但 `data.limits` 为空数组时，必须映射为「配置不完整」错误，禁止显示 `0%` 或空白。
团队版缺少 `Bigmodel-Organization` / `Bigmodel-Project` 是已知触发条件之一，
是否还有其它触发条件待实测。对应 fixture：`zhipu/empty-limits-cn.json`。

### 7.4 窗口语义不统一

两家表达窗口的方式完全不同，且都不能按数组下标假设。

**Kimi Code**（字段名已实测确认）：

```jsonc
"window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" }   // 300 分钟 = 5 小时
```

`timeUnit` 是字符串，按是否含 `MINUTE` / `HOUR` / `DAY` 换算。现有插件还会在
`window` 缺失时回退到条目本身与 `detail`，解析器应保留这层容错。
顶层 `usage` 不带窗口声明，它对应哪个周期仍需与控制台比对。

**智谱**（来自现有插件实现）：

```jsonc
{ "type": "TOKENS_LIMIT", "unit": 3, "number": 5, ... }   // unit=3 小时, number=5 → 5 小时
{ "type": "TOKENS_LIMIT", "unit": 6, "number": 1, ... }   // unit=6 周,   number=1 → 1 周
```

`unit` 是**整数编码**，实测观测到三个取值：

| `unit` | 含义 | `number` | 出现于 | 状态 |
| --- | --- | --- | --- | --- |
| 3 | 小时 | 5 | `TOKENS_LIMIT` | ✅ 已确认 |
| 6 | 周 | 1 | `TOKENS_LIMIT` | ✅ 已确认 |
| 5 | 疑似「月」 | 1 | `TIME_LIMIT` | ⚠ **未确认** |

`unit=5` 只出现在月度 MCP/联网检索条目上，据此推测为「月」，但**推测不进换算表**。
代码中以 `ZHIPU_UNIT_UNCONFIRMED` 显式登记，换算时返回 `null`。

**遇到未确认或未知的 `unit` 必须解出「窗口未知」并拒绝显示该条目，不得折算成 0**
——这正是 4.4 禁止的那类静默降级。由于 1.0 不展示 `TIME_LIMIT`，`unit=5`
当前不影响功能，但编码表必须保持诚实，避免将来接入时踩坑。

因此通用模型不应出现 `five_hour` / `seven_day` 这类字段名。应使用
`window { duration, unit }` 描述，由 provider 填充，UI 按实际时长渲染文案；
无法解出窗口时该条目必须表达为错误而不是零值。

### 7.4.1 智谱 5 小时窗口没有重置时间（产品级约束）

实测确认：智谱 `TOKENS_LIMIT` 的 5 小时窗口条目**不包含 `nextResetTime`**，
只有周窗口与 `TIME_LIMIT` 包含。

这与 5.1 承诺的详情窗字段冲突——那里写了「额度重置时间」是统一展示项。
处理方式：

- **不得编造。** 不能用「上次重置 + 5 小时」推算，滚动窗口的起点并不是固定的。
- **不得留空白。** 空白会被读成「没有重置时间」而不是「接口没给」。
- 详情窗对该条目显示「重置时间：接口未提供」，与 4.4 的失败态枚举保持一致。
- 5.1 的「额度重置时间」需改为**接口支持时**展示，与其它可选字段同等处理。

统一模型中 `quotas[].reset_at` 因此必须是可选字段，且 UI 需要区分
「未提供」与「尚未获取」两种状态。

### 7.5 站点与区域是新增维度

原计划未考虑国内站与国际站的区分，但两家都存在：

- 智谱：`open.bigmodel.cn`（国内）与 `api.z.ai`（国际）
- Kimi：`platform.kimi.ai` 与 `platform.kimi.com` 的 API Key **互不通用**，
  用错平台的 Key 会直接返回 401

因此：

- 配置 schema 中每个厂商需要 `site` 字段（枚举，含 `schema_version` 迁移默认值）。
- 设置界面需要站点选择项。
- 401 的用户提示中必须包含“检查站点选择是否与 Key 来源一致”。
- 端点 host 由 `site` 决定，不允许用户填任意 URL（避免凭据被发往第三方，见 9.3）。

### 7.6 数据表达差异对模型的要求

| 维度 | Kimi Code | 智谱 | DeepSeek |
| --- | --- | --- | --- |
| 额度表达 | 原始 `limit` / `remaining`（字符串型数字） | `percentage`（数字） | 不适用 |
| 重置时间 | ISO8601 UTC 字符串 | epoch 毫秒 | 不适用 |
| 金额 | 不适用 | 不适用 | 十进制字符串 |
| 鉴权失败的 HTTP | 401 | **200** | 401 |
| 错误码载体 | `code`（**字符串**） | `body.code`（**数字**） | HTTP 状态码 |
| 错误体格式 | 两种 JSON 形态 | 单一 JSON 形态 | JSON **或纯文本** |

统一模型必须同时容纳“原始值”和“仅百分比”两种情形。详见 9.3 的字段设计。
错误侧的三行差异说明分类逻辑无法共用，详见 7.3。

### 7.7 合规与稳定性结论

- DeepSeek：官方文档接口，无额外风险。
- 智谱：厂商官方插件使用同一接口，属预期用法；但接口无版本承诺，可能变更。
- Kimi Code：未公开接口，属逆向调用。需要：
  - 在 README 与应用内说明该数据来源为非公开接口，可能随时失效。
  - 该厂商可单独关闭。
  - 严格控制请求频率，不做密集轮询。
  - 若厂商后续提供官方接口，优先切换。
- 三家均只在用户自有凭据下查询用户自己的额度，不涉及抓取他人数据。

## 8. 建议技术路线

> 状态：建议方案，尚未正式批准。

### 8.1 总体方案

- 核心语言：Rust
- 桌面外壳：Tauri 2
- 设置及详情界面：React + TypeScript
- 网络访问：Rust HTTP 客户端
- 序列化：Serde
- 异步运行时：Tokio
- 本地非敏感设置：平台配置目录中的版本化配置文件
- 敏感凭据：操作系统原生安全存储

### 8.2 选择理由

- Rust 核心可以在三端共享。
- Tauri 使用系统 WebView，常驻体积通常低于捆绑完整 Chromium 的方案。
- Tauri 提供托盘、窗口、自动启动、更新和多平台打包能力。
- 需要时可以从 Rust 调用 Win32、AppKit/Swift 桥接或 Linux 原生库。
- 核心层可独立测试，不依赖 GUI 或 Tauri。

### 8.3 Tauri 在 Linux 的已知代价与约束

8.2 的“系统 WebView 体积低”在 Windows（WebView2）与 macOS（WKWebView）成立，
但 Linux 使用 WebKitGTK，存在版本碎片、Wayland 下渲染问题、常驻内存偏高等情况。
对一个只显示若干数字的常驻工具，这是主要成本来源。

因此附加两条硬性约束：

1. **空闲时不得常驻 WebView。** 详情窗与设置窗按需创建、关闭即销毁，后台仅保留
   Rust 服务与托盘。该约束进入 9.节的架构边界与 14.4 的资源目标。
2. **阶段 B 与阶段 C 之间设置内存测量检查点，具有否决权。** 三端实测空闲常驻内存，
   若超出下表阈值，则把详情窗降级为原生绘制（托盘菜单直接渲染，或使用
   egui / Slint 之类的轻量原生窗口），而不是等到发布阶段才发现。

**阈值（阶段 B.5 前先定，避免测完再找理由）**

| 场景 | Linux | Windows / macOS | 说明 |
| --- | --- | --- | --- |
| 空闲（窗口已关闭，仅托盘 + 后台刷新） | ≤ 60 MB | ≤ 40 MB | **这是唯一有否决权的指标** |
| 详情窗打开时峰值 | ≤ 250 MB | ≤ 200 MB | 超出记录但不否决 |
| 空闲 CPU（60 秒均值） | < 0.5% | < 0.5% | 超出记录但不否决 |

只有第一行有否决权，因为它直接检验 8.3 的第 1 条约束是否真的成立：
**WebView 若真的被销毁**，空闲驻留就只剩 Rust 进程与托盘，几十 MB 量级；
**若没被销毁**，WebKitGTK 会把它推到 100 MB 以上。这两种情况的差距足够大，
不会因测量噪声而误判。

阈值刻意在测量之前写定。测完再定阈值等于没有检查点。

### 8.4 不建议的主路线

Electron：

- 对常驻小工具而言安装体积和内存成本偏高。
- 捆绑 Chromium 增加更新和安全维护范围。

纯原生三套应用：

- 三个平台体验最佳，但会形成三套业务逻辑和更高维护成本。
- 可在 Tauri 无法满足特定系统栏体验时，局部使用原生模块，而不是整体拆成三套。

Qt/C++：

- 可以复用少量现有 C++ 解析思路。
- 但跨平台凭据、现代系统栏体验、安装更新和前端布局仍需重新实现。
- 在当前目标下，综合收益不如 Rust 核心加轻量桌面外壳。

## 9. 建议代码边界

建议的逻辑结构：

```text
QuotaDock/
├── apps/
│   └── desktop/              Tauri 桌面应用与前端
├── crates/
│   ├── quota-core/           统一数据模型、刷新调度、缓存
│   ├── quota-providers/      Kimi、DeepSeek、智谱适配器
│   ├── quota-secrets/        系统安全凭据抽象
│   └── quota-platform/       系统栏、启动和平台能力
├── tools/
│   └── phase0-probe/         阶段 0 探测器（Node，零依赖，一次性工具）
├── docs/
│   ├── architecture/
│   ├── product/
│   └── testing/
├── fixtures/                 去敏后的接口响应样本 + MANIFEST.json（provenance）
└── PROJECT_PLAN.md
```

此结构仅表达边界，不代表必须一次创建所有目录。

`tools/phase0-probe/` 是阶段 0 的一次性工具，用 Node 写以避免在技术路线批准前
引入 Rust 依赖。它不是产品代码，阶段 B 之后只保留其 fixture 产出与
「每适配器自带错误分类器」这一结论；正式实现走 Rust HTTP 客户端。

### 9.1 核心层不得依赖 GUI

`quota-core` 和 `quota-providers` 不得依赖 Tauri、React 或具体系统窗口。
应能通过命令行测试读取 fixture 并输出统一额度快照。

`quota-secrets` 必须提供内存后端，使核心测试可在无桌面会话的 CI 中运行。

### 9.2 厂商适配器

每个厂商适配器负责：

- 构造请求，端点 host 由配置中的站点枚举决定。
- 使用调用方提供的凭据。
- **自带错误分类器**：把「HTTP 状态码 + 响应体」映射为统一的错误类别。
  这一步不得由核心层统一实现，三家的错误表达方式不兼容，见 7.3。
- 解析厂商响应。
- 转换为统一数据模型，包括时间与金额的归一化。
- 对鉴权、限流、接口变化、缺少字段和空额度列表返回结构化错误。

厂商适配器不得：

- 自行把凭据写入磁盘。
- 直接更新 UI。
- **仅凭 HTTP 状态码判定成败**（对智谱恒为 200，判定必然错误）。
- **假设错误响应一定是 JSON**（DeepSeek 缺凭据时返回纯文本）。
- **解析 `msg` / `message` 文本判断语义**（智谱按站点本地化）。
- 静默把解析失败转换成 0。
- 把“成功但无数据”当作有效数据。
- 在日志中输出 Authorization 请求头。
- 接受用户自定义的任意 base URL。

### 9.3 统一额度快照

根据 7.6 的差异调整后的概念模型：

```text
ProviderSnapshot
  provider_id            稳定内部 ID
  site                   国内 / 国际
  display_name
  fetched_at             UTC
  status
  quotas[]
    window               { duration, unit }        由 provider 填充，不写死 5h/7d
    used_percent         可选，派生或直接来自接口
    used                 可选，原始值
    limit                可选，原始值
    unit                 可选，token / request / 次
    reset_at             可选，UTC
  balances[]
    items[]              { kind, currency, amount }
                         kind 例：total / granted / topped_up / voucher / cash
                         amount 使用十进制类型，不用浮点
  error
    category
    message_key          本地化键，不是已渲染字符串
    message_params
    diagnostic_code
```

三点变化及理由：

1. `quotas` 同时保留百分比与原始值：Kimi 给原始数，智谱给百分比，二者都要能表达。
   `used_percent` 在只有原始值时由核心层派生，不在 provider 层各算各的。
2. `balances` 改为通用条目数组：`granted` / `topped_up` 是 DeepSeek 特有语义，
   直接进通用结构会在接入第四家时污染模型。
3. `error` 改为本地化键加参数：原设计的 `user_message` 是已渲染字符串，会迫使核心层
   知道当前界面语言，与 9.1 的分层冲突。

日期时间在核心层统一存储为 UTC，显示时按用户系统时区转换。厂商侧的本地时区
（例如按北京时间对齐的周窗口）由 provider 层完成转换并记录来源，不在 UI 层推测。

## 10. 安全与隐私

### 10.1 凭据

- Windows：Credential Manager
- macOS：Keychain
- Linux：Secret Service

配置文件只保存凭据引用，不保存凭据正文。

Linux 无可用 Secret Service 时（未安装 gnome-keyring / kwallet、keyring 未解锁、
无桌面会话）采用**失败关闭**：不保存凭据，明确提示缺少的组件与安装方式，
应用其余功能仍可运行。不实现自建加密文件后备，避免自行设计密钥管理。

若 7.2 的 Kimi 凭据实测结果为 OAuth 方案，则 `quota-secrets` 需要额外支持：

- 保存 refresh token 与 access token 及过期时间。
- 刷新失败与 refresh token 失效的区分与用户提示。
- 刷新操作的并发保护，避免多个刷新任务互相覆盖。

### 10.2 日志

日志允许记录：

- 厂商 ID 与站点
- HTTP 状态码
- 错误类别
- 请求耗时
- 解析失败字段名
- 应用版本和操作系统版本

日志禁止记录：

- API Key/Token
- Authorization 请求头
- 原始凭据对象
- 完整接口响应
- 用户主目录中的无关文件路径

日志文件位于各平台标准日志目录，按大小轮转，总量设上限，默认保留最近若干份。
6.1 的诊断信息导出从日志中提取，导出前再做一次脱敏。

### 10.3 网络

- 只允许 HTTPS，明文 `http://` 在附加凭据之前就拒绝。
- 端点 host 来自站点枚举，不接受用户自定义 URL。
- 默认仅访问已启用厂商的官方接口和更新服务。
- 不因厂商接口失败回退到第三方中转站。
- 刷新请求要有超时、取消和合理的重试策略。
- 鉴权失败不自动密集重试，并在提示中包含站点选择检查（见 7.5）。
  注意：该规则**不能实现为「HTTP 401/403 时不重试」**。智谱鉴权失败时返回
  HTTP 200，按状态码写的退避逻辑对它完全失效。重试决策必须消费适配器分类器的
  输出类别，而不是原始状态码。
- 限流遵循退避策略。同上，判定依据是分类结果而非状态码。
  智谱的限流如何表达尚未确认（状态码恒为 200，body.code 取值未知），
  在实测前不得假设它会返回 HTTP 429。

### 10.4 缓存

- 只缓存额度、余额、重置时间和更新时间。
- 缓存不得包含凭据或 Authorization 信息。
- 读取失败时可以显示最后成功数据，但必须标明数据时间和“非最新”状态。

## 11. 刷新策略

建议默认值：

- 自动刷新：**20 分钟**（原定 10 分钟对 5 小时窗口过密，且对未公开接口不必要地增加
  请求量）
- 用户可选范围：5–1440 分钟
- 每个 provider 另有各自的最小间隔下限保护，用户设置低于该下限时按下限执行
- 启动后短延迟刷新，避免系统登录时立即竞争网络
- 手动刷新绕过下一次计划时间，但仍防止并发重复请求
- 多个厂商可以并发查询
- 单个厂商失败不得阻止其他厂商更新

补充规则：

- 详情窗未打开时降频。
- 系统离线或休眠时不发起请求。
- 应用休眠唤醒、网络恢复或凭据更新后重新安排刷新，并加入抖动，避免请求风暴。

## 12. 配置与兼容

- 配置文件必须包含 `schema_version`。
- 配置升级使用显式迁移，不假设旧字段永远存在。
- 未识别字段应尽量保留，避免降级版本破坏配置。
- 各厂商使用稳定的内部 ID，不使用可翻译显示名作为键。
- 站点字段为枚举，迁移时给出明确默认值。
- 现有 TrafficMonitor 插件凭据迁移属于后续讨论项，不在第一阶段默认读取。
  该插件把凭据存在 Windows 凭据管理器，目标名如下，供将来实现一次性手动导入时参考
  （见 18.6，1.0 不做自动迁移）：

  | 厂商 | 当前目标名 | 旧目标名 |
  | --- | --- | --- |
  | Kimi | `TrafficMonitor.AIQuotaMonitor.KimiApiKey` | `TrafficMonitor.KimiQuota.ApiKey` |
  | DeepSeek | `TrafficMonitor.AIQuotaMonitor.DeepSeekApiKey` | `TrafficMonitor.KimiQuota.DeepSeekApiKey` |
  | 智谱 | `TrafficMonitor.AIQuotaMonitor.ZhipuApiKey` | `TrafficMonitor.KimiQuota.ZhipuApiKey` |

  该插件自身已实现「读旧目标名 → 写新目标名」的静默迁移，这个模式可以借鉴。

## 13. 开发阶段与验收标准

### 阶段 0：接口侦察与凭据模型确认 —— ✅ 已完成（2026-07-26）

> 三家的成功路径与错误路径均已用真实凭据实测通过，全部退出标准满足。
> 结论见第 7 节，fixture 见 `fixtures/`，可进入阶段 A。

目标：

- 消除唯一能推翻技术路线与凭据模型的不确定性。

工具见 `tools/phase0-probe/`，产物见 `fixtures/`，运行说明见
`docs/testing/phase0.md`。

**退出标准达成情况：**

| 退出标准 | 状态 |
| --- | --- |
| 6.1 三家「必须实现」项均有可验证数据来源 | ✅ 三家成功响应均已实测取得 |
| `MANIFEST.json` 中 `mustReplaceWithProbed` 条目全部替换 | ✅ 已全部替换为实测数据 |
| 凭据模型确定，`quota-secrets` 接口形状可定稿 | ✅ 三家统一为静态 Key，无刷新流程 |
| 不可得项完成范围调整 | ✅ 无不可得项，1.0 范围不变 |

**关键结论：**

- ✅ **Kimi 凭据类型 = 静态 `sk-kimi-*` API Key**，接口自报
  `authentication.method == "METHOD_API_KEY"`。`quota-secrets` 不需要 token 刷新，
  三家可以共用同一套静态凭据抽象。这是原先唯一的阻塞项。
- ✅ **智谱裸 key 与 `Bearer` 两种写法都可用**，返回结构完全一致。
- ✅ **智谱错误时恒返回 HTTP 200**，错误码在 `body.code`。这条推翻了侦察阶段的
  记载，已波及 4.4、7.3、9.2、10.3、14.1。
- ✅ **智谱 5 小时窗口不提供重置时间**，构成产品级约束，见 7.4.1，已回改 5.1。
- ✅ 智谱窗口由 `unit` + `number` 区分；`unit=5` 为新观测取值，含义未确认，
  按「窗口未知」处理。
- ✅ Kimi 顶层 `usage` = 长窗口，短窗口靠实际时长匹配而非数组下标。
- ✅ DeepSeek 金额为十进制字符串，`balance_infos` 可含多币种。

**刻意未做（记录在案，非遗漏）：**

- 限流响应形态：三家均未实测，因为不应主动触发限流。DeepSeek 与 Kimi 可按
  HTTP 429 分类；智谱因状态码恒为 200，其限流表达未知，故不构造该 fixture。
  留待金丝雀测试（14.2）在真实触发时捕获。
- 智谱 `unit=5` 的确切含义、`TIME_LIMIT` 的完整语义：1.0 不展示该条目，不阻塞。
- 智谱团队版 `Bigmodel-Organization` / `Bigmodel-Project` 路径：无团队账号，未验证。
  `empty-limits-cn.json` 为手工构造，形态已由实测的错误响应佐证。

### 阶段 A：需求与架构冻结 —— ✅ 已完成（2026-07-26）

目标：

- 明确三端显示方式。
- 批准技术路线。
- 确定 1.0 范围和非目标。
- 确定安全与隐私规则。

交付物：

- ⬜ 本计划的批准版本（需你确认 18 节各项）。
- ✅ 三个平台的低保真界面草图 → [`docs/product/ui-sketches.md`](docs/product/ui-sketches.md)
- ✅ 统一数据模型说明 → [`docs/architecture/data-model.md`](docs/architecture/data-model.md)
- ✅ 厂商接口和错误语义清单 → [`docs/architecture/provider-contracts.md`](docs/architecture/provider-contracts.md)

退出标准：

- ✅ 没有会改变整体技术路线的未决问题。阶段 0 已消除凭据模型这个最大变数：
  三家统一为静态 Key，`quota-secrets` 无需刷新流程。
- ✅ 第一开发平台：先做无 GUI 核心，首个 GUI 平台 Windows（2.1）。
- ✅ macOS 菜单栏摘要策略：固定一个主厂商，不做轮播（2.1）。
- ✅ Linux 首批支持矩阵：Ubuntu 24.04 GNOME + KDE Plasma（2.1）。
- ✅ **逐端写明紧凑摘要的呈现介质**（见 5.1.1 与草图第 1 节）：
  Windows 动态数字图标 + tooltip；macOS 菜单栏文字；Linux 图标 + tooltip。

### 阶段 B：共享核心与失败优先测试 —— ✅ 已完成（2026-07-26）

目标：

- 先建立解析失败测试，再实现最小解析逻辑。
- 在无 GUI 环境完成统一数据快照。

交付物：

- ✅ Rust workspace 的最小结构：`quota-core` / `quota-providers` / `quota-secrets`。
- ✅ 阶段 0 产出的 fixture 全量接入（测试直接读 `fixtures/`，不复制一份）。
- ✅ 厂商适配器契约测试 → `crates/quota-providers/tests/contracts.rs`，
  与 `tools/phase0-probe/providers.test.mjs` 逐条对应。两边测同一批 fixture，
  任何一边的行为漂移都会立刻暴露。
- ✅ 命令行诊断程序 → `cargo run -p quota-providers --example diag`。
- ✅ `quota-secrets` 的抽象与内存后端。
  从原阶段 C 提前，因为凭据形态决定适配器签名。
  **阶段 0 已确认三家都是静态 Key，因此不需要刷新流程**——这是本阶段
  最大的工作量削减。
- ✅ 刷新调度 → `quota-core::schedule`。做成**纯决策函数**（输入时间+状态+策略，
  输出决策），不绑异步运行时、不持有定时器，因此全部规则都能用普通单元测试
  覆盖，不需要 sleep 或 mock 时钟。
- ✅ 缓存与迁移 → `quota-core::cache`。缓存结构里**没有任何可以放凭据的字段**，
  这是靠类型而不是靠约定；读出的快照状态一律是 `Stale`，调用方无法误当成
  新鲜数据。
- ✅ 真实平台后端 → `quota-secrets::platform`（Credential Manager / Keychain /
  Secret Service），在默认关闭的 `platform` feature 后面。
  **本机构建即失败**（WSL 缺 `libdbus-1-dev`），验证由三端 CI 承担，见 15 节。

退出标准：

- ✅ **所有 fixture 能得到预期数据或结构化错误。**
  由 `cargo run -p quota-providers --example diag` 逐份验证，14 份全部通过。
- ✅ 空 limits 响应被正确识别为配置不完整错误（见 7.3），有专门测试。
- ✅ 没有真实 API Key 进入仓库或测试日志（`.gitleaks.toml` + CI 扫描）。
- ✅ 核心测试可在 WSL 运行（56 项 Rust 测试 + 52 项 Node 测试全绿，
  clippy 在 `-D warnings` 下零告警）。CI 配置就绪，待接入远端仓库后验证。
- ✅ GUI 尚未参与核心测试：三个 crate 均不依赖 Tauri / React，
  `quota-secrets` 的平台后端在 feature 后面，默认关闭，
  使核心测试可在无桌面会话的 CI 上跑。

下一步：阶段 B.5 的资源测量检查点。

设计要点全部记录在 [`docs/architecture/data-model.md`](docs/architecture/data-model.md)
与 [`docs/architecture/provider-contracts.md`](docs/architecture/provider-contracts.md)，
代码注释只标注「为什么」，不重复「是什么」。

### 阶段 B.5：资源测量检查点 —— ✅ 已完成（2026-07-26）

目标：

- 在投入三端 UI 之前验证 8.3 的技术前提。

交付物：

- 最小可运行的 Tauri 外壳（托盘 + 一个可开关的窗口）。
- 三端空闲常驻内存与 CPU 实测数据，按 8.3 的阈值表判定。

退出标准：

- ✅ 空闲常驻内存在 8.3 的阈值内 —— **在 1.0 的目标平台上**。
  Windows 27 MB（阈值 40）通过；Linux 221 MB 不通过，该平台已移出 1.0（18.13）。
- ✅ 关闭窗口后 WebView 确实被销毁 —— Windows 关窗后仅比启动时高 10 MB，
  §8.3 第 1 条约束在 WebView2 上完全成立。Linux 上只能做到一半，
  这正是它移出 1.0 的原因。
- ✅ 超出阈值时完成 UI 方案调整决策 → 18.12 的有条件判断已由 Windows 数据
  证实（Tauri 路线保留），后续决策见 18.13。

**这个检查点起到了它该起的作用**：在投入三端 UI **之前**就把 WebKitGTK 的
问题暴露出来，代价是一个最小外壳加两个测量脚本。若等到阶段 D 才发现，
届时已有一整套 React 界面押在上面。

macOS 尚未测量。按 18.2 首个 GUI 平台是 Windows，macOS 待有真机时补测，
不阻塞阶段 C。WKWebView 与 WebView2 同属「系统自带且由厂商维护」的一类，
预期接近 Windows 而非 Linux，但这是推测，仍需实测。

完整数据与适用边界见
[`docs/testing/phase-b5-results.md`](docs/testing/phase-b5-results.md)。
**这些数字只代表 Linux/WebKitGTK，不能外推到另外两端。**

对 8.2 论据的影响：选择 Tauri 的理由之一是「系统 WebView 常驻体积低于捆绑
Chromium」，就 Linux 的稳态空闲而言 221 MB 已进入 Electron 托盘应用的区间，
这条论据**在 Linux 上不再成立**。其余理由（Rust 核心三端共享、托盘/自启/
打包/更新生态、安装体积）不受影响。

测量方法：

- 用 `tools/memcheck/measure.sh` 采样，它按进程树汇总 RSS，
  而不是只看主进程——WebKitGTK 会派生 `WebKitNetworkProcess` 与
  `WebKitWebProcess` 子进程，只测主进程会漏掉大头，把不合格测成合格。
- 采样三个阶段：启动后窗口未开 → 打开窗口 → 关闭窗口后静置 60 秒。
  第三阶段与第一阶段的差值就是「WebView 是否真被销毁」的答案。

环境前提（WSL）：

```bash
sudo apt install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
                    libayatana-appindicator3-dev librsvg2-dev \
                    pkg-config build-essential
```

WSLg 提供了可用的 `DISPLAY` 与 `WAYLAND_DISPLAY`，因此装上依赖后
本机可以真实运行并测量，不必等真机。Windows / macOS 的数据仍需在对应
系统上采集。

### 阶段 C：通用桌面壳 —— ✅ Windows 侧已完成（2026-07-27）

> 目标平台为 **Windows 与 macOS 两端**（Linux 已移出 1.0，见 18.13）。
> Windows 侧全部完成并在真机验证；macOS 待有真机时补验，见下。

已完成：

- ✅ 配置层 → `quota-core::config`。厂商启用/排序/主厂商/站点、刷新间隔、
  主题、语言、代理、开机启动、schema 迁移。
- ✅ 请求构造 → `quota-providers::request`。三家鉴权写法的差异集中在此并
  加了测试，不再只写在文档里。
- ✅ 刷新编排 → `quota-providers::refresh`。网络在 `Fetcher` trait 后面，
  因此失败隔离、缓存回退、凭据缺失处理全部能用假 Fetcher 测试。
- ✅ 诊断信息导出 → `quota-core::diagnostics`。泄漏在结构上不可能：
  只消费类型化数据、不拼接自由文本，另有 scrub 兜底与按 10.2 禁止清单
  扫描输出的测试。
- ✅ 中英文文案目录 → `quota-core::i18n`。21 个键的两版文案，
  测试双向守住完整性；散落在各 provider 的字面量键已收成常量。
- ✅ 单实例锁、日志落盘与轮转、配置与缓存的原子写。
- ✅ 真实 HTTP 客户端 → `quota-providers::http`（native-tls，见 18.14）。
- ✅ 应用状态与命令层 → `apps/desktop/src-tauri`。凭据只进不出，
  保存时立即验证（18.15）。
- ✅ 详情窗与设置窗 → Vite + React 19 + TS。8 项组件测试守住 §4.4 的
  失败态规则，并已逐条验证测试真能抓到回归。
- ✅ 托盘摘要 → `quota-core::summary`（规则，10 项测试）
  + `apps/desktop/src-tauri/tray.rs`（像素）。Windows 动态渲染数字图标
  + tooltip，macOS 菜单栏文字。

- ✅ 开机启动 → `tauri-plugin-autostart`。**已在 Windows 注册表上双向
  实测**：配置为 true 时登录项写入 `HKCU\...\Run`，改回 false 时移除。

**Windows 真机验证**（经 WSL interop 驱动）：完整应用构建、启动、托盘常驻，
空闲 RSS 10 MB（阈值 40），配置与日志落到 AppData 的标准位置，
Credential Manager 后端的往返测试真实执行通过。

> **修正（2026-07-27）**：这次验证用的是不带 `custom-protocol` 的
> `cargo build --release`，也就是开发模式二进制，**详情窗与设置窗的内容
> 其实没有渲染出来过**（窗口里是 `ERR_CONNECTION_REFUSED`）。
> 上面列的托盘与凭据结论不受影响；界面部分到阶段 D 才第一次真正验证。
> 原因与三层防护见 §15.1。

**macOS 待补验**：代码路径已就位（菜单栏文字走 `set_title`，
Keychain 后端在同一个 `platform` feature 下），但**没有真机跑过**。
发布前必须补——否则就是把 Linux 那个教训在 macOS 上再犯一遍。

与 UI 无关的部分已全部完成（含单实例锁与日志轮转）。

待做：设置窗、系统栏图标与详情弹窗。**只针对 Windows 与 macOS。**

目标：

- 三端拥有一致的设置和详情体验。

交付物：

- 设置窗口。
- 厂商启用、排序、主厂商与站点设置。
- 系统安全凭据存储接入。
- 系统栏图标和详情弹窗。
- 手动/自动刷新。
- 单实例锁。
- 开机启动。
- 中英文界面。
- 诊断信息导出。

退出标准：

- Windows、macOS 至少各有一次真实运行验证。（Linux 已移出 1.0，见 18.13。）
- 关闭主窗口后后台刷新正常。
- 退出应用后没有残留进程。
- 重复启动不会产生第二个托盘图标。
- 删除凭据后无法从配置或日志恢复凭据正文。

### 阶段 D：平台专用系统栏体验 —— ✅ Windows 侧已完成（2026-07-27）

> 1.0 只发 Windows（18.13、18.16），因此本阶段只做 Windows 一端。
> 真机验证结果见 `docs/testing/phase-d-windows.md`。

目标：

- 提供符合各平台习惯的紧凑显示。

Windows：

- ✅ 动态渲染的通知区域图标与 tooltip 摘要。
- ✅ **按 DPI 渲染目标尺寸**，不再画一张 32×32 交给系统缩放。
  通知区域在 100/125/150/200% 下要的是 16/20/24/32，其中 20/32 与 24/32
  都不是整数倍，1 像素笔画的点阵字会被重采样摊成半透明。
  已在真机上逐像素确认图标 1:1 到屏幕。
- ✅ Explorer 重启后托盘图标自动恢复，且保留当前内容（`tray-icon` 的
  `TaskbarCreated` 处理用的是最新图标而非初始图标）；应用进程不受影响。
- ✅ 固定任务栏额度条：无边框、不可激活、置顶并定位到通知区域左侧；
  已用自动化脚本确认窗口可见且与任务栏相交。
- ✅ 已启用厂商各占一列，窗口宽度随勾选数量变化。

macOS：**不在 1.0 范围内**（18.16）。以下保留作为拿到 Mac 后的起点：

- 菜单栏主厂商摘要。
- Popover 完整详情。
- Dock 隐藏和登录启动验证。

Linux：**不在 1.0 范围内**（18.13）。

退出标准：

- ✅ 平台特性失败不会导致核心刷新服务崩溃。真机上杀掉并重建 `explorer.exe`
  （托盘所依附的整个 shell），应用与刷新线程存活；另外刷新循环整轮
  `catch_unwind`，单轮 panic 记一条日志后继续下一轮。
- ⏳ 自动隐藏任务栏尚未真机验证。固定栏本身不可激活且不拦截键盘焦点，
  但发布前仍需验证任务栏隐藏/恢复时是否同步移动。
- ✅ 所有显示模式都能通过设置关闭（`appearance.tray`：`percent` /
  `status_only`）。**关掉的是读数，不是警示**——刷新失败、算不出百分比、
  尚未配置在两种模式下都照样标在图标上，否则就成了 §4.4 的
  「看起来一切正常」。

本机测不到、留待有对应硬件时再补的部分（**不得因为「100% 下没问题」
就当作全都过了**，这正是 18.16 推迟 macOS 的同一条理由）：

- 125% / 150% / 200% 缩放：本机是 100%，改系统缩放要注销重登。
  尺寸映射有单元测试，端到端只验过 100% 这一档。
- 多显示器：本机单显示器。「通知区域只存在于主显示器」这条依据
  没有在多显示器机器上验证过。

### 阶段 E：发布工程

目标：

- 形成可验证、可回滚的安装包。

交付物：

- Windows x64 NSIS 安装包。
- macOS Universal 构建与 DMG。
- ~~Ubuntu `.deb`~~ / ~~AppImage~~：Linux 移出 1.0（18.13）。
- GitHub Actions 三平台构建和测试。
- 版本检查与下载页跳转（不含自动更新，见 18.9）。
- 安装、卸载、隐私和故障排查文档，其中说明 Kimi 数据来源为非公开接口。
- 未签名情况下的用户指引（macOS 首次打开方式、Windows SmartScreen 说明）。

退出标准：

- 发布包由对应原生系统构建。
- GitHub Release 的二进制能追溯到准确提交。
- 新版本升级后配置和凭据仍可用。
- 卸载不会误删其他应用凭据或用户文件。

## 14. 测试策略

### 14.1 核心测试

- 数据模型单元测试。
- 每个厂商的响应解析测试。
- **错误分类器测试**：每家的「无效凭据」与「缺 Authorization 头」两类实测 fixture
  都必须被分类为鉴权类错误，而不是成功、也不是解析错误。
  智谱的两份 fixture HTTP 状态码都是 200，这条测试就是防止有人写回状态码判断。
- **非 JSON 响应测试**：`deepseek/error-missing-auth.txt` 必须被识别为鉴权失败，
  适配器不得 panic，也不得把它归为「接口结构变化」。
- 缺字段和接口结构变化测试。
- **成功状态但空额度列表的测试**（见 7.3）。
- 百分比边界测试，包含只有原始值与只有百分比两种输入。
- 十进制金额解析测试（DeepSeek 的字符串金额）。
- 时区和重置时间测试，包含 ISO8601 与 epoch 毫秒两种输入。
- 缓存迁移测试，包含 `site` 字段的默认值迁移。
- 刷新并发和取消测试。

### 14.2 接口金丝雀测试 —— ✅ 已实现

fixture 会随时间与现实脱节，尤其对未公开接口。

实现：`tools/phase0-probe/canary.mjs`

```bash
node tools/phase0-probe/canary.mjs            # 比对，有漂移则退出码 1
node tools/phase0-probe/canary.mjs --update   # 确认变更后刷新 fixture
```

用真实凭据请求真实接口，把响应**结构**与已提交 fixture 的结构比对，
输出差异的字段路径与 JSON 类型。**只报字段名与类型，不报值**，
因此输出可以直接贴进 issue。

设计要点：

- **只比对结构，不比对值。** fixture 里的值是规范化后的假值，比对值只有噪音。
- **字符串长度、数组元素个数不算漂移**，它们随真实数据变化；
  但 JSON 类型本身、以及「内容为整数/小数」这类形态信息必须比对。
- **请求失败不计为漂移。** 网络问题、限流、凭据过期都会导致请求不成功，
  把它们报成「接口变更」是误报。这类情况单独提示并跳过。
- **无凭据时跳过而非失败**，因此可以无条件放进 CI。
- 「字段消失」比「新增字段」严重得多：前者会让解析失败，
  后者按 12 节的规则原样保留即可。输出中对二者分别标注。

CI 中每日定时运行一次（`.github/workflows/test.yml`），
**不在 push / PR 上跑**——那会把凭据暴露给每个 PR，且平白增加对厂商接口的
请求量。接口漂移是以天计的风险，不是以次提交计的。

这是 17.1 最实用的缓解手段，**对智谱尤其必要**：它的端点错误时仍返回 HTTP 200，
接口漂移不会触发任何网络层告警，没有金丝雀就只能等用户报障。

### 14.3 安全测试

- 仓库秘密扫描。
- 日志脱敏测试。
- 诊断导出脱敏测试。
- 凭据删除测试。
- 无安全存储服务时的失败关闭测试。
- 非 HTTPS 地址在附加凭据前即被拒绝的测试。

### 14.4 平台测试

Windows：

- Windows 10/11
- 100%、125%、150%、200% DPI 下的动态图标清晰度
- 单显示器和多显示器
- 重复启动的单实例行为

macOS：

- Apple Silicon 与 Intel（Universal 构建）
- 深色/浅色菜单栏
- 多显示器
- 登录启动
- Keychain 权限提示

Linux：**桌面应用不在 1.0 范围内**（18.13）。

但以下 Linux 测试**继续保留**，它们针对的是核心层而不是桌面应用：

- 核心 crate 在 Ubuntu runner 上的构建与测试（验证 §9.1 的分层要求）
- `quota-secrets` 在 Secret Service 不可用时的失败关闭行为
- 阶段 0 探测器与金丝雀的运行

### 14.5 资源目标

量化阈值见 8.3，在阶段 B.5 测量**之前**已写定。其余定性目标：

- 空闲时不持续占用明显 CPU。
- 空闲时不常驻 WebView 进程。
- 无刷新任务时不进行网络访问。
- 刷新后及时释放临时响应数据。
- 不为系统栏小工具引入完整浏览器运行时捆绑。

## 15. 构建与发布原则

WSL 用途：

- 保存和开发共享源码。
- 运行 Rust 核心测试。
- 运行 Linux 开发构建。
- 阶段 0 的接口实测（无 GUI 依赖）。

**Windows 侧的构建与验证可以从 WSL 驱动。** WSL 的 interop 能直接执行
Windows 程序，因此 `cargo` / `npm` / 测试 / 应用启动都可以在 WSL 里发起、
在 Windows 上真实执行。这条比原先设想的宽——之前误以为「Windows 上的事
必须手动做」，实际只有**交叉编译**做不到，驱动原生工具链完全可行。

已借此验证的事项（都是 WSL 本地做不到的）：

- 完整应用在 Windows 上构建并启动，空闲 RSS 10 MB（阈值 40）。
- **Windows Credential Manager 后端的往返测试真实执行并通过**——
  该测试在 WSL 上会自动跳过，此前只保证了「能编译」。
- 抓到一条 Linux 绿而 Windows 红的用例（文件锁的强制/建议差异），
  CI 的核心测试因此改为双平台矩阵。
- 抓到「**能跑起来但界面是坏的**」这一类：Tauri 靠 `custom-protocol`
  特性而不是 `--release` 区分开发与发布，少了它编出来的发布版窗口会去连
  `localhost:5173`。托盘、内存、路径、凭据后端全部正常，只有点开窗口才露馅
  （§15.1）。

### 15.1 发布构建必须带 `custom-protocol`

Tauri 判定开发/发布看的是 `tauri` crate 的 `custom-protocol` 特性
（`tauri` 的 build.rs：`let dev = !custom_protocol;`），**与 `--release` 无关**。
`cargo tauri build` 会自动加上，手工 `cargo build --release` 不会。

这个坑值得单独写一条，因为它的失败方式特别隐蔽：**托盘完全正常**——
图标、tooltip、菜单、单实例、开机启动、日志落盘、资源占用全部符合预期，
只有打开详情窗才会看到浏览器的「无法访问此页面」。任何只验证托盘的
冒烟测试都会放它过去。

三层防护，缺一不可：

1. `apps/desktop/src-tauri/Cargo.toml` 定义 `custom-protocol` 特性
   （此前压根没定义，`cargo tauri build` 也用不上）。
2. `main.rs` 里的 `compile_error!`：release 构建缺这个特性直接编译失败。
   靠文档提醒不够——这次就是照着自己写的文档踩进去的。
3. CI 的 `shell` job 显式做一次 `--release --features custom-protocol`。

**连带修正**：阶段 B.5 与阶段 C 的 Windows 验证用的都是不带该特性的
`cargo build --release`，所以那两次跑的是开发模式二进制。托盘、内存占用、
配置与日志路径、Credential Manager 后端这些结论不受影响；
**窗口内容是阶段 D 才第一次真正验证的**。

**WSL 验证不了 Linux 的平台凭据存储。** 实测本机既无 `libdbus-1-dev`（构建期需要），
也无运行中的 Secret Service 实现（gnome-keyring / kwallet）。因此
`quota-secrets` 的 `platform` feature 在 WSL 上**构建即失败**，
更谈不上运行验证。

这不是缺陷而是环境边界，应对方式：

- 平台后端放在默认关闭的 feature 后面，核心测试完全不受影响。
- 三端 CI（`platform-secrets` job）是它唯一的验证渠道，
  Linux runner 上先 `apt-get install libdbus-1-dev pkg-config`。
- 往返测试在存储不可用时**自动跳过而非失败**——否则会把
  「环境没装 keyring」误报成「代码有 bug」。
- 真正的运行期验证留到阶段 C 的三端真机运行。

环境搭建注意：本机通过 rustup 安装工具链的下载速度很慢（实测 rustc 组件
约 1MB/30s，整体二十分钟以上），且中断后会留下**有 cargo 而无 rustc、
manifest 缺失**的半损坏工具链，此时 `rustup component add` 也无法修复，
只能删除 `~/.rustup/toolchains/` 下对应目录重装。
最低 Rust 版本为 **1.89**，因为单实例锁用了标准库的 `File::try_lock`。
这条是有意的取舍：抬高 MSRV 换掉一个第三方文件锁 crate（连带三个传递依赖），
对一个处理凭据的应用，少一份供应链风险比省事更重要。
副作用是 Ubuntu 24.04 的 `apt` 源（rustc 1.75）不再够用，只能走 rustup。

WSL 不作为所有平台的最终构建机：

- Windows 安装包优先在 Windows runner 或原生 Windows 环境构建。
- macOS 应用必须在 macOS 环境构建。
- 三端发布建议使用 GitHub Actions 独立 runner。

签名与公证的成本现实：

- macOS 公证需要 Apple 开发者账号（约 99 USD/年）。
- Windows 代码签名证书每年数百美元，未签名会触发 SmartScreen 警告；
  开源项目可考虑 SignPath 或 Azure Trusted Signing 的免费/低价方案。
- 1.0 在未确定上述投入之前，不启用自动更新（见 18.9），改为版本检查 + 下载页，
  并在文档中提供未签名安装的操作指引。

建议首批发布物：

- Windows：NSIS Setup —— **1.0 首发唯一发布物**
- ~~macOS DMG（Universal）~~：推迟到有真机验证时（18.16）
- ~~Linux `.deb` / AppImage~~：移出 1.0（18.13）

## 16. 版本与仓库建议

- QuotaDock 使用独立 GitHub 仓库。
- 现有 AIQuotaMonitor TrafficMonitor 插件保留原仓库和版本线。
- QuotaDock 从 `0.1.0` 开始开发。
- 达到三端 1.0 验收标准后再发布 `1.0.0`。
- 不把未验证的平台二进制标为稳定版。
- Release 必须包含变更说明、支持矩阵和已知限制，
  其中明确列出各厂商数据来源的公开程度。

## 17. 主要风险

### 17.1 厂商接口变化

Kimi Code 使用未公开接口，风险最高；智谱接口无版本承诺；DeepSeek 最稳定。

智谱的「永远返回 HTTP 200」还带来一类**静默失效**风险：接口若改变错误码取值或
在成功响应中改变字段位置，请求层不会报错，只有解析层能发现。这类失效不会
触发任何网络告警，只会表现为额度显示异常。

缓解：

- 厂商适配器隔离，各自带错误分类器（9.2），一家的错误格式变化不波及其它两家。
- 保留去敏 fixture，provenance 记录在 `fixtures/MANIFEST.json`。
- 对缺字段与空列表返回明确错误。
- 不让单个厂商失败影响其他厂商。
- 金丝雀测试（14.2）定期校验 fixture 与现实的一致性。**对智谱尤其必要**，
  因为它的失效不会体现在状态码上。
- 每个厂商可单独关闭。

### 17.2 接口可得性与合规

缓解：

- 阶段 0 先于编码完成实测与条款确认。
- 只在用户自有凭据下查询用户自己的额度。
- 控制请求频率，默认间隔 20 分钟且带下限保护。
- 在 README 与应用内标明 Kimi 数据来源为非公开接口。
- 厂商提供官方接口后优先切换。

### 17.3 Linux 桌面碎片化与 WebView 成本 —— 1.0 内已消解

**本风险在 1.0 范围内已不存在**：Linux 桌面应用移出 1.0（18.13）。
阶段 B.5 的检查点起了它该起的作用——在投入三端 UI **之前**就把问题暴露了，
而不是等到发布前。

1.0 之后重新评估 Linux 时，本条重新生效，缓解措施仍是：

- 明确首批支持矩阵。
- 系统托盘失败时提供降级模式。
- 不宣称支持所有桌面环境。
- **额外**：先解决 221 MB 的常驻内存，否则重蹈覆辙。

### 17.4 Windows 任务栏集成

任务栏贴靠条无论走置顶无边框窗口还是 AppBar 注册，都只是“看起来像”任务栏集成，
且验证矩阵（Win10/11 × 四档 DPI × 多显示器 × 自动隐藏 × 任务栏位置 × Explorer 重启）
规模超过核心层本身。

缓解：

- 固定栏只使用公开 Win32 窗口定位，不注入 Explorer。
- 通知区域图标始终保留为设置、刷新和退出入口。
- 用自动化验收检查固定栏可见、尺寸合理且与任务栏相交。
- 发布前补测 Win10/11、高 DPI、多显示器、自动隐藏与 Explorer 重启。

### 17.5 macOS 签名和公证

缓解：

- 1.0 不依赖自动更新，降低对签名链的硬性要求。
- 在发布阶段前确认是否投入 Apple 开发者账号。
- CI 中不保存明文签名凭据。
- 未签名开发构建与正式发布包明确区分，并提供首次打开指引。

### 17.6 凭据泄漏

缓解：

- 系统安全存储。
- 日志与诊断导出脱敏自动测试。
- 提交前秘密扫描。
- fixture 必须使用人工构造或去敏数据。
- 端点 host 固定为站点枚举，凭据不会被发往用户输入的任意地址。

## 18. 决策记录

> **全部 11 项已于 2026-07-26 确认，采纳建议立场。** 结论已转入第 2 节
> 「已确定事项」。本节保留每项的**理由**——将来若要推翻某条决策，
> 先看这里的理由是否仍然成立，而不是凭印象重议。

**18.1 是否批准 Rust + Tauri 2 + React/TypeScript**
建议批准，附带 8.3 的两条约束与阶段 B.5 的内存检查点。

**18.2 第一开发平台**
建议先做无 GUI 核心。WSL 是现成环境，且核心层承载最大不确定性。
首个 GUI 平台选 Windows。

**18.3 macOS 菜单栏默认显示**
建议固定一个主厂商，点击查看全部。不做轮播（理由见 5.3）。

**18.4 Windows 1.0 是否必须包含任务栏贴靠额度条**
~~原结论：建议不包含，移出 1.0。~~

**2026-07-28 修订：包含，并作为 Windows 默认形态。** 用户验证表明通知区域
图标会被系统折叠，无法满足“无需展开就能看见额度”的核心体验。实现采用独立
无边框窗口贴靠通知区域左侧，不注入 Explorer；托盘继续作为操作入口。

**18.5 Linux 1.0 支持范围** —— ⚠ 已被 18.13 取代（2026-07-26）
原结论：只承诺 Ubuntu 24.04 GNOME 与 KDE Plasma。
现结论：**1.0 不发布 Linux 桌面应用**。原因是阶段 B.5 实测出的常驻内存，
不是支持矩阵定得不对。

**18.6 是否从现有 TrafficMonitor 插件迁移 Windows 凭据**
建议 1.0 不做自动迁移。自动读取另一应用的凭据存储，用户信任成本高于收益。
可提供一次性手动导入。

**18.7 Windows 首发安装格式**
建议 NSIS。MSI 的价值主要在企业 GPO 部署，对本产品用不上，
而 NSIS 对每用户安装更友好。

**18.8 macOS 首发架构** —— ⏸ 暂不适用（见 18.16）
原结论：直接 Universal。该结论在 macOS 重新进入发布范围时仍然有效，
但 1.0 首发不含 macOS，因此暂时搁置。

**18.9 1.0 是否启用自动更新**
建议只做版本检查 + 打开下载页。自动更新需要签名密钥、manifest 托管与回滚验证，
且 macOS 未公证时自更新体验很差。在签名投入确定之前，自动更新是负资产。

**18.10 许可证**
建议 Apache-2.0（含专利授权条款，Rust 生态惯例）。
若希望阻止闭源二次分发可选 GPL-3.0，但对工具类项目收益有限。

**18.12 阶段 B.5 否决条件在 Linux 上触发后如何处置** —— ✅ 判断已由 Windows 数据证实

实测结果见 [`docs/testing/phase-b5-results.md`](docs/testing/phase-b5-results.md)。
Linux/WebKitGTK 关窗后稳态 221 MB，超出 60 MB 阈值 3.7 倍，且是**固定开销
不是泄漏**（四周期完全持平）。`WebKitWebProcess` 确实被销毁，但
`WebKitNetworkProcess`（47 MB）常驻、主进程多出的 122 MB 不归还。

**结论：不改技术路线，Linux 的否决记为「有条件」，待 Windows 数据后复议。**

理由：

1. **只有一端数据，且失败的这端不是首个开发平台。** 按 18.2，首个 GUI 平台
   是 Windows，用的是 WebView2——进程模型与内存归还行为和 WebKitGTK 完全不同。
   拿最后才做的那一端去否决整体 UI 架构，方向是反的。
2. §8.3 的否决规则是**按三端测量设计**的，用单端数据执行它属于过度解读。
3. 若 Windows 也超标，「三端全部改原生绘制」才是有据可依的结论；
   现在就改，则可能为一个 Windows 上并不存在的问题付出全部代价。

**后续动作：**

- 阶段 C 的 Windows 外壳落地后**立即**用同一套 `measure.sh` 复测，
  再按三端数据执行 8.3 的判定。
- 在此之前，阶段 C 只做与「详情窗怎么画」无关的部分（配置、迁移、
  厂商启用与排序、i18n 骨架），避免把工作量押在可能被推翻的绘制方案上。
- 若 Windows 通过而 Linux 不通过，优先考虑**Linux 局部降级**
  （详情窗改原生绘制，Windows/macOS 保持 WebView），而不是三端统一降级——
  §4.2 本来就写了「平台一致，呈现不强求相同」。

**推翻条件已验证**：Windows 实测空闲 RSS 为 27 MB，在 40 MB 阈值内，
判断成立——问题是 WebKitGTK 特有的，不是 WebView 方案的通病，
Tauri 路线保留。后续处置见 18.13。

**18.13 Linux 桌面应用移出 1.0**（2026-07-26 决策）

阶段 B.5 三端测量的结果：

| | Linux / WebKitGTK | Windows / WebView2 | 阈值 |
| --- | --- | --- | --- |
| 关窗后稳态空闲 | **221 MB** ✗ | **27 MB** ✓ | Linux ≤60 / Win ≤40 |
| 关窗后相对启动的增量 | +173 MB | +10 MB | — |

Windows 干净通过，Linux 超标 3.7 倍。且实测确认：**那 122 MB 主进程增量是
开过任意窗口后出现的，与是哪个窗口无关**——用户只要打开过一次设置窗，
Linux 上的空闲驻留就永久升到 220 MB。需要处理的不是「详情窗怎么画」，
而是全部窗口。

**决策：1.0 不发布 Linux 桌面应用。**

考虑过并否掉的四条路：

| 方案 | 否掉的理由 |
| --- | --- |
| Linux 全部窗口改原生，Win/mac 保持 WebView | 要长期并行维护**两套 UI 实现**。§4.5「小而稳定」与 §8.4 否掉「三套原生应用」用的是同一条理由 |
| 三端统一原生绘制 | 为一个 Windows 上并不存在的问题，让主力平台放弃 React 与既有方向 |
| 接受 221 MB，调高 Linux 阈值 | 阈值是**测量之前**写定的（8.3），测完再改等于从来没有过这个检查点 |
| Linux 只给托盘菜单不给窗口 | 与 6.1 承诺的「完整详情窗口」冲突，且菜单里画不了进度条 |

移出 Linux 的代价最小且最诚实：不为技术上不合适的平台写第二套 UI，
也不篡改自己定下的判据。

**范围界定——这一条极易被误读：**

移出的是**发布 Linux 桌面应用**，不是**在 Linux 上开发与测试**。

- 开发机是 WSL，核心 crate 继续在 Linux 上构建与测试。
- CI 的核心测试继续跑在 Ubuntu runner 上。那条 job 恰恰验证了 §9.1 的
  分层要求：核心层不依赖 GUI 与桌面会话。
- 阶段 0 的探测器与金丝雀继续在 Linux 上运行。

**回归条件（写下来是为了防止「暂时」悄悄变成「永远」）：**

满足**任意一条**即可重新评估：

1. WebKitGTK 或 Tauri 修复了主进程内存不归还的问题，重跑
   `tools/memcheck/measure.sh` 后空闲 RSS ≤ 60 MB。
2. Tauri 提供了在 Linux 上彻底释放 WebContext 的公开 API。
3. 出现真实的 Linux 用户需求，且届时判断「两套 UI 的维护成本」值得付。

重新评估时**必须重跑测量**，不得凭「应该已经好了」直接恢复。

**18.14 TLS 后端用 native-tls**（2026-07-26 决策）

Windows 走 SChannel、macOS 走 Security.framework，而不是 rustls。

理由：**自动信任系统证书库**。企业或学校网络里 IT 装进系统的自签根证书
自动生效，部分做 TLS 拦截的代理工具也开箱即用——rustls 自带证书链，
那类环境下会直接连不上，而用户很难判断问题出在哪。二进制也更小。

代价：两端 TLS 行为不完全一致，出问题时要分平台排查。

Linux 侧从源码编译 OpenSSL（`native-tls-vendored`）而不是要求装
`libssl-dev`：Linux 只是开发平台（18.13），为它多要一个系统依赖不划算。

**18.15 保存凭据时立即验证**（2026-07-26 决策）

设置里保存凭据后立刻发一次请求，当场显示结果。

理由：**站点选错在智谱与 Kimi 上很容易发生**（两家都有国内/国际两套 key，
互不通用且用错直接 401）。不立即验证的话，用户要等到下一个刷新周期才看到
报错，而那时已经离开设置界面，很难把错误和刚才的操作联系起来。

代价：每次保存多一次 API 调用。可以接受——保存是低频操作。

**18.16 macOS 移出首发**（2026-07-27 决策）

**1.0 首发只有 Windows。** macOS 推迟到有真机可验证时再发。

理由不是技术问题而是**验证条件**：手上没有 Mac，代码路径（菜单栏
`set_title`、Keychain 后端）虽然都已就位且能编译，但**一次都没在真机上
跑过**。阶段 B.5 的教训正在于此——Linux 的 WebKitGTK 问题是「以为差不多」
才没提前发现的，那次靠检查点挖了出来；macOS 现在处于同样的位置，
WKWebView 预期接近 WebView2 而非 WebKitGTK，但那是推测。

发一个没验证过的平台，等于把 §4.4「失败时明确说明」的标准用在用户身上
却不用在自己身上。

**范围界定（与 18.13 同）**：移出的是**发布**，不是**代码**。

- macOS 的代码路径全部保留，继续在 CI 的三端矩阵里编译。
- `quota-secrets` 的 `platform` feature 仍覆盖 Keychain。
- 删掉它们省不下多少维护量，却会让将来重新支持时要重写。

**这对 1.0 的实际简化很大**，不只是少一个平台：

- 阶段 E 不再需要 DMG、Universal 构建、Apple 开发者账号（99 USD/年）
  与公证流程——18.8 与 17.5 的整块内容都暂时不适用。
- 阶段 D 只剩 Windows 一端。

**回归条件**：拿到 Mac 后，用同一套外壳与
`tools/memcheck/measure.sh` 跑一次资源测量（阈值同 Windows，≤40 MB），
再走一遍阶段 C 的真机验证。**不得因为「Windows 上没问题」就跳过测量**。

**18.11 厂商图标使用**（新增待决项）
现阶段保持原计划，详情窗展示厂商图标与名称。
需在发布前确认各厂商品牌资产的使用条款，必要时改为文字或首字母呈现。

## 19. 建议决策顺序

1. **先完成阶段 0 的接口实测**，特别是 Kimi 凭据类型。
2. 确认三个平台的默认系统栏呈现与紧凑摘要介质。
3. Windows 任务栏固定额度条已确认进入 1.0；补齐平台验证矩阵。
4. 批准共享核心和桌面框架。
5. 确认首批 Linux 支持矩阵。
6. 确认发布、签名和更新范围。
7. 最后初始化项目、依赖和 CI。

顺序调整说明：原计划把接口确认排在最后，但接口可得性是唯一能推翻整体方案的变量，
必须前置。

## 20. 参考资料

### 20.1 厂商接口

- DeepSeek 用户余额：<https://api-docs.deepseek.com/api/get-user-balance/>
- 智谱用量查询插件（官方）：
  <https://docs.bigmodel.cn/cn/coding-plan/extension/usage-query-plugin>
- 智谱官方插件仓库：<https://github.com/zai-org/zai-coding-plugins>
- Z.ai 用量查询插件（国际站）：
  <https://docs.z.ai/devpack/extension/usage-query-plugin>
- Kimi 开放平台余额：<https://platform.kimi.ai/docs/api/balance>
- Kimi Code 文档：<https://www.kimi.com/code/docs/>
- **现有 AIQuotaMonitor TrafficMonitor 插件源码**（本项目最可信的一手证据来源）：
  <https://github.com/xiaojian94xiaojian/AIQuotaMonitor>
  - `src/AIQuotaMonitor.cpp` — 端点表与 `bearerPrefix` 开关、凭据管理器目标名
  - `src/UsageParser.cpp` — 智谱 `unit`/`number` 编码、Kimi 窗口换算与回退层级
- 社区实现参考（接口形状来源，可信度低于上一条）：
  - <https://github.com/luisleineweber/usagebar>
  - <https://github.com/robinebers/openusage>
  - <https://github.com/steipete/CodexBar>
  - <https://github.com/Golden0Voyager/kimi-code-usage>

### 20.2 平台与工具

- Tauri 托盘接口：<https://v2.tauri.app/reference/javascript/api/namespacetray/>
- Tauri 自动启动：<https://v2.tauri.app/reference/javascript/autostart/>
- Tauri 更新器：<https://v2.tauri.app/plugin/updater/>
- Tauri 发布方式：<https://v2.tauri.app/distribute/>
- Tauri Windows 安装包：<https://v2.tauri.app/distribute/windows-installer/>
- Tauri macOS 应用包：<https://v2.tauri.app/distribute/macos-application-bundle/>
- Apple MenuBarExtra：
  <https://developer.apple.com/documentation/swiftui/menubarextra>
- Rust keyring：
  <https://docs.rs/keyring/latest/keyring/v1/index.html>
- GitHub Actions Rust 构建：
  <https://docs.github.com/en/actions/tutorials/build-and-test-code/rust>

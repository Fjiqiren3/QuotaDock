# 统一数据模型

阶段 A 交付物，对应 [PROJECT_PLAN.md](../../PROJECT_PLAN.md) §9.3。

本文把 §9.3 的概念模型落成具体的 Rust 类型。每个非显然的设计决策都标注了它来自
阶段 0 的哪条实测发现——**没有实测依据的字段不进模型**。

三家的实测响应见 `fixtures/`，契约细节见 [provider-contracts.md](provider-contracts.md)。

## 设计原则

1. **不可得就是 `None`，不是零。** 模型里没有一个字段用 `0` 表示「没拿到」。
   这条直接来自现有 AIQuotaMonitor 插件的教训（§4.4）：它的 `ToQuotaRow()`
   在缺字段时填 0，于是「接口少给一个字段」和「确实没用额度」在界面上无法区分。
2. **厂商差异在适配器里消化，不外溢到模型。** 模型只表达"额度"和"余额"的通用语义。
3. **核心层不知道界面语言。** 错误携带本地化键与参数，不携带已渲染的文本。
4. **未识别字段原样保留。** 便于降级版本不破坏配置，也便于诊断（§12）。

## 顶层结构

```rust
/// 一次刷新中，单个厂商的完整状态。
pub struct ProviderSnapshot {
    pub provider_id: ProviderId,
    pub site: Site,
    pub fetched_at: DateTime<Utc>,
    pub status: SnapshotStatus,
    pub quotas: Vec<Quota>,
    pub balances: Vec<Balance>,
}

pub enum SnapshotStatus {
    /// 数据有效。quotas/balances 可能仍为空（该厂商本就不提供）。
    Ok,
    /// 展示的是缓存数据，附带其采集时间。UI 必须标明「非最新」（§10.4）。
    Stale { cached_at: DateTime<Utc> },
    /// 本次刷新失败。quotas/balances 为空，不得渲染成 0%。
    Failed(ProviderError),
}
```

`provider_id` 是稳定的内部标识，不使用可翻译的显示名作为键（§12）。
显示名由 UI 层按语言查表得到。

### 站点

```rust
pub enum Site { Cn, Global }
```

**依据（§7.5）**：智谱有 `open.bigmodel.cn` 与 `api.z.ai` 两个站点，
Kimi 的 `platform.kimi.ai` 与 `platform.kimi.com` 的 Key 互不通用，用错直接 401。

端点 host 由这个枚举决定，**不接受用户自定义 URL**（§10.3），
否则凭据可能被发往第三方。配置迁移时该字段需给明确默认值（§12）。

## 额度

```rust
pub struct Quota {
    pub window: Window,
    /// 已使用百分比 0..=100。厂商直接给百分比时原样采用；
    /// 只给原始值时由核心层派生，不在各 provider 里各算各的。
    pub used_percent: Option<f32>,
    pub used: Option<u64>,
    pub limit: Option<u64>,
    pub unit: Option<QuotaUnit>,
    /// 窗口重置时间。**智谱 5 小时窗口不提供**，此处必须是 Option。
    pub reset_at: Option<DateTime<Utc>>,
}

pub enum QuotaUnit { Tokens, Requests, Calls }
```

### 为什么百分比和原始值都要

**依据（§7.6）**：两家的表达方式相反，且同一家内部也不一致。

| 来源 | 给什么 | fixture |
| --- | --- | --- |
| Kimi `usage` | `limit` + `used` + `remaining` 全给（字符串型数字） | `kimi/success.json` |
| Kimi `limits[].detail` | 只给 `limit` + `remaining`，`used` 需推导 | 同上 |
| 智谱 `TOKENS_LIMIT` | 只给 `percentage`，无原始 token 数 | `zhipu/success-cn.json` |
| 智谱 `TIME_LIMIT` | 给 `usage`/`currentValue`/`remaining` 原始计数 | 同上 |

只留百分比会丢掉 Kimi 的精确值；只留原始值则无法表达智谱。两者都可为 `None`，
但**不能同时为 `None`**——那种情况适配器应返回错误而不是构造一个空 Quota。

### 为什么 `reset_at` 必须是 Option

**依据（§7.4.1）**：实测确认智谱 `TOKENS_LIMIT` 的 5 小时窗口条目
**不包含 `nextResetTime`**，只有周窗口和 `TIME_LIMIT` 包含。

不能用「上次重置 + 5 小时」推算——滚动窗口的起点不固定。
UI 需要区分三种状态，不能都渲染成空白：

- `Some(t)` → 显示时间
- `None` 且 snapshot 状态为 `Ok` → 显示「接口未提供」
- snapshot 状态为 `Failed` → 显示错误，不显示这一行

### 窗口

```rust
pub struct Window {
    pub duration: Duration,
    /// 该窗口时长是否已确认。厂商用未知编码表达窗口时为 false。
    pub confirmed: bool,
}
```

**依据（§7.4）**：模型里不出现 `five_hour` / `seven_day` 这类字段名，
因为两家的窗口定义不同（Kimi 长窗口按订阅激活日起每 7 天；智谱是"周"），
而且都可能新增窗口。

`confirmed` 存在的理由：智谱用整数编码 `unit` 表达单位，实测观测到 3（小时）、
6（周）、5（含义未确认，仅见于 `TIME_LIMIT`）。**遇到未确认的编码时，
适配器解出 `confirmed: false`，UI 拒绝显示该条目**，而不是折算成 0
或者猜一个时长。

## 余额

```rust
pub struct Balance {
    pub currency: Currency,
    pub items: Vec<BalanceItem>,
}

pub struct BalanceItem {
    pub kind: BalanceKind,
    /// 十进制。**不用 f64。**
    pub amount: Decimal,
}

pub enum BalanceKind { Total, Granted, ToppedUp, Voucher, Cash }
```

**为什么是条目数组而不是固定字段**：`granted` / `topped_up` 是 DeepSeek 特有语义，
Moonshot 开放平台用的是 `voucher` / `cash`。把它们平铺进通用结构，
接入第四家时就得继续加字段。

**为什么用 `Decimal`**：DeepSeek 的金额是**字符串**（`"110.00"`），
实测确认（`fixtures/deepseek/success.json`）。转 `f64` 会引入表示误差，
而余额是要显示给用户看的钱。

**多币种**：`balance_infos` 可能含多个币种条目，现有插件的策略是"优先 CNY，
否则取首项"。QuotaDock 把币种选择做成**显式行为**并在 UI 标明当前币种，
不隐式取首项。

## 错误

```rust
pub struct ProviderError {
    pub category: ErrorCategory,
    /// 本地化键，不是已渲染的字符串。
    pub message_key: &'static str,
    pub message_params: BTreeMap<&'static str, String>,
    /// 诊断码，进日志与诊断导出，不直接展示给用户。
    pub diagnostic_code: String,
}

pub enum ErrorCategory {
    NotConfigured,
    /// 凭据无效或过期。
    InvalidCredential,
    /// 配置不完整：站点选错、缺组织/项目标识、接口返回空额度列表。
    IncompleteConfig,
    RateLimited { retry_after: Option<Duration> },
    Network,
    Proxy,
    /// 厂商服务异常（5xx、维护中）。
    ProviderUnavailable,
    /// 响应结构与预期不符：缺字段、类型变化、未知窗口编码。
    UnexpectedResponse { detail: String },
    /// 本机安全存储不可用。
    SecretStoreUnavailable,
}
```

`ErrorCategory` 与 §4.4 的失败态枚举一一对应。UI 按 category 决定
呈现方式与建议操作，**不解析 message 文本**。

### 为什么错误消息是键而不是字符串

**依据（§9.1）**：`quota-core` / `quota-providers` 不得依赖 GUI，
自然也不该知道当前界面语言。原设计的 `user_message: String` 会迫使核心层
在构造错误时就完成本地化。

还有一条实测理由（§7.2）：**智谱的 `msg` 按站点本地化**——国内站返回中文
（`"令牌已过期或验证不正确"`），国际站返回英文。若把厂商的 msg 直接当作
用户消息，同一个错误在两个站点会呈现出不同语言，与用户的界面语言设置无关。
厂商 msg 只进诊断日志。

### 分类不得基于 HTTP 状态码

**依据（§7.3）**，这是阶段 0 最重要的发现：

| 厂商 | 鉴权失败时 HTTP | 错误载体 |
| --- | --- | --- |
| DeepSeek | 401 | JSON `error.type`，或**纯文本** |
| Kimi Code | 401 | 两种不同形态的 JSON |
| 智谱 | **200** | `body.code`（数字 401 / 1001） |

因此 `ProviderError` 由**各适配器自己的分类器**构造，核心层不提供
「status >= 200 && < 300 即成功」的共用判断——对智谱而言那个判断恒为真。

同理，`ErrorCategory::RateLimited` 的判定也必须走分类器输出而不是状态码，
否则智谱的退避逻辑永远不会触发（§10.3）。

## 未识别字段

Kimi 的实测响应远比预期丰富，除 `usage` / `limits` / `user` 外还有
`parallel`、`authentication`、`subType`、`totalQuota`、`boosterWallet`、`domain`。

1.0 只消费 `usage` 与 `limits`。其余字段**原样保留、不解析**：

```rust
#[serde(flatten)]
pub unknown: BTreeMap<String, serde_json::Value>,
```

理由（§12）：厂商加字段时不该导致反序列化失败，且保留下来对诊断有价值。
但**不得**因为字段存在就推断语义——`boosterWallet` 看起来像加油包余额，
在实测确认它的含义之前不进 UI。

## 与缓存的关系

缓存只存 `quotas` / `balances` / `fetched_at`，不存凭据或 Authorization 信息（§10.4）。
读缓存展示时 `status` 必须是 `Stale { cached_at }`，UI 据此标明数据时间与
「非最新」状态。

缓存结构随配置一同版本化，`schema_version` 变更时走显式迁移；
`site` 字段在迁移中需给明确默认值（§12）。

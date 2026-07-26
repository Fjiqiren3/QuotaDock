# 厂商接口与错误语义清单

阶段 A 交付物，对应 [PROJECT_PLAN.md](../../PROJECT_PLAN.md) §13 阶段 A。

本文是阶段 B 编写 Rust 适配器的直接依据。**所有内容以实测 fixture 为准**，
每条都标注了对应的 fixture 路径。推测性内容单独标注，不与实测混排。

实测日期 2026-07-26。fixture 的 provenance 见 `fixtures/MANIFEST.json`。
可执行版本见 `tools/phase0-probe/providers.test.mjs`——那 31 项断言就是本文的
机器可读形式，阶段 B 的 Rust 测试应逐条对应重写。

## 总览

| | DeepSeek | 智谱 Coding Plan | Kimi Code |
| --- | --- | --- | --- |
| 端点 | `GET api.deepseek.com/user/balance` | `GET {host}/api/monitor/usage/quota/limit` | `GET api.kimi.com/coding/v1/usages` |
| 鉴权 | `Bearer <key>` | 裸 key 或 `Bearer`，**皆可** | `Bearer <sk-kimi-*>` |
| 凭据类型 | 静态 API Key | 静态 API Key | 静态 API Key（**非 OAuth**） |
| 站点 | 单一 | `open.bigmodel.cn` / `api.z.ai` | 单一（Key 分平台） |
| 提供数据 | 余额 | 5 小时 + 周额度 | 5 小时 + 7 天额度 |
| **错误载体** | HTTP 状态码 | **`body.code`（HTTP 恒为 200）** | HTTP 状态码 |
| 错误体格式 | JSON **或纯文本** | JSON | 两种不同形态的 JSON |

**三家的错误表达方式互不兼容，不得共用分类逻辑。** 每个适配器自带分类器。

## 通用请求约定

```
Accept: application/json
```

- 只允许 HTTPS，明文 `http://` 在附加凭据之前拒绝（§10.3）。
- host 由站点枚举决定，不接受用户自定义 URL。
- 超时、取消、退避见 §10.3 与 §11。
- 鉴权失败不密集重试——判定依据是**分类器输出**而非状态码。

---

## DeepSeek

### 成功

`fixtures/deepseek/success.json`

```jsonc
{
  "is_available": true,
  "balance_infos": [
    { "currency": "CNY",              // 枚举 CNY | USD
      "total_balance": "123.46",      // 字符串！十进制解析，不得转 f64
      "granted_balance": "23.46",     // 未过期赠金
      "topped_up_balance": "100.00" } // 充值余额
  ]
}
```

- 金额全部是**字符串**。这是解析器最容易出错的地方。
- `balance_infos` 可能含多个币种条目。选择策略：优先 `CNY`，否则取首项，
  并在 UI 标明当前币种（见 data-model.md）。
- `currency` 或 `total_balance` 为空时应报错，不显示 0。
- 该接口不提供窗口额度，`quotas` 恒为空——这是正常状态，不是错误。

### 错误

| 情形 | HTTP | 响应体 | fixture | → `ErrorCategory` |
| --- | --- | --- | --- | --- |
| 凭据无效 | 401 | `{"error":{"message","type","param","code"}}` | `error-invalid-key.json` | `InvalidCredential` |
| 缺 Authorization 头 | 401 | **纯文本** `Authentication Fails (governor)` | `error-missing-auth.txt` | `InvalidCredential` |
| 限流 | 429 | 未实测 | — | `RateLimited` |

**两个陷阱：**

1. **缺凭据时响应不是 JSON。** 分类必须在解析响应体**之前**先看状态码，
   否则 401 会被误判成 `UnexpectedResponse`。
   参考实现顺序：传输错误 → 状态码 → 解析响应体。
2. **401 的 JSON 响应体会回显凭据末尾字符**（`Your api key: ****xxxx is invalid`）。
   日志与诊断导出必须做掩码归一化。

---

## 智谱 Coding Plan

### 站点

| 站点 | host | 环境变量（探测器） |
| --- | --- | --- |
| 国内 | `https://open.bigmodel.cn` | `ZHIPU_API_KEY` |
| 国际 | `https://api.z.ai` | `ZAI_API_KEY` |

两站点 Key 不通用。错误行为一致，仅 `msg` 文案语言不同。

### 鉴权

```
Authorization: <key>            # 裸 key，现有插件采用
Authorization: Bearer <key>     # 也可用，返回结构完全一致
```

实测两种写法返回的响应字节级一致。QuotaDock 采用**裸 key** 与现有实现保持一致。
401 提示文案不必引导用户检查前缀。

### 成功

`fixtures/zhipu/success-cn.json`

```jsonc
{
  "code": 200,
  "msg": "操作成功",
  "success": true,
  "data": {
    "level": "lite",          // 套餐层级。注意不是 planName
    "limits": [ /* 见下 */ ]
  }
}
```

判定成功的条件是 **`code == 200 && success == true`**，不是 HTTP 状态码。

### limits 条目

**三个条目的字段集各不相同**（4 / 5 / 9 个字段）。
禁止按下标取值，禁止假设同构。

```jsonc
// ① 5 小时窗口 —— 4 字段，⚠ 没有 nextResetTime
{ "type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 25 }

// ② 周窗口 —— 5 字段
{ "type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 25,
  "nextResetTime": 1768464000000 }

// ③ 月度 MCP/联网检索 —— 9 字段，1.0 不展示
{ "type": "TIME_LIMIT", "unit": 5, "number": 1, "percentage": 25,
  "usage": 250, "currentValue": 250, "remaining": 750,
  "nextResetTime": 1768464000000,
  "usageDetails": [ { "modelCode": "search-prime", "usage": 250 },
                    { "modelCode": "web-reader",   "usage": 250 },
                    { "modelCode": "zread",        "usage": 250 } ] }
```

**窗口由 `unit` + `number` 决定**，二者是 `type` 的同级字段：

| `unit` | 含义 | `number` | 状态 |
| --- | --- | --- | --- |
| 3 | 小时 | 5 | ✅ 已确认 |
| 6 | 周 | 1 | ✅ 已确认 |
| 5 | 疑似「月」 | 1 | ⚠ **未确认，不参与换算** |

未确认或未知的 `unit` → `Window { confirmed: false }` → UI 拒绝显示该条目。
不得折算成 0，不得猜测。

**其它约束：**

- `TOKENS_LIMIT` 只给 `percentage`（已使用百分比），无原始 token 数。
- `TIME_LIMIT` 反而给原始计数与按 `modelCode` 分项的明细。1.0 不展示。
- **5 小时窗口没有 `nextResetTime`** → `reset_at: None` → UI 显示「接口未提供」。
- `data` 可能缺失，此时 `limits` 直接挂在根对象上，需回退。
- `msg` 在成功与失败时共用同一字段名，**任何情况下都不得用于判断语义**。

### 错误

| 情形 | HTTP | `body.code` | fixture | → `ErrorCategory` |
| --- | --- | --- | --- | --- |
| 凭据无效或过期 | **200** | `401` | `error-invalid-key-{cn,global}.json` | `InvalidCredential` |
| 缺 Authorization 头 | **200** | `1001` | `error-missing-auth-{cn,global}.json` | `NotConfigured` |
| `code=200` 但 `limits` 为空 | 200 | `200` | `empty-limits-cn.json` | `IncompleteConfig` |
| 限流 | 未知 | 未知 | — | 待金丝雀测试捕获 |

**三个陷阱：**

1. **HTTP 状态码恒为 200。** 按状态码判定会把鉴权失败当成功，
   继而渲染成 0%——正是 §4.4 禁止的行为。
2. **`code` 是数字**（智谱）而 Kimi 的 `code` 是字符串。
   共用一个 `code: i64` 的错误结构会在 Kimi 上反序列化失败。
3. **`msg` 按站点本地化**：国内 `"令牌已过期或验证不正确"`（11 字符），
   国际 `"Token expired or invalid"` 类英文（26 字符）。只能依据 `code`。

团队版需要 `Bigmodel-Organization` 与 `Bigmodel-Project` 请求头，
任一缺失时返回 `code=200` 且 `limits` 为空。本项目无团队账号，
该路径未实测，`empty-limits-cn.json` 为手工构造（形态已由实测错误响应佐证）。

---

## Kimi Code

### 鉴权

```
Authorization: Bearer sk-kimi-...
```

**凭据是静态 API Key，不是 OAuth token，不需要刷新流程。**

两条独立证据：

1. Kimi Code 控制台生成的 `sk-kimi-*` key（72 字符）请求返回 HTTP 200。
2. **接口在成功响应里自报鉴权方式**：
   `authentication.method == "METHOD_API_KEY"`、`scope == "FEATURE_CODING"`。

社区资料中"仅接受 `auth.kimi.com` 的 OAuth token"的说法在本场景下不成立；
那条路径适用于 kimi CLI 登录用户，不是本接口的唯一凭据来源。

### 成功

`fixtures/kimi/success.json`

```jsonc
{
  "usage": {                    // 长窗口（7 天）
    "limit": "1000",            // 字符串型数字
    "used": "250",              // 实测三者都给
    "remaining": "750",
    "resetTime": "2026-01-15T08:00:00.100000Z"   // ISO8601 UTC，亚秒 6 位
  },
  "limits": [
    { "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },  // 5 小时
      "detail": { "limit": "1000", "remaining": "750",  // 无 used，需推导
                  "resetTime": "..." } }
  ],
  "user": { "userId": "...", "region": "REGION_CN",
            "membership": { "level": "LEVEL_INTERMEDIATE" }, "businessId": "" },
  "authentication": { "method": "METHOD_API_KEY", "scope": "FEATURE_CODING" },

  // 以下字段 1.0 不消费，原样保留不解析
  "parallel": { "limit": "1000" },
  "totalQuota": {}, "subType": "TYPE_PURCHASE",
  "boosterWallet": { /* 加油包钱包，含币种与金额 */ },
  "domain": "DOMAIN_NEXUS"
}
```

**窗口映射：**

- 顶层 `usage` → **长窗口（7 天）**。接口本身不声明时长。
- 短窗口 → `limits[]` 中 `WindowSeconds == 5 小时` 的那条。
  **按实际时长匹配，不按数组下标**——`limits` 的顺序与条目数都无保证。

**时长换算**：`window.duration` + `window.timeUnit`，后者按是否含
`MINUTE` / `HOUR` / `DAY` 换算。`window` 缺失时回退到条目本身与 `detail`。

**已用额度：**

- `usage` 三个字段都给，直接采用 `used`。
- `limits[].detail` 只给 `limit` + `remaining`，按 `used = limit - remaining` 推导。
- **两者都无法得出时返回 `None`，绝不返回 0。**
  现有 AIQuotaMonitor 插件在此处填 0，导致缺字段被渲染成 0%——不得重蹈。

**重置时间字段名不稳定**：现有插件依次尝试
`reset_at` / `resetAt` / `reset_time` / `resetTime`。实测响应用的是 `resetTime`，
但四种都应接受。

**数值类型**：`limit` / `used` / `remaining` 在 JSON 里都是**字符串型数字**，
需要字符串到整数的转换。转换失败时报错，不得当成 0。

### 错误

| 情形 | HTTP | 响应体 | fixture | → `ErrorCategory` |
| --- | --- | --- | --- | --- |
| token 无效 | 401 | `{"code":"unauthenticated","details":[{"debug":{"reason":"REASON_INVALID_AUTH_TOKEN"}}]}` | `error-invalid-token.json` | `InvalidCredential` |
| 缺 Authorization 头 | 401 | `{"error":{"message":"Invalid Authentication","type":"invalid_authentication_error"}}` | `error-missing-auth.json` | `InvalidCredential` |
| 限流 | 429 | 未实测 | — | `RateLimited` |

**两种错误体没有公共字段**，适配器必须都能解析，不能只认其中一种。
`code` 在 Kimi 是**字符串**（`"unauthenticated"`），与智谱的数字 code 冲突。

### 与 Moonshot 开放平台余额的区别

`GET https://api.moonshot.ai/v1/users/me/balance` 返回的是**开放平台 API 余额**
（`available_balance` / `voucher_balance` / `cash_balance`，USD），
与 Kimi Code 订阅套餐额度是两套独立数据。1.0 只做后者，避免在 UI 上混淆。

---

## 分类器实现顺序

三家的正确判定顺序不同，写错顺序会产生错误分类：

**DeepSeek / Kimi**（状态码有意义）：

```
传输错误 → 状态码（401/403/429/5xx）→ 响应体解析 → 结构校验 → 成功
                ↑
        必须在解析之前，否则 401+纯文本 会被误判为解析错误
```

**智谱**（状态码无意义）：

```
传输错误 → 响应体解析 → body.code → limits 非空校验 → 成功
                ↑
        状态码恒为 200，解析失败在这里是真问题，不需要让位
```

## 刻意未覆盖

以下情形在阶段 0 中**刻意未实测**，记录在案而非遗漏：

- **限流响应形态**：不应主动触发限流。DeepSeek 与 Kimi 可按 HTTP 429 分类；
  智谱因状态码恒为 200，其限流表达未知，故不构造该 fixture。
  留待金丝雀测试（§14.2）在真实触发时捕获。
- **智谱 `unit=5` 的确切含义**：1.0 不展示 `TIME_LIMIT`，不阻塞。
- **智谱团队版 org/project 路径**：无团队账号。
- **厂商服务异常（5xx）**：无法主动构造。

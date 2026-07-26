//! 智谱 Coding Plan 额度适配器。
//!
//! 端点 `GET {host}/api/monitor/usage/quota/limit`。
//!
//! # 这一家和另外两家最大的不同
//!
//! **该端点在任何情况下都返回 HTTP 200**，真实错误码在 `body.code`：
//!
//! | 情形 | HTTP | `body.code` |
//! |---|---|---|
//! | 正常 | 200 | 200（且 `success == true`） |
//! | 凭据无效或过期 | **200** | 401 |
//! | 缺 Authorization 头 | **200** | 1001 |
//!
//! 因此本模块的分类器**先解析响应体再判断**，与 DeepSeek / Kimi 相反。
//! 按状态码判定会把鉴权失败当成功，继而渲染成 0%——正是 §4.4 禁止的行为。

use std::time::Duration;

use chrono::{DateTime, Utc};
use quota_core::keys;
use quota_core::{
    ErrorCategory, ProviderError, ProviderId, ProviderSnapshot, Quota, Site, SnapshotStatus, Window,
};

use crate::{transport_issue, Provider, RawResponse};

pub const PATH: &str = "/api/monitor/usage/quota/limit";

pub const HOST_CN: &str = "https://open.bigmodel.cn";
pub const HOST_GLOBAL: &str = "https://api.z.ai";

pub const fn host(site: Site) -> &'static str {
    match site {
        Site::Cn => HOST_CN,
        Site::Global => HOST_GLOBAL,
    }
}

/// Authorization 头的值。
///
/// 实测确认**裸 key 与 `Bearer <key>` 两种写法都可用**，返回结构字节级一致。
/// 采用裸 key 与现有 AIQuotaMonitor 实现保持一致。
pub fn authorization(key: &str) -> String {
    key.to_owned()
}

/// 窗口单位编码。
///
/// 3 与 6 由现有 AIQuotaMonitor 插件确认并经实测复核；
/// 5 由实测新发现（仅见于 `TIME_LIMIT`，`number == 1`）。
///
/// 5 的确切含义**未确认**：该条目是月度 MCP/联网检索次数，据此推测为「月」，
/// 但推测不进换算表。未知编码一律解出 `Window::unconfirmed`，UI 拒绝显示。
fn window_from(unit: i64, number: i64) -> Option<Window> {
    if number <= 0 {
        return None;
    }
    let secs = match unit {
        3 => 3_600,
        6 => 604_800,
        _ => return None,
    };
    Some(Window::confirmed(Duration::from_secs(secs * number as u64)))
}

pub struct Zhipu {
    pub site: Site,
}

impl Provider for Zhipu {
    fn parse(&self, raw: &RawResponse) -> Result<ProviderSnapshot, ProviderError> {
        let json = classify(raw)?;

        // `data` 可能缺失，此时 limits 直接挂在根对象上。
        // 现有插件有这条回退逻辑，实际响应中确实出现过。
        let container = json.get("data").filter(|v| v.is_object()).unwrap_or(&json);
        let limits = container
            .get("limits")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                ProviderError::new(
                    ErrorCategory::UnexpectedResponse {
                        detail: "缺少 limits 数组".into(),
                    },
                    keys::ERROR_UNEXPECTED_RESPONSE,
                    "zhipu.missing_limits",
                )
            })?;

        let mut quotas = Vec::new();
        for item in limits {
            // 1.0 只展示 TOKENS_LIMIT。TIME_LIMIT 是月度 MCP/联网检索次数。
            if item.get("type").and_then(|v| v.as_str()) != Some("TOKENS_LIMIT") {
                continue;
            }
            if let Some(q) = parse_quota(item) {
                quotas.push(q);
            }
        }

        if quotas.is_empty() {
            return Err(ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: "limits 中没有可识别的 TOKENS_LIMIT 条目".into(),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                "zhipu.no_token_limits",
            ));
        }

        Ok(ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: self.site,
            fetched_at: Utc::now(),
            status: SnapshotStatus::Ok,
            quotas,
            balances: Vec::new(),
        })
    }
}

/// 分类器。
///
/// **判定顺序：传输错误 → 响应体解析 → `body.code` → limits 非空。**
///
/// 与 DeepSeek / Kimi 相反：这里状态码恒为 200、毫无信息量，因此响应体必须
///可解析。解析失败在这一家是真正的问题，不需要给状态码让位。
pub fn classify(raw: &RawResponse) -> Result<serde_json::Value, ProviderError> {
    if let Some(e) = transport_issue(raw) {
        return Err(e);
    }

    let json = raw.json().ok_or_else(|| {
        ProviderError::new(
            ErrorCategory::UnexpectedResponse {
                detail: "响应体不是合法 JSON".into(),
            },
            keys::ERROR_UNEXPECTED_RESPONSE,
            "zhipu.body_not_json",
        )
    })?;

    let code = json.get("code").and_then(|v| v.as_i64());

    match code {
        // `msg` 按站点本地化（国内中文、国际英文），只能依据 code，
        // 文本仅进诊断日志，不作为用户消息。
        Some(401) => {
            return Err(ProviderError::new(
                ErrorCategory::InvalidCredential,
                keys::ERROR_INVALID_CREDENTIAL,
                "zhipu.code401",
            )
            .with_param("provider_msg", msg_of(&json)))
        }
        Some(1001) => {
            return Err(ProviderError::new(
                ErrorCategory::NotConfigured,
                keys::ERROR_NOT_CONFIGURED,
                "zhipu.code1001",
            )
            .with_param("provider_msg", msg_of(&json)))
        }
        Some(200) if json.get("success").and_then(|v| v.as_bool()) == Some(true) => {}
        other => {
            return Err(ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: format!("未知的 body.code: {other:?}"),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                format!("zhipu.code{}", other.unwrap_or(-1)),
            )
            .with_param("provider_msg", msg_of(&json)))
        }
    }

    // §7.3 的空响应陷阱：code=200 且 success=true，但 limits 为空。
    // 已知触发条件是团队版缺 Bigmodel-Organization / Bigmodel-Project。
    // 必须映射为配置不完整，**禁止显示 0% 或空白**。
    let container = json.get("data").filter(|v| v.is_object()).unwrap_or(&json);
    if container
        .get("limits")
        .and_then(|v| v.as_array())
        .is_some_and(|a| a.is_empty())
    {
        return Err(ProviderError::new(
            ErrorCategory::IncompleteConfig,
            keys::ERROR_INCOMPLETE_CONFIG,
            "zhipu.empty_limits",
        ));
    }

    Ok(json)
}

fn msg_of(json: &serde_json::Value) -> String {
    json.get("msg")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned()
}

/// 解析单个 `TOKENS_LIMIT` 条目。
///
/// 三个条目的字段集各不相同（实测 4 / 5 / 9 个字段），
/// 因此逐条按 `type` 与 `unit` 判断，**不得按下标取值，不得假设同构**。
fn parse_quota(item: &serde_json::Value) -> Option<Quota> {
    let percentage = item.get("percentage").and_then(|v| v.as_f64())?;

    let unit = item.get("unit").and_then(|v| v.as_i64());
    let number = item.get("number").and_then(|v| v.as_i64());
    let window = match (unit, number) {
        (Some(u), Some(n)) => {
            window_from(u, n).unwrap_or_else(|| Window::unconfirmed(Duration::from_secs(0)))
        }
        // 缺 unit/number 时同样是「窗口未知」，不猜。
        _ => Window::unconfirmed(Duration::from_secs(0)),
    };

    Some(Quota {
        window,
        used_percent: Some(percentage as f32),
        // 智谱的 TOKENS_LIMIT 不给原始 token 数。
        used: None,
        limit: None,
        unit: None,
        // ⚠ 5 小时窗口不带 nextResetTime，只有周窗口带（§7.4.1）。
        // 这里必须允许为 None，UI 显示「接口未提供」而不是留空或推算。
        reset_at: item.get("nextResetTime").and_then(epoch_millis),
    })
}

fn epoch_millis(v: &serde_json::Value) -> Option<DateTime<Utc>> {
    let n = v.as_i64()?;
    if n <= 0 {
        return None;
    }
    DateTime::from_timestamp_millis(n)
}

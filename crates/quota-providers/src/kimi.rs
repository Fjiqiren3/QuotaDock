//! Kimi Code 额度适配器。
//!
//! 端点 `GET https://api.kimi.com/coding/v1/usages`，
//! `Authorization: Bearer sk-kimi-*`。
//!
//! # 凭据是静态 API Key
//!
//! 实测确认凭据为静态 `sk-kimi-*` API Key，**不需要 token 刷新流程**。
//! 两条独立证据：请求成功；以及接口在成功响应里自报
//! `authentication.method == "METHOD_API_KEY"`。
//!
//! # 窗口映射
//!
//! - 顶层 `usage` → **长窗口（7 天）**。接口本身不声明时长。
//! - 短窗口 → `limits[]` 中实际时长为 5 小时的那条。
//!   **按时长匹配，不按数组下标**——`limits` 的顺序与条目数都无保证。

use std::time::Duration;

use chrono::{DateTime, Utc};
use quota_core::keys;
use quota_core::{
    ErrorCategory, ProviderError, ProviderId, ProviderSnapshot, Quota, QuotaUnit, Site,
    SnapshotStatus, Window,
};

use crate::{numeric_field, transport_issue, Provider, RawResponse};

pub const HOST: &str = "https://api.kimi.com";
pub const PATH: &str = "/coding/v1/usages";

/// 顶层 `usage` 对应的窗口。接口不声明时长，由现有插件的实现确认为 7 天。
const LONG_WINDOW: Duration = Duration::from_secs(7 * 86_400);

/// 重置时间的字段名不稳定，现有插件依次尝试这四种写法。
const RESET_KEYS: [&str; 4] = ["reset_at", "resetAt", "reset_time", "resetTime"];

pub struct KimiCode;

impl Provider for KimiCode {
    fn parse(&self, raw: &RawResponse) -> Result<ProviderSnapshot, ProviderError> {
        classify(raw)?;

        let json = raw.json().ok_or_else(|| {
            ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: "响应体不是合法 JSON".into(),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                "kimi.body_not_json",
            )
        })?;

        let mut quotas = Vec::new();

        // 长窗口：顶层 usage。
        if let Some(usage) = json.get("usage") {
            if let Some(q) = parse_quota(usage, Window::confirmed(LONG_WINDOW)) {
                quotas.push(q);
            }
        }

        // 短窗口及其它：limits[]，按各自声明的时长。
        if let Some(limits) = json.get("limits").and_then(|v| v.as_array()) {
            for item in limits {
                // detail 可能缺失，此时字段直接挂在条目上。
                let detail = item.get("detail").filter(|v| v.is_object()).unwrap_or(item);
                let window = match window_seconds(item, detail) {
                    Some(secs) => Window::confirmed(Duration::from_secs(secs)),
                    None => Window::unconfirmed(Duration::from_secs(0)),
                };
                if let Some(q) = parse_quota(detail, window) {
                    quotas.push(q);
                }
            }
        }

        // 单个条目解析不出时**跳过**而不是整体失败，这是有意的取舍：
        //
        // - 不违反 §4.4：跳过不会展示错误数据，而填 0 会。
        // - 符合 §11 的精神：一个窗口解析不了不该让另一个也看不到，
        //   正如一个厂商失败不该阻止其他厂商更新。
        //
        // 但**一条都解析不出**就是结构变了，必须报错——否则会返回一个
        // 空快照，被 UI 渲染成「没有额度数据」，与「确实没配额度」无法区分。
        if quotas.is_empty() {
            return Err(ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: "既无 usage 也无可解析的 limits".into(),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                "kimi.no_quota",
            ));
        }

        Ok(ProviderSnapshot {
            provider_id: ProviderId::KimiCode,
            site: Site::Cn,
            fetched_at: Utc::now(),
            status: SnapshotStatus::Ok,
            quotas,
            balances: Vec::new(),
        })
    }
}

/// 分类器。
///
/// **判定顺序：传输错误 → 状态码 → 响应体**，与 DeepSeek 一致。
///
/// 实测同一端点有两种错误体形态，且没有公共字段：
///
/// - token 无效：`{"code":"unauthenticated","details":[...]}` —— `code` 是**字符串**
/// - 缺头部：`{"error":{"message":...,"type":...}}` —— OpenAI 风格
///
/// 注意 `code` 的类型与智谱（数字）不同，共用一个 `code: i64` 的结构会在这里
/// 反序列化失败。
pub fn classify(raw: &RawResponse) -> Result<(), ProviderError> {
    if let Some(e) = transport_issue(raw) {
        return Err(e);
    }

    let status = raw.status.ok_or_else(|| {
        ProviderError::new(
            ErrorCategory::Network,
            keys::ERROR_NETWORK,
            "kimi.no_status",
        )
    })?;

    match status {
        401 | 403 => {
            // 同一端点有两种错误体形态且没有公共字段。诊断码区分二者，
            // 否则用户反馈时无法判断走的是哪一条。
            let json = raw.json();
            let (detail, shape) = match json.as_ref() {
                Some(j) if j.pointer("/error/type").is_some() => (
                    j.pointer("/error/type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("鉴权失败")
                        .to_owned(),
                    // 网关风格：缺 Authorization 头时由网关直接拒绝
                    "gateway",
                ),
                Some(j) if j.get("code").and_then(|v| v.as_str()).is_some() => (
                    j.get("code")
                        .and_then(|v| v.as_str())
                        .unwrap_or("鉴权失败")
                        .to_owned(),
                    // gRPC 风格：请求到达服务本身，token 被判定无效
                    "service",
                ),
                _ => ("鉴权失败".to_owned(), "unknown"),
            };
            Err(ProviderError::new(
                ErrorCategory::InvalidCredential,
                keys::ERROR_INVALID_CREDENTIAL,
                format!("kimi.{status}.{shape}"),
            )
            .with_param("detail", detail))
        }
        429 => Err(ProviderError::new(
            ErrorCategory::RateLimited { retry_after: None },
            keys::ERROR_RATE_LIMITED,
            "kimi.429",
        )),
        s if s >= 500 => Err(ProviderError::new(
            ErrorCategory::ProviderUnavailable,
            keys::ERROR_PROVIDER_UNAVAILABLE,
            format!("kimi.{s}"),
        )),
        s if !(200..300).contains(&s) => Err(ProviderError::new(
            ErrorCategory::UnexpectedResponse {
                detail: format!("HTTP {s}"),
            },
            keys::ERROR_UNEXPECTED_RESPONSE,
            format!("kimi.{s}"),
        )),
        _ => Ok(()),
    }
}

/// 窗口时长换算，含 `window` 缺失时回退到条目与 `detail` 的层级。
fn window_seconds(item: &serde_json::Value, detail: &serde_json::Value) -> Option<u64> {
    let src = item.get("window").filter(|v| v.is_object()).unwrap_or(item);
    let duration = src
        .get("duration")
        .and_then(|v| v.as_u64())
        .or_else(|| detail.get("duration").and_then(|v| v.as_u64()))?;
    if duration == 0 {
        return None;
    }

    let unit = src
        .get("timeUnit")
        .and_then(|v| v.as_str())
        .or_else(|| item.get("timeUnit").and_then(|v| v.as_str()))
        .or_else(|| detail.get("timeUnit").and_then(|v| v.as_str()))
        .unwrap_or_default();

    let per = if unit.contains("MINUTE") {
        60
    } else if unit.contains("HOUR") {
        3_600
    } else if unit.contains("DAY") {
        86_400
    } else {
        // 单位未知时不猜。返回 None → Window::unconfirmed → UI 拒绝展示。
        return None;
    };
    Some(duration * per)
}

/// 解析一个额度对象。
///
/// `used` 可能直接给出，也可能只给 `remaining`，后者按 `limit - remaining` 推导。
/// **两者都无法得出时返回 `None`，绝不返回 0**——现有 AIQuotaMonitor 插件在
/// 此处填 0，导致缺字段被渲染成 0%（§4.4）。
fn parse_quota(obj: &serde_json::Value, window: Window) -> Option<Quota> {
    let limit = numeric_field(obj.get("limit"));
    let used = resolve_used(obj)?;

    Some(Quota {
        window,
        used_percent: None, // 由核心层从原始值统一派生
        used: Some(used),
        limit,
        unit: Some(QuotaUnit::Tokens),
        reset_at: RESET_KEYS
            .iter()
            .find_map(|k| obj.get(*k).and_then(iso8601)),
    })
}

/// 已用额度：直接取 `used`，否则由 `limit - remaining` 推导，都不可得时 `None`。
fn resolve_used(obj: &serde_json::Value) -> Option<u64> {
    if let Some(used) = numeric_field(obj.get("used")) {
        return Some(used);
    }
    let limit = numeric_field(obj.get("limit"))?;
    let remaining = numeric_field(obj.get("remaining"))?;
    Some(limit.saturating_sub(remaining))
}

fn iso8601(v: &serde_json::Value) -> Option<DateTime<Utc>> {
    let s = v.as_str()?;
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

//! DeepSeek 余额适配器。
//!
//! 端点 `GET https://api.deepseek.com/user/balance`，`Authorization: Bearer <key>`。
//! 契约见 `docs/architecture/provider-contracts.md`。

use std::str::FromStr;

use chrono::Utc;
use quota_core::keys;
use quota_core::{
    Balance, BalanceItem, BalanceKind, Currency, ErrorCategory, ProviderError, ProviderId,
    ProviderSnapshot, Site, SnapshotStatus,
};
use rust_decimal::Decimal;

use crate::{transport_issue, Provider, RawResponse};

pub const HOST: &str = "https://api.deepseek.com";
pub const PATH: &str = "/user/balance";

pub struct DeepSeek;

impl Provider for DeepSeek {
    fn parse(&self, raw: &RawResponse) -> Result<ProviderSnapshot, ProviderError> {
        classify(raw)?;

        // 走到这里说明状态码是 2xx，此时响应体必须是合法 JSON。
        let json = raw.json().ok_or_else(|| {
            ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: "响应体不是合法 JSON".into(),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                "deepseek.body_not_json",
            )
        })?;

        let infos = json
            .get("balance_infos")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                ProviderError::new(
                    ErrorCategory::UnexpectedResponse {
                        detail: "缺少 balance_infos 数组".into(),
                    },
                    keys::ERROR_UNEXPECTED_RESPONSE,
                    "deepseek.missing_balance_infos",
                )
            })?;

        let mut balances = Vec::new();
        for info in infos {
            if let Some(b) = parse_balance(info) {
                balances.push(b);
            }
        }

        if balances.is_empty() {
            // 有 balance_infos 但没有一条能解析出来，说明结构变了。
            // 不得静默返回空余额——那会被渲染成「余额 0」。
            return Err(ProviderError::new(
                ErrorCategory::UnexpectedResponse {
                    detail: "balance_infos 中没有可解析的条目".into(),
                },
                keys::ERROR_UNEXPECTED_RESPONSE,
                "deepseek.no_parsable_balance",
            ));
        }

        Ok(ProviderSnapshot {
            provider_id: ProviderId::DeepSeek,
            site: Site::Cn,
            fetched_at: Utc::now(),
            status: SnapshotStatus::Ok,
            quotas: Vec::new(), // 该接口不提供窗口额度，空是正常状态
            balances,
        })
    }
}

/// 分类器。
///
/// **判定顺序：传输错误 → 状态码 → 响应体。**
///
/// 状态码必须先于响应体解析：实测确认缺 Authorization 头时返回
/// HTTP 401 + **纯文本** `Authentication Fails (governor)`。
/// 若先判解析失败，鉴权失败会被误报成「接口结构变化」，
/// 用户看到的建议操作就完全错了。
pub fn classify(raw: &RawResponse) -> Result<(), ProviderError> {
    if let Some(e) = transport_issue(raw) {
        return Err(e);
    }

    let status = raw.status.ok_or_else(|| {
        ProviderError::new(
            ErrorCategory::Network,
            keys::ERROR_NETWORK,
            "deepseek.no_status",
        )
    })?;

    match status {
        401 | 403 => {
            // 实测两种鉴权失败走**不同的响应通道**：凭据无效返回 JSON，
            // 缺 Authorization 头返回纯文本。诊断码必须区分，
            // 否则用户反馈时无法判断是哪一条路径。
            let (detail, channel) = match raw.json().and_then(|j| {
                j.pointer("/error/type")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            }) {
                Some(t) => (t, "json"),
                None => ("鉴权失败（响应体非 JSON）".to_owned(), "text"),
            };
            Err(ProviderError::new(
                ErrorCategory::InvalidCredential,
                keys::ERROR_INVALID_CREDENTIAL,
                format!("deepseek.{status}.{channel}"),
            )
            .with_param("detail", detail))
        }
        429 => Err(ProviderError::new(
            ErrorCategory::RateLimited { retry_after: None },
            keys::ERROR_RATE_LIMITED,
            "deepseek.429",
        )),
        s if s >= 500 => Err(ProviderError::new(
            ErrorCategory::ProviderUnavailable,
            keys::ERROR_PROVIDER_UNAVAILABLE,
            format!("deepseek.{s}"),
        )),
        s if !(200..300).contains(&s) => Err(ProviderError::new(
            ErrorCategory::UnexpectedResponse {
                detail: format!("HTTP {s}"),
            },
            keys::ERROR_UNEXPECTED_RESPONSE,
            format!("deepseek.{s}"),
        )),
        _ => Ok(()),
    }
}

/// 解析单个币种条目。
///
/// 金额是**字符串**（实测 `"110.00"`），按十进制解析。
/// `currency` 或 `total_balance` 缺失时返回 `None`，由调用方决定如何处理，
/// 不在此处代入 0。
fn parse_balance(info: &serde_json::Value) -> Option<Balance> {
    let currency = Currency::parse(info.get("currency")?.as_str()?)?;

    let mut items = Vec::new();
    for (key, kind) in [
        ("total_balance", BalanceKind::Total),
        ("granted_balance", BalanceKind::Granted),
        ("topped_up_balance", BalanceKind::ToppedUp),
    ] {
        // 缺字段就不产生条目，而不是产生一个 0 值条目。
        if let Some(amount) = info.get(key).and_then(decimal_field) {
            items.push(BalanceItem { kind, amount });
        }
    }

    // total 是余额的最小充分信息，没有它这条就没有展示价值。
    if !items.iter().any(|i| i.kind == BalanceKind::Total) {
        return None;
    }

    Some(Balance { currency, items })
}

/// 十进制解析。**不经过 `f64`** —— 余额是要显示给用户看的钱。
fn decimal_field(v: &serde_json::Value) -> Option<Decimal> {
    match v {
        serde_json::Value::String(s) => Decimal::from_str(s).ok(),
        serde_json::Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

/// 多币种选择：优先 `CNY`，否则取首项。
///
/// 与现有 AIQuotaMonitor 插件的策略一致。调用方应在 UI 上标明当前币种，
/// 不隐式取首项而不告知用户。
pub fn preferred(balances: &[Balance]) -> Option<&Balance> {
    balances
        .iter()
        .find(|b| b.currency == Currency::Cny)
        .or_else(|| balances.first())
}

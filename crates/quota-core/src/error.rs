//! 结构化错误。
//!
//! 与 PROJECT_PLAN.md §4.4 的失败态枚举一一对应。UI 按 `category` 决定呈现
//! 方式与建议操作，**不解析 message 文本**。

use std::collections::BTreeMap;
use std::time::Duration;

use thiserror::Error;

/// 厂商错误。
///
/// **消息是本地化键而不是已渲染的字符串。** 两条理由：
///
/// 1. `quota-core` / `quota-providers` 不得依赖 GUI（§9.1），自然也不该知道
///    当前界面语言。`user_message: String` 会迫使核心层在构造错误时就本地化。
/// 2. 实测发现智谱的 `msg` 按站点本地化——国内站返回中文，国际站返回英文。
///    若把厂商的 msg 直接当用户消息，同一个错误在两个站点会呈现出不同语言，
///    与用户的界面语言设置无关。厂商 msg 只进诊断日志。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{category:?}: {message_key}")]
pub struct ProviderError {
    pub category: ErrorCategory,
    /// 本地化键，例如 `error.invalid_credential`。
    pub message_key: &'static str,
    pub message_params: BTreeMap<&'static str, String>,
    /// 诊断码，进日志与诊断导出，不直接展示给用户。
    pub diagnostic_code: String,
}

impl ProviderError {
    pub fn new(
        category: ErrorCategory,
        message_key: &'static str,
        diagnostic_code: impl Into<String>,
    ) -> Self {
        Self {
            category,
            message_key,
            message_params: BTreeMap::new(),
            diagnostic_code: diagnostic_code.into(),
        }
    }

    pub fn with_param(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.message_params.insert(key, value.into());
        self
    }

    /// 该错误是否应当触发退避重试。
    ///
    /// **判定依据是 category 而不是 HTTP 状态码**（§10.3）。
    /// 智谱鉴权失败时返回 HTTP 200，按状态码写的退避逻辑对它完全失效。
    pub fn should_backoff(&self) -> bool {
        matches!(
            self.category,
            ErrorCategory::RateLimited { .. }
                | ErrorCategory::Network
                | ErrorCategory::ProviderUnavailable
        )
    }

    /// 该错误是否由用户配置引起，需要用户介入才能恢复。
    ///
    /// 这类错误不应自动密集重试（§10.3）。
    pub fn needs_user_action(&self) -> bool {
        matches!(
            self.category,
            ErrorCategory::NotConfigured
                | ErrorCategory::InvalidCredential
                | ErrorCategory::IncompleteConfig
                | ErrorCategory::SecretStoreUnavailable
        )
    }
}

/// 失败态分类。与 §4.4 的枚举一一对应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorCategory {
    /// 尚未配置凭据。
    NotConfigured,
    /// 凭据无效或权限不足。
    InvalidCredential,
    /// 配置不完整：站点选错、缺组织/项目标识、接口返回空额度列表。
    IncompleteConfig,
    RateLimited {
        retry_after: Option<Duration>,
    },
    Network,
    Proxy,
    /// 厂商服务异常（5xx、维护中）。
    ProviderUnavailable,
    /// 响应结构与预期不符：缺字段、类型变化、未知窗口编码。
    ///
    /// **注意与 `InvalidCredential` 区分。** 实测发现 DeepSeek 缺 Authorization
    /// 头时返回 HTTP 401 + 纯文本，若先判解析失败就会把鉴权失败误报成接口变更。
    UnexpectedResponse {
        detail: String,
    },
    /// 本机安全存储不可用。
    SecretStoreUnavailable,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn 需要用户介入的错误不参与退避重试() {
        let e = ProviderError::new(
            ErrorCategory::InvalidCredential,
            "error.invalid_credential",
            "kimi.401",
        );
        assert!(e.needs_user_action());
        assert!(!e.should_backoff(), "凭据无效时反复重试只会浪费配额");
    }

    #[test]
    fn 限流与网络错误参与退避() {
        for c in [
            ErrorCategory::RateLimited { retry_after: None },
            ErrorCategory::Network,
            ErrorCategory::ProviderUnavailable,
        ] {
            let e = ProviderError::new(c, "k", "d");
            assert!(e.should_backoff());
            assert!(!e.needs_user_action());
        }
    }

    #[test]
    fn 错误参数用于本地化插值而非拼接文本() {
        let e = ProviderError::new(
            ErrorCategory::IncompleteConfig,
            "error.incomplete_config",
            "zhipu.empty",
        )
        .with_param("provider", "智谱");
        assert_eq!(
            e.message_params.get("provider").map(String::as_str),
            Some("智谱")
        );
        assert_eq!(e.message_key, "error.incomplete_config");
    }
}

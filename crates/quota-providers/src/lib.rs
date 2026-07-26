//! 三家厂商的响应分类与解析。
//!
//! 契约见 `docs/architecture/provider-contracts.md`，全部以实测 fixture 为准。
//!
//! # 本 crate 不做什么
//!
//! - **不发起网络请求。** 输入是已经拿到的 [`RawResponse`]，输出是
//!   [`ProviderSnapshot`] 或结构化错误。这样全部逻辑都能仅凭 fixture 测试，
//!   无需网络、无需凭据（§9.1）。
//! - **不写磁盘、不碰凭据存储、不更新 UI**（§9.2）。
//!
//! # 为什么每家自带分类器
//!
//! 三家的错误表达方式互不兼容（§7.3）：
//!
//! | 厂商 | 鉴权失败时 HTTP | 错误载体 |
//! |---|---|---|
//! | DeepSeek | 401 | JSON `error.type`，**或纯文本** |
//! | Kimi Code | 401 | 两种不同形态的 JSON |
//! | 智谱 | **200** | `body.code`（数字） |
//!
//! 核心层因此**不提供**「status 2xx 即成功」的共用判断——对智谱而言那个判断
//! 恒为真，会把鉴权失败当成功，继而渲染成 0%，正是 §4.4 禁止的行为。

#![forbid(unsafe_code)]

#[cfg(feature = "http")]
pub mod http;

pub mod deepseek;
pub mod kimi;
pub mod refresh;
pub mod request;
pub mod zhipu;

use quota_core::keys;
use quota_core::{ProviderError, ProviderSnapshot};

/// 一次 HTTP 响应的原始素材。
///
/// `body` 保持为**字符串**而不是已解析的 JSON：实测确认 DeepSeek 缺
/// Authorization 头时返回纯文本，若在这一层强制解析就无法把它交给分类器
/// 按状态码正确归类。
#[derive(Debug, Clone)]
pub struct RawResponse {
    /// 传输层失败时为 `None`（连接被拒、超时、TLS 失败）。
    pub status: Option<u16>,
    pub body: String,
    /// 传输层错误描述。存在时 `status` 必为 `None`。
    pub transport_error: Option<String>,
}

impl RawResponse {
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status: Some(status),
            body: body.into(),
            transport_error: None,
        }
    }

    pub fn transport_error(msg: impl Into<String>) -> Self {
        Self {
            status: None,
            body: String::new(),
            transport_error: Some(msg.into()),
        }
    }

    /// 尝试解析为 JSON。失败时返回 `None`，**不 panic**。
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_str(&self.body).ok()
    }
}

/// 厂商适配器的统一入口。
///
/// 实现者负责：构造请求所需的 host/头（由调用方发起请求）、分类响应、
/// 解析为统一模型。
pub trait Provider {
    /// 把原始响应转换为快照，或返回结构化错误。
    ///
    /// 实现必须遵守各自的判定顺序（见 `provider-contracts.md`）：
    /// DeepSeek 与 Kimi 的状态码判断先于响应体解析；智谱相反。
    fn parse(&self, raw: &RawResponse) -> Result<ProviderSnapshot, ProviderError>;
}

/// 传输层失败的统一处理，三家共通。
pub(crate) fn transport_issue(raw: &RawResponse) -> Option<ProviderError> {
    raw.transport_error.as_ref().map(|e| {
        ProviderError::new(
            quota_core::ErrorCategory::Network,
            keys::ERROR_NETWORK,
            "transport",
        )
        .with_param("detail", e.clone())
    })
}

/// 把字符串型数字转成 `u64`。
///
/// 实测确认 Kimi 的 `limit` / `used` / `remaining` 在 JSON 里都是**字符串**。
/// 转换失败时返回 `None`，**绝不返回 0**——现有 AIQuotaMonitor 插件在此处
/// 填 0，导致缺字段被渲染成 0%（§4.4）。
pub(crate) fn numeric_field(v: Option<&serde_json::Value>) -> Option<u64> {
    match v? {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => s.parse::<u64>().ok(),
        _ => None,
    }
}

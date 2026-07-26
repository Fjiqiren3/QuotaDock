//! 统一额度快照。
//!
//! 对应 `docs/architecture/data-model.md`。每个非显然的设计决策在此处标注它
//! 来自阶段 0 的哪条实测发现——没有实测依据的字段不进模型。

use std::time::Duration;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::ProviderError;

/// 稳定的内部厂商标识。
///
/// 不使用可翻译的显示名作为键（§12）。显示名由 UI 层按语言查表得到。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    KimiCode,
    DeepSeek,
    Zhipu,
}

impl ProviderId {
    /// 稳定的字符串键，用于配置文件与凭据存储的目标名。
    pub const fn as_key(self) -> &'static str {
        match self {
            Self::KimiCode => "kimi_code",
            Self::DeepSeek => "deepseek",
            Self::Zhipu => "zhipu",
        }
    }
}

/// 厂商站点。
///
/// 依据（§7.5）：智谱有 `open.bigmodel.cn` 与 `api.z.ai` 两个站点；
/// Kimi 的 `platform.kimi.ai` 与 `platform.kimi.com` 的 Key 互不通用，
/// 用错直接 401。
///
/// 端点 host 由本枚举决定，**不接受用户自定义 URL**（§10.3），
/// 否则凭据可能被发往第三方。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Site {
    /// 默认站点。配置迁移时 `site` 字段需要明确默认值（§12），
    /// 否则旧配置升级后会落到一个未定义的站点上。
    #[default]
    Cn,
    Global,
}

/// 一次刷新中，单个厂商的完整状态。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderSnapshot {
    pub provider_id: ProviderId,
    pub site: Site,
    pub fetched_at: DateTime<Utc>,
    pub status: SnapshotStatus,
    /// 窗口额度。该厂商本就不提供时为空——这是正常状态，不是错误。
    pub quotas: Vec<Quota>,
    pub balances: Vec<Balance>,
}

impl ProviderSnapshot {
    /// 是否有任何可展示的数据。
    ///
    /// 注意与「成功」区分：请求成功但厂商不提供该类数据时，
    /// 对应集合为空且状态为 `Ok`。
    pub fn has_data(&self) -> bool {
        !self.quotas.is_empty() || !self.balances.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SnapshotStatus {
    /// 数据有效。
    Ok,
    /// 展示的是缓存数据。UI 必须标明数据时间与「非最新」状态（§10.4）。
    Stale { cached_at: DateTime<Utc> },
    /// 本次刷新失败。`quotas` / `balances` 为空，**不得渲染成 0%**。
    Failed(ProviderError),
}

// ---------------------------------------------------------------------------
// 额度
// ---------------------------------------------------------------------------

/// 一个额度窗口的使用情况。
#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    pub window: Window,
    /// 已使用百分比 `0.0..=100.0`。
    ///
    /// 厂商直接给百分比时原样采用；只给原始值时由 [`Quota::derive_percent`]
    /// 在核心层统一派生，不在各 provider 里各算各的。
    pub used_percent: Option<f32>,
    pub used: Option<u64>,
    pub limit: Option<u64>,
    pub unit: Option<QuotaUnit>,
    /// 窗口重置时间。
    ///
    /// **必须是 `Option`**：实测确认智谱 `TOKENS_LIMIT` 的 5 小时窗口条目
    /// 不包含 `nextResetTime`（§7.4.1）。不能用「上次重置 + 5 小时」推算，
    /// 滚动窗口的起点不固定。
    pub reset_at: Option<DateTime<Utc>>,
}

impl Quota {
    /// 由原始值派生百分比。已有百分比时原样返回。
    ///
    /// `limit == 0` 时返回 `None` 而不是 0——除以零无意义，
    /// 而返回 0 会被渲染成「未使用」。
    pub fn derive_percent(&self) -> Option<f32> {
        if let Some(p) = self.used_percent {
            return Some(p);
        }
        let (used, limit) = (self.used?, self.limit?);
        if limit == 0 {
            return None;
        }
        Some((used as f64 / limit as f64 * 100.0) as f32)
    }

    /// 该条目是否可以展示。
    ///
    /// 窗口时长未确认时拒绝展示（§7.4）——智谱用未知的 `unit` 编码表达窗口时，
    /// 猜一个时长比不显示更糟。
    pub fn is_displayable(&self) -> bool {
        self.window.confirmed && self.derive_percent().is_some()
    }
}

/// 额度窗口。
///
/// 模型里**不出现 `five_hour` / `seven_day` 这类字段名**（§7.4）：
/// 两家的窗口定义不同（Kimi 长窗口按订阅激活日起每 7 天，智谱是「周」），
/// 且都可能新增窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub duration: Duration,
    /// 窗口时长是否已确认。
    ///
    /// 智谱用整数编码 `unit` 表达单位，实测观测到 3（小时）、6（周）、
    /// 5（含义未确认，仅见于 `TIME_LIMIT`）。遇到未确认的编码时适配器解出
    /// `confirmed: false`，UI 拒绝显示该条目，而不是折算成 0 或猜一个时长。
    pub confirmed: bool,
}

impl Window {
    pub const fn confirmed(duration: Duration) -> Self {
        Self {
            duration,
            confirmed: true,
        }
    }

    /// 时长无法确定时使用。`duration` 仅供诊断，不得用于展示。
    pub const fn unconfirmed(duration: Duration) -> Self {
        Self {
            duration,
            confirmed: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaUnit {
    Tokens,
    Requests,
    Calls,
}

// ---------------------------------------------------------------------------
// 余额
// ---------------------------------------------------------------------------

/// 账户余额，按币种分组。
///
/// 实测确认 DeepSeek 的 `balance_infos` 可能含多个币种条目。
/// 币种选择是**显式行为**并在 UI 标明，不隐式取首项。
#[derive(Debug, Clone, PartialEq)]
pub struct Balance {
    pub currency: Currency,
    pub items: Vec<BalanceItem>,
}

impl Balance {
    pub fn item(&self, kind: BalanceKind) -> Option<&BalanceItem> {
        self.items.iter().find(|i| i.kind == kind)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BalanceItem {
    pub kind: BalanceKind,
    /// **十进制，不用 `f64`。**
    ///
    /// 实测确认 DeepSeek 的金额是字符串（`"110.00"`）。转 `f64` 会引入
    /// 表示误差，而余额是要显示给用户看的钱。
    pub amount: Decimal,
}

/// 余额条目的语义。
///
/// 用条目数组而非固定字段：`granted` / `topped_up` 是 DeepSeek 特有语义，
/// Moonshot 开放平台用的是 `voucher` / `cash`。平铺进通用结构，
/// 接入第四家时就得继续加字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BalanceKind {
    Total,
    Granted,
    ToppedUp,
    Voucher,
    Cash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    Cny,
    Usd,
}

impl Currency {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "CNY" => Some(Self::Cny),
            "USD" => Some(Self::Usd),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn 百分比在只有原始值时由核心层派生() {
        let q = Quota {
            window: Window::confirmed(Duration::from_secs(5 * 3600)),
            used_percent: None,
            used: Some(250),
            limit: Some(1000),
            unit: Some(QuotaUnit::Tokens),
            reset_at: None,
        };
        assert_eq!(q.derive_percent(), Some(25.0));
    }

    #[test]
    fn 已有百分比时原样返回不重算() {
        let q = Quota {
            window: Window::confirmed(Duration::from_secs(3600)),
            used_percent: Some(42.0),
            used: None,
            limit: None,
            unit: None,
            reset_at: None,
        };
        assert_eq!(q.derive_percent(), Some(42.0));
    }

    #[test]
    fn 缺原始值且无百分比时返回none而非零() {
        let q = Quota {
            window: Window::confirmed(Duration::from_secs(3600)),
            used_percent: None,
            used: None,
            limit: Some(1000),
            unit: None,
            reset_at: None,
        };
        // 这是 §4.4 的核心纪律：无从计算时必须是 None。
        assert_eq!(q.derive_percent(), None);
        assert!(!q.is_displayable());
    }

    #[test]
    fn limit为零时返回none而非零() {
        let q = Quota {
            window: Window::confirmed(Duration::from_secs(3600)),
            used_percent: None,
            used: Some(0),
            limit: Some(0),
            unit: None,
            reset_at: None,
        };
        assert_eq!(
            q.derive_percent(),
            None,
            "除以零无意义，返回 0 会被渲染成未使用"
        );
    }

    #[test]
    fn 窗口未确认的条目不可展示() {
        let q = Quota {
            window: Window::unconfirmed(Duration::from_secs(0)),
            used_percent: Some(25.0),
            used: None,
            limit: None,
            unit: None,
            reset_at: None,
        };
        assert!(
            !q.is_displayable(),
            "智谱未知 unit 编码时，猜一个时长比不显示更糟"
        );
    }
}

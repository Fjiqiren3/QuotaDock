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
///
/// # 为什么 DeepSeek 要单独 rename
///
/// `rename_all = "snake_case"` 会把 `DeepSeek` 变成 `deep_seek`，而
/// [`Self::as_key`] 给的是 `deepseek`。两者曾经同时存在于磁盘上：
/// config.json 写 `deep_seek`，而 cache.json、日志、诊断导出、
/// **以及凭据存储的目标名**（`QuotaDock.deepseek.cn`）写 `deepseek`。
///
/// 光是不好看倒也罢了，真正的风险是将来有人「统一一下」把 `as_key`
/// 改成 `deep_seek`——那会让凭据存储的目标名跟着变，用户已保存的凭据
/// 当场变成找不到。所以对齐的方向只能是让 serde 迁就 `as_key`。
///
/// `alias` 收下旧写法：已经写成 `deep_seek` 的配置文件照样读得进来，
/// 不会被当成损坏文件而丢掉用户的设置（§12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    KimiCode,
    #[serde(rename = "deepseek", alias = "deep_seek")]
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

/// 超过刷新间隔的多少倍就认定数据过期。
///
/// 取 3 是为了留出容错：调度本身有抖动，网络也可能偶尔慢一轮。
/// 这个阈值判的是「刷新根本没在跑」，不是「这轮迟到了几秒」。
pub const STALE_AFTER_INTERVALS: u32 = 3;

/// 把放太久的 `Ok` 快照降级为 `Stale`。
///
/// # 为什么需要这个
///
/// `Stale` 原本只有一个来源：刷新执行了、失败了、回退到缓存。
/// 那覆盖不了**刷新压根没执行**的情况——后台线程死了、系统挂起太久、
/// 调度被卡住。这些情况下快照会一直保持 `Ok` 加一个很旧的 `fetched_at`，
/// 于是托盘上那个数字看起来跟刚刷新出来的一模一样。
///
/// 这正是 §4.4 要防的：**宁可说不知道，也不能让人以为是新的**。
/// 数据的新鲜度是时间的函数，不该只由「上次刷新走到了哪个分支」决定。
///
/// 时钟倒退（用户改了系统时间、虚拟机恢复快照）会算出负的年龄，
/// 这里当作不过期——因为倒退不能证明数据旧，凭一个可疑的时钟去
/// 标记「过期」只会误报。
pub fn demote_stale(
    snapshots: &[ProviderSnapshot],
    now: DateTime<Utc>,
    interval: Duration,
) -> Vec<ProviderSnapshot> {
    let max_age = i64::try_from(interval.as_secs())
        .unwrap_or(i64::MAX)
        .saturating_mul(i64::from(STALE_AFTER_INTERVALS));

    snapshots
        .iter()
        .map(|s| {
            let too_old = now.signed_duration_since(s.fetched_at).num_seconds() > max_age;
            if too_old && s.status == SnapshotStatus::Ok {
                ProviderSnapshot {
                    status: SnapshotStatus::Stale {
                        cached_at: s.fetched_at,
                    },
                    ..s.clone()
                }
            } else {
                s.clone()
            }
        })
        .collect()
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

#[cfg(test)]
mod 厂商标识 {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const 全部: [ProviderId; 3] = [
        ProviderId::KimiCode,
        ProviderId::DeepSeek,
        ProviderId::Zhipu,
    ];

    #[test]
    fn 序列化写法与as_key一致() {
        // 这条锁住的是磁盘上的写法只有一种。
        //
        // 曾经有两种：config.json 走 serde 写 `deep_seek`，
        // cache.json / 日志 / 诊断 / 凭据存储目标名走 as_key 写 `deepseek`。
        // 同一家厂商在同一台机器上有两个名字，排查问题时极易被误导。
        for id in 全部 {
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(
                json,
                format!("\"{}\"", id.as_key()),
                "{id:?} 的 serde 写法与 as_key 不一致"
            );
        }
    }

    #[test]
    fn 旧写法的配置仍然读得进来() {
        // 磁盘上已经存在写着 `deep_seek` 的配置。读不进来会被当成损坏文件，
        // 用户的厂商启用状态与站点设置会被静默重置。
        let old: ProviderId = serde_json::from_str("\"deep_seek\"").unwrap();
        assert_eq!(old, ProviderId::DeepSeek);
    }

    #[test]
    fn 凭据存储的目标名不会因为序列化改动而变() {
        // 目标名进了 Windows 凭据管理器与 macOS 钥匙串。它一变，
        // 用户已保存的凭据当场就找不到了，而且没有任何报错——
        // 只会显示「未配置」。这条测试是那个后果的守门人。
        assert_eq!(ProviderId::DeepSeek.as_key(), "deepseek");
        assert_eq!(ProviderId::KimiCode.as_key(), "kimi_code");
        assert_eq!(ProviderId::Zhipu.as_key(), "zhipu");
    }
}

#[cfg(test)]
mod 过期降级 {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::error::{ErrorCategory, ProviderError};

    const INTERVAL: Duration = Duration::from_secs(900); // 15 分钟

    fn 快照(status: SnapshotStatus, 秒前: i64) -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: ProviderId::DeepSeek,
            site: Site::Cn,
            fetched_at: 现在() - chrono::Duration::seconds(秒前),
            status,
            quotas: Vec::new(),
            balances: Vec::new(),
        }
    }

    fn 现在() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn 刚取到的数据不动() {
        let s = demote_stale(&[快照(SnapshotStatus::Ok, 60)], 现在(), INTERVAL);
        assert_eq!(s[0].status, SnapshotStatus::Ok);
    }

    #[test]
    fn 在阈值内的抖动不算过期() {
        // 调度每分钟醒一次，实际间隔本就会比设定值多出几十秒。
        // 略微迟到就报「缓存」是误报，用户会学会无视这个提示。
        let s = demote_stale(&[快照(SnapshotStatus::Ok, 1000)], 现在(), INTERVAL);
        assert_eq!(s[0].status, SnapshotStatus::Ok);
    }

    #[test]
    fn 超过三倍间隔就降级为缓存() {
        // 这是刷新线程死掉时唯一会说话的地方：
        // 没有它，托盘上那个数字会一直看起来像是刚刷新的。
        let old = 快照(SnapshotStatus::Ok, 900 * 3 + 1);
        let s = demote_stale(std::slice::from_ref(&old), 现在(), INTERVAL);
        assert_eq!(
            s[0].status,
            SnapshotStatus::Stale {
                cached_at: old.fetched_at
            },
            "旧数据必须自报是缓存"
        );
    }

    #[test]
    fn 阈值随用户设定的间隔一起放大() {
        // 用户把间隔设成 24 小时，那 2 小时前的数据就是正常的。
        let 一天 = Duration::from_secs(86_400);
        let s = demote_stale(&[快照(SnapshotStatus::Ok, 7200)], 现在(), 一天);
        assert_eq!(s[0].status, SnapshotStatus::Ok);
    }

    #[test]
    fn 失败状态不会被改写成缓存() {
        // Failed 比 Stale 更严重，降级会掩盖真正的错误信息。
        let err = ProviderError::new(ErrorCategory::Network, "error.network", "net.timeout");
        let s = demote_stale(
            &[快照(SnapshotStatus::Failed(err.clone()), 999_999)],
            现在(),
            INTERVAL,
        );
        assert_eq!(s[0].status, SnapshotStatus::Failed(err));
    }

    #[test]
    fn 时钟倒退不会误判为过期() {
        // 改系统时间、虚拟机恢复快照都会让 fetched_at 跑到未来。
        // 倒退不能证明数据旧，据此报「过期」只是误报。
        let s = demote_stale(&[快照(SnapshotStatus::Ok, -100_000)], 现在(), INTERVAL);
        assert_eq!(s[0].status, SnapshotStatus::Ok);
    }

    #[test]
    fn 不改动原始快照() {
        // 降级只用于展示。写回缓存会把「本次真的刷新成功过」这件事抹掉。
        let 原 = vec![快照(SnapshotStatus::Ok, 999_999)];
        let _ = demote_stale(&原, 现在(), INTERVAL);
        assert_eq!(原[0].status, SnapshotStatus::Ok);
    }
}

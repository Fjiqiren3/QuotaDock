//! 系统栏摘要。
//!
//! 对应 PROJECT_PLAN.md §5.1.1。
//!
//! # 为什么规则在核心层而像素不在
//!
//! 「显示哪一家、显示什么数字、什么状态」是规则，各平台一致，且又是一处
//! §4.4 的战场——失败时绝不能显示 `0%`。规则放在这里可以测。
//!
//! 「怎么把它画成 16×16 的位图」是平台的事，留在应用层。
//!
//! # 各平台怎么用它
//!
//! - **Windows**：通知区域只能放图标，没有文字位。[`Summary::glyph`] 是
//!   画进图标里的那一两个字符，[`Summary::tooltip_lines`] 是悬停文本。
//! - **macOS**：菜单栏支持文字，直接用 [`Summary::menubar_text`]。
//! - Linux：图标 + tooltip，与 Windows 同构（1.0 不发布，见 18.13）。

use crate::model::{ProviderId, ProviderSnapshot, SnapshotStatus};

/// 摘要的显示状态。决定图标的配色与字形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryState {
    /// 有可用数据。
    Ok,
    /// 展示的是缓存。
    Stale,
    /// 该厂商刷新失败。
    Failed,
    /// 尚未配置任何厂商，或主厂商未启用。
    NotConfigured,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub state: SummaryState,
    /// 主厂商。未配置时为 `None`。
    pub provider: Option<ProviderId>,
    /// 已用百分比 `0..=100`。
    ///
    /// **失败或未配置时必须是 `None`**，绝不是 `Some(0)`——
    /// 图标上的 0 会被读成「还没用」（§4.4）。
    pub used_percent: Option<u8>,
    /// 悬停提示的逐行内容。每行是「厂商名 + 状态或数值」。
    pub tooltip_lines: Vec<String>,
}

impl Summary {
    /// 画进图标里的字符。
    ///
    /// 通知区域只有十几个像素，放不下两位数，因此正常时只放**十位数字**，
    /// 精确值交给环形进度与 tooltip。
    pub fn glyph(&self) -> &'static str {
        match self.state {
            SummaryState::NotConfigured => "—",
            SummaryState::Failed => "!",
            SummaryState::Ok | SummaryState::Stale => match self.used_percent {
                // 100% 单独处理：十位是 "10"，放不下，用满环加 "F" 表示用尽。
                Some(100) => "F",
                Some(p) => TENS[(p / 10) as usize],
                // 有数据但算不出百分比：不编一个数字出来。
                None => "?",
            },
        }
    }

    /// macOS 菜单栏文字。
    pub fn menubar_text(&self) -> String {
        let Some(provider) = self.provider else {
            return "QuotaDock".into();
        };
        let initial = short_name(provider);
        match self.state {
            SummaryState::NotConfigured => format!("{initial} —"),
            SummaryState::Failed => format!("{initial} !"),
            SummaryState::Ok | SummaryState::Stale => match self.used_percent {
                Some(p) => format!("{initial} {p}%"),
                None => format!("{initial} ?"),
            },
        }
    }
}

const TENS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn short_name(p: ProviderId) -> &'static str {
    match p {
        ProviderId::KimiCode => "K",
        ProviderId::DeepSeek => "D",
        ProviderId::Zhipu => "Z",
    }
}

fn display_name(p: ProviderId) -> &'static str {
    match p {
        ProviderId::KimiCode => "Kimi Code",
        ProviderId::DeepSeek => "DeepSeek",
        ProviderId::Zhipu => "智谱",
    }
}

/// 由快照与主厂商推出摘要。
///
/// `primary` 决定图标显示哪一家（§5.3：固定一个主厂商，不做轮播）；
/// tooltip 则列出全部已启用的厂商。
pub fn summarize(snapshots: &[ProviderSnapshot], primary: Option<ProviderId>) -> Summary {
    let tooltip_lines = snapshots.iter().map(tooltip_line).collect();

    let Some(primary) = primary else {
        return Summary {
            state: SummaryState::NotConfigured,
            provider: None,
            used_percent: None,
            tooltip_lines,
        };
    };

    let Some(snap) = snapshots.iter().find(|s| s.provider_id == primary) else {
        // 主厂商已配置但还没刷新过。
        return Summary {
            state: SummaryState::NotConfigured,
            provider: Some(primary),
            used_percent: None,
            tooltip_lines,
        };
    };

    let state = match snap.status {
        SnapshotStatus::Ok => SummaryState::Ok,
        SnapshotStatus::Stale { .. } => SummaryState::Stale,
        SnapshotStatus::Failed(_) => SummaryState::Failed,
    };

    // 失败时不取任何数值：即便快照里恰好残留了数据，图标上显示它也是错的。
    let used_percent = if state == SummaryState::Failed {
        None
    } else {
        primary_percent(snap)
    };

    Summary {
        state,
        provider: Some(primary),
        used_percent,
        tooltip_lines,
    }
}

/// 主厂商在图标上显示哪一个窗口的百分比。
///
/// 取**最短的可展示窗口**：短窗口最容易触顶，也是用户最需要瞥一眼的那个。
/// 不可展示的条目（窗口未确认、算不出百分比）直接跳过，而不是退而求其次
/// 显示一个不可信的数字。
fn primary_percent(snap: &ProviderSnapshot) -> Option<u8> {
    snap.quotas
        .iter()
        .filter(|q| q.is_displayable())
        .min_by_key(|q| q.window.duration)
        .and_then(|q| q.derive_percent())
        .map(|p| p.clamp(0.0, 100.0).round() as u8)
}

fn tooltip_line(s: &ProviderSnapshot) -> String {
    let name = display_name(s.provider_id);
    match &s.status {
        SnapshotStatus::Failed(_) => format!("{name}  刷新失败"),
        SnapshotStatus::Stale { .. } => format!("{name}  {}（缓存）", quota_summary(s)),
        SnapshotStatus::Ok => format!("{name}  {}", quota_summary(s)),
    }
}

fn quota_summary(s: &ProviderSnapshot) -> String {
    let mut parts: Vec<String> = s
        .quotas
        .iter()
        .filter(|q| q.is_displayable())
        .filter_map(|q| {
            let p = q.derive_percent()?;
            let secs = q.window.duration.as_secs();
            let label = if secs >= 86_400 {
                format!("{}d", secs / 86_400)
            } else {
                format!("{}h", secs / 3_600)
            };
            Some(format!("{label} {}%", p.round() as u8))
        })
        .collect();

    for b in &s.balances {
        if let Some(total) = b.item(crate::model::BalanceKind::Total) {
            parts.push(format!("{:?} {}", b.currency, total.amount));
        }
    }

    if parts.is_empty() {
        // 有快照但没有可展示内容。说清楚，不要留空。
        "无可展示数据".into()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use chrono::Utc;

    use super::*;
    use crate::error::{ErrorCategory, ProviderError};
    use crate::model::{Quota, Site, Window};

    fn snap(id: ProviderId, status: SnapshotStatus, quotas: Vec<Quota>) -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: id,
            site: Site::Cn,
            fetched_at: Utc::now(),
            status,
            quotas,
            balances: Vec::new(),
        }
    }

    fn quota(secs: u64, percent: Option<f32>, confirmed: bool) -> Quota {
        Quota {
            window: if confirmed {
                Window::confirmed(Duration::from_secs(secs))
            } else {
                Window::unconfirmed(Duration::from_secs(secs))
            },
            used_percent: percent,
            used: None,
            limit: None,
            unit: None,
            reset_at: None,
        }
    }

    fn failed() -> SnapshotStatus {
        SnapshotStatus::Failed(ProviderError::new(
            ErrorCategory::InvalidCredential,
            "k",
            "d",
        ))
    }

    #[test]
    fn 失败时不显示任何数字() {
        // 这是 §4.4 在系统栏上的落地：图标上的 0 会被读成「还没用」。
        let s = summarize(
            &[snap(
                ProviderId::Zhipu,
                failed(),
                vec![quota(3600, Some(80.0), true)],
            )],
            Some(ProviderId::Zhipu),
        );
        assert_eq!(s.state, SummaryState::Failed);
        assert_eq!(s.used_percent, None, "失败时绝不能带出数值");
        assert_eq!(s.glyph(), "!");
        assert_eq!(s.menubar_text(), "Z !");
    }

    #[test]
    fn 未配置时显示破折号而不是零() {
        let s = summarize(&[], None);
        assert_eq!(s.state, SummaryState::NotConfigured);
        assert_eq!(s.used_percent, None);
        assert_eq!(s.glyph(), "—");
    }

    #[test]
    fn 主厂商已配置但尚未刷新时不显示数字() {
        let s = summarize(&[], Some(ProviderId::KimiCode));
        assert_eq!(s.state, SummaryState::NotConfigured);
        assert_eq!(s.glyph(), "—");
        assert_eq!(s.provider, Some(ProviderId::KimiCode));
    }

    #[test]
    fn 图标取最短的可展示窗口() {
        // 短窗口最容易触顶，是用户最需要瞥一眼的那个。
        let s = summarize(
            &[snap(
                ProviderId::KimiCode,
                SnapshotStatus::Ok,
                vec![
                    quota(604_800, Some(10.0), true), // 7 天
                    quota(18_000, Some(72.0), true),  // 5 小时
                ],
            )],
            Some(ProviderId::KimiCode),
        );
        assert_eq!(s.used_percent, Some(72), "应取 5 小时那条");
        assert_eq!(s.glyph(), "7", "图标只放十位");
    }

    #[test]
    fn 跳过不可展示的窗口而不是退而求其次() {
        // 窗口未确认时显示它的数字是不可信的（§7.4）。
        let s = summarize(
            &[snap(
                ProviderId::Zhipu,
                SnapshotStatus::Ok,
                vec![
                    quota(3600, Some(99.0), false),  // 未确认，最短——但不能用
                    quota(18_000, Some(25.0), true), // 5 小时，可用
                ],
            )],
            Some(ProviderId::Zhipu),
        );
        assert_eq!(s.used_percent, Some(25), "不得取未确认窗口的 99");
    }

    #[test]
    fn 有数据但都算不出百分比时显示问号() {
        let s = summarize(
            &[snap(
                ProviderId::Zhipu,
                SnapshotStatus::Ok,
                vec![quota(18_000, None, true)],
            )],
            Some(ProviderId::Zhipu),
        );
        assert_eq!(s.used_percent, None);
        assert_eq!(s.glyph(), "?", "不编一个数字出来");
    }

    #[test]
    fn 用尽时用f而不是截断的十位() {
        // 100 的十位是 "10"，两个字符放不下。
        let s = summarize(
            &[snap(
                ProviderId::DeepSeek,
                SnapshotStatus::Ok,
                vec![quota(18_000, Some(100.0), true)],
            )],
            Some(ProviderId::DeepSeek),
        );
        assert_eq!(s.used_percent, Some(100));
        assert_eq!(s.glyph(), "F");
        assert_eq!(s.menubar_text(), "D 100%", "菜单栏有空间，给精确值");
    }

    #[test]
    fn 陈旧数据仍显示数值但状态可区分() {
        let s = summarize(
            &[snap(
                ProviderId::Zhipu,
                SnapshotStatus::Stale {
                    cached_at: Utc::now(),
                },
                vec![quota(18_000, Some(40.0), true)],
            )],
            Some(ProviderId::Zhipu),
        );
        assert_eq!(s.state, SummaryState::Stale);
        assert_eq!(s.used_percent, Some(40), "陈旧不等于没有数据");
        assert_eq!(s.glyph(), "4");
    }

    #[test]
    fn tooltip列出全部厂商而不只是主厂商() {
        // 图标只能显示一家，tooltip 是用户看全貌的地方。
        let s = summarize(
            &[
                snap(
                    ProviderId::Zhipu,
                    SnapshotStatus::Ok,
                    vec![quota(18_000, Some(25.0), true)],
                ),
                snap(ProviderId::KimiCode, failed(), vec![]),
            ],
            Some(ProviderId::Zhipu),
        );
        assert_eq!(s.tooltip_lines.len(), 2);
        assert!(s.tooltip_lines[0].contains("智谱"));
        assert!(s.tooltip_lines[0].contains("5h 25%"));
        assert!(
            s.tooltip_lines[1].contains("刷新失败"),
            "失败的那家也要列出来"
        );
    }

    #[test]
    fn tooltip里没有可展示内容时说清楚而不是留空() {
        let s = summarize(
            &[snap(ProviderId::Zhipu, SnapshotStatus::Ok, vec![])],
            Some(ProviderId::Zhipu),
        );
        assert!(s.tooltip_lines[0].contains("无可展示数据"));
    }
}

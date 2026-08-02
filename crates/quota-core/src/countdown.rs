//! 额度刷新倒计时标签。
//!
//! 对应配置项 `appearance.show_reset_countdown`（默认关闭）。
//!
//! 任务栏上 Kimi/智谱的 "5h"/"7d" 是静态窗口标签；开启倒计时后改为
//! 「距额度刷新的剩余时间 + 周期后缀」，例如 `4.2h/5h`。
//!
//! 拿不到 `reset_at` 或它已经过期时返回 `None`，由调用方回退到原静态
//! 标签——显示一个编出来的倒计时比不显示更糟（§4.4 同源）。
//!
//! `now` 由调用方注入，便于测试；前端（TypeScript）有一份同款实现，
//! 两边输出必须逐字一致。

use chrono::{DateTime, Utc};

const HOUR_SECS: u64 = 3_600;
const DAY_SECS: u64 = 86_400;

/// 距重置的剩余时间标签，带周期后缀（如 `4.2h/5h`、`6d/7d`、`45min/5h`）。
///
/// - 剩余 >= 24h：天数向下取整（`6d/7d`）。
/// - 1h <= 剩余 < 24h：小时保留 1 位小数（`4.2h/5h`、`20.2h/7d`）。
/// - 剩余 < 1h：分钟向下取整（`45min/5h`）。
/// - `reset_at` 已过期：`None`，调用方回退原标签。
pub fn reset_countdown_label(
    reset_at: DateTime<Utc>,
    window_secs: u64,
    now: DateTime<Utc>,
) -> Option<String> {
    let remaining = (reset_at - now).num_seconds();
    if remaining <= 0 {
        return None;
    }
    let remaining = remaining as u64;
    let suffix = window_suffix(window_secs);

    let text = if remaining >= DAY_SECS {
        format!("{}d", remaining / DAY_SECS)
    } else if remaining >= HOUR_SECS {
        format!("{:.1}h", remaining as f64 / HOUR_SECS as f64)
    } else {
        format!("{}min", remaining / 60)
    };
    Some(format!("{text}/{suffix}"))
}

/// 窗口周期的后缀：18000 秒 → `5h`，604800 秒 → `7d`。
///
/// 与 summary.rs 的窗口标签同一套规则，不写死具体数值——窗口时长由厂商定义。
fn window_suffix(window_secs: u64) -> String {
    if window_secs >= DAY_SECS {
        format!("{}d", window_secs / DAY_SECS)
    } else {
        format!("{}h", window_secs / HOUR_SECS)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use chrono::Duration;

    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).expect("测试时间戳必须合法")
    }

    #[test]
    fn 剩余超过一天时按天数向下取整() {
        let now = at(0);
        // 6.5 天 → 6d，不四舍五入成 7。
        let label = reset_countdown_label(now + Duration::hours(6 * 24 + 12), 604_800, now);
        assert_eq!(label.as_deref(), Some("6d/7d"));
    }

    #[test]
    fn 剩余不足一天时保留一位小数() {
        let now = at(0);
        let label = reset_countdown_label(now + Duration::seconds(15_120), 18_000, now);
        assert_eq!(label.as_deref(), Some("4.2h/5h"), "15120 秒 = 4.2 小时");
    }

    #[test]
    fn 长窗口不足一天时后缀仍是周期() {
        let now = at(0);
        // 20.2 小时的剩余，窗口是 7 天：后缀跟随窗口而不是剩余。
        let label = reset_countdown_label(now + Duration::seconds(72_720), 604_800, now);
        assert_eq!(label.as_deref(), Some("20.2h/7d"));
    }

    #[test]
    fn 剩余不足一小时时按分钟向下取整() {
        let now = at(0);
        let label = reset_countdown_label(now + Duration::seconds(45 * 60 + 30), 18_000, now);
        assert_eq!(label.as_deref(), Some("45min/5h"));
    }

    #[test]
    fn 刚好一天整走天数分支() {
        let now = at(0);
        let label = reset_countdown_label(now + Duration::hours(24), 604_800, now);
        assert_eq!(label.as_deref(), Some("1d/7d"));
    }

    #[test]
    fn 已过期或恰好在当前时刻返回none() {
        let now = at(1_000);
        assert_eq!(reset_countdown_label(now, 18_000, now), None);
        assert_eq!(
            reset_countdown_label(now - Duration::hours(1), 18_000, now),
            None,
            "过期的重置时间不能显示成 0min"
        );
    }

    #[test]
    fn 后缀跟随窗口时长() {
        assert_eq!(window_suffix(18_000), "5h");
        assert_eq!(window_suffix(604_800), "7d");
    }
}

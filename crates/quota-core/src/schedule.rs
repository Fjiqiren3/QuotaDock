//! 刷新调度。
//!
//! 对应 PROJECT_PLAN.md §11。
//!
//! # 为什么是纯决策函数
//!
//! 调度逻辑不绑定异步运行时，也不持有定时器：输入是「当前时间 + 当前状态 +
//! 策略」，输出是一个 [`Decision`]。这样全部规则都能用普通单元测试覆盖，
//! 不需要 sleep、不需要 mock 时钟、不需要 Tokio。真正的定时器由上层持有。

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::error::ProviderError;

/// 用户可配置的刷新间隔范围（§11）。
pub const MIN_USER_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const MAX_USER_INTERVAL: Duration = Duration::from_secs(1440 * 60);

/// 默认刷新间隔。
///
/// 新安装默认 10 分钟。用户仍可在设置里改为 5–1440 分钟，
/// 各厂商自己的最小间隔与退避规则继续优先生效（§11、§17.2）。
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// 启动后的短延迟，避免系统登录时立即竞争网络（§11）。
pub const STARTUP_DELAY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshPolicy {
    /// 用户设置的间隔。构造时会被夹到 [`MIN_USER_INTERVAL`]..=[`MAX_USER_INTERVAL`]。
    pub interval: Duration,
    /// 该厂商自己的最小间隔下限保护。
    ///
    /// 用户可以把全局间隔设到 5 分钟，但某些厂商的限流会因此被触发，
    /// 所以每个 provider 另有下限，取二者较大值（§11）。
    pub provider_min_interval: Duration,
    /// 详情窗未打开时的降频倍数（§11）。
    pub idle_multiplier: u32,
}

impl Default for RefreshPolicy {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            provider_min_interval: MIN_USER_INTERVAL,
            idle_multiplier: 3,
        }
    }
}

impl RefreshPolicy {
    /// 生效间隔：用户设置与厂商下限取较大值，再按可见性降频。
    pub fn effective_interval(&self, visible: bool) -> Duration {
        let base = self
            .interval
            .clamp(MIN_USER_INTERVAL, MAX_USER_INTERVAL)
            .max(self.provider_min_interval);
        if visible {
            base
        } else {
            base.saturating_mul(self.idle_multiplier.max(1))
        }
    }
}

/// 单个厂商的刷新状态。
#[derive(Debug, Clone, Default)]
pub struct RefreshState {
    pub last_attempt: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    /// 是否有请求正在进行。手动刷新也必须遵守，防止并发重复请求（§11）。
    pub in_flight: bool,
    pub consecutive_failures: u32,
    /// 上次失败的错误。用于决定是否退避、是否需要用户介入。
    pub last_error: Option<ProviderError>,
}

/// 环境条件。这些是全局的，不属于某个厂商。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conditions {
    pub online: bool,
    /// 详情窗是否打开。未打开时降频（§11）。
    pub detail_visible: bool,
    /// 系统是否处于休眠/挂起。
    pub suspended: bool,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            online: true,
            detail_visible: false,
            suspended: false,
        }
    }
}

/// 触发来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 定时器到点。
    Scheduled,
    /// 用户点了刷新。绕过下一次计划时间，但仍受并发保护（§11）。
    Manual,
    /// 休眠唤醒、网络恢复、凭据更新后的重排（§11）。
    Resumed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Refresh,
    Skip(SkipReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// 已有请求在途。
    InFlight,
    Offline,
    Suspended,
    /// 还没到下次刷新时间。
    NotDue {
        remaining: Duration,
    },
    /// 正在退避。
    BackingOff {
        remaining: Duration,
    },
    /// 错误需要用户介入，自动刷新不会有不同结果（§10.3）。
    NeedsUserAction,
}

/// 决定此刻是否应当刷新某个厂商。
///
/// 规则优先级（从高到低）：
///
/// 1. **在途请求** —— 任何触发都不得并发重复请求，手动刷新也一样。
/// 2. **休眠 / 离线** —— 不发起请求。
/// 3. **需要用户介入的错误** —— 凭据无效时反复重试只会浪费配额，
///    但手动刷新可以突破（用户可能刚更新了凭据）。
/// 4. **退避** —— 限流与网络错误按指数退避。手动刷新同样受限，
///    否则用户连点会加重限流。
/// 5. **到点判断** —— 手动与恢复触发绕过。
pub fn decide(
    trigger: Trigger,
    policy: &RefreshPolicy,
    state: &RefreshState,
    cond: &Conditions,
    now: DateTime<Utc>,
) -> Decision {
    if state.in_flight {
        return Decision::Skip(SkipReason::InFlight);
    }
    if cond.suspended {
        return Decision::Skip(SkipReason::Suspended);
    }
    if !cond.online {
        return Decision::Skip(SkipReason::Offline);
    }

    // 需要用户介入的错误：自动刷新不会有不同结果，但手动刷新要放行,
    // 因为用户很可能就是刚改完凭据来点的。
    if trigger != Trigger::Manual
        && state
            .last_error
            .as_ref()
            .is_some_and(ProviderError::needs_user_action)
    {
        return Decision::Skip(SkipReason::NeedsUserAction);
    }

    // 退避对手动刷新同样生效：连点只会加重限流。
    if let Some(remaining) = backoff_remaining(state, now) {
        return Decision::Skip(SkipReason::BackingOff { remaining });
    }

    if trigger == Trigger::Manual || trigger == Trigger::Resumed {
        return Decision::Refresh;
    }

    match due_in(policy, state, cond, now) {
        Some(remaining) => Decision::Skip(SkipReason::NotDue { remaining }),
        None => Decision::Refresh,
    }
}

/// 距离下次到点还有多久。已到点时返回 `None`。
fn due_in(
    policy: &RefreshPolicy,
    state: &RefreshState,
    cond: &Conditions,
    now: DateTime<Utc>,
) -> Option<Duration> {
    let last = state.last_attempt?;
    let interval = policy.effective_interval(cond.detail_visible);
    let elapsed = (now - last).to_std().ok()?;
    interval.checked_sub(elapsed).filter(|d| !d.is_zero())
}

/// 退避剩余时间。未处于退避中时返回 `None`。
///
/// 指数退避，上限 30 分钟。仅对 `should_backoff` 的错误生效——
/// 判定依据是 [`ProviderError`] 的分类而不是 HTTP 状态码（§10.3），
/// 因为智谱鉴权失败时返回 HTTP 200。
fn backoff_remaining(state: &RefreshState, now: DateTime<Utc>) -> Option<Duration> {
    let err = state.last_error.as_ref()?;
    if !err.should_backoff() || state.consecutive_failures == 0 {
        return None;
    }
    let last = state.last_attempt?;

    let exp = state.consecutive_failures.min(6);
    let wait =
        Duration::from_secs(30u64.saturating_mul(1u64 << exp)).min(Duration::from_secs(30 * 60));

    let elapsed = (now - last).to_std().ok()?;
    wait.checked_sub(elapsed).filter(|d| !d.is_zero())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::error::ErrorCategory;

    fn t(secs_ago: i64, now: DateTime<Utc>) -> DateTime<Utc> {
        now - chrono::Duration::seconds(secs_ago)
    }

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_768_464_000, 0).expect("固定时间戳")
    }

    #[test]
    fn 新安装默认每十分钟刷新() {
        assert_eq!(DEFAULT_INTERVAL, Duration::from_secs(10 * 60));
        assert_eq!(RefreshPolicy::default().interval, DEFAULT_INTERVAL);
    }

    fn err(cat: ErrorCategory) -> ProviderError {
        ProviderError::new(cat, "k", "d")
    }

    #[test]
    fn 在途请求时任何触发都不得并发() {
        let state = RefreshState {
            in_flight: true,
            ..Default::default()
        };
        for trigger in [Trigger::Scheduled, Trigger::Manual, Trigger::Resumed] {
            assert_eq!(
                decide(
                    trigger,
                    &RefreshPolicy::default(),
                    &state,
                    &Conditions::default(),
                    now()
                ),
                Decision::Skip(SkipReason::InFlight),
                "{trigger:?}：手动刷新也必须防止并发重复请求"
            );
        }
    }

    #[test]
    fn 离线与休眠时不发起请求() {
        let p = RefreshPolicy::default();
        let s = RefreshState::default();

        let offline = Conditions {
            online: false,
            ..Default::default()
        };
        assert_eq!(
            decide(Trigger::Manual, &p, &s, &offline, now()),
            Decision::Skip(SkipReason::Offline)
        );

        let suspended = Conditions {
            suspended: true,
            ..Default::default()
        };
        assert_eq!(
            decide(Trigger::Scheduled, &p, &s, &suspended, now()),
            Decision::Skip(SkipReason::Suspended)
        );
    }

    #[test]
    fn 首次刷新立即进行() {
        // last_attempt 为 None，说明还没刷过，不该等一个间隔。
        assert_eq!(
            decide(
                Trigger::Scheduled,
                &RefreshPolicy::default(),
                &RefreshState::default(),
                &Conditions::default(),
                now()
            ),
            Decision::Refresh
        );
    }

    #[test]
    fn 未到点时定时触发被跳过而手动触发放行() {
        let n = now();
        let p = RefreshPolicy::default();
        let s = RefreshState {
            last_attempt: Some(t(60, n)),
            ..Default::default()
        };
        let c = Conditions {
            detail_visible: true,
            ..Default::default()
        };

        assert!(matches!(
            decide(Trigger::Scheduled, &p, &s, &c, n),
            Decision::Skip(SkipReason::NotDue { .. })
        ));
        assert_eq!(
            decide(Trigger::Manual, &p, &s, &c, n),
            Decision::Refresh,
            "手动刷新绕过下一次计划时间"
        );
    }

    #[test]
    fn 详情窗未打开时降频() {
        let p = RefreshPolicy {
            idle_multiplier: 3,
            ..Default::default()
        };
        let visible = p.effective_interval(true);
        let hidden = p.effective_interval(false);
        assert_eq!(hidden, visible * 3, "未打开时按倍数降频");
    }

    #[test]
    fn 厂商下限保护高于用户设置() {
        // 用户把间隔设到最低的 5 分钟，但该厂商下限是 15 分钟。
        let p = RefreshPolicy {
            interval: Duration::from_secs(5 * 60),
            provider_min_interval: Duration::from_secs(15 * 60),
            idle_multiplier: 1,
        };
        assert_eq!(
            p.effective_interval(true),
            Duration::from_secs(15 * 60),
            "厂商下限保护用户不至于把自己限流"
        );
    }

    #[test]
    fn 用户间隔被夹到合法范围() {
        let too_small = RefreshPolicy {
            interval: Duration::from_secs(1),
            provider_min_interval: Duration::from_secs(1),
            idle_multiplier: 1,
        };
        assert_eq!(too_small.effective_interval(true), MIN_USER_INTERVAL);

        let too_big = RefreshPolicy {
            interval: Duration::from_secs(99_999 * 60),
            provider_min_interval: Duration::from_secs(1),
            idle_multiplier: 1,
        };
        assert_eq!(too_big.effective_interval(true), MAX_USER_INTERVAL);
    }

    #[test]
    fn 凭据错误不自动重试但手动可突破() {
        let n = now();
        let s = RefreshState {
            last_attempt: Some(t(9999, n)),
            consecutive_failures: 1,
            last_error: Some(err(ErrorCategory::InvalidCredential)),
            ..Default::default()
        };
        let p = RefreshPolicy::default();
        let c = Conditions::default();

        assert_eq!(
            decide(Trigger::Scheduled, &p, &s, &c, n),
            Decision::Skip(SkipReason::NeedsUserAction),
            "凭据无效时反复重试只会浪费配额"
        );
        assert_eq!(
            decide(Trigger::Manual, &p, &s, &c, n),
            Decision::Refresh,
            "用户很可能刚更新了凭据"
        );
    }

    #[test]
    fn 限流按指数退避且手动刷新同样受限() {
        let n = now();
        let s = RefreshState {
            last_attempt: Some(t(10, n)),
            consecutive_failures: 3,
            last_error: Some(err(ErrorCategory::RateLimited { retry_after: None })),
            ..Default::default()
        };
        let p = RefreshPolicy::default();
        let c = Conditions::default();

        for trigger in [Trigger::Scheduled, Trigger::Manual, Trigger::Resumed] {
            assert!(
                matches!(
                    decide(trigger, &p, &s, &c, n),
                    Decision::Skip(SkipReason::BackingOff { .. })
                ),
                "{trigger:?}：连点只会加重限流"
            );
        }
    }

    #[test]
    fn 退避有上限不会无限增长() {
        let n = now();
        let s = RefreshState {
            last_attempt: Some(t(31 * 60, n)),
            consecutive_failures: 99,
            last_error: Some(err(ErrorCategory::Network)),
            ..Default::default()
        };
        assert_eq!(
            backoff_remaining(&s, n),
            None,
            "退避上限 30 分钟，超过即可重试"
        );
    }

    #[test]
    fn 结构错误不参与退避() {
        // 接口变了，退避再久也不会自己好。应当立刻暴露给用户去反馈。
        let n = now();
        let s = RefreshState {
            last_attempt: Some(t(1, n)),
            consecutive_failures: 5,
            last_error: Some(err(ErrorCategory::UnexpectedResponse {
                detail: String::new(),
            })),
            ..Default::default()
        };
        assert_eq!(backoff_remaining(&s, n), None);
    }

    #[test]
    fn 唤醒后重排立即刷新() {
        let n = now();
        let s = RefreshState {
            last_attempt: Some(t(1, n)),
            ..Default::default()
        };
        assert_eq!(
            decide(
                Trigger::Resumed,
                &RefreshPolicy::default(),
                &s,
                &Conditions::default(),
                n
            ),
            Decision::Refresh,
            "休眠唤醒、网络恢复、凭据更新后应重新安排刷新"
        );
    }
}

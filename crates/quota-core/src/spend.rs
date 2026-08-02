//! DeepSeek 今日消耗的本地累计。
//!
//! 对应配置项 `appearance.today_spend`（默认关闭）。
//!
//! DeepSeek 只提供余额接口、没有用量接口，「今日消耗」只能靠**余额差分**在
//! 本地累计：每次刷新成功拿到余额时与上次基线比较，下降部分记为消耗。
//! 状态持久化到独立的 `spend.json`（与 cache.json 同目录），经
//! [`crate::storage`] 原子写。
//!
//! 金额用 [`Decimal`] 不用 `f64`——这是钱，与 [`crate::model::BalanceItem`]
//! 同款理由。

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// 余额差分累计器。逐日清零重新累计。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpendTracker {
    /// 最近一次记录的余额基线。`None` 表示还没有任何记录。
    last_balance: Option<Decimal>,
    /// 当日累计消耗。
    today_spent: Decimal,
    /// 累计对应的本地日期。跨天（本地日期变化）时清零重新累计。
    date: Option<NaiveDate>,
}

impl SpendTracker {
    /// 记录一次余额读数，返回更新后的当日消耗。
    ///
    /// - 首次记录只建基线，消耗为 0——「之前用了多少」无从得知，不编数字。
    /// - 余额下降：差值累加为消耗。
    /// - 余额上升（充值）：忽略，只更新基线，否则下次下降会把充值额
    ///   也算成消耗。
    /// - 跨天：清零重新累计，当天基线以本次读数为准。
    pub fn record(&mut self, balance: Decimal, today: NaiveDate) -> Decimal {
        if self.date != Some(today) {
            // 新的一天（或首次记录）：清零，只建基线。
            self.date = Some(today);
            self.today_spent = Decimal::ZERO;
            self.last_balance = Some(balance);
            return self.today_spent;
        }

        if let Some(last) = self.last_balance {
            if balance < last {
                self.today_spent += last - balance;
            }
            // 上升是充值，不算消耗；基线都要跟着走。
        }
        self.last_balance = Some(balance);
        self.today_spent
    }

    /// 当日累计消耗。还没有任何记录时为 `None`，调用方回退到普通余额显示。
    pub fn today_spent(&self) -> Option<Decimal> {
        self.last_balance.map(|_| self.today_spent)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// 十进制字面量，避免引入 rust_decimal_macros 依赖。
    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 8, d).expect("测试日期必须合法")
    }

    #[test]
    fn 首次记录只建基线消耗为零() {
        let mut t = SpendTracker::default();
        assert_eq!(t.record(d("80.06"), day(1)), d("0"));
        assert_eq!(t.today_spent(), Some(d("0")));
    }

    #[test]
    fn 余额下降累加为当日消耗() {
        let mut t = SpendTracker::default();
        t.record(d("80.06"), day(1));
        assert_eq!(t.record(d("78.53"), day(1)), d("1.53"));
        assert_eq!(t.record(d("78.03"), day(1)), d("2.03"));
    }

    #[test]
    fn 充值不计消耗且基线跟随新余额() {
        let mut t = SpendTracker::default();
        t.record(d("80.00"), day(1));
        t.record(d("79.00"), day(1)); // 用掉 1
        t.record(d("179.00"), day(1)); // 充值 100，不算消耗
        assert_eq!(t.today_spent(), Some(d("1")));
        // 充值后再下降，从充值后的基线算。
        assert_eq!(t.record(d("177.50"), day(1)), d("2.50"));
    }

    #[test]
    fn 跨天清零重新累计() {
        let mut t = SpendTracker::default();
        t.record(d("80.00"), day(1));
        t.record(d("78.00"), day(1));
        assert_eq!(t.today_spent(), Some(d("2")));

        // 跨天：清零，当天第一次读数只建基线。
        assert_eq!(t.record(d("77.00"), day(2)), d("0"));
        assert_eq!(t.record(d("76.50"), day(2)), d("0.50"));
    }

    #[test]
    fn 没有记录时当日消耗为none() {
        assert_eq!(SpendTracker::default().today_spent(), None);
    }

    #[test]
    fn 金额保持十进制精度() {
        // f64 下 0.1 级别的差分会累积表示误差，这正是用 Decimal 的理由。
        let mut t = SpendTracker::default();
        t.record(d("100.10"), day(1));
        assert_eq!(t.record(d("100.00"), day(1)), d("0.10"));
    }

    #[test]
    fn 状态可序列化往返() {
        let mut t = SpendTracker::default();
        t.record(d("80.06"), day(1));
        t.record(d("78.53"), day(1));

        let json = serde_json::to_string(&t).unwrap();
        let back: SpendTracker = serde_json::from_str(&json).unwrap();
        assert_eq!(back.today_spent(), Some(d("1.53")));
        // 恢复后继续累计不丢基线。
        let mut back = back;
        assert_eq!(back.record(d("78.03"), day(1)), d("2.03"));
    }
}

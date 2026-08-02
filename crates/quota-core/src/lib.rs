//! QuotaDock 的统一数据模型。
//!
//! 设计说明与每个决策的实测依据见 `docs/architecture/data-model.md`。
//! 本 crate **不得依赖 Tauri、React 或任何 GUI 组件**（PROJECT_PLAN.md §9.1），
//! 应能仅凭 fixture 完成全部测试。
//!
//! 贯穿全局的一条纪律：**不可得就是 `None`，不是零。**
//! 模型里没有任何字段用 `0` 表示「没拿到」。这条来自现有 AIQuotaMonitor 插件
//! 的教训（§4.4）——它在缺字段时填 0，于是「接口少给一个字段」和
//! 「确实没用额度」在界面上无法区分。

#![forbid(unsafe_code)]

pub mod cache;
pub mod config;
pub mod countdown;
pub mod diagnostics;
pub mod error;
pub mod i18n;
pub mod instance;
pub mod log;
pub mod model;
pub mod schedule;
pub mod spend;
pub mod storage;
pub mod summary;

pub use cache::Cache;
pub use config::{Config, ProviderConfig, TaskbarStyle, TrayDisplay};
pub use diagnostics::Environment;
pub use error::{ErrorCategory, ProviderError};
pub use i18n::keys;
pub use instance::{acquire as acquire_instance_lock, InstanceLock, LockError};
pub use log::{LogEvent, LogWriter};
pub use model::{
    demote_stale, Balance, BalanceItem, BalanceKind, Currency, ProviderId, ProviderSnapshot, Quota,
    QuotaUnit, Site, SnapshotStatus, Window,
};
pub use schedule::{Conditions, Decision, RefreshPolicy, RefreshState, SkipReason, Trigger};
pub use spend::SpendTracker;
// 金额类型的唯一来源：应用层不应另引 rust_decimal 造成版本漂移。
pub use rust_decimal::Decimal;
pub use storage::{load_or_default, save, Loaded, StorageError};
pub use summary::{summarize, Summary, SummaryState};

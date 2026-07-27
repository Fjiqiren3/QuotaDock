//! 最后一次成功数据的本地缓存。
//!
//! 对应 PROJECT_PLAN.md §10.4、§12。
//!
//! # 三条纪律
//!
//! 1. **只缓存额度、余额、重置时间和更新时间。**
//!    缓存不得包含凭据或 Authorization 信息（§10.4）。类型上就做不到——
//!    [`CachedProvider`] 里没有任何可以放凭据的字段。
//! 2. **读缓存展示时必须标明「非最新」。** [`Cache::restore`] 返回的快照
//!    状态一律是 `Stale`，调用方无法把它误当成新鲜数据。
//! 3. **升级用显式迁移，不假设旧字段永远存在。** 未识别字段原样保留，
//!    避免降级版本破坏配置（§12）。

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{ProviderId, ProviderSnapshot, Site, SnapshotStatus};

/// 当前缓存格式版本。
///
/// 每次结构变化都必须递增，并在 [`migrate`] 中补一条迁移路径。
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cache {
    /// 缺失时视为 0，交给 [`migrate`] 处理。
    ///
    /// **不假设旧字段永远存在**（§12）：最早的缓存文件可能根本没有这个字段，
    /// 要求它必须存在会让升级路径在第一步就断掉。
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub providers: BTreeMap<String, CachedProvider>,
    /// 未识别字段原样保留（§12）。
    ///
    /// 降级到旧版本再升回来时，新版本写入的字段不会丢失。
    #[serde(flatten, default)]
    pub unknown: BTreeMap<String, serde_json::Value>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            providers: BTreeMap::new(),
            unknown: BTreeMap::new(),
        }
    }
}

/// 单个厂商的缓存条目。
///
/// **刻意不含凭据字段**——不是靠约定，是靠类型让它无处可放。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedProvider {
    pub site: Site,
    /// 数据采集时间。展示时必须一并显示（§10.4）。
    pub fetched_at: DateTime<Utc>,
    #[serde(default)]
    pub quotas: Vec<CachedQuota>,
    #[serde(default)]
    pub balances: Vec<CachedBalance>,
    #[serde(flatten, default)]
    pub unknown: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedQuota {
    pub window_secs: u64,
    /// 窗口时长是否已确认。未确认的条目恢复后依然不可展示。
    #[serde(default)]
    pub window_confirmed: bool,
    /// 全部为 `Option`：缺失就是缺失，不写 0（§4.4）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedBalance {
    pub currency: String,
    /// 金额以**字符串**存储，避免 JSON 浮点往返丢精度。
    pub items: Vec<(String, String)>,
}

impl Cache {
    /// 写入一次成功刷新的结果。
    ///
    /// 只接受 `SnapshotStatus::Ok` 的快照——失败或陈旧的快照不该覆盖
    /// 上一次的好数据。
    pub fn store(&mut self, snap: &ProviderSnapshot) -> bool {
        if snap.status != SnapshotStatus::Ok {
            return false;
        }
        self.providers.insert(
            snap.provider_id.as_key().to_owned(),
            CachedProvider {
                site: snap.site,
                fetched_at: snap.fetched_at,
                quotas: snap
                    .quotas
                    .iter()
                    .map(|q| CachedQuota {
                        window_secs: q.window.duration.as_secs(),
                        window_confirmed: q.window.confirmed,
                        used_percent: q.used_percent,
                        used: q.used,
                        limit: q.limit,
                        reset_at: q.reset_at,
                    })
                    .collect(),
                balances: snap
                    .balances
                    .iter()
                    .map(|b| CachedBalance {
                        currency: format!("{:?}", b.currency).to_uppercase(),
                        items: b
                            .items
                            .iter()
                            .map(|i| (format!("{:?}", i.kind), i.amount.to_string()))
                            .collect(),
                    })
                    .collect(),
                unknown: BTreeMap::new(),
            },
        );
        true
    }

    /// 丢掉某厂商的缓存。
    ///
    /// 用户删掉凭据时调用：账号都撤了，本地不该继续留着该账号的额度数据，
    /// 更不该在界面上接着显示（§10.4）。
    pub fn forget(&mut self, id: ProviderId) -> bool {
        self.providers.remove(id.as_key()).is_some()
    }

    /// 读出某厂商的缓存。
    ///
    /// 返回的快照状态**一律是 `Stale`**，调用方无法把它误当成新鲜数据。
    /// UI 据此标明数据时间与「非最新」（§10.4）。
    pub fn restore(&self, id: ProviderId) -> Option<ProviderSnapshot> {
        use std::time::Duration;

        use crate::model::{Quota, Window};

        let c = self.providers.get(id.as_key())?;
        Some(ProviderSnapshot {
            provider_id: id,
            site: c.site,
            fetched_at: c.fetched_at,
            status: SnapshotStatus::Stale {
                cached_at: c.fetched_at,
            },
            quotas: c
                .quotas
                .iter()
                .map(|q| Quota {
                    window: Window {
                        duration: Duration::from_secs(q.window_secs),
                        confirmed: q.window_confirmed,
                    },
                    used_percent: q.used_percent,
                    used: q.used,
                    limit: q.limit,
                    unit: None,
                    reset_at: q.reset_at,
                })
                .collect(),
            // 余额的反序列化留到接入配置层时再做，此处不构造半吊子的 Decimal。
            balances: Vec::new(),
        })
    }
}

/// 显式迁移。
///
/// **不假设旧字段永远存在**（§12）。每次 `SCHEMA_VERSION` 递增都在这里补一条
/// 路径，逐版递进而不是跳跃转换——跳跃转换在版本多了以后无法验证。
pub fn migrate(mut cache: Cache) -> Result<Cache, MigrationError> {
    if cache.schema_version > SCHEMA_VERSION {
        // 来自更新的版本。保留文件不动，本次以空缓存运行，
        // 避免把用户的新数据降级写坏。
        return Err(MigrationError::FromFuture {
            found: cache.schema_version,
            supported: SCHEMA_VERSION,
        });
    }

    while cache.schema_version < SCHEMA_VERSION {
        match cache.schema_version {
            // 0 → 1：`site` 字段引入。旧数据没有站点概念，一律按国内站。
            0 => {
                for p in cache.providers.values_mut() {
                    p.site = Site::default();
                }
                cache.schema_version = 1;
            }
            v => return Err(MigrationError::NoPath { from: v }),
        }
    }

    Ok(cache)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MigrationError {
    #[error("缓存来自更新的版本 {found}，当前仅支持 {supported}")]
    FromFuture { found: u32, supported: u32 },
    #[error("没有从版本 {from} 出发的迁移路径")]
    NoPath { from: u32 },
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use super::*;
    use crate::model::{Quota, Window};

    fn snap(status: SnapshotStatus) -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: Site::Cn,
            fetched_at: DateTime::from_timestamp(1_768_464_000, 0).unwrap(),
            status,
            quotas: vec![Quota {
                window: Window::confirmed(Duration::from_secs(5 * 3600)),
                used_percent: Some(25.0),
                used: None,
                limit: None,
                unit: None,
                // 智谱 5 小时窗口不提供重置时间，缓存里也必须能表达这一点。
                reset_at: None,
            }],
            balances: Vec::new(),
        }
    }

    #[test]
    fn 失败或陈旧的快照不得覆盖上次的好数据() {
        let mut c = Cache::default();
        assert!(c.store(&snap(SnapshotStatus::Ok)));

        let stale = SnapshotStatus::Stale {
            cached_at: DateTime::from_timestamp(1, 0).unwrap(),
        };
        assert!(!c.store(&snap(stale)), "陈旧快照不该写回缓存");
        assert_eq!(c.providers.len(), 1);
    }

    #[test]
    fn 读出的快照一律标记为陈旧() {
        let mut c = Cache::default();
        c.store(&snap(SnapshotStatus::Ok));

        let restored = c.restore(ProviderId::Zhipu).expect("应能读出");
        assert!(
            matches!(restored.status, SnapshotStatus::Stale { .. }),
            "调用方不得把缓存误当成新鲜数据"
        );
    }

    #[test]
    fn 重置时间缺失在缓存往返后依然缺失() {
        let mut c = Cache::default();
        c.store(&snap(SnapshotStatus::Ok));
        let restored = c.restore(ProviderId::Zhipu).unwrap();
        assert!(
            restored.quotas[0].reset_at.is_none(),
            "不得在缓存层把 None 变成某个时间"
        );
    }

    #[test]
    fn 窗口未确认的标记在往返后保留() {
        let mut s = snap(SnapshotStatus::Ok);
        s.quotas[0].window = Window::unconfirmed(Duration::from_secs(0));
        let mut c = Cache::default();
        c.store(&s);

        let restored = c.restore(ProviderId::Zhipu).unwrap();
        assert!(!restored.quotas[0].window.confirmed);
        assert!(
            !restored.quotas[0].is_displayable(),
            "未确认的窗口恢复后依然不可展示"
        );
    }

    #[test]
    fn 未识别字段在往返中保留() {
        // 降级到旧版本再升回来时，新版本写入的字段不该丢失（§12）。
        let json = r#"{"schema_version":1,"providers":{},"future_field":{"a":1}}"#;
        let c: Cache = serde_json::from_str(json).unwrap();
        assert!(c.unknown.contains_key("future_field"));

        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains("future_field"), "未识别字段必须写回");
    }

    #[test]
    fn 来自更新版本的缓存不被降级写坏() {
        let c = Cache {
            schema_version: SCHEMA_VERSION + 1,
            ..Default::default()
        };
        assert!(matches!(migrate(c), Err(MigrationError::FromFuture { .. })));
    }

    #[test]
    fn 完全没有schema_version字段的旧文件也能迁移() {
        // 最早的缓存文件可能根本没有这个字段（§12）。
        let c: Cache = serde_json::from_str(r#"{"providers":{}}"#).unwrap();
        assert_eq!(c.schema_version, 0, "缺失时视为 0");
        assert_eq!(migrate(c).unwrap().schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn 旧版本缓存迁移后站点有明确默认值() {
        let mut c = Cache {
            schema_version: 0,
            ..Default::default()
        };
        c.providers.insert(
            "zhipu".into(),
            CachedProvider {
                site: Site::Global, // 旧数据里的值不可信，迁移应重置
                fetched_at: DateTime::from_timestamp(0, 0).unwrap(),
                quotas: Vec::new(),
                balances: Vec::new(),
                unknown: BTreeMap::new(),
            },
        );

        let migrated = migrate(c).expect("0 → 1 应有迁移路径");
        assert_eq!(migrated.schema_version, SCHEMA_VERSION);
        assert_eq!(
            migrated.providers["zhipu"].site,
            Site::Cn,
            "旧数据没有站点概念"
        );
    }

    #[test]
    fn 缓存结构里没有任何可以放凭据的字段() {
        // 这条测试守的是 §10.4：靠类型而不是靠约定。
        let mut c = Cache::default();
        c.store(&snap(SnapshotStatus::Ok));
        let json = serde_json::to_string(&c).unwrap().to_lowercase();

        for forbidden in ["key", "token", "secret", "authorization", "password"] {
            assert!(
                !json.contains(forbidden),
                "缓存序列化结果里出现了 {forbidden}，凭据可能泄漏"
            );
        }
    }
}

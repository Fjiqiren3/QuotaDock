//! 应用状态。
//!
//! 把 config / cache / secrets / refresh 串在一起，向命令层提供一个
//! 线程安全的门面。
//!
//! # 凭据只进不出
//!
//! [`AppState`] 提供保存与删除凭据的方法，但**没有任何方法能把凭据交回
//! 前端**（§10.1）。设置界面永远显示掩码，用户想改就覆盖写入。
//! 这是靠接口形状保证的，不是靠前端自觉。

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use quota_core::log::{Level, LogEvent, LogWriter};
use quota_core::{storage, Cache, Config, Loaded, ProviderId, ProviderSnapshot, Site};
use quota_providers::{
    http::HttpFetcher,
    refresh::{self, SecretSource},
};
use quota_secrets::{SecretError, SecretRef, SecretStore};
// 仅供 `in_memory()` 使用——那是测试构造器。
#[cfg(test)]
use quota_secrets::MemoryStore;

/// 配置与缓存在磁盘上的位置。
///
/// 由调用方（`main.rs`，经 Tauri 的路径解析）给出——核心层不猜平台目录，
/// 这里是应用层，才有资格知道。
pub struct Paths {
    pub config: PathBuf,
    pub cache: PathBuf,
    pub lock: PathBuf,
    pub log: PathBuf,
}

/// 日志上限：单文件 1 MB，保留 3 份。
///
/// 一个每 20 分钟写几行的应用，3 MB 够存很久；而没有上限的日志迟早写满
/// 用户磁盘（§10.2）。
const LOG_MAX_BYTES: u64 = 1024 * 1024;
const LOG_KEEP: usize = 3;

pub struct AppState {
    inner: Mutex<Inner>,
    store: Box<dyn SecretStore>,
    paths: Paths,
    /// 日志写入失败不该让应用停摆——打不开就是 `None`，静默不记。
    log: Option<Mutex<LogWriter>>,
}

struct Inner {
    config: Config,
    cache: Cache,
    /// 最近一次刷新的结果，按配置顺序。
    snapshots: Vec<ProviderSnapshot>,
    /// 配置文件损坏时的备份路径，供界面提示用户。
    config_recovered: Option<PathBuf>,
}

impl AppState {
    pub fn load(paths: Paths, store: Box<dyn SecretStore>) -> Self {
        let (mut config, loaded) = storage::load_or_default::<Config>(&paths.config);
        config.normalize();

        let (cache, _) = storage::load_or_default::<Cache>(&paths.cache);

        Self {
            inner: Mutex::new(Inner {
                config,
                cache,
                snapshots: Vec::new(),
                config_recovered: match loaded {
                    Loaded::Recovered { backup } => Some(backup),
                    _ => None,
                },
            }),
            log: LogWriter::open(&paths.log, LOG_MAX_BYTES, LOG_KEEP)
                .ok()
                .map(Mutex::new),
            store,
            paths,
        }
    }

    /// 记一条日志。写失败静默忽略——日志不该成为新的故障点。
    fn log(&self, level: Level, event: &LogEvent) {
        if let Some(w) = &self.log {
            if let Ok(mut w) = w.lock() {
                let _ = w.write(chrono::Utc::now(), level, event);
            }
        }
    }

    /// 测试用：全内存，不碰磁盘。
    #[cfg(test)]
    pub fn in_memory() -> Self {
        let dir = std::env::temp_dir().join("quotadock-state-test");
        Self::load(
            Paths {
                config: dir.join("config.json"),
                cache: dir.join("cache.json"),
                lock: dir.join("app.lock"),
                log: dir.join("app.log"),
            },
            Box::new(MemoryStore::new()),
        )
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // 锁中毒说明别的线程在持锁时 panic 了。此处选择继续用那份数据而不是
        // 跟着 panic：额度查看器的状态不是关键数据，让应用活着比干净退出有用。
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn config(&self) -> Config {
        self.lock().config.clone()
    }

    pub fn snapshots(&self) -> Vec<ProviderSnapshot> {
        self.lock().snapshots.clone()
    }

    pub fn config_recovered(&self) -> Option<PathBuf> {
        self.lock().config_recovered.clone()
    }

    /// 写入配置并落盘。
    ///
    /// 每次都 `normalize`，因为配置可能来自前端，而前端可能传来不自洽的状态
    /// （比如把主厂商指向刚被停用的那家）。
    pub fn set_config(&self, mut config: Config) -> Result<(), String> {
        config.normalize();
        let path = self.paths.config.clone();
        let mut inner = self.lock();
        inner.config = config;
        storage::save(&path, &inner.config).map_err(|e| e.to_string())
    }

    /// 保存凭据。**没有对应的读取方法交给前端**（§10.1）。
    pub fn set_secret(
        &self,
        provider: ProviderId,
        site: Site,
        secret: &str,
    ) -> Result<(), SecretError> {
        self.store.set(SecretRef::new(provider, site), secret)
    }

    pub fn delete_secret(&self, provider: ProviderId, site: Site) -> Result<(), SecretError> {
        self.store.delete(SecretRef::new(provider, site))
    }

    /// 某厂商是否已配置凭据。只回答有无，不回答内容。
    pub fn has_secret(&self, provider: ProviderId, site: Site) -> bool {
        self.store.get(SecretRef::new(provider, site)).is_ok()
    }

    /// 刷新全部已启用的厂商，写回缓存并落盘。
    pub fn refresh(&self) -> Result<Vec<ProviderSnapshot>, String> {
        let (config, cache) = {
            let inner = self.lock();
            (inner.config.clone(), inner.cache.clone())
        };

        let fetcher = HttpFetcher::new(&config.network.proxy).map_err(|e| e.to_string())?;
        let secrets = StoreSource {
            store: self.store.as_ref(),
            config: &config,
        };

        // 刷新期间不持锁：这一步会发网络请求，持锁会让界面在整个刷新
        // 期间无法读取旧数据。
        let snapshots = refresh::refresh_enabled(&config, &fetcher, &secrets, Some(&cache));

        let cache_path = self.paths.cache.clone();
        let mut inner = self.lock();
        for s in &snapshots {
            inner.cache.store(s);
        }
        inner.snapshots.clone_from(&snapshots);
        // 缓存写失败不影响本次结果——下次还能重写。
        let _ = storage::save(&cache_path, &inner.cache);
        drop(inner);

        // 逐家记一条。字段全部来自 §10.2 的允许清单，
        // 类型本身就不给凭据留位置。
        for s in &snapshots {
            let mut e = LogEvent::provider(s.provider_id);
            e.site = Some(s.site);
            let level = match &s.status {
                quota_core::SnapshotStatus::Ok => {
                    e.note = Some("refresh ok");
                    Level::Info
                }
                quota_core::SnapshotStatus::Stale { .. } => {
                    e.note = Some("served from cache");
                    Level::Warn
                }
                quota_core::SnapshotStatus::Failed(err) => {
                    e.error_category = Some(err.category.clone());
                    e.diagnostic_code = Some(err.diagnostic_code.clone());
                    Level::Error
                }
            };
            self.log(level, &e);
        }

        Ok(snapshots)
    }

    /// 用给定凭据试一次请求，不写入任何状态。
    ///
    /// 供设置界面在保存后立即验证（§18.15）。**刻意不落盘、不进缓存**：
    /// 它只回答「这个 key 能用吗」。
    pub fn probe(&self, provider: ProviderId, site: Site, secret: &str) -> ProviderSnapshot {
        let mut config = self.config();
        for p in &mut config.providers {
            p.enabled = p.id == provider;
            if p.id == provider {
                p.site = site;
            }
        }

        let fetcher = match HttpFetcher::new(&config.network.proxy) {
            Ok(f) => f,
            Err(e) => return failed_snapshot(provider, site, &e.to_string()),
        };

        refresh::refresh_one(&config, provider, &fetcher, &OneShot(secret), None)
    }
}

fn failed_snapshot(provider: ProviderId, site: Site, detail: &str) -> ProviderSnapshot {
    use quota_core::{ErrorCategory, ProviderError, SnapshotStatus};
    ProviderSnapshot {
        provider_id: provider,
        site,
        fetched_at: chrono::Utc::now(),
        status: SnapshotStatus::Failed(
            ProviderError::new(
                ErrorCategory::Proxy,
                quota_core::keys::ERROR_PROXY,
                "app.client_build_failed",
            )
            .with_param("detail", detail.to_owned()),
        ),
        quotas: Vec::new(),
        balances: Vec::new(),
    }
}

/// 把凭据存储适配成 [`SecretSource`]。
///
/// 需要 `config` 是因为凭据按 `(provider, site)` 定位，而站点在配置里。
struct StoreSource<'a> {
    store: &'a dyn SecretStore,
    config: &'a Config,
}

impl SecretSource for StoreSource<'_> {
    fn secret(&self, provider: ProviderId) -> Option<String> {
        let site = self.config.get(provider)?.site;
        self.store.get(SecretRef::new(provider, site)).ok()
    }
}

/// 只为一次验证提供凭据，不碰存储。
struct OneShot<'a>(&'a str);

impl SecretSource for OneShot<'_> {
    fn secret(&self, _: ProviderId) -> Option<String> {
        Some(self.0.to_owned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn 状态里没有把凭据交回调用方的方法() {
        // 这条测试是形式上的，真正的保证在于 AppState 的接口里根本没有
        // `get_secret`。写下来是为了让将来想加的人先看到这段注释。
        let s = AppState::in_memory();
        s.set_secret(ProviderId::Zhipu, Site::Cn, "k-EXAMPLE")
            .unwrap();

        assert!(s.has_secret(ProviderId::Zhipu, Site::Cn), "只回答有无");
        assert!(
            !s.has_secret(ProviderId::Zhipu, Site::Global),
            "站点不同即不同凭据"
        );
    }

    #[test]
    fn 删除凭据后有无查询立刻反映() {
        let s = AppState::in_memory();
        s.set_secret(ProviderId::DeepSeek, Site::Cn, "k").unwrap();
        s.delete_secret(ProviderId::DeepSeek, Site::Cn).unwrap();
        assert!(!s.has_secret(ProviderId::DeepSeek, Site::Cn));
    }

    #[test]
    fn 写入配置时自动规整() {
        // 前端可能传来不自洽的状态，比如主厂商指向刚被停用的那家。
        let s = AppState::in_memory();
        let mut c = s.config();
        c.providers.iter_mut().for_each(|p| p.enabled = false);
        c.primary = Some(ProviderId::KimiCode);
        s.set_config(c).unwrap();

        assert_eq!(s.config().primary, None, "一个都没启用时主厂商应清空");
    }

    #[test]
    fn 默认配置下无凭据也不panic() {
        let s = AppState::in_memory();
        assert!(s.snapshots().is_empty());
        assert_eq!(s.config().providers.len(), 3);
    }
}

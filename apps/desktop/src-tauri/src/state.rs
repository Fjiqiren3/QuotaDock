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
use quota_core::{storage, Cache, Config, Loaded, ProviderId, ProviderSnapshot, Site, SpendTracker};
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
    /// DeepSeek 今日消耗的本地累计（余额差分，见 quota-core 的 spend.rs）。
    pub spend: PathBuf,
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
    /// DeepSeek 今日消耗的余额差分累计。
    spend: SpendTracker,
    /// 配置文件损坏时的备份路径，供界面提示用户。
    config_recovered: Option<PathBuf>,
}

impl AppState {
    pub fn load(paths: Paths, store: Box<dyn SecretStore>) -> Self {
        let (mut config, loaded) = storage::load_or_default::<Config>(&paths.config);
        config.normalize();

        let (cache, _) = storage::load_or_default::<Cache>(&paths.cache);

        let (spend, _) = storage::load_or_default::<SpendTracker>(&paths.spend);

        Self {
            inner: Mutex::new(Inner {
                config,
                cache,
                snapshots: Vec::new(),
                spend,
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

    /// 采纳一次验证得到的快照。
    ///
    /// [`Self::probe`] 拿到的是一次货真价实的成功读取，扔掉可惜：用户刚在设置里
    /// 填好凭据，托盘却要等到下一个刷新周期才不再显示「未配置」。
    pub fn adopt(&self, snapshot: &ProviderSnapshot) {
        let cache_path = self.paths.cache.clone();
        let mut inner = self.lock();
        inner
            .snapshots
            .retain(|s| s.provider_id != snapshot.provider_id);
        inner.snapshots.push(snapshot.clone());
        if inner.cache.store(snapshot) {
            let _ = storage::save(&cache_path, &inner.cache);
        }
    }

    /// 记下「后台刷新线程 panic 了一次，已跳过本轮」。
    ///
    /// 只记这一件事，不带 panic 消息：panic 消息是运行时拼出来的字符串，
    /// 什么都可能带上，而 §10.2 的日志只收类型化字段。要看完整 panic 就用
    /// debug 构建，默认 hook 会照常打到 stderr。
    ///
    /// 日志里出现这条就说明有 bug 要查——它不是一个「已处理」的正常状态，
    /// 只是不让它把整个刷新服务带走。
    pub fn log_refresh_panic(&self) {
        self.log(
            Level::Error,
            &LogEvent::default().note("refresh tick panicked, skipped"),
        );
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
                spend: dir.join("spend.json"),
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

    /// 供展示用的快照。
    ///
    /// 出口处统一按年龄降级（[`quota_core::demote_stale`]），托盘与详情窗
    /// 因此看到同一份事实。放在这里而不是各调用点，是因为「哪个界面忘了判新鲜度」
    /// 是个太容易犯又几乎看不出来的错误——两个界面对同一份数据给出不同说法时，
    /// 用户只会更困惑。
    ///
    /// 存的那份不动：降级只是展示口径，写回去会把「上次确实刷新成功过」抹掉。
    pub fn snapshots(&self) -> Vec<ProviderSnapshot> {
        let inner = self.lock();
        quota_core::demote_stale(
            &inner.snapshots,
            chrono::Utc::now(),
            inner.config.refresh.interval(),
        )
    }

    pub fn config_recovered(&self) -> Option<PathBuf> {
        self.lock().config_recovered.clone()
    }

    /// DeepSeek 当日累计消耗。还没有任何余额记录时为 `None`。
    pub fn today_spend(&self) -> Option<quota_core::Decimal> {
        self.lock().spend.today_spent()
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

    /// 删除凭据，并把该厂商的数据一起丢掉。
    ///
    /// 只删凭据是不够的：快照与缓存里还留着上一次取到的额度，托盘和详情窗
    /// 会继续把它当有效数据显示，直到下一轮刷新才变成「凭据缺失」。
    /// 用户刚亲手删掉一个账号，却还看得见那个账号的数字——这既是 §4.4 的
    /// 「看起来一切正常」，也说不过去（§10.4）。
    ///
    /// 凭据删除失败时**不动数据**：那种情况下凭据还在，数据仍然有效。
    pub fn delete_secret(&self, provider: ProviderId, site: Site) -> Result<(), SecretError> {
        self.store.delete(SecretRef::new(provider, site))?;

        let cache_path = self.paths.cache.clone();
        let mut inner = self.lock();
        inner.snapshots.retain(|s| s.provider_id != provider);
        if inner.cache.forget(provider) {
            let _ = storage::save(&cache_path, &inner.cache);
        }
        Ok(())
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
        let spend_path = self.paths.spend.clone();
        let mut inner = self.lock();
        for s in &snapshots {
            inner.cache.store(s);
        }
        // DeepSeek 没有用量接口，「今日消耗」靠余额差分本地累计（spend.rs）。
        // 只有刷新成功且拿到 Total 余额时才记一笔；失败与缺失都跳过，
        // 不能把一次失败的读取当成「余额没变」或「余额归零」。
        let mut spend_changed = false;
        for s in &snapshots {
            if s.provider_id != ProviderId::DeepSeek
                || !matches!(s.status, quota_core::SnapshotStatus::Ok)
            {
                continue;
            }
            if let Some(total) = s
                .balances
                .first()
                .and_then(|b| b.item(quota_core::BalanceKind::Total))
            {
                inner
                    .spend
                    .record(total.amount, chrono::Local::now().date_naive());
                spend_changed = true;
            }
        }
        if spend_changed {
            // 与缓存同口径：写失败不影响本次结果，下次刷新还会重写。
            let _ = storage::save(&spend_path, &inner.spend);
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

    fn 成功快照(id: ProviderId) -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: id,
            site: Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: quota_core::SnapshotStatus::Ok,
            quotas: Vec::new(),
            balances: Vec::new(),
        }
    }

    #[test]
    fn 删除凭据会一并丢掉该厂商的数据() {
        // 只删凭据的话，托盘和详情窗会接着显示那个账号的额度，
        // 直到下一轮刷新才变脸。用户刚亲手删掉账号却还看得见它的数字。
        let s = AppState::in_memory();
        s.set_secret(ProviderId::DeepSeek, Site::Cn, "k").unwrap();
        s.adopt(&成功快照(ProviderId::DeepSeek));
        s.adopt(&成功快照(ProviderId::Zhipu));
        assert_eq!(s.snapshots().len(), 2);

        s.delete_secret(ProviderId::DeepSeek, Site::Cn).unwrap();

        let left = s.snapshots();
        assert_eq!(left.len(), 1, "被删厂商的快照应当一起消失");
        assert_eq!(left[0].provider_id, ProviderId::Zhipu, "别的厂商不受影响");
    }

    #[test]
    fn 采纳验证结果后托盘立刻有数据可用() {
        // §18.15 让用户保存凭据时当场看到结果，那次读取本身就是有效数据。
        let s = AppState::in_memory();
        s.adopt(&成功快照(ProviderId::KimiCode));
        assert_eq!(s.snapshots().len(), 1);

        // 同一家再采纳一次不该叠加成两条。
        s.adopt(&成功快照(ProviderId::KimiCode));
        assert_eq!(s.snapshots().len(), 1);
    }

    #[test]
    fn 快照放太久会自报为缓存() {
        // 展示口径统一在 snapshots() 出口处判新鲜度，托盘与详情窗因此
        // 不会对同一份数据给出不同说法。
        let s = AppState::in_memory();
        let mut old = 成功快照(ProviderId::Zhipu);
        old.fetched_at = chrono::Utc::now() - chrono::Duration::days(7);
        s.adopt(&old);

        assert!(
            matches!(
                s.snapshots()[0].status,
                quota_core::SnapshotStatus::Stale { .. }
            ),
            "七天前的数据不能还显示成刚取到的"
        );
    }
}

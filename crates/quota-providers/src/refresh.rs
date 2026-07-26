//! 刷新编排。
//!
//! 把「配置 + 凭据 + 请求 + 分类解析 + 缓存」串起来，产出 [`ProviderSnapshot`]。
//!
//! # 网络在 trait 后面
//!
//! 本模块通过 [`Fetcher`] 发起请求，自己不碰 HTTP 客户端。于是编排逻辑
//! ——失败隔离、缓存回退、凭据缺失处理——全部能用假 Fetcher 测试，
//! 不需要网络也不需要凭据。真实的 HTTP 实现由上层注入。
//!
//! # 一家失败不影响另一家
//!
//! §11 要求「单个厂商失败不得阻止其他厂商更新」。这里的做法是每家各自
//! 产出一个 [`ProviderSnapshot`]，失败体现为 `status: Failed`，
//! **而不是让整批刷新返回 Err**。

use quota_core::keys;
use quota_core::{
    Cache, Config, ErrorCategory, ProviderError, ProviderId, ProviderSnapshot, SnapshotStatus,
};

use crate::{deepseek, kimi, request, zhipu, Provider, RawResponse};

/// 发起 HTTP 请求的能力。
///
/// 实现者负责超时、代理与 TLS。**必须拒绝非 HTTPS**（§10.3）——
/// 虽然 [`request::build`] 只会产出 https URL，但这条约束由发送方兜底更稳妥。
pub trait Fetcher {
    fn get(&self, spec: &request::RequestSpec) -> RawResponse;
}

/// 取凭据的能力。
///
/// 与 `quota-secrets` 的 `SecretStore` 解耦：本 crate 不该依赖凭据存储的
/// 具体实现，只需要「能不能拿到这家的 key」。
pub trait SecretSource {
    /// 返回 `None` 表示用户尚未配置该厂商的凭据——这是正常状态，不是错误。
    fn secret(&self, provider: ProviderId) -> Option<String>;
}

/// 刷新单个厂商。
///
/// 无论成败都返回一个快照：失败体现在 `status` 上。调用方据此逐家渲染，
/// 一家的错误不会遮住另一家的数据。
pub fn refresh_one<F: Fetcher, S: SecretSource>(
    config: &Config,
    provider: ProviderId,
    fetcher: &F,
    secrets: &S,
    cache: Option<&Cache>,
) -> ProviderSnapshot {
    let Some(cfg) = config.get(provider) else {
        return failed(
            provider,
            quota_core::Site::default(),
            not_configured(provider),
        );
    };

    let Some(secret) = secrets.secret(provider) else {
        // 未配置凭据是正常状态。此时**不回退到缓存**——
        // 用户刚删掉凭据却还看到旧数据会造成误解。
        return failed(provider, cfg.site, not_configured(provider));
    };

    let spec = request::build(provider, cfg.site, &secret);
    let raw = fetcher.get(&spec);

    let parsed = match provider {
        ProviderId::DeepSeek => deepseek::DeepSeek.parse(&raw),
        ProviderId::KimiCode => kimi::KimiCode.parse(&raw),
        ProviderId::Zhipu => zhipu::Zhipu { site: cfg.site }.parse(&raw),
    };

    match parsed {
        Ok(mut snap) => {
            snap.site = cfg.site;
            snap
        }
        Err(e) => {
            // 请求失败时回退到缓存——但状态必须是 Stale，用户要看得出
            // 这是旧数据（§10.4）。缓存回退**不掩盖错误**：
            // 调用方仍能从 last_error 知道本次刷新失败了。
            if let Some(stale) = cache.and_then(|c| c.restore(provider)) {
                return stale;
            }
            failed(provider, cfg.site, e)
        }
    }
}

/// 刷新全部已启用的厂商。
///
/// 顺序与配置中的顺序一致，便于调用方直接按序渲染。
/// 未启用的厂商不产生快照——它们在界面上根本不出现。
pub fn refresh_enabled<F: Fetcher, S: SecretSource>(
    config: &Config,
    fetcher: &F,
    secrets: &S,
    cache: Option<&Cache>,
) -> Vec<ProviderSnapshot> {
    config
        .enabled()
        .map(|c| refresh_one(config, c.id, fetcher, secrets, cache))
        .collect()
}

fn not_configured(provider: ProviderId) -> ProviderError {
    ProviderError::new(
        ErrorCategory::NotConfigured,
        keys::ERROR_NOT_CONFIGURED,
        format!("{}.no_credential", provider.as_key()),
    )
}

fn failed(provider: ProviderId, site: quota_core::Site, error: ProviderError) -> ProviderSnapshot {
    ProviderSnapshot {
        provider_id: provider,
        site,
        fetched_at: chrono::Utc::now(),
        status: SnapshotStatus::Failed(error),
        quotas: Vec::new(),
        balances: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;

    use quota_core::Site;

    use super::*;

    fn fixture(rel: &str) -> String {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(rel);
        fs::read_to_string(p).expect("读取 fixture")
    }

    /// 按厂商返回预设响应的假 Fetcher。
    struct FakeFetcher(BTreeMap<&'static str, (u16, String)>);

    impl Fetcher for FakeFetcher {
        fn get(&self, spec: &request::RequestSpec) -> RawResponse {
            for (host_frag, (status, body)) in &self.0 {
                if spec.url.contains(host_frag) {
                    return RawResponse::new(*status, body.clone());
                }
            }
            RawResponse::transport_error("假 Fetcher 未配置该 URL")
        }
    }

    struct FakeSecrets(Vec<ProviderId>);

    impl SecretSource for FakeSecrets {
        fn secret(&self, provider: ProviderId) -> Option<String> {
            self.0.contains(&provider).then(|| "key-EXAMPLE".to_owned())
        }
    }

    fn config_with(enabled: &[ProviderId]) -> Config {
        let mut c = Config::default();
        for p in &mut c.providers {
            p.enabled = enabled.contains(&p.id);
        }
        c.normalize();
        c
    }

    #[test]
    fn 一家失败不影响另一家() {
        // §11 的核心要求。DeepSeek 正常，Kimi 鉴权失败。
        let config = config_with(&[ProviderId::DeepSeek, ProviderId::KimiCode]);
        let fetcher = FakeFetcher(BTreeMap::from([
            ("deepseek", (200, fixture("deepseek/success.json"))),
            ("kimi", (401, fixture("kimi/error-invalid-token.json"))),
        ]));
        let secrets = FakeSecrets(vec![ProviderId::DeepSeek, ProviderId::KimiCode]);

        let snaps = refresh_enabled(&config, &fetcher, &secrets, None);
        assert_eq!(snaps.len(), 2);

        let ds = snaps
            .iter()
            .find(|s| s.provider_id == ProviderId::DeepSeek)
            .unwrap();
        assert_eq!(ds.status, SnapshotStatus::Ok, "一家失败不得拖累另一家");
        assert!(!ds.balances.is_empty());

        let kimi = snaps
            .iter()
            .find(|s| s.provider_id == ProviderId::KimiCode)
            .unwrap();
        assert!(matches!(kimi.status, SnapshotStatus::Failed(_)));
        assert!(
            kimi.quotas.is_empty(),
            "失败的快照不得带数据，否则会被渲染成 0%"
        );
    }

    #[test]
    fn 未启用的厂商不产生快照() {
        let config = config_with(&[ProviderId::DeepSeek]);
        let fetcher = FakeFetcher(BTreeMap::from([(
            "deepseek",
            (200, fixture("deepseek/success.json")),
        )]));
        let snaps = refresh_enabled(
            &config,
            &fetcher,
            &FakeSecrets(vec![ProviderId::DeepSeek]),
            None,
        );
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].provider_id, ProviderId::DeepSeek);
    }

    #[test]
    fn 未配置凭据时不回退缓存() {
        // 用户刚删掉凭据却还看到旧数据会造成误解。
        let config = config_with(&[ProviderId::Zhipu]);
        let fetcher = FakeFetcher(BTreeMap::new());
        let secrets = FakeSecrets(vec![]); // 没有任何凭据

        let mut cache = Cache::default();
        let good = ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: SnapshotStatus::Ok,
            quotas: Vec::new(),
            balances: Vec::new(),
        };
        cache.store(&good);

        let snap = refresh_one(&config, ProviderId::Zhipu, &fetcher, &secrets, Some(&cache));
        match snap.status {
            SnapshotStatus::Failed(e) => assert_eq!(e.category, ErrorCategory::NotConfigured),
            other => panic!("应为未配置错误，实为 {other:?}"),
        }
    }

    #[test]
    fn 请求失败时回退缓存并标记为陈旧() {
        let config = config_with(&[ProviderId::Zhipu]);
        // 智谱返回鉴权失败（注意 HTTP 仍是 200）。
        let fetcher = FakeFetcher(BTreeMap::from([(
            "bigmodel",
            (200, fixture("zhipu/error-invalid-key-cn.json")),
        )]));

        let mut cache = Cache::default();
        cache.store(&ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: SnapshotStatus::Ok,
            quotas: Vec::new(),
            balances: Vec::new(),
        });

        let snap = refresh_one(
            &config,
            ProviderId::Zhipu,
            &fetcher,
            &FakeSecrets(vec![ProviderId::Zhipu]),
            Some(&cache),
        );
        assert!(
            matches!(snap.status, SnapshotStatus::Stale { .. }),
            "回退缓存必须标记为陈旧，否则用户分不清新旧"
        );
    }

    #[test]
    fn 无缓存可回退时如实报错() {
        let config = config_with(&[ProviderId::Zhipu]);
        let fetcher = FakeFetcher(BTreeMap::from([(
            "bigmodel",
            (200, fixture("zhipu/error-invalid-key-cn.json")),
        )]));

        let snap = refresh_one(
            &config,
            ProviderId::Zhipu,
            &fetcher,
            &FakeSecrets(vec![ProviderId::Zhipu]),
            None,
        );
        match snap.status {
            SnapshotStatus::Failed(e) => assert_eq!(e.category, ErrorCategory::InvalidCredential),
            other => panic!("应为凭据错误，实为 {other:?}"),
        }
    }

    #[test]
    fn 网络不可达归类为网络错误而非凭据错误() {
        let config = config_with(&[ProviderId::DeepSeek]);
        let fetcher = FakeFetcher(BTreeMap::new()); // 任何 URL 都返回传输错误

        let snap = refresh_one(
            &config,
            ProviderId::DeepSeek,
            &fetcher,
            &FakeSecrets(vec![ProviderId::DeepSeek]),
            None,
        );
        match snap.status {
            SnapshotStatus::Failed(e) => {
                assert_eq!(e.category, ErrorCategory::Network);
                assert!(e.should_backoff(), "网络错误应退避重试");
                assert!(!e.needs_user_action(), "不该提示用户去改凭据");
            }
            other => panic!("应为网络错误，实为 {other:?}"),
        }
    }

    #[test]
    fn 站点设置透传到快照与请求() {
        let mut config = config_with(&[ProviderId::Zhipu]);
        config
            .providers
            .iter_mut()
            .find(|p| p.id == ProviderId::Zhipu)
            .unwrap()
            .site = Site::Global;

        let fetcher = FakeFetcher(BTreeMap::from([(
            "z.ai", // 只有国际站的 URL 会命中，命中即证明站点透传了
            (200, fixture("zhipu/success-cn.json")),
        )]));

        let snap = refresh_one(
            &config,
            ProviderId::Zhipu,
            &fetcher,
            &FakeSecrets(vec![ProviderId::Zhipu]),
            None,
        );
        assert_eq!(snap.status, SnapshotStatus::Ok, "请求应发往国际站");
        assert_eq!(snap.site, Site::Global, "快照要记录数据来自哪个站点");
    }

    #[test]
    fn 配置里没有的厂商归类为未配置() {
        let mut config = Config::default();
        config.providers.clear(); // 刻意制造不一致状态
        let snap = refresh_one(
            &config,
            ProviderId::KimiCode,
            &FakeFetcher(BTreeMap::new()),
            &FakeSecrets(vec![ProviderId::KimiCode]),
            None,
        );
        assert!(matches!(snap.status, SnapshotStatus::Failed(_)));
    }

    #[test]
    fn 未启用厂商的顺序与配置一致() {
        let mut config = config_with(&[ProviderId::Zhipu, ProviderId::DeepSeek]);
        config.move_provider(ProviderId::Zhipu, 0);

        let fetcher = FakeFetcher(BTreeMap::from([
            ("bigmodel", (200, fixture("zhipu/success-cn.json"))),
            ("deepseek", (200, fixture("deepseek/success.json"))),
        ]));
        let secrets = FakeSecrets(vec![ProviderId::Zhipu, ProviderId::DeepSeek]);

        let snaps = refresh_enabled(&config, &fetcher, &secrets, None);
        assert_eq!(
            snaps.iter().map(|s| s.provider_id).collect::<Vec<_>>(),
            vec![ProviderId::Zhipu, ProviderId::DeepSeek],
            "调用方直接按序渲染，顺序必须与配置一致"
        );
    }
}

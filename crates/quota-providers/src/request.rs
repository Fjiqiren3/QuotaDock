//! 请求构造。
//!
//! 把「向哪个 host 发、带什么头」这件事从文档挪进代码并加测试。
//! 三家的鉴权写法不同（§7.1），只写在文档里迟早会被实现走偏。
//!
//! 本模块**不发起请求**，只描述该发什么。实际发送由调用方的
//! [`Fetcher`](crate::refresh::Fetcher) 实现完成。

use quota_core::{ProviderId, Site};

use crate::{deepseek, kimi, zhipu};

/// 一个待发送的 GET 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestSpec {
    pub url: String,
    /// 头部按插入顺序保留，便于测试断言。
    pub headers: Vec<(String, String)>,
}

impl RequestSpec {
    /// 取某个头的值。仅用于测试与诊断。
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// 构造某厂商的额度查询请求。
///
/// 鉴权写法的差异全部集中在这里：
///
/// | 厂商 | Authorization |
/// | --- | --- |
/// | DeepSeek | `Bearer <key>` |
/// | Kimi Code | `Bearer <sk-kimi-*>` |
/// | 智谱 | **裸 key，不加 `Bearer ` 前缀** |
///
/// 智谱实测两种写法都可用，采用裸 key 与现有 AIQuotaMonitor 实现保持一致。
pub fn build(provider: ProviderId, site: Site, secret: &str) -> RequestSpec {
    let (url, authorization) = match provider {
        ProviderId::DeepSeek => (
            format!("{}{}", deepseek::HOST, deepseek::PATH),
            format!("Bearer {secret}"),
        ),
        ProviderId::KimiCode => (
            format!("{}{}", kimi::HOST, kimi::PATH),
            format!("Bearer {secret}"),
        ),
        ProviderId::Zhipu => (
            format!("{}{}", zhipu::host(site), zhipu::PATH),
            zhipu::authorization(secret),
        ),
    };

    RequestSpec {
        url,
        headers: vec![
            ("Authorization".into(), authorization),
            ("Accept".into(), "application/json".into()),
        ],
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const KEY: &str = "test-key-EXAMPLE";

    #[test]
    fn 智谱用裸key另外两家用bearer() {
        assert_eq!(
            build(ProviderId::Zhipu, Site::Cn, KEY).header("Authorization"),
            Some(KEY),
            "智谱不加 Bearer 前缀"
        );
        assert_eq!(
            build(ProviderId::DeepSeek, Site::Cn, KEY).header("Authorization"),
            Some("Bearer test-key-EXAMPLE")
        );
        assert_eq!(
            build(ProviderId::KimiCode, Site::Cn, KEY).header("Authorization"),
            Some("Bearer test-key-EXAMPLE")
        );
    }

    #[test]
    fn 智谱按站点选择host() {
        assert!(build(ProviderId::Zhipu, Site::Cn, KEY)
            .url
            .starts_with("https://open.bigmodel.cn"));
        assert!(build(ProviderId::Zhipu, Site::Global, KEY)
            .url
            .starts_with("https://api.z.ai"));
    }

    #[test]
    fn 站点对另外两家无影响() {
        // Kimi 的平台差异体现在 key 本身，不在 host；DeepSeek 只有一个站点。
        for p in [ProviderId::DeepSeek, ProviderId::KimiCode] {
            assert_eq!(
                build(p, Site::Cn, KEY).url,
                build(p, Site::Global, KEY).url,
                "{p:?} 的 URL 不应随站点变化"
            );
        }
    }

    #[test]
    fn 全部端点都是https() {
        // §10.3：只允许 HTTPS，且 host 来自站点枚举而非用户输入。
        for p in [
            ProviderId::DeepSeek,
            ProviderId::KimiCode,
            ProviderId::Zhipu,
        ] {
            for s in [Site::Cn, Site::Global] {
                assert!(
                    build(p, s, KEY).url.starts_with("https://"),
                    "{p:?}/{s:?} 必须是 https"
                );
            }
        }
    }
}

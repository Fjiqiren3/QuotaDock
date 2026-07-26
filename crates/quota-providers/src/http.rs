//! [`Fetcher`] 的真实实现。
//!
//! 在 `http` feature 后面，默认关闭——核心测试不需要它，CI 的 core job
//! 也就不必拉 TLS 依赖树。
//!
//! # TLS 用系统实现
//!
//! Windows 走 SChannel、macOS 走 Security.framework（§18.14）。这样企业或
//! 学校网络里 IT 装进系统证书库的自签根证书自动生效，部分做 TLS 拦截的
//! 代理工具也开箱即用。代价是两端行为不完全一致，排查时要分平台看。
//!
//! # 这一层的安全职责
//!
//! `request::build` 只会产出 https URL，但**发送方仍然自己再拦一道**
//! （§10.3）。理由是这两处的改动来源不同：前者是端点表，后者是网络层；
//! 任何一处被改坏，另一处都还在。

use std::time::Duration;

use quota_core::config::ProxyMode;

use crate::refresh::Fetcher;
use crate::request::RequestSpec;
use crate::RawResponse;

/// 请求超时。
///
/// §11 要求刷新请求有超时。取 20 秒：智谱国际站实测单次请求就用掉 5 秒，
/// 留足余量；但也不能太长，否则一次卡死会拖住整轮刷新的线程。
const TIMEOUT: Duration = Duration::from_secs(20);

const USER_AGENT: &str = concat!("QuotaDock/", env!("CARGO_PKG_VERSION"));

pub struct HttpFetcher {
    client: reqwest::blocking::Client,
}

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("构造 HTTP 客户端失败: {0}")]
    Client(#[from] reqwest::Error),
    #[error("代理地址无效: {0}")]
    Proxy(String),
}

impl HttpFetcher {
    /// 按代理设置构造。
    pub fn new(proxy: &ProxyMode) -> Result<Self, BuildError> {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .user_agent(USER_AGENT)
            // 只允许 https，且**重定向也不得离开 https**。
            // 厂商接口不该重定向，但若真发生，跟随到 http 会把凭据明文发出去。
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.url().scheme() == "https" && attempt.previous().len() < 3 {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }));

        builder = match proxy {
            // reqwest 0.13 的 system-proxy 是默认行为，它同时覆盖
            // HTTPS_PROXY/ALL_PROXY 环境变量与各平台的系统代理设置。
            ProxyMode::Environment => builder,
            ProxyMode::None => builder.no_proxy(),
            ProxyMode::Manual { url } => {
                let p = reqwest::Proxy::all(url).map_err(|e| BuildError::Proxy(e.to_string()))?;
                builder.proxy(p)
            }
        };

        Ok(Self {
            client: builder.build()?,
        })
    }
}

impl Fetcher for HttpFetcher {
    fn get(&self, spec: &RequestSpec) -> RawResponse {
        // §10.3：明文地址在**附加凭据之前**就拒绝。
        // 这里是最后一道，前面 request::build 已经保证过一次。
        if !spec.url.starts_with("https://") {
            return RawResponse::transport_error(format!("拒绝非 HTTPS 地址：{}", spec.url));
        }

        let mut req = self.client.get(&spec.url);
        for (k, v) in &spec.headers {
            req = req.header(k, v);
        }

        let response = match req.send() {
            Ok(r) => r,
            Err(e) => return RawResponse::transport_error(describe(&e)),
        };

        let status = response.status().as_u16();
        match response.text() {
            Ok(body) => RawResponse::new(status, body),
            // 状态码拿到了但读不出正文。不能丢掉状态码——
            // DeepSeek 缺凭据时正是「401 + 非 JSON」，丢了状态码就会被
            // 误判成接口变更（见 provider-contracts.md 的判定顺序）。
            Err(e) => RawResponse::new(status, format!("<读取响应体失败: {e}>")),
        }
    }
}

/// 把 reqwest 的错误转成不含凭据的描述。
///
/// **不能直接用 `e.to_string()`**：reqwest 的错误里带完整 URL，
/// 而 URL 有可能含查询参数形式的凭据。这里只报错误类别与 host。
fn describe(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "超时"
    } else if e.is_connect() {
        "无法连接"
    } else if e.is_request() {
        "请求构造失败"
    } else if e.is_body() || e.is_decode() {
        "响应读取失败"
    } else {
        "网络错误"
    };
    match e.url() {
        Some(u) => format!("{kind}（{}）", u.host_str().unwrap_or("未知主机")),
        None => kind.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn spec(url: &str) -> RequestSpec {
        RequestSpec {
            url: url.into(),
            headers: vec![("Authorization".into(), "Bearer secret-EXAMPLE".into())],
        }
    }

    #[test]
    fn 拒绝非https并且不发出请求() {
        let f = HttpFetcher::new(&ProxyMode::None).unwrap();
        let r = f.get(&spec("http://api.deepseek.com/user/balance"));

        assert!(r.status.is_none(), "根本不该发出去");
        let err = r.transport_error.expect("应有传输错误");
        assert!(err.contains("拒绝非 HTTPS"));
        assert!(!err.contains("secret-EXAMPLE"), "错误信息里不得带凭据");
    }

    #[test]
    fn 手动代理地址无效时构造失败而不是静默忽略() {
        // 静默忽略会让用户以为走了代理，实际直连——在需要代理的网络里
        // 表现为「莫名其妙连不上」，排查方向完全错。
        let r = HttpFetcher::new(&ProxyMode::Manual {
            url: "not a url".into(),
        });
        assert!(matches!(r, Err(BuildError::Proxy(_))));
    }

    #[test]
    fn 三种代理模式都能构造() {
        for mode in [
            ProxyMode::Environment,
            ProxyMode::None,
            ProxyMode::Manual {
                url: "http://127.0.0.1:7890".into(),
            },
        ] {
            assert!(HttpFetcher::new(&mode).is_ok(), "{mode:?} 应能构造");
        }
    }

    #[test]
    fn user_agent不含任何账号信息() {
        assert!(USER_AGENT.starts_with("QuotaDock/"));
        assert!(!USER_AGENT.contains('@'));
    }
}

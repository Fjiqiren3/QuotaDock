//! 诊断信息导出。
//!
//! 对应 PROJECT_PLAN.md §6.1（必须实现项）、§10.2（日志规则）、§14.3（脱敏测试）。
//!
//! # 目标
//!
//! 让用户一键复制一段**可以直接贴进公开 issue** 的文本，
//! 把「用户描述现象 → 维护者反复追问」压缩成一次粘贴。
//!
//! # 为什么泄漏在这里是结构上不可能的
//!
//! 导出内容**由类型化数据构造，不拼接任何自由文本**：
//!
//! - 输入只有 [`Config`]（其中没有任何可放凭据的字段）与
//!   [`ProviderSnapshot`]（其中也没有）。
//! - 错误只取 `category` 与 `diagnostic_code` 这两个受控值，
//!   **不取 `message_params`**——那里面可能有厂商返回的原文。
//! - 额度只报**形状**（有几个窗口、时长多少、百分比、重置时间有没有），
//!   **余额只报有无与币种，不报金额**。钱比额度敏感，而排障并不需要它。
//!
//! 即便如此仍加了一道 [`scrub`] 兜底，并有测试直接扫描输出。
//! §10.2 的禁止清单不能只靠约定。

use std::fmt::Write as _;

use crate::config::Config;
use crate::error::ErrorCategory;
use crate::model::{ProviderSnapshot, SnapshotStatus};

/// 运行环境信息。由调用方填充——核心层不该去探测操作系统。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub app_version: String,
    /// 形如 `Windows 11 26100` / `macOS 15.2` / `Ubuntu 24.04`。
    /// **不要放主机名或用户名。**
    pub os: String,
    /// 界面语言，用于判断用户看到的是哪套文案。
    pub locale: String,
}

/// 生成诊断文本。
pub fn export(env: &Environment, config: &Config, snapshots: &[ProviderSnapshot]) -> String {
    let mut out = String::new();

    let _ = writeln!(out, "QuotaDock 诊断信息");
    let _ = writeln!(out, "应用版本  {}", env.app_version);
    let _ = writeln!(out, "系统      {}", env.os);
    let _ = writeln!(out, "界面语言  {}", env.locale);
    let _ = writeln!(out, "配置版本  {}", config.schema_version);
    let _ = writeln!(
        out,
        "刷新间隔  {} 分钟",
        config.refresh.interval().as_secs() / 60
    );
    let _ = writeln!(out, "代理      {}", proxy_label(config));
    let _ = writeln!(out);

    let _ = writeln!(out, "厂商配置");
    for p in &config.providers {
        let primary = if config.primary == Some(p.id) {
            " ·主"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  {:<10} {}  站点 {:?}{}",
            p.id.as_key(),
            if p.enabled { "启用" } else { "停用" },
            p.site,
            primary
        );
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "最近一次刷新");
    if snapshots.is_empty() {
        let _ = writeln!(out, "  （无数据）");
    }
    for s in snapshots {
        let _ = writeln!(out, "  {}", s.provider_id.as_key());
        match &s.status {
            SnapshotStatus::Ok => {
                let _ = writeln!(out, "    状态  正常");
            }
            SnapshotStatus::Stale { .. } => {
                // 只报「是陈旧数据」，不报具体时间戳——那能反推用户的作息。
                let _ = writeln!(out, "    状态  陈旧（展示的是缓存）");
            }
            SnapshotStatus::Failed(e) => {
                let _ = writeln!(out, "    状态  失败");
                let _ = writeln!(out, "    分类  {}", category_label(&e.category));
                // 只取受控的诊断码，不取 message_params——那里面可能有厂商原文。
                let _ = writeln!(out, "    诊断码 {}", e.diagnostic_code);
            }
        }

        for (i, q) in s.quotas.iter().enumerate() {
            let window = if q.window.confirmed {
                let secs = q.window.duration.as_secs();
                if secs >= 86_400 {
                    format!("{} 天", secs / 86_400)
                } else {
                    format!("{} 小时", secs / 3_600)
                }
            } else {
                "窗口未确认".to_owned()
            };
            let percent = match q.derive_percent() {
                Some(p) => format!("{p:.0}%"),
                None => "不可得".to_owned(),
            };
            let _ = writeln!(
                out,
                "    额度{i}  {window}  已用 {percent}  重置时间 {}",
                if q.reset_at.is_some() {
                    "有"
                } else {
                    "接口未提供"
                }
            );
        }

        // 余额只报有无与币种。金额是钱，排障不需要。
        for b in &s.balances {
            let _ = writeln!(
                out,
                "    余额  {:?}  {} 个条目（金额已略去）",
                b.currency,
                b.items.len()
            );
        }
    }

    scrub(&out)
}

fn proxy_label(config: &Config) -> &'static str {
    use crate::config::ProxyMode;
    match config.network.proxy {
        ProxyMode::Environment => "环境变量",
        // 代理地址可能含内网主机名或带凭据的 URL，只报「已手工配置」。
        ProxyMode::Manual { .. } => "手工配置（地址已略去）",
        ProxyMode::None => "不使用",
    }
}

fn category_label(c: &ErrorCategory) -> &'static str {
    match c {
        ErrorCategory::NotConfigured => "未配置凭据",
        ErrorCategory::InvalidCredential => "凭据无效或过期",
        ErrorCategory::IncompleteConfig => "配置不完整",
        ErrorCategory::RateLimited { .. } => "限流",
        ErrorCategory::Network => "网络错误",
        ErrorCategory::Proxy => "代理错误",
        ErrorCategory::ProviderUnavailable => "厂商服务异常",
        ErrorCategory::UnexpectedResponse { .. } => "响应结构异常",
        ErrorCategory::SecretStoreUnavailable => "系统凭据存储不可用",
    }
}

/// 兜底清除。
///
/// 上面的构造过程本就不该产出这些东西，但 §10.2 的禁止清单不能只靠约定——
/// 将来有人往导出里加字段时，这道防线仍然生效。
fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut cleaned = line.to_owned();
        // 凭据形态
        cleaned = strip_pattern(&cleaned, |w| {
            w.starts_with("sk-") && w.len() > 12 || w.starts_with("Bearer ")
        });
        // 用户主目录路径（§10.2 禁止「用户主目录中的无关文件路径」）
        cleaned = strip_pattern(&cleaned, |w| {
            w.starts_with("/home/") || w.starts_with("/Users/") || w.contains(":\\Users\\")
        });
        out.push_str(&cleaned);
        out.push('\n');
    }
    out
}

fn strip_pattern(line: &str, is_bad: impl Fn(&str) -> bool) -> String {
    line.split_whitespace()
        .map(|w| if is_bad(w) { "<redacted>" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use chrono::Utc;
    use rust_decimal::Decimal;

    use super::*;
    use crate::config::ProxyMode;
    use crate::error::ProviderError;
    use crate::model::{
        Balance, BalanceItem, BalanceKind, Currency, ProviderId, Quota, Site, Window,
    };

    fn env() -> Environment {
        Environment {
            app_version: "0.1.0".into(),
            os: "Ubuntu 24.04".into(),
            locale: "zh-CN".into(),
        }
    }

    fn ok_snapshot() -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: Site::Cn,
            fetched_at: Utc::now(),
            status: SnapshotStatus::Ok,
            quotas: vec![
                Quota {
                    window: Window::confirmed(Duration::from_secs(5 * 3600)),
                    used_percent: Some(25.0),
                    used: None,
                    limit: None,
                    unit: None,
                    reset_at: None, // 智谱 5 小时窗口不提供
                },
                Quota {
                    window: Window::unconfirmed(Duration::from_secs(0)),
                    used_percent: Some(10.0),
                    used: None,
                    limit: None,
                    unit: None,
                    reset_at: None,
                },
            ],
            balances: Vec::new(),
        }
    }

    #[test]
    fn 导出包含排障必需的信息() {
        let text = export(&env(), &Config::default(), &[ok_snapshot()]);
        assert!(text.contains("0.1.0"));
        assert!(text.contains("Ubuntu 24.04"));
        assert!(text.contains("zhipu"));
        assert!(text.contains("5 小时"));
        assert!(text.contains("窗口未确认"), "窗口解不出是关键线索");
        assert!(text.contains("接口未提供"), "重置时间缺失是关键线索");
    }

    #[test]
    fn 失败快照报出分类与诊断码() {
        let mut s = ok_snapshot();
        s.status = SnapshotStatus::Failed(
            ProviderError::new(
                ErrorCategory::InvalidCredential,
                "error.invalid_credential",
                "zhipu.code401",
            )
            // message_params 里可能有厂商返回的原文，不该进导出。
            .with_param("provider_msg", "令牌已过期或验证不正确"),
        );
        s.quotas.clear();

        let text = export(&env(), &Config::default(), &[s]);
        assert!(text.contains("凭据无效或过期"));
        assert!(text.contains("zhipu.code401"), "诊断码能区分是哪条失败通道");
        assert!(
            !text.contains("令牌已过期"),
            "厂商原文不进导出——它按站点本地化，且不受我们控制"
        );
    }

    #[test]
    fn 余额只报有无与币种不报金额() {
        let mut s = ok_snapshot();
        s.balances = vec![Balance {
            currency: Currency::Cny,
            items: vec![BalanceItem {
                kind: BalanceKind::Total,
                amount: Decimal::new(12346, 2), // 123.46
            }],
        }];

        let text = export(&env(), &Config::default(), &[s]);
        assert!(text.contains("Cny"));
        assert!(!text.contains("123.46"), "钱比额度敏感，而排障并不需要它");
    }

    #[test]
    fn 手工代理只报已配置不报地址() {
        let mut c = Config::default();
        c.network.proxy = ProxyMode::Manual {
            url: "http://10.0.0.1:8080".into(),
        };
        let text = export(&env(), &c, &[]);
        assert!(text.contains("手工配置"));
        assert!(
            !text.contains("10.0.0.1"),
            "代理地址可能含内网主机名或带凭据的 URL"
        );
    }

    #[test]
    fn 陈旧状态不报具体时间戳() {
        let mut s = ok_snapshot();
        let t = Utc::now();
        s.status = SnapshotStatus::Stale { cached_at: t };
        let text = export(&env(), &Config::default(), &[s]);
        assert!(text.contains("陈旧"));
        assert!(
            !text.contains(&t.format("%H:%M").to_string()),
            "具体时间戳能反推用户作息"
        );
    }

    #[test]
    fn 兜底清除凭据形态与主目录路径() {
        // 构造过程本不该产出这些，但将来有人加字段时这道防线仍要生效。
        let dirty =
            "key sk-kimi-0000000000000000EXAMPLE path /home/someone/.config x C:\\Users\\bob\\a";
        let cleaned = scrub(dirty);
        assert!(!cleaned.contains("sk-kimi"));
        assert!(!cleaned.contains("/home/someone"));
        assert!(!cleaned.contains("C:\\Users\\bob"));
        assert!(cleaned.contains("<redacted>"));
    }

    #[test]
    fn 导出结果不含日志规则的任何禁止内容() {
        let mut c = Config::default();
        c.providers[0].enabled = true;
        c.network.proxy = ProxyMode::Manual {
            url: "http://user:pass@proxy.internal:3128".into(),
        };

        let mut s = ok_snapshot();
        s.status = SnapshotStatus::Failed(
            ProviderError::new(
                ErrorCategory::Network,
                "error.network",
                "deepseek.transport",
            )
            .with_param("detail", "connect to 192.168.1.1 refused"),
        );

        let text = export(&env(), &c, &[s]).to_lowercase();
        for forbidden in [
            "sk-",
            "bearer",
            "authorization",
            "password",
            "token",
            "secret",
            "proxy.internal",
            "192.168",
        ] {
            assert!(
                !text.contains(forbidden),
                "导出结果里出现了 {forbidden}——§10.2 禁止清单被突破"
            );
        }
    }
}

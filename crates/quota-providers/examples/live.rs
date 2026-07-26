//! 端到端实测：配置 → 凭据 → 请求 → 分类 → 解析 → 快照。
//!
//! ```text
//! cargo run -p quota-providers --features http --example live
//! ```
//!
//! 与 `diag` 例子的区别：`diag` 喂 fixture，只验证解析；本例**真的发请求**，
//! 验证整条链路。单元测试证明不了 TLS、代理、超时、重定向策略这些东西。
//!
//! 凭据从环境变量读，与 `tools/phase0-probe/.env` 同名，因此可以：
//!
//! ```bash
//! set -a && . tools/phase0-probe/.env && set +a
//! cargo run -p quota-providers --features http --example live
//! ```
//!
//! 输出与 `diag` 一样只报形状与状态，不打印额度数值与余额金额——
//! 可以直接贴出来。

use quota_core::{Config, ProviderId, SnapshotStatus};
use quota_providers::{
    http::HttpFetcher,
    refresh::{refresh_enabled, SecretSource},
};

struct EnvSecrets;

impl SecretSource for EnvSecrets {
    fn secret(&self, provider: ProviderId) -> Option<String> {
        let var = match provider {
            ProviderId::DeepSeek => "DEEPSEEK_API_KEY",
            ProviderId::KimiCode => "KIMI_CODE_API_KEY",
            ProviderId::Zhipu => "ZHIPU_API_KEY",
        };
        std::env::var(var).ok().filter(|v| !v.trim().is_empty())
    }
}

fn main() {
    let secrets = EnvSecrets;

    let mut config = Config::default();
    for p in &mut config.providers {
        // 只启用手上有凭据的厂商。
        p.enabled = secrets.secret(p.id).is_some();
    }
    config.normalize();

    let enabled: Vec<_> = config.enabled().map(|c| c.id).collect();
    if enabled.is_empty() {
        eprintln!("没有配置任何凭据。先执行：");
        eprintln!("  set -a && . tools/phase0-probe/.env && set +a");
        std::process::exit(2);
    }

    let fetcher = match HttpFetcher::new(&config.network.proxy) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("构造 HTTP 客户端失败：{e}");
            std::process::exit(1);
        }
    };

    println!("端到端实测 —— {} 家并发", enabled.len());
    println!();

    let started = std::time::Instant::now();
    let snapshots = refresh_enabled(&config, &fetcher, &secrets, None);
    let elapsed = started.elapsed();

    let mut failures = 0;
    for s in &snapshots {
        println!("{}  站点 {:?}", s.provider_id.as_key(), s.site);
        match &s.status {
            SnapshotStatus::Ok => println!("  状态  正常"),
            SnapshotStatus::Stale { .. } => println!("  状态  陈旧"),
            SnapshotStatus::Failed(e) => {
                failures += 1;
                println!("  状态  失败");
                println!("  分类  {:?}", e.category);
                println!("  诊断  {}", e.diagnostic_code);
            }
        }

        for q in &s.quotas {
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
            // 只报「能不能算出来」，不报数值——保持输出可分享。
            println!(
                "  额度  {window:<12} 百分比 {}  重置时间 {}  可展示 {}",
                if q.derive_percent().is_some() {
                    "可得"
                } else {
                    "不可得"
                },
                if q.reset_at.is_some() {
                    "有"
                } else {
                    "接口未提供"
                },
                if q.is_displayable() { "是" } else { "否" },
            );
        }
        for b in &s.balances {
            println!(
                "  余额  {:?}  {} 个条目（金额略）",
                b.currency,
                b.items.len()
            );
        }
        println!();
    }

    println!("耗时 {:.1}s（并发，非累加）", elapsed.as_secs_f32());
    if failures > 0 {
        println!("{failures} 家失败");
        std::process::exit(1);
    }
    println!("全部成功");
}

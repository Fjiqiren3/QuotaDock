//! 命令行诊断程序（PROJECT_PLAN.md §9.1、§13 阶段 B）。
//!
//! 读取 fixture，输出统一额度快照或结构化错误。**不发起网络请求、不读凭据**，
//! 因此可以在任何环境跑，包括无桌面会话的 CI。
//!
//! ```text
//! cargo run -p quota-providers --example diag                      # 跑全部 fixture
//! cargo run -p quota-providers --example diag -- kimi/success.json # 跑指定的
//! ```
//!
//! 输出刻意做成人类可读的对照表，用来回答一个问题：
//! **每一份 fixture 是否都能得到预期数据或结构化错误** ——
//! 这正是阶段 B 的核心退出标准。

use std::fs;
use std::path::{Path, PathBuf};

use quota_core::{ProviderSnapshot, Site};
use quota_providers::{deepseek, kimi, zhipu, Provider, RawResponse};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let filter: Vec<String> = std::env::args().skip(1).collect();

    let mut cases = collect(&root);
    cases.sort();

    if cases.is_empty() {
        eprintln!("在 {} 下没找到 fixture", root.display());
        std::process::exit(1);
    }

    let mut shown = 0;
    for rel in &cases {
        if !filter.is_empty() && !filter.iter().any(|f| rel.contains(f.as_str())) {
            continue;
        }
        shown += 1;
        report(&root, rel);
    }

    if shown == 0 {
        eprintln!("没有 fixture 匹配 {filter:?}");
        std::process::exit(1);
    }
}

fn collect(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(dirs) = fs::read_dir(root) else {
        return out;
    };
    for dir in dirs.flatten() {
        if !dir.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let provider = dir.file_name().to_string_lossy().into_owned();
        let Ok(files) = fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            out.push(format!("{provider}/{name}"));
        }
    }
    out
}

fn report(root: &Path, rel: &str) {
    let path = root.join(rel);
    let Ok(body) = fs::read_to_string(&path) else {
        println!("✗ {rel}\n    无法读取");
        return;
    };

    // fixture 里不带状态码，按文件名推断——错误态 fixture 的状态码是其语义的一部分。
    // 智谱刻意用 200：它的端点在任何错误下都返回 200，这正是要验证的行为。
    let (status, snapshot) = dispatch(rel, &body);

    match snapshot {
        Ok(s) => {
            println!("✓ {rel}  (HTTP {status})");
            print_snapshot(&s);
        }
        Err(e) => {
            // 错误态 fixture 得到结构化错误就是**预期结果**，不是失败。
            println!("· {rel}  (HTTP {status})");
            println!("    分类  {:?}", e.category);
            println!("    键    {}", e.message_key);
            println!("    诊断  {}", e.diagnostic_code);
            if e.needs_user_action() {
                println!("    需要用户介入，不自动重试");
            } else if e.should_backoff() {
                println!("    应退避后重试");
            }
        }
    }
    println!();
}

fn dispatch(rel: &str, body: &str) -> (u16, Result<ProviderSnapshot, quota_core::ProviderError>) {
    let is_error_case = rel.contains("error-");
    if rel.starts_with("deepseek/") {
        let status = if is_error_case { 401 } else { 200 };
        (
            status,
            deepseek::DeepSeek.parse(&RawResponse::new(status, body)),
        )
    } else if rel.starts_with("kimi/") {
        let status = if is_error_case { 401 } else { 200 };
        (
            status,
            kimi::KimiCode.parse(&RawResponse::new(status, body)),
        )
    } else if rel.starts_with("zhipu/") {
        let site = if rel.contains("global") {
            Site::Global
        } else {
            Site::Cn
        };
        // 智谱恒为 200，包括全部错误态。
        (
            200,
            zhipu::Zhipu { site }.parse(&RawResponse::new(200, body)),
        )
    } else {
        (
            0,
            Err(quota_core::ProviderError::new(
                quota_core::ErrorCategory::UnexpectedResponse {
                    detail: "未知厂商目录".into(),
                },
                quota_core::keys::ERROR_UNEXPECTED_RESPONSE,
                "diag.unknown_provider",
            )),
        )
    }
}

fn print_snapshot(s: &ProviderSnapshot) {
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

        // 关键：无法计算时显示「不可得」，绝不显示 0%。
        let percent = match q.derive_percent() {
            Some(p) => format!("{p:.1}%"),
            None => "不可得".to_owned(),
        };
        // 智谱 5 小时窗口不提供重置时间，这里必须显示得出来。
        let reset = match q.reset_at {
            Some(t) => t.to_rfc3339(),
            None => "接口未提供".to_owned(),
        };

        let mark = if q.is_displayable() { " " } else { "⚠" };
        println!("    {mark} 额度  {window:<12} 已用 {percent:<8} 重置 {reset}");
    }

    for b in &s.balances {
        let items: Vec<String> = b
            .items
            .iter()
            .map(|i| format!("{:?} {}", i.kind, i.amount))
            .collect();
        println!("      余额  {:?}  {}", b.currency, items.join(" · "));
    }

    if !s.has_data() {
        println!("      （该厂商不提供此类数据，空是正常状态）");
    }
}

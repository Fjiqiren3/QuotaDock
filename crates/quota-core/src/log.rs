//! 日志。
//!
//! 对应 PROJECT_PLAN.md §10.2、§14.3。
//!
//! # 为什么是类型化事件而不是格式化字符串
//!
//! §10.2 列了允许与禁止两张清单。用 `log!("failed: {}", err)` 这类自由格式
//! 调用，禁止清单就只能靠人记住——而人记不住，尤其是半年后加日志的那个人。
//!
//! 这里换个做法：[`LogEvent`] 的字段**就是允许清单**，没有一个字段能放下
//! 凭据、完整响应或用户路径。`note` 刻意是 `&'static str`——静态字符串
//! 无法插值，也就无法把运行时数据带进日志。
//!
//! 即便如此仍保留一道 [`redact`] 兜底，因为 `parse_failure_field` 与
//! `diagnostic_code` 是运行时字符串，将来可能被误用。

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::error::ErrorCategory;
use crate::model::{ProviderId, Site};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    const fn tag(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO ",
            Self::Warn => "WARN ",
            Self::Error => "ERROR",
        }
    }
}

/// 一条日志事件。
///
/// **字段集即 §10.2 的允许清单。** 想记录清单之外的东西，就得先改这个结构，
/// 而那一步会被评审看到——这正是目的。
#[derive(Debug, Clone, Default)]
pub struct LogEvent {
    pub provider: Option<ProviderId>,
    pub site: Option<Site>,
    pub http_status: Option<u16>,
    pub error_category: Option<ErrorCategory>,
    pub duration_ms: Option<u64>,
    /// 解析失败的**字段名**，不是字段值。
    pub parse_failure_field: Option<String>,
    pub diagnostic_code: Option<String>,
    /// 静态说明。**必须是 `&'static str`**：静态字符串无法插值，
    /// 也就无法把运行时数据（比如凭据或完整响应）带进日志。
    pub note: Option<&'static str>,
}

impl LogEvent {
    pub fn provider(id: ProviderId) -> Self {
        Self {
            provider: Some(id),
            ..Default::default()
        }
    }

    pub fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }

    pub fn status(mut self, code: u16) -> Self {
        self.http_status = Some(code);
        self
    }

    pub fn category(mut self, c: ErrorCategory) -> Self {
        self.error_category = Some(c);
        self
    }

    pub fn duration_ms(mut self, ms: u64) -> Self {
        self.duration_ms = Some(ms);
        self
    }

    pub fn diagnostic(mut self, code: impl Into<String>) -> Self {
        self.diagnostic_code = Some(code.into());
        self
    }

    pub fn parse_failure(mut self, field: impl Into<String>) -> Self {
        self.parse_failure_field = Some(field.into());
        self
    }
}

/// 渲染成一行。时间用 UTC，与核心层其余部分一致（§9.3）。
pub fn format_line(at: DateTime<Utc>, level: Level, e: &LogEvent) -> String {
    let mut s = String::new();
    let _ = write!(s, "{} {}", at.format("%Y-%m-%dT%H:%M:%S%.3fZ"), level.tag());

    if let Some(p) = e.provider {
        let _ = write!(s, " provider={}", p.as_key());
    }
    if let Some(site) = e.site {
        let _ = write!(s, " site={site:?}");
    }
    if let Some(code) = e.http_status {
        let _ = write!(s, " http={code}");
    }
    if let Some(c) = &e.error_category {
        // 只记分类名，不记 detail——UnexpectedResponse 的 detail 是运行时
        // 字符串，可能被塞进响应片段。
        let _ = write!(s, " category={}", category_tag(c));
    }
    if let Some(ms) = e.duration_ms {
        let _ = write!(s, " took={ms}ms");
    }
    if let Some(f) = &e.parse_failure_field {
        let _ = write!(s, " missing_field={f}");
    }
    if let Some(d) = &e.diagnostic_code {
        let _ = write!(s, " diag={d}");
    }
    if let Some(n) = e.note {
        let _ = write!(s, " note={n}");
    }

    redact(&s)
}

const fn category_tag(c: &ErrorCategory) -> &'static str {
    match c {
        ErrorCategory::NotConfigured => "not_configured",
        ErrorCategory::InvalidCredential => "invalid_credential",
        ErrorCategory::IncompleteConfig => "incomplete_config",
        ErrorCategory::RateLimited { .. } => "rate_limited",
        ErrorCategory::Network => "network",
        ErrorCategory::Proxy => "proxy",
        ErrorCategory::ProviderUnavailable => "provider_unavailable",
        ErrorCategory::UnexpectedResponse { .. } => "unexpected_response",
        ErrorCategory::SecretStoreUnavailable => "secret_store_unavailable",
    }
}

/// 兜底清除。
///
/// 结构上本不该出现这些，但 `parse_failure_field` 与 `diagnostic_code`
/// 是运行时字符串，将来可能被误用。
fn redact(line: &str) -> String {
    line.split_whitespace()
        .map(|w| {
            let bad = w.contains("sk-")
                || w.starts_with("Bearer")
                || w.contains("/home/")
                || w.contains("/Users/")
                || w.contains(":\\Users\\");
            if bad {
                "<redacted>"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 按大小轮转的日志写入器。
///
/// §10.2 要求日志有大小上限。没有上限的日志文件迟早会把用户的磁盘写满，
/// 而这个故障的表现（应用变慢、系统告警）和它的原因看起来毫无关系。
#[derive(Debug)]
pub struct LogWriter {
    path: PathBuf,
    max_bytes: u64,
    /// 保留多少个历史文件。轮转时 `.1` 变 `.2`，依此类推，最老的删除。
    keep: usize,
    file: File,
    written: u64,
}

impl LogWriter {
    pub fn open(path: impl AsRef<Path>, max_bytes: u64, keep: usize) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let written = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            path,
            max_bytes,
            keep,
            file,
            written,
        })
    }

    pub fn write(&mut self, at: DateTime<Utc>, level: Level, event: &LogEvent) -> io::Result<()> {
        let line = format_line(at, level, event);
        writeln!(self.file, "{line}")?;
        self.written += line.len() as u64 + 1;

        if self.written >= self.max_bytes {
            self.rotate()?;
        }
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        // 从最老的开始搬，避免覆盖。
        for i in (1..self.keep).rev() {
            let from = self.numbered(i);
            let to = self.numbered(i + 1);
            if from.exists() {
                let _ = std::fs::rename(&from, &to);
            }
        }
        if self.keep > 0 {
            let _ = std::fs::rename(&self.path, self.numbered(1));
        }

        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.written = 0;
        Ok(())
    }

    fn numbered(&self, n: usize) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{n}"));
        self.path.with_file_name(name)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_768_464_000, 0).expect("固定时间戳")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("quotadock-log-test").join(name);
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn 记录允许清单里的字段() {
        let e = LogEvent::provider(ProviderId::Zhipu)
            .status(200)
            .category(ErrorCategory::InvalidCredential)
            .duration_ms(263)
            .diagnostic("zhipu.code401")
            .note("classified by body code");

        let line = format_line(at(), Level::Warn, &e);
        assert!(line.contains("provider=zhipu"));
        assert!(line.contains("http=200"));
        assert!(line.contains("category=invalid_credential"));
        assert!(line.contains("took=263ms"));
        assert!(line.contains("diag=zhipu.code401"));
        assert!(line.contains("WARN"));
    }

    #[test]
    fn 只记解析失败的字段名不记字段值() {
        let e = LogEvent::provider(ProviderId::KimiCode).parse_failure("usage.remaining");
        let line = format_line(at(), Level::Error, &e);
        assert!(line.contains("missing_field=usage.remaining"));
    }

    #[test]
    fn 不记录错误分类的detail() {
        // UnexpectedResponse 的 detail 是运行时字符串，可能被塞进响应片段。
        let e =
            LogEvent::provider(ProviderId::DeepSeek).category(ErrorCategory::UnexpectedResponse {
                detail: "balance_infos 中出现了 sk-secret".into(),
            });
        let line = format_line(at(), Level::Error, &e);
        assert!(line.contains("category=unexpected_response"));
        assert!(!line.contains("sk-secret"), "detail 不得进日志");
    }

    #[test]
    fn 兜底清除凭据形态与用户路径() {
        // 结构上本不该出现，但运行时字符串字段可能被误用。
        let e = LogEvent::provider(ProviderId::KimiCode)
            .diagnostic("sk-kimi-0000000000000000EXAMPLE")
            .parse_failure("/home/someone/.config/x");
        let line = format_line(at(), Level::Error, &e);
        assert!(!line.contains("sk-kimi"));
        assert!(!line.contains("/home/someone"));
        assert!(line.contains("<redacted>"));
    }

    #[test]
    fn 时间戳用utc() {
        // §9.3：核心层统一 UTC，显示时才转本地时区。
        let line = format_line(at(), Level::Info, &LogEvent::default());
        assert!(line.contains("2026-01-15T"), "实为 {line}");
        assert!(line.ends_with('Z') || line.contains("Z "), "必须标明 UTC");
    }

    #[test]
    fn 超过上限时轮转() {
        let dir = temp_dir("rotate");
        let path = dir.join("app.log");
        let mut w = LogWriter::open(&path, 200, 3).unwrap();

        for _ in 0..50 {
            w.write(at(), Level::Info, &LogEvent::provider(ProviderId::Zhipu))
                .unwrap();
        }

        assert!(path.exists(), "当前文件应存在");
        assert!(path.with_file_name("app.log.1").exists(), "应产生轮转文件");
        // 没有上限的日志迟早写满用户磁盘，而故障表现和原因看起来毫无关系。
        assert!(
            std::fs::metadata(&path).unwrap().len() < 400,
            "当前文件不该无限增长"
        );
    }

    #[test]
    fn 轮转不超过保留份数() {
        let dir = temp_dir("keep");
        let path = dir.join("app.log");
        let mut w = LogWriter::open(&path, 100, 2).unwrap();

        for _ in 0..200 {
            w.write(at(), Level::Info, &LogEvent::provider(ProviderId::DeepSeek))
                .unwrap();
        }

        assert!(path.with_file_name("app.log.1").exists());
        assert!(path.with_file_name("app.log.2").exists());
        assert!(
            !path.with_file_name("app.log.3").exists(),
            "超出保留份数的历史文件必须被丢弃，否则等于没有上限"
        );
    }

    #[test]
    fn 重开时接续已有大小而不是从零算() {
        // 否则每次重启都重新计数，文件会长到远超上限。
        let dir = temp_dir("resume");
        let path = dir.join("app.log");

        {
            let mut w = LogWriter::open(&path, 10_000, 2).unwrap();
            for _ in 0..10 {
                w.write(at(), Level::Info, &LogEvent::default()).unwrap();
            }
        }

        let w = LogWriter::open(&path, 10_000, 2).unwrap();
        assert!(w.written > 0, "重开后应接续已有大小");
    }
}

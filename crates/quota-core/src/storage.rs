//! 配置与缓存的落盘。
//!
//! 对应 PROJECT_PLAN.md §12。
//!
//! # 原子写
//!
//! 写到一半崩溃或断电会留下半截 JSON，下次启动直接解析失败。用户看到的是
//! 「设置全没了」，而原因是上次退出时的一瞬间。
//!
//! 这里先写临时文件再 `rename` 覆盖——同目录内的 rename 在主流文件系统上
//! 是原子的，要么是旧内容要么是新内容，不会有中间态。
//!
//! # 路径由调用方给
//!
//! 核心层不去猜配置目录在哪：各平台约定不同，而探测它需要平台相关的库，
//! 那会破坏 §9.1「核心层不依赖 GUI 与平台能力」。与单实例锁同样处理。
//!
//! # 读坏了怎么办
//!
//! [`load_or_default`] 在文件损坏时**返回默认值并把坏文件改名保留**，
//! 而不是直接报错让应用起不来。一个额度查看器不该因为配置文件坏了就打不开；
//! 但也不能悄悄删掉——保留下来才可能查清是怎么坏的。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("读写 {path} 失败: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("序列化失败: {0}")]
    Encode(#[from] serde_json::Error),
}

/// 原子写入 JSON。
pub fn save<T: Serialize>(path: impl AsRef<Path>, value: &T) -> Result<(), StorageError> {
    let path = path.as_ref();
    let json = serde_json::to_string_pretty(value)?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| StorageError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }

    // 临时文件必须与目标**同目录**：跨文件系统的 rename 不是原子的，
    // 放 /tmp 再搬过来就失去了原子性。
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, json.as_bytes()).map_err(|source| StorageError::Io {
        path: tmp.clone(),
        source,
    })?;

    fs::rename(&tmp, path).map_err(|source| {
        // rename 失败时清掉临时文件，不留垃圾。
        let _ = fs::remove_file(&tmp);
        StorageError::Io {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// 读取结果。调用方需要知道到底发生了什么，而不只是拿到一个值。
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// 文件存在且解析成功。
    Ok,
    /// 文件不存在。首次运行的正常状态。
    Missing,
    /// 文件损坏，已改名保留。附上备份路径，便于提示用户或写进诊断。
    Recovered { backup: PathBuf },
}

/// 读取 JSON；文件缺失或损坏时返回默认值。
///
/// 损坏的文件被改名为 `<name>.corrupt` 保留而不是删除——
/// 悄悄删掉就永远查不清它是怎么坏的。
pub fn load_or_default<T: DeserializeOwned + Default>(path: impl AsRef<Path>) -> (T, Loaded) {
    let path = path.as_ref();

    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (T::default(), Loaded::Missing),
        // 读不出来（权限等）也按缺失处理：应用要能起来。
        Err(_) => return (T::default(), Loaded::Missing),
    };

    // 去掉 UTF-8 BOM。
    //
    // 实测踩到：PowerShell 的 `Set-Content -Encoding UTF8` 与旧版记事本都会写
    // BOM，而 serde_json 遇到 BOM 直接报错。不处理的话，**任何手工编辑过配置
    // 的用户都会莫名其妙「丢失所有设置」**——文件被当成损坏、恢复默认值，
    // 而用户完全不知道发生了什么。
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);

    match serde_json::from_str::<T>(text) {
        Ok(v) => (v, Loaded::Ok),
        Err(_) => {
            let backup = path.with_extension("corrupt");
            let _ = fs::rename(path, &backup);
            (T::default(), Loaded::Recovered { backup })
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::config::{Config, KNOWN_PROVIDERS};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join("quotadock-storage-test")
            .join(name);
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn 往返() {
        let p = dir("roundtrip").join("config.json");
        let mut c = Config::default();
        c.providers[0].enabled = true;
        save(&p, &c).unwrap();

        let (back, state): (Config, _) = load_or_default(&p);
        assert_eq!(state, Loaded::Ok);
        assert!(back.providers[0].enabled);
    }

    #[test]
    fn 首次运行文件不存在时返回默认值() {
        let p = dir("missing").join("config.json");
        let (c, state): (Config, _) = load_or_default(&p);
        assert_eq!(state, Loaded::Missing);
        assert_eq!(c.providers.len(), KNOWN_PROVIDERS.len(), "默认值应是可用的");
    }

    #[test]
    fn 带utf8_bom的文件能正常解析() {
        // PowerShell 的 Set-Content -Encoding UTF8 与旧版记事本都会写 BOM。
        // 不容忍它的话，任何手工编辑过配置的用户都会莫名其妙丢失设置。
        let p = dir("bom").join("config.json");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"schema_version":1,"start_at_login":true}"#);
        fs::write(&p, bytes).unwrap();

        let (c, state): (Config, _) = load_or_default(&p);
        assert_eq!(state, Loaded::Ok, "带 BOM 不该被当成损坏");
        assert!(c.start_at_login, "内容要正确解析出来");
    }

    #[test]
    fn 损坏的文件被改名保留而不是删除() {
        // 悄悄删掉就永远查不清它是怎么坏的。
        let p = dir("corrupt").join("config.json");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"{ this is not json").unwrap();

        let (c, state): (Config, _) = load_or_default(&p);
        match state {
            Loaded::Recovered { backup } => {
                assert!(backup.exists(), "坏文件必须留下来");
                assert_eq!(
                    fs::read_to_string(&backup).unwrap(),
                    "{ this is not json",
                    "内容要原样保留，否则查不出问题"
                );
            }
            other => panic!("应报告已恢复，实为 {other:?}"),
        }
        assert!(!c.providers.is_empty(), "损坏时也要能起来");
    }

    #[test]
    fn 临时文件与目标同目录() {
        // 跨文件系统的 rename 不是原子的，放 /tmp 再搬过来就失去了原子性。
        let p = dir("tmpdir").join("nested").join("config.json");
        save(&p, &Config::default()).unwrap();

        let leftovers: Vec<_> = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(leftovers.contains(&"config.json".to_owned()));
        assert!(
            !leftovers.iter().any(|n| n.ends_with(".tmp")),
            "写完不该留下临时文件"
        );
    }

    #[test]
    fn 覆盖写不会丢失原内容直到新内容就位() {
        let p = dir("overwrite").join("config.json");
        let mut first = Config::default();
        first.providers[0].enabled = true;
        save(&p, &first).unwrap();

        let mut second = Config::default();
        second.providers[1].enabled = true;
        save(&p, &second).unwrap();

        let (back, state): (Config, _) = load_or_default(&p);
        assert_eq!(state, Loaded::Ok);
        assert!(!back.providers[0].enabled);
        assert!(back.providers[1].enabled);
    }

    #[test]
    fn 自动创建父目录() {
        let p = dir("mkdir").join("a").join("b").join("config.json");
        save(&p, &Config::default()).unwrap();
        assert!(p.exists(), "首次运行时配置目录还不存在");
    }

    #[test]
    fn 落盘内容不含任何凭据字段() {
        // 守 §10.1：配置文件只保存凭据引用，不保存凭据正文。
        let p = dir("nosecret").join("config.json");
        let mut c = Config::default();
        c.providers.iter_mut().for_each(|x| x.enabled = true);
        save(&p, &c).unwrap();

        let text = fs::read_to_string(&p).unwrap().to_lowercase();
        for forbidden in ["key", "token", "secret", "password", "credential"] {
            assert!(!text.contains(forbidden), "落盘内容里出现了 {forbidden}");
        }
    }
}

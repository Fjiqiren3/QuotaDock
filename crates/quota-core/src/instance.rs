//! 单实例锁。
//!
//! 对应 PROJECT_PLAN.md §6.1。
//!
//! # 为什么需要
//!
//! 常驻托盘应用若无单实例保护，用户重复启动就会得到多个托盘图标、
//! 双倍的刷新请求，以及两个进程同时写同一份配置与缓存。最后一条最危险：
//! 并发写会把配置写成半截状态。
//!
//! # 为什么用文件锁而不是 PID 文件
//!
//! PID 文件需要「检查那个进程还活着吗」来处理残留，而这一步有两个问题：
//!
//! 1. **崩溃后残留的锁文件会让应用再也启动不了**——比问题本身更糟。
//! 2. 清理残留与再次创建之间存在竞态，两个进程可能同时判定「上一个已死」。
//!
//! 操作系统的锁没有这两个问题：**进程退出时内核自动释放**，
//! 包括崩溃退出。锁文件本身残留无所谓，它只是个锚点。
//!
//! # 一条平台差异（实测发现）
//!
//! **Windows 的文件锁是强制锁，Unix 的是建议锁。** 持锁期间在 Windows 上
//! 连读自己的锁文件都会被拒绝（`Os { code: 33 }`），Unix 上则可以。
//!
//! 对当前实现无影响——锁文件保持为空，没人读它。但这条限制了将来的做法：
//! 想往锁文件里写点什么（比如 PID）再从另一个进程读出来，在 Windows 上
//! 行不通。要传递信息应该另开通道，不要复用锁文件。
//!
//! # 零依赖
//!
//! 用 `std::fs::File::try_lock`（Rust 1.89 起进标准库），不引入第三方 crate。
//! 对一个处理凭据的应用，少一个依赖就少一份供应链风险；代价是 MSRV 抬到
//! 1.89，见 PROJECT_PLAN.md §15。

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// 持有中的单实例锁。
///
/// **必须持有到进程结束。** 一旦 drop，文件关闭、内核释放锁，
/// 另一个实例就能启动了。
#[derive(Debug)]
pub struct InstanceLock {
    // 字段本身不被读取——它的存在就是锁：File 一 drop，锁就没了。
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// 已有实例在运行。调用方应把激活请求转交给它，然后退出。
    #[error("已有一个 QuotaDock 实例在运行")]
    AlreadyRunning,

    #[error("无法创建锁文件 {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// 尝试取得单实例锁。
///
/// `path` 应位于用户的运行时或配置目录。核心层不去猜这个位置——
/// 各平台的约定不同，由调用方给出。
///
/// 返回 [`LockError::AlreadyRunning`] 时，调用方**不应报错退出**，
/// 而应把「用户想打开应用」这件事转交给已有实例（让它显示详情窗），
/// 然后静默退出。用户点了两次图标，期望是看到窗口，不是看到错误。
pub fn acquire(path: impl AsRef<Path>) -> Result<InstanceLock, LockError> {
    let path = path.as_ref().to_path_buf();

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| LockError::Io {
            path: path.clone(),
            source,
        })?;
    }

    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .map_err(|source| LockError::Io {
            path: path.clone(),
            source,
        })?;

    match file.try_lock() {
        Ok(()) => Ok(InstanceLock { _file: file, path }),
        // 锁被别的进程持有。这是**正常情况**，不是故障。
        Err(TryLockError::WouldBlock) => Err(LockError::AlreadyRunning),
        // 真正的 IO 故障（例如文件系统不支持锁）。刻意与上一种区分：
        // 把「磁盘出问题」报成「已有实例在跑」会让用户找错方向。
        Err(TryLockError::Error(source)) => Err(LockError::Io { path, source }),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join("quotadock-test")
            .join(format!("{name}.lock"))
    }

    #[test]
    fn 首个实例取得锁() {
        let p = temp_path("first");
        let _ = std::fs::remove_file(&p);
        let lock = acquire(&p).expect("首个实例应能取得锁");
        assert_eq!(lock.path(), p);
    }

    #[test]
    fn 第二个实例被拒绝() {
        let p = temp_path("second");
        let _ = std::fs::remove_file(&p);

        let _first = acquire(&p).expect("首个应成功");
        let second = acquire(&p);
        assert!(
            matches!(second, Err(LockError::AlreadyRunning)),
            "第二个实例必须被拒绝，否则会有两份后台刷新与并发写配置"
        );
    }

    #[test]
    fn 释放后可再次取得() {
        let p = temp_path("release");
        let _ = std::fs::remove_file(&p);

        {
            let _lock = acquire(&p).expect("首次");
        } // drop 后内核释放锁

        assert!(
            acquire(&p).is_ok(),
            "上一个实例退出后必须能再启动——否则崩溃一次就永远打不开了"
        );
    }

    #[test]
    fn 残留的锁文件不阻止启动() {
        // PID 文件方案的致命反效果：崩溃后残留会让应用再也启动不了。
        // 文件锁没有这个问题——文件在也无所谓，锁由内核持有。
        let p = temp_path("stale");
        let _ = std::fs::remove_file(&p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"leftover from a crashed run").unwrap();

        assert!(acquire(&p).is_ok(), "残留文件不该阻止启动");
    }

    #[test]
    fn 自动创建父目录() {
        let p = std::env::temp_dir()
            .join("quotadock-test")
            .join("nested")
            .join("deep")
            .join("x.lock");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());

        assert!(acquire(&p).is_ok(), "首次运行时目录还不存在");
    }

    #[test]
    fn 锁文件内容不含任何敏感信息() {
        // 锁只是个锚点，不写 PID、不写路径、不写任何东西。
        //
        // 用 metadata 而不是 read：Windows 的文件锁是强制锁，持锁期间
        // 读自己的锁文件会被拒绝。metadata 不读内容，两个平台都可用。
        let p = temp_path("empty");
        let _ = std::fs::remove_file(&p);
        let _lock = acquire(&p).unwrap();
        assert_eq!(
            std::fs::metadata(&p).unwrap().len(),
            0,
            "锁文件应保持为空——没有内容就没有泄漏面"
        );
    }
}

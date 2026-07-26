//! 系统安全凭据存储的抽象。
//!
//! # 凭据模型
//!
//! 阶段 0 实测确认**三家的凭据都是静态 API Key**：
//!
//! - DeepSeek `sk-*`
//! - 智谱 `<id>.<secret>`
//! - Kimi Code `sk-kimi-*`（接口自报 `authentication.method == "METHOD_API_KEY"`）
//!
//! 因此本 crate **不需要**支持可过期凭据、refresh token 或刷新流程。
//! 这是阶段 0 消除的最大不确定性——若 Kimi 走 OAuth，这里要多出一整套
//! 过期判定、并发刷新保护与刷新失败提示。
//!
//! # 为什么有内存后端
//!
//! 核心测试必须能在**无桌面会话的 CI**上运行（§13 阶段 B 退出标准）。
//! Linux 的 Secret Service 需要 D-Bus 与已解锁的 keyring，headless 环境下不可用。
//! 内存后端让 `quota-core` / `quota-providers` 的测试完全不依赖平台能力。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use quota_core::{ProviderId, Site};
use thiserror::Error;

#[cfg(feature = "platform")]
pub mod platform;
#[cfg(feature = "platform")]
pub use platform::PlatformStore;

/// 凭据在存储中的定位。
///
/// 站点进入 key 是因为同一厂商的两个站点凭据互不通用（§7.5），
/// 用错会直接 401。分开存储可以让用户同时配置国内与国际站。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SecretRef {
    pub provider: ProviderId,
    pub site: Site,
}

impl SecretRef {
    pub fn new(provider: ProviderId, site: Site) -> Self {
        Self { provider, site }
    }

    /// 存储中的目标名。稳定且可读，便于用户在系统凭据管理器里辨认。
    pub fn target(&self) -> String {
        let site = match self.site {
            Site::Cn => "cn",
            Site::Global => "global",
        };
        format!("QuotaDock.{}.{}", self.provider.as_key(), site)
    }
}

#[derive(Debug, Error)]
pub enum SecretError {
    /// 本机安全存储不可用。
    ///
    /// Linux 上的常见原因：未安装 gnome-keyring / kwallet、keyring 未解锁、
    /// 无桌面会话。处理策略是**失败关闭**——不保存凭据，明确提示缺少的组件，
    /// 应用其余功能仍可运行（§10.1）。**不实现自建加密文件后备**，
    /// 那是自己发明密钥管理。
    #[error("系统安全存储不可用: {0}")]
    Unavailable(String),

    #[error("凭据不存在")]
    NotFound,

    #[error("存储操作失败: {0}")]
    Backend(String),
}

/// 凭据存储。
///
/// 实现者不得把凭据写入日志或普通配置文件（§10.1、§10.2）。
/// 配置文件只保存凭据引用（[`SecretRef`]），不保存凭据正文。
pub trait SecretStore: Send + Sync {
    fn get(&self, r: SecretRef) -> Result<String, SecretError>;
    fn set(&self, r: SecretRef, secret: &str) -> Result<(), SecretError>;
    fn delete(&self, r: SecretRef) -> Result<(), SecretError>;

    /// 存储是否可用。不可用时 UI 应提示用户安装/解锁对应组件。
    fn available(&self) -> bool {
        true
    }
}

/// 内存后端。仅用于测试与 CI。
///
/// **不得用于真机**：进程退出即丢失，且凭据以明文驻留内存。
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    inner: Arc<Mutex<BTreeMap<SecretRef, String>>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前存了几条。测试用，不暴露内容。
    pub fn len(&self) -> usize {
        self.inner.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, r: SecretRef) -> Result<String, SecretError> {
        let map = self
            .inner
            .lock()
            .map_err(|e| SecretError::Backend(format!("锁中毒: {e}")))?;
        map.get(&r).cloned().ok_or(SecretError::NotFound)
    }

    fn set(&self, r: SecretRef, secret: &str) -> Result<(), SecretError> {
        let mut map = self
            .inner
            .lock()
            .map_err(|e| SecretError::Backend(format!("锁中毒: {e}")))?;
        map.insert(r, secret.to_owned());
        Ok(())
    }

    fn delete(&self, r: SecretRef) -> Result<(), SecretError> {
        let mut map = self
            .inner
            .lock()
            .map_err(|e| SecretError::Backend(format!("锁中毒: {e}")))?;
        map.remove(&r);
        // 删除不存在的凭据不算错误——幂等更利于「重置配置」这类操作。
        Ok(())
    }
}

/// 一个总是不可用的后端，用于测试失败关闭路径。
#[derive(Debug, Clone, Default)]
pub struct UnavailableStore;

impl SecretStore for UnavailableStore {
    fn get(&self, _: SecretRef) -> Result<String, SecretError> {
        Err(SecretError::Unavailable(
            "未安装 gnome-keyring 或 kwallet".into(),
        ))
    }
    fn set(&self, _: SecretRef, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable(
            "未安装 gnome-keyring 或 kwallet".into(),
        ))
    }
    fn delete(&self, _: SecretRef) -> Result<(), SecretError> {
        Err(SecretError::Unavailable(
            "未安装 gnome-keyring 或 kwallet".into(),
        ))
    }
    fn available(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn r(provider: ProviderId, site: Site) -> SecretRef {
        SecretRef::new(provider, site)
    }

    #[test]
    fn 目标名按厂商与站点区分() {
        assert_eq!(
            r(ProviderId::Zhipu, Site::Cn).target(),
            "QuotaDock.zhipu.cn"
        );
        assert_eq!(
            r(ProviderId::Zhipu, Site::Global).target(),
            "QuotaDock.zhipu.global"
        );
        assert_ne!(
            r(ProviderId::Zhipu, Site::Cn).target(),
            r(ProviderId::Zhipu, Site::Global).target(),
            "两站点凭据互不通用，必须分开存储"
        );
    }

    #[test]
    fn 存取删的基本行为() {
        let s = MemoryStore::new();
        let k = r(ProviderId::KimiCode, Site::Cn);

        assert!(matches!(s.get(k), Err(SecretError::NotFound)));

        s.set(k, "sk-kimi-example").unwrap();
        assert_eq!(s.get(k).unwrap(), "sk-kimi-example");

        s.delete(k).unwrap();
        assert!(matches!(s.get(k), Err(SecretError::NotFound)));
    }

    #[test]
    fn 删除不存在的凭据是幂等的() {
        let s = MemoryStore::new();
        let k = r(ProviderId::DeepSeek, Site::Cn);
        s.delete(k).unwrap();
        s.delete(k).unwrap();
        assert!(s.is_empty());
    }

    #[test]
    fn 同厂商不同站点互不覆盖() {
        let s = MemoryStore::new();
        s.set(r(ProviderId::Zhipu, Site::Cn), "cn-key").unwrap();
        s.set(r(ProviderId::Zhipu, Site::Global), "global-key")
            .unwrap();

        assert_eq!(s.get(r(ProviderId::Zhipu, Site::Cn)).unwrap(), "cn-key");
        assert_eq!(
            s.get(r(ProviderId::Zhipu, Site::Global)).unwrap(),
            "global-key"
        );
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn 存储不可用时失败关闭而不是静默降级() {
        let s = UnavailableStore;
        assert!(!s.available());

        let k = r(ProviderId::DeepSeek, Site::Cn);
        // 关键：写入失败必须报错，不得假装成功。用户以为存上了、
        // 重启后凭据消失，比当场报错糟糕得多。
        assert!(matches!(s.set(k, "x"), Err(SecretError::Unavailable(_))));
        assert!(matches!(s.get(k), Err(SecretError::Unavailable(_))));
    }
}

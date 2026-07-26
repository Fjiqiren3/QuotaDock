//! 平台原生凭据存储后端。
//!
//! - Windows：Credential Manager
//! - macOS：Keychain
//! - Linux：Secret Service（gnome-keyring / kwallet）
//!
//! 在 `platform` feature 后面，默认关闭（§13 阶段 B 退出标准要求核心测试
//! 能在无桌面会话的 CI 上跑）。
//!
//! # 本模块无法在 WSL 上验证
//!
//! Linux 后端构建期需要 `libdbus-1-dev`，运行期需要一个运行中的 Secret
//! Service 实现。WSL 默认二者都没有。验证由三端 CI 负责——见 PROJECT_PLAN.md §15。
//!
//! # 失败关闭
//!
//! 存储不可用时**报错而不是静默降级**（§10.1）。不实现自建加密文件后备，
//! 那是自己发明密钥管理。用户以为凭据存上了、重启后消失，
//! 比当场报错糟糕得多。

use keyring::Entry;

use crate::{SecretError, SecretRef, SecretStore};

/// 凭据管理器中的服务名。
///
/// 与现有 AIQuotaMonitor 插件的 `TrafficMonitor.AIQuotaMonitor.*` 刻意不同：
/// 两个应用各存各的，QuotaDock 不读也不覆盖插件的凭据（§12、18.6）。
const SERVICE: &str = "QuotaDock";

pub struct PlatformStore;

impl PlatformStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(r: SecretRef) -> Result<Entry, SecretError> {
        Entry::new(SERVICE, &r.target()).map_err(map_err)
    }
}

impl Default for PlatformStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for PlatformStore {
    fn get(&self, r: SecretRef) -> Result<String, SecretError> {
        Self::entry(r)?.get_password().map_err(map_err)
    }

    fn set(&self, r: SecretRef, secret: &str) -> Result<(), SecretError> {
        Self::entry(r)?.set_password(secret).map_err(map_err)
    }

    fn delete(&self, r: SecretRef) -> Result<(), SecretError> {
        match Self::entry(r)?.delete_credential() {
            Ok(()) => Ok(()),
            // 删除不存在的凭据视为成功，与 MemoryStore 保持一致——
            // 幂等更利于「重置配置」这类操作。
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }

    fn available(&self) -> bool {
        // 用一个不存在的目标名做探测：拿到 NoEntry 说明存储本身是通的，
        // 拿到 NoStorageAccess / PlatformFailure 说明不可用。
        match Entry::new(SERVICE, "__quotadock_probe__").and_then(|e| e.get_password()) {
            Ok(_) => true,
            Err(keyring::Error::NoEntry) => true,
            Err(_) => false,
        }
    }
}

/// 把 keyring 的错误映射到本 crate 的分类。
///
/// 关键是把「凭据不存在」与「存储不可用」分开：前者是正常的未配置状态，
/// 后者需要提示用户安装/解锁组件。混为一谈会让 Linux 上缺 keyring 的用户
/// 看到「未配置凭据」，然后反复填写却始终存不上。
fn map_err(e: keyring::Error) -> SecretError {
    match e {
        keyring::Error::NoEntry => SecretError::NotFound,
        keyring::Error::NoStorageAccess(inner) => SecretError::Unavailable(format!(
            "无法访问系统凭据存储：{inner}。\
             Linux 上通常是未安装或未解锁 gnome-keyring / kwallet"
        )),
        keyring::Error::PlatformFailure(inner) => {
            SecretError::Unavailable(format!("系统凭据存储异常：{inner}"))
        }
        other => SecretError::Backend(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use quota_core::{ProviderId, Site};

    /// 存取删的往返。
    ///
    /// **需要真实的系统凭据存储**，因此在存储不可用的环境（如 WSL、
    /// 无桌面会话的 runner）自动跳过而不是失败——否则这条测试会把
    /// 「环境没装 keyring」误报成「代码有 bug」。
    #[test]
    fn 平台存储往返() {
        let s = PlatformStore::new();
        if !s.available() {
            eprintln!("跳过：本机没有可用的系统凭据存储");
            return;
        }

        let r = SecretRef::new(ProviderId::DeepSeek, Site::Cn);
        // 用完即删，不在用户的凭据管理器里留垃圾。
        let _ = s.delete(r);

        s.set(r, "test-value-EXAMPLE").unwrap();
        assert_eq!(s.get(r).unwrap(), "test-value-EXAMPLE");

        s.delete(r).unwrap();
        assert!(matches!(s.get(r), Err(SecretError::NotFound)));
    }

    #[test]
    fn 删除不存在的凭据是幂等的() {
        let s = PlatformStore::new();
        if !s.available() {
            eprintln!("跳过：本机没有可用的系统凭据存储");
            return;
        }
        let r = SecretRef::new(ProviderId::Zhipu, Site::Global);
        let _ = s.delete(r);
        s.delete(r).unwrap();
    }

    #[test]
    fn 服务名与现有插件不冲突() {
        // QuotaDock 不读也不覆盖 AIQuotaMonitor 插件的凭据（18.6）。
        assert_eq!(SERVICE, "QuotaDock");
        assert!(!SERVICE.contains("TrafficMonitor"));
    }
}

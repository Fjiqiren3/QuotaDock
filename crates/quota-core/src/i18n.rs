//! 界面文案目录。
//!
//! 对应 PROJECT_PLAN.md §6.1（中英文界面）。
//!
//! # 为什么文案目录在核心层而不是 UI 层
//!
//! 核心层产出的是**本地化键**而不是已渲染的字符串（见 [`crate::error`]）。
//! 键在这里定义、文案也在这里，于是可以用测试保证「核心层能发出的每个键
//! 都有中英两版」——键与文案分家正是漏翻译的经典成因。
//!
//! 这**不违反 §9.1**：目录只是一张数据表，不依赖 Tauri、React 或任何窗口。
//! 选哪种语言、怎么渲染仍然是 UI 层的事。

use std::collections::BTreeMap;

use crate::config::Language;

/// 全部本地化键。
///
/// 各处构造错误时**必须引用这里的常量而不是字符串字面量**，
/// 否则 [`tests::每个键都有中英两版`] 就形同虚设。
pub mod keys {
    pub const ERROR_NOT_CONFIGURED: &str = "error.not_configured";
    pub const ERROR_INVALID_CREDENTIAL: &str = "error.invalid_credential";
    pub const ERROR_INCOMPLETE_CONFIG: &str = "error.incomplete_config";
    pub const ERROR_RATE_LIMITED: &str = "error.rate_limited";
    pub const ERROR_NETWORK: &str = "error.network";
    pub const ERROR_PROXY: &str = "error.proxy";
    pub const ERROR_PROVIDER_UNAVAILABLE: &str = "error.provider_unavailable";
    pub const ERROR_UNEXPECTED_RESPONSE: &str = "error.unexpected_response";
    pub const ERROR_SECRET_STORE_UNAVAILABLE: &str = "error.secret_store_unavailable";

    /// 建议操作。与上面的错误一一对应，详情窗在错误下方显示。
    pub const ACTION_ADD_CREDENTIAL: &str = "action.add_credential";
    pub const ACTION_UPDATE_CREDENTIAL: &str = "action.update_credential";
    pub const ACTION_CHECK_SITE: &str = "action.check_site";
    pub const ACTION_WAIT_RETRY: &str = "action.wait_retry";
    pub const ACTION_CHECK_NETWORK: &str = "action.check_network";
    pub const ACTION_CHECK_PROXY: &str = "action.check_proxy";
    pub const ACTION_REPORT_ISSUE: &str = "action.report_issue";
    pub const ACTION_INSTALL_KEYRING: &str = "action.install_keyring";

    /// 数据状态。
    pub const STATE_RESET_NOT_PROVIDED: &str = "state.reset_not_provided";
    pub const STATE_STALE: &str = "state.stale";
    pub const STATE_REFRESHING: &str = "state.refreshing";
    pub const STATE_WINDOW_UNKNOWN: &str = "state.window_unknown";

    /// 完整键清单。新增键时必须同时加进这里，否则完整性测试查不到它。
    pub const ALL: &[&str] = &[
        ERROR_NOT_CONFIGURED,
        ERROR_INVALID_CREDENTIAL,
        ERROR_INCOMPLETE_CONFIG,
        ERROR_RATE_LIMITED,
        ERROR_NETWORK,
        ERROR_PROXY,
        ERROR_PROVIDER_UNAVAILABLE,
        ERROR_UNEXPECTED_RESPONSE,
        ERROR_SECRET_STORE_UNAVAILABLE,
        ACTION_ADD_CREDENTIAL,
        ACTION_UPDATE_CREDENTIAL,
        ACTION_CHECK_SITE,
        ACTION_WAIT_RETRY,
        ACTION_CHECK_NETWORK,
        ACTION_CHECK_PROXY,
        ACTION_REPORT_ISSUE,
        ACTION_INSTALL_KEYRING,
        STATE_RESET_NOT_PROVIDED,
        STATE_STALE,
        STATE_REFRESHING,
        STATE_WINDOW_UNKNOWN,
    ];
}

/// `(键, 中文, English)`。
const CATALOG: &[(&str, &str, &str)] = &[
    (
        keys::ERROR_NOT_CONFIGURED,
        "未配置凭据",
        "No credential configured",
    ),
    (
        keys::ERROR_INVALID_CREDENTIAL,
        "凭据无效或已过期",
        "Credential is invalid or expired",
    ),
    (
        keys::ERROR_INCOMPLETE_CONFIG,
        "配置不完整",
        "Configuration is incomplete",
    ),
    (keys::ERROR_RATE_LIMITED, "请求过于频繁", "Rate limited"),
    (keys::ERROR_NETWORK, "网络不可达", "Network unreachable"),
    (keys::ERROR_PROXY, "代理错误", "Proxy error"),
    (
        keys::ERROR_PROVIDER_UNAVAILABLE,
        "厂商服务异常",
        "Provider service unavailable",
    ),
    (
        keys::ERROR_UNEXPECTED_RESPONSE,
        "接口返回了预期外的数据",
        "Unexpected response from the API",
    ),
    (
        keys::ERROR_SECRET_STORE_UNAVAILABLE,
        "系统凭据存储不可用",
        "System credential store unavailable",
    ),
    (
        keys::ACTION_ADD_CREDENTIAL,
        "在设置中添加凭据",
        "Add a credential in Settings",
    ),
    (
        keys::ACTION_UPDATE_CREDENTIAL,
        "在设置中更新 API Key",
        "Update the API key in Settings",
    ),
    (
        keys::ACTION_CHECK_SITE,
        "检查站点选择是否与 Key 的来源一致",
        "Check that the site matches where the key came from",
    ),
    (
        keys::ACTION_WAIT_RETRY,
        "稍后自动重试",
        "Will retry automatically",
    ),
    (
        keys::ACTION_CHECK_NETWORK,
        "检查网络连接",
        "Check the network connection",
    ),
    (
        keys::ACTION_CHECK_PROXY,
        "检查代理设置",
        "Check the proxy settings",
    ),
    (
        keys::ACTION_REPORT_ISSUE,
        "可能是接口变更，请附诊断信息反馈",
        "The API may have changed — please report with diagnostics",
    ),
    (
        keys::ACTION_INSTALL_KEYRING,
        "请安装并解锁 gnome-keyring 或 kwallet",
        "Install and unlock gnome-keyring or kwallet",
    ),
    (
        keys::STATE_RESET_NOT_PROVIDED,
        "重置时间：接口未提供",
        "Reset time: not provided by the API",
    ),
    (
        keys::STATE_STALE,
        "非最新（{time} 的数据）",
        "Stale (as of {time})",
    ),
    (keys::STATE_REFRESHING, "刷新中", "Refreshing"),
    (
        keys::STATE_WINDOW_UNKNOWN,
        "窗口时长未知",
        "Unknown quota window",
    ),
];

/// 渲染一条文案。
///
/// `params` 用于插值，占位符形如 `{time}`。
///
/// **未知键返回一个显眼的占位符而不是空串**：空串会让漏翻译在界面上表现为
/// 「什么都没有」，与「本来就没内容」无法区分，正是最难被发现的一类 bug。
pub fn render(lang: Language, key: &str, params: &BTreeMap<&str, String>) -> String {
    let Some(&(_, zh, en)) = CATALOG.iter().find(|(k, _, _)| *k == key) else {
        return format!("⟨缺少文案：{key}⟩");
    };

    let template = match resolve(lang) {
        Language::En => en,
        _ => zh,
    };

    let mut out = template.to_owned();
    for (name, value) in params {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// 把 `System` 解析成具体语言。
///
/// 核心层不该去读系统区域设置，因此这里只做保守回落；
/// 真正的系统语言探测由 UI 层完成后写回配置。
fn resolve(lang: Language) -> Language {
    match lang {
        Language::System => Language::Zh,
        other => other,
    }
}

/// 某个错误分类对应的建议操作键。
///
/// 详情窗在错误文案下方显示这一条（见 `docs/product/ui-sketches.md`）。
pub fn suggested_action(category: &crate::error::ErrorCategory) -> &'static str {
    use crate::error::ErrorCategory as C;
    match category {
        C::NotConfigured => keys::ACTION_ADD_CREDENTIAL,
        C::InvalidCredential => keys::ACTION_UPDATE_CREDENTIAL,
        C::IncompleteConfig => keys::ACTION_CHECK_SITE,
        C::RateLimited { .. } => keys::ACTION_WAIT_RETRY,
        C::Network => keys::ACTION_CHECK_NETWORK,
        C::Proxy => keys::ACTION_CHECK_PROXY,
        C::ProviderUnavailable => keys::ACTION_WAIT_RETRY,
        C::UnexpectedResponse { .. } => keys::ACTION_REPORT_ISSUE,
        C::SecretStoreUnavailable => keys::ACTION_INSTALL_KEYRING,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::error::ErrorCategory;

    fn no_params() -> BTreeMap<&'static str, String> {
        BTreeMap::new()
    }

    #[test]
    fn 每个键都有中英两版() {
        for key in keys::ALL {
            let entry = CATALOG.iter().find(|(k, _, _)| k == key);
            let (_, zh, en) = entry.unwrap_or_else(|| panic!("键 {key} 没有文案"));
            assert!(!zh.is_empty(), "{key} 缺中文");
            assert!(!en.is_empty(), "{key} 缺英文");
            assert_ne!(zh, en, "{key} 的中英文完全相同，多半是漏翻了");
        }
    }

    #[test]
    fn 目录里没有清单之外的孤儿条目() {
        // 反向检查：目录里有而 ALL 里没有的键，完整性测试覆盖不到。
        for (key, _, _) in CATALOG {
            assert!(keys::ALL.contains(key), "目录里的 {key} 未登记进 keys::ALL");
        }
    }

    #[test]
    fn 每个错误分类都有对应的建议操作() {
        // 详情窗要在每条错误下方给出可执行的下一步（§4.4）。
        let all = [
            ErrorCategory::NotConfigured,
            ErrorCategory::InvalidCredential,
            ErrorCategory::IncompleteConfig,
            ErrorCategory::RateLimited { retry_after: None },
            ErrorCategory::Network,
            ErrorCategory::Proxy,
            ErrorCategory::ProviderUnavailable,
            ErrorCategory::UnexpectedResponse {
                detail: String::new(),
            },
            ErrorCategory::SecretStoreUnavailable,
        ];
        for c in all {
            let key = suggested_action(&c);
            assert!(keys::ALL.contains(&key), "{c:?} 的建议操作键未登记");
            let text = render(Language::Zh, key, &no_params());
            assert!(!text.starts_with('⟨'), "{c:?} 的建议操作没有文案");
        }
    }

    #[test]
    fn 未知键返回显眼占位符而不是空串() {
        // 空串会让漏翻译表现为「界面上什么都没有」，与「本来就没内容」
        // 无法区分，是最难被发现的一类 bug。
        let text = render(Language::Zh, "error.does_not_exist", &no_params());
        assert!(text.contains("缺少文案"));
        assert!(
            text.contains("error.does_not_exist"),
            "占位符要指出是哪个键"
        );
        assert!(!text.is_empty());
    }

    #[test]
    fn 参数插值() {
        let mut p = BTreeMap::new();
        p.insert("time", "14:32".to_owned());
        assert_eq!(
            render(Language::Zh, keys::STATE_STALE, &p),
            "非最新（14:32 的数据）"
        );
        assert_eq!(
            render(Language::En, keys::STATE_STALE, &p),
            "Stale (as of 14:32)"
        );
    }

    #[test]
    fn 缺参数时占位符原样保留而不是被清空() {
        // 保留 {time} 能让人一眼看出是插值出了问题；清空则会被误读成正常文案。
        let text = render(Language::Zh, keys::STATE_STALE, &no_params());
        assert!(text.contains("{time}"));
    }

    #[test]
    fn system语言回落到中文() {
        assert_eq!(
            render(Language::System, keys::ERROR_NETWORK, &no_params()),
            render(Language::Zh, keys::ERROR_NETWORK, &no_params())
        );
    }

    #[test]
    fn 中英文都不含未替换的其它占位符() {
        // 防止文案里写了 {foo} 却没有对应参数。
        for (key, zh, en) in CATALOG {
            for (lang, text) in [("zh", zh), ("en", en)] {
                let braces = text.matches('{').count();
                if braces > 0 {
                    assert_eq!(
                        *key,
                        keys::STATE_STALE,
                        "{key}/{lang} 含占位符但未在测试中覆盖其参数"
                    );
                }
            }
        }
    }
}

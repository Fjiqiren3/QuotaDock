//! 用户配置。
//!
//! 对应 PROJECT_PLAN.md §6.1、§12。
//!
//! # 与凭据的关系
//!
//! 配置文件**只保存凭据引用，不保存凭据正文**（§10.1）。本模块里没有任何
//! 可以放密钥的字段——凭据由 `quota-secrets` 按 `(provider, site)` 定位。
//!
//! # 顺序用位置表达
//!
//! 厂商顺序由 [`Config::providers`] 的**数组位置**决定，而不是一个
//! `order: u32` 字段。后者会引入重复值、空洞、越界这一整类只能靠校验代码
//! 兜住的状态；位置本身天然唯一且连续。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::{ProviderId, Site};
use crate::schedule::{DEFAULT_INTERVAL, MAX_USER_INTERVAL, MIN_USER_INTERVAL};

/// 当前配置格式版本。
pub const SCHEMA_VERSION: u32 = 1;

/// 本版本认识的全部厂商。新增厂商时改这里，[`Config::normalize`] 会自动
/// 把它补进旧配置。
pub const KNOWN_PROVIDERS: [ProviderId; 3] = [
    ProviderId::KimiCode,
    ProviderId::DeepSeek,
    ProviderId::Zhipu,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// 缺失时视为 0，交给 [`migrate`] 处理。不假设旧字段永远存在（§12）。
    #[serde(default)]
    pub schema_version: u32,
    /// 顺序即显示顺序。
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    /// 主厂商：macOS 菜单栏与 Windows 动态图标显示哪一家。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<ProviderId>,
    #[serde(default)]
    pub refresh: RefreshSettings,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub network: NetworkSettings,
    #[serde(default)]
    pub start_at_login: bool,
    /// 未识别字段原样保留，避免降级版本破坏配置（§12）。
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_json::Value>,
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Self {
            schema_version: SCHEMA_VERSION,
            providers: Vec::new(),
            primary: None,
            refresh: RefreshSettings::default(),
            appearance: Appearance::default(),
            network: NetworkSettings::default(),
            start_at_login: false,
            unknown: BTreeMap::new(),
        };
        c.normalize();
        c
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: ProviderId,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub site: Site,
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_json::Value>,
}

impl ProviderConfig {
    pub fn new(id: ProviderId) -> Self {
        Self {
            id,
            enabled: false,
            site: Site::default(),
            unknown: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefreshSettings {
    /// 秒。读写时统一夹到 [`MIN_USER_INTERVAL`]..=[`MAX_USER_INTERVAL`]。
    pub interval_secs: u64,
}

impl Default for RefreshSettings {
    fn default() -> Self {
        Self {
            interval_secs: DEFAULT_INTERVAL.as_secs(),
        }
    }
}

impl RefreshSettings {
    /// 生效间隔。配置文件可能被手工改坏，这里兜住。
    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval_secs).clamp(MIN_USER_INTERVAL, MAX_USER_INTERVAL)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    Zh,
    En,
}

/// 系统栏图标显示什么。
///
/// 阶段 D 的退出标准要求「所有显示模式都能通过设置关闭」。动态渲染的百分比
/// 数字就是一种显示模式：16×16 的通知区域里一个 5×7 的数字并非人人读得清，
/// 也有人单纯不想让额度数字一直挂在屏幕上给旁人看见。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayDisplay {
    /// 使用应用自身的 QuotaDock 图标。
    #[default]
    AppIcon,
    /// 环形进度 + 十位数字。
    Percent,
    /// 只有状态色，不含任何读数。
    ///
    /// 注意这里关掉的是**读数**，不是**警示**：刷新失败、数据算不出、尚未配置
    /// 这三种情况仍然要在图标上标出来。用户关掉的是「我用了多少」，
    /// 不是「这东西现在是不是坏的」——把后者一起藏掉就成了 §4.4 说的
    /// 「看起来一切正常」。
    StatusOnly,
}

impl TrayDisplay {
    /// 给界面层用的稳定字符串，与 serde 表示一致。
    ///
    /// 命令层别处用的是 `format!("{:?}").to_lowercase()`，那个写法只在单词
    /// 枚举上碰巧成立：`StatusOnly` 会被它变成 `statusonly`，与配置文件里的
    /// `status_only` 对不上。这里写死。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppIcon => "app_icon",
            Self::Percent => "percent",
            Self::StatusOnly => "status_only",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "app_icon" => Some(Self::AppIcon),
            "percent" => Some(Self::Percent),
            "status_only" => Some(Self::StatusOnly),
            _ => None,
        }
    }
}

/// Windows 固定任务栏额度条的布局。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarStyle {
    /// 原有的图标 + 横向血条布局。
    #[default]
    Bars,
    /// 双层圆环显示 5h 与 7d 已用额度。
    Rings,
}

impl TaskbarStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Rings => "rings",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "bars" => Some(Self::Bars),
            "rings" => Some(Self::Rings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub language: Language,
    /// 没有这个字段时使用软件图标；Windows 新安装默认不在通知区域展示额度。
    #[serde(default)]
    pub tray: TrayDisplay,
    /// 旧配置没有这个字段时保留原来的横向血条。
    #[serde(default)]
    pub taskbar_style: TaskbarStyle,
    /// 是否把所有已启用厂商的信息合并到同一个任务栏悬浮提示中。
    #[serde(default)]
    pub merge_tooltips: bool,
    /// 额度标签显示距刷新的剩余时间（如 `4.2h/5h`）而不是静态的 `5h`/`7d`。
    #[serde(default)]
    pub show_reset_countdown: bool,
    /// DeepSeek 列显示今日消耗（余额差分本地累计）。
    #[serde(default)]
    pub today_spend: bool,
    /// 任务栏额度条显示在任务栏左侧而不是托盘区旁边（横向任务栏有效）。
    #[serde(default)]
    pub taskbar_on_left: bool,
}

/// 代理设置。
///
/// 1.0 支持环境变量代理与手动配置；系统代理自动探测列为增强（§6.1）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode")]
pub enum ProxyMode {
    /// 使用 `HTTPS_PROXY` / `ALL_PROXY` 等环境变量。
    #[default]
    Environment,
    Manual {
        url: String,
    },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NetworkSettings {
    #[serde(default)]
    pub proxy: ProxyMode,
}

impl Config {
    /// 把配置修正到自洽状态。读盘后与写盘前都应调用。
    ///
    /// 处理四类问题，都是「配置文件可能来自别的版本或被手工改过」的后果：
    ///
    /// 1. **缺失的厂商**：新版本新增厂商时旧配置里没有它，补进来并默认停用。
    ///    默认停用而不是启用——用户没配过凭据，启用只会立刻显示一个错误。
    /// 2. **重复条目**：保留首次出现的，其余丢弃。
    /// 3. **本版本不认识的厂商**：来自更新的版本。**保留在原位不动**，
    ///    这样降级再升级回去时用户的设置不会丢（§12）。
    /// 4. **主厂商无效**：指向未启用或不存在的厂商时，回落到第一个启用的；
    ///    一个都没启用则清空。
    pub fn normalize(&mut self) {
        let mut seen = Vec::new();
        self.providers.retain(|p| {
            if seen.contains(&p.id) {
                false
            } else {
                seen.push(p.id);
                true
            }
        });

        for id in KNOWN_PROVIDERS {
            if !seen.contains(&id) {
                self.providers.push(ProviderConfig::new(id));
            }
        }

        let primary_ok = self
            .primary
            .is_some_and(|p| self.providers.iter().any(|c| c.id == p && c.enabled));
        if !primary_ok {
            self.primary = self.providers.iter().find(|c| c.enabled).map(|c| c.id);
        }
    }

    pub fn enabled(&self) -> impl Iterator<Item = &ProviderConfig> {
        self.providers.iter().filter(|p| p.enabled)
    }

    pub fn get(&self, id: ProviderId) -> Option<&ProviderConfig> {
        self.providers.iter().find(|p| p.id == id)
    }

    /// 移动厂商到指定位置。越界时夹到合法范围，不 panic。
    pub fn move_provider(&mut self, id: ProviderId, to: usize) {
        let Some(from) = self.providers.iter().position(|p| p.id == id) else {
            return;
        };
        let to = to.min(self.providers.len().saturating_sub(1));
        if from == to {
            return;
        }
        let item = self.providers.remove(from);
        self.providers.insert(to, item);
    }
}

/// 显式迁移，逐版递进。
///
/// 不假设旧字段永远存在（§12）。跳跃转换在版本多了以后无法验证，
/// 因此每次 [`SCHEMA_VERSION`] 递增都在这里补一条相邻版本的路径。
pub fn migrate(mut config: Config) -> Result<Config, MigrationError> {
    if config.schema_version > SCHEMA_VERSION {
        return Err(MigrationError::FromFuture {
            found: config.schema_version,
            supported: SCHEMA_VERSION,
        });
    }

    while config.schema_version < SCHEMA_VERSION {
        match config.schema_version {
            // 0 → 1：引入 site 字段。旧配置没有站点概念，一律按默认站点。
            0 => {
                for p in &mut config.providers {
                    p.site = Site::default();
                }
                config.schema_version = 1;
            }
            v => return Err(MigrationError::NoPath { from: v }),
        }
    }

    config.normalize();
    Ok(config)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MigrationError {
    #[error("配置来自更新的版本 {found}，当前仅支持 {supported}")]
    FromFuture { found: u32, supported: u32 },
    #[error("没有从版本 {from} 出发的迁移路径")]
    NoPath { from: u32 },
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn enabled(id: ProviderId) -> ProviderConfig {
        ProviderConfig {
            enabled: true,
            ..ProviderConfig::new(id)
        }
    }

    #[test]
    fn 默认配置包含全部已知厂商且都停用() {
        let c = Config::default();
        assert_eq!(c.providers.len(), KNOWN_PROVIDERS.len());
        assert!(
            c.providers.iter().all(|p| !p.enabled),
            "用户还没配凭据，默认启用只会立刻显示一个错误"
        );
        assert_eq!(c.primary, None);
    }

    #[test]
    fn 新增厂商时旧配置被自动补齐() {
        // 模拟旧版本写的配置：只认识两家。
        let mut c = Config {
            providers: vec![enabled(ProviderId::DeepSeek), enabled(ProviderId::Zhipu)],
            ..Config::default()
        };
        c.normalize();

        assert_eq!(c.providers.len(), KNOWN_PROVIDERS.len());
        let added = c.get(ProviderId::KimiCode).expect("应被补齐");
        assert!(!added.enabled, "补齐的厂商默认停用");
        // 补齐的厂商排在最后，不打乱用户已有的顺序。
        assert_eq!(c.providers.last().map(|p| p.id), Some(ProviderId::KimiCode));
    }

    #[test]
    fn 重复条目只保留首次出现的() {
        let mut c = Config {
            providers: vec![
                enabled(ProviderId::Zhipu),
                ProviderConfig::new(ProviderId::Zhipu),
            ],
            ..Default::default()
        };
        c.normalize();
        assert_eq!(
            c.providers
                .iter()
                .filter(|p| p.id == ProviderId::Zhipu)
                .count(),
            1
        );
        assert!(
            c.get(ProviderId::Zhipu).unwrap().enabled,
            "保留的是首次出现的那条"
        );
    }

    #[test]
    fn 主厂商指向未启用的厂商时回落() {
        let mut c = Config {
            providers: vec![
                ProviderConfig::new(ProviderId::KimiCode), // 停用
                enabled(ProviderId::DeepSeek),
            ],
            primary: Some(ProviderId::KimiCode),
            ..Default::default()
        };
        c.normalize();
        assert_eq!(
            c.primary,
            Some(ProviderId::DeepSeek),
            "主厂商必须是启用的，否则系统栏无内容可显示"
        );
    }

    #[test]
    fn 一个厂商都没启用时主厂商清空() {
        let mut c = Config {
            primary: Some(ProviderId::Zhipu),
            ..Default::default()
        };
        c.normalize();
        assert_eq!(c.primary, None);
    }

    #[test]
    fn 顺序由位置表达且移动不越界() {
        let mut c = Config::default();
        let last = c.providers.last().map(|p| p.id).unwrap();

        c.move_provider(last, 0);
        assert_eq!(c.providers.first().map(|p| p.id), Some(last));

        // 越界目标夹到末尾，不 panic。
        c.move_provider(last, 999);
        assert_eq!(c.providers.last().map(|p| p.id), Some(last));
        assert_eq!(c.providers.len(), KNOWN_PROVIDERS.len(), "移动不得丢条目");
    }

    #[test]
    fn 刷新间隔被夹到合法范围() {
        assert_eq!(
            RefreshSettings { interval_secs: 1 }.interval(),
            MIN_USER_INTERVAL,
            "配置文件可能被手工改坏"
        );
        assert_eq!(
            RefreshSettings {
                interval_secs: 99_999_999
            }
            .interval(),
            MAX_USER_INTERVAL
        );
    }

    #[test]
    fn 配置里没有任何可以放凭据的字段() {
        // 守 §10.1：靠类型而不是靠约定。
        let mut c = Config::default();
        c.providers[0].enabled = true;
        let json = serde_json::to_string(&c).unwrap().to_lowercase();
        for forbidden in ["key", "token", "secret", "password", "credential"] {
            assert!(
                !json.contains(forbidden),
                "配置序列化结果里出现了 {forbidden}，凭据可能泄漏"
            );
        }
    }

    #[test]
    fn 未识别字段在往返中保留() {
        let json = r#"{"schema_version":1,"providers":[],"future_setting":{"a":1}}"#;
        let c: Config = serde_json::from_str(json).unwrap();
        assert!(c.unknown.contains_key("future_setting"));

        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains("future_setting"), "降级再升级回去时设置不该丢");
    }

    #[test]
    fn 完全没有schema_version的旧文件也能迁移() {
        let c: Config = serde_json::from_str(r#"{"providers":[]}"#).unwrap();
        assert_eq!(c.schema_version, 0);
        let m = migrate(c).unwrap();
        assert_eq!(m.schema_version, SCHEMA_VERSION);
        assert_eq!(m.providers.len(), KNOWN_PROVIDERS.len(), "迁移后也要补齐");
    }

    #[test]
    fn 来自更新版本的配置不被降级写坏() {
        let c = Config {
            schema_version: SCHEMA_VERSION + 1,
            ..Default::default()
        };
        assert!(matches!(migrate(c), Err(MigrationError::FromFuture { .. })));
    }

    #[test]
    fn 站点设置随厂商保存且互不影响() {
        let mut c = Config::default();
        c.providers.iter_mut().for_each(|p| {
            if p.id == ProviderId::Zhipu {
                p.site = Site::Global;
            }
        });
        c.normalize();

        assert_eq!(c.get(ProviderId::Zhipu).unwrap().site, Site::Global);
        assert_eq!(c.get(ProviderId::DeepSeek).unwrap().site, Site::Cn);
    }

    #[test]
    fn 托盘显示模式的字符串与序列化一致() {
        // as_str 是手写的，serde 是派生的，两者说的必须是同一个词——
        // 不一致的话「设置里选了仅状态图标，重启后又变回数字」。
        for mode in [
            TrayDisplay::AppIcon,
            TrayDisplay::Percent,
            TrayDisplay::StatusOnly,
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(json, format!("\"{}\"", mode.as_str()));
            assert_eq!(TrayDisplay::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(TrayDisplay::parse("statusonly"), None);
    }

    #[test]
    fn 旧配置没有托盘显示字段时落到默认的软件图标() {
        // Windows 默认展示品牌图标；需要额度数字的用户可在设置里重新选择。
        let old = r#"{"schema_version":1,"appearance":{"theme":"dark","language":"zh"}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert_eq!(c.appearance.tray, TrayDisplay::AppIcon);
        assert_eq!(c.appearance.theme, Theme::Dark);
    }

    #[test]
    fn 旧配置没有任务栏样式字段时保留横向血条() {
        let old = r#"{"schema_version":1,"appearance":{"theme":"dark","language":"zh"}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert_eq!(c.appearance.taskbar_style, TaskbarStyle::Bars);
    }

    #[test]
    fn 旧配置默认保持厂商悬浮信息分开显示() {
        let old = r#"{"schema_version":1,"appearance":{"theme":"dark","language":"zh"}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(!c.appearance.merge_tooltips);
    }

    #[test]
    fn 旧配置默认关闭刷新倒计时与今日消耗() {
        let old = r#"{"schema_version":1,"appearance":{"theme":"dark","language":"zh"}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(!c.appearance.show_reset_countdown);
        assert!(!c.appearance.today_spend);
    }

    #[test]
    fn 旧配置默认任务栏窗口停靠托盘区而不是左侧() {
        let old = r#"{"schema_version":1,"appearance":{"theme":"dark","language":"zh"}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(!c.appearance.taskbar_on_left);
    }

    #[test]
    fn 任务栏样式字符串与序列化一致() {
        for style in [TaskbarStyle::Bars, TaskbarStyle::Rings] {
            let json = serde_json::to_string(&style).unwrap();
            assert_eq!(json, format!("\"{}\"", style.as_str()));
            assert_eq!(TaskbarStyle::parse(style.as_str()), Some(style));
        }
    }
}

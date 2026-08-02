//! 暴露给前端的命令。
//!
//! # 前端拿到的是「视图」而不是核心类型
//!
//! 命令返回的是本模块定义的 `*View` 结构，而不是 `ProviderSnapshot` 之类的
//! 核心类型。两条理由：
//!
//! 1. **控制暴露面。** 视图里放什么是显式写出来的，核心类型加字段不会
//!    悄悄漏到前端。凭据永远没有机会出现在这里。
//! 2. **本地化留给前端。** 核心层给的是键（§9.3），视图把键原样传出去，
//!    由前端按当前语言渲染。
//!
//! # 错误一律转成字符串
//!
//! Tauri 的命令要求错误可序列化。这里刻意只传**已经决定好的键**，
//! 不传厂商原文——原文按站点本地化且不受我们控制（§7.2）。

use quota_core::{
    diagnostics, i18n, Environment, ProviderId, ProviderSnapshot, Site, SnapshotStatus,
};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use crate::state::AppState;

// ---------------------------------------------------------------------------
// 视图类型
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SnapshotView {
    pub provider: String,
    pub site: String,
    /// `ok` / `stale` / `failed`。
    pub status: String,
    pub quotas: Vec<QuotaView>,
    pub balances: Vec<BalanceView>,
    /// DeepSeek 当日累计消耗（十进制字符串，理由同 `BalanceItemView::amount`）。
    /// 仅 DeepSeek 且有记录时存在；`null` 时前端回退到纯余额显示。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_spend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorView>,
}

#[derive(Debug, Serialize)]
pub struct QuotaView {
    /// 窗口时长（秒）。前端按用户语言渲染成「5 小时」「7 天」。
    pub window_secs: u64,
    /// 窗口时长是否已确认。false 时前端**不得展示该条目**（§7.4）。
    pub window_confirmed: bool,
    /// 已用百分比。`null` 表示算不出来——前端必须显示「不可得」而不是 0（§4.4）。
    pub used_percent: Option<f32>,
    /// 重置时间（RFC3339）。`null` 表示接口未提供，前端显示对应文案（§7.4.1）。
    pub reset_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct BalanceView {
    pub currency: String,
    pub items: Vec<BalanceItemView>,
}

#[derive(Debug, Serialize)]
pub struct BalanceItemView {
    pub kind: String,
    /// 十进制字符串，**不转数字**——转 JSON number 会经过 f64 丢精度，
    /// 而这是钱（§9.3）。
    pub amount: String,
}

#[derive(Debug, Serialize)]
pub struct ErrorView {
    /// 本地化键，由前端渲染。
    pub message_key: String,
    /// 建议操作的键。
    pub action_key: String,
    /// 诊断码，仅用于「复制诊断信息」，不直接展示。
    pub diagnostic_code: String,
}

#[derive(Debug, Serialize)]
pub struct ProviderConfigView {
    pub id: String,
    pub enabled: bool,
    pub site: String,
    /// 是否已配置凭据。**只回答有无，永远不回答内容**（§10.1）。
    pub has_secret: bool,
}

#[derive(Debug, Serialize)]
pub struct ConfigView {
    pub providers: Vec<ProviderConfigView>,
    pub primary: Option<String>,
    pub interval_minutes: u64,
    pub theme: String,
    pub language: String,
    /// `app_icon`、`percent` 或 `status_only`，见 [`quota_core::TrayDisplay`]。
    pub tray_display: String,
    /// `bars` 或 `rings`，见 [`quota_core::TaskbarStyle`]。
    pub taskbar_style: String,
    pub merge_tooltips: bool,
    pub show_reset_countdown: bool,
    pub today_spend: bool,
    pub taskbar_on_left: bool,
    pub start_at_login: bool,
    pub proxy_mode: String,
    /// 配置文件曾损坏并已恢复默认值时，这里是备份路径，供界面提示用户。
    pub recovered_backup: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetProviderArgs {
    pub id: String,
    pub enabled: bool,
    pub site: String,
}

// ---------------------------------------------------------------------------
// 转换
// ---------------------------------------------------------------------------

fn provider_key(id: ProviderId) -> String {
    id.as_key().to_owned()
}

fn parse_provider(s: &str) -> Result<ProviderId, String> {
    match s {
        "kimi_code" => Ok(ProviderId::KimiCode),
        "deepseek" => Ok(ProviderId::DeepSeek),
        "zhipu" => Ok(ProviderId::Zhipu),
        other => Err(format!("未知厂商: {other}")),
    }
}

fn site_key(s: Site) -> String {
    match s {
        Site::Cn => "cn",
        Site::Global => "global",
    }
    .to_owned()
}

fn parse_site(s: &str) -> Result<Site, String> {
    match s {
        "cn" => Ok(Site::Cn),
        "global" => Ok(Site::Global),
        other => Err(format!("未知站点: {other}")),
    }
}

fn to_view(s: &ProviderSnapshot) -> SnapshotView {
    let (status, error) = match &s.status {
        SnapshotStatus::Ok => ("ok", None),
        SnapshotStatus::Stale { .. } => ("stale", None),
        SnapshotStatus::Failed(e) => (
            "failed",
            Some(ErrorView {
                message_key: e.message_key.to_owned(),
                action_key: i18n::suggested_action(&e.category).to_owned(),
                diagnostic_code: e.diagnostic_code.clone(),
            }),
        ),
    };

    SnapshotView {
        provider: provider_key(s.provider_id),
        site: site_key(s.site),
        status: status.to_owned(),
        // 由命令层在拿到 AppState 后填充（见 get_snapshots / refresh_now）；
        // to_view 保持纯函数，不碰状态。
        today_spend: None,
        quotas: s
            .quotas
            .iter()
            .map(|q| QuotaView {
                window_secs: q.window.duration.as_secs(),
                window_confirmed: q.window.confirmed,
                used_percent: q.derive_percent(),
                reset_at: q.reset_at.map(|t| t.to_rfc3339()),
            })
            .collect(),
        balances: s
            .balances
            .iter()
            .map(|b| BalanceView {
                currency: format!("{:?}", b.currency).to_uppercase(),
                items: b
                    .items
                    .iter()
                    .map(|i| BalanceItemView {
                        kind: format!("{:?}", i.kind),
                        amount: i.amount.to_string(),
                    })
                    .collect(),
            })
            .collect(),
        error,
    }
}

// ---------------------------------------------------------------------------
// 命令
// ---------------------------------------------------------------------------

/// 立刻按当前配置重画托盘。
///
/// 设置一改就得能看见效果。后台循环每分钟才醒一次，等它意味着用户在设置里
/// 换了主厂商、关掉了数字显示，托盘上却还是旧样子——看上去就像没生效，
/// 于是再点一次。
fn redraw_tray(app: &tauri::AppHandle) {
    crate::update_tray(app);
}

fn should_refresh_after_provider_change(was_enabled: bool, enabled: bool) -> bool {
    !was_enabled && enabled
}

#[tauri::command]
pub fn get_snapshots(state: State<'_, AppState>) -> Vec<SnapshotView> {
    let mut views: Vec<_> = state.snapshots().iter().map(to_view).collect();
    fill_today_spend(&state, &mut views);
    views
}

/// 给 DeepSeek 视图补上今日消耗。仅在该功能开启且有记录时填充；
/// 未开启时前端连字段都看不到，也就无从误显示。
fn fill_today_spend(state: &AppState, views: &mut [SnapshotView]) {
    if !state.config().appearance.today_spend {
        return;
    }
    let Some(spend) = state.today_spend() else {
        return;
    };
    for view in views.iter_mut().filter(|v| v.provider == "deepseek") {
        view.today_spend = Some(spend.normalize().to_string());
    }
}

#[tauri::command]
pub fn refresh_now(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<SnapshotView>, String> {
    let snapshots = state.refresh()?;
    crate::update_tray(&app);
    let mut views: Vec<_> = snapshots.iter().map(to_view).collect();
    fill_today_spend(&state, &mut views);
    Ok(views)
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> ConfigView {
    let c = state.config();
    ConfigView {
        providers: c
            .providers
            .iter()
            .map(|p| ProviderConfigView {
                id: provider_key(p.id),
                enabled: p.enabled,
                site: site_key(p.site),
                has_secret: state.has_secret(p.id, p.site),
            })
            .collect(),
        primary: c.primary.map(provider_key),
        interval_minutes: c.refresh.interval().as_secs() / 60,
        theme: format!("{:?}", c.appearance.theme).to_lowercase(),
        language: format!("{:?}", c.appearance.language).to_lowercase(),
        // 这里不用上面那个 Debug 小把戏：`StatusOnly` 会被它变成
        // `statusonly`，和配置文件里的 `status_only` 对不上。
        tray_display: c.appearance.tray.as_str().to_owned(),
        taskbar_style: c.appearance.taskbar_style.as_str().to_owned(),
        merge_tooltips: c.appearance.merge_tooltips,
        show_reset_countdown: c.appearance.show_reset_countdown,
        today_spend: c.appearance.today_spend,
        taskbar_on_left: c.appearance.taskbar_on_left,
        start_at_login: c.start_at_login,
        proxy_mode: match c.network.proxy {
            quota_core::config::ProxyMode::Environment => "environment",
            quota_core::config::ProxyMode::Manual { .. } => "manual",
            quota_core::config::ProxyMode::None => "none",
        }
        .to_owned(),
        recovered_backup: state
            .config_recovered()
            .map(|p| p.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
pub fn set_provider(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    args: SetProviderArgs,
) -> Result<(), String> {
    let id = parse_provider(&args.id)?;
    let site = parse_site(&args.site)?;

    let mut c = state.config();
    let was_enabled = c.get(id).is_some_and(|provider| provider.enabled);
    for p in &mut c.providers {
        if p.id == id {
            p.enabled = args.enabled;
            p.site = site;
        }
    }
    state.set_config(c)?;
    redraw_tray(&app);
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    if should_refresh_after_provider_change(was_enabled, args.enabled) {
        // 厂商请求不能阻塞设置窗口；固定栏每秒读取本地快照，刷新完成后会
        // 自动显示结果。
        std::thread::spawn(move || {
            let _ = app.state::<AppState>().refresh();
            redraw_tray(&app);
        });
    }
    Ok(())
}

#[tauri::command]
pub fn reorder_providers(state: State<'_, AppState>, order: Vec<String>) -> Result<(), String> {
    let mut c = state.config();
    // 从后往前移，这样每次 move 的目标位置都不会被后续操作打乱。
    for (i, key) in order.iter().enumerate() {
        c.move_provider(parse_provider(key)?, i);
    }
    state.set_config(c)
}

#[tauri::command]
pub fn set_primary(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<(), String> {
    let mut c = state.config();
    c.primary = match id {
        Some(k) => Some(parse_provider(&k)?),
        None => None,
    };
    // set_config 会 normalize：主厂商若未启用会被自动回落。
    state.set_config(c)?;
    redraw_tray(&app);
    Ok(())
}

#[tauri::command]
pub fn set_interval(state: State<'_, AppState>, minutes: u64) -> Result<(), String> {
    validate_interval_minutes(minutes)?;
    let mut c = state.config();
    c.refresh.interval_secs = minutes.saturating_mul(60);
    state.set_config(c)
}

fn validate_interval_minutes(minutes: u64) -> Result<(), String> {
    if minutes < 5 {
        return Err("刷新间隔不能低于 5 分钟".to_string());
    }
    if minutes > 1440 {
        return Err("刷新间隔不能高于 1440 分钟".to_string());
    }
    Ok(())
}

/// 切换托盘图标显示什么（阶段 D 退出标准：显示模式必须能关）。
#[tauri::command]
pub fn set_tray_display(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mode: String,
) -> Result<(), String> {
    let mode = quota_core::TrayDisplay::parse(&mode).ok_or("unknown tray display mode")?;
    let mut c = state.config();
    c.appearance.tray = mode;
    state.set_config(c)?;
    redraw_tray(&app);
    Ok(())
}

#[tauri::command]
pub fn set_taskbar_style(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    style: String,
) -> Result<(), String> {
    let style = quota_core::TaskbarStyle::parse(&style).ok_or("unknown taskbar style")?;
    let mut c = state.config();
    c.appearance.taskbar_style = style;
    state.set_config(c)?;
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    Ok(())
}

#[tauri::command]
pub fn set_merge_tooltips(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut c = state.config();
    c.appearance.merge_tooltips = enabled;
    state.set_config(c)?;
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    Ok(())
}

#[tauri::command]
pub fn set_show_reset_countdown(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut c = state.config();
    c.appearance.show_reset_countdown = enabled;
    state.set_config(c)?;
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    Ok(())
}

#[tauri::command]
pub fn set_today_spend(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut c = state.config();
    c.appearance.today_spend = enabled;
    state.set_config(c)?;
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    Ok(())
}

#[tauri::command]
pub fn set_taskbar_on_left(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut c = state.config();
    c.appearance.taskbar_on_left = enabled;
    state.set_config(c)?;
    // sync 内部会重算位置并走 SetWindowPos，切换立即生效。
    #[cfg(target_os = "windows")]
    crate::taskbar::sync(&app);
    Ok(())
}

/// 保存凭据并**立即验证**（§18.15）。
///
/// 返回本次验证的结果，供设置界面当场显示。站点选错在智谱与 Kimi 上很容易
/// 发生，等到下个刷新周期才报错时用户已经离开设置界面了。
#[tauri::command]
pub fn set_secret(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    site: String,
    secret: String,
) -> Result<SnapshotView, String> {
    let provider = parse_provider(&id)?;
    let site = parse_site(&site)?;

    if secret.trim().is_empty() {
        return Err("凭据不能为空".into());
    }

    // 先验证再保存：验证失败时不覆盖掉用户原本能用的那个。
    let probe = state.probe(provider, site, secret.trim());
    if matches!(probe.status, SnapshotStatus::Ok) {
        state
            .set_secret(provider, site, secret.trim())
            .map_err(|e| e.to_string())?;
        // 这次验证本身就是一次成功读取，留下来用——否则托盘要等到下个
        // 刷新周期才不再显示「未配置」。
        state.adopt(&probe);
        redraw_tray(&app);
    }
    Ok(to_view(&probe))
}

#[tauri::command]
pub fn delete_secret(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    site: String,
) -> Result<(), String> {
    state
        .delete_secret(parse_provider(&id)?, parse_site(&site)?)
        .map_err(|e| e.to_string())?;
    redraw_tray(&app);
    Ok(())
}

/// 读取**系统实际的**登录项状态，而不是配置里的意图。
///
/// 界面应当显示事实：用户可能在任务管理器里禁用过，那时配置说 true 而
/// 系统是 false，显示 true 就是在骗人。
#[tauri::command]
pub fn get_autostart(app: tauri::AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt as _;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// 设置开机启动。
///
/// **先改系统再写配置**：系统那步失败时不写配置，否则界面会显示一个
/// 并未生效的状态。
#[tauri::command]
pub fn set_autostart(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt as _;
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|e| e.to_string())?;
    } else {
        manager.disable().map_err(|e| e.to_string())?;
    }

    let mut c = state.config();
    c.start_at_login = enabled;
    state.set_config(c)
}

/// 导出诊断信息（§6.1）。已脱敏，可直接粘贴到 issue。
#[tauri::command]
pub fn export_diagnostics(state: State<'_, AppState>) -> String {
    let env = Environment {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        locale: format!("{:?}", state.config().appearance.language).to_lowercase(),
    };
    diagnostics::export(&env, &state.config(), &state.snapshots())
}

/// 前端渲染文案用的目录。
///
/// 一次性把全部键的当前语言文案传过去，避免每条文案往返一次 IPC。
#[tauri::command]
pub fn get_messages(state: State<'_, AppState>) -> std::collections::BTreeMap<String, String> {
    let lang = state.config().appearance.language;
    i18n::keys::ALL
        .iter()
        .map(|k| {
            (
                (*k).to_owned(),
                i18n::render(lang, k, &std::collections::BTreeMap::new()),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use quota_core::{ErrorCategory, ProviderError, Quota, Window};

    use super::*;

    fn snap(status: SnapshotStatus, quotas: Vec<Quota>) -> ProviderSnapshot {
        ProviderSnapshot {
            provider_id: ProviderId::Zhipu,
            site: Site::Cn,
            fetched_at: chrono::Utc::now(),
            status,
            quotas,
            balances: Vec::new(),
        }
    }

    #[test]
    fn 算不出百分比时传null而不是零() {
        // 前端据此显示「不可得」。传 0 会被渲染成「未使用」（§4.4）。
        let v = to_view(&snap(
            SnapshotStatus::Ok,
            vec![Quota {
                window: Window::confirmed(Duration::from_secs(3600)),
                used_percent: None,
                used: None,
                limit: None,
                unit: None,
                reset_at: None,
            }],
        ));
        assert_eq!(v.quotas[0].used_percent, None);
    }

    #[test]
    fn 重置时间缺失时传null() {
        // 智谱 5 小时窗口不提供（§7.4.1）。
        let v = to_view(&snap(
            SnapshotStatus::Ok,
            vec![Quota {
                window: Window::confirmed(Duration::from_secs(5 * 3600)),
                used_percent: Some(25.0),
                used: None,
                limit: None,
                unit: None,
                reset_at: None,
            }],
        ));
        assert_eq!(v.quotas[0].reset_at, None);
        assert_eq!(v.quotas[0].used_percent, Some(25.0));
    }

    #[test]
    fn 窗口未确认的标记传给前端() {
        let v = to_view(&snap(
            SnapshotStatus::Ok,
            vec![Quota {
                window: Window::unconfirmed(Duration::from_secs(0)),
                used_percent: Some(25.0),
                used: None,
                limit: None,
                unit: None,
                reset_at: None,
            }],
        ));
        assert!(!v.quotas[0].window_confirmed, "前端据此拒绝展示该条目");
    }

    #[test]
    fn 失败快照带上文案键与建议操作键() {
        let v = to_view(&snap(
            SnapshotStatus::Failed(ProviderError::new(
                ErrorCategory::InvalidCredential,
                quota_core::keys::ERROR_INVALID_CREDENTIAL,
                "zhipu.code401",
            )),
            Vec::new(),
        ));
        let e = v.error.expect("应有错误");
        assert_eq!(e.message_key, "error.invalid_credential");
        assert_eq!(
            e.action_key, "action.update_credential",
            "每条错误都要有下一步"
        );
        assert_eq!(e.diagnostic_code, "zhipu.code401");
    }

    #[test]
    fn 视图里不含厂商返回的原文() {
        // 原文按站点本地化且不受我们控制（§7.2）。
        let err = ProviderError::new(
            ErrorCategory::InvalidCredential,
            quota_core::keys::ERROR_INVALID_CREDENTIAL,
            "zhipu.code401",
        )
        .with_param("provider_msg", "令牌已过期或验证不正确");
        let v = to_view(&snap(SnapshotStatus::Failed(err), Vec::new()));
        let json = serde_json::to_string(&v).unwrap();
        assert!(!json.contains("令牌已过期"));
    }

    #[test]
    fn 厂商与站点的键能往返() {
        for id in [
            ProviderId::KimiCode,
            ProviderId::DeepSeek,
            ProviderId::Zhipu,
        ] {
            assert_eq!(parse_provider(&provider_key(id)).unwrap(), id);
        }
        for s in [Site::Cn, Site::Global] {
            assert_eq!(parse_site(&site_key(s)).unwrap(), s);
        }
        assert!(parse_provider("nope").is_err());
        assert!(parse_site("nope").is_err());
    }

    #[test]
    fn 只在厂商从关闭变为启用时立即刷新() {
        assert!(should_refresh_after_provider_change(false, true));
        assert!(!should_refresh_after_provider_change(true, true));
        assert!(!should_refresh_after_provider_change(true, false));
        assert!(!should_refresh_after_provider_change(false, false));
    }

    #[test]
    fn 低于五分钟的刷新间隔会明确拒绝() {
        assert_eq!(
            validate_interval_minutes(4),
            Err("刷新间隔不能低于 5 分钟".to_string())
        );
        assert!(validate_interval_minutes(5).is_ok());
    }
}

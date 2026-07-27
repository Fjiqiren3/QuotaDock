//! QuotaDock 桌面外壳。
//!
//! 目标平台 **Windows 与 macOS**（Linux 桌面应用已移出 1.0，见
//! PROJECT_PLAN.md §18.13；但 Linux 仍是开发平台，本程序在 WSL 上能跑）。
//!
//! # 托盘优先
//!
//! 启动时**不创建窗口**（`tauri.conf.json` 里 `windows: []`），与 §4.1 一致：
//! 常驻的是托盘，窗口按需出现、关闭即销毁。
//!
//! 关窗走 `destroy()` 而不是 `hide()` —— 这条约束由阶段 B.5 的测量确立
//! （§8.3），`hide()` 会把 WebView 留在内存里。

// GUI 层不套用核心层「禁止 unwrap/expect」的纪律：这里的失败要么是启动期
// 不可恢复的（没有托盘图标就没有产品），要么是可以忽略的窗口操作。
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Windows 下不弹控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;
mod tray;

use std::time::Duration;

use quota_core::{schedule, summary, LockError};
use quota_secrets::{MemoryStore, PlatformStore, SecretStore};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
};

use tauri_plugin_autostart::ManagerExt as _;

use state::{AppState, Paths};

const DETAIL_WINDOW: &str = "detail";
const SETTINGS_WINDOW: &str = "settings";

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            // 只注册登录项，不带参数：应用启动时本就不开窗（§4.1），
            // 不需要额外的 --hidden 之类的开关。
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshots,
            commands::refresh_now,
            commands::get_config,
            commands::set_provider,
            commands::reorder_providers,
            commands::set_primary,
            commands::set_interval,
            commands::get_autostart,
            commands::set_autostart,
            commands::set_secret,
            commands::delete_secret,
            commands::export_diagnostics,
            commands::get_messages,
        ])
        .setup(|app| {
            let paths = resolve_paths(app.handle());

            // 单实例锁（§6.1）。已有实例在跑时**静默退出**而不是报错——
            // 用户点了两次图标，期望是看到窗口，不是看到一个错误框。
            //
            // 注意：锁必须活到进程结束，因此 leak 掉。放进 State 也行，
            // 但那会让「锁的生命周期」依赖于状态管理的实现细节。
            match quota_core::acquire_instance_lock(&paths.lock) {
                Ok(lock) => Box::leak(Box::new(lock)),
                Err(LockError::AlreadyRunning) => {
                    // TODO(阶段 C-4)：把激活请求转交给已有实例让它显示窗口。
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("单实例锁失败：{e}");
                    std::process::exit(1);
                }
            };

            app.manage(AppState::load(paths, secret_store()));
            reconcile_autostart(app.handle());
            build_tray(app.handle())?;
            // 启动时先按「尚未刷新」画一次，避免托盘先显示默认图标再跳变。
            update_tray(app.handle());
            spawn_refresh_loop(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("构建 Tauri 应用失败")
        .run(|_app, event| {
            // 关掉最后一个窗口不退出应用——托盘工具的常驻形态。
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
}

/// 选择凭据后端。
///
/// 平台存储不可用时**退回内存后端并让应用继续起来**，而不是拒绝启动。
/// §10.1 的「失败关闭」指的是**不把凭据写进不安全的地方**，
/// 不是「存储坏了就不给用」——用户至少还能看到界面和那条提示。
/// 内存后端进程退出即失效，用户下次要重新输入，界面会说明原因。
fn secret_store() -> Box<dyn SecretStore> {
    let platform = PlatformStore::new();
    if platform.available() {
        Box::new(platform)
    } else {
        Box::new(MemoryStore::new())
    }
}

fn resolve_paths<R: Runtime>(app: &AppHandle<R>) -> Paths {
    // 平台目录由 Tauri 解析。核心层不猜这个位置（见 storage.rs 的说明），
    // 这里是应用层，才有资格知道。
    let config_dir = app.path().app_config_dir().expect("无法确定配置目录");
    let data_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| config_dir.clone());

    Paths {
        config: config_dir.join("config.json"),
        cache: data_dir.join("cache.json"),
        lock: data_dir.join("instance.lock"),
        log: data_dir.join("quotadock.log"),
    }
}

/// 让系统的登录项状态与配置一致。
///
/// **配置里的 `start_at_login` 是意图，系统的登录项才是事实**，两者会不一致：
/// 用户可能在任务管理器里禁用了启动项，或者用别的工具清理过。启动时对齐一次，
/// 以配置为准——用户在本应用里的选择应当胜出。
///
/// 反过来做（以系统为准改写配置）会让「用户在设置里勾了但被外部工具关掉」
/// 变成静默失效，用户再打开设置看到的还是勾着的，永远查不出问题。
fn reconcile_autostart<R: Runtime>(app: &AppHandle<R>) {
    let want = app.state::<AppState>().config().start_at_login;
    let manager = app.autolaunch();
    let actual = manager.is_enabled().unwrap_or(false);
    if want == actual {
        return;
    }
    // 失败不阻止启动：开机启动是便利功能，没它应用照样能用。
    let _ = if want {
        manager.enable()
    } else {
        manager.disable()
    };
}

fn build_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let detail = MenuItem::with_id(app, "detail", "打开详情", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "立即刷新", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&detail, &refresh, &settings, &sep, &quit])?;

    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("QuotaDock")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "detail" => toggle_window(app, DETAIL_WINDOW, "QuotaDock", 420.0, 520.0),
            "settings" => toggle_window(app, SETTINGS_WINDOW, "QuotaDock 设置", 560.0, 460.0),
            "refresh" => {
                let handle = app.clone();
                // 刷新会发网络请求，不能在 UI 线程做。
                std::thread::spawn(move || {
                    let _ = handle.state::<AppState>().refresh();
                    update_tray(&handle);
                });
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// 按最新快照更新托盘图标与提示。
///
/// 图标是**动态渲染**的：Windows 通知区域只能放图标，没有文字位（§5.1.1），
/// 所以数字必须画进位图里。macOS 菜单栏支持文字，额外设置标题。
fn update_tray<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let state = app.state::<AppState>();
    let summary = summary::summarize(&state.snapshots(), state.config().primary);

    let icon = Image::new_owned(tray::render(&summary), tray::ICON_SIZE, tray::ICON_SIZE);
    let _ = tray.set_icon(Some(icon));

    // tooltip 才是 Windows 上真正的「紧凑摘要」：图标只放得下一两个字符，
    // 全貌在这里（§5.1.1）。
    let tooltip = if summary.tooltip_lines.is_empty() {
        "QuotaDock —— 尚未配置".to_owned()
    } else {
        format!("QuotaDock\n{}", summary.tooltip_lines.join("\n"))
    };
    let _ = tray.set_tooltip(Some(&tooltip));

    // 仅 macOS 生效：另外两端调用它不会有任何效果，也不会报错。
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(Some(&summary.menubar_text()));
}

/// 打开或关闭一个窗口。
///
/// 关闭走 `destroy()` 而不是 `hide()`：阶段 B.5 确立的约束（§8.3）。
fn toggle_window<R: Runtime>(app: &AppHandle<R>, label: &str, title: &str, w: f64, h: f64) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.destroy();
        return;
    }

    let url = WebviewUrl::App(format!("index.html?view={label}").into());
    let _ = WebviewWindowBuilder::new(app, label, url)
        .title(title)
        .inner_size(w, h)
        .resizable(true)
        .skip_taskbar(true)
        .build();
}

/// 后台刷新循环。
///
/// 用普通线程而不是异步运行时，与 `refresh_enabled` 的取舍一致：
/// 一个每几分钟醒一次的循环不值得引入 Tokio。
///
/// 调度决策全部交给 `quota_core::schedule`，这里只负责「到点了叫一声」。
/// 那些规则（在途保护、退避、降频、厂商下限）都在核心层有测试，
/// 不该在这里重新实现一遍。
fn spawn_refresh_loop<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        // 启动后短延迟，避免与系统登录时的其它进程竞争网络（§11）。
        std::thread::sleep(schedule::STARTUP_DELAY);

        let mut state_map: std::collections::BTreeMap<
            quota_core::ProviderId,
            schedule::RefreshState,
        > = Default::default();

        loop {
            let app_state = app.state::<AppState>();
            let config = app_state.config();
            let now = chrono::Utc::now();

            let cond = schedule::Conditions {
                online: true, // TODO(阶段 D)：接系统网络状态
                detail_visible: app.get_webview_window(DETAIL_WINDOW).is_some(),
                suspended: false,
            };

            let mut any_due = false;
            for p in config.enabled() {
                let policy = schedule::RefreshPolicy {
                    interval: config.refresh.interval(),
                    ..Default::default()
                };
                let st = state_map.entry(p.id).or_default();
                if schedule::decide(schedule::Trigger::Scheduled, &policy, st, &cond, now)
                    == schedule::Decision::Refresh
                {
                    any_due = true;
                }
            }

            if any_due {
                match app_state.refresh() {
                    Ok(snapshots) => {
                        for s in &snapshots {
                            let st = state_map.entry(s.provider_id).or_default();
                            st.last_attempt = Some(now);
                            match &s.status {
                                quota_core::SnapshotStatus::Ok => {
                                    st.last_success = Some(now);
                                    st.consecutive_failures = 0;
                                    st.last_error = None;
                                }
                                quota_core::SnapshotStatus::Failed(e) => {
                                    st.consecutive_failures += 1;
                                    st.last_error = Some(e.clone());
                                }
                                quota_core::SnapshotStatus::Stale { .. } => {}
                            }
                        }
                    }
                    Err(_) => {
                        // 构造客户端失败（例如代理地址无效）。不改各厂商的
                        // 状态——问题不在厂商侧，下一轮还会重试。
                    }
                }
                update_tray(&app);
            }

            // 醒来频率固定，是否真的刷新由 decide 决定。
            // 这样用户改了间隔或打开详情窗时，最迟一分钟内就会生效。
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

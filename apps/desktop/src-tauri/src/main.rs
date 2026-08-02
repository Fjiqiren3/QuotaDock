//! QuotaDock 桌面外壳。
//!
//! 目标平台 **Windows 与 macOS**（Linux 桌面应用已移出 1.0，见
//! PROJECT_PLAN.md §18.13；但 Linux 仍是开发平台，本程序在 WSL 上能跑）。
//!
//! # Windows 固定额度条
//!
//! Windows 启动时创建一个贴靠任务栏的无边框额度条；通知区域图标保留为
//! 设置、刷新和退出入口。详情窗与设置窗仍按需出现、关闭即销毁。
//!
//! 关窗走 `destroy()` 而不是 `hide()` —— 这条约束由阶段 B.5 的测量确立
//! （§8.3），`hide()` 会把 WebView 留在内存里。

// GUI 层不套用核心层「禁止 unwrap/expect」的纪律：这里的失败要么是启动期
// 不可恢复的（没有托盘图标就没有产品），要么是可以忽略的窗口操作。
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Windows 下不弹控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// 发布构建必须启用 `custom-protocol`，否则 Tauri 仍然按开发模式编译，
// 窗口会去连 `devUrl`（localhost:5173），用户看到的是浏览器的
// 「无法访问此页面」错误页。
//
// 这个坑在真机上花了一轮才发现，因为**托盘完全正常**——图标、tooltip、
// 菜单、刷新全都对，只有点开窗口才露馅。所以这里用编译期错误挡住，
// 而不是写进文档指望下次记得。
#[cfg(all(not(debug_assertions), dev))]
compile_error!(
    "release 构建缺少 custom-protocol 特性：这样编出来的窗口会去连 \
     localhost:5173 而不是打包好的界面。用 `cargo tauri build`，\
     或 `cargo build --release --features custom-protocol`。"
);

mod commands;
#[cfg(target_os = "windows")]
mod native_taskbar;
mod state;
#[cfg(target_os = "windows")]
mod taskbar;
mod tray;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use quota_core::{schedule, summary, LockError};
use quota_secrets::{MemoryStore, PlatformStore, SecretStore};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
};

use tauri_plugin_autostart::ManagerExt as _;

use state::{AppState, Paths};

const DETAIL_WINDOW: &str = "detail";
const SETTINGS_WINDOW: &str = "settings";
const APP_TRAY_ICON_SIZE: u32 = 32;

fn app_tray_icon() -> Image<'static> {
    Image::new(
        include_bytes!("../icons/tray-icon-32.rgba"),
        APP_TRAY_ICON_SIZE,
        APP_TRAY_ICON_SIZE,
    )
}

/// 通知区域图标当前应当画多大。
///
/// **只在主线程写，任何线程可读。** 查询显示器信息要走 tao 的事件循环，
/// 那是主线程的东西；而画图标的是后台刷新线程。用一个原子量把两者隔开，
/// 比让刷新线程去碰事件循环安全得多。
///
/// 初值取 [`tray::FALLBACK_SIZE`]：万一显示器查询失败，
/// 宁可画大了被系统缩小，也不要画小了被放大。
static ICON_SIZE: AtomicU32 = AtomicU32::new(tray::FALLBACK_SIZE);
/// 只有托盘菜单“退出”会置位。关闭详情/设置窗口只是销毁按需 WebView，
/// 不能让没有 Tauri 常驻窗口的原生任务栏版本跟着结束进程。
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);

fn should_prevent_exit(quit_requested: bool) -> bool {
    !quit_requested
}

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
            commands::set_tray_display,
            commands::set_taskbar_style,
            commands::set_merge_tooltips,
            commands::set_show_reset_countdown,
            commands::set_today_spend,
            commands::set_taskbar_on_left,
            commands::get_autostart,
            commands::set_autostart,
            commands::set_secret,
            commands::delete_secret,
            commands::export_diagnostics,
            commands::get_messages,
        ])
        .setup(|app| {
            let paths = resolve_paths(app.handle());
            let first_run = !paths.config.exists();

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
            #[cfg(target_os = "windows")]
            taskbar::create(app.handle())?;
            // 这里是主线程，可以直接问显示器。第一张图标就得是对的尺寸，
            // 否则启动瞬间会看到一张糊的。
            refresh_icon_size(app.handle());
            // 启动时先按「尚未刷新」画一次，避免托盘先显示默认图标再跳变。
            update_tray(app.handle());
            spawn_refresh_loop(app.handle().clone());
            let has_enabled_provider = app.state::<AppState>().config().enabled().next().is_some();
            if should_open_onboarding(first_run, has_enabled_provider) {
                show_settings(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("构建 Tauri 应用失败")
        .run(|_, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if should_prevent_exit(QUIT_REQUESTED.load(Ordering::Acquire)) {
                    api.prevent_exit();
                }
            }
        });
}

fn should_open_onboarding(first_run: bool, has_enabled_provider: bool) -> bool {
    first_run && !has_enabled_provider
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
        spend: data_dir.join("spend.json"),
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
    let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&detail, &refresh, &settings, &sep, &quit_item])?;

    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("QuotaDock")
        .menu(&menu)
        // §5.2：左键点击打开详情窗口，菜单留给右键。
        // 默认两个键都弹菜单，那样「点一下看一眼」就变成了「点一下再选一次」。
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            // 只认「按下再抬起」的左键。用 Up 而不是 Down，
            // 否则按住拖动图标（用户在通知区域里重排图标时常做）也会开窗。
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_detail(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            // 菜单项写的是「打开」，就只负责打开：已经开着时置前，
            // 而不是把它关掉。
            "detail" => show_detail(app),
            "settings" => show_settings(app),
            "refresh" => refresh_in_background(app),
            "quit" => quit(app),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// 重新测一次通知区域要多大的图标。**必须在主线程调用。**
///
/// 用主显示器：Windows 的通知区域只存在于主显示器的任务栏上，副屏的任务栏
/// 没有通知区域。用户在显示设置里改了哪台是主显示器时，这里会跟着变。
///
/// 拿不到显示器信息时保持原值不动——一个可能过时的尺寸也好过退回默认值。
fn refresh_icon_size<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(Some(monitor)) = app.primary_monitor() {
        ICON_SIZE.store(
            tray::size_for_scale(monitor.scale_factor()),
            Ordering::Relaxed,
        );
    }
}

/// 按最新快照更新托盘图标与提示。
///
/// 图标是**动态渲染**的：Windows 通知区域只能放图标，没有文字位（§5.1.1），
/// 所以数字必须画进位图里。macOS 菜单栏支持文字，额外设置标题。
fn update_tray<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "windows")]
    {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || taskbar::sync(&handle));
    }
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let state = app.state::<AppState>();
    let config = state.config();
    let summary = summary::summarize(&state.snapshots(), config.primary);

    // 顺带让主线程复测一次 DPI，供**下一次**更新使用。发出去就不管，
    // 不等结果：等结果就要跨线程同步，而这里可能正跑在刷新线程上。
    // 慢一个周期对「用户刚改了缩放比例」这种事完全够用。
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || refresh_icon_size(&handle));

    let size = ICON_SIZE.load(Ordering::Relaxed);
    let mode = config.appearance.tray;

    // 内容没变就什么都不做。这个循环每分钟醒一次，而绝大多数时候画面是一样的；
    // 每次都去改系统托盘只是白给 shell 添活。
    {
        let key = (summary.clone(), size, mode);
        let mut last = LAST_DRAWN.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&key) {
            return;
        }
        *last = Some(key);
    }

    if mode == quota_core::TrayDisplay::AppIcon {
        // 托盘只有 16–32px。桌面图标的 64/512 圆角缩到这里几乎等于直角，
        // 因此使用单独做过小尺寸圆角补偿的 RGBA 资源，且不引入 PNG 解码器。
        let _ = tray.set_icon(Some(app_tray_icon()));
    } else {
        let icon = Image::new_owned(tray::render(&summary, size, mode), size, size);
        let _ = tray.set_icon(Some(icon));
    }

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

/// 上一次真正画到托盘上的内容。用于跳过无变化的重画。
static LAST_DRAWN: std::sync::Mutex<Option<(summary::Summary, u32, quota_core::TrayDisplay)>> =
    std::sync::Mutex::new(None);

/// 打开窗口；已经开着就置前并聚焦。
///
/// **不做 toggle。** 这两个窗口都是 `skip_taskbar`，既不在任务栏也不在
/// Alt+Tab 里，被别的窗口盖住之后用户唯一的入口就是托盘。若这里做 toggle，
/// 「窗口在后面 → 从托盘点一下」的结果是把它关掉（连同没保存的输入），
/// 用户会觉得什么都没发生，再点一次才重新出现。
fn open_window<R: Runtime>(app: &AppHandle<R>, label: &str, title: &str, w: f64, h: f64) {
    if let Some(window) = app.get_webview_window(label) {
        // 已最小化时 set_focus 不会把它还原，先 unminimize。
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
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

/// 左键点击托盘图标：显示详情窗。
///
/// **点击不负责关闭。** 「再点一次收起」需要判断窗口是不是正在最前面，
/// 而在 Windows 上点击通知区域本身就会让前台窗口失去焦点——等消息传到这里
/// 时 `is_focused()` 已经是 false，判断不出用户到底看不看得见那个窗口。
/// 靠不住的判断会退化成「窗口在后面，点托盘却把它关了」。
///
/// 关窗留给窗口自己的关闭按钮（走 `destroy()` 而不是 `hide()`，
/// 阶段 B.5 确立的约束，见 §8.3）。§5.2 要求的也是「点击后显示详情窗口」。
pub(crate) fn show_detail<R: Runtime>(app: &AppHandle<R>) {
    open_window(app, DETAIL_WINDOW, "QuotaDock", 420.0, 520.0);
}

pub(crate) fn show_settings<R: Runtime>(app: &AppHandle<R>) {
    open_window(app, SETTINGS_WINDOW, "QuotaDock 设置", 560.0, 460.0);
}

pub(crate) fn refresh_in_background<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    std::thread::spawn(move || {
        let _ = handle.state::<AppState>().refresh();
        update_tray(&handle);
    });
}

pub(crate) fn quit<R: Runtime>(app: &AppHandle<R>) {
    QUIT_REQUESTED.store(true, Ordering::Release);
    app.exit(0);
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
        let mut state_map: std::collections::BTreeMap<
            quota_core::ProviderId,
            schedule::RefreshState,
        > = Default::default();

        // 第一轮立即执行：用户打开软件就是为了看当前额度，不能先显示几秒旧值。
        // 网络请求仍在本线程，不阻塞窗口创建和任务栏显示。
        loop {
            // 一轮里任何地方 panic 都不能让这个线程停下。
            //
            // 线程死了不会有任何征兆：没有崩溃对话框，托盘图标还在，上面那个
            // 数字还在——只是永远不动了。用户会照着一个几天前的数字做决定。
            // 这是本产品最糟的失败方式，比直接崩掉还糟。
            //
            // 捕获后继续用同一份状态是安全的：`AppState` 的锁中毒后会
            // `into_inner` 接着用（见 state.rs），不会连锁 panic。
            //
            // 注意 panic 的原始信息由默认 hook 打到 stderr，这里不记进日志——
            // panic 消息是运行时字符串，可能带上任何东西，而 §10.2 的日志
            // 只收类型化字段。
            guarded(
                || refresh_tick(&app, &mut state_map),
                || app.state::<AppState>().log_refresh_panic(),
            );

            // 醒来频率固定，是否真的刷新由 decide 决定。
            // 这样用户改了间隔或打开详情窗时，最迟一分钟内就会生效。
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

/// 跑一轮，panic 不外泄。
///
/// `AssertUnwindSafe` 在这里是站得住的：唯一跨轮共享的可变状态是
/// `AppState` 与调度表，而 `AppState` 的锁中毒后会 `into_inner` 继续用
/// （见 state.rs），不会连锁 panic。下一轮从一个仍然可用的状态重新开始。
fn guarded(tick: impl FnOnce(), on_panic: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(tick)).is_err() {
        on_panic();
    }
}

fn taskbar_refresh_policy(interval: Duration) -> schedule::RefreshPolicy {
    schedule::RefreshPolicy {
        interval,
        idle_multiplier: 1,
        ..Default::default()
    }
}

/// 一轮调度。
///
/// 拆出来只为让 [`spawn_refresh_loop`] 能整轮 `catch_unwind`。
fn refresh_tick<R: Runtime>(
    app: &AppHandle<R>,
    state_map: &mut std::collections::BTreeMap<quota_core::ProviderId, schedule::RefreshState>,
) {
    let app_state = app.state::<AppState>();
    let config = app_state.config();
    let now = chrono::Utc::now();

    let cond = schedule::Conditions {
        online: true, // TODO(1.0 后)：接系统网络状态，见 §6.3
        detail_visible: app.get_webview_window(DETAIL_WINDOW).is_some(),
        suspended: false,
    };

    let mut any_due = false;
    for p in config.enabled() {
        let policy = taskbar_refresh_policy(config.refresh.interval());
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
    }

    // **每轮都画，不只在刷新过之后画。**
    //
    // 数据过期是时间的函数（`demote_stale`），不是某次刷新的结果：数据放旧了
    // 这件事没有任何一次刷新会来通知我们。只在刷新后重画的话，
    // 「刷新停了」恰恰是那个永远不会被画出来的状态。
    //
    // 代价是每分钟渲染一张几百字节的位图，可以忽略；`update_tray` 里还会
    // 比对内容，没变就不去碰系统托盘。
    update_tray(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 让 panic 不往 stderr 打，测试输出才干净。返回时恢复原 hook。
    fn 静默panic<T>(f: impl FnOnce() -> T) -> T {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let out = f();
        std::panic::set_hook(prev);
        out
    }

    #[test]
    fn 一轮panic不会把刷新线程带走() {
        // 这是本产品最糟的失败方式：线程死了没有任何征兆，托盘图标还在、
        // 数字还在，只是永远不动了，用户会照着几天前的数字做决定。
        let mut noted = false;
        静默panic(|| guarded(|| panic!("模拟某个厂商解析崩了"), || noted = true));
        assert!(noted, "panic 必须被记下来，不能静悄悄地吞掉");

        // 关键在这一句：还能接着跑下一轮。
        let mut ran = false;
        guarded(|| ran = true, || unreachable!("这轮没 panic"));
        assert!(ran, "上一轮 panic 之后循环必须继续");
    }

    #[test]
    fn 没有panic时不会误报() {
        let mut noted = false;
        guarded(|| {}, || noted = true);
        assert!(!noted);
    }

    #[test]
    fn 常驻任务栏严格按设置的十分钟到点刷新() {
        let interval = Duration::from_secs(10 * 60);
        let policy = taskbar_refresh_policy(interval);
        let now = chrono::Utc::now();
        let conditions = schedule::Conditions {
            detail_visible: false,
            ..Default::default()
        };

        assert_eq!(policy.effective_interval(false), interval);

        let before_due = schedule::RefreshState {
            last_attempt: Some(now - chrono::Duration::seconds(599)),
            ..Default::default()
        };
        assert!(matches!(
            schedule::decide(
                schedule::Trigger::Scheduled,
                &policy,
                &before_due,
                &conditions,
                now
            ),
            schedule::Decision::Skip(schedule::SkipReason::NotDue { .. })
        ));

        let due = schedule::RefreshState {
            last_attempt: Some(now - chrono::Duration::seconds(600)),
            ..Default::default()
        };
        assert_eq!(
            schedule::decide(
                schedule::Trigger::Scheduled,
                &policy,
                &due,
                &conditions,
                now
            ),
            schedule::Decision::Refresh
        );
    }

    #[test]
    fn 托盘软件图标是独立的透明圆角资源() {
        let icon = app_tray_icon();
        assert_eq!(icon.width(), APP_TRAY_ICON_SIZE);
        assert_eq!(icon.height(), APP_TRAY_ICON_SIZE);
        assert_eq!(icon.rgba().len(), (APP_TRAY_ICON_SIZE.pow(2) * 4) as usize);
        assert_eq!(icon.rgba()[3], 0, "左上角必须透明，才能在托盘看出圆角");
        let center = ((16 * 32 + 16) * 4 + 3) as usize;
        assert_eq!(icon.rgba()[center], 255, "图标中心必须完全不透明");
    }

    #[test]
    fn 关闭最后一个设置窗口不会退出_只有显式退出才放行() {
        assert!(should_prevent_exit(false));
        assert!(!should_prevent_exit(true));
    }

    #[test]
    fn 只有首次运行且没有启用厂商时自动打开设置() {
        assert!(should_open_onboarding(true, false));
        assert!(!should_open_onboarding(false, false));
        assert!(!should_open_onboarding(true, true));
    }
}

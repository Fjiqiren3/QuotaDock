//! 阶段 B.5 的最小 Tauri 外壳。
//!
//! **这不是产品代码。** 它只回答一个问题：
//! 关闭详情窗后，WebView 是否真的被销毁（PROJECT_PLAN.md §8.3）。
//!
//! 因此刻意做到最小：
//!
//! - 前端是一张静态 `index.html`，**不引入 React**。
//!   本阶段测的是 WebView 本身的驻留成本，加一个框架只会让数字变脏，
//!   分不清是 WebView 的开销还是框架的开销。React 在阶段 C 接入。
//! - 不接 `quota-core`，不发网络请求，不读凭据。
//! - 启动时**不创建窗口**（`tauri.conf.json` 里 `windows: []`），
//!   与产品形态一致：托盘优先，主窗口按需出现。
//!
//! 测量方法见 `tools/memcheck/measure.sh`。

// 本 crate 是一次性验证工具，不套用核心层「禁止 unwrap/expect」的纪律：
// 它不解析外部数据，也没有需要冒泡给用户的错误。
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Windows 下不弹控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
};

const DETAIL_WINDOW: &str = "detail";

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let toggle = MenuItem::with_id(app, "toggle", "打开 / 关闭详情窗", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle, &quit])?;

            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("QuotaDock（阶段 B.5 测量外壳）")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "toggle" => toggle_detail(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            spawn_stdin_control(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("构建 Tauri 应用失败")
        .run(|_app, event| {
            // 关掉最后一个窗口不应退出应用——托盘工具的常驻形态。
            // 没有这一条，关闭详情窗会直接结束进程，测量阶段 3 就无从谈起。
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
}

/// 从 stdin 接受控制指令，让测量脚本能无人值守地驱动开关窗。
///
/// 为什么需要它：`measure.sh` 要在三个时点采样，中间必须真的打开和关闭窗口。
/// 靠人点托盘就无法自动化，而测量本身要求时序可控、可重复。
///
/// 用 stdin 而不是信号或 IPC，是因为它零依赖且跨平台；
/// 读到的每一行 `toggle` 触发一次开关。
///
/// 窗口操作必须回到主线程执行——部分平台不允许在其它线程创建窗口。
fn spawn_stdin_control<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        for line in stdin.lock().lines().map_while(Result::ok) {
            match line.trim() {
                "toggle" => {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || toggle_detail(&handle));
                }
                "quit" => {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || handle.exit(0));
                    break;
                }
                _ => {}
            }
        }
    });
}

/// 打开或关闭详情窗。
///
/// **关闭走 `destroy()` 而不是 `hide()`。** 这是本外壳存在的全部意义：
/// `hide()` 会把 WebView 留在内存里，空闲驻留仍是打开状态的量级；
/// `destroy()` 才真正释放。§8.3 的第 1 条约束要求后者，
/// 而这里正是验证它是否可行的地方。
fn toggle_detail<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(DETAIL_WINDOW) {
        let _ = window.destroy();
        return;
    }

    let _ = WebviewWindowBuilder::new(app, DETAIL_WINDOW, WebviewUrl::App("index.html".into()))
        .title("QuotaDock")
        .inner_size(420.0, 520.0)
        .resizable(true)
        // 产品形态里详情窗不占任务栏（§4.1）。
        .skip_taskbar(true)
        .build();
}

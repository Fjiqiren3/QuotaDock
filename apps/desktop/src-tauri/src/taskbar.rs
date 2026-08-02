//! Windows 固定任务栏额度条。
//!
//! 这不是通知区域图标：Windows 会自动折叠通知图标，应用无法可靠阻止。
//! 因此使用一个不激活、无边框、置顶的小窗口，放在通知区域左侧。

use quota_core::{Config, ProviderId, TaskbarStyle};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
            IsZoomed, SetWindowLongPtrW, SetWindowPos, GWLP_HWNDPARENT, GWL_EXSTYLE, HWND_TOPMOST,
            SWP_NOACTIVATE, SWP_SHOWWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        },
    },
};

use crate::state::AppState;

pub const WINDOW_LABEL: &str = "taskbar";
const HEIGHT: f64 = 40.0;
const GAP: i32 = 6;
const HORIZONTAL_PADDING: f64 = 10.0;
const SEPARATOR_GAP: f64 = 7.0;
const QUOTA_COLUMN_WIDTH: f64 = 134.0;
const BALANCE_COLUMN_WIDTH: f64 = 86.0;
const BALANCE_VALUES_OFFSET: f64 = 31.0;
const BALANCE_RIGHT_PADDING: f64 = 9.0;
const RING_BALANCE_VALUES_OFFSET: f64 = 30.0;
const RING_BALANCE_RIGHT_PADDING: f64 = 7.0;
const RING_QUOTA_COLUMN_WIDTH: f64 = 115.0;
const RING_BALANCE_COLUMN_WIDTH: f64 = 104.0;
const BAR_QUOTA_RIGHT_PADDING: f64 = 9.0;
const RING_QUOTA_RIGHT_PADDING: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RendererMode {
    Native,
    WebView,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProviderContentWidths {
    pub kimi: f64,
    pub deepseek: f64,
    pub zhipu: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProviderRegion {
    pub provider: ProviderId,
    pub left: f64,
    pub right: f64,
}

impl ProviderContentWidths {
    pub(crate) fn get(self, provider: ProviderId) -> f64 {
        match provider {
            ProviderId::KimiCode => self.kimi,
            ProviderId::DeepSeek => self.deepseek,
            ProviderId::Zhipu => self.zhipu,
        }
    }
}

pub(crate) fn fallback_content_widths(style: TaskbarStyle) -> ProviderContentWidths {
    match style {
        TaskbarStyle::Bars => ProviderContentWidths {
            kimi: QUOTA_COLUMN_WIDTH - BALANCE_VALUES_OFFSET - BAR_QUOTA_RIGHT_PADDING,
            deepseek: BALANCE_COLUMN_WIDTH - BALANCE_VALUES_OFFSET - BALANCE_RIGHT_PADDING,
            zhipu: QUOTA_COLUMN_WIDTH - BALANCE_VALUES_OFFSET - BAR_QUOTA_RIGHT_PADDING,
        },
        TaskbarStyle::Rings => ProviderContentWidths {
            kimi: RING_QUOTA_COLUMN_WIDTH - 43.0 - RING_QUOTA_RIGHT_PADDING,
            deepseek: RING_BALANCE_COLUMN_WIDTH
                - RING_BALANCE_VALUES_OFFSET
                - RING_BALANCE_RIGHT_PADDING,
            zhipu: RING_QUOTA_COLUMN_WIDTH - 43.0 - RING_QUOTA_RIGHT_PADDING,
        },
    }
}

fn renderer_mode(value: Option<&str>) -> RendererMode {
    if value.is_some_and(|value| value.eq_ignore_ascii_case("webview")) {
        RendererMode::WebView
    } else {
        RendererMode::Native
    }
}

pub fn create<R: Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    if renderer_mode(std::env::var("QUOTADOCK_TASKBAR_RENDERER").ok().as_deref())
        == RendererMode::Native
    {
        crate::native_taskbar::create(app)?;
        spawn_z_order_guard(app.clone());
        return Ok(());
    }
    create_webview(app)
}

fn create_webview<R: Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    let config = app.state::<AppState>().config();
    let width = width_for(&config);
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0);
    let initial_position = unsafe {
        taskbar_position(
            (width * scale) as i32,
            (HEIGHT * scale) as i32,
            config.appearance.taskbar_on_left,
        )
    };

    let mut builder = WebviewWindowBuilder::new(
        app,
        WINDOW_LABEL,
        WebviewUrl::App("index.html?view=taskbar".into()),
    )
    .title("QuotaDock Status")
    .inner_size(width, HEIGHT)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .decorations(false)
    // 先隐藏创建，等 apply_layout 建立 taskbar owner 后再由
    // SWP_SHOWWINDOW 一次性显示，避免启动瞬间被 Explorer 压住。
    .visible(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .focusable(false)
    .shadow(false)
    .transparent(true)
    // 构造完成时 Tauri 还会应用一次初始位置；过早调用 SetWindowPos 会被
    // 覆盖回系统默认的 (104, 104)。页面加载完成后再定位，位置才会稳定。
    .on_page_load(|window, _| sync(window.app_handle()));

    // 初始位置必须同时交给 Tauri；否则 WebView 初始化会把 Win32 设置过的
    // 坐标覆盖成系统级联窗口位置。position() 再负责加载后的精确校准。
    if let Some((_, x, y)) = initial_position {
        builder = builder.position(x as f64 / scale, y as f64 / scale);
    }
    let window = builder.build()?;
    // 拥有关系必须在原生窗口创建后立即建立；只依赖 page-load 回调时，
    // WebView2 命中缓存可能不会在验收窗口内及时触发回调。
    apply_layout(&window, width, config.appearance.taskbar_on_left);
    spawn_z_order_guard(app.clone());
    Ok(())
}

/// 厂商勾选变化后同步窗口宽度，并重新贴到通知区域左侧。
pub fn sync<R: Runtime>(app: &tauri::AppHandle<R>) {
    if crate::native_taskbar::is_created() {
        crate::native_taskbar::sync(app);
        return;
    }
    sync_webview(app);
}

fn sync_webview<R: Runtime>(app: &tauri::AppHandle<R>) {
    let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
        return;
    };
    let config = app.state::<AppState>().config();
    apply_layout(
        &window,
        width_for(&config),
        config.appearance.taskbar_on_left,
    );
}

fn width_for(config: &Config) -> f64 {
    width_for_content(config, None)
}

fn width_for_content(config: &Config, content_widths: Option<ProviderContentWidths>) -> f64 {
    let rings = config.appearance.taskbar_style == TaskbarStyle::Rings;
    let enabled_count = config.enabled().count();
    let columns: f64 = config
        .enabled()
        .map(|provider| match provider.id {
            provider if content_widths.is_some() => dynamic_column_width(
                config.appearance.taskbar_style,
                provider,
                content_widths
                    .map(|widths| widths.get(provider))
                    .unwrap_or_default(),
            ),
            ProviderId::DeepSeek if rings => RING_BALANCE_COLUMN_WIDTH,
            ProviderId::DeepSeek => BALANCE_COLUMN_WIDTH,
            ProviderId::KimiCode | ProviderId::Zhipu if rings => RING_QUOTA_COLUMN_WIDTH,
            ProviderId::KimiCode | ProviderId::Zhipu => QUOTA_COLUMN_WIDTH,
        })
        .sum();
    // 没启用厂商时仍留一条能看懂的设置提示。
    if columns == 0.0 {
        250.0
    } else {
        columns + HORIZONTAL_PADDING + enabled_count.saturating_sub(1) as f64 * SEPARATOR_GAP
    }
}

pub(crate) fn provider_regions(
    config: &Config,
    content_widths: ProviderContentWidths,
) -> Vec<ProviderRegion> {
    let enabled: Vec<_> = config.enabled().collect();
    let total_width = width_for_content(config, Some(content_widths));
    let mut x = HORIZONTAL_PADDING * 0.5;
    let mut previous_right = 0.0;
    let last = enabled.len().saturating_sub(1);

    enabled
        .into_iter()
        .enumerate()
        .map(|(index, provider)| {
            let left = previous_right;
            if index > 0 {
                x += SEPARATOR_GAP;
            }
            x += dynamic_column_width(
                config.appearance.taskbar_style,
                provider.id,
                content_widths.get(provider.id),
            );
            let right = if index == last { total_width } else { x };
            previous_right = right;
            ProviderRegion {
                provider: provider.id,
                left,
                right,
            }
        })
        .collect()
}

pub(crate) fn separator_gap() -> f32 {
    SEPARATOR_GAP as f32
}

pub(crate) fn column_width(style: TaskbarStyle, provider: ProviderId) -> f64 {
    match (style, provider) {
        (TaskbarStyle::Rings, ProviderId::DeepSeek) => RING_BALANCE_COLUMN_WIDTH,
        (TaskbarStyle::Rings, ProviderId::KimiCode | ProviderId::Zhipu) => RING_QUOTA_COLUMN_WIDTH,
        (TaskbarStyle::Bars, ProviderId::DeepSeek) => BALANCE_COLUMN_WIDTH,
        (TaskbarStyle::Bars, ProviderId::KimiCode | ProviderId::Zhipu) => QUOTA_COLUMN_WIDTH,
    }
}

pub(crate) fn bars_balance_column_width(text_width: f64) -> f64 {
    BALANCE_VALUES_OFFSET + text_width + BALANCE_RIGHT_PADDING
}

pub(crate) fn rings_balance_column_width(text_width: f64) -> f64 {
    RING_BALANCE_VALUES_OFFSET + text_width + RING_BALANCE_RIGHT_PADDING
}

pub(crate) fn values_offset(style: TaskbarStyle, provider: ProviderId) -> f64 {
    match (style, provider) {
        (TaskbarStyle::Rings, ProviderId::DeepSeek) => RING_BALANCE_VALUES_OFFSET,
        (TaskbarStyle::Rings, ProviderId::KimiCode | ProviderId::Zhipu) => 43.0,
        (TaskbarStyle::Bars, _) => BALANCE_VALUES_OFFSET,
    }
}

fn balance_column_width(style: TaskbarStyle, text_width: f64) -> f64 {
    match style {
        TaskbarStyle::Bars => bars_balance_column_width(text_width),
        TaskbarStyle::Rings => rings_balance_column_width(text_width),
    }
}

fn quota_column_width(style: TaskbarStyle, content_width: f64) -> f64 {
    values_offset(style, ProviderId::KimiCode)
        + content_width
        + match style {
            TaskbarStyle::Bars => BAR_QUOTA_RIGHT_PADDING,
            TaskbarStyle::Rings => RING_QUOTA_RIGHT_PADDING,
        }
}

fn dynamic_column_width(style: TaskbarStyle, provider: ProviderId, content_width: f64) -> f64 {
    if provider == ProviderId::DeepSeek {
        balance_column_width(style, content_width)
    } else {
        quota_column_width(style, content_width)
    }
}

pub(crate) fn column_width_with_content(
    style: TaskbarStyle,
    provider: ProviderId,
    content_width: f64,
) -> f64 {
    dynamic_column_width(style, provider, content_width)
}

pub(crate) fn physical_width<R: Runtime>(
    app: &AppHandle<R>,
    config: &Config,
    content_widths: Option<ProviderContentWidths>,
) -> i32 {
    // 向上取整：向下截断会让窗口比内容窄不到 1px，高分屏下表现为
    // 最右/最左一列像素被裁（图标边缘被裁掉一点就是这么来的）。
    (width_for_content(config, content_widths) * taskbar_scale(app)).ceil() as i32
}

pub(crate) fn physical_height<R: Runtime>(app: &AppHandle<R>) -> i32 {
    (HEIGHT * taskbar_scale(app)) as i32
}

pub(crate) fn dpi_scale<R: Runtime>(app: &AppHandle<R>) -> f64 {
    app.primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0)
}

fn layout_scale(dpi_scale: f64, taskbar_thickness: Option<i32>) -> f64 {
    taskbar_thickness
        .filter(|thickness| *thickness > 0)
        .map(|thickness| f64::from(thickness) / HEIGHT)
        .unwrap_or(dpi_scale)
        .clamp(0.75, 4.0)
}

fn taskbar_scale<R: Runtime>(app: &AppHandle<R>) -> f64 {
    layout_scale(dpi_scale(app), unsafe { taskbar_thickness() })
}

unsafe fn taskbar_thickness() -> Option<i32> {
    let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
    let mut rect = RECT::default();
    GetWindowRect(taskbar, &mut rect).ok()?;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    Some(if width >= height { height } else { width })
}

fn apply_layout<R: Runtime>(window: &tauri::WebviewWindow<R>, width: f64, on_left: bool) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let dpi_scale = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0);
    let scale = layout_scale(dpi_scale, unsafe { taskbar_thickness() });
    let physical_width = (width * scale) as i32;
    let physical_height = (HEIGHT * scale) as i32;

    // SAFETY: HWND comes from the live Tauri window. Shell handles are checked by
    // windows-rs and every call is allowed to fail without compromising startup.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize,
        );

        if let Some((taskbar, x, y)) = taskbar_position(physical_width, physical_height, on_left) {
            // Owned top-level windows stay above their owner. This is the key
            // difference from merely using HWND_TOPMOST: clicking Explorer's
            // taskbar may reorder two unrelated topmost windows.
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, taskbar.0 as isize);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                physical_width,
                physical_height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

/// 切换到 Codex 等前台应用时，Explorer 偶尔会把任务栏附近的外部顶层窗口
/// 排到任务栏后面。窗口仍是 visible，点击任务栏后才随 owner 一起回来。
///
/// 这里只观察前台句柄变化，不持续调用 `SetWindowPos`。真全屏窗口覆盖整个
/// 任务栏时也不恢复，避免把额度条压到游戏或视频上。
fn spawn_z_order_guard<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let mut last_foreground = unsafe { hwnd_value(GetForegroundWindow()) };
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let foreground = unsafe { GetForegroundWindow() };
            let current_foreground = hwnd_value(foreground);
            let covers_taskbar = unsafe { foreground_covers_taskbar(foreground) };

            if should_reassert_for_foreground_change(
                last_foreground,
                current_foreground,
                covers_taskbar,
            ) {
                // 给新前台窗口一点时间完成自己的 Z 顺序调整，再把额度条恢复到
                // 任务栏上方；SWP_NOACTIVATE 保证不会抢回键盘焦点。
                std::thread::sleep(Duration::from_millis(80));
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || sync(&handle));
            }
            last_foreground = current_foreground;
        }
    });
}

fn should_reassert_for_foreground_change(
    last_foreground: isize,
    current_foreground: isize,
    foreground_covers_taskbar: bool,
) -> bool {
    current_foreground != 0 && current_foreground != last_foreground && !foreground_covers_taskbar
}

fn hwnd_value(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn should_treat_as_fullscreen(covers_taskbar: bool, maximized: bool) -> bool {
    covers_taskbar && !maximized
}

unsafe fn foreground_covers_taskbar(foreground: HWND) -> bool {
    if hwnd_value(foreground) == 0 {
        return false;
    }
    let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), None) else {
        return false;
    };
    let mut foreground_rect = RECT::default();
    let mut taskbar_rect = RECT::default();
    if GetWindowRect(foreground, &mut foreground_rect).is_err()
        || GetWindowRect(taskbar, &mut taskbar_rect).is_err()
    {
        return false;
    }
    let covers_taskbar = foreground_rect.left <= taskbar_rect.left
        && foreground_rect.top <= taskbar_rect.top
        && foreground_rect.right >= taskbar_rect.right
        && foreground_rect.bottom >= taskbar_rect.bottom;
    should_treat_as_fullscreen(covers_taskbar, IsZoomed(foreground).as_bool())
}

/// 贴靠左侧时的左缘间距（像素，未乘 DPI 缩放前的任务栏坐标系）。
///
/// 取自 TrafficMonitor 在 Windows 11 上的默认左侧间距：任务栏左端有
/// 开始按钮与小组件区域，贴得太靠左会被盖住，160 是它实测避开后的值。
const LEFT_MARGIN: i32 = 160;

/// 横向任务栏时窗口左缘的 x 坐标。抽成纯函数便于测试（§4.5）。
///
/// `on_left` 开启时贴任务栏左侧（参考 TrafficMonitor 的左侧模式），
/// 否则保持原有行为：停靠在托盘区左缘。
fn horizontal_left(taskbar_left: i32, right_edge: i32, width: i32, on_left: bool) -> i32 {
    if on_left {
        taskbar_left + LEFT_MARGIN
    } else {
        (right_edge - width - GAP).max(taskbar_left)
    }
}

pub(crate) unsafe fn taskbar_position(
    width: i32,
    height: i32,
    on_left: bool,
) -> Option<(HWND, i32, i32)> {
    let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
    let mut taskbar_rect = RECT::default();
    GetWindowRect(taskbar, &mut taskbar_rect).ok()?;

    let tray = FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), None).ok();
    let mut tray_rect = RECT::default();
    let has_tray = tray
        .and_then(|handle| GetWindowRect(handle, &mut tray_rect).ok())
        .is_some();

    let taskbar_width = taskbar_rect.right - taskbar_rect.left;
    let taskbar_height = taskbar_rect.bottom - taskbar_rect.top;
    if taskbar_width >= taskbar_height {
        let right_edge = if has_tray {
            tray_rect.left
        } else {
            taskbar_rect.right
        };
        // 纵向居中逻辑不受「显示在左侧」开关影响；开关只作用于横向任务栏。
        Some((
            taskbar,
            horizontal_left(taskbar_rect.left, right_edge, width, on_left),
            taskbar_rect.top + (taskbar_height - height).max(0) / 2,
        ))
    } else {
        let bottom_edge = if has_tray {
            tray_rect.top
        } else {
            taskbar_rect.bottom
        };
        Some((
            taskbar,
            taskbar_rect.left + (taskbar_width - width).max(0) / 2,
            (bottom_edge - height - GAP).max(taskbar_rect.top),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 默认使用原生任务栏渲染器并允许显式回退_webview() {
        assert_eq!(renderer_mode(None), RendererMode::Native);
        assert_eq!(
            renderer_mode(Some("webview")),
            RendererMode::WebView,
            "保留旧实现作为验收失败时的应急回退"
        );
    }

    #[test]
    fn 前台窗口切换后恢复任务栏额度条层级() {
        assert!(should_reassert_for_foreground_change(10, 20, false));
    }

    #[test]
    fn 前台窗口没有变化时不重复调整层级() {
        assert!(!should_reassert_for_foreground_change(20, 20, false));
    }

    #[test]
    fn 真全屏窗口覆盖任务栏时不把额度条压到它上面() {
        assert!(!should_reassert_for_foreground_change(10, 20, true));
    }

    #[test]
    fn 最大化窗口即使矩形覆盖任务栏也不按真全屏处理() {
        assert!(!should_treat_as_fullscreen(true, true));
        assert!(should_treat_as_fullscreen(true, false));
    }

    #[test]
    fn 高分屏布局优先适配任务栏真实厚度() {
        assert_eq!(layout_scale(1.5, Some(72)), 1.8);
        assert_eq!(layout_scale(1.5, None), 1.5);
    }

    #[test]
    fn 三家厂商的环形布局比血条布局更紧凑() {
        let mut config = Config::default();
        for provider in &mut config.providers {
            provider.enabled = true;
        }

        config.appearance.taskbar_style = TaskbarStyle::Bars;
        let bars_width = width_for(&config);
        config.appearance.taskbar_style = TaskbarStyle::Rings;
        let rings_width = width_for(&config);

        assert!(rings_width < bars_width);
        assert!(rings_width <= 360.0);
    }

    #[test]
    fn bars_balance_column_does_not_leave_excessive_trailing_space() {
        assert!(BALANCE_COLUMN_WIDTH <= 88.0);
        assert_eq!(
            column_width(TaskbarStyle::Bars, ProviderId::DeepSeek),
            BALANCE_COLUMN_WIDTH
        );
        assert_eq!(
            column_width(TaskbarStyle::Rings, ProviderId::DeepSeek),
            RING_BALANCE_COLUMN_WIDTH
        );
    }

    #[test]
    fn 血条余额列按文字宽度增长且左右留白对称() {
        let short = bars_balance_column_width(40.0);
        let long = bars_balance_column_width(64.0);

        assert!(long > short);
        assert_eq!(short - BALANCE_VALUES_OFFSET - 40.0, BALANCE_RIGHT_PADDING);
        assert_eq!(long - BALANCE_VALUES_OFFSET - 64.0, BALANCE_RIGHT_PADDING);
    }

    #[test]
    fn 圈模式余额列也按文字宽度增长且左右留白对称() {
        let short = rings_balance_column_width(40.0);
        let long = rings_balance_column_width(64.0);

        assert!(long > short);
        assert_eq!(
            short - RING_BALANCE_VALUES_OFFSET - 40.0,
            RING_BALANCE_RIGHT_PADDING
        );
        assert_eq!(
            long - RING_BALANCE_VALUES_OFFSET - 64.0,
            RING_BALANCE_RIGHT_PADDING
        );
    }

    #[test]
    fn 圈模式_deepseek_图标到余额的间距与血条模式一致() {
        let bars_icon_right = 24.0;
        let rings_icon_right = 23.0;

        assert_eq!(
            BALANCE_VALUES_OFFSET - bars_icon_right,
            RING_BALANCE_VALUES_OFFSET - rings_icon_right
        );
    }

    #[test]
    fn kimi与智谱两种模式都按内容宽度增长且左右留白对称() {
        for (style, values_offset, right_padding) in [
            (
                TaskbarStyle::Bars,
                BALANCE_VALUES_OFFSET,
                BAR_QUOTA_RIGHT_PADDING,
            ),
            (TaskbarStyle::Rings, 43.0, RING_QUOTA_RIGHT_PADDING),
        ] {
            let short = quota_column_width(style, 60.0);
            let long = quota_column_width(style, 86.0);

            assert!(long > short, "{style:?} 应随内容增长");
            assert_eq!(short - values_offset - 60.0, right_padding);
            assert_eq!(long - values_offset - 86.0, right_padding);
        }
    }

    #[test]
    fn 多厂商总宽度包含每条分割线后的间距() {
        let mut config = Config::default();
        for provider in &mut config.providers {
            provider.enabled = true;
        }
        let widths = ProviderContentWidths {
            kimi: 80.0,
            deepseek: 40.0,
            zhipu: 70.0,
        };
        let columns: f64 = config
            .enabled()
            .map(|provider| {
                dynamic_column_width(
                    config.appearance.taskbar_style,
                    provider.id,
                    widths.get(provider.id),
                )
            })
            .sum();

        assert_eq!(
            width_for_content(&config, Some(widths)),
            columns + HORIZONTAL_PADDING + 2.0 * SEPARATOR_GAP
        );
    }

    #[test]
    fn 左侧开关只改变横向任务栏的停靠位置() {
        // 关闭时保持原行为：停靠托盘区左缘，且不得越过任务栏左缘。
        assert_eq!(horizontal_left(0, 1900, 300, false), 1900 - 300 - GAP);
        assert_eq!(horizontal_left(0, 100, 300, false), 0, "空间不足时夹到左缘");
        // 开启时贴任务栏左侧，留出避开开始按钮/小组件区域的间距。
        assert_eq!(horizontal_left(0, 1900, 300, true), LEFT_MARGIN);
        assert_eq!(
            horizontal_left(48, 1968, 300, true),
            48 + LEFT_MARGIN,
            "跟随任务栏实际左缘（多显示器时可能不是 0）"
        );
    }

    #[test]
    fn 每个厂商拥有互不重叠的独立悬浮区域() {        let mut config = Config::default();
        for provider in &mut config.providers {
            provider.enabled = true;
        }
        let regions = provider_regions(
            &config,
            ProviderContentWidths {
                kimi: 80.0,
                deepseek: 40.0,
                zhipu: 70.0,
            },
        );

        assert_eq!(regions.len(), 3);
        assert_eq!(regions[0].provider, ProviderId::KimiCode);
        assert_eq!(regions[1].provider, ProviderId::DeepSeek);
        assert_eq!(regions[2].provider, ProviderId::Zhipu);
        assert!(regions.windows(2).all(|pair| pair[0].right <= pair[1].left));
        assert!(regions.iter().all(|region| region.right > region.left));
    }
}

//! Windows 原生任务栏额度条。
//!
//! 使用 Direct2D / DirectWrite 画进 32 位 DIB，再通过 layered window
//! 贴到任务栏。常驻路径不创建 WebView2；详情与设置窗口仍由 Tauri 按需创建。

use std::{
    ffi::c_void,
    mem::size_of,
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc::{self, Sender},
        LazyLock, Mutex, OnceLock,
    },
};

use quota_core::{
    BalanceKind, Config, Currency, Decimal, ProviderId, ProviderSnapshot, TaskbarStyle,
};
use tauri::{AppHandle, Manager, Runtime};
use windows::{
    core::{w, Result as WinResult},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
                    D2D_SIZE_U,
                },
                D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_ELLIPSE,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
                D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
            },
            DirectWrite::{
                DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
                DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
                AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
                DIB_RGB_COLORS, HGDIOBJ,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{
                TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_DELTOOLW, TTM_SETMAXTIPWIDTH,
                TTS_ALWAYSTIP, TTTOOLINFOW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                GetCursorPos, GetWindowRect, RegisterClassExW, SendMessageW, SetForegroundWindow,
                SetWindowLongPtrW, SetWindowPos, TrackPopupMenu, UpdateLayeredWindow,
                GWLP_HWNDPARENT, HWND_TOPMOST, MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE,
                SWP_SHOWWINDOW, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, ULW_ALPHA,
                WINDOW_EX_STYLE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONUP, WM_RBUTTONUP,
                WM_SETTINGCHANGE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};
use windows_numerics::Vector2;

use crate::{state::AppState, taskbar};

static HWND_VALUE: AtomicIsize = AtomicIsize::new(0);
static TOOLTIP_VALUE: AtomicIsize = AtomicIsize::new(0);
static HAS_ENABLED_PROVIDER: AtomicBool = AtomicBool::new(false);
static ACTION_SENDER: OnceLock<Sender<TaskbarAction>> = OnceLock::new();
static TOOLTIP_TEXTS: LazyLock<Mutex<[Vec<u16>; 3]>> =
    LazyLock::new(|| Mutex::new(Default::default()));
const CLASS_NAME: windows::core::PCWSTR = w!("QuotaDock.NativeTaskbar");
const TITLE: windows::core::PCWSTR = w!("QuotaDock Status");
const HIT_TEST_ALPHA: f32 = 1.0 / 255.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskbarAction {
    OpenDetail,
    OpenSettings,
    Refresh,
    Quit,
    Sync,
    ShowMenu,
}

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let (sender, receiver) = mpsc::channel();
    let _ = ACTION_SENDER.set(sender);
    let handle = app.clone();
    std::thread::spawn(move || {
        while let Ok(action) = receiver.recv() {
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || match action {
                TaskbarAction::OpenDetail => crate::show_detail(&app),
                TaskbarAction::OpenSettings => crate::show_settings(&app),
                TaskbarAction::Refresh => crate::refresh_in_background(&app),
                TaskbarAction::Quit => crate::quit(&app),
                TaskbarAction::Sync => crate::taskbar::sync(&app),
                TaskbarAction::ShowMenu => {}
            });
        }
    });
    let state = app.state::<AppState>();
    let config = state.config();
    HAS_ENABLED_PROVIDER.store(config.enabled().next().is_some(), Ordering::Release);
    let snapshots = state.snapshots();
    let today_spend = gated_today_spend(&state, &config);
    // 实测宽度必须用与绘制相同的字号：布局缩放来自任务栏厚度，
    // 而字号来自显示器 DPI，两者在高 DPI 下并不相等；用 12px 量、18px 画，
    // 百分比就会超出实测列宽被换行裁掉。
    let font_size = font_size_for_dpi(taskbar::dpi_scale(app) as f32);
    let content_widths = provider_content_widths(&config, &snapshots, today_spend, font_size)
        .unwrap_or_else(|_| taskbar::fallback_content_widths(config.appearance.taskbar_style));
    let width = taskbar::physical_width(app, &config, Some(content_widths));
    let height = taskbar::physical_height(app);
    let Some((owner, x, y)) = (unsafe {
        taskbar::taskbar_position(width, height, config.appearance.taskbar_on_left)
    }) else {
        return Ok(());
    };

    unsafe {
        let module = GetModuleHandleW(None).map_err(native_error)?;
        let instance = HINSTANCE(module.0);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0),
            CLASS_NAME,
            TITLE,
            WS_POPUP,
            x,
            y,
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .map_err(native_error)?;
        HWND_VALUE.store(hwnd.0 as isize, Ordering::Release);
        create_tooltip(hwnd).map_err(native_error)?;
    }
    sync(app);
    Ok(())
}

fn native_error(error: windows::core::Error) -> tauri::Error {
    std::io::Error::other(error.to_string()).into()
}

pub fn sync<R: Runtime>(app: &AppHandle<R>) {
    let value = HWND_VALUE.load(Ordering::Acquire);
    if value == 0 {
        return;
    }
    let hwnd = HWND(value as *mut c_void);
    let state = app.state::<AppState>();
    let config = state.config();
    HAS_ENABLED_PROVIDER.store(config.enabled().next().is_some(), Ordering::Release);
    let snapshots = state.snapshots();
    let today_spend = gated_today_spend(&state, &config);
    // 与 create 同理：测量字号必须与 draw 实际使用的字号一致。
    let font_size = font_size_for_dpi(taskbar::dpi_scale(app) as f32);
    let content_widths = provider_content_widths(&config, &snapshots, today_spend, font_size)
        .unwrap_or_else(|_| taskbar::fallback_content_widths(config.appearance.taskbar_style));
    let width = taskbar::physical_width(app, &config, Some(content_widths));
    let height = taskbar::physical_height(app);
    let Some((owner, x, y)) = (unsafe {
        taskbar::taskbar_position(width, height, config.appearance.taskbar_on_left)
    }) else {
        return;
    };
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner.0 as isize);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = render(
            hwnd,
            width,
            height,
            &config,
            &snapshots,
            Some(content_widths),
            POINT { x, y },
            taskbar::dpi_scale(app) as f32,
            today_spend,
        );
        update_provider_tooltips(hwnd, height, &config, &snapshots, content_widths, today_spend);
    }
}

/// 今日消耗只在配置开启时下发；未开启时一律 `None`，渲染层无从误显示。
fn gated_today_spend(state: &AppState, config: &Config) -> Option<Decimal> {
    if config.appearance.today_spend {
        state.today_spend()
    } else {
        None
    }
}

unsafe fn create_tooltip(hwnd: HWND) -> WinResult<()> {
    let tooltip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            w!(""),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(WS_POPUP.0 | TTS_ALWAYSTIP),
            0,
            0,
            0,
            0,
            Some(hwnd),
            None,
            None,
            None,
        )?
    };
    TOOLTIP_VALUE.store(tooltip.0 as isize, Ordering::Release);
    unsafe {
        SendMessageW(
            tooltip,
            TTM_SETMAXTIPWIDTH,
            Some(WPARAM(0)),
            Some(LPARAM(420)),
        );
    }
    Ok(())
}

unsafe fn update_provider_tooltips(
    hwnd: HWND,
    height: i32,
    config: &Config,
    snapshots: &[ProviderSnapshot],
    content_widths: taskbar::ProviderContentWidths,
    today_spend: Option<Decimal>,
) {
    let tooltip_value = TOOLTIP_VALUE.load(Ordering::Acquire);
    if tooltip_value == 0 {
        return;
    }
    let tooltip = HWND(tooltip_value as *mut c_void);
    let mut texts = TOOLTIP_TEXTS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for provider in [
        ProviderId::KimiCode,
        ProviderId::DeepSeek,
        ProviderId::Zhipu,
    ] {
        let (_, id) = tooltip_slot(provider);
        let mut info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd,
            uId: id,
            ..Default::default()
        };
        SendMessageW(
            tooltip,
            TTM_DELTOOLW,
            Some(WPARAM(0)),
            Some(LPARAM((&mut info as *mut TTTOOLINFOW) as isize)),
        );
    }

    let scale = height as f64 / 40.0;
    for region in taskbar::provider_regions(config, content_widths) {
        let (slot, id) = tooltip_slot(region.provider);
        texts[slot] = tooltip_text_for_region(config, snapshots, region.provider, today_spend)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd,
            uId: id,
            rect: RECT {
                left: (region.left * scale).floor() as i32,
                top: 0,
                right: (region.right * scale).ceil() as i32,
                bottom: height,
            },
            lpszText: windows::core::PWSTR(texts[slot].as_mut_ptr()),
            ..Default::default()
        };
        SendMessageW(
            tooltip,
            TTM_ADDTOOLW,
            Some(WPARAM(0)),
            Some(LPARAM((&mut info as *mut TTTOOLINFOW) as isize)),
        );
    }
}

fn tooltip_slot(provider: ProviderId) -> (usize, usize) {
    match provider {
        ProviderId::KimiCode => (0, 1),
        ProviderId::DeepSeek => (1, 2),
        ProviderId::Zhipu => (2, 3),
    }
}

fn provider_tooltip_text(
    provider: ProviderId,
    snapshot: Option<&ProviderSnapshot>,
    today_spend: Option<Decimal>,
) -> String {
    let name = match provider {
        ProviderId::KimiCode => "Kimi",
        ProviderId::DeepSeek => "DeepSeek",
        ProviderId::Zhipu => "智谱",
    };
    let Some(snapshot) = snapshot else {
        return format!("{name}：尚无额度数据");
    };
    if provider == ProviderId::DeepSeek {
        let mut text = format!("{name}：余额 {}", balance_text(Some(snapshot), None));
        // 今日消耗是本地累计的估计值，追加一行而不是混进余额文本里。
        if let Some(spend) = today_spend {
            let symbol = snapshot
                .balances
                .first()
                .map(|b| currency_symbol(b.currency))
                .unwrap_or("");
            text.push_str(&format!("\r\n今日消耗：{symbol}{}", spend.normalize()));
        }
        return text;
    }
    let mut lines = vec![name.to_owned()];
    for (seconds, label) in [(18_000, "5h"), (604_800, "7d")] {
        let quota = snapshot
            .quotas
            .iter()
            .find(|quota| quota.window.confirmed && quota.window.duration.as_secs() == seconds);
        let value = quota
            .and_then(|quota| quota.derive_percent())
            .map(|value| format!("已用 {}%", value.round() as i32))
            .unwrap_or_else(|| "不可得".to_owned());
        let reset = quota
            .and_then(|quota| quota.reset_at)
            .map(|reset| {
                reset
                    .with_timezone(&chrono::Local)
                    .format("%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "重置时间未提供".to_owned());
        lines.push(format!("{label}：{value}，{reset}"));
    }
    lines.join("\r\n")
}

fn tooltip_text_for_region(
    config: &Config,
    snapshots: &[ProviderSnapshot],
    provider: ProviderId,
    today_spend: Option<Decimal>,
) -> String {
    if !config.appearance.merge_tooltips {
        let snapshot = snapshots
            .iter()
            .find(|snapshot| snapshot.provider_id == provider);
        return provider_tooltip_text(provider, snapshot, today_spend);
    }

    config
        .enabled()
        .map(|enabled| {
            let snapshot = snapshots
                .iter()
                .find(|snapshot| snapshot.provider_id == enabled.id);
            provider_tooltip_text(enabled.id, snapshot, today_spend)
        })
        .collect::<Vec<_>>()
        .join("\r\n\r\n")
}

pub fn is_created() -> bool {
    HWND_VALUE.load(Ordering::Acquire) != 0
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(message, WM_DPICHANGED | WM_SETTINGCHANGE | WM_DISPLAYCHANGE) {
        send_action(TaskbarAction::Sync);
    }
    if let Some(action) = action_for_mouse(message, HAS_ENABLED_PROVIDER.load(Ordering::Acquire)) {
        if action == TaskbarAction::ShowMenu {
            unsafe { show_context_menu(hwnd) };
        } else {
            send_action(action);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn action_for_mouse(message: u32, has_enabled_provider: bool) -> Option<TaskbarAction> {
    match (message, has_enabled_provider) {
        (WM_LBUTTONUP, false) | (WM_RBUTTONUP, false) => Some(TaskbarAction::OpenSettings),
        (WM_LBUTTONUP, true) => Some(TaskbarAction::OpenDetail),
        (WM_RBUTTONUP, true) => Some(TaskbarAction::ShowMenu),
        _ => None,
    }
}

fn send_action(action: TaskbarAction) {
    if let Some(sender) = ACTION_SENDER.get() {
        let _ = sender.send(action);
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let result = (|| -> WinResult<()> {
        AppendMenuW(menu, MF_STRING, 1, w!("立即刷新"))?;
        AppendMenuW(menu, MF_STRING, 2, w!("设置…"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING, 3, w!("退出"))?;
        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        let mut strip_rect = RECT::default();
        GetWindowRect(hwnd, &mut strip_rect)?;
        let (menu_x, menu_y) = context_menu_anchor(point, strip_rect.top);
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            menu_x,
            menu_y,
            None,
            hwnd,
            None,
        )
        .0;
        match command {
            1 => send_action(TaskbarAction::Refresh),
            2 => send_action(TaskbarAction::OpenSettings),
            3 => send_action(TaskbarAction::Quit),
            _ => {}
        }
        Ok(())
    })();
    let _ = DestroyMenu(menu);
    let _ = result;
}

fn context_menu_anchor(cursor: POINT, strip_top: i32) -> (i32, i32) {
    (cursor.x, strip_top)
}

fn font_size_for_dpi(dpi_scale: f32) -> f32 {
    12.0 * dpi_scale.clamp(0.75, 4.0)
}

unsafe fn render(
    hwnd: HWND,
    width: i32,
    height: i32,
    config: &Config,
    snapshots: &[ProviderSnapshot],
    content_widths: Option<taskbar::ProviderContentWidths>,
    position: POINT,
    dpi_scale: f32,
    today_spend: Option<Decimal>,
) -> WinResult<()> {
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.0.is_null() {
        return Err(windows::core::Error::from_win32());
    }
    let mut bits: *mut c_void = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let bitmap = unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    let old = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };

    let result = (|| -> WinResult<()> {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
            minLevel: Default::default(),
        };
        let target = unsafe { factory.CreateDCRenderTarget(&properties)? };
        unsafe {
            target.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
            )?
        };
        draw(
            &target,
            config,
            snapshots,
            content_widths,
            width as f32,
            height as f32,
            dpi_scale,
            today_spend,
        )?;

        let source = POINT::default();
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&position),
                Some(&size),
                Some(dc),
                Some(&source),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    })();

    unsafe {
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
    }
    result
}

fn draw(
    target: &ID2D1DCRenderTarget,
    config: &Config,
    snapshots: &[ProviderSnapshot],
    content_widths: Option<taskbar::ProviderContentWidths>,
    width: f32,
    height: f32,
    dpi_scale: f32,
    today_spend: Option<Decimal>,
) -> WinResult<()> {
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let font = unsafe {
        dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size_for_dpi(dpi_scale),
            w!("zh-CN"),
        )?
    };
    unsafe {
        font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        // 禁用自动换行：矩形一旦因 DPI/任务栏厚度比例差而略窄，
        // 文本应紧贴绘制而不是折到下一行被裁掉（倒计时标签踩到过）。
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    }
    let white = brush(target, 0xffffff, 1.0)?;
    let separator = brush(target, 0xffffff, 0.92)?;
    unsafe {
        target.BeginDraw();
        target.Clear(Some(&color(0, HIT_TEST_ALPHA)));
    }

    let scale = height / 40.0;
    let mut x = 5.0 * scale;
    let enabled: Vec<_> = config.enabled().collect();
    if enabled.is_empty() {
        text(
            target,
            &font,
            &white,
            "QuotaDock：点击此处开始设置",
            8.0,
            0.0,
            width - 8.0,
            height,
        );
    }
    for (index, provider) in enabled.iter().enumerate() {
        let snapshot = snapshots.iter().find(|s| s.provider_id == provider.id);
        if index > 0 {
            line(
                target,
                &separator,
                x,
                5.0 * scale,
                x,
                height - 5.0 * scale,
                1.5 * scale,
            );
            x += taskbar::separator_gap() * scale;
        }
        let content_width = content_widths.map(|widths| widths.get(provider.id));
        let column_width = content_width
            .map(|content_width| {
                taskbar::column_width_with_content(
                    config.appearance.taskbar_style,
                    provider.id,
                    content_width,
                )
            })
            .unwrap_or_else(|| taskbar::column_width(config.appearance.taskbar_style, provider.id))
            as f32
            * scale;
        draw_provider(
            target,
            &dwrite,
            &font,
            &white,
            provider.id,
            snapshot,
            config,
            content_width,
            x,
            scale,
            today_spend,
        )?;
        x += column_width;
    }

    unsafe { target.EndDraw(None, None) }
}

fn draw_provider(
    target: &ID2D1DCRenderTarget,
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    white: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    provider: ProviderId,
    snapshot: Option<&ProviderSnapshot>,
    config: &Config,
    content_width: Option<f64>,
    x: f32,
    scale: f32,
    today_spend: Option<Decimal>,
) -> WinResult<()> {
    let style = config.appearance.taskbar_style;
    let show_countdown = config.appearance.show_reset_countdown;
    let icon_size = if style == TaskbarStyle::Rings && provider != ProviderId::DeepSeek {
        36.0
    } else {
        24.0
    };
    let icon_x = x + if style == TaskbarStyle::Rings {
        0.0
    } else {
        2.0 * scale
    };
    let icon_y = (40.0 - icon_size) * 0.5 * scale;
    // 图标先画，圆环后画：Kimi 右上角蓝点等图标内容不能盖住额度环。
    // Direct2D 按调用顺序叠放，后画的圆环自然位于最上层。
    draw_icon(
        target,
        provider,
        icon_x + (icon_size - 22.0) * 0.5 * scale,
        icon_y + (icon_size - 22.0) * 0.5 * scale,
        22.0 * scale,
    )?;
    if style == TaskbarStyle::Rings && provider != ProviderId::DeepSeek {
        let five = quota_percent(snapshot, 18_000);
        let seven = quota_percent(snapshot, 604_800);
        draw_ring(
            target,
            icon_x + 18.0 * scale,
            20.0 * scale,
            17.0 * scale,
            seven,
            scale,
        )?;
        draw_ring(
            target,
            icon_x + 18.0 * scale,
            20.0 * scale,
            13.0 * scale,
            five,
            scale,
        )?;
    }

    let values_x = x + taskbar::values_offset(style, provider) as f32 * scale;
    if provider == ProviderId::DeepSeek {
        let content_width = content_width.unwrap_or(72.0) as f32 + 1.0;
        text(
            target,
            font,
            white,
            "余额",
            values_x,
            3.0 * scale,
            values_x + content_width * scale,
            20.0 * scale,
        );
        let amount = balance_text(snapshot, today_spend);
        text(
            target,
            font,
            white,
            &amount,
            values_x,
            18.0 * scale,
            values_x + content_width * scale,
            38.0 * scale,
        );
    } else if style == TaskbarStyle::Rings {
        ring_line(
            target,
            font,
            white,
            &quota_label(snapshot, 18_000, show_countdown),
            quota_percent(snapshot, 18_000),
            values_x,
            3.0 * scale,
            scale,
            content_width,
        )?;
        ring_line(
            target,
            font,
            white,
            &quota_label(snapshot, 604_800, show_countdown),
            quota_percent(snapshot, 604_800),
            values_x,
            20.0 * scale,
            scale,
            content_width,
        )?;
    } else {
        // 倒计时标签（如 "20.2h/7d"）比静态标签宽：实测加宽 label 区，
        // 血条起点随之右移，避免截断或重叠。
        let label_width = bars_label_width(dwrite, font, snapshot, show_countdown)? as f32;
        bar_line(
            target,
            dwrite,
            font,
            white,
            &quota_label(snapshot, 18_000, show_countdown),
            quota_percent(snapshot, 18_000),
            values_x,
            2.0 * scale,
            scale,
            content_width,
            label_width,
        )?;
        bar_line(
            target,
            dwrite,
            font,
            white,
            &quota_label(snapshot, 604_800, show_countdown),
            quota_percent(snapshot, 604_800),
            values_x,
            20.0 * scale,
            scale,
            content_width,
            label_width,
        )?;
    }
    Ok(())
}

/// 窗口标签：开启倒计时且 reset_at 可用时显示「剩余时间/周期」，
/// 否则回退到静态的 "5h"/"7d"（与 summary.rs 同一套窗口标签规则）。
fn quota_label(
    snapshot: Option<&ProviderSnapshot>,
    window_secs: u64,
    show_countdown: bool,
) -> String {
    let fallback = window_label(window_secs);
    if !show_countdown {
        return fallback;
    }
    let reset_at = snapshot
        .and_then(|s| {
            s.quotas
                .iter()
                .find(|q| q.window.confirmed && q.window.duration.as_secs() == window_secs)
        })
        .and_then(|q| q.reset_at);
    let Some(reset_at) = reset_at else {
        return fallback;
    };
    quota_core::countdown::reset_countdown_label(reset_at, window_secs, chrono::Utc::now())
        .unwrap_or(fallback)
}

fn window_label(window_secs: u64) -> String {
    if window_secs >= 86_400 {
        format!("{}d", window_secs / 86_400)
    } else {
        format!("{}h", window_secs / 3_600)
    }
}

/// 血条模式下 label 区的宽度：默认静态标签固定 20px，倒计时开启时
/// 实测两行倒计时文本取较宽者（至少保留 20px 的下限）。
fn bars_label_width(
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    snapshot: Option<&ProviderSnapshot>,
    show_countdown: bool,
) -> WinResult<f64> {
    if !show_countdown {
        return Ok(20.0);
    }
    let five = measure_text_width(
        dwrite,
        font,
        &quota_label(snapshot, 18_000, show_countdown),
    )?;
    let seven = measure_text_width(
        dwrite,
        font,
        &quota_label(snapshot, 604_800, show_countdown),
    )?;
    Ok(five.max(seven).ceil().max(20.0))
}

fn draw_icon(
    target: &ID2D1DCRenderTarget,
    provider: ProviderId,
    x: f32,
    y: f32,
    size: f32,
) -> WinResult<()> {
    let bytes: &[u8] = match provider {
        ProviderId::KimiCode => include_bytes!("../icons/providers/kimi.bgra"),
        ProviderId::DeepSeek => include_bytes!("../icons/providers/deepseek.bgra"),
        ProviderId::Zhipu => include_bytes!("../icons/providers/zhipu.bgra"),
    };
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let bitmap: ID2D1Bitmap = unsafe {
        target.CreateBitmap(
            D2D_SIZE_U {
                width: 32,
                height: 32,
            },
            Some(bytes.as_ptr().cast()),
            128,
            &props,
        )?
    };
    let rect = D2D_RECT_F {
        left: x,
        top: y,
        right: x + size,
        bottom: y + size,
    };
    unsafe {
        target.DrawBitmap(
            &bitmap,
            Some(&rect),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
    Ok(())
}

fn draw_ring(
    target: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    percent: Option<f32>,
    scale: f32,
) -> WinResult<()> {
    let track = brush(target, 0x536576, 0.85)?;
    let progress = brush(
        target,
        usage_rgb(percent.unwrap_or(0.0)),
        if percent.is_some() { 1.0 } else { 0.0 },
    )?;
    let ellipse = D2D1_ELLIPSE {
        point: Vector2 { X: cx, Y: cy },
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        target.DrawEllipse(&ellipse, &track, scaled_ring_stroke(2.0, scale), None);
    }
    if let Some(value) = percent {
        // Direct2D 1.0 没有圆弧便捷方法；以短线段逼近，40px 下比几何路径更轻。
        let steps = ((value.clamp(0.0, 100.0) * 0.72).ceil() as usize).max(1);
        for i in 0..steps {
            let a1 = -std::f32::consts::FRAC_PI_2 + i as f32 / 72.0 * std::f32::consts::TAU;
            let a2 = -std::f32::consts::FRAC_PI_2 + (i + 1) as f32 / 72.0 * std::f32::consts::TAU;
            line(
                target,
                &progress,
                cx + radius * a1.cos(),
                cy + radius * a1.sin(),
                cx + radius * a2.cos(),
                cy + radius * a2.sin(),
                scaled_ring_stroke(2.2, scale),
            );
        }
    }
    Ok(())
}

fn scaled_ring_stroke(base_width: f32, scale: f32) -> f32 {
    base_width * scale
}

fn ring_line(
    target: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    white: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    label: &str,
    value: Option<f32>,
    x: f32,
    y: f32,
    scale: f32,
    content_width: Option<f64>,
) -> WinResult<()> {
    let dot = brush(
        target,
        usage_rgb(value.unwrap_or(0.0)),
        if value.is_some() { 1.0 } else { 0.75 },
    )?;
    let ellipse = D2D1_ELLIPSE {
        point: Vector2 {
            X: x + 3.0 * scale,
            Y: y + 8.5 * scale,
        },
        radiusX: 3.0 * scale,
        radiusY: 3.0 * scale,
    };
    unsafe { target.FillEllipse(&ellipse, &dot) };
    let shown = ring_quota_text(label, value);
    let right = x + (content_width.unwrap_or(68.0) as f32 + 1.0) * scale;
    // 左对齐紧贴圆点：右对齐会让较短的那行（如 "6d/7d: 5%"）悬在
    // 圆点与列尾之间。列宽已按较宽一行实测，这里不会截断。
    text(
        target,
        font,
        white,
        &shown,
        x + 9.0 * scale,
        y,
        right,
        y + 17.0 * scale,
    );
    Ok(())
}

fn bar_line(
    target: &ID2D1DCRenderTarget,
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    white: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    label: &str,
    value: Option<f32>,
    x: f32,
    y: f32,
    scale: f32,
    content_width: Option<f64>,
    label_width: f32,
) -> WinResult<()> {
    // label 左对齐：两行标签左缘保持在同一 x 起点。短标签与血条之间的
    // 空隙可以接受——两行血条仍共用 label_width 决定的起点、保持左对齐。
    text(
        target,
        font,
        white,
        label,
        x,
        y,
        x + label_width * scale,
        y + 18.0 * scale,
    );
    let shown = percent_text(value);
    let right = x + (content_width.unwrap_or(100.0) as f32 + 1.0) * scale;
    // 血条弹性填充：轨道从 label 右缘 + 4px 一直画到百分比文本左缘 - 5px，
    // 列被倒计时撑宽时只是血条变长，不会在血条与百分比之间留出死空白。
    // 32px 是最短轨道（见 quota_content_width），不是固定长度。
    let percent_width = measure_text_width(dwrite, font, &shown)? as f32;
    let bar_x = x + (label_width + 4.0) * scale;
    let track_end = (right - (percent_width + 5.0) * scale).max(bar_x + 8.0 * scale);
    let track = brush(target, 0x536576, 0.9)?;
    line(
        target,
        &track,
        bar_x,
        y + 9.0 * scale,
        track_end,
        y + 9.0 * scale,
        3.0 * scale,
    );
    if let Some(v) = value {
        // 阈值配色不变，只是几何变长。
        let fill = brush(target, usage_rgb(v), 1.0)?;
        line(
            target,
            &fill,
            bar_x,
            y + 9.0 * scale,
            bar_x + (track_end - bar_x) * v.clamp(0.0, 100.0) / 100.0,
            y + 9.0 * scale,
            3.0 * scale,
        );
    }
    // 百分比右对齐，右缘贴列右缘（rect 右端即内容右界 + 1px 余量）。
    text_trailing(target, font, white, &shown, x, y, right, y + 18.0 * scale)?;
    Ok(())
}

fn quota_percent(snapshot: Option<&ProviderSnapshot>, seconds: u64) -> Option<f32> {
    snapshot?
        .quotas
        .iter()
        .find(|q| q.window.confirmed && q.window.duration.as_secs() == seconds)
        .and_then(|q| q.derive_percent())
}

fn currency_symbol(currency: Currency) -> &'static str {
    match currency {
        Currency::Cny => "¥",
        Currency::Usd => "$",
    }
}

/// DeepSeek 列的金额文本。开启今日消耗（`today_spend` 为 `Some`）时
/// 变为「消耗/余额」样式，如 `¥1.53/¥80.06`；消耗去尾零（0.00→0，1.50→1.5）。
fn balance_text(snapshot: Option<&ProviderSnapshot>, today_spend: Option<Decimal>) -> String {
    let Some(balance) = snapshot.and_then(|s| s.balances.first()) else {
        return "--".into();
    };
    let Some(total) = balance.item(BalanceKind::Total) else {
        return "--".into();
    };
    let symbol = currency_symbol(balance.currency);
    match today_spend {
        Some(spend) => format!("{symbol}{}/{symbol}{}", spend.normalize(), total.amount),
        None => format!("{symbol}{}", total.amount),
    }
}

fn percent_text(value: Option<f32>) -> String {
    value
        .map(|value| format!("{}%", value.round() as i32))
        .unwrap_or_else(|| "--".into())
}

fn ring_quota_text(label: &str, value: Option<f32>) -> String {
    value
        .map(|value| format!("{label}: {}%", value.round() as i32))
        .unwrap_or_else(|| format!("{label}: --"))
}

fn provider_content_widths(
    config: &Config,
    snapshots: &[ProviderSnapshot],
    today_spend: Option<Decimal>,
    font_size: f32,
) -> WinResult<taskbar::ProviderContentWidths> {
    let style = config.appearance.taskbar_style;
    let show_countdown = config.appearance.show_reset_countdown;
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let font = unsafe {
        dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size,
            w!("zh-CN"),
        )?
    };
    let snapshot = |provider| {
        snapshots
            .iter()
            .find(|snapshot| snapshot.provider_id == provider)
    };
    // 倒计时文本与「消耗/余额」文本都参与实测，列宽随内容自适应，不截断。
    let deepseek = measure_text_width(&dwrite, &font, "余额")?.max(measure_text_width(
        &dwrite,
        &font,
        &balance_text(snapshot(ProviderId::DeepSeek), today_spend),
    )?);
    let deepseek = padded_width(deepseek);
    Ok(taskbar::ProviderContentWidths {
        kimi: quota_content_width(
            &dwrite,
            &font,
            style,
            snapshot(ProviderId::KimiCode),
            show_countdown,
        )?,
        deepseek,
        zhipu: quota_content_width(
            &dwrite,
            &font,
            style,
            snapshot(ProviderId::Zhipu),
            show_countdown,
        )?,
    })
}

/// 实测宽度向上取整再留 2px 余量：字体光栅化的亚像素差异不应让
/// 文本贴着矩形右边界绘制，那是换行/裁剪事故的温床。
fn padded_width(measured: f64) -> f64 {
    measured.ceil() + 2.0
}

fn quota_content_width(
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    style: TaskbarStyle,
    snapshot: Option<&ProviderSnapshot>,
    show_countdown: bool,
) -> WinResult<f64> {
    let five = quota_percent(snapshot, 18_000);
    let seven = quota_percent(snapshot, 604_800);
    match style {
        TaskbarStyle::Bars => {
            // 布局与 bar_line 一致：label + 4px 间距 + 最短 32px 弹性轨道
            // + 5px 间距 + 百分比。轨道随列宽拉伸，这里只保证最短长度。
            let label_width = bars_label_width(dwrite, font, snapshot, show_countdown)?;
            let percent = measure_text_width(dwrite, font, &percent_text(five))?.max(
                measure_text_width(dwrite, font, &percent_text(seven))?,
            );
            Ok(label_width + 41.0 + padded_width(percent))
        }
        TaskbarStyle::Rings => {
            let five_label = quota_label(snapshot, 18_000, show_countdown);
            let seven_label = quota_label(snapshot, 604_800, show_countdown);
            let text = measure_text_width(dwrite, font, &ring_quota_text(&five_label, five))?.max(
                measure_text_width(dwrite, font, &ring_quota_text(&seven_label, seven))?,
            );
            Ok(9.0 + padded_width(text))
        }
    }
}

fn measure_text_width(
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    value: &str,
) -> WinResult<f64> {
    let utf16: Vec<u16> = value.encode_utf16().collect();
    let layout = unsafe { dwrite.CreateTextLayout(&utf16, font, 4096.0, 40.0)? };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    Ok(f64::from(metrics.widthIncludingTrailingWhitespace))
}

fn usage_rgb(value: f32) -> u32 {
    if value >= 90.0 {
        0xff5d73
    } else if value >= 70.0 {
        0xffc14d
    } else {
        0x5cc8ff
    }
}

fn brush(
    target: &ID2D1DCRenderTarget,
    rgb: u32,
    alpha: f32,
) -> WinResult<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush> {
    unsafe { target.CreateSolidColorBrush(&color(rgb, alpha), None) }
}

fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: alpha,
    }
}

fn line(
    target: &ID2D1DCRenderTarget,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
) {
    unsafe {
        target.DrawLine(
            Vector2 { X: x1, Y: y1 },
            Vector2 { X: x2, Y: y2 },
            brush,
            width,
            None,
        )
    };
}

/// 右对齐绘制：文本右缘贴 `right`（内容右界）。格式对象上的对齐是全局
/// 状态，画完立即恢复 LEADING，避免影响后续文本。
fn text_trailing(
    target: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    value: &str,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) -> WinResult<()> {
    unsafe { font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)? };
    text(target, font, brush, value, left, top, right, bottom);
    unsafe { font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)? };
    Ok(())
}

fn text(
    target: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    value: &str,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) {    let utf16: Vec<u16> = value.encode_utf16().collect();
    let rect = D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    };
    unsafe {
        target.DrawText(
            &utf16,
            font,
            &rect,
            brush,
            Default::default(),
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 实测宽度向上取整并留有余量() {
        assert_eq!(padded_width(33.0), 35.0);
        assert_eq!(padded_width(33.01), 36.0, "亚像素宽度不能贴着右边界画");
    }

    #[test]
    fn 百分之一百五缩放时字体同步放大() {
        assert_eq!(font_size_for_dpi(1.5), 18.0);
    }

    #[test]
    fn 百分之一百五缩放时双环线宽同步放大() {
        assert_eq!(scaled_ring_stroke(2.0, 1.5), 3.0);
        assert!((scaled_ring_stroke(2.2, 1.5) - 3.3).abs() < 0.0001);
    }

    #[test]
    fn 未配置时左右键都进入设置_配置后左右键各有用途() {
        assert_eq!(
            action_for_mouse(WM_LBUTTONUP, false),
            Some(TaskbarAction::OpenSettings)
        );
        assert_eq!(
            action_for_mouse(WM_RBUTTONUP, false),
            Some(TaskbarAction::OpenSettings)
        );
        assert_eq!(
            action_for_mouse(WM_LBUTTONUP, true),
            Some(TaskbarAction::OpenDetail)
        );
        assert_eq!(
            action_for_mouse(WM_RBUTTONUP, true),
            Some(TaskbarAction::ShowMenu)
        );
    }

    #[test]
    fn 右键菜单底边固定在额度条上方() {
        assert_eq!(
            context_menu_anchor(POINT { x: 1500, y: 1060 }, 1040),
            (1500, 1040)
        );
    }

    const ICONS: [&[u8]; 3] = [
        include_bytes!("../icons/providers/kimi.bgra"),
        include_bytes!("../icons/providers/deepseek.bgra"),
        include_bytes!("../icons/providers/zhipu.bgra"),
    ];

    #[test]
    fn 原生厂商图标四角透明且颜色已预乘_alpha() {
        for icon in ICONS {
            assert_eq!(icon.len(), 32 * 32 * 4);
            for pixel in [0, 31, 31 * 32, 32 * 32 - 1] {
                assert_eq!(icon[pixel * 4 + 3], 0, "图标四角必须透明，不能露出方底");
            }
            for pixel in icon.chunks_exact(4) {
                let alpha = pixel[3];
                assert!(
                    pixel[0] <= alpha && pixel[1] <= alpha && pixel[2] <= alpha,
                    "Direct2D 使用预乘 alpha，颜色通道不能大于透明度"
                );
            }
        }
    }

    #[test]
    fn 每个悬浮提示只包含对应厂商() {
        let cases = [
            (ProviderId::KimiCode, "Kimi", ["DeepSeek", "智谱"]),
            (ProviderId::DeepSeek, "DeepSeek", ["Kimi", "智谱"]),
            (ProviderId::Zhipu, "智谱", ["Kimi", "DeepSeek"]),
        ];

        for (provider, expected, others) in cases {
            let text = provider_tooltip_text(provider, None, None);
            assert!(text.contains(expected));
            assert!(others.iter().all(|other| !text.contains(other)));
        }
    }

    #[test]
    fn 开启今日消耗后悬浮提示追加一行() {
        let mut snapshot = ProviderSnapshot {
            provider_id: ProviderId::DeepSeek,
            site: quota_core::Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: quota_core::SnapshotStatus::Ok,
            quotas: Vec::new(),
            balances: vec![quota_core::Balance {
                currency: Currency::Cny,
                items: vec![quota_core::BalanceItem {
                    kind: BalanceKind::Total,
                    amount: Decimal::new(8006, 2),
                }],
            }],
        };
        let with_spend = provider_tooltip_text(
            ProviderId::DeepSeek,
            Some(&snapshot),
            Some(Decimal::new(153, 2)),
        );
        assert!(with_spend.contains("今日消耗：¥1.53"));
        assert!(with_spend.contains("余额 ¥80.06"));

        snapshot.balances[0].currency = Currency::Usd;
        let usd = provider_tooltip_text(
            ProviderId::DeepSeek,
            Some(&snapshot),
            Some(Decimal::new(150, 2)),
        );
        assert!(usd.contains("今日消耗：$1.5"), "去尾零且符号跟随币种");

        // 功能关闭（None）时不出现该行。
        let off = provider_tooltip_text(ProviderId::DeepSeek, Some(&snapshot), None);
        assert!(!off.contains("今日消耗"));
    }

    #[test]
    fn 余额文本在开启今日消耗时变为消耗斜杠余额() {
        let snapshot = ProviderSnapshot {
            provider_id: ProviderId::DeepSeek,
            site: quota_core::Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: quota_core::SnapshotStatus::Ok,
            quotas: Vec::new(),
            balances: vec![quota_core::Balance {
                currency: Currency::Cny,
                items: vec![quota_core::BalanceItem {
                    kind: BalanceKind::Total,
                    amount: Decimal::new(8006, 2),
                }],
            }],
        };
        assert_eq!(balance_text(Some(&snapshot), None), "¥80.06");
        assert_eq!(
            balance_text(Some(&snapshot), Some(Decimal::new(153, 2))),
            "¥1.53/¥80.06"
        );
        assert_eq!(
            balance_text(Some(&snapshot), Some(Decimal::ZERO)),
            "¥0/¥80.06",
            "去尾零：0.00 → 0"
        );
        // 没有余额数据时即使有消耗记录也不编数字。
        assert_eq!(balance_text(None, Some(Decimal::ZERO)), "--");
    }

    #[test]
    fn 倒计时标签在缺失或过期时回退静态标签() {
        let snapshot = ProviderSnapshot {
            provider_id: ProviderId::KimiCode,
            site: quota_core::Site::Cn,
            fetched_at: chrono::Utc::now(),
            status: quota_core::SnapshotStatus::Ok,
            balances: Vec::new(),
            quotas: vec![quota_core::Quota {
                window: quota_core::Window::confirmed(std::time::Duration::from_secs(18_000)),
                used_percent: Some(30.0),
                used: None,
                limit: None,
                unit: None,
                reset_at: None,
            }],
        };
        // reset_at 缺失 → 静态标签。
        assert_eq!(quota_label(Some(&snapshot), 18_000, true), "5h");
        // 功能关闭 → 静态标签。
        assert_eq!(quota_label(Some(&snapshot), 18_000, false), "5h");
        assert_eq!(quota_label(None, 604_800, true), "7d");
        // reset_at 在未来 → 倒计时格式。
        let mut future = snapshot.clone();
        future.quotas[0].reset_at = Some(chrono::Utc::now() + chrono::Duration::minutes(90));
        let label = quota_label(Some(&future), 18_000, true);
        assert!(label.ends_with("/5h"), "应带周期后缀，实为 {label}");
        assert!(label.contains('h') || label.contains("min"), "实为 {label}");
        // reset_at 已过期 → 回退静态标签。
        let mut past = snapshot;
        past.quotas[0].reset_at = Some(chrono::Utc::now() - chrono::Duration::minutes(1));
        assert_eq!(quota_label(Some(&past), 18_000, true), "5h");
    }

    #[test]
    fn 开启合并后任意厂商区域都显示全部厂商() {
        let mut config = Config::default();
        config.providers[0].enabled = true;
        config.providers[1].enabled = true;
        config.appearance.merge_tooltips = true;

        let kimi = tooltip_text_for_region(&config, &[], ProviderId::KimiCode, None);
        let deepseek = tooltip_text_for_region(&config, &[], ProviderId::DeepSeek, None);
        assert_eq!(kimi, deepseek);
        assert!(kimi.contains("Kimi"));
        assert!(kimi.contains("DeepSeek"));
        assert!(!kimi.contains("智谱"));
    }

    #[test]
    fn 透明背景保留最小非零_alpha_以接收整列鼠标事件() {
        assert!(HIT_TEST_ALPHA > 0.0);
        assert!(HIT_TEST_ALPHA <= 1.0 / 255.0);
    }
}

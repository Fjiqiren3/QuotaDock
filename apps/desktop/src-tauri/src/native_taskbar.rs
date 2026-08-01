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

use quota_core::{BalanceKind, Config, Currency, ProviderId, ProviderSnapshot, TaskbarStyle};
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
                DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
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
    let content_widths = provider_content_widths(config.appearance.taskbar_style, &snapshots)
        .unwrap_or_else(|_| taskbar::fallback_content_widths(config.appearance.taskbar_style));
    let width = taskbar::physical_width(app, &config, Some(content_widths));
    let height = taskbar::physical_height(app);
    let Some((owner, x, y)) = (unsafe { taskbar::taskbar_position(width, height) }) else {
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
    let content_widths = provider_content_widths(config.appearance.taskbar_style, &snapshots)
        .unwrap_or_else(|_| taskbar::fallback_content_widths(config.appearance.taskbar_style));
    let width = taskbar::physical_width(app, &config, Some(content_widths));
    let height = taskbar::physical_height(app);
    let Some((owner, x, y)) = (unsafe { taskbar::taskbar_position(width, height) }) else {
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
        );
        update_provider_tooltips(hwnd, height, &config, &snapshots, content_widths);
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
        texts[slot] = tooltip_text_for_region(config, snapshots, region.provider)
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

fn provider_tooltip_text(provider: ProviderId, snapshot: Option<&ProviderSnapshot>) -> String {
    let name = match provider {
        ProviderId::KimiCode => "Kimi",
        ProviderId::DeepSeek => "DeepSeek",
        ProviderId::Zhipu => "智谱",
    };
    let Some(snapshot) = snapshot else {
        return format!("{name}：尚无额度数据");
    };
    if provider == ProviderId::DeepSeek {
        return format!("{name}：余额 {}", balance_text(Some(snapshot)));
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
) -> String {
    if !config.appearance.merge_tooltips {
        let snapshot = snapshots
            .iter()
            .find(|snapshot| snapshot.provider_id == provider);
        return provider_tooltip_text(provider, snapshot);
    }

    config
        .enabled()
        .map(|enabled| {
            let snapshot = snapshots
                .iter()
                .find(|snapshot| snapshot.provider_id == enabled.id);
            provider_tooltip_text(enabled.id, snapshot)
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
            &font,
            &white,
            provider.id,
            snapshot,
            config.appearance.taskbar_style,
            content_width,
            x,
            scale,
        )?;
        x += column_width;
    }

    unsafe { target.EndDraw(None, None) }
}

fn draw_provider(
    target: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    white: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    provider: ProviderId,
    snapshot: Option<&ProviderSnapshot>,
    style: TaskbarStyle,
    content_width: Option<f64>,
    x: f32,
    scale: f32,
) -> WinResult<()> {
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
        let amount = balance_text(snapshot);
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
            "5h",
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
            "7d",
            quota_percent(snapshot, 604_800),
            values_x,
            20.0 * scale,
            scale,
            content_width,
        )?;
    } else {
        bar_line(
            target,
            font,
            white,
            "5h",
            quota_percent(snapshot, 18_000),
            values_x,
            2.0 * scale,
            scale,
            content_width,
        )?;
        bar_line(
            target,
            font,
            white,
            "7d",
            quota_percent(snapshot, 604_800),
            values_x,
            20.0 * scale,
            scale,
            content_width,
        )?;
    }
    Ok(())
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
    font: &IDWriteTextFormat,
    white: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    label: &str,
    value: Option<f32>,
    x: f32,
    y: f32,
    scale: f32,
    content_width: Option<f64>,
) -> WinResult<()> {
    text(
        target,
        font,
        white,
        label,
        x,
        y,
        x + 20.0 * scale,
        y + 18.0 * scale,
    );
    let track = brush(target, 0x536576, 0.9)?;
    line(
        target,
        &track,
        x + 24.0 * scale,
        y + 9.0 * scale,
        x + 56.0 * scale,
        y + 9.0 * scale,
        3.0 * scale,
    );
    if let Some(v) = value {
        let fill = brush(target, usage_rgb(v), 1.0)?;
        line(
            target,
            &fill,
            x + 24.0 * scale,
            y + 9.0 * scale,
            x + (24.0 + 32.0 * v.clamp(0.0, 100.0) / 100.0) * scale,
            y + 9.0 * scale,
            3.0 * scale,
        );
    }
    let shown = percent_text(value);
    let right = x + (content_width.unwrap_or(100.0) as f32 + 1.0) * scale;
    text(
        target,
        font,
        white,
        &shown,
        x + 61.0 * scale,
        y,
        right,
        y + 18.0 * scale,
    );
    Ok(())
}

fn quota_percent(snapshot: Option<&ProviderSnapshot>, seconds: u64) -> Option<f32> {
    snapshot?
        .quotas
        .iter()
        .find(|q| q.window.confirmed && q.window.duration.as_secs() == seconds)
        .and_then(|q| q.derive_percent())
}

fn balance_text(snapshot: Option<&ProviderSnapshot>) -> String {
    let Some(balance) = snapshot.and_then(|s| s.balances.first()) else {
        return "--".into();
    };
    let Some(total) = balance.item(BalanceKind::Total) else {
        return "--".into();
    };
    let symbol = match balance.currency {
        Currency::Cny => "¥",
        Currency::Usd => "$",
    };
    format!("{symbol}{}", total.amount)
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
    style: TaskbarStyle,
    snapshots: &[ProviderSnapshot],
) -> WinResult<taskbar::ProviderContentWidths> {
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let font = unsafe {
        dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            12.0,
            w!("zh-CN"),
        )?
    };
    let snapshot = |provider| {
        snapshots
            .iter()
            .find(|snapshot| snapshot.provider_id == provider)
    };
    let deepseek = measure_text_width(&dwrite, &font, "余额")?.max(measure_text_width(
        &dwrite,
        &font,
        &balance_text(snapshot(ProviderId::DeepSeek)),
    )?);
    Ok(taskbar::ProviderContentWidths {
        kimi: quota_content_width(&dwrite, &font, style, snapshot(ProviderId::KimiCode))?,
        deepseek,
        zhipu: quota_content_width(&dwrite, &font, style, snapshot(ProviderId::Zhipu))?,
    })
}

fn quota_content_width(
    dwrite: &IDWriteFactory,
    font: &IDWriteTextFormat,
    style: TaskbarStyle,
    snapshot: Option<&ProviderSnapshot>,
) -> WinResult<f64> {
    let five = quota_percent(snapshot, 18_000);
    let seven = quota_percent(snapshot, 604_800);
    match style {
        TaskbarStyle::Bars => Ok(61.0
            + measure_text_width(dwrite, font, &percent_text(five))?.max(measure_text_width(
                dwrite,
                font,
                &percent_text(seven),
            )?)),
        TaskbarStyle::Rings => Ok(9.0
            + measure_text_width(dwrite, font, &ring_quota_text("5h", five))?.max(
                measure_text_width(dwrite, font, &ring_quota_text("7d", seven))?,
            )),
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

fn text(
    target: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    value: &str,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) {
    let utf16: Vec<u16> = value.encode_utf16().collect();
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
            let text = provider_tooltip_text(provider, None);
            assert!(text.contains(expected));
            assert!(others.iter().all(|other| !text.contains(other)));
        }
    }

    #[test]
    fn 开启合并后任意厂商区域都显示全部厂商() {
        let mut config = Config::default();
        config.providers[0].enabled = true;
        config.providers[1].enabled = true;
        config.appearance.merge_tooltips = true;

        let kimi = tooltip_text_for_region(&config, &[], ProviderId::KimiCode);
        let deepseek = tooltip_text_for_region(&config, &[], ProviderId::DeepSeek);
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

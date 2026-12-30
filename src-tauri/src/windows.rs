//! 窗口管理：主窗口、翻译浮窗、截图框选遮罩

use crate::state::{AppState, OverlayInit, PopupInit, ShotSession};
use image::RgbImage;
use lingo_core::capture::{self, MonitorInfo};
use lingo_core::config::CloseAction;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

pub const MAIN_LABEL: &str = "main";
pub const POPUP_LABEL: &str = "popup";

/// 创建主窗口（关闭时隐藏到托盘）
pub fn ensure_main(app: &AppHandle) {
    if app.get_webview_window(MAIN_LABEL).is_some() {
        return;
    }
    let built = WebviewWindowBuilder::new(
        app,
        MAIN_LABEL,
        WebviewUrl::App("index.html#/main".into()),
    )
    .title("LingoSnap")
    .inner_size(980.0, 700.0)
    .min_inner_size(880.0, 600.0)
    .center()
    .build();
    match built {
        Ok(win) => {
            let w = win.clone();
            win.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let app = w.app_handle();
                    let action = app.state::<AppState>().config.lock().ui.close_action;
                    app.state::<AppState>().log(&format!("主窗口关闭请求 action={:?}", action));
                    if action == CloseAction::Exit {
                        app.exit(0);
                    } else {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                }
            });
        }
        Err(e) => {
            app.state::<AppState>()
                .log(&format!("创建主窗口失败：{}", e));
        }
    }
}

/// 显示并聚焦主窗口
pub fn show_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(MAIN_LABEL) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

/// 确保翻译浮窗存在（首次创建，之后复用）
fn ensure_popup(app: &AppHandle) -> Option<WebviewWindow> {
    if let Some(w) = app.get_webview_window(POPUP_LABEL) {
        return Some(w);
    }
    let width = app.state::<AppState>().config.lock().ui.popup_width.max(320) as f64;
    let builder = WebviewWindowBuilder::new(
        app,
        POPUP_LABEL,
        WebviewUrl::App("index.html#/popup".into()),
    )
    .title("LingoSnap")
    .inner_size(width, 320.0)
    .min_inner_size(width, 140.0)
    .max_inner_size(width, 760.0)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(true)
    .visible(false)
    .focused(false);

    match builder.build() {
        Ok(w) => {
            let win = w.clone();
            // 记录用户拖动的位置；失焦自动隐藏（固定时不隐藏）
            w.on_window_event(move |event| {
                let app = win.app_handle();
                let state = app.state::<AppState>();
                match event {
                    tauri::WindowEvent::Moved(pos) => {
                        // 仅在浮窗可见时记录，避免创建/隐藏阶段的系统移动覆盖记忆位置
                        if win.is_visible().unwrap_or(false) {
                            let program = *state.popup_program_pos.lock();
                            if program != Some((pos.x, pos.y)) {
                                *state.popup_pos.lock() = Some((pos.x, pos.y));
                            }
                        }
                    }
                    tauri::WindowEvent::Focused(focused) => {
                        if !focused {
                            // 焦点在浮窗顶层窗口与其 WebView 子控件之间切换时也会触发 Focused(false)，
                            // 此时窗口并未真正失去激活，不应隐藏浮窗
                            if focus_stays_in_window(&win) {
                                return;
                            }
                            let hide_on_blur = state.config.lock().ui.hide_on_blur;
                            let pinned = *state.pinned.lock();
                            if hide_on_blur && !pinned {
                                persist_popup_pos(&app);
                                let _ = win.hide();
                            }
                        }
                    }
                    _ => {}
                }
            });
            Some(w)
        }
        Err(e) => {
            app.state::<AppState>()
                .log(&format!("创建浮窗失败：{}", e));
            None
        }
    }
}

/// 把坐标限制在所在显示器边界内（避开屏幕边缘）
fn clamp_to_monitor(app: &AppHandle, x: f64, y: f64, width: f64, height: f64) -> (f64, f64) {
    if let Ok(Some(mon)) = app.monitor_from_point(x + 1.0, y + 1.0) {
        let mx = mon.position().x as f64;
        let my = mon.position().y as f64;
        let mw = mon.size().width as f64;
        let mh = mon.size().height as f64;
        let cx = x.clamp(mx + 8.0, (mx + mw - width - 8.0).max(mx + 8.0));
        let cy = y.clamp(my + 8.0, (my + mh - height - 8.0).max(my + 8.0));
        (cx, cy)
    } else {
        (x, y)
    }
}

/// 鼠标附近的浮窗锚点位置（避开屏幕边界）
fn cursor_anchor(app: &AppHandle, width: f64, height: f64) -> (f64, f64) {
    let cursor = app
        .cursor_position()
        .unwrap_or(PhysicalPosition::new(240.0, 240.0));
    let mut x = cursor.x + 14.0;
    let mut y = cursor.y + 18.0;
    if let Ok(Some(mon)) = app.monitor_from_point(cursor.x, cursor.y) {
        let mx = mon.position().x as f64;
        let my = mon.position().y as f64;
        let mw = mon.size().width as f64;
        let mh = mon.size().height as f64;
        if x + width > mx + mw - 8.0 {
            x = cursor.x - width - 14.0;
        }
        if y + height > my + mh - 8.0 {
            y = cursor.y - height - 18.0;
        }
    }
    clamp_to_monitor(app, x, y, width, height)
}

/// 把浮窗定位到上次位置，首次（或 near_cursor 时）定位到鼠标附近（避开屏幕边界）
fn position_popup(app: &AppHandle, win: &WebviewWindow, height: f64, near_cursor: bool) {
    let state = app.state::<AppState>();
    let width = state.config.lock().ui.popup_width.max(320) as f64;
    let saved = *state.popup_pos.lock();
    let (x, y) = if near_cursor {
        cursor_anchor(app, width, height)
    } else {
        match saved {
            Some((sx, sy)) => clamp_to_monitor(app, sx as f64, sy as f64, width, height),
            None => cursor_anchor(app, width, height),
        }
    };

    let pos = (x.round() as i32, y.round() as i32);
    *state.popup_program_pos.lock() = Some(pos);
    state.log(&format!(
        "浮窗定位 方式={} 位置=({}, {})",
        if near_cursor { "鼠标附近" } else { "上次位置" },
        pos.0,
        pos.1
    ));
    let _ = win.set_position(Position::Physical(PhysicalPosition::new(pos.0, pos.1)));
}

/// 把用户拖动后的浮窗位置写回配置（仅变化时写盘）
pub fn persist_popup_pos(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some((x, y)) = *state.popup_pos.lock() else {
        return;
    };
    let mut cfg = state.config.lock().clone();
    if cfg.ui.popup_x == Some(x) && cfg.ui.popup_y == Some(y) {
        return;
    }
    cfg.ui.popup_x = Some(x);
    cfg.ui.popup_y = Some(y);
    if let Err(e) = cfg.save(&state.exe_dir) {
        state.log(&format!("保存浮窗位置失败：{}", e));
        return;
    }
    *state.config.lock() = cfg;
    state.log(&format!("已记住浮窗位置 ({}, {})", x, y));
}

/// 显示翻译浮窗并传入初始化数据（必须在主线程调用）
pub fn show_popup(app: &AppHandle, init: PopupInit) {
    let state = app.state::<AppState>();
    let near_cursor = state.config.lock().ui.popup_near_cursor && init.mode == "selection";
    *state.popup_init.lock() = Some(init.clone());
    *state.pinned.lock() = false;

    let Some(win) = ensure_popup(app) else {
        return;
    };

    position_popup(app, &win, 320.0, near_cursor);
    let _ = win.show();
    let _ = win.set_focus();
    // 通知已加载的页面重新初始化（首次创建时页面会在挂载后主动拉取）
    let _ = win.emit("popup://init", init);
}

/// 供异步命令（非主线程）调用：把弹窗显示调度到主线程
pub fn show_popup_queued(app: &AppHandle, init: PopupInit) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || show_popup(&app2, init));
}

/// 启动时预先创建隐藏的遮罩窗口：让 WebView 在用户首次按截图快捷键前完成初始化，
/// 避免刚启动首次截图时窗口显示但输入未就绪、需要先点一下鼠标才能框选
pub fn prewarm_overlays(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(monitors) = capture::enum_monitors() else {
        return;
    };
    for m in monitors {
        let label = format!("overlay-{}", m.index);
        if app.get_webview_window(&label).is_some() {
            continue;
        }
        let scale = app
            .monitor_from_point(
                m.x as f64 + m.width as f64 / 2.0,
                m.y as f64 + m.height as f64 / 2.0,
            )
            .ok()
            .flatten()
            .map(|mon| mon.scale_factor())
            .unwrap_or(1.0)
            .max(0.5);
        let built = WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::App("index.html#/overlay".into()),
        )
        .title("LingoSnap 截图")
        .inner_size(m.width as f64 / scale, m.height as f64 / scale)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .visible(false)
        .focused(false)
        .build();
        match built {
            Ok(win) => {
                disable_window_transitions(&win);
                let _ = win.set_position(Position::Physical(PhysicalPosition::new(m.x, m.y)));
                let _ = win.set_size(Size::Physical(PhysicalSize::new(m.width, m.height)));
            }
            Err(e) => {
                state.log(&format!("预创建框选窗口失败：{}", e));
            }
        }
    }
}

/// 隐藏所有 overlay 框选窗口（窗口保留复用，避免反复创建/销毁造成闪烁）
pub fn close_overlays(app: &AppHandle) {
    let state = app.state::<AppState>();
    let labels: Vec<String> = state.overlay_inits.lock().keys().cloned().collect();
    for label in &labels {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.hide();
        }
    }
    state.overlay_inits.lock().clear();
}

/// 判断浮窗是否仍是系统前台窗口（焦点在顶层窗口与 WebView 子控件之间切换时前台窗口不变）
#[cfg(windows)]
fn focus_stays_in_window(win: &WebviewWindow) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsChild};
    let Ok(h) = win.hwnd() else {
        return false;
    };
    let popup = HWND(h.0);
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    fg == popup || unsafe { IsChild(popup, fg).as_bool() }
}

#[cfg(not(windows))]
fn focus_stays_in_window(_win: &WebviewWindow) -> bool {
    false
}

/// 关闭遮罩窗口的 DWM 打开/关闭过渡动画（否则全屏窗口显示时会缩放抖动一下）
#[cfg(windows)]
fn disable_window_transitions(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    if let Ok(h) = win.hwnd() {
        let hwnd = HWND(h.0);
        let value: i32 = 1;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &value as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
fn disable_window_transitions(_win: &tauri::WebviewWindow) {}

/// 强制将窗口带到前台：避免仅 show() 时前台焦点仍留在其它窗口，
/// 导致 Esc/Tab 等键盘交互无响应（包含前台锁失败后的 AttachThreadInput 兜底）
#[cfg(windows)]
pub fn force_foreground(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        ShowWindow, SW_SHOW,
    };

    let Ok(h) = win.hwnd() else {
        return;
    };
    let hwnd = HWND(h.0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if GetForegroundWindow() != hwnd {
            let _ = SetForegroundWindow(hwnd);
        }
        if GetForegroundWindow() != hwnd {
            let my_tid = GetCurrentThreadId();
            let fg = GetForegroundWindow();
            let fg_tid = if fg.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, None)
            };
            let attached = fg_tid != 0
                && fg_tid != my_tid
                && AttachThreadInput(my_tid, fg_tid, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(my_tid, fg_tid, false);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn force_foreground(_win: &tauri::WebviewWindow) {}

/// 清理截图缓存文件、会话与 overlay 窗口
pub fn cleanup_shots(app: &AppHandle) {
    close_overlays(app);
    let state = app.state::<AppState>();
    state.shots.lock().clear();
    if let Ok(rd) = std::fs::read_dir(state.shots_dir()) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            // 只清理整屏截图缓存，保留持久化的裁剪图
            if name.starts_with("shot_") && name.ends_with(".png") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// 开始截图流程（必须在主线程调用）
pub fn start_screenshot_flow(app: &AppHandle, mode: &str) {
    let state = app.state::<AppState>();
    state.log(&format!("开始截图流程 mode={}", mode));
    cleanup_shots(app);

    let monitors = match capture::enum_monitors() {
        Ok(m) => m,
        Err(e) => {
            state.log(&format!("枚举显示器失败：{}", e));
            return;
        }
    };

    let mut shots: Vec<(MonitorInfo, RgbImage)> = Vec::new();
    for m in &monitors {
        match capture::capture_monitor_info(m) {
            Ok((img, backend)) => {
                state.log(&format!("截屏成功 显示器{} 方式={}", m.index, backend));
                shots.push((m.clone(), img));
            }
            Err(e) => state.log(&format!("截屏失败 显示器{}：{}", m.index, e)),
        }
    }
    if shots.is_empty() {
        state.log("截屏失败：没有可用的显示器图像");
        return;
    }

    let session_id: String = uuid::Uuid::new_v4().simple().to_string().chars().take(8).collect();
    // 记录触发截图时的光标位置，让遮罩首帧就能按光标处预探测候选
    let (cursor_x, cursor_y) = app
        .cursor_position()
        .map(|p| (p.x.round() as i32, p.y.round() as i32))
        .unwrap_or((-1, -1));
    let mut files = Vec::new();
    let mut inits: Vec<(String, OverlayInit)> = Vec::new();

    for (m, img) in &shots {
        let file = format!("shot_{}_{}.png", session_id, m.index);
        match capture::encode_png(img) {
            Ok(bytes) => {
                let path = state.shots_dir().join(&file);
                if std::fs::write(&path, bytes).is_ok() {
                    files.push(path);
                } else {
                    state.log(&format!("写入截图缓存失败：{}", file));
                    continue;
                }
            }
            Err(e) => {
                state.log(&format!("编码截图失败：{}", e));
                continue;
            }
        }
        inits.push((
            format!("overlay-{}", m.index),
            OverlayInit {
                session_id: session_id.clone(),
                monitor_index: m.index,
                file,
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
                mode: mode.to_string(),
                cursor_x,
                cursor_y,
            },
        ));
    }

    if inits.is_empty() {
        state.log("截屏失败：没有生成任何遮罩数据");
        return;
    }

    state.shots.lock().insert(
        session_id,
        ShotSession {
            mode: mode.to_string(),
            shots,
            files,
        },
    );

    // 先写入全部显示器的初始化数据，再通知各遮罩窗口按自己的 label 拉取，
    // 避免多显示器广播事件时串窗（副屏显示主屏画面）
    for (label, init) in &inits {
        state.overlay_inits.lock().insert(label.clone(), init.clone());
    }

    for (label, init) in inits {
        // 复用已存在的遮罩窗口：先隐藏，更新截图内容后等页面通知再显示
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.hide();
            let _ = win.set_position(Position::Physical(PhysicalPosition::new(init.x, init.y)));
            let _ = win.set_size(Size::Physical(PhysicalSize::new(init.width, init.height)));
            let _ = win.emit("overlay://init", init);
            continue;
        }
        // 按目标显示器缩放系数换算逻辑尺寸，避免创建后改尺寸造成 WebView 首帧缩放抖动
        let scale = app
            .monitor_from_point(
                init.x as f64 + init.width as f64 / 2.0,
                init.y as f64 + init.height as f64 / 2.0,
            )
            .ok()
            .flatten()
            .map(|m| m.scale_factor())
            .unwrap_or(1.0)
            .max(0.5);
        let built = WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::App("index.html#/overlay".into()),
        )
        .title("LingoSnap 截图")
        .inner_size(init.width as f64 / scale, init.height as f64 / scale)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .visible(false)
        .focused(false)
        .build();
        match built {
            Ok(win) => {
                disable_window_transitions(&win);
                let _ = win.set_position(Position::Physical(PhysicalPosition::new(init.x, init.y)));
                let _ = win.set_size(Size::Physical(PhysicalSize::new(init.width, init.height)));
                // 由遮罩页面加载完截图后调用 overlay_ready 再显示，避免显示瞬间的黑屏/白屏闪烁
                let _ = win.emit("overlay://init", init);
            }
            Err(e) => {
                state.log(&format!("创建框选窗口失败：{}", e));
            }
        }
    }
}

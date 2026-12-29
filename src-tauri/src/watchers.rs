//! 免快捷键划词：剪贴板监听与鼠标松开自动取词（默认关闭，可在设置中开启）

use crate::state::{AppState, PopupInit};
use crate::windows;
use lingo_core::selection;
use std::sync::mpsc;
use std::sync::Mutex as StdMutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// 鼠标钩子回调向工作线程投递事件的发送端（容量 1，避免事件堆积）
static HOOK_TX: OnceLock<StdMutex<Option<mpsc::SyncSender<()>>>> = OnceLock::new();

/// 鼠标按下位置与上次点击信息，用于区分拖选 / 双击 / 普通单击
#[derive(Default)]
struct HookState {
    down: Option<(i32, i32)>,
    last_click: Option<(Instant, i32, i32)>,
}

static HOOK_STATE: OnceLock<StdMutex<HookState>> = OnceLock::new();

/// 启动后台监听线程（只应调用一次）
pub fn start(app: AppHandle) {
    start_clipboard_watch(app.clone());
    start_mouse_select_watch(app);
}

/// 剪贴板监听：开启“复制即翻译”后，复制文本即弹出翻译浮窗
fn start_clipboard_watch(app: AppHandle) {
    std::thread::Builder::new()
        .name("lingo-clipboard-watch".into())
        .spawn(move || {
            let mut clipboard = match arboard::Clipboard::new() {
                Ok(c) => c,
                Err(_) => return,
            };
            // 记录启动时的剪贴板内容，避免把已有内容误当作新复制
            if let Ok(text) = clipboard.get_text() {
                *app.state::<AppState>().last_clipboard.lock() = text.trim().to_string();
            }
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let state = app.state::<AppState>();
                if !state.config.lock().ui.clipboard_watch {
                    continue;
                }
                let Ok(text) = clipboard.get_text() else {
                    continue;
                };
                let trimmed = text.trim().to_string();
                if trimmed.is_empty() || trimmed.chars().count() > 5000 {
                    continue;
                }
                let changed = {
                    let mut last = state.last_clipboard.lock();
                    if *last == trimmed {
                        false
                    } else {
                        *last = trimmed.clone();
                        true
                    }
                };
                if !changed {
                    continue;
                }
                // 主窗口/浮窗处于前台时（本程序内的复制）不打扰
                if selection::foreground_is_self() {
                    continue;
                }
                state.log(&format!(
                    "剪贴板监听触发 字数={}",
                    trimmed.chars().count()
                ));
                windows::show_popup_queued(
                    &app,
                    PopupInit {
                        mode: "selection".into(),
                        text: trimmed,
                        ..Default::default()
                    },
                );
            }
        })
        .ok();
}

/// 鼠标松开监听：开启“选中即翻译”后，拖选文字松手即弹出翻译浮窗
fn start_mouse_select_watch(app: AppHandle) {
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    #[cfg(windows)]
    {
        let _ = HOOK_STATE.set(StdMutex::new(HookState::default()));
        let _ = HOOK_TX.set(StdMutex::new(Some(tx)));
        std::thread::Builder::new()
            .name("lingo-mouse-hook".into())
            .spawn(move || unsafe {
                use ::windows::Win32::UI::WindowsAndMessaging::{
                    DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
                    UnhookWindowsHookEx, MSG, WH_MOUSE_LL,
                };
                let hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
                    Ok(h) => h,
                    Err(_) => return,
                };
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWindowsHookEx(hook);
            })
            .ok();
    }
    #[cfg(not(windows))]
    {
        let _ = tx;
    }
    std::thread::Builder::new()
        .name("lingo-select-watch".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let state = app.state::<AppState>();
                if !state.config.lock().ui.auto_popup_on_select {
                    continue;
                }
                // 等待双击/拖选结束
                std::thread::sleep(Duration::from_millis(120));
                if selection::foreground_is_self() {
                    continue;
                }
                if let Ok(text) = selection::get_selected_text_fast(400) {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    *state.last_clipboard.lock() = trimmed.clone();
                    state.log(&format!(
                        "选中即翻译触发 字数={}",
                        trimmed.chars().count()
                    ));
                    windows::show_popup_queued(
                        &app,
                        PopupInit {
                            mode: "selection".into(),
                            text: trimmed,
                            ..Default::default()
                        },
                    );
                }
            }
        })
        .ok();
}

#[cfg(windows)]
unsafe extern "system" fn mouse_proc(
    code: i32,
    wparam: ::windows::Win32::Foundation::WPARAM,
    lparam: ::windows::Win32::Foundation::LPARAM,
) -> ::windows::Win32::Foundation::LRESULT {
    use ::windows::Win32::Foundation::POINT;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetCursorPos, WM_LBUTTONDOWN, WM_LBUTTONUP,
    };
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                if let Some(st) = HOOK_STATE.get() {
                    if let Ok(mut g) = st.lock() {
                        g.down = Some((pt.x, pt.y));
                    }
                }
            }
        } else if msg == WM_LBUTTONUP {
            // 点击发生在本程序窗口上（例如点击浮窗“关闭”）时绝不触发
            if selection::foreground_is_self() {
                if let Some(st) = HOOK_STATE.get() {
                    if let Ok(mut g) = st.lock() {
                        g.down = None;
                    }
                }
                return CallNextHookEx(None, code, wparam, lparam);
            }
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut fire = false;
            if let Some(st) = HOOK_STATE.get() {
                if let Ok(mut g) = st.lock() {
                    if let Some((dx0, dy0)) = g.down.take() {
                        let dx = pt.x - dx0;
                        let dy = pt.y - dy0;
                        if dx * dx + dy * dy >= 36 {
                            // 拖动超过 6px：视为拖选
                            fire = true;
                            g.last_click = None;
                        } else if let Some((t, lx, ly)) = g.last_click {
                            let near = (pt.x - lx).abs() <= 4 && (pt.y - ly).abs() <= 4;
                            if near && t.elapsed() <= Duration::from_millis(500) {
                                // 同一位置快速两次点击：视为双击选词
                                fire = true;
                                g.last_click = None;
                            } else {
                                g.last_click = Some((Instant::now(), pt.x, pt.y));
                            }
                        } else {
                            // 普通单击：仅记录，不触发
                            g.last_click = Some((Instant::now(), pt.x, pt.y));
                        }
                    }
                }
            }
            if fire {
                if let Some(tx) = HOOK_TX.get() {
                    if let Ok(guard) = tx.lock() {
                        if let Some(tx) = guard.as_ref() {
                            let _ = tx.try_send(());
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

//! 全局快捷键：注册 / 重新注册，以及四种触发动作

use crate::state::{AppState, PopupInit};
use crate::windows;
use std::str::FromStr;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Clone, Copy)]
enum Action {
    Input,
    Selection,
    ScreenshotTranslate,
    ScreenshotOcr,
    ClipboardImage,
    ScreenshotRepeat,
}

/// 应用启动时注册全部快捷键；返回注册失败的告警列表
pub fn register_all(app: &AppHandle) -> Vec<String> {
    reregister(app)
}

/// 暂停全部全局快捷键（托盘菜单可切换）
pub fn pause_all(app: &AppHandle) {
    let state = app.state::<AppState>();
    *state.hotkeys_paused.lock() = true;
    let _ = app.global_shortcut().unregister_all();
    state.log("已暂停全部快捷键");
}

/// 恢复全局快捷键，返回注册失败的告警列表
pub fn resume_all(app: &AppHandle) -> Vec<String> {
    {
        let state = app.state::<AppState>();
        *state.hotkeys_paused.lock() = false;
        state.log("已恢复全部快捷键");
    }
    reregister(app)
}

/// 注销并重新按配置注册全部快捷键；返回注册失败的告警列表
pub fn reregister(app: &AppHandle) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let state = app.state::<AppState>();
    if *state.hotkeys_paused.lock() {
        return Vec::new();
    }
    let hk = state.config.lock().hotkeys.clone();
    let mut warns = Vec::new();

    let items = [
        ("输入翻译", hk.input.clone(), Action::Input),
        ("划词翻译", hk.selection.clone(), Action::Selection),
        ("截图翻译", hk.screenshot_translate.clone(), Action::ScreenshotTranslate),
        ("截图 OCR", hk.screenshot_ocr.clone(), Action::ScreenshotOcr),
        ("剪贴板图片翻译", hk.clipboard_image.clone(), Action::ClipboardImage),
        ("重截上次区域", hk.screenshot_repeat.clone(), Action::ScreenshotRepeat),
    ];

    for (label, accel, action) in items {
        let accel = accel.trim().to_string();
        if accel.is_empty() {
            warns.push(format!("{}快捷键未设置，已跳过", label));
            continue;
        }
        let shortcut = match Shortcut::from_str(&accel) {
            Ok(s) => s,
            Err(e) => {
                warns.push(format!("{}快捷键“{}”格式无效：{}", label, accel, e));
                continue;
            }
        };
        let app_cb = app.clone();
        let res = gs.on_shortcut(shortcut, move |_app, _sc, event| {
            if event.state() == ShortcutState::Pressed {
                let app = app_cb.clone();
                // 回调在事件线程，耗时操作放独立线程，避免阻塞
                std::thread::spawn(move || handle_action(&app, action));
            }
        });
        match res {
            Ok(()) => state.log(&format!("已注册快捷键 {} = {}", label, accel)),
            Err(e) => warns.push(format!(
                "{}快捷键“{}”注册失败（可能被其它程序占用）：{}",
                label, accel, e
            )),
        }
    }
    warns
}

fn handle_action(app: &AppHandle, action: Action) {
    match action {
        Action::Input => {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                windows::show_main(&app2);
                let _ = app2.emit("main://focus-input", ());
            });
        }
        Action::Selection => trigger_selection(app),
        Action::ScreenshotTranslate => {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                windows::start_screenshot_flow(&app2, "screenshot_translate");
            });
        }
        Action::ScreenshotOcr => {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                windows::start_screenshot_flow(&app2, "screenshot_ocr");
            });
        }
        Action::ClipboardImage => {
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::clipboard_image::translate_clipboard_image(app2).await;
            });
        }
        Action::ScreenshotRepeat => {
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                let app3 = app2.clone();
                if let Err(e) =
                    crate::commands::repeat_last_shot_impl(app3, "screenshot_translate".into())
                        .await
                {
                    app2.state::<AppState>()
                        .log(&format!("重截上次区域失败：{}", e));
                }
            });
        }
    }
}

/// 划词翻译：后台线程取选中文本，再回主线程显示浮窗
pub fn trigger_selection(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.log("触发划词翻译");
    let app2 = app.clone();
    std::thread::spawn(move || {
        let init = match lingo_core::selection::get_selected_text() {
            Ok(text) => {
                let state = app2.state::<AppState>();
                state.log(&format!("取词成功 字数={}", text.chars().count()));
                // 同步最近剪贴板，避免剪贴板监听重复触发
                *state.last_clipboard.lock() = text.trim().to_string();
                PopupInit {
                    mode: "selection".into(),
                    text,
                    ..Default::default()
                }
            }
            Err(e) => {
                app2.state::<AppState>().log(&format!("取词失败：{}", e));
                PopupInit {
                    mode: "error".into(),
                    error: Some(e),
                    ..Default::default()
                }
            }
        };
        let app3 = app2.clone();
        let _ = app2.run_on_main_thread(move || windows::show_popup(&app3, init));
    });
}

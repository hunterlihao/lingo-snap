//! 系统托盘：常驻图标与菜单

use crate::state::AppState;
use crate::windows;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

/// 创建托盘图标
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let input = MenuItem::with_id(app, "input", "输入翻译", true, None::<&str>)?;
    let selection = MenuItem::with_id(app, "selection", "划词翻译", true, None::<&str>)?;
    let shot_translate =
        MenuItem::with_id(app, "screenshot_translate", "截图翻译", true, None::<&str>)?;
    let shot_ocr = MenuItem::with_id(app, "screenshot_ocr", "截图 OCR", true, None::<&str>)?;
    let clipboard_image =
        MenuItem::with_id(app, "clipboard_image", "剪贴板图片翻译", true, None::<&str>)?;
    let screenshot_repeat =
        MenuItem::with_id(app, "screenshot_repeat", "重截上次区域", true, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "打开主界面", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
    let pause_item = CheckMenuItem::with_id(
        app,
        "pause_hotkeys",
        "暂停快捷键",
        true,
        false,
        None::<&str>,
    )?;
    let about = MenuItem::with_id(app, "about", "关于", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(
        app,
        &[
            &input,
            &selection,
            &shot_translate,
            &shot_ocr,
            &clipboard_image,
            &screenshot_repeat,
            &sep1,
            &show,
            &settings,
            &pause_item,
            &about,
            &sep2,
            &quit,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
    let pause_cb = pause_item.clone();

    TrayIconBuilder::with_id("lingo-snap-tray")
        .icon(icon)
        .tooltip("LingoSnap")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "input" => {
                windows::show_main(app);
                let _ = app.emit("main://focus-input", ());
            }
            "selection" => crate::hotkey::trigger_selection(app),
            "screenshot_translate" => windows::start_screenshot_flow(app, "screenshot_translate"),
            "screenshot_ocr" => windows::start_screenshot_flow(app, "screenshot_ocr"),
            "clipboard_image" => {
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    crate::clipboard_image::translate_clipboard_image(app2).await;
                });
            }
            "screenshot_repeat" => {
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
            "show" => windows::show_main(app),
            "settings" => {
                windows::show_main(app);
                let _ = app.emit("main://go-settings", ());
            }
            "pause_hotkeys" => {
                let state = app.state::<AppState>();
                let paused = !*state.hotkeys_paused.lock();
                if paused {
                    crate::hotkey::pause_all(app);
                } else {
                    let warns = crate::hotkey::resume_all(app);
                    let state = app.state::<AppState>();
                    for w in &warns {
                        state.log(w);
                    }
                }
                let _ = pause_cb.set_checked(paused);
            }
            "about" => {
                windows::show_main(app);
                let _ = app.emit("main://about", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                windows::show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

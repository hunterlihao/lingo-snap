//! LingoSnap Tauri 壳：插件、协议、状态、托盘、快捷键、命令注册

mod clipboard_image;
mod commands;
mod dialog;
mod hotkey;
mod protocol;
mod state;
mod tray;
mod watchers;
mod window_pick;
mod windows;

use state::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // 单实例：二次启动时唤起主窗口
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show_main(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // 自定义协议 lingo://，供截图遮罩展示截屏图片
        .register_uri_scheme_protocol("lingo", |ctx, request| {
            protocol::handle(ctx.app_handle(), request)
        })
        .setup(|app| {
            // 便携模式：所有数据以 exe 所在目录为根
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            app.manage(AppState::new(exe_dir));

            windows::ensure_main(app.handle());
            windows::prewarm_overlays(app.handle());
            let _ = tray::create(app.handle());
            let warns = hotkey::register_all(app.handle());
            watchers::start(app.handle().clone());

            {
                let state = app.state::<AppState>();
                let expired = commands::prune_expired_history(&state);
                if expired > 0 {
                    state.log(&format!("启动清理过期历史 {} 条", expired));
                }
                let removed = state.clean_orphan_crops();
                if removed > 0 {
                    state.log(&format!("启动清理孤儿截图 {} 张", removed));
                }
                state.log("LingoSnap 启动完成");
                for w in &warns {
                    state.log(w);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::translate_text,
            commands::translate_image,
            commands::cancel_translate,
            commands::list_models,
            commands::test_profile,
            commands::get_selected_text,
            commands::overlay_init,
            commands::overlay_ready,
            commands::finish_selection,
            commands::cancel_screenshot,
            commands::list_history,
            commands::delete_history,
            commands::clear_history,
            commands::toggle_history_favorite,
            commands::export_history,
            commands::hide_popup,
            commands::resize_popup,
            commands::set_popup_pinned,
            commands::show_main,
            commands::get_popup_init,
            commands::copy_text,
            commands::open_config_dir,
            commands::open_logs_dir,
            commands::ocr_languages,
            commands::get_app_info,
            commands::speak,
            commands::stop_speak,
            commands::read_logs,
            commands::export_diagnostics,
            commands::add_glossary,
            commands::pick_candidates_at,
            commands::pick_controls_at,
            commands::repeat_last_shot,
            commands::delete_history_batch,
            commands::list_tts_voices,
            commands::export_config,
            commands::import_config,
            commands::get_usage_stats,
            commands::clear_usage_stats,
            commands::retranslate_crop,
        ])
        .build(tauri::generate_context!())
        .expect("启动 LingoSnap 失败")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                windows::persist_popup_pos(app);
            }
        });
}

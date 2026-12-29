//! lingo:// 自定义协议：只服务 cache/shots 下的白名单 png 文件

use crate::state::AppState;
use std::borrow::Cow;
use tauri::Manager;

/// 处理 lingo:// 请求
pub fn handle<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Cow<'static, [u8]>> {
    let not_found = || {
        tauri::http::Response::builder()
            .status(404)
            .header("Content-Type", "text/plain")
            .body(Cow::Borrowed(&b"not found"[..]))
            .unwrap()
    };

    let name = request.uri().path().trim_start_matches('/').to_string();
    let valid = !name.is_empty()
        && name.len() <= 80
        && name.ends_with(".png")
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
    if !valid {
        return not_found();
    }

    let state = app.state::<AppState>();
    let path = {
        let in_shots = state.shots_dir().join(&name);
        if in_shots.exists() {
            in_shots
        } else {
            state.screenshots_dir().join(&name)
        }
    };
    match std::fs::read(path) {
        Ok(data) => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", "image/png")
            .header("Cache-Control", "no-store")
            .body(Cow::Owned(data))
            .unwrap(),
        Err(_) => not_found(),
    }
}

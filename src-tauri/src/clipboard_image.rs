//! 剪贴板图片翻译：读取剪贴板图片 → 保存裁剪图 → 按视觉优先/OCR 策略弹窗翻译

use crate::commands::resolve_profile;
use crate::state::AppState;
use crate::windows;
use image::RgbImage;
use lingo_core::capture;
use lingo_core::ocr;
use tauri::{AppHandle, Manager};

/// 读取剪贴板中的图片并翻译；失败通过浮窗错误提示
pub async fn translate_clipboard_image(app: AppHandle) {
    let state = app.state::<AppState>();
    let img = tokio::task::spawn_blocking(read_clipboard_rgb).await;
    let cropped = match img {
        Ok(Ok(Some(img))) => img,
        Ok(Ok(None)) => {
            windows::show_popup_queued(
                &app,
                crate::state::PopupInit {
                    mode: "error".into(),
                    error: Some("剪贴板中没有图片".into()),
                    ..Default::default()
                },
            );
            return;
        }
        Ok(Err(e)) => {
            windows::show_popup_queued(
                &app,
                crate::state::PopupInit {
                    mode: "error".into(),
                    error: Some(e),
                    ..Default::default()
                },
            );
            return;
        }
        Err(e) => {
            state.log(&format!("剪贴板图片读取任务失败：{}", e));
            return;
        }
    };

    let cfg = state.config.lock().clone();
    let Some(profile) = resolve_profile(&cfg, None) else {
        windows::show_popup_queued(
            &app,
            crate::state::PopupInit {
                mode: "error".into(),
                error: Some("请先在设置中添加并选择 AI 供应商".into()),
                ..Default::default()
            },
        );
        return;
    };

    let crop_id: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(12)
        .collect();
    let png = match capture::encode_png(&cropped) {
        Ok(p) => p,
        Err(e) => {
            state.log(&format!("剪贴板图片编码失败：{}", e));
            return;
        }
    };
    let crop_file = format!("crop_{}.png", crop_id);
    if let Err(e) = std::fs::write(state.screenshots_dir().join(&crop_file), &png) {
        state.log(&format!("保存剪贴板图片失败：{}", e));
        return;
    }
    state.log(&format!(
        "剪贴板图片翻译 尺寸={}x{}",
        cropped.width(),
        cropped.height()
    ));

    // 视觉优先且可用：直接走视觉
    if cfg.ui.screenshot_vision_first && profile.vision_ready() {
        windows::show_popup_queued(
            &app,
            crate::state::PopupInit {
                mode: "clipboard".into(),
                use_vision: true,
                crop_id: Some(crop_id),
                profile_id: profile.id.clone(),
                ..Default::default()
            },
        );
        return;
    }

    // 先用系统 OCR 取字
    let cropped_for_ocr = cropped.clone();
    let ocr_result =
        tokio::task::spawn_blocking(move || ocr::recognize_image(&cropped_for_ocr)).await;
    match ocr_result {
        Ok(Ok(text)) if !text.trim().is_empty() => {
            windows::show_popup_queued(
                &app,
                crate::state::PopupInit {
                    mode: "clipboard".into(),
                    text: text.clone(),
                    ocr_text: Some(text),
                    crop_id: Some(crop_id),
                    use_vision: false,
                    profile_id: profile.id.clone(),
                    error: None,
                },
            );
        }
        other => {
            if profile.vision_ready() {
                windows::show_popup_queued(
                    &app,
                    crate::state::PopupInit {
                        mode: "clipboard".into(),
                        use_vision: true,
                        crop_id: Some(crop_id),
                        profile_id: profile.id.clone(),
                        ..Default::default()
                    },
                );
            } else {
                let err = match other {
                    Ok(Err(e)) => e,
                    Err(e) => format!("OCR 任务失败：{}", e),
                    _ => "剪贴板图片未识别到文字，请配置视觉模型后重试".into(),
                };
                windows::show_popup_queued(
                    &app,
                    crate::state::PopupInit {
                        mode: "error".into(),
                        error: Some(err),
                        ..Default::default()
                    },
                );
            }
        }
    }
}

/// 读取剪贴板图片并转为 RGB；无图片返回 Ok(None)
fn read_clipboard_rgb() -> Result<Option<RgbImage>, String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败：{}", e))?;
    let img = match clipboard.get_image() {
        Ok(img) => img,
        Err(_) => return Ok(None),
    };
    let w = img.width as u32;
    let h = img.height as u32;
    if w == 0 || h == 0 {
        return Ok(None);
    }
    let mut out = RgbImage::new(w, h);
    let bytes = img.bytes.as_ref();
    for (i, px) in bytes.chunks_exact(4).enumerate() {
        let x = (i as u32) % w;
        let y = (i as u32) / w;
        out.put_pixel(x, y, image::Rgb([px[0], px[1], px[2]]));
    }
    Ok(Some(out))
}

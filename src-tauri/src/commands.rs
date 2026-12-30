//! 前端可调用的 Tauri 命令（错误信息均为中文）

use crate::state::{AppState, OverlayInit, PopupInit};
use crate::windows;
use base64::Engine;
use lingo_core::ai::AiClient;
use lingo_core::capture;
use lingo_core::config::{AppConfig, Profile, ShotRegion};
use lingo_core::history::{self, HistoryItem};
use lingo_core::lang;
use lingo_core::ocr;
use lingo_core::prompt;
use lingo_core::secret;
use lingo_core::selection;
use lingo_core::usage;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub(crate) fn resolve_profile(cfg: &AppConfig, id: Option<&str>) -> Option<Profile> {
    match id {
        Some(pid) if !pid.trim().is_empty() => {
            cfg.profile_by_id(pid).or_else(|| cfg.active_profile()).cloned()
        }
        _ => cfg.active_profile().cloned(),
    }
}

/// 按配置的源语言与文本内容得到实际源语言
fn detect_from(cfg: &AppConfig, text: &str) -> String {
    if cfg.translate.source_lang == "auto" {
        lang::detect(text).to_string()
    } else {
        cfg.translate.source_lang.clone()
    }
}

/// 计算实际目标语言：显式传入优先 > 双向自动 > 配置默认
fn resolve_target(cfg: &AppConfig, req_target: Option<&str>, from: &str) -> String {
    if let Some(t) = req_target.filter(|s| !s.trim().is_empty()) {
        return t.to_string();
    }
    if cfg.translate.bidirectional && cfg.translate.source_lang == "auto" {
        return lang::bidirectional_target(from).to_string();
    }
    cfg.translate.target_lang.clone()
}

/// 组装系统/用户提示词，并返回实际使用的源语言代码
fn build_prompts(cfg: &AppConfig, text: &str, target: &str) -> (String, String, String) {
    let from = detect_from(cfg, text);
    let sys_tpl = prompt::style_system(&cfg.translate.style, &cfg.translate.system_prompt);
    let system = prompt::apply_glossary(
        &prompt::render(&sys_tpl, text, &from, target),
        &cfg.translate.glossary,
    );
    let user = prompt::render(&cfg.translate.user_prompt, text, &from, target);
    (system, user, from)
}

/// 记录一次成功的翻译请求用量并写盘
fn record_usage(st: &AppState, profile: &str, input: &str, output: &str) {
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut stats = st.usage.lock();
    usage::record(&mut stats, &date, profile, input, output);
    if let Err(e) = usage::save(&st.exe_dir, &stats) {
        st.log(&format!("保存用量统计失败：{}", e));
    }
}

/// 视觉模型返回无效内容：空回复、复述提示词，或明确表示看不到图片
fn vision_invalid(text: &str, prompt: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    let p = prompt.trim();
    if !p.is_empty() && (t == p || t.contains(p)) {
        return true;
    }
    let lower = t.to_lowercase();
    ["无法看到", "无法查看", "无法识别图片", "看不到图片", "看不到图像", "请识别图片中的文字", "cannot see", "can't see", "unable to view", "unable to see"]
        .iter()
        .any(|m| lower.contains(m))
}

/// 写入一条历史记录，并清理超限/过期记录所引用的裁剪图
fn push_history(st: &AppState, item: HistoryItem) {
    let cfg = st.config.lock().clone();
    let limit = cfg.ui.history_limit.max(1) as usize;
    let mut items = st.history.lock();
    let mut removed = history::push(&mut items, item, limit);
    if cfg.ui.history_retention_days > 0 {
        let cutoff = chrono::Local::now().timestamp_millis()
            - cfg.ui.history_retention_days as i64 * 86_400_000;
        removed.extend(history::prune_older_than(&mut items, cutoff));
    }
    let _ = history::save(&st.exe_dir, &items);
    let orphans = history::unreferenced_crops(&items, &removed);
    drop(items);
    for name in orphans {
        let _ = std::fs::remove_file(st.screenshots_dir().join(name));
    }
}

/// 启动时清理超过保留天数的历史记录（收藏不清理），返回清理条数
pub(crate) fn prune_expired_history(state: &AppState) -> usize {
    let days = state.config.lock().ui.history_retention_days;
    if days == 0 {
        return 0;
    }
    let cutoff = chrono::Local::now().timestamp_millis() - days as i64 * 86_400_000;
    let mut items = state.history.lock();
    let removed = history::prune_older_than(&mut items, cutoff);
    if removed.is_empty() {
        return 0;
    }
    let _ = history::save(&state.exe_dir, &items);
    let orphans = history::unreferenced_crops(&items, &removed);
    drop(items);
    for name in orphans {
        let _ = std::fs::remove_file(state.screenshots_dir().join(name));
    }
    removed.len()
}


// ============ 配置 ============

#[tauri::command]
pub fn get_config(state: State<AppState>) -> AppConfig {
    state.config.lock().clone()
}

/// 保存配置并重新注册快捷键；返回快捷键注册告警
#[tauri::command]
pub fn save_config(app: AppHandle, state: State<AppState>, cfg: AppConfig) -> Result<Vec<String>, String> {
    let old_autostart = state.config.lock().ui.autostart;
    let new_autostart = cfg.ui.autostart;
    cfg.save(&state.exe_dir)
        .map_err(|e| format!("保存配置失败：{}", e))?;
    *state.config.lock() = cfg;
    let mut warns = crate::hotkey::reregister(&app);
    if old_autostart != new_autostart {
        if let Err(e) = apply_autostart(&state, new_autostart) {
            state.log(&e);
            warns.push(e);
        }
    }
    state.log("配置已保存");
    Ok(warns)
}

// ============ 开机自启 ============

#[cfg(windows)]
fn run_hidden(program: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(program)
        .args(args)
        .creation_flags(0x08000000)
        .output()
}

/// 开机自启：优先计划任务（最高权限，兼容提权 exe），失败回退启动文件夹快捷方式
fn apply_autostart(state: &AppState, enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败：{}", e))?;
        let exe_str = exe.to_string_lossy().to_string();
        if enabled {
            let tr = format!("\"{}\"", exe_str);
            let ok = matches!(
                run_hidden(
                    "schtasks",
                    &["/Create", "/F", "/TN", "LingoSnap", "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST"]
                ),
                Ok(o) if o.status.success()
            );
            if ok {
                state.log("开机自启已通过计划任务注册");
                return Ok(());
            }
            let dir = exe
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let script = format!(
                "$s=(New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Startup')+'\\LingoSnap.lnk');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Save()",
                exe_str.replace('\'', "''"),
                dir.replace('\'', "''"),
            );
            let ok2 = matches!(
                run_hidden("powershell", &["-NoProfile", "-Command", &script]),
                Ok(o) if o.status.success()
            );
            if ok2 {
                state.log("开机自启已通过启动文件夹快捷方式注册");
                Ok(())
            } else {
                Err("设置开机自启失败：计划任务与启动文件夹快捷方式均未成功".into())
            }
        } else {
            let _ = run_hidden("schtasks", &["/Delete", "/F", "/TN", "LingoSnap"]);
            let script = "$p=Join-Path ([Environment]::GetFolderPath('Startup')) 'LingoSnap.lnk'; if(Test-Path $p){Remove-Item $p -Force}";
            let _ = run_hidden("powershell", &["-NoProfile", "-Command", script]);
            state.log("开机自启已关闭");
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (state, enabled);
        Err("当前系统不支持开机自启".into())
    }
}

// ============ 日志与诊断 ============

/// 读取日志末尾 N 行（默认 400）
#[tauri::command]
pub fn read_logs(state: State<AppState>, limit: Option<usize>) -> Result<String, String> {
    let path = state.logs_dir().join("app.log");
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let n = limit.unwrap_or(400).clamp(1, 5000);
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(n);
    Ok(lines[start..].join("\n"))
}

fn mask_key(k: &str) -> String {
    let k = k.trim();
    if k.is_empty() {
        return "（未填写）".into();
    }
    let chars: Vec<char> = k.chars().collect();
    if chars.len() <= 8 {
        return "********".into();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{}****{}", head, tail)
}

/// 导出脱敏诊断信息（用户选择保存位置），返回文件路径；取消返回 None
#[tauri::command]
pub async fn export_diagnostics(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let cfg = state.config.lock().clone();
    let mut out = String::new();
    out.push_str("LingoSnap 诊断信息\n");
    out.push_str(&format!("版本：{}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("系统：{}\n", std::env::consts::OS));
    out.push_str(&format!("程序目录：{}\n", state.exe_dir.to_string_lossy()));
    out.push_str(&format!(
        "导出时间：{}\n\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    ));

    out.push_str("== 供应商 ==\n");
    for p in &cfg.profiles {
        out.push_str(&format!(
            "- {} [{}] {} 模型={} 视觉={} 视觉模型={} Key={}\n",
            p.name,
            match p.protocol {
                lingo_core::config::Protocol::Openai => "openai",
                lingo_core::config::Protocol::Anthropic => "anthropic",
                lingo_core::config::Protocol::Ollama => "ollama",
            },
            p.base_url,
            p.model,
            p.vision,
            p.vision_model,
            mask_key(&p.api_key)
        ));
    }
    out.push_str(&format!("当前供应商：{}\n", cfg.active_profile_id));
    out.push_str(&format!(
        "回退供应商：{}\n",
        if cfg.fallback_profile_id.trim().is_empty() {
            "未启用"
        } else {
            &cfg.fallback_profile_id
        }
    ));

    out.push_str("\n== 翻译设置 ==\n");
    out.push_str(&format!(
        "源语言：{} 目标语言：{} 风格：{} 流式：{} 术语条数：{}\n",
        cfg.translate.source_lang,
        cfg.translate.target_lang,
        cfg.translate.style,
        cfg.translate.stream,
        cfg.translate.glossary.len()
    ));

    out.push_str("\n== 网络 ==\n");
    out.push_str(&format!(
        "代理：{} 超时：{}s 连接超时：{}s 重试：{}\n",
        if cfg.network.proxy.trim().is_empty() {
            "直连"
        } else {
            &cfg.network.proxy
        },
        cfg.network.timeout_secs,
        cfg.network.connect_timeout_secs,
        cfg.network.max_retries
    ));

    out.push_str("\n== 界面 ==\n");
    out.push_str(&format!(
        "主题：{:?} 浮窗宽度：{} 浮窗字号：{} 浮窗位置：{:?}/{:?} 历史上限：{} 关闭行为：{:?}\n",
        cfg.ui.theme,
        cfg.ui.popup_width,
        cfg.ui.popup_font_scale,
        cfg.ui.popup_x,
        cfg.ui.popup_y,
        cfg.ui.history_limit,
        cfg.ui.close_action
    ));
    out.push_str(&format!(
        "复制即翻译：{} 选中即翻译：{} 截图视觉优先：{} 开机自启：{} 已完成引导：{}\n",
        cfg.ui.clipboard_watch,
        cfg.ui.auto_popup_on_select,
        cfg.ui.screenshot_vision_first,
        cfg.ui.autostart,
        cfg.ui.onboarded
    ));

    out.push_str("\n== 快捷键 ==\n");
    out.push_str(&format!(
        "输入翻译：{} 划词翻译：{} 截图翻译：{} 截图 OCR：{}\n",
        cfg.hotkeys.input,
        cfg.hotkeys.selection,
        cfg.hotkeys.screenshot_translate,
        cfg.hotkeys.screenshot_ocr
    ));

    out.push_str("\n== OCR 语言 ==\n");
    out.push_str(&ocr::available_languages().join(", "));

    out.push_str("\n\n== 日志（末尾 300 行）==\n");
    let log_text = std::fs::read_to_string(state.logs_dir().join("app.log")).unwrap_or_default();
    let lines: Vec<&str> = log_text.lines().collect();
    let start = lines.len().saturating_sub(300);
    out.push_str(&lines[start..].join("\n"));

    let name = format!(
        "diagnostics-{}.txt",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let picked = tokio::task::spawn_blocking(move || {
        crate::dialog::pick_save_path(&name, "导出诊断信息", "文本文件", "txt")
    })
    .await
    .map_err(|e| format!("打开保存对话框失败：{}", e))??;
    let Some(path_str) = picked else {
        return Ok(None);
    };
    std::fs::write(&path_str, out).map_err(|e| format!("写入诊断文件失败：{}", e))?;
    state.log(&format!("诊断信息已导出：{}", path_str));
    Ok(Some(path_str))
}

// ============ 翻译事件负载 ============

#[derive(Debug, Clone, Serialize)]
pub struct ChunkPayload {
    pub request_id: String,
    pub delta: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DonePayload {
    pub request_id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorPayload {
    pub request_id: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct TranslateReq {
    pub request_id: String,
    pub text: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub target_lang: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub crop_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ImageReq {
    pub request_id: String,
    pub crop_id: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub target_lang: Option<String>,
    /// 历史记录模式：screenshot | clipboard
    #[serde(default)]
    pub mode: Option<String>,
}

// ============ 翻译 ============

/// 文本翻译：后台流式执行，通过 translate://chunk / done / error 事件推送
#[tauri::command]
pub async fn translate_text(
    app: AppHandle,
    state: State<'_, AppState>,
    req: TranslateReq,
) -> Result<(), String> {
    let text = req.text.trim().to_string();
    if text.is_empty() {
        return Err("请输入要翻译的文本".into());
    }
    let cfg = state.config.lock().clone();
    let profile = resolve_profile(&cfg, req.profile_id.as_deref())
        .ok_or_else(|| "请先在设置中添加并选择 AI 供应商".to_string())?;
    let from = detect_from(&cfg, &text);
    let target = resolve_target(&cfg, req.target_lang.as_deref(), &from);
    let (system, user, from) = build_prompts(&cfg, &text, &target);
    let mode = req.mode.clone().unwrap_or_else(|| "text".into());
    let crop_file = if mode == "text" {
        None
    } else {
        req.crop_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|id| format!("crop_{}.png", id))
    };
    let rid = req.request_id.clone();
    let client = AiClient::with_network(&cfg.network).map_err(|e| e.to_string())?;
    let fallback = if !cfg.fallback_profile_id.trim().is_empty()
        && cfg.fallback_profile_id != profile.id
    {
        cfg.profile_by_id(&cfg.fallback_profile_id).cloned()
    } else {
        None
    };
    state.log(&format!(
        "translate_text rid={} profile={} model={} 字数={}",
        rid,
        profile.name,
        profile.model,
        text.chars().count()
    ));

    let app2 = app.clone();
    let rid2 = rid.clone();
    let cfg2 = cfg.clone();
    let handle = tokio::spawn(async move {
        let app_emit = app2.clone();
        let rid_cb = rid2.clone();
        let emitted = Arc::new(AtomicUsize::new(0));
        let emitted_cb = emitted.clone();
        let mut on_delta = move |d: &str| {
            emitted_cb.fetch_add(d.chars().count(), Ordering::Relaxed);
            let _ = app_emit.emit(
                "translate://chunk",
                ChunkPayload {
                    request_id: rid_cb.clone(),
                    delta: d.to_string(),
                },
            );
        };
        let mut used_profile = profile.clone();
        let mut result = if cfg2.translate.stream {
            client.translate_stream(&profile, &system, &user, &mut on_delta).await
        } else {
            client.translate(&profile, &system, &user).await
        };
        if result.is_err() && emitted.load(Ordering::Relaxed) == 0 {
            if let Some(fb) = &fallback {
                app2.state::<AppState>().log(&format!(
                    "主供应商 {} 失败，回退到 {}",
                    profile.name, fb.name
                ));
                result = if cfg2.translate.stream {
                    client.translate_stream(fb, &system, &user, &mut on_delta).await
                } else {
                    client.translate(fb, &system, &user).await
                };
                used_profile = fb.clone();
            }
        }
        drop(on_delta);
        let st = app2.state::<AppState>();
        st.cancels.lock().remove(&rid2);
        match result {
            Ok(translation) => {
                let _ = app2.emit(
                    "translate://done",
                    DonePayload {
                        request_id: rid2.clone(),
                        text: translation.clone(),
                    },
                );
                st.log(&format!("translate_text 完成 rid={} 字数={}", rid2, translation.chars().count()));
                record_usage(&st, &used_profile.name, &text, &translation);
                let mut item = history::new_item(
                    &mode,
                    &text,
                    &translation,
                    &from,
                    &target,
                    &used_profile.name,
                    None,
                );
                item.crop_file = crop_file;
                push_history(&st, item);
                let _ = app2.emit("history://changed", ());
            }
            Err(e) => {
                st.log(&format!("translate_text 失败 rid={} 错误={}", rid2, e));
                let _ = app2.emit(
                    "translate://error",
                    ErrorPayload {
                        request_id: rid2.clone(),
                        message: e.to_string(),
                    },
                );
            }
        }
    });
    state.cancels.lock().insert(rid, handle.abort_handle());
    Ok(())
}

/// 视觉模型识别截图并翻译（非流式）
#[tauri::command]
pub async fn translate_image(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ImageReq,
) -> Result<(), String> {
    let cfg = state.config.lock().clone();
    let profile = resolve_profile(&cfg, req.profile_id.as_deref())
        .ok_or_else(|| "请先在设置中添加并选择 AI 供应商".to_string())?;
    if !profile.vision_ready() {
        return Err("当前供应商未启用视觉模型".into());
    }
    let req_target = req
        .target_lang
        .clone()
        .filter(|s| !s.trim().is_empty());
    let target = req_target
        .clone()
        .unwrap_or_else(|| cfg.translate.target_lang.clone());
    let hist_mode = req
        .mode
        .clone()
        .filter(|m| m == "clipboard")
        .unwrap_or_else(|| "screenshot".into());
    let crop_id = req.crop_id.clone();
    let crop_file = format!("crop_{}.png", crop_id);
    let file = state.screenshots_dir().join(&crop_file);
    let bytes = std::fs::read(&file).map_err(|e| format!("读取截图失败：{}", e))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let system = prompt::apply_glossary(
        &prompt::render(
            &prompt::style_system(&cfg.translate.style, &cfg.translate.system_prompt),
            "",
            &cfg.translate.source_lang,
            &target,
        ),
        &cfg.translate.glossary,
    );
    let user = format!(
        "请识别图片中的文字，并翻译为{}，只输出译文。",
        prompt::lang_name(&target)
    );
    let rid = req.request_id.clone();
    let client = AiClient::with_network(&cfg.network).map_err(|e| e.to_string())?;
    let fallback = if !cfg.fallback_profile_id.trim().is_empty()
        && cfg.fallback_profile_id != profile.id
    {
        cfg.profile_by_id(&cfg.fallback_profile_id).cloned()
    } else {
        None
    };
    state.log(&format!(
        "translate_image rid={} profile={} 视觉模型={}",
        rid, profile.name, profile.vision_model
    ));

    let app2 = app.clone();
    let rid2 = rid.clone();
    let cfg2 = cfg.clone();
    let hist_mode2 = hist_mode.clone();
    let req_target2 = req_target.clone();
    let handle = tokio::spawn(async move {
        let mut used_profile = profile.clone();
        let mut result = client.translate_image(&profile, &system, &user, &b64).await;
        if result.is_err() {
            if let Some(fb) = &fallback {
                app2.state::<AppState>().log(&format!(
                    "主供应商 {} 视觉失败，回退到 {}",
                    profile.name, fb.name
                ));
                result = client.translate_image(fb, &system, &user, &b64).await;
                used_profile = fb.clone();
            }
        }

        // 视觉模型返回无效内容（复述提示词 / 看不到图片）时，自动回退系统 OCR + 文本翻译
        let maybe_unsupported = matches!(&result, Ok(t) if vision_invalid(t, &user));
        if maybe_unsupported {
            app2.state::<AppState>()
                .log("视觉模型返回异常，回退到系统 OCR + 文本翻译");
            let crop_path = app2
                .state::<AppState>()
                .screenshots_dir()
                .join(format!("crop_{}.png", crop_id));
            let ocr_res = tokio::task::spawn_blocking(move || -> Result<String, String> {
                let img = image::open(&crop_path)
                    .map_err(|e| format!("读取截图失败：{}", e))?
                    .to_rgb8();
                ocr::recognize_image(&img)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            if let Ok(ocr_text) = ocr_res {
                if !ocr_text.trim().is_empty() {
                    let from2_detected = detect_from(&cfg2, &ocr_text);
                    let target2 = resolve_target(&cfg2, req_target2.as_deref(), &from2_detected);
                    let (sys2, usr2, from2) = build_prompts(&cfg2, &ocr_text, &target2);
                    if let Ok(translation) = client.translate(&used_profile, &sys2, &usr2).await {
                        let st = app2.state::<AppState>();
                        st.cancels.lock().remove(&rid2);
                        let _ = app2.emit(
                            "translate://done",
                            DonePayload {
                                request_id: rid2.clone(),
                                text: translation.clone(),
                            },
                        );
                        st.log(&format!(
                            "translate_image OCR 回退完成 rid={} 字数={}",
                            rid2,
                            translation.chars().count()
                        ));
                        record_usage(&st, &used_profile.name, &ocr_text, &translation);
                        let mut item = history::new_item(
                            &hist_mode2,
                            &ocr_text,
                            &translation,
                            &from2,
                            &target2,
                            &used_profile.name,
                            Some(ocr_text.clone()),
                        );
                        item.crop_file = Some(crop_file.clone());
                        push_history(&st, item);
                        let _ = app2.emit("history://changed", ());
                        return;
                    }
                }
            }
        }

        let st = app2.state::<AppState>();
        st.cancels.lock().remove(&rid2);
        match result {
            Ok(translation) => {
                // 回退也未成功时，不要把复述提示词/看不到图片的回复当作译文展示
                if vision_invalid(&translation, &user) {
                    let msg = "视觉模型未返回有效译文，请确认该模型支持图片输入，或在设置中关闭“截图优先走视觉”改用 OCR 翻译".to_string();
                    st.log(&format!("translate_image 失败 rid={} 错误={}", rid2, msg));
                    let _ = app2.emit(
                        "translate://error",
                        ErrorPayload {
                            request_id: rid2.clone(),
                            message: msg,
                        },
                    );
                    return;
                }
                let _ = app2.emit(
                    "translate://done",
                    DonePayload {
                        request_id: rid2.clone(),
                        text: translation.clone(),
                    },
                );
                st.log(&format!("translate_image 完成 rid={} 字数={}", rid2, translation.chars().count()));
                record_usage(&st, &used_profile.name, "", &translation);
                let mut item = history::new_item(
                    &hist_mode2,
                    "（截图）",
                    &translation,
                    &cfg2.translate.source_lang,
                    &target,
                    &used_profile.name,
                    None,
                );
                item.crop_file = Some(crop_file);
                push_history(&st, item);
                let _ = app2.emit("history://changed", ());
            }
            Err(e) => {
                st.log(&format!("translate_image 失败 rid={} 错误={}", rid2, e));
                let _ = app2.emit(
                    "translate://error",
                    ErrorPayload {
                        request_id: rid2.clone(),
                        message: e.to_string(),
                    },
                );
            }
        }
    });
    state.cancels.lock().insert(rid, handle.abort_handle());
    Ok(())
}

/// 取消进行中的翻译请求
#[tauri::command]
pub fn cancel_translate(state: State<AppState>, request_id: String) {
    if let Some(h) = state.cancels.lock().remove(&request_id) {
        h.abort();
    }
}

// ============ 模型与连通性 ============

#[tauri::command]
pub async fn list_models(
    state: State<'_, AppState>,
    profile: Profile,
) -> Result<Vec<String>, String> {
    let net = state.config.lock().network.clone();
    AiClient::with_network(&net)
        .map_err(|e| e.to_string())?
        .list_models(&profile)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_profile(
    state: State<'_, AppState>,
    profile: Profile,
) -> Result<u64, String> {
    let net = state.config.lock().network.clone();
    AiClient::with_network(&net)
        .map_err(|e| e.to_string())?
        .test_connection(&profile)
        .await
        .map_err(|e| e.to_string())
}

// ============ 划词取词 ============

#[tauri::command]
pub async fn get_selected_text() -> Result<String, String> {
    tokio::task::spawn_blocking(selection::get_selected_text)
        .await
        .map_err(|e| format!("取词任务失败：{}", e))?
}

// ============ 截图 ============

#[tauri::command]
pub fn overlay_init(window: tauri::WebviewWindow, state: State<AppState>) -> Result<OverlayInit, String> {
    state
        .overlay_inits
        .lock()
        .get(window.label())
        .cloned()
        .ok_or_else(|| "截图初始化数据不存在".to_string())
}

#[tauri::command]
pub fn get_popup_init(state: State<AppState>) -> Option<PopupInit> {
    state.popup_init.lock().clone()
}

/// 关闭遮罩窗口并清理本次截图会话的整屏缓存
fn close_overlay_session(app: &AppHandle, state: &AppState, session_id: &str) {
    windows::close_overlays(app);
    let mut shots = state.shots.lock();
    if let Some(session) = shots.remove(session_id) {
        for f in session.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// 遮罩页面已渲染好截图，显示遮罩窗口并聚焦
#[tauri::command]
pub fn overlay_ready(window: tauri::WebviewWindow) {
    if !window.label().starts_with("overlay-") {
        return;
    }
    let _ = window.show();
    // 先确保顶层窗口真正切到前台，再让 WebView 内部获得键盘焦点（MoveFocus）
    crate::windows::force_foreground(&window);
    let _ = window.set_focus();
    let _ = window.as_ref().set_focus();
}

/// 裁剪图已保存后：按模式执行 OCR/视觉判定并弹出翻译浮窗。
/// `session_id` 为 Some 时在弹窗前关闭遮罩会话（让遮罩覆盖到 OCR 完成，避免闪屏）。
pub(crate) async fn present_crop(
    app: &AppHandle,
    state: &AppState,
    cropped: image::RgbImage,
    crop_id: String,
    crop_file: String,
    mode: &str,
    session_id: Option<&str>,
) -> Result<(), String> {
    let cfg = state.config.lock().clone();
    let Some(profile) = resolve_profile(&cfg, None) else {
        if let Some(sid) = session_id {
            close_overlay_session(app, state, sid);
        }
        windows::show_popup_queued(
            app,
            PopupInit {
                mode: "error".into(),
                error: Some("请先在设置中添加并选择 AI 供应商".into()),
                ..Default::default()
            },
        );
        return Ok(());
    };

    if mode == "screenshot_ocr" {
        // 先识别再关闭遮罩，避免遮罩关闭到弹窗出现之间露出桌面造成闪屏
        let cropped_for_ocr = cropped;
        let ocr_result =
            tokio::task::spawn_blocking(move || ocr::recognize_image(&cropped_for_ocr))
                .await
                .map_err(|e| format!("OCR 任务失败：{}", e))?;
        let init = match ocr_result {
            Ok(text) => {
                // OCR 结果直接写入历史，便于回看与搜索
                if !text.trim().is_empty() {
                    let mut item = history::new_item(
                        "ocr",
                        &text,
                        "",
                        "auto",
                        "",
                        &profile.name,
                        None,
                    );
                    item.crop_file = Some(crop_file.clone());
                    push_history(state, item);
                    let _ = app.emit("history://changed", ());
                }
                PopupInit {
                    mode: "ocr".into(),
                    text: text.clone(),
                    ocr_text: Some(text),
                    crop_id: Some(crop_id),
                    profile_id: profile.id.clone(),
                    ..Default::default()
                }
            }
            Err(e) => PopupInit {
                mode: "error".into(),
                error: Some(e),
                ..Default::default()
            },
        };
        if let Some(sid) = session_id {
            close_overlay_session(app, state, sid);
        }
        windows::show_popup_queued(app, init);
        return Ok(());
    }

    // 截图翻译：开启“视觉优先”且视觉可用时直接走视觉；否则先用系统 OCR 取字（快且稳定），
    // 识别不到文字且配置了视觉模型时再回退视觉直译
    if cfg.ui.screenshot_vision_first && profile.vision_ready() {
        if let Some(sid) = session_id {
            close_overlay_session(app, state, sid);
        }
        windows::show_popup_queued(
            app,
            PopupInit {
                mode: "screenshot".into(),
                use_vision: true,
                crop_id: Some(crop_id),
                profile_id: profile.id.clone(),
                ..Default::default()
            },
        );
        return Ok(());
    }

    let cropped_for_ocr = cropped;
    let ocr_result = tokio::task::spawn_blocking(move || ocr::recognize_image(&cropped_for_ocr))
        .await
        .map_err(|e| format!("OCR 任务失败：{}", e))?;
    if let Some(sid) = session_id {
        close_overlay_session(app, state, sid);
    }
    match ocr_result {
        Ok(text) if !text.trim().is_empty() => {
            let init = PopupInit {
                mode: "screenshot".into(),
                text: text.clone(),
                ocr_text: Some(text),
                crop_id: Some(crop_id),
                use_vision: false,
                profile_id: profile.id.clone(),
                error: None,
            };
            windows::show_popup_queued(app, init);
        }
        other => {
            if profile.vision_ready() {
                windows::show_popup_queued(
                    app,
                    PopupInit {
                        mode: "screenshot".into(),
                        use_vision: true,
                        crop_id: Some(crop_id),
                        profile_id: profile.id.clone(),
                        ..Default::default()
                    },
                );
            } else {
                let err = other
                    .err()
                    .unwrap_or_else(|| "未识别到文字，请重新框选更清晰的区域".into());
                windows::show_popup_queued(
                    app,
                    PopupInit {
                        mode: "error".into(),
                        error: Some(err),
                        ..Default::default()
                    },
                );
            }
        }
    }
    Ok(())
}

/// 框选完成：裁剪 → 保存裁剪图 → 记录上次区域 → 按模式弹窗（OCR / 翻译）
#[tauri::command]
pub async fn finish_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    monitor_index: usize,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let (cropped, mode) = {
        let shots = state.shots.lock();
        let session = shots
            .get(&session_id)
            .ok_or_else(|| "截图会话不存在".to_string())?;
        let (_, img) = session
            .shots
            .iter()
            .find(|(m, _)| m.index == monitor_index)
            .ok_or_else(|| "未找到该显示器的截图".to_string())?;
        (
            capture::crop_region(img, x, y, width, height)?,
            session.mode.clone(),
        )
    };
    state.log(&format!(
        "框选完成 mode={} 区域=({},{},{},{})",
        mode, x, y, width, height
    ));

    // 记录上次框选区域（用于“重截上次区域”），变化时才写盘
    {
        let region = ShotRegion {
            monitor_index,
            x,
            y,
            width,
            height,
        };
        let mut cfg = state.config.lock().clone();
        if cfg.ui.last_shot_region.as_ref() != Some(&region) {
            cfg.ui.last_shot_region = Some(region);
            match cfg.save(&state.exe_dir) {
                Ok(()) => *state.config.lock() = cfg,
                Err(e) => state.log(&format!("保存上次截图区域失败：{}", e)),
            }
        }
    }

    // 保存裁剪图（供视觉模型读取）
    let crop_id: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(12)
        .collect();
    let png = capture::encode_png(&cropped)?;
    let crop_file = format!("crop_{}.png", crop_id);
    std::fs::write(state.screenshots_dir().join(&crop_file), &png)
        .map_err(|e| format!("保存截图失败：{}", e))?;

    present_crop(&app, &state, cropped, crop_id, crop_file, &mode, Some(&session_id)).await
}

/// 重截上次框选区域（不弹遮罩），`mode` 为 screenshot_translate | screenshot_ocr
pub(crate) async fn repeat_last_shot_impl(app: AppHandle, mode: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    let region = state.config.lock().ui.last_shot_region.clone();
    let Some(region) = region else {
        windows::show_popup_queued(
            &app,
            PopupInit {
                mode: "error".into(),
                error: Some("还没有上次截图区域，请先框选一次截图".into()),
                ..Default::default()
            },
        );
        return Ok(());
    };
    let region2 = region.clone();
    let captured = tokio::task::spawn_blocking(move || -> Result<(image::RgbImage, &'static str), String> {
        let monitors = capture::enum_monitors()?;
        let mon = monitors
            .iter()
            .find(|m| m.index == region2.monitor_index)
            .or_else(|| monitors.iter().find(|m| m.primary))
            .or_else(|| monitors.first())
            .ok_or_else(|| "未检测到显示器".to_string())?;
        let (img, backend) = capture::capture_monitor_info(mon)?;
        let cropped = capture::crop_region(&img, region2.x, region2.y, region2.width, region2.height)
            .map_err(|_| "上次区域已超出屏幕范围，请重新框选".to_string())?;
        Ok((cropped, backend))
    })
    .await
    .map_err(|e| format!("重截任务失败：{}", e))?;

    let (cropped, backend) = match captured {
        Ok(v) => v,
        Err(e) => {
            windows::show_popup_queued(
                &app,
                PopupInit {
                    mode: "error".into(),
                    error: Some(e),
                    ..Default::default()
                },
            );
            return Ok(());
        }
    };
    state.log(&format!(
        "重截上次区域 显示器{} 方式={} 区域=({},{},{},{})",
        region.monitor_index, backend, region.x, region.y, region.width, region.height
    ));
    let crop_id: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(12)
        .collect();
    let png = capture::encode_png(&cropped)?;
    let crop_file = format!("crop_{}.png", crop_id);
    std::fs::write(state.screenshots_dir().join(&crop_file), &png)
        .map_err(|e| format!("保存截图失败：{}", e))?;
    present_crop(&app, &state, cropped, crop_id, crop_file, &mode, None).await
}

/// 重截上次区域命令
#[tauri::command]
pub async fn repeat_last_shot(app: AppHandle, mode: Option<String>) -> Result<(), String> {
    let mode = mode.unwrap_or_else(|| "screenshot_translate".into());
    repeat_last_shot_impl(app, mode).await
}

/// 重新翻译历史记录中的截图（复用原裁剪图，按截图翻译流程弹窗）
#[tauri::command]
pub async fn retranslate_crop(
    app: AppHandle,
    state: State<'_, AppState>,
    crop_file: String,
) -> Result<(), String> {
    let valid = crop_file.starts_with("crop_")
        && crop_file.ends_with(".png")
        && crop_file.len() <= 80
        && !crop_file.contains("..")
        && crop_file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
    if !valid {
        return Err("无效的截图文件名".into());
    }
    let path = state.screenshots_dir().join(&crop_file);
    if !path.exists() {
        return Err("截图文件不存在，可能已被清理".into());
    }
    let crop_id = crop_file
        .trim_start_matches("crop_")
        .trim_end_matches(".png")
        .to_string();
    let path2 = path.clone();
    let cropped = tokio::task::spawn_blocking(move || -> Result<image::RgbImage, String> {
        let img = image::open(&path2).map_err(|e| format!("读取截图失败：{}", e))?;
        Ok(img.to_rgb8())
    })
    .await
    .map_err(|e| format!("读取截图任务失败：{}", e))??;
    state.log(&format!("重新翻译历史截图 {}", crop_file));
    present_crop(&app, &state, cropped, crop_id, crop_file, "screenshot_translate", None).await
}

/// 取消截图：关闭遮罩并清理缓存
#[tauri::command]
pub fn cancel_screenshot(app: AppHandle) {
    windows::cleanup_shots(&app);
}

// ============ 历史 ============

#[tauri::command]
pub fn list_history(state: State<AppState>) -> Vec<HistoryItem> {
    state.history.lock().clone()
}

#[tauri::command]
pub fn delete_history(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    let orphans = {
        let mut items = state.history.lock();
        let removed: Vec<HistoryItem> = items.iter().filter(|i| i.id == id).cloned().collect();
        history::remove(&mut items, &id);
        history::save(&state.exe_dir, &items).map_err(|e| format!("保存历史失败：{}", e))?;
        history::unreferenced_crops(&items, &removed)
    };
    for name in orphans {
        let _ = std::fs::remove_file(state.screenshots_dir().join(name));
    }
    let _ = app.emit("history://changed", ());
    Ok(())
}

/// 批量删除历史记录，返回删除数量
#[tauri::command]
pub fn delete_history_batch(
    app: AppHandle,
    state: State<AppState>,
    ids: Vec<String>,
) -> Result<usize, String> {
    let count = {
        let mut items = state.history.lock();
        let removed = history::remove_many(&mut items, &ids);
        history::save(&state.exe_dir, &items).map_err(|e| format!("保存历史失败：{}", e))?;
        let orphans = history::unreferenced_crops(&items, &removed);
        drop(items);
        for name in orphans {
            let _ = std::fs::remove_file(state.screenshots_dir().join(name));
        }
        removed.len()
    };
    let _ = app.emit("history://changed", ());
    Ok(count)
}

#[tauri::command]
pub fn clear_history(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let orphans = {
        let mut items = state.history.lock();
        let removed: Vec<HistoryItem> = items.clone();
        items.clear();
        history::save(&state.exe_dir, &items).map_err(|e| format!("保存历史失败：{}", e))?;
        history::unreferenced_crops(&items, &removed)
    };
    for name in orphans {
        let _ = std::fs::remove_file(state.screenshots_dir().join(name));
    }
    let _ = app.emit("history://changed", ());
    Ok(())
}

/// 切换某条历史的收藏状态，返回新的状态
#[tauri::command]
pub fn toggle_history_favorite(
    app: AppHandle,
    state: State<AppState>,
    id: String,
) -> Result<bool, String> {
    let favorite = {
        let mut items = state.history.lock();
        let fav = history::toggle_favorite(&mut items, &id)
            .ok_or_else(|| "历史记录不存在".to_string())?;
        history::save(&state.exe_dir, &items).map_err(|e| format!("保存历史失败：{}", e))?;
        fav
    };
    let _ = app.emit("history://changed", ());
    Ok(favorite)
}

/// 把前端筛选后的记录导出为 Markdown / CSV / JSON（用户选择保存位置），返回文件路径；取消返回 None
#[tauri::command]
pub async fn export_history(
    state: State<'_, AppState>,
    items: Vec<HistoryItem>,
    format: Option<String>,
) -> Result<Option<String>, String> {
    let count = items.len();
    let fmt = format.unwrap_or_else(|| "md".into());
    let (content, ext, filter_name) = match fmt.as_str() {
        "csv" => (history::to_csv(&items), "csv", "CSV 表格"),
        "json" => (history::to_json(&items), "json", "JSON"),
        _ => (
            history::to_markdown(&items, |m| {
                match m {
                    "text" => "输入翻译",
                    "selection" => "划词翻译",
                    "screenshot" => "截图翻译",
                    "ocr" => "截图 OCR",
                    "clipboard" => "剪贴板翻译",
                    other => other,
                }
                .to_string()
            }),
            "md",
            "Markdown",
        ),
    };
    let name = format!(
        "history-{}.{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        ext
    );
    let ext_owned = ext.to_string();
    let filter_owned = filter_name.to_string();
    let picked = tokio::task::spawn_blocking(move || {
        crate::dialog::pick_save_path(&name, "导出翻译历史", &filter_owned, &ext_owned)
    })
    .await
    .map_err(|e| format!("打开保存对话框失败：{}", e))??;
    let Some(path_str) = picked else {
        return Ok(None);
    };
    std::fs::write(&path_str, content).map_err(|e| format!("写入导出文件失败：{}", e))?;
    state.log(&format!("历史已导出：{}（{} 条，{}）", path_str, count, fmt));
    Ok(Some(path_str))
}

// ============ 窗口与杂项 ============

#[tauri::command]
pub fn hide_popup(app: AppHandle) {
    windows::persist_popup_pos(&app);
    if let Some(win) = app.get_webview_window(windows::POPUP_LABEL) {
        let _ = win.hide();
    }
}

/// 朗读文本（Windows SAPI），使用配置中的语速与音色
#[tauri::command]
pub async fn speak(state: State<'_, AppState>, text: String) -> Result<(), String> {
    let tts = state.config.lock().tts.clone();
    tokio::task::spawn_blocking(move || lingo_core::tts::speak(&text, tts.rate, &tts.voice))
        .await
        .map_err(|e| format!("朗读任务失败：{}", e))?
}

/// 列出系统可用的朗读音色
#[tauri::command]
pub async fn list_tts_voices() -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(lingo_core::tts::list_voices)
        .await
        .map_err(|e| format!("枚举音色失败：{}", e))?
}

/// 停止朗读
#[tauri::command]
pub async fn stop_speak() -> Result<(), String> {
    tokio::task::spawn_blocking(lingo_core::tts::stop)
        .await
        .map_err(|e| format!("停止朗读失败：{}", e))?
}

/// 浮窗内容高度自适应（逻辑像素）
#[tauri::command]
pub fn resize_popup(app: AppHandle, state: State<AppState>, height: f64) -> Result<(), String> {
    if let Some(win) = app.get_webview_window(windows::POPUP_LABEL) {
        let width = state.config.lock().ui.popup_width.max(320) as f64;
        let h = height.clamp(120.0, 760.0);
        win.set_size(tauri::Size::Logical(tauri::LogicalSize::new(width, h)))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_popup_pinned(state: State<AppState>, pinned: bool) {
    *state.pinned.lock() = pinned;
}

#[tauri::command]
pub fn show_main(app: AppHandle) {
    windows::show_main(&app);
}

#[tauri::command]
pub fn copy_text(state: State<AppState>, text: String) -> Result<(), String> {
    selection::copy_text(&text)?;
    *state.last_clipboard.lock() = text.trim().to_string();
    Ok(())
}

#[tauri::command]
pub fn open_config_dir(state: State<AppState>) -> Result<(), String> {
    open_dir(&state.exe_dir)
}

#[tauri::command]
pub fn open_logs_dir(state: State<AppState>) -> Result<(), String> {
    open_dir(&state.logs_dir())
}

fn open_dir(dir: &std::path::Path) -> Result<(), String> {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("打开目录失败：{}", e))?;
    }
    Ok(())
}

#[tauri::command]
pub fn ocr_languages() -> Vec<String> {
    ocr::available_languages()
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub exe_dir: String,
    pub version: String,
}

#[tauri::command]
pub fn get_app_info(state: State<AppState>) -> AppInfo {
    AppInfo {
        exe_dir: state.exe_dir.to_string_lossy().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

// ============ 术语表 ============

/// 添加/更新一条术语（同原文则更新译文），返回术语总条数
#[tauri::command]
pub fn add_glossary(state: State<AppState>, from: String, to: String) -> Result<usize, String> {
    let from = from.trim().to_string();
    let to = to.trim().to_string();
    if from.is_empty() || to.is_empty() {
        return Err("术语内容不能为空".into());
    }
    let mut cfg = state.config.lock().clone();
    let mut updated = false;
    for g in &mut cfg.translate.glossary {
        if g.from.eq_ignore_ascii_case(&from) {
            g.to = to.clone();
            updated = true;
            break;
        }
    }
    if !updated {
        cfg.translate.glossary.push(lingo_core::config::GlossaryEntry {
            from: from.clone(),
            to: to.clone(),
        });
    }
    cfg.save(&state.exe_dir)
        .map_err(|e| format!("保存配置失败：{}", e))?;
    *state.config.lock() = cfg;
    let total = state.config.lock().translate.glossary.len();
    state.log(&format!(
        "术语表{}：{} → {}（共 {} 条）",
        if updated { "更新" } else { "添加" },
        from,
        to,
        total
    ));
    Ok(total)
}

// ============ 窗口探测 ============

/// 实时探测光标下的窗口/控件候选（由内到外的层级链），用于截图窗口吸附
#[tauri::command]
pub async fn pick_candidates_at(
    state: State<'_, AppState>,
    px: i32,
    py: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
) -> Result<Option<crate::window_pick::PickResult>, String> {
    let (enabled, excludes) = {
        let cfg = state.config.lock();
        (cfg.ui.window_snap, cfg.ui.snap_exclude_procs.clone())
    };
    if !enabled || mon_w <= 0 || mon_h <= 0 {
        return Ok(None);
    }
    let res = tokio::task::spawn_blocking(move || {
        crate::window_pick::pick_candidates_at(px, py, mon_x, mon_y, mon_w, mon_h, &excludes)
    })
    .await
    .map_err(|e| format!("窗口探测失败：{}", e))?;
    Ok(res)
}

/// 异步查询光标处的 UIA 控件候选（由内到外）；超时则拉黑该窗口并返回空，
/// 前端保持快路径的整窗/内容区候选即可
#[tauri::command]
pub async fn pick_controls_at(
    state: State<'_, AppState>,
    px: i32,
    py: i32,
    hwnd: i64,
    content_hwnd: i64,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
) -> Result<Vec<crate::window_pick::PickCandidate>, String> {
    let enabled = state.config.lock().ui.window_snap;
    if !enabled || hwnd == 0 || mon_w <= 0 || mon_h <= 0 {
        return Ok(Vec::new());
    }
    let timeout = std::time::Duration::from_millis(crate::window_pick::CONTROL_TIMEOUT_MS);
    let task = tokio::task::spawn_blocking(move || {
        crate::window_pick::pick_controls_at(px, py, hwnd, content_hwnd, mon_x, mon_y, mon_w, mon_h)
    });
    match tokio::time::timeout(timeout, task).await {
        Ok(Ok(list)) => Ok(list),
        Ok(Err(e)) => Err(format!("控件探测失败：{}", e)),
        Err(_) => {
            crate::window_pick::block_controls(hwnd);
            Ok(Vec::new())
        }
    }
}

// ============ 配置导入导出 ============

/// 导出当前配置（含明文 API Key，便于跨机迁移），返回文件路径；取消返回 None
#[tauri::command]
pub async fn export_config(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let json = {
        let cfg = state.config.lock();
        serde_json::to_string_pretty(&*cfg).map_err(|e| format!("序列化配置失败：{}", e))?
    };
    let name = format!(
        "lingo-snap-config-{}.json",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let picked = tokio::task::spawn_blocking(move || {
        crate::dialog::pick_save_path(&name, "导出配置", "JSON 配置文件", "json")
    })
    .await
    .map_err(|e| format!("打开保存对话框失败：{}", e))??;
    let Some(path_str) = picked else {
        return Ok(None);
    };
    std::fs::write(&path_str, json).map_err(|e| format!("写入配置文件失败：{}", e))?;
    state.log(&format!("配置已导出：{}", path_str));
    Ok(Some(path_str))
}

/// 从 JSON 文件导入配置（覆盖当前配置），返回快捷键注册告警；取消返回 None
#[tauri::command]
pub async fn import_config(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Vec<String>>, String> {
    let picked = tokio::task::spawn_blocking(|| {
        crate::dialog::pick_open_path("导入配置", "JSON 配置文件", "json")
    })
    .await
    .map_err(|e| format!("打开文件对话框失败：{}", e))??;
    let Some(path_str) = picked else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path_str)
        .map_err(|e| format!("读取配置文件失败：{}", e))?;
    let mut cfg: AppConfig = serde_json::from_str(&text)
        .map_err(|e| format!("配置文件格式无效：{}", e))?;
    if cfg.profiles.is_empty() {
        return Err("配置文件缺少供应商信息".into());
    }
    // 兼容明文 Key 与已加密（dpapi:）Key
    for p in &mut cfg.profiles {
        p.api_key = secret::decrypt_key(&p.api_key).unwrap_or_default();
    }
    cfg.save(&state.exe_dir)
        .map_err(|e| format!("保存配置失败：{}", e))?;
    *state.config.lock() = cfg;
    let warns = crate::hotkey::reregister(&app);
    state.log(&format!("配置已导入：{}", path_str));
    let _ = app.emit("config://changed", ());
    Ok(Some(warns))
}

// ============ 用量统计 ============

#[tauri::command]
pub fn get_usage_stats(state: State<AppState>) -> usage::UsageStats {
    state.usage.lock().clone()
}

#[tauri::command]
pub fn clear_usage_stats(state: State<AppState>) -> Result<(), String> {
    {
        let mut stats = state.usage.lock();
        *stats = usage::UsageStats::default();
        usage::save(&state.exe_dir, &stats).map_err(|e| format!("保存用量统计失败：{}", e))?;
    }
    state.log("用量统计已清空");
    Ok(())
}

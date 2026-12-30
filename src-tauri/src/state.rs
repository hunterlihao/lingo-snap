//! 应用全局状态：配置、历史、截图缓存、弹窗初始化数据、取消表

use image::RgbImage;
use lingo_core::capture::MonitorInfo;
use lingo_core::config::AppConfig;
use lingo_core::history::{self, HistoryItem};
use lingo_core::usage::{self, UsageStats};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::task::AbortHandle;

/// 单个日志文件的大小上限（1MB），超过后轮转为 app.log.1
const LOG_MAX_BYTES: u64 = 1_048_576;

/// 日志超过上限时轮转：app.log → app.log.1（覆盖旧的 .1）
pub fn rotate_log_if_needed(logs_dir: &Path) {
    let log_path = logs_dir.join("app.log");
    let too_big = std::fs::metadata(&log_path)
        .map(|m| m.len() > LOG_MAX_BYTES)
        .unwrap_or(false);
    if !too_big {
        return;
    }
    let old_path = logs_dir.join("app.log.1");
    let _ = std::fs::remove_file(&old_path);
    let _ = std::fs::rename(&log_path, &old_path);
}

/// 一次截图会话：每个显示器一张全屏图 + 对应缓存文件
pub struct ShotSession {
    pub mode: String,
    pub shots: Vec<(MonitorInfo, RgbImage)>,
    pub files: Vec<PathBuf>,
}

/// 传给翻译浮窗的初始化数据
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PopupInit {
    /// selection | text | screenshot | ocr | error
    pub mode: String,
    /// 原文（OCR 文本或划词文本）
    pub text: String,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub crop_id: Option<String>,
    #[serde(default)]
    pub use_vision: bool,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// 传给 overlay 框选窗口的初始化数据
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayInit {
    pub session_id: String,
    pub monitor_index: usize,
    /// cache/shots 目录下的文件名
    pub file: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub mode: String,
    /// 截图触发时的全局光标位置（物理像素），用于遮罩首帧预探测
    #[serde(default)]
    pub cursor_x: i32,
    #[serde(default)]
    pub cursor_y: i32,
}

/// 全局状态
pub struct AppState {
    /// exe 所在目录（所有便携数据都落在该目录下）
    pub exe_dir: PathBuf,
    pub config: Mutex<AppConfig>,
    pub history: Mutex<Vec<HistoryItem>>,
    pub shots: Mutex<HashMap<String, ShotSession>>,
    pub overlay_inits: Mutex<HashMap<String, OverlayInit>>,
    pub cancels: Mutex<HashMap<String, AbortHandle>>,
    pub popup_init: Mutex<Option<PopupInit>>,
    pub pinned: Mutex<bool>,
    /// 用户拖动后的浮窗位置（逻辑与物理像素一致，物理像素）
    pub popup_pos: Mutex<Option<(i32, i32)>>,
    /// 程序自动摆放浮窗时写入的位置，用于区分用户拖动
    pub popup_program_pos: Mutex<Option<(i32, i32)>>,
    /// 最近一次由本程序写入/读取的剪贴板文本，用于剪贴板监听去重
    pub last_clipboard: Mutex<String>,
    /// 是否暂停全部全局快捷键（托盘菜单可切换）
    pub hotkeys_paused: Mutex<bool>,
    /// Token 用量统计（data/usage.json）
    pub usage: Mutex<UsageStats>,
}

impl AppState {
    pub fn new(exe_dir: PathBuf) -> Self {
        // 创建便携目录
        let _ = std::fs::create_dir_all(exe_dir.join("data"));
        let _ = std::fs::create_dir_all(exe_dir.join("data").join("screenshots"));
        let _ = std::fs::create_dir_all(exe_dir.join("cache").join("shots"));
        let _ = std::fs::create_dir_all(exe_dir.join("logs"));
        rotate_log_if_needed(&exe_dir.join("logs"));
        let config = AppConfig::load(&exe_dir);
        let history = history::load(&exe_dir);
        let usage = usage::load(&exe_dir);
        let saved_pos = match (config.ui.popup_x, config.ui.popup_y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        };
        Self {
            exe_dir,
            config: Mutex::new(config),
            history: Mutex::new(history),
            shots: Mutex::new(HashMap::new()),
            overlay_inits: Mutex::new(HashMap::new()),
            cancels: Mutex::new(HashMap::new()),
            popup_init: Mutex::new(None),
            pinned: Mutex::new(false),
            popup_pos: Mutex::new(saved_pos),
            popup_program_pos: Mutex::new(None),
            last_clipboard: Mutex::new(String::new()),
            hotkeys_paused: Mutex::new(false),
            usage: Mutex::new(usage),
        }
    }

    pub fn shots_dir(&self) -> PathBuf {
        self.exe_dir.join("cache").join("shots")
    }

    /// 裁剪图持久化目录（data/screenshots），供历史缩略图与视觉模型读取
    pub fn screenshots_dir(&self) -> PathBuf {
        self.exe_dir.join("data").join("screenshots")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.exe_dir.join("logs")
    }

    /// 清理 data/screenshots 下未被历史引用的裁剪图，返回删除数量
    pub fn clean_orphan_crops(&self) -> usize {
        let referenced: Vec<String> = self
            .history
            .lock()
            .iter()
            .filter_map(|i| i.crop_file.clone())
            .collect();
        let mut removed = 0;
        if let Ok(rd) = std::fs::read_dir(self.screenshots_dir()) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("crop_") || !name.ends_with(".png") {
                    continue;
                }
                if !referenced.iter().any(|r| r == &name) {
                    if std::fs::remove_file(entry.path()).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        removed
    }

    /// 追加一条日志到 logs/app.log（超过 1MB 自动轮转为 app.log.1）
    pub fn log(&self, msg: &str) {
        let _ = std::fs::create_dir_all(self.logs_dir());
        rotate_log_if_needed(&self.logs_dir());
        let line = format!(
            "[{}] {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            msg
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.logs_dir().join("app.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

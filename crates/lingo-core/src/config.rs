//! 便携配置：读写 exe 同目录 config.json

use crate::secret;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// AI 接口协议类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// OpenAI 兼容 Chat Completions
    Openai,
    /// Anthropic Messages API
    Anthropic,
    /// Ollama（走 OpenAI 兼容接口）
    Ollama,
}

impl Default for Protocol {
    fn default() -> Self {
        Protocol::Openai
    }
}

/// 一套 AI 供应商配置（BaseURL、Key、模型全部自填）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub vision: bool,
    pub vision_model: String,
    /// 输入单价（元 / 百万 tokens）
    pub input_price: f64,
    /// 输出单价（元 / 百万 tokens）
    pub output_price: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: "OpenAI 兼容".into(),
            protocol: Protocol::Openai,
            base_url: "https://api.openai.com/v1".into(),
            api_key: String::new(),
            model: "gpt-4o-mini".into(),
            temperature: 0.3,
            max_tokens: 335872,
            vision: false,
            vision_model: String::new(),
            input_price: 0.0,
            output_price: 0.0,
        }
    }
}

impl Profile {
    /// 是否具备视觉直译能力（勾选视觉且填写了视觉模型）
    pub fn vision_ready(&self) -> bool {
        self.vision && !self.vision_model.trim().is_empty()
    }
}

/// 术语表条目（原文 → 译文）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GlossaryEntry {
    pub from: String,
    pub to: String,
}

/// 翻译相关设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateSettings {
    pub source_lang: String,
    pub target_lang: String,
    pub system_prompt: String,
    pub user_prompt: String,
    pub stream: bool,
    /// 翻译风格：custom | literal | natural | academic | casual | code_comment
    pub style: String,
    /// 术语表
    pub glossary: Vec<GlossaryEntry>,
    /// 中英双向翻译：源语言自动检测时，中文译为英文，其他语言译为中文
    pub bidirectional: bool,
}

impl Default for TranslateSettings {
    fn default() -> Self {
        Self {
            source_lang: "auto".into(),
            target_lang: "zh-CN".into(),
            system_prompt:
                "你是专业翻译。请把用户输入翻译为{{to}}，保留换行、代码、数字和专有名词，只输出译文。"
                    .into(),
            user_prompt: "{{text}}".into(),
            stream: true,
            style: "custom".into(),
            glossary: Vec::new(),
            bidirectional: false,
        }
    }
}

/// 网络相关设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// 代理地址，如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080；为空表示直连
    pub proxy: String,
    /// 请求总超时（秒）
    pub timeout_secs: u32,
    /// 连接超时（秒）
    pub connect_timeout_secs: u32,
    /// 网络错误 / 429 / 5xx 时的重试次数
    pub max_retries: u32,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            proxy: String::new(),
            timeout_secs: 120,
            connect_timeout_secs: 15,
            max_retries: 1,
        }
    }
}

/// 全局快捷键（Tauri Accelerator 字符串）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub selection: String,
    pub screenshot_translate: String,
    pub screenshot_ocr: String,
    pub input: String,
    /// 剪贴板图片翻译
    pub clipboard_image: String,
    /// 重截上次区域
    pub screenshot_repeat: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            selection: "Alt+D".into(),
            screenshot_translate: "Alt+W".into(),
            screenshot_ocr: "Alt+O".into(),
            input: "Alt+Q".into(),
            clipboard_image: "Alt+I".into(),
            screenshot_repeat: "Alt+Shift+X".into(),
        }
    }
}

/// 截图相关设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// 未单独使用：视觉模型可用时自动优先走视觉直译（由 Profile.vision 决定）
    pub vision_first: bool,
}

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self { vision_first: false }
    }
}

/// 点击主窗口关闭按钮后的行为
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    /// 隐藏到系统托盘继续后台运行
    Tray,
    /// 彻底退出程序
    Exit,
}

impl Default for CloseAction {
    fn default() -> Self {
        CloseAction::Tray
    }
}

/// 界面主题
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

impl Default for ThemeMode {
    fn default() -> Self {
        ThemeMode::Light
    }
}

/// 上次框选区域（物理像素，相对该显示器左上角）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ShotRegion {
    pub monitor_index: usize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// 语音朗读设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TtsSettings {
    /// SAPI 语速 -10 ~ 10，默认 0
    pub rate: i32,
    /// 语音名称（SAPI 描述），空表示系统默认
    pub voice: String,
}

impl Default for TtsSettings {
    fn default() -> Self {
        Self {
            rate: 0,
            voice: String::new(),
        }
    }
}

/// 界面相关设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub popup_width: u32,
    pub hide_on_blur: bool,
    pub history_limit: u32,
    pub close_action: CloseAction,
    pub theme: ThemeMode,
    /// 浮窗字号缩放（0.8 ~ 1.4）
    pub popup_font_scale: f32,
    /// 浮窗上次位置（物理像素）
    pub popup_x: Option<i32>,
    pub popup_y: Option<i32>,
    /// 复制即翻译（监听剪贴板）
    pub clipboard_watch: bool,
    /// 选中即翻译（全局鼠标钩子）
    pub auto_popup_on_select: bool,
    /// 开机自启
    pub autostart: bool,
    /// 是否已完成首次配置向导
    pub onboarded: bool,
    /// 截图翻译是否优先使用视觉模型（默认 OCR 优先）
    pub screenshot_vision_first: bool,
    /// 上次框选区域（用于“重截上次区域”）
    pub last_shot_region: Option<ShotRegion>,
    /// 划词翻译浮窗是否跟随鼠标位置弹出（忽略上次记忆位置）
    pub popup_near_cursor: bool,
    /// 历史记录保留天数（0 表示永久保留；收藏记录不清理）
    pub history_retention_days: u32,
    /// 截图时自动吸附窗口/控件
    pub window_snap: bool,
    /// 窗口吸附排除的进程名（如 chrome.exe、code）
    pub snap_exclude_procs: Vec<String>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            popup_width: 460,
            hide_on_blur: true,
            history_limit: 200,
            close_action: CloseAction::Tray,
            theme: ThemeMode::Light,
            popup_font_scale: 1.0,
            popup_x: None,
            popup_y: None,
            clipboard_watch: false,
            auto_popup_on_select: false,
            autostart: false,
            onboarded: false,
            screenshot_vision_first: false,
            last_shot_region: None,
            popup_near_cursor: false,
            history_retention_days: 0,
            window_snap: true,
            snap_exclude_procs: Vec::new(),
        }
    }
}

/// 应用总配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub active_profile_id: String,
    pub profiles: Vec<Profile>,
    pub translate: TranslateSettings,
    pub hotkeys: Hotkeys,
    pub screenshot: ScreenshotSettings,
    pub ui: UiSettings,
    /// 主供应商失败时的回退供应商 id（空表示不启用）
    pub fallback_profile_id: String,
    pub network: NetworkSettings,
    /// 语音朗读设置
    pub tts: TtsSettings,
}

impl Default for AppConfig {
    fn default() -> Self {
        let first = Profile::default();
        Self {
            version: 2,
            active_profile_id: first.id.clone(),
            profiles: vec![first],
            translate: TranslateSettings::default(),
            hotkeys: Hotkeys::default(),
            screenshot: ScreenshotSettings::default(),
            ui: UiSettings::default(),
            fallback_profile_id: String::new(),
            network: NetworkSettings::default(),
            tts: TtsSettings::default(),
        }
    }
}

impl AppConfig {
    /// 配置文件路径：exe 同目录 config.json
    pub fn config_path(exe_dir: &Path) -> PathBuf {
        exe_dir.join("config.json")
    }

    /// 读取配置；不存在则写入默认配置；损坏则备份后回到默认；磁盘上的 API Key 会解密为明文
    pub fn load(exe_dir: &Path) -> Self {
        let path = Self::config_path(exe_dir);
        match fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<AppConfig>(&s) {
                Ok(mut cfg) => {
                    for p in &mut cfg.profiles {
                        p.api_key = secret::decrypt_key(&p.api_key).unwrap_or_default();
                    }
                    cfg
                }
                Err(_) => {
                    let _ = fs::copy(&path, exe_dir.join("config.broken.json"));
                    let cfg = Self::default();
                    let _ = cfg.save(exe_dir);
                    cfg
                }
            },
            Err(_) => {
                let cfg = Self::default();
                let _ = cfg.save(exe_dir);
                cfg
            }
        }
    }

    /// 保存配置（磁盘上的 API Key 使用 DPAPI 加密）
    pub fn save(&self, exe_dir: &Path) -> std::io::Result<()> {
        let mut out = self.clone();
        for p in &mut out.profiles {
            p.api_key = secret::encrypt_key(&p.api_key);
        }
        let s = serde_json::to_string_pretty(&out).unwrap_or_else(|_| "{}".into());
        fs::write(Self::config_path(exe_dir), s)
    }

    /// 当前生效的供应商（找不到时退回第一个）
    pub fn active_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile_id)
            .or_else(|| self.profiles.first())
    }

    /// 按 id 查找供应商
    pub fn profile_by_id(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_roundtrip() {
        let cfg = AppConfig::default();
        let s = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(back.version, 2);
        assert_eq!(back.profiles.len(), 1);
        assert_eq!(back.profiles[0].id, cfg.profiles[0].id);
        assert_eq!(back.hotkeys.selection, "Alt+D");
        assert_eq!(back.translate.target_lang, "zh-CN");
        assert_eq!(back.ui.close_action, CloseAction::Tray);
        assert_eq!(back.ui.theme, ThemeMode::Light);
        assert_eq!(back.ui.popup_font_scale, 1.0);
        assert_eq!(back.ui.popup_x, None);
        assert!(!back.ui.clipboard_watch);
        assert!(!back.ui.auto_popup_on_select);
        assert!(!back.ui.autostart);
        assert!(!back.ui.onboarded);
        assert!(!back.ui.screenshot_vision_first);
        assert_eq!(back.translate.style, "custom");
        assert!(back.translate.glossary.is_empty());
        assert_eq!(back.fallback_profile_id, "");
        assert_eq!(back.network.timeout_secs, 120);
        assert!(back.active_profile().is_some());
        assert!(!back.translate.bidirectional);
        assert_eq!(back.hotkeys.clipboard_image, "Alt+I");
        assert_eq!(back.hotkeys.screenshot_repeat, "Alt+Shift+X");
        assert_eq!(back.ui.last_shot_region, None);
        assert!(!back.ui.popup_near_cursor);
        assert_eq!(back.ui.history_retention_days, 0);
        assert!(back.ui.window_snap);
        assert!(back.ui.snap_exclude_procs.is_empty());
        assert_eq!(back.tts.rate, 0);
        assert_eq!(back.tts.voice, "");
        assert_eq!(back.profiles[0].input_price, 0.0);
        assert_eq!(back.profiles[0].output_price, 0.0);
    }

    #[test]
    fn partial_json_uses_defaults() {
        let cfg: AppConfig = serde_json::from_str(r#"{"version":2}"#).unwrap();
        assert_eq!(cfg.version, 2);
        // 缺省字段回落到默认配置（内置一套示例供应商）
        assert_eq!(cfg.profiles.len(), 1);
        assert!(cfg.active_profile().is_some());
        assert_eq!(cfg.hotkeys.input, "Alt+Q");
        assert_eq!(cfg.ui.popup_width, 460);
        assert!(cfg.translate.stream);
        assert_eq!(cfg.ui.theme, ThemeMode::Light);
        assert_eq!(cfg.network.max_retries, 1);
    }

    #[test]
    fn theme_and_network_serde() {
        let mut cfg = AppConfig::default();
        cfg.ui.theme = ThemeMode::Dark;
        cfg.translate.style = "literal".into();
        cfg.translate.glossary.push(GlossaryEntry {
            from: "fox".into(),
            to: "狐狸".into(),
        });
        cfg.network.proxy = "http://127.0.0.1:7890".into();
        let v = serde_json::to_value(&cfg).unwrap();
        assert_eq!(v["ui"]["theme"], "dark");
        assert_eq!(v["translate"]["style"], "literal");
        assert_eq!(v["translate"]["glossary"][0]["from"], "fox");
        assert_eq!(v["network"]["proxy"], "http://127.0.0.1:7890");
        let back: AppConfig = serde_json::from_value(v).unwrap();
        assert_eq!(back.ui.theme, ThemeMode::Dark);
        assert_eq!(back.translate.glossary.len(), 1);
    }

    #[test]
    fn vision_ready_requires_model() {
        let mut p = Profile::default();
        assert!(!p.vision_ready());
        p.vision = true;
        assert!(!p.vision_ready());
        p.vision_model = "qwen-vl-max".into();
        assert!(p.vision_ready());
    }

    #[test]
    fn profile_serde_protocol_lowercase() {
        let p = Profile {
            protocol: Protocol::Anthropic,
            ..Profile::default()
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["protocol"], "anthropic");
        let back: Profile = serde_json::from_value(v).unwrap();
        assert_eq!(back.protocol, Protocol::Anthropic);
    }

    #[test]
    fn save_encrypts_key_on_disk() {
        let dir = std::env::temp_dir().join(format!("lingo-cfg-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let mut cfg = AppConfig::default();
        cfg.profiles[0].api_key = "sk-test-123456".into();
        cfg.ui.last_shot_region = Some(ShotRegion {
            monitor_index: 1,
            x: 10,
            y: 20,
            width: 100,
            height: 50,
        });
        cfg.tts.rate = 3;
        cfg.tts.voice = "Microsoft Huihui".into();
        cfg.save(&dir).unwrap();

        let disk = fs::read_to_string(AppConfig::config_path(&dir)).unwrap();
        assert!(!disk.contains("sk-test-123456"), "磁盘配置不应包含明文 Key");
        #[cfg(windows)]
        assert!(disk.contains("dpapi:"), "磁盘配置应使用 DPAPI 加密");
        // 内存中的配置保持明文
        assert_eq!(cfg.profiles[0].api_key, "sk-test-123456");

        let back = AppConfig::load(&dir);
        assert_eq!(back.profiles[0].api_key, "sk-test-123456");
        assert_eq!(back.ui.last_shot_region, cfg.ui.last_shot_region);
        assert_eq!(back.tts.rate, 3);
        assert_eq!(back.tts.voice, "Microsoft Huihui");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_plaintext_key_still_loads() {
        let dir = std::env::temp_dir().join(format!("lingo-cfg-legacy-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::default();
        let mut v = serde_json::to_value(&cfg).unwrap();
        v["profiles"][0]["api_key"] = serde_json::json!("sk-legacy-key");
        fs::write(AppConfig::config_path(&dir), serde_json::to_string(&v).unwrap()).unwrap();
        let back = AppConfig::load(&dir);
        assert_eq!(back.profiles[0].api_key, "sk-legacy-key");
        let _ = fs::remove_dir_all(&dir);
    }
}

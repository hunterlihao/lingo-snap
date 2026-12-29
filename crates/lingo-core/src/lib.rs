//! LingoSnap 核心逻辑库：配置、历史、提示词、AI 客户端、截屏、OCR、划词取词。
//! 不依赖 Tauri，可单独做单元测试。

pub mod ai;
pub mod capture;
pub mod config;
pub mod history;
pub mod lang;
pub mod ocr;
pub mod prompt;
pub mod secret;
pub mod selection;
pub mod tts;
pub mod usage;

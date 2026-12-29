//! Windows 系统 OCR（Windows.Media.Ocr），离线、零额外体积依赖

use image::RgbImage;

/// 判断字符是否属于 CJK 字符区（中文/日文/韩文/全角标点），拼接时不加空格
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F
        | 0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFF00..=0xFFEF
        | 0x20000..=0x2FA1F)
}

/// 两个词之间是否需要空格
fn needs_space(last: char, first: char) -> bool {
    if is_cjk(last) || is_cjk(first) {
        return false;
    }
    // 词首是标点时不留空格
    if matches!(first, ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%') {
        return false;
    }
    // 词尾是左括号或连接符时不加空格
    if matches!(last, '(' | '[' | '{' | '-' | '/' | '\'') {
        return false;
    }
    true
}

/// 同一行内多个词的拼接
pub fn join_words(words: &[String]) -> String {
    let mut out = String::new();
    for w in words {
        let w = w.trim();
        if w.is_empty() {
            continue;
        }
        if let (Some(last), Some(first)) = (out.chars().last(), w.chars().next()) {
            if needs_space(last, first) {
                out.push(' ');
            }
        }
        out.push_str(w);
    }
    out
}

/// 多行 OCR 结果拼接（每行一个换行符）
pub fn assemble_lines(lines: &[Vec<String>]) -> String {
    lines
        .iter()
        .map(|row| join_words(row))
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn join_english_with_spaces() {
        assert_eq!(join_words(&v(&["Hello", "world", "!"])), "Hello world!");
    }

    #[test]
    fn join_chinese_without_spaces() {
        assert_eq!(join_words(&v(&["你", "好", "世界"])), "你好世界");
    }

    #[test]
    fn join_mixed() {
        assert_eq!(join_words(&v(&["使用", "Rust", "开发"])), "使用Rust开发");
        assert_eq!(join_words(&v(&["(hello", "world)"])), "(hello world)");
    }

    #[test]
    fn assemble_multi_lines() {
        let lines = vec![
            v(&["Hello", "world"]),
            v(&["第二", "行"]),
            v(&[]),
        ];
        assert_eq!(assemble_lines(&lines), "Hello world\n第二行");
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;

    fn create_engine() -> Result<OcrEngine, String> {
        if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
            return Ok(engine);
        }
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(size) = list.Size() {
                for i in 0..size {
                    if let Ok(lang) = list.GetAt(i) {
                        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                            return Ok(engine);
                        }
                    }
                }
            }
        }
        Err("系统未安装可用的 OCR 语言包。请打开 Windows 设置 → 时间和语言 → 语言和区域，添加“中文(简体)”或“English”，并在该语言的“语言选项”中安装“光学字符识别(OCR)”功能。".into())
    }

    /// 列出系统可用的 OCR 语言标签
    pub fn available_languages() -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(size) = list.Size() {
                for i in 0..size {
                    if let Ok(lang) = list.GetAt(i) {
                        if let Ok(tag) = lang.LanguageTag() {
                            out.push(tag.to_string());
                        }
                    }
                }
            }
        }
        out
    }

    /// 用 Windows 系统 OCR 识别图片
    pub fn recognize_image(img: &RgbImage) -> Result<String, String> {
        let (w0, h0) = (img.width(), img.height());
        if w0 == 0 || h0 == 0 {
            return Err("图片尺寸为空".into());
        }
        let engine = create_engine()?;
        let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(64);

        // 小尺寸裁剪先放大，提升小字号 / 窄区域的识别率
        let upscaled = if w0.max(h0) < 200 {
            let scale = (200.0 / w0.max(h0) as f32).ceil().clamp(2.0, 4.0);
            let nw = ((w0 as f32 * scale).round() as u32).max(1);
            let nh = ((h0 as f32 * scale).round() as u32).max(1);
            Some(image::imageops::resize(
                img,
                nw,
                nh,
                image::imageops::FilterType::Lanczos3,
            ))
        } else {
            None
        };
        let img = upscaled.as_ref().unwrap_or(img);
        let (w, h) = (img.width(), img.height());

        // 超过系统上限时等比缩小
        let resized;
        let source: &RgbImage = if w > max_dim || h > max_dim {
            let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
            let nw = ((w as f32 * scale).round() as u32).max(1);
            let nh = ((h as f32 * scale).round() as u32).max(1);
            resized = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle);
            &resized
        } else {
            img
        };
        let (sw, sh) = (source.width(), source.height());

        // RGB -> BGRA8
        let mut bgra = Vec::with_capacity((sw * sh * 4) as usize);
        for px in source.pixels() {
            bgra.push(px[2]);
            bgra.push(px[1]);
            bgra.push(px[0]);
            bgra.push(255);
        }
        let buffer = CryptographicBuffer::CreateFromByteArray(&bgra)
            .map_err(|e| format!("创建图像缓冲失败：{}", e.message()))?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            sw as i32,
            sh as i32,
        )
        .map_err(|e| format!("创建位图失败：{}", e.message()))?;
        let result = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("OCR 调用失败：{}", e.message()))?
            .join()
            .map_err(|e| format!("OCR 识别失败：{}", e.message()))?;
        let lines = result
            .Lines()
            .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
        let line_count = lines
            .Size()
            .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for i in 0..line_count {
            let line = lines
                .GetAt(i)
                .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
            let words = line
                .Words()
                .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
            let word_count = words
                .Size()
                .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
            let mut row = Vec::new();
            for j in 0..word_count {
                let word = words
                    .GetAt(j)
                    .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?;
                let text = word
                    .Text()
                    .map_err(|e| format!("读取 OCR 结果失败：{}", e.message()))?
                    .to_string();
                if !text.trim().is_empty() {
                    row.push(text);
                }
            }
            rows.push(row);
        }
        let text = assemble_lines(&rows);
        if text.trim().is_empty() {
            return Err("未识别到文字，请重新框选更清晰的区域".into());
        }
        Ok(text)
    }
}

#[cfg(windows)]
pub use imp::{available_languages, recognize_image};

#[cfg(not(windows))]
pub fn available_languages() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn recognize_image(_img: &RgbImage) -> Result<String, String> {
    Err("当前平台不支持 Windows 系统 OCR".into())
}

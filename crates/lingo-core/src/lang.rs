//! 轻量语言检测：按字符脚本粗略判断原文语言（用于历史记录 from 字段）

/// 返回语言代码：zh-CN / ja / ko / ru / en / auto
pub fn detect(text: &str) -> &'static str {
    let mut kana = 0u32;
    let mut hangul = 0u32;
    let mut han = 0u32;
    let mut cyr = 0u32;
    let mut latin = 0u32;
    let mut other = 0u32;

    for c in text.chars() {
        if c.is_whitespace() || c.is_ascii_digit() || c.is_ascii_punctuation() {
            continue;
        }
        let u = c as u32;
        if (0x3040..=0x30FF).contains(&u) {
            kana += 1;
        } else if (0xAC00..=0xD7AF).contains(&u) || (0x1100..=0x11FF).contains(&u) {
            hangul += 1;
        } else if (0x4E00..=0x9FFF).contains(&u) || (0x3400..=0x4DBF).contains(&u) {
            han += 1;
        } else if (0x0400..=0x04FF).contains(&u) {
            cyr += 1;
        } else if c.is_ascii_alphabetic() || (0x00C0..=0x024F).contains(&u) {
            latin += 1;
        } else {
            other += 1;
        }
    }

    if kana + hangul + han + cyr + latin + other == 0 {
        return "auto";
    }
    if kana > 0 && kana * 3 >= han {
        return "ja";
    }
    if hangul > 0 && hangul * 2 >= han {
        return "ko";
    }
    // CJK 单字信息量高，按 5 倍权重与拉丁/西里尔字母比较
    if han > 0 && han * 5 >= latin.max(cyr) {
        return "zh-CN";
    }
    if cyr > 0 && cyr >= latin {
        return "ru";
    }
    if latin > 0 {
        return "en";
    }
    "auto"
}

/// 双向翻译目标语言：源为中文 → 英文；其余语言 → 简体中文
pub fn bidirectional_target(from: &str) -> &'static str {
    if from.starts_with("zh") {
        "en"
    } else {
        "zh-CN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        assert_eq!(detect("Hello world"), "en");
        assert_eq!(detect("你好世界"), "zh-CN");
        assert_eq!(detect("こんにちは世界"), "ja");
        assert_eq!(detect("안녕하세요"), "ko");
        assert_eq!(detect("Привет мир"), "ru");
        assert_eq!(detect("   "), "auto");
        assert_eq!(detect("123 !?"), "auto");
    }

    #[test]
    fn detects_mixed_text() {
        assert_eq!(detect("你好，Hello world"), "zh-CN");
        assert_eq!(detect("The quick brown fox 跳过了"), "en");
    }

    #[test]
    fn bidirectional_targets() {
        assert_eq!(bidirectional_target("zh-CN"), "en");
        assert_eq!(bidirectional_target("zh-TW"), "en");
        assert_eq!(bidirectional_target("en"), "zh-CN");
        assert_eq!(bidirectional_target("ja"), "zh-CN");
        assert_eq!(bidirectional_target("auto"), "zh-CN");
    }
}

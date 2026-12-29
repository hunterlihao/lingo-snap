//! 提示词模板渲染、翻译风格预设与术语表注入

use crate::config::GlossaryEntry;

/// 翻译风格预设（id, 系统提示词模板）；custom 表示使用用户自定义提示词
pub const STYLES: &[(&str, &str)] = &[
    ("custom", ""),
    (
        "literal",
        "你是专业翻译。请将用户输入忠实直译为{{to}}，不增删、不解释，保留换行、代码与数字，只输出译文。",
    ),
    (
        "natural",
        "你是专业翻译。请将用户输入自然流畅地翻译为{{to}}，符合目标语言表达习惯，保留换行、代码与数字，只输出译文。",
    ),
    (
        "academic",
        "你是专业翻译。请以严谨的学术风格将用户输入翻译为{{to}}，术语准确、表达客观，保留换行、代码与数字，只输出译文。",
    ),
    (
        "casual",
        "你是专业翻译。请用口语化、轻松自然的语气将用户输入翻译为{{to}}，保留换行、代码与数字，只输出译文。",
    ),
    (
        "code_comment",
        "你是资深工程师。请将用户输入翻译为{{to}}的代码注释风格，简洁准确、保留标识符与代码原样，只输出译文。",
    ),
];

/// 常见语言代码的中文/本地名称
pub fn lang_name(code: &str) -> &str {
    match code {
        "zh-CN" | "zh" => "简体中文",
        "zh-TW" => "繁體中文",
        "en" => "English",
        "ja" => "日本語",
        "ko" => "한국어",
        "fr" => "Français",
        "de" => "Deutsch",
        "es" => "Español",
        "ru" => "Русский",
        "it" => "Italiano",
        "pt" => "Português",
        "ar" => "العربية",
        "th" => "ไทย",
        "vi" => "Tiếng Việt",
        "tr" => "Türkçe",
        "nl" => "Nederlands",
        "pl" => "Polski",
        "id" => "Bahasa Indonesia",
        "hi" => "हिन्दी",
        "auto" => "自动检测",
        other => other,
    }
}

/// 根据风格返回系统提示词模板；custom 或未知风格回落到自定义提示词
pub fn style_system(style: &str, custom_prompt: &str) -> String {
    if style.trim().is_empty() || style == "custom" {
        return custom_prompt.to_string();
    }
    STYLES
        .iter()
        .find(|(id, _)| *id == style)
        .map(|(_, tpl)| tpl.to_string())
        .unwrap_or_else(|| custom_prompt.to_string())
}

/// 把术语表追加到系统提示词末尾（过滤空项，最多 50 条）
pub fn apply_glossary(system: &str, glossary: &[GlossaryEntry]) -> String {
    let entries: Vec<(&str, &str)> = glossary
        .iter()
        .filter_map(|e| {
            let from = e.from.trim();
            let to = e.to.trim();
            if from.is_empty() || to.is_empty() {
                None
            } else {
                Some((from, to))
            }
        })
        .take(50)
        .collect();
    if entries.is_empty() {
        return system.to_string();
    }
    let mut out = system.trim_end().to_string();
    out.push_str("\n\n术语表（以下译法必须严格遵守）：\n");
    for (from, to) in entries {
        out.push_str(&format!("{} → {}\n", from, to));
    }
    out.trim_end().to_string()
}

/// 渲染模板：支持 {{text}}、{{from}}、{{to}} 占位符
/// 先替换语言占位符，最后替换 {{text}}，避免原文里的占位符被二次替换
pub fn render(tpl: &str, text: &str, from_code: &str, to_code: &str) -> String {
    tpl.replace("{{from}}", lang_name(from_code))
        .replace("{{to}}", lang_name(to_code))
        .replace("{{text}}", text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_all_placeholders() {
        let out = render("把{{from}}的{{text}}翻译为{{to}}", "你好", "zh-CN", "en");
        assert_eq!(out, "把简体中文的你好翻译为English");
    }

    #[test]
    fn render_keeps_text_placeholders() {
        // 原文里包含模板占位符时不应被替换
        let out = render("{{to}}|{{text}}", "保留{{to}}原样", "auto", "en");
        assert_eq!(out, "English|保留{{to}}原样");
    }

    #[test]
    fn render_no_placeholder() {
        let out = render("直接输出", "文本", "auto", "en");
        assert_eq!(out, "直接输出");
    }

    #[test]
    fn lang_names() {
        assert_eq!(lang_name("zh-CN"), "简体中文");
        assert_eq!(lang_name("auto"), "自动检测");
        assert_eq!(lang_name("it"), "Italiano");
        assert_eq!(lang_name("xx"), "xx");
    }

    #[test]
    fn style_presets() {
        assert_eq!(style_system("custom", "我的提示词"), "我的提示词");
        assert_eq!(style_system("", "我的提示词"), "我的提示词");
        assert_eq!(style_system("unknown", "我的提示词"), "我的提示词");
        assert!(style_system("literal", "我的提示词").contains("{{to}}"));
        assert!(style_system("code_comment", "").contains("代码注释"));
    }

    #[test]
    fn glossary_injection() {
        let entries = vec![
            GlossaryEntry { from: "fox".into(), to: "狐狸".into() },
            GlossaryEntry { from: "  ".into(), to: "空".into() },
            GlossaryEntry { from: "dog".into(), to: "".into() },
        ];
        let out = apply_glossary("系统提示词", &entries);
        assert!(out.starts_with("系统提示词"));
        assert!(out.contains("fox → 狐狸"));
        assert!(!out.contains("空"));
        assert_eq!(out.matches("→").count(), 1);
        assert_eq!(apply_glossary("系统提示词", &[]), "系统提示词");
    }

    #[test]
    fn glossary_capped_at_50() {
        let entries: Vec<GlossaryEntry> = (0..60)
            .map(|i| GlossaryEntry { from: format!("a{}", i), to: format!("b{}", i) })
            .collect();
        let out = apply_glossary("sys", &entries);
        assert_eq!(out.matches("→").count(), 50);
    }
}

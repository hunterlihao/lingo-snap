//! Anthropic Messages 协议的请求构造与响应提取

use super::openai::{api_base, extract_models};
use crate::config::Profile;
use serde_json::{json, Value};

/// Messages 接口地址
pub fn messages_url(profile: &Profile) -> String {
    format!("{}/messages", api_base(profile))
}

/// 模型列表地址
pub fn models_url(profile: &Profile) -> String {
    format!("{}/models", api_base(profile))
}

/// 文本翻译请求体
pub fn build_chat_body(profile: &Profile, system: &str, user: &str, stream: bool) -> Value {
    json!({
        "model": profile.model.trim(),
        "max_tokens": profile.max_tokens,
        "temperature": profile.temperature,
        "system": system,
        "stream": stream,
        "messages": [{"role": "user", "content": user}]
    })
}

/// 视觉模型请求体（base64 图片块）
pub fn build_vision_body(profile: &Profile, system: &str, prompt: &str, png_base64: &str) -> Value {
    json!({
        "model": profile.vision_model.trim(),
        "max_tokens": profile.max_tokens,
        "temperature": profile.temperature,
        "system": system,
        "stream": false,
        "messages": [{
            "role": "user",
            "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png_base64}},
                {"type": "text", "text": prompt}
            ]
        }]
    })
}

/// 从完整响应 JSON 中提取文本块
pub fn extract_content(v: &Value) -> Option<String> {
    let arr = v.get("content")?.as_array()?;
    let s: String = arr
        .iter()
        .filter_map(|b| {
            if b.get("type").and_then(|t| t.as_str()) == Some("text") {
                b.get("text").and_then(|t| t.as_str())
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("");
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// 模型列表提取（与 OpenAI 同为 data[].id）
pub fn extract_model_list(v: &Value) -> Vec<String> {
    extract_models(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            base_url: "https://api.anthropic.com".into(),
            model: "claude-sonnet-4-5".into(),
            ..Profile::default()
        }
    }

    #[test]
    fn urls() {
        assert_eq!(messages_url(&profile()), "https://api.anthropic.com/v1/messages");
        assert_eq!(models_url(&profile()), "https://api.anthropic.com/v1/models");
    }

    #[test]
    fn chat_body_shape() {
        let body = build_chat_body(&profile(), "sys", "hi", true);
        assert_eq!(body["model"], "claude-sonnet-4-5");
        assert_eq!(body["system"], "sys");
        assert_eq!(body["messages"][0]["content"], "hi");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn vision_body_shape() {
        let mut p = profile();
        p.vision_model = "claude-sonnet-4-5".into();
        let body = build_vision_body(&p, "sys", "翻译", "QUJD");
        assert_eq!(body["messages"][0]["content"][0]["type"], "image");
        assert_eq!(body["messages"][0]["content"][0]["source"]["data"], "QUJD");
    }

    #[test]
    fn extract_text_blocks() {
        let v: Value = serde_json::from_str(
            r#"{"content":[{"type":"text","text":"你好"},{"type":"text","text":"世界"}]}"#,
        )
        .unwrap();
        assert_eq!(extract_content(&v).as_deref(), Some("你好世界"));
        let empty: Value = serde_json::from_str(r#"{"content":[]}"#).unwrap();
        assert!(extract_content(&empty).is_none());
    }
}

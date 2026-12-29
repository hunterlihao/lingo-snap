//! OpenAI 兼容协议（含 Ollama）的请求构造与响应提取

use crate::config::{Profile, Protocol};
use serde_json::{json, Value};

/// 把 base_url 规范成 {base}/v1 形式（为空时按协议给默认值）
pub fn api_base(profile: &Profile) -> String {
    let base = profile.base_url.trim().trim_end_matches('/').to_string();
    let base = if base.is_empty() {
        match profile.protocol {
            Protocol::Openai => "https://api.openai.com".to_string(),
            Protocol::Anthropic => "https://api.anthropic.com".to_string(),
            Protocol::Ollama => "http://127.0.0.1:11434".to_string(),
        }
    } else {
        base
    };
    if base.ends_with("/v1") {
        base
    } else {
        format!("{}/v1", base)
    }
}

/// 对话补全地址
pub fn chat_url(profile: &Profile) -> String {
    format!("{}/chat/completions", api_base(profile))
}

/// 模型列表地址
pub fn models_url(profile: &Profile) -> String {
    format!("{}/models", api_base(profile))
}

/// 文本翻译请求体
pub fn build_chat_body(profile: &Profile, system: &str, user: &str, stream: bool) -> Value {
    let mut messages = Vec::new();
    if !system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({"role": "user", "content": user}));
    json!({
        "model": profile.model,
        "messages": messages,
        "temperature": profile.temperature,
        "max_tokens": profile.max_tokens,
        "stream": stream
    })
}

/// 视觉模型请求体（图片以 data URL 传入）
pub fn build_vision_body(profile: &Profile, system: &str, prompt: &str, png_base64: &str) -> Value {
    let mut messages = Vec::new();
    if !system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({
        "role": "user",
        "content": [
            {"type": "text", "text": prompt},
            {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", png_base64)}}
        ]
    }));
    json!({
        "model": profile.vision_model.trim(),
        "messages": messages,
        "temperature": profile.temperature,
        "max_tokens": profile.max_tokens,
        "stream": false
    })
}

/// 从完整响应 JSON 中提取文本
pub fn extract_content(v: &Value) -> Option<String> {
    let c = v.pointer("/choices/0/message/content")?;
    if let Some(s) = c.as_str() {
        return Some(s.to_string());
    }
    // 部分兼容实现返回数组结构
    if let Some(arr) = c.as_array() {
        let s: String = arr
            .iter()
            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
            .collect();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// 从模型列表响应中提取 id 列表
pub fn extract_models(v: &Value) -> Vec<String> {
    v.get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            base_url: "https://api.example.com".into(),
            model: "deepseek-chat".into(),
            ..Profile::default()
        }
    }

    #[test]
    fn api_base_appends_v1() {
        assert_eq!(api_base(&profile()), "https://api.example.com/v1");
        let with_v1 = Profile {
            base_url: "https://api.example.com/v1/".into(),
            ..Profile::default()
        };
        assert_eq!(api_base(&with_v1), "https://api.example.com/v1");
    }

    #[test]
    fn endpoints() {
        assert_eq!(chat_url(&profile()), "https://api.example.com/v1/chat/completions");
        assert_eq!(models_url(&profile()), "https://api.example.com/v1/models");
    }

    #[test]
    fn chat_body_contains_fields() {
        let body = build_chat_body(&profile(), "sys", "hello", true);
        assert_eq!(body["model"], "deepseek-chat");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "hello");
    }

    #[test]
    fn vision_body_uses_data_url() {
        let mut p = profile();
        p.vision_model = "qwen-vl".into();
        let body = build_vision_body(&p, "", "翻译", "AAAA");
        assert_eq!(body["model"], "qwen-vl");
        assert_eq!(body["messages"][0]["content"][1]["image_url"]["url"], "data:image/png;base64,AAAA");
    }

    #[test]
    fn extract_content_and_models() {
        let v: Value = serde_json::from_str(
            r#"{"choices":[{"message":{"content":"你好"}}],"data":[{"id":"b"},{"id":"a"}]}"#,
        )
        .unwrap();
        assert_eq!(extract_content(&v).as_deref(), Some("你好"));
        assert_eq!(extract_models(&v), vec!["b".to_string(), "a".to_string()]);
    }
}

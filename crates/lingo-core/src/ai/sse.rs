//! SSE 流式响应解析（OpenAI 兼容 / Anthropic）

/// 单行 SSE 解析结果
#[derive(Debug, Clone, PartialEq)]
pub enum SseEvent {
    /// 增量文本
    Delta(String),
    /// 流正常结束
    Done,
    /// 接口/模型返回的错误
    Error(String),
    /// 无需处理的行
    Ignore,
}

/// 从 SSE 行里提取 data 负载；空行、注释、event 行返回 None
fn data_payload(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
        return None;
    }
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() {
        return None;
    }
    Some(data)
}

/// 解析 OpenAI 兼容协议的流式行
pub fn parse_openai_line(line: &str) -> SseEvent {
    let data = match data_payload(line) {
        Some(d) => d,
        None => return SseEvent::Ignore,
    };
    if data == "[DONE]" {
        return SseEvent::Done;
    }
    let v: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return SseEvent::Ignore,
    };
    if let Some(err) = v.get("error") {
        if !err.is_null() {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("接口返回错误")
                .to_string();
            return SseEvent::Error(msg);
        }
    }
    // 兼容部分实现：一次返回完整 message 而不是 delta
    if let Some(msg) = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()) {
        if !msg.is_empty() {
            return SseEvent::Delta(msg.to_string());
        }
    }
    if let Some(content) = v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()) {
        if !content.is_empty() {
            return SseEvent::Delta(content.to_string());
        }
    }
    SseEvent::Ignore
}

/// 解析 Anthropic Messages 协议的流式行
pub fn parse_anthropic_line(line: &str) -> SseEvent {
    let data = match data_payload(line) {
        Some(d) => d,
        None => return SseEvent::Ignore,
    };
    let v: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return SseEvent::Ignore,
    };
    let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match kind {
        "content_block_delta" => {
            let text = v.pointer("/delta/text").and_then(|s| s.as_str()).unwrap_or("");
            if text.is_empty() {
                SseEvent::Ignore
            } else {
                SseEvent::Delta(text.to_string())
            }
        }
        "message_stop" => SseEvent::Done,
        "error" => {
            let msg = v
                .pointer("/error/message")
                .and_then(|m| m.as_str())
                .unwrap_or("接口返回错误")
                .to_string();
            SseEvent::Error(msg)
        }
        _ => SseEvent::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_delta() {
        let line = r#"data: {"id":"1","choices":[{"delta":{"content":"你"}}]}"#;
        assert_eq!(parse_openai_line(line), SseEvent::Delta("你".into()));
    }

    #[test]
    fn openai_done_and_ignore() {
        assert_eq!(parse_openai_line("data: [DONE]"), SseEvent::Done);
        assert_eq!(parse_openai_line(""), SseEvent::Ignore);
        assert_eq!(parse_openai_line(": keep-alive"), SseEvent::Ignore);
        assert_eq!(parse_openai_line("event: message"), SseEvent::Ignore);
        assert_eq!(parse_openai_line("data: {bad json"), SseEvent::Ignore);
        assert_eq!(parse_openai_line(r#"data: {"choices":[]}"#), SseEvent::Ignore);
    }

    #[test]
    fn openai_error() {
        let line = r#"data: {"error":{"message":"invalid api key"}}"#;
        assert_eq!(parse_openai_line(line), SseEvent::Error("invalid api key".into()));
    }

    #[test]
    fn anthropic_delta_and_done() {
        let delta = r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Hello"}}"#;
        assert_eq!(parse_anthropic_line(delta), SseEvent::Delta("Hello".into()));
        let stop = r#"data: {"type":"message_stop"}"#;
        assert_eq!(parse_anthropic_line(stop), SseEvent::Done);
        let ping = r#"data: {"type":"ping"}"#;
        assert_eq!(parse_anthropic_line(ping), SseEvent::Ignore);
        let err = r#"data: {"type":"error","error":{"message":"overloaded"}}"#;
        assert_eq!(parse_anthropic_line(err), SseEvent::Error("overloaded".into()));
    }
}

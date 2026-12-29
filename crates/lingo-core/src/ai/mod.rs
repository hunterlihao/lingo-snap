//! AI 客户端：统一封装 OpenAI 兼容 / Anthropic / Ollama 的翻译、视觉、模型列表与连通性测试

pub mod anthropic;
pub mod openai;
pub mod sse;

use crate::config::{NetworkSettings, Profile, Protocol};
use futures_util::StreamExt;
use serde_json::Value;
use sse::SseEvent;
use std::time::{Duration, Instant};

/// Anthropic 要求的版本头
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("{0}")]
    Message(String),
}

pub type AiResult<T> = Result<T, AiError>;

fn err(msg: impl Into<String>) -> AiError {
    AiError::Message(msg.into())
}

/// AI 客户端（内部复用一个带超时/代理/重试的 reqwest::Client）
pub struct AiClient {
    http: reqwest::Client,
    max_retries: u32,
}

impl Default for AiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AiClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http, max_retries: 1 }
    }

    /// 按配置构造客户端：支持代理、超时与重试
    pub fn with_network(net: &NetworkSettings) -> AiResult<Self> {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(net.connect_timeout_secs.clamp(3, 120) as u64))
            .timeout(Duration::from_secs(net.timeout_secs.clamp(5, 1800) as u64));
        let proxy = net.proxy.trim();
        if !proxy.is_empty() {
            let p = reqwest::Proxy::all(proxy).map_err(|e| err(format!("代理地址无效：{}", e)))?;
            builder = builder.proxy(p);
        }
        let http = builder
            .build()
            .map_err(|e| err(format!("初始化网络客户端失败：{}", e)))?;
        Ok(Self {
            http,
            max_retries: net.max_retries.min(5),
        })
    }

    /// 发送请求：对网络错误与 429/5xx 按 max_retries 重试
    async fn send_retry<F>(&self, make: F) -> AiResult<reqwest::Response>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let mut attempt = 0u32;
        loop {
            match make().send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if (status == 429 || resp.status().is_server_error()) && attempt < self.max_retries
                    {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_millis(400 * attempt as u64)).await;
                        continue;
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    if attempt < self.max_retries {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_millis(400 * attempt as u64)).await;
                        continue;
                    }
                    return Err(err(format!("请求失败：{}", e)));
                }
            }
        }
    }

    fn is_anthropic(profile: &Profile) -> bool {
        profile.protocol == Protocol::Anthropic
    }

    fn apply_headers(&self, rb: reqwest::RequestBuilder, profile: &Profile) -> reqwest::RequestBuilder {
        let rb = rb.header("Content-Type", "application/json");
        if Self::is_anthropic(profile) {
            rb.header("x-api-key", profile.api_key.trim())
                .header("anthropic-version", ANTHROPIC_VERSION)
        } else if !profile.api_key.trim().is_empty() {
            rb.header("Authorization", format!("Bearer {}", profile.api_key.trim()))
        } else {
            rb
        }
    }

    fn validate(profile: &Profile) -> AiResult<()> {
        if profile.base_url.trim().is_empty() {
            return Err(err("供应商 BaseURL 不能为空"));
        }
        if Self::is_anthropic(profile) && profile.api_key.trim().is_empty() {
            return Err(err("Anthropic 协议需要填写 API Key"));
        }
        if profile.model.trim().is_empty() {
            return Err(err("模型名称不能为空"));
        }
        Ok(())
    }

    fn endpoint(&self, profile: &Profile) -> String {
        if Self::is_anthropic(profile) {
            anthropic::messages_url(profile)
        } else {
            openai::chat_url(profile)
        }
    }

    fn models_endpoint(&self, profile: &Profile) -> String {
        if Self::is_anthropic(profile) {
            anthropic::models_url(profile)
        } else {
            openai::models_url(profile)
        }
    }

    fn build_body(&self, profile: &Profile, system: &str, user: &str, stream: bool) -> Value {
        if Self::is_anthropic(profile) {
            anthropic::build_chat_body(profile, system, user, stream)
        } else {
            openai::build_chat_body(profile, system, user, stream)
        }
    }

    fn extract_content(&self, profile: &Profile, v: &Value) -> Option<String> {
        if Self::is_anthropic(profile) {
            anthropic::extract_content(v)
        } else {
            openai::extract_content(v)
        }
    }

    fn parse_line(&self, profile: &Profile, line: &str) -> SseEvent {
        if Self::is_anthropic(profile) {
            sse::parse_anthropic_line(line)
        } else {
            sse::parse_openai_line(line)
        }
    }

    async fn read_error(resp: reqwest::Response) -> AiError {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(|m| m.as_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| body.chars().take(240).collect());
        err(format!("接口返回 {}：{}", status, detail))
    }

    /// 流式翻译：逐段回调 on_delta；失败且尚未输出任何内容时自动回退非流式
    pub async fn translate_stream<F>(
        &self,
        profile: &Profile,
        system: &str,
        user: &str,
        on_delta: &mut F,
    ) -> AiResult<String>
    where
        F: FnMut(&str) + Send,
    {
        Self::validate(profile)?;
        let mut emitted = String::new();
        match self
            .try_stream(profile, system, user, &mut emitted, on_delta)
            .await
        {
            Ok(text) => Ok(text),
            Err(e) => {
                if emitted.is_empty() {
                    let text = self.translate(profile, system, user).await?;
                    if !text.is_empty() {
                        on_delta(&text);
                    }
                    Ok(text)
                } else {
                    Err(e)
                }
            }
        }
    }

    async fn try_stream<F>(
        &self,
        profile: &Profile,
        system: &str,
        user: &str,
        emitted: &mut String,
        on_delta: &mut F,
    ) -> AiResult<String>
    where
        F: FnMut(&str) + Send,
    {
        let body = self.build_body(profile, system, user, true);
        let resp = self
            .send_retry(|| {
                self.apply_headers(self.http.post(self.endpoint(profile)), profile)
                    .json(&body)
            })
            .await?;
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut finished = false;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| err(format!("读取响应流失败：{}", e)))?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line: String = buf.drain(..=pos).collect();
                match self.parse_line(profile, &line) {
                    SseEvent::Delta(d) => {
                        emitted.push_str(&d);
                        on_delta(&d);
                    }
                    SseEvent::Done => finished = true,
                    SseEvent::Error(m) => return Err(err(format!("模型返回错误：{}", m))),
                    SseEvent::Ignore => {}
                }
            }
            if finished {
                break;
            }
        }
        // 处理末尾没有换行符的残留行
        if !finished && !buf.trim().is_empty() {
            match self.parse_line(profile, &buf) {
                SseEvent::Delta(d) => {
                    emitted.push_str(&d);
                    on_delta(&d);
                }
                SseEvent::Error(m) => return Err(err(format!("模型返回错误：{}", m))),
                _ => {}
            }
        }
        if emitted.is_empty() {
            return Err(err("模型未返回任何内容"));
        }
        Ok(emitted.clone())
    }

    /// 非流式翻译
    pub async fn translate(&self, profile: &Profile, system: &str, user: &str) -> AiResult<String> {
        Self::validate(profile)?;
        let body = self.build_body(profile, system, user, false);
        let resp = self
            .send_retry(|| {
                self.apply_headers(self.http.post(self.endpoint(profile)), profile)
                    .json(&body)
            })
            .await?;
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| err(format!("解析响应失败：{}", e)))?;
        self.extract_content(profile, &v)
            .ok_or_else(|| err("模型响应中没有文本内容"))
    }

    /// 视觉模型：识别图片并翻译（非流式）
    pub async fn translate_image(
        &self,
        profile: &Profile,
        system: &str,
        prompt: &str,
        png_base64: &str,
    ) -> AiResult<String> {
        Self::validate(profile)?;
        if profile.vision_model.trim().is_empty() {
            return Err(err("请先为该供应商配置视觉模型"));
        }
        let body = if Self::is_anthropic(profile) {
            anthropic::build_vision_body(profile, system, prompt, png_base64)
        } else {
            openai::build_vision_body(profile, system, prompt, png_base64)
        };
        let resp = self
            .send_retry(|| {
                self.apply_headers(self.http.post(self.endpoint(profile)), profile)
                    .json(&body)
            })
            .await?;
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| err(format!("解析响应失败：{}", e)))?;
        self.extract_content(profile, &v)
            .ok_or_else(|| err("模型响应中没有文本内容"))
    }

    /// 获取模型列表
    pub async fn list_models(&self, profile: &Profile) -> AiResult<Vec<String>> {
        if profile.base_url.trim().is_empty() {
            return Err(err("供应商 BaseURL 不能为空"));
        }
        let resp = self
            .send_retry(|| self.apply_headers(self.http.get(self.models_endpoint(profile)), profile))
            .await?;
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| err(format!("解析响应失败：{}", e)))?;
        let mut models = if Self::is_anthropic(profile) {
            anthropic::extract_model_list(&v)
        } else {
            openai::extract_models(&v)
        };
        models.sort();
        models.dedup();
        if models.is_empty() {
            return Err(err("接口未返回可用模型"));
        }
        Ok(models)
    }

    /// 连通性测试：优先拉模型列表，失败再发一次极短补全；返回耗时毫秒
    pub async fn test_connection(&self, profile: &Profile) -> AiResult<u64> {
        Self::validate(profile)?;
        let start = Instant::now();
        match self.list_models(profile).await {
            Ok(_) => Ok(start.elapsed().as_millis() as u64),
            Err(first_err) => {
                let mut body = self.build_body(profile, "你是助手，回复 ok 即可。", "ping", false);
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("max_tokens".into(), Value::from(8));
                }
                let resp = self
                    .send_retry(|| {
                        self.apply_headers(self.http.post(self.endpoint(profile)), profile)
                            .json(&body)
                    })
                    .await
                    .map_err(|e| err(format!("{}（补全测试也失败：{}）", first_err, e)))?;
                if !resp.status().is_success() {
                    return Err(Self::read_error(resp).await);
                }
                Ok(start.elapsed().as_millis() as u64)
            }
        }
    }
}

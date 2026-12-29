//! Token 用量统计：按日期 + 供应商累计请求数、字数与估算 token，保存在 data/usage.json

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 单个日期 + 供应商的累计统计
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsageBucket {
    pub requests: u32,
    pub input_chars: u64,
    pub output_chars: u64,
    pub est_tokens: u64,
    /// 输入估算 tokens（旧数据缺失时按 0 处理）
    #[serde(default)]
    pub input_tokens: u64,
    /// 输出估算 tokens（旧数据缺失时按 0 处理）
    #[serde(default)]
    pub output_tokens: u64,
}

/// 全部用量统计：日期(YYYY-MM-DD) -> 供应商名称 -> 统计
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsageStats {
    pub days: BTreeMap<String, BTreeMap<String, UsageBucket>>,
}

/// 估算 token 数：CJK 约 1.5 字/token，其余非空白字符约 4 字符/token
pub fn estimate_tokens(text: &str) -> u64 {
    let mut cjk: u64 = 0;
    let mut other: u64 = 0;
    for c in text.chars() {
        if c.is_whitespace() {
            continue;
        }
        if (c as u32) >= 0x2E80 {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    (cjk * 2 + 2) / 3 + (other + 3) / 4
}

/// 记录一次成功请求
pub fn record(stats: &mut UsageStats, date: &str, profile: &str, input_text: &str, output_text: &str) {
    let profile = if profile.trim().is_empty() { "未知供应商" } else { profile.trim() };
    let bucket = stats
        .days
        .entry(date.to_string())
        .or_default()
        .entry(profile.to_string())
        .or_default();
    bucket.requests += 1;
    bucket.input_chars += input_text.chars().count() as u64;
    bucket.output_chars += output_text.chars().count() as u64;
    let in_tok = estimate_tokens(input_text);
    let out_tok = estimate_tokens(output_text);
    bucket.input_tokens += in_tok;
    bucket.output_tokens += out_tok;
    bucket.est_tokens += in_tok + out_tok;
    // 只保留最近 90 天
    while stats.days.len() > 90 {
        if let Some(oldest) = stats.days.keys().next().cloned() {
            stats.days.remove(&oldest);
        } else {
            break;
        }
    }
}

fn usage_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join("data").join("usage.json")
}

/// 读取统计（文件不存在或损坏返回空）
pub fn load(exe_dir: &Path) -> UsageStats {
    fs::read_to_string(usage_path(exe_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 写入统计
pub fn save(exe_dir: &Path, stats: &UsageStats) -> std::io::Result<()> {
    let p = usage_path(exe_dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(p, serde_json::to_string_pretty(stats).unwrap_or_else(|_| "{}".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_basic() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("   "), 0);
        // 4 个英文字符约 1 token
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("hello world"), 3);
        // 3 个汉字约 2 token
        assert_eq!(estimate_tokens("你好吗"), 2);
    }

    #[test]
    fn record_accumulates_and_trims() {
        let mut stats = UsageStats::default();
        record(&mut stats, "2026-01-01", "demo", "hello", "你好");
        record(&mut stats, "2026-01-01", "demo", "hello", "你好");
        let b = &stats.days["2026-01-01"]["demo"];
        assert_eq!(b.requests, 2);
        assert_eq!(b.input_chars, 10);
        assert_eq!(b.output_chars, 4);
        assert!(b.est_tokens > 0);
        assert_eq!(b.input_tokens, 2 * estimate_tokens("hello"));
        assert_eq!(b.output_tokens, 2 * estimate_tokens("你好"));
        assert_eq!(b.est_tokens, b.input_tokens + b.output_tokens);

        // 超过 90 天时裁剪最早日期
        for i in 0..95 {
            let date = format!("2025-{:02}-{:02}", (i / 28) % 12 + 1, i % 28 + 1);
            stats.days.insert(date, BTreeMap::new());
        }
        record(&mut stats, "2026-12-31", "demo", "a", "b");
        assert!(stats.days.len() <= 90);
        assert!(stats.days.contains_key("2026-12-31"));
    }

    #[test]
    fn load_save_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lingo-usage-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let mut stats = UsageStats::default();
        record(&mut stats, "2026-12-29", "供应商A", "hello", "你好");
        save(&dir, &stats).unwrap();
        let back = load(&dir);
        assert_eq!(back.days["2026-12-29"]["供应商A"].requests, 1);
        assert_eq!(back.days["2026-12-29"]["供应商A"].input_tokens, estimate_tokens("hello"));
        assert_eq!(back.days["2026-12-29"]["供应商A"].output_tokens, estimate_tokens("你好"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_bucket_without_token_split_loads() {
        let legacy = r#"{"days":{"2026-01-01":{"demo":{"requests":2,"input_chars":10,"output_chars":4,"est_tokens":9}}}}"#;
        let stats: UsageStats = serde_json::from_str(legacy).unwrap();
        let b = &stats.days["2026-01-01"]["demo"];
        assert_eq!(b.est_tokens, 9);
        assert_eq!(b.input_tokens, 0);
        assert_eq!(b.output_tokens, 0);
    }
}

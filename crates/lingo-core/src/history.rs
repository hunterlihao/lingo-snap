//! 翻译历史记录：保存在 data/history.json，最多保留 N 条（最新在前）

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// 一条历史记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub id: String,
    /// 毫秒时间戳
    pub ts: i64,
    /// text | selection | screenshot | ocr
    pub mode: String,
    pub source: String,
    pub translation: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub profile_name: String,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    /// data/screenshots 下的裁剪图文件名（如 crop_xxx.png）
    #[serde(default)]
    pub crop_file: Option<String>,
}

fn history_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join("data").join("history.json")
}

/// 读取历史（文件不存在或损坏时返回空列表）
pub fn load(exe_dir: &Path) -> Vec<HistoryItem> {
    fs::read_to_string(history_path(exe_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 写入历史
pub fn save(exe_dir: &Path, items: &[HistoryItem]) -> std::io::Result<()> {
    let p = history_path(exe_dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(p, serde_json::to_string_pretty(items).unwrap_or_else(|_| "[]".into()))
}

/// 新记录插到最前并裁剪到上限，返回被裁掉的记录
pub fn push(items: &mut Vec<HistoryItem>, item: HistoryItem, limit: usize) -> Vec<HistoryItem> {
    items.insert(0, item);
    let limit = limit.max(1);
    if items.len() > limit {
        return items.split_off(limit);
    }
    Vec::new()
}

/// 删除指定记录
pub fn remove(items: &mut Vec<HistoryItem>, id: &str) -> bool {
    let before = items.len();
    items.retain(|i| i.id != id);
    items.len() != before
}

/// 批量删除，返回被移除的记录
pub fn remove_many(items: &mut Vec<HistoryItem>, ids: &[String]) -> Vec<HistoryItem> {
    let set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut removed = Vec::new();
    items.retain(|i| {
        if set.contains(i.id.as_str()) {
            removed.push(i.clone());
            false
        } else {
            true
        }
    });
    removed
}

/// 移除早于 cutoff_ts 的非收藏记录，返回被移除的记录
pub fn prune_older_than(items: &mut Vec<HistoryItem>, cutoff_ts: i64) -> Vec<HistoryItem> {
    let mut removed = Vec::new();
    items.retain(|i| {
        if i.ts < cutoff_ts && !i.favorite {
            removed.push(i.clone());
            false
        } else {
            true
        }
    });
    removed
}

/// 切换收藏状态；找到返回新的状态，找不到返回 None
pub fn toggle_favorite(items: &mut [HistoryItem], id: &str) -> Option<bool> {
    let it = items.iter_mut().find(|i| i.id == id)?;
    it.favorite = !it.favorite;
    Some(it.favorite)
}

/// 被移除的记录中，不再被剩余记录引用的裁剪图文件名
pub fn unreferenced_crops(remaining: &[HistoryItem], removed: &[HistoryItem]) -> Vec<String> {
    let mut out = Vec::new();
    for it in removed {
        let Some(name) = it.crop_file.as_deref() else {
            continue;
        };
        if name.trim().is_empty() || out.iter().any(|n| n == name) {
            continue;
        }
        if !remaining
            .iter()
            .any(|r| r.crop_file.as_deref() == Some(name))
        {
            out.push(name.to_string());
        }
    }
    out
}

/// 构造一条新记录
pub fn new_item(
    mode: &str,
    source: &str,
    translation: &str,
    from: &str,
    to: &str,
    profile_name: &str,
    ocr_text: Option<String>,
) -> HistoryItem {
    HistoryItem {
        id: Uuid::new_v4().to_string(),
        ts: chrono::Local::now().timestamp_millis(),
        mode: mode.to_string(),
        source: source.to_string(),
        translation: translation.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        profile_name: profile_name.to_string(),
        ocr_text,
        favorite: false,
        crop_file: None,
    }
}

/// 导出为 Markdown；`label_of` 把 mode 映射为可读名称
pub fn to_markdown<F: Fn(&str) -> String>(items: &[HistoryItem], label_of: F) -> String {
    let mut out = String::new();
    out.push_str("# LingoSnap 翻译历史导出\n\n");
    out.push_str(&format!(
        "导出时间：{}\n\n共 {} 条记录\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        items.len()
    ));
    for (idx, it) in items.iter().enumerate() {
        out.push_str("\n---\n\n");
        out.push_str(&format!("## {}. {}\n\n", idx + 1, label_of(&it.mode)));
        let time = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(it.ts)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_default();
        out.push_str(&format!("- 时间：{}\n", time));
        if !it.profile_name.trim().is_empty() {
            out.push_str(&format!("- 供应商：{}\n", it.profile_name));
        }
        if it.mode == "ocr" {
            out.push_str(&format!("- 语言：{}\n", if it.from.is_empty() { "自动检测" } else { &it.from }));
        } else {
            out.push_str(&format!(
                "- 语言：{} → {}\n",
                if it.from.is_empty() { "自动检测" } else { &it.from },
                if it.to.is_empty() { "-" } else { &it.to }
            ));
        }
        if let Some(c) = it.crop_file.as_deref().filter(|s| !s.trim().is_empty()) {
            out.push_str(&format!("- 截图：{}\n", c));
        }
        out.push_str("\n### 原文\n\n");
        out.push_str(if it.source.trim().is_empty() { "（无）" } else { &it.source });
        out.push('\n');
        if it.mode != "ocr" && !it.translation.trim().is_empty() {
            out.push_str("\n### 译文\n\n");
            out.push_str(&it.translation);
            out.push('\n');
        }
        if let Some(ocr) = it.ocr_text.as_deref().filter(|s| !s.trim().is_empty()) {
            if ocr != it.source && it.mode != "ocr" {
                out.push_str("\n### OCR 文本\n\n");
                out.push_str(ocr);
                out.push('\n');
            }
        }
    }
    out
}

fn format_ts(ts: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ts)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

/// 导出为 CSV（带 UTF-8 BOM，字段全部加引号并转义）
pub fn to_csv(items: &[HistoryItem]) -> String {
    fn cell(s: &str) -> String {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
    let mut out = String::from("\u{feff}");
    out.push_str("时间,模式,供应商,源语言,目标语言,原文,译文,OCR文本,收藏\r\n");
    for it in items {
        let row = [
            format_ts(it.ts),
            it.mode.clone(),
            it.profile_name.clone(),
            it.from.clone(),
            it.to.clone(),
            it.source.clone(),
            it.translation.clone(),
            it.ocr_text.clone().unwrap_or_default(),
            if it.favorite { "1".into() } else { "0".into() },
        ];
        let line: Vec<String> = row.iter().map(|s| cell(s)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// 导出为 JSON（HistoryItem 数组）
pub fn to_json(items: &[HistoryItem]) -> String {
    serde_json::to_string_pretty(items).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> HistoryItem {
        new_item("text", text, "translation", "auto", "zh-CN", "demo", None)
    }

    #[test]
    fn push_keeps_limit_and_newest_first() {
        let mut items = Vec::new();
        let mut removed = Vec::new();
        for i in 0..5 {
            removed = push(&mut items, item(&format!("t{}", i)), 3);
        }
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].source, "t4");
        assert_eq!(items[2].source, "t2");
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].source, "t1");
    }

    #[test]
    fn push_limit_zero_still_keeps_one() {
        let mut items = Vec::new();
        push(&mut items, item("a"), 0);
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn remove_existing_and_missing() {
        let mut items = vec![item("a"), item("b")];
        let id = items[0].id.clone();
        assert!(remove(&mut items, &id));
        assert_eq!(items.len(), 1);
        assert!(!remove(&mut items, "not-exist"));
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn new_item_fields() {
        let it = new_item("selection", "hello", "你好", "auto", "zh-CN", "p", Some("ocr".into()));
        assert_eq!(it.mode, "selection");
        assert!(it.ts > 0);
        assert_eq!(it.ocr_text.as_deref(), Some("ocr"));
        assert!(!it.id.is_empty());
        assert!(!it.favorite);
        assert!(it.crop_file.is_none());
    }

    #[test]
    fn toggle_favorite_flips_and_reports_missing() {
        let mut items = vec![item("a"), item("b")];
        let id = items[0].id.clone();
        assert_eq!(toggle_favorite(&mut items, &id), Some(true));
        assert!(items[0].favorite);
        assert_eq!(toggle_favorite(&mut items, &id), Some(false));
        assert!(!items[0].favorite);
        assert_eq!(toggle_favorite(&mut items, "nope"), None);
    }

    #[test]
    fn unreferenced_crops_filters_shared_and_empty() {
        let mut a = item("a");
        a.crop_file = Some("crop_1.png".into());
        let mut b = item("b");
        b.crop_file = Some("crop_2.png".into());
        let mut c = item("c");
        c.crop_file = Some("crop_1.png".into());
        let remaining = vec![c];
        let removed = vec![a, b];
        assert_eq!(unreferenced_crops(&remaining, &removed), vec!["crop_2.png".to_string()]);
    }

    #[test]
    fn markdown_contains_sections() {
        let mut a = item("hello");
        a.translation = "你好".into();
        a.profile_name = "DeepSeek".into();
        let mut b = new_item("ocr", "识别出的文字", "", "auto", "", "DeepSeek", None);
        b.crop_file = Some("crop_9.png".into());
        let md = to_markdown(&[a, b], |m| match m {
            "text" => "输入翻译".to_string(),
            "ocr" => "截图 OCR".to_string(),
            other => other.to_string(),
        });
        assert!(md.contains("# LingoSnap 翻译历史导出"));
        assert!(md.contains("## 1. 输入翻译"));
        assert!(md.contains("### 原文\n\nhello"));
        assert!(md.contains("### 译文\n\n你好"));
        assert!(md.contains("## 2. 截图 OCR"));
        assert!(md.contains("截图：crop_9.png"));
        assert!(md.contains("识别出的文字"));
        assert_eq!(md.matches("### 译文").count(), 1);
    }

    #[test]
    fn remove_many_returns_removed() {
        let mut items = vec![item("a"), item("b"), item("c")];
        let ids = vec![items[0].id.clone(), items[2].id.clone(), "missing".into()];
        let removed = remove_many(&mut items, &ids);
        assert_eq!(removed.len(), 2);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source, "b");
    }

    #[test]
    fn prune_older_than_keeps_favorites_and_new() {
        let mut old = item("old");
        old.ts = 1_000;
        let mut old_fav = item("old_fav");
        old_fav.ts = 1_000;
        old_fav.favorite = true;
        let mut fresh = item("fresh");
        fresh.ts = 5_000;
        let mut items = vec![old, old_fav, fresh];
        let removed = prune_older_than(&mut items, 3_000);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].source, "old");
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|i| i.source == "old_fav"));
        assert!(items.iter().any(|i| i.source == "fresh"));
    }

    #[test]
    fn csv_escapes_and_has_bom() {
        let mut a = item("hello, \"world\"\nline2");
        a.translation = "你好".into();
        a.profile_name = "Demo".into();
        a.favorite = true;
        let csv = to_csv(&[a]);
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("时间,模式,供应商,源语言,目标语言,原文,译文,OCR文本,收藏"));
        assert!(csv.contains("\"hello, \"\"world\"\"\nline2\""));
        assert!(csv.contains("\"1\""));
        assert!(csv.ends_with("\r\n"));
    }

    #[test]
    fn json_roundtrip() {
        let mut a = item("hello");
        a.translation = "你好".into();
        let json = to_json(&[a]);
        let back: Vec<HistoryItem> = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].translation, "你好");
    }
}

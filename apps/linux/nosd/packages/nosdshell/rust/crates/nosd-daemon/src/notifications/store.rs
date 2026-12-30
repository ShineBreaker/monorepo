//! 通知历史与缓存的原子持久化存储。
//!
//! 兼容 `NotificationService.qml` 的 `notifications.json` 字段形状，并实现
//! 共享 `cachedImage` 的引用计数安全清理：只有当最后一个历史条目不再引用
//! 某个缓存 PNG 时才删除磁盘文件（保持 Phase 0 共享缓存契约）。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::support::{atomic_write, normalize_image_path};

#[derive(Debug, Clone)]
pub struct NotificationStore {
    history_file: PathBuf,
    notifications_dir: PathBuf,
    max_history: usize,
    rows: Vec<serde_json::Value>,
}

impl NotificationStore {
    /// 打开历史文件并加载归一化；缺失或损坏按空历史处理。
    pub fn open(history_file: PathBuf, notifications_dir: PathBuf, max_history: usize) -> Self {
        let mut store = Self {
            history_file,
            notifications_dir,
            max_history: max_history.max(1),
            rows: Vec::new(),
        };
        store.reload();
        store
    }

    pub fn history_file(&self) -> &Path {
        &self.history_file
    }

    pub fn notifications_dir(&self) -> &Path {
        &self.notifications_dir
    }

    pub fn max_history(&self) -> usize {
        self.max_history
    }

    pub fn rows(&self) -> &[serde_json::Value] {
        &self.rows
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// 从磁盘重新读取历史；缺失/损坏清空。无头文件损坏缓存引用会回退到
    /// `originalImage` 并写回修正后的文件。
    pub fn reload(&mut self) {
        self.rows.clear();
        let Ok(text) = fs::read_to_string(&self.history_file) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        let Some(items) = value.get("notifications").and_then(|v| v.as_array()) else {
            return;
        };
        let mut changed = false;
        let mut rows = Vec::new();
        for item in items {
            if let Some((row, row_changed)) = normalize_entry(item.clone(), &self.notifications_dir) {
                changed |= row_changed;
                rows.push(row);
            }
        }
        self.rows = rows;
        if changed {
            let _ = self.save();
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let payload = serde_json::json!({ "notifications": self.rows });
        let bytes = serde_json::to_vec(&payload)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        atomic_write(&self.history_file, &bytes)
    }

    /// 新增通知（置顶），同 id 去重、按 max_history 裁剪并释放无引用缓存。
    pub fn record(&mut self, entry: serde_json::Value) -> serde_json::Value {
        let mut prepared = entry;
        let now_ms = current_millis();
        if let Some(object) = prepared.as_object_mut() {
            let has_timestamp = object
                .get("timestamp")
                .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
                .is_some();
            if !has_timestamp {
                object.insert(
                    "timestamp".to_owned(),
                    serde_json::Value::from(now_ms),
                );
            }
        }
        let (mut row, _) = match normalize_entry(prepared, &self.notifications_dir) {
            Some(pair) => pair,
            None => return serde_json::Value::Null,
        };
        let id_empty = row
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::is_empty)
            .unwrap_or(true);
        if id_empty {
            let timestamp = row
                .get("timestamp")
                .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
                .unwrap_or(now_ms);
            let summary = row.get("summary").and_then(|v| v.as_str()).unwrap_or("");
            let body = row.get("body").and_then(|v| v.as_str()).unwrap_or("");
            let app = row.get("appName").and_then(|v| v.as_str()).unwrap_or("");
            let hash = fnv1a64(format!("{timestamp}\n{app}\n{summary}\n{body}").as_bytes());
            let generated = format!("notif-{timestamp:x}-{hash:016x}");
            if let Some(object) = row.as_object_mut() {
                object.insert("id".to_owned(), serde_json::Value::String(generated));
            }
        }

        let mut released: Vec<String> = Vec::new();
        let row_id = row
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if !row_id.is_empty() {
            if let Some(pos) = self.rows.iter().position(|existing| {
                existing.get("id").and_then(|v| v.as_str()) == Some(row_id.as_str())
            }) {
                let removed = self.rows.remove(pos);
                if let Some(path) = cached_image_of(&removed) {
                    released.push(path);
                }
            }
        }
        self.rows.insert(0, row.clone());
        while self.rows.len() > self.max_history {
            if let Some(removed) = self.rows.pop() {
                if let Some(path) = cached_image_of(&removed) {
                    released.push(path);
                }
            }
        }
        for path in released {
            self.release_cached_path(&path);
        }
        let _ = self.save();
        row
    }

    /// 删除指定 id 的历史条目；返回是否存在。
    pub fn remove(&mut self, id: &str) -> bool {
        self.remove_with_release(id, true)
    }

    /// 仅从历史移除条目，不删除缓存文件；供 QML 按活动弹窗引用关系延后释放。
    pub fn remove_keep_images(&mut self, id: &str) -> bool {
        self.remove_with_release(id, false)
    }

    fn remove_with_release(&mut self, id: &str, release: bool) -> bool {
        let Some(pos) = self
            .rows
            .iter()
            .position(|row| row.get("id").and_then(|v| v.as_str()) == Some(id))
        else {
            return false;
        };
        let removed = self.rows.remove(pos);
        if release {
            if let Some(path) = cached_image_of(&removed) {
                self.release_cached_path(&path);
            }
        }
        let _ = self.save();
        true
    }

    /// 清空历史并释放所有无引用缓存；返回清除的条目数。
    pub fn clear(&mut self) -> usize {
        self.clear_with_release(true)
    }

    /// 清空历史但不删除缓存文件；供 QML 按活动弹窗引用关系延后释放。
    pub fn clear_keep_images(&mut self) -> usize {
        self.clear_with_release(false)
    }

    fn clear_with_release(&mut self, release: bool) -> usize {
        let old = std::mem::take(&mut self.rows);
        let count = old.len();
        if release {
            let mut paths: Vec<String> = old.iter().filter_map(cached_image_of).collect();
            paths.sort();
            paths.dedup();
            for path in paths {
                self.release_cached_path(&path);
            }
        }
        let _ = self.save();
        count
    }

    /// 清空某条历史已执行过的操作列表，不改变行顺序。
    pub fn clear_actions(&mut self, id: &str) -> bool {
        let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.get("id").and_then(|v| v.as_str()) == Some(id))
        else {
            return false;
        };
        if let Some(object) = row.as_object_mut() {
            object.insert(
                "actionsJson".to_owned(),
                serde_json::Value::String("[]".to_owned()),
            );
        }
        let _ = self.save();
        true
    }

    /// 替换某条通知的 cachedImage；旧路径无人引用时删除磁盘缓存。
    pub fn replace_cached_image(&mut self, id: &str, new_cached: &str) -> bool {
        let Some(pos) = self
            .rows
            .iter()
            .position(|row| row.get("id").and_then(|v| v.as_str()) == Some(id))
        else {
            return false;
        };
        let previous = cached_image_of(&self.rows[pos]);
        if let Some(object) = self.rows[pos].as_object_mut() {
            object.insert(
                "cachedImage".to_owned(),
                serde_json::Value::String(new_cached.to_owned()),
            );
        }
        if let Some(previous) = previous {
            if normalize_image_path(new_cached) != previous {
                self.release_cached_path(&previous);
            }
        }
        let _ = self.save();
        true
    }

    fn release_cached_path(&self, cached: &str) {
        let normalized = normalize_image_path(cached);
        if normalized.is_empty() {
            return;
        }
        if !is_in_notifications_dir(&normalized, &self.notifications_dir) {
            return;
        }
        // 拒绝 `..` 组件，确保清理只落在缓存目录内。
        if Path::new(&normalized)
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return;
        }
        let still_used = self
            .rows
            .iter()
            .filter_map(cached_image_of)
            .any(|existing| existing == normalized);
        if still_used {
            return;
        }
        let _ = fs::remove_file(&normalized);
    }
}

fn current_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cached_image_of(row: &serde_json::Value) -> Option<String> {
    let raw = row.get("cachedImage").and_then(|v| v.as_str())?;
    let normalized = normalize_image_path(raw);
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

fn is_in_notifications_dir(path: &str, dir: &Path) -> bool {
    let normalized = normalize_image_path(path);
    let dir_text = normalize_image_path(&dir.to_string_lossy());
    if dir_text.is_empty() {
        return false;
    }
    let prefix = if dir_text.ends_with('/') {
        dir_text
    } else {
        format!("{dir_text}/")
    };
    normalized.starts_with(&prefix)
}

fn normalize_entry(
    value: serde_json::Value,
    notifications_dir: &Path,
) -> Option<(serde_json::Value, bool)> {
    let mut object = value.as_object().cloned()?;

    let string_field = |key: &str, object: &serde_json::Map<String, serde_json::Value>| {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let id = string_field("id", &object);
    let summary = string_field("summary", &object);
    let summary_markdown = string_field("summaryMarkdown", &object);
    let body = string_field("body", &object);
    let body_markdown = string_field("bodyMarkdown", &object);
    let app_name = string_field("appName", &object);
    let urgency = object
        .get("urgency")
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
        .filter(|value| (0..=2).contains(value))
        .unwrap_or(1);
    let timestamp = object
        .get("timestamp")
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
        .unwrap_or(0);
    let original_image = string_field("originalImage", &object);
    let raw_cached = string_field("cachedImage", &object);
    let mut cached_image = raw_cached.clone();
    let mut cached_changed = false;
    if cached_image.is_empty()
        || (!cached_image.starts_with("file://") && !cached_image.starts_with('/'))
    {
        cached_image = original_image.clone();
    } else if is_in_notifications_dir(&cached_image, notifications_dir) {
        let normalized = normalize_image_path(&cached_image);
        if !Path::new(&normalized).exists() {
            cached_image = original_image.clone();
            cached_changed = true;
        }
    }
    let actions_json = string_field("actionsJson", &object);
    let original_id = object
        .get("originalId")
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
        .unwrap_or(0);

    object.insert("id".to_owned(), serde_json::Value::String(id));
    object.insert("summary".to_owned(), serde_json::Value::String(summary));
    object.insert(
        "summaryMarkdown".to_owned(),
        serde_json::Value::String(summary_markdown),
    );
    object.insert("body".to_owned(), serde_json::Value::String(body));
    object.insert(
        "bodyMarkdown".to_owned(),
        serde_json::Value::String(body_markdown),
    );
    object.insert("appName".to_owned(), serde_json::Value::String(app_name));
    object.insert("urgency".to_owned(), serde_json::Value::from(urgency));
    object.insert("timestamp".to_owned(), serde_json::Value::from(timestamp));
    object.insert(
        "originalImage".to_owned(),
        serde_json::Value::String(original_image),
    );
    object.insert(
        "cachedImage".to_owned(),
        serde_json::Value::String(cached_image),
    );
    object.insert(
        "actionsJson".to_owned(),
        serde_json::Value::String(actions_json),
    );
    object.insert("originalId".to_owned(), serde_json::Value::from(original_id));
    Some((serde_json::Value::Object(object), cached_changed))
}

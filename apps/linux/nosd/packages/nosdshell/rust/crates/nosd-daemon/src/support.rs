//! 各系统域共用的纯 Safe Rust 支撑函数：JSON 与协议 Value 互转、原子写、
//! 默认目录解析与缓存路径规范化。

use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nosd_protocol::Value;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// serde_json::Value -> nosd_protocol::Value。
pub(crate) fn json_to_proto(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(number) => {
            if let Some(i) = number.as_i64() {
                Value::from(i)
            } else if let Some(u) = number.as_u64() {
                Value::Unsigned(u)
            } else if let Some(f) = number.as_f64() {
                Value::Float(f)
            } else {
                Value::Null
            }
        }
        serde_json::Value::String(s) => Value::Text(s.clone()),
        serde_json::Value::Array(items) => {
            Value::Array(items.iter().map(json_to_proto).collect())
        }
        serde_json::Value::Object(map) => Value::Map(
            map.iter()
                .map(|(k, v)| (Value::Text(k.clone()), json_to_proto(v)))
                .collect(),
        ),
    }
}

/// nosd_protocol::Value -> serde_json::Value（仅限可 JSON 表示的值）。
pub(crate) fn proto_to_json(value: &Value) -> Option<serde_json::Value> {
    match value {
        Value::Null => Some(serde_json::Value::Null),
        Value::Bool(b) => Some(serde_json::Value::Bool(*b)),
        Value::Unsigned(u) => Some(serde_json::Value::from(*u)),
        Value::Negative(n) => {
            let value = -1i128 - i128::from(*n);
            i64::try_from(value)
                .ok()
                .map(serde_json::Value::from)
                .or_else(|| serde_json::Number::from_f64(value as f64).map(serde_json::Value::Number))
        }
        Value::Float(f) => serde_json::Number::from_f64(*f).map(serde_json::Value::Number),
        Value::Bytes(_) => None,
        Value::Text(s) => Some(serde_json::Value::String(s.clone())),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(proto_to_json(item)?);
            }
            Some(serde_json::Value::Array(out))
        }
        Value::Map(entries) => {
            let mut map = serde_json::Map::new();
            for (key, val) in entries {
                let key = match key {
                    Value::Text(s) => s.clone(),
                    _ => return None,
                };
                map.insert(key, proto_to_json(val)?);
            }
            Some(serde_json::Value::Object(map))
        }
    }
}

/// RPC 参数转换为 JSON；无法表示时返回 Null（调用方按缺省参数处理）。
pub(crate) fn args_to_json(args: &Value) -> serde_json::Value {
    proto_to_json(args).unwrap_or(serde_json::Value::Null)
}

/// 同目录临时文件 + rename 的原子落盘。
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("nosd-file");
    let tmp = path.with_file_name(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_result
}

fn env_nonempty(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// `$NOSD_CACHE_DIR` 或 `$XDG_CACHE_HOME/nosdshell`（回退 `$HOME/.cache/nosdshell`）。
pub(crate) fn shell_cache_dir() -> PathBuf {
    if let Some(explicit) = env_nonempty("NOSD_CACHE_DIR") {
        return explicit;
    }
    let base = env_nonempty("XDG_CACHE_HOME")
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("nosdshell")
}

/// `$NOSD_CONFIG_DIR` 或 `$XDG_CONFIG_HOME/nosdshell`（回退 `$HOME/.config/nosdshell`）。
pub(crate) fn shell_config_dir() -> PathBuf {
    if let Some(explicit) = env_nonempty("NOSD_CONFIG_DIR") {
        return explicit;
    }
    let base = env_nonempty("XDG_CONFIG_HOME")
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/etc"));
    base.join("nosdshell")
}

pub(crate) fn epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// 与 QML `cachedImageToPath` 一致：去掉 `file://` 前缀并折叠重复斜杠。
pub(crate) fn normalize_image_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let stripped = path.strip_prefix("file://").unwrap_or(path);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_slash = false;
    for ch in stripped.chars() {
        if ch == '/' {
            if prev_slash {
                continue;
            }
            prev_slash = true;
        } else {
            prev_slash = false;
        }
        out.push(ch);
    }
    out
}

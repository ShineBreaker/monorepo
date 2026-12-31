//! 字体目录扫描与 `fonts.state` 服务：替代 FontService.qml 的两个 fc-list 子进程。
//!
//! 纯 Safe Rust 解析 SFNT 表判定 family 名与等宽属性；首次被订阅或收到
//! `fonts.refresh` 时才扫描文件系统，之后使用内存缓存。

pub mod sfnt;

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use nosd_protocol::{Call, Reply, Value};

use crate::hub::{Hub, LifecycleGuard, TopicEvent};
use crate::rpc::{error_reply, ok_reply, RpcContext};
use crate::support::json_to_proto;

pub const TOPIC: &str = "fonts.state";
const MAX_SCAN_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontEntry {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontCatalog {
    pub available: Vec<FontEntry>,
    pub monospace: Vec<FontEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct FontsConfig {
    /// 为 None 时扫描标准字体目录集合。
    pub dirs: Option<Vec<PathBuf>>,
}

fn env_nonempty(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 标准字体目录候选（扫描时会 canonicalize 去重）。
pub fn font_dirs() -> Vec<PathBuf> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/root"));
    let xdg_data_home = env_nonempty("XDG_DATA_HOME")
        .unwrap_or_else(|| home.join(".local/share"));
    let mut dirs = vec![
        xdg_data_home.join("fonts"),
        home.join(".fonts"),
        home.join(".local/share/fonts"),
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/run/current-system/profile/share/fonts"),
        home.join(".guix-home/profile/share/fonts"),
    ];
    if let Some(guix_profile) = env_nonempty("GUIX_PROFILE") {
        dirs.push(guix_profile.join("share/fonts"));
    }
    let data_dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    for base in env::split_paths(&data_dirs) {
        if !base.as_os_str().is_empty() {
            dirs.push(base.join("fonts"));
        }
    }
    if let Some(fontconfig) = env::var_os("FONTCONFIG_FILE").filter(|value| !value.is_empty()) {
        dirs.extend(parse_fontconfig_dirs(
            Path::new(&fontconfig),
            &xdg_data_home,
            &home,
        ));
    }
    dirs
}

fn parse_fontconfig_dirs(path: &Path, xdg_data_home: &Path, home: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("<dir") {
        let after = &rest[start + 4..];
        let Some(gt) = after.find('>') else {
            break;
        };
        let attrs = &after[..gt];
        if !attrs.is_empty() && !attrs.starts_with(char::is_whitespace) {
            // 例如 <directory> 之类不是 <dir> 标签。
            rest = &after[gt + 1..];
            continue;
        }
        let body = &after[gt + 1..];
        let Some(end) = body.find("</dir>") else {
            break;
        };
        let mut value = body[..end].trim();
        if let Some(inner) = value.strip_prefix("<![CDATA[").and_then(|s| s.strip_suffix("]]>")) {
            value = inner.trim();
        }
        if !value.is_empty() {
            let resolved = if let Some(rest_path) = value.strip_prefix('~') {
                home.join(rest_path.trim_start_matches('/'))
            } else if value.starts_with('/') {
                PathBuf::from(value)
            } else if attrs.contains("prefix=\"xdg\"") {
                xdg_data_home.join(value)
            } else {
                path.parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(value)
            };
            dirs.push(resolved);
        }
        rest = &body[end + "</dir>".len()..];
    }
    dirs
}

fn is_font_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            )
        })
        .unwrap_or(false)
}

/// 扫描指定目录集合：去重（canonical path）并防 symlink 循环。
pub fn scan_font_dirs(dirs: &[PathBuf]) -> FontCatalog {
    let mut families: BTreeMap<String, bool> = BTreeMap::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut visited_files: HashSet<PathBuf> = HashSet::new();
    for dir in dirs {
        walk_fonts(dir, 0, &mut visited, &mut visited_files, &mut families);
    }
    let mut names: Vec<(String, bool)> = families.into_iter().collect();
    names.sort_by(|(a, _), (b, _)| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let mut catalog = FontCatalog::default();
    for (name, mono) in names {
        let entry = FontEntry {
            key: name.clone(),
            name,
        };
        if mono {
            catalog.monospace.push(entry.clone());
        }
        catalog.available.push(entry);
    }
    catalog
}

/// 扫描标准字体目录。
pub fn scan_fonts() -> FontCatalog {
    scan_font_dirs(&font_dirs())
}

fn walk_fonts(
    dir: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    visited_files: &mut HashSet<PathBuf>,
    families: &mut BTreeMap<String, bool>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(canonical) = fs::canonicalize(dir) else {
        return;
    };
    if !canonical.is_dir() {
        return;
    }
    if !visited.insert(canonical.clone()) {
        return;
    }
    let Ok(entries) = fs::read_dir(&canonical) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            walk_fonts(&path, depth + 1, visited, visited_files, families);
        } else if meta.is_file() && is_font_path(&path) {
            let Ok(canonical_file) = fs::canonicalize(&path) else {
                continue;
            };
            if !visited_files.insert(canonical_file.clone()) {
                continue;
            }
            for face in sfnt::parse_font_file(&canonical_file) {
                let mono = face.monospace || face.family.to_lowercase().contains("mono");
                families
                    .entry(face.family)
                    .and_modify(|existing| *existing |= mono)
                    .or_insert(mono);
            }
        }
    }
}

fn entries_json(entries: &[FontEntry]) -> Vec<serde_json::Value> {
    entries
        .iter()
        .map(|entry| serde_json::json!({ "key": entry.key, "name": entry.name }))
        .collect()
}

#[derive(Debug, Clone, Default)]
struct State {
    loaded: bool,
    loading: bool,
    catalog: FontCatalog,
}

struct Inner {
    hub: Arc<Hub>,
    dirs: Option<Vec<PathBuf>>,
    state: Mutex<State>,
    scan_lock: Mutex<()>,
    rev: AtomicU64,
    scan_count: AtomicU64,
    stop: AtomicBool,
}

pub struct FontsController {
    inner: Arc<Inner>,
    watcher: Mutex<Option<JoinHandle<()>>>,
    /// 生命周期订阅注销凭证：停机时先注销以唤醒阻塞在 `recv` 的监听线程。
    lifecycle: Option<LifecycleGuard>,
}

impl FontsController {
    pub fn spawn(hub: Arc<Hub>, config: FontsConfig) -> Self {
        let inner = Arc::new(Inner {
            hub: hub.clone(),
            dirs: config.dirs,
            state: Mutex::new(State::default()),
            scan_lock: Mutex::new(()),
            rev: AtomicU64::new(0),
            scan_count: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&inner);
        hub.register_rpc(
            "fonts.refresh",
            move |call: &Call, _ctx: &RpcContext<'_>| -> Reply {
                let Some(inner) = weak.upgrade() else {
                    return error_reply(call, "fonts service unavailable");
                };
                inner.scan_and_publish(true);
                ok_reply(call, inner.snapshot_proto())
            },
        );
        let (lifecycle_rx, lifecycle_guard) = hub.subscribe_lifecycle_guarded();
        let watcher_inner = inner.clone();
        let watcher = thread::Builder::new()
            .name("nosd-fonts-lifecycle".to_owned())
            .spawn(move || watcher_loop(&watcher_inner, lifecycle_rx))
            .expect("spawn fonts lifecycle thread");
        Self {
            inner,
            watcher: Mutex::new(Some(watcher)),
            lifecycle: Some(lifecycle_guard),
        }
    }

    pub fn state(&self) -> Value {
        self.inner.snapshot_proto()
    }

    pub fn refresh(&self) -> Value {
        self.inner.scan_and_publish(true);
        self.inner.snapshot_proto()
    }

    pub fn scan_count(&self) -> u64 {
        self.inner.scan_count.load(Ordering::SeqCst)
    }
}

impl Drop for FontsController {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        // 先注销生命周期订阅唤醒生命周期线程，再 join。
        if let Some(lifecycle) = self.lifecycle.take() {
            lifecycle.unregister();
        }
        if let Some(handle) = self
            .watcher
            .lock()
            .expect("fonts watcher lock poisoned")
            .take()
        {
            let _ = handle.join();
        }
    }
}

impl Inner {
    fn snapshot_json(&self) -> serde_json::Value {
        let state = self.state.lock().expect("fonts state lock poisoned");
        serde_json::json!({
            "loaded": state.loaded,
            "loading": state.loading,
            "available": entries_json(&state.catalog.available),
            "monospace": entries_json(&state.catalog.monospace),
        })
    }

    fn snapshot_proto(&self) -> Value {
        json_to_proto(&self.snapshot_json())
    }

    fn publish(&self) {
        let snapshot = self.snapshot_json();
        let rev = self.rev.fetch_add(1, Ordering::SeqCst) + 1;
        self.hub.publish_snapshot(TOPIC, rev, json_to_proto(&snapshot));
    }

    fn scan_and_publish(&self, force: bool) {
        let _guard = self.scan_lock.lock().expect("fonts scan lock poisoned");
        if !force && self.state.lock().expect("fonts state lock poisoned").loaded {
            return;
        }
        {
            let mut state = self.state.lock().expect("fonts state lock poisoned");
            state.loading = true;
        }
        let dirs = self.dirs.clone().unwrap_or_else(font_dirs);
        let catalog = scan_font_dirs(&dirs);
        self.scan_count.fetch_add(1, Ordering::SeqCst);
        {
            let mut state = self.state.lock().expect("fonts state lock poisoned");
            state.loaded = true;
            state.loading = false;
            state.catalog = catalog;
        }
        self.publish();
    }
}

fn watcher_loop(inner: &Arc<Inner>, rx: std::sync::mpsc::Receiver<TopicEvent>) {
    // 阻塞等待生命周期事件：无事件不醒，停机由注销订阅触发 `Disconnected`。
    while let Ok(event) = rx.recv() {
        match event {
            TopicEvent::Activated(topic) if topic == TOPIC => {
                inner.scan_and_publish(false);
            }
            _ => {}
        }
    }
}

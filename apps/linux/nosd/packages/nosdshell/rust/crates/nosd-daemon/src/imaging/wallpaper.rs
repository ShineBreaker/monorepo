//! 原生壁纸索引：并发目录扫描、确定性排序、`wallpaper.list` 增量 diff
//! 与每输出壁纸映射 `currentByOutput`。
//!
//! Topic：
//! - `wallpaper.state`：`directory` / `recursive` / `count` / `currentByOutput`
//! - `wallpaper.list`：`rows`（每行含 key/path/name/dir/size/mtime），增量走 list_delta

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use nosd_protocol::{ListOp, Value};

use crate::hub::Hub;

pub const TOPIC_STATE: &str = "wallpaper.state";
pub const TOPIC_LIST: &str = "wallpaper.list";
pub const SUPPORTED_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];
pub const DEFAULT_OUTPUT: &str = "default";

/// 一条已索引壁纸记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallpaperEntry {
    pub key: String,
    pub path: String,
    pub name: String,
    pub dir: String,
    pub size: u64,
    pub mtime: u64,
}

impl WallpaperEntry {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("key", Value::Text(self.key.clone())),
            ("path", Value::Text(self.path.clone())),
            ("name", Value::Text(self.name.clone())),
            ("dir", Value::Text(self.dir.clone())),
            ("size", Value::Unsigned(self.size)),
            ("mtime", Value::Unsigned(self.mtime)),
        ])
    }
}

struct WallpaperInner {
    directory: String,
    recursive: bool,
    rows: Vec<WallpaperEntry>,
    current_by_output: BTreeMap<String, String>,
    list_initialized: bool,
    state_initialized: bool,
    list_rev: u64,
    state_rev: u64,
    rng: u64,
}

impl WallpaperInner {
    fn state_value(&self) -> Value {
        Value::object([
            ("directory", Value::Text(self.directory.clone())),
            ("recursive", Value::Bool(self.recursive)),
            ("count", Value::Unsigned(self.rows.len() as u64)),
            ("currentByOutput", map_value(&self.current_by_output)),
        ])
    }
}

/// 壁纸索引服务：维护最近一次扫描结果与多屏当前壁纸映射。
pub struct WallpaperIndex {
    inner: Mutex<WallpaperInner>,
}

impl Default for WallpaperIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl WallpaperIndex {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(WallpaperInner {
                directory: String::new(),
                recursive: false,
                rows: Vec::new(),
                current_by_output: BTreeMap::new(),
                list_initialized: false,
                state_initialized: false,
                list_rev: 0,
                state_rev: 0,
                rng: seed_rng(),
            }),
        }
    }

    pub fn rows(&self) -> Vec<WallpaperEntry> {
        self.inner
            .lock()
            .expect("wallpaper state poisoned")
            .rows
            .clone()
    }

    pub fn current_by_output(&self) -> BTreeMap<String, String> {
        self.inner
            .lock()
            .expect("wallpaper state poisoned")
            .current_by_output
            .clone()
    }

}

/// 扫描选项：QML 浏览/排序/隐藏文件开关下沉到原生扫描。
#[derive(Clone, Debug)]
pub struct ScanOptions {
    pub recursive: bool,
    pub show_hidden: bool,
    pub sort_order: String,
    pub with_dirs: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            recursive: false,
            show_hidden: false,
            sort_order: "name".to_owned(),
            with_dirs: false,
        }
    }
}

impl WallpaperIndex {
    /// 扫描目录并发布 `wallpaper.list` 增量与 `wallpaper.state` 更新。
    pub fn scan(&self, directory: &str, recursive: bool, hub: &Hub) -> Result<Value, String> {
        self.scan_with_options(
            directory,
            &ScanOptions {
                recursive,
                ..ScanOptions::default()
            },
            hub,
        )
    }

    pub fn scan_with_options(
        &self,
        directory: &str,
        options: &ScanOptions,
        hub: &Hub,
    ) -> Result<Value, String> {
        if directory.is_empty() {
            return Err("directory must not be empty".to_owned());
        }
        let canonical = fs::canonicalize(directory)
            .map_err(|e| format!("cannot access wallpaper directory {directory}: {e}"))?;
        if !canonical.is_dir() {
            return Err(format!(
                "wallpaper directory is not a directory: {}",
                canonical.display()
            ));
        }
        let entries = scan_directory_with_options(&canonical, options)?;
        let directories = if options.with_dirs {
            list_subdirectories(&canonical, options.show_hidden)
        } else {
            Vec::new()
        };
        let directory_string = canonical.to_string_lossy().into_owned();

        let mut inner = self.inner.lock().expect("wallpaper state poisoned");
        let ops = diff_entries(&inner.rows, &entries, !inner.list_initialized);
        if !ops.is_empty() {
            inner.list_rev += 1;
            hub.publish_list_delta(TOPIC_LIST, inner.list_rev, ops)
                .map_err(|e| format!("publish wallpaper.list failed: {e}"))?;
        }
        inner.rows = entries;
        inner.directory = directory_string.clone();
        inner.recursive = options.recursive;
        inner.list_initialized = true;

        let fields = Value::object([
            ("directory", Value::Text(directory_string.clone())),
            ("recursive", Value::Bool(options.recursive)),
            ("count", Value::Unsigned(inner.rows.len() as u64)),
        ]);
        publish_state(&mut inner, hub, fields)?;

        Ok(Value::object([
            ("directory", Value::Text(directory_string)),
            ("recursive", Value::Bool(options.recursive)),
            ("count", Value::Unsigned(inner.rows.len() as u64)),
            (
                "rows",
                Value::Array(inner.rows.iter().map(WallpaperEntry::to_value).collect()),
            ),
            (
                "directories",
                Value::Array(directories.into_iter().map(Value::Text).collect()),
            ),
            (
                "currentByOutput",
                map_value(&inner.current_by_output),
            ),
            ("listRevision", Value::Unsigned(inner.list_rev)),
            ("stateRevision", Value::Unsigned(inner.state_rev)),
        ]))
    }

    /// 设置指定输出的当前壁纸。
    pub fn set(
        &self,
        path: &str,
        output: Option<&str>,
        hub: &Hub,
    ) -> Result<Value, String> {
        if path.is_empty() {
            return Err("path must not be empty".to_owned());
        }
        let canonical = fs::canonicalize(path)
            .map_err(|e| format!("wallpaper not found {path}: {e}"))?;
        if !canonical.is_file() {
            return Err(format!("wallpaper is not a file: {path}"));
        }
        let canonical_string = canonical.to_string_lossy().into_owned();
        let output = output.filter(|s| !s.is_empty()).unwrap_or(DEFAULT_OUTPUT);
        let mut inner = self.inner.lock().expect("wallpaper state poisoned");
        inner
            .current_by_output
            .insert(output.to_owned(), canonical_string.clone());
        let fields = Value::object([("currentByOutput", map_value(&inner.current_by_output))]);
        publish_state(&mut inner, hub, fields)?;
        Ok(Value::object([
            ("path", Value::Text(canonical_string)),
            ("output", Value::Text(output.to_owned())),
            ("currentByOutput", map_value(&inner.current_by_output)),
        ]))
    }

    /// 从最近一次扫描结果中为指定输出随机选一张壁纸。
    pub fn random(&self, output: Option<&str>, hub: &Hub) -> Result<Value, String> {
        let output = output.filter(|s| !s.is_empty()).unwrap_or(DEFAULT_OUTPUT);
        let mut inner = self.inner.lock().expect("wallpaper state poisoned");
        if inner.rows.is_empty() {
            return Err("no wallpapers available; run wallpaper.scan first".to_owned());
        }
        let random = next_rand(&mut inner.rng);
        let chosen = {
            let current = inner.current_by_output.get(output).map(String::as_str);
            let mut candidates: Vec<&WallpaperEntry> = inner
                .rows
                .iter()
                .filter(|entry| inner.rows.len() == 1 || Some(entry.path.as_str()) != current)
                .collect();
            if candidates.is_empty() {
                candidates = inner.rows.iter().collect();
            }
            let index = (random as usize) % candidates.len();
            candidates[index].path.clone()
        };
        inner
            .current_by_output
            .insert(output.to_owned(), chosen.clone());
        let fields = Value::object([("currentByOutput", map_value(&inner.current_by_output))]);
        publish_state(&mut inner, hub, fields)?;
        Ok(Value::object([
            ("path", Value::Text(chosen)),
            ("output", Value::Text(output.to_owned())),
            ("currentByOutput", map_value(&inner.current_by_output)),
        ]))
    }
}

fn publish_state(inner: &mut WallpaperInner, hub: &Hub, fields: Value) -> Result<(), String> {
    if !inner.state_initialized {
        inner.state_rev += 1;
        hub.publish_snapshot(TOPIC_STATE, inner.state_rev, inner.state_value());
        inner.state_initialized = true;
        Ok(())
    } else {
        inner.state_rev += 1;
        hub.publish_patch(TOPIC_STATE, inner.state_rev, fields)
            .map_err(|e| format!("publish wallpaper.state failed: {e}"))
    }
}

fn map_value(map: &BTreeMap<String, String>) -> Value {
    Value::Map(
        map.iter()
            .map(|(k, v)| (Value::Text(k.clone()), Value::Text(v.clone())))
            .collect(),
    )
}

/// 判断文件名是否为支持的壁纸扩展名。
pub fn is_supported_image(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext {
        Some(ext) => SUPPORTED_EXTENSIONS.contains(&ext.as_str()),
        None => false,
    }
}

/// 并发扫描目录得到确定性排序的壁纸条目（按名称大小写不敏感排序）。
pub fn scan_directory(directory: &Path, recursive: bool) -> Result<Vec<WallpaperEntry>, String> {
    scan_directory_with_options(
        directory,
        &ScanOptions {
            recursive,
            ..ScanOptions::default()
        },
    )
}

pub fn scan_directory_with_options(
    directory: &Path,
    options: &ScanOptions,
) -> Result<Vec<WallpaperEntry>, String> {
    let root = fs::canonicalize(directory)
        .map_err(|e| format!("cannot access wallpaper directory {}: {e}", directory.display()))?;
    if !root.is_dir() {
        return Err(format!(
            "wallpaper directory is not a directory: {}",
            root.display()
        ));
    }
    let files = collect_image_files(&root, options.recursive, options.show_hidden)?;
    let mut entries = attach_metadata(files);
    sort_entries(&mut entries, &options.sort_order);
    Ok(entries)
}

fn sort_entries(entries: &mut [WallpaperEntry], sort_order: &str) {
    entries.sort_by(|a, b| {
        let al = a.name.to_lowercase();
        let bl = b.name.to_lowercase();
        match sort_order {
            "name_desc" => bl.cmp(&al).then_with(|| b.name.cmp(&a.name)).then_with(|| b.path.cmp(&a.path)),
            "date_desc" => b.mtime.cmp(&a.mtime).then_with(|| al.cmp(&bl)).then_with(|| a.path.cmp(&b.path)),
            "date_asc" => a.mtime.cmp(&b.mtime).then_with(|| al.cmp(&bl)).then_with(|| a.path.cmp(&b.path)),
            _ => al.cmp(&bl).then_with(|| a.name.cmp(&b.name)).then_with(|| a.path.cmp(&b.path)),
        }
    });
}

fn list_subdirectories(root: &Path, show_hidden: bool) -> Vec<String> {
    let mut dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            if entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                dirs.push(entry.path().to_string_lossy().into_owned());
            }
        }
    }
    dirs.sort();
    dirs
}

fn collect_image_files(
    root: &Path,
    recursive: bool,
    show_hidden: bool,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let read_dir = match fs::read_dir(&directory) {
            Ok(read_dir) => read_dir,
            Err(err) => {
                if directory == root {
                    return Err(format!(
                        "cannot read wallpaper directory {}: {err}",
                        root.display()
                    ));
                }
                continue;
            }
        };
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if recursive {
                    stack.push(entry.path());
                }
            } else if file_type.is_file() && is_supported_image(&name) {
                out.push((entry.path(), name));
            }
        }
    }
    Ok(out)
}

fn attach_metadata(files: Vec<(PathBuf, String)>) -> Vec<WallpaperEntry> {
    let threads = worker_threads();
    if threads <= 1 || files.len() < 32 {
        return files
            .into_iter()
            .filter_map(|(path, name)| entry_from_file(&path, name))
            .collect();
    }
    let chunk_size = files.len().div_ceil(threads);
    let chunk_results: Vec<Vec<WallpaperEntry>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in files.chunks(chunk_size) {
            handles.push(scope.spawn(move || {
                chunk
                    .iter()
                    .filter_map(|(path, name)| entry_from_file(path, name.clone()))
                    .collect::<Vec<_>>()
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    chunk_results.into_iter().flatten().collect()
}

fn entry_from_file(path: &Path, name: String) -> Option<WallpaperEntry> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let path_string = path.to_string_lossy().into_owned();
    let dir = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(WallpaperEntry {
        key: path_string.clone(),
        path: path_string,
        name,
        dir,
        size: meta.len(),
        mtime,
    })
}

fn worker_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 4)
}

/// 计算列表增量：首次 Reset，后续最小 Remove/Upsert/Move 序列。
pub fn diff_entries(old: &[WallpaperEntry], new: &[WallpaperEntry], first: bool) -> Vec<ListOp> {
    if first {
        return vec![ListOp::Reset {
            rows: new.iter().map(WallpaperEntry::to_value).collect(),
        }];
    }
    let old_by_key: HashMap<&str, &WallpaperEntry> = old
        .iter()
        .map(|entry| (entry.key.as_str(), entry))
        .collect();
    let new_by_key: HashMap<&str, &WallpaperEntry> = new
        .iter()
        .map(|entry| (entry.key.as_str(), entry))
        .collect();
    let mut ops = Vec::new();
    for entry in old {
        if !new_by_key.contains_key(entry.key.as_str()) {
            ops.push(ListOp::Remove {
                key: entry.key.clone(),
            });
        }
    }
    let mut current: Vec<String> = old
        .iter()
        .filter(|entry| new_by_key.contains_key(entry.key.as_str()))
        .map(|entry| entry.key.clone())
        .collect();
    for entry in new {
        match old_by_key.get(entry.key.as_str()) {
            Some(previous) if *previous == entry => {}
            _ => {
                ops.push(ListOp::Upsert {
                    key: entry.key.clone(),
                    index: None,
                    row: entry.to_value(),
                });
                if !current.iter().any(|key| key == &entry.key) {
                    current.push(entry.key.clone());
                }
            }
        }
    }
    for (index, entry) in new.iter().enumerate() {
        if current[index] != entry.key {
            let from = current
                .iter()
                .position(|key| key == &entry.key)
                .expect("all new keys are present after removals and upserts");
            let key = current.remove(from);
            current.insert(index, key.clone());
            ops.push(ListOp::Move {
                key,
                index: index as u64,
            });
        }
    }
    ops
}

fn seed_rng() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    (nanos ^ (u64::from(std::process::id()) << 32)) | 1
}

fn next_rand(state: &mut u64) -> u64 {
    if *state == 0 {
        *state = seed_rng();
    }
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

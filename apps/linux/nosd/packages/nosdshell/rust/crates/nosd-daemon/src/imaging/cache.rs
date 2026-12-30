//! 多线程图像缓存：壁纸缩略图、预模糊、通知图标引用计数与缓存清理。
//!
//! 所有解码/缩放/模糊/编码均在进程内用 `image` crate 完成，零 ImageMagick
//! 子进程；写盘走同目录临时文件 + `rename` 原子落盘。预模糊复用
//! `tools/nosd-blur` 的 cover-resize + 三次 box blur 近似高斯算法。

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};
use nosd_protocol::Value;

use crate::hub::Hub;
use crate::imaging::hash::sha256_hex;

const MAX_DIMENSION: u32 = 16_384;

/// 缩略图缩放方式：cover 填满目标框并居中裁剪，contain 等比缩放放进目标框。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Cover,
    Contain,
}

impl Fit {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.to_ascii_lowercase().as_str() {
            "cover" => Ok(Self::Cover),
            "contain" => Ok(Self::Contain),
            other => Err(format!(
                "unsupported fit mode '{other}' (expected cover or contain)"
            )),
        }
    }
}

/// 单次缩略图/预模糊生成结果。
#[derive(Clone, Debug)]
pub struct CacheEntry {
    pub source: PathBuf,
    pub cache_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub hit: bool,
}

impl CacheEntry {
    pub fn to_value(&self) -> Value {
        Value::object([
            (
                "source",
                Value::Text(self.source.to_string_lossy().into_owned()),
            ),
            (
                "cachePath",
                Value::Text(self.cache_path.to_string_lossy().into_owned()),
            ),
            ("width", Value::Unsigned(u64::from(self.width))),
            ("height", Value::Unsigned(u64::from(self.height))),
            ("hit", Value::Bool(self.hit)),
        ])
    }
}

/// 通知图标缓存结果。
#[derive(Clone, Debug)]
pub struct NotificationEntry {
    pub source: PathBuf,
    pub hash: String,
    pub cache_path: PathBuf,
    pub ref_count: usize,
    pub shared: bool,
}

impl NotificationEntry {
    pub fn to_value(&self) -> Value {
        Value::object([
            (
                "source",
                Value::Text(self.source.to_string_lossy().into_owned()),
            ),
            ("hash", Value::Text(self.hash.clone())),
            (
                "cachePath",
                Value::Text(self.cache_path.to_string_lossy().into_owned()),
            ),
            ("refCount", Value::Unsigned(self.ref_count as u64)),
            ("shared", Value::Bool(self.shared)),
        ])
    }
}

/// 通知图标引用释放结果。
#[derive(Clone, Debug)]
pub struct NotificationRelease {
    pub released: usize,
    pub removed: usize,
    pub ref_count: usize,
    pub removed_paths: Vec<PathBuf>,
}

impl NotificationRelease {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("released", Value::Unsigned(self.released as u64)),
            ("removed", Value::Unsigned(self.removed as u64)),
            ("refCount", Value::Unsigned(self.ref_count as u64)),
            (
                "removedPaths",
                Value::Array(
                    self.removed_paths
                        .iter()
                        .map(|p| Value::Text(p.to_string_lossy().into_owned()))
                        .collect(),
                ),
            ),
        ])
    }
}

/// 缓存清理报告。
#[derive(Clone, Debug)]
pub struct PruneReport {
    pub removed: usize,
    pub freed_bytes: u64,
    pub remaining_bytes: u64,
}

impl PruneReport {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("removed", Value::Unsigned(self.removed as u64)),
            ("freedBytes", Value::Unsigned(self.freed_bytes)),
            ("remainingBytes", Value::Unsigned(self.remaining_bytes)),
        ])
    }
}

type BoxedJob = Box<dyn FnOnce() + Send + 'static>;

struct PoolShared {
    queue: Mutex<Vec<BoxedJob>>,
    condvar: Condvar,
    stop: AtomicBool,
}

fn default_worker_count() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 4)
}

/// 有界工作线程池：默认 min(available_parallelism, 4) 线程。
struct WorkerPool {
    shared: Arc<PoolShared>,
    handles: Mutex<Vec<JoinHandle<()>>>,
    threads: usize,
}

impl WorkerPool {
    fn new() -> Self {
        let threads = default_worker_count();
        let shared = Arc::new(PoolShared {
            queue: Mutex::new(Vec::new()),
            condvar: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let mut handles = Vec::with_capacity(threads);
        for index in 0..threads {
            let shared = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("nosd-imaging-{index}"))
                .spawn(move || worker_loop(&shared))
                .expect("spawn imaging worker");
            handles.push(handle);
        }
        Self {
            shared,
            handles: Mutex::new(handles),
            threads,
        }
    }

    fn submit(&self, job: BoxedJob) -> bool {
        if self.shared.stop.load(Ordering::SeqCst) {
            return false;
        }
        let mut queue = self.shared.queue.lock().expect("imaging queue poisoned");
        queue.push(job);
        self.shared.condvar.notify_one();
        true
    }

    fn execute<F, T>(&self, job: F) -> Result<T, String>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let submitted = self.submit(Box::new(move || {
            let _ = tx.send(job());
        }));
        if !submitted {
            return Err("image cache worker pool is stopped".to_owned());
        }
        rx.recv()
            .map_err(|_| "image cache worker stopped before completing job".to_owned())
    }

    fn threads(&self) -> usize {
        self.threads
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.condvar.notify_all();
        let handles = {
            let mut guard = self.handles.lock().expect("imaging handles poisoned");
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            let _ = handle.join();
        }
    }
}

fn worker_loop(shared: &PoolShared) {
    loop {
        let job = {
            let mut queue = shared.queue.lock().expect("imaging queue poisoned");
            loop {
                if !queue.is_empty() {
                    let job = queue.remove(0);
                    break Some(job);
                }
                if shared.stop.load(Ordering::SeqCst) {
                    break None;
                }
                queue = shared
                    .condvar
                    .wait(queue)
                    .expect("imaging queue poisoned while waiting");
            }
        };
        match job {
            Some(job) => job(),
            None => break,
        }
    }
}

#[derive(Default)]
struct NotificationState {
    /// 内容哈希 -> 持有引用者集合。
    refs: HashMap<String, BTreeSet<String>>,
}

/// 进程内图像缓存，持有工作线程池。
pub struct ImageCache {
    root: PathBuf,
    pool: WorkerPool,
    notifications: Mutex<NotificationState>,
    tmp_seq: Arc<AtomicU64>,
}

impl ImageCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            pool: WorkerPool::new(),
            notifications: Mutex::new(NotificationState::default()),
            tmp_seq: Arc::new(AtomicU64::new(1)),
        }
    }

    /// 默认缓存根：`$XDG_CACHE_HOME/nosdshell/images`（缺省 `$HOME/.cache/...`）。
    pub fn default_root() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("nosdshell").join("images");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".cache")
                    .join("nosdshell")
                    .join("images");
            }
        }
        std::env::temp_dir().join("nosdshell-images")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn worker_count(&self) -> usize {
        self.pool.threads()
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.root.join("wallpapers").join("thumbnails")
    }

    pub fn large_dir(&self) -> PathBuf {
        self.root.join("wallpapers").join("large")
    }

    pub fn blur_dir(&self) -> PathBuf {
        self.root.join("wallpapers").join("blurred")
    }

    pub fn notifications_dir(&self) -> PathBuf {
        self.root.join("notifications")
    }

    /// 生成/命中壁纸缩略图。
    pub fn thumbnail(
        &self,
        source: &Path,
        width: u32,
        height: u32,
        fit: Fit,
    ) -> Result<CacheEntry, String> {
        self.thumbnail_in(self.thumbs_dir(), source, width, height, fit)
    }

    /// 生成/命中原尺寸大图缓存（`wallpapers/large`）。
    pub fn large(
        &self,
        source: &Path,
        width: u32,
        height: u32,
        fit: Fit,
    ) -> Result<CacheEntry, String> {
        self.thumbnail_in(self.large_dir(), source, width, height, fit)
    }

    fn thumbnail_in(
        &self,
        dir: PathBuf,
        source: &Path,
        width: u32,
        height: u32,
        fit: Fit,
    ) -> Result<CacheEntry, String> {
        validate_dimensions(width, height)?;
        let stamp = source_stamp(source)?;
        let key = thumbnail_key(&stamp, width, height, fit);
        let dest = dir.join(format!("{key}.png"));
        if dest.is_file() {
            return Ok(CacheEntry {
                source: source.to_path_buf(),
                cache_path: dest,
                width,
                height,
                hit: true,
            });
        }
        let tmp_seq = Arc::clone(&self.tmp_seq);
        let src = source.to_path_buf();
        let dest_for_job = dest.clone();
        self.pool.execute(move || {
            generate_thumbnail(&tmp_seq, &src, &dest_for_job, width, height, fit)
        })?
    }

    /// 生成/命中壁纸预模糊图（cover-resize + 高斯近似模糊）。
    pub fn blur(
        &self,
        source: &Path,
        width: u32,
        height: u32,
        sigma: Option<f32>,
    ) -> Result<CacheEntry, String> {
        validate_dimensions(width, height)?;
        let sigma = normalize_sigma(width, height, sigma)?;
        let stamp = source_stamp(source)?;
        let key = blur_key(&stamp, width, height, sigma);
        let dest = self.blur_dir().join(format!("{key}.png"));
        if dest.is_file() {
            return Ok(CacheEntry {
                source: source.to_path_buf(),
                cache_path: dest,
                width,
                height,
                hit: true,
            });
        }
        let tmp_seq = Arc::clone(&self.tmp_seq);
        let src = source.to_path_buf();
        let dest_for_job = dest.clone();
        self.pool.execute(move || {
            if dest_for_job.is_file() {
                return Ok(CacheEntry {
                    source: src,
                    cache_path: dest_for_job,
                    width,
                    height,
                    hit: true,
                });
            }
            let img = decode_image(&src)?;
            let blurred = blur_image(&img, width, height, sigma);
            let bytes = encode_png(&blurred)?;
            atomic_write(&tmp_seq, &dest_for_job, &bytes)?;
            Ok(CacheEntry {
                source: src,
                cache_path: dest_for_job,
                width,
                height,
                hit: false,
            })
        })?
    }

    /// 批量后台预热缩略图；每个结果通过 Hub 发布 `thumbnail_ready` 事件。
    pub fn warm_thumbnails(
        &self,
        paths: &[String],
        width: u32,
        height: u32,
        fit: Fit,
        hub: Option<Weak<Hub>>,
    ) -> Result<usize, String> {
        validate_dimensions(width, height)?;
        for source in paths {
            let root = self.root.clone();
            let tmp_seq = Arc::clone(&self.tmp_seq);
            let source_string = source.clone();
            let hub = hub.clone();
            let submitted = self.pool.submit(Box::new(move || {
                let src = PathBuf::from(&source_string);
                let result = warm_one(&root, &tmp_seq, &src, width, height, fit);
                let Some(hub) = hub.as_ref().and_then(Weak::upgrade) else {
                    return;
                };
                match result {
                    Ok(entry) => {
                        hub.publish_event(
                            "imaging",
                            "thumbnail_ready",
                            Value::object([
                                ("source", Value::Text(source_string.clone())),
                                (
                                    "cachePath",
                                    Value::Text(
                                        entry.cache_path.to_string_lossy().into_owned(),
                                    ),
                                ),
                                ("width", Value::Unsigned(u64::from(width))),
                                ("height", Value::Unsigned(u64::from(height))),
                            ]),
                        );
                    }
                    Err(error) => {
                        hub.publish_event(
                            "imaging",
                            "thumbnail_failed",
                            Value::object([
                                ("source", Value::Text(source_string.clone())),
                                ("error", Value::Text(error)),
                            ]),
                        );
                    }
                }
            }));
            if !submitted {
                return Err("image cache worker pool is stopped".to_owned());
            }
        }
        Ok(paths.len())
    }

    /// 缓存通知图标（内容寻址），按 owner 严格引用计数。
    pub fn cache_notification_icon(
        &self,
        source: &Path,
        owner: &str,
    ) -> Result<NotificationEntry, String> {
        self.cache_notification_icon_with_key(source, None, owner)
    }

    /// 缓存通知图标，按 owner 严格引用计数；传入 `key_source` 时按来源 URI 的 sha256 命名。
    pub fn cache_notification_icon_with_key(
        &self,
        source: &Path,
        key_source: Option<&str>,
        owner: &str,
    ) -> Result<NotificationEntry, String> {
        if owner.is_empty() {
            return Err("notification icon owner must not be empty".to_owned());
        }
        let bytes = fs::read(source)
            .map_err(|e| format!("cannot read notification icon {}: {e}", source.display()))?;
        // 先验证可解码，损坏图片优雅报错而不是缓存坏文件。
        let image = image::load_from_memory(&bytes)
            .map_err(|e| format!("cannot decode notification icon {}: {e}", source.display()))?;
        let hash = match key_source.filter(|value| !value.is_empty()) {
            Some(uri) => sha256_hex(uri.as_bytes()),
            None => sha256_hex(&bytes),
        };
        let dest = self.notifications_dir().join(format!("{hash}.png"));
        let png_bytes = if has_png_magic(&bytes) {
            bytes
        } else {
            encode_png(&image)?
        };

        let mut state = self
            .notifications
            .lock()
            .expect("notification cache state poisoned");
        if !dest.is_file() {
            atomic_write(&self.tmp_seq, &dest, &png_bytes)?;
        }
        let owners = state.refs.entry(hash.clone()).or_default();
        owners.insert(owner.to_owned());
        let ref_count = owners.len();
        Ok(NotificationEntry {
            source: source.to_path_buf(),
            hash,
            cache_path: dest,
            ref_count,
            shared: ref_count > 1,
        })
    }

    /// 释放通知图标引用；仅当最后一个引用者释放后安全删除磁盘文件。
    pub fn release_notification_icon(
        &self,
        owner: &str,
        target: Option<&str>,
    ) -> Result<NotificationRelease, String> {
        let mut state = self
            .notifications
            .lock()
            .expect("notification cache state poisoned");
        let mut hashes: Vec<String> = match target {
            Some(raw) => vec![normalize_notification_target(raw)],
            None => state
                .refs
                .iter()
                .filter(|(_, owners)| owners.contains(owner))
                .map(|(hash, _)| hash.clone())
                .collect(),
        };
        hashes.sort();
        hashes.dedup();

        let mut released = 0usize;
        let mut removed = 0usize;
        let mut removed_paths = Vec::new();
        let mut last_ref_count = 0usize;
        for hash in hashes {
            let Some(owners) = state.refs.get_mut(&hash) else {
                continue;
            };
            if !owners.remove(owner) {
                last_ref_count = owners.len();
                continue;
            }
            released += 1;
            let remaining = owners.len();
            last_ref_count = remaining;
            if remaining == 0 {
                let path = self.notifications_dir().join(format!("{hash}.png"));
                match fs::remove_file(&path) {
                    Ok(()) => {
                        removed += 1;
                        removed_paths.push(path);
                        state.refs.remove(&hash);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        removed += 1;
                        removed_paths.push(path);
                        state.refs.remove(&hash);
                    }
                    Err(err) => {
                        // 删除失败恢复引用，避免丢失可重试的现场。
                        if let Some(owners) = state.refs.get_mut(&hash) {
                            owners.insert(owner.to_owned());
                        }
                        return Err(format!(
                            "cannot remove notification icon cache {}: {err}",
                            path.display()
                        ));
                    }
                }
            }
        }
        Ok(NotificationRelease {
            released,
            removed,
            ref_count: last_ref_count,
            removed_paths,
        })
    }

    /// 释放该缓存文件上的全部 owner 并删除磁盘文件（供 QML 在确认无行引用后调用）。
    pub fn release_notification_icon_all(&self, target: &str) -> Result<NotificationRelease, String> {
        let hash = normalize_notification_target(target);
        let mut state = self
            .notifications
            .lock()
            .expect("notification cache state poisoned");
        let released = state.refs.remove(&hash).map(|owners| owners.len()).unwrap_or(0);
        let path = self.notifications_dir().join(format!("{hash}.png"));
        let mut removed_paths = Vec::new();
        let mut removed = 0usize;
        match fs::remove_file(&path) {
            Ok(()) => {
                removed = 1;
                removed_paths.push(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("cannot remove notification icon cache {}: {err}", path.display()));
            }
        }
        Ok(NotificationRelease {
            released,
            removed,
            ref_count: 0,
            removed_paths,
        })
    }

    /// 清理非通知缓存（壁纸缩略图/大图/预模糊）；通知图标由引用计数管理。
    pub fn prune_cache(
        &self,
        max_age_days: Option<f64>,
        max_bytes: Option<u64>,
    ) -> Result<PruneReport, String> {
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        if self.root.is_dir() {
            collect_cache_files(&self.root, &mut files)?;
        }

        let mut removed = 0usize;
        let mut freed_bytes = 0u64;
        if let Some(days) = max_age_days {
            if days.is_finite() && days >= 0.0 {
                let age = Duration::from_secs_f64(days * 86_400.0);
                let cutoff = SystemTime::now()
                    .checked_sub(age)
                    .unwrap_or(UNIX_EPOCH);
                let mut kept = Vec::with_capacity(files.len());
                for (path, size, modified) in files {
                    if modified < cutoff {
                        if remove_cache_file(&path)? {
                            removed += 1;
                            freed_bytes += size;
                        }
                    } else {
                        kept.push((path, size, modified));
                    }
                }
                files = kept;
            }
        }

        let mut remaining_bytes: u64 = files.iter().map(|(_, size, _)| *size).sum();
        if let Some(limit) = max_bytes {
            files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
            for (path, size, _) in files {
                if remaining_bytes <= limit {
                    break;
                }
                if remove_cache_file(&path)? {
                    removed += 1;
                    freed_bytes += size;
                    remaining_bytes = remaining_bytes.saturating_sub(size);
                }
            }
        }
        Ok(PruneReport {
            removed,
            freed_bytes,
            remaining_bytes,
        })
    }

    /// 按范围清理缓存文件（`large` / `thumbs` / `blur` / `all`，不含通知缓存）。
    pub fn clear_cache(&self, scope: &str) -> Result<PruneReport, String> {
        let roots: Vec<PathBuf> = match scope {
            "large" => vec![self.large_dir()],
            "thumbs" | "thumbnails" => vec![self.thumbs_dir()],
            "blur" | "blurred" => vec![self.blur_dir()],
            "all" | "" => vec![
                self.thumbs_dir(),
                self.large_dir(),
                self.blur_dir(),
                self.root.join("contributors"),
            ],
            other => return Err(format!("unknown cache scope '{other}'")),
        };
        let mut removed = 0usize;
        let mut freed_bytes = 0u64;
        for dir in roots {
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_cache_files(&dir, &mut files)?;
            for (path, size, _) in files {
                if remove_cache_file(&path)? {
                    removed += 1;
                    freed_bytes += size;
                }
            }
        }
        Ok(PruneReport {
            removed,
            freed_bytes,
            remaining_bytes: 0,
        })
    }

    /// 清理通知缓存中的过期孤儿 PNG；`protect` 中的路径即使过期也保留，
    /// 同时返回 `protect` 中已不存在的路径列表供 QML 修复历史行。
    pub fn prune_notifications(
        &self,
        max_age_days: Option<f64>,
        protect: &[String],
    ) -> Result<Value, String> {
        let mut protected = BTreeSet::new();
        let mut missing = Vec::new();
        for raw in protect {
            let clean = raw.strip_prefix("file://").unwrap_or(raw);
            let path = Path::new(clean);
            if path.is_file() {
                protected.insert(normalize_notification_target(clean));
            } else {
                missing.push(Value::Text(raw.clone()));
            }
        }
        let cutoff = match max_age_days {
            Some(days) if days.is_finite() && days >= 0.0 => {
                let age = Duration::from_secs_f64(days * 86_400.0);
                SystemTime::now().checked_sub(age).unwrap_or(UNIX_EPOCH)
            }
            _ => UNIX_EPOCH,
        };
        let state = self
            .notifications
            .lock()
            .expect("notification cache state poisoned");
        let mut removed_paths = Vec::new();
        let mut removed = 0usize;
        let dir = self.notifications_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.contains(".tmp.") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                let stem = Path::new(name.as_ref())
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or_default()
                    .to_owned();
                if protected.contains(&stem) {
                    continue;
                }
                if state
                    .refs
                    .get(&stem)
                    .map(|owners| !owners.is_empty())
                    .unwrap_or(false)
                {
                    continue;
                }
                let modified = meta.modified().unwrap_or(UNIX_EPOCH);
                if modified < cutoff {
                    let path = entry.path();
                    match fs::remove_file(&path) {
                        Ok(()) => {
                            removed += 1;
                            removed_paths
                                .push(Value::Text(path.to_string_lossy().into_owned()));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => {
                            return Err(format!(
                                "cannot remove notification cache {}: {err}",
                                path.display()
                            ));
                        }
                    }
                }
            }
        }
        Ok(Value::object([
            ("removed", Value::Unsigned(removed as u64)),
            ("removedPaths", Value::Array(removed_paths)),
            ("missing", Value::Array(missing)),
        ]))
    }
}

fn collect_cache_files(
    dir: &Path,
    out: &mut Vec<(PathBuf, u64, SystemTime)>,
) -> Result<(), String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("cannot read cache dir {}: {err}", dir.display())),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        let Ok(file_type) = entry.file_type() else { continue };
        if file_type.is_dir() {
            if name_text == "notifications" {
                continue;
            }
            collect_cache_files(&entry.path(), out)?;
        } else if file_type.is_file() {
            if name_text.contains(".tmp.") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            out.push((entry.path(), meta.len(), modified));
        }
    }
    Ok(())
}

fn warm_one(
    root: &Path,
    tmp_seq: &AtomicU64,
    source: &Path,
    width: u32,
    height: u32,
    fit: Fit,
) -> Result<CacheEntry, String> {
    let stamp = source_stamp(source)?;
    let key = thumbnail_key(&stamp, width, height, fit);
    let dest = root.join("wallpapers").join("thumbnails").join(format!("{key}.png"));
    if dest.is_file() {
        return Ok(CacheEntry {
            source: source.to_path_buf(),
            cache_path: dest,
            width,
            height,
            hit: true,
        });
    }
    generate_thumbnail(tmp_seq, source, &dest, width, height, fit)
}

fn generate_thumbnail(
    tmp_seq: &AtomicU64,
    source: &Path,
    dest: &Path,
    width: u32,
    height: u32,
    fit: Fit,
) -> Result<CacheEntry, String> {
    if dest.is_file() {
        return Ok(CacheEntry {
            source: source.to_path_buf(),
            cache_path: dest.to_path_buf(),
            width,
            height,
            hit: true,
        });
    }
    let img = decode_image(source)?;
    let resized = match fit {
        Fit::Cover => cover_crop(&img, width, height),
        Fit::Contain => img.resize(width, height, FilterType::Triangle),
    };
    let bytes = encode_png(&resized)?;
    atomic_write(tmp_seq, dest, &bytes)?;
    Ok(CacheEntry {
        source: source.to_path_buf(),
        cache_path: dest.to_path_buf(),
        width,
        height,
        hit: false,
    })
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("thumbnail width and height must be positive".to_owned());
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(format!(
            "thumbnail dimensions {width}x{height} exceed maximum {MAX_DIMENSION}"
        ));
    }
    Ok(())
}

fn normalize_sigma(width: u32, height: u32, sigma: Option<f32>) -> Result<f32, String> {
    let sigma = match sigma {
        Some(value) => value,
        None => 0.03 * (width.min(height) as f32),
    };
    if !sigma.is_finite() || sigma < 0.0 {
        return Err(format!("invalid blur sigma: {sigma}"));
    }
    Ok(sigma)
}

struct SourceStamp {
    canonical: String,
    size: u64,
    mtime_nanos: u128,
}

fn source_stamp(path: &Path) -> Result<SourceStamp, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("cannot stat image {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("not a file: {}", path.display()));
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    Ok(SourceStamp {
        canonical: canonical.to_string_lossy().into_owned(),
        size: meta.len(),
        mtime_nanos,
    })
}

fn thumbnail_key(stamp: &SourceStamp, width: u32, height: u32, fit: Fit) -> String {
    let material = format!(
        "thumb\0{}\0{}\0{}\0{width}x{height}\0{fit:?}",
        stamp.canonical, stamp.size, stamp.mtime_nanos
    );
    sha256_hex(material.as_bytes())
}

fn blur_key(stamp: &SourceStamp, width: u32, height: u32, sigma: f32) -> String {
    let material = format!(
        "blur\0{}\0{}\0{}\0{width}x{height}\0{sigma:.4}",
        stamp.canonical, stamp.size, stamp.mtime_nanos
    );
    sha256_hex(material.as_bytes())
}

fn decode_image(path: &Path) -> Result<DynamicImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("cannot open image {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("cannot detect image format {}: {e}", path.display()))?;
    reader
        .decode()
        .map_err(|e| format!("cannot decode image {}: {e}", path.display()))
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    img.write_to(&mut Cursor::new(&mut buffer), ImageFormat::Png)
        .map_err(|e| format!("encode png: {e}"))?;
    Ok(buffer)
}

fn has_png_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
}

fn normalize_notification_target(raw: &str) -> String {
    let normalized = raw.strip_prefix("file://").unwrap_or(raw);
    let name = Path::new(normalized)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(normalized);
    name.strip_suffix(".png").unwrap_or(name).to_owned()
}

fn remove_cache_file(path: &Path) -> Result<bool, String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("cannot remove {}: {err}", path.display())),
    }
}

fn atomic_write(
    tmp_seq: &AtomicU64,
    final_path: &Path,
    bytes: &[u8],
) -> Result<(), String> {
    let dir = final_path
        .parent()
        .ok_or_else(|| format!("cache path has no parent: {}", final_path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("create cache dir {}: {e}", dir.display()))?;
    let final_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.png");
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = tmp_seq.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{final_name}.tmp.{pid}.{seq}"));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("create temp file {}: {err}", tmp.display())),
        };
        let write_result = file
            .write_all(bytes)
            .and_then(|_| file.flush());
        drop(file);
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(format!("write temp file {}: {err}", tmp.display()));
        }
        if let Err(err) = fs::rename(&tmp, final_path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "rename {} -> {}: {err}",
                tmp.display(),
                final_path.display()
            ));
        }
        return Ok(());
    }
    Err(format!(
        "could not allocate atomic temp file for {}",
        final_path.display()
    ))
}

/// nosd-blur 的 cover-resize 几何：缩放因子 + 居中裁剪矩形。
fn cover_geometry(sw: u32, sh: u32, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let scale = f64::max(w as f64 / sw as f64, h as f64 / sh as f64);
    let nw = ((sw as f64) * scale).round().max(w as f64) as u32;
    let nh = ((sh as f64) * scale).round().max(h as f64) as u32;
    (nw, nh, (nw - w) / 2, (nh - h) / 2)
}

fn cover_crop(img: &DynamicImage, w: u32, h: u32) -> DynamicImage {
    let (sw, sh) = img.dimensions();
    let (nw, nh, _, _) = cover_geometry(sw, sh, w, h);
    let resized = img.resize(nw, nh, FilterType::Triangle);
    let x = (resized.width().saturating_sub(w)) / 2;
    let y = (resized.height().saturating_sub(h)) / 2;
    resized.crop_imm(x, y, w, h)
}

/// 与 nosd-blur 逐字一致的预模糊管线（含 sigma >= 8 时的 1/4 分辨率优化）。
fn blur_image(img: &DynamicImage, w: u32, h: u32, sigma: f32) -> DynamicImage {
    let mut work = cover_crop(img, w, h);
    let (eff_img, eff_sigma) = if sigma >= 8.0 {
        let dw = (w / 4).max(1);
        let dh = (h / 4).max(1);
        (work.resize(dw, dh, FilterType::Triangle), sigma / 4.0)
    } else {
        (work.clone(), sigma)
    };
    if eff_sigma > 0.0 {
        work = gaussian_blur(&eff_img.to_rgba8(), eff_sigma);
    } else {
        work = eff_img;
    }
    if work.width() != w || work.height() != h {
        work = work.resize_exact(w, h, FilterType::Triangle);
    }
    work
}

fn boxes_for_gauss(sigma: f32, n: usize) -> Vec<u32> {
    let s2 = sigma * sigma;
    let n_f = n as f32;
    let w_ideal = ((12.0 * s2 / n_f) + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * s2 - n_f * (wl * wl) as f32 - 4.0 * n_f * wl as f32 - 3.0 * n_f)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().max(0.0) as usize;
    (0..n)
        .map(|i| if i < m { wl as u32 } else { wu as u32 })
        .collect()
}

fn gaussian_blur(img: &image::RgbaImage, sigma: f32) -> DynamicImage {
    let mut work = img.clone();
    for &r in &boxes_for_gauss(sigma, 3) {
        if r <= 1 {
            continue;
        }
        let radius = (r / 2) as i32;
        work = box_blur_pass(&work, radius);
    }
    DynamicImage::ImageRgba8(work)
}

fn box_blur_pass(src: &image::RgbaImage, radius: i32) -> image::RgbaImage {
    let w = src.width() as i32;
    let h = src.height() as i32;
    let mut tmp = image::RgbaImage::new(src.width(), src.height());
    let mut dst = image::RgbaImage::new(src.width(), src.height());
    let div = (radius * 2 + 1) as f32;

    for y in 0..h {
        let mut acc = [0f32; 4];
        for i in -radius..=radius {
            let xi = i.clamp(0, w - 1);
            let p = src.get_pixel(xi as u32, y as u32);
            for c in 0..4 {
                acc[c] += p[c] as f32;
            }
        }
        for x in 0..w {
            let px = tmp.get_pixel_mut(x as u32, y as u32);
            for c in 0..4 {
                px[c] = (acc[c] / div).round().clamp(0.0, 255.0) as u8;
            }
            let xa = (x + radius + 1).clamp(0, w - 1);
            let xr = (x - radius).clamp(0, w - 1);
            let pa = src.get_pixel(xa as u32, y as u32);
            let pr = src.get_pixel(xr as u32, y as u32);
            for c in 0..4 {
                acc[c] += pa[c] as f32 - pr[c] as f32;
            }
        }
    }

    for x in 0..w {
        let mut acc = [0f32; 4];
        for i in -radius..=radius {
            let yi = i.clamp(0, h - 1);
            let p = tmp.get_pixel(x as u32, yi as u32);
            for c in 0..4 {
                acc[c] += p[c] as f32;
            }
        }
        for y in 0..h {
            let px = dst.get_pixel_mut(x as u32, y as u32);
            for c in 0..4 {
                px[c] = (acc[c] / div).round().clamp(0.0, 255.0) as u8;
            }
            let ya = (y + radius + 1).clamp(0, h - 1);
            let yr = (y - radius).clamp(0, h - 1);
            let pa = tmp.get_pixel(x as u32, ya as u32);
            let pr = tmp.get_pixel(x as u32, yr as u32);
            for c in 0..4 {
                acc[c] += pa[c] as f32 - pr[c] as f32;
            }
        }
    }
    dst
}

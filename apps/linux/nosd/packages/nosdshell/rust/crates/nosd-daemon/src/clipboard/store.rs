//! 剪贴板纯数据存储与分类引擎。
//!
//! 本模块不依赖 Wayland：分类、过滤、去重、LRU 淘汰、图片缓存与索引持久化都在
//! 这里完成，便于单测直接驱动。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nosd_protocol::{ListOp, Value};
use serde_json::{json, Value as JsonValue};

/// 单条剪贴板内容的字节上限（16 MiB）。
pub const MAX_ITEM_BYTES: usize = 16 * 1024 * 1024;
/// 缩略图最大边长。
pub const THUMBNAIL_MAX: u32 = 256;
/// 图片像素数上限，防止解压炸弹。
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// 预览文本最大字符数。
const PREVIEW_MAX_CHARS: usize = 160;
/// 索引文件名。
pub const INDEX_FILE: &str = "index.json";

/// 内容分类，与原 QML 剪贴板服务的类型检测对齐并扩展颜色语法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Text,
    Link,
    Color,
    Code,
    File,
    Image,
}

impl ContentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Link => "link",
            Self::Color => "color",
            Self::Code => "code",
            Self::File => "file",
            Self::Image => "image",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "text" => Some(Self::Text),
            "link" => Some(Self::Link),
            "color" => Some(Self::Color),
            "code" => Some(Self::Code),
            "file" => Some(Self::File),
            "image" => Some(Self::Image),
            _ => None,
        }
    }
}

/// 一条剪贴板历史记录。
#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardItem {
    pub id: u64,
    pub hash: String,
    pub kind: ContentKind,
    pub preview: String,
    pub text: String,
    pub mime: String,
    pub color: String,
    pub image_path: String,
    pub thumbnail_path: String,
    pub image_width: u32,
    pub image_height: u32,
    pub byte_len: u64,
    pub timestamp: u64,
    pub pinned: bool,
}

impl ClipboardItem {
    /// 转换成 `clipboard.items` 的行结构。
    pub fn to_row(&self) -> Value {
        Value::object([
            ("key", Value::from(self.id.to_string())),
            ("id", Value::from(self.id)),
            ("kind", Value::from(self.kind.as_str())),
            ("preview", Value::from(self.preview.clone())),
            ("text", Value::from(self.text.clone())),
            ("mime", Value::from(self.mime.clone())),
            ("color", Value::from(self.color.clone())),
            ("imagePath", Value::from(self.image_path.clone())),
            ("thumbnailPath", Value::from(self.thumbnail_path.clone())),
            ("imageWidth", Value::from(u64::from(self.image_width))),
            ("imageHeight", Value::from(u64::from(self.image_height))),
            ("byteLen", Value::from(self.byte_len)),
            ("timestamp", Value::from(self.timestamp)),
            ("pinned", Value::Bool(self.pinned)),
        ])
    }
}

/// 入库结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    /// 新条目已入库。
    Inserted(u64),
    /// 相同内容已存在，已置顶并刷新时间戳。
    Deduped(u64),
    /// 被过滤规则跳过。
    Skipped(SkipReason),
}

/// 过滤原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Empty,
    TooLarge,
    NullBytes,
    HtmlWrapper,
    InvalidImage,
}

/// 纯数据剪贴板存储。
pub struct ClipboardStore {
    cache_dir: PathBuf,
    max_items: usize,
    next_id: u64,
    last_timestamp: u64,
    items: Vec<ClipboardItem>,
    /// 已发布到 `clipboard.items` 的行快照，用于生成增量 delta。
    published: Vec<(String, Value)>,
}

impl ClipboardStore {
    /// 创建空存储，不读盘也不写盘（用于 Wayland 不可用时的降级路径）。
    pub fn new(cache_dir: PathBuf, max_items: usize) -> Self {
        Self {
            cache_dir,
            max_items,
            next_id: 1,
            last_timestamp: 0,
            items: Vec::new(),
            published: Vec::new(),
        }
    }

    /// 打开缓存目录并恢复索引；坏文件自动忽略并重建为空索引。
    pub fn open(cache_dir: PathBuf, max_items: usize) -> Self {
        let path = cache_dir.join(INDEX_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Self::new(cache_dir, max_items);
            }
            Err(_) => return Self::rebuild_empty(cache_dir, max_items),
        };
        let Some(parsed) = parse_index(&text) else {
            return Self::rebuild_empty(cache_dir, max_items);
        };
        let mut store = Self {
            cache_dir,
            max_items: parsed.max_items.unwrap_or(max_items).max(1),
            next_id: 1,
            last_timestamp: 0,
            items: parsed.items,
            published: Vec::new(),
        };
        for item in &store.items {
            store.next_id = store.next_id.max(item.id.saturating_add(1));
            store.last_timestamp = store.last_timestamp.max(item.timestamp);
        }
        store.next_id = store.next_id.max(parsed.next_id);
        let before = store.items.len();
        store.enforce_limit();
        if store.items.len() != before {
            let _ = store.persist();
        }
        store
    }

    fn rebuild_empty(cache_dir: PathBuf, max_items: usize) -> Self {
        let store = Self::new(cache_dir, max_items);
        let _ = store.persist();
        store
    }

    /// 丢弃内存中已加载但仍未发布的条目，不删除磁盘文件、不写盘。
    pub fn forget_loaded(&mut self) {
        self.items.clear();
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn max_items(&self) -> usize {
        self.max_items
    }

    pub fn items(&self) -> &[ClipboardItem] {
        &self.items
    }

    pub fn rows(&self) -> Vec<Value> {
        self.items.iter().map(ClipboardItem::to_row).collect()
    }

    pub fn get(&self, id: u64) -> Option<&ClipboardItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// 计算自上次调用以来 `clipboard.items` 的增量列表操作，并更新已发布快照。
    pub fn diff_items(&mut self) -> Vec<ListOp> {
        let new_rows: Vec<(String, Value)> = self
            .items
            .iter()
            .map(|item| (item.id.to_string(), item.to_row()))
            .collect();
        let mut ops = Vec::new();
        let mut current = self.published.clone();

        for (key, _) in &self.published {
            if !new_rows.iter().any(|(new_key, _)| new_key == key) {
                ops.push(ListOp::Remove { key: key.clone() });
                current.retain(|(k, _)| k != key);
            }
        }
        for (index, (key, row)) in new_rows.iter().enumerate() {
            match current.iter().position(|(k, _)| k == key) {
                Some(pos) => {
                    let changed = current[pos].1 != *row;
                    if pos != index || changed {
                        ops.push(ListOp::Upsert {
                            key: key.clone(),
                            index: Some(index as u64),
                            row: row.clone(),
                        });
                        let old = current.remove(pos);
                        let target = index.min(current.len());
                        current.insert(target, (old.0, row.clone()));
                    }
                }
                None => {
                    ops.push(ListOp::Upsert {
                        key: key.clone(),
                        index: Some(index as u64),
                        row: row.clone(),
                    });
                    let target = index.min(current.len());
                    current.insert(target, (key.clone(), row.clone()));
                }
            }
        }
        self.published = new_rows;
        ops
    }

    /// 以默认 UTF-8 文本 MIME 写入文本。
    pub fn push_text(&mut self, text: &str) -> Result<IngestOutcome, String> {
        self.push_text_with_mime(text, "text/plain;charset=utf-8")
    }

    /// 写入文本，`mime` 为来源 MIME（如 `text/uri-list`）。
    pub fn push_text_with_mime(
        &mut self,
        text: &str,
        mime: &str,
    ) -> Result<IngestOutcome, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(IngestOutcome::Skipped(SkipReason::Empty));
        }
        if text.len() > MAX_ITEM_BYTES {
            return Ok(IngestOutcome::Skipped(SkipReason::TooLarge));
        }
        if is_utf16_junk(text) {
            return Ok(IngestOutcome::Skipped(SkipReason::NullBytes));
        }
        if trimmed.to_ascii_lowercase().starts_with("<meta http-equiv=") {
            return Ok(IngestOutcome::Skipped(SkipReason::HtmlWrapper));
        }
        let hash = content_hash(text.as_bytes());
        let timestamp = self.next_timestamp();
        if let Some(id) = self.dedup(&hash, timestamp) {
            self.persist()?;
            return Ok(IngestOutcome::Deduped(id));
        }
        let kind = if is_uri_list_mime(mime) {
            ContentKind::File
        } else {
            classify_text(text)
        };
        let color = if kind == ContentKind::Color {
            normalize_color(trimmed).unwrap_or_default()
        } else {
            String::new()
        };
        let item = ClipboardItem {
            id: self.next_id,
            hash,
            kind,
            preview: make_text_preview(trimmed),
            text: text.to_owned(),
            mime: mime.to_owned(),
            color,
            image_path: String::new(),
            thumbnail_path: String::new(),
            image_width: 0,
            image_height: 0,
            byte_len: text.len() as u64,
            timestamp,
            pinned: false,
        };
        let id = item.id;
        self.next_id += 1;
        self.items.insert(0, item);
        self.enforce_limit();
        self.persist()?;
        Ok(IngestOutcome::Inserted(id))
    }

    /// 校验图片字节、写原图与 256px 缩略图并入库。
    pub fn push_image(&mut self, bytes: &[u8]) -> Result<IngestOutcome, String> {
        if bytes.is_empty() {
            return Ok(IngestOutcome::Skipped(SkipReason::Empty));
        }
        if bytes.len() > MAX_ITEM_BYTES {
            return Ok(IngestOutcome::Skipped(SkipReason::TooLarge));
        }
        let format = match image::guess_format(bytes) {
            Ok(format) => format,
            Err(_) => return Ok(IngestOutcome::Skipped(SkipReason::InvalidImage)),
        };
        let (ext, mime) = match format {
            image::ImageFormat::Png => ("png", "image/png"),
            image::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            image::ImageFormat::WebP => ("webp", "image/webp"),
            _ => return Ok(IngestOutcome::Skipped(SkipReason::InvalidImage)),
        };
        let dimensions = match image::ImageReader::new(io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|err| format!("image header read failed: {err}"))
            .and_then(|reader| {
                reader
                    .into_dimensions()
                    .map_err(|err| format!("image dimensions failed: {err}"))
            }) {
            Ok(dimensions) => dimensions,
            Err(_) => return Ok(IngestOutcome::Skipped(SkipReason::InvalidImage)),
        };
        if dimensions.0 == 0
            || dimensions.1 == 0
            || u64::from(dimensions.0) * u64::from(dimensions.1) > MAX_IMAGE_PIXELS
        {
            return Ok(IngestOutcome::Skipped(SkipReason::TooLarge));
        }
        let decoded = match image::load_from_memory_with_format(bytes, format) {
            Ok(decoded) => decoded,
            Err(_) => return Ok(IngestOutcome::Skipped(SkipReason::InvalidImage)),
        };
        let hash = content_hash(bytes);
        let timestamp = self.next_timestamp();
        if let Some(id) = self.dedup(&hash, timestamp) {
            self.persist()?;
            return Ok(IngestOutcome::Deduped(id));
        }
        fs::create_dir_all(&self.cache_dir)
            .map_err(|err| format!("failed to create cache dir: {err}"))?;
        let id = self.next_id;
        let image_path = self.cache_dir.join(format!("image-{id}.{ext}"));
        let thumbnail_path = self.cache_dir.join(format!("thumbnail-{id}.png"));
        let thumbnail = decoded.thumbnail(THUMBNAIL_MAX, THUMBNAIL_MAX);
        let mut thumbnail_bytes = Vec::new();
        thumbnail
            .write_to(
                &mut io::Cursor::new(&mut thumbnail_bytes),
                image::ImageFormat::Png,
            )
            .map_err(|err| format!("thumbnail encode failed: {err}"))?;
        atomic_write(&image_path, bytes).map_err(|err| format!("image write failed: {err}"))?;
        if let Err(err) = atomic_write(&thumbnail_path, &thumbnail_bytes) {
            let _ = fs::remove_file(&image_path);
            return Err(format!("thumbnail write failed: {err}"));
        }
        let item = ClipboardItem {
            id,
            hash,
            kind: ContentKind::Image,
            preview: format!("Image {}x{} {}", dimensions.0, dimensions.1, ext.to_ascii_uppercase()),
            text: String::new(),
            mime: mime.to_owned(),
            color: String::new(),
            image_path: image_path.to_string_lossy().into_owned(),
            thumbnail_path: thumbnail_path.to_string_lossy().into_owned(),
            image_width: dimensions.0,
            image_height: dimensions.1,
            byte_len: bytes.len() as u64,
            timestamp,
            pinned: false,
        };
        self.next_id += 1;
        self.items.insert(0, item);
        self.enforce_limit();
        self.persist()?;
        Ok(IngestOutcome::Inserted(id))
    }

    /// 把已有条目置顶（刷新时间戳）。返回是否找到该条目。
    pub fn touch(&mut self, id: u64) -> Result<bool, String> {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return Ok(false);
        };
        let timestamp = self.next_timestamp();
        let mut item = self.items.remove(pos);
        item.timestamp = timestamp;
        self.items.insert(0, item);
        self.persist()?;
        Ok(true)
    }

    /// 设置/取消置顶。置顶条目在 LRU 淘汰时受保护。
    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> Result<bool, String> {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return Ok(false);
        };
        item.pinned = pinned;
        self.persist()?;
        Ok(true)
    }

    /// 删除单个条目并清理其缓存文件。
    pub fn delete(&mut self, id: u64) -> Result<bool, String> {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return Ok(false);
        };
        let item = self.items.remove(pos);
        remove_cached_files(&self.cache_dir, &item);
        self.persist()?;
        Ok(true)
    }

    /// 清空历史；`keep_pinned` 为真时保留置顶条目。返回清除条数。
    pub fn clear(&mut self, keep_pinned: bool) -> Result<usize, String> {
        let mut kept = Vec::new();
        let mut removed = 0;
        for item in self.items.drain(..) {
            if keep_pinned && item.pinned {
                kept.push(item);
            } else {
                remove_cached_files(&self.cache_dir, &item);
                removed += 1;
            }
        }
        self.items = kept;
        self.persist()?;
        Ok(removed)
    }

    /// 更新容量上限并立即执行淘汰。
    pub fn set_max_items(&mut self, max_items: usize) -> Result<(), String> {
        self.max_items = max_items.max(1);
        self.enforce_limit();
        self.persist()
    }

    /// 大小写不敏感搜索；空查询返回全部。`limit == 0` 返回空。
    pub fn search_rows(&self, query: &str, limit: usize) -> Vec<Value> {
        let needle = query.trim().to_lowercase();
        self.items
            .iter()
            .filter(|item| {
                needle.is_empty()
                    || item.text.to_lowercase().contains(&needle)
                    || item.preview.to_lowercase().contains(&needle)
                    || item.mime.to_lowercase().contains(&needle)
                    || item.color.to_lowercase().contains(&needle)
                    || item.kind.as_str().contains(&needle)
            })
            .take(limit)
            .map(ClipboardItem::to_row)
            .collect()
    }

    fn next_timestamp(&mut self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let timestamp = now.max(self.last_timestamp.saturating_add(1));
        self.last_timestamp = timestamp;
        timestamp
    }

    fn dedup(&mut self, hash: &str, timestamp: u64) -> Option<u64> {
        let pos = self.items.iter().position(|item| item.hash == hash)?;
        let mut item = self.items.remove(pos);
        item.timestamp = timestamp;
        let id = item.id;
        self.items.insert(0, item);
        Some(id)
    }

    fn enforce_limit(&mut self) {
        while self.items.len() > self.max_items {
            let Some(pos) = self
                .items
                .iter()
                .rposition(|item| !item.pinned)
            else {
                break;
            };
            let removed = self.items.remove(pos);
            remove_cached_files(&self.cache_dir, &removed);
        }
    }

    fn persist(&self) -> Result<(), String> {
        fs::create_dir_all(&self.cache_dir)
            .map_err(|err| format!("failed to create cache dir: {err}"))?;
        let items: Vec<JsonValue> = self
            .items
            .iter()
            .map(|item| {
                json!({
                    "id": item.id,
                    "hash": item.hash,
                    "kind": item.kind.as_str(),
                    "preview": item.preview,
                    "text": item.text,
                    "mime": item.mime,
                    "color": item.color,
                    "imagePath": item.image_path,
                    "thumbnailPath": item.thumbnail_path,
                    "imageWidth": item.image_width,
                    "imageHeight": item.image_height,
                    "byteLen": item.byte_len,
                    "timestamp": item.timestamp,
                    "pinned": item.pinned,
                })
            })
            .collect();
        let doc = json!({
            "version": 1,
            "maxItems": self.max_items,
            "nextId": self.next_id,
            "items": items,
        });
        let bytes =
            serde_json::to_vec_pretty(&doc).map_err(|err| format!("index encode failed: {err}"))?;
        atomic_write(&self.cache_dir.join(INDEX_FILE), &bytes)
            .map_err(|err| format!("index write failed: {err}"))
    }
}

fn remove_cached_files(cache_dir: &Path, item: &ClipboardItem) {
    for path in [&item.image_path, &item.thumbnail_path] {
        if path.is_empty() {
            continue;
        }
        let path = Path::new(path);
        if !path.starts_with(cache_dir) {
            continue;
        }
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 原子写盘：写同目录临时文件、sync 后 rename。
fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp_name = format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let tmp_path = path.with_file_name(tmp_name);
    let result = (|| -> io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

struct ParsedIndex {
    items: Vec<ClipboardItem>,
    next_id: u64,
    max_items: Option<usize>,
}

fn parse_index(text: &str) -> Option<ParsedIndex> {
    let doc: JsonValue = serde_json::from_str(text).ok()?;
    let object = doc.as_object()?;
    if object.get("version").and_then(JsonValue::as_u64) != Some(1) {
        return None;
    }
    let items_value = object.get("items")?.as_array()?;
    let mut items = Vec::new();
    for raw in items_value {
        if let Some(item) = parse_item(raw) {
            items.push(item);
        }
    }
    let next_id = object
        .get("nextId")
        .and_then(JsonValue::as_u64)
        .unwrap_or(1);
    let max_items = object
        .get("maxItems")
        .and_then(JsonValue::as_u64)
        .map(|value| value as usize);
    Some(ParsedIndex {
        items,
        next_id,
        max_items,
    })
}

fn parse_item(raw: &JsonValue) -> Option<ClipboardItem> {
    let object = raw.as_object()?;
    let id = object.get("id")?.as_u64()?;
    let kind = ContentKind::parse(object.get("kind")?.as_str()?)?;
    let hash = object.get("hash")?.as_str()?.to_owned();
    let text = object
        .get("text")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_owned();
    let preview = object
        .get("preview")
        .and_then(JsonValue::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| make_text_preview(&text));
    Some(ClipboardItem {
        id,
        hash,
        kind,
        preview,
        text,
        mime: object
            .get("mime")
            .and_then(JsonValue::as_str)
            .unwrap_or("text/plain;charset=utf-8")
            .to_owned(),
        color: object
            .get("color")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned(),
        image_path: object
            .get("imagePath")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned(),
        thumbnail_path: object
            .get("thumbnailPath")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned(),
        image_width: object
            .get("imageWidth")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0) as u32,
        image_height: object
            .get("imageHeight")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0) as u32,
        byte_len: object
            .get("byteLen")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0),
        timestamp: object
            .get("timestamp")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0),
        pinned: object
            .get("pinned")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false),
    })
}

/// 128 位 FNV-1a 风格内容指纹（纯 Rust，双 64 位通道）。
pub fn content_hash(bytes: &[u8]) -> String {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut low: u64 = 0xcbf2_9ce4_8422_2325;
    let mut high: u64 = 0x8422_2325_cbf2_9ce4;
    for &byte in bytes {
        low ^= u64::from(byte);
        low = low.wrapping_mul(PRIME);
        high ^= u64::from(byte);
        high = high.wrapping_mul(PRIME).rotate_left(7);
    }
    format!("{low:016x}{high:016x}")
}

fn is_utf16_junk(text: &str) -> bool {
    let nulls = text.bytes().filter(|byte| *byte == 0).count();
    if nulls == 0 {
        return false;
    }
    let units = text.chars().count().max(1);
    nulls * 5 > units
}

fn is_uri_list_mime(mime: &str) -> bool {
    mime.split(';')
        .next()
        .map(str::trim)
        .is_some_and(|value| value.eq_ignore_ascii_case("text/uri-list"))
}

/// 把文本归一化为单行预览并截断。
pub fn make_text_preview(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut preview: String = collapsed.chars().take(PREVIEW_MAX_CHARS).collect();
    if collapsed.chars().count() > PREVIEW_MAX_CHARS {
        preview.push('…');
    }
    preview
}

/// 按原前端剪贴板逻辑的优先级分类文本。
pub fn classify_text(text: &str) -> ContentKind {
    let trimmed = text.trim();
    if normalize_color(trimmed).is_some() {
        return ContentKind::Color;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return ContentKind::Link;
    }
    if is_file_text(trimmed) {
        return ContentKind::File;
    }
    if is_code_text(trimmed) {
        return ContentKind::Code;
    }
    ContentKind::Text
}

fn is_file_text(trimmed: &str) -> bool {
    if trimmed.starts_with("//") || trimmed.contains('\n') {
        return false;
    }
    trimmed.starts_with('/')
        || trimmed.starts_with("~/")
        || trimmed.to_ascii_lowercase().starts_with("file://")
}

fn is_code_text(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains('{')
        && trimmed.contains('}')
        && (trimmed.contains(';') || trimmed.contains('='))
    {
        return true;
    }
    for needle in ["</", "/>", "=>", "===", "!==", "::", "->"] {
        if trimmed.contains(needle) {
            return true;
        }
    }
    for prefix in [
        "#include",
        "#define",
        "<html",
        "<body",
        "<!doctype",
        "//",
        "/*",
    ] {
        if lower.starts_with(prefix) {
            return true;
        }
    }
    for prefix in ["#[", "<?", "@"] {
        if trimmed.starts_with(prefix) {
            return true;
        }
    }
    for keyword in [
        "const",
        "let",
        "var",
        "function",
        "class",
        "struct",
        "interface",
        "type",
        "enum",
        "import",
        "export",
        "func",
        "fn",
        "pub",
        "def",
        "using",
        "namespace",
        "property",
        "public",
        "private",
        "protected",
    ] {
        if let Some(rest) = lower.strip_prefix(keyword) {
            match rest.chars().next() {
                None => return true,
                Some(ch) if !ch.is_ascii_alphanumeric() && ch != '_' => return true,
                _ => {}
            }
        }
    }
    lower.contains("require(") || lower.contains("module.exports")
}

/// 规范化颜色文本：`#rgb` / `#rrggbb` / `#rrggbbaa` / `rgb(...)` / `rgba(...)` / `hsl(...)`。
pub fn normalize_color(input: &str) -> Option<String> {
    let value = input.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let mut expanded = String::with_capacity(7);
                expanded.push('#');
                for ch in hex.chars() {
                    expanded.push(ch);
                    expanded.push(ch);
                }
                Some(expanded)
            }
            6 | 8 => Some(value),
            _ => None,
        };
    }
    if let Some(inner) = strip_function(&value, "rgb") {
        let parts = split_components(inner);
        if parts.len() != 3 {
            return None;
        }
        let red = parse_rgb_component(parts[0])?;
        let green = parse_rgb_component(parts[1])?;
        let blue = parse_rgb_component(parts[2])?;
        return Some(format!("#{red:02x}{green:02x}{blue:02x}"));
    }
    if let Some(inner) = strip_function(&value, "rgba") {
        let parts = split_components(inner);
        if parts.len() != 4 {
            return None;
        }
        let red = parse_rgb_component(parts[0])?;
        let green = parse_rgb_component(parts[1])?;
        let blue = parse_rgb_component(parts[2])?;
        let alpha = parse_alpha(parts[3])?;
        return Some(format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}"));
    }
    if let Some(inner) = strip_function(&value, "hsl") {
        let parts = split_components(inner);
        if parts.len() != 3 {
            return None;
        }
        let hue = parse_hue(parts[0])?;
        let saturation = parse_percent(parts[1])?;
        let lightness = parse_percent(parts[2])?;
        let (red, green, blue) = hsl_to_rgb(hue, saturation, lightness);
        return Some(format!("#{red:02x}{green:02x}{blue:02x}"));
    }
    None
}

fn strip_function<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    value.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

fn split_components(inner: &str) -> Vec<&str> {
    inner.split(',').map(str::trim).collect()
}

fn parse_rgb_component(part: &str) -> Option<u8> {
    if let Some(percent) = part.strip_suffix('%') {
        let value: f64 = percent.trim().parse().ok()?;
        if !(0.0..=100.0).contains(&value) {
            return None;
        }
        return Some((value * 255.0 / 100.0).round() as u8);
    }
    let value: f64 = part.parse().ok()?;
    if !(0.0..=255.0).contains(&value) {
        return None;
    }
    Some(value.round() as u8)
}

fn parse_alpha(part: &str) -> Option<u8> {
    if let Some(percent) = part.strip_suffix('%') {
        let value: f64 = percent.trim().parse().ok()?;
        if !(0.0..=100.0).contains(&value) {
            return None;
        }
        return Some((value * 255.0 / 100.0).round() as u8);
    }
    let value: f64 = part.parse().ok()?;
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    Some((value * 255.0).round() as u8)
}

fn parse_hue(part: &str) -> Option<f64> {
    let trimmed = part.trim();
    let numeric = trimmed.strip_suffix("deg").unwrap_or(trimmed).trim();
    numeric.parse::<f64>().ok()
}

fn parse_percent(part: &str) -> Option<f64> {
    let trimmed = part.trim();
    let numeric = trimmed.strip_suffix('%').unwrap_or(trimmed).trim();
    let value = numeric.parse::<f64>().ok()?;
    if !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(value)
}

fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> (u8, u8, u8) {
    let hue = ((hue % 360.0) + 360.0) % 360.0;
    let saturation = saturation / 100.0;
    let lightness = lightness / 100.0;
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = lightness - chroma / 2.0;
    let (red, green, blue) = match (hue / 60.0) as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let channel = |value: f64| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (channel(red), channel(green), channel(blue))
}

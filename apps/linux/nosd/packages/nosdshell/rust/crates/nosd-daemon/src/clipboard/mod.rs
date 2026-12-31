//! 原生 Wayland `data-control` 剪贴板历史模块。
//!
//! 通过独立 Wayland 事件线程监听选区变化，把内容写入 [`store::ClipboardStore`]
//! 并以增量 `list_delta` 发布到 `clipboard.items`；RPC 面提供复制、删除、置顶、
//! 搜索与配置能力，替代外部剪贴板工具子进程。

pub mod store;

mod wayland;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nosd_protocol::{Call, ListOp, Reply, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply};

use store::{ClipboardItem, ClipboardStore, ContentKind, IngestOutcome, SkipReason};

pub use wayland::pick_mime;
use wayland::{SelectionController, SourceProxy};

/// 状态 topic。
pub const STATE_TOPIC: &str = "clipboard.state";
/// 历史列表 topic。
pub const ITEMS_TOPIC: &str = "clipboard.items";
/// 同时进行的选区读取线程上限，防止恶意客户端耗尽线程。
const MAX_CONCURRENT_CAPTURES: usize = 8;
/// 自写选区标记的有效时间窗，防回环重复入库。
const SELF_WRITE_WINDOW: Duration = Duration::from_secs(3);

/// 启动选项。
#[derive(Clone, Debug)]
pub struct ClipboardOptions {
    /// 历史上限（默认 100，置顶条目不受淘汰影响）。
    pub max_items: usize,
    /// 缓存目录，默认 `$XDG_CACHE_HOME/nosdshell/clipboard/`。
    pub cache_dir: Option<PathBuf>,
    /// 是否自动捕获选区变化。默认关闭：用户没开剪贴板历史时 daemon 既不读取选区内容也不记录，
    /// 由 shell 按设置下发 `clipboard.configure` 打开。
    pub enabled: bool,
    /// 单次选区读取超时。
    pub read_timeout: Duration,
    /// 单条选区读取上限。
    pub max_capture_bytes: usize,
}

impl Default for ClipboardOptions {
    fn default() -> Self {
        Self {
            max_items: 100,
            cache_dir: None,
            enabled: false,
            read_timeout: Duration::from_secs(2),
            max_capture_bytes: store::MAX_ITEM_BYTES,
        }
    }
}

/// 默认缓存目录：`$XDG_CACHE_HOME/nosdshell/clipboard/`。
pub fn default_cache_dir() -> PathBuf {
    if let Some(cache_home) = env::var_os("XDG_CACHE_HOME") {
        if !cache_home.is_empty() {
            return PathBuf::from(cache_home)
                .join("nosdshell")
                .join("clipboard");
        }
    }
    if let Some(home) = env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".cache")
                .join("nosdshell")
                .join("clipboard");
        }
    }
    env::temp_dir().join("nosdshell").join("clipboard")
}

struct SelfWrite {
    hash: String,
    at: Instant,
}

pub(crate) struct Inner {
    hub: Arc<Hub>,
    store: Mutex<ClipboardStore>,
    enabled: Mutex<bool>,
    available: AtomicBool,
    protocol: Mutex<String>,
    last_error: Mutex<String>,
    controller: Mutex<Option<SelectionController>>,
    own_selection: Mutex<Vec<(String, Vec<u8>)>>,
    pub(crate) sources: Arc<Mutex<Vec<SourceProxy>>>,
    self_write: Mutex<Option<SelfWrite>>,
    state_rev: AtomicU64,
    items_rev: AtomicU64,
    mutation_lock: Mutex<()>,
    read_timeout: Duration,
    max_capture_bytes: usize,
    active_readers: AtomicUsize,
    stop_requested: AtomicBool,
}

impl Inner {
    fn publish_initial(&self) {
        self.hub
            .publish_snapshot(STATE_TOPIC, 1, self.state_fields());
        let _ = self.hub.publish_list_delta(
            ITEMS_TOPIC,
            1,
            vec![ListOp::Reset { rows: Vec::new() }],
        );
    }

    fn next_state_rev(&self) -> u64 {
        self.state_rev.fetch_add(1, Ordering::SeqCst).saturating_add(1)
    }

    fn next_items_rev(&self) -> u64 {
        self.items_rev.fetch_add(1, Ordering::SeqCst).saturating_add(1)
    }

    fn is_available(&self) -> bool {
        self.available.load(Ordering::SeqCst)
    }

    fn state_fields(&self) -> Value {
        let available = self.is_available();
        let (count, max_items) = {
            let store = self.store.lock().expect("clipboard store lock poisoned");
            let count = if available { store.len() as u64 } else { 0 };
            (count, store.max_items() as u64)
        };
        let enabled = *self.enabled.lock().expect("clipboard enabled lock poisoned");
        let protocol = self
            .protocol
            .lock()
            .expect("clipboard protocol lock poisoned")
            .clone();
        let last_error = self
            .last_error
            .lock()
            .expect("clipboard last error lock poisoned")
            .clone();
        Value::object([
            ("available", Value::Bool(available)),
            ("active", Value::Bool(available && enabled)),
            ("count", Value::from(count)),
            ("maxItems", Value::from(max_items)),
            ("protocol", Value::from(protocol)),
            ("lastError", Value::from(last_error)),
        ])
    }

    fn publish_state_patch(&self) {
        let fields = self.state_fields();
        let rev = self.next_state_rev();
        let _ = self.hub.publish_patch(STATE_TOPIC, rev, fields);
    }

    fn mutate<T>(
        &self,
        f: impl FnOnce(&mut ClipboardStore) -> Result<T, String>,
    ) -> Result<T, String> {
        let _guard = self
            .mutation_lock
            .lock()
            .expect("clipboard mutation lock poisoned");
        let (result, ops) = {
            let mut store = self.store.lock().expect("clipboard store lock poisoned");
            let result = f(&mut store);
            let ops = store.diff_items();
            (result, ops)
        };
        if !ops.is_empty() {
            let rev = self.next_items_rev();
            let _ = self.hub.publish_list_delta(ITEMS_TOPIC, rev, ops);
        }
        self.publish_state_patch();
        result
    }

    fn configure(&self, max_items: Option<usize>, enabled: Option<bool>) -> Result<(), String> {
        let _guard = self
            .mutation_lock
            .lock()
            .expect("clipboard mutation lock poisoned");
        if let Some(enabled) = enabled {
            *self.enabled.lock().expect("clipboard enabled lock poisoned") = enabled;
        }
        let (result, ops) = {
            let mut store = self.store.lock().expect("clipboard store lock poisoned");
            let result = match max_items {
                Some(limit) => store.set_max_items(limit),
                None => Ok(()),
            };
            let ops = store.diff_items();
            (result, ops)
        };
        if !ops.is_empty() {
            let rev = self.next_items_rev();
            let _ = self.hub.publish_list_delta(ITEMS_TOPIC, rev, ops);
        }
        self.publish_state_patch();
        result
    }

    fn set_last_error(&self, message: String) {
        *self
            .last_error
            .lock()
            .expect("clipboard last error lock poisoned") = message;
        self.publish_state_patch();
    }

    fn set_selection(
        &self,
        offers: Vec<(String, Vec<u8>)>,
        primary_hash: String,
    ) -> Result<(), String> {
        let controller = {
            let slot = self
                .controller
                .lock()
                .expect("clipboard controller lock poisoned");
            slot.clone()
                .ok_or_else(|| "clipboard is not available".to_owned())?
        };
        let mimes: Vec<String> = offers.iter().map(|(mime, _)| mime.clone()).collect();
        *self
            .own_selection
            .lock()
            .expect("clipboard own selection lock poisoned") = offers;
        *self
            .self_write
            .lock()
            .expect("clipboard self write lock poisoned") = Some(SelfWrite {
            hash: primary_hash,
            at: Instant::now(),
        });
        controller.set_selection(&mimes)
    }

    fn set_text_selection(&self, text: &str, kind: ContentKind) -> Result<(), String> {
        let bytes = text.as_bytes().to_vec();
        let mut offers = vec![
            ("text/plain;charset=utf-8".to_owned(), bytes.clone()),
            ("text/plain".to_owned(), bytes.clone()),
            ("UTF8_STRING".to_owned(), bytes.clone()),
        ];
        if kind == ContentKind::File {
            offers.push(("text/uri-list".to_owned(), bytes));
        }
        let hash = store::content_hash(text.as_bytes());
        self.set_selection(offers, hash)
    }

    pub(crate) fn own_selection_bytes(&self, requested: &str) -> Option<Vec<u8>> {
        let offers = self
            .own_selection
            .lock()
            .expect("clipboard own selection lock poisoned");
        if offers.is_empty() {
            return None;
        }
        let (requested_base, requested_compact) = wayland::normalize_mime_parts(requested);
        if let Some((_, data)) = offers
            .iter()
            .find(|(mime, _)| wayland::normalize_mime_parts(mime).1 == requested_compact)
        {
            return Some(data.clone());
        }
        if let Some((_, data)) = offers
            .iter()
            .find(|(mime, _)| wayland::normalize_mime_parts(mime).0 == requested_base)
        {
            return Some(data.clone());
        }
        if requested_base.starts_with("text/") {
            if let Some((_, data)) = offers
                .iter()
                .find(|(mime, _)| wayland::normalize_mime_parts(mime).0.starts_with("text/"))
            {
                return Some(data.clone());
            }
        }
        None
    }

    pub(crate) fn forget_source(&self, protocol_id: u32) {
        let mut sources = self
            .sources
            .lock()
            .expect("clipboard sources lock poisoned");
        sources.retain(|source| source.protocol_id() != protocol_id);
    }

    pub(crate) fn read_timeout(&self) -> Duration {
        self.read_timeout
    }

    pub(crate) fn max_capture_bytes(&self) -> usize {
        self.max_capture_bytes
    }

    pub(crate) fn try_begin_capture(&self) -> bool {
        let current = self.active_readers.fetch_add(1, Ordering::SeqCst);
        if current >= MAX_CONCURRENT_CAPTURES {
            self.active_readers.fetch_sub(1, Ordering::SeqCst);
            false
        } else {
            true
        }
    }

    pub(crate) fn end_capture(&self) {
        self.active_readers.fetch_sub(1, Ordering::SeqCst);
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.stop_requested.load(Ordering::SeqCst)
    }

    pub(crate) fn capture_enabled(&self) -> bool {
        *self.enabled.lock().expect("clipboard enabled lock poisoned")
    }

    pub(crate) fn ingest_selection(&self, mime: &str, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        // 在途读取可能跨越开关切换：入库前再查一次，关闭后一律不写历史。
        if !self.capture_enabled() {
            return;
        }
        let hash = store::content_hash(&bytes);
        {
            let mut marker = self
                .self_write
                .lock()
                .expect("clipboard self write lock poisoned");
            if let Some(pending) = marker.as_ref() {
                if pending.hash == hash && pending.at.elapsed() <= SELF_WRITE_WINDOW {
                    *marker = None;
                    return;
                }
            }
        }
        let (base, _) = wayland::normalize_mime_parts(mime);
        let result = if base.starts_with("image/") {
            self.mutate(|store| store.push_image(&bytes))
        } else {
            let Ok(text) = String::from_utf8(bytes) else {
                return;
            };
            let canonical = if base == "text/uri-list" {
                "text/uri-list"
            } else {
                "text/plain;charset=utf-8"
            };
            self.mutate(|store| store.push_text_with_mime(&text, canonical))
        };
        if let Err(err) = result {
            self.set_last_error(format!("clipboard ingest failed: {err}"));
        }
    }

    pub(crate) fn on_wayland_ready(&self, protocol: &str, controller: SelectionController) {
        let _guard = self
            .mutation_lock
            .lock()
            .expect("clipboard mutation lock poisoned");
        *self
            .controller
            .lock()
            .expect("clipboard controller lock poisoned") = Some(controller);
        self.available.store(true, Ordering::SeqCst);
        *self
            .protocol
            .lock()
            .expect("clipboard protocol lock poisoned") = protocol.to_owned();
        self.last_error
            .lock()
            .expect("clipboard last error lock poisoned")
            .clear();
        let ops = {
            let mut store = self.store.lock().expect("clipboard store lock poisoned");
            store.diff_items()
        };
        if !ops.is_empty() {
            let rev = self.next_items_rev();
            let _ = self.hub.publish_list_delta(ITEMS_TOPIC, rev, ops);
        }
        self.publish_state_patch();
        log_info(&format!("data-control ready (protocol={protocol})"));
    }

    pub(crate) fn on_wayland_unavailable(&self, reason: Option<String>) {
        let _guard = self
            .mutation_lock
            .lock()
            .expect("clipboard mutation lock poisoned");
        *self
            .controller
            .lock()
            .expect("clipboard controller lock poisoned") = None;
        self.available.store(false, Ordering::SeqCst);
        *self
            .protocol
            .lock()
            .expect("clipboard protocol lock poisoned") = "none".to_owned();
        match &reason {
            Some(message) => {
                *self
                    .last_error
                    .lock()
                    .expect("clipboard last error lock poisoned") = message.clone();
            }
            None => {
                self.last_error
                    .lock()
                    .expect("clipboard last error lock poisoned")
                    .clear();
            }
        }
        let ops = {
            let mut store = self.store.lock().expect("clipboard store lock poisoned");
            store.forget_loaded();
            store.diff_items()
        };
        if !ops.is_empty() {
            let rev = self.next_items_rev();
            let _ = self.hub.publish_list_delta(ITEMS_TOPIC, rev, ops);
        }
        self.publish_state_patch();
        if let Some(message) = reason {
            log_info(&format!("unavailable: {message}"));
        }
    }

    fn dispatch(&self, call: &Call) -> Reply {
        match call.method.as_str() {
            "clipboard.copy_text" => self.rpc_copy_text(call),
            "clipboard.copy_item" => self.rpc_copy_item(call),
            "clipboard.get_item" => self.rpc_get_item(call),
            "clipboard.delete" => self.rpc_delete(call),
            "clipboard.clear" | "clipboard.wipe" => self.rpc_clear(call),
            "clipboard.pin" => self.rpc_pin(call),
            "clipboard.search" => self.rpc_search(call),
            "clipboard.configure" => self.rpc_configure(call),
            other => error_reply(call, format!("unknown method: {other}")),
        }
    }

    fn rpc_copy_text(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let text = match arg_text(call, "text") {
            Ok(text) => text,
            Err(err) => return error_reply(call, err),
        };
        if !self.is_available() {
            return error_reply(call, "clipboard is not available");
        }
        // 先写选区：历史关闭时复制本身仍要生效，选区写失败也不会留下历史条目。
        let kind = store::classify_text(text);
        if let Err(err) = self.set_text_selection(text, kind) {
            return error_reply(call, err);
        }
        let record = match self.record_copy_text(text) {
            Ok(record) => record,
            Err(err) => return error_reply(call, err),
        };
        let (id, recorded) = match record {
            Some(id) => (id, true),
            None => (0, false),
        };
        ok_reply(
            call,
            Value::object([
                ("id", Value::from(id)),
                ("key", Value::from(id.to_string())),
                ("copied", Value::Bool(true)),
                ("recorded", Value::Bool(recorded)),
            ]),
        )
    }

    /// 显式复制的历史入库：历史关闭时不写 store，返回 `None`。
    fn record_copy_text(&self, text: &str) -> Result<Option<u64>, String> {
        if !self.capture_enabled() {
            return Ok(None);
        }
        let outcome = self.mutate(|store| {
            store.push_text_with_mime(text, "text/plain;charset=utf-8")
        })?;
        match outcome {
            IngestOutcome::Inserted(id) | IngestOutcome::Deduped(id) => Ok(Some(id)),
            IngestOutcome::Skipped(reason) => {
                Err(format!("text rejected: {}", skip_reason_str(reason)))
            }
        }
    }

    fn rpc_copy_item(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let id = match arg_id(call) {
            Ok(id) => id,
            Err(err) => return error_reply(call, err),
        };
        if !self.is_available() {
            return error_reply(call, "clipboard is not available");
        }
        let item: Option<ClipboardItem> = {
            let store = self.store.lock().expect("clipboard store lock poisoned");
            store.get(id).cloned()
        };
        let Some(item) = item else {
            return error_reply(call, format!("unknown item: {id}"));
        };
        let result = if item.kind == ContentKind::Image {
            let bytes = match fs::read(&item.image_path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    return error_reply(call, format!("failed to read image: {err}"));
                }
            };
            let mime = if item.mime.is_empty() {
                "image/png".to_owned()
            } else {
                item.mime.clone()
            };
            let hash = store::content_hash(&bytes);
            self.set_selection(vec![(mime, bytes)], hash)
        } else {
            self.set_text_selection(&item.text, item.kind)
        };
        if let Err(err) = result {
            return error_reply(call, err);
        }
        if let Err(err) = self.mutate(|store| match store.touch(id)? {
            true => Ok(()),
            false => Err(format!("unknown item: {id}")),
        }) {
            return error_reply(call, err);
        }
        ok_reply(
            call,
            Value::object([
                ("id", Value::from(id)),
                ("key", Value::from(id.to_string())),
                ("copied", Value::Bool(true)),
            ]),
        )
    }

    fn rpc_get_item(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let id = match arg_id(call) {
            Ok(id) => id,
            Err(err) => return error_reply(call, err),
        };
        let item = {
            let store = self.store.lock().expect("clipboard store lock poisoned");
            store.get(id).cloned()
        };
        match item {
            Some(item) => ok_reply(call, item.to_row()),
            None => error_reply(call, format!("unknown item: {id}")),
        }
    }

    fn rpc_delete(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let id = match arg_id(call) {
            Ok(id) => id,
            Err(err) => return error_reply(call, err),
        };
        match self.mutate(|store| store.delete(id)) {
            Ok(true) => ok_reply(call, Value::object([("deleted", Value::from(id))])),
            Ok(false) => error_reply(call, format!("unknown item: {id}")),
            Err(err) => error_reply(call, err),
        }
    }

    fn rpc_clear(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let keep_pinned = match call.args.get("keepPinned") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return error_reply(call, "argument keepPinned must be a boolean"),
        };
        match self.mutate(|store| store.clear(keep_pinned)) {
            Ok(removed) => ok_reply(
                call,
                Value::object([
                    ("cleared", Value::from(removed as u64)),
                    ("keepPinned", Value::Bool(keep_pinned)),
                ]),
            ),
            Err(err) => error_reply(call, err),
        }
    }

    fn rpc_pin(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let id = match arg_id(call) {
            Ok(id) => id,
            Err(err) => return error_reply(call, err),
        };
        let pinned = match arg_bool(call, "pinned") {
            Ok(pinned) => pinned,
            Err(err) => return error_reply(call, err),
        };
        match self.mutate(|store| store.set_pinned(id, pinned)) {
            Ok(true) => ok_reply(
                call,
                Value::object([("id", Value::from(id)), ("pinned", Value::Bool(pinned))]),
            ),
            Ok(false) => error_reply(call, format!("unknown item: {id}")),
            Err(err) => error_reply(call, err),
        }
    }

    fn rpc_search(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let query = match arg_text(call, "query") {
            Ok(query) => query,
            Err(err) => return error_reply(call, err),
        };
        let limit = match call.args.get("limit") {
            None => 50,
            Some(Value::Unsigned(value)) => *value as usize,
            Some(_) => return error_reply(call, "argument limit must be an unsigned integer"),
        };
        let rows = {
            let store = self.store.lock().expect("clipboard store lock poisoned");
            store.search_rows(query, limit)
        };
        let count = rows.len() as u64;
        ok_reply(
            call,
            Value::object([
                ("rows", Value::Array(rows)),
                ("count", Value::from(count)),
                ("query", Value::from(query)),
            ]),
        )
    }

    fn rpc_configure(&self, call: &Call) -> Reply {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let max_items = match call.args.get("maxItems") {
            None => None,
            Some(Value::Unsigned(value)) => {
                if *value == 0 {
                    return error_reply(call, "maxItems must be at least 1");
                }
                Some(*value as usize)
            }
            Some(_) => return error_reply(call, "argument maxItems must be an unsigned integer"),
        };
        let enabled = match call.args.get("enabled") {
            None => None,
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => return error_reply(call, "argument enabled must be a boolean"),
        };
        match self.configure(max_items, enabled) {
            Ok(()) => ok_reply(call, self.state_fields()),
            Err(err) => error_reply(call, err),
        }
    }
}

/// 剪贴板模块控制句柄（可克隆）。
#[derive(Clone)]
pub struct ClipboardHandle {
    inner: Arc<Inner>,
}

impl ClipboardHandle {
    /// 直接调用一个 `clipboard.*` RPC 方法（测试与内部复用）。
    pub fn call(&self, method: &str, args: Value) -> Reply {
        let call = Call {
            id: 0,
            method: method.to_owned(),
            args,
        };
        self.inner.dispatch(&call)
    }

    /// 当前 `clipboard.state` 字段。
    pub fn state(&self) -> Value {
        self.inner.state_fields()
    }

    /// 当前完整历史行（与 `clipboard.items` 一致）。
    pub fn items(&self) -> Vec<Value> {
        let store = self
            .inner
            .store
            .lock()
            .expect("clipboard store lock poisoned");
        store.rows()
    }

    pub fn available(&self) -> bool {
        self.inner.is_available()
    }

    pub fn protocol(&self) -> String {
        self.inner
            .protocol
            .lock()
            .expect("clipboard protocol lock poisoned")
            .clone()
    }

    pub fn cache_dir(&self) -> PathBuf {
        let store = self
            .inner
            .store
            .lock()
            .expect("clipboard store lock poisoned");
        store.cache_dir().to_path_buf()
    }

    /// 请求停止后台 Wayland 线程；线程会在下一次事件唤醒后退出。
    pub fn stop(&self) {
        self.inner.stop_requested.store(true, Ordering::SeqCst);
        let controller = self
            .inner
            .controller
            .lock()
            .expect("clipboard controller lock poisoned")
            .clone();
        if let Some(controller) = controller {
            let _ = controller.wake();
        }
    }
}

/// 用默认选项启动剪贴板模块。
pub fn spawn(hub: Arc<Hub>) -> ClipboardHandle {
    spawn_with_options(hub, ClipboardOptions::default())
}

/// `main.rs` 的挂载入口：以借用 `Hub` 的形式启动剪贴板模块。
pub fn start(hub: &Arc<Hub>, options: ClipboardOptions) -> ClipboardHandle {
    spawn_with_options(Arc::clone(hub), options)
}

/// 启动剪贴板模块：发布初始状态、注册 RPC，并在 `$WAYLAND_DISPLAY` 存在时
/// 启动后台 Wayland 线程。无显示环境优雅降级，不轮询、不报错。
pub fn spawn_with_options(hub: Arc<Hub>, options: ClipboardOptions) -> ClipboardHandle {
    let cache_dir = options
        .cache_dir
        .clone()
        .unwrap_or_else(default_cache_dir);
    let has_display = env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || env::var_os("WAYLAND_SOCKET").is_some_and(|value| !value.is_empty());
    let store = if has_display {
        ClipboardStore::open(cache_dir, options.max_items)
    } else {
        ClipboardStore::new(cache_dir, options.max_items)
    };
    let inner = Arc::new(Inner {
        hub: Arc::clone(&hub),
        store: Mutex::new(store),
        enabled: Mutex::new(options.enabled),
        available: AtomicBool::new(false),
        protocol: Mutex::new("none".to_owned()),
        last_error: Mutex::new(String::new()),
        controller: Mutex::new(None),
        own_selection: Mutex::new(Vec::new()),
        sources: Arc::new(Mutex::new(Vec::new())),
        self_write: Mutex::new(None),
        state_rev: AtomicU64::new(1),
        items_rev: AtomicU64::new(1),
        mutation_lock: Mutex::new(()),
        read_timeout: options.read_timeout,
        max_capture_bytes: options.max_capture_bytes.min(store::MAX_ITEM_BYTES),
        active_readers: AtomicUsize::new(0),
        stop_requested: AtomicBool::new(false),
    });
    register_rpc_handlers(&hub, &inner);
    inner.publish_initial();
    if has_display {
        let thread_inner = Arc::clone(&inner);
        let spawned = thread::Builder::new()
            .name("nosd-clipboard-wayland".to_owned())
            .spawn(move || wayland::run(thread_inner));
        if spawned.is_err() {
            inner.on_wayland_unavailable(Some(
                "failed to spawn clipboard Wayland thread".to_owned(),
            ));
        }
    } else {
        log_info("unavailable: WAYLAND_DISPLAY is not set");
    }
    ClipboardHandle { inner }
}

fn register_rpc_handlers(hub: &Hub, inner: &Arc<Inner>) {
    for method in [
        "clipboard.copy_text",
        "clipboard.copy_item",
        "clipboard.delete",
        "clipboard.get_item",
        "clipboard.clear",
        "clipboard.wipe",
        "clipboard.pin",
        "clipboard.search",
        "clipboard.configure",
    ] {
        let inner = Arc::clone(inner);
        hub.register_rpc(method, move |call, _ctx| inner.dispatch(call));
    }
}

pub(crate) fn log_info(message: &str) {
    eprintln!("nosd-daemon: clipboard info: {message}");
}

fn skip_reason_str(reason: SkipReason) -> &'static str {
    match reason {
        SkipReason::Empty => "empty",
        SkipReason::TooLarge => "too large",
        SkipReason::HtmlWrapper => "html wrapper",
        SkipReason::NullBytes => "null bytes",
        SkipReason::InvalidImage => "invalid image",
    }
}

fn check_args(call: &Call) -> Result<(), String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn arg_text<'a>(call: &'a Call, key: &str) -> Result<&'a str, String> {
    match call
        .args
        .get(key)
        .ok_or_else(|| format!("missing argument: {key}"))?
    {
        Value::Text(text) => Ok(text.as_str()),
        _ => Err(format!("argument {key} must be text")),
    }
}

fn arg_bool(call: &Call, key: &str) -> Result<bool, String> {
    match call
        .args
        .get(key)
        .ok_or_else(|| format!("missing argument: {key}"))?
    {
        Value::Bool(value) => Ok(*value),
        _ => Err(format!("argument {key} must be a boolean")),
    }
}

fn arg_id(call: &Call) -> Result<u64, String> {
    match call
        .args
        .get("id")
        .ok_or_else(|| "missing argument: id".to_owned())?
    {
        Value::Unsigned(value) => Ok(*value),
        Value::Text(text) => text
            .parse::<u64>()
            .map_err(|_| "argument id must be an unsigned integer".to_owned()),
        _ => Err("argument id must be an unsigned integer".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 直接拼一个可用的 Inner：不连 Wayland（不碰真实合成器），store 用临时目录。
    fn test_inner(options: &ClipboardOptions) -> (Arc<Inner>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ClipboardStore::new(dir.path().to_path_buf(), options.max_items);
        let inner = Arc::new(Inner {
            hub: Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()])),
            store: Mutex::new(store),
            enabled: Mutex::new(options.enabled),
            available: AtomicBool::new(true),
            protocol: Mutex::new("ext".to_owned()),
            last_error: Mutex::new(String::new()),
            controller: Mutex::new(None),
            own_selection: Mutex::new(Vec::new()),
            sources: Arc::new(Mutex::new(Vec::new())),
            self_write: Mutex::new(None),
            state_rev: AtomicU64::new(1),
            items_rev: AtomicU64::new(1),
            mutation_lock: Mutex::new(()),
            read_timeout: options.read_timeout,
            max_capture_bytes: options.max_capture_bytes,
            active_readers: AtomicUsize::new(0),
            stop_requested: AtomicBool::new(false),
        });
        (inner, dir)
    }

    fn item_count(inner: &Inner) -> usize {
        let store = inner.store.lock().expect("clipboard store lock");
        store.len()
    }

    fn configure(inner: &Inner, enabled: bool) {
        let call = Call {
            id: 1,
            method: "clipboard.configure".to_owned(),
            args: Value::object([("enabled", Value::Bool(enabled))]),
        };
        let reply = inner.dispatch(&call);
        assert!(reply.ok, "configure failed: {:?}", reply.error);
    }

    #[test]
    fn default_options_keep_capture_off() {
        let options = ClipboardOptions::default();
        assert!(!options.enabled, "clipboard capture must default to off");
        let (inner, _dir) = test_inner(&options);
        assert!(!inner.capture_enabled());
        assert_eq!(
            inner.state_fields().as_bool("active"),
            Some(false),
            "state must not claim capture is active while disabled"
        );
    }

    #[test]
    fn selection_capture_follows_configure_toggles() {
        let (inner, _dir) = test_inner(&ClipboardOptions::default());
        let mime = "text/plain;charset=utf-8";

        // 默认关闭：外部复制不落历史。
        inner.ingest_selection(mime, b"first".to_vec());
        assert_eq!(item_count(&inner), 0);

        // 打开后无需重启即可采集。
        configure(&inner, true);
        inner.ingest_selection(mime, b"second".to_vec());
        assert_eq!(item_count(&inner), 1);

        // 关闭后（含关闭前已发起、关闭后才读完的在途读取）不再写入。
        configure(&inner, false);
        inner.ingest_selection(mime, b"in-flight".to_vec());
        inner.ingest_selection(mime, b"third".to_vec());
        assert_eq!(item_count(&inner), 1);
    }

    #[test]
    fn explicit_copy_records_only_while_history_is_enabled() {
        let (inner, _dir) = test_inner(&ClipboardOptions::default());

        // 历史关闭：显式复制不记录。
        assert_eq!(inner.record_copy_text("copied while off").expect("record"), None);
        assert_eq!(item_count(&inner), 0);

        // 历史打开：显式复制入库并返回条目 id。
        configure(&inner, true);
        let id = inner
            .record_copy_text("copied while on")
            .expect("record")
            .expect("recorded id");
        assert!(id > 0);
        assert_eq!(item_count(&inner), 1);

        // 再次关闭后不新增。
        configure(&inner, false);
        assert_eq!(inner.record_copy_text("copied while off again").expect("record"), None);
        assert_eq!(item_count(&inner), 1);
    }
}

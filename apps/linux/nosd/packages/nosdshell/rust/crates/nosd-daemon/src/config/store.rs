//! settings.json 的原子存储与外部改动热重载。
//!
//! - 写盘：自动建父目录，同目录临时文件 → `sync_all` → `rename` 覆盖目标；
//! - 监控：`rustix::fs::inotify` 以纯 Safe Rust 监听配置目录的
//!   `CLOSE_WRITE | MOVED_TO | CREATE`，只关注 settings.json 本身；
//!   线程用 `poll(2)` 同时等 inotify 与停机 eventfd，无事件时完全阻塞；
//! - 回声抑制：记录最近一次自身写入/看到的字节内容，事件触发后内容一致即忽略；
//! - Topic `config.state` 与 RPC：`config.load` / `config.save` /
//!   `config.migrate` / `config.get` / `config.patch`。

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::{self, JoinHandle};

use nosd_protocol::{Call, Reply, Value as ProtocolValue};
use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags};
use rustix::fs::inotify;
use serde_json::{Map, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply};

use super::migrations::{self, MigrationReport};
use super::{json_to_protocol, protocol_to_json};

/// 配置状态主题。
pub const TOPIC_CONFIG_STATE: &str = "config.state";

/// 解析默认 settings.json 路径，语义与 `Commons/Settings.qml` 保持一致：
/// `NOSD_SETTINGS_FILE` > `NOSD_CONFIG_DIR/settings.json` >
/// `(XDG_CONFIG_HOME | HOME/.config)/nosdshell/settings.json`。
pub fn resolve_settings_path() -> PathBuf {
    if let Some(path) = env::var_os("NOSD_SETTINGS_FILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(dir) = env::var_os("NOSD_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir).join("settings.json");
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("nosdshell").join("settings.json")
}

/// 同目录临时文件 → sync_all → rename 的原子写盘。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

#[derive(Clone)]
struct StoreState {
    data: Value,
    loaded: bool,
    settings_version: u32,
    last_error: Option<String>,
    migration_report: Option<MigrationReport>,
    last_seen_bytes: Option<Vec<u8>>,
}

impl StoreState {
    fn empty() -> Self {
        Self {
            data: Value::Object(Map::new()),
            loaded: false,
            settings_version: 0,
            last_error: None,
            migration_report: None,
            last_seen_bytes: None,
        }
    }
}

struct WatcherHandle {
    /// 停机 eventfd：写入即唤醒阻塞在 `poll` 的监听线程。
    wake: Arc<OwnedFd>,
    join: Option<JoinHandle<()>>,
}

/// settings.json 存储服务：可在无 Hub 的情况下直接使用，也可 attach 到 Hub 暴露 RPC。
pub struct ConfigStore {
    path: PathBuf,
    op_lock: Mutex<()>,
    state: Mutex<StoreState>,
    hub: Option<Weak<Hub>>,
    rev: AtomicU64,
    watcher: Mutex<Option<WatcherHandle>>,
}

impl ConfigStore {
    /// 构造一个未加载、未监听文件的 store（单元测试与库调用）。
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            op_lock: Mutex::new(()),
            state: Mutex::new(StoreState::empty()),
            hub: None,
            rev: AtomicU64::new(0),
            watcher: Mutex::new(None),
        }
    }

    /// 创建并接入 Hub：立即加载磁盘配置、发布 `config.state`、注册 RPC、启动 inotify 监听。
    pub fn attach(hub: &Arc<Hub>, path: impl Into<PathBuf>) -> Arc<Self> {
        let store = Arc::new(Self {
            path: path.into(),
            op_lock: Mutex::new(()),
            state: Mutex::new(StoreState::empty()),
            hub: Some(Arc::downgrade(hub)),
            rev: AtomicU64::new(0),
            watcher: Mutex::new(None),
        });
        let _ = store.load();
        store.register_rpcs(hub);
        if let Err(err) = store.start_watcher() {
            store.record_error(format!("config watcher: {err}"));
        }
        store
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_state(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn lock_op(&self) -> MutexGuard<'_, ()> {
        self.op_lock.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// 从磁盘重新加载配置；文件不存在视为全新配置（`{}` + v0）。
    pub fn load(&self) -> Result<(), String> {
        let _guard = self.lock_op();
        self.reload_locked(false)
    }

    /// 将当前数据（或传入的完整数据）原子写盘。
    pub fn save(&self, data: Option<&Value>) -> Result<(), String> {
        if let Some(value) = data {
            if !value.is_object() {
                return Err("settings data must be a JSON object".to_owned());
            }
        }
        let _guard = self.lock_op();
        let next_data = match data {
            Some(value) => value.clone(),
            None => self.lock_state().data.clone(),
        };
        let bytes = serialize_settings(&next_data)?;
        if let Err(err) = write_atomic(&self.path, &bytes) {
            let message = format!("failed to write {}: {err}", self.path.display());
            self.record_error(message.clone());
            return Err(message);
        }
        {
            let mut state = self.lock_state();
            state.settings_version = migrations::read_settings_version(&next_data);
            state.data = next_data;
            state.loaded = true;
            state.last_error = None;
            state.last_seen_bytes = Some(bytes);
        }
        self.publish_state();
        Ok(())
    }

    /// 对指定数据（或当前配置）执行版本迁移。
    ///
    /// `persist=false` 为纯变换，不改变 store 状态；`persist=true` 会把迁移结果
    /// 原子写盘并替换当前配置、发布 `config.state`。
    pub fn migrate(
        &self,
        data: Option<&Value>,
        persist: bool,
    ) -> Result<(Value, MigrationReport), String> {
        if let Some(value) = data {
            if !value.is_object() {
                return Err("settings data must be a JSON object".to_owned());
            }
        }
        let _guard = self.lock_op();
        let mut next = match data {
            Some(value) => value.clone(),
            None => self.lock_state().data.clone(),
        };
        let report = migrations::migrate_value(&mut next);
        if persist {
            if !next.is_object() {
                return Err("migrated settings must be a JSON object".to_owned());
            }
            let bytes = serialize_settings(&next)?;
            if let Err(err) = write_atomic(&self.path, &bytes) {
                let message = format!("failed to write {}: {err}", self.path.display());
                self.record_error(message.clone());
                return Err(message);
            }
            let stored_report = if report.applied_versions.is_empty() && report.warnings.is_empty()
            {
                None
            } else {
                Some(report.clone())
            };
            {
                let mut state = self.lock_state();
                state.settings_version = migrations::read_settings_version(&next);
                state.data = next.clone();
                state.loaded = true;
                state.last_error = None;
                state.migration_report = stored_report;
                state.last_seen_bytes = Some(bytes);
            }
            self.publish_state();
        }
        Ok((next, report))
    }

    /// 读取整个配置，或按点分路径（如 `ui.settingsPanelMode`）读取子值。
    pub fn get(&self, key: Option<&str>) -> Result<Value, String> {
        let state = self.lock_state();
        match key {
            None | Some("") => Ok(state.data.clone()),
            Some(path) => lookup_path(&state.data, path)
                .cloned()
                .ok_or_else(|| format!("settings key not found: {path}")),
        }
    }

    /// 以 JSON Merge Patch（RFC 7386 语义）合并配置：`null` 删除键，对象递归合并。
    pub fn patch(&self, patch: &Value, persist: bool) -> Result<(), String> {
        if !patch.is_object() {
            return Err("patch must be a JSON object".to_owned());
        }
        let _guard = self.lock_op();
        let mut next = self.lock_state().data.clone();
        merge_patch(&mut next, patch);
        if !next.is_object() {
            next = Value::Object(Map::new());
        }
        if persist {
            let bytes = serialize_settings(&next)?;
            if let Err(err) = write_atomic(&self.path, &bytes) {
                let message = format!("failed to write {}: {err}", self.path.display());
                self.record_error(message.clone());
                return Err(message);
            }
            {
                let mut state = self.lock_state();
                state.settings_version = migrations::read_settings_version(&next);
                state.data = next;
                state.loaded = true;
                state.last_error = None;
                state.last_seen_bytes = Some(bytes);
            }
        } else {
            let mut state = self.lock_state();
            state.settings_version = migrations::read_settings_version(&next);
            state.data = next;
        }
        self.publish_state();
        Ok(())
    }

    fn reload_locked(&self, from_external: bool) -> Result<(), String> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if from_external {
                    return Ok(());
                }
                {
                    let mut state = self.lock_state();
                    *state = StoreState {
                        data: Value::Object(Map::new()),
                        loaded: true,
                        settings_version: 0,
                        last_error: None,
                        migration_report: None,
                        last_seen_bytes: None,
                    };
                }
                self.publish_state();
                return Ok(());
            }
            Err(err) => {
                let message = format!("failed to read {}: {err}", self.path.display());
                self.record_error(message.clone());
                return Err(message);
            }
        };

        if from_external {
            let state = self.lock_state();
            if state.loaded && state.last_seen_bytes.as_deref() == Some(bytes.as_slice()) {
                // 自身写盘触发的 inotify 回声，或内容未变化的外部事件。
                return Ok(());
            }
        }

        let mut parsed: Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(err) => {
                let message = format!("failed to parse {}: {err}", self.path.display());
                self.record_error(message.clone());
                return Err(message);
            }
        };
        if !parsed.is_object() {
            let message = format!("settings root in {} must be an object", self.path.display());
            self.record_error(message.clone());
            return Err(message);
        }

        let report = migrations::migrate_value(&mut parsed);
        let stored_report = if report.applied_versions.is_empty() && report.warnings.is_empty() {
            None
        } else {
            Some(report.clone())
        };
        let last_seen = if !report.applied_versions.is_empty() {
            // 迁移结果立即原子落盘，与 QML 迁移后由 adapter 重写文件的行为一致。
            let migrated_bytes = serialize_settings(&parsed)?;
            if let Err(err) = write_atomic(&self.path, &migrated_bytes) {
                let message = format!(
                    "failed to persist migrated settings to {}: {err}",
                    self.path.display()
                );
                {
                    let mut state = self.lock_state();
                    state.data = parsed;
                    state.loaded = true;
                    state.settings_version = migrations::read_settings_version(&state.data);
                    state.migration_report = stored_report;
                    state.last_error = Some(message.clone());
                }
                self.publish_state();
                return Err(message);
            }
            migrated_bytes
        } else {
            bytes
        };

        {
            let mut state = self.lock_state();
            state.data = parsed;
            state.loaded = true;
            state.settings_version = migrations::read_settings_version(&state.data);
            state.last_error = None;
            state.migration_report = stored_report;
            state.last_seen_bytes = Some(last_seen);
        }
        self.publish_state();
        Ok(())
    }

    fn reload_from_external(&self) -> Result<(), String> {
        let _guard = self.lock_op();
        self.reload_locked(true)
    }

    fn record_error(&self, message: String) {
        {
            let mut state = self.lock_state();
            state.last_error = Some(message);
        }
        self.publish_state();
    }

    fn state_snapshot(&self) -> ProtocolValue {
        let state = self.lock_state();
        state_snapshot(&self.path, &state)
    }

    fn publish_state(&self) {
        let snapshot = self.state_snapshot();
        let rev = self.rev.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(hub) = self.hub.as_ref().and_then(Weak::upgrade) {
            hub.publish_snapshot(TOPIC_CONFIG_STATE, rev, snapshot);
        }
    }

    fn start_watcher(self: &Arc<Self>) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&parent)
            .map_err(|err| format!("create_dir_all {}: {err}", parent.display()))?;
        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| "settings path has no file name".to_owned())?
            .to_os_string();
        let inotify_fd = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)
            .map_err(|err| format!("inotify_init1: {err}"))?;
        inotify::add_watch(
            &inotify_fd,
            parent.as_path(),
            inotify::WatchFlags::CLOSE_WRITE
                | inotify::WatchFlags::MOVED_TO
                | inotify::WatchFlags::CREATE,
        )
        .map_err(|err| format!("inotify_add_watch {}: {err}", parent.display()))?;

        let wake = Arc::new(
            eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
                .map_err(|err| format!("eventfd: {err}"))?,
        );
        let thread_wake = Arc::clone(&wake);
        let store = Arc::downgrade(self);
        let join = thread::Builder::new()
            .name("nosd-config-watch".to_owned())
            .spawn(move || watch_loop(inotify_fd, thread_wake, file_name, store))
            .map_err(|err| format!("spawn config watcher: {err}"))?;
        let mut guard = self.watcher.lock().unwrap_or_else(|err| err.into_inner());
        *guard = Some(WatcherHandle {
            wake,
            join: Some(join),
        });
        Ok(())
    }

    fn register_rpcs(self: &Arc<Self>, hub: &Hub) {
        let store = Arc::clone(self);
        hub.register_rpc("config.load", move |call, _ctx| {
            match store.load() {
                Ok(()) => ok_reply(call, store.state_snapshot()),
                Err(err) => error_reply(call, err),
            }
        });

        let store = Arc::clone(self);
        hub.register_rpc("config.save", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let data = args.get("data");
                if let Some(value) = data {
                    if !value.is_object() {
                        return Err("config.save: data must be a JSON object".to_owned());
                    }
                }
                store.save(data)?;
                Ok(store.state_snapshot())
            })();
            rpc_result(call, result)
        });

        let store = Arc::clone(self);
        hub.register_rpc("config.migrate", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let data = match args.get("data") {
                    Some(value) if !value.is_object() => {
                        return Err("config.migrate: data must be a JSON object".to_owned());
                    }
                    Some(value) => Some(value.clone()),
                    None => None,
                };
                let persist = optional_bool(&args, "persist")?;
                let (migrated, report) = store.migrate(data.as_ref(), persist)?;
                let mut payload = Map::new();
                payload.insert("data".to_owned(), migrated);
                payload.insert("migrationReport".to_owned(), report.to_json_value());
                Ok(json_to_protocol(&Value::Object(payload)))
            })();
            rpc_result(call, result)
        });

        let store = Arc::clone(self);
        hub.register_rpc("config.get", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let key = match args.get("key") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(text)) => Some(text.clone()),
                    Some(_) => return Err("config.get: key must be a string".to_owned()),
                };
                let value = store.get(key.as_deref())?;
                Ok(json_to_protocol(&value))
            })();
            rpc_result(call, result)
        });

        let store = Arc::clone(self);
        hub.register_rpc("config.patch", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let patch = args
                    .get("patch")
                    .ok_or_else(|| "config.patch: missing argument: patch".to_owned())?;
                if !patch.is_object() {
                    return Err("config.patch: patch must be a JSON object".to_owned());
                }
                let persist = match args.get("persist") {
                    None | Some(Value::Null) => true,
                    Some(Value::Bool(flag)) => *flag,
                    Some(_) => return Err("config.patch: persist must be a boolean".to_owned()),
                };
                store.patch(patch, persist)?;
                Ok(store.state_snapshot())
            })();
            rpc_result(call, result)
        });
    }
}

impl Drop for ConfigStore {
    fn drop(&mut self) {
        let guard = match self.watcher.get_mut() {
            Ok(guard) => guard,
            Err(err) => err.into_inner(),
        };
        if let Some(mut handle) = guard.take() {
            // 写入停机 eventfd 唤醒阻塞在 `poll` 的监听线程，再等它退出。
            let _ = rustix::io::write(&*handle.wake, &1u64.to_ne_bytes());
            if let Some(join) = handle.join.take() {
                let _ = join.join();
            }
        }
    }
}

/// 阻塞等待父目录的 inotify 事件或停机唤醒。
///
/// inotify fd 与停机 eventfd 由 `poll` 同时等待：空闲时线程完全阻塞，没有定时
/// 轮询；被唤醒后把已到达的事件读到 `EAGAIN` 为止再回到阻塞。事件仍按文件名
/// 过滤，只关注 settings.json 自身。
fn watch_loop(fd: OwnedFd, wake: Arc<OwnedFd>, file_name: OsString, store: Weak<ConfigStore>) {
    let target = file_name.as_bytes().to_vec();
    let mut buffer = [MaybeUninit::<u8>::uninit(); 4096];
    loop {
        let mut fds = [
            PollFd::new(&fd, PollFlags::IN),
            PollFd::new(&*wake, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        }
        if fds[1].revents().contains(PollFlags::IN) {
            break;
        }
        if !fds[0].revents().contains(PollFlags::IN) {
            // inotify fd 已不可读（POLLERR/POLLNVAL），没有可等待的事件源。
            break;
        }
        let mut matched = false;
        {
            let mut reader = inotify::Reader::new(&fd, &mut buffer);
            loop {
                match reader.next() {
                    Ok(event) => {
                        if let Some(name) = event.file_name() {
                            if name.to_bytes() == target.as_slice() {
                                matched = true;
                            }
                        }
                    }
                    Err(rustix::io::Errno::INTR) => continue,
                    // EAGAIN：本轮事件已读空，回到 `poll` 阻塞等待。
                    Err(_) => break,
                }
            }
        }
        if matched {
            if let Some(store) = store.upgrade() {
                let _ = store.reload_from_external();
            }
        }
    }
}

fn state_snapshot(path: &Path, state: &StoreState) -> ProtocolValue {
    let migration_report = state
        .migration_report
        .as_ref()
        .map(|report| json_to_protocol(&report.to_json_value()))
        .unwrap_or(ProtocolValue::Null);
    let last_error = state
        .last_error
        .as_ref()
        .map(|err| ProtocolValue::Text(err.clone()))
        .unwrap_or(ProtocolValue::Null);
    ProtocolValue::object([
        (
            "settingsVersion",
            ProtocolValue::Unsigned(u64::from(state.settings_version)),
        ),
        ("loaded", ProtocolValue::Bool(state.loaded)),
        ("path", ProtocolValue::Text(path.display().to_string())),
        ("lastError", last_error),
        ("migrationReport", migration_report),
        ("data", json_to_protocol(&state.data)),
    ])
}

fn serialize_settings(value: &Value) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| format!("failed to serialize settings: {err}"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn args_json(call: &Call) -> Result<Value, String> {
    match &call.args {
        ProtocolValue::Map(_) => protocol_to_json(&call.args),
        _ => Err("args must be a map".to_owned()),
    }
}

fn optional_bool(args: &Value, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(format!("argument {key} must be a boolean")),
    }
}

fn rpc_result(call: &Call, result: Result<ProtocolValue, String>) -> Reply {
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn lookup_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = root;
    for part in path.split('.') {
        current = current.as_object()?.get(part)?;
    }
    Some(current)
}

fn merge_patch(target: &mut Value, patch: &Value) {
    let Some(patch_map) = patch.as_object() else {
        return;
    };
    let target_map = ensure_object_value(target);
    for (key, value) in patch_map {
        match value {
            Value::Null => {
                target_map.remove(key);
            }
            Value::Object(_) => {
                // RFC 7386：目标侧缺失或非对象时先置为空对象再递归合并，
                // 保证新对象里的 null 删除键同样生效。
                if !matches!(target_map.get(key), Some(Value::Object(_))) {
                    target_map.insert(key.clone(), Value::Object(Map::new()));
                }
                if let Some(child) = target_map.get_mut(key) {
                    merge_patch(child, value);
                }
            }
            _ => {
                target_map.insert(key.clone(), value.clone());
            }
        }
    }
}

fn ensure_object_value(value: &mut Value) -> &mut Map<String, Value> {
    if !matches!(value, Value::Object(_)) {
        *value = Value::Object(Map::new());
    }
    match value {
        Value::Object(map) => map,
        _ => unreachable!("value was just replaced with an object"),
    }
}

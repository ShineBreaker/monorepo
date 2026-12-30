//! 日历服务域：EDS / Khal 双提供方、缓存持久化、订阅驱动刷新与 RPC。

pub mod eds;
pub mod ical;
pub mod khal;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use nosd_protocol::{Call, Reply, Value};

use crate::hub::{Hub, TopicEvent};
use crate::rpc::{error_reply, ok_reply, RpcContext};
use crate::support::{args_to_json, atomic_write, epoch_secs, json_to_proto};

pub const TOPIC: &str = "calendar.state";
const DEFAULT_DAYS_BEHIND: u32 = 14;
const DEFAULT_DAYS_AHEAD: u32 = 31;
const MAX_DAYS: u32 = 3650;
const LIFECYCLE_POLL_MS: u64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPreference {
    Auto,
    Eds,
    Khal,
}

#[derive(Debug, Clone)]
pub struct CalendarConfig {
    pub enabled: bool,
    pub cache_file: Option<PathBuf>,
    pub provider: ProviderPreference,
    pub khal_bin: Option<PathBuf>,
    pub refresh_interval: Duration,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cache_file: None,
            provider: ProviderPreference::Auto,
            khal_bin: None,
            refresh_interval: Duration::from_secs(300),
        }
    }
}

/// 默认缓存路径：`$XDG_CACHE_HOME/nosd/calendar.json`（回退 `$HOME/.cache/nosd/calendar.json`）。
pub fn default_cache_file() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache"))
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("nosd").join("calendar.json")
}

/// 旧 QML CalendarService 使用的 nosdshell 缓存路径，迁移后保持读取同一份缓存。
pub fn shell_cache_file() -> PathBuf {
    crate::support::shell_cache_dir().join("calendar.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    Eds,
    Khal,
}

#[derive(Debug, Clone)]
struct Settings {
    cache_file: PathBuf,
    provider: ProviderPreference,
    khal_bin: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct State {
    available: bool,
    loading: bool,
    last_error: String,
    calendars: Vec<serde_json::Value>,
    events: Vec<serde_json::Value>,
    provider: Option<Provider>,
    last_update: Option<String>,
}

struct Schedule {
    subscribed: bool,
    due: Option<Instant>,
    generation: u64,
}

struct Inner {
    hub: Arc<Hub>,
    enabled: bool,
    refresh_interval: Duration,
    settings: Mutex<Settings>,
    state: Mutex<State>,
    schedule: Mutex<Schedule>,
    cv: Condvar,
    refresh_lock: Mutex<()>,
    rev: AtomicU64,
    refresh_count: AtomicU64,
    stop: AtomicBool,
}

pub struct CalendarController {
    inner: Arc<Inner>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl CalendarController {
    /// 注册 `calendar.*` RPC，并启动生命周期监听与订阅驱动的刷新线程。
    pub fn spawn(hub: Arc<Hub>, config: CalendarConfig) -> Self {
        let cache_file = config.cache_file.unwrap_or_else(default_cache_file);
        let cached = load_cache(&cache_file);
        let settings = Settings {
            cache_file,
            provider: config.provider,
            khal_bin: config.khal_bin,
        };
        let state = State {
            available: false,
            loading: false,
            last_error: String::new(),
            calendars: cached.calendars,
            events: cached.events,
            provider: None,
            last_update: cached.last_update,
        };
        let inner = Arc::new(Inner {
            hub: hub.clone(),
            enabled: config.enabled,
            refresh_interval: config.refresh_interval,
            settings: Mutex::new(settings),
            state: Mutex::new(state),
            schedule: Mutex::new(Schedule {
                subscribed: false,
                due: None,
                generation: 0,
            }),
            cv: Condvar::new(),
            refresh_lock: Mutex::new(()),
            rev: AtomicU64::new(0),
            refresh_count: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });

        for method in [
            "calendar.check_availability",
            "calendar.refresh",
            "calendar.list_calendars",
        ] {
            register_method(&hub, &inner, method);
        }

        let lifecycle_rx = hub.subscribe_lifecycle();
        let watcher_inner = inner.clone();
        let watcher = thread::Builder::new()
            .name("nosd-calendar-lifecycle".to_owned())
            .spawn(move || watcher_loop(&watcher_inner, lifecycle_rx))
            .expect("spawn calendar lifecycle thread");
        let worker_inner = inner.clone();
        let worker = thread::Builder::new()
            .name("nosd-calendar-worker".to_owned())
            .spawn(move || worker_loop(&worker_inner))
            .expect("spawn calendar worker thread");

        Self {
            inner,
            threads: Mutex::new(vec![watcher, worker]),
        }
    }

    /// 当前 `calendar.state` 快照（协议 Value）。
    pub fn state(&self) -> Value {
        self.inner.snapshot_proto()
    }

    /// 立即探测提供方是否可用，并发布快照。
    pub fn check_availability(&self) -> Value {
        self.inner.check_availability();
        self.inner.snapshot_proto()
    }

    /// 立即刷新事件（显式 RPC 路径，不受订阅门控，但仍尊重 enabled）。
    pub fn refresh(&self, days_behind: u32, days_ahead: u32) -> Value {
        self.inner.refresh(days_behind, days_ahead);
        self.force_schedule_after_manual_refresh();
        self.inner.snapshot_proto()
    }

    /// 只刷新日历列表。
    pub fn list_calendars(&self) -> Value {
        self.inner.list_calendars();
        self.inner.snapshot_proto()
    }

    /// 实际发起的刷新尝试次数（调度测试与诊断用）。
    pub fn refresh_count(&self) -> u64 {
        self.inner.refresh_count.load(Ordering::SeqCst)
    }

    fn force_schedule_after_manual_refresh(&self) {
        if !self.inner.enabled {
            return;
        }
        let mut sched = self.inner.schedule.lock().expect("calendar schedule lock poisoned");
        if sched.subscribed {
            sched.generation = sched.generation.wrapping_add(1);
            sched.due = Some(Instant::now() + self.inner.refresh_interval);
            self.inner.cv.notify_all();
        }
    }
}

impl Drop for CalendarController {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.cv.notify_all();
        let threads: Vec<JoinHandle<()>> = self
            .threads
            .lock()
            .expect("calendar threads lock poisoned")
            .drain(..)
            .collect();
        for handle in threads {
            let _ = handle.join();
        }
    }
}

impl Inner {
    fn snapshot_json(&self) -> serde_json::Value {
        let state = self.state.lock().expect("calendar state lock poisoned");
        serde_json::json!({
            "available": state.available,
            "loading": state.loading,
            "lastError": state.last_error,
            "calendars": state.calendars,
            "events": state.events,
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

    fn resolve_provider(&self, settings: &Settings) -> Option<Provider> {
        match settings.provider {
            ProviderPreference::Eds => {
                if eds::available() {
                    Some(Provider::Eds)
                } else {
                    None
                }
            }
            ProviderPreference::Khal => {
                if resolve_khal(settings).is_some() {
                    Some(Provider::Khal)
                } else {
                    None
                }
            }
            ProviderPreference::Auto => {
                if eds::available() {
                    Some(Provider::Eds)
                } else if resolve_khal(settings).is_some() {
                    Some(Provider::Khal)
                } else {
                    None
                }
            }
        }
    }

    fn check_availability(&self) -> bool {
        if !self.enabled {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            state.available = false;
            state.provider = None;
            drop(state);
            self.publish();
            return false;
        }
        let (settings, preference) = {
            let settings = self.settings.lock().expect("calendar settings lock poisoned");
            (settings.clone(), settings.provider)
        };
        let found = self.resolve_provider(&settings);
        {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            state.available = found.is_some();
            state.provider = found;
            if found.is_some() {
                state.last_error.clear();
            } else {
                state.last_error = missing_provider_message(preference).to_owned();
            }
        }
        self.publish();
        found.is_some()
    }

    fn ensure_provider(&self) -> Option<Provider> {
        if !self.enabled {
            return None;
        }
        if let Some(provider) = self.state.lock().expect("calendar state lock poisoned").provider {
            return Some(provider);
        }
        let (settings, preference) = {
            let settings = self.settings.lock().expect("calendar settings lock poisoned");
            (settings.clone(), settings.provider)
        };
        let found = self.resolve_provider(&settings);
        {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            state.available = found.is_some();
            state.provider = found;
            if found.is_none() {
                state.last_error = missing_provider_message(preference).to_owned();
            }
        }
        found
    }

    fn set_cache_file(&self, path: PathBuf) {
        let mut settings = self.settings.lock().expect("calendar settings lock poisoned");
        settings.cache_file = path;
    }

    fn save_cache(&self) {
        let cache_file = {
            let settings = self.settings.lock().expect("calendar settings lock poisoned");
            settings.cache_file.clone()
        };
        let payload = {
            let state = self.state.lock().expect("calendar state lock poisoned");
            serde_json::json!({
                "cachedEvents": state.events,
                "cachedCalendars": state.calendars,
                "lastUpdate": state.last_update.clone().unwrap_or_default(),
            })
        };
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = atomic_write(&cache_file, &bytes);
        }
    }

    fn refresh(&self, days_behind: u32, days_ahead: u32) {
        if !self.enabled {
            return;
        }
        let _refresh_guard = self.refresh_lock.lock().expect("calendar refresh lock poisoned");
        self.refresh_count.fetch_add(1, Ordering::SeqCst);
        {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            state.loading = true;
            state.last_error.clear();
        }
        let Some(provider) = self.ensure_provider() else {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            state.loading = false;
            state.available = false;
            drop(state);
            self.publish();
            return;
        };
        let settings = self
            .settings
            .lock()
            .expect("calendar settings lock poisoned")
            .clone();
        let now = epoch_secs();
        let days_behind = days_behind.min(MAX_DAYS);
        let days_ahead = days_ahead.min(MAX_DAYS);

        let result: Result<(Vec<serde_json::Value>, Vec<serde_json::Value>), String> = match provider {
            Provider::Eds => {
                let start = now - i64::from(days_behind) * 86_400;
                let end = now + i64::from(days_ahead) * 86_400;
                match eds::fetch_calendars() {
                    Ok(calendars) => {
                        let calendars = calendars
                            .into_iter()
                            .map(|cal| {
                                serde_json::json!({
                                    "uid": cal.uid,
                                    "name": cal.name,
                                    "enabled": true,
                                })
                            })
                            .collect();
                        match eds::load_events(start, end) {
                            Ok(events) => Ok((calendars, events)),
                            Err(err) => Err(err),
                        }
                    }
                    Err(err) => Err(err),
                }
            }
            Provider::Khal => match resolve_khal(&settings) {
                None => Err("khal binary not installed".to_owned()),
                Some(bin) => match khal::list_calendars(&bin) {
                    Err(err) => Err(err),
                    Ok(calendars) => {
                        let start_ymd = chrono::DateTime::from_timestamp(
                            now - i64::from(days_behind) * 86_400,
                            0,
                        )
                        .map(|dt| {
                            dt.with_timezone(&ical::local_zone())
                                .format("%Y-%m-%d")
                                .to_string()
                        })
                        .ok_or_else(|| "invalid calendar start date".to_owned());
                        match start_ymd {
                            Err(err) => Err(err),
                            Ok(start_ymd) => {
                                let duration = format!("{}d", u64::from(days_behind) + u64::from(days_ahead));
                                match khal::load_events(&bin, &start_ymd, &duration) {
                                    Ok(events) => Ok((calendars, events)),
                                    Err(err) => Err(err),
                                }
                            }
                        }
                    }
                },
            },
        };

        match result {
            Ok((calendars, events)) => {
                {
                    let mut state = self.state.lock().expect("calendar state lock poisoned");
                    state.loading = false;
                    state.available = true;
                    state.last_error.clear();
                    state.calendars = calendars;
                    state.events = events;
                    state.last_update =
                        Some(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true));
                }
                self.save_cache();
            }
            Err(err) => {
                let mut state = self.state.lock().expect("calendar state lock poisoned");
                state.loading = false;
                state.last_error = err;
            }
        }
        self.publish();
    }

    fn list_calendars(&self) {
        if !self.enabled {
            self.publish();
            return;
        }
        let _refresh_guard = self.refresh_lock.lock().expect("calendar refresh lock poisoned");
        let result = match self.ensure_provider() {
            None => {
                self.publish();
                return;
            }
            Some(Provider::Eds) => eds::fetch_calendars().map(|calendars| {
                calendars
                    .into_iter()
                    .map(|cal| {
                        serde_json::json!({
                            "uid": cal.uid,
                            "name": cal.name,
                            "enabled": true,
                        })
                    })
                    .collect::<Vec<_>>()
            }),
            Some(Provider::Khal) => {
                let settings = self
                    .settings
                    .lock()
                    .expect("calendar settings lock poisoned")
                    .clone();
                match resolve_khal(&settings) {
                    None => Err("khal binary not installed".to_owned()),
                    Some(bin) => khal::list_calendars(&bin),
                }
            }
        };
        let changed = {
            let mut state = self.state.lock().expect("calendar state lock poisoned");
            match result {
                Ok(calendars) => {
                    state.calendars = calendars;
                    state.available = true;
                    state.last_error.clear();
                    true
                }
                Err(err) => {
                    state.last_error = err;
                    false
                }
            }
        };
        if changed {
            self.save_cache();
        }
        self.publish();
    }
}

fn resolve_khal(settings: &Settings) -> Option<PathBuf> {
    match &settings.khal_bin {
        Some(bin) => {
            if khal::executable_available(bin) {
                Some(bin.clone())
            } else {
                None
            }
        }
        None => khal::find_khal(),
    }
}

fn missing_provider_message(preference: ProviderPreference) -> &'static str {
    match preference {
        ProviderPreference::Eds => "Evolution Data Server unavailable",
        ProviderPreference::Khal => "khal binary not installed",
        ProviderPreference::Auto => "no calendar provider available",
    }
}

struct Cached {
    calendars: Vec<serde_json::Value>,
    events: Vec<serde_json::Value>,
    last_update: Option<String>,
}

impl Default for Cached {
    fn default() -> Self {
        Self {
            calendars: Vec::new(),
            events: Vec::new(),
            last_update: None,
        }
    }
}

fn load_cache(path: &Path) -> Cached {
    let Ok(text) = fs::read_to_string(path) else {
        return Cached::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Cached::default();
    };
    Cached {
        calendars: value
            .get("cachedCalendars")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        events: value
            .get("cachedEvents")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        last_update: value
            .get("lastUpdate")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    }
}

fn register_method(hub: &Hub, inner: &Arc<Inner>, method: &'static str) {
    let weak = Arc::downgrade(inner);
    hub.register_rpc(
        method,
        move |call: &Call, _ctx: &RpcContext<'_>| -> Reply {
            let Some(inner) = weak.upgrade() else {
                return error_reply(call, "calendar service unavailable");
            };
            match dispatch(&inner, method, &call.args) {
                Ok(result) => ok_reply(call, result),
                Err(err) => error_reply(call, err),
            }
        },
    );
}

fn dispatch(inner: &Inner, method: &str, args: &Value) -> Result<Value, String> {
    match method {
        "calendar.check_availability" => {
            inner.check_availability();
            Ok(inner.snapshot_proto())
        }
        "calendar.refresh" => {
            let args_json = args_to_json(args);
            let object = args_json.as_object();
            let days_behind = arg_u32(object, "daysBehind", DEFAULT_DAYS_BEHIND);
            let days_ahead = arg_u32(object, "daysAhead", DEFAULT_DAYS_AHEAD);
            if let Some(cache_file) = object
                .and_then(|obj| obj.get("cacheFile"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                inner.set_cache_file(PathBuf::from(cache_file));
            }
            inner.refresh(days_behind, days_ahead);
            if inner.enabled {
                let mut sched = inner.schedule.lock().expect("calendar schedule lock poisoned");
                if sched.subscribed {
                    sched.generation = sched.generation.wrapping_add(1);
                    sched.due = Some(Instant::now() + inner.refresh_interval);
                    inner.cv.notify_all();
                }
            }
            Ok(inner.snapshot_proto())
        }
        "calendar.list_calendars" => {
            inner.list_calendars();
            Ok(inner.snapshot_proto())
        }
        _ => Err(format!("unknown calendar method: {method}")),
    }
}

fn arg_u32(
    object: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
    default: u32,
) -> u32 {
    object
        .and_then(|obj| obj.get(key))
        .and_then(|value| {
            if let Some(u) = value.as_u64() {
                Some(u)
            } else if let Some(i) = value.as_i64() {
                if i >= 0 {
                    Some(i as u64)
                } else {
                    Some(0)
                }
            } else {
                value.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)
            }
        })
        .map(|value| value.min(u64::from(u32::MAX)) as u32)
        .unwrap_or(default)
}

fn watcher_loop(inner: &Arc<Inner>, rx: std::sync::mpsc::Receiver<TopicEvent>) {
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(LIFECYCLE_POLL_MS)) {
            Ok(TopicEvent::Activated(topic)) if topic == TOPIC => {
                {
                    let mut sched = inner.schedule.lock().expect("calendar schedule lock poisoned");
                    sched.subscribed = true;
                    sched.generation = sched.generation.wrapping_add(1);
                    sched.due = if inner.enabled {
                        Some(Instant::now())
                    } else {
                        None
                    };
                }
                inner.cv.notify_all();
                // 立即发布内存中的缓存快照，避免初次订阅在网络探测期间空白。
                inner.publish();
            }
            Ok(TopicEvent::Deactivated(topic)) if topic == TOPIC => {
                let mut sched = inner.schedule.lock().expect("calendar schedule lock poisoned");
                sched.subscribed = false;
                sched.due = None;
                sched.generation = sched.generation.wrapping_add(1);
                drop(sched);
                inner.cv.notify_all();
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn worker_loop(inner: &Arc<Inner>) {
    loop {
        let generation;
        {
            let mut sched = inner.schedule.lock().expect("calendar schedule lock poisoned");
            loop {
                if inner.stop.load(Ordering::SeqCst) {
                    return;
                }
                if !sched.subscribed || !inner.enabled {
                    sched.due = None;
                    sched = inner.cv.wait(sched).expect("calendar condvar poisoned");
                    continue;
                }
                let now = Instant::now();
                let due = *sched.due.get_or_insert(now);
                if due <= now {
                    generation = sched.generation;
                    break;
                }
                let (guard, _) = inner
                    .cv
                    .wait_timeout(sched, due - now)
                    .expect("calendar condvar poisoned");
                sched = guard;
            }
        }
        inner.refresh(DEFAULT_DAYS_BEHIND, DEFAULT_DAYS_AHEAD);
        let mut sched = inner.schedule.lock().expect("calendar schedule lock poisoned");
        if sched.subscribed && inner.enabled && sched.generation == generation {
            sched.due = Some(Instant::now() + inner.refresh_interval);
            inner.cv.notify_all();
        }
    }
}

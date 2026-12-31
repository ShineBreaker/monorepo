//! 位置与天气服务域：ureq 阻塞客户端、location.json 缓存与订阅驱动调度。
//!
//! 取代 QML 侧 `XMLHttpRequest` + 20 秒轮询 Timer：只有 `weather.state`
//! 有订阅者且对应功能启用时才安排下一次刷新，退订后停止调度。

pub mod client;

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_protocol::{Call, Reply, Value};

use crate::hub::{Hub, LifecycleGuard, TopicEvent};
use crate::rpc::{error_reply, ok_reply, RpcContext};
use crate::support::{
    args_to_json, atomic_write, epoch_secs, json_to_proto, shell_cache_dir,
};

use self::client::{Endpoints, WeatherClient};

pub const TOPIC: &str = "weather.state";

#[derive(Debug, Clone)]
pub struct WeatherConfig {
    pub name: String,
    pub weather_enabled: bool,
    pub auto_locate: bool,
    pub scheduling_mode: String,
    pub cache_file: Option<PathBuf>,
    pub endpoints: Endpoints,
    pub timeout: Duration,
    pub weather_interval: Duration,
    pub auto_locate_interval: Duration,
    pub retry_interval: Duration,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            weather_enabled: true,
            auto_locate: false,
            scheduling_mode: "off".to_owned(),
            cache_file: None,
            endpoints: Endpoints::default(),
            timeout: Duration::from_secs(15),
            weather_interval: Duration::from_secs(30 * 60),
            auto_locate_interval: Duration::from_secs(30 * 60),
            retry_interval: Duration::from_secs(300),
        }
    }
}

/// 配置的缓存文件优先级：显式配置 > `NOSD_WEATHER_FILE` > cacheDir/location.json。
pub fn cache_file_from(
    configured: Option<&Path>,
    nosd_weather_file: Option<&OsStr>,
    cache_dir: &Path,
) -> PathBuf {
    if let Some(path) = configured.filter(|path| !path.as_os_str().is_empty()) {
        return path.to_path_buf();
    }
    if let Some(path) = nosd_weather_file.filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    cache_dir.join("location.json")
}

/// 默认 location.json 路径，兼容 `NOSD_WEATHER_FILE` 与 `$XDG_CACHE_HOME/nosdshell`。
pub fn resolve_cache_file(configured: Option<PathBuf>) -> PathBuf {
    if let Some(path) = configured.filter(|path| !path.as_os_str().is_empty()) {
        return path;
    }
    let env_file = env::var_os("NOSD_WEATHER_FILE");
    cache_file_from(None, env_file.as_deref(), &shell_cache_dir())
}

#[derive(Debug, Clone, Default)]
pub struct WeatherConfigure {
    pub name: Option<String>,
    pub weather_enabled: Option<bool>,
    pub auto_locate: Option<bool>,
    pub scheduling_mode: Option<String>,
    pub cache_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct Settings {
    name: String,
    weather_enabled: bool,
    auto_locate: bool,
    scheduling_mode: String,
    cache_file: PathBuf,
}

#[derive(Debug, Clone)]
struct State {
    coordinates_ready: bool,
    latitude: String,
    longitude: String,
    name: String,
    stable_name: String,
    weather_last_fetch: i64,
    weather: Option<serde_json::Value>,
    is_fetching: bool,
    last_error: String,
    last_auto_locate: Option<Instant>,
    last_geocode_attempt: Option<Instant>,
    last_weather_attempt: Option<Instant>,
}

impl State {
    fn empty() -> Self {
        Self {
            coordinates_ready: false,
            latitude: String::new(),
            longitude: String::new(),
            name: String::new(),
            stable_name: String::new(),
            weather_last_fetch: 0,
            weather: None,
            is_fetching: false,
            last_error: String::new(),
            last_auto_locate: None,
            last_geocode_attempt: None,
            last_weather_attempt: None,
        }
    }
}

struct Schedule {
    subscribed: bool,
}

struct Inner {
    hub: Arc<Hub>,
    client: WeatherClient,
    settings: Mutex<Settings>,
    state: Mutex<State>,
    schedule: Mutex<Schedule>,
    cv: Condvar,
    op_lock: Mutex<()>,
    rev: AtomicU64,
    stop: AtomicBool,
    weather_interval: Duration,
    auto_locate_interval: Duration,
    retry_interval: Duration,
}

pub struct WeatherController {
    inner: Arc<Inner>,
    threads: Mutex<Vec<JoinHandle<()>>>,

    /// 生命周期订阅注销凭证：停机时先注销以唤醒阻塞在 `recv` 的监听线程。
    lifecycle: Option<LifecycleGuard>,
}

impl WeatherController {
    pub fn spawn(hub: Arc<Hub>, config: WeatherConfig) -> Self {
        let cache_file = resolve_cache_file(config.cache_file);
        let state = load_cache(&cache_file);
        let settings = Settings {
            name: config.name,
            weather_enabled: config.weather_enabled,
            auto_locate: config.auto_locate,
            scheduling_mode: config.scheduling_mode,
            cache_file,
        };
        let client = WeatherClient::new(config.endpoints, config.timeout);
        let inner = Arc::new(Inner {
            hub: hub.clone(),
            client,
            settings: Mutex::new(settings),
            state: Mutex::new(state),
            schedule: Mutex::new(Schedule { subscribed: false }),
            cv: Condvar::new(),
            op_lock: Mutex::new(()),
            rev: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            weather_interval: config.weather_interval,
            auto_locate_interval: config.auto_locate_interval,
            retry_interval: config.retry_interval,
        });

        for method in [
            "weather.configure",
            "weather.refresh",
            "weather.reset",
            "weather.geolocate",
        ] {
            register_method(&hub, &inner, method);
        }

        let (lifecycle_rx, lifecycle_guard) = hub.subscribe_lifecycle_guarded();
        let watcher_inner = inner.clone();
        let watcher = thread::Builder::new()
            .name("nosd-weather-lifecycle".to_owned())
            .spawn(move || watcher_loop(&watcher_inner, lifecycle_rx))
            .expect("spawn weather lifecycle thread");
        let worker_inner = inner.clone();
        let worker = thread::Builder::new()
            .name("nosd-weather-worker".to_owned())
            .spawn(move || worker_loop(&worker_inner))
            .expect("spawn weather worker thread");

        Self {
            inner,
            threads: Mutex::new(vec![watcher, worker]),
            lifecycle: Some(lifecycle_guard),
        }
    }

    pub fn state(&self) -> Value {
        self.inner.snapshot_proto()
    }

    pub fn configure(&self, patch: WeatherConfigure) -> Value {
        self.inner.configure(&patch);
        self.inner.snapshot_proto()
    }

    pub fn refresh(&self) -> Value {
        self.inner.refresh_force();
        self.inner.snapshot_proto()
    }

    pub fn reset(&self) -> Value {
        self.inner.reset();
        self.inner.snapshot_proto()
    }

    pub fn geolocate(&self) -> Value {
        self.inner.geolocate_rpc();
        self.inner.snapshot_proto()
    }
}

impl Drop for WeatherController {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.wake();
        // 先注销生命周期订阅唤醒生命周期线程，再 join。
        if let Some(lifecycle) = self.lifecycle.take() {
            lifecycle.unregister();
        }
        let threads: Vec<JoinHandle<()>> = self
            .threads
            .lock()
            .expect("weather threads lock poisoned")
            .drain(..)
            .collect();
        for handle in threads {
            let _ = handle.join();
        }
    }
}

impl Inner {
    fn snapshot_json(&self) -> serde_json::Value {
        let state = self.state.lock().expect("weather state lock poisoned");
        serde_json::json!({
            "coordinatesReady": state.coordinates_ready,
            "latitude": state.latitude,
            "longitude": state.longitude,
            "name": state.name,
            "stableName": state.stable_name,
            "weatherLastFetch": state.weather_last_fetch,
            "weather": state.weather.clone().unwrap_or(serde_json::Value::Null),
            "isFetching": state.is_fetching,
            "lastError": state.last_error,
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

    fn wake(&self) {
        let _guard = self.schedule.lock().expect("weather schedule lock poisoned");
        self.cv.notify_all();
    }

    fn save_cache(&self) {
        let cache_file = {
            let settings = self.settings.lock().expect("weather settings lock poisoned");
            settings.cache_file.clone()
        };
        let payload = {
            let state = self.state.lock().expect("weather state lock poisoned");
            serde_json::json!({
                "latitude": state.latitude,
                "longitude": state.longitude,
                "name": state.name,
                "weatherLastFetch": state.weather_last_fetch,
                "weather": state.weather.clone().unwrap_or(serde_json::Value::Null),
            })
        };
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = atomic_write(&cache_file, &bytes);
        }
    }

    fn configure(&self, patch: &WeatherConfigure) {
        {
            let _guard = self.op_lock.lock().expect("weather op lock poisoned");
            let mut settings = self.settings.lock().expect("weather settings lock poisoned");
            if let Some(name) = &patch.name {
                settings.name = name.clone();
            }
            if let Some(enabled) = patch.weather_enabled {
                settings.weather_enabled = enabled;
            }
            if let Some(auto) = patch.auto_locate {
                settings.auto_locate = auto;
            }
            if let Some(mode) = &patch.scheduling_mode {
                settings.scheduling_mode = mode.clone();
            }
            if let Some(cache_file) = &patch.cache_file {
                if !cache_file.as_os_str().is_empty() {
                    settings.cache_file = cache_file.clone();
                }
            }
            drop(settings);
            self.publish();
        }
        self.wake();
    }

    fn reset(&self) {
        {
            let _guard = self.op_lock.lock().expect("weather op lock poisoned");
            {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                *state = State::empty();
            }
            self.save_cache();
            self.publish();
        }
        self.wake();
    }

    fn refresh_force(&self) {
        {
            let _guard = self.op_lock.lock().expect("weather op lock poisoned");
            let now = Instant::now();
            let settings = self
                .settings
                .lock()
                .expect("weather settings lock poisoned")
                .clone();
            let geocode_result = self.update_location_once(&settings, now);
            if geocode_result.is_ok() && settings.weather_enabled {
                let _ = self.update_weather_once(&settings, true, now);
            }
            self.publish();
        }
        self.wake();
    }

    fn geolocate_rpc(&self) {
        {
            let _guard = self.op_lock.lock().expect("weather op lock poisoned");
            let now = Instant::now();
            let located = self.geolocate_once(now);
            if located.is_ok() {
                let settings = self
                    .settings
                    .lock()
                    .expect("weather settings lock poisoned")
                    .clone();
                if settings.weather_enabled {
                    let _ = self.update_weather_once(&settings, false, now);
                }
            }
            self.publish();
        }
        self.wake();
    }

    fn tick(&self) {
        let _guard = self.op_lock.lock().expect("weather op lock poisoned");
        let now = Instant::now();
        let settings = self
            .settings
            .lock()
            .expect("weather settings lock poisoned")
            .clone();
        if settings.auto_locate
            && match self
                .state
                .lock()
                .expect("weather state lock poisoned")
                .last_auto_locate
            {
                Some(last) => now >= last + self.auto_locate_interval,
                None => true,
            }
        {
            let _ = self.geolocate_once(now);
        }
        // geolocate 成功后会把 city 写回 settings.name，重新读取避免用旧名字反查。
        let settings = self
            .settings
            .lock()
            .expect("weather settings lock poisoned")
            .clone();
        if settings.weather_enabled || settings.scheduling_mode == "location" {
            let _ = self.update_location_once(&settings, now);
        }
        if settings.weather_enabled {
            let _ = self.update_weather_once(&settings, false, now);
        }
        self.publish();
    }

    fn geolocate_once(&self, now: Instant) -> Result<(), String> {
        {
            let mut state = self.state.lock().expect("weather state lock poisoned");
            if state.is_fetching {
                return Ok(());
            }
            state.last_auto_locate = Some(now);
            state.is_fetching = true;
        }
        match self.client.geolocate() {
            Ok(location) => {
                {
                    let mut settings = self.settings.lock().expect("weather settings lock poisoned");
                    settings.name = location.city.clone();
                }
                let mut state = self.state.lock().expect("weather state lock poisoned");
                let location_changed = state.name != location.city;
                state.name = location.city.clone();
                state.latitude = location.latitude.to_string();
                state.longitude = location.longitude.to_string();
                state.stable_name = format!("{}, {}", location.city, location.country);
                state.coordinates_ready = true;
                state.is_fetching = false;
                state.last_error.clear();
                if location_changed {
                    state.weather_last_fetch = 0;
                    state.weather = None;
                    state.last_weather_attempt = None;
                }
                drop(state);
                self.save_cache();
                Ok(())
            }
            Err(err) => {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                state.is_fetching = false;
                state.last_error = err.clone();
                Err(err)
            }
        }
    }

    fn update_location_once(&self, settings: &Settings, now: Instant) -> Result<bool, String> {
        let needs_geocoding = {
            let state = self.state.lock().expect("weather state lock poisoned");
            !settings.name.is_empty()
                && (state.latitude.is_empty()
                    || state.longitude.is_empty()
                    || state.name != settings.name)
        };
        if !needs_geocoding {
            return Ok(false);
        }
        let location_changed = self.state.lock().expect("weather state lock poisoned").name
            != settings.name;
        {
            let mut state = self.state.lock().expect("weather state lock poisoned");
            state.last_geocode_attempt = Some(now);
            state.is_fetching = true;
            if location_changed {
                state.coordinates_ready = false;
            }
            state.last_error.clear();
        }
        match self.client.geocode(&settings.name) {
            Ok(hit) => {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                state.name = settings.name.clone();
                state.latitude = hit.latitude.to_string();
                state.longitude = hit.longitude.to_string();
                state.stable_name = format!("{}, {}", hit.name, hit.country);
                state.coordinates_ready = true;
                state.is_fetching = false;
                state.last_error.clear();
                if location_changed {
                    state.weather_last_fetch = 0;
                    state.weather = None;
                    state.last_weather_attempt = None;
                }
                drop(state);
                self.save_cache();
                Ok(true)
            }
            Err(err) => {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                state.is_fetching = false;
                state.last_error = err.clone();
                Err(err)
            }
        }
    }

    fn update_weather_once(
        &self,
        settings: &Settings,
        force: bool,
        now: Instant,
    ) -> Result<bool, String> {
        if !settings.weather_enabled {
            return Ok(false);
        }
        let (latitude, longitude) = {
            let state = self.state.lock().expect("weather state lock poisoned");
            if state.latitude.is_empty() || state.longitude.is_empty() {
                return Ok(false);
            }
            (state.latitude.clone(), state.longitude.clone())
        };
        let ttl_secs = self.weather_interval.as_secs() as i64;
        {
            let state = self.state.lock().expect("weather state lock poisoned");
            let now_epoch = epoch_secs();
            let stale = state.weather.is_none()
                || now_epoch >= state.weather_last_fetch.saturating_add(ttl_secs);
            if !force {
                if !stale {
                    return Ok(false);
                }
                if let Some(last) = state.last_weather_attempt {
                    if now < last + self.retry_interval {
                        return Ok(false);
                    }
                }
            }
        }
        {
            let mut state = self.state.lock().expect("weather state lock poisoned");
            state.last_weather_attempt = Some(now);
            state.is_fetching = true;
            state.last_error.clear();
        }
        match self.client.fetch_weather(&latitude, &longitude) {
            Ok(data) => {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                if let Some(lat) = coordinate_string(data.get("latitude")) {
                    state.latitude = lat;
                }
                if let Some(lon) = coordinate_string(data.get("longitude")) {
                    state.longitude = lon;
                }
                state.weather = Some(data);
                state.weather_last_fetch = epoch_secs();
                state.coordinates_ready = true;
                state.is_fetching = false;
                state.last_error.clear();
                drop(state);
                self.save_cache();
                Ok(true)
            }
            Err(err) => {
                let mut state = self.state.lock().expect("weather state lock poisoned");
                state.is_fetching = false;
                state.last_error = err.clone();
                Err(err)
            }
        }
    }

    fn next_due(&self) -> Option<Instant> {
        let settings = self
            .settings
            .lock()
            .expect("weather settings lock poisoned")
            .clone();
        let normal_active =
            settings.weather_enabled || settings.scheduling_mode == "location";
        if !normal_active && !settings.auto_locate {
            return None;
        }
        let state = self.state.lock().expect("weather state lock poisoned");
        let now = Instant::now();
        let mut due: Option<Instant> = None;
        let mut merge = |candidate: Instant| {
            due = Some(match due {
                Some(existing) => existing.min(candidate),
                None => candidate,
            });
        };

        if settings.auto_locate {
            let candidate = match state.last_auto_locate {
                Some(last) => last + self.auto_locate_interval,
                None => now,
            };
            merge(candidate);
        }

        if normal_active
            && !settings.name.is_empty()
            && (state.latitude.is_empty()
                || state.longitude.is_empty()
                || state.name != settings.name)
        {
            merge(backoff_due(state.last_geocode_attempt, self.retry_interval, now));
        }

        if settings.weather_enabled && !state.latitude.is_empty() && !state.longitude.is_empty() {
            let ttl_secs = self.weather_interval.as_secs() as i64;
            let now_epoch = epoch_secs();
            match &state.weather {
                None => {
                    merge(backoff_due(state.last_weather_attempt, self.retry_interval, now));
                }
                Some(_) => {
                    let expires = state.weather_last_fetch.saturating_add(ttl_secs);
                    if now_epoch >= expires {
                        merge(backoff_due(state.last_weather_attempt, self.retry_interval, now));
                    } else {
                        let remaining = (expires - now_epoch) as u64;
                        merge(now + Duration::from_secs(remaining));
                    }
                }
            }
        }
        due
    }
}

fn backoff_due(last_attempt: Option<Instant>, retry: Duration, now: Instant) -> Instant {
    match last_attempt {
        Some(last) => {
            let candidate = last + retry;
            if candidate > now {
                candidate
            } else {
                now
            }
        }
        None => now,
    }
}

fn coordinate_string(value: Option<&serde_json::Value>) -> Option<String> {
    match value? {
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

fn load_cache(path: &Path) -> State {
    let Ok(text) = fs::read_to_string(path) else {
        return State::empty();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return State::empty();
    };
    let Some(object) = value.as_object() else {
        return State::empty();
    };
    let latitude = object
        .get("latitude")
        .and_then(|v| coordinate_string(Some(v)))
        .unwrap_or_default();
    let longitude = object
        .get("longitude")
        .and_then(|v| coordinate_string(Some(v)))
        .unwrap_or_default();
    let name = object
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let weather_last_fetch = object
        .get("weatherLastFetch")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_u64().map(|u| u.min(i64::MAX as u64) as i64))
        })
        .unwrap_or(0);
    let weather = object
        .get("weather")
        .filter(|v| !v.is_null())
        .cloned();
    let coordinates_ready = !latitude.is_empty() && !longitude.is_empty() && weather_last_fetch > 0;
    let stable_name = if coordinates_ready {
        name.clone()
    } else {
        String::new()
    };
    State {
        coordinates_ready,
        latitude,
        longitude,
        name,
        stable_name,
        weather_last_fetch,
        weather,
        is_fetching: false,
        last_error: String::new(),
        last_auto_locate: None,
        last_geocode_attempt: None,
        last_weather_attempt: None,
    }
}

fn register_method(hub: &Hub, inner: &Arc<Inner>, method: &'static str) {
    let weak = Arc::downgrade(inner);
    hub.register_rpc(
        method,
        move |call: &Call, _ctx: &RpcContext<'_>| -> Reply {
            let Some(inner) = weak.upgrade() else {
                return error_reply(call, "weather service unavailable");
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
        "weather.configure" => {
            let json = args_to_json(args);
            let patch = parse_configure(&json)?;
            inner.configure(&patch);
            Ok(inner.snapshot_proto())
        }
        "weather.refresh" => {
            inner.refresh_force();
            Ok(inner.snapshot_proto())
        }
        "weather.reset" => {
            inner.reset();
            Ok(inner.snapshot_proto())
        }
        "weather.geolocate" => {
            inner.geolocate_rpc();
            Ok(inner.snapshot_proto())
        }
        _ => Err(format!("unknown weather method: {method}")),
    }
}

fn parse_configure(json: &serde_json::Value) -> Result<WeatherConfigure, String> {
    let mut patch = WeatherConfigure::default();
    let Some(object) = json.as_object() else {
        if json.is_null() {
            return Ok(patch);
        }
        return Err("weather.configure args must be an object".to_owned());
    };
    if let Some(value) = object.get("name") {
        patch.name = Some(
            value
                .as_str()
                .ok_or_else(|| "weather.configure name must be a string".to_owned())?
                .to_owned(),
        );
    }
    if let Some(value) = object.get("weatherEnabled") {
        patch.weather_enabled = Some(
            value
                .as_bool()
                .ok_or_else(|| "weather.configure weatherEnabled must be a bool".to_owned())?,
        );
    }
    if let Some(value) = object.get("autoLocate") {
        patch.auto_locate = Some(
            value
                .as_bool()
                .ok_or_else(|| "weather.configure autoLocate must be a bool".to_owned())?,
        );
    }
    if let Some(value) = object.get("schedulingMode") {
        patch.scheduling_mode = Some(
            value
                .as_str()
                .ok_or_else(|| "weather.configure schedulingMode must be a string".to_owned())?
                .to_owned(),
        );
    }
    if let Some(value) = object.get("cacheFile") {
        if !value.is_null() {
            let cache = value
                .as_str()
                .ok_or_else(|| "weather.configure cacheFile must be a string".to_owned())?;
            if !cache.is_empty() {
                patch.cache_file = Some(PathBuf::from(cache));
            }
        }
    }
    Ok(patch)
}

fn watcher_loop(inner: &Arc<Inner>, rx: std::sync::mpsc::Receiver<TopicEvent>) {
    // 阻塞等待生命周期事件：无事件不醒，停机由注销订阅触发 `Disconnected`。
    while let Ok(event) = rx.recv() {
        match event {
            TopicEvent::Activated(topic) if topic == TOPIC => {
                {
                    let mut sched = inner.schedule.lock().expect("weather schedule lock poisoned");
                    sched.subscribed = true;
                    inner.cv.notify_all();
                }
                inner.publish();
            }
            TopicEvent::Deactivated(topic) if topic == TOPIC => {
                let mut sched = inner.schedule.lock().expect("weather schedule lock poisoned");
                sched.subscribed = false;
                inner.cv.notify_all();
            }
            _ => {}
        }
    }
}

fn worker_loop(inner: &Arc<Inner>) {
    loop {
        {
            let mut sched = inner.schedule.lock().expect("weather schedule lock poisoned");
            loop {
                if inner.stop.load(Ordering::SeqCst) {
                    return;
                }
                if !sched.subscribed {
                    sched = inner.cv.wait(sched).expect("weather condvar poisoned");
                    continue;
                }
                match inner.next_due() {
                    None => {
                        sched = inner.cv.wait(sched).expect("weather condvar poisoned");
                    }
                    Some(due) => {
                        let now = Instant::now();
                        if due > now {
                            let (guard, _) = inner
                                .cv
                                .wait_timeout(sched, due - now)
                                .expect("weather condvar poisoned");
                            sched = guard;
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        inner.tick();
    }
}

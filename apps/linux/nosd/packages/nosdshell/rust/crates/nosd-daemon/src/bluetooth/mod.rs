#![forbid(unsafe_code)]

//! nosd-daemon 原生蓝牙域。
//!
//! 通过 zbus 直连 `org.bluez`（ObjectManager + 原生 Agent1），用纯 Safe Rust
//! 读写 `/dev/rfkill` 解锁蓝牙；不调用 `bluetoothctl` / `rfkill` 子进程，
//! 也不做轮询。无 System D-Bus 或 `org.bluez` 时只发布静态降级快照。

pub mod agent;
pub mod dbus;
pub mod model;
pub mod rfkill;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

use nosd_protocol::{Call, Reply, Value};
use zbus::Connection;

use crate::hub::{Hub, SharedHub};
use crate::rpc::{error_reply, ok_reply};
use self::agent::{PinBroker, PinObserver};
use self::model::{
    dedupe_devices, diff_devices, diff_fields, normalize_address, sort_devices, AdapterState,
    DeviceRow, TOPIC_DEVICES, TOPIC_STATE,
};

pub(crate) const BLUEZ_SERVICE: &str = "org.bluez";
pub(crate) const UNAVAILABLE_ERROR: &str = "bluetooth unavailable: org.bluez is not running";

pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// 蓝牙模块配置。默认连接 System D-Bus，路径遵循 XDG 约定。
#[derive(Clone)]
pub struct BluetoothOptions {
    pub system_bus_address: Option<String>,
    pub rfkill_path: PathBuf,
    pub cache_path: PathBuf,
    pub pin_timeout: Duration,
    pub connect_attempts: usize,
    pub connect_retry_interval: Duration,
    pub log_sink: Option<LogSink>,
}

impl Default for BluetoothOptions {
    fn default() -> Self {
        Self {
            system_bus_address: None,
            rfkill_path: PathBuf::from(rfkill::DEFAULT_RFKILL_PATH),
            cache_path: default_cache_path(),
            pin_timeout: agent::PIN_TIMEOUT,
            connect_attempts: dbus::DEFAULT_CONNECT_ATTEMPTS,
            connect_retry_interval: dbus::DEFAULT_CONNECT_RETRY_INTERVAL,
            log_sink: None,
        }
    }
}

/// 初始化阶段（供独立测试入口与嵌入方等待降级/就绪判定）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitPhase {
    Pending,
    Ready,
    Unavailable,
}

struct InitGate {
    phase: Mutex<InitPhase>,
    condvar: Condvar,
}

impl InitGate {
    fn new() -> Self {
        Self {
            phase: Mutex::new(InitPhase::Pending),
            condvar: Condvar::new(),
        }
    }

    fn set(&self, phase: InitPhase) {
        let mut current = self.phase.lock().expect("init gate lock poisoned");
        *current = phase;
        self.condvar.notify_all();
    }

    fn wait(&self, timeout: Duration) -> InitPhase {
        let deadline = std::time::Instant::now() + timeout;
        let mut current = self.phase.lock().expect("init gate lock poisoned");
        while *current == InitPhase::Pending {
            let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            let (guard, result) = self
                .condvar
                .wait_timeout(current, remaining)
                .expect("init gate condvar poisoned");
            current = guard;
            if result.timed_out() {
                break;
            }
        }
        *current
    }
}

/// 启动句柄：可等待初始化完成，或用于查询后端状态。
#[derive(Clone)]
pub struct BluetoothHandle {
    service: Arc<CoreService>,
    init: Arc<InitGate>,
}

impl BluetoothHandle {
    pub fn wait_initialized(&self, timeout: Duration) -> InitPhase {
        self.init.wait(timeout)
    }

    pub fn phase(&self) -> InitPhase {
        *self.init.phase.lock().expect("init gate lock poisoned")
    }

    pub fn is_available(&self) -> bool {
        self.service.ensure_ready().is_ok()
    }
}

/// 沿用原前端的 `$XDG_CACHE_HOME/nosdshell/bluetooth_devices.json` 缓存位置。
pub fn cache_path_from(xdg_cache_home: Option<&str>, home: Option<&str>) -> PathBuf {
    let base = xdg_cache_home
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|value| !value.trim().is_empty())
                .map(|value| PathBuf::from(value).join(".cache"))
        })
        .unwrap_or_else(|| env::temp_dir().join("nosd-cache"));
    base.join("nosdshell").join("bluetooth_devices.json")
}

pub fn default_cache_path() -> PathBuf {
    let xdg = env::var("XDG_CACHE_HOME").ok();
    let home = env::var("HOME").ok();
    cache_path_from(xdg.as_deref(), home.as_deref())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoConnectEntry {
    pub auto_connect: bool,
    pub device_name: String,
}

/// 每设备自动重连偏好，读写格式兼容原 Qt JsonAdapter：
/// `{"autoConnectSettings":{"AA:BB:..":{"autoConnect":true,"deviceName":"..."}}}`。
#[derive(Clone, Debug)]
pub struct AutoConnectStore {
    path: PathBuf,
    entries: BTreeMap<String, AutoConnectEntry>,
}

impl AutoConnectStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            entries: BTreeMap::new(),
        }
    }

    pub fn load(path: PathBuf) -> Self {
        let mut store = Self::new(path);
        let Ok(text) = fs::read_to_string(&store.path) else {
            return store;
        };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else {
            return store;
        };
        let Some(settings) = root
            .get("autoConnectSettings")
            .and_then(|value| value.as_object())
        else {
            return store;
        };
        for (address, value) in settings {
            let Some(object) = value.as_object() else {
                continue;
            };
            let auto_connect = object
                .get("autoConnect")
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            let device_name = object
                .get("deviceName")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_owned();
            let address = normalize_address(address);
            if !address.is_empty() {
                store.entries.insert(
                    address,
                    AutoConnectEntry {
                        auto_connect,
                        device_name,
                    },
                );
            }
        }
        store
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_enabled(&self, address: &str) -> bool {
        self.entries
            .get(&normalize_address(address))
            .map(|entry| entry.auto_connect)
            .unwrap_or(false)
    }

    pub fn set(&mut self, address: &str, enabled: bool, device_name: &str) {
        let address = normalize_address(address);
        if address.is_empty() {
            return;
        }
        if enabled {
            self.entries.insert(
                address,
                AutoConnectEntry {
                    auto_connect: true,
                    device_name: device_name.to_owned(),
                },
            );
        } else {
            self.entries.remove(&address);
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let mut settings = serde_json::Map::new();
        for (address, entry) in &self.entries {
            let mut object = serde_json::Map::new();
            object.insert(
                "autoConnect".to_owned(),
                serde_json::Value::Bool(entry.auto_connect),
            );
            object.insert(
                "deviceName".to_owned(),
                serde_json::Value::String(entry.device_name.clone()),
            );
            settings.insert(address.clone(), serde_json::Value::Object(object));
        }
        let mut root = serde_json::Map::new();
        root.insert(
            "autoConnectSettings".to_owned(),
            serde_json::Value::Object(settings),
        );
        let text = serde_json::to_string_pretty(&serde_json::Value::Object(root))
            .map_err(|err| io::Error::new(io::ErrorKind::Other, err))?;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{text}\n"))?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

pub(crate) struct ServiceState {
    pub(crate) bluez_ready: bool,
    pub(crate) adapter: AdapterState,
    pub(crate) adapter_path: Option<String>,
    pub(crate) devices: Vec<DeviceRow>,
    pub(crate) autoconnect: AutoConnectStore,
    pub(crate) discovery: dbus::DiscoveryOwners,
    state_rev: u64,
    devices_rev: u64,
}

pub(crate) struct CoreService {
    hub: Weak<Hub>,
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) options: BluetoothOptions,
    pub(crate) state: Mutex<ServiceState>,
    broker: OnceLock<Arc<PinBroker>>,
    connection: OnceLock<Connection>,
}

impl CoreService {
    fn new(hub: Weak<Hub>, runtime: tokio::runtime::Handle, options: BluetoothOptions) -> Self {
        let autoconnect = AutoConnectStore::load(options.cache_path.clone());
        Self {
            hub,
            runtime,
            options,
            state: Mutex::new(ServiceState {
                bluez_ready: false,
                adapter: AdapterState::default(),
                adapter_path: None,
                devices: Vec::new(),
                autoconnect,
                discovery: dbus::DiscoveryOwners::default(),
                state_rev: 0,
                devices_rev: 0,
            }),
            broker: OnceLock::new(),
            connection: OnceLock::new(),
        }
    }

    fn publish_initial_snapshots(&self) {
        let mut state = self.state.lock().expect("bluetooth state lock poisoned");
        state.state_rev = 1;
        state.devices_rev = 1;
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        hub.publish_snapshot(TOPIC_STATE, state.state_rev, state.adapter.to_value());
        hub.publish_snapshot(
            TOPIC_DEVICES,
            state.devices_rev,
            Value::object([("rows", Value::Array(Vec::new()))]),
        );
    }

    pub(crate) fn mutate<R>(&self, f: impl FnOnce(&mut ServiceState) -> R) -> R {
        let mut state = self.state.lock().expect("bluetooth state lock poisoned");
        let old_adapter = state.adapter.clone();
        let old_devices = state.devices.clone();
        let result = f(&mut state);

        let mut devices = dedupe_devices(std::mem::take(&mut state.devices));
        sort_devices(&mut devices);
        state.devices = devices;
        state.adapter.connected_count =
            state.devices.iter().filter(|row| row.connected).count() as u64;

        let new_adapter = state.adapter.clone();
        let new_devices = state.devices.clone();
        if let Some(hub) = self.hub.upgrade() {
            if let Some(fields) = diff_fields(&old_adapter.to_value(), &new_adapter.to_value()) {
                state.state_rev += 1;
                let _ = hub.publish_patch(TOPIC_STATE, state.state_rev, fields);
            }
            let ops = diff_devices(&old_devices, &new_devices);
            if !ops.is_empty() {
                state.devices_rev += 1;
                let _ = hub.publish_list_delta(TOPIC_DEVICES, state.devices_rev, ops);
            }
        }
        result
    }

    pub(crate) fn broker(&self) -> Option<&Arc<PinBroker>> {
        self.broker.get()
    }

    pub(crate) fn install_connection(&self, connection: Connection) {
        let _ = self.connection.set(connection);
    }

    pub(crate) fn connection(&self) -> Option<Connection> {
        self.connection.get().cloned()
    }

    pub(crate) fn adapter_path(&self) -> Option<String> {
        self.state
            .lock()
            .expect("bluetooth state lock poisoned")
            .adapter_path
            .clone()
    }

    pub(crate) fn device_path(&self, address: &str) -> Option<String> {
        let address = normalize_address(address);
        let state = self.state.lock().expect("bluetooth state lock poisoned");
        state
            .devices
            .iter()
            .find(|row| row.address == address)
            .map(|row| row.path.clone())
            .filter(|path| !path.is_empty())
    }

    pub(crate) fn ensure_ready(&self) -> Result<(), String> {
        let state = self.state.lock().expect("bluetooth state lock poisoned");
        if state.bluez_ready && self.connection.get().is_some() {
            Ok(())
        } else {
            Err(UNAVAILABLE_ERROR.to_owned())
        }
    }

    pub(crate) fn set_last_error(&self, message: String) {
        self.mutate(|state| {
            state.adapter.last_error = message;
        });
    }

    pub(crate) fn log_info(&self, message: &str) {
        if let Some(sink) = &self.options.log_sink {
            sink(message);
        } else {
            eprintln!("[bluetooth] {message}");
        }
    }

    /// 无 System D-Bus / 无 org.bluez 时唯一的 info 日志；不改已发布的静态快照。
    pub(crate) fn mark_unavailable(&self, reason: &str) {
        self.log_info(&format!("unavailable: {reason}"));
    }

    pub(crate) fn resolve_device_for_agent(&self, path: &str) -> (String, String) {
        let state = self.state.lock().expect("bluetooth state lock poisoned");
        if let Some(row) = state.devices.iter().find(|row| row.path == path) {
            return (row.address.clone(), row.display_name().to_owned());
        }
        drop(state);
        let address = model::address_from_path(path).unwrap_or_default();
        (address.clone(), address)
    }

    /// 飞行模式由网络域发布在 `network.state`；蓝牙不能借 set_enabled 绕过。
    pub(crate) fn airplane_mode_enabled(&self) -> bool {
        self.hub
            .upgrade()
            .and_then(|hub| hub.cached_state("network.state"))
            .map(|(_, state)| state.get("airplaneModeEnabled") == Some(&Value::Bool(true)))
            .unwrap_or(false)
    }

    /// 对 autoConnect=true 且已配对、未连接、未阻塞的设备串行发起连接。
    pub(crate) fn trigger_auto_connect(self: &Arc<Self>) {
        if self.airplane_mode_enabled() {
            return;
        }
        let eligible: Vec<String> = {
            let state = self.state.lock().expect("bluetooth state lock poisoned");
            if !state.bluez_ready
                || !state.adapter.available
                || !state.adapter.enabled
                || state.adapter.blocked
            {
                return;
            }
            state
                .devices
                .iter()
                .filter(|row| {
                    row.auto_connect
                        && row.paired
                        && !row.connected
                        && !row.blocked
                        && !row.connecting
                        && !row.pairing
                        && !row.disconnecting
                })
                .map(|row| row.address.clone())
                .collect()
        };
        for address in eligible {
            let _ = dbus::begin_connect(self, &address, true);
        }
    }

    fn set_auto_connect(&self, address: &str, enabled: bool) -> Result<(), String> {
        let address = normalize_address(address);
        if address.is_empty() {
            return Err("argument address must not be empty".to_owned());
        }
        let next_store = {
            let state = self.state.lock().expect("bluetooth state lock poisoned");
            let row = state
                .devices
                .iter()
                .find(|row| row.address == address)
                .ok_or_else(|| format!("unknown bluetooth device: {address}"))?;
            let mut store = state.autoconnect.clone();
            store.set(&address, enabled, row.display_name());
            store
        };
        next_store
            .save()
            .map_err(|err| format!("failed to persist bluetooth_devices.json: {err}"))?;
        self.mutate(|state| {
            state.autoconnect = next_store;
            if let Some(row) = state.devices.iter_mut().find(|row| row.address == address) {
                row.auto_connect = enabled;
            }
        });
        Ok(())
    }
}

struct ServicePinObserver {
    service: Weak<CoreService>,
}

impl PinObserver for ServicePinObserver {
    fn pin_required(&self, address: &str, name: &str) {
        let Some(service) = self.service.upgrade() else {
            return;
        };
        let address = normalize_address(address);
        let name = name.to_owned();
        let state_address = address.clone();
        let state_name = name.clone();
        service.mutate(|state| {
            state.adapter.pin_required = true;
            state.adapter.pin_device_address = state_address;
            state.adapter.pin_device_name = state_name;
        });
        if let Some(hub) = service.hub.upgrade() {
            hub.publish_event(
                TOPIC_STATE,
                "pin_required",
                Value::object([
                    ("address", Value::from(address)),
                    ("name", Value::from(name)),
                ]),
            );
        }
    }

    fn pin_cleared(&self) {
        let Some(service) = self.service.upgrade() else {
            return;
        };
        service.mutate(|state| {
            state.adapter.pin_required = false;
            state.adapter.pin_device_address.clear();
            state.adapter.pin_device_name.clear();
        });
    }
}

/// 启动蓝牙模块：立即发布静态降级快照并注册 `bluetooth.*` RPC，异步连接 BlueZ。
pub fn spawn(hub: SharedHub, runtime: tokio::runtime::Handle) -> BluetoothHandle {
    spawn_with_options(hub, runtime, BluetoothOptions::default())
}

/// 独立测试/嵌入入口：允许注入总线地址、rfkill/cache 路径与日志接收器。
pub fn spawn_for_tests(
    hub: SharedHub,
    runtime: tokio::runtime::Handle,
    options: BluetoothOptions,
) -> BluetoothHandle {
    spawn_with_options(hub, runtime, options)
}

pub fn spawn_with_options(
    hub: SharedHub,
    runtime: tokio::runtime::Handle,
    options: BluetoothOptions,
) -> BluetoothHandle {
    let init = Arc::new(InitGate::new());
    let service = Arc::new(CoreService::new(
        Arc::downgrade(&hub),
        runtime.clone(),
        options,
    ));
    service.publish_initial_snapshots();
    register_rpc(&hub, &service);

    let observer = Arc::new(ServicePinObserver {
        service: Arc::downgrade(&service),
    });
    let broker = Arc::new(PinBroker::new(
        runtime.clone(),
        service.options.pin_timeout,
        observer,
    ));
    let _ = service.broker.set(broker);

    let init_service = Arc::clone(&service);
    let init_gate = Arc::clone(&init);
    runtime.spawn(async move {
        match dbus::init(Arc::clone(&init_service)).await {
            Ok(()) => init_gate.set(InitPhase::Ready),
            Err(reason) => {
                init_service.mark_unavailable(&reason);
                init_gate.set(InitPhase::Unavailable);
            }
        }
    });

    BluetoothHandle { service, init }
}

fn accepted_result() -> Value {
    Value::object([("accepted", Value::Bool(true))])
}

fn check_args(call: &Call) -> Result<(), String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn arg_bool(call: &Call, key: &str) -> Result<bool, String> {
    match call.args.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("argument {key} must be a boolean")),
        None => Err(format!("missing argument: {key}")),
    }
}

fn arg_text(call: &Call, key: &str) -> Result<String, String> {
    match call.args.get(key) {
        Some(Value::Text(value)) => Ok(value.clone()),
        Some(_) => Err(format!("argument {key} must be text")),
        None => Err(format!("missing argument: {key}")),
    }
}

fn register<F>(hub: &Hub, service: &Arc<CoreService>, method: &str, handler: F)
where
    F: Fn(&Arc<CoreService>, &Call) -> Reply + Send + Sync + 'static,
{
    let service = Arc::clone(service);
    hub.register_rpc(method, move |call, _ctx| handler(&service, call));
}

fn register_rpc(hub: &Hub, service: &Arc<CoreService>) {
    register(hub, service, "bluetooth.set_enabled", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_bool(call, "enabled"))
            .and_then(|enabled| {
                if enabled && service.airplane_mode_enabled() {
                    return Err("airplane mode is enabled".to_owned());
                }
                service.ensure_ready()?;
                dbus::spawn_set_enabled(Arc::clone(service), enabled);
                Ok(())
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(
        hub,
        service,
        "bluetooth.set_discoverable",
        |service, call| {
            let result = check_args(call)
                .and_then(|()| arg_bool(call, "enabled"))
                .and_then(|enabled| {
                    service.ensure_ready()?;
                    dbus::spawn_set_discoverable(Arc::clone(service), enabled);
                    Ok(())
                });
            match result {
                Ok(()) => ok_reply(call, accepted_result()),
                Err(err) => error_reply(call, err),
            }
        },
    );
    register(
        hub,
        service,
        "bluetooth.start_discovery",
        |service, call| {
            let result = check_args(call)
                .and_then(|()| arg_text(call, "owner"))
                .and_then(|owner| {
                    service.ensure_ready()?;
                    dbus::start_discovery(service, owner)
                });
            match result {
                Ok(()) => ok_reply(call, accepted_result()),
                Err(err) => error_reply(call, err),
            }
        },
    );
    register(
        hub,
        service,
        "bluetooth.stop_discovery",
        |service, call| {
            let result = check_args(call)
                .and_then(|()| arg_text(call, "owner"))
                .and_then(|owner| {
                    service.ensure_ready()?;
                    dbus::stop_discovery(service, owner)
                });
            match result {
                Ok(()) => ok_reply(call, accepted_result()),
                Err(err) => error_reply(call, err),
            }
        },
    );
    register(hub, service, "bluetooth.connect", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                service.ensure_ready()?;
                dbus::begin_connect(service, &address, true)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.disconnect", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                service.ensure_ready()?;
                dbus::begin_disconnect(service, &address)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.pair", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                service.ensure_ready()?;
                dbus::begin_pair(service, &address)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.cancel_pair", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                service.ensure_ready()?;
                dbus::cancel_pair(service, &address)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.submit_pin", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                let pin = arg_text(call, "pin")?;
                service.ensure_ready()?;
                let broker = service
                    .broker()
                    .ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
                broker.submit_pin(&address, pin)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.forget", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                service.ensure_ready()?;
                dbus::begin_forget(service, &address)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.set_trusted", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                let trusted = arg_bool(call, "trusted")?;
                service.ensure_ready()?;
                dbus::begin_set_trusted(service, &address, trusted)
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
    register(hub, service, "bluetooth.set_auto_connect", |service, call| {
        let result = check_args(call)
            .and_then(|()| arg_text(call, "address"))
            .and_then(|address| {
                let enabled = arg_bool(call, "enabled")?;
                service.ensure_ready()?;
                service.set_auto_connect(&address, enabled)?;
                if enabled {
                    service.trigger_auto_connect();
                }
                Ok(())
            });
        match result {
            Ok(()) => ok_reply(call, accepted_result()),
            Err(err) => error_reply(call, err),
        }
    });
}

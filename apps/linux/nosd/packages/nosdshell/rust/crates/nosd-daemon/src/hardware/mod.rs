//! 原生硬件、电源与内置 UDisks2 存储模块。
//!
//! 系统总线（UPower / PowerProfiles / login1 / UDisks2）全部通过 zbus 直接访问；
//! 服务缺失或无 System D-Bus 时发布 `available: false` 的静态快照并保持静默。

pub mod backlight;
pub mod host;
pub mod lockkeys;
pub mod power;
pub mod storage;

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use nosd_protocol::{Call, Value};

use crate::hub::SharedHub;

pub const TOPIC_BRIGHTNESS: &str = "hardware.brightness";
pub const TOPIC_LOCKKEYS: &str = "hardware.lockkeys";
pub const TOPIC_BATTERY: &str = "hardware.battery";
pub const TOPIC_POWER_PROFILE: &str = "hardware.power_profile";
pub const TOPIC_INHIBIT: &str = "hardware.inhibit";
pub const TOPIC_HOST: &str = "hardware.host";
pub const TOPIC_STORAGE: &str = "hardware.storage";

/// D-Bus `a{sv}` 属性的统一表示。
pub type DbusProps = HashMap<String, zbus::zvariant::OwnedValue>;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(750);
const METHOD_TIMEOUT: Duration = Duration::from_millis(1500);

/// 硬件模块的根路径与总线注入点（便于测试假 sysfs / 无总线降级）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareOptions {
    pub sys_root: PathBuf,
    pub etc_root: PathBuf,
    pub proc_root: PathBuf,
    /// 覆盖 System D-Bus 地址；`None` 使用默认系统总线。
    pub system_bus: Option<String>,
}

impl Default for HardwareOptions {
    fn default() -> Self {
        Self {
            sys_root: PathBuf::from("/sys"),
            etc_root: PathBuf::from("/etc"),
            proc_root: PathBuf::from("/proc"),
            system_bus: None,
        }
    }
}

/// 硬件模块句柄：仅持有关停信号；`start_with_options` 额外持有自建 runtime。
pub struct HardwareHandle {
    runtime: Option<tokio::runtime::Runtime>,
    shutdown: tokio::sync::watch::Sender<bool>,
}

impl Drop for HardwareHandle {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(200));
        }
    }
}

/// 以默认路径与默认 System D-Bus 启动全部硬件域。
pub fn start(hub: SharedHub) -> HardwareHandle {
    start_with_options(hub, HardwareOptions::default())
}

/// 使用注入的根路径 / 总线地址启动全部硬件域（独立单测使用自建 runtime）。
pub fn start_with_options(hub: SharedHub, options: HardwareOptions) -> HardwareHandle {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("nosd-hardware")
        .enable_time()
        .build()
        .ok();
    let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
    let handle = runtime.as_ref().map(|rt| rt.handle().clone());
    start_services(&hub, &options, handle, shutdown_rx);
    HardwareHandle { runtime, shutdown }
}

/// 复用宿主的 tokio Runtime 启动全部硬件域，不额外创建 runtime。
pub fn start_with_runtime(
    hub: SharedHub,
    runtime: tokio::runtime::Handle,
    options: HardwareOptions,
) -> HardwareHandle {
    let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
    start_services(&hub, &options, Some(runtime), shutdown_rx);
    HardwareHandle {
        runtime: None,
        shutdown,
    }
}

fn start_services(
    hub: &SharedHub,
    options: &HardwareOptions,
    runtime: Option<tokio::runtime::Handle>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    backlight::start(hub, options);
    lockkeys::start(hub, options, runtime.clone(), shutdown_rx.clone());
    power::start(hub, options, runtime.clone(), shutdown_rx.clone());
    host::start(hub, options);
    storage::start(hub, options, runtime, shutdown_rx);
}

/// 每个 topic 的增量发布器：维护 rev 与上一份完整状态，只发变化字段。
pub(crate) struct TopicState {
    hub: SharedHub,
    topic: &'static str,
    rev: u64,
    value: Value,
}

impl TopicState {
    pub(crate) fn new(hub: &SharedHub, topic: &'static str) -> Self {
        Self {
            hub: hub.clone(),
            topic,
            rev: 0,
            value: Value::Map(Vec::new()),
        }
    }

    pub(crate) fn update(&mut self, next: Value) {
        if self.value == next {
            return;
        }
        if self.rev == 0 {
            self.rev = 1;
            self.hub.publish_snapshot(self.topic, self.rev, next.clone());
        } else {
            let fields = changed_fields(&self.value, &next);
            if !matches!(&fields, Value::Map(entries) if entries.is_empty()) {
                self.rev += 1;
                let _ = self.hub.publish_patch(self.topic, self.rev, fields);
            }
        }
        self.value = next;
    }
}

/// 提取 next 中相对 prev 发生变化的顶层字段。
pub(crate) fn changed_fields(prev: &Value, next: &Value) -> Value {
    let mut entries = Vec::new();
    if let Value::Map(next_entries) = next {
        for (key, value) in next_entries {
            let changed = match key {
                Value::Text(name) => prev.get(name) != Some(value),
                _ => true,
            };
            if changed {
                entries.push((key.clone(), value.clone()));
            }
        }
    }
    Value::Map(entries)
}

pub(crate) fn check_args(call: &Call) -> Result<(), String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

pub(crate) fn arg_text<'a>(call: &'a Call, key: &str) -> Result<&'a str, String> {
    match call.args.get(key) {
        Some(Value::Text(text)) => Ok(text.as_str()),
        Some(_) => Err(format!("argument {key} must be text")),
        None => Err(format!("missing argument: {key}")),
    }
}

pub(crate) fn opt_text<'a>(call: &'a Call, key: &str) -> Result<Option<&'a str>, String> {
    match call.args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(format!("argument {key} must be text")),
    }
}

fn value_to_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Float(number) => Some(*number),
        Value::Unsigned(number) => Some(*number as f64),
        Value::Negative(number) => Some(-1.0 - (*number as f64)),
        _ => None,
    }
}

pub(crate) fn arg_f64(call: &Call, key: &str) -> Result<f64, String> {
    match call.args.get(key) {
        Some(value) => match value_to_f64(value) {
            Some(number) if number.is_finite() => Ok(number),
            Some(_) => Err(format!("argument {key} must be finite")),
            None => Err(format!("argument {key} must be a number")),
        },
        None => Err(format!("missing argument: {key}")),
    }
}

pub(crate) fn opt_f64(call: &Call, key: &str) -> Result<Option<f64>, String> {
    match call.args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value_to_f64(value) {
            Some(number) if number.is_finite() => Ok(Some(number)),
            Some(_) => Err(format!("argument {key} must be finite")),
            None => Err(format!("argument {key} must be a number")),
        },
    }
}

pub(crate) fn arg_bool(call: &Call, key: &str) -> Result<bool, String> {
    match call.args.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("argument {key} must be a bool")),
        None => Err(format!("missing argument: {key}")),
    }
}

pub(crate) async fn wait_shutdown(rx: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        let done = *rx.borrow();
        if done {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

/// 不引入直接 futures-util 依赖的 Stream 取下一项辅助。
pub(crate) async fn next_stream<S>(stream: &mut Pin<Box<S>>) -> Option<S::Item>
where
    S: zbus::export::futures_core::Stream + ?Sized,
{
    std::future::poll_fn(|cx| zbus::export::futures_core::Stream::poll_next(stream.as_mut(), cx))
        .await
}

pub(crate) fn connect_system_blocking(
    address: Option<&str>,
) -> Result<zbus::blocking::Connection, String> {
    let builder = match address {
        Some(addr) => zbus::blocking::connection::Builder::address(addr),
        None => zbus::blocking::connection::Builder::system(),
    }
    .map_err(|err| err.to_string())?;
    builder
        .method_timeout(METHOD_TIMEOUT)
        .build()
        .map_err(|err| err.to_string())
}

pub(crate) async fn connect_system_async(
    address: Option<&str>,
) -> Result<zbus::Connection, String> {
    let builder = match address {
        Some(addr) => zbus::connection::Builder::address(addr),
        None => zbus::connection::Builder::system(),
    }
    .map_err(|err| err.to_string())?;
    let build = builder.method_timeout(METHOD_TIMEOUT).build();
    tokio::time::timeout(CONNECT_TIMEOUT, build)
        .await
        .map_err(|_| "system bus connect timed out".to_owned())?
        .map_err(|err| err.to_string())
}

pub(crate) async fn name_has_owner_async(conn: &zbus::Connection, name: &str) -> bool {
    match conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .await
    {
        Ok(message) => message.body().deserialize::<bool>().unwrap_or(false),
        Err(_) => false,
    }
}

pub(crate) fn name_has_owner_blocking(conn: &zbus::blocking::Connection, name: &str) -> bool {
    match conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(name,),
    ) {
        Ok(message) => message.body().deserialize::<bool>().unwrap_or(false),
        Err(_) => false,
    }
}

pub(crate) async fn get_all_async(
    conn: &zbus::Connection,
    destination: &str,
    path: &str,
    interface: &str,
) -> Result<DbusProps, String> {
    let message = conn
        .call_method(
            Some(destination),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(interface,),
        )
        .await
        .map_err(|err| err.to_string())?;
    message
        .body()
        .deserialize::<DbusProps>()
        .map_err(|err| err.to_string())
}

pub(crate) fn get_all_blocking(
    conn: &zbus::blocking::Connection,
    destination: &str,
    path: &str,
    interface: &str,
) -> Result<DbusProps, String> {
    let message = conn
        .call_method(
            Some(destination),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(interface,),
        )
        .map_err(|err| err.to_string())?;
    message
        .body()
        .deserialize::<DbusProps>()
        .map_err(|err| err.to_string())
}

pub(crate) fn prop_bool(props: &DbusProps, key: &str) -> Option<bool> {
    props.get(key).and_then(|v| bool::try_from(v).ok())
}

pub(crate) fn prop_u32(props: &DbusProps, key: &str) -> Option<u32> {
    let value = props.get(key)?;
    u32::try_from(value)
        .ok()
        .or_else(|| u64::try_from(value).ok().and_then(|n| u32::try_from(n).ok()))
        .or_else(|| i64::try_from(value).ok().and_then(|n| u32::try_from(n).ok()))
}

pub(crate) fn prop_u64(props: &DbusProps, key: &str) -> Option<u64> {
    let value = props.get(key)?;
    u64::try_from(value)
        .ok()
        .or_else(|| u32::try_from(value).ok().map(u64::from))
}

pub(crate) fn prop_i64(props: &DbusProps, key: &str) -> Option<i64> {
    let value = props.get(key)?;
    i64::try_from(value)
        .ok()
        .or_else(|| u32::try_from(value).ok().map(i64::from))
        .or_else(|| u64::try_from(value).ok().and_then(|n| i64::try_from(n).ok()))
}

pub(crate) fn prop_f64(props: &DbusProps, key: &str) -> Option<f64> {
    let value = props.get(key)?;
    f64::try_from(value)
        .ok()
        .or_else(|| u64::try_from(value).ok().map(|n| n as f64))
        .or_else(|| i64::try_from(value).ok().map(|n| n as f64))
        .or_else(|| u32::try_from(value).ok().map(f64::from))
}

pub(crate) fn prop_string(props: &DbusProps, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_owned)
}

pub(crate) fn prop_bytes(props: &DbusProps, key: &str) -> Option<Vec<u8>> {
    props
        .get(key)
        .and_then(|v| Vec::<u8>::try_from(v.clone()).ok())
}

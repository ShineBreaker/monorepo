#![forbid(unsafe_code)]

//! BlueZ D-Bus 接入：ObjectManager 快照、信号订阅、Agent1 注册与设备操作。

use std::collections::{BTreeMap, HashMap};
use std::future::poll_fn;
use std::sync::Arc;
use std::time::Duration;

use zbus::export::futures_core::Stream;
use zbus::fdo::ObjectManagerProxy;
use zbus::names::OwnedInterfaceName;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream, Proxy};

use super::agent::{self, BluezAgent};
use super::model::{
    address_from_path, normalize_address, AdapterState, DeviceRow,
};
use super::rfkill;
use super::{CoreService, BLUEZ_SERVICE, UNAVAILABLE_ERROR};

pub const ADAPTER_INTERFACE: &str = "org.bluez.Adapter1";
pub const DEVICE_INTERFACE: &str = "org.bluez.Device1";
pub const BATTERY_INTERFACE: &str = "org.bluez.Battery1";
pub const AGENT_MANAGER_INTERFACE: &str = "org.bluez.AgentManager1";
pub const OBJECT_MANAGER_INTERFACE: &str = "org.freedesktop.DBus.ObjectManager";
pub const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";

pub const DEFAULT_CONNECT_ATTEMPTS: usize = 5;
pub const DEFAULT_CONNECT_RETRY_INTERVAL: Duration = Duration::from_secs(2);
const PROXY_TIMEOUT: Duration = Duration::from_secs(120);
const AGENT_MANAGER_PATH: &str = "/org/bluez";

/// 多 owner 发现引用计数的纯状态机。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoveryAction {
    Start,
    Stop,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoveryOwners {
    owners: std::collections::BTreeSet<String>,
}

impl DiscoveryOwners {
    /// 0->1 返回 Start；1->2 幂等；其他保持 None。
    pub fn start(&mut self, owner: &str) -> DiscoveryAction {
        if owner.is_empty() {
            return DiscoveryAction::None;
        }
        let inserted = self.owners.insert(owner.to_owned());
        if inserted && self.owners.len() == 1 {
            DiscoveryAction::Start
        } else {
            DiscoveryAction::None
        }
    }

    /// 1->0 返回 Stop；2->1 保持；未知 owner 为 no-op。
    pub fn stop(&mut self, owner: &str) -> DiscoveryAction {
        if !self.owners.remove(owner) {
            return DiscoveryAction::None;
        }
        if self.owners.is_empty() {
            DiscoveryAction::Stop
        } else {
            DiscoveryAction::None
        }
    }

    pub fn owner_count(&self) -> usize {
        self.owners.len()
    }

    pub fn is_active(&self) -> bool {
        !self.owners.is_empty()
    }
}

fn prop_bool(props: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    props.get(key).and_then(|value| bool::try_from(value).ok())
}

fn prop_string(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|value| <&str>::try_from(value).ok())
        .map(ToOwned::to_owned)
}

fn prop_i16(props: &HashMap<String, OwnedValue>, key: &str) -> Option<i16> {
    props.get(key).and_then(|value| i16::try_from(value).ok())
}

fn prop_u8(props: &HashMap<String, OwnedValue>, key: &str) -> Option<u8> {
    props.get(key).and_then(|value| u8::try_from(value).ok())
}

fn error_name(err: &zbus::Error) -> Option<String> {
    match err {
        zbus::Error::MethodError(name, _, _) => Some(name.to_string()),
        zbus::Error::FDO(err) => Some(zbus::DBusError::name(err.as_ref()).to_string()),
        _ => None,
    }
}

fn is_error_named(err: &zbus::Error, names: &[&str]) -> bool {
    error_name(err)
        .map(|name| names.iter().any(|candidate| candidate == &name))
        .unwrap_or(false)
}

async fn open_proxy(
    conn: &Connection,
    path: &str,
    interface: &str,
) -> zbus::Result<Proxy<'static>> {
    let object_path = ObjectPath::try_from(path)
        .map_err(|err| zbus::Error::Failure(err.to_string()))?
        .into_owned();
    zbus::proxy::Builder::<Proxy>::new(conn)
        .destination(BLUEZ_SERVICE)?
        .path(object_path)?
        .interface(interface.to_owned())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

async fn call_method_unit(proxy: &Proxy<'_>, method: &str) -> zbus::Result<()> {
    proxy.call_method(method, &()).await.map(|_| ())
}

async fn set_device_bool(
    conn: &Connection,
    path: &str,
    property: &str,
    value: bool,
) -> Result<(), String> {
    let proxy = open_proxy(conn, path, DEVICE_INTERFACE)
        .await
        .map_err(|err| format!("open bluetooth device failed: {err}"))?;
    proxy
        .set_property(property, value)
        .await
        .map_err(|err| format!("set {property}={value} failed: {err}"))
}

fn apply_adapter_props(adapter: &mut AdapterState, props: &HashMap<String, OwnedValue>) {
    if let Some(value) = prop_string(props, "Address") {
        adapter.adapter_address = value;
    }
    if let Some(value) = prop_string(props, "Name") {
        adapter.adapter_name = value;
    } else if adapter.adapter_name.is_empty() {
        if let Some(value) = prop_string(props, "Alias") {
            adapter.adapter_name = value;
        }
    }
    if let Some(value) = prop_bool(props, "Powered") {
        adapter.enabled = value;
    }
    if let Some(value) = prop_bool(props, "Discoverable") {
        adapter.discoverable = value;
    }
    if let Some(value) = prop_bool(props, "Discovering") {
        adapter.scanning_active = value;
    }
    if let Some(value) = prop_bool(props, "Blocked") {
        adapter.blocked = value;
    }
}

fn apply_device_props(row: &mut DeviceRow, props: &HashMap<String, OwnedValue>) {
    if let Some(value) = prop_string(props, "Address") {
        let normalized = normalize_address(&value);
        if !normalized.is_empty() {
            row.address = normalized;
        }
    }
    if let Some(value) = prop_string(props, "Name") {
        row.name = value;
    }
    if let Some(value) = prop_string(props, "Alias") {
        row.alias = value;
    }
    if let Some(value) = prop_string(props, "Icon") {
        row.icon = value;
    }
    if let Some(value) = prop_bool(props, "Paired") {
        row.paired = value;
        if value {
            row.pairing = false;
        }
    }
    if let Some(value) = prop_bool(props, "Trusted") {
        row.trusted = value;
    }
    if let Some(value) = prop_bool(props, "Connected") {
        row.connected = value;
        if value {
            row.connecting = false;
            row.disconnecting = false;
            row.pairing = false;
        } else {
            row.disconnecting = false;
        }
    }
    if let Some(value) = prop_bool(props, "Blocked") {
        row.blocked = value;
    }
    if let Some(value) = prop_i16(props, "RSSI") {
        row.rssi = Some(i64::from(value));
    }
}

fn device_row_from_props(
    path: &str,
    props: &HashMap<String, OwnedValue>,
    autoconnect: &super::AutoConnectStore,
) -> Option<DeviceRow> {
    let address = prop_string(props, "Address")
        .map(|address| normalize_address(&address))
        .filter(|address| !address.is_empty())
        .or_else(|| address_from_path(path))?;
    let mut row = DeviceRow::new(&address, path);
    row.auto_connect = autoconnect.is_enabled(&address);
    apply_device_props(&mut row, props);
    Some(row)
}

fn apply_battery(row: &mut DeviceRow, percentage: u8) {
    row.battery = i64::from(percentage.min(100));
}

/// 注册 Agent1 与默认代理；失败由调用方按非致命错误记录到 lastError。
async fn register_agent_manager(conn: &Connection) -> zbus::Result<()> {
    let proxy = open_proxy(conn, AGENT_MANAGER_PATH, AGENT_MANAGER_INTERFACE).await?;
    let agent_path = OwnedObjectPath::try_from(agent::AGENT_PATH)
        .map_err(|err| zbus::Error::Failure(err.to_string()))?;
    let body = (agent_path.clone(), agent::AGENT_CAPABILITY);
    proxy.call_method("RegisterAgent", &body).await?;
    let body = (agent_path,);
    proxy.call_method("RequestDefaultAgent", &body).await?;
    Ok(())
}

/// 初始化蓝牙域：建立 System D-Bus 连接、订阅信号、拉取 ObjectManager 快照、
/// 注册 Agent1。任何一步失败返回原因，由上层做静态降级。
pub(crate) async fn init(service: Arc<CoreService>) -> Result<(), String> {
    let builder = match service.options.system_bus_address.as_deref() {
        Some(address) => {
            zbus::connection::Builder::address(address).map_err(|err| format!("invalid system bus address: {err}"))?
        }
        None => zbus::connection::Builder::system().map_err(|err| format!("resolve system bus address: {err}"))?,
    };
    let conn = builder
        .method_timeout(PROXY_TIMEOUT)
        .build()
        .await
        .map_err(|err| format!("system bus unavailable: {err}"))?;

    // 先订阅信号再取快照，避免中间的属性变化丢失。
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(BLUEZ_SERVICE)
        .map_err(|err| format!("invalid bluez match rule: {err}"))?
        .build();
    let stream = MessageStream::for_match_rule(rule, &conn, Some(256))
        .await
        .map_err(|err| format!("subscribe bluez signals failed: {err}"))?;

    let object_manager = ObjectManagerProxy::builder(&conn)
        .destination(BLUEZ_SERVICE)
        .map_err(|err| format!("invalid bluez destination: {err}"))?
        .path("/")
        .map_err(|err| format!("invalid object manager path: {err}"))?
        .build()
        .await
        .map_err(|err| format!("org.bluez ObjectManager unavailable: {err}"))?;
    let objects = object_manager
        .get_managed_objects()
        .await
        .map_err(|err| format!("org.bluez unavailable: {err}"))?;

    let broker = service
        .broker()
        .cloned()
        .ok_or_else(|| "pin broker not initialized".to_owned())?;
    let weak_service = Arc::downgrade(&service);
    let resolver: agent::DeviceResolver = Arc::new(move |path: &str| {
        if let Some(service) = weak_service.upgrade() {
            service.resolve_device_for_agent(path)
        } else {
            let address = address_from_path(path).unwrap_or_default();
            (address.clone(), address)
        }
    });
    let agent = BluezAgent::new(broker, resolver);
    conn.object_server()
        .at(agent::AGENT_PATH, agent)
        .await
        .map_err(|err| format!("failed to serve bluetooth agent: {err}"))?;
    let agent_registration_error = register_agent_manager(&conn).await.err();

    let rfkill_blocked = rfkill::bluetooth_blocked_at(&service.options.rfkill_path);
    service.install_connection(conn.clone());
    apply_managed_objects(&service, objects, rfkill_blocked);
    if let Some(err) = agent_registration_error {
        service.set_last_error(format!("bluetooth agent registration failed: {err}"));
    }

    let signal_service = Arc::clone(&service);
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        run_signal_loop(signal_service, conn, stream).await;
    });
    service.trigger_auto_connect();
    Ok(())
}

fn apply_managed_objects(
    service: &Arc<CoreService>,
    objects: zbus::fdo::ManagedObjects,
    rfkill_blocked: bool,
) {
    let mut adapters: BTreeMap<String, HashMap<String, OwnedValue>> = BTreeMap::new();
    let mut devices: BTreeMap<String, (HashMap<String, OwnedValue>, Option<u8>)> = BTreeMap::new();
    for (path, interfaces) in objects {
        let path = path.to_string();
        let mut device_props: Option<HashMap<String, OwnedValue>> = None;
        let mut battery: Option<u8> = None;
        for (name, props) in interfaces {
            match name.as_str() {
                ADAPTER_INTERFACE => {
                    adapters.insert(path.clone(), props);
                }
                DEVICE_INTERFACE => {
                    device_props = Some(props);
                }
                BATTERY_INTERFACE => {
                    battery = prop_u8(&props, "Percentage");
                }
                _ => {}
            }
        }
        if let Some(props) = device_props {
            devices.insert(path, (props, battery));
        }
    }

    let Some((adapter_path, adapter_props)) = adapters.into_iter().next() else {
        service.mutate(|state| {
            state.bluez_ready = true;
        });
        return;
    };

    service.mutate(|state| {
        state.bluez_ready = true;
        state.adapter_path = Some(adapter_path.clone());
        state.adapter = AdapterState {
            available: true,
            ..AdapterState::default()
        };
        apply_adapter_props(&mut state.adapter, &adapter_props);
        state.adapter.blocked = prop_bool(&adapter_props, "Blocked").unwrap_or(rfkill_blocked);
        let store = state.autoconnect.clone();
        state.devices.clear();
        let prefix = format!("{adapter_path}/");
        for (path, (props, battery)) in &devices {
            if !path.starts_with(&prefix) {
                continue;
            }
            let Some(mut row) = device_row_from_props(path, props, &store) else {
                continue;
            };
            if let Some(percentage) = battery {
                apply_battery(&mut row, *percentage);
            }
            state.devices.push(row);
        }
    });
}

fn handle_interfaces_added(
    service: &Arc<CoreService>,
    path: String,
    interfaces: HashMap<OwnedInterfaceName, HashMap<String, OwnedValue>>,
) {
    let mut adapter_props = None;
    let mut device_props = None;
    let mut battery = None;
    for (name, props) in interfaces {
        match name.as_str() {
            ADAPTER_INTERFACE => adapter_props = Some(props),
            DEVICE_INTERFACE => device_props = Some(props),
            BATTERY_INTERFACE => battery = prop_u8(&props, "Percentage"),
            _ => {}
        }
    }
    let mut trigger_auto = false;
    service.mutate(|state| {
        if let Some(props) = adapter_props.as_ref() {
            if state.adapter_path.is_none() || state.adapter_path.as_deref() == Some(path.as_str()) {
                state.adapter_path = Some(path.clone());
                state.adapter.available = true;
                apply_adapter_props(&mut state.adapter, props);
                trigger_auto = true;
            }
        }
        if let Some(props) = device_props.as_ref() {
            let under_adapter = state
                .adapter_path
                .as_ref()
                .map(|adapter| path.starts_with(&format!("{adapter}/")))
                .unwrap_or(true);
            if under_adapter {
                let store = state.autoconnect.clone();
                if let Some(row) = state.devices.iter_mut().find(|row| row.path == path) {
                    apply_device_props(row, props);
                    if let Some(percentage) = battery {
                        apply_battery(row, percentage);
                    }
                    row.auto_connect = store.is_enabled(&row.address);
                } else if let Some(mut row) = device_row_from_props(&path, props, &store) {
                    if let Some(percentage) = battery {
                        apply_battery(&mut row, percentage);
                    }
                    state.devices.push(row);
                }
                trigger_auto = true;
            }
        } else if let Some(percentage) = battery {
            if let Some(row) = state.devices.iter_mut().find(|row| row.path == path) {
                apply_battery(row, percentage);
            }
        }
    });
    if trigger_auto {
        service.trigger_auto_connect();
    }
}

fn handle_interfaces_removed(
    service: &Arc<CoreService>,
    path: String,
    interfaces: Vec<OwnedInterfaceName>,
) {
    let removes_device = interfaces.iter().any(|name| name.as_str() == DEVICE_INTERFACE);
    let removes_battery = interfaces.iter().any(|name| name.as_str() == BATTERY_INTERFACE);
    let removes_adapter = interfaces.iter().any(|name| name.as_str() == ADAPTER_INTERFACE);
    service.mutate(|state| {
        if removes_device {
            state.devices.retain(|row| row.path != path);
        }
        if removes_battery {
            for row in &mut state.devices {
                if row.path == path {
                    row.battery = -1;
                }
            }
        }
        if removes_adapter && state.adapter_path.as_deref() == Some(path.as_str()) {
            state.adapter_path = None;
            state.adapter.available = false;
            state.adapter.enabled = false;
            state.adapter.blocked = false;
            state.adapter.scanning_active = false;
            state.adapter.discoverable = false;
            state.adapter.adapter_address.clear();
            state.adapter.adapter_name.clear();
            let prefix = format!("{path}/");
            state.devices.retain(|row| !row.path.starts_with(&prefix));
        }
    });
}

fn handle_properties_changed(
    service: &Arc<CoreService>,
    path: String,
    interface: String,
    changed: HashMap<String, OwnedValue>,
    invalidated: Vec<String>,
) {
    match interface.as_str() {
        ADAPTER_INTERFACE => {
            let mut trigger_auto = false;
            service.mutate(|state| {
                if state.adapter_path.is_none() {
                    state.adapter_path = Some(path.clone());
                }
                if state.adapter_path.as_deref() != Some(path.as_str()) {
                    return;
                }
                state.adapter.available = true;
                let was_enabled = state.adapter.enabled;
                apply_adapter_props(&mut state.adapter, &changed);
                for key in &invalidated {
                    match key.as_str() {
                        "Powered" => state.adapter.enabled = false,
                        "Discovering" => state.adapter.scanning_active = false,
                        "Discoverable" => state.adapter.discoverable = false,
                        "Blocked" => state.adapter.blocked = false,
                        _ => {}
                    }
                }
                trigger_auto = !was_enabled && state.adapter.enabled;
            });
            if trigger_auto {
                service.trigger_auto_connect();
            }
        }
        DEVICE_INTERFACE => {
            service.mutate(|state| {
                let store = state.autoconnect.clone();
                if let Some(row) = state.devices.iter_mut().find(|row| row.path == path) {
                    apply_device_props(row, &changed);
                    for key in &invalidated {
                        match key.as_str() {
                            "RSSI" => row.rssi = None,
                            "Name" => row.name.clear(),
                            "Alias" => row.alias.clear(),
                            "Icon" => row.icon.clear(),
                            _ => {}
                        }
                    }
                    row.auto_connect = store.is_enabled(&row.address);
                } else if let Some(mut row) = device_row_from_props(&path, &changed, &store) {
                    for key in &invalidated {
                        if key == "RSSI" {
                            row.rssi = None;
                        }
                    }
                    state.devices.push(row);
                }
            });
        }
        BATTERY_INTERFACE => {
            let percentage = prop_u8(&changed, "Percentage");
            let invalidated_percentage = invalidated.iter().any(|key| key == "Percentage");
            service.mutate(|state| {
                if let Some(row) = state.devices.iter_mut().find(|row| row.path == path) {
                    if let Some(percentage) = percentage {
                        apply_battery(row, percentage);
                    } else if invalidated_percentage {
                        row.battery = -1;
                    }
                }
            });
        }
        _ => {}
    }
}

async fn run_signal_loop(service: Arc<CoreService>, connection: Connection, stream: MessageStream) {
    let _connection = connection;
    let mut stream = Box::pin(stream);
    loop {
        let next = poll_fn(|cx| stream.as_mut().poll_next(cx)).await;
        let Some(item) = next else {
            break;
        };
        let Ok(message) = item else {
            break;
        };
        let header = message.header();
        let path = header.path().map(|path| path.to_string());
        let interface = header.interface().map(|name| name.to_string());
        let member = header.member().map(|name| name.to_string());
        match (interface.as_deref(), member.as_deref()) {
            (Some(OBJECT_MANAGER_INTERFACE), Some("InterfacesAdded")) => {
                if let Ok((object_path, interfaces)) = message.body().deserialize::<(
                    OwnedObjectPath,
                    HashMap<OwnedInterfaceName, HashMap<String, OwnedValue>>,
                )>() {
                    handle_interfaces_added(&service, object_path.to_string(), interfaces);
                }
            }
            (Some(OBJECT_MANAGER_INTERFACE), Some("InterfacesRemoved")) => {
                if let Ok((object_path, interfaces)) =
                    message
                        .body()
                        .deserialize::<(OwnedObjectPath, Vec<OwnedInterfaceName>)>()
                {
                    handle_interfaces_removed(&service, object_path.to_string(), interfaces);
                }
            }
            (Some(PROPERTIES_INTERFACE), Some("PropertiesChanged")) => {
                let Some(path) = path else {
                    continue;
                };
                if let Ok((interface, changed, invalidated)) = message.body().deserialize::<(
                    String,
                    HashMap<String, OwnedValue>,
                    Vec<String>,
                )>() {
                    handle_properties_changed(&service, path, interface, changed, invalidated);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn spawn_set_enabled(service: Arc<CoreService>, enabled: bool) {
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        let result = apply_set_enabled(&service, enabled).await;
        if let Err(err) = result {
            service.set_last_error(err);
        }
    });
}

async fn apply_set_enabled(service: &Arc<CoreService>, enabled: bool) -> Result<(), String> {
    if enabled && service.airplane_mode_enabled() {
        return Err("airplane mode is enabled".to_owned());
    }
    let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
    let adapter_path = service
        .adapter_path()
        .ok_or_else(|| "no bluetooth adapter available".to_owned())?;
    if enabled {
        let blocked = {
            let state = service.state.lock().expect("bluetooth state lock poisoned");
            state.adapter.blocked
        };
        if blocked {
            let rfkill_path = service.options.rfkill_path.clone();
            match rfkill::soft_unblock_bluetooth_at(&rfkill_path) {
                Ok(true) => {
                    let still_blocked = rfkill::bluetooth_blocked_at(&rfkill_path);
                    service.mutate(|state| {
                        state.adapter.blocked = still_blocked;
                    });
                    if still_blocked {
                        return Err("bluetooth is still rfkill-blocked".to_owned());
                    }
                }
                Ok(false) => {
                    let still_blocked = rfkill::bluetooth_blocked_at(&rfkill_path);
                    service.mutate(|state| {
                        state.adapter.blocked = still_blocked;
                    });
                    if still_blocked {
                        return Err(
                            "bluetooth is rfkill-blocked and /dev/rfkill is unavailable".to_owned()
                        );
                    }
                }
                Err(err) => {
                    return Err(format!("failed to unblock bluetooth via rfkill: {err}"));
                }
            }
        }
    }
    let proxy = open_proxy(&conn, &adapter_path, ADAPTER_INTERFACE)
        .await
        .map_err(|err| format!("open bluetooth adapter failed: {err}"))?;
    proxy
        .set_property("Powered", enabled)
        .await
        .map_err(|err| format!("failed to set adapter powered={enabled}: {err}"))?;
    service.mutate(|state| {
        state.adapter.enabled = enabled;
        state.adapter.last_error.clear();
    });
    if enabled {
        service.trigger_auto_connect();
    }
    Ok(())
}

pub(crate) fn spawn_set_discoverable(service: Arc<CoreService>, enabled: bool) {
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        let result = async {
            let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
            let adapter_path = service
                .adapter_path()
                .ok_or_else(|| "no bluetooth adapter available".to_owned())?;
            let proxy = open_proxy(&conn, &adapter_path, ADAPTER_INTERFACE)
                .await
                .map_err(|err| format!("open bluetooth adapter failed: {err}"))?;
            proxy
                .set_property("Discoverable", enabled)
                .await
                .map_err(|err| format!("failed to set adapter discoverable={enabled}: {err}"))?;
            service.mutate(|state| {
                state.adapter.discoverable = enabled;
            });
            Ok::<(), String>(())
        }
        .await;
        if let Err(err) = result {
            service.set_last_error(err);
        }
    });
}

fn spawn_adapter_call(service: Arc<CoreService>, method: &'static str) {
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        let result = async {
            let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
            let adapter_path = service
                .adapter_path()
                .ok_or_else(|| "no bluetooth adapter available".to_owned())?;
            let proxy = open_proxy(&conn, &adapter_path, ADAPTER_INTERFACE)
                .await
                .map_err(|err| format!("open bluetooth adapter failed: {err}"))?;
            call_method_unit(&proxy, method)
                .await
                .map_err(|err| format!("{method} failed: {err}"))
        }
        .await;
        match result {
            Ok(()) => {}
            Err(err) if method == "StartDiscovery" && is_error_named_text(&err, "InProgress") => {}
            Err(err) if method == "StopDiscovery" && is_error_named_text(&err, "NotReady") => {}
            Err(err) => {
                if method == "StartDiscovery" {
                    service.mutate(|state| {
                        state.adapter.scanning_active = false;
                    });
                }
                service.set_last_error(err);
            }
        }
    });
}

fn is_error_named_text(message: &str, name: &str) -> bool {
    message.contains(&format!("org.bluez.Error.{name}"))
}

pub(crate) fn start_discovery(service: &Arc<CoreService>, owner: String) -> Result<(), String> {
    if owner.is_empty() {
        return Err("argument owner must not be empty".to_owned());
    }
    let action = service.mutate(|state| {
        let action = state.discovery.start(&owner);
        if action == DiscoveryAction::Start {
            state.adapter.scanning_active = true;
            state.adapter.last_error.clear();
        }
        action
    });
    if action == DiscoveryAction::Start {
        spawn_adapter_call(Arc::clone(service), "StartDiscovery");
    }
    Ok(())
}

pub(crate) fn stop_discovery(service: &Arc<CoreService>, owner: String) -> Result<(), String> {
    let action = service.mutate(|state| {
        let action = state.discovery.stop(&owner);
        if action == DiscoveryAction::Stop {
            state.adapter.scanning_active = false;
        }
        action
    });
    if action == DiscoveryAction::Stop {
        spawn_adapter_call(Arc::clone(service), "StopDiscovery");
    }
    Ok(())
}

fn pause_discovery_for_pair(service: &Arc<CoreService>) -> bool {
    let should_stop = service.mutate(|state| {
        if state.adapter.scanning_active && state.discovery.owner_count() > 0 {
            state.adapter.scanning_active = false;
            true
        } else {
            false
        }
    });
    if should_stop {
        spawn_adapter_call(Arc::clone(service), "StopDiscovery");
    }
    should_stop
}

fn restore_discovery_after_pair(service: &Arc<CoreService>, was_running: bool) {
    if !was_running {
        return;
    }
    let should_start = service.mutate(|state| {
        if state.discovery.owner_count() > 0 {
            state.adapter.scanning_active = true;
            true
        } else {
            false
        }
    });
    if should_start {
        spawn_adapter_call(Arc::clone(service), "StartDiscovery");
    }
}

pub(crate) fn begin_connect(
    service: &Arc<CoreService>,
    address: &str,
    trust_first: bool,
) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    let (path, spawn) = service.mutate(|state| {
        let Some(row) = state.devices.iter_mut().find(|row| row.address == address) else {
            return Err(format!("unknown bluetooth device: {address}"));
        };
        if row.path.is_empty() {
            return Err(format!("bluetooth device has no object path: {address}"));
        }
        if row.connecting || row.connected {
            return Ok((row.path.clone(), false));
        }
        row.connecting = true;
        row.disconnecting = false;
        state.adapter.last_error.clear();
        Ok((row.path.clone(), true))
    })?;
    if spawn {
        let service = Arc::clone(service);
        let runtime = service.runtime.clone();
        runtime.spawn(async move {
            let _ = connect_flow(&service, &address, &path, trust_first).await;
        });
    }
    Ok(())
}

async fn connect_flow(
    service: &Arc<CoreService>,
    address: &str,
    path: &str,
    trust_first: bool,
) -> Result<(), String> {
    let result = connect_flow_inner(service, address, path, trust_first).await;
    match &result {
        Ok(()) => {
            service.mutate(|state| {
                if let Some(row) = state.devices.iter_mut().find(|row| row.address == address) {
                    row.connected = true;
                    row.connecting = false;
                    row.disconnecting = false;
                    row.pairing = false;
                }
                state.adapter.last_error.clear();
            });
        }
        Err(err) => {
            let message = format!("failed to connect {address}: {err}");
            service.mutate(|state| {
                if let Some(row) = state.devices.iter_mut().find(|row| row.address == address) {
                    row.connecting = false;
                }
                state.adapter.last_error = message;
            });
        }
    }
    result
}

async fn connect_flow_inner(
    service: &Arc<CoreService>,
    address: &str,
    path: &str,
    trust_first: bool,
) -> Result<(), String> {
    let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
    if trust_first {
        if set_device_bool(&conn, path, "Trusted", true).await.is_ok() {
            service.mutate(|state| {
                if let Some(row) = state.devices.iter_mut().find(|row| row.address == address) {
                    row.trusted = true;
                }
            });
        }
    }
    let proxy = open_proxy(&conn, path, DEVICE_INTERFACE)
        .await
        .map_err(|err| format!("open bluetooth device failed: {err}"))?;
    let attempts = service.options.connect_attempts.max(1);
    let interval = service.options.connect_retry_interval;
    let mut last_error = String::new();
    for attempt in 0..attempts {
        match call_method_unit(&proxy, "Connect").await {
            Ok(()) => return Ok(()),
            Err(err) if is_error_named(&err, &["org.bluez.Error.AlreadyConnected"]) => return Ok(()),
            Err(err) => {
                last_error = err.to_string();
                if attempt + 1 < attempts {
                    tokio::time::sleep(interval).await;
                }
            }
        }
    }
    Err(format!("after {attempts} attempts: {last_error}"))
}

pub(crate) fn begin_disconnect(
    service: &Arc<CoreService>,
    address: &str,
) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    let (path, spawn) = service.mutate(|state| {
        let Some(row) = state.devices.iter_mut().find(|row| row.address == address) else {
            return Err(format!("unknown bluetooth device: {address}"));
        };
        if row.path.is_empty() {
            return Err(format!("bluetooth device has no object path: {address}"));
        }
        if row.disconnecting {
            return Ok((row.path.clone(), false));
        }
        row.disconnecting = true;
        row.connecting = false;
        state.adapter.last_error.clear();
        Ok((row.path.clone(), true))
    })?;
    if spawn {
        let service = Arc::clone(service);
        let runtime = service.runtime.clone();
        runtime.spawn(async move {
            let result = async {
                let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
                let proxy = open_proxy(&conn, &path, DEVICE_INTERFACE)
                    .await
                    .map_err(|err| format!("open bluetooth device failed: {err}"))?;
                match call_method_unit(&proxy, "Disconnect").await {
                    Ok(()) => Ok::<(), String>(()),
                    Err(err)
                        if is_error_named(&err, &["org.bluez.Error.NotConnected"]) =>
                    {
                        Ok(())
                    }
                    Err(err) => Err(format!("failed to disconnect {address}: {err}")),
                }
            }
            .await;
            match result {
                Ok(()) => {
                    service.mutate(|state| {
                        if let Some(row) =
                            state.devices.iter_mut().find(|row| row.address == address)
                        {
                            row.connected = false;
                            row.disconnecting = false;
                            row.connecting = false;
                        }
                        state.adapter.last_error.clear();
                    });
                }
                Err(err) => {
                    service.mutate(|state| {
                        if let Some(row) =
                            state.devices.iter_mut().find(|row| row.address == address)
                        {
                            row.disconnecting = false;
                        }
                        state.adapter.last_error = err;
                    });
                }
            }
        });
    }
    Ok(())
}

pub(crate) fn begin_pair(service: &Arc<CoreService>, address: &str) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    let (path, spawn) = service.mutate(|state| {
        let Some(row) = state.devices.iter_mut().find(|row| row.address == address) else {
            return Err(format!("unknown bluetooth device: {address}"));
        };
        if row.path.is_empty() {
            return Err(format!("bluetooth device has no object path: {address}"));
        }
        if row.pairing {
            return Ok((row.path.clone(), false));
        }
        row.pairing = true;
        row.connecting = false;
        row.disconnecting = false;
        state.adapter.last_error.clear();
        Ok((row.path.clone(), true))
    })?;
    if spawn {
        let paused_discovery = pause_discovery_for_pair(service);
        let service = Arc::clone(service);
        let runtime = service.runtime.clone();
        runtime.spawn(async move {
            let result = pair_flow(&service, &address, &path).await;
            if let Err(err) = result {
                service.mutate(|state| {
                    if let Some(row) = state.devices.iter_mut().find(|row| row.address == address)
                    {
                        row.pairing = false;
                        row.connecting = false;
                    }
                    state.adapter.last_error = err;
                });
            }
            restore_discovery_after_pair(&service, paused_discovery);
        });
    }
    Ok(())
}

async fn pair_flow(
    service: &Arc<CoreService>,
    address: &str,
    path: &str,
) -> Result<(), String> {
    let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
    let proxy = open_proxy(&conn, path, DEVICE_INTERFACE)
        .await
        .map_err(|err| format!("open bluetooth device failed: {err}"))?;
    match call_method_unit(&proxy, "Pair").await {
        Ok(()) => {}
        Err(err)
            if is_error_named(
                &err,
                &["org.bluez.Error.AlreadyExists", "org.bluez.Error.AlreadyPaired"],
            ) => {}
        Err(err) => return Err(format!("pair failed for {address}: {err}")),
    }
    service.mutate(|state| {
        if let Some(row) = state.devices.iter_mut().find(|row| row.address == address) {
            row.paired = true;
            row.pairing = false;
            row.connecting = true;
        }
        state.adapter.last_error.clear();
    });
    connect_flow(service, address, path, true).await
}

pub(crate) fn cancel_pair(service: &Arc<CoreService>, address: &str) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    if let Some(broker) = service.broker() {
        broker.cancel_for(&address);
    }
    let path = service.mutate(|state| {
        let Some(row) = state.devices.iter_mut().find(|row| row.address == address) else {
            return None;
        };
        row.pairing = false;
        if row.path.is_empty() {
            None
        } else {
            Some(row.path.clone())
        }
    });
    if let Some(path) = path {
        let service = Arc::clone(service);
        let runtime = service.runtime.clone();
        runtime.spawn(async move {
            let Some(conn) = service.connection() else {
                return;
            };
            if let Ok(proxy) = open_proxy(&conn, &path, DEVICE_INTERFACE).await {
                let _ = call_method_unit(&proxy, "CancelPairing").await;
            }
        });
    }
    Ok(())
}

pub(crate) fn begin_forget(service: &Arc<CoreService>, address: &str) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    let path = service
        .device_path(&address)
        .ok_or_else(|| format!("unknown bluetooth device: {address}"))?;
    let adapter_path = service
        .adapter_path()
        .ok_or_else(|| "no bluetooth adapter available".to_owned())?;
    let service = Arc::clone(service);
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        let result = async {
            let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
            let _ = set_device_bool(&conn, &path, "Trusted", false).await;
            let adapter_proxy = open_proxy(&conn, &adapter_path, ADAPTER_INTERFACE)
                .await
                .map_err(|err| format!("open bluetooth adapter failed: {err}"))?;
            let device_path = OwnedObjectPath::try_from(path.as_str())
                .map_err(|err| format!("invalid device path: {err}"))?;
            adapter_proxy
                .call_method("RemoveDevice", &(device_path,))
                .await
                .map_err(|err| format!("failed to forget {address}: {err}"))?;
            Ok::<(), String>(())
        }
        .await;
        match result {
            Ok(()) => {
                service.mutate(|state| {
                    state.devices.retain(|row| row.address != address);
                    state.adapter.last_error.clear();
                });
            }
            Err(err) => service.set_last_error(err),
        }
    });
    Ok(())
}

pub(crate) fn begin_set_trusted(
    service: &Arc<CoreService>,
    address: &str,
    trusted: bool,
) -> Result<(), String> {
    let address = normalize_address(address);
    if address.is_empty() {
        return Err("argument address must not be empty".to_owned());
    }
    let path = service
        .device_path(&address)
        .ok_or_else(|| format!("unknown bluetooth device: {address}"))?;
    let service = Arc::clone(service);
    let runtime = service.runtime.clone();
    runtime.spawn(async move {
        let result = async {
            let conn = service.connection().ok_or_else(|| UNAVAILABLE_ERROR.to_owned())?;
            set_device_bool(&conn, &path, "Trusted", trusted).await
        }
        .await;
        match result {
            Ok(()) => {
                service.mutate(|state| {
                    if let Some(row) = state.devices.iter_mut().find(|row| row.address == address)
                    {
                        row.trusted = trusted;
                    }
                });
            }
            Err(err) => service.set_last_error(err),
        }
    });
    Ok(())
}

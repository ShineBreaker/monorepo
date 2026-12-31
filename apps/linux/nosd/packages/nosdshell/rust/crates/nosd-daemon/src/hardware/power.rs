//! 电源域：UPower 电池 / PowerProfiles / login1 防休眠与会话动作。

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use nosd_protocol::{Call, Value};

use crate::hub::SharedHub;
use crate::rpc::{error_reply, ok_reply};

use super::{
    arg_bool, arg_text, check_args, connect_system_async, connect_system_blocking, get_all_async,
    get_all_blocking, name_has_owner_async, name_has_owner_blocking, next_stream, opt_text,
    prop_bool, prop_f64, prop_i64, prop_string, prop_u32, wait_shutdown, DbusProps, HardwareOptions,
    TopicState, TOPIC_BATTERY, TOPIC_INHIBIT, TOPIC_POWER_PROFILE,
};

const UPOWER_SERVICE: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const UPOWER_IFACE: &str = "org.freedesktop.UPower";
const UPOWER_DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";
const DISPLAY_DEVICE_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";

const PROFILE_CANDIDATES: [(&str, &str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
        "org.freedesktop.UPower.PowerProfiles",
    ),
    (
        "net.hadess.PowerProfiles",
        "/net/hadess/PowerProfiles",
        "net.hadess.PowerProfiles",
    ),
];

const LOGIN1_SERVICE: &str = "org.freedesktop.login1";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";
const LOGIN1_MANAGER_IFACE: &str = "org.freedesktop.login1.Manager";
const DEFAULT_INHIBIT_REASON: &str = "User requested";
const DEFAULT_HOLDER: &str = "manual";

// ===== Battery =====

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryDevice {
    pub key: String,
    pub native_path: String,
    pub model: String,
    pub vendor: String,
    pub device_type: u32,
    pub is_present: bool,
    pub percentage: Option<f64>,
    pub state: u32,
    pub time_to_empty: i64,
    pub time_to_full: i64,
    pub energy_rate: f64,
    pub capacity: Option<f64>,
    pub icon_name: String,
}

impl BatteryDevice {
    pub fn from_props(key: &str, props: &DbusProps) -> Self {
        let mut device = Self {
            key: key.to_owned(),
            ..Self::default()
        };
        device.apply_props(props);
        device
    }

    pub fn apply_props(&mut self, props: &DbusProps) {
        if let Some(value) = prop_string(props, "NativePath") {
            self.native_path = value;
        }
        if let Some(value) = prop_string(props, "Model") {
            self.model = value;
        }
        if let Some(value) = prop_string(props, "Vendor") {
            self.vendor = value;
        }
        if let Some(value) = prop_string(props, "IconName") {
            self.icon_name = value;
        }
        if let Some(value) = prop_bool(props, "IsPresent") {
            self.is_present = value;
        }
        if props.contains_key("Percentage") {
            if let Some(value) = prop_f64(props, "Percentage") {
                self.percentage = Some(value);
            }
        }
        if let Some(value) = prop_u32(props, "State") {
            self.state = value;
        }
        if let Some(value) = prop_i64(props, "TimeToEmpty") {
            self.time_to_empty = value;
        }
        if let Some(value) = prop_i64(props, "TimeToFull") {
            self.time_to_full = value;
        }
        if let Some(value) = prop_f64(props, "EnergyRate") {
            self.energy_rate = value;
        }
        if props.contains_key("Capacity") {
            if let Some(value) = prop_f64(props, "Capacity") {
                self.capacity = Some(value);
            }
        }
        if let Some(value) = prop_u32(props, "Type") {
            self.device_type = value;
        }
    }

    pub fn is_laptop_battery(&self) -> bool {
        self.device_type == 2
    }

    pub fn is_ready(&self) -> bool {
        self.is_present && self.percentage.is_some()
    }

    pub fn charging(&self) -> bool {
        self.state == 1
    }

    pub fn state_name(&self) -> &'static str {
        match self.state {
            1 => "charging",
            2 => "discharging",
            3 => "empty",
            4 => "fully-charged",
            5 => "pending-charge",
            6 => "pending-discharge",
            _ => "unknown",
        }
    }

    pub fn to_row(&self) -> Value {
        Value::object([
            ("key", Value::from(self.key.clone())),
            ("nativePath", Value::from(self.native_path.clone())),
            ("model", Value::from(self.model.clone())),
            ("vendor", Value::from(self.vendor.clone())),
            ("type", Value::from(self.device_type)),
            ("isPresent", Value::Bool(self.is_present)),
            ("isReady", Value::Bool(self.is_ready())),
            ("percentage", Value::from(self.percentage.unwrap_or(0.0))),
            ("state", Value::from(self.state)),
            ("stateName", Value::from(self.state_name())),
            ("charging", Value::Bool(self.charging())),
            ("timeToEmpty", Value::from(self.time_to_empty)),
            ("timeToFull", Value::from(self.time_to_full)),
            ("energyRate", Value::from(self.energy_rate)),
            ("iconName", Value::from(self.icon_name.clone())),
            ("changeRate", Value::from(self.energy_rate)),
            ("isLaptopBattery", Value::Bool(self.is_laptop_battery())),
            ("healthSupported", Value::Bool(self.capacity.is_some())),
            ("healthPercentage", Value::from(self.capacity.unwrap_or(0.0))),
        ])
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryManager {
    pub on_battery: bool,
    pub lid_closed: bool,
}

impl BatteryManager {
    pub fn apply_props(&mut self, props: &DbusProps) {
        if let Some(value) = prop_bool(props, "OnBattery") {
            self.on_battery = value;
        }
        if let Some(value) = prop_bool(props, "LidIsClosed") {
            self.lid_closed = value;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatteryModel {
    pub available: bool,
    pub manager: BatteryManager,
    pub display_key: String,
    pub display: BatteryDevice,
    pub devices: BTreeMap<String, BatteryDevice>,
}

impl Default for BatteryModel {
    fn default() -> Self {
        Self {
            available: false,
            manager: BatteryManager::default(),
            display_key: DISPLAY_DEVICE_PATH.to_owned(),
            display: BatteryDevice::default(),
            devices: BTreeMap::new(),
        }
    }
}

impl BatteryModel {
    pub fn unavailable() -> Self {
        Self::default()
    }

    pub fn from_parts(
        manager_props: &DbusProps,
        display_key: &str,
        display_props: &DbusProps,
        devices: &[(String, DbusProps)],
    ) -> Self {
        let mut manager = BatteryManager::default();
        manager.apply_props(manager_props);
        let display = BatteryDevice::from_props(display_key, display_props);
        let mut model = Self {
            available: true,
            manager,
            display_key: display_key.to_owned(),
            display,
            devices: BTreeMap::new(),
        };
        for (key, props) in devices {
            if key == &model.display_key {
                continue;
            }
            let device = BatteryDevice::from_props(key, props);
            if device.device_type == 2 || device.device_type == 0 {
                model.devices.insert(key.clone(), device);
            }
        }
        model
    }

    pub fn apply_manager_props(&mut self, props: &DbusProps) {
        self.manager.apply_props(props);
    }

    pub fn apply_device_props(&mut self, key: &str, props: &DbusProps) {
        if key == self.display_key {
            self.display.apply_props(props);
            return;
        }
        if let Some(device) = self.devices.get_mut(key) {
            device.apply_props(props);
        } else {
            let device = BatteryDevice::from_props(key, props);
            if device.device_type == 2 || device.device_type == 0 {
                self.devices.insert(key.to_owned(), device);
            }
        }
    }

    pub fn insert_device(&mut self, key: &str, props: &DbusProps) {
        if key == self.display_key {
            self.display = BatteryDevice::from_props(key, props);
        } else {
            let device = BatteryDevice::from_props(key, props);
            if device.device_type == 2 || device.device_type == 0 {
                self.devices.insert(key.to_owned(), device);
            }
        }
    }

    pub fn remove_device(&mut self, key: &str) {
        if key != self.display_key {
            self.devices.remove(key);
        }
    }

    pub fn is_known_device(&self, key: &str) -> bool {
        key == self.display_key || self.devices.contains_key(key)
    }

    pub fn primary(&self) -> Option<&BatteryDevice> {
        if self.display.is_present {
            Some(&self.display)
        } else {
            self.devices
                .values()
                .find(|device| device.is_present)
                .or_else(|| self.devices.values().next())
        }
    }

    pub fn to_value(&self) -> Value {
        let primary = self.primary();
        let percentage = primary.and_then(|device| device.percentage).unwrap_or(0.0);
        let state = primary.map(|device| device.state).unwrap_or(0);
        let state_name = primary
            .map(BatteryDevice::state_name)
            .unwrap_or("unknown");
        let rows: Vec<Value> = self.devices.values().map(BatteryDevice::to_row).collect();
        Value::object([
            ("available", Value::Bool(self.available)),
            (
                "isPresent",
                Value::Bool(primary.map(|device| device.is_present).unwrap_or(false)),
            ),
            (
                "isReady",
                Value::Bool(primary.map(BatteryDevice::is_ready).unwrap_or(false)),
            ),
            ("onBattery", Value::Bool(self.manager.on_battery)),
            (
                "charging",
                Value::Bool(primary.map(BatteryDevice::charging).unwrap_or(false)),
            ),
            ("percentage", Value::from(percentage)),
            ("state", Value::from(state)),
            ("stateName", Value::from(state_name)),
            (
                "timeToEmpty",
                Value::from(primary.map(|device| device.time_to_empty).unwrap_or(0)),
            ),
            (
                "timeToFull",
                Value::from(primary.map(|device| device.time_to_full).unwrap_or(0)),
            ),
            (
                "energyRate",
                Value::from(primary.map(|device| device.energy_rate).unwrap_or(0.0)),
            ),
            (
                "iconName",
                Value::from(
                    primary
                        .map(|device| device.icon_name.clone())
                        .unwrap_or_default(),
                ),
            ),
            ("lidClosed", Value::Bool(self.manager.lid_closed)),
            ("displayKey", Value::from(self.display_key.clone())),
            ("display", self.display.to_row()),
            (
                "changeRate",
                Value::from(primary.map(|device| device.energy_rate).unwrap_or(0.0)),
            ),
            (
                "isLaptopBattery",
                Value::Bool(primary.map(BatteryDevice::is_laptop_battery).unwrap_or(false)),
            ),
            (
                "healthSupported",
                Value::Bool(primary.and_then(|device| device.capacity).is_some()),
            ),
            (
                "healthPercentage",
                Value::from(primary.and_then(|device| device.capacity).unwrap_or(0.0)),
            ),
            ("rows", Value::Array(rows)),
        ])
    }
}

async fn run_upower(
    options: HardwareOptions,
    mut topic: TopicState,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let Ok(conn) = connect_system_async(options.system_bus.as_deref()).await else {
        return;
    };
    if !name_has_owner_async(&conn, UPOWER_SERVICE).await {
        return;
    }
    let manager_props = match get_all_async(&conn, UPOWER_SERVICE, UPOWER_PATH, UPOWER_IFACE).await
    {
        Ok(props) => props,
        Err(_) => return,
    };
    let display_path = match conn
        .call_method(
            Some(UPOWER_SERVICE),
            UPOWER_PATH,
            Some(UPOWER_IFACE),
            "GetDisplayDevice",
            &(),
        )
        .await
    {
        Ok(message) => message
            .body()
            .deserialize::<zbus::zvariant::OwnedObjectPath>()
            .map(|path| path.to_string())
            .unwrap_or_else(|_| DISPLAY_DEVICE_PATH.to_owned()),
        Err(_) => DISPLAY_DEVICE_PATH.to_owned(),
    };
    let display_props = get_all_async(&conn, UPOWER_SERVICE, &display_path, UPOWER_DEVICE_IFACE)
        .await
        .unwrap_or_default();
    let device_paths: Vec<String> = match conn
        .call_method(
            Some(UPOWER_SERVICE),
            UPOWER_PATH,
            Some(UPOWER_IFACE),
            "EnumerateDevices",
            &(),
        )
        .await
    {
        Ok(message) => message
            .body()
            .deserialize::<Vec<zbus::zvariant::OwnedObjectPath>>()
            .unwrap_or_default()
            .into_iter()
            .map(|path| path.to_string())
            .collect(),
        Err(_) => Vec::new(),
    };
    let mut entries = Vec::new();
    for path in device_paths {
        if path == display_path {
            continue;
        }
        if let Ok(props) = get_all_async(&conn, UPOWER_SERVICE, &path, UPOWER_DEVICE_IFACE).await {
            entries.push((path, props));
        }
    }
    let mut model = BatteryModel::from_parts(&manager_props, &display_path, &display_props, &entries);
    topic.update(model.to_value());

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(UPOWER_SERVICE)
        .map(|builder| builder.build());
    let Ok(rule) = rule else {
        return;
    };
    let Ok(stream) = zbus::MessageStream::for_match_rule(rule, &conn, None).await else {
        return;
    };
    let mut stream = Box::pin(stream);
    let mut shutdown = shutdown;
    loop {
        let next = tokio::select! {
            _ = wait_shutdown(&mut shutdown) => break,
            item = next_stream(&mut stream) => item,
        };
        let Some(Ok(message)) = next else {
            break;
        };
        let (interface, member, path) = {
            let header = message.header();
            (
                header.interface().map(|v| v.to_string()).unwrap_or_default(),
                header.member().map(|v| v.to_string()).unwrap_or_default(),
                header.path().map(|v| v.to_string()).unwrap_or_default(),
            )
        };
        if interface == "org.freedesktop.DBus.Properties" && member == "PropertiesChanged" {
            let Ok((changed_iface, changed, _invalidated)) = message
                .body()
                .deserialize::<(String, DbusProps, Vec<String>)>()
            else {
                continue;
            };
            if changed_iface == UPOWER_IFACE && path == UPOWER_PATH {
                model.apply_manager_props(&changed);
                topic.update(model.to_value());
            } else if changed_iface == UPOWER_DEVICE_IFACE && !path.is_empty() {
                if !model.is_known_device(&path) {
                    if let Ok(props) =
                        get_all_async(&conn, UPOWER_SERVICE, &path, UPOWER_DEVICE_IFACE).await
                    {
                        model.insert_device(&path, &props);
                    }
                } else {
                    model.apply_device_props(&path, &changed);
                }
                topic.update(model.to_value());
            }
        } else if interface == UPOWER_IFACE && (member == "DeviceAdded" || member == "DeviceRemoved")
        {
            let Ok(path) = message
                .body()
                .deserialize::<zbus::zvariant::OwnedObjectPath>()
            else {
                continue;
            };
            let path = path.to_string();
            if member == "DeviceAdded" {
                if let Ok(props) =
                    get_all_async(&conn, UPOWER_SERVICE, &path, UPOWER_DEVICE_IFACE).await
                {
                    model.insert_device(&path, &props);
                }
            } else {
                model.remove_device(&path);
            }
            topic.update(model.to_value());
        }
    }
    if !*shutdown.borrow() {
        topic.update(BatteryModel::unavailable().to_value());
    }
}

// ===== PowerProfiles =====

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerProfileModel {
    pub available: bool,
    pub active_profile: String,
    pub profiles: Vec<String>,
    pub performance_degraded: String,
}

impl PowerProfileModel {
    pub fn from_props(props: &DbusProps) -> Self {
        let mut model = Self {
            available: true,
            ..Self::default()
        };
        model.apply_props(props);
        model
    }

    pub fn apply_props(&mut self, props: &DbusProps) {
        if let Some(profile) = prop_string(props, "ActiveProfile") {
            self.active_profile = profile;
        }
        if let Some(value) = props.get("Profiles") {
            if let Some(profiles) = parse_profiles(value) {
                self.profiles = profiles;
            }
        }
        if let Some(degraded) = prop_string(props, "PerformanceDegraded") {
            self.performance_degraded = degraded;
        }
    }

    pub fn to_value(&self) -> Value {
        Value::object([
            ("available", Value::Bool(self.available)),
            ("activeProfile", Value::from(self.active_profile.clone())),
            (
                "profiles",
                Value::Array(
                    self.profiles
                        .iter()
                        .map(|profile| Value::from(profile.clone()))
                        .collect(),
                ),
            ),
            (
                "performanceDegraded",
                Value::from(self.performance_degraded.clone()),
            ),
        ])
    }
}

fn parse_profiles(value: &zbus::zvariant::OwnedValue) -> Option<Vec<String>> {
    let cloned = value.try_clone().ok()?;
    let entries: Vec<HashMap<String, zbus::zvariant::OwnedValue>> = cloned.try_into().ok()?;
    let mut profiles = Vec::with_capacity(entries.len());
    for entry in entries {
        let profile = entry
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("Profile"))
            .and_then(|(_, value)| <&str>::try_from(value).ok())
            .map(str::to_owned);
        if let Some(profile) = profile {
            profiles.push(profile);
        }
    }
    Some(profiles)
}

struct ProfileShared {
    model: PowerProfileModel,
    topic: TopicState,
}

struct PowerProfileController {
    bus_addr: Option<String>,
    shared: Mutex<ProfileShared>,
}

impl PowerProfileController {
    fn publish_model(&self, model: PowerProfileModel) -> Value {
        let value = model.to_value();
        let mut shared = self.shared.lock().expect("power profile lock poisoned");
        shared.model = model;
        shared.topic.update(value.clone());
        value
    }

    fn set_profile(&self, profile: &str) -> Result<Value, String> {
        let profile = profile.trim();
        if profile.is_empty() {
            return Err("profile must not be empty".to_owned());
        }
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        let mut last_error = String::from("power profiles service unavailable");
        let mut chosen = None;
        for (dest, path, interface) in PROFILE_CANDIDATES {
            if !name_has_owner_blocking(&conn, dest) {
                continue;
            }
            let value = zbus::zvariant::Value::from(profile);
            match conn.call_method(
                Some(dest),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "Set",
                &(interface, "ActiveProfile", value),
            ) {
                Ok(_) => {
                    chosen = Some((dest, path, interface));
                    break;
                }
                Err(err) => last_error = err.to_string(),
            }
        }
        let Some((dest, path, interface)) = chosen else {
            return Err(last_error);
        };
        let props = get_all_blocking(&conn, dest, path, interface).unwrap_or_default();
        if props.is_empty() {
            let mut shared = self.shared.lock().expect("power profile lock poisoned");
            shared.model.active_profile = profile.to_owned();
            let value = shared.model.to_value();
            shared.topic.update(value.clone());
            return Ok(value);
        }
        let mut model = PowerProfileModel::from_props(&props);
        if model.active_profile.is_empty() {
            model.active_profile = profile.to_owned();
        }
        Ok(self.publish_model(model))
    }
}

async fn run_power_profiles(
    service: Arc<PowerProfileController>,
    options: HardwareOptions,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let Ok(conn) = connect_system_async(options.system_bus.as_deref()).await else {
        return;
    };
    let mut chosen = None;
    for (dest, path, interface) in PROFILE_CANDIDATES {
        if name_has_owner_async(&conn, dest).await {
            chosen = Some((dest, path, interface));
            break;
        }
    }
    let Some((dest, path, interface)) = chosen else {
        return;
    };
    let props = match get_all_async(&conn, dest, path, interface).await {
        Ok(props) => props,
        Err(_) => return,
    };
    let mut model = PowerProfileModel::from_props(&props);
    service.publish_model(model.clone());

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(dest)
        .map(|builder| builder.build());
    let Ok(rule) = rule else {
        return;
    };
    let Ok(stream) = zbus::MessageStream::for_match_rule(rule, &conn, None).await else {
        return;
    };
    let mut stream = Box::pin(stream);
    let mut shutdown = shutdown;
    loop {
        let next = tokio::select! {
            _ = wait_shutdown(&mut shutdown) => break,
            item = next_stream(&mut stream) => item,
        };
        let Some(Ok(message)) = next else {
            break;
        };
        let (msg_interface, member, msg_path) = {
            let header = message.header();
            (
                header.interface().map(|v| v.to_string()).unwrap_or_default(),
                header.member().map(|v| v.to_string()).unwrap_or_default(),
                header.path().map(|v| v.to_string()).unwrap_or_default(),
            )
        };
        if msg_interface == "org.freedesktop.DBus.Properties"
            && member == "PropertiesChanged"
            && msg_path == path
        {
            let Ok((changed_iface, changed, _invalidated)) = message
                .body()
                .deserialize::<(String, DbusProps, Vec<String>)>()
            else {
                continue;
            };
            if changed_iface == interface {
                model.apply_props(&changed);
                service.publish_model(model.clone());
            }
        }
    }
    if !*shutdown.borrow() {
        service.publish_model(PowerProfileModel::default());
    }
}

// ===== Inhibit / login1 =====

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InhibitHolders {
    holders: Vec<(String, String)>,
}

impl InhibitHolders {
    pub fn enable(&mut self, holder: &str, reason: &str) {
        let holder = holder.trim();
        if holder.is_empty() {
            return;
        }
        if let Some(entry) = self.holders.iter_mut().find(|(id, _)| id == holder) {
            entry.1 = reason.to_owned();
        } else {
            self.holders.push((holder.to_owned(), reason.to_owned()));
        }
    }

    pub fn disable(&mut self, holder: &str) -> bool {
        let holder = holder.trim();
        match self.holders.iter().position(|(id, _)| id == holder) {
            Some(index) => {
                self.holders.remove(index);
                true
            }
            None => false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.holders.is_empty()
    }

    pub fn holders(&self) -> Vec<String> {
        self.holders.iter().map(|(id, _)| id.clone()).collect()
    }

    pub fn manual_active(&self) -> bool {
        self.holders.iter().any(|(id, _)| id == DEFAULT_HOLDER)
    }

    pub fn reason(&self) -> &str {
        self.holders
            .last()
            .map(|(_, reason)| reason.as_str())
            .unwrap_or("")
    }

    pub fn to_value(&self, available: bool, inhibited: bool) -> Value {
        Value::object([
            ("available", Value::Bool(available)),
            ("inhibited", Value::Bool(inhibited)),
            ("reason", Value::from(self.reason())),
            ("manualActive", Value::Bool(self.manual_active())),
            (
                "holders",
                Value::Array(
                    self.holders()
                        .into_iter()
                        .map(Value::from)
                        .collect::<Vec<_>>(),
                ),
            ),
        ])
    }
}

struct InhibitShared {
    available: bool,
    holders: InhibitHolders,
    fd: Option<zbus::zvariant::OwnedFd>,
    topic: TopicState,
}

struct InhibitService {
    bus_addr: Option<String>,
    shared: Mutex<InhibitShared>,
}

fn acquire_inhibit(bus_addr: Option<&str>, reason: &str) -> Result<zbus::zvariant::OwnedFd, String> {
    let conn = connect_system_blocking(bus_addr)?;
    let message = conn
        .call_method(
            Some(LOGIN1_SERVICE),
            LOGIN1_PATH,
            Some(LOGIN1_MANAGER_IFACE),
            "Inhibit",
            &("idle", "nosDShell", reason, "block"),
        )
        .map_err(|err| err.to_string())?;
    message
        .body()
        .deserialize::<zbus::zvariant::OwnedFd>()
        .map_err(|err| err.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    PowerOff,
    Reboot,
    Suspend,
    Hibernate,
    Lock,
}

impl SessionAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PowerOff => "poweroff",
            Self::Reboot => "reboot",
            Self::Suspend => "suspend",
            Self::Hibernate => "hibernate",
            Self::Lock => "lock",
        }
    }
}

pub fn parse_session_action(action: &str) -> Result<SessionAction, String> {
    match action.trim() {
        "poweroff" => Ok(SessionAction::PowerOff),
        "reboot" => Ok(SessionAction::Reboot),
        "suspend" => Ok(SessionAction::Suspend),
        "hibernate" => Ok(SessionAction::Hibernate),
        "lock" => Ok(SessionAction::Lock),
        other => Err(format!("unknown session action: {other}")),
    }
}

impl InhibitService {
    fn publish(&self, shared: &mut InhibitShared) -> Value {
        let inhibited = shared.fd.is_some();
        let value = shared.holders.to_value(shared.available, inhibited);
        shared.topic.update(value.clone());
        value
    }

    fn set_inhibit(
        &self,
        enabled: bool,
        reason: Option<&str>,
        holder: Option<&str>,
    ) -> Result<Value, String> {
        let holder = holder.map(str::trim).filter(|v| !v.is_empty()).unwrap_or(DEFAULT_HOLDER);
        if enabled {
            let reason = reason
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .unwrap_or(DEFAULT_INHIBIT_REASON);
            let need_fd = {
                let shared = self.shared.lock().expect("inhibit lock poisoned");
                shared.fd.is_none()
            };
            let acquired = if need_fd {
                Some(acquire_inhibit(self.bus_addr.as_deref(), reason)?)
            } else {
                None
            };
            let mut shared = self.shared.lock().expect("inhibit lock poisoned");
            if shared.fd.is_none() {
                shared.fd = acquired;
            }
            if shared.fd.is_none() {
                return Err("login1 unavailable".to_owned());
            }
            shared.available = true;
            shared.holders.enable(holder, reason);
            Ok(self.publish(&mut shared))
        } else {
            let mut shared = self.shared.lock().expect("inhibit lock poisoned");
            shared.holders.disable(holder);
            if shared.holders.is_empty() {
                shared.fd.take();
            }
            Ok(self.publish(&mut shared))
        }
    }

    fn session_action(&self, action: &str) -> Result<Value, String> {
        let action = parse_session_action(action)?;
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        let result = match action {
            SessionAction::PowerOff => conn.call_method(
                Some(LOGIN1_SERVICE),
                LOGIN1_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "PowerOff",
                &(false,),
            ),
            SessionAction::Reboot => conn.call_method(
                Some(LOGIN1_SERVICE),
                LOGIN1_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "Reboot",
                &(false,),
            ),
            SessionAction::Suspend => conn.call_method(
                Some(LOGIN1_SERVICE),
                LOGIN1_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "Suspend",
                &(false,),
            ),
            SessionAction::Hibernate => conn.call_method(
                Some(LOGIN1_SERVICE),
                LOGIN1_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "Hibernate",
                &(false,),
            ),
            SessionAction::Lock => conn.call_method(
                Some(LOGIN1_SERVICE),
                LOGIN1_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "LockSessions",
                &(),
            ),
        };
        result.map_err(|err| err.to_string())?;
        Ok(Value::object([
            ("action", Value::from(action.as_str())),
            ("sent", Value::Bool(true)),
        ]))
    }
}

async fn run_inhibit(
    service: Arc<InhibitService>,
    hub: SharedHub,
    options: HardwareOptions,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let Ok(conn) = connect_system_async(options.system_bus.as_deref()).await else {
        return;
    };
    if !name_has_owner_async(&conn, LOGIN1_SERVICE).await {
        return;
    }
    {
        let mut shared = service.shared.lock().expect("inhibit lock poisoned");
        shared.available = true;
        let inhibited = shared.fd.is_some();
        let value = shared.holders.to_value(true, inhibited);
        shared.topic.update(value);
    }
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(LOGIN1_SERVICE)
        .map(|builder| builder.build());
    let Ok(rule) = rule else {
        return;
    };
    let Ok(stream) = zbus::MessageStream::for_match_rule(rule, &conn, None).await else {
        return;
    };
    let mut stream = Box::pin(stream);
    let mut shutdown = shutdown;
    loop {
        let next = tokio::select! {
            _ = wait_shutdown(&mut shutdown) => break,
            item = next_stream(&mut stream) => item,
        };
        let Some(Ok(message)) = next else {
            break;
        };
        let (interface, member) = {
            let header = message.header();
            (
                header.interface().map(|v| v.to_string()).unwrap_or_default(),
                header.member().map(|v| v.to_string()).unwrap_or_default(),
            )
        };
        if interface == LOGIN1_MANAGER_IFACE && member == "PrepareForSleep" {
            let Ok(going_to_sleep) = message.body().deserialize::<bool>() else {
                continue;
            };
            hub.publish_event(
                TOPIC_INHIBIT,
                "prepare_for_sleep",
                Value::object([("goingToSleep", Value::Bool(going_to_sleep))]),
            );
        }
    }
    if !*shutdown.borrow() {
        let mut shared = service.shared.lock().expect("inhibit lock poisoned");
        shared.available = false;
        let inhibited = shared.fd.is_some();
        let value = shared.holders.to_value(false, inhibited);
        shared.topic.update(value);
    }
}

pub fn start(
    hub: &SharedHub,
    options: &HardwareOptions,
    runtime: Option<tokio::runtime::Handle>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    // Battery topic 初始静态不可用快照。
    let mut battery_topic = TopicState::new(hub, TOPIC_BATTERY);
    battery_topic.update(BatteryModel::unavailable().to_value());

    // Power profile topic + RPC。
    let mut profile_topic = TopicState::new(hub, TOPIC_POWER_PROFILE);
    let profile_model = PowerProfileModel::default();
    profile_topic.update(profile_model.to_value());
    let profile_service = Arc::new(PowerProfileController {
        bus_addr: options.system_bus.clone(),
        shared: Mutex::new(ProfileShared {
            model: profile_model,
            topic: profile_topic,
        }),
    });
    let profile_rpc = profile_service.clone();
    hub.register_rpc("hardware.set_power_profile", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let profile = match arg_text(call, "profile") {
            Ok(profile) => profile,
            Err(err) => return error_reply(call, err),
        };
        match profile_rpc.set_profile(profile) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    // Inhibit topic + RPC。
    let mut inhibit_topic = TopicState::new(hub, TOPIC_INHIBIT);
    inhibit_topic.update(InhibitHolders::default().to_value(false, false));
    let inhibit_service = Arc::new(InhibitService {
        bus_addr: options.system_bus.clone(),
        shared: Mutex::new(InhibitShared {
            available: false,
            holders: InhibitHolders::default(),
            fd: None,
            topic: inhibit_topic,
        }),
    });
    let inhibit_rpc = inhibit_service.clone();
    hub.register_rpc("hardware.set_inhibit", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let enabled = match arg_bool(call, "enabled") {
            Ok(enabled) => enabled,
            Err(err) => return error_reply(call, err),
        };
        let reason = match opt_text(call, "reason") {
            Ok(reason) => reason,
            Err(err) => return error_reply(call, err),
        };
        let holder = match opt_text(call, "holder") {
            Ok(holder) => holder,
            Err(err) => return error_reply(call, err),
        };
        match inhibit_rpc.set_inhibit(enabled, reason, holder) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });
    let action_rpc = inhibit_service.clone();
    hub.register_rpc("hardware.session_action", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let action = match arg_text(call, "action") {
            Ok(action) => action,
            Err(err) => return error_reply(call, err),
        };
        match action_rpc.session_action(action) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    let Some(runtime) = runtime else {
        return;
    };
    let battery_options = options.clone();
    let battery_shutdown = shutdown.clone();
    runtime.spawn(run_upower(battery_options, battery_topic, battery_shutdown));

    let profile_options = options.clone();
    let profile_shutdown = shutdown.clone();
    runtime.spawn(run_power_profiles(
        profile_service,
        profile_options,
        profile_shutdown,
    ));

    let inhibit_options = options.clone();
    let inhibit_hub = hub.clone();
    runtime.spawn(run_inhibit(
        inhibit_service,
        inhibit_hub,
        inhibit_options,
        shutdown,
    ));
}

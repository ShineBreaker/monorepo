#![forbid(unsafe_code)]

//! 蓝牙域的纯数据模型、排序去重与增量列表引擎。
//!
//! 这里的口径对齐前端既有实现：信号百分比、信号图标、设备图标和能力标志
//! 都按前端现有实现推导，Rust 侧只维护一份真相。

use std::collections::HashSet;

use nosd_protocol::{ListOp, Value};

pub const TOPIC_STATE: &str = "bluetooth.state";
pub const TOPIC_DEVICES: &str = "bluetooth.devices";

pub const SIGNAL_ICON_OFF: &str = "antenna-bars-off";
pub const DEVICE_ICON_GENERIC: &str = "bt-device-generic";

/// 规范化蓝牙地址：去空白并转大写，与前端 `deviceKey` 的口径一致。
pub fn normalize_address(address: &str) -> String {
    address.trim().to_ascii_uppercase()
}

/// 从 BlueZ 设备对象路径 `/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF` 解析 MAC 地址。
pub fn address_from_path(path: &str) -> Option<String> {
    let (_, tail) = path.rsplit_once("dev_")?;
    let token = tail.split('/').next().unwrap_or_default();
    let parts: Vec<&str> = token.split('_').collect();
    if parts.len() != 6 {
        return None;
    }
    if parts
        .iter()
        .any(|part| part.len() != 2 || !part.chars().all(|ch| ch.is_ascii_hexdigit()))
    {
        return None;
    }
    Some(parts.join(":").to_ascii_uppercase())
}

/// 适配器（`bluetooth.state`）状态。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AdapterState {
    pub available: bool,
    pub enabled: bool,
    pub blocked: bool,
    pub scanning_active: bool,
    pub discoverable: bool,
    pub adapter_address: String,
    pub adapter_name: String,
    pub connected_count: u64,
    pub pin_required: bool,
    pub pin_device_address: String,
    pub pin_device_name: String,
    pub last_error: String,
}

impl AdapterState {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("available", Value::from(self.available)),
            ("enabled", Value::from(self.enabled)),
            ("blocked", Value::from(self.blocked)),
            ("scanningActive", Value::from(self.scanning_active)),
            ("discoverable", Value::from(self.discoverable)),
            (
                "adapterAddress",
                Value::from(self.adapter_address.clone()),
            ),
            ("adapterName", Value::from(self.adapter_name.clone())),
            (
                "connectedCount",
                Value::from(self.connected_count),
            ),
            ("pinRequired", Value::from(self.pin_required)),
            (
                "pinDeviceAddress",
                Value::from(self.pin_device_address.clone()),
            ),
            (
                "pinDeviceName",
                Value::from(self.pin_device_name.clone()),
            ),
            ("lastError", Value::from(self.last_error.clone())),
        ])
    }
}

/// 单个蓝牙设备行（`bluetooth.devices` 的 `rows` 元素）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRow {
    pub address: String,
    pub path: String,
    pub name: String,
    pub alias: String,
    pub icon: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    pub blocked: bool,
    pub connecting: bool,
    pub disconnecting: bool,
    pub pairing: bool,
    pub rssi: Option<i64>,
    /// 电量百分比 0..100；无电池时固定为 -1。
    pub battery: i64,
    pub auto_connect: bool,
}

impl DeviceRow {
    pub fn new(address: &str, path: &str) -> Self {
        Self {
            address: normalize_address(address),
            path: path.to_owned(),
            name: String::new(),
            alias: String::new(),
            icon: String::new(),
            paired: false,
            trusted: false,
            connected: false,
            blocked: false,
            connecting: false,
            disconnecting: false,
            pairing: false,
            rssi: None,
            battery: -1,
            auto_connect: false,
        }
    }

    pub fn key(&self) -> &str {
        &self.address
    }

    /// 展示名：优先 `name`，其次 `alias`。
    pub fn display_name(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else {
            &self.alias
        }
    }

    /// 前端展示名：`name`/`alias` 均为空时退回地址，避免列表行空白。
    pub fn display_name_or_address(&self) -> &str {
        let name = self.display_name();
        if name.is_empty() {
            &self.address
        } else {
            name
        }
    }

    /// 前端列表分组：blocked 优先，其次 connected / paired / available。
    pub fn group(&self) -> &'static str {
        if self.blocked {
            "blocked"
        } else if self.connected {
            "connected"
        } else if self.paired || self.trusted {
            "paired"
        } else {
            "available"
        }
    }

    pub fn device_icon(&self) -> &'static str {
        device_icon_for(self.display_name(), &self.icon)
    }

    pub fn signal_percent(&self) -> i64 {
        signal_percent_value(self.rssi)
    }

    pub fn signal_icon(&self) -> &'static str {
        signal_icon_for(self.rssi)
    }

    pub fn busy(&self) -> bool {
        self.pairing || self.connecting || self.disconnecting
    }

    pub fn can_connect(&self) -> bool {
        !self.connected && (self.paired || self.trusted) && !self.pairing && !self.blocked
    }

    pub fn can_disconnect(&self) -> bool {
        self.connected && !self.pairing && !self.blocked
    }

    pub fn can_pair(&self) -> bool {
        !self.connected && !self.paired && !self.trusted && !self.pairing && !self.blocked
    }

    pub fn to_value(&self) -> Value {
        Value::object([
            ("key", Value::from(self.address.clone())),
            ("address", Value::from(self.address.clone())),
            ("path", Value::from(self.path.clone())),
            ("name", Value::from(self.name.clone())),
            ("alias", Value::from(self.alias.clone())),
            (
                "displayName",
                Value::from(self.display_name_or_address().to_owned()),
            ),
            ("icon", Value::from(self.icon.clone())),
            ("deviceIcon", Value::from(self.device_icon())),
            ("paired", Value::from(self.paired)),
            ("trusted", Value::from(self.trusted)),
            ("connected", Value::from(self.connected)),
            ("blocked", Value::from(self.blocked)),
            ("connecting", Value::from(self.connecting)),
            ("disconnecting", Value::from(self.disconnecting)),
            ("pairing", Value::from(self.pairing)),
            ("busy", Value::from(self.busy())),
            (
                "rssi",
                match self.rssi {
                    Some(value) => Value::from(value),
                    None => Value::Null,
                },
            ),
            ("signalPercent", Value::from(self.signal_percent())),
            ("signalIcon", Value::from(self.signal_icon())),
            ("battery", Value::from(self.battery)),
            ("autoConnect", Value::from(self.auto_connect)),
            ("canConnect", Value::from(self.can_connect())),
            ("canDisconnect", Value::from(self.can_disconnect())),
            ("canPair", Value::from(self.can_pair())),
            ("group", Value::from(self.group())),
        ])
    }
}

/// 完整快照（初次发布、测试及晚订阅场景均可用）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BluetoothSnapshot {
    pub state: AdapterState,
    pub devices: Vec<DeviceRow>,
}

impl BluetoothSnapshot {
    pub fn state_value(&self) -> Value {
        self.state.to_value()
    }

    pub fn devices_value(&self) -> Value {
        Value::object([(
            "rows",
            Value::Array(self.devices.iter().map(DeviceRow::to_value).collect()),
        )])
    }
}

/// RSSI(dBm) 到 0..100 百分比的线性映射。
///
/// 与 `BluetoothUtils.dbmToPercent` 一致：`round((dbm + 100) * 2)` 夹取 0..100。
pub fn dbm_to_percent(dbm: i64) -> i64 {
    let mapped = dbm.saturating_add(100).saturating_mul(2);
    mapped.clamp(0, 100)
}

pub fn signal_percent(rssi: Option<i64>) -> Option<i64> {
    rssi.map(dbm_to_percent)
}

/// 列表行中的 `signalPercent` 契约是 i64；未知信号固定写 0。
pub fn signal_percent_value(rssi: Option<i64>) -> i64 {
    signal_percent(rssi).unwrap_or(0)
}

pub fn signal_icon(percent: Option<i64>) -> &'static str {
    let Some(percent) = percent else {
        return SIGNAL_ICON_OFF;
    };
    if percent >= 80 {
        "antenna-bars-5"
    } else if percent >= 60 {
        "antenna-bars-4"
    } else if percent >= 40 {
        "antenna-bars-3"
    } else if percent >= 20 {
        "antenna-bars-2"
    } else {
        "antenna-bars-1"
    }
}

pub fn signal_icon_for(rssi: Option<i64>) -> &'static str {
    signal_icon(signal_percent(rssi))
}

/// 设备图标映射，逐条对齐 `BluetoothUtils.deviceIcon(name, icon)`。
pub fn device_icon_for(name: &str, icon: &str) -> &'static str {
    let s1 = name.to_lowercase();
    let s2 = icon.to_lowercase();

    // 显示类提示先判定，避免 "audio" 把电视归成音箱（与原 JS 顺序一致）。
    const DISPLAY_HINTS: [&str; 7] = [
        "display",
        "tv",
        "monitor",
        "projector",
        "screen",
        "chromecast",
        "cast",
    ];
    if DISPLAY_HINTS.iter().any(|hint| s2.contains(hint)) {
        return "bt-device-tv";
    }

    const TESTS: [(&[&str], &str); 11] = [
        (&["controller", "gamepad"], "bt-device-gamepad"),
        (&["microphone"], "bt-device-microphone"),
        (&["pod", "bud", "minor"], "bt-device-earbuds"),
        (&["headset", "arctis", "major"], "bt-device-headset"),
        (&["headphone"], "bt-device-headphones"),
        (&["mouse"], "bt-device-mouse"),
        (&["keyboard"], "bt-device-keyboard"),
        (&["watch"], "bt-device-watch"),
        (
            &[
                "display",
                "tv",
                "monitor",
                "projector",
                "screen",
                "chromecast",
                "cast",
            ],
            "bt-device-tv",
        ),
        (&["speaker", "audio", "sound"], "bt-device-speaker"),
        (&["phone", "iphone", "android", "samsung"], "bt-device-phone"),
    ];
    for (keys, output) in TESTS {
        if keys
            .iter()
            .any(|key| s1.contains(key) || s2.contains(key))
        {
            return output;
        }
    }
    DEVICE_ICON_GENERIC
}

/// 按地址去重，保留首次出现的行（与 `BluetoothUtils.dedupeDevices` 口径一致）。
pub fn dedupe_devices(devices: Vec<DeviceRow>) -> Vec<DeviceRow> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(devices.len());
    for device in devices {
        let key = normalize_address(&device.address);
        if !key.is_empty() && seen.insert(key) {
            out.push(device);
        }
    }
    out
}

fn sort_name(device: &DeviceRow) -> String {
    device.display_name().to_lowercase()
}

fn device_order(a: &DeviceRow, b: &DeviceRow) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    b.connected
        .cmp(&a.connected)
        .then_with(|| b.paired.cmp(&a.paired))
        .then_with(|| {
            let a_rssi = a.rssi.unwrap_or(i64::MIN);
            let b_rssi = b.rssi.unwrap_or(i64::MIN);
            b_rssi.cmp(&a_rssi)
        })
        .then_with(|| sort_name(a).cmp(&sort_name(b)))
        .then_with(|| a.address.cmp(&b.address))
        .then_with(|| Ordering::Equal)
}

/// 设备排序：connected > paired > rssi 降序 > name 升序（同名按地址稳定）。
pub fn sort_devices(devices: &mut [DeviceRow]) {
    devices.sort_by(device_order);
}

/// 去重后排序，列表状态的统一规范化入口。
pub fn normalize_devices(devices: Vec<DeviceRow>) -> Vec<DeviceRow> {
    let mut devices = dedupe_devices(devices);
    sort_devices(&mut devices);
    devices
}

/// 比较两个 map 型 Value，返回发生变化的字段；无变化返回 `None`。
pub fn diff_fields(old: &Value, new: &Value) -> Option<Value> {
    let (Value::Map(old_entries), Value::Map(new_entries)) = (old, new) else {
        return None;
    };
    let mut changed = Vec::new();
    for (key, value) in new_entries {
        let old_value = old_entries
            .iter()
            .find(|(existing, _)| existing == key)
            .map(|(_, existing)| existing);
        if old_value != Some(value) {
            changed.push((key.clone(), value.clone()));
        }
    }
    if changed.is_empty() {
        None
    } else {
        Some(Value::Map(changed))
    }
}

/// 计算从 `prev` 到 `next` 的最小增量操作集合。
///
/// 只产生 `Remove` / `Patch` / `Move` / `Upsert`，不使用 `Reset`；把返回的 ops
/// 依次应用到 `prev` 对应的 `rows` 上，结果与 `next` 的行内容和顺序完全一致。
pub fn diff_devices(prev: &[DeviceRow], next: &[DeviceRow]) -> Vec<ListOp> {
    let mut ops = Vec::new();
    if prev.is_empty() && next.is_empty() {
        return ops;
    }

    let next_keys: HashSet<&str> = next.iter().map(DeviceRow::key).collect();
    let prev_keys: Vec<String> = prev.iter().map(|row| row.key().to_owned()).collect();

    // 1. 删除已消失的 key（按旧顺序）。
    for key in &prev_keys {
        if !next_keys.contains(key.as_str()) {
            ops.push(ListOp::Remove { key: key.clone() });
        }
    }

    // 2. 现有行的字段变化用 Patch 表达。
    for row in next {
        if let Some(old) = prev.iter().find(|candidate| candidate.key() == row.key()) {
            if let Some(fields) = diff_fields(&old.to_value(), &row.to_value()) {
                ops.push(ListOp::Patch {
                    key: row.key().to_owned(),
                    fields,
                });
            }
        }
    }

    // 3. 模拟应用：删除后剩余的行按目标顺序逐个归位，缺行时 Upsert。
    let mut current: Vec<String> = prev_keys
        .iter()
        .filter(|key| next_keys.contains(key.as_str()))
        .cloned()
        .collect();
    for (index, row) in next.iter().enumerate() {
        let key = row.key().to_owned();
        if current.get(index).map(String::as_str) == Some(key.as_str()) {
            continue;
        }
        if let Some(position) = current.iter().position(|existing| existing == &key) {
            current.remove(position);
            current.insert(index, key.clone());
            ops.push(ListOp::Move {
                key,
                index: index as u64,
            });
        } else {
            current.insert(index, key.clone());
            ops.push(ListOp::Upsert {
                key,
                index: Some(index as u64),
                row: row.to_value(),
            });
        }
    }

    ops
}

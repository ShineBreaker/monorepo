//! 网络域纯逻辑：AP 去重排序、安全类型解析、列表增量 diff 与状态快照。
//!
//! 这里不接触 D-Bus 与 Hub，所有行为都可以直接用单元测试钉住。

use std::collections::{BTreeMap, BTreeSet};

use nosd_protocol::{ListOp, Value};

/// 单个 BSSID 的原始 AP 信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApInfo {
    pub ssid: String,
    pub bssid: String,
    pub signal: u8,
    pub frequency: u32,
    pub security: String,
    pub secured: bool,
    pub enterprise: bool,
}

/// 发布到 `network.wifi` 的聚合行（按 SSID 去重）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiRow {
    pub key: String,
    pub ssid: String,
    pub bssid: String,
    pub signal: u8,
    pub frequency: u32,
    pub security: String,
    pub secured: bool,
    pub connected: bool,
    pub existing: bool,
    pub cached: bool,
    pub enterprise: bool,
    pub in_use: bool,
    pub group: String,
}

impl WifiRow {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("key", Value::from(self.key.clone())),
            ("ssid", Value::from(self.ssid.clone())),
            ("bssid", Value::from(self.bssid.clone())),
            ("signal", Value::Unsigned(u64::from(self.signal))),
            ("frequency", Value::Unsigned(u64::from(self.frequency))),
            ("security", Value::from(self.security.clone())),
            ("secured", Value::Bool(self.secured)),
            ("connected", Value::Bool(self.connected)),
            ("existing", Value::Bool(self.existing)),
            ("cached", Value::Bool(self.cached)),
            ("enterprise", Value::Bool(self.enterprise)),
            ("inUse", Value::Bool(self.in_use)),
            ("group", Value::from(self.group.clone())),
        ])
    }
}

/// 发布到 `network.vpn` 的 VPN 行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnRow {
    pub uuid: String,
    pub name: String,
    pub device: String,
    pub active: bool,
}

impl VpnRow {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("key", Value::from(self.uuid.clone())),
            ("uuid", Value::from(self.uuid.clone())),
            ("name", Value::from(self.name.clone())),
            ("device", Value::from(self.device.clone())),
            ("active", Value::Bool(self.active)),
        ])
    }
}

/// VPN 的瞬时操作状态（connecting/disconnecting 与错误）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VpnState {
    pub available: bool,
    pub connecting: bool,
    pub disconnecting: bool,
    pub connecting_uuid: String,
    pub disconnecting_uuid: String,
    pub last_error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnProfile {
    pub uuid: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnActive {
    pub uuid: String,
    pub device: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EthernetInterface {
    pub ifname: String,
    pub state: String,
    pub connected: bool,
    pub connection_name: String,
}

impl EthernetInterface {
    fn to_value(&self) -> Value {
        Value::object([
            ("ifname", Value::from(self.ifname.clone())),
            ("state", Value::from(self.state.clone())),
            ("connected", Value::Bool(self.connected)),
            ("connectionName", Value::from(self.connection_name.clone())),
        ])
    }
}

/// `network.state` 的完整状态根。
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotData {
    pub available: bool,
    pub wifi_available: bool,
    pub ethernet_available: bool,
    pub wifi_enabled: bool,
    pub wifi_connected: bool,
    pub ethernet_connected: bool,
    pub airplane_mode_enabled: bool,
    pub connectivity: String,
    pub internet_connectivity: bool,
    pub scanning: bool,
    pub connecting: bool,
    pub last_error: String,
    pub connecting_to: String,
    pub disconnecting_from: String,
    pub forgetting_network: String,
    pub active_wifi_if: String,
    pub active_wifi_ssid: String,
    pub active_wifi_details: Value,
    pub active_ethernet_if: String,
    pub active_ethernet_details: Value,
    pub ethernet_interfaces: Vec<EthernetInterface>,
    pub wifi_count: usize,
}

impl SnapshotData {
    /// 无 System D-Bus 或无 NetworkManager 时的静态降级快照。
    pub fn unavailable() -> Self {
        Self {
            available: false,
            wifi_available: false,
            ethernet_available: false,
            wifi_enabled: false,
            wifi_connected: false,
            ethernet_connected: false,
            airplane_mode_enabled: false,
            connectivity: "unknown".to_owned(),
            internet_connectivity: false,
            scanning: false,
            connecting: false,
            last_error: String::new(),
            connecting_to: String::new(),
            disconnecting_from: String::new(),
            forgetting_network: String::new(),
            active_wifi_if: String::new(),
            active_wifi_ssid: String::new(),
            active_wifi_details: Value::Map(Vec::new()),
            active_ethernet_if: String::new(),
            active_ethernet_details: Value::Map(Vec::new()),
            ethernet_interfaces: Vec::new(),
            wifi_count: 0,
        }
    }

    pub fn to_value(&self) -> Value {
        Value::object([
            ("available", Value::Bool(self.available)),
            ("wifiAvailable", Value::Bool(self.wifi_available)),
            ("ethernetAvailable", Value::Bool(self.ethernet_available)),
            ("wifiEnabled", Value::Bool(self.wifi_enabled)),
            ("wifiConnected", Value::Bool(self.wifi_connected)),
            ("ethernetConnected", Value::Bool(self.ethernet_connected)),
            (
                "airplaneModeEnabled",
                Value::Bool(self.airplane_mode_enabled),
            ),
            ("connectivity", Value::from(self.connectivity.clone())),
            (
                "internetConnectivity",
                Value::Bool(self.internet_connectivity),
            ),
            ("scanning", Value::Bool(self.scanning)),
            ("connecting", Value::Bool(self.connecting)),
            ("lastError", Value::from(self.last_error.clone())),
            ("connectingTo", Value::from(self.connecting_to.clone())),
            (
                "disconnectingFrom",
                Value::from(self.disconnecting_from.clone()),
            ),
            (
                "forgettingNetwork",
                Value::from(self.forgetting_network.clone()),
            ),
            ("activeWifiIf", Value::from(self.active_wifi_if.clone())),
            (
                "activeWifiSsid",
                Value::from(self.active_wifi_ssid.clone()),
            ),
            ("activeWifiDetails", self.active_wifi_details.clone()),
            (
                "activeEthernetIf",
                Value::from(self.active_ethernet_if.clone()),
            ),
            (
                "activeEthernetDetails",
                self.active_ethernet_details.clone(),
            ),
            (
                "ethernetInterfaces",
                Value::Array(
                    self.ethernet_interfaces
                        .iter()
                        .map(EthernetInterface::to_value)
                        .collect(),
                ),
            ),
            ("wifiCount", Value::Unsigned(self.wifi_count as u64)),
        ])
    }
}

/// 浅合并语义下只挑出发生变化的顶层字段。
pub fn changed_fields(old: &Value, new: &Value) -> Option<Value> {
    let mut entries = Vec::new();
    if let Value::Map(new_entries) = new {
        for (key, new_value) in new_entries {
            let Value::Text(name) = key else {
                continue;
            };
            if old.get(name) != Some(new_value) {
                entries.push((key.clone(), new_value.clone()));
            }
        }
    }
    if entries.is_empty() {
        None
    } else {
        Some(Value::Map(entries))
    }
}

fn fields_map(row: &Value) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Value::Map(entries) = row {
        for (key, value) in entries {
            if let Value::Text(name) = key {
                out.insert(name.clone(), value.clone());
            }
        }
    }
    out
}

/// 计算两级列表行的增量操作。旧行与新行都按 `(key, row_value)` 给出。
pub fn diff_rows(old: &[(String, Value)], new: &[(String, Value)]) -> Vec<ListOp> {
    let old_fields: BTreeMap<&str, BTreeMap<String, Value>> = old
        .iter()
        .map(|(key, row)| (key.as_str(), fields_map(row)))
        .collect();
    let new_keys: BTreeSet<&str> = new.iter().map(|(key, _)| key.as_str()).collect();
    let mut ops = Vec::new();
    let mut cur_keys: Vec<String> = old.iter().map(|(key, _)| key.clone()).collect();

    for (key, _) in old {
        if !new_keys.contains(key.as_str()) {
            ops.push(ListOp::Remove { key: key.clone() });
            cur_keys.retain(|cur| cur != key);
        }
    }

    for (index, (key, row)) in new.iter().enumerate() {
        let new_map = fields_map(row);
        match old_fields.get(key.as_str()) {
            None => {
                ops.push(ListOp::Upsert {
                    key: key.clone(),
                    index: Some(index as u64),
                    row: row.clone(),
                });
                let at = index.min(cur_keys.len());
                cur_keys.insert(at, key.clone());
            }
            Some(old_map) => {
                let removed = old_map.keys().any(|name| !new_map.contains_key(name));
                if removed {
                    ops.push(ListOp::Upsert {
                        key: key.clone(),
                        index: Some(index as u64),
                        row: row.clone(),
                    });
                    let current = cur_keys
                        .iter()
                        .position(|cur| cur == key)
                        .expect("new key exists in old rows");
                    cur_keys.remove(current);
                    cur_keys.insert(index, key.clone());
                } else {
                    let patch_entries: Vec<(Value, Value)> = new_map
                        .iter()
                        .filter(|(name, value)| old_map.get(*name) != Some(*value))
                        .map(|(name, value)| (Value::Text(name.clone()), value.clone()))
                        .collect();
                    if !patch_entries.is_empty() {
                        ops.push(ListOp::Patch {
                            key: key.clone(),
                            fields: Value::Map(patch_entries),
                        });
                    }
                    let current = cur_keys
                        .iter()
                        .position(|cur| cur == key)
                        .expect("new key exists in old rows");
                    if current != index {
                        ops.push(ListOp::Move {
                            key: key.clone(),
                            index: index as u64,
                        });
                        cur_keys.remove(current);
                        cur_keys.insert(index, key.clone());
                    }
                }
            }
        }
    }
    ops
}

pub fn wifi_row_pairs(rows: &[WifiRow]) -> Vec<(String, Value)> {
    rows.iter()
        .map(|row| (row.key.clone(), row.to_value()))
        .collect()
}

pub fn vpn_row_pairs(rows: &[VpnRow]) -> Vec<(String, Value)> {
    rows.iter()
        .map(|row| (row.uuid.clone(), row.to_value()))
        .collect()
}

pub fn wifi_rows_value(rows: &[WifiRow]) -> Value {
    Value::Array(rows.iter().map(WifiRow::to_value).collect())
}

/// `network.wifi` 初始/全量快照，rows 字段由 Hub 约定放在根 map 下。
pub fn wifi_snapshot_value(rows: &[WifiRow]) -> Value {
    Value::object([("rows", wifi_rows_value(rows))])
}

/// `network.vpn` 的标量字段（含 hasActiveConnection / hasVpnProfiles）。
pub fn vpn_flags_value(rows: &[VpnRow], state: &VpnState) -> Value {
    let has_active = rows.iter().any(|row| row.active);
    Value::object([
        ("available", Value::Bool(state.available)),
        ("hasActiveConnection", Value::Bool(has_active)),
        ("hasVpnProfiles", Value::Bool(!rows.is_empty())),
        ("connecting", Value::Bool(state.connecting)),
        ("disconnecting", Value::Bool(state.disconnecting)),
        (
            "connectingUuid",
            Value::from(state.connecting_uuid.clone()),
        ),
        (
            "disconnectingUuid",
            Value::from(state.disconnecting_uuid.clone()),
        ),
        ("lastError", Value::from(state.last_error.clone())),
    ])
}

pub fn vpn_snapshot_value(rows: &[VpnRow], state: &VpnState) -> Value {
    let mut entries = match vpn_flags_value(rows, state) {
        Value::Map(entries) => entries,
        _ => Vec::new(),
    };
    entries.push((
        Value::Text("rows".to_owned()),
        Value::Array(rows.iter().map(VpnRow::to_value).collect()),
    ));
    Value::Map(entries)
}

/// 从已保存的设备/激活记录拼出 VPN 行。
pub fn build_vpn_rows(profiles: &[VpnProfile], active: &[VpnActive]) -> Vec<VpnRow> {
    let mut active_map: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in active {
        active_map.insert(entry.uuid.as_str(), entry.device.as_str());
    }
    profiles
        .iter()
        .map(|profile| match active_map.get(profile.uuid.as_str()) {
            Some(device) => VpnRow {
                uuid: profile.uuid.clone(),
                name: profile.name.clone(),
                device: (*device).to_owned(),
                active: true,
            },
            None => VpnRow {
                uuid: profile.uuid.clone(),
                name: profile.name.clone(),
                device: String::new(),
                active: false,
            },
        })
        .collect()
}

const AP_FLAGS_PRIVACY: u32 = 0x1;
const AP_SEC_PAIR_WEP40: u32 = 0x1;
const AP_SEC_PAIR_WEP104: u32 = 0x2;
const AP_SEC_GROUP_WEP40: u32 = 0x10;
const AP_SEC_GROUP_WEP104: u32 = 0x20;
const AP_SEC_KEY_MGMT_PSK: u32 = 0x100;
const AP_SEC_KEY_MGMT_802_1X: u32 = 0x200;
const AP_SEC_KEY_MGMT_SAE: u32 = 0x400;
const AP_SEC_KEY_MGMT_OWE: u32 = 0x800;
const AP_SEC_KEY_MGMT_EAP_SUITE_B_192: u32 = 0x2000;

/// 把 NM AccessPoint 的 Flags / WpaFlags / RsnFlags 翻译成界面显示的安全类型。
///
/// 返回 `(security, secured, enterprise)`，字符串形态与旧 nmcli 输出兼容
/// （`WPA2/WPA3`、`WPA2 802.1X`、`WEP`、开放网络为 `--`）。
pub fn parse_security(flags: u32, wpa_flags: u32, rsn_flags: u32) -> (String, bool, bool) {
    let privacy = flags & AP_FLAGS_PRIVACY != 0;
    let wep_bits = AP_SEC_PAIR_WEP40
        | AP_SEC_PAIR_WEP104
        | AP_SEC_GROUP_WEP40
        | AP_SEC_GROUP_WEP104;
    let wep = (wpa_flags | rsn_flags) & wep_bits != 0;
    let wpa1 = wpa_flags != 0;
    let rsn = rsn_flags != 0;
    let psk = (wpa_flags | rsn_flags) & AP_SEC_KEY_MGMT_PSK != 0;
    let sae = rsn_flags & AP_SEC_KEY_MGMT_SAE != 0;
    let owe = rsn_flags & AP_SEC_KEY_MGMT_OWE != 0;
    let suite_b = rsn_flags & AP_SEC_KEY_MGMT_EAP_SUITE_B_192 != 0;
    let enterprise =
        (wpa_flags | rsn_flags) & AP_SEC_KEY_MGMT_802_1X != 0 || suite_b;

    let security = if enterprise {
        if suite_b {
            "WPA3 802.1X".to_owned()
        } else if rsn {
            "WPA2 802.1X".to_owned()
        } else {
            "WPA1 802.1X".to_owned()
        }
    } else if psk || sae {
        let has_wpa1 = wpa1 && psk;
        let has_wpa2 = rsn && psk;
        if has_wpa1 && has_wpa2 {
            "WPA1/WPA2".to_owned()
        } else if has_wpa2 && sae {
            "WPA2/WPA3".to_owned()
        } else if sae && !has_wpa2 {
            "WPA3".to_owned()
        } else if rsn {
            "WPA2".to_owned()
        } else if has_wpa1 {
            "WPA1".to_owned()
        } else {
            "WPA2".to_owned()
        }
    } else if owe {
        "OWE".to_owned()
    } else if wep || privacy {
        "WEP".to_owned()
    } else {
        "--".to_owned()
    };

    let secured = security != "--";
    let is_enterprise = enterprise
        || security.contains("802.1X")
        || security.contains("EAP")
        || security.contains("Enterprise");
    (security, secured, is_enterprise)
}

fn better_ap(
    candidate: &ApInfo,
    candidate_connected: bool,
    current: &ApInfo,
    current_connected: bool,
) -> bool {
    match (candidate_connected, current_connected) {
        (true, false) => true,
        (false, true) => false,
        _ => {
            if candidate.signal != current.signal {
                candidate.signal > current.signal
            } else if candidate.frequency != current.frequency {
                candidate.frequency > current.frequency
            } else {
                candidate.bssid < current.bssid
            }
        }
    }
}

fn group_for(connected: bool, existing: bool) -> String {
    if connected {
        "connected".to_owned()
    } else if existing {
        "saved".to_owned()
    } else {
        "available".to_owned()
    }
}

fn wifi_sort_key(
    row: &WifiRow,
) -> (
    std::cmp::Reverse<bool>,
    std::cmp::Reverse<bool>,
    std::cmp::Reverse<u8>,
    String,
) {
    (
        std::cmp::Reverse(row.connected),
        std::cmp::Reverse(row.existing),
        std::cmp::Reverse(row.signal),
        row.ssid.clone(),
    )
}

/// 按 SSID 去重聚合 AP：优先保留已连接/最强信号，输出按界面规则排序。
pub fn aggregate_aps(
    aps: &[ApInfo],
    active_ssid: Option<&str>,
    active_bssid: Option<&str>,
    existing_ssids: &BTreeSet<String>,
    previous_ssids: &BTreeSet<String>,
) -> Vec<WifiRow> {
    let mut grouped: BTreeMap<&str, Vec<&ApInfo>> = BTreeMap::new();
    for ap in aps {
        if ap.ssid.is_empty() {
            continue;
        }
        grouped.entry(ap.ssid.as_str()).or_default().push(ap);
    }

    let mut rows = Vec::new();
    for (ssid, candidates) in grouped {
        let is_active_ssid = active_ssid == Some(ssid);
        let best = candidates.iter().copied().fold(None, |acc: Option<(&ApInfo, bool)>, ap| {
            let connected = is_active_ssid || active_bssid == Some(ap.bssid.as_str());
            match acc {
                None => Some((ap, connected)),
                Some((current, current_connected)) => {
                    if better_ap(ap, connected, current, current_connected) {
                        Some((ap, connected))
                    } else {
                        Some((current, current_connected))
                    }
                }
            }
        });
        let Some((best, connected)) = best else {
            continue;
        };
        let existing = existing_ssids.contains(ssid);
        rows.push(WifiRow {
            key: ssid.to_owned(),
            ssid: ssid.to_owned(),
            bssid: best.bssid.clone(),
            signal: best.signal,
            frequency: best.frequency,
            security: best.security.clone(),
            secured: best.secured,
            connected,
            existing,
            cached: previous_ssids.contains(ssid),
            enterprise: best.enterprise,
            in_use: connected,
            group: group_for(connected, existing),
        });
    }
    rows.sort_by_key(wifi_sort_key);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;

    fn ap(ssid: &str, bssid: &str, signal: u8, frequency: u32, flags: u32, wpa: u32, rsn: u32) -> ApInfo {
        let (security, secured, enterprise) = parse_security(flags, wpa, rsn);
        ApInfo {
            ssid: ssid.to_owned(),
            bssid: bssid.to_owned(),
            signal,
            frequency,
            security,
            secured,
            enterprise,
        }
    }

    #[test]
    fn security_parsing_matches_nmcli_style() {
        assert_eq!(parse_security(0, 0, 0), ("--".to_owned(), false, false));
        assert_eq!(
            parse_security(AP_FLAGS_PRIVACY, 0, 0),
            ("WEP".to_owned(), true, false)
        );
        assert_eq!(
            parse_security(AP_FLAGS_PRIVACY, AP_SEC_KEY_MGMT_PSK, 0),
            ("WPA1".to_owned(), true, false)
        );
        assert_eq!(
            parse_security(AP_FLAGS_PRIVACY, 0, AP_SEC_KEY_MGMT_PSK),
            ("WPA2".to_owned(), true, false)
        );
        assert_eq!(
            parse_security(AP_FLAGS_PRIVACY, 0, AP_SEC_KEY_MGMT_SAE),
            ("WPA3".to_owned(), true, false)
        );
        assert_eq!(
            parse_security(
                AP_FLAGS_PRIVACY,
                0,
                AP_SEC_KEY_MGMT_PSK | AP_SEC_KEY_MGMT_SAE
            ),
            ("WPA2/WPA3".to_owned(), true, false)
        );
        assert_eq!(
            parse_security(
                AP_FLAGS_PRIVACY,
                AP_SEC_KEY_MGMT_PSK,
                AP_SEC_KEY_MGMT_PSK
            ),
            ("WPA1/WPA2".to_owned(), true, false)
        );
        let (security, secured, enterprise) =
            parse_security(AP_FLAGS_PRIVACY, 0, AP_SEC_KEY_MGMT_802_1X);
        assert_eq!(security, "WPA2 802.1X");
        assert!(secured);
        assert!(enterprise);
        assert_eq!(
            parse_security(AP_FLAGS_PRIVACY, 0, AP_SEC_KEY_MGMT_EAP_SUITE_B_192),
            ("WPA3 802.1X".to_owned(), true, true)
        );
        let (security, secured, enterprise) =
            parse_security(AP_FLAGS_PRIVACY, 0, AP_SEC_KEY_MGMT_OWE);
        assert_eq!(security, "OWE");
        assert!(secured);
        assert!(!enterprise);
    }

    #[test]
    fn aggregate_aps_dedups_and_sorts() {
        let mut existing = BTreeSet::new();
        existing.insert("Known".to_owned());
        let mut previous = BTreeSet::new();
        previous.insert("Old".to_owned());

        let aps = vec![
            ap("Known", "AA:01", 40, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("Known", "AA:02", 80, 5180, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("Open", "BB:01", 55, 2412, 0, 0, 0),
            ap("Alpha", "CC:01", 55, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("Active", "DD:01", 10, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("Old", "EE:01", 70, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("Active", "DD:02", 95, 5180, 0, 0, AP_SEC_KEY_MGMT_PSK),
        ];
        let rows = aggregate_aps(&aps, Some("Active"), Some("DD:02"), &existing, &previous);
        let order: Vec<&str> = rows.iter().map(|row| row.ssid.as_str()).collect();
        assert_eq!(
            order,
            vec!["Active", "Known", "Old", "Alpha", "Open"],
            "connected > saved > 信号降序 > ssid 升序"
        );
        let active = &rows[0];
        assert_eq!(active.bssid, "DD:02");
        assert_eq!(active.signal, 95);
        assert!(active.connected && active.in_use && !active.existing);
        assert_eq!(active.group, "connected");
        let known = &rows[1];
        assert_eq!(known.bssid, "AA:02", "同 SSID 取最强 AP");
        assert_eq!(known.signal, 80);
        assert!(known.existing);
        assert_eq!(known.group, "saved");
        let old = &rows[2];
        assert!(old.cached, "上一轮已在热缓存里的 SSID 标 cached");
        assert_eq!(old.group, "available");
        assert_eq!(rows[3].ssid, "Alpha", "同信号按 ssid 升序");
    }

    #[test]
    fn wifi_delta_round_trips_through_state_merge() {
        let mut aps1 = vec![
            ap("A", "AA:01", 50, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("B", "BB:01", 70, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
            ap("C", "CC:01", 30, 2412, 0, 0, AP_SEC_KEY_MGMT_PSK),
        ];
        let existing = BTreeSet::new();
        let previous = BTreeSet::new();
        let old_rows = aggregate_aps(&aps1, None, None, &existing, &previous);

        aps1[2].signal = 90;
        aps1[2].bssid = "CC:02".to_owned();
        aps1.retain(|entry| entry.ssid != "B");
        aps1.push(ap("D", "DD:01", 60, 5180, 0, 0, AP_SEC_KEY_MGMT_PSK));
        let new_rows = aggregate_aps(&aps1, None, None, &existing, &previous);

        let ops = diff_rows(&wifi_row_pairs(&old_rows), &wifi_row_pairs(&new_rows));
        assert!(ops.iter().any(|op| matches!(op, ListOp::Patch { .. })));
        assert!(ops.iter().any(|op| matches!(op, ListOp::Remove { key } if key == "B")));
        assert!(ops.iter().any(|op| matches!(op, ListOp::Upsert { key, .. } if key == "D")));

        let mut merged = Value::object([("rows", wifi_rows_value(&old_rows))]);
        state::apply_list_ops(&mut merged, &ops).expect("apply delta");
        let rows = match merged.get("rows") {
            Some(Value::Array(rows)) => rows.clone(),
            other => panic!("unexpected rows: {other:?}"),
        };
        let normalize = |row: &Value| row.to_string_map().expect("row map");
        let expected: Vec<_> = new_rows
            .iter()
            .map(|row| normalize(&row.to_value()))
            .collect();
        let actual: Vec<_> = rows.iter().map(normalize).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn wifi_delta_moves_without_rewriting_unchanged_rows() {
        let a = WifiRow {
            key: "A".to_owned(),
            ssid: "A".to_owned(),
            bssid: "AA".to_owned(),
            signal: 50,
            frequency: 2412,
            security: "WPA2".to_owned(),
            secured: true,
            connected: false,
            existing: false,
            cached: false,
            enterprise: false,
            in_use: false,
            group: "available".to_owned(),
        };
        let mut b = a.clone();
        b.key = "B".to_owned();
        b.ssid = "B".to_owned();
        b.signal = 40;
        let ops = diff_rows(
            &wifi_row_pairs(&[a.clone(), b.clone()]),
            &wifi_row_pairs(&[b, a]),
        );
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ListOp::Move { key, index } if key == "B" && *index == 0
        ));
    }

    #[test]
    fn vpn_rows_merge_active_state() {
        let profiles = vec![
            VpnProfile {
                uuid: "u1".to_owned(),
                name: "Work".to_owned(),
            },
            VpnProfile {
                uuid: "u2".to_owned(),
                name: "Home".to_owned(),
            },
        ];
        let rows = build_vpn_rows(
            &profiles,
            &[VpnActive {
                uuid: "u2".to_owned(),
                device: "wg0".to_owned(),
            }],
        );
        assert_eq!(rows[0].uuid, "u1");
        assert!(!rows[0].active);
        assert_eq!(rows[1].device, "wg0");
        assert!(rows[1].active);
        let state = VpnState {
            available: true,
            ..VpnState::default()
        };
        let flags = vpn_flags_value(&rows, &state);
        assert_eq!(flags.as_bool("hasActiveConnection"), Some(true));
        assert_eq!(flags.as_bool("hasVpnProfiles"), Some(true));
        let snapshot = vpn_snapshot_value(&rows, &state);
        assert_eq!(snapshot.get("rows").and_then(|v| match v {
            Value::Array(rows) => Some(rows.len()),
            _ => None,
        }), Some(2));
    }

    #[test]
    fn changed_fields_only_returns_differences() {
        let old = Value::object([
            ("wifiEnabled", Value::Bool(true)),
            ("lastError", Value::from("")),
        ]);
        let new = Value::object([
            ("wifiEnabled", Value::Bool(false)),
            ("lastError", Value::from("")),
        ]);
        let patch = changed_fields(&old, &new).expect("patch");
        assert_eq!(patch.as_bool("wifiEnabled"), Some(false));
        assert!(patch.get("lastError").is_none());
        assert!(changed_fields(&new, &new).is_none());
    }
}

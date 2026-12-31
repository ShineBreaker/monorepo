//! NetworkManager 原生 D-Bus 访问层（Safe Rust + zbus 阻塞 API）。
//!
//! zbus 默认 feature 使用 async-io reactor；这里在共享 tokio 运行时的
//! blocking 池中调用阻塞 API，避免在 tokio worker 上阻塞事件循环。

use std::collections::{BTreeSet, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use nosd_protocol::Value;
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value as ZValue};

use super::model::{
    parse_security, ApInfo, EthernetInterface, SnapshotData, VpnActive, VpnProfile,
};

pub const NM_DEST: &str = "org.freedesktop.NetworkManager";
pub const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const DEVICE_ETHERNET: u32 = 1;
const DEVICE_WIFI: u32 = 2;
const STATE_UNMANAGED: u32 = 10;
const STATE_ACTIVATED: u32 = 100;
const ACTIVE_STATE_ACTIVATED: u32 = 2;

#[zbus::proxy(gen_async = false, interface = "org.freedesktop.NetworkManager")]
trait Nm {
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn set_wireless_enabled(&self, enabled: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn connectivity(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    #[zbus(property)]
    fn active_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn activate_connection(
        &self,
        connection: ObjectPath<'_>,
        device: ObjectPath<'_>,
        specific_object: ObjectPath<'_>,
    ) -> zbus::Result<OwnedObjectPath>;

    fn deactivate_connection(&self, connection: ObjectPath<'_>) -> zbus::Result<()>;

    fn add_and_activate_connection(
        &self,
        connection: HashMap<String, HashMap<String, ZValue<'static>>>,
        device: ObjectPath<'_>,
        specific_object: ObjectPath<'_>,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
}

#[zbus::proxy(gen_async = false, interface = "org.freedesktop.NetworkManager.Device")]
trait NmDevice {
    #[zbus(property, name = "Interface")]
    fn interface_name(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn active_connection(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn ip4_config(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn ip6_config(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn hw_address(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.Device.Wired"
)]
trait NmWired {
    #[zbus(property)]
    fn speed(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn hw_address(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.Device.Wireless"
)]
trait NmWireless {
    #[zbus(property)]
    fn access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn bitrate(&self) -> zbus::Result<u32>;

    fn get_access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn request_scan(&self, options: HashMap<String, ZValue<'static>>) -> zbus::Result<()>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.AccessPoint"
)]
trait NmAccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;

    #[zbus(property)]
    fn flags(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn wpa_flags(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn rsn_flags(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;

    #[zbus(property)]
    fn frequency(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn bssid(&self) -> zbus::Result<Vec<u8>>;

    #[zbus(property, name = "HwAddress")]
    fn hw_address(&self) -> zbus::Result<String>;
}

#[zbus::proxy(gen_async = false, interface = "org.freedesktop.NetworkManager.IP4Config")]
trait NmIp4Config {
    #[zbus(property)]
    fn address_data(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;

    #[zbus(property)]
    fn gateway(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn nameserver_data(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
}

#[zbus::proxy(gen_async = false, interface = "org.freedesktop.NetworkManager.IP6Config")]
trait NmIp6Config {
    #[zbus(property)]
    fn address_data(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;

    #[zbus(property)]
    fn gateway(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn nameserver_data(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.Settings"
)]
trait NmSettings {
    fn list_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.Settings.Connection"
)]
trait NmConnection {
    fn get_settings(&self) -> zbus::Result<HashMap<String, HashMap<String, OwnedValue>>>;

    fn delete(&self) -> zbus::Result<()>;
}

#[zbus::proxy(
    gen_async = false,
    interface = "org.freedesktop.NetworkManager.Connection.Active"
)]
trait NmActiveConnection {
    #[zbus(property, name = "Connection")]
    fn settings_connection(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn uuid(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

/// 已保存连接配置的轻量摘要。
#[derive(Clone, Debug)]
pub struct ProfileRecord {
    pub path: String,
    pub uuid: String,
    pub name: String,
    pub kind: String,
    pub ssid: String,
}

/// 当前激活连接的轻量摘要。
#[derive(Clone, Debug)]
pub struct ActiveRecord {
    pub path: String,
    pub connection_path: String,
    pub uuid: String,
    pub id: String,
    pub state: u32,
    pub devices: Vec<String>,
}

/// NM 设备摘要，命令路由用（Wi-Fi 设备路径 / 有线接口名）。
#[derive(Clone, Debug)]
pub struct DeviceRecord {
    pub path: String,
    pub interface: String,
    pub device_type: u32,
}

/// AP 表聚合输入。
#[derive(Clone, Debug)]
pub struct WifiInputs {
    pub aps: Vec<ApInfo>,
    pub active_ssid: Option<String>,
    pub active_bssid: Option<String>,
    pub existing_ssids: BTreeSet<String>,
}

/// VPN 行聚合输入。
#[derive(Clone, Debug)]
pub struct VpnInputs {
    pub profiles: Vec<VpnProfile>,
    pub active: Vec<VpnActive>,
}

/// 一次完整查询的结果：发布快照 + 命令路由所需缓存。
#[derive(Clone, Debug)]
pub struct FetchResult {
    pub snapshot: SnapshotData,
    pub wifi: WifiInputs,
    pub vpn: VpnInputs,
    pub devices: Vec<DeviceRecord>,
    pub profiles: Vec<ProfileRecord>,
    pub active: Vec<ActiveRecord>,
}

/// `network.connect` 的参数。
#[derive(Clone, Debug, Default)]
pub struct ConnectParams {
    pub ssid: String,
    pub password: String,
    pub hidden: bool,
    pub security: String,
    pub identity: String,
    pub eap: String,
    pub phase2: String,
    pub anon_identity: String,
    pub ca_cert: String,
}

#[derive(Clone)]
pub struct Backend {
    conn: Connection,
}

fn err<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

fn object_path(path: &str) -> Result<ObjectPath<'_>, String> {
    ObjectPath::try_from(path).map_err(err)
}

fn owned_string(value: &OwnedValue) -> Option<String> {
    let cloned = value.try_clone().ok()?;
    String::try_from(cloned).ok()
}

fn owned_bytes(value: &OwnedValue) -> Option<Vec<u8>> {
    let cloned = value.try_clone().ok()?;
    Vec::<u8>::try_from(cloned).ok()
}

fn format_mac(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn state_name(state: u32) -> &'static str {
    match state {
        0 => "unknown",
        10 => "unmanaged",
        20 => "unavailable",
        30 => "disconnected",
        40 => "prepare",
        50 => "config",
        60 => "need-auth",
        70 => "ip-config",
        80 => "ip-check",
        90 => "secondaries",
        100 => "connected",
        110 => "deactivating",
        120 => "failed",
        _ => "unknown",
    }
}

fn connectivity_name(code: u32) -> &'static str {
    match code {
        2 => "portal",
        3 => "limited",
        4 => "full",
        _ => "unknown",
    }
}

fn channel_for_frequency(frequency: u32) -> String {
    if (2412..=2484).contains(&frequency) {
        if frequency == 2484 {
            "14".to_owned()
        } else {
            ((frequency - 2407) / 5).to_string()
        }
    } else if (5180..=5885).contains(&frequency) {
        ((frequency - 5000) / 5).to_string()
    } else if (5955..=7115).contains(&frequency) {
        ((frequency - 5950) / 5).to_string()
    } else {
        String::new()
    }
}

fn band_label(frequency: u32) -> String {
    if (5925..=7125).contains(&frequency) {
        "6 GHz".to_owned()
    } else if (5150..5925).contains(&frequency) {
        "5 GHz".to_owned()
    } else if (2400..=2500).contains(&frequency) {
        "2.4 GHz".to_owned()
    } else if frequency == 0 {
        String::new()
    } else {
        format!("{frequency} MHz")
    }
}

fn rate_label(bitrate_kbit: u32) -> String {
    if bitrate_kbit == 0 {
        return String::new();
    }
    if bitrate_kbit.is_multiple_of(1000) {
        format!("{} Mbit/s", bitrate_kbit / 1000)
    } else {
        format!("{:.1} Mbit/s", f64::from(bitrate_kbit) / 1000.0)
    }
}

fn strings_value(items: Vec<String>) -> Value {
    Value::Array(items.into_iter().map(Value::from).collect())
}

fn extract_addresses(entries: &[HashMap<String, OwnedValue>]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in entries {
        if let Some(address) = entry.get("address").and_then(owned_string) {
            if !address.is_empty() && !out.contains(&address) {
                out.push(address);
            }
        }
    }
    out
}

fn extract_nameservers(entries: &[HashMap<String, OwnedValue>]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in entries {
        if let Some(address) = entry.get("address").and_then(owned_string) {
            if !address.is_empty() && !out.contains(&address) {
                out.push(address);
            }
        }
    }
    out
}

struct IpDetails {
    ipv4: String,
    gateway4: String,
    dns4: Vec<String>,
    ipv6: Vec<String>,
    gateway6: Vec<String>,
    dns6: Vec<String>,
}

fn fetch_ip_details(conn: &Connection, ip4_path: &str, ip6_path: &str) -> IpDetails {
    let mut details = IpDetails {
        ipv4: String::new(),
        gateway4: String::new(),
        dns4: Vec::new(),
        ipv6: Vec::new(),
        gateway6: Vec::new(),
        dns6: Vec::new(),
    };
    if !ip4_path.is_empty() && ip4_path != "/" {
        if let Ok(proxy) = NmIp4ConfigProxy::new(conn, NM_DEST, ip4_path) {
            let addresses = proxy
                .address_data()
                .map(|entries| extract_addresses(&entries))
                .unwrap_or_default();
            if let Some(first) = addresses.first() {
                details.ipv4 = first.clone();
            }
            details.gateway4 = proxy.gateway().unwrap_or_default();
            details.dns4 = proxy
                .nameserver_data()
                .map(|entries| extract_nameservers(&entries))
                .unwrap_or_default();
        }
    }
    if !ip6_path.is_empty() && ip6_path != "/" {
        if let Ok(proxy) = NmIp6ConfigProxy::new(conn, NM_DEST, ip6_path) {
            details.ipv6 = proxy
                .address_data()
                .map(|entries| extract_addresses(&entries))
                .unwrap_or_default();
            let gateway = proxy.gateway().unwrap_or_default();
            if !gateway.is_empty() {
                details.gateway6.push(gateway);
            }
            details.dns6 = proxy
                .nameserver_data()
                .map(|entries| extract_nameservers(&entries))
                .unwrap_or_default();
        }
    }
    details
}

fn details_value(
    connection_name: &str,
    hw_addr: &str,
    speed: &str,
    ifname: &str,
    ip: &IpDetails,
) -> Vec<(Value, Value)> {
    vec![
        (
            Value::from("connectionName"),
            Value::from(connection_name.to_owned()),
        ),
        (Value::from("ipv4"), Value::from(ip.ipv4.clone())),
        (Value::from("gateway4"), Value::from(ip.gateway4.clone())),
        (Value::from("dns4"), strings_value(ip.dns4.clone())),
        (Value::from("ipv6"), strings_value(ip.ipv6.clone())),
        (Value::from("gateway6"), strings_value(ip.gateway6.clone())),
        (Value::from("dns6"), strings_value(ip.dns6.clone())),
        (Value::from("hwAddr"), Value::from(hw_addr.to_owned())),
        (Value::from("speed"), Value::from(speed.to_owned())),
        (Value::from("ifname"), Value::from(ifname.to_owned())),
    ]
}

fn profile_from_settings(
    path: &str,
    settings: &HashMap<String, HashMap<String, OwnedValue>>,
) -> Option<ProfileRecord> {
    let connection = settings.get("connection")?;
    let uuid = connection.get("uuid").and_then(owned_string)?;
    let name = connection
        .get("id")
        .and_then(owned_string)
        .unwrap_or_else(|| uuid.clone());
    let kind = connection.get("type").and_then(owned_string)?;
    let ssid = settings
        .get("802-11-wireless")
        .and_then(|section| section.get("ssid"))
        .and_then(owned_bytes)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    Some(ProfileRecord {
        path: path.to_owned(),
        uuid,
        name,
        kind,
        ssid,
    })
}

fn fetch_access_point(conn: &Connection, path: &str) -> Option<(String, ApInfo)> {
    let proxy = NmAccessPointProxy::new(conn, NM_DEST, path).ok()?;
    let ssid_bytes = proxy.ssid().ok()?;
    if ssid_bytes.is_empty() {
        return None;
    }
    let flags = proxy.flags().unwrap_or(0);
    let wpa_flags = proxy.wpa_flags().unwrap_or(0);
    let rsn_flags = proxy.rsn_flags().unwrap_or(0);
    let (security, secured, enterprise) = parse_security(flags, wpa_flags, rsn_flags);
    let bssid = proxy
        .bssid()
        .ok()
        .filter(|bytes| !bytes.is_empty())
        .map(|bytes| format_mac(&bytes))
        .or_else(|| {
            proxy
                .hw_address()
                .ok()
                .filter(|address| !address.is_empty())
                .map(|address| address.to_ascii_uppercase())
        })
        .unwrap_or_default();
    Some((
        bssid.clone(),
        ApInfo {
            ssid: String::from_utf8_lossy(&ssid_bytes).into_owned(),
            bssid,
            signal: proxy.strength().unwrap_or(0).min(100),
            frequency: proxy.frequency().unwrap_or(0),
            security,
            secured,
            enterprise,
        },
    ))
}

fn generate_uuid() -> String {
    if let Ok(text) = std::fs::read_to_string("/proc/sys/kernel/random/uuid") {
        let trimmed = text.trim();
        if trimmed.len() >= 36 {
            return trimmed.to_owned();
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let pid = u128::from(std::process::id());
    let mixed = nanos ^ (pid << 32);
    let a = (mixed & 0xffff_ffff) as u32;
    let b = ((mixed >> 32) & 0xffff) as u16;
    let c = ((mixed >> 48) & 0x0fff) as u16 | 0x4000;
    let d = ((mixed >> 60) & 0x3fff) as u16 | 0x8000;
    let e = (mixed >> 80) & 0xffff_ffff_ffff;
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

fn wifi_settings(
    params: &ConnectParams,
) -> HashMap<String, HashMap<String, ZValue<'static>>> {
    let mut settings: HashMap<String, HashMap<String, ZValue<'static>>> = HashMap::new();

    let mut connection: HashMap<String, ZValue<'static>> = HashMap::new();
    connection.insert("id".to_owned(), ZValue::from(params.ssid.clone()));
    connection.insert(
        "type".to_owned(),
        ZValue::from("802-11-wireless".to_owned()),
    );
    connection.insert("uuid".to_owned(), ZValue::from(generate_uuid()));
    settings.insert("connection".to_owned(), connection);

    let mut wireless: HashMap<String, ZValue<'static>> = HashMap::new();
    wireless.insert(
        "ssid".to_owned(),
        ZValue::from(params.ssid.as_bytes().to_vec()),
    );
    wireless.insert("mode".to_owned(), ZValue::from("infrastructure".to_owned()));
    wireless.insert("hidden".to_owned(), ZValue::from(params.hidden));
    settings.insert("802-11-wireless".to_owned(), wireless);

    let security = params.security.to_ascii_lowercase();
    let enterprise_security =
        security.contains("eap") || security.contains("802.1x") || security.contains("enterprise");
    if !security.is_empty() && security != "open" && security != "--" {
        let mut sec: HashMap<String, ZValue<'static>> = HashMap::new();
        if security == "wep" {
            sec.insert("key-mgmt".to_owned(), ZValue::from("none".to_owned()));
            sec.insert("wep-key0".to_owned(), ZValue::from(params.password.clone()));
            sec.insert("wep-key-type".to_owned(), ZValue::from(1i32));
            settings.insert("802-11-wireless-security".to_owned(), sec);
        } else if enterprise_security {
            sec.insert("key-mgmt".to_owned(), ZValue::from("wpa-eap".to_owned()));
            settings.insert("802-11-wireless-security".to_owned(), sec);
            let mut eap: HashMap<String, ZValue<'static>> = HashMap::new();
            let eap_method = if params.eap.is_empty() {
                "peap".to_owned()
            } else {
                params.eap.clone()
            };
            let phase2 = if params.phase2.is_empty() {
                "mschapv2".to_owned()
            } else {
                params.phase2.clone()
            };
            eap.insert("eap".to_owned(), ZValue::from(eap_method));
            eap.insert("phase2-auth".to_owned(), ZValue::from(phase2));
            eap.insert("identity".to_owned(), ZValue::from(params.identity.clone()));
            eap.insert("password".to_owned(), ZValue::from(params.password.clone()));
            if !params.anon_identity.is_empty() {
                eap.insert(
                    "anonymous-identity".to_owned(),
                    ZValue::from(params.anon_identity.clone()),
                );
            }
            if !params.ca_cert.is_empty() {
                eap.insert(
                    "ca-cert".to_owned(),
                    ZValue::from(params.ca_cert.as_bytes().to_vec()),
                );
            }
            settings.insert("802-1x".to_owned(), eap);
        } else if security == "sae" || security == "wpa3" || security.starts_with("wpa3 ") {
            sec.insert("key-mgmt".to_owned(), ZValue::from("sae".to_owned()));
            sec.insert("psk".to_owned(), ZValue::from(params.password.clone()));
            settings.insert("802-11-wireless-security".to_owned(), sec);
        } else {
            sec.insert("key-mgmt".to_owned(), ZValue::from("wpa-psk".to_owned()));
            sec.insert("psk".to_owned(), ZValue::from(params.password.clone()));
            settings.insert("802-11-wireless-security".to_owned(), sec);
        }
    }

    let mut ipv4: HashMap<String, ZValue<'static>> = HashMap::new();
    ipv4.insert("method".to_owned(), ZValue::from("auto".to_owned()));
    settings.insert("ipv4".to_owned(), ipv4);
    let mut ipv6: HashMap<String, ZValue<'static>> = HashMap::new();
    ipv6.insert("method".to_owned(), ZValue::from("auto".to_owned()));
    settings.insert("ipv6".to_owned(), ipv6);
    settings
}

impl Backend {
    pub fn new(conn: Connection) -> Self {
        Self { conn }
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// 探测 System bus 上是否存在可访问的 NetworkManager。
    pub fn probe(&self) -> bool {
        let Ok(proxy) = NmProxy::new(&self.conn, NM_DEST, NM_PATH) else {
            return false;
        };
        proxy.connectivity().is_ok()
    }

    /// 查询 NetworkManager 当前全量状态。
    pub fn fetch(&self) -> Result<FetchResult, String> {
        let root = NmProxy::new(&self.conn, NM_DEST, NM_PATH).map_err(err)?;
        let wireless_enabled = root.wireless_enabled().unwrap_or(false);
        let connectivity_code = root.connectivity().map_err(err)?;
        let device_paths = root.devices().map_err(err)?;
        let active_paths = root.active_connections().map_err(err)?;

        let mut active = Vec::new();
        for path in &active_paths {
            let Ok(proxy) = NmActiveConnectionProxy::new(&self.conn, NM_DEST, path.as_str()) else {
                continue;
            };
            active.push(ActiveRecord {
                path: path.as_str().to_owned(),
                connection_path: proxy
                    .settings_connection()
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
                uuid: proxy.uuid().unwrap_or_default(),
                id: proxy.id().unwrap_or_default(),
                state: proxy.state().unwrap_or(0),
                devices: proxy
                    .devices()
                    .map(|paths| paths.iter().map(|p| p.to_string()).collect())
                    .unwrap_or_default(),
            });
        }

        let settings = NmSettingsProxy::new(&self.conn, NM_DEST, NM_SETTINGS_PATH).map_err(err)?;
        let connection_paths = settings.list_connections().map_err(err)?;
        let mut profiles = Vec::new();
        for path in &connection_paths {
            let Ok(proxy) = NmConnectionProxy::new(&self.conn, NM_DEST, path.as_str()) else {
                continue;
            };
            let Ok(raw) = proxy.get_settings() else {
                continue;
            };
            if let Some(record) = profile_from_settings(path.as_str(), &raw) {
                profiles.push(record);
            }
        }

        let mut existing_ssids = BTreeSet::new();
        let mut vpn_profiles = Vec::new();
        for profile in &profiles {
            if profile.kind == "802-11-wireless" && !profile.ssid.is_empty() {
                existing_ssids.insert(profile.ssid.clone());
            }
            if profile.kind == "vpn" || profile.kind == "wireguard" {
                vpn_profiles.push(VpnProfile {
                    uuid: profile.uuid.clone(),
                    name: profile.name.clone(),
                });
            }
        }

        let mut devices = Vec::new();
        let mut ethernet_interfaces = Vec::new();
        let mut wifi_available = false;
        let mut ethernet_available = false;
        let mut active_ethernet_if = String::new();
        let mut active_ethernet_details = Value::Map(Vec::new());
        let mut active_wifi_if = String::new();
        let mut active_wifi_details = Value::Map(Vec::new());
        let mut active_wifi_connection = String::new();
        let mut active_access_point = String::new();
        let mut wifi_hw = String::new();
        let mut wifi_ip_paths = (String::new(), String::new());
        let mut wifi_bitrate = 0u32;
        let mut ap_by_path: HashMap<String, ApInfo> = HashMap::new();
        let mut ap_order: Vec<String> = Vec::new();

        for path in &device_paths {
            let Ok(dev) = NmDeviceProxy::new(&self.conn, NM_DEST, path.as_str()) else {
                continue;
            };
            let interface = dev.interface_name().unwrap_or_default();
            let device_type = dev.device_type().unwrap_or(0);
            let state = dev.state().unwrap_or(0);
            if state == STATE_UNMANAGED {
                continue;
            }
            let active_connection = dev
                .active_connection()
                .map(|p| p.to_string())
                .unwrap_or_default();
            let ip4_path = dev
                .ip4_config()
                .map(|p| p.to_string())
                .unwrap_or_default();
            let ip6_path = dev
                .ip6_config()
                .map(|p| p.to_string())
                .unwrap_or_default();
            let device_hw = dev.hw_address().ok();
            devices.push(DeviceRecord {
                path: path.as_str().to_owned(),
                interface: interface.clone(),
                device_type,
            });

            if device_type == DEVICE_ETHERNET {
                ethernet_available = true;
                let wired = NmWiredProxy::new(&self.conn, NM_DEST, path.as_str()).ok();
                let speed = wired
                    .as_ref()
                    .and_then(|proxy| proxy.speed().ok())
                    .unwrap_or(0);
                let hw = device_hw
                    .clone()
                    .or_else(|| wired.as_ref().and_then(|proxy| proxy.hw_address().ok()))
                    .unwrap_or_default();
                let connected = state == STATE_ACTIVATED;
                let active_entry = active.iter().find(|entry| entry.path == active_connection);
                let connection_name = active_entry.map(|entry| entry.id.clone()).unwrap_or_default();
                ethernet_interfaces.push(EthernetInterface {
                    ifname: interface.clone(),
                    state: state_name(state).to_owned(),
                    connected,
                    connection_name: connection_name.clone(),
                });
                if connected && active_ethernet_if.is_empty() {
                    active_ethernet_if = interface.clone();
                    let ip = fetch_ip_details(&self.conn, &ip4_path, &ip6_path);
                    let speed_text = if speed > 0 {
                        format!("{speed} Mb/s")
                    } else {
                        String::new()
                    };
                    active_ethernet_details = Value::Map(details_value(
                        &connection_name,
                        &hw,
                        &speed_text,
                        &interface,
                        &ip,
                    ));
                }
            } else if device_type == DEVICE_WIFI {
                wifi_available = true;
                let wireless = NmWirelessProxy::new(&self.conn, NM_DEST, path.as_str()).ok();
                let access_point_path = wireless
                    .as_ref()
                    .and_then(|proxy| proxy.active_access_point().ok())
                    .map(|p| p.to_string())
                    .unwrap_or_default();
                let bitrate = wireless
                    .as_ref()
                    .and_then(|proxy| proxy.bitrate().ok())
                    .unwrap_or(0);
                let access_points = wireless
                    .as_ref()
                    .and_then(|proxy| {
                        proxy
                            .access_points()
                            .ok()
                            .or_else(|| proxy.get_access_points().ok())
                    })
                    .unwrap_or_default();
                for ap_path in access_points {
                    let raw = ap_path.as_str().to_owned();
                    if !ap_by_path.contains_key(&raw) {
                        if let Some((_bssid, info)) = fetch_access_point(&self.conn, &raw) {
                            ap_by_path.insert(raw.clone(), info);
                            ap_order.push(raw);
                        }
                    }
                }
                if state == STATE_ACTIVATED && active_wifi_if.is_empty() {
                    active_wifi_if = interface.clone();
                    active_wifi_connection = active_connection.clone();
                    active_access_point = access_point_path;
                    wifi_hw = device_hw.unwrap_or_default();
                    wifi_ip_paths = (ip4_path, ip6_path);
                    wifi_bitrate = bitrate;
                }
            }
        }

        let active_wifi_record = active
            .iter()
            .find(|entry| entry.path == active_wifi_connection);
        let active_profile = active_wifi_record.and_then(|record| {
            profiles.iter().find(|profile| {
                profile.path == record.connection_path
                    || (!record.uuid.is_empty() && profile.uuid == record.uuid)
            })
        });
        let active_wifi_ssid = ap_by_path
            .get(&active_access_point)
            .map(|ap| ap.ssid.clone())
            .or_else(|| {
                active_profile
                    .filter(|profile| profile.kind == "802-11-wireless")
                    .map(|profile| profile.ssid.clone())
            });
        let active_wifi_bssid = ap_by_path
            .get(&active_access_point)
            .map(|ap| ap.bssid.clone());
        let active_wifi_signal = ap_by_path
            .get(&active_access_point)
            .map(|ap| ap.signal)
            .unwrap_or(0);

        let wifi_connected = !active_wifi_if.is_empty();
        if wifi_connected {
            let ip = fetch_ip_details(&self.conn, &wifi_ip_paths.0, &wifi_ip_paths.1);
            let rate = rate_label(wifi_bitrate);
            let band = band_label(
                ap_by_path
                    .get(&active_access_point)
                    .map(|ap| ap.frequency)
                    .unwrap_or(0),
            );
            let channel = channel_for_frequency(
                ap_by_path
                    .get(&active_access_point)
                    .map(|ap| ap.frequency)
                    .unwrap_or(0),
            );
            let enhanced_band = if channel.is_empty() {
                band
            } else {
                format!("{band} / {channel}")
            };
            let connection_name = active_wifi_record
                .map(|record| record.id.clone())
                .unwrap_or_default();
            let mut entries = details_value(
                &connection_name,
                &wifi_hw,
                "",
                &active_wifi_if,
                &ip,
            );
            entries.push((Value::from("rate"), Value::from(rate.clone())));
            entries.push((Value::from("rateShort"), Value::from(rate)));
            entries.push((Value::from("band"), Value::from(enhanced_band)));
            entries.push((Value::from("channel"), Value::from(channel)));
            entries.push((Value::from("width"), Value::from(String::new())));
            entries.push((
                Value::from("signal"),
                Value::Unsigned(u64::from(active_wifi_signal)),
            ));
            active_wifi_details = Value::Map(entries);
        }

        let device_interface: HashMap<&str, &str> = devices
            .iter()
            .map(|device| (device.path.as_str(), device.interface.as_str()))
            .collect();
        let mut vpn_active = Vec::new();
        for record in &active {
            if record.state != ACTIVE_STATE_ACTIVATED {
                continue;
            }
            let Some(profile) = profiles.iter().find(|profile| {
                profile.path == record.connection_path
                    || (!record.uuid.is_empty() && profile.uuid == record.uuid)
            }) else {
                continue;
            };
            if profile.kind != "vpn" && profile.kind != "wireguard" {
                continue;
            }
            let device = record
                .devices
                .iter()
                .find_map(|path| device_interface.get(path.as_str()).copied())
                .unwrap_or_default()
                .to_owned();
            vpn_active.push(VpnActive {
                uuid: profile.uuid.clone(),
                device,
            });
        }

        ethernet_interfaces.sort_by(|left, right| {
            right
                .connected
                .cmp(&left.connected)
                .then_with(|| left.ifname.cmp(&right.ifname))
        });

        let connectivity = connectivity_name(connectivity_code).to_owned();
        let internet_connectivity = connectivity == "full";
        let wifi_inputs = WifiInputs {
            aps: ap_order
                .iter()
                .filter_map(|path| ap_by_path.get(path).cloned())
                .collect(),
            active_ssid: active_wifi_ssid.clone(),
            active_bssid: active_wifi_bssid,
            existing_ssids,
        };

        Ok(FetchResult {
            snapshot: SnapshotData {
                available: true,
                wifi_available,
                ethernet_available,
                wifi_enabled: wireless_enabled,
                wifi_connected,
                ethernet_connected: !active_ethernet_if.is_empty(),
                airplane_mode_enabled: false,
                connectivity,
                internet_connectivity,
                scanning: false,
                connecting: false,
                last_error: String::new(),
                connecting_to: String::new(),
                disconnecting_from: String::new(),
                forgetting_network: String::new(),
                active_wifi_if: active_wifi_if.clone(),
                active_wifi_ssid: active_wifi_ssid.unwrap_or_default(),
                active_wifi_details,
                active_ethernet_if: active_ethernet_if.clone(),
                active_ethernet_details,
                ethernet_interfaces,
                wifi_count: 0,
            },
            wifi: wifi_inputs,
            vpn: VpnInputs {
                profiles: vpn_profiles,
                active: vpn_active,
            },
            devices,
            profiles,
            active,
        })
    }

    pub fn request_scan(&self, wifi_device_paths: &[String]) -> Result<(), String> {
        for path in wifi_device_paths {
            let proxy = NmWirelessProxy::new(&self.conn, NM_DEST, path.as_str()).map_err(err)?;
            let options: HashMap<String, ZValue<'static>> = HashMap::new();
            proxy.request_scan(options).map_err(err)?;
        }
        Ok(())
    }

    pub fn set_wireless_enabled(&self, enabled: bool) -> Result<(), String> {
        let proxy = NmProxy::new(&self.conn, NM_DEST, NM_PATH).map_err(err)?;
        proxy.set_wireless_enabled(enabled).map_err(err)
    }

    pub fn activate_connection(
        &self,
        profile_path: &str,
        device_path: &str,
    ) -> Result<(), String> {
        let proxy = NmProxy::new(&self.conn, NM_DEST, NM_PATH).map_err(err)?;
        proxy
            .activate_connection(
                object_path(profile_path)?,
                object_path(device_path)?,
                ObjectPath::from_static_str_unchecked("/"),
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn add_and_activate_wifi(
        &self,
        params: &ConnectParams,
        device_path: &str,
    ) -> Result<(), String> {
        let proxy = NmProxy::new(&self.conn, NM_DEST, NM_PATH).map_err(err)?;
        proxy
            .add_and_activate_connection(
                wifi_settings(params),
                object_path(device_path)?,
                ObjectPath::from_static_str_unchecked("/"),
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn deactivate_connection(&self, active_path: &str) -> Result<(), String> {
        let proxy = NmProxy::new(&self.conn, NM_DEST, NM_PATH).map_err(err)?;
        proxy
            .deactivate_connection(object_path(active_path)?)
            .map_err(err)
    }

    pub fn delete_connection(&self, profile_path: &str) -> Result<(), String> {
        let proxy = NmConnectionProxy::new(&self.conn, NM_DEST, profile_path).map_err(err)?;
        proxy.delete().map_err(err)
    }
}

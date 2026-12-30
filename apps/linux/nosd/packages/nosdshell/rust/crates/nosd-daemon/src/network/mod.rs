//! 网络域：NetworkManager D-Bus 事件采集、热缓存 Wi-Fi 列表与 RPC 路由。

mod dbus;
mod model;
mod rfkill;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nosd_protocol::{Call, Reply, Value};
use tokio::sync::mpsc::UnboundedSender;
use zbus::blocking::MessageIterator;
use zbus::MatchRule;

use crate::hub::{SharedHub, TopicEvent};
use crate::rpc::{error_reply, ok_reply};
use crate::runtime::Runtime;

use self::dbus::{Backend, ConnectParams, FetchResult};
use self::model::{
    aggregate_aps, build_vpn_rows, changed_fields, diff_rows, vpn_flags_value, vpn_row_pairs,
    vpn_snapshot_value, wifi_row_pairs, wifi_snapshot_value, SnapshotData, VpnRow, VpnState,
};

const TOPIC_STATE: &str = "network.state";
const TOPIC_WIFI: &str = "network.wifi";
const TOPIC_VPN: &str = "network.vpn";
const SCAN_STALE_SECS: u64 = 5;
const SIGNAL_DEBOUNCE_MS: u64 = 80;

/// 启动网络域。立即注册 RPC 并把 D-Bus 探测/首次 fetch 放到后台任务，
/// 保证 daemon 的 UDS socket 不被几十毫秒的系统总线查询拖慢。
pub fn install(hub: &SharedHub, runtime: &Arc<Runtime>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    register_available_rpc(hub, &tx);
    let hub_bg = hub.clone();
    let runtime_bg = runtime.clone();
    runtime.spawn(async move {
        let runtime_probe = runtime_bg.clone();
        let ready = match tokio::task::spawn_blocking(move || {
            let connection = runtime_probe.system_connection()?;
            let backend = Backend::new(connection);
            if !backend.probe() {
                return None;
            }
            backend.fetch().ok().map(|initial| (backend, initial))
        })
        .await
        {
            Ok(value) => value,
            Err(_) => None,
        };
        if let Some((backend, initial)) = ready {
            start_available(&hub_bg, &runtime_bg, backend, initial, tx, rx);
        } else {
            install_degraded(&hub_bg);
            drop(tx);
            drop(rx);
        }
    });
}

fn install_degraded(hub: &SharedHub) {
    eprintln!(
        "nosd-daemon: network: NetworkManager unavailable on system bus; publishing static snapshot"
    );
    let snapshot = SnapshotData::unavailable();
    hub.publish_snapshot(TOPIC_STATE, 1, snapshot.to_value());
    hub.publish_snapshot(TOPIC_WIFI, 1, wifi_snapshot_value(&[]));
    let vpn_state = VpnState {
        available: false,
        ..VpnState::default()
    };
    hub.publish_snapshot(TOPIC_VPN, 1, vpn_snapshot_value(&[], &vpn_state));
    for method in [
        "network.scan",
        "network.set_wifi_enabled",
        "network.set_airplane_mode",
        "network.connect",
        "network.disconnect",
        "network.forget",
        "network.refresh_details",
        "network.clear_error",
        "vpn.refresh",
        "vpn.connect",
        "vpn.disconnect",
        "vpn.toggle",
    ] {
        hub.register_rpc(method, degraded_reply);
    }
}

fn degraded_reply(call: &Call, _ctx: &crate::rpc::RpcContext<'_>) -> Reply {
    if !matches!(&call.args, Value::Map(_)) {
        return error_reply(call, "args must be a map");
    }
    ok_reply(
        call,
        Value::object([
            ("available", Value::Bool(false)),
            ("accepted", Value::Bool(true)),
        ]),
    )
}

#[derive(Debug)]
enum Command {
    Scan,
    SetWifiEnabled(bool),
    SetAirplaneMode(bool),
    Connect(ConnectParams),
    Disconnect { ssid: String, ifname: String },
    Forget(String),
    RefreshDetails,
    ClearError,
    VpnRefresh,
    VpnConnect(String),
    VpnDisconnect(String),
    VpnToggle(String),
    ClearScanning,
    ConnectTimeout(String),
    DisconnectTimeout(String),
    VpnConnectTimeout(String),
    VpnDisconnectTimeout(String),
}

enum ActorMessage {
    Signal,
    TopicActivated(String),
    Command(Command),
}

struct NetworkActor {
    hub: SharedHub,
    backend: Backend,
    tx: UnboundedSender<ActorMessage>,
    snapshot: SnapshotData,
    wifi_rows: Vec<model::WifiRow>,
    vpn_rows: Vec<VpnRow>,
    vpn_state: VpnState,
    last_fetch: FetchResult,
    last_scan_request: Option<Instant>,
    wifi_before_airplane: bool,
    state_rev: u64,
    wifi_rev: u64,
    vpn_rev: u64,
    last_state_value: Value,
    last_wifi_pairs: Vec<(String, Value)>,
    last_vpn_pairs: Vec<(String, Value)>,
    last_vpn_flags: Value,
}

fn start_available(
    hub: &SharedHub,
    runtime: &Arc<Runtime>,
    backend: Backend,
    initial: FetchResult,
    tx: UnboundedSender<ActorMessage>,
    rx: tokio::sync::mpsc::UnboundedReceiver<ActorMessage>,
) {
    let mut snapshot = initial.snapshot.clone();
    let rows = aggregate_aps(
        &initial.wifi.aps,
        initial.wifi.active_ssid.as_deref(),
        initial.wifi.active_bssid.as_deref(),
        &initial.wifi.existing_ssids,
        &BTreeSet::new(),
    );
    snapshot.wifi_count = rows.len();
    let vpn_rows = build_vpn_rows(&initial.vpn.profiles, &initial.vpn.active);
    let vpn_state = VpnState {
        available: true,
        ..VpnState::default()
    };
    let state_value = snapshot.to_value();
    let wifi_pairs = wifi_row_pairs(&rows);
    let vpn_pairs = vpn_row_pairs(&vpn_rows);
    let vpn_flags = vpn_flags_value(&vpn_rows, &vpn_state);
    hub.publish_snapshot(TOPIC_STATE, 1, state_value.clone());
    hub.publish_snapshot(TOPIC_WIFI, 1, wifi_snapshot_value(&rows));
    hub.publish_snapshot(TOPIC_VPN, 1, vpn_snapshot_value(&vpn_rows, &vpn_state));

    let wifi_before_airplane = snapshot.wifi_enabled;
    let actor = NetworkActor {
        hub: hub.clone(),
        backend: backend.clone(),
        tx: tx.clone(),
        snapshot,
        wifi_rows: rows,
        vpn_rows,
        vpn_state,
        last_fetch: initial,
        last_scan_request: None,
        wifi_before_airplane,
        state_rev: 1,
        wifi_rev: 1,
        vpn_rev: 1,
        last_state_value: state_value,
        last_wifi_pairs: wifi_pairs,
        last_vpn_pairs: vpn_pairs,
        last_vpn_flags: vpn_flags,
    };

    let lifecycle_rx = hub.subscribe_lifecycle();
    let lifecycle_tx = tx.clone();
    runtime.spawn_blocking(move || {
        for event in lifecycle_rx {
            if let TopicEvent::Activated(topic) = event {
                if topic == TOPIC_WIFI
                    && lifecycle_tx
                        .send(ActorMessage::TopicActivated(topic))
                        .is_err()
                {
                    break;
                }
            }
        }
    });

    let signal_tx = tx;
    runtime.spawn_blocking(move || {
        let rule = (|| -> zbus::Result<zbus::MatchRule<'static>> {
            let builder = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(dbus::NM_DEST)?
                .path_namespace(dbus::NM_PATH)?;
            Ok(builder.build())
        })();
        let Ok(rule) = rule else {
            return;
        };
        let Ok(iterator) = MessageIterator::for_match_rule(rule, backend.connection(), Some(256))
        else {
            return;
        };
        for message in iterator {
            if message.is_err() {
                continue;
            }
            if signal_tx.send(ActorMessage::Signal).is_err() {
                break;
            }
        }
    });

    let auto_scan_tx = actor.tx.clone();
    runtime.spawn(actor_loop(actor, rx));
    if hub.subscription_count(TOPIC_WIFI) > 0 {
        let _ = auto_scan_tx.send(ActorMessage::TopicActivated(TOPIC_WIFI.to_owned()));
    }
}

fn register_available_rpc(hub: &SharedHub, tx: &UnboundedSender<ActorMessage>) {
    let clone = tx.clone();
    hub.register_rpc("network.scan", move |call, _| {
        enqueue(call, &clone, Command::Scan)
    });

    let clone = tx.clone();
    hub.register_rpc("network.set_wifi_enabled", move |call, _| {
        match arg_bool(call, "enabled") {
            Ok(enabled) => enqueue(call, &clone, Command::SetWifiEnabled(enabled)),
            Err(error) => error_reply(call, error),
        }
    });

    let clone = tx.clone();
    hub.register_rpc("network.set_airplane_mode", move |call, _| {
        match arg_bool(call, "enabled") {
            Ok(enabled) => enqueue(call, &clone, Command::SetAirplaneMode(enabled)),
            Err(error) => error_reply(call, error),
        }
    });

    let clone = tx.clone();
    hub.register_rpc("network.connect", move |call, _| match parse_connect(call) {
        Ok(params) => enqueue(call, &clone, Command::Connect(params)),
        Err(error) => error_reply(call, error),
    });

    let clone = tx.clone();
    hub.register_rpc("network.disconnect", move |call, _| {
        match (
            arg_str_default(call, "ssid"),
            arg_str_default(call, "ifname"),
        ) {
            (Ok(ssid), Ok(ifname)) => enqueue(call, &clone, Command::Disconnect { ssid, ifname }),
            (Err(error), _) | (_, Err(error)) => error_reply(call, error),
        }
    });

    let clone = tx.clone();
    hub.register_rpc("network.forget", move |call, _| match arg_str(call, "ssid") {
        Ok(ssid) => enqueue(call, &clone, Command::Forget(ssid)),
        Err(error) => error_reply(call, error),
    });

    let clone = tx.clone();
    hub.register_rpc("network.refresh_details", move |call, _| {
        if let Err(error) = arg_str_default(call, "kind") {
            return error_reply(call, error);
        }
        enqueue(call, &clone, Command::RefreshDetails)
    });

    let clone = tx.clone();
    hub.register_rpc("network.clear_error", move |call, _| {
        enqueue(call, &clone, Command::ClearError)
    });

    let clone = tx.clone();
    hub.register_rpc("vpn.refresh", move |call, _| {
        enqueue(call, &clone, Command::VpnRefresh)
    });

    let clone = tx.clone();
    hub.register_rpc("vpn.connect", move |call, _| {
        match arg_uuid(call, "uuid") {
            Ok(uuid) => enqueue(call, &clone, Command::VpnConnect(uuid)),
            Err(error) => error_reply(call, error),
        }
    });

    let clone = tx.clone();
    hub.register_rpc("vpn.disconnect", move |call, _| {
        match arg_uuid(call, "uuid") {
            Ok(uuid) => enqueue(call, &clone, Command::VpnDisconnect(uuid)),
            Err(error) => error_reply(call, error),
        }
    });

    let clone = tx.clone();
    hub.register_rpc("vpn.toggle", move |call, _| match arg_uuid(call, "uuid") {
        Ok(uuid) => enqueue(call, &clone, Command::VpnToggle(uuid)),
        Err(error) => error_reply(call, error),
    });
}

fn enqueue(call: &Call, tx: &UnboundedSender<ActorMessage>, command: Command) -> Reply {
    if !matches!(&call.args, Value::Map(_)) {
        return error_reply(call, "args must be a map");
    }
    match tx.send(ActorMessage::Command(command)) {
        Ok(()) => ok_reply(
            call,
            Value::object([("accepted", Value::Bool(true))]),
        ),
        Err(_) => error_reply(call, "network actor stopped"),
    }
}

fn arg_value<'a>(call: &'a Call, key: &str) -> Result<&'a Value, String> {
    call.args
        .get(key)
        .ok_or_else(|| format!("missing argument: {key}"))
}

fn arg_bool(call: &Call, key: &str) -> Result<bool, String> {
    match arg_value(call, key)? {
        Value::Bool(value) => Ok(*value),
        _ => Err(format!("argument {key} must be a bool")),
    }
}

fn arg_str(call: &Call, key: &str) -> Result<String, String> {
    match arg_value(call, key)? {
        Value::Text(value) => Ok(value.clone()),
        _ => Err(format!("argument {key} must be text")),
    }
}

fn arg_str_default(call: &Call, key: &str) -> Result<String, String> {
    match call.args.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::Text(value)) => Ok(value.clone()),
        Some(_) => Err(format!("argument {key} must be text")),
    }
}

fn arg_uuid(call: &Call, key: &str) -> Result<String, String> {
    let uuid = arg_str(call, key)?;
    if uuid.is_empty() {
        Err(format!("argument {key} must not be empty"))
    } else {
        Ok(uuid)
    }
}

fn parse_connect(call: &Call) -> Result<ConnectParams, String> {
    let ssid = arg_str(call, "ssid")?;
    if ssid.is_empty() {
        return Err("argument ssid must not be empty".to_owned());
    }
    let hidden = match call.args.get("hidden") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("argument hidden must be a bool".to_owned()),
    };
    let mut params = ConnectParams {
        ssid,
        password: arg_str_default(call, "password")?,
        hidden,
        security: arg_str_default(call, "security")?,
        identity: arg_str_default(call, "identity")?,
        ..ConnectParams::default()
    };
    if let Some(enterprise) = call.args.get("enterprise") {
        if let Value::Map(_) = enterprise {
            params.eap = value_str_default(enterprise, "eap")?;
            params.phase2 = value_str_default(enterprise, "phase2")?;
            params.anon_identity = value_str_default(enterprise, "anonIdentity")?;
            params.ca_cert = value_str_default(enterprise, "caCert")?;
        } else if !matches!(enterprise, Value::Null) {
            return Err("argument enterprise must be a map".to_owned());
        }
    }
    Ok(params)
}

fn value_str_default(value: &Value, key: &str) -> Result<String, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::Text(text)) => Ok(text.clone()),
        Some(_) => Err(format!("argument {key} must be text")),
    }
}

async fn actor_loop(mut actor: NetworkActor, mut rx: tokio::sync::mpsc::UnboundedReceiver<ActorMessage>) {
    let mut refresh_due: Option<tokio::time::Instant> = None;
    loop {
        let message = if let Some(deadline) = refresh_due {
            tokio::select! {
                msg = rx.recv() => msg,
                _ = tokio::time::sleep_until(deadline) => {
                    refresh_due = None;
                    actor.refresh_now().await;
                    continue;
                }
            }
        } else {
            rx.recv().await
        };
        let Some(message) = message else {
            break;
        };
        match message {
            ActorMessage::Signal => {
                refresh_due = Some(
                    tokio::time::Instant::now()
                        + Duration::from_millis(SIGNAL_DEBOUNCE_MS),
                );
            }
            ActorMessage::TopicActivated(topic) => {
                if topic == TOPIC_WIFI {
                    actor.auto_scan_if_stale().await;
                }
            }
            ActorMessage::Command(command) => {
                actor.handle_command(command).await;
            }
        }
    }
}

impl NetworkActor {
    async fn run_blocking<T, F>(future: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, String> + Send + 'static,
    {
        match tokio::task::spawn_blocking(future).await {
            Ok(result) => result,
            Err(error) => Err(format!("network task failed: {error}")),
        }
    }

    fn schedule_timeout(&self, delay_secs: u64, command: Command) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
            let _ = tx.send(ActorMessage::Command(command));
        });
    }

    fn set_error(&mut self, error: String) {
        self.snapshot.last_error = error;
        self.publish_changes();
    }

    fn emit_toast(&self, kind: &str, name: &str) {
        self.hub.publish_event(
            TOPIC_STATE,
            "toast",
            Value::object([
                ("kind", Value::from(kind)),
                ("name", Value::from(name)),
            ]),
        );
    }

    async fn refresh_now(&mut self) {
        let backend = self.backend.clone();
        match Self::run_blocking(move || backend.fetch()).await {
            Ok(fetched) => self.apply_fetch(fetched),
            Err(error) => self.set_error(error),
        }
    }

    fn apply_fetch(&mut self, fetched: FetchResult) {
        self.last_fetch = fetched;
        let previous_ssids: BTreeSet<String> = self
            .wifi_rows
            .iter()
            .map(|row| row.ssid.clone())
            .collect();
        let rows = aggregate_aps(
            &self.last_fetch.wifi.aps,
            self.last_fetch.wifi.active_ssid.as_deref(),
            self.last_fetch.wifi.active_bssid.as_deref(),
            &self.last_fetch.wifi.existing_ssids,
            &previous_ssids,
        );
        let vpn_rows =
            build_vpn_rows(&self.last_fetch.vpn.profiles, &self.last_fetch.vpn.active);
        let mut snapshot = self.last_fetch.snapshot.clone();
        snapshot.airplane_mode_enabled = self.snapshot.airplane_mode_enabled;
        snapshot.scanning = self.snapshot.scanning;
        snapshot.connecting = self.snapshot.connecting;
        snapshot.connecting_to = self.snapshot.connecting_to.clone();
        snapshot.disconnecting_from = self.snapshot.disconnecting_from.clone();
        snapshot.forgetting_network = self.snapshot.forgetting_network.clone();
        snapshot.last_error = self.snapshot.last_error.clone();
        snapshot.wifi_count = rows.len();

        let mut wifi_connected_now = None;
        if snapshot.connecting
            && snapshot.wifi_connected
            && !snapshot.connecting_to.is_empty()
            && snapshot.active_wifi_ssid == snapshot.connecting_to
        {
            wifi_connected_now = Some(snapshot.connecting_to.clone());
            snapshot.connecting = false;
            snapshot.connecting_to.clear();
        }
        let mut wifi_disconnected_now = None;
        if !snapshot.disconnecting_from.is_empty()
            && (!snapshot.wifi_connected
                || snapshot.active_wifi_ssid != snapshot.disconnecting_from)
        {
            wifi_disconnected_now = Some(snapshot.disconnecting_from.clone());
            snapshot.disconnecting_from.clear();
        }
        if !snapshot.forgetting_network.is_empty() {
            let still_saved = self.last_fetch.profiles.iter().any(|profile| {
                profile.kind == "802-11-wireless"
                    && profile.ssid == snapshot.forgetting_network
            });
            if !still_saved {
                snapshot.forgetting_network.clear();
            }
        }

        let mut vpn_state = self.vpn_state.clone();
        vpn_state.available = true;
        let mut vpn_connected_now = None;
        if vpn_state.connecting
            && vpn_rows
                .iter()
                .any(|row| row.uuid == vpn_state.connecting_uuid && row.active)
        {
            vpn_connected_now = vpn_rows
                .iter()
                .find(|row| row.uuid == vpn_state.connecting_uuid)
                .map(|row| row.name.clone());
            vpn_state.connecting = false;
            vpn_state.connecting_uuid.clear();
        }
        let mut vpn_disconnected_now = None;
        if vpn_state.disconnecting
            && !vpn_rows
                .iter()
                .any(|row| row.uuid == vpn_state.disconnecting_uuid && row.active)
        {
            vpn_disconnected_now = vpn_rows
                .iter()
                .find(|row| row.uuid == vpn_state.disconnecting_uuid)
                .map(|row| row.name.clone());
            vpn_state.disconnecting = false;
            vpn_state.disconnecting_uuid.clear();
        }

        self.snapshot = snapshot;
        self.wifi_rows = rows;
        self.vpn_rows = vpn_rows;
        self.vpn_state = vpn_state;
        self.publish_changes();

        if let Some(ssid) = wifi_connected_now {
            self.emit_toast("wifiConnected", &ssid);
        }
        if let Some(ssid) = wifi_disconnected_now {
            self.emit_toast("wifiDisconnected", &ssid);
        }
        if let Some(name) = vpn_connected_now {
            self.emit_toast("vpnConnected", &name);
        }
        if let Some(name) = vpn_disconnected_now {
            self.emit_toast("vpnDisconnected", &name);
        }
    }

    fn publish_changes(&mut self) {
        let state_value = self.snapshot.to_value();
        if let Some(patch) = changed_fields(&self.last_state_value, &state_value) {
            self.state_rev += 1;
            let _ = self.hub.publish_patch(TOPIC_STATE, self.state_rev, patch);
            self.last_state_value = state_value;
        }

        let wifi_pairs = wifi_row_pairs(&self.wifi_rows);
        let ops = diff_rows(&self.last_wifi_pairs, &wifi_pairs);
        if !ops.is_empty() {
            self.wifi_rev += 1;
            let _ = self
                .hub
                .publish_list_delta(TOPIC_WIFI, self.wifi_rev, ops);
            self.last_wifi_pairs = wifi_pairs;
        }

        let vpn_flags = vpn_flags_value(&self.vpn_rows, &self.vpn_state);
        if let Some(patch) = changed_fields(&self.last_vpn_flags, &vpn_flags) {
            self.vpn_rev += 1;
            let _ = self.hub.publish_patch(TOPIC_VPN, self.vpn_rev, patch);
            self.last_vpn_flags = vpn_flags;
        }
        let vpn_pairs = vpn_row_pairs(&self.vpn_rows);
        let vpn_ops = diff_rows(&self.last_vpn_pairs, &vpn_pairs);
        if !vpn_ops.is_empty() {
            self.vpn_rev += 1;
            let _ = self
                .hub
                .publish_list_delta(TOPIC_VPN, self.vpn_rev, vpn_ops);
            self.last_vpn_pairs = vpn_pairs;
        }
    }

    async fn auto_scan_if_stale(&mut self) {
        if !self.snapshot.wifi_available || !self.snapshot.wifi_enabled {
            return;
        }
        if self.snapshot.scanning {
            return;
        }
        if self
            .last_scan_request
            .map(|at| at.elapsed() < Duration::from_secs(SCAN_STALE_SECS))
            .unwrap_or(false)
        {
            return;
        }
        self.start_scan().await;
    }

    async fn start_scan(&mut self) {
        self.snapshot.scanning = true;
        self.snapshot.last_error.clear();
        self.publish_changes();
        let wifi_devices: Vec<String> = self
            .last_fetch
            .devices
            .iter()
            .filter(|device| device.device_type == 2)
            .map(|device| device.path.clone())
            .collect();
        let backend = self.backend.clone();
        let result =
            Self::run_blocking(move || backend.request_scan(&wifi_devices)).await;
        match result {
            Ok(()) => {
                self.last_scan_request = Some(Instant::now());
                self.schedule_timeout(4, Command::ClearScanning);
            }
            Err(error) => {
                self.snapshot.scanning = false;
                self.set_error(error);
            }
        }
    }

    async fn handle_command(&mut self, command: Command) {
        match command {
            Command::Scan => self.start_scan().await,
            Command::ClearScanning => {
                if self.snapshot.scanning {
                    self.snapshot.scanning = false;
                    self.publish_changes();
                }
            }
            Command::SetWifiEnabled(enabled) => self.set_wifi_enabled(enabled).await,
            Command::SetAirplaneMode(enabled) => self.set_airplane_mode(enabled).await,
            Command::Connect(params) => self.connect_wifi(params).await,
            Command::Disconnect { ssid, ifname } => self.disconnect_wifi(ssid, ifname).await,
            Command::Forget(ssid) => self.forget_wifi(ssid).await,
            Command::RefreshDetails => self.refresh_now().await,
            Command::ClearError => {
                if !self.snapshot.last_error.is_empty() {
                    self.snapshot.last_error.clear();
                    self.publish_changes();
                }
            }
            Command::VpnRefresh => {
                self.vpn_state.last_error.clear();
                self.publish_changes();
                self.refresh_now().await;
            }
            Command::VpnConnect(uuid) => self.connect_vpn(uuid).await,
            Command::VpnDisconnect(uuid) => self.disconnect_vpn(uuid).await,
            Command::VpnToggle(uuid) => {
                let active = self
                    .vpn_rows
                    .iter()
                    .find(|row| row.uuid == uuid)
                    .map(|row| row.active)
                    .unwrap_or(false);
                if active {
                    self.disconnect_vpn(uuid).await;
                } else {
                    self.connect_vpn(uuid).await;
                }
            }
            Command::ConnectTimeout(ssid) => {
                if self.snapshot.connecting && self.snapshot.connecting_to == ssid {
                    self.emit_toast("wifiConnectionTimeout", &ssid);
                    self.snapshot.connecting = false;
                    self.snapshot.connecting_to.clear();
                    self.snapshot.last_error = "Connection failed".to_owned();
                    self.publish_changes();
                }
            }
            Command::DisconnectTimeout(ssid) => {
                if self.snapshot.disconnecting_from == ssid {
                    self.snapshot.disconnecting_from.clear();
                    self.publish_changes();
                }
            }
            Command::VpnConnectTimeout(uuid) => {
                if self.vpn_state.connecting && self.vpn_state.connecting_uuid == uuid {
                    self.vpn_state.connecting = false;
                    self.vpn_state.connecting_uuid.clear();
                    self.vpn_state.last_error = "Connection failed".to_owned();
                    self.publish_changes();
                }
            }
            Command::VpnDisconnectTimeout(uuid) => {
                if self.vpn_state.disconnecting && self.vpn_state.disconnecting_uuid == uuid {
                    self.vpn_state.disconnecting = false;
                    self.vpn_state.disconnecting_uuid.clear();
                    self.publish_changes();
                }
            }
        }
    }

    async fn set_wifi_enabled(&mut self, enabled: bool) {
        let backend = self.backend.clone();
        let result =
            Self::run_blocking(move || backend.set_wireless_enabled(enabled)).await;
        match result {
            Ok(()) => {
                self.snapshot.wifi_enabled = enabled;
                if !enabled {
                    self.snapshot.scanning = false;
                }
                self.publish_changes();
                self.refresh_now().await;
                if enabled {
                    self.last_scan_request = None;
                    self.start_scan().await;
                }
            }
            Err(error) => self.set_error(error),
        }
    }

    async fn set_airplane_mode(&mut self, enabled: bool) {
        if enabled && !self.snapshot.airplane_mode_enabled {
            self.wifi_before_airplane = self.snapshot.wifi_enabled;
        }
        let backend = self.backend.clone();
        let restore_wifi = self.wifi_before_airplane;
        let result = Self::run_blocking(move || {
            if enabled {
                let rfkill_error = rfkill::set_soft_block_all(true).err();
                let wireless_result = backend.set_wireless_enabled(false);
                match (wireless_result, rfkill_error) {
                    (Err(error), Some(rfkill_error)) => {
                        return Err(format!("{error}; rfkill: {rfkill_error}"));
                    }
                    (Err(error), None) => return Err(error),
                    (Ok(()), Some(rfkill_error)) => {
                        return Err(format!("rfkill: {rfkill_error}"));
                    }
                    (Ok(()), None) => {}
                }
            } else {
                rfkill::set_soft_block_all(false).map_err(|error| format!("rfkill: {error}"))?;
                backend.set_wireless_enabled(restore_wifi)?;
            }
            Ok(())
        })
        .await;
        match result {
            Ok(()) => {
                self.snapshot.airplane_mode_enabled = enabled;
                self.snapshot.wifi_enabled = if enabled { false } else { restore_wifi };
                if enabled {
                    self.snapshot.scanning = false;
                }
                self.snapshot.last_error.clear();
                self.publish_changes();
                self.refresh_now().await;
            }
            Err(error) => self.set_error(error),
        }
    }

    fn wifi_device_path(&self) -> Option<String> {
        self.last_fetch
            .devices
            .iter()
            .find(|device| device.device_type == 2)
            .map(|device| device.path.clone())
    }

    async fn connect_wifi(&mut self, params: ConnectParams) {
        self.snapshot.connecting = true;
        self.snapshot.connecting_to = params.ssid.clone();
        self.snapshot.last_error.clear();
        self.publish_changes();

        let Some(device_path) = self.wifi_device_path() else {
            self.snapshot.connecting = false;
            self.snapshot.connecting_to.clear();
            self.set_error("No Wi-Fi device available".to_owned());
            return;
        };
        let saved_profile = self
            .last_fetch
            .profiles
            .iter()
            .find(|profile| profile.kind == "802-11-wireless" && profile.ssid == params.ssid)
            .map(|profile| profile.path.clone());
        let ssid = params.ssid.clone();
        let backend = self.backend.clone();
        let result = Self::run_blocking(move || match saved_profile {
            Some(path) => backend.activate_connection(&path, &device_path),
            None => backend.add_and_activate_wifi(&params, &device_path),
        })
        .await;
        match result {
            Ok(()) => {
                self.schedule_timeout(20, Command::ConnectTimeout(ssid));
                self.refresh_now().await;
            }
            Err(error) => {
                let lowered = error.to_ascii_lowercase();
                let kind = if lowered.contains("secret") || lowered.contains("password") {
                    "wifiIncorrectPassword"
                } else if lowered.contains("not found")
                    || lowered.contains("no network")
                    || lowered.contains("unknown")
                {
                    "wifiNetworkNotFound"
                } else if lowered.contains("timeout") || lowered.contains("timed out") {
                    "wifiConnectionTimeout"
                } else {
                    "wifiConnectionFailed"
                };
                self.emit_toast(kind, &ssid);
                self.snapshot.connecting = false;
                self.snapshot.connecting_to.clear();
                self.set_error(error);
            }
        }
    }

    async fn disconnect_wifi(&mut self, ssid: String, ifname: String) {
        let active_path = self.find_active_wifi(&ssid, &ifname);
        let Some((active_path, resolved_ssid)) = active_path else {
            self.snapshot.disconnecting_from.clear();
            self.set_error("No active connection".to_owned());
            return;
        };
        let target = if ssid.is_empty() {
            resolved_ssid
        } else {
            ssid.clone()
        };
        self.snapshot.disconnecting_from = target.clone();
        self.snapshot.last_error.clear();
        self.publish_changes();
        let backend = self.backend.clone();
        let result = Self::run_blocking(move || backend.deactivate_connection(&active_path)).await;
        match result {
            Ok(()) => {
                self.schedule_timeout(15, Command::DisconnectTimeout(target));
                self.refresh_now().await;
            }
            Err(error) => {
                self.snapshot.disconnecting_from.clear();
                self.set_error(error);
            }
        }
    }

    fn find_active_wifi(&self, ssid: &str, ifname: &str) -> Option<(String, String)> {
        let interface_by_device: std::collections::HashMap<&str, &str> = self
            .last_fetch
            .devices
            .iter()
            .map(|device| (device.path.as_str(), device.interface.as_str()))
            .collect();
        for record in &self.last_fetch.active {
            if record.state != 2 {
                continue;
            }
            let Some(profile) = self.last_fetch.profiles.iter().find(|profile| {
                profile.path == record.connection_path
                    || (!record.uuid.is_empty() && profile.uuid == record.uuid)
            }) else {
                continue;
            };
            if profile.kind != "802-11-wireless" {
                continue;
            }
            if !ssid.is_empty() && profile.ssid != ssid {
                continue;
            }
            if !ifname.is_empty() {
                let matches_device = record.devices.iter().any(|device_path| {
                    interface_by_device
                        .get(device_path.as_str())
                        .map(|interface| *interface == ifname)
                        .unwrap_or(false)
                });
                if !matches_device {
                    continue;
                }
            }
            return Some((record.path.clone(), profile.ssid.clone()));
        }
        None
    }

    async fn forget_wifi(&mut self, ssid: String) {
        self.snapshot.forgetting_network = ssid.clone();
        self.snapshot.last_error.clear();
        self.publish_changes();
        let paths: Vec<String> = self
            .last_fetch
            .profiles
            .iter()
            .filter(|profile| profile.kind == "802-11-wireless" && profile.ssid == ssid)
            .map(|profile| profile.path.clone())
            .collect();
        let backend = self.backend.clone();
        let result = Self::run_blocking(move || {
            for path in paths {
                backend.delete_connection(&path)?;
            }
            Ok(())
        })
        .await;
        match result {
            Ok(()) => {
                self.refresh_now().await;
                if self.snapshot.forgetting_network == ssid {
                    self.snapshot.forgetting_network.clear();
                    self.publish_changes();
                }
            }
            Err(error) => {
                self.snapshot.forgetting_network.clear();
                self.set_error(error);
            }
        }
    }

    async fn connect_vpn(&mut self, uuid: String) {
        let Some(profile) = self
            .last_fetch
            .profiles
            .iter()
            .find(|profile| {
                (profile.kind == "vpn" || profile.kind == "wireguard") && profile.uuid == uuid
            })
            .map(|profile| profile.path.clone())
        else {
            self.vpn_state.last_error = "VPN profile not found".to_owned();
            self.publish_changes();
            return;
        };
        self.vpn_state.connecting = true;
        self.vpn_state.connecting_uuid = uuid.clone();
        self.vpn_state.last_error.clear();
        self.publish_changes();
        let backend = self.backend.clone();
        let result = Self::run_blocking(move || backend.activate_connection(&profile, "/")).await;
        match result {
            Ok(()) => {
                self.schedule_timeout(30, Command::VpnConnectTimeout(uuid));
                self.refresh_now().await;
            }
            Err(error) => {
                self.vpn_state.connecting = false;
                self.vpn_state.connecting_uuid.clear();
                self.vpn_state.last_error = error;
                self.publish_changes();
            }
        }
    }

    async fn disconnect_vpn(&mut self, uuid: String) {
        let Some(active_path) = self
            .last_fetch
            .active
            .iter()
            .find(|record| {
                if record.state != 2 && record.state != 1 {
                    return false;
                }
                self.last_fetch.profiles.iter().any(|profile| {
                    (profile.kind == "vpn" || profile.kind == "wireguard")
                        && (profile.path == record.connection_path
                            || (!record.uuid.is_empty() && profile.uuid == record.uuid)
                            || profile.uuid == uuid)
                        && (profile.uuid == uuid || record.uuid == uuid)
                })
            })
            .map(|record| record.path.clone())
        else {
            self.vpn_state.last_error = "VPN is not active".to_owned();
            self.publish_changes();
            return;
        };
        self.vpn_state.disconnecting = true;
        self.vpn_state.disconnecting_uuid = uuid.clone();
        self.vpn_state.last_error.clear();
        self.publish_changes();
        let backend = self.backend.clone();
        let result =
            Self::run_blocking(move || backend.deactivate_connection(&active_path)).await;
        match result {
            Ok(()) => {
                self.schedule_timeout(15, Command::VpnDisconnectTimeout(uuid));
                self.refresh_now().await;
            }
            Err(error) => {
                self.vpn_state.disconnecting = false;
                self.vpn_state.disconnecting_uuid.clear();
                self.vpn_state.last_error = error;
                self.publish_changes();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::mpsc;

    use nosd_protocol::{
        decode_message, encode_message, Hello, Message, Topics, PROTOCOL_VERSION,
    };

    use crate::hub::Hub;
    use self::model::{parse_security, ApInfo, VpnProfile};

    fn spawn_client(hub: &Hub) -> (u64, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::sync_channel(64);
        let client = hub.add_client(tx);
        let change = hub
            .handle(
                client,
                Message::Hello(Hello {
                    proto: PROTOCOL_VERSION,
                    client: "test".to_owned(),
                    pid: 1,
                }),
            )
            .expect("hello");
        assert!(change.activated.is_empty());
        let frame = rx.recv_timeout(Duration::from_millis(200)).expect("welcome");
        assert!(matches!(
            decode_message(&frame).expect("decode"),
            Message::Welcome(_)
        ));
        (client, rx)
    }

    fn subscribe(hub: &Hub, client: u64, rx: &mpsc::Receiver<Vec<u8>>, topic: &str) {
        hub.handle(
            client,
            Message::Sub(Topics {
                topics: vec![topic.to_owned()],
            }),
        )
        .expect("sub");
        let frame = rx.recv_timeout(Duration::from_millis(200)).expect("snapshot");
        let message = decode_message(&frame).expect("decode");
        assert!(matches!(message, Message::Snapshot(_)));
    }

    #[test]
    fn degraded_install_publishes_static_snapshot_without_errors() {
        let hub = Arc::new(Hub::new("test".to_owned(), vec!["network".to_owned()]));
        install_degraded(&hub);

        let (_, state) = hub.cached_state(TOPIC_STATE).expect("state snapshot");
        assert_eq!(state.as_bool("available"), Some(false));
        assert_eq!(state.as_bool("wifiAvailable"), Some(false));
        assert_eq!(state.as_bool("ethernetAvailable"), Some(false));
        assert_eq!(state.as_bool("wifiEnabled"), Some(false));
        assert_eq!(state.as_bool("wifiConnected"), Some(false));
        assert_eq!(state.as_bool("ethernetConnected"), Some(false));
        assert_eq!(state.as_bool("airplaneModeEnabled"), Some(false));
        assert_eq!(state.as_str("connectivity"), Some("unknown"));
        assert_eq!(state.as_bool("internetConnectivity"), Some(false));
        assert_eq!(state.as_bool("scanning"), Some(false));
        assert_eq!(state.as_bool("connecting"), Some(false));
        assert!(matches!(
            state.get("activeWifiDetails"),
            Some(Value::Map(entries)) if entries.is_empty()
        ));

        let (_, wifi) = hub.cached_state(TOPIC_WIFI).expect("wifi snapshot");
        assert!(matches!(
            wifi.get("rows"),
            Some(Value::Array(rows)) if rows.is_empty()
        ));
        let (_, vpn) = hub.cached_state(TOPIC_VPN).expect("vpn snapshot");
        assert_eq!(vpn.as_bool("available"), Some(false));
        assert_eq!(vpn.as_bool("hasActiveConnection"), Some(false));
        assert_eq!(vpn.as_bool("hasVpnProfiles"), Some(false));
        assert!(matches!(
            vpn.get("rows"),
            Some(Value::Array(rows)) if rows.is_empty()
        ));

        let (client, rx) = spawn_client(&hub);
        hub.handle(
            client,
            Message::Call(Call {
                id: 7,
                method: "network.scan".to_owned(),
                args: Value::Map(Vec::new()),
            }),
        )
        .expect("call");
        let frame = rx.recv_timeout(Duration::from_millis(200)).expect("reply");
        let reply = match decode_message(&frame).expect("decode") {
            Message::Reply(reply) => reply,
            other => panic!("unexpected message: {other:?}"),
        };
        assert!(reply.ok);
        assert_eq!(
            reply.result.as_ref().and_then(|v| v.as_bool("available")),
            Some(false)
        );

        // 降级态不注册任何后台任务；RPC 也没有错误返回。
        assert_eq!(hub.subscription_count(TOPIC_STATE), 0);
    }

    #[test]
    fn hot_cache_snapshot_and_incremental_list_delta_reach_subscriber() {
        let hub = Arc::new(Hub::new("test".to_owned(), vec!["network".to_owned()]));
        let existing = BTreeSet::new();
        let previous = BTreeSet::new();
        let aps1 = vec![
            ApInfo {
                ssid: "Home".to_owned(),
                bssid: "AA:01".to_owned(),
                signal: 60,
                frequency: 2412,
                security: parse_security(1, 0, 0x100).0,
                secured: true,
                enterprise: false,
            },
            ApInfo {
                ssid: "Cafe".to_owned(),
                bssid: "BB:01".to_owned(),
                signal: 30,
                frequency: 5180,
                security: "--".to_owned(),
                secured: false,
                enterprise: false,
            },
        ];
        let rows1 = aggregate_aps(&aps1, None, None, &existing, &previous);
        hub.publish_snapshot(TOPIC_WIFI, 1, wifi_snapshot_value(&rows1));

        let (client, rx) = spawn_client(&hub);
        let started = Instant::now();
        subscribe(&hub, client, &rx, TOPIC_WIFI);
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "热快照应立即返回"
        );
        let frame = rx.try_recv().unwrap_or_default();
        assert!(frame.is_empty(), "订阅只收到一份热快照");

        let mut aps2 = aps1.clone();
        aps2[0].signal = 90;
        aps2.push(ApInfo {
            ssid: "Office".to_owned(),
            bssid: "CC:01".to_owned(),
            signal: 75,
            frequency: 2412,
            security: parse_security(1, 0, 0x100).0,
            secured: true,
            enterprise: false,
        });
        let rows2 = aggregate_aps(&aps2, None, None, &existing, &previous);
        let ops = diff_rows(&wifi_row_pairs(&rows1), &wifi_row_pairs(&rows2));
        assert!(!ops.is_empty());
        hub.publish_list_delta(TOPIC_WIFI, 2, ops.clone())
            .expect("delta");

        let frame = rx.recv_timeout(Duration::from_millis(200)).expect("delta frame");
        let message = decode_message(&frame).expect("decode");
        match message {
            Message::ListDelta(delta) => {
                assert_eq!(delta.topic, TOPIC_WIFI);
                assert_eq!(delta.rev, 2);
                assert_eq!(delta.ops, ops);
            }
            other => panic!("unexpected message: {other:?}"),
        }
        let (rev, state) = hub.cached_state(TOPIC_WIFI).expect("cached");
        assert_eq!(rev, 2);
        let rows = match state.get("rows") {
            Some(Value::Array(rows)) => rows,
            other => panic!("unexpected rows: {other:?}"),
        };
        let normalize = |row: &Value| row.to_string_map().expect("row map");
        assert_eq!(
            rows.iter().map(normalize).collect::<Vec<_>>(),
            rows2.iter()
                .map(|row| normalize(&row.to_value()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn rpc_parses_connect_and_vpn_commands() {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"");
        let call = Call {
            id: 3,
            method: "network.connect".to_owned(),
            args: Value::object([
                ("ssid", Value::from("Home")),
                ("password", Value::from("secret")),
                ("security", Value::from("wpa2-psk")),
                ("hidden", Value::Bool(true)),
                (
                    "enterprise",
                    Value::object([
                        ("eap", Value::from("ttls")),
                        ("phase2", Value::from("pap")),
                        ("anonIdentity", Value::from("anon")),
                        ("caCert", Value::from("/tmp/ca.pem")),
                    ]),
                ),
            ]),
        };
        let params = parse_connect(&call).expect("parse");
        assert_eq!(params.ssid, "Home");
        assert_eq!(params.password, "secret");
        assert_eq!(params.security, "wpa2-psk");
        assert!(params.hidden);
        assert_eq!(params.eap, "ttls");
        assert_eq!(params.phase2, "pap");
        assert_eq!(params.anon_identity, "anon");
        assert_eq!(params.ca_cert, "/tmp/ca.pem");

        // 空 uuid 被入口拒绝。
        let bad = Call {
            id: 4,
            method: "vpn.connect".to_owned(),
            args: Value::object([("uuid", Value::from(""))]),
        };
        assert!(arg_uuid(&bad, "uuid").is_err());

        let vpn_state = VpnState {
            available: true,
            ..VpnState::default()
        };
        let rows = build_vpn_rows(
            &[VpnProfile {
                uuid: "u1".to_owned(),
                name: "Work".to_owned(),
            }],
            &[],
        );
        assert_eq!(
            vpn_snapshot_value(&rows, &vpn_state)
                .as_bool("hasVpnProfiles"),
            Some(true)
        );
        let enc = encode_message(&Message::Call(call)).expect("encode");
        assert!(!enc.is_empty());
    }
}

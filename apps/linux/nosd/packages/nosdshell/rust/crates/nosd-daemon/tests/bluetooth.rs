#![forbid(unsafe_code)]

mod common;

use std::fs;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{recv_sink_message, welcomed_direct_client, TempDir};
use nosd_daemon::bluetooth::agent::{
    BluezAgent, BluezError, PinBroker, PinObserver, PinResult, AGENT_CAPABILITY, AGENT_PATH,
};
use nosd_daemon::bluetooth::dbus::{DiscoveryAction, DiscoveryOwners};
use nosd_daemon::bluetooth::model::{
    dbm_to_percent, dedupe_devices, device_icon_for, diff_devices, normalize_address,
    normalize_devices, signal_icon, signal_icon_for, signal_percent, signal_percent_value,
    sort_devices, AdapterState, DeviceRow,
};
use nosd_daemon::bluetooth::rfkill::{
    bluetooth_blocked, bluetooth_blocked_at, decode_events, read_events_at,
    soft_unblock_bluetooth_at, soft_unblock_events, RfkillEvent, RFKILL_OP_CHANGE,
    RFKILL_TYPE_BLUETOOTH,
};
use nosd_daemon::bluetooth::{
    spawn_for_tests, AutoConnectStore, BluetoothOptions, InitPhase, LogSink,
};
use nosd_daemon::hub::Hub;
use nosd_daemon::state::apply_list_ops;
use nosd_protocol::{Call, ListOp, Message, Reply, Value};
use zbus::object_server::Interface;

fn test_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .expect("build tokio runtime")
}

fn row(address: &str, name: &str, rssi: Option<i64>) -> DeviceRow {
    let mut row = DeviceRow::new(address, &format!("/org/bluez/hci0/dev_{}", address.replace(':', "_")));
    row.name = name.to_owned();
    row.rssi = rssi;
    row
}

fn state_field_names(state: &Value) -> Vec<&str> {
    match state {
        Value::Map(entries) => entries
            .iter()
            .map(|(key, _)| match key {
                Value::Text(text) => text.as_str(),
                _ => panic!("non-text key in state: {key:?}"),
            })
            .collect(),
        other => panic!("expected map, got {other:?}"),
    }
}

fn device_field_names(row: &Value) -> Vec<&str> {
    state_field_names(row)
}

#[test]
fn model_signal_mapping_matches_qml_helpers() {
    assert_eq!(dbm_to_percent(-100), 0);
    assert_eq!(dbm_to_percent(-75), 50);
    assert_eq!(dbm_to_percent(-50), 100);
    assert_eq!(dbm_to_percent(-20), 100);
    assert_eq!(dbm_to_percent(-120), 0);
    assert_eq!(signal_percent(None), None);
    assert_eq!(signal_percent(Some(-75)), Some(50));
    assert_eq!(signal_percent_value(None), 0);
    assert_eq!(signal_percent_value(Some(-75)), 50);

    assert_eq!(signal_icon(None), "antenna-bars-off");
    assert_eq!(signal_icon(Some(100)), "antenna-bars-5");
    assert_eq!(signal_icon(Some(80)), "antenna-bars-5");
    assert_eq!(signal_icon(Some(79)), "antenna-bars-4");
    assert_eq!(signal_icon(Some(60)), "antenna-bars-4");
    assert_eq!(signal_icon(Some(59)), "antenna-bars-3");
    assert_eq!(signal_icon(Some(40)), "antenna-bars-3");
    assert_eq!(signal_icon(Some(39)), "antenna-bars-2");
    assert_eq!(signal_icon(Some(20)), "antenna-bars-2");
    assert_eq!(signal_icon(Some(19)), "antenna-bars-1");
    assert_eq!(signal_icon(Some(0)), "antenna-bars-1");
    assert_eq!(signal_icon_for(None), "antenna-bars-off");
    assert_eq!(signal_icon_for(Some(-75)), "antenna-bars-3");
}

#[test]
fn model_device_icon_mapping_matches_qml_helpers() {
    assert_eq!(device_icon_for("Sony TV", "audio-card"), "bt-device-tv");
    assert_eq!(device_icon_for("Living Room", "video-display"), "bt-device-tv");
    assert_eq!(
        device_icon_for("Headphones", "audio-headphones"),
        "bt-device-headphones"
    );
    assert_eq!(
        device_icon_for("Arctis 7", "audio-card"),
        "bt-device-headset"
    );
    assert_eq!(device_icon_for("Galaxy Buds", "audio-card"), "bt-device-earbuds");
    assert_eq!(
        device_icon_for("Wireless Speaker", "audio-card"),
        "bt-device-speaker"
    );
    assert_eq!(device_icon_for("Xbox Controller", ""), "bt-device-gamepad");
    assert_eq!(device_icon_for("Desk Mouse", ""), "bt-device-mouse");
    assert_eq!(device_icon_for("Mechanical Keyboard", ""), "bt-device-keyboard");
    assert_eq!(device_icon_for("Samsung Phone", ""), "bt-device-phone");
    assert_eq!(device_icon_for("Pod Microphone", ""), "bt-device-microphone");
    assert_eq!(device_icon_for("Unknown", "computer"), "bt-device-generic");
}

#[test]
fn model_dedupe_and_sort_devices() {
    let first = row("AA:BB:CC:DD:EE:01", "First", Some(-50));
    let mut duplicate = first.clone();
    duplicate.name = "Duplicate".to_owned();
    let second = row("AA:BB:CC:DD:EE:02", "Second", Some(-70));
    let deduped = dedupe_devices(vec![first.clone(), duplicate, second.clone()]);
    assert_eq!(deduped.len(), 2);
    assert_eq!(deduped[0].name, "First");
    assert_eq!(deduped[1].address, second.address);

    let mut empty = DeviceRow::new("", "");
    empty.name = "No Address".to_owned();
    assert_eq!(dedupe_devices(vec![empty, first.clone()]).len(), 1);

    let mut connected_weak = row("AA:BB:CC:DD:EE:10", "Zulu", Some(-90));
    connected_weak.connected = true;
    connected_weak.paired = true;
    let mut paired_strong = row("AA:BB:CC:DD:EE:11", "Alpha", Some(-30));
    paired_strong.paired = true;
    let free_strong = row("AA:BB:CC:DD:EE:12", "Beta", Some(-40));
    let free_weak = row("AA:BB:CC:DD:EE:13", "Aardvark", Some(-80));
    let free_missing = row("AA:BB:CC:DD:EE:14", "AAAA", None);
    let same_signal_b = row("AA:BB:CC:DD:EE:16", "bravo", Some(-60));
    let same_signal_a = row("AA:BB:CC:DD:EE:15", "Beta", Some(-60));
    let unpaired_strong_2 = row("AA:BB:CC:DD:EE:17", "Strong", Some(-50));

    let mut devices = vec![
        free_missing.clone(),
        free_weak.clone(),
        free_strong.clone(),
        paired_strong.clone(),
        connected_weak.clone(),
        same_signal_b.clone(),
        same_signal_a.clone(),
        unpaired_strong_2.clone(),
    ];
    sort_devices(&mut devices);
    let order: Vec<&str> = devices.iter().map(|device| device.key()).collect();
    assert_eq!(
        order,
        vec![
            connected_weak.key(),
            paired_strong.key(),
            free_strong.key(),
            unpaired_strong_2.key(),
            same_signal_a.key(),
            same_signal_b.key(),
            free_weak.key(),
            free_missing.key(),
        ]
    );

    let normalized = normalize_devices(vec![second.clone(), first.clone(), first.clone()]);
    assert_eq!(normalized.len(), 2);
    assert_eq!(normalized[0].address, first.key());
    assert_eq!(normalized[1].address, second.address);
}

#[test]
fn model_device_row_serializes_contract_and_capability_flags() {
    let mut device = row("aa:bb:cc:dd:ee:ff", "Sony TV", Some(-30));
    device.path = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF".to_owned();
    device.icon = "audio-card".to_owned();
    device.paired = true;
    device.trusted = true;
    device.auto_connect = true;
    let value = device.to_value();
    assert_eq!(
        device_field_names(&value),
        vec![
            "key",
            "address",
            "path",
            "name",
            "alias",
            "displayName",
            "icon",
            "deviceIcon",
            "paired",
            "trusted",
            "connected",
            "blocked",
            "connecting",
            "disconnecting",
            "pairing",
            "busy",
            "rssi",
            "signalPercent",
            "signalIcon",
            "battery",
            "autoConnect",
            "canConnect",
            "canDisconnect",
            "canPair",
            "group",
        ]
    );
    assert_eq!(value.get("key"), Some(&Value::Text("AA:BB:CC:DD:EE:FF".to_owned())));
    assert_eq!(value.as_str("deviceIcon"), Some("bt-device-tv"));
    assert_eq!(value.as_str("displayName"), Some("Sony TV"));
    assert_eq!(value.as_str("group"), Some("paired"));
    assert_eq!(value.as_i64("signalPercent"), Some(100));
    assert_eq!(value.as_str("signalIcon"), Some("antenna-bars-5"));
    assert_eq!(value.as_i64("battery"), Some(-1));
    assert_eq!(value.as_bool("autoConnect"), Some(true));
    assert_eq!(value.as_bool("canConnect"), Some(true));
    assert_eq!(value.as_bool("canDisconnect"), Some(false));
    assert_eq!(value.as_bool("canPair"), Some(false));
    assert_eq!(value.as_bool("busy"), Some(false));
    assert_eq!(value.as_bool("paired"), Some(true));
    assert_eq!(value.as_bool("trusted"), Some(true));

    let unknown = row("AA:BB:CC:DD:EE:01", "", None);
    let unknown_value = unknown.to_value();
    assert_eq!(unknown_value.get("rssi"), Some(&Value::Null));
    assert_eq!(unknown_value.as_i64("signalPercent"), Some(0));
    assert_eq!(unknown_value.as_str("signalIcon"), Some("antenna-bars-off"));
    assert_eq!(unknown_value.as_bool("canPair"), Some(true));
    assert_eq!(unknown_value.as_bool("canConnect"), Some(false));
    assert_eq!(unknown_value.as_bool("canDisconnect"), Some(false));
    assert_eq!(unknown_value.as_str("deviceIcon"), Some("bt-device-generic"));
    assert_eq!(
        unknown_value.as_str("displayName"),
        Some("AA:BB:CC:DD:EE:01")
    );
    assert_eq!(unknown_value.as_str("group"), Some("available"));

    let mut connected = row("AA:BB:CC:DD:EE:02", "Headset", Some(-60));
    connected.connected = true;
    connected.paired = true;
    assert!(connected.can_disconnect());
    assert!(!connected.can_connect());
    assert!(!connected.can_pair());
    assert!(!connected.busy());

    let mut busy = row("AA:BB:CC:DD:EE:03", "Busy", Some(-60));
    busy.paired = true;
    busy.pairing = true;
    assert!(busy.busy());
    assert!(!busy.can_connect());
    assert!(!busy.can_disconnect());
    assert!(!busy.can_pair());

    let mut blocked = row("AA:BB:CC:DD:EE:04", "Blocked", Some(-60));
    blocked.blocked = true;
    assert!(!blocked.can_connect());
    assert!(!blocked.can_disconnect());
    assert!(!blocked.can_pair());
}

#[test]
fn model_adapter_state_serializes_all_contract_fields() {
    let value = AdapterState::default().to_value();
    assert_eq!(
        state_field_names(&value),
        vec![
            "available",
            "enabled",
            "blocked",
            "scanningActive",
            "discoverable",
            "adapterAddress",
            "adapterName",
            "connectedCount",
            "pinRequired",
            "pinDeviceAddress",
            "pinDeviceName",
            "lastError",
        ]
    );
    assert_eq!(value.get("available"), Some(&Value::Bool(false)));
    assert_eq!(value.get("connectedCount"), Some(&Value::Unsigned(0)));
    assert_eq!(value.get("lastError"), Some(&Value::Text(String::new())));
}

#[test]
fn model_diff_devices_emits_only_incremental_ops_and_reconstructs_rows() {
    let a = row("AA:BB:CC:DD:EE:01", "Alpha", Some(-80));
    let b = row("AA:BB:CC:DD:EE:02", "Beta", Some(-60));
    let c = row("AA:BB:CC:DD:EE:03", "Gamma", Some(-70));
    let prev = vec![a.clone(), b.clone(), c.clone()];

    let mut a_next = a.clone();
    a_next.rssi = Some(-75);
    let mut d = row("AA:BB:CC:DD:EE:04", "Delta", Some(-50));
    d.connected = true;
    let next = vec![d.clone(), b.clone(), a_next.clone()];

    let ops = diff_devices(&prev, &next);
    assert!(ops
        .iter()
        .all(|op| matches!(
            op,
            ListOp::Patch { .. }
                | ListOp::Move { .. }
                | ListOp::Upsert { .. }
                | ListOp::Remove { .. }
        )));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Remove { key } if key == c.key())));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Patch { key, .. } if key == a.key())));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Upsert { key, .. } if key == d.key())));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Move { key, .. } if key == b.key())));

    let mut state = Value::object([(
        "rows",
        Value::Array(prev.iter().map(DeviceRow::to_value).collect()),
    )]);
    apply_list_ops(&mut state, &ops).expect("apply list ops");
    let rows = match state.get("rows") {
        Some(Value::Array(rows)) => rows.clone(),
        other => panic!("rows must be array, got {other:?}"),
    };
    let expected: Vec<Value> = next.iter().map(DeviceRow::to_value).collect();
    assert_rows_equal(&rows, &expected);

    // 无变化：不产生任何 op。
    assert!(diff_devices(&next, &next).is_empty());

    // 从空列表开始只用 Upsert。
    let initial_ops = diff_devices(&[], &next);
    assert!(initial_ops
        .iter()
        .all(|op| matches!(op, ListOp::Upsert { .. })));
    let mut empty_state = Value::object([("rows", Value::Array(Vec::new()))]);
    apply_list_ops(&mut empty_state, &initial_ops).expect("apply initial ops");
    let rows = match empty_state.get("rows") {
        Some(Value::Array(rows)) => rows.clone(),
        other => panic!("rows must be array, got {other:?}"),
    };
    assert_rows_equal(&rows, &expected);
}

fn assert_rows_equal(actual: &[Value], expected: &[Value]) {
    assert_eq!(actual.len(), expected.len());
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        let Value::Map(actual_entries) = actual else {
            panic!("row {index} is not a map");
        };
        let Value::Map(expected_entries) = expected else {
            panic!("expected row {index} is not a map");
        };
        assert_eq!(
            actual_entries.len(),
            expected_entries.len(),
            "row {index} field count differs"
        );
        for (key, value) in expected_entries {
            let Value::Text(key) = key else {
                panic!("non-text key in expected row");
            };
            assert_eq!(
                actual.get(key.as_str()),
                Some(value),
                "row {index} field {key} differs"
            );
        }
    }
}

#[test]
fn rfkill_event_roundtrip_and_soft_unblock_filtering() {
    let event = RfkillEvent {
        idx: 3,
        kind: RFKILL_TYPE_BLUETOOTH,
        op: 0,
        soft: 1,
        hard: 0,
    };
    let encoded = event.encode();
    assert_eq!(encoded.len(), 8);
    assert_eq!(&encoded[4..], &[2, 0, 1, 0]);
    #[cfg(target_endian = "little")]
    assert_eq!(&encoded[..4], &[3, 0, 0, 0]);
    assert_eq!(RfkillEvent::decode(&encoded), Some(event));
    assert_eq!(RfkillEvent::decode(&encoded[..7]), None);
    assert_eq!(RfkillEvent::decode(&[0u8; 9]), None);

    let wifi = RfkillEvent {
        idx: 4,
        kind: 1,
        op: 0,
        soft: 1,
        hard: 0,
    };
    let unblocked = RfkillEvent {
        idx: 5,
        kind: RFKILL_TYPE_BLUETOOTH,
        op: 0,
        soft: 0,
        hard: 0,
    };
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&event.encode());
    bytes.extend_from_slice(&wifi.encode());
    bytes.extend_from_slice(&unblocked.encode());
    bytes.extend_from_slice(&[1, 2, 3]);
    let events = decode_events(&bytes);
    assert_eq!(events, vec![event, wifi, unblocked]);
    assert!(bluetooth_blocked(&events));

    let changes = soft_unblock_events(&events);
    assert_eq!(
        changes,
        vec![RfkillEvent {
            idx: 3,
            kind: RFKILL_TYPE_BLUETOOTH,
            op: RFKILL_OP_CHANGE,
            soft: 0,
            hard: 0,
        }]
    );
    let hard_blocked = RfkillEvent {
        idx: 6,
        kind: RFKILL_TYPE_BLUETOOTH,
        op: 0,
        soft: 0,
        hard: 1,
    };
    assert!(bluetooth_blocked(&[hard_blocked]));
    assert!(soft_unblock_events(&[hard_blocked]).is_empty());
    assert!(!bluetooth_blocked(&[wifi]));
}

#[test]
fn rfkill_missing_device_is_graceful_and_file_roundtrip_writes_unblock() {
    let dir = TempDir::new("rfkill");
    let missing = dir.path().join("missing-rfkill");
    assert!(matches!(soft_unblock_bluetooth_at(&missing), Ok(false)));
    assert!(!bluetooth_blocked_at(&missing));

    let fake = dir.path().join("rfkill");
    let blocked = RfkillEvent {
        idx: 7,
        kind: RFKILL_TYPE_BLUETOOTH,
        op: 0,
        soft: 1,
        hard: 0,
    };
    let wifi = RfkillEvent {
        idx: 4,
        kind: 1,
        op: 0,
        soft: 1,
        hard: 0,
    };
    let mut initial = Vec::new();
    initial.extend_from_slice(&blocked.encode());
    initial.extend_from_slice(&wifi.encode());
    fs::write(&fake, &initial).expect("write fake rfkill");

    assert!(bluetooth_blocked_at(&fake));
    assert!(matches!(soft_unblock_bluetooth_at(&fake), Ok(true)));
    let after = fs::read(&fake).expect("read fake rfkill");
    let expected_change = RfkillEvent {
        idx: 7,
        kind: RFKILL_TYPE_BLUETOOTH,
        op: RFKILL_OP_CHANGE,
        soft: 0,
        hard: 0,
    };
    let mut expected = initial;
    expected.extend_from_slice(&expected_change.encode());
    assert_eq!(after, expected);

    // 只有 Wi-Fi 阻塞、没有蓝牙条目时不写入任何内容。
    let wifi_only = dir.path().join("rfkill-wifi");
    let wifi_bytes = wifi.encode();
    fs::write(&wifi_only, wifi_bytes).expect("write wifi rfkill");
    assert!(matches!(
        soft_unblock_bluetooth_at(&wifi_only),
        Ok(false)
    ));
    assert_eq!(
        fs::read(&wifi_only).expect("read wifi rfkill"),
        wifi_bytes.to_vec()
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PinEvent {
    Required { address: String, name: String },
    Cleared,
}

#[derive(Default)]
struct RecordingObserver {
    events: Mutex<Vec<PinEvent>>,
}

impl RecordingObserver {
    fn events(&self) -> Vec<PinEvent> {
        self.events.lock().expect("observer lock").clone()
    }

    fn wait_until(&self, predicate: impl Fn(&[PinEvent]) -> bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if predicate(&self.events()) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl PinObserver for RecordingObserver {
    fn pin_required(&self, address: &str, name: &str) {
        self.events
            .lock()
            .expect("observer lock")
            .push(PinEvent::Required {
                address: address.to_owned(),
                name: name.to_owned(),
            });
    }

    fn pin_cleared(&self) {
        self.events
            .lock()
            .expect("observer lock")
            .push(PinEvent::Cleared);
    }
}

fn recording_broker(
    runtime: &tokio::runtime::Runtime,
    timeout: Duration,
) -> (Arc<RecordingObserver>, Arc<PinBroker>) {
    let recorder = Arc::new(RecordingObserver::default());
    let observer: Arc<dyn PinObserver> = recorder.clone();
    let broker = Arc::new(PinBroker::new(
        runtime.handle().clone(),
        timeout,
        observer,
    ));
    (recorder, broker)
}

#[test]
fn agent_pin_request_submit_roundtrip() {
    let runtime = test_runtime();
    let (recorder, broker) = recording_broker(&runtime, Duration::from_secs(5));
    let task_broker = Arc::clone(&broker);
    let join = runtime.spawn(async move {
        task_broker
            .request_pin("aa:bb:cc:dd:ee:ff".to_owned(), "Headphones".to_owned())
            .await
    });
    assert!(recorder.wait_until(
        |events| matches!(events.last(), Some(PinEvent::Required { .. })),
        Duration::from_secs(2),
    ));
    assert_eq!(
        broker.pending(),
        Some((
            "AA:BB:CC:DD:EE:FF".to_owned(),
            "Headphones".to_owned()
        ))
    );

    assert!(broker
        .submit_pin("11:22:33:44:55:66", "123456".to_owned())
        .is_err());
    assert!(broker.submit_pin("AA:BB:CC:DD:EE:FF", "  ".to_owned()).is_err());
    assert!(broker.pending().is_some());

    broker
        .submit_pin("aa:bb:cc:dd:ee:ff", " 123456 ".to_owned())
        .expect("submit pin");
    let result = runtime.block_on(join).expect("join pin task");
    assert_eq!(result, PinResult::Pin("123456".to_owned()));
    assert!(broker.pending().is_none());
    let events = recorder.events();
    assert_eq!(
        events[0],
        PinEvent::Required {
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            name: "Headphones".to_owned(),
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, PinEvent::Cleared))
            .count(),
        1
    );
}

#[test]
fn agent_pin_timeout_and_cancel_cleanup() {
    let runtime = test_runtime();

    // 超时路径：结果 Canceled、挂起清空、observer 收到 cleared。
    let (recorder, broker) = recording_broker(&runtime, Duration::from_millis(60));
    let task_broker = Arc::clone(&broker);
    let join = runtime.spawn(async move {
        task_broker
            .request_pin("AA:BB:CC:DD:EE:10".to_owned(), "Timeout".to_owned())
            .await
    });
    assert!(recorder.wait_until(
        |events| matches!(events.last(), Some(PinEvent::Required { .. })),
        Duration::from_secs(2),
    ));
    let result = runtime.block_on(join).expect("join timeout task");
    assert_eq!(result, PinResult::Canceled);
    assert!(broker.pending().is_none());
    assert!(recorder.wait_until(
        |events| matches!(events.last(), Some(PinEvent::Cleared)),
        Duration::from_secs(2),
    ));

    // 取消路径：按地址取消，其他地址不影响挂起请求；过期 id 也不影响。
    let (recorder, broker) = recording_broker(&runtime, Duration::from_secs(5));
    let task_broker = Arc::clone(&broker);
    let join = runtime.spawn(async move {
        task_broker
            .request_pin("AA:BB:CC:DD:EE:20".to_owned(), "Cancel".to_owned())
            .await
    });
    assert!(recorder.wait_until(
        |events| matches!(events.last(), Some(PinEvent::Required { .. })),
        Duration::from_secs(2),
    ));
    assert!(!broker.cancel_for("AA:BB:CC:DD:EE:99"));
    broker.expire(999);
    assert!(broker.pending().is_some());
    assert!(broker.cancel_for("aa:bb:cc:dd:ee:20"));
    let result = runtime.block_on(join).expect("join cancel task");
    assert_eq!(result, PinResult::Canceled);
    assert!(broker.pending().is_none());
    let events = recorder.events();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, PinEvent::Cleared))
            .count(),
        1
    );

    // BlueZ 错误名映射（Agent1 超时/取消对外必须返回 org.bluez.Error.Canceled）。
    assert_eq!(AGENT_PATH, "/org/nosdshell/BluezAgent");
    assert_eq!(AGENT_CAPABILITY, "KeyboardDisplay");
    assert_eq!(
        zbus::DBusError::name(&BluezError::Canceled("timeout".to_owned())).as_str(),
        "org.bluez.Error.Canceled"
    );
    assert_eq!(
        <BluezAgent as Interface>::name().as_str(),
        "org.bluez.Agent1"
    );
}

#[test]
fn discovery_owners_refcount_transitions() {
    let mut owners = DiscoveryOwners::default();
    assert_eq!(owners.start(""), DiscoveryAction::None);
    assert_eq!(owners.owner_count(), 0);

    // 0 -> 1：启动。
    assert_eq!(owners.start("ui"), DiscoveryAction::Start);
    assert_eq!(owners.owner_count(), 1);
    assert!(owners.is_active());

    // 同 owner 重复 acquire 幂等。
    assert_eq!(owners.start("ui"), DiscoveryAction::None);
    assert_eq!(owners.owner_count(), 1);

    // 1 -> 2：幂等，不重复 Start。
    assert_eq!(owners.start("settings"), DiscoveryAction::None);
    assert_eq!(owners.owner_count(), 2);

    // 未知 owner 释放是 no-op。
    assert_eq!(owners.stop("unknown"), DiscoveryAction::None);
    assert_eq!(owners.owner_count(), 2);

    // 2 -> 1：保持扫描。
    assert_eq!(owners.stop("ui"), DiscoveryAction::None);
    assert_eq!(owners.owner_count(), 1);
    assert!(owners.is_active());

    // 1 -> 0：停止。
    assert_eq!(owners.stop("settings"), DiscoveryAction::Stop);
    assert_eq!(owners.owner_count(), 0);
    assert!(!owners.is_active());

    // 再释放一次仍为 no-op。
    assert_eq!(owners.stop("settings"), DiscoveryAction::None);
}

fn rpc_call(
    hub: &Hub,
    client: u64,
    rx: &Receiver<Vec<u8>>,
    method: &str,
    args: Value,
) -> Reply {
    hub.handle(
        client,
        Message::Call(Call {
            id: 1,
            method: method.to_owned(),
            args,
        }),
    )
    .expect("handle rpc call");
    match recv_sink_message(rx) {
        Message::Reply(reply) => reply,
        other => panic!("expected reply, got {other:?}"),
    }
}

#[test]
fn auto_connect_store_persists_qml_compatible_json() {
    let dir = TempDir::new("auto-connect");
    let path = dir.path().join("cache").join("nosdshell").join("bluetooth_devices.json");
    let mut store = AutoConnectStore::load(path.clone());
    assert!(!store.is_enabled("AA:BB:CC:DD:EE:FF"));
    store.set("aa:bb:cc:dd:ee:ff", true, "Headphones");
    assert!(store.is_enabled("AA:BB:CC:DD:EE:FF"));
    store.save().expect("save store");

    let text = fs::read_to_string(&path).expect("read store");
    let json: serde_json::Value = serde_json::from_str(&text).expect("parse store json");
    let entry = json
        .get("autoConnectSettings")
        .and_then(|value| value.get("AA:BB:CC:DD:EE:FF"))
        .expect("legacy entry");
    assert_eq!(entry.get("autoConnect").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(
        entry.get("deviceName").and_then(|v| v.as_str()),
        Some("Headphones")
    );

    let mut loaded = AutoConnectStore::load(path.clone());
    assert!(loaded.is_enabled("aa:bb:cc:dd:ee:ff"));
    loaded.set("AA:BB:CC:DD:EE:FF", false, "");
    loaded.save().expect("save disabled");
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read disabled store"))
            .expect("parse disabled store");
    assert_eq!(
        json.get("autoConnectSettings")
            .and_then(|value| value.as_object())
            .map(|object| object.len()),
        Some(0)
    );

    // 损坏/缺失文件按空偏好处理，不崩溃。
    fs::write(&path, "not json").expect("write broken store");
    assert!(!AutoConnectStore::load(path).is_enabled("AA:BB:CC:DD:EE:FF"));

    assert_eq!(
        nosd_daemon::bluetooth::cache_path_from(Some("/tmp/xdg"), Some("/home/u")),
        std::path::PathBuf::from("/tmp/xdg/nosdshell/bluetooth_devices.json")
    );
    assert_eq!(
        nosd_daemon::bluetooth::cache_path_from(None, Some("/home/u")),
        std::path::PathBuf::from("/home/u/.cache/nosdshell/bluetooth_devices.json")
    );
}

#[test]
fn graceful_degradation_publishes_static_snapshots_and_friendly_rpc_errors() {
    let dir = TempDir::new("bt-degrade");
    let runtime = test_runtime();
    let hub = Arc::new(Hub::new("test-version".to_owned(), vec!["core".to_owned()]));
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_for_sink = Arc::clone(&logs);
    let sink: LogSink = Arc::new(move |message: &str| {
        logs_for_sink
            .lock()
            .expect("log lock")
            .push(message.to_owned());
    });
    let options = BluetoothOptions {
        system_bus_address: Some(format!(
            "unix:path={}",
            dir.path().join("missing-system-bus.sock").display()
        )),
        rfkill_path: dir.path().join("missing-rfkill"),
        cache_path: dir.path().join("bluetooth_devices.json"),
        log_sink: Some(sink),
        ..BluetoothOptions::default()
    };
    let handle = spawn_for_tests(Arc::clone(&hub), runtime.handle().clone(), options);
    assert_eq!(
        handle.wait_initialized(Duration::from_secs(3)),
        InitPhase::Unavailable
    );
    assert!(!handle.is_available());

    // 降级只发一条 info 日志，不报错。
    let logs = logs.lock().expect("log lock").clone();
    assert_eq!(logs.len(), 1, "expected exactly one info log, got {logs:?}");
    assert!(logs[0].contains("unavailable"), "log was {:?}", logs[0]);

    // 静态快照：bluetooth.state 全字段 available=false，rows 为空。
    let (state_rev, state) = hub.cached_state("bluetooth.state").expect("state snapshot");
    assert_eq!(state_rev, 1);
    assert_eq!(state.get("available"), Some(&Value::Bool(false)));
    assert_eq!(state.get("enabled"), Some(&Value::Bool(false)));
    assert_eq!(state.get("blocked"), Some(&Value::Bool(false)));
    assert_eq!(state.get("scanningActive"), Some(&Value::Bool(false)));
    assert_eq!(state.get("pinRequired"), Some(&Value::Bool(false)));
    assert_eq!(state.as_i64("connectedCount"), Some(0));
    assert_eq!(state.get("lastError"), Some(&Value::Text(String::new())));
    assert_eq!(state_field_names(&state).len(), 12);

    let (devices_rev, devices) = hub
        .cached_state("bluetooth.devices")
        .expect("devices snapshot");
    assert_eq!(devices_rev, 1);
    assert_eq!(
        devices.get("rows"),
        Some(&Value::Array(Vec::new()))
    );
    let topics = hub.cached_topics();
    assert_eq!(
        topics,
        vec![
            "bluetooth.devices".to_owned(),
            "bluetooth.state".to_owned()
        ]
    );

    // 所有 bluetooth.* RPC 都返回友好错误且不改变静态快照。
    let (client, rx) = welcomed_direct_client(&hub, 64);
    let calls = vec![
        (
            "bluetooth.set_enabled",
            Value::object([("enabled", Value::Bool(true))]),
        ),
        (
            "bluetooth.set_discoverable",
            Value::object([("enabled", Value::Bool(true))]),
        ),
        (
            "bluetooth.start_discovery",
            Value::object([("owner", Value::Text("ui".to_owned()))]),
        ),
        (
            "bluetooth.stop_discovery",
            Value::object([("owner", Value::Text("ui".to_owned()))]),
        ),
        (
            "bluetooth.connect",
            Value::object([("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned()))]),
        ),
        (
            "bluetooth.disconnect",
            Value::object([("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned()))]),
        ),
        (
            "bluetooth.pair",
            Value::object([("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned()))]),
        ),
        (
            "bluetooth.cancel_pair",
            Value::object([("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned()))]),
        ),
        (
            "bluetooth.submit_pin",
            Value::object([
                ("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned())),
                ("pin", Value::Text("123456".to_owned())),
            ]),
        ),
        (
            "bluetooth.forget",
            Value::object([("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned()))]),
        ),
        (
            "bluetooth.set_trusted",
            Value::object([
                ("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned())),
                ("trusted", Value::Bool(true)),
            ]),
        ),
        (
            "bluetooth.set_auto_connect",
            Value::object([
                ("address", Value::Text("AA:BB:CC:DD:EE:FF".to_owned())),
                ("enabled", Value::Bool(true)),
            ]),
        ),
    ];
    for (method, args) in calls {
        let reply = rpc_call(&hub, client, &rx, method, args);
        assert!(!reply.ok, "{method} unexpectedly succeeded");
        let error = reply.error.expect("error message");
        assert!(
            error.contains("bluetooth unavailable"),
            "{method} error was {error:?}"
        );
    }
    let (_, state_after) = hub.cached_state("bluetooth.state").expect("state cached");
    assert_eq!(state_after.get("available"), Some(&Value::Bool(false)));
    let (_, devices_after) = hub
        .cached_state("bluetooth.devices")
        .expect("devices cached");
    assert_eq!(devices_after.get("rows"), Some(&Value::Array(Vec::new())));
    assert_eq!(
        normalize_address("  aa:bb:cc:dd:ee:ff "),
        "AA:BB:CC:DD:EE:FF"
    );
}

#[test]
fn set_enabled_is_rejected_when_airplane_mode_is_enabled() {
    let dir = TempDir::new("bt-airplane");
    let runtime = test_runtime();
    let hub = Arc::new(Hub::new("test-version".to_owned(), vec!["core".to_owned()]));
    hub.publish_snapshot(
        "network.state",
        1,
        Value::object([("airplaneModeEnabled", Value::Bool(true))]),
    );
    let options = BluetoothOptions {
        system_bus_address: Some(format!(
            "unix:path={}",
            dir.path().join("missing-system-bus.sock").display()
        )),
        rfkill_path: dir.path().join("missing-rfkill"),
        cache_path: dir.path().join("bluetooth_devices.json"),
        ..BluetoothOptions::default()
    };
    let _handle = spawn_for_tests(Arc::clone(&hub), runtime.handle().clone(), options);
    let (client, rx) = welcomed_direct_client(&hub, 64);
    let reply = rpc_call(
        &hub,
        client,
        &rx,
        "bluetooth.set_enabled",
        Value::object([("enabled", Value::Bool(true))]),
    );
    assert!(!reply.ok);
    assert_eq!(reply.error.as_deref(), Some("airplane mode is enabled"));

    let (client, rx) = welcomed_direct_client(&hub, 64);
    let reply = rpc_call(
        &hub,
        client,
        &rx,
        "bluetooth.set_enabled",
        Value::object([("enabled", Value::Bool(false))]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .expect("error message")
        .contains("bluetooth unavailable"));
}

fn assert_does_not_block<T: Send + 'static>(
    label: &str,
    timeout: Duration,
    run: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run());
    });
    rx.recv_timeout(timeout)
        .unwrap_or_else(|_| panic!("{label} blocked for more than {timeout:?}"))
}

fn make_fifo(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let dir_fd = rustix::fs::open(
        dir,
        rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::DIRECTORY
            | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .expect("open temp dir");
    rustix::fs::mkfifoat(
        &dir_fd,
        name,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )
    .expect("create fifo");
    dir.join(name)
}

#[test]
fn rfkill_nonblocking_read_returns_on_real_device_without_hanging() {
    let path = std::path::PathBuf::from("/dev/rfkill");
    if !path.exists() {
        return;
    }
    let probe_path = path.clone();
    let events = assert_does_not_block(
        "read_events_at(/dev/rfkill)",
        Duration::from_secs(2),
        move || read_events_at(&probe_path),
    );
    match events {
        Ok(events) => {
            let _ = bluetooth_blocked(&events);
        }
        Err(err) => {
            // 无读写权限时立即返回错误同样说明没有阻塞。
            assert!(
                matches!(
                    err.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound
                ),
                "unexpected /dev/rfkill read error: {err:?}"
            );
        }
    }
    let blocked_path = path;
    let _ = assert_does_not_block(
        "bluetooth_blocked_at(/dev/rfkill)",
        Duration::from_secs(2),
        move || bluetooth_blocked_at(&blocked_path),
    );
}

#[test]
fn rfkill_nonblocking_read_returns_on_named_pipe_without_writer() {
    let dir = TempDir::new("rfkill-fifo");
    let fifo = make_fifo(dir.path(), "rfkill");

    let read_fifo = fifo.clone();
    let events = assert_does_not_block(
        "read_events_at(fifo)",
        Duration::from_secs(2),
        move || read_events_at(&read_fifo),
    );
    assert!(events.expect("fifo read").is_empty());

    let blocked_fifo = fifo.clone();
    let blocked = assert_does_not_block(
        "bluetooth_blocked_at(fifo)",
        Duration::from_secs(2),
        move || bluetooth_blocked_at(&blocked_fifo),
    );
    assert!(!blocked);

    let unblock_fifo = fifo;
    let unblocked = assert_does_not_block(
        "soft_unblock_bluetooth_at(fifo)",
        Duration::from_secs(2),
        move || soft_unblock_bluetooth_at(&unblock_fifo),
    );
    assert!(matches!(unblocked, Ok(false)));
}

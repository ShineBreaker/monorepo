#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nosd_daemon::hardware::backlight;
use nosd_daemon::hardware::host;
use nosd_daemon::hardware::lockkeys;
use nosd_daemon::hardware::power;
use nosd_daemon::hardware::storage;
use nosd_daemon::hardware::{
    self, HardwareOptions, TOPIC_BATTERY, TOPIC_BRIGHTNESS, TOPIC_HOST, TOPIC_INHIBIT,
    TOPIC_LOCKKEYS, TOPIC_POWER_PROFILE, TOPIC_STORAGE,
};
use nosd_daemon::hub::{Hub, SharedHub};
use nosd_daemon::state;
use nosd_protocol::{
    decode_message, Call, Hello, Message, Reply, Topics, Value, PROTOCOL_VERSION,
};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!(
            "nosd-hw-test-{tag}-{}-{}-{nanos}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn missing_bus() -> String {
    format!(
        "unix:path={}/nosd-hardware-missing-bus-{}",
        env::temp_dir().display(),
        std::process::id()
    )
}

fn fake_options(root: &Path) -> HardwareOptions {
    HardwareOptions {
        sys_root: root.join("sys"),
        etc_root: root.join("etc"),
        proc_root: root.join("proc"),
        system_bus: Some(missing_bus()),
    }
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, content).expect("write fake file");
}

fn rows_len(value: &Value) -> Option<usize> {
    match value.get("rows") {
        Some(Value::Array(rows)) => Some(rows.len()),
        _ => None,
    }
}

fn empty_args() -> Value {
    Value::Map(Vec::new())
}

fn recv_message(rx: &Receiver<Vec<u8>>) -> Message {
    let frame = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("message in sink");
    decode_message(&frame).expect("decode sink frame")
}

struct TestClient {
    hub: SharedHub,
    id: u64,
    rx: Receiver<Vec<u8>>,
    next_call: u64,
}

impl TestClient {
    fn new(hub: &SharedHub) -> Self {
        let (tx, rx) = sync_channel(256);
        let id = hub.add_client(tx);
        hub.handle(
            id,
            Message::Hello(Hello {
                proto: PROTOCOL_VERSION,
                client: "hardware-test".to_owned(),
                pid: u64::from(std::process::id()),
            }),
        )
        .expect("hello");
        match recv_message(&rx) {
            Message::Welcome(_) => {}
            other => panic!("expected welcome, got {other:?}"),
        }
        Self {
            hub: hub.clone(),
            id,
            rx,
            next_call: 1,
        }
    }

    fn call_reply(&mut self, method: &str, args: Value) -> Reply {
        let call_id = self.next_call;
        self.next_call += 1;
        self.hub
            .handle(
                self.id,
                Message::Call(Call {
                    id: call_id,
                    method: method.to_owned(),
                    args,
                }),
            )
            .expect("dispatch call");
        loop {
            match recv_message(&self.rx) {
                Message::Reply(reply) if reply.id == call_id => return reply,
                Message::Snapshot(_)
                | Message::Patch(_)
                | Message::ListDelta(_)
                | Message::Event(_) => {}
                other => panic!("unexpected message while waiting reply: {other:?}"),
            }
        }
    }

    fn call_ok(&mut self, method: &str, args: Value) -> Value {
        let reply = self.call_reply(method, args);
        assert!(reply.ok, "call {method} failed: {:?}", reply.error);
        reply.result.expect("reply result")
    }

    fn call_err(&mut self, method: &str, args: Value) -> String {
        let reply = self.call_reply(method, args);
        assert!(!reply.ok, "call {method} unexpectedly succeeded");
        reply.error.expect("error text")
    }

    fn sub(&self, topics: &[&str]) {
        self.hub
            .handle(
                self.id,
                Message::Sub(Topics {
                    topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
                }),
            )
            .expect("subscribe");
    }

    fn unsub(&self, topics: &[&str]) {
        self.hub
            .handle(
                self.id,
                Message::Unsub(Topics {
                    topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
                }),
            )
            .expect("unsubscribe");
    }
}

impl Drop for TestClient {
    fn drop(&mut self) {
        self.hub.remove_client(self.id);
    }
}

fn wait_until(mut predicate: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if predicate() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn cached(hub: &Hub, topic: &str) -> Value {
    hub.cached_state(topic)
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("topic {topic} must be cached"))
}

fn ov_bool(value: bool) -> OwnedValue {
    OwnedValue::from(value)
}

fn ov_u32(value: u32) -> OwnedValue {
    OwnedValue::from(value)
}

fn ov_u64(value: u64) -> OwnedValue {
    OwnedValue::from(value)
}

fn ov_i64(value: i64) -> OwnedValue {
    OwnedValue::from(value)
}

fn ov_f64(value: f64) -> OwnedValue {
    OwnedValue::from(value)
}

fn ov_str(value: &str) -> OwnedValue {
    OwnedValue::try_from(zbus::zvariant::Value::from(value)).expect("owned str")
}

fn ov_obj(value: &str) -> OwnedValue {
    OwnedValue::from(ObjectPath::try_from(value).expect("valid object path"))
}

fn ov_bytes(bytes: &[u8]) -> OwnedValue {
    OwnedValue::try_from(zbus::zvariant::Value::from(bytes.to_vec())).expect("owned bytes")
}

fn props(entries: Vec<(&str, OwnedValue)>) -> HashMap<String, OwnedValue> {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[test]
fn backlight_scan_priority_percent_and_clamp() {
    let dir = TempDir::new("backlight");
    let sys = dir.path().join("sys");
    let base = sys.join("class/backlight");
    write_file(&base.join("firmware0/type"), "firmware\n");
    write_file(&base.join("firmware0/max_brightness"), "1000\n");
    write_file(&base.join("firmware0/brightness"), "500\n");
    write_file(&base.join("platform0/type"), "platform\n");
    write_file(&base.join("platform0/max_brightness"), "100\n");
    write_file(&base.join("platform0/brightness"), "25\n");
    write_file(&base.join("raw0/type"), "raw\n");
    write_file(&base.join("raw0/max_brightness"), "200\n");
    write_file(&base.join("raw0/brightness"), "100\n");

    let snapshot = backlight::scan(&sys);
    assert_eq!(snapshot.devices.len(), 3);
    assert_eq!(snapshot.primary().expect("primary").name, "raw0");
    assert_eq!(snapshot.primary().expect("primary").percent(), 50);
    assert!((snapshot.primary().expect("primary").brightness() - 0.5).abs() < 1e-9);
    let value = snapshot.to_value();
    assert_eq!(value.as_bool("available"), Some(true));
    assert_eq!(value.as_str("device"), Some("raw0"));
    assert_eq!(value.as_u64("percent"), Some(50));
    assert_eq!(rows_len(&value), Some(3));
    // raw 优先于 platform 与 firmware，即使 firmware 最大亮度更高。
    assert_eq!(
        value
            .as_array("rows")
            .expect("rows")
            .iter()
            .map(|row| row.as_str("device").expect("row device").to_owned())
            .collect::<Vec<_>>(),
        vec!["raw0".to_owned(), "platform0".to_owned(), "firmware0".to_owned()]
    );

    // 边界夹紧与非法文件。
    write_file(&base.join("raw0/brightness"), "999\n");
    let clamped = backlight::scan(&sys);
    assert_eq!(clamped.primary().expect("primary").raw, 200);
    write_file(&base.join("raw0/brightness"), "negative\n");
    assert_eq!(backlight::scan(&sys).devices.len(), 2);

    // DDC 参数纯函数校验（只按需调用，不启动轮询）。
    let args = backlight::ddc_set_args("7", 140);
    assert_eq!(
        args,
        vec![
            "-b",
            "7",
            "--noverify",
            "--async",
            "--enable-dynamic-sleep",
            "--sleep-multiplier=0.05",
            "setvcp",
            "10",
            "100"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    );

    // RPC 在假 sysfs + 不存在的 system bus 下回退直接写 sysfs。
    write_file(&base.join("raw0/brightness"), "200\n");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let options = fake_options(dir.path());
    let handle = hardware::start_with_options(hub.clone(), options);
    let initial = cached(&hub, TOPIC_BRIGHTNESS);
    assert_eq!(initial.as_bool("available"), Some(true));
    assert_eq!(initial.as_u64("percent"), Some(100));

    let mut client = TestClient::new(&hub);
    let result = client.call_ok(
        "hardware.set_brightness",
        Value::object([("value", Value::from(0.25))]),
    );
    assert_eq!(result.as_str("device"), Some("raw0"));
    assert_eq!(result.as_u64("percent"), Some(25));
    assert_eq!(
        fs::read_to_string(base.join("raw0/brightness"))
            .expect("raw brightness")
            .trim(),
        "50"
    );
    let state = cached(&hub, TOPIC_BRIGHTNESS);
    assert_eq!(state.as_u64("percent"), Some(25));
    assert!((backlight::scan(&sys).primary().expect("primary").brightness() - 0.25).abs() < 1e-9);

    // 上界/下界夹紧。
    let result = client.call_ok(
        "hardware.set_brightness",
        Value::object([("value", Value::from(9.0))]),
    );
    assert_eq!(result.as_u64("percent"), Some(100));
    assert_eq!(
        fs::read_to_string(base.join("raw0/brightness"))
            .expect("raw brightness")
            .trim(),
        "200"
    );
    let result = client.call_ok(
        "hardware.set_brightness",
        Value::object([("value", Value::from(-3.0))]),
    );
    assert_eq!(result.as_u64("percent"), Some(0));
    assert_eq!(
        fs::read_to_string(base.join("raw0/brightness"))
            .expect("raw brightness")
            .trim(),
        "0"
    );

    // increase / decrease 默认步长 0.05，支持指定 device 与 step。
    client.call_ok(
        "hardware.set_brightness",
        Value::object([
            ("value", Value::from(0.2)),
            ("device", Value::from("raw0")),
        ]),
    );
    let up = client.call_ok(
        "hardware.increase_brightness",
        Value::object([("step", Value::from(0.1))]),
    );
    assert_eq!(up.as_u64("percent"), Some(30));
    let down = client.call_ok(
        "hardware.decrease_brightness",
        Value::object([("step", Value::from(0.2))]),
    );
    assert_eq!(down.as_u64("percent"), Some(10));

    // refresh 读取外部变化。
    write_file(&base.join("raw0/brightness"), "100\n");
    let refreshed = client.call_ok("hardware.refresh_brightness", empty_args());
    assert_eq!(refreshed.as_u64("percent"), Some(50));
    assert_eq!(cached(&hub, TOPIC_BRIGHTNESS).as_u64("percent"), Some(50));

    // 未知设备返回错误而不崩。
    let err = client.call_err(
        "hardware.set_brightness",
        Value::object([
            ("value", Value::from(0.5)),
            ("device", Value::from("missing-device")),
        ]),
    );
    assert!(err.contains("unknown backlight device"), "{err}");

    drop(handle);
}

#[test]
fn lockkeys_discover_and_lifecycle_sleep_wake() {
    let dir = TempDir::new("lockkeys");
    let sys = dir.path().join("sys");
    let leds = sys.join("class/leds");
    let caps = leds.join("input0::capslock/brightness");
    let num = leds.join("input0::numlock/brightness");
    let scroll = leds.join("input0::scrolllock/brightness");
    write_file(&caps, "0\n");
    write_file(&num, "0\n");
    write_file(&scroll, "0\n");
    write_file(&leds.join("input0::compose/brightness"), "1\n");
    write_file(&leds.join("kbd-backlight/brightness"), "1\n");

    let paths = lockkeys::discover(&sys);
    assert_eq!(paths.capslock, vec![caps.clone()]);
    assert_eq!(paths.numlock, vec![num.clone()]);
    assert_eq!(paths.scrolllock, vec![scroll.clone()]);

    let initial = lockkeys::read_state(&paths, &lockkeys::LockKeyState::default());
    assert_eq!(
        initial,
        lockkeys::LockKeyState {
            available: true,
            caps_lock: false,
            num_lock: false,
            scroll_lock: false,
        }
    );
    write_file(&num, "1\n");
    let next = lockkeys::read_state(&paths, &initial);
    assert!(next.num_lock);
    fs::remove_file(&num).expect("remove fake led");
    let preserved = lockkeys::read_state(&paths, &next);
    assert!(preserved.num_lock, "failed reads must preserve previous state");

    // 重新建立文件并启动完整硬件模块（注入不存在总线）。
    write_file(&num, "0\n");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let handle = hardware::start_with_options(hub.clone(), fake_options(dir.path()));
    let snapshot = cached(&hub, TOPIC_LOCKKEYS);
    assert_eq!(snapshot.as_bool("available"), Some(true));
    assert_eq!(snapshot.as_bool("capsLock"), Some(false));

    // 0 订阅：修改 sysfs 后必须保持休眠，不更新缓存。
    write_file(&caps, "1\n");
    thread::sleep(Duration::from_millis(320));
    assert_eq!(
        cached(&hub, TOPIC_LOCKKEYS).as_bool("capsLock"),
        Some(false),
        "no polling while there are zero subscribers"
    );

    // 首个订阅者触发立即读取并发布 patch。
    let client = TestClient::new(&hub);
    client.sub(&[TOPIC_LOCKKEYS]);
    assert!(
        wait_until(
            || cached(&hub, TOPIC_LOCKKEYS).as_bool("capsLock") == Some(true),
            Duration::from_secs(2),
        ),
        "subscriber activation must wake polling and patch capsLock"
    );

    // 订阅期间继续反映变化。
    write_file(&num, "1\n");
    assert!(wait_until(
        || cached(&hub, TOPIC_LOCKKEYS).as_bool("numLock") == Some(true),
        Duration::from_secs(2),
    ));

    // 取消最后一个订阅后重新休眠。
    client.unsub(&[TOPIC_LOCKKEYS]);
    thread::sleep(Duration::from_millis(260));
    write_file(&caps, "0\n");
    write_file(&num, "0\n");
    thread::sleep(Duration::from_millis(320));
    let still = cached(&hub, TOPIC_LOCKKEYS);
    assert_eq!(still.as_bool("capsLock"), Some(true));
    assert_eq!(still.as_bool("numLock"), Some(true));

    // 空 sysfs 时无可用 LED，发布静态不可用快照且不启动轮询。
    let empty_dir = TempDir::new("lockkeys-empty");
    let empty_hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let empty_handle = hardware::start_with_options(empty_hub.clone(), fake_options(empty_dir.path()));
    let empty = cached(&empty_hub, TOPIC_LOCKKEYS);
    assert_eq!(empty.as_bool("available"), Some(false));
    drop(empty_handle);
    drop(handle);
}

#[test]
fn host_parses_os_release_and_uptime_from_fake_roots() {
    let dir = TempDir::new("host");
    let etc = dir.path().join("etc");
    let proc_dir = dir.path().join("proc");
    write_file(
        &etc.join("os-release"),
        "NAME=\"Guix System\"\nID=guix\nPRETTY_NAME=\"Guix System \\\"Test\\\"\"\nLOGO=guix-icon\n# comment\n",
    );
    write_file(&etc.join("hostname"), "fake-host\n");
    write_file(&proc_dir.join("sys/kernel/osrelease"), "6.12.3-gnu\n");
    write_file(&proc_dir.join("uptime"), "12345.67 999.00\n");

    let parsed = host::parse_os_release("ID=TestOS\nNAME=Test OS\nPRETTY_NAME=\"Test \\\"OS\\\"\"\nLOGO=logo-x\n");
    assert_eq!(parsed.id, "testos");
    assert_eq!(parsed.name, "Test OS");
    assert_eq!(parsed.pretty_name, "Test \"OS\"");
    assert_eq!(parsed.logo, "logo-x");

    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let info = host::HostInfo::load(&etc, &proc_dir);
    let after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs();
    assert_eq!(info.os_id, "guix");
    assert_eq!(info.os_name, "Guix System");
    assert_eq!(info.os_pretty_name, "Guix System \"Test\"");
    assert_eq!(info.os_logo, "guix-icon");
    assert_eq!(info.host_name, "fake-host");
    assert_eq!(info.kernel_release, "6.12.3-gnu");
    assert_eq!(info.architecture, std::env::consts::ARCH);
    assert_eq!(info.initial_uptime_seconds, 12345);
    assert!(info.boot_time_unix_secs <= after.saturating_sub(12345));
    assert!(info.boot_time_unix_secs + 12345 >= before.saturating_sub(2));

    let value = info.to_value(SystemTime::now());
    assert_eq!(value.as_bool("available"), Some(true));
    assert_eq!(value.as_str("osId"), Some("guix"));
    assert_eq!(value.as_str("osName"), Some("Guix System"));
    assert_eq!(value.as_str("osPrettyName"), Some("Guix System \"Test\""));
    assert_eq!(value.as_str("osLogo"), Some("guix-icon"));
    assert_eq!(value.as_str("hostname"), Some("fake-host"));
    assert_eq!(value.as_str("hostName"), Some("fake-host"));
    assert_eq!(value.as_str("kernelRelease"), Some("6.12.3-gnu"));
    assert!(value.as_u64("bootTimeUnixSecs").is_some());
    let uptime = value.as_u64("uptimeSeconds").expect("uptime");
    assert!((12345..=12348).contains(&uptime), "uptime={uptime}");
    assert!(value.get("wlsunsetAvailable").is_some());
    assert!(value.get("gnomeCalendarAvailable").is_some());
    assert!(value.get("wtypeAvailable").is_some());
    assert!(value.get("availableDiscordClients").is_some());
    assert!(value.get("availableCodeClients").is_some());

    // 通过硬件模块与 hardware.get_host RPC 获取最新 uptime。
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let options = HardwareOptions {
        sys_root: dir.path().join("sys"),
        etc_root: etc.clone(),
        proc_root: proc_dir.clone(),
        system_bus: Some(missing_bus()),
    };
    let handle = hardware::start_with_options(hub.clone(), options);
    let state = cached(&hub, TOPIC_HOST);
    assert_eq!(state.as_str("osId"), Some("guix"));
    let mut client = TestClient::new(&hub);
    let host = client.call_ok("hardware.get_host", empty_args());
    assert_eq!(host.as_str("osPrettyName"), Some("Guix System \"Test\""));
    assert_eq!(host.as_str("hostname"), Some("fake-host"));
    assert!(host.as_u64("uptimeSeconds").expect("rpc uptime") >= 12345);
    let refreshed = client.call_ok("hardware.refresh_host_tools", empty_args());
    assert_eq!(refreshed.as_bool("available"), Some(true));
    assert!(refreshed.get("availableDiscordClients").is_some());
    assert!(refreshed.get("availableCodeClients").is_some());
    drop(handle);

    // /etc/conf.d/hostname 回退与缺失文件容错。
    let etc2 = dir.path().join("etc2");
    write_file(&etc2.join("conf.d/hostname"), "  HOSTNAME=\"gentoo-box\"\n");
    let info2 = host::HostInfo::load(&etc2, &proc_dir.join("missing"));
    assert_eq!(info2.host_name, "gentoo-box");
    assert_eq!(info2.os_id, "");
    assert_eq!(info2.initial_uptime_seconds, 0);
}

#[test]
fn host_tools_detect_from_path_and_home_without_subprocess() {
    let dir = TempDir::new("host-tools");
    let bin = dir.path().join("bin");
    let home = dir.path().join("home");
    let make_exec = |path: &Path| {
        write_file(path, "#!/bin/sh\n");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod executable");
    };
    make_exec(&bin.join("wlsunset"));
    make_exec(&bin.join("gnome-calendar"));
    // 非可执行同名文件不算可用。
    write_file(&bin.join("wtype"), "#!/bin/sh\n");
    fs::set_permissions(bin.join("wtype"), fs::Permissions::from_mode(0o644)).expect("chmod");
    fs::create_dir_all(home.join(".config/vesktop")).expect("mkdir");
    fs::create_dir_all(home.join(".config/Equicord")).expect("mkdir");
    fs::create_dir_all(home.join(".vscode-oss")).expect("mkdir");
    let path = env::join_paths([&bin]).expect("join path");
    let tools = host::HostTools::detect(Some(path.as_os_str()), Some(&home));
    assert!(tools.wlsunset_available);
    assert!(tools.gnome_calendar_available);
    assert!(!tools.wtype_available);
    assert_eq!(
        tools.available_discord_clients,
        vec!["vesktop".to_owned(), "equicord".to_owned()]
    );
    assert_eq!(tools.available_code_clients, vec!["codium".to_owned()]);
    // 缺失 PATH/HOME 时安全回落为空。
    let empty = host::HostTools::detect(None, None);
    assert!(!empty.wlsunset_available);
    assert!(empty.available_discord_clients.is_empty());
    assert!(empty.available_code_clients.is_empty());
}

#[test]
fn storage_pure_model_filter_decode_diff_and_statvfs() {
    let dir = TempDir::new("storage");
    let mount_dir = dir.path().join("usb-mount");
    fs::create_dir_all(&mount_dir).expect("create fake mount dir");
    let usage = storage::statvfs_usage(&mount_dir).expect("statvfs temp dir");
    assert!(usage.total_bytes > 0);
    assert!(usage.used_bytes <= usage.total_bytes);
    assert!(usage.available_bytes <= usage.total_bytes);
    assert!(usage.used_percent <= 100);
    let expected_percent = ((usage.used_bytes as f64 / usage.total_bytes as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    assert_eq!(usage.used_percent, expected_percent);
    assert!(storage::statvfs_usage(&dir.path().join("missing")).is_none());

    let usb_drive = "/org/freedesktop/UDisks2/drives/USB1";
    let sd_drive = "/org/freedesktop/UDisks2/drives/SD1";
    let nvme_drive = "/org/freedesktop/UDisks2/drives/NVME1";
    let p1 = "/org/freedesktop/UDisks2/block_devices/sdb1";
    let p2 = "/org/freedesktop/UDisks2/block_devices/sdb2";
    let sd_part = "/org/freedesktop/UDisks2/block_devices/mmcblk0p1";
    let internal_part = "/org/freedesktop/UDisks2/block_devices/nvme0n1p1";
    let loop_dev = "/org/freedesktop/UDisks2/block_devices/loop0";

    let mount_bytes: Vec<Vec<u8>> = vec![{
        let mut bytes = mount_dir.to_string_lossy().as_bytes().to_vec();
        bytes.push(0);
        bytes
    }];
    let mount_value = OwnedValue::try_from(zbus::zvariant::Value::from(mount_bytes))
        .expect("mount points value");

    let mut objects = storage::ManagedObjects::new();
    objects.insert(
        OwnedObjectPath::try_from(usb_drive).expect("path"),
        HashMap::from([(
            "org.freedesktop.UDisks2.Drive".to_owned(),
            props(vec![
                ("Removable", ov_bool(true)),
                ("ConnectionBus", ov_str("usb")),
                ("Model", ov_str("Flash Drive")),
                ("Vendor", ov_str("Acme")),
                ("CanPowerOff", ov_bool(true)),
                ("Ejectable", ov_bool(false)),
            ]),
        )]),
    );
    objects.insert(
        OwnedObjectPath::try_from(sd_drive).expect("path"),
        HashMap::from([(
            "org.freedesktop.UDisks2.Drive".to_owned(),
            props(vec![
                ("Removable", ov_bool(true)),
                ("ConnectionBus", ov_str("mmc")),
                ("Model", ov_str("SD Card")),
                ("Vendor", ov_str("")),
                ("CanPowerOff", ov_bool(false)),
                ("Ejectable", ov_bool(true)),
            ]),
        )]),
    );
    objects.insert(
        OwnedObjectPath::try_from(nvme_drive).expect("path"),
        HashMap::from([(
            "org.freedesktop.UDisks2.Drive".to_owned(),
            props(vec![
                ("Removable", ov_bool(false)),
                ("ConnectionBus", ov_str("nvme")),
                ("Model", ov_str("Internal")),
                ("Vendor", ov_str("")),
            ]),
        )]),
    );
    objects.insert(
        OwnedObjectPath::try_from(p1).expect("path"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                props(vec![
                    ("Device", ov_bytes(b"/dev/sdb1\0")),
                    ("PreferredDevice", ov_bytes(b"/dev/sdb1\0")),
                    ("IdLabel", ov_str("MYUSB")),
                    ("IdUuid", ov_str("uuid-1")),
                    ("IdType", ov_str("vfat")),
                    ("Size", ov_u64(1_000_000_000)),
                    ("Drive", ov_obj(usb_drive)),
                ]),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                props(vec![("MountPoints", mount_value)]),
            ),
        ]),
    );
    objects.insert(
        OwnedObjectPath::try_from(p2).expect("path"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                props(vec![
                    ("Device", ov_bytes(b"/dev/sdb2\0")),
                    ("IdLabel", ov_str("DATA")),
                    ("IdUuid", ov_str("uuid-2")),
                    ("IdType", ov_str("ext4")),
                    ("Size", ov_u64(500_000_000)),
                    ("Drive", ov_obj(usb_drive)),
                ]),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                props(vec![(
                    "MountPoints",
                    OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<Vec<u8>>::new()))
                        .expect("empty mount points"),
                )]),
            ),
        ]),
    );
    objects.insert(
        OwnedObjectPath::try_from(sd_part).expect("path"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                props(vec![
                    ("Device", ov_bytes(b"/dev/mmcblk0p1\0")),
                    ("IdLabel", ov_str("SD")),
                    ("IdUuid", ov_str("uuid-sd")),
                    ("IdType", ov_str("exfat")),
                    ("Size", ov_u64(64_000_000)),
                    ("Drive", ov_obj(sd_drive)),
                ]),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                props(vec![(
                    "MountPoints",
                    OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<Vec<u8>>::new()))
                        .expect("empty mount points"),
                )]),
            ),
        ]),
    );
    objects.insert(
        OwnedObjectPath::try_from(internal_part).expect("path"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                props(vec![
                    ("Device", ov_bytes(b"/dev/nvme0n1p1\0")),
                    ("IdLabel", ov_str("ROOT")),
                    ("Size", ov_u64(2_000_000_000)),
                    ("Drive", ov_obj(nvme_drive)),
                ]),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                props(vec![(
                    "MountPoints",
                    OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<Vec<u8>>::new()))
                        .expect("empty mount points"),
                )]),
            ),
        ]),
    );
    objects.insert(
        OwnedObjectPath::try_from(loop_dev).expect("path"),
        HashMap::from([(
            "org.freedesktop.UDisks2.Filesystem".to_owned(),
            props(vec![(
                "MountPoints",
                OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<Vec<u8>>::new()))
                    .expect("empty mount points"),
            )]),
        )]),
    );

    let rows = storage::parse_rows(&objects);
    assert_eq!(rows.len(), 3, "internal and loop devices must be filtered out");
    let row_sd = rows
        .iter()
        .find(|row| row.key == sd_part)
        .expect("sd row");
    assert_eq!(row_sd.device, "/dev/mmcblk0p1");
    assert!(row_sd.removable);
    assert!(row_sd.can_eject);
    assert_eq!(row_sd.connection_bus, "mmc");
    assert_eq!(row_sd.fs_type, "exfat");
    assert!(!row_sd.mounted);

    let row_p1 = rows.iter().find(|row| row.key == p1).expect("p1 row");
    assert_eq!(row_p1.path, "/dev/sdb1");
    assert_eq!(row_p1.device, "/dev/sdb1");
    assert_eq!(row_p1.label, "MYUSB");
    assert_eq!(row_p1.uuid, "uuid-1");
    assert_eq!(row_p1.fs_type, "vfat");
    assert_eq!(row_p1.drive_path, usb_drive);
    assert_eq!(row_p1.drive_model, "Flash Drive");
    assert_eq!(row_p1.drive_vendor, "Acme");
    assert_eq!(row_p1.connection_bus, "usb");
    assert!(row_p1.removable);
    assert!(row_p1.mounted);
    assert!(row_p1.can_eject);
    assert_eq!(row_p1.mount_point, mount_dir.to_string_lossy());
    // parse_rows() 会对同一个实时挂载点再次调用 statvfs；测试期间宿主磁盘的
    // 写入让 used/available 变动几十 KB，因此这里校验不变量与容差，而不是
    // 要求两次采样逐字节相等（那会偶发失败）。
    assert!(row_p1.size_bytes > 0);
    assert!(row_p1.used_bytes <= row_p1.size_bytes);
    assert!(row_p1.available_bytes <= row_p1.size_bytes);
    assert!(row_p1.used_percent <= 100);
    let byte_tolerance = usage.total_bytes / 1000 + 1_048_576;
    assert!(row_p1.size_bytes.abs_diff(usage.total_bytes) <= byte_tolerance);
    assert!(row_p1.used_bytes.abs_diff(usage.used_bytes) <= byte_tolerance);
    assert!(row_p1.available_bytes.abs_diff(usage.available_bytes) <= byte_tolerance);
    assert!(row_p1.used_percent.abs_diff(usage.used_percent) <= 1);
    let row_value = row_p1.to_value();
    assert_eq!(row_value.as_str("key"), Some(p1));
    assert_eq!(row_value.as_str("drivePath"), Some(usb_drive));
    assert_eq!(row_value.as_bool("mounted"), Some(true));
    assert_eq!(row_value.as_u64("sizeBytes"), Some(row_p1.size_bytes));
    assert_eq!(row_value.as_u64("usedBytes"), Some(row_p1.used_bytes));

    let row_p2 = rows.iter().find(|row| row.key == p2).expect("p2 row");
    assert_eq!(row_p2.size_bytes, 500_000_000);
    assert_eq!(row_p2.used_bytes, 0);
    assert_eq!(row_p2.available_bytes, 0);
    assert_eq!(row_p2.used_percent, 0);
    assert!(!row_p2.mounted);
    assert!(row_p2.mount_point.is_empty());
    assert!(rows.windows(2).all(|pair| pair[0].device <= pair[1].device));

    let snapshot = storage::StorageSnapshot {
        available: true,
        busy: false,
        last_error: String::new(),
        rows: rows.clone(),
    };
    assert_eq!(snapshot.drive_count(), 2);
    assert_eq!(snapshot.mounted_count(), 1);
    assert_eq!(snapshot.to_value().as_u64("driveCount"), Some(2));
    assert_eq!(snapshot.to_value().as_u64("mountedCount"), Some(1));
    assert_eq!(rows_len(&snapshot.to_value()), Some(3));

    // 增量 diff_rows：删除 p2、修改 p1、插入新挂载点并验证 list ops 应用后与目标完全一致。
    let mut next = rows.clone();
    next.retain(|row| row.key != p2);
    next.iter_mut().find(|row| row.key == p1).expect("p1").label = "RENAMED".to_owned();
    let mut added = next[0].clone();
    added.key = "/org/freedesktop/UDisks2/block_devices/sdc1".to_owned();
    added.device = "/dev/sdc1".to_owned();
    added.path = "/dev/sdc1".to_owned();
    added.label = "NEW".to_owned();
    next.push(added);
    next.sort_by(|a, b| a.device.cmp(&b.device).then_with(|| a.key.cmp(&b.key)));

    let ops = storage::diff_rows(&rows, &next);
    assert!(!ops.is_empty());
    assert!(usage.total_bytes > 0);
    let mut model_state = Value::object([(
        "rows",
        Value::Array(rows.iter().map(storage::StorageRow::to_value).collect()),
    )]);
    state::apply_list_ops(&mut model_state, &ops).expect("apply list ops");
    let expected: Vec<Value> = next.iter().map(storage::StorageRow::to_value).collect();
    let actual = match model_state.get("rows") {
        Some(Value::Array(rows)) => rows.as_slice(),
        other => panic!("rows must be array, got {other:?}"),
    };
    assert_eq!(actual, expected.as_slice());
    assert!(storage::diff_rows(&next, &next).is_empty());

    assert_eq!(
        storage::decode_null_terminated(b"/media/My Disk\0ignored"),
        "/media/My Disk"
    );

    // RPC 在不可用 UDisks2 下安全失败，busy 回落到 false 并记录 lastError。
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let handle = hardware::start_with_options(hub.clone(), fake_options(dir.path()));
    let initial = cached(&hub, TOPIC_STORAGE);
    assert_eq!(initial.as_bool("available"), Some(false));
    assert_eq!(initial.as_u64("driveCount"), Some(0));
    assert_eq!(initial.as_u64("mountedCount"), Some(0));
    assert_eq!(initial.as_bool("busy"), Some(false));
    assert_eq!(initial.as_str("lastError"), Some(""));
    assert_eq!(initial.as_array("rows").map(<[Value]>::len), Some(0));

    let mut client = TestClient::new(&hub);
    let err = client.call_err("storage.refresh", empty_args());
    assert!(!err.is_empty());
    let after = cached(&hub, TOPIC_STORAGE);
    assert_eq!(after.as_bool("busy"), Some(false));
    assert!(!after.as_str("lastError").unwrap_or_default().is_empty());
    let _ = client.call_err(
        "storage.mount",
        Value::object([("path", Value::from("/dev/sdz1"))]),
    );
    let _ = client.call_err(
        "storage.unmount",
        Value::object([("path", Value::from("/dev/sdz1"))]),
    );
    let _ = client.call_err(
        "storage.eject",
        Value::object([("path", Value::from("/dev/sdz1"))]),
    );
    assert_eq!(cached(&hub, TOPIC_STORAGE).as_bool("busy"), Some(false));
    drop(handle);
}

#[test]
fn power_models_merge_and_inhibit_policy() {
    let manager_props = props(vec![
        ("OnBattery", ov_bool(true)),
        ("LidIsClosed", ov_bool(true)),
    ]);
    let display_key = "/org/freedesktop/UPower/devices/DisplayDevice";
    let display_props = props(vec![
        ("Type", ov_u32(2)),
        ("IsPresent", ov_bool(true)),
        ("Percentage", ov_f64(87.5)),
        ("State", ov_u32(2)),
        ("TimeToEmpty", ov_i64(3600)),
        ("TimeToFull", ov_i64(0)),
        ("EnergyRate", ov_f64(12.5)),
        ("IconName", ov_str("battery-good-symbolic")),
    ]);
    let bat0 = "/org/freedesktop/UPower/devices/battery_BAT0";
    let bat1 = "/org/freedesktop/UPower/devices/battery_BAT1";
    let line = "/org/freedesktop/UPower/devices/line_power_ADP1";
    let bat0_props = props(vec![
        ("Type", ov_u32(2)),
        ("NativePath", ov_str("BAT0")),
        ("Model", ov_str("BX90")),
        ("IsPresent", ov_bool(true)),
        ("Percentage", ov_f64(87.5)),
        ("State", ov_u32(2)),
        ("TimeToEmpty", ov_i64(3600)),
        ("EnergyRate", ov_f64(12.5)),
    ]);
    let bat1_props = props(vec![
        ("Type", ov_u32(2)),
        ("NativePath", ov_str("BAT1")),
        ("Model", ov_str("Second")),
        ("Vendor", ov_str("Vendor")),
        ("IsPresent", ov_bool(true)),
        ("Percentage", ov_f64(40.0)),
        ("State", ov_u32(1)),
        ("TimeToFull", ov_i64(1800)),
    ]);
    let line_props = props(vec![("Type", ov_u32(1)), ("Online", ov_bool(true))]);
    let devices = vec![
        (bat0.to_owned(), bat0_props.clone()),
        (bat1.to_owned(), bat1_props.clone()),
        (line.to_owned(), line_props),
    ];
    let mut model = power::BatteryModel::from_parts(&manager_props, display_key, &display_props, &devices);
    assert!(model.available);
    assert_eq!(model.devices.len(), 2, "line power must not be listed as battery");
    let value = model.to_value();
    assert_eq!(value.as_bool("available"), Some(true));
    assert_eq!(value.as_bool("isPresent"), Some(true));
    assert_eq!(value.as_bool("isReady"), Some(true));
    assert_eq!(value.as_bool("onBattery"), Some(true));
    assert_eq!(value.as_bool("charging"), Some(false));
    assert_eq!(value.get("percentage"), Some(&Value::Float(87.5)));
    assert_eq!(value.as_u64("state"), Some(2));
    assert_eq!(value.as_i64("timeToEmpty"), Some(3600));
    assert_eq!(value.as_i64("timeToFull"), Some(0));
    assert_eq!(value.get("energyRate"), Some(&Value::Float(12.5)));
    assert_eq!(value.as_str("iconName"), Some("battery-good-symbolic"));
    assert_eq!(value.as_bool("lidClosed"), Some(true));
    let rows = value.as_array("rows").expect("battery rows");
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.as_bool("charging") == Some(true)));

    // 增量属性合并：只覆盖出现的字段。
    model.apply_device_props(
        display_key,
        &props(vec![
            ("State", ov_u32(1)),
            ("Percentage", ov_f64(90.0)),
        ]),
    );
    model.apply_manager_props(&props(vec![
        ("OnBattery", ov_bool(false)),
        ("LidIsClosed", ov_bool(false)),
    ]));
    let changed = model.to_value();
    assert_eq!(changed.as_bool("charging"), Some(true));
    assert_eq!(changed.get("percentage"), Some(&Value::Float(90.0)));
    assert_eq!(changed.as_bool("onBattery"), Some(false));
    assert_eq!(changed.as_bool("lidClosed"), Some(false));
    model.remove_device(bat1);
    assert_eq!(model.to_value().as_array("rows").map(<[Value]>::len), Some(1));

    // PowerProfiles 纯模型。
    let profile_entries: Vec<HashMap<String, OwnedValue>> = vec![
        props(vec![("Profile", ov_str("power-saver"))]),
        props(vec![("Profile", ov_str("balanced"))]),
        props(vec![("Profile", ov_str("performance"))]),
    ];
    let profiles_value = OwnedValue::try_from(zbus::zvariant::Value::from(profile_entries))
        .expect("profiles array");
    let profile_props = props(vec![
        ("ActiveProfile", ov_str("balanced")),
        ("Profiles", profiles_value),
        ("PerformanceDegraded", ov_str("high-operations")),
    ]);
    let mut profile = power::PowerProfileModel::from_props(&profile_props);
    assert!(profile.available);
    assert_eq!(profile.active_profile, "balanced");
    assert_eq!(profile.profiles, vec!["power-saver", "balanced", "performance"]);
    assert_eq!(profile.performance_degraded, "high-operations");
    let profile_value = profile.to_value();
    assert_eq!(profile_value.as_str("activeProfile"), Some("balanced"));
    assert_eq!(
        profile_value.as_array("profiles").map(<[Value]>::len),
        Some(3)
    );
    assert_eq!(profile_value.as_str("performanceDegraded"), Some("high-operations"));
    profile.apply_props(&props(vec![
        ("ActiveProfile", ov_str("performance")),
        ("PerformanceDegraded", ov_str("")),
    ]));
    assert_eq!(profile.active_profile, "performance");
    assert_eq!(profile.profiles.len(), 3, "missing Profiles must keep previous list");
    assert_eq!(profile.performance_degraded, "");

    // 防休眠 holders 策略。
    let mut holders = power::InhibitHolders::default();
    let idle = holders.to_value(false, false);
    assert_eq!(idle.as_bool("available"), Some(false));
    assert_eq!(idle.as_bool("inhibited"), Some(false));
    assert_eq!(idle.as_str("reason"), Some(""));
    assert_eq!(idle.as_bool("manualActive"), Some(false));
    assert_eq!(idle.as_array("holders").map(<[Value]>::len), Some(0));

    holders.enable("manual", "User requested");
    assert!(holders.manual_active());
    assert_eq!(holders.holders(), vec!["manual"]);
    assert_eq!(holders.reason(), "User requested");
    holders.enable("player", "Watching video");
    assert_eq!(holders.holders(), vec!["manual", "player"]);
    assert_eq!(holders.reason(), "Watching video");
    assert!(holders.disable("manual"));
    assert!(!holders.manual_active());
    assert_eq!(holders.reason(), "Watching video");
    assert!(!holders.disable("missing"));
    assert!(holders.disable("player"));
    assert!(holders.is_empty());
    assert_eq!(holders.reason(), "");
    let active = holders.to_value(true, false);
    assert_eq!(active.as_bool("available"), Some(true));

    // 会话动作解析。
    for (text, expected) in [
        ("poweroff", power::SessionAction::PowerOff),
        ("reboot", power::SessionAction::Reboot),
        ("suspend", power::SessionAction::Suspend),
        ("hibernate", power::SessionAction::Hibernate),
        ("lock", power::SessionAction::Lock),
    ] {
        assert_eq!(power::parse_session_action(text).expect("action"), expected);
        assert_eq!(expected.as_str(), text);
    }
    assert!(power::parse_session_action("explode").is_err());
}

#[test]
fn hardware_modules_degrade_gracefully_without_system_bus() {
    let dir = TempDir::new("degrade");
    write_file(
        &dir.path().join("etc/os-release"),
        "NAME=\"Test\"\nID=test\nPRETTY_NAME=\"Test OS\"\n",
    );
    write_file(&dir.path().join("etc/hostname"), "headless\n");
    write_file(&dir.path().join("proc/sys/kernel/osrelease"), "6.0.0\n");
    write_file(&dir.path().join("proc/uptime"), "100.00 100.00\n");

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let handle = hardware::start_with_options(hub.clone(), fake_options(dir.path()));

    // 所有 topic 在 start 返回时都必须已有初始快照。
    let brightness = cached(&hub, TOPIC_BRIGHTNESS);
    assert_eq!(brightness.as_bool("available"), Some(false));
    assert_eq!(brightness.as_u64("percent"), Some(0));
    assert_eq!(brightness.as_array("rows").map(<[Value]>::len), Some(0));
    let lockkeys = cached(&hub, TOPIC_LOCKKEYS);
    assert_eq!(lockkeys.as_bool("available"), Some(false));
    assert_eq!(lockkeys.as_bool("capsLock"), Some(false));
    let battery = cached(&hub, TOPIC_BATTERY);
    assert_eq!(battery.as_bool("available"), Some(false));
    assert_eq!(battery.as_bool("isPresent"), Some(false));
    assert_eq!(battery.as_bool("isReady"), Some(false));
    assert_eq!(battery.as_bool("onBattery"), Some(false));
    assert_eq!(battery.as_bool("charging"), Some(false));
    assert_eq!(battery.as_array("rows").map(<[Value]>::len), Some(0));
    let profile = cached(&hub, TOPIC_POWER_PROFILE);
    assert_eq!(profile.as_bool("available"), Some(false));
    assert_eq!(profile.as_str("activeProfile"), Some(""));
    assert_eq!(profile.as_array("profiles").map(<[Value]>::len), Some(0));
    let inhibit = cached(&hub, TOPIC_INHIBIT);
    assert_eq!(inhibit.as_bool("available"), Some(false));
    assert_eq!(inhibit.as_bool("inhibited"), Some(false));
    assert_eq!(inhibit.as_bool("manualActive"), Some(false));
    assert_eq!(inhibit.as_array("holders").map(<[Value]>::len), Some(0));
    let host = cached(&hub, TOPIC_HOST);
    assert_eq!(host.as_bool("available"), Some(true));
    assert_eq!(host.as_str("osId"), Some("test"));
    assert_eq!(host.as_str("hostname"), Some("headless"));
    let storage = cached(&hub, TOPIC_STORAGE);
    assert_eq!(storage.as_bool("available"), Some(false));
    assert_eq!(storage.as_u64("driveCount"), Some(0));
    assert_eq!(storage.as_u64("mountedCount"), Some(0));
    assert_eq!(storage.as_bool("busy"), Some(false));
    assert_eq!(storage.as_str("lastError"), Some(""));
    assert_eq!(storage.as_array("rows").map(<[Value]>::len), Some(0));

    // 给后台连接失败留出机会：不崩溃、不产生轮询更新、仍保持静态不可用。
    thread::sleep(Duration::from_millis(250));
    for topic in [
        TOPIC_BATTERY,
        TOPIC_POWER_PROFILE,
        TOPIC_STORAGE,
    ] {
        assert_eq!(
            cached(&hub, topic).as_bool("available"),
            Some(false),
            "{topic} must stay unavailable"
        );
    }
    assert_eq!(
        cached(&hub, TOPIC_BRIGHTNESS).as_bool("available"),
        Some(false)
    );
    assert_eq!(
        cached(&hub, TOPIC_LOCKKEYS).as_bool("available"),
        Some(false)
    );

    let mut client = TestClient::new(&hub);
    // 依赖系统总线的 RPC 全部安全返回错误，0 panic。
    let err = client.call_err(
        "hardware.set_power_profile",
        Value::object([("profile", Value::from("performance"))]),
    );
    assert!(!err.is_empty());
    let err = client.call_err(
        "hardware.set_inhibit",
        Value::object([
            ("enabled", Value::Bool(true)),
            ("reason", Value::from("Testing")),
        ]),
    );
    assert!(!err.is_empty());
    let err = client.call_err(
        "hardware.session_action",
        Value::object([("action", Value::from("suspend"))]),
    );
    assert!(!err.is_empty());
    let err = client.call_err(
        "hardware.session_action",
        Value::object([("action", Value::from("bogus"))]),
    );
    assert!(err.contains("unknown session action"), "{err}");
    // 关闭 inhibit 幂等成功（从未持有 fd）。
    let off = client.call_ok(
        "hardware.set_inhibit",
        Value::object([("enabled", Value::Bool(false))]),
    );
    assert_eq!(off.as_bool("inhibited"), Some(false));
    let err = client.call_err(
        "hardware.set_brightness",
        Value::object([("value", Value::from(0.5))]),
    );
    assert!(!err.is_empty());
    assert_eq!(
        cached(&hub, TOPIC_STORAGE).as_bool("busy"),
        Some(false)
    );

    drop(handle);
    assert_eq!(
        hub.cached_state(TOPIC_INHIBIT).map(|(_, value)| value.get("inhibited").cloned()),
        Some(Some(Value::Bool(false)))
    );
}

#[test]
fn hardware_qml_extended_fields_and_ddc_parsing() {
    assert_eq!(
        host::parse_passwd_real_name("alice:x:1000:100:Alice Doe,Office:/home/alice:/bin/bash\n", "alice"),
        "Alice Doe"
    );
    assert_eq!(host::parse_passwd_real_name("bob:x:1:1::/root:/bin/sh\n", "missing"), "");

    let detect = concat!(
        "Display 1\n  I2C bus:  /dev/i2c-7\n  DRM connector: card0-DP-1\n  Model: DELL U2720Q\n\n",
        "Display 2\n  I2C bus: /dev/i2c-4\n  DRM connector: card0-eDP-1\n  Model: Unsupported\n",
        "  This monitor does not support DDC/CI\n"
    );
    let ddc = backlight::parse_ddc_detect(detect);
    assert_eq!(ddc.len(), 1);
    assert_eq!(ddc[0].bus, "7");
    assert_eq!(ddc[0].connector, "DP-1");
    assert_eq!(ddc[0].model, "DELL U2720Q");
    assert_eq!(backlight::parse_ddc_brightness("VCP 10 C 50 100\n"), Some(0.5));
    assert_eq!(backlight::parse_ddc_brightness("VCP 10 C 100 100"), Some(1.0));
    assert_eq!(backlight::parse_ddc_brightness("garbage"), None);

    let display_props = props(vec![
        ("Type", ov_u32(2)),
        ("IsPresent", ov_bool(true)),
        ("Percentage", ov_f64(80.0)),
        ("State", ov_u32(2)),
        ("Capacity", ov_f64(92.5)),
        ("EnergyRate", ov_f64(10.0)),
    ]);
    let manager_props = props(vec![]);
    let model = power::BatteryModel::from_parts(
        &manager_props,
        "/org/freedesktop/UPower/devices/DisplayDevice",
        &display_props,
        &[],
    );
    let value = model.to_value();
    assert_eq!(value.as_str("displayKey"), Some("/org/freedesktop/UPower/devices/DisplayDevice"));
    assert!(value.get("display").is_some());
    assert_eq!(value.as_bool("isLaptopBattery"), Some(true));
    assert_eq!(value.as_bool("healthSupported"), Some(true));
    assert_eq!(value.get("healthPercentage"), Some(&Value::Float(92.5)));
    assert_eq!(value.get("changeRate"), Some(&Value::Float(10.0)));
    let row = value.as_array("rows").expect("battery rows");
    assert!(row.is_empty());
}

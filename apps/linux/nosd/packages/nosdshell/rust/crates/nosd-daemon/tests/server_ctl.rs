mod common;

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::process::Stdio;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    empty_args, expect_no_lifecycle, parse_stdout_json, recv_lifecycle, run_cli, wait_until,
    DaemonProcess, RunningServer, TempDir, TestClient,
};
use nosd_daemon::hub::{Hub, TopicEvent};
use nosd_daemon::server::{Server, ServerConfig};
use nosd_protocol::{
    read_message, ListOp, Message, Value, PROTOCOL_VERSION,
};

#[test]
fn bind_creates_private_paths_cleans_stale_and_rejects_active_socket() {
    let dir = TempDir::new("stale");
    let stale = dir.path().join("stale.sock");
    {
        let listener = UnixListener::bind(&stale).expect("bind stale listener");
        drop(listener);
    }
    assert!(stale.exists());

    let hub = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let mut server = RunningServer::start_at(stale.clone(), hub, false, 16, None);
    assert!(stale.exists());
    let mut client = TestClient::connect(server.socket_path());
    client.handshake();
    let reply = client.call_reply("core.ping", empty_args());
    assert!(reply.ok);
    server.stop().expect("stop stale server");
    assert!(wait_until(|| !stale.exists(), Duration::from_secs(2)));
    assert!(!stale.exists());

    let fresh = dir
        .path()
        .join("fresh")
        .join("nested")
        .join("daemon.sock");
    let hub2 = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    let mut server2 = RunningServer::start_at(fresh.clone(), hub2, false, 16, None);
    let nested = fresh.parent().expect("socket parent");
    let fresh_root = nested.parent().expect("fresh root");
    assert_eq!(
        fs::metadata(nested).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(fresh_root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let other_hub = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    match Server::bind(ServerConfig::new(&fresh), other_hub) {
        Ok(_) => panic!("active socket must reject duplicate bind"),
        Err(err) => {
            assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
            assert!(err.to_string().contains("already listening"), "{err}");
        }
    }
    let mut client2 = TestClient::connect(&fresh);
    client2.handshake();
    assert!(client2.call_reply("core.ping", empty_args()).ok);
    server2.stop().expect("stop fresh server");
    // Wait for the stopped server thread to finish unlinking before rebinding
    // the same path; otherwise a scheduling gap shows up as AddrInUse.
    assert!(wait_until(|| !fresh.exists(), Duration::from_secs(2)));
    assert!(!fresh.exists());

    let hub3 = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    let mut server3 = RunningServer::start_at(fresh.clone(), hub3, false, 16, None);
    server3.stop().expect("stop rebound server");
    assert!(wait_until(|| !fresh.exists(), Duration::from_secs(2)));
    assert!(!fresh.exists());

    let drop_socket = dir.path().join("drop.sock");
    let bound = Server::bind(
        ServerConfig::new(&drop_socket),
        Arc::new(Hub::new("v".to_owned(), Vec::new())),
    )
    .expect("bind drop test");
    assert!(drop_socket.exists());
    drop(bound);
    assert!(!drop_socket.exists());
}

#[test]
fn server_enforces_handshake_before_sub_and_call() {
    let hub = Arc::new(Hub::new("test-version".to_owned(), vec!["core".to_owned()]));
    let server = RunningServer::start(hub.clone(), false, 16);
    let lifecycle = hub.subscribe_lifecycle();

    let mut client = TestClient::connect(server.socket_path());
    client.sub(&["a"]);
    client.expect_closed();

    let mut client = TestClient::connect(server.socket_path());
    client.send(&Message::Call(nosd_protocol::Call {
        id: 1,
        method: "core.ping".to_owned(),
        args: empty_args(),
    }));
    client.expect_closed();

    let mut client = TestClient::connect(server.socket_path());
    client.send_hello(99);
    client.expect_closed();

    assert!(
        wait_until(
            || hub.client_count() == 0,
            Duration::from_secs(2)
        ),
        "server did not clean rejected clients"
    );
    assert!(hub.active_topics().is_empty());
    assert!(hub.cached_topics().is_empty());
    expect_no_lifecycle(&lifecycle);

    let mut client = TestClient::connect(server.socket_path());
    let welcome = client.handshake();
    assert_eq!(welcome.version, "test-version");
    assert_eq!(
        welcome.capabilities,
        Value::Array(vec![Value::Text("core".to_owned())])
    );
    let result = client.call_ok("core.ping", empty_args());
    assert_eq!(result.get("pong"), Some(&Value::Bool(true)));
    assert_eq!(result.get("proto"), Some(&Value::Unsigned(PROTOCOL_VERSION)));
    assert_eq!(
        result.get("version"),
        Some(&Value::Text("test-version".to_owned()))
    );
    assert!(matches!(result.get("pid"), Some(Value::Unsigned(_))));
    expect_no_lifecycle(&lifecycle);
}

#[test]
fn uds_lifecycle_refcount_and_disconnect_cleanup() {
    let hub = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let server = RunningServer::start(hub.clone(), false, 32);
    let lifecycle = hub.subscribe_lifecycle();

    let mut c1 = TestClient::connect(server.socket_path());
    c1.handshake();
    let mut c2 = TestClient::connect(server.socket_path());
    c2.handshake();

    c1.sub(&["shared", "exclusive"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("shared".to_owned())
    );
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("exclusive".to_owned())
    );
    c2.sub(&["shared"]);
    assert!(
        wait_until(
            || hub.subscription_count("shared") == 2,
            Duration::from_secs(2)
        ),
        "c2 subscription not registered"
    );
    expect_no_lifecycle(&lifecycle);

    c1.unsub(&["exclusive"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("exclusive".to_owned())
    );
    assert_eq!(hub.subscription_count("exclusive"), 0);

    drop(c1);
    assert!(
        wait_until(
            || hub.client_count() == 1 && hub.subscription_count("shared") == 1,
            Duration::from_secs(2)
        ),
        "disconnected client was not cleaned up"
    );
    expect_no_lifecycle(&lifecycle);

    drop(c2);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("shared".to_owned())
    );
    assert!(wait_until(
        || hub.client_count() == 0,
        Duration::from_secs(2)
    ));
}

#[test]
fn late_join_snapshot_and_reconnect_restores_state() {
    let hub = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let server = RunningServer::start(hub.clone(), false, 64);
    let lifecycle = hub.subscribe_lifecycle();

    let mut early = TestClient::connect(server.socket_path());
    early.handshake();
    early.sub(&["demo"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("demo".to_owned())
    );

    hub.publish_snapshot(
        "demo",
        1,
        Value::object([
            ("count", Value::Unsigned(0)),
            ("rows", Value::Array(Vec::new())),
        ]),
    );
    match early.read() {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "demo");
            assert_eq!(snapshot.rev, 1);
        }
        other => panic!("expected snapshot, got {other:?}"),
    }
    hub.publish_patch(
        "demo",
        2,
        Value::object([("count", Value::Unsigned(5))]),
    )
    .unwrap();
    match early.read() {
        Message::Patch(patch) => {
            assert_eq!(patch.topic, "demo");
            assert_eq!(patch.rev, 2);
        }
        other => panic!("expected patch, got {other:?}"),
    }
    hub.publish_list_delta(
        "demo",
        3,
        vec![ListOp::Upsert {
            key: "x".to_owned(),
            index: None,
            row: Value::object([
                ("key", Value::Text("x".to_owned())),
                ("value", Value::Unsigned(1)),
            ]),
        }],
    )
    .unwrap();
    match early.read() {
        Message::ListDelta(delta) => {
            assert_eq!(delta.topic, "demo");
            assert_eq!(delta.rev, 3);
            assert_eq!(delta.ops.len(), 1);
        }
        other => panic!("expected list_delta, got {other:?}"),
    }

    let mut late = TestClient::connect(server.socket_path());
    late.handshake();
    late.sub(&["demo"]);
    match late.read() {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "demo");
            assert_eq!(snapshot.rev, 3);
            assert_eq!(snapshot.state.get("count"), Some(&Value::Unsigned(5)));
            match snapshot.state.get("rows") {
                Some(Value::Array(rows)) => {
                    assert_eq!(rows.len(), 1);
                    assert_eq!(rows[0].as_str("key"), Some("x"));
                    assert_eq!(rows[0].as_u64("value"), Some(1));
                }
                other => panic!("expected rows array, got {other:?}"),
            }
        }
        other => panic!("expected late snapshot, got {other:?}"),
    }
    expect_no_lifecycle(&lifecycle);

    drop(early);
    assert!(wait_until(
        || hub.subscription_count("demo") == 1 && hub.client_count() == 1,
        Duration::from_secs(2)
    ));
    expect_no_lifecycle(&lifecycle);

    drop(late);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("demo".to_owned())
    );
    assert!(wait_until(
        || hub.client_count() == 0,
        Duration::from_secs(2)
    ));

    let mut reconnected = TestClient::connect(server.socket_path());
    reconnected.handshake();
    reconnected.sub(&["demo"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("demo".to_owned())
    );
    match reconnected.read() {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.rev, 3);
            assert_eq!(snapshot.state.get("count"), Some(&Value::Unsigned(5)));
        }
        other => panic!("expected snapshot after reconnect, got {other:?}"),
    }
    hub.publish_patch(
        "demo",
        4,
        Value::object([("count", Value::Unsigned(6))]),
    )
    .unwrap();
    match reconnected.read() {
        Message::Patch(patch) => {
            assert_eq!(patch.rev, 4);
            assert_eq!(patch.fields.get("count"), Some(&Value::Unsigned(6)));
        }
        other => panic!("expected live patch after reconnect, got {other:?}"),
    }
}

#[test]
fn debug_rpc_is_off_by_default_and_enabled_on_demand() {
    let hub_off = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let server_off = RunningServer::start(hub_off.clone(), false, 32);
    let mut client = TestClient::connect(server_off.socket_path());
    client.handshake();
    let reply = client.call_reply(
        "debug.publish_snapshot",
        Value::object([
            ("topic", Value::Text("x".to_owned())),
            ("rev", Value::Unsigned(1)),
            ("state", Value::object([("n", Value::Unsigned(1))])),
        ]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("unknown method"));
    assert!(hub_off.cached_state("x").is_none());
    assert!(client.call_reply("core.ping", empty_args()).ok);
    drop(client);
    drop(server_off);

    let hub = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let server = RunningServer::start(hub.clone(), true, 64);
    let lifecycle = hub.subscribe_lifecycle();

    let mut subscriber = TestClient::connect(server.socket_path());
    subscriber.handshake();
    subscriber.sub(&["demo"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("demo".to_owned())
    );

    let mut publisher = TestClient::connect(server.socket_path());
    publisher.handshake();

    let reply = publisher.call_reply(
        "debug.publish_snapshot",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("rev", Value::Unsigned(1)),
            (
                "state",
                Value::object([
                    ("count", Value::Unsigned(1)),
                    ("rows", Value::Array(Vec::new())),
                ]),
            ),
        ]),
    );
    assert!(reply.ok);
    assert_eq!(
        reply.result,
        Some(Value::object([("published", Value::Bool(true))]))
    );
    match subscriber.read() {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "demo");
            assert_eq!(snapshot.rev, 1);
            assert_eq!(snapshot.state.get("count"), Some(&Value::Unsigned(1)));
        }
        other => panic!("expected snapshot, got {other:?}"),
    }

    let reply = publisher.call_reply(
        "debug.publish_patch",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("rev", Value::Unsigned(2)),
            ("fields", Value::object([("count", Value::Unsigned(2))])),
        ]),
    );
    assert!(reply.ok);
    match subscriber.read() {
        Message::Patch(patch) => {
            assert_eq!(patch.rev, 2);
            assert_eq!(patch.fields.get("count"), Some(&Value::Unsigned(2)));
        }
        other => panic!("expected patch, got {other:?}"),
    }

    let ops = Value::Array(vec![
        ListOp::Reset {
            rows: vec![
                Value::object([
                    ("key", Value::Text("a".to_owned())),
                    ("v", Value::Unsigned(1)),
                ]),
                Value::object([
                    ("key", Value::Text("b".to_owned())),
                    ("v", Value::Unsigned(2)),
                ]),
            ],
        }
        .to_value(),
        ListOp::Upsert {
            key: "c".to_owned(),
            index: Some(1),
            row: Value::object([
                ("key", Value::Text("c".to_owned())),
                ("v", Value::Unsigned(3)),
            ]),
        }
        .to_value(),
        ListOp::Patch {
            key: "c".to_owned(),
            fields: Value::object([("v", Value::Unsigned(30))]),
        }
        .to_value(),
        ListOp::Move {
            key: "b".to_owned(),
            index: 0,
        }
        .to_value(),
        ListOp::Remove {
            key: "a".to_owned(),
        }
        .to_value(),
    ]);
    let reply = publisher.call_reply(
        "debug.publish_list_delta",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("rev", Value::Unsigned(3)),
            ("ops", ops.clone()),
        ]),
    );
    assert!(reply.ok);
    match subscriber.read() {
        Message::ListDelta(delta) => {
            assert_eq!(delta.rev, 3);
            assert_eq!(delta.ops.len(), 5);
        }
        other => panic!("expected list_delta, got {other:?}"),
    }
    let (cached_rev, cached_state) = hub.cached_state("demo").expect("cached demo");
    assert_eq!(cached_rev, 3);
    assert_eq!(cached_state.get("count"), Some(&Value::Unsigned(2)));
    let rows = match cached_state.get("rows") {
        Some(Value::Array(rows)) => rows,
        other => panic!("expected rows, got {other:?}"),
    };
    let keys: Vec<&str> = rows
        .iter()
        .map(|row| row.as_str("key").expect("row key"))
        .collect();
    assert_eq!(keys, vec!["b", "c"]);
    assert_eq!(rows[1].as_u64("v"), Some(30));

    let reply = publisher.call_reply(
        "debug.publish_event",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("name", Value::Text("tick".to_owned())),
            (
                "payload",
                Value::object([("seq", Value::Unsigned(4))]),
            ),
        ]),
    );
    assert!(reply.ok);
    match subscriber.read() {
        Message::Event(event) => {
            assert_eq!(event.topic, "demo");
            assert_eq!(event.name, "tick");
            assert_eq!(event.payload.get("seq"), Some(&Value::Unsigned(4)));
        }
        other => panic!("expected event, got {other:?}"),
    }
    assert_eq!(hub.cached_state("demo").expect("cached").0, 3);

    let reply = publisher.call_reply(
        "debug.publish_snapshot",
        Value::object([("topic", Value::Text("demo".to_owned()))]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("missing argument: rev"));

    let reply = publisher.call_reply(
        "debug.publish_list_delta",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("rev", Value::Unsigned(5)),
            (
                "ops",
                Value::Array(vec![Value::object([(
                    "op",
                    Value::Text("bogus".to_owned()),
                )])]),
            ),
        ]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("ops[0]"));

    let reply = publisher.call_reply(
        "debug.publish_patch",
        Value::object([
            ("topic", Value::Text("demo".to_owned())),
            ("rev", Value::Unsigned(5)),
            ("fields", Value::Unsigned(9)),
        ]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("fields must be a map"));
    assert!(publisher.call_reply("core.ping", empty_args()).ok);

    let mut late = TestClient::connect(server.socket_path());
    late.handshake();
    late.sub(&["demo"]);
    match late.read() {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.rev, 3);
            assert_eq!(snapshot.state.get("count"), Some(&Value::Unsigned(2)));
        }
        other => panic!("expected late joined snapshot, got {other:?}"),
    }
}

#[test]
fn slow_uds_consumer_is_disconnected_without_blocking_fast_client() {
    let hub = Arc::new(Hub::new("v".to_owned(), vec!["core".to_owned()]));
    let server = RunningServer::start(hub.clone(), false, 2);
    let lifecycle = hub.subscribe_lifecycle();

    let mut fast = TestClient::connect(server.socket_path());
    fast.handshake();
    fast.sub(&["flood", "fast_only"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("flood".to_owned())
    );
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("fast_only".to_owned())
    );

    let mut slow = TestClient::connect(server.socket_path());
    slow.handshake();
    slow.sub(&["flood", "slow_only"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("slow_only".to_owned())
    );
    assert!(
        wait_until(
            || hub.subscription_count("flood") == 2
                && hub.subscription_count("slow_only") == 1,
            Duration::from_secs(2)
        ),
        "slow subscription not registered"
    );

    let frames: u64 = 24;
    let fast_stream = fast.stream.try_clone().expect("clone fast stream");
    fast_stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let fast_reader = thread::spawn(move || {
        let mut stream = fast_stream;
        let mut revs = Vec::new();
        for _ in 0..frames {
            match read_message(&mut stream).expect("fast read") {
                Message::Patch(patch) => {
                    assert_eq!(patch.topic, "flood");
                    assert!(patch.fields.get("blob").is_some());
                    revs.push(patch.rev);
                }
                other => panic!("unexpected fast message: {other:?}"),
            }
        }
        revs
    });

    let blob = "x".repeat(128 * 1024);
    let started = Instant::now();
    for rev in 1..=frames {
        hub.publish_patch(
            "flood",
            rev,
            Value::object([
                ("seq", Value::Unsigned(rev)),
                ("blob", Value::Text(blob.clone())),
            ]),
        )
        .expect("publish patch");
        thread::sleep(Duration::from_millis(4));
    }
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "publishing blocked for {:?}",
        started.elapsed()
    );

    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("slow_only".to_owned())
    );
    expect_no_lifecycle(&lifecycle);
    assert_eq!(hub.subscription_count("slow_only"), 0);
    assert!(hub.subscription_count("flood") >= 1);
    assert!(
        wait_until(|| hub.client_count() == 1, Duration::from_secs(2)),
        "slow client not removed from hub"
    );

    let revs = fast_reader.join().expect("fast reader thread");
    assert_eq!(revs, (1..=frames).collect::<Vec<_>>());
    drop(slow);
    drop(fast);
}

#[test]
fn ctl_cli_handles_ping_status_topics_call_sub_and_trace() {
    let hub = Arc::new(Hub::new("test-version".to_owned(), vec!["core".to_owned()]));
    let mut server = RunningServer::start(hub.clone(), true, 64);
    let socket = server
        .socket_path()
        .to_str()
        .expect("utf8 socket path")
        .to_owned();

    let output = run_cli(&["--version"], &[]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("nosd-daemon {}", env!("CARGO_PKG_VERSION"))
    );
    let output = run_cli(&["--help"], &[]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("nosd-daemon daemon"));

    let result = parse_stdout_json(&run_cli(&["ctl", "--socket", &socket, "ping"], &[]));
    assert_eq!(result.get("pong"), Some(&Value::Bool(true)));
    assert_eq!(result.get("proto"), Some(&Value::Unsigned(PROTOCOL_VERSION)));
    assert_eq!(
        result.get("version"),
        Some(&Value::Text("test-version".to_owned()))
    );
    assert!(matches!(result.get("pid"), Some(Value::Unsigned(_))));

    let result = parse_stdout_json(&run_cli(&["ctl", "--socket", &socket, "status"], &[]));
    assert_eq!(result.get("proto"), Some(&Value::Unsigned(PROTOCOL_VERSION)));
    assert_eq!(
        result.get("version"),
        Some(&Value::Text("test-version".to_owned()))
    );
    assert!(matches!(result.get("pid"), Some(Value::Unsigned(_))));
    assert!(matches!(
        result.get("client_count"),
        Some(Value::Unsigned(count)) if *count >= 1
    ));
    assert_eq!(
        result.get("active_topics"),
        Some(&Value::Array(Vec::new()))
    );
    assert_eq!(
        result.get("cached_topics"),
        Some(&Value::Array(Vec::new()))
    );

    let result = parse_stdout_json(&run_cli(&["ctl", "--socket", &socket, "topics"], &[]));
    assert_eq!(result.get("active"), Some(&Value::Array(Vec::new())));
    assert_eq!(result.get("cached"), Some(&Value::Array(Vec::new())));

    let args = r#"{"topic":"bench","rev":1,"state":{"count":7,"rows":[]}}"#;
    let result = parse_stdout_json(&run_cli(
        &[
            "ctl",
            "--socket",
            &socket,
            "call",
            "debug.publish_snapshot",
            args,
        ],
        &[],
    ));
    assert_eq!(result.get("published"), Some(&Value::Bool(true)));

    let result = parse_stdout_json(&run_cli(&["ctl", "--socket", &socket, "topics"], &[]));
    assert_eq!(
        result.get("cached"),
        Some(&Value::Array(vec![Value::Text("bench".to_owned())]))
    );

    let output = run_cli(
        &["ctl", "--socket", &socket, "sub", "bench", "--count", "1"],
        &[],
    );
    assert!(
        output.status.success(),
        "sub failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "stdout was: {stdout}");
    let message = nosd_daemon::json::parse(lines[0]).expect("parse sub json line");
    assert_eq!(
        message.get("type"),
        Some(&Value::Text("snapshot".to_owned()))
    );
    assert_eq!(
        message.get("topic"),
        Some(&Value::Text("bench".to_owned()))
    );
    assert_eq!(message.get("rev"), Some(&Value::Unsigned(1)));
    assert_eq!(
        message.get("state").and_then(|state| state.get("count")),
        Some(&Value::Unsigned(7))
    );

    let output = run_cli(&["ctl", "--socket", &socket, "--trace", "ping"], &[]);
    parse_stdout_json(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.lines().any(|line| line.contains("\"type\":\"welcome\"")),
        "trace missing welcome: {stderr}"
    );
    assert!(
        stderr.lines().any(|line| line.contains("\"type\":\"reply\"")),
        "trace missing reply: {stderr}"
    );

    let output = run_cli(&["ctl", "--socket", &socket, "call", "core.missing"], &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown method"));

    let output = run_cli(&["ctl", "ping"], &[("NOSD_DAEMON_SOCKET", &socket)]);
    let result = parse_stdout_json(&output);
    assert_eq!(result.get("pong"), Some(&Value::Bool(true)));

    let link_dir = TempDir::new("nosdctl-link");
    let link = link_dir.path().join("nosdctl");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_nosd-daemon"), &link).expect("symlink");
    let output = std::process::Command::new(&link)
        .args(["--socket", &socket, "ping"])
        .env_remove("NOSD_DAEMON_SOCKET")
        .env_remove("NOSD_DAEMON_DEBUG_RPC")
        .output()
        .expect("run nosdctl symlink");
    let result = parse_stdout_json(&output);
    assert_eq!(result.get("pong"), Some(&Value::Bool(true)));

    server.stop().expect("stop server");
    assert!(!server.socket_path().exists());
}

#[test]
fn daemon_binary_respects_debug_flag_and_env_and_serves_live_sub() {
    let dir = TempDir::new("daemon-bin");

    let default_socket = dir.path().join("default.sock");
    let _default_daemon = DaemonProcess::spawn(&default_socket, &[], &[]);
    let default_socket_str = default_socket.to_str().expect("utf8 socket");
    let output = run_cli(
        &[
            "ctl",
            "--socket",
            default_socket_str,
            "call",
            "debug.publish_event",
            r#"{"topic":"t","name":"n","payload":null}"#,
        ],
        &[],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown method"));
    let result = parse_stdout_json(&run_cli(
        &["ctl", "--socket", default_socket_str, "ping"],
        &[],
    ));
    assert_eq!(result.get("pong"), Some(&Value::Bool(true)));

    let flag_socket = dir.path().join("flag.sock");
    let _flag_daemon = DaemonProcess::spawn(&flag_socket, &["--debug-rpc"], &[]);
    let flag_socket_str = flag_socket.to_str().expect("utf8 socket");
    let result = parse_stdout_json(&run_cli(
        &[
            "ctl",
            "--socket",
            flag_socket_str,
            "call",
            "debug.publish_snapshot",
            r#"{"topic":"bin","rev":4,"state":{"ready":true}}"#,
        ],
        &[],
    ));
    assert_eq!(result.get("published"), Some(&Value::Bool(true)));
    // network.* 初始快照由后台探测任务发布，轮询等待它落进 Hub 缓存。
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut cached_ok = false;
    let mut last_cached = Value::Null;
    while Instant::now() < deadline {
        let result = parse_stdout_json(&run_cli(
            &["ctl", "--socket", flag_socket_str, "topics"],
            &[],
        ));
        if let Some(cached) = result.get("cached") {
            last_cached = cached.clone();
            if let Value::Array(items) = cached {
                let names: Vec<&str> = items
                    .iter()
                    .filter_map(|item| match item {
                        Value::Text(name) => Some(name.as_str()),
                        _ => None,
                    })
                    .collect();
                if names
                    == [
                        "audio.spectrum",
                        "bin",
                        "bluetooth.devices",
                        "bluetooth.state",
                        "clipboard.items",
                        "clipboard.state",
                        "compositor.state",
                        "compositor.windows",
                        "compositor.workspaces",
                        "config.state",
                        "hardware.battery",
                        "hardware.brightness",
                        "hardware.host",
                        "hardware.inhibit",
                        "hardware.lockkeys",
                        "hardware.power_profile",
                        "hardware.storage",
                        "i18n.state",
                        "network.state",
                        "network.vpn",
                        "network.wifi",
                        "notifications.history",
                        "notifications.state",
                        "search.apps",
                    ]
                {
                    cached_ok = true;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(cached_ok, "unexpected cached topics: {last_cached:?}");

    let env_socket = dir.path().join("env.sock");
    let _env_daemon = DaemonProcess::spawn(
        &env_socket,
        &[],
        &[("NOSD_DAEMON_DEBUG_RPC", "1")],
    );
    let env_socket_str = env_socket.to_str().expect("utf8 socket");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_nosd-daemon"))
        .args([
            "ctl",
            "--socket",
            env_socket_str,
            "sub",
            "live",
            "--count",
            "1",
        ])
        .env_remove("NOSD_DAEMON_SOCKET")
        .env_remove("NOSD_DAEMON_DEBUG_RPC")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ctl sub");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut subscribed = false;
    while Instant::now() < deadline {
        let output = run_cli(&["ctl", "--socket", env_socket_str, "topics"], &[]);
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Ok(value) = nosd_daemon::json::parse(stdout.trim()) {
                if let Some(Value::Array(active)) = value.get("active") {
                    if active
                        .iter()
                        .any(|item| item == &Value::Text("live".to_owned()))
                    {
                        subscribed = true;
                        break;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    if !subscribed {
        let _ = child.kill();
        let _ = child.wait();
        panic!("ctl sub did not become active in time");
    }
    let result = parse_stdout_json(&run_cli(
        &[
            "ctl",
            "--socket",
            env_socket_str,
            "call",
            "debug.publish_event",
            r#"{"topic":"live","name":"tick","payload":{"seq":1}}"#,
        ],
        &[],
    ));
    assert_eq!(result.get("published"), Some(&Value::Bool(true)));
    let output = child.wait_with_output().expect("wait ctl sub");
    assert!(
        output.status.success(),
        "ctl sub failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "stdout was: {stdout}");
    let event = nosd_daemon::json::parse(lines[0]).expect("parse event json");
    assert_eq!(event.get("type"), Some(&Value::Text("event".to_owned())));
    assert_eq!(event.get("topic"), Some(&Value::Text("live".to_owned())));
    assert_eq!(event.get("name"), Some(&Value::Text("tick".to_owned())));
    assert_eq!(
        event.get("payload").and_then(|payload| payload.get("seq")),
        Some(&Value::Unsigned(1))
    );
}

#[test]
fn shutdown_closes_active_clients_and_cleans_socket() {
    let hub = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    let mut server = RunningServer::start(hub.clone(), false, 16);
    let lifecycle = hub.subscribe_lifecycle();
    let mut client = TestClient::connect(server.socket_path());
    client.handshake();
    client.sub(&["t"]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("t".to_owned())
    );
    server.stop().expect("stop server");
    assert!(!server.socket_path().exists());
    client.expect_closed();
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("t".to_owned())
    );
    assert_eq!(hub.client_count(), 0);
}

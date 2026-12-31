mod common;

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use common::{
    empty_args, expect_no_lifecycle, recv_lifecycle, recv_sink_message, welcomed_direct_client,
};
use nosd_daemon::hub::{Hub, SubscriptionChange, TopicEvent};
use nosd_protocol::{
    Call, Event, ListOp, Message, ProtocolError, Reply, Topics, Value, PROTOCOL_VERSION,
};

fn row(key: &str, extra: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut entries = vec![("key".to_owned(), Value::from(key))];
    entries.extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
    Value::object(entries)
}

fn rows_summary(state: &Value) -> Vec<(String, Option<i64>, Option<String>)> {
    let rows = match state.get("rows") {
        Some(Value::Array(items)) => items,
        other => panic!("rows must be array, got {other:?}"),
    };
    rows.iter()
        .map(|row| {
            let key = row
                .as_str("key")
                .unwrap_or_else(|| panic!("row missing key: {row:?}"))
                .to_owned();
            let value = row.as_i64("v");
            let label = row.as_str("state").map(ToOwned::to_owned);
            (key, value, label)
        })
        .collect()
}

#[test]
fn hub_handshake_enforces_welcome_and_protocol_version() {
    let hub = Hub::new("test-ver".to_owned(), vec!["core".to_owned()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let id = hub.add_client(tx);

    let err = hub
        .handle(
            id,
            Message::Sub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidMessage(_)));
    let err = hub
        .handle(
            id,
            Message::Call(Call {
                id: 1,
                method: "core.ping".to_owned(),
                args: empty_args(),
            }),
        )
        .unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidMessage(_)));
    assert!(rx.try_recv().is_err());

    let (tx2, rx2) = std::sync::mpsc::sync_channel(16);
    let id2 = hub.add_client(tx2);
    let err = hub
        .handle(id2, common::TestClient::hello(99))
        .unwrap_err();
    assert!(matches!(err, ProtocolError::UnsupportedVersion(99)));
    assert!(rx2.try_recv().is_err());

    let change = hub
        .handle(id, common::TestClient::hello(PROTOCOL_VERSION))
        .expect("hello");
    assert_eq!(change, SubscriptionChange::default());
    match recv_sink_message(&rx) {
        Message::Welcome(welcome) => {
            assert_eq!(welcome.proto, PROTOCOL_VERSION);
            assert_eq!(welcome.version, "test-ver");
            assert_eq!(
                welcome.capabilities,
                Value::Array(vec![Value::Text("core".to_owned())])
            );
        }
        other => panic!("expected welcome, got {other:?}"),
    }

    let change = hub
        .handle(
            id,
            Message::Call(Call {
                id: 7,
                method: "core.ping".to_owned(),
                args: empty_args(),
            }),
        )
        .unwrap();
    assert_eq!(change, SubscriptionChange::default());
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert_eq!(reply.id, 7);
            assert!(reply.ok);
            let result = reply.result.expect("ping result");
            assert_eq!(result.get("pong"), Some(&Value::Bool(true)));
            assert_eq!(result.get("proto"), Some(&Value::Unsigned(PROTOCOL_VERSION)));
            assert_eq!(
                result.get("version"),
                Some(&Value::Text("test-ver".to_owned()))
            );
            assert!(matches!(result.get("pid"), Some(Value::Unsigned(_))));
        }
        other => panic!("expected reply, got {other:?}"),
    }

    let err = hub
        .handle(
            id,
            Message::Event(Event {
                topic: "t".to_owned(),
                name: "n".to_owned(),
                payload: Value::Null,
            }),
        )
        .unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidMessage(_)));
}

#[test]
fn subscription_refcount_and_idempotency_emit_lifecycle_events() {
    let hub = Hub::new("v".to_owned(), Vec::new());
    let lifecycle = hub.subscribe_lifecycle();
    let (c1, rx1) = welcomed_direct_client(&hub, 64);
    let (c2, rx2) = welcomed_direct_client(&hub, 64);

    hub.publish_snapshot(
        "b",
        5,
        Value::object([("x", Value::Unsigned(1))]),
    );

    let change = hub
        .handle(
            c1,
            Message::Sub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert_eq!(
        change,
        SubscriptionChange {
            activated: vec!["a".to_owned()],
            deactivated: Vec::new(),
        }
    );
    assert_eq!(recv_lifecycle(&lifecycle), TopicEvent::Activated("a".to_owned()));

    let change = hub
        .handle(
            c1,
            Message::Sub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.activated.is_empty() && change.deactivated.is_empty());
    expect_no_lifecycle(&lifecycle);
    assert_eq!(hub.subscription_count("a"), 1);

    let change = hub
        .handle(
            c2,
            Message::Sub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.activated.is_empty());
    expect_no_lifecycle(&lifecycle);
    assert_eq!(hub.subscription_count("a"), 2);

    let change = hub
        .handle(
            c2,
            Message::Unsub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.deactivated.is_empty());
    expect_no_lifecycle(&lifecycle);
    assert_eq!(hub.subscription_count("a"), 1);

    let change = hub
        .handle(
            c1,
            Message::Unsub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert_eq!(change.deactivated, vec!["a".to_owned()]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("a".to_owned())
    );
    assert_eq!(hub.subscription_count("a"), 0);
    assert!(hub.active_topics().is_empty());

    let change = hub
        .handle(
            c1,
            Message::Unsub(Topics {
                topics: vec!["a".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.deactivated.is_empty());
    expect_no_lifecycle(&lifecycle);

    let change = hub
        .handle(
            c1,
            Message::Sub(Topics {
                topics: vec!["b".to_owned()],
            }),
        )
        .unwrap();
    assert_eq!(change.activated, vec!["b".to_owned()]);
    assert_eq!(recv_lifecycle(&lifecycle), TopicEvent::Activated("b".to_owned()));
    match recv_sink_message(&rx1) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "b");
            assert_eq!(snapshot.rev, 5);
            assert_eq!(snapshot.state.get("x"), Some(&Value::Unsigned(1)));
        }
        other => panic!("expected snapshot, got {other:?}"),
    }

    let change = hub
        .handle(
            c1,
            Message::Sub(Topics {
                topics: vec!["b".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.activated.is_empty());
    expect_no_lifecycle(&lifecycle);
    match recv_sink_message(&rx1) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "b");
            assert_eq!(snapshot.rev, 5);
        }
        other => panic!("expected duplicate-sub snapshot, got {other:?}"),
    }

    let change = hub
        .handle(
            c2,
            Message::Sub(Topics {
                topics: vec!["b".to_owned()],
            }),
        )
        .unwrap();
    assert!(change.activated.is_empty());
    expect_no_lifecycle(&lifecycle);
    match recv_sink_message(&rx2) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "b");
            assert_eq!(snapshot.rev, 5);
        }
        other => panic!("expected snapshot for c2, got {other:?}"),
    }
}

#[test]
fn late_joiner_receives_merged_snapshot_after_patch_and_list_deltas() {
    let hub = Hub::new("v".to_owned(), Vec::new());
    hub.publish_snapshot(
        "system",
        1,
        Value::object([
            ("cpu", Value::Unsigned(0)),
            ("rows", Value::Array(Vec::new())),
        ]),
    );
    hub.publish_patch(
        "system",
        2,
        Value::object([
            ("cpu", Value::Unsigned(42)),
            ("host", Value::Text("n1".to_owned())),
        ]),
    )
    .unwrap();
    hub.publish_list_delta(
        "system",
        3,
        vec![ListOp::Reset {
            rows: vec![
                row(
                    "a",
                    [
                        ("v", Value::Unsigned(1)),
                        ("state", Value::Text("ok".to_owned())),
                    ],
                ),
                row("b", [("v", Value::Unsigned(2))]),
                row("c", [("v", Value::Unsigned(3))]),
            ],
        }],
    )
    .unwrap();
    hub.publish_list_delta(
        "system",
        4,
        vec![ListOp::Upsert {
            key: "d".to_owned(),
            index: Some(1),
            row: row("d", [("v", Value::Unsigned(4))]),
        }],
    )
    .unwrap();
    hub.publish_list_delta(
        "system",
        5,
        vec![ListOp::Patch {
            key: "a".to_owned(),
            fields: Value::object([
                ("v", Value::Unsigned(10)),
                ("state", Value::Text("hot".to_owned())),
            ]),
        }],
    )
    .unwrap();
    // 后移 d 到末尾：[a, b, c, d]
    hub.publish_list_delta(
        "system",
        6,
        vec![ListOp::Move {
            key: "d".to_owned(),
            index: 3,
        }],
    )
    .unwrap();
    // 前移 d 到下标 1：[a, d, b, c]
    hub.publish_list_delta(
        "system",
        7,
        vec![ListOp::Move {
            key: "d".to_owned(),
            index: 1,
        }],
    )
    .unwrap();
    // 更新 b 并移动到 0：[b, a, d, c]
    hub.publish_list_delta(
        "system",
        8,
        vec![ListOp::Upsert {
            key: "b".to_owned(),
            index: Some(0),
            row: row("b", [("v", Value::Unsigned(20))]),
        }],
    )
    .unwrap();
    // 删除 c：[b, a, d]
    hub.publish_list_delta(
        "system",
        9,
        vec![ListOp::Remove {
            key: "c".to_owned(),
        }],
    )
    .unwrap();

    let (client, rx) = welcomed_direct_client(&hub, 16);
    let change = hub
        .handle(
            client,
            Message::Sub(Topics {
                topics: vec!["system".to_owned()],
            }),
        )
        .unwrap();
    assert_eq!(change.activated, vec!["system".to_owned()]);
    let state = match recv_sink_message(&rx) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, "system");
            assert_eq!(snapshot.rev, 9);
            assert_eq!(snapshot.state.get("cpu"), Some(&Value::Unsigned(42)));
            assert_eq!(
                snapshot.state.get("host"),
                Some(&Value::Text("n1".to_owned()))
            );
            assert_eq!(
                rows_summary(&snapshot.state),
                vec![
                    ("b".to_owned(), Some(20), None),
                    ("a".to_owned(), Some(10), Some("hot".to_owned())),
                    ("d".to_owned(), Some(4), None),
                ]
            );
            snapshot.state
        }
        other => panic!("expected snapshot, got {other:?}"),
    };
    let (cached_rev, cached_state) = hub.cached_state("system").expect("cached state");
    assert_eq!(cached_rev, 9);
    assert_eq!(cached_state, state);
}

#[test]
fn remove_client_cleans_subscriptions_and_emits_deactivated() {
    let hub = Hub::new("v".to_owned(), Vec::new());
    let lifecycle = hub.subscribe_lifecycle();
    let (c1, rx1) = welcomed_direct_client(&hub, 16);
    let (c2, rx2) = welcomed_direct_client(&hub, 16);

    hub.handle(
        c1,
        Message::Sub(Topics {
            topics: vec!["net".to_owned(), "disk".to_owned()],
        }),
    )
    .unwrap();
    assert_eq!(recv_lifecycle(&lifecycle), TopicEvent::Activated("net".to_owned()));
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("disk".to_owned())
    );
    hub.handle(
        c2,
        Message::Sub(Topics {
            topics: vec!["net".to_owned()],
        }),
    )
    .unwrap();
    expect_no_lifecycle(&lifecycle);

    let change = hub.remove_client(c1);
    assert!(change.activated.is_empty());
    assert_eq!(change.deactivated, vec!["disk".to_owned()]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("disk".to_owned())
    );
    assert_eq!(hub.subscription_count("disk"), 0);
    assert_eq!(hub.subscription_count("net"), 1);

    let change = hub.remove_client(c1);
    assert!(change.activated.is_empty());
    assert!(change.deactivated.is_empty());
    expect_no_lifecycle(&lifecycle);

    let change = hub.remove_client(c2);
    assert_eq!(change.deactivated, vec!["net".to_owned()]);
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("net".to_owned())
    );
    assert_eq!(hub.client_count(), 0);
    // 已移除客户端的旧队列不会再接到后续消息。
    assert!(rx1.try_recv().is_err());
    assert!(rx2.try_recv().is_err());
}

#[test]
fn slow_consumer_removal_emits_deactivated_and_keeps_fast_client_flowing() {
    let hub = Hub::new("v".to_owned(), Vec::new());
    let lifecycle = hub.subscribe_lifecycle();
    let (fast, fast_rx) = welcomed_direct_client(&hub, 64);
    let (slow, _slow_rx) = welcomed_direct_client(&hub, 2);

    hub.handle(
        fast,
        Message::Sub(Topics {
            topics: vec!["shared".to_owned(), "fast_only".to_owned()],
        }),
    )
    .unwrap();
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("shared".to_owned())
    );
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("fast_only".to_owned())
    );
    hub.handle(
        slow,
        Message::Sub(Topics {
            topics: vec!["shared".to_owned(), "slow_only".to_owned()],
        }),
    )
    .unwrap();
    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Activated("slow_only".to_owned())
    );

    for rev in 1..=5 {
        hub.publish_patch(
            "shared",
            rev,
            Value::object([("rev", Value::Unsigned(rev))]),
        )
        .unwrap();
    }

    assert_eq!(
        recv_lifecycle(&lifecycle),
        TopicEvent::Deactivated("slow_only".to_owned())
    );
    expect_no_lifecycle(&lifecycle);
    assert_eq!(hub.subscription_count("slow_only"), 0);
    assert_eq!(hub.subscription_count("shared"), 1);
    assert_eq!(hub.client_count(), 1);

    for rev in 1..=5 {
        match recv_sink_message(&fast_rx) {
            Message::Patch(patch) => {
                assert_eq!(patch.topic, "shared");
                assert_eq!(patch.rev, rev);
                assert_eq!(patch.fields.get("rev"), Some(&Value::Unsigned(rev)));
            }
            other => panic!("expected patch rev {rev}, got {other:?}"),
        }
    }
    hub.publish_patch("shared", 6, Value::object([("rev", Value::Unsigned(6))]))
        .unwrap();
    match recv_sink_message(&fast_rx) {
        Message::Patch(patch) => assert_eq!(patch.rev, 6),
        other => panic!("expected patch rev 6, got {other:?}"),
    }
    let change = hub.remove_client(slow);
    assert!(change.activated.is_empty());
    assert!(change.deactivated.is_empty());
    expect_no_lifecycle(&lifecycle);
}

#[test]
fn concurrent_publishes_keep_client_stream_and_cache_last_frame_consistent() {
    let hub = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    let (client, rx) = welcomed_direct_client(&hub, 1024);
    hub.handle(
        client,
        Message::Sub(Topics {
            topics: vec!["hot".to_owned()],
        }),
    )
    .unwrap();

    let producers = 4usize;
    let per_producer = 50usize;
    let total = producers * per_producer;
    let barrier = Arc::new(Barrier::new(producers));
    let next_rev = Arc::new(AtomicU64::new(1));
    let mut handles = Vec::new();
    for _ in 0..producers {
        let hub = hub.clone();
        let barrier = barrier.clone();
        let next_rev = next_rev.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            for _ in 0..per_producer {
                let rev = next_rev.fetch_add(1, Ordering::SeqCst);
                hub.publish_patch(
                    "hot",
                    rev,
                    Value::object([
                        ("seq", Value::Unsigned(rev)),
                        ("blob", Value::Text("x".repeat(64))),
                    ]),
                )
                .unwrap();
            }
        }));
    }
    for handle in handles {
        handle.join().expect("producer thread");
    }

    let mut seen = HashSet::new();
    let mut last_rev = 0;
    for index in 0..total {
        match recv_sink_message(&rx) {
            Message::Patch(patch) => {
                assert_eq!(patch.topic, "hot");
                assert!(
                    seen.insert(patch.rev),
                    "duplicate rev {} at frame {index}",
                    patch.rev
                );
                assert_eq!(patch.fields.get("seq"), Some(&Value::Unsigned(patch.rev)));
                last_rev = patch.rev;
            }
            other => panic!("expected patch at frame {index}, got {other:?}"),
        }
    }
    assert_eq!(seen.len(), total);
    let (cached_rev, cached_state) = hub.cached_state("hot").expect("cached state");
    assert_eq!(cached_rev, last_rev);
    assert_eq!(
        cached_state.get("seq"),
        Some(&Value::Unsigned(last_rev))
    );
}

#[test]
fn rpc_router_supports_exact_prefix_and_unknown_methods() {
    let hub = Hub::new("v".to_owned(), Vec::new());
    hub.register_rpc("custom.echo", |call, _ctx| Reply {
        id: call.id,
        ok: true,
        result: Some(call.args.clone()),
        error: None,
    });
    hub.register_rpc_prefix("custom.", |call, _ctx| Reply {
        id: call.id,
        ok: true,
        result: Some(Value::Text(format!("prefix:{}", call.method))),
        error: None,
    });
    hub.register_rpc_prefix("custom.pre.", |call, _ctx| Reply {
        id: call.id,
        ok: true,
        result: Some(Value::Text(format!("longest:{}", call.method))),
        error: None,
    });
    let (client, rx) = welcomed_direct_client(&hub, 32);

    let request = |id: u64, method: &str, args: Value| {
        Message::Call(Call {
            id,
            method: method.to_owned(),
            args,
        })
    };
    hub.handle(client, request(1, "custom.echo", Value::from("hi")))
        .unwrap();
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(reply.ok);
            assert_eq!(reply.result, Some(Value::Text("hi".to_owned())));
        }
        other => panic!("expected reply, got {other:?}"),
    }

    hub.handle(client, request(2, "custom.other", empty_args()))
        .unwrap();
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(reply.ok);
            assert_eq!(
                reply.result,
                Some(Value::Text("prefix:custom.other".to_owned()))
            );
        }
        other => panic!("expected reply, got {other:?}"),
    }

    hub.handle(client, request(3, "custom.pre.foo", empty_args()))
        .unwrap();
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(reply.ok);
            assert_eq!(
                reply.result,
                Some(Value::Text("longest:custom.pre.foo".to_owned()))
            );
        }
        other => panic!("expected reply, got {other:?}"),
    }

    hub.handle(client, request(4, "nope", empty_args()))
        .unwrap();
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(!reply.ok);
            assert!(reply
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("unknown method"));
        }
        other => panic!("expected error reply, got {other:?}"),
    }
}

#[test]
fn guarded_lifecycle_unregister_wakes_blocked_receiver_and_keeps_others() {
    let hub = Arc::new(Hub::new("v".to_owned(), Vec::new()));
    let other = hub.subscribe_lifecycle();
    let (guarded_rx, guard) = hub.subscribe_lifecycle_guarded();

    // 监听线程阻塞在 recv 上：无事件不醒，只能被注销唤醒。
    let waiter = std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = guarded_rx.recv();
        (result, started.elapsed())
    });
    std::thread::sleep(Duration::from_millis(50));
    guard.unregister();
    let (result, elapsed) = waiter.join().expect("waiter thread");
    assert!(result.is_err(), "unregistered receiver must disconnect");
    assert!(
        elapsed < Duration::from_secs(2),
        "unregister must wake blocked recv, waited {elapsed:?}"
    );

    // 注销只移除自己那条登记，其它订阅者照常收到生命周期事件。
    let (c1, _rx1) = welcomed_direct_client(&hub, 64);
    hub.handle(
        c1,
        Message::Sub(Topics {
            topics: vec!["t".to_owned()],
        }),
    )
    .expect("sub");
    hub.remove_client(c1);
    recv_lifecycle(&other);
}

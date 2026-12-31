mod common;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use common::{empty_args, wait_until, RunningServer, TempDir, TestClient};
use nosd_daemon::compositor::model::{
    diff_rows, RowId, RowModel, WindowRow, WorkspaceRow, TOPIC_STATE, TOPIC_WINDOWS,
    TOPIC_WORKSPACES,
};
use nosd_daemon::compositor::niri::NiriMachine;
use nosd_daemon::compositor::sway::{
    self, SwayMachine, IPC_EVENT_INPUT, IPC_EVENT_OUTPUT, IPC_EVENT_WINDOW, IPC_EVENT_WORKSPACE,
    IPC_GET_INPUTS, IPC_GET_OUTPUTS, IPC_GET_TREE, IPC_GET_WORKSPACES, IPC_RUN_COMMAND,
    IPC_SUBSCRIBE, MAX_IPC_PAYLOAD,
};
use nosd_daemon::compositor::{
    self, BackendKind, CompositorPaths, OutputInfo,
};
use nosd_daemon::hub::Hub;
use nosd_daemon::json;
use nosd_protocol::{ListOp, Message, Value};

fn json(text: &str) -> Value {
    json::parse(text).unwrap_or_else(|err| panic!("invalid json '{text}': {err}"))
}

fn canonical(value: &Value) -> Value {
    match value {
        Value::Map(entries) => {
            let mut pairs: Vec<(String, Value)> = entries
                .iter()
                .map(|(key, item)| {
                    let key = match key {
                        Value::Text(text) => text.clone(),
                        other => json::to_string(other),
                    };
                    (key, canonical(item))
                })
                .collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Map(
                pairs
                    .into_iter()
                    .map(|(key, item)| (Value::Text(key), item))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

fn rows_state(rows: Vec<Value>) -> Value {
    Value::Map(vec![(Value::Text("rows".to_owned()), Value::Array(rows))])
}

fn row_values<T: RowModel>(rows: &[T]) -> Vec<Value> {
    rows.iter().map(RowModel::to_row_value).collect()
}

fn cached_value(hub: &Hub, topic: &str) -> Value {
    hub.cached_state(topic)
        .map(|(_, state)| state)
        .unwrap_or_else(|| panic!("topic {topic} not cached"))
}

fn rows_of(state: &Value) -> &[Value] {
    match state.get("rows") {
        Some(Value::Array(rows)) => rows,
        other => panic!("expected rows array, got {other:?}"),
    }
}

fn find_row<'a>(rows: &'a [Value], key: &str) -> &'a Value {
    rows.iter()
        .find(|row| row.as_str("key") == Some(key))
        .unwrap_or_else(|| panic!("row key {key} not found in {rows:?}"))
}

fn expect_snapshot(client: &mut TestClient) -> nosd_protocol::Snapshot {
    match client.read() {
        Message::Snapshot(snapshot) => snapshot,
        other => panic!("expected snapshot, got {other:?}"),
    }
}

fn recv_until(
    client: &mut TestClient,
    timeout: Duration,
    mut predicate: impl FnMut(&[Message]) -> bool,
) -> Vec<Message> {
    client
        .stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .expect("set read timeout");
    let deadline = Instant::now() + timeout;
    let mut messages = Vec::new();
    while Instant::now() < deadline {
        match client.try_read() {
            Ok(message) => {
                messages.push(message);
                if predicate(&messages) {
                    return messages;
                }
            }
            Err(nosd_protocol::ProtocolError::Io(err))
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(err) => panic!("unexpected read error while collecting messages: {err}"),
        }
    }
    panic!("timed out waiting for messages; collected {messages:?}");
}

fn apply_ops_for_test(rows: &mut Vec<Value>, ops: &[ListOp]) {
    for op in ops {
        match op {
            ListOp::Reset { .. } => panic!("unexpected Reset op in incremental diff"),
            ListOp::Upsert { key, index, row } => {
                if let Some(position) = rows.iter().position(|item| item.as_str("key") == Some(key)) {
                    rows[position] = row.clone();
                    if let Some(index) = index {
                        let moved = rows.remove(position);
                        rows.insert((*index as usize).min(rows.len()), moved);
                    }
                } else {
                    let at = index
                        .map(|index| (index as usize).min(rows.len()))
                        .unwrap_or(rows.len());
                    rows.insert(at, row.clone());
                }
            }
            ListOp::Remove { key } => {
                if let Some(position) = rows.iter().position(|item| item.as_str("key") == Some(key)) {
                    rows.remove(position);
                }
            }
            ListOp::Move { key, index } => {
                if let Some(position) = rows.iter().position(|item| item.as_str("key") == Some(key)) {
                    let moved = rows.remove(position);
                    rows.insert((*index as usize).min(rows.len()), moved);
                }
            }
            ListOp::Patch { key, fields } => {
                if let Some(row) = rows.iter_mut().find(|item| item.as_str("key") == Some(key)) {
                    if let (Value::Map(entries), Value::Map(fields)) = (row, fields) {
                        for (field_key, field_value) in fields {
                            if let Value::Text(name) = field_key {
                                entries.retain(|(existing, _)| {
                                    !matches!(existing, Value::Text(text) if text == name)
                                });
                            }
                            entries.push((field_key.clone(), field_value.clone()));
                        }
                    }
                }
            }
        }
    }
}

fn assert_patch_only_fields(fields: &Value) {
    match fields {
        Value::Map(entries) => {
            assert!(!entries.is_empty(), "empty patch fields");
            assert!(
                entries
                    .iter()
                    .all(|(key, _)| key != &Value::Text("key".to_owned())),
                "patch fields must not include key: {fields:?}"
            );
        }
        other => panic!("patch fields must be map, got {other:?}"),
    }
}

fn field_count(fields: &Value) -> usize {
    match fields {
        Value::Map(entries) => entries.len(),
        other => panic!("expected map, got {other:?}"),
    }
}

fn parse_event(text: &str) -> Value {
    json(text)
}

fn make_ws(id: u64, idx: u64, name: &str, focused: bool) -> WorkspaceRow {
    WorkspaceRow {
        id: RowId::Number(id),
        idx,
        name: name.to_owned(),
        output: "eDP-1".to_owned(),
        is_focused: focused,
        is_active: focused,
        is_urgent: false,
        is_occupied: false,
        active_window_id: String::new(),
    }
}

fn make_window(id: u64, title: &str, focused: bool) -> WindowRow {
    WindowRow {
        id: RowId::Number(id),
        title: title.to_owned(),
        app_id: "app".to_owned(),
        workspace_id: "1".to_owned(),
        output: "eDP-1".to_owned(),
        is_focused: focused,
        is_floating: false,
        is_fullscreen: false,
        is_urgent: false,
        pid: 42,
    }
}

#[test]
fn paths_detect_prefers_niri_then_sway_then_none() {
    let both = CompositorPaths {
        niri_socket: Some(PathBuf::from("/tmp/niri.sock")),
        sway_socket: Some(PathBuf::from("/tmp/sway.sock")),
    };
    assert_eq!(both.detect_backend(), BackendKind::Niri);
    let sway_only = CompositorPaths {
        niri_socket: None,
        sway_socket: Some(PathBuf::from("/tmp/sway.sock")),
    };
    assert_eq!(sway_only.detect_backend(), BackendKind::Sway);
    let none = CompositorPaths::default();
    assert_eq!(none.detect_backend(), BackendKind::None);
}

#[test]
fn diff_rows_engine_is_incremental_and_never_resets() {
    let a = make_ws(1, 1, "one", true);
    let b = make_ws(2, 2, "two", false);
    let ops = diff_rows::<WorkspaceRow>(&[], &[a.clone(), b.clone()]);
    assert_eq!(ops.len(), 2);
    assert!(ops
        .iter()
        .all(|op| matches!(op, ListOp::Upsert { index: None, .. })));
    assert!(!ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));

    let mut b_changed = b.clone();
    b_changed.name = "renamed".to_owned();
    b_changed.is_urgent = true;
    let ops = diff_rows(&[a.clone(), b.clone()], &[a.clone(), b_changed.clone()]);
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2");
            assert_patch_only_fields(fields);
            assert_eq!(field_count(fields), 2);
            assert_eq!(fields.get("name"), Some(&Value::Text("renamed".to_owned())));
            assert_eq!(fields.get("isUrgent"), Some(&Value::Bool(true)));
            assert_eq!(fields.get("isFocused"), None);
            assert_eq!(fields.get("key"), None);
        }
        other => panic!("expected patch, got {other:?}"),
    }

    // Window rows patch only changed fields too.
    let wa = make_window(10, "A", true);
    let wb = make_window(11, "B", false);
    let mut wb_changed = wb.clone();
    wb_changed.is_floating = true;
    let ops = diff_rows(&[wa.clone(), wb.clone()], &[wa.clone(), wb_changed.clone()]);
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "11");
            assert_patch_only_fields(fields);
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("isFloating"), Some(&Value::Bool(true)));
        }
        other => panic!("expected window patch, got {other:?}"),
    }

    // Pure reorder emits only Move operations.
    let c = make_ws(3, 3, "three", false);
    let prev = vec![a.clone(), b.clone(), c.clone()];
    let next = vec![c.clone(), a.clone(), b.clone()];
    let ops = diff_rows(&prev, &next);
    assert!(!ops.is_empty());
    assert!(ops.iter().all(|op| matches!(op, ListOp::Move { .. })));
    let mut rows = row_values(&prev);
    apply_ops_for_test(&mut rows, &ops);
    assert_eq!(canonical(&rows_state(rows)), canonical(&rows_state(row_values(&next))));

    // Remove + upsert + patch + move together, verified against Hub state semantics.
    let mut a_next = a.clone();
    a_next.is_focused = false;
    let d = make_ws(4, 4, "four", false);
    let next2 = vec![d.clone(), b.clone(), a_next.clone()];
    let ops = diff_rows(&prev, &next2);
    assert!(!ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Remove { key } if key == "3")));
    assert!(ops.iter().any(|op| matches!(op, ListOp::Upsert { key, .. } if key == "4")));
    assert!(ops
        .iter()
        .any(|op| matches!(op, ListOp::Patch { key, .. } if key == "1")));
    let mut rows = row_values(&prev);
    apply_ops_for_test(&mut rows, &ops);
    assert_eq!(canonical(&rows_state(rows)), canonical(&rows_state(row_values(&next2))));
}

#[test]
fn niri_machine_replays_event_stream_without_reset_and_normalizes_null_name() {
    let mut machine = NiriMachine::new();
    machine.apply_event(&parse_event(
        r#"{"WorkspacesChanged":{"workspaces":[
            {"id":1,"idx":1,"name":null,"output":"eDP-1","is_urgent":false,"is_active":true,"is_focused":true,"active_window_id":10},
            {"id":2,"idx":2,"name":"web","output":"eDP-1","is_urgent":false,"is_active":false,"is_focused":false,"active_window_id":null},
            {"id":3,"idx":1,"name":"right","output":"HDMI-A-1","is_urgent":false,"is_active":true,"is_focused":false,"active_window_id":null}
        ]}}"#,
    ));
    machine.apply_outputs(&json(
        r#"{
            "eDP-1":{"name":"eDP-1","logical":{"x":0,"y":0,"width":1280,"height":720,"scale":2.0,"transform":"Normal"},"modes":[{"width":2560,"height":1440,"refresh_rate":60000,"is_preferred":true}],"current_mode":0},
            "HDMI-A-1":{"name":"HDMI-A-1","logical":{"x":1280,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":"Normal"},"modes":[{"width":1920,"height":1080,"refresh_rate":59940,"is_preferred":true}],"current_mode":0}
        }"#,
    ));
    let windows_event = format!(
        r#"{{"WindowsChanged":{{"windows":[{},{},{}]}}}}"#,
        niri_window_json(&NiriWindow {
            id: 10,
            title: "Terminal",
            app_id: "foot",
            pid: 4242,
            workspace_id: 1,
            is_focused: true,
            ..Default::default()
        }),
        niri_window_json(&NiriWindow {
            id: 11,
            title: "Editor\\nX",
            app_id: "helix",
            pid: 4243,
            workspace_id: 1,
            pos_x: 1,
            ..Default::default()
        }),
        niri_window_json(&NiriWindow {
            id: 12,
            title: "Browser",
            app_id: "firefox",
            pid: 4244,
            workspace_id: 2,
            is_floating: true,
            is_fullscreen: true,
            pos_x: 9,
            ..Default::default()
        }),
    );
    machine.apply_event(&json(&windows_event));

    // Null workspace name is normalized to empty text, never Null.
    let workspaces = machine.workspaces().to_vec();
    assert_eq!(workspaces.len(), 3);
    assert_eq!(workspaces.iter().map(|row| row.id.key()).collect::<Vec<_>>(), vec!["1", "2", "3"]);
    let ws1_value = workspaces[0].to_row_value();
    assert_eq!(ws1_value.get("name"), Some(&Value::Text(String::new())));
    assert_eq!(workspaces[0].name, "");
    assert_eq!(workspaces[0].active_window_id, "10");
    assert!(workspaces[0].is_occupied);
    assert!(workspaces[1].is_occupied);
    assert!(!workspaces[2].is_occupied);

    let state = machine.state().clone();
    assert_eq!(state.backend, "niri");
    assert!(state.is_niri);
    assert!(!state.is_sway);
    assert_eq!(state.focused_window_id, "10");
    assert_eq!(state.focused_window_index, 0);
    assert_eq!(state.focused_window_title, "Terminal");
    assert_eq!(state.focused_window_app_id, "foot");
    assert_eq!(state.focused_workspace_id, "1");
    assert_eq!(state.focused_output, "eDP-1");
    assert_eq!(state.fullscreen_outputs, vec!["eDP-1".to_owned()]);
    let edp = state.display_scales.get("eDP-1").expect("eDP scale");
    assert_eq!(
        edp,
        &OutputInfo {
            name: "eDP-1".to_owned(),
            scale: 2.0,
            width: 2560,
            height: 1440,
            x: 0,
            y: 0,
            refresh: 60.0,
            transform: "Normal".to_owned(),
            logical_width: 1280,
            logical_height: 720,
        }
    );
    let hdmi = state.display_scales.get("HDMI-A-1").expect("HDMI scale");
    assert_eq!(hdmi.width, 1920);
    assert_eq!(hdmi.height, 1080);
    assert_eq!(hdmi.x, 1280);
    assert_eq!(hdmi.refresh, 59.94);
    assert_eq!(hdmi.logical_width, 1920);
    assert_eq!(hdmi.logical_height, 1080);
    let scale_value = state.to_value();
    let display_values = match scale_value.get("displayScales") {
        Some(Value::Map(entries)) => entries,
        other => panic!("displayScales must be map: {other:?}"),
    };
    let edp_value = display_values
        .iter()
        .find(|(key, _)| key == &Value::Text("eDP-1".to_owned()))
        .map(|(_, value)| value)
        .expect("edp value");
    for key in [
        "name",
        "scale",
        "width",
        "height",
        "x",
        "y",
        "refresh",
        "transform",
        "logicalWidth",
        "logicalHeight",
    ] {
        assert!(edp_value.get(key).is_some(), "display scale missing {key}");
    }

    // Keyboard layouts + overview events.
    machine.apply_event(&parse_event(
        r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["us","cn"],"current_idx":0}}}"#,
    ));
    assert_eq!(machine.state().keyboard_layout, "us");
    assert_eq!(machine.state().keyboard_layouts, vec!["us".to_owned(), "cn".to_owned()]);
    assert_eq!(machine.state().keyboard_layout_index, 0);
    machine.apply_event(&parse_event(r#"{"KeyboardLayoutSwitched":{"idx":1}}"#));
    assert_eq!(machine.state().keyboard_layout, "cn");
    assert_eq!(machine.state().keyboard_layout_index, 1);

    let before_overview = machine.state().clone();
    machine.apply_event(&parse_event(r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#));
    assert!(machine.state().overview_active);
    let changed = machine
        .state()
        .changed_fields(&before_overview)
        .expect("overview changed");
    assert_eq!(changed.get("overviewActive"), Some(&Value::Bool(true)));
    assert_eq!(field_count(&changed), 1);

    // Workspace events patch targeted fields only.
    let prev_ws_rows = machine.workspaces().to_vec();
    machine.apply_event(&parse_event(r#"{"WorkspaceUrgencyChanged":{"id":2,"urgent":true}}"#));
    let ops = diff_rows(&prev_ws_rows, machine.workspaces());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("isUrgent"), Some(&Value::Bool(true)));
        }
        other => panic!("unexpected op {other:?}"),
    }
    assert!(machine.workspaces().iter().find(|row| row.idx == 2 && row.output == "eDP-1").expect("ws2").is_urgent);

    let prev_ws_rows = machine.workspaces().to_vec();
    machine.apply_event(&parse_event(
        r#"{"WorkspaceActiveWindowChanged":{"workspace_id":2,"active_window_id":12}}"#,
    ));
    let ops = diff_rows(&prev_ws_rows, machine.workspaces());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("activeWindowId"), Some(&Value::Text("12".to_owned())));
        }
        other => panic!("unexpected op {other:?}"),
    }

    let prev_ws_rows = machine.workspaces().to_vec();
    machine.apply_event(&parse_event(r#"{"WorkspaceActivated":{"id":2,"focused":true}}"#));
    let activated_rows = machine.workspaces();
    let focused = activated_rows.iter().find(|row| row.is_focused).expect("focused ws");
    assert_eq!(focused.id.key(), "2");
    assert!(focused.is_active);
    assert!(!activated_rows.iter().find(|row| row.id.key() == "1").unwrap().is_focused);
    assert!(!activated_rows.iter().find(|row| row.id.key() == "1").unwrap().is_active);
    assert_eq!(machine.state().focused_workspace_id, "2");
    let ops = diff_rows(&prev_ws_rows, activated_rows);
    assert!(ops.iter().all(|op| matches!(op, ListOp::Patch { .. })));

    // Window focus switch: only two Patch ops for isFocused, no Reset.
    let prev_windows = machine.windows().to_vec();
    let prev_state = machine.state().clone();
    machine.apply_event(&parse_event(r#"{"WindowFocusChanged":{"id":11}}"#));
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(!ops.is_empty());
    assert!(ops.iter().all(|op| matches!(op, ListOp::Patch { .. })));
    let mut patched_keys = Vec::new();
    for op in &ops {
        match op {
            ListOp::Patch { key, fields } => {
                patched_keys.push(key.clone());
                assert_eq!(field_count(fields), 1);
                assert_patch_only_fields(fields);
                if key == "11" {
                    assert_eq!(fields.get("isFocused"), Some(&Value::Bool(true)));
                } else if key == "10" {
                    assert_eq!(fields.get("isFocused"), Some(&Value::Bool(false)));
                } else {
                    panic!("unexpected patched key {key}");
                }
            }
            other => panic!("expected patch only, got {other:?}"),
        }
    }
    assert_eq!(patched_keys, vec!["10", "11"]);
    let mut rows = row_values(&prev_windows);
    apply_ops_for_test(&mut rows, &ops);
    assert_eq!(
        canonical(&rows_state(rows)),
        canonical(&rows_state(row_values(machine.windows())))
    );
    assert_eq!(machine.state().focused_window_id, "11");
    assert_eq!(machine.state().focused_window_title, "EditorX");
    assert_eq!(machine.state().focused_window_app_id, "helix");
    assert_eq!(machine.state().focused_window_index, 1);
    let state_changed = machine.state().changed_fields(&prev_state).expect("state changed");
    assert_eq!(state_changed.get("focusedWindowId"), Some(&Value::Text("11".to_owned())));
    assert_eq!(state_changed.get("focusedWindowId"), Some(&Value::Text("11".to_owned())));
    assert_eq!(state_changed.get("backend"), None);

    // Title change on the focused window: only title field patched.
    let prev_windows = machine.windows().to_vec();
    let updated = format!(
        r#"{{"WindowOpenedOrChanged":{{"window":{}}}}}"#,
        niri_window_json(&NiriWindow {
            id: 11,
            title: "Editor Pro",
            app_id: "helix",
            pid: 4243,
            workspace_id: 1,
            is_focused: true,
            pos_x: 1,
            ..Default::default()
        })
    );
    machine.apply_event(&json(&updated));
    let ops = diff_rows(&prev_windows, machine.windows());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "11");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("title"), Some(&Value::Text("Editor Pro".to_owned())));
        }
        other => panic!("expected title patch, got {other:?}"),
    }
    assert_eq!(machine.state().focused_window_title, "Editor Pro");

    // Urgent toggle on window.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(&parse_event(r#"{"WindowUrgencyChanged":{"id":11,"urgent":true}}"#));
    let ops = diff_rows(&prev_windows, machine.windows());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "11");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("isUrgent"), Some(&Value::Bool(true)));
        }
        other => panic!("expected urgent patch, got {other:?}"),
    }

    // Open + close window.
    let prev_windows = machine.windows().to_vec();
    let opened = format!(
        r#"{{"WindowOpenedOrChanged":{{"window":{}}}}}"#,
        niri_window_json(&NiriWindow {
            id: 13,
            title: "New",
            app_id: "app",
            pid: 5000,
            workspace_id: 3,
            ..Default::default()
        })
    );
    machine.apply_event(&json(&opened));
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(ops
        .iter()
        .any(|op| matches!(op, ListOp::Upsert { key, .. } if key == "13")));
    assert!(!ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));
    assert_eq!(machine.windows().len(), 4);
    assert_eq!(
        machine
            .windows()
            .iter()
            .find(|row| row.id.key() == "13")
            .expect("window 13")
            .output,
        "HDMI-A-1"
    );

    let prev_windows = machine.windows().to_vec();
    machine.apply_event(&parse_event(r#"{"WindowClosed":{"id":13}}"#));
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(ops
        .iter()
        .any(|op| matches!(op, ListOp::Remove { key } if key == "13")));
    assert_eq!(machine.windows().len(), 3);

    // Closing fullscreen window drops its output from fullscreenOutputs.
    machine.apply_event(&parse_event(r#"{"WindowClosed":{"id":12}}"#));
    assert!(machine.state().fullscreen_outputs.is_empty());

    // ConfigLoaded is ignored without state drift.
    let state_before = machine.state().clone();
    let rows_before = machine.windows().to_vec();
    machine.apply_event(&parse_event(r#"{"ConfigLoaded":{"config":{}}}"#));
    assert_eq!(&state_before, machine.state());
    assert_eq!(rows_before, machine.windows());

    machine.apply_event(&parse_event(r#"{"OutputRemoved":{"id":"HDMI-A-1"}}"#));
    assert!(machine.take_outputs_refresh());
}

#[derive(Default)]
struct NiriWindow<'a> {
    id: u64,
    title: &'a str,
    app_id: &'a str,
    pid: i64,
    workspace_id: u64,
    is_focused: bool,
    is_floating: bool,
    is_fullscreen: bool,
    is_urgent: bool,
    pos_x: u64,
}

fn niri_window_json(w: &NiriWindow<'_>) -> String {
    format!(
        r#"{{"id":{id},"title":"{title}","app_id":"{app_id}","pid":{pid},"workspace_id":{workspace_id},"is_focused":{is_focused},"is_floating":{is_floating},"is_fullscreen":{is_fullscreen},"is_urgent":{is_urgent},"layout":{{"pos_in_scrolling_layout":[{pos_x},0]}}}}"#,
        id = w.id,
        title = w.title,
        app_id = w.app_id,
        pid = w.pid,
        workspace_id = w.workspace_id,
        is_focused = w.is_focused,
        is_floating = w.is_floating,
        is_fullscreen = w.is_fullscreen,
        is_urgent = w.is_urgent,
        pos_x = w.pos_x,
    )
}

#[test]
fn sway_ipc_codec_and_nested_tree_and_events() {
    // Frame codec details.
    let frame = sway::encode_ipc_frame(IPC_GET_TREE, b"{}").expect("encode frame");
    assert_eq!(&frame[..6], b"i3-ipc");
    assert_eq!(&frame[6..10], &2u32.to_le_bytes());
    assert_eq!(&frame[10..14], &IPC_GET_TREE.to_le_bytes());
    let decoded = sway::decode_ipc_frame(&frame).expect("decode frame");
    assert_eq!(decoded.kind, IPC_GET_TREE);
    assert_eq!(decoded.payload, b"{}");
    let json_frame = sway::encode_json_frame(IPC_GET_WORKSPACES, &json(r#"[{"id":1}]"#)).expect("json frame");
    let (kind, value) = sway::decode_json_frame(&json_frame).expect("json decode");
    assert_eq!(kind, IPC_GET_WORKSPACES);
    assert_eq!(value, json(r#"[{"id":1}]"#));

    let mut bad_magic = frame.clone();
    bad_magic[0] = b'x';
    assert!(sway::decode_ipc_frame(&bad_magic).is_err());
    assert!(sway::decode_ipc_frame(&frame[..10]).is_err());
    let mut oversized = vec![0u8; 14];
    oversized[..6].copy_from_slice(b"i3-ipc");
    oversized[6..10].copy_from_slice(&((MAX_IPC_PAYLOAD as u32) + 1).to_le_bytes());
    assert!(sway::decode_ipc_frame(&oversized).is_err());
    assert!(sway::encode_ipc_frame(IPC_GET_TREE, &vec![b'x'; MAX_IPC_PAYLOAD + 1]).is_err());
    assert_eq!(sway::event_name(IPC_EVENT_WORKSPACE), Some("workspace"));
    assert_eq!(sway::event_name(IPC_EVENT_WINDOW), Some("window"));
    assert_eq!(sway::event_name(IPC_EVENT_OUTPUT), Some("output"));
    assert_eq!(sway::event_name(IPC_EVENT_INPUT), Some("input"));
    assert_eq!(sway::event_type("input"), Some(IPC_EVENT_INPUT));

    let mut machine = SwayMachine::new();
    machine.apply_workspaces(&json(
        r#"[
            {"id":1101,"num":1,"name":"1","output":"eDP-1","visible":true,"focused":true,"urgent":false},
            {"id":1102,"num":2,"name":"web","output":"eDP-1","visible":false,"focused":false,"urgent":false},
            {"id":1103,"num":1,"name":"1","output":"HDMI-A-1","visible":true,"focused":false,"urgent":true},
            {"id":1199,"num":-1,"name":"__i3_scratch","output":"__i3","visible":false,"focused":false,"urgent":false}
        ]"#,
    ));
    machine.apply_tree(&json(
        r#"{
            "id":1,"type":"root","name":"root","nodes":[
                {"id":2,"type":"output","name":"eDP-1","nodes":[
                    {"id":1101,"type":"workspace","num":1,"name":"1","output":"eDP-1","fullscreen_mode":1,"nodes":[
                        {"id":1200,"type":"con","name":null,"nodes":[
                            {"id":2101,"type":"con","name":"Terminal","app_id":"foot","pid":111,"focused":true,"fullscreen_mode":0,"urgent":false,"scratchpad_state":"none"},
                            {"id":2102,"type":"con","name":"Editor","app_id":"helix","pid":112,"focused":false,"fullscreen_mode":1,"urgent":true,"scratchpad_state":"none"},
                            {"id":2104,"type":"con","name":"Hidden Scratch","app_id":"scratch","pid":114,"focused":false,"fullscreen_mode":0,"urgent":false,"scratchpad_state":"fresh"}
                        ],"floating_nodes":[
                            {"id":2103,"type":"floating_con","name":"Float","app_id":"imv","pid":113,"focused":false,"fullscreen_mode":0,"urgent":false,"floating":"user_on"}
                        ]}
                    ]},
                    {"id":1102,"type":"workspace","num":2,"name":"web","output":"eDP-1","fullscreen_mode":1,"nodes":[
                        {"id":2201,"type":"con","name":"Browser","app_id":null,"window_properties":{"class":"firefox","instance":"firefox"},"pid":221,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]}
                ]},
                {"id":3,"type":"output","name":"HDMI-A-1","nodes":[
                    {"id":1103,"type":"workspace","num":1,"name":"1","output":"HDMI-A-1","fullscreen_mode":1,"nodes":[
                        {"id":2301,"type":"con","name":"Xterm","window_properties":{"class":"xterm","instance":"xterm"},"pid":231,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]}
                ]},
                {"id":4,"type":"output","name":"__i3","nodes":[
                    {"id":1199,"type":"workspace","num":-1,"name":"__i3_scratch","output":"__i3","fullscreen_mode":1,"nodes":[
                        {"id":2901,"type":"con","name":"Hidden","app_id":"scratch","pid":291,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]}
                ]}
            ]
        }"#,
    ));
    machine.apply_outputs(&json(
        r#"[
            {"name":"eDP-1","scale":2.0,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}},
            {"name":"HDMI-A-1","scale":1.0,"transform":"normal","current_mode":{"width":1920,"height":1080,"refresh":59940},"rect":{"x":1920,"y":0,"width":1920,"height":1080}}
        ]"#,
    ));
    machine.apply_inputs(&json(
        r#"[
            {"type":"pointer","xkb_layout_names":["ignored"]},
            {"type":"keyboard","xkb_layout_names":["English (US)","Chinese"],"xkb_active_layout_index":0,"xkb_active_layout_name":"English (US)"}
        ]"#,
    ));

    let workspaces = machine.workspaces();
    assert_eq!(workspaces.len(), 3);
    assert_eq!(workspaces[0].id.key(), "1101");
    assert_eq!(workspaces[0].idx, 1);
    assert!(workspaces[0].is_focused);
    assert!(workspaces[0].is_active);
    assert!(workspaces[0].is_occupied);
    assert_eq!(workspaces[0].active_window_id, "2101");
    assert_eq!(workspaces[1].id.key(), "1102");
    assert_eq!(workspaces[1].active_window_id, "");
    assert!(workspaces[2].is_urgent);
    assert_eq!(workspaces[2].output, "HDMI-A-1");

    let windows = machine.windows().to_vec();
    assert_eq!(windows.len(), 5, "scratchpad/container nodes must not become windows: {windows:?}");
    let w2101 = windows.iter().find(|row| row.id.key() == "2101").expect("2101");
    assert_eq!(
        (w2101.title.as_str(), w2101.app_id.as_str(), w2101.pid),
        ("Terminal", "foot", 111)
    );
    assert_eq!(w2101.workspace_id, "1101");
    assert_eq!(w2101.output, "eDP-1");
    assert!(w2101.is_focused);
    assert!(!w2101.is_floating);
    assert!(!w2101.is_fullscreen);
    let w2102 = windows.iter().find(|row| row.id.key() == "2102").expect("2102");
    assert!(w2102.is_fullscreen);
    assert!(w2102.is_urgent);
    let w2103 = windows.iter().find(|row| row.id.key() == "2103").expect("2103");
    assert!(w2103.is_floating);
    assert_eq!(w2103.workspace_id, "1101");
    let w2201 = windows.iter().find(|row| row.id.key() == "2201").expect("2201");
    assert_eq!(w2201.app_id, "firefox");
    assert_eq!(w2201.workspace_id, "1102");
    let w2301 = windows.iter().find(|row| row.id.key() == "2301").expect("2301");
    assert_eq!(w2301.app_id, "xterm");
    assert_eq!(w2301.output, "HDMI-A-1");
    assert_eq!(w2301.workspace_id, "1103");
    assert!(windows.iter().all(|row| row.id.key() != "2901"));
    assert!(windows.iter().all(|row| row.id.key() != "2104"));

    let state = machine.state();
    assert_eq!(state.backend, "sway");
    assert!(state.is_sway);
    assert!(!state.is_niri);
    assert_eq!(state.focused_window_id, "2101");
    assert_eq!(state.focused_window_title, "Terminal");
    assert_eq!(state.focused_window_app_id, "foot");
    assert_eq!(state.focused_workspace_id, "1101");
    assert_eq!(state.focused_output, "eDP-1");
    assert_eq!(state.keyboard_layout, "English (US)");
    assert_eq!(
        state.keyboard_layouts,
        vec!["English (US)".to_owned(), "Chinese".to_owned()]
    );
    assert_eq!(state.keyboard_layout_index, 0);
    assert_eq!(state.fullscreen_outputs, vec!["eDP-1".to_owned()]);
    let edp = state.display_scales.get("eDP-1").expect("eDP");
    assert_eq!(edp.scale, 2.0);
    assert_eq!(edp.width, 3840);
    assert_eq!(edp.height, 2160);
    assert_eq!(edp.x, 0);
    assert_eq!(edp.y, 0);
    assert_eq!(edp.refresh, 60.0);
    assert_eq!(edp.transform, "normal");
    assert_eq!(edp.logical_width, 1920);
    assert_eq!(edp.logical_height, 1080);
    let hdmi = state.display_scales.get("HDMI-A-1").expect("HDMI");
    assert_eq!(hdmi.x, 1920);
    assert_eq!(hdmi.refresh, 59.94);

    // Workspace focus event patches only affected rows.
    let prev_ws = machine.workspaces().to_vec();
    machine.apply_event(
        "workspace",
        &json(
            r#"{"change":"focus","current":{"id":1102,"num":2,"name":"web","output":"eDP-1","visible":true,"focused":true,"urgent":false},"old":{"id":1101,"num":1,"name":"1","output":"eDP-1","visible":false,"focused":false,"urgent":false}}"#,
        ),
    );
    let ops = diff_rows(&prev_ws, machine.workspaces());
    assert!(ops.iter().all(|op| matches!(op, ListOp::Patch { .. })));
    assert!(!ops.is_empty());
    let ws2 = machine
        .workspaces()
        .iter()
        .find(|row| row.id.key() == "1102")
        .expect("ws2");
    assert!(ws2.is_focused && ws2.is_active);
    assert_eq!(machine.state().focused_workspace_id, "1102");

    // Rename event.
    let prev_ws = machine.workspaces().to_vec();
    machine.apply_event(
        "workspace",
        &json(
            r#"{"change":"rename","current":{"id":1102,"num":2,"name":"docs","output":"eDP-1","visible":true,"focused":true,"urgent":false},"old":{"id":1102,"num":2,"name":"web","output":"eDP-1","visible":true,"focused":true,"urgent":false}}"#,
        ),
    );
    let ops = diff_rows(&prev_ws, machine.workspaces());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "1102");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("name"), Some(&Value::Text("docs".to_owned())));
        }
        other => panic!("unexpected op {other:?}"),
    }

    // Empty event removes workspace.
    machine.apply_event(
        "workspace",
        &json(
            r#"{"change":"empty","current":{"id":1102,"num":2,"name":"docs","output":"eDP-1","visible":false,"focused":false,"urgent":false},"old":null}"#,
        ),
    );
    assert_eq!(machine.workspaces().len(), 2);
    assert!(machine.workspaces().iter().all(|row| row.id.key() != "1102"));

    // Window title event patches only title.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"title","container":{"id":2101,"name":"Terminal 2","app_id":"foot","pid":111,"focused":true}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2101");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("title"), Some(&Value::Text("Terminal 2".to_owned())));
        }
        other => panic!("unexpected op {other:?}"),
    }
    assert_eq!(machine.state().focused_window_title, "Terminal 2");

    // Window focus event clears old focus and patches two rows only.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"focus","container":{"id":2102,"name":"Editor","app_id":"helix","pid":112,"focused":true,"fullscreen_mode":1,"urgent":true}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(ops.iter().all(|op| matches!(op, ListOp::Patch { .. })));
    let mut keys = Vec::new();
    for op in &ops {
        if let ListOp::Patch { key, fields } = op {
            keys.push(key.clone());
            assert_eq!(field_count(fields), 1);
            assert!(fields.get("isFocused").is_some());
        }
    }
    keys.sort();
    assert_eq!(keys, vec!["2101", "2102"]);
    assert_eq!(machine.state().focused_window_id, "2102");
    assert_eq!(machine.state().focused_window_title, "Editor");
    assert_eq!(machine.state().focused_window_app_id, "helix");

    // Urgent event.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"urgent","container":{"id":2101,"urgent":true}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2101");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("isUrgent"), Some(&Value::Bool(true)));
        }
        other => panic!("unexpected op {other:?}"),
    }

    // Fullscreen event on HDMI output adds fullscreen output; toggling off removes it.
    machine.apply_event(
        "window",
        &json(r#"{"change":"fullscreen_mode","container":{"id":2301,"fullscreen_mode":2}}"#),
    );
    assert_eq!(
        machine.state().fullscreen_outputs,
        vec!["HDMI-A-1".to_owned(), "eDP-1".to_owned()]
    );
    machine.apply_event(
        "window",
        &json(r#"{"change":"fullscreen_mode","container":{"id":2301,"fullscreen_mode":0}}"#),
    );
    assert_eq!(
        machine.state().fullscreen_outputs,
        vec!["eDP-1".to_owned()]
    );

    // Floating event.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"floating","container":{"id":2201,"floating":"user_on"}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ListOp::Patch { key, fields } => {
            assert_eq!(key, "2201");
            assert_eq!(field_count(fields), 1);
            assert_eq!(fields.get("isFloating"), Some(&Value::Bool(true)));
        }
        other => panic!("unexpected op {other:?}"),
    }

    // New + close event.
    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"new","container":{"id":2401,"name":"New","app_id":"app","pid":500,"focused":false,"fullscreen_mode":0,"urgent":false,"workspace_id":1101}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(ops.iter().any(|op| matches!(op, ListOp::Upsert { key, .. } if key == "2401")));
    let new_row = machine.windows().iter().find(|row| row.id.key() == "2401").expect("2401");
    assert_eq!(new_row.workspace_id, "1101");
    assert_eq!(new_row.output, "eDP-1");

    let prev_windows = machine.windows().to_vec();
    machine.apply_event(
        "window",
        &json(r#"{"change":"close","container":{"id":2401}}"#),
    );
    let ops = diff_rows(&prev_windows, machine.windows());
    assert!(ops.iter().any(|op| matches!(op, ListOp::Remove { key } if key == "2401")));

    // Input event switches keyboard layout.
    let prev_state = machine.state().clone();
    machine.apply_event(
        "input",
        &json(r#"{"change":"xkb_layout","input":{"type":"keyboard","xkb_active_layout_name":"Chinese","xkb_active_layout_index":1}}"#),
    );
    assert_eq!(machine.state().keyboard_layout, "Chinese");
    assert_eq!(machine.state().keyboard_layout_index, 1);
    assert_eq!(machine.state().keyboard_layouts, vec!["English (US)".to_owned(), "Chinese".to_owned()]);
    let changed = machine.state().changed_fields(&prev_state).expect("state changed");
    assert_eq!(changed.get("keyboardLayout"), Some(&Value::Text("Chinese".to_owned())));
    assert_eq!(changed.get("keyboardLayoutIndex"), Some(&Value::Unsigned(1)));
    assert_eq!(changed.get("backend"), None);

    // Output event with inline data updates display scales; bare event requests refresh.
    machine.apply_event(
        "output",
        &json(r#"{"change":"output","current":{"name":"eDP-1","scale":1.5,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}}}"#),
    );
    assert_eq!(machine.state().display_scales.get("eDP-1").expect("edp").scale, 1.5);
    machine.apply_event("output", &json(r#"{"change":"unsupported"}"#));
    assert!(machine.take_outputs_refresh());

    // Event type dispatch.
    machine.apply_event_type(
        IPC_EVENT_WINDOW,
        &json(r#"{"change":"urgent","container":{"id":2102,"urgent":false}}"#),
    );
    assert!(!machine.windows().iter().find(|row| row.id.key() == "2102").unwrap().is_urgent);

    // Builders.
    assert_eq!(
        sway::focus_window_command(&json(r#"{"id":5}"#)).unwrap(),
        "[con_id=5] focus"
    );
    assert_eq!(
        sway::close_window_command(&json(r#"{"id":5}"#)).unwrap(),
        "[con_id=5] kill"
    );
    assert_eq!(
        sway::switch_workspace_command(Some(2), None, None).unwrap(),
        "workspace number 2"
    );
    assert_eq!(
        sway::switch_workspace_command(None, Some("web"), Some("eDP-1")).unwrap(),
        "workspace web output eDP-1"
    );
    assert_eq!(
        sway::switch_keyboard_layout_command(&json(r#"{"next":true}"#)).unwrap(),
        "input type:keyboard xkb_switch_layout next"
    );
    assert_eq!(
        sway::switch_keyboard_layout_command(&json(r#"{"index":1}"#)).unwrap(),
        "input type:keyboard xkb_switch_layout 1"
    );
    assert_eq!(sway::logout_command(), "exit");
    assert_eq!(
        sway::spawn_command(&json(r#"{"command":["foot","-e","sh"]}"#)).unwrap(),
        "exec foot -e sh"
    );
    assert_eq!(
        sway::action_command(&json(r#"{"action":"focus left"}"#)).unwrap(),
        "focus left"
    );
    assert_eq!(
        sway::action_command(&json(r#"{"action":"focus","args":["left"]}"#)).unwrap(),
        "focus left"
    );
}

#[test]
fn none_backend_degrades_gracefully() {
    // 无 NIRI_SOCKET / SWAYSOCK 时对应空 paths，后端应优雅降级为 none。
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let mut compositor = compositor::start_with_paths(hub.clone(), CompositorPaths::default());
    assert_eq!(compositor.backend(), BackendKind::None);

    let state = cached_value(&hub, TOPIC_STATE);
    assert_eq!(state.get("backend"), Some(&Value::Text("none".to_owned())));
    assert_eq!(state.get("isNiri"), Some(&Value::Bool(false)));
    assert_eq!(state.get("isSway"), Some(&Value::Bool(false)));
    assert_eq!(state.get("hasFocusedWindow"), Some(&Value::Bool(false)));
    assert_eq!(state.get("focusedWindowIndex"), Some(&Value::from(-1i64)));
    assert_eq!(state.get("blurSupported"), Some(&Value::Bool(true)));
    assert!(matches!(state.get("displayScales"), Some(Value::Map(entries)) if entries.is_empty()));
    assert!(rows_of(&cached_value(&hub, TOPIC_WORKSPACES)).is_empty());
    assert!(rows_of(&cached_value(&hub, TOPIC_WINDOWS)).is_empty());

    let server = RunningServer::start(hub.clone(), false, 32);
    let mut client = TestClient::connect(server.socket_path());
    client.handshake();
    for (method, args) in [
        ("compositor.focus_window", json(r#"{"id":1}"#)),
        ("compositor.switch_workspace", json(r#"{"idx":1}"#)),
        ("compositor.toggle_overview", empty_args()),
        ("compositor.show_desktop", empty_args()),
        ("compositor.scroll_workspace_content", json(r#"{"direction":1}"#)),
        ("compositor.power_off_monitors", empty_args()),
        ("compositor.power_on_monitors", empty_args()),
        ("compositor.refresh_outputs", empty_args()),
        ("compositor.spawn", json(r#"{"command":["true"]}"#)),
    ] {
        let reply = client.call_reply(method, args);
        assert!(!reply.ok, "{method} should fail without backend");
        assert!(
            reply
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("no compositor backend"),
            "unexpected error for {method}: {:?}",
            reply.error
        );
    }
    assert!(client.call_reply("core.ping", empty_args()).ok);
    compositor.stop();
}

#[test]
fn niri_mock_socket_end_to_end() {
    let dir = TempDir::new("niri-mock");
    let socket_path = dir.path().join("niri.sock");
    let outputs = json(
        r#"{
            "eDP-1":{"name":"eDP-1","logical":{"x":0,"y":0,"width":1280,"height":720,"scale":2.0,"transform":"Normal"},"modes":[{"width":2560,"height":1440,"refresh_rate":60000,"is_preferred":true}],"current_mode":0},
            "HDMI-A-1":{"name":"HDMI-A-1","logical":{"x":1280,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":"Normal"},"modes":[{"width":1920,"height":1080,"refresh_rate":59940,"is_preferred":true}],"current_mode":0}
        }"#,
    );
    let windows_event = format!(
        r#"{{"WindowsChanged":{{"windows":[{},{},{}]}}}}"#,
        niri_window_json(&NiriWindow {
            id: 10,
            title: "Terminal",
            app_id: "foot",
            pid: 4242,
            workspace_id: 1,
            is_focused: true,
            ..Default::default()
        }),
        niri_window_json(&NiriWindow {
            id: 11,
            title: "Editor",
            app_id: "helix",
            pid: 4243,
            workspace_id: 1,
            pos_x: 1,
            ..Default::default()
        }),
        niri_window_json(&NiriWindow {
            id: 12,
            title: "Browser",
            app_id: "firefox",
            pid: 4244,
            workspace_id: 2,
            is_floating: true,
            is_fullscreen: true,
            pos_x: 9,
            ..Default::default()
        }),
    );
    let initial_events = vec![
        r#"{"WorkspacesChanged":{"workspaces":[{"id":1,"idx":1,"name":null,"output":"eDP-1","is_urgent":false,"is_active":true,"is_focused":true,"active_window_id":10},{"id":2,"idx":2,"name":"web","output":"eDP-1","is_urgent":false,"is_active":false,"is_focused":false,"active_window_id":null}]}}"#
            .to_owned(),
        windows_event,
        r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["us","cn"],"current_idx":0}}}"#.to_owned(),
        r#"{"OverviewOpenedOrClosed":{"is_open":false}}"#.to_owned(),
    ];
    let mock = NiriMock::start(&socket_path, outputs, initial_events);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let mut compositor = compositor::start_with_paths(
        hub.clone(),
        CompositorPaths {
            niri_socket: Some(socket_path.clone()),
            sway_socket: None,
        },
    );
    assert_eq!(compositor.backend(), BackendKind::Niri);
    let server = RunningServer::start(hub.clone(), false, 128);

    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                let workspaces = cached_value(&hub, TOPIC_WORKSPACES);
                let windows = cached_value(&hub, TOPIC_WINDOWS);
                state.get("focusedWindowId") == Some(&Value::Text("10".to_owned()))
                    && state.get("displayScales").and_then(|scales| scales.get("eDP-1")).is_some()
                    && rows_of(&workspaces).len() == 2
                    && rows_of(&windows).len() == 3
            },
            Duration::from_secs(3),
        ),
        "niri mock state did not become ready: state={:?} workspaces={:?} windows={:?}",
        hub.cached_state(TOPIC_STATE).map(|(_, value)| value),
        hub.cached_state(TOPIC_WORKSPACES).map(|(_, value)| value),
        hub.cached_state(TOPIC_WINDOWS).map(|(_, value)| value),
    );
    mock.wait_event_stream();

    let mut sub = TestClient::connect(server.socket_path());
    sub.handshake();
    sub.sub(&[TOPIC_STATE, TOPIC_WORKSPACES, TOPIC_WINDOWS]);
    let snapshots: Vec<_> = (0..3).map(|_| expect_snapshot(&mut sub)).collect();
    let state_snapshot = snapshots.iter().find(|s| s.topic == TOPIC_STATE).expect("state snapshot");
    let workspaces_snapshot = snapshots
        .iter()
        .find(|s| s.topic == TOPIC_WORKSPACES)
        .expect("workspaces snapshot");
    let windows_snapshot = snapshots
        .iter()
        .find(|s| s.topic == TOPIC_WINDOWS)
        .expect("windows snapshot");
    assert_eq!(state_snapshot.state.get("backend"), Some(&Value::Text("niri".to_owned())));
    assert_eq!(
        state_snapshot.state.get("focusedWindowId"),
        Some(&Value::Text("10".to_owned()))
    );
    assert_eq!(
        state_snapshot.state.get("focusedWindowTitle"),
        Some(&Value::Text("Terminal".to_owned()))
    );
    let ws_rows = rows_of(&workspaces_snapshot.state);
    let ws1 = find_row(ws_rows, "1");
    assert_eq!(ws1.get("name"), Some(&Value::Text(String::new())));
    assert_ne!(ws1.get("name"), Some(&Value::Null));
    assert_eq!(ws1.get("id"), Some(&Value::Unsigned(1)));
    assert_eq!(ws1.get("activeWindowId"), Some(&Value::Text("10".to_owned())));
    let window_rows = rows_of(&windows_snapshot.state);
    let w10 = find_row(window_rows, "10");
    assert_eq!(w10.get("title"), Some(&Value::Text("Terminal".to_owned())));
    assert_eq!(w10.get("appId"), Some(&Value::Text("foot".to_owned())));
    assert_eq!(w10.get("workspaceId"), Some(&Value::Text("1".to_owned())));
    assert_eq!(w10.get("output"), Some(&Value::Text("eDP-1".to_owned())));
    assert_eq!(w10.get("isFocused"), Some(&Value::Bool(true)));
    assert_eq!(w10.get("pid"), Some(&Value::from(4242i64)));
    let display = state_snapshot
        .state
        .get("displayScales")
        .expect("displayScales")
        .get("eDP-1")
        .expect("edp display");
    assert_eq!(display.get("scale"), Some(&Value::Float(2.0)));
    assert_eq!(display.get("width"), Some(&Value::Unsigned(2560)));
    assert_eq!(display.get("logicalWidth"), Some(&Value::Unsigned(1280)));
    assert_eq!(display.get("refresh_rate"), None);
    assert_eq!(display.get("refresh"), Some(&Value::Float(60.0)));

    // Focus switch push: state patch + windows list_delta with Patch ops only.
    mock.send_event(r#"{"WindowFocusChanged":{"id":11}}"#);
    let messages = recv_until(&mut sub, Duration::from_secs(3), |messages| {
        let state = messages.iter().any(|message| {
            matches!(message, Message::Patch(patch)
                if patch.topic == TOPIC_STATE
                    && patch.fields.get("focusedWindowId")
                        == Some(&Value::Text("11".to_owned())))
        });
        let windows = messages.iter().any(|message| {
            matches!(message, Message::ListDelta(delta)
                if delta.topic == TOPIC_WINDOWS && !delta.ops.is_empty())
        });
        state && windows
    });
    let mut saw_state = false;
    let mut saw_windows = false;
    for message in &messages {
        match message {
            Message::Patch(patch) if patch.topic == TOPIC_STATE => {
                assert_eq!(
                    patch.fields.get("focusedWindowId"),
                    Some(&Value::Text("11".to_owned()))
                );
                assert_eq!(
                    patch.fields.get("focusedWindowTitle"),
                    Some(&Value::Text("Editor".to_owned()))
                );
                assert_eq!(patch.fields.get("backend"), None);
                saw_state = true;
            }
            Message::ListDelta(delta) if delta.topic == TOPIC_WINDOWS => {
                assert!(!delta.ops.is_empty());
                for op in &delta.ops {
                    match op {
                        ListOp::Patch { key, fields } => {
                            assert!(key == "10" || key == "11", "unexpected key {key}");
                            assert_eq!(field_count(fields), 1);
                            assert_patch_only_fields(fields);
                            assert_eq!(
                                fields.get("isFocused"),
                                Some(&Value::Bool(key == "11"))
                            );
                        }
                        other => panic!("focus switch must only patch, got {other:?}"),
                    }
                }
                assert!(!delta.ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));
                saw_windows = true;
            }
            _ => {}
        }
    }
    assert!(saw_state && saw_windows);

    mock.send_event(r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#);
    recv_until(&mut sub, Duration::from_secs(3), |messages| {
        messages.iter().any(|message| {
            matches!(message, Message::Patch(patch)
                if patch.topic == TOPIC_STATE
                    && patch.fields.get("overviewActive") == Some(&Value::Bool(true)))
        })
    });

    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();

    let check_action = |caller: &mut TestClient, mock: &NiriMock, method: &str, args: Value, expected: &str| {
        caller.call_ok(method, args);
        let expected_value = json(expected);
        let actions = mock.actions();
        assert_eq!(actions.last(), Some(&expected_value), "method {method}");
    };

    check_action(
        &mut caller,
        &mock,
        "compositor.focus_window",
        json(r#"{"id":2}"#),
        r#"{"Action":{"FocusWindow":{"id":2}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.close_window",
        json(r#"{"id":11}"#),
        r#"{"Action":{"CloseWindow":{"id":11}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"idx":2}"#),
        r#"{"Action":{"FocusWorkspace":{"reference":{"Index":2}}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"id":"1"}"#),
        r#"{"Action":{"FocusWorkspace":{"reference":{"Id":1}}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"name":"web"}"#),
        r#"{"Action":{"FocusWorkspace":{"reference":{"Name":"web"}}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.toggle_overview",
        empty_args(),
        r#"{"Action":{"ToggleOverview":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.show_desktop",
        empty_args(),
        r#"{"Action":{"ToggleOverview":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.scroll_workspace_content",
        json(r#"{"direction":-1}"#),
        r#"{"Action":{"FocusColumnLeft":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.scroll_workspace_content",
        json(r#"{"direction":1}"#),
        r#"{"Action":{"FocusColumnRight":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.power_off_monitors",
        empty_args(),
        r#"{"Action":{"PowerOffMonitors":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.power_on_monitors",
        empty_args(),
        r#"{"Action":{"PowerOnMonitors":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.switch_keyboard_layout",
        json(r#"{"index":1}"#),
        r#"{"Action":{"SwitchLayout":{"layout":{"Index":1}}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.switch_keyboard_layout",
        json(r#"{"next":true}"#),
        r#"{"Action":{"SwitchLayout":{"layout":"Next"}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.logout",
        empty_args(),
        r#"{"Action":{"Quit":{"skip_confirmation":true}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.spawn",
        json(r#"{"command":["foot","-e","sh"]}"#),
        r#"{"Action":{"Spawn":{"command":["foot","-e","sh"]}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.action",
        json(r#"{"action":"focus-column-left"}"#),
        r#"{"Action":{"FocusColumnLeft":{}}}"#,
    );
    check_action(
        &mut caller,
        &mock,
        "compositor.action",
        json(r#"{"action":"{\"Action\":{\"PowerOffMonitors\":{}}}"}"#),
        r#"{"Action":{"PowerOffMonitors":{}}}"#,
    );

    let queries_before = mock.outputs_queries();
    let refreshed_outputs = json(
        r#"{
            "eDP-1":{"name":"eDP-1","logical":{"x":0,"y":0,"width":1280,"height":720,"scale":1.5,"transform":"Normal"},"modes":[{"width":2560,"height":1440,"refresh_rate":60000}],"current_mode":0},
            "HDMI-A-1":{"name":"HDMI-A-1","logical":{"x":1280,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":"Normal"},"modes":[{"width":1920,"height":1080,"refresh_rate":59940}],"current_mode":0}
        }"#,
    );
    mock.set_outputs(refreshed_outputs);
    caller.call_ok("compositor.refresh_outputs", empty_args());
    assert!(mock.outputs_queries() > queries_before);
    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                state
                    .get("displayScales")
                    .and_then(|scales| scales.get("eDP-1"))
                    .and_then(|output| output.get("scale"))
                    == Some(&Value::Float(1.5))
            },
            Duration::from_secs(3),
        ),
        "refresh_outputs did not update displayScales"
    );

    compositor.stop();
}

#[test]
fn sway_mock_socket_end_to_end() {
    let dir = TempDir::new("sway-mock");
    let socket_path = dir.path().join("sway.sock");
    let workspaces = json(
        r#"[
            {"id":1101,"num":1,"name":"1","output":"eDP-1","visible":true,"focused":true,"urgent":false},
            {"id":1102,"num":2,"name":"web","output":"eDP-1","visible":false,"focused":false,"urgent":false},
            {"id":1103,"num":1,"name":"1","output":"HDMI-A-1","visible":true,"focused":false,"urgent":true}
        ]"#,
    );
    let tree = json(
        r#"{
            "id":1,"type":"root","name":"root","nodes":[
                {"id":2,"type":"output","name":"eDP-1","nodes":[
                    {"id":1101,"type":"workspace","num":1,"name":"1","output":"eDP-1","nodes":[
                        {"id":2101,"type":"con","name":"Terminal","app_id":"foot","pid":111,"focused":true,"fullscreen_mode":0,"urgent":false},
                        {"id":2102,"type":"con","name":"Editor","app_id":"helix","pid":112,"focused":false,"fullscreen_mode":1,"urgent":true}
                    ]},
                    {"id":1102,"type":"workspace","num":2,"name":"web","output":"eDP-1","nodes":[
                        {"id":2201,"type":"con","name":"Browser","app_id":null,"window_properties":{"class":"firefox","instance":"firefox"},"pid":221,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]}
                ]},
                {"id":3,"type":"output","name":"HDMI-A-1","nodes":[
                    {"id":1103,"type":"workspace","num":1,"name":"1","output":"HDMI-A-1","nodes":[
                        {"id":2301,"type":"con","name":"Xterm","window_properties":{"class":"xterm","instance":"xterm"},"pid":231,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]}
                ]}
            ]
        }"#,
    );
    let outputs = json(
        r#"[
            {"name":"eDP-1","scale":2.0,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}},
            {"name":"HDMI-A-1","scale":1.0,"transform":"normal","current_mode":{"width":1920,"height":1080,"refresh":59940},"rect":{"x":1920,"y":0,"width":1920,"height":1080}}
        ]"#,
    );
    let inputs = json(
        r#"[
            {"type":"pointer"},
            {"type":"keyboard","xkb_layout_names":["English (US)","Chinese"],"xkb_active_layout_index":0,"xkb_active_layout_name":"English (US)"}
        ]"#,
    );
    let mock = SwayMock::start(&socket_path, workspaces, tree, outputs, inputs);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let mut compositor = compositor::start_with_paths(
        hub.clone(),
        CompositorPaths {
            niri_socket: None,
            sway_socket: Some(socket_path.clone()),
        },
    );
    assert_eq!(compositor.backend(), BackendKind::Sway);
    let server = RunningServer::start(hub.clone(), false, 128);

    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                let workspaces = cached_value(&hub, TOPIC_WORKSPACES);
                let windows = cached_value(&hub, TOPIC_WINDOWS);
                state.get("focusedWindowId") == Some(&Value::Text("2101".to_owned()))
                    && state.get("keyboardLayout")
                        == Some(&Value::Text("English (US)".to_owned()))
                    && rows_of(&workspaces).len() == 3
                    && rows_of(&windows).len() == 4
            },
            Duration::from_secs(3),
        ),
        "sway mock state did not become ready: state={:?} workspaces={:?} windows={:?}",
        hub.cached_state(TOPIC_STATE).map(|(_, value)| value),
        hub.cached_state(TOPIC_WORKSPACES).map(|(_, value)| value),
        hub.cached_state(TOPIC_WINDOWS).map(|(_, value)| value),
    );
    mock.wait_event_stream();

    let mut sub = TestClient::connect(server.socket_path());
    sub.handshake();
    sub.sub(&[TOPIC_STATE, TOPIC_WORKSPACES, TOPIC_WINDOWS]);
    let snapshots: Vec<_> = (0..3).map(|_| expect_snapshot(&mut sub)).collect();
    let state_snapshot = snapshots.iter().find(|s| s.topic == TOPIC_STATE).expect("state snapshot");
    let workspaces_snapshot = snapshots
        .iter()
        .find(|s| s.topic == TOPIC_WORKSPACES)
        .expect("workspaces snapshot");
    let windows_snapshot = snapshots
        .iter()
        .find(|s| s.topic == TOPIC_WINDOWS)
        .expect("windows snapshot");
    assert_eq!(state_snapshot.state.get("backend"), Some(&Value::Text("sway".to_owned())));
    assert_eq!(state_snapshot.state.get("isSway"), Some(&Value::Bool(true)));
    assert_eq!(
        state_snapshot.state.get("fullscreenOutputs"),
        Some(&Value::Array(vec![Value::Text("eDP-1".to_owned())]))
    );
    let ws_rows = rows_of(&workspaces_snapshot.state);
    let ws1101 = find_row(ws_rows, "1101");
    assert_eq!(ws1101.get("idx"), Some(&Value::Unsigned(1)));
    assert_eq!(ws1101.get("activeWindowId"), Some(&Value::Text("2101".to_owned())));
    let window_rows = rows_of(&windows_snapshot.state);
    assert_eq!(window_rows.len(), 4);
    let w2102 = find_row(window_rows, "2102");
    assert_eq!(w2102.get("isFullscreen"), Some(&Value::Bool(true)));
    let w2201 = find_row(window_rows, "2201");
    assert_eq!(w2201.get("appId"), Some(&Value::Text("firefox".to_owned())));
    assert_eq!(w2201.get("workspaceId"), Some(&Value::Text("1102".to_owned())));
    let w2301 = find_row(window_rows, "2301");
    assert_eq!(w2301.get("output"), Some(&Value::Text("HDMI-A-1".to_owned())));

    // Push window focus event over the persistent event connection.
    mock.send_event(
        IPC_EVENT_WINDOW,
        &json(r#"{"change":"focus","container":{"id":2102,"name":"Editor","app_id":"helix","pid":112,"focused":true,"fullscreen_mode":1,"urgent":true,"type":"con"}}"#),
    );
    let messages = recv_until(&mut sub, Duration::from_secs(3), |messages| {
        let state = messages.iter().any(|message| {
            matches!(message, Message::Patch(patch)
                if patch.topic == TOPIC_STATE
                    && patch.fields.get("focusedWindowId")
                        == Some(&Value::Text("2102".to_owned())))
        });
        let windows = messages.iter().any(|message| {
            matches!(message, Message::ListDelta(delta)
                if delta.topic == TOPIC_WINDOWS && !delta.ops.is_empty())
        });
        state && windows
    });
    let mut saw_state = false;
    let mut saw_windows = false;
    for message in &messages {
        match message {
            Message::Patch(patch) if patch.topic == TOPIC_STATE => {
                assert_eq!(
                    patch.fields.get("focusedWindowId"),
                    Some(&Value::Text("2102".to_owned()))
                );
                assert_eq!(
                    patch.fields.get("focusedWindowTitle"),
                    Some(&Value::Text("Editor".to_owned()))
                );
                assert_eq!(patch.fields.get("backend"), None);
                saw_state = true;
            }
            Message::ListDelta(delta) if delta.topic == TOPIC_WINDOWS => {
                assert!(!delta.ops.is_empty());
                for op in &delta.ops {
                    match op {
                        ListOp::Patch { key, fields } => {
                            assert!(key == "2101" || key == "2102", "unexpected key {key}");
                            assert_eq!(field_count(fields), 1);
                            assert_patch_only_fields(fields);
                            assert_eq!(
                                fields.get("isFocused"),
                                Some(&Value::Bool(key == "2102"))
                            );
                        }
                        other => panic!("focus switch must only patch, got {other:?}"),
                    }
                }
                assert!(!delta.ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));
                saw_windows = true;
            }
            _ => {}
        }
    }
    assert!(saw_state && saw_windows);

    // Push input event: keyboard layout switch.
    mock.send_event(
        IPC_EVENT_INPUT,
        &json(r#"{"change":"xkb_layout","input":{"type":"keyboard","xkb_active_layout_name":"Chinese","xkb_active_layout_index":1}}"#),
    );
    let input_messages = recv_until(&mut sub, Duration::from_secs(3), |messages| {
        messages.iter().any(|message| {
            matches!(message, Message::Patch(patch)
                if patch.topic == TOPIC_STATE
                    && patch.fields.get("keyboardLayout")
                        == Some(&Value::Text("Chinese".to_owned())))
        })
    });
    let input_patch = input_messages
        .iter()
        .find_map(|message| match message {
            Message::Patch(patch)
                if patch.topic == TOPIC_STATE
                    && patch.fields.get("keyboardLayout").is_some() =>
            {
                Some(patch)
            }
            _ => None,
        })
        .expect("keyboard patch");
    assert_eq!(input_patch.fields.get("keyboardLayout"), Some(&Value::Text("Chinese".to_owned())));
    assert_eq!(input_patch.fields.get("keyboardLayoutIndex"), Some(&Value::Unsigned(1)));
    assert_eq!(input_patch.fields.get("backend"), None);

    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();

    let check_command = |caller: &mut TestClient, mock: &SwayMock, method: &str, args: Value, expected: &str| {
        caller.call_ok(method, args);
        let commands = mock.commands();
        assert_eq!(commands.last().map(String::as_str), Some(expected), "method {method}");
    };

    check_command(
        &mut caller,
        &mock,
        "compositor.focus_window",
        json(r#"{"id":2102}"#),
        "[con_id=2102] focus",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"idx":2}"#),
        "workspace number 2",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"id":"1102"}"#),
        "workspace number 2",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.switch_workspace",
        json(r#"{"name":"web","output":"eDP-1"}"#),
        "workspace web output eDP-1",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.close_window",
        json(r#"{"id":2101}"#),
        "[con_id=2101] kill",
    );
    let unsupported = caller.call_reply("compositor.toggle_overview", empty_args());
    assert!(!unsupported.ok);
    assert!(unsupported
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("not supported"));
    for (method, args) in [
        ("compositor.show_desktop", empty_args()),
        ("compositor.scroll_workspace_content", json(r#"{"direction":1}"#)),
    ] {
        let reply = caller.call_reply(method, args);
        assert!(!reply.ok, "{method} should fail on sway");
        assert!(reply
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("not supported"));
    }
    check_command(
        &mut caller,
        &mock,
        "compositor.power_off_monitors",
        empty_args(),
        "output * dpms off",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.power_on_monitors",
        empty_args(),
        "output * dpms on",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.switch_keyboard_layout",
        json(r#"{"next":true}"#),
        "input type:keyboard xkb_switch_layout next",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.switch_keyboard_layout",
        json(r#"{"index":1}"#),
        "input type:keyboard xkb_switch_layout 1",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.spawn",
        json(r#"{"command":["foot","-e","sh"]}"#),
        "exec foot -e sh",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.action",
        json(r#"{"action":"focus left"}"#),
        "focus left",
    );
    check_command(
        &mut caller,
        &mock,
        "compositor.logout",
        empty_args(),
        "exit",
    );

    let refreshed_outputs = json(
        r#"[
            {"name":"eDP-1","scale":1.5,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}},
            {"name":"HDMI-A-1","scale":1.0,"transform":"normal","current_mode":{"width":1920,"height":1080,"refresh":59940},"rect":{"x":1920,"y":0,"width":1920,"height":1080}}
        ]"#,
    );
    mock.set_outputs(refreshed_outputs);
    caller.call_ok("compositor.refresh_outputs", empty_args());
    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                state
                    .get("displayScales")
                    .and_then(|scales| scales.get("eDP-1"))
                    .and_then(|output| output.get("scale"))
                    == Some(&Value::Float(1.5))
            },
            Duration::from_secs(3),
        ),
        "sway refresh_outputs did not update displayScales"
    );

    compositor.stop();
}

struct NiriMockShared {
    stop: AtomicBool,
    outputs: Mutex<Value>,
    initial_events: Mutex<Vec<String>>,
    actions: Mutex<Vec<Value>>,
    outputs_queries: AtomicUsize,
    event_writer: Mutex<Option<UnixStream>>,
}

struct NiriMock {
    shared: Arc<NiriMockShared>,
    accept_thread: Option<JoinHandle<()>>,
    handlers: Arc<Mutex<Vec<JoinHandle<()>>>>,
    path: PathBuf,
}

impl NiriMock {
    fn start(path: &Path, outputs: Value, initial_events: Vec<String>) -> Self {
        let listener = UnixListener::bind(path).expect("bind niri mock listener");
        listener
            .set_nonblocking(true)
            .expect("set niri mock listener nonblocking");
        let shared = Arc::new(NiriMockShared {
            stop: AtomicBool::new(false),
            outputs: Mutex::new(outputs),
            initial_events: Mutex::new(initial_events),
            actions: Mutex::new(Vec::new()),
            outputs_queries: AtomicUsize::new(0),
            event_writer: Mutex::new(None),
        });
        let handlers = Arc::new(Mutex::new(Vec::new()));
        let accept_shared = shared.clone();
        let accept_handlers = handlers.clone();
        let accept_thread = thread::spawn(move || {
            while !accept_shared.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let connection_shared = accept_shared.clone();
                        let handle = thread::spawn(move || {
                            niri_mock_connection(stream, connection_shared);
                        });
                        accept_handlers.lock().expect("handlers lock").push(handle);
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            shared,
            accept_thread: Some(accept_thread),
            handlers,
            path: path.to_path_buf(),
        }
    }

    fn wait_event_stream(&self) {
        assert!(
            wait_until(
                || self.shared.event_writer.lock().expect("writer lock").is_some(),
                Duration::from_secs(3)
            ),
            "niri event stream did not connect"
        );
    }

    fn set_outputs(&self, outputs: Value) {
        *self.shared.outputs.lock().expect("outputs lock") = outputs;
    }

    fn actions(&self) -> Vec<Value> {
        self.shared.actions.lock().expect("actions lock").clone()
    }

    fn outputs_queries(&self) -> usize {
        self.shared.outputs_queries.load(Ordering::SeqCst)
    }

    fn send_event(&self, line: &str) {
        let mut guard = self.shared.event_writer.lock().expect("writer lock");
        let stream = guard.as_mut().expect("event stream connected");
        stream.write_all(line.as_bytes()).expect("write event");
        stream.write_all(b"\n").expect("write event newline");
        stream.flush().expect("flush event");
    }

    /// 原样写入一段字节：用来拼半行/多行同批到达的场景。
    fn send_raw(&self, bytes: &[u8]) {
        let mut guard = self.shared.event_writer.lock().expect("writer lock");
        let stream = guard.as_mut().expect("event stream connected");
        stream.write_all(bytes).expect("write raw event bytes");
        stream.flush().expect("flush raw event bytes");
    }
}

impl Drop for NiriMock {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(writer) = self.shared.event_writer.lock().expect("writer lock").take() {
            let _ = writer.shutdown(Shutdown::Both);
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let handles: Vec<_> = {
            let mut guard = self.handlers.lock().expect("handlers lock");
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn niri_mock_connection(mut stream: UnixStream, shared: Arc<NiriMockShared>) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed == "\"EventStream\"" {
                    if let Ok(writer) = stream.try_clone() {
                        shared.event_writer.lock().expect("writer lock").replace(writer);
                    }
                    let events = shared.initial_events.lock().expect("events lock").clone();
                    for event in events {
                        if stream.write_all(event.as_bytes()).is_err() {
                            return;
                        }
                        if stream.write_all(b"\n").is_err() {
                            return;
                        }
                    }
                    let _ = stream.flush();
                } else if trimmed == "\"Outputs\"" {
                    shared.outputs_queries.fetch_add(1, Ordering::SeqCst);
                    let value = shared.outputs.lock().expect("outputs lock").clone();
                    let response = format!("{}\n", json::to_string(&value));
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    break;
                } else if let Ok(value) = json::parse(trimmed) {
                    if value.get("Action").is_some() {
                        shared.actions.lock().expect("actions lock").push(value);
                        let _ = stream.write_all(b"{\"Ok\":\"Handled\"}\n");
                        let _ = stream.flush();
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
}

struct SwayMockShared {
    stop: AtomicBool,
    workspaces: Mutex<Value>,
    tree: Mutex<Value>,
    outputs: Mutex<Value>,
    inputs: Mutex<Value>,
    commands: Mutex<Vec<String>>,
    subscriptions: Mutex<Vec<Value>>,
    event_stream: Mutex<Option<UnixStream>>,
}

struct SwayMock {
    shared: Arc<SwayMockShared>,
    accept_thread: Option<JoinHandle<()>>,
    handlers: Arc<Mutex<Vec<JoinHandle<()>>>>,
    path: PathBuf,
}

impl SwayMock {
    fn start(
        path: &Path,
        workspaces: Value,
        tree: Value,
        outputs: Value,
        inputs: Value,
    ) -> Self {
        let listener = UnixListener::bind(path).expect("bind sway mock listener");
        listener
            .set_nonblocking(true)
            .expect("set sway mock listener nonblocking");
        let shared = Arc::new(SwayMockShared {
            stop: AtomicBool::new(false),
            workspaces: Mutex::new(workspaces),
            tree: Mutex::new(tree),
            outputs: Mutex::new(outputs),
            inputs: Mutex::new(inputs),
            commands: Mutex::new(Vec::new()),
            subscriptions: Mutex::new(Vec::new()),
            event_stream: Mutex::new(None),
        });
        let handlers = Arc::new(Mutex::new(Vec::new()));
        let accept_shared = shared.clone();
        let accept_handlers = handlers.clone();
        let accept_thread = thread::spawn(move || {
            while !accept_shared.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let connection_shared = accept_shared.clone();
                        let handle = thread::spawn(move || {
                            sway_mock_connection(stream, connection_shared);
                        });
                        accept_handlers.lock().expect("handlers lock").push(handle);
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            shared,
            accept_thread: Some(accept_thread),
            handlers,
            path: path.to_path_buf(),
        }
    }

    fn wait_event_stream(&self) {
        assert!(
            wait_until(
                || self.shared.event_stream.lock().expect("event stream lock").is_some(),
                Duration::from_secs(3)
            ),
            "sway event stream did not connect"
        );
    }

    fn set_outputs(&self, outputs: Value) {
        *self.shared.outputs.lock().expect("outputs lock") = outputs;
    }

    fn commands(&self) -> Vec<String> {
        self.shared.commands.lock().expect("commands lock").clone()
    }

    fn send_event(&self, kind: u32, payload: &Value) {
        let frame = sway::encode_json_frame(kind, payload).expect("encode sway event");
        let mut guard = self.shared.event_stream.lock().expect("event stream lock");
        let stream = guard.as_mut().expect("event stream connected");
        stream.write_all(&frame).expect("write sway event");
        stream.flush().expect("flush sway event");
    }

    /// 原样写入一段字节：用来拼半帧/多帧同批到达的场景。
    fn send_raw(&self, bytes: &[u8]) {
        let mut guard = self.shared.event_stream.lock().expect("event stream lock");
        let stream = guard.as_mut().expect("event stream connected");
        stream.write_all(bytes).expect("write raw sway event bytes");
        stream.flush().expect("flush raw sway event bytes");
    }
}

impl Drop for SwayMock {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(stream) = self.shared.event_stream.lock().expect("event stream lock").take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let handles: Vec<_> = {
            let mut guard = self.handlers.lock().expect("handlers lock");
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn try_take_mock_frame(buffer: &mut Vec<u8>) -> Option<(u32, Vec<u8>)> {
    if buffer.len() < 14 {
        return None;
    }
    if &buffer[..6] != b"i3-ipc" {
        buffer.clear();
        return None;
    }
    let length = u32::from_le_bytes([buffer[6], buffer[7], buffer[8], buffer[9]]) as usize;
    let kind = u32::from_le_bytes([buffer[10], buffer[11], buffer[12], buffer[13]]);
    let total = 14usize.checked_add(length)?;
    if buffer.len() < total {
        return None;
    }
    let payload = buffer[14..total].to_vec();
    buffer.drain(..total);
    Some((kind, payload))
}

fn sway_mock_connection(mut stream: UnixStream, shared: Arc<SwayMockShared>) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        while let Some((kind, payload)) = try_take_mock_frame(&mut buffer) {
            if kind == IPC_SUBSCRIBE {
                let text = String::from_utf8_lossy(&payload).into_owned();
                if let Ok(value) = json::parse(text.trim()) {
                    shared.subscriptions.lock().expect("subscriptions lock").push(value);
                }
                let reply = sway::encode_json_frame(
                    kind,
                    &json(r#"{"success":true}"#),
                )
                .expect("encode subscribe reply");
                if stream.write_all(&reply).is_err() || stream.flush().is_err() {
                    break;
                }
                if let Ok(clone) = stream.try_clone() {
                    shared.event_stream.lock().expect("event stream lock").replace(clone);
                }
            } else {
                let reply_value = match kind {
                    IPC_GET_WORKSPACES => shared.workspaces.lock().expect("workspaces lock").clone(),
                    IPC_GET_TREE => shared.tree.lock().expect("tree lock").clone(),
                    IPC_GET_OUTPUTS => shared.outputs.lock().expect("outputs lock").clone(),
                    IPC_GET_INPUTS => shared.inputs.lock().expect("inputs lock").clone(),
                    IPC_RUN_COMMAND => {
                        shared
                            .commands
                            .lock()
                            .expect("commands lock")
                            .push(String::from_utf8_lossy(&payload).into_owned());
                        json(r#"[{"success":true}]"#)
                    }
                    _ => json(r#"{"success":false,"error":"unsupported"}"#),
                };
                let reply = sway::encode_json_frame(kind, &reply_value)
                    .expect("encode command reply");
                if stream.write_all(&reply).is_err() || stream.flush().is_err() {
                    break;
                }
            }
        }
    }
}

/// 空闲的 niri 工作线程必须阻塞在 poll 上：控制命令立刻唤醒它、停机不卡住，
/// 半行与同批到达的多行事件都不能丢。
#[test]
fn niri_worker_wakes_on_command_and_keeps_buffered_events() {
    let dir = TempDir::new("niri-wake");
    let socket_path = dir.path().join("niri.sock");
    let outputs = json(
        r#"{"eDP-1":{"name":"eDP-1","logical":{"x":0,"y":0,"width":1280,"height":720,"scale":1.0,"transform":"Normal"},"modes":[{"width":2560,"height":1440,"refresh_rate":60000}],"current_mode":0}}"#,
    );
    let initial_events = vec![
        r#"{"WorkspacesChanged":{"workspaces":[{"id":1,"idx":1,"name":"one","output":"eDP-1","is_urgent":false,"is_active":true,"is_focused":true,"active_window_id":10}]}}"#.to_owned(),
        format!(
            r#"{{"WindowsChanged":{{"windows":[{},{}]}}}}"#,
            niri_window_json(&NiriWindow {
                id: 10,
                title: "Terminal",
                app_id: "foot",
                pid: 4242,
                workspace_id: 1,
                is_focused: true,
                ..Default::default()
            }),
            niri_window_json(&NiriWindow {
                id: 11,
                title: "Editor",
                app_id: "helix",
                pid: 4243,
                workspace_id: 1,
                pos_x: 1,
                ..Default::default()
            }),
        ),
        r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["us","cn"],"current_idx":0}}}"#.to_owned(),
    ];
    let mock = NiriMock::start(&socket_path, outputs, initial_events);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let mut compositor = compositor::start_with_paths(
        hub.clone(),
        CompositorPaths {
            niri_socket: Some(socket_path.clone()),
            sway_socket: None,
        },
    );
    let server = RunningServer::start(hub.clone(), false, 128);
    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();
    assert!(
        wait_until(
            || cached_value(&hub, TOPIC_STATE).get("focusedWindowId")
                == Some(&Value::Text("10".to_owned())),
            Duration::from_secs(3),
        ),
        "niri mock state did not become ready"
    );
    mock.wait_event_stream();

    // 空闲态：refresh_outputs 必须靠唤醒 fd 立刻被处理（旧实现要等 50ms 读超时）。
    mock.set_outputs(json(
        r#"{"eDP-1":{"name":"eDP-1","logical":{"x":0,"y":0,"width":1280,"height":720,"scale":1.5,"transform":"Normal"},"modes":[{"width":2560,"height":1440,"refresh_rate":60000}],"current_mode":0}}"#,
    ));
    let started = Instant::now();
    caller.call_ok("compositor.refresh_outputs", empty_args());
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "idle worker was not woken for refresh_outputs: {:?}",
        started.elapsed()
    );
    assert!(
        wait_until(
            || cached_value(&hub, TOPIC_STATE)
                .get("displayScales")
                .and_then(|scales| scales.get("eDP-1"))
                .and_then(|output| output.get("scale"))
                == Some(&Value::Float(1.5)),
            Duration::from_secs(3),
        ),
        "refresh_outputs did not update displayScales"
    );

    // 半行先到，线程读完半行后继续阻塞；随后剩余半行与两条新事件同批到达。
    mock.send_raw(br#"{"WindowFocusChanged":{"id":1"#);
    thread::sleep(Duration::from_millis(120));
    mock.send_raw(
        b"1}}\n{\"OverviewOpenedOrClosed\":{\"is_open\":true}}\n{\"KeyboardLayoutSwitched\":{\"idx\":1}}\n",
    );
    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                state.get("focusedWindowId") == Some(&Value::Text("11".to_owned()))
                    && state.get("overviewActive") == Some(&Value::Bool(true))
                    && state.get("keyboardLayout") == Some(&Value::Text("cn".to_owned()))
            },
            Duration::from_secs(3),
        ),
        "buffered niri events were lost: {:?}",
        hub.cached_state(TOPIC_STATE).map(|(_, value)| value)
    );

    // 停机必须靠唤醒 fd 立即结束，不等下一个合成器事件。
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let joiner = thread::spawn(move || {
        compositor.stop();
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("compositor.stop() must wake the idle worker");
    joiner.join().expect("joiner thread");
}

/// 空闲的 sway 工作线程同样要阻塞在 poll 上，并且半帧与同批到达的多帧不能丢。
#[test]
fn sway_worker_wakes_on_command_and_keeps_buffered_frames() {
    let dir = TempDir::new("sway-wake");
    let socket_path = dir.path().join("sway.sock");
    let workspaces = json(
        r#"[
            {"id":1101,"num":1,"name":"1","output":"eDP-1","visible":true,"focused":true,"urgent":false},
            {"id":1102,"num":2,"name":"web","output":"eDP-1","visible":false,"focused":false,"urgent":false}
        ]"#,
    );
    let tree = json(
        r#"{
            "id":1,"type":"root","name":"root","nodes":[
                {"id":2,"type":"output","name":"eDP-1","nodes":[
                    {"id":1101,"type":"workspace","num":1,"name":"1","output":"eDP-1","nodes":[
                        {"id":2101,"type":"con","name":"Terminal","app_id":"foot","pid":111,"focused":true,"fullscreen_mode":0,"urgent":false},
                        {"id":2102,"type":"con","name":"Editor","app_id":"helix","pid":112,"focused":false,"fullscreen_mode":0,"urgent":false}
                    ]},
                    {"id":1102,"type":"workspace","num":2,"name":"web","output":"eDP-1","nodes":[]}
                ]}
            ]
        }"#,
    );
    let outputs = json(
        r#"[{"name":"eDP-1","scale":2.0,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}}]"#,
    );
    let inputs = json(
        r#"[{"type":"keyboard","xkb_layout_names":["English (US)","Chinese"],"xkb_active_layout_index":0,"xkb_active_layout_name":"English (US)"}]"#,
    );
    let mock = SwayMock::start(&socket_path, workspaces, tree, outputs, inputs);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let mut compositor = compositor::start_with_paths(
        hub.clone(),
        CompositorPaths {
            niri_socket: None,
            sway_socket: Some(socket_path.clone()),
        },
    );
    let server = RunningServer::start(hub.clone(), false, 128);
    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();
    assert!(
        wait_until(
            || cached_value(&hub, TOPIC_STATE).get("focusedWindowId")
                == Some(&Value::Text("2101".to_owned())),
            Duration::from_secs(3),
        ),
        "sway mock state did not become ready"
    );
    mock.wait_event_stream();

    // 空闲态：refresh_outputs 必须立刻被唤醒处理。
    mock.set_outputs(json(
        r#"[{"name":"eDP-1","scale":1.5,"transform":"normal","current_mode":{"width":3840,"height":2160,"refresh":60000},"rect":{"x":0,"y":0,"width":1920,"height":1080}}]"#,
    ));
    let started = Instant::now();
    caller.call_ok("compositor.refresh_outputs", empty_args());
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "idle worker was not woken for refresh_outputs: {:?}",
        started.elapsed()
    );
    assert!(
        wait_until(
            || cached_value(&hub, TOPIC_STATE)
                .get("displayScales")
                .and_then(|scales| scales.get("eDP-1"))
                .and_then(|output| output.get("scale"))
                == Some(&Value::Float(1.5)),
            Duration::from_secs(3),
        ),
        "refresh_outputs did not update displayScales"
    );

    // 焦点帧先到一半，剩下的半帧与键盘布局帧同批到达。
    let focus = sway::encode_json_frame(
        IPC_EVENT_WINDOW,
        &json(r#"{"change":"focus","container":{"id":2102,"name":"Editor","app_id":"helix","pid":112,"focused":true,"fullscreen_mode":0,"urgent":false,"type":"con"}}"#),
    )
    .expect("encode focus frame");
    let layout = sway::encode_json_frame(
        IPC_EVENT_INPUT,
        &json(r#"{"change":"xkb_layout","input":{"type":"keyboard","xkb_active_layout_name":"Chinese","xkb_active_layout_index":1}}"#),
    )
    .expect("encode layout frame");
    mock.send_raw(&focus[..10]);
    thread::sleep(Duration::from_millis(120));
    let mut rest = focus[10..].to_vec();
    rest.extend_from_slice(&layout);
    mock.send_raw(&rest);
    assert!(
        wait_until(
            || {
                let state = cached_value(&hub, TOPIC_STATE);
                state.get("focusedWindowId") == Some(&Value::Text("2102".to_owned()))
                    && state.get("keyboardLayout") == Some(&Value::Text("Chinese".to_owned()))
            },
            Duration::from_secs(3),
        ),
        "buffered sway events were lost: {:?}",
        hub.cached_state(TOPIC_STATE).map(|(_, value)| value)
    );

    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let joiner = thread::spawn(move || {
        compositor.stop();
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("compositor.stop() must wake the idle worker");
    joiner.join().expect("joiner thread");
}

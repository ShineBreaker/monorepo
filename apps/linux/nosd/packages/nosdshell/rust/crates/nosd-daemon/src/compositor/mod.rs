//! 原生合成器后端（Niri + Sway）：状态机、增量发布与 RPC 适配。

pub mod model;
pub mod niri;
pub mod sway;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_protocol::{Call, ListOp, Reply, Value};

use crate::hub::{Hub, SharedHub};
use crate::rpc::{error_reply, ok_reply};

pub use model::{
    CompositorState, OutputInfo, RowId, RowModel, WindowRow, WorkspaceRow, TOPIC_STATE,
    TOPIC_WINDOWS, TOPIC_WORKSPACES,
};
pub use niri::NiriMachine;
pub use sway::SwayMachine;

const INITIAL_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_millis(2000);
const SWAY_EVENTS: [&str; 4] = ["workspace", "window", "output", "input"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    Niri,
    Sway,
    None,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Niri => "niri",
            Self::Sway => "sway",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompositorPaths {
    pub niri_socket: Option<PathBuf>,
    pub sway_socket: Option<PathBuf>,
}

impl CompositorPaths {
    pub fn from_env() -> Self {
        let read = |key: &str| {
            std::env::var_os(key)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            niri_socket: read("NIRI_SOCKET"),
            sway_socket: read("SWAYSOCK"),
        }
    }

    pub fn detect_backend(&self) -> BackendKind {
        if self.niri_socket.is_some() {
            BackendKind::Niri
        } else if self.sway_socket.is_some() {
            BackendKind::Sway
        } else {
            BackendKind::None
        }
    }
}

#[derive(Clone, Debug, Default)]
struct CompositorSnapshot {
    state: CompositorState,
    workspaces: Vec<WorkspaceRow>,
    windows: Vec<WindowRow>,
}

struct Publisher {
    hub: SharedHub,
    rev: u64,
    state: Option<CompositorState>,
    previous_workspaces: Vec<WorkspaceRow>,
    previous_windows: Vec<WindowRow>,
    published_workspaces: bool,
    published_windows: bool,
    cache: Arc<Mutex<CompositorSnapshot>>,
}

impl Publisher {
    fn new(hub: SharedHub, cache: Arc<Mutex<CompositorSnapshot>>) -> Self {
        Self {
            hub,
            rev: 0,
            state: None,
            previous_workspaces: Vec::new(),
            previous_windows: Vec::new(),
            published_workspaces: false,
            published_windows: false,
            cache,
        }
    }

    fn publish(
        &mut self,
        state: &CompositorState,
        workspaces: &[WorkspaceRow],
        windows: &[WindowRow],
    ) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.state = state.clone();
            cache.workspaces = workspaces.to_vec();
            cache.windows = windows.to_vec();
        }

        let state_fields = match &self.state {
            None => Some(state.to_value()),
            Some(previous) => state.changed_fields(previous),
        };
        if let Some(fields) = state_fields {
            self.rev += 1;
            let _ = self.hub.publish_patch(TOPIC_STATE, self.rev, fields);
            self.state = Some(state.clone());
        }

        let workspace_ops: Vec<ListOp> = model::diff_rows(&self.previous_workspaces, workspaces);
        if !workspace_ops.is_empty() || !self.published_workspaces {
            self.rev += 1;
            let _ = self
                .hub
                .publish_list_delta(TOPIC_WORKSPACES, self.rev, workspace_ops);
            self.previous_workspaces = workspaces.to_vec();
            self.published_workspaces = true;
        }

        let window_ops: Vec<ListOp> = model::diff_rows(&self.previous_windows, windows);
        if !window_ops.is_empty() || !self.published_windows {
            self.rev += 1;
            let _ = self
                .hub
                .publish_list_delta(TOPIC_WINDOWS, self.rev, window_ops);
            self.previous_windows = windows.to_vec();
            self.published_windows = true;
        }
    }
}

enum BackendCommand {
    RefreshOutputs { reply: SyncSender<Result<(), String>> },
}

struct Runtime {
    backend: BackendKind,
    niri_socket: Option<PathBuf>,
    sway: Option<Arc<sway::SwayClient>>,
    cache: Arc<Mutex<CompositorSnapshot>>,
    command_tx: Mutex<Sender<BackendCommand>>,
}

pub struct CompositorHandle {
    backend: BackendKind,
    stop_flag: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl CompositorHandle {
    pub fn backend(&self) -> BackendKind {
        self.backend
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for CompositorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(hub: SharedHub) -> CompositorHandle {
    start_with_paths(hub, CompositorPaths::from_env())
}

pub fn start_with_paths(hub: SharedHub, paths: CompositorPaths) -> CompositorHandle {
    let backend = paths.detect_backend();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let cache = Arc::new(Mutex::new(CompositorSnapshot {
        state: CompositorState::for_backend(backend.as_str()),
        workspaces: Vec::new(),
        windows: Vec::new(),
    }));
    let (command_tx, command_rx) = mpsc::channel::<BackendCommand>();

    let niri_socket = if backend == BackendKind::Niri {
        paths.niri_socket.clone()
    } else {
        None
    };
    let sway_socket = if backend == BackendKind::Sway {
        paths.sway_socket.clone()
    } else {
        None
    };
    let sway_client = sway_socket.clone().map(|path| Arc::new(sway::SwayClient::new(path)));

    let runtime = Arc::new(Runtime {
        backend,
        niri_socket: niri_socket.clone(),
        sway: sway_client.clone(),
        cache: cache.clone(),
        command_tx: Mutex::new(command_tx),
    });
    register_rpc(&hub, runtime);

    let mut publisher = Publisher::new(hub, cache);
    let mut join = None;

    match backend {
        BackendKind::None => {
            publisher.publish(&CompositorState::for_backend("none"), &[], &[]);
            drop(command_rx);
        }
        BackendKind::Niri => {
            let path = niri_socket.expect("niri backend requires socket path");
            let machine = NiriMachine::new();
            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
            let thread_stop = stop_flag.clone();
            let spawn = thread::Builder::new()
                .name("nosd-compositor-niri".to_owned())
                .spawn(move || run_niri(path, thread_stop, command_rx, publisher, machine));
            join = Some(spawn.expect("spawn niri compositor worker"));
        }
        BackendKind::Sway => {
            let path = sway_socket.expect("sway backend requires socket path");
            let client = sway_client.expect("sway backend requires client");
            let machine = SwayMachine::new();
            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
            let thread_stop = stop_flag.clone();
            let spawn = thread::Builder::new()
                .name("nosd-compositor-sway".to_owned())
                .spawn(move || run_sway(path, thread_stop, command_rx, publisher, machine, client));
            join = Some(spawn.expect("spawn sway compositor worker"));
        }
    }

    CompositorHandle {
        backend,
        stop_flag,
        join,
    }
}

fn drain_niri_commands(
    path: &std::path::Path,
    machine: &mut NiriMachine,
    publisher: &mut Publisher,
    rx: &Receiver<BackendCommand>,
) {
    loop {
        match rx.try_recv() {
            Ok(BackendCommand::RefreshOutputs { reply }) => {
                let result = niri::query_outputs(path).map(|outputs| {
                    machine.apply_outputs(&outputs);
                    publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                });
                let _ = reply.send(result);
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
}

fn run_niri(
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<BackendCommand>,
    mut publisher: Publisher,
    mut machine: NiriMachine,
) {
    let mut backoff = INITIAL_BACKOFF;
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        drain_niri_commands(&path, &mut machine, &mut publisher, &rx);

        match niri::connect_event_stream(&path) {
            Ok(mut stream) => {
                let connected_at = Instant::now();
                let mut healthy = false;
                if let Ok(outputs) = niri::query_outputs(&path) {
                    machine.apply_outputs(&outputs);
                    publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                }
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    drain_niri_commands(&path, &mut machine, &mut publisher, &rx);
                    if machine.take_outputs_refresh() {
                        if let Ok(outputs) = niri::query_outputs(&path) {
                            machine.apply_outputs(&outputs);
                            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                        }
                    }
                    match stream.next_lines() {
                        niri::NiriReadOutcome::Lines(lines) => {
                            healthy = true;
                            for line in lines {
                                if machine.apply_event_json(&line).is_ok() {
                                    publisher.publish(
                                        machine.state(),
                                        machine.workspaces(),
                                        machine.windows(),
                                    );
                                }
                            }
                        }
                        niri::NiriReadOutcome::Timeout => {}
                        niri::NiriReadOutcome::Eof | niri::NiriReadOutcome::Error(_) => break,
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if healthy || connected_at.elapsed() >= Duration::from_secs(1) {
                    backoff = INITIAL_BACKOFF;
                }
                let deadline = Instant::now() + backoff;
                while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                    drain_niri_commands(&path, &mut machine, &mut publisher, &rx);
                    thread::sleep(Duration::from_millis(10));
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
            Err(_) => {
                let deadline = Instant::now() + backoff;
                while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                    drain_niri_commands(&path, &mut machine, &mut publisher, &rx);
                    thread::sleep(Duration::from_millis(10));
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

fn apply_sway_responses(client: &sway::SwayClient, machine: &mut SwayMachine) {
    if let Ok(workspaces) = client.query_value(sway::IPC_GET_WORKSPACES) {
        machine.apply_workspaces(&workspaces);
    }
    if let Ok(tree) = client.query_value(sway::IPC_GET_TREE) {
        machine.apply_tree(&tree);
    }
    if let Ok(outputs) = client.query_value(sway::IPC_GET_OUTPUTS) {
        machine.apply_outputs(&outputs);
    }
    if let Ok(inputs) = client.query_value(sway::IPC_GET_INPUTS) {
        machine.apply_inputs(&inputs);
    }
}

fn drain_sway_commands(
    machine: &mut SwayMachine,
    publisher: &mut Publisher,
    rx: &Receiver<BackendCommand>,
    client: &sway::SwayClient,
) {
    loop {
        match rx.try_recv() {
            Ok(BackendCommand::RefreshOutputs { reply }) => {
                let result = client.query_value(sway::IPC_GET_OUTPUTS).map(|outputs| {
                    machine.apply_outputs(&outputs);
                    publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                });
                let _ = reply.send(result);
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
}

fn run_sway(
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<BackendCommand>,
    mut publisher: Publisher,
    mut machine: SwayMachine,
    client: Arc<sway::SwayClient>,
) {
    let mut backoff = INITIAL_BACKOFF;
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        drain_sway_commands(&mut machine, &mut publisher, &rx, &client);

        match sway::connect_event_stream(&path, &SWAY_EVENTS) {
            Ok(mut stream) => {
                let connected_at = Instant::now();
                let mut healthy = false;
                apply_sway_responses(&client, &mut machine);
                publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    drain_sway_commands(&mut machine, &mut publisher, &rx, &client);
                    if machine.take_outputs_refresh() {
                        if let Ok(outputs) = client.query_value(sway::IPC_GET_OUTPUTS) {
                            machine.apply_outputs(&outputs);
                        }
                    }
                    match stream.next_events() {
                        sway::SwayEventOutcome::Events(events) => {
                            healthy = true;
                            for (kind, payload) in events {
                                let Some(event) = sway::event_name(kind) else {
                                    continue;
                                };
                                machine.apply_event(event, &payload);
                                if event == "window" {
                                    let change = payload.as_str("change").unwrap_or_default();
                                    if change == "new" || change == "move" {
                                        apply_sway_responses(&client, &mut machine);
                                    }
                                } else if event == "output" && machine.take_outputs_refresh() {
                                    if let Ok(outputs) = client.query_value(sway::IPC_GET_OUTPUTS) {
                                        machine.apply_outputs(&outputs);
                                    }
                                }
                                publisher.publish(
                                    machine.state(),
                                    machine.workspaces(),
                                    machine.windows(),
                                );
                            }
                        }
                        sway::SwayEventOutcome::Timeout => {}
                        sway::SwayEventOutcome::Eof | sway::SwayEventOutcome::Error(_) => break,
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if healthy || connected_at.elapsed() >= Duration::from_secs(1) {
                    backoff = INITIAL_BACKOFF;
                }
                let deadline = Instant::now() + backoff;
                while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                    drain_sway_commands(&mut machine, &mut publisher, &rx, &client);
                    thread::sleep(Duration::from_millis(10));
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
            Err(_) => {
                let deadline = Instant::now() + backoff;
                while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                    drain_sway_commands(&mut machine, &mut publisher, &rx, &client);
                    thread::sleep(Duration::from_millis(10));
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

fn parse_u64_arg(value: &Value, key: &str) -> Result<u64, String> {
    match value {
        Value::Text(text) => text
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("argument {key} must be an unsigned integer or numeric string")),
        other => match other {
            Value::Unsigned(number) => Ok(*number),
            _ => Err(format!("argument {key} must be an unsigned integer")),
        },
    }
}

fn key_from_value(value: &Value) -> Option<String> {
    match value {
        Value::Unsigned(number) => Some(number.to_string()),
        Value::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn ok_result() -> Value {
    Value::object([("ok", Value::Bool(true))])
}

fn args_map(call: &Call) -> Result<&Value, String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(&call.args)
    } else {
        Err("args must be a map".to_owned())
    }
}

fn require_backend(runtime: &Runtime, wanted: BackendKind) -> Result<(), String> {
    if runtime.backend == wanted {
        Ok(())
    } else if runtime.backend == BackendKind::None {
        Err("no compositor backend available".to_owned())
    } else {
        Err(format!(
            "RPC is not supported on {} backend",
            runtime.backend.as_str()
        ))
    }
}

fn request_refresh_outputs(runtime: &Runtime) -> Result<(), String> {
    if runtime.backend == BackendKind::None {
        return Err("no compositor backend available".to_owned());
    }
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    {
        let sender = runtime
            .command_tx
            .lock()
            .map_err(|_| "compositor command lock poisoned".to_owned())?;
        sender
            .send(BackendCommand::RefreshOutputs { reply: reply_tx })
            .map_err(|_| "compositor worker is not running".to_owned())?;
    }
    reply_rx
        .recv_timeout(Duration::from_secs(3))
        .map_err(|_| "compositor worker did not reply in time".to_owned())?
}

fn niri_action(runtime: &Runtime, request: &Value) -> Result<(), String> {
    if runtime.backend != BackendKind::Niri {
        return require_backend(runtime, BackendKind::Niri);
    }
    let path = runtime
        .niri_socket
        .as_ref()
        .ok_or_else(|| "niri socket path missing".to_owned())?;
    niri::send_action(path, request)
}

fn sway_command(runtime: &Runtime, command: &str) -> Result<(), String> {
    if runtime.backend != BackendKind::Sway {
        return require_backend(runtime, BackendKind::Sway);
    }
    let client = runtime
        .sway
        .as_ref()
        .ok_or_else(|| "sway client missing".to_owned())?;
    client.run_command(command)
}

fn resolve_sway_workspace_args(
    runtime: &Runtime,
    args: &Value,
) -> Result<(Option<u64>, Option<String>, Option<String>), String> {
    let idx = match args.get("idx").filter(|value| !matches!(value, Value::Null)) {
        Some(value) => Some(parse_u64_arg(value, "idx")?),
        None => None,
    };
    let name = match args.get("name").filter(|value| !matches!(value, Value::Null)) {
        Some(Value::Text(text)) => Some(text.clone()),
        Some(_) => return Err("argument name must be text".to_owned()),
        None => None,
    };
    let output = match args
        .get("output")
        .filter(|value| !matches!(value, Value::Null))
    {
        Some(Value::Text(text)) => Some(text.clone()),
        Some(_) => return Err("argument output must be text".to_owned()),
        None => None,
    };

    if idx.is_some() || name.as_deref().map(|text| !text.is_empty()).unwrap_or(false) {
        return Ok((idx, name, output));
    }

    let Some(id_value) = args.get("id").filter(|value| !matches!(value, Value::Null)) else {
        return Err("switch_workspace requires id, idx, or name".to_owned());
    };
    let id_key = key_from_value(id_value)
        .ok_or_else(|| "argument id must be an unsigned integer or string".to_owned())?;
    let snapshot = runtime
        .cache
        .lock()
        .map_err(|_| "compositor state lock poisoned".to_owned())?;
    let row = snapshot
        .workspaces
        .iter()
        .find(|row| row.id.key() == id_key)
        .ok_or_else(|| format!("unknown workspace id: {id_key}"))?;
    let resolved_idx = if row.idx > 0 { Some(row.idx) } else { None };
    let resolved_name = if resolved_idx.is_some() {
        None
    } else if row.name.is_empty() {
        None
    } else {
        Some(row.name.clone())
    };
    if resolved_idx.is_none() && resolved_name.is_none() {
        return Err(format!("workspace {id_key} has no index or name"));
    }
    Ok((resolved_idx, resolved_name, output))
}

fn handle_switch_workspace(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::switch_workspace_action(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let (idx, name, output) = resolve_sway_workspace_args(runtime, args)?;
                let command =
                    sway::switch_workspace_command(idx, name.as_deref(), output.as_deref())?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => {
                return Err("no compositor backend available".to_owned());
            }
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_focus_window(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::focus_window_action(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = sway::focus_window_command(args)?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_close_window(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::close_window_action(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = sway::close_window_command(args)?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_toggle_overview(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        match runtime.backend {
            BackendKind::Niri => {
                niri_action(runtime, &niri::toggle_overview_action())?;
            }
            BackendKind::Sway => {
                return Err("compositor.toggle_overview is not supported on sway".to_owned());
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_switch_keyboard_layout(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::switch_keyboard_layout_action(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = sway::switch_keyboard_layout_command(args)?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_action(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::action_request(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = sway::action_command(args)?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_logout(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        match runtime.backend {
            BackendKind::Niri => {
                niri_action(runtime, &niri::logout_action())?;
            }
            BackendKind::Sway => {
                sway_command(runtime, sway::logout_command())?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_spawn(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        match runtime.backend {
            BackendKind::Niri => {
                let request = niri::spawn_action(args)?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = sway::spawn_command(args)?;
                sway_command(runtime, &command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_show_desktop(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        match runtime.backend {
            BackendKind::Niri => {
                niri_action(runtime, &niri::toggle_overview_action())?;
            }
            BackendKind::Sway => {
                return Err("compositor.show_desktop is not supported on sway".to_owned());
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_scroll_workspace_content(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        let args = args_map(call)?;
        let direction = args
            .get("direction")
            .and_then(model::value_to_i64)
            .ok_or_else(|| "argument direction must be an integer".to_owned())?;
        match runtime.backend {
            BackendKind::Niri => {
                let action = if direction < 0 {
                    "focus-column-left"
                } else {
                    "focus-column-right"
                };
                let request = niri::action_request(&Value::object([(
                    "action",
                    Value::Text(action.to_owned()),
                )]))?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                return Err(
                    "compositor.scroll_workspace_content is not supported on sway".to_owned(),
                );
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_power_monitors(runtime: &Runtime, call: &Call, on: bool) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        match runtime.backend {
            BackendKind::Niri => {
                let action = if on {
                    "power-on-monitors"
                } else {
                    "power-off-monitors"
                };
                let request = niri::action_request(&Value::object([(
                    "action",
                    Value::Text(action.to_owned()),
                )]))?;
                niri_action(runtime, &request)?;
            }
            BackendKind::Sway => {
                let command = if on {
                    "output * dpms on"
                } else {
                    "output * dpms off"
                };
                sway_command(runtime, command)?;
            }
            BackendKind::None => return Err("no compositor backend available".to_owned()),
        }
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_system_command(call: &Call, command: &str) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        Command::new("sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("failed to spawn session command: {err}"))?;
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn handle_refresh_outputs(runtime: &Runtime, call: &Call) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        request_refresh_outputs(runtime)?;
        Ok(ok_result())
    })();
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn register_rpc(hub: &Hub, runtime: Arc<Runtime>) {
    hub.register_rpc("compositor.switch_workspace", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_switch_workspace(&runtime, call)
    });
    hub.register_rpc("compositor.focus_window", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_focus_window(&runtime, call)
    });
    hub.register_rpc("compositor.close_window", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_close_window(&runtime, call)
    });
    hub.register_rpc("compositor.toggle_overview", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_toggle_overview(&runtime, call)
    });
    hub.register_rpc("compositor.switch_keyboard_layout", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_switch_keyboard_layout(&runtime, call)
        }
    });
    hub.register_rpc("compositor.action", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_action(&runtime, call)
    });
    hub.register_rpc("compositor.logout", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_logout(&runtime, call)
    });
    hub.register_rpc("compositor.refresh_outputs", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_refresh_outputs(&runtime, call)
    });
    hub.register_rpc("compositor.spawn", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_spawn(&runtime, call)
    });
    hub.register_rpc("compositor.show_desktop", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_show_desktop(&runtime, call)
    });
    hub.register_rpc("compositor.scroll_workspace_content", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_scroll_workspace_content(&runtime, call)
        }
    });
    hub.register_rpc("compositor.power_off_monitors", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_power_monitors(&runtime, call, false)
    });
    hub.register_rpc("compositor.power_on_monitors", {
        let runtime = runtime.clone();
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| handle_power_monitors(&runtime, call, true)
    });
    hub.register_rpc("compositor.shutdown", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(call, "systemctl poweroff || loginctl poweroff")
        }
    });
    hub.register_rpc("compositor.reboot", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(call, "systemctl reboot || loginctl reboot")
        }
    });
    hub.register_rpc("compositor.suspend", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(call, "systemctl suspend || loginctl suspend")
        }
    });
    hub.register_rpc("compositor.hibernate", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(call, "systemctl hibernate || loginctl hibernate")
        }
    });
    hub.register_rpc("compositor.userspace_reboot", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(call, "systemctl soft-reboot")
        }
    });
    hub.register_rpc("compositor.reboot_to_uefi", {
        move |call: &Call, _ctx: &crate::rpc::RpcContext<'_>| {
            handle_system_command(
                call,
                "systemctl reboot --firmware-setup || loginctl reboot --firmware-setup",
            )
        }
    });
}

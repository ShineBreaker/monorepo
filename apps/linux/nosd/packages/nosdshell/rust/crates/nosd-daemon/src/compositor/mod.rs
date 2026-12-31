//! 原生合成器后端（Niri + Sway）：状态机、增量发布与 RPC 适配。

pub mod model;
pub mod niri;
pub mod sway;

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_protocol::{Call, ListOp, Reply, Value};
use rustix::event::{eventfd, poll, EventfdFlags, Nsecs, PollFd, PollFlags, Secs, Timespec};
use rustix::io::Errno;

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

/// 合成器工作线程的唤醒 fd（eventfd）。
///
/// 阻塞在 `poll` 上的工作线程只在这条 fd 被写入时醒来：停机与
/// `compositor.refresh_outputs` 都在把消息交出去之后写它，所以线程既能完全
/// 阻塞（没有事件时零唤醒），也能立即响应控制命令。
struct Waker {
    fd: OwnedFd,
}

impl Waker {
    fn new() -> rustix::io::Result<Self> {
        eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).map(|fd| Self { fd })
    }

    /// 非阻塞写入（连写 1 次），任何线程都可调用。
    fn wake(&self) {
        let _ = rustix::io::write(&self.fd, &1u64.to_ne_bytes());
    }

    /// 清空唤醒计数：必须在读取控制命令之前调用，避免漏掉先发命令后写 fd 的唤醒。
    fn drain(&self) {
        let mut counter = [0u8; 8];
        // NONBLOCK：没有待处理唤醒时立刻返回 EAGAIN。
        while rustix::io::read(&self.fd, &mut counter).is_ok() {}
    }
}

fn timespec_from(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: duration.as_secs() as Secs,
        tv_nsec: duration.subsec_nanos() as Nsecs,
    }
}

/// 阻塞等待 `fds` 就绪或 `deadline` 到期；`deadline` 为 None 时无限等待。
///
/// 信号打断（EINTR）按剩余时间重试。返回 false 表示 poll 永久失败或截止时间
/// 已到，调用方应按"没有新事件"处理，不得据此轮询。
fn poll_until(fds: &mut [PollFd<'_>], deadline: Option<Instant>) -> bool {
    loop {
        let timeout = match deadline {
            None => None,
            Some(at) => match at.checked_duration_since(Instant::now()) {
                Some(remaining) if !remaining.is_zero() => Some(timespec_from(remaining)),
                _ => return true,
            },
        };
        match poll(fds, timeout.as_ref()) {
            Ok(_) => return true,
            Err(Errno::INTR) => continue,
            Err(_) => return false,
        }
    }
}

/// 断线后的退避等待：阻塞到 `deadline` 为止，期间被控制唤醒时仍然及时服务，
/// 不做短间隔轮询。
fn backoff_wait(waker: &Waker, stop: &AtomicBool, deadline: Instant, mut service: impl FnMut()) {
    loop {
        service();
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let remaining = match deadline.checked_duration_since(Instant::now()) {
            Some(remaining) if !remaining.is_zero() => remaining,
            _ => return,
        };
        let timeout = timespec_from(remaining);
        let mut fds = [PollFd::new(&waker.fd, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) => {}
            Err(Errno::INTR) => {}
            Err(_) => return,
        }
    }
}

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
    /// 唤醒正在 `poll` 的工作线程。
    waker: Arc<Waker>,
}

pub struct CompositorHandle {
    backend: BackendKind,
    stop_flag: Arc<AtomicBool>,
    waker: Arc<Waker>,
    join: Option<JoinHandle<()>>,
}

impl CompositorHandle {
    pub fn backend(&self) -> BackendKind {
        self.backend
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        // 唤醒阻塞在 poll 上的工作线程，否则停机要等下一个合成器事件。
        self.waker.wake();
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
    let waker = Arc::new(Waker::new().expect("create compositor wake fd"));

    let runtime = Arc::new(Runtime {
        backend,
        niri_socket: niri_socket.clone(),
        sway: sway_client.clone(),
        cache: cache.clone(),
        command_tx: Mutex::new(command_tx),
        waker: waker.clone(),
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
            let thread_waker = waker.clone();
            let spawn = thread::Builder::new()
                .name("nosd-compositor-niri".to_owned())
                .spawn(move || {
                    run_niri(path, thread_stop, command_rx, publisher, machine, thread_waker)
                });
            join = Some(spawn.expect("spawn niri compositor worker"));
        }
        BackendKind::Sway => {
            let path = sway_socket.expect("sway backend requires socket path");
            let client = sway_client.expect("sway backend requires client");
            let machine = SwayMachine::new();
            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
            let thread_stop = stop_flag.clone();
            let thread_waker = waker.clone();
            let spawn = thread::Builder::new()
                .name("nosd-compositor-sway".to_owned())
                .spawn(move || {
                    run_sway(
                        path,
                        thread_stop,
                        command_rx,
                        publisher,
                        machine,
                        client,
                        thread_waker,
                    )
                });
            join = Some(spawn.expect("spawn sway compositor worker"));
        }
    }

    CompositorHandle {
        backend,
        stop_flag,
        waker,
        join,
    }
}

fn service_niri_commands(
    path: &std::path::Path,
    machine: &mut NiriMachine,
    publisher: &mut Publisher,
    rx: &Receiver<BackendCommand>,
    waker: &Waker,
) {
    // 先清唤醒计数再取命令：发送方先发命令后写 eventfd，这样不会漏唤醒。
    waker.drain();
    while let Ok(BackendCommand::RefreshOutputs { reply }) = rx.try_recv() {
        let result = niri::query_outputs(path).map(|outputs| {
            machine.apply_outputs(&outputs);
            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
        });
        let _ = reply.send(result);
    }
}

fn run_niri(
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<BackendCommand>,
    mut publisher: Publisher,
    mut machine: NiriMachine,
    waker: Arc<Waker>,
) {
    let mut backoff = INITIAL_BACKOFF;
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        service_niri_commands(&path, &mut machine, &mut publisher, &rx, &waker);

        match niri::connect_event_stream(&path) {
            Ok(mut stream) => {
                let connected_at = Instant::now();
                let mut healthy = false;
                if let Ok(outputs) = niri::query_outputs(&path) {
                    machine.apply_outputs(&outputs);
                    publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                }
                'events: loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    service_niri_commands(&path, &mut machine, &mut publisher, &rx, &waker);
                    if machine.take_outputs_refresh() {
                        if let Ok(outputs) = niri::query_outputs(&path) {
                            machine.apply_outputs(&outputs);
                            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                        }
                    }
                    // 先把已到达的完整行（含一次读到的多行）全部消费掉，再阻塞等待。
                    loop {
                        match stream.read_available() {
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
                            niri::NiriReadOutcome::Pending => break,
                            niri::NiriReadOutcome::Eof | niri::NiriReadOutcome::Error(_) => {
                                break 'events;
                            }
                        }
                    }
                    // 睡眠到「事件连接可读」或「控制 fd 被写入」为止，没有定时唤醒。
                    let mut fds = [
                        PollFd::new(&stream, PollFlags::IN),
                        PollFd::new(&waker.fd, PollFlags::IN),
                    ];
                    if !poll_until(&mut fds, None) {
                        break 'events;
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if healthy || connected_at.elapsed() >= Duration::from_secs(1) {
                    backoff = INITIAL_BACKOFF;
                }
                let deadline = Instant::now() + backoff;
                backoff_wait(&waker, &stop, deadline, || {
                    service_niri_commands(&path, &mut machine, &mut publisher, &rx, &waker)
                });
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
            Err(_) => {
                let deadline = Instant::now() + backoff;
                backoff_wait(&waker, &stop, deadline, || {
                    service_niri_commands(&path, &mut machine, &mut publisher, &rx, &waker)
                });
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

fn service_sway_commands(
    machine: &mut SwayMachine,
    publisher: &mut Publisher,
    rx: &Receiver<BackendCommand>,
    client: &sway::SwayClient,
    waker: &Waker,
) {
    // 先清唤醒计数再取命令：发送方先发命令后写 eventfd，这样不会漏唤醒。
    waker.drain();
    while let Ok(BackendCommand::RefreshOutputs { reply }) = rx.try_recv() {
        let result = client.query_value(sway::IPC_GET_OUTPUTS).map(|outputs| {
            machine.apply_outputs(&outputs);
            publisher.publish(machine.state(), machine.workspaces(), machine.windows());
        });
        let _ = reply.send(result);
    }
}

fn run_sway(
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<BackendCommand>,
    mut publisher: Publisher,
    mut machine: SwayMachine,
    client: Arc<sway::SwayClient>,
    waker: Arc<Waker>,
) {
    let mut backoff = INITIAL_BACKOFF;
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        service_sway_commands(&mut machine, &mut publisher, &rx, &client, &waker);

        match sway::connect_event_stream(&path, &SWAY_EVENTS) {
            Ok(mut stream) => {
                let connected_at = Instant::now();
                let mut healthy = false;
                apply_sway_responses(&client, &mut machine);
                publisher.publish(machine.state(), machine.workspaces(), machine.windows());
                'events: loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    service_sway_commands(&mut machine, &mut publisher, &rx, &client, &waker);
                    if machine.take_outputs_refresh() {
                        if let Ok(outputs) = client.query_value(sway::IPC_GET_OUTPUTS) {
                            machine.apply_outputs(&outputs);
                        }
                    }
                    // 先把已到达的完整事件（含一次读到的多帧）全部消费掉，再阻塞等待。
                    loop {
                        match stream.read_available() {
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
                                        if let Ok(outputs) =
                                            client.query_value(sway::IPC_GET_OUTPUTS)
                                        {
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
                            sway::SwayEventOutcome::Pending => break,
                            sway::SwayEventOutcome::Eof | sway::SwayEventOutcome::Error(_) => {
                                break 'events;
                            }
                        }
                    }
                    // 睡眠到「事件连接可读」或「控制 fd 被写入」为止，没有定时唤醒。
                    let mut fds = [
                        PollFd::new(&stream, PollFlags::IN),
                        PollFd::new(&waker.fd, PollFlags::IN),
                    ];
                    if !poll_until(&mut fds, None) {
                        break 'events;
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if healthy || connected_at.elapsed() >= Duration::from_secs(1) {
                    backoff = INITIAL_BACKOFF;
                }
                let deadline = Instant::now() + backoff;
                backoff_wait(&waker, &stop, deadline, || {
                    service_sway_commands(&mut machine, &mut publisher, &rx, &client, &waker)
                });
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
            Err(_) => {
                let deadline = Instant::now() + backoff;
                backoff_wait(&waker, &stop, deadline, || {
                    service_sway_commands(&mut machine, &mut publisher, &rx, &client, &waker)
                });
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
    // 命令入队后写唤醒 fd，让阻塞在 poll 的工作线程立刻处理。
    runtime.waker.wake();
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

type SwayWorkspaceArgs = (Option<u64>, Option<String>, Option<String>);

fn resolve_sway_workspace_args(
    runtime: &Runtime,
    args: &Value,
) -> Result<SwayWorkspaceArgs, String> {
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
    let resolved_name = if resolved_idx.is_some() || row.name.is_empty() {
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

/// 异步启动会话命令（`sh -c <command>`）。
///
/// RPC 不等命令结束，但子进程必须有人 `wait`：直接丢掉 `Child` 会在守护进程
/// 存活期间留下僵尸。启动与回收失败都要报告给调用方或日志。
fn spawn_session_command(command: &str) -> Result<(), String> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("failed to spawn session command: {err}"))?;
    thread::Builder::new()
        .name("nosd-session-command".to_owned())
        .spawn(move || match child.wait() {
            Ok(status) if !status.success() => {
                eprintln!("session command failed: {status}");
            }
            Ok(_) => {}
            Err(err) => eprintln!("session command wait failed: {err}"),
        })
        .map_err(|err| format!("failed to start session command reaper: {err}"))?;
    Ok(())
}

fn handle_system_command(call: &Call, command: &str) -> Reply {
    let result = (|| -> Result<Value, String> {
        if !matches!(&call.args, Value::Map(_)) {
            return Err("args must be a map".to_owned());
        }
        spawn_session_command(command)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waker_wake_wakes_blocked_poll() {
        let waker = Waker::new().expect("eventfd");
        let mut fds = [PollFd::new(&waker.fd, PollFlags::IN)];
        // 没有任何唤醒时 poll 阻塞在 50ms 的等待上并报告超时（没有就绪 fd）。
        assert_eq!(poll(&mut fds, Some(&timespec_from(Duration::from_millis(50)))).unwrap(), 0);
        waker.wake();
        let mut fds = [PollFd::new(&waker.fd, PollFlags::IN)];
        assert_eq!(poll(&mut fds, Some(&timespec_from(Duration::from_millis(50)))).unwrap(), 1);
        // drain 把计数清零，之后的唤醒等待又是完整的截止时间而不是立刻返回。
        waker.drain();
        let mut fds = [PollFd::new(&waker.fd, PollFlags::IN)];
        assert_eq!(poll(&mut fds, Some(&timespec_from(Duration::from_millis(50)))).unwrap(), 0);
    }

    #[test]
    fn session_command_starts_async_and_is_reaped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pid_path = dir.path().join("child.pid");
        // 假命令：记下自己的 pid 后活一小会儿，模拟不阻塞 RPC 的会话命令。
        let command = format!("echo $$ > {} && sleep 1", pid_path.display());
        let started = Instant::now();
        spawn_session_command(&command).expect("spawn session command");
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "spawn_session_command 必须异步返回，不等命令结束"
        );

        let mut pid = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while pid.is_empty() {
            if let Ok(text) = std::fs::read_to_string(&pid_path) {
                pid = text.trim().to_owned();
            }
            assert!(Instant::now() < deadline, "子进程没有写出 pid 文件");
            thread::sleep(Duration::from_millis(10));
        }

        // 子进程退出后必须被回收：僵尸会一直留在 /proc/<pid>（state Z）。
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(_) => break,
                Ok(stat) => {
                    assert!(
                        !stat.contains(") Z "),
                        "子进程 {pid} 没有被回收，成了僵尸: {stat}"
                    );
                    assert!(Instant::now() < deadline, "子进程 {pid} 一直没退出: {stat}");
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

//! 原生 Safe Rust 音频频谱引擎。
//!
//! 双重门控生命周期：仅当 `"audio.spectrum"` 有订阅者且（配置要求时）
//! `playback_active == true` 时才建立 Pulse 录音流；任一条件失效立即发送
//! `DELETE_RECORD_STREAM`、释放 socket 并推送全零帧，随后阻塞等待唤醒。
//! 静音持续 500 ms 后也会释放流进入低频探测休眠。

pub mod dsp;
pub mod pulse;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_protocol::{Call, Reply, Value};

use crate::hub::{Hub, TopicEvent};
use crate::rpc::{error_reply, ok_reply};

use dsp::{encode_bars_f32le, SilenceState, SpectrumAnalyzer};
use pulse::{PulseError, PulseRecordStream};

/// 对外发布的音频频谱 topic。
pub const TOPIC: &str = "audio.spectrum";

pub const DEFAULT_FPS: u64 = 60;
pub const MIN_FPS: u64 = 1;
pub const MAX_FPS: u64 = 120;

const BACKOFF_MIN: Duration = Duration::from_millis(200);
const BACKOFF_MAX: Duration = Duration::from_secs(2);
/// 活跃读取单次阻塞上限，保证门控变化能及时被察觉。
const MAX_READ_TIMEOUT: Duration = Duration::from_millis(25);
const MIN_READ_TIMEOUT: Duration = Duration::from_millis(1);
/// 建流后等待首个 PCM 包的上限。
const FIRST_PACKET_TIMEOUT: Duration = Duration::from_millis(500);
const WATCHER_POLL: Duration = Duration::from_millis(50);

/// 频谱引擎配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpectrumConfig {
    /// 柱数量（16–64，默认 32）。
    pub bar_count: u64,
    /// 发布帧率（1–120，默认 60）。
    pub fps: u64,
    /// 是否要求 `playback_active == true` 才采集（默认严格双重门控）。
    pub require_playback: bool,
    /// 测试/隔离用 Pulse socket 路径覆盖；`None` 时按环境解析。
    pub socket_path: Option<PathBuf>,
}

impl Default for SpectrumConfig {
    fn default() -> Self {
        Self {
            bar_count: dsp::DEFAULT_BAR_COUNT as u64,
            fps: DEFAULT_FPS,
            require_playback: true,
            socket_path: None,
        }
    }
}

impl SpectrumConfig {
    fn normalized(mut self) -> Self {
        self.bar_count = self
            .bar_count
            .clamp(dsp::MIN_BAR_COUNT as u64, dsp::MAX_BAR_COUNT as u64);
        self.fps = self.fps.clamp(MIN_FPS, MAX_FPS);
        self
    }
}

#[derive(Debug, Clone)]
struct GateState {
    playback_active: bool,
    bar_count: usize,
    fps: u32,
    require_playback: bool,
}

type Signature = (bool, bool, usize);

struct Control {
    hub: Arc<Hub>,
    gate: Mutex<GateState>,
    cv: Condvar,
    rev: AtomicU64,
    /// 门控/配置/订阅变化序号，供静音阻塞休眠判断是否被真实事件唤醒。
    wake_seq: AtomicU64,
    stop: AtomicBool,
    /// 最近一次连接尝试的服务可用性（初始 false）。
    available: AtomicBool,
    socket_override: Option<PathBuf>,
}

impl Control {
    fn effective_socket(&self) -> Option<PathBuf> {
        self.socket_override
            .clone()
            .or_else(pulse::resolve_socket_path)
    }

    /// 调用方须持有 `gate` 锁；内部读取 Hub 订阅计数（锁顺序 gate -> hub）。
    fn gate_met(&self, gate: &GateState) -> bool {
        self.hub.subscription_count(TOPIC) > 0
            && (!gate.require_playback || gate.playback_active)
    }

    fn set_playback_active(&self, active: bool) {
        let mut gate = self.gate.lock().expect("spectrum gate lock poisoned");
        if gate.playback_active == active {
            return;
        }
        gate.playback_active = active;
        self.wake_seq.fetch_add(1, Ordering::SeqCst);
        drop(gate);
        self.cv.notify_all();
    }

    fn configure(
        &self,
        bar_count: Option<u64>,
        fps: Option<u64>,
        require_playback: Option<bool>,
    ) -> Result<(u64, u64, bool), String> {
        if let Some(value) = bar_count {
            if !(dsp::MIN_BAR_COUNT as u64..=dsp::MAX_BAR_COUNT as u64).contains(&value) {
                return Err(format!(
                    "barCount must be between {} and {}",
                    dsp::MIN_BAR_COUNT,
                    dsp::MAX_BAR_COUNT
                ));
            }
        }
        if let Some(value) = fps {
            if !(MIN_FPS..=MAX_FPS).contains(&value) {
                return Err(format!("fps must be between {MIN_FPS} and {MAX_FPS}"));
            }
        }
        let mut gate = self.gate.lock().expect("spectrum gate lock poisoned");
        if let Some(value) = bar_count {
            gate.bar_count = value as usize;
        }
        if let Some(value) = fps {
            gate.fps = value as u32;
        }
        if let Some(value) = require_playback {
            gate.require_playback = value;
        }
        self.wake_seq.fetch_add(1, Ordering::SeqCst);
        let result = (
            gate.bar_count as u64,
            u64::from(gate.fps),
            gate.require_playback,
        );
        drop(gate);
        self.cv.notify_all();
        Ok(result)
    }
}

/// 频谱控制器句柄：持有后台采集线程与生命周期唤醒线程。
pub struct SpectrumController {
    control: Arc<Control>,
    collector: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
}

impl SpectrumController {
    /// 启动频谱引擎并注册 `spectrum.configure` / `spectrum.set_playback_active` RPC。
    pub fn spawn(hub: Arc<Hub>, config: SpectrumConfig) -> Self {
        let config = config.normalized();
        let control = Arc::new(Control {
            hub: hub.clone(),
            gate: Mutex::new(GateState {
                playback_active: false,
                bar_count: config.bar_count as usize,
                fps: config.fps as u32,
                require_playback: config.require_playback,
            }),
            cv: Condvar::new(),
            rev: AtomicU64::new(0),
            wake_seq: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            available: AtomicBool::new(false),
            socket_override: config.socket_path,
        });

        // RPC 闭包只持 Weak<Control>，避免 Hub -> router -> Control -> Hub 的引用环；
        // controller 停止后 RPC 返回错误而不是操作已停摆的状态。
        {
            let ctl = Arc::downgrade(&control);
            hub.register_rpc("spectrum.configure", move |call, _ctx| {
                match ctl.upgrade() {
                    Some(control) => handle_configure(&control, call),
                    None => error_reply(call, "spectrum controller stopped"),
                }
            });
        }
        {
            let ctl = Arc::downgrade(&control);
            hub.register_rpc("spectrum.set_playback_active", move |call, _ctx| {
                match ctl.upgrade() {
                    Some(control) => handle_set_playback_active(&control, call),
                    None => error_reply(call, "spectrum controller stopped"),
                }
            });
        }

        let lifecycle = hub.subscribe_lifecycle();
        let watcher_ctl = control.clone();
        let watcher = thread::Builder::new()
            .name("nosd-spectrum-wake".to_owned())
            .spawn(move || lifecycle_watcher(&watcher_ctl, &lifecycle))
            .expect("spawn spectrum lifecycle watcher");

        let collector_ctl = control.clone();
        let collector = thread::Builder::new()
            .name("nosd-spectrum".to_owned())
            .spawn(move || collector_loop(&collector_ctl))
            .expect("spawn spectrum collector");

        Self {
            control,
            collector: Some(collector),
            watcher: Some(watcher),
        }
    }

    /// 注入外部媒体播放状态；仅在值变化时唤醒后台线程。
    pub fn set_playback_active(&self, active: bool) {
        self.control.set_playback_active(active);
    }

    /// 修改运行时配置；返回 `(barCount, fps, requirePlayback)`。
    pub fn configure(
        &self,
        bar_count: Option<u64>,
        fps: Option<u64>,
        require_playback: Option<bool>,
    ) -> Result<(u64, u64, bool), String> {
        self.control
            .configure(bar_count, fps, require_playback)
    }
}

impl Drop for SpectrumController {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::SeqCst);
        {
            let _gate = self.control.gate.lock().expect("spectrum gate lock poisoned");
            self.control.cv.notify_all();
        }
        if let Some(handle) = self.collector.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.watcher.take() {
            let _ = handle.join();
        }
    }
}

fn require_map(call: &Call) -> Result<(), String> {
    if matches!(call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn handle_set_playback_active(control: &Control, call: &Call) -> Reply {
    if let Err(err) = require_map(call) {
        return error_reply(call, err);
    }
    let active = match call.args.get("active") {
        Some(Value::Bool(value)) => *value,
        Some(_) => return error_reply(call, "argument active must be boolean"),
        None => return error_reply(call, "missing argument: active"),
    };
    control.set_playback_active(active);
    ok_reply(
        call,
        Value::object([("playbackActive", Value::Bool(active))]),
    )
}

fn handle_configure(control: &Control, call: &Call) -> Reply {
    if let Err(err) = require_map(call) {
        return error_reply(call, err);
    }
    let bar_count = match call.args.get("barCount") {
        None => None,
        Some(Value::Unsigned(value)) => Some(*value),
        Some(_) => return error_reply(call, "argument barCount must be an unsigned integer"),
    };
    let fps = match call.args.get("fps") {
        None => None,
        Some(Value::Unsigned(value)) => Some(*value),
        Some(_) => return error_reply(call, "argument fps must be an unsigned integer"),
    };
    let require_playback = match call.args.get("requirePlayback") {
        None => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => return error_reply(call, "argument requirePlayback must be boolean"),
    };
    match control.configure(bar_count, fps, require_playback) {
        Ok((bar_count, fps, require_playback)) => ok_reply(
            call,
            Value::object([
                ("barCount", Value::Unsigned(bar_count)),
                ("fps", Value::Unsigned(fps)),
                ("requirePlayback", Value::Bool(require_playback)),
            ]),
        ),
        Err(err) => error_reply(call, err),
    }
}

fn lifecycle_watcher(control: &Control, lifecycle: &Receiver<TopicEvent>) {
    loop {
        if control.stop.load(Ordering::SeqCst) {
            break;
        }
        match lifecycle.recv_timeout(WATCHER_POLL) {
            Ok(event) => {
                let is_target = match &event {
                    TopicEvent::Activated(topic) | TopicEvent::Deactivated(topic) => topic == TOPIC,
                };
                if !is_target {
                    continue;
                }
                // 持锁递增唤醒序号并通知，与采集线程“持锁检查条件后 wait”配合避免丢失唤醒。
                let _gate = control.gate.lock().expect("spectrum gate lock poisoned");
                control.wake_seq.fetch_add(1, Ordering::SeqCst);
                control.cv.notify_all();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn publish_snapshot(
    control: &Control,
    available: bool,
    active: bool,
    bar_count: usize,
    bars: &[f32],
) {
    debug_assert_eq!(bar_count, bars.len());
    let rev = control.rev.fetch_add(1, Ordering::SeqCst) + 1;
    let state = Value::object([
        ("available", Value::Bool(available)),
        ("active", Value::Bool(active)),
        ("barCount", Value::Unsigned(bar_count as u64)),
        ("bars", Value::Bytes(encode_bars_f32le(bars))),
    ]);
    control.hub.publish_snapshot(TOPIC, rev, state);
}

fn emit_parked_if_changed(
    control: &Control,
    last_sig: &mut Option<Signature>,
    available: bool,
    bar_count: usize,
) {
    let signature = (available, false, bar_count);
    if *last_sig == Some(signature) {
        return;
    }
    let zeros = vec![0.0f32; bar_count];
    publish_snapshot(control, available, false, bar_count, &zeros);
    *last_sig = Some(signature);
}

/// 阻塞等待双重门控成立；门控不成立时按需发布一次全零 parked 状态。
fn wait_for_gate(
    control: &Control,
    last_sig: &mut Option<Signature>,
) -> Option<(usize, u32)> {
    let mut gate = control.gate.lock().expect("spectrum gate lock poisoned");
    loop {
        if control.stop.load(Ordering::SeqCst) {
            return None;
        }
        if control.gate_met(&gate) {
            return Some((gate.bar_count, gate.fps));
        }
        let bar_count = gate.bar_count;
        let available = control.available.load(Ordering::SeqCst);
        let signature = (available, false, bar_count);
        if *last_sig != Some(signature) {
            drop(gate);
            let zeros = vec![0.0f32; bar_count];
            publish_snapshot(control, available, false, bar_count, &zeros);
            *last_sig = Some(signature);
            gate = control.gate.lock().expect("spectrum gate lock poisoned");
            continue;
        }
        gate = control
            .cv
            .wait(gate)
            .expect("spectrum gate lock poisoned");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionOutcome {
    Stop,
    GateClosed,
    Silent,
    Unavailable,
    StreamError,
}

/// 静音释放流后的阻塞休眠：0.00% CPU、0 活跃 fd。
///
/// 直到外部门控、订阅或配置变化唤醒才返回并重试建流。
fn wait_after_silence(control: &Control) -> bool {
    let mut gate = control.gate.lock().expect("spectrum gate lock poisoned");
    let seq = control.wake_seq.load(Ordering::SeqCst);
    loop {
        if control.stop.load(Ordering::SeqCst) {
            return false;
        }
        if !control.gate_met(&gate) {
            return true;
        }
        if control.wake_seq.load(Ordering::SeqCst) != seq {
            return true;
        }
        gate = control
            .cv
            .wait(gate)
            .expect("spectrum gate lock poisoned");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackoffOutcome {
    Stop,
    GateClosed,
    Elapsed,
}

fn wait_backoff(control: &Control, wait: Duration) -> BackoffOutcome {
    let mut gate = control.gate.lock().expect("spectrum gate lock poisoned");
    let deadline = Instant::now() + wait;
    loop {
        if control.stop.load(Ordering::SeqCst) {
            return BackoffOutcome::Stop;
        }
        if !control.gate_met(&gate) {
            return BackoffOutcome::GateClosed;
        }
        let now = Instant::now();
        if now >= deadline {
            return BackoffOutcome::Elapsed;
        }
        let (next_gate, result) = control
            .cv
            .wait_timeout(gate, deadline - now)
            .expect("spectrum gate lock poisoned");
        gate = next_gate;
        if result.timed_out() {
            return BackoffOutcome::Elapsed;
        }
    }
}

fn collector_loop(control: &Control) {
    let mut analyzer =
        SpectrumAnalyzer::new(dsp::DEFAULT_BAR_COUNT, pulse::SAMPLE_RATE);
    let mut last_sig: Option<Signature> = None;
    let mut backoff = BACKOFF_MIN;

    loop {
        let Some((bar_count, _fps)) = wait_for_gate(control, &mut last_sig) else {
            return;
        };
        let outcome = run_session(control, &mut analyzer, &mut last_sig);
        match outcome {
            SessionOutcome::Stop => return,
            SessionOutcome::GateClosed => {
                backoff = BACKOFF_MIN;
            }
            SessionOutcome::Silent => {
                backoff = BACKOFF_MIN;
                if !wait_after_silence(control) {
                    return;
                }
            }
            SessionOutcome::Unavailable | SessionOutcome::StreamError => {
                if bar_count != analyzer.bar_count() {
                    analyzer.set_bar_count(bar_count);
                }
                match wait_backoff(control, backoff) {
                    BackoffOutcome::Stop => return,
                    BackoffOutcome::GateClosed => backoff = BACKOFF_MIN,
                    BackoffOutcome::Elapsed => {
                        backoff = (backoff * 2).min(BACKOFF_MAX);
                    }
                }
            }
        }
    }
}

fn run_session(
    control: &Control,
    analyzer: &mut SpectrumAnalyzer,
    last_sig: &mut Option<Signature>,
) -> SessionOutcome {
    let socket_path = match control.effective_socket() {
        Some(path) if path.exists() => path,
        _ => {
            control.available.store(false, Ordering::SeqCst);
            emit_parked_if_changed(control, last_sig, false, analyzer.bar_count());
            return SessionOutcome::Unavailable;
        }
    };

    let mut stream = match PulseRecordStream::open(&socket_path) {
        Ok(stream) => stream,
        Err(err) => {
            let quiet = matches!(
                &err,
                PulseError::Io(io_err) if io_err.kind() == io::ErrorKind::NotFound
            );
            if !quiet {
                eprintln!("nosd-daemon: spectrum: pulse unavailable: {err}");
            }
            control.available.store(false, Ordering::SeqCst);
            emit_parked_if_changed(control, last_sig, false, analyzer.bar_count());
            return SessionOutcome::Unavailable;
        }
    };
    control.available.store(true, Ordering::SeqCst);

    let initial_bar_count = current_bar_count(control);
    if analyzer.bar_count() != initial_bar_count {
        analyzer.set_bar_count(initial_bar_count);
    }
    let mut next_frame = Instant::now() + frame_interval(current_fps(control));
    let first_deadline = Instant::now() + FIRST_PACKET_TIMEOUT;
    let mut received_any = false;
    let mut last_bar_count = initial_bar_count;

    loop {
        let (stop, gate_open, bar_count, fps) = {
            let gate = control.gate.lock().expect("spectrum gate lock poisoned");
            (
                control.stop.load(Ordering::SeqCst),
                control.gate_met(&gate),
                gate.bar_count,
                gate.fps,
            )
        };
        if stop {
            let _ = stream.close();
            return SessionOutcome::Stop;
        }
        if !gate_open {
            let _ = stream.close();
            return SessionOutcome::GateClosed;
        }
        if bar_count != last_bar_count {
            analyzer.set_bar_count(bar_count);
            last_bar_count = bar_count;
            next_frame = Instant::now();
        }

        let now = Instant::now();
        if received_any && now >= next_frame {
            let frame = analyzer.analyze();
            match frame.silence {
                SilenceState::Active => {
                    publish_snapshot(control, true, true, bar_count, &frame.bars);
                    *last_sig = Some((true, true, bar_count));
                    let interval = frame_interval(fps);
                    let next = next_frame + interval;
                    next_frame = if next <= now { now + interval } else { next };
                }
                SilenceState::Silent => {
                    // 输出一帧全零 bars、active=false，然后释放流进入静音待机。
                    emit_parked_if_changed(control, last_sig, true, bar_count);
                    let _ = stream.close();
                    return SessionOutcome::Silent;
                }
            }
            continue;
        }

        let timeout = if received_any {
            let remaining = next_frame.saturating_duration_since(Instant::now());
            remaining
                .clamp(MIN_READ_TIMEOUT, MAX_READ_TIMEOUT)
        } else {
            let remaining = first_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let _ = stream.close();
                eprintln!("nosd-daemon: spectrum: no PCM data after stream creation");
                control.available.store(false, Ordering::SeqCst);
                emit_parked_if_changed(control, last_sig, false, bar_count);
                return SessionOutcome::StreamError;
            }
            remaining
                .min(MAX_READ_TIMEOUT)
                .max(MIN_READ_TIMEOUT)
        };

        match stream.read_pcm(timeout) {
            Ok(Some(samples)) => {
                if !samples.is_empty() {
                    analyzer.feed(&samples);
                    received_any = true;
                }
            }
            Ok(None) => {}
            Err(err) => {
                let _ = stream.close();
                eprintln!("nosd-daemon: spectrum: stream error: {err}");
                control.available.store(false, Ordering::SeqCst);
                emit_parked_if_changed(control, last_sig, false, bar_count);
                return SessionOutcome::StreamError;
            }
        }
    }
}

fn current_fps(control: &Control) -> u32 {
    let gate = control.gate.lock().expect("spectrum gate lock poisoned");
    gate.fps
}

fn current_bar_count(control: &Control) -> usize {
    let gate = control.gate.lock().expect("spectrum gate lock poisoned");
    gate.bar_count
}

fn frame_interval(fps: u32) -> Duration {
    Duration::from_secs_f64(1.0 / f64::from(fps.max(1)))
}

//! 原生系统监控域：按需生命周期、分层节拍与旧 QML 监控快照字段对齐。
//!
//! 所有 `sysstat*` topic 订阅数为 0 时，采样线程阻塞在无超时的
//! `mpsc::Receiver::recv()` 上，不创建定时器、不做周期系统调用。首个订阅
//! 到达后立即全量采样并发布快照，随后按层节拍采集，只发布发生变化的 patch。

mod ring;
mod sampler;

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_protocol::Value;

use crate::hub::{Hub, TopicEvent};
use crate::rpc::{error_reply, ok_reply};

pub use ring::HISTORY_CAPACITY;
pub use sampler::Sampler;

/// 主指标 topic。
pub const TOPIC_SYSSTAT: &str = "sysstat";
/// CPU 使用率历史 topic。
pub const TOPIC_CPU_HISTORY: &str = "sysstat.cpu_history";
/// CPU 温度历史 topic。
pub const TOPIC_CPU_TEMP_HISTORY: &str = "sysstat.cpu_temp_history";
/// 内存使用百分比历史 topic。
pub const TOPIC_MEM_HISTORY: &str = "sysstat.mem_history";
/// GPU 温度历史 topic。
pub const TOPIC_GPU_HISTORY: &str = "sysstat.gpu_history";
/// 网络接收速率历史 topic。
pub const TOPIC_NET_RX_HISTORY: &str = "sysstat.net_rx_history";
/// 网络发送速率历史 topic。
pub const TOPIC_NET_TX_HISTORY: &str = "sysstat.net_tx_history";
/// 每挂载点磁盘使用率历史 topic 前缀（完整 topic 为前缀加挂载点路径）。
pub const DISK_HISTORY_PREFIX: &str = "sysstat.disk_history:";
/// 所有固定历史 topic 的列表。
pub const HISTORY_TOPICS: [&str; 6] = [
    TOPIC_CPU_HISTORY,
    TOPIC_CPU_TEMP_HISTORY,
    TOPIC_MEM_HISTORY,
    TOPIC_GPU_HISTORY,
    TOPIC_NET_RX_HISTORY,
    TOPIC_NET_TX_HISTORY,
];

/// 一次采样返回的变化字段列表，可直接编码为 patch map。
pub type FieldPatch = Vec<(&'static str, Value)>;

const CPU_TEMP_INTERVAL: Duration = Duration::from_secs(1);
const NET_FREQ_INTERVAL: Duration = Duration::from_secs(3);
const MEM_GPU_INTERVAL: Duration = Duration::from_secs(5);
const LOAD_INTERVAL: Duration = Duration::from_secs(10);
const DISK_INTERVAL: Duration = Duration::from_secs(30);

/// 可注入的 `/proc` 与 `/sys` 根路径。
#[derive(Clone, Debug)]
pub struct SysRoot {
    proc_root: PathBuf,
    sys_root: PathBuf,
}

impl SysRoot {
    /// 真实主机路径：`/proc` 与 `/sys`。
    pub fn host() -> Self {
        Self::new("/proc", "/sys")
    }

    /// 自定义根路径（测试夹具用）。
    pub fn new(proc_root: impl Into<PathBuf>, sys_root: impl Into<PathBuf>) -> Self {
        Self {
            proc_root: proc_root.into(),
            sys_root: sys_root.into(),
        }
    }

    pub fn proc_root(&self) -> &Path {
        &self.proc_root
    }

    pub fn sys_root(&self) -> &Path {
        &self.sys_root
    }
}

impl Default for SysRoot {
    fn default() -> Self {
        Self::host()
    }
}

fn is_sysstat_topic(topic: &str) -> bool {
    topic == TOPIC_SYSSTAT || topic.starts_with("sysstat.")
}

enum Command {
    Lifecycle(TopicEvent),
    Refresh(Sender<()>),
    Shutdown,
}

#[derive(Clone, Copy)]
struct Schedule {
    cpu_temp: Instant,
    net_freq: Instant,
    mem_gpu: Instant,
    load: Instant,
    disk: Instant,
}

impl Schedule {
    fn from_now(now: Instant) -> Self {
        Self {
            cpu_temp: now + CPU_TEMP_INTERVAL,
            net_freq: now + NET_FREQ_INTERVAL,
            mem_gpu: now + MEM_GPU_INTERVAL,
            load: now + LOAD_INTERVAL,
            disk: now + DISK_INTERVAL,
        }
    }

    fn next_deadline(&self) -> Instant {
        self.cpu_temp
            .min(self.net_freq)
            .min(self.mem_gpu)
            .min(self.load)
            .min(self.disk)
    }
}

struct Revs {
    next: BTreeMap<String, u64>,
}

impl Revs {
    fn new() -> Self {
        Self {
            next: BTreeMap::new(),
        }
    }

    fn bump(&mut self, topic: &str) -> u64 {
        let rev = self.next.entry(topic.to_owned()).or_insert(0);
        *rev += 1;
        *rev
    }
}

/// 采样服务生命周期句柄；`Drop` 会停止采样线程。
pub struct SysstatHandle {
    cmd_tx: Sender<Command>,
    join: Option<JoinHandle<()>>,
}

impl SysstatHandle {
    /// 停止采样线程（幂等）。
    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SysstatHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 在指定 `SysRoot` 上启动 sysstat 服务并注册 `sysstat.refresh` RPC。
/// 真实主机使用 `SysRoot::host()`，测试夹具传入假 `/proc` 与 `/sys`。
pub fn start(hub: Arc<Hub>, root: SysRoot) -> io::Result<SysstatHandle> {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let refresh_tx = cmd_tx.clone();
    hub.register_rpc("sysstat.refresh", move |call, _ctx| {
        let (ack_tx, ack_rx) = mpsc::channel();
        if refresh_tx.send(Command::Refresh(ack_tx)).is_err() {
            return error_reply(call, "sysstat sampler stopped");
        }
        match ack_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(()) => ok_reply(call, Value::object([("refreshed", Value::Bool(true))])),
            Err(_) => error_reply(call, "sysstat refresh timed out"),
        }
    });

    // 先注册生命周期监听，再快照现有活跃订阅，避免漏掉窗口内的新订阅事件。
    let lifecycle_rx = hub.subscribe_lifecycle();
    let initial_active: HashSet<String> = hub
        .active_topics()
        .into_iter()
        .filter(|topic| is_sysstat_topic(topic))
        .collect();

    let bridge_tx = cmd_tx.clone();
    let _bridge = thread::Builder::new()
        .name("nosd-sysstat-lifecycle".to_owned())
        .spawn(move || {
            while let Ok(event) = lifecycle_rx.recv() {
                if bridge_tx.send(Command::Lifecycle(event)).is_err() {
                    break;
                }
            }
        })?;
    let join = thread::Builder::new()
        .name("nosd-sysstat".to_owned())
        .spawn(move || run_service(hub, root, cmd_rx, initial_active))?;
    Ok(SysstatHandle {
        cmd_tx,
        join: Some(join),
    })
}

fn ensure_sampler<'a>(sampler: &'a mut Option<Sampler>, root: &SysRoot) -> &'a mut Sampler {
    sampler.get_or_insert_with(|| Sampler::new(root.clone()))
}

fn publish_snapshot(hub: &Hub, sampler: &Sampler, revs: &mut Revs) {
    let rev = revs.bump(TOPIC_SYSSTAT);
    hub.publish_snapshot(TOPIC_SYSSTAT, rev, sampler.snapshot());
    for topic in sampler.history_topics() {
        if let Some(state) = sampler.history(&topic) {
            let rev = revs.bump(&topic);
            hub.publish_snapshot(&topic, rev, state);
        }
    }
}

fn publish_dirty_histories(hub: &Hub, sampler: &mut Sampler, revs: &mut Revs) {
    for topic in sampler.take_dirty_histories() {
        if let Some(state) = sampler.history(&topic) {
            let rev = revs.bump(&topic);
            hub.publish_snapshot(&topic, rev, state);
        }
    }
}

fn sample_and_publish_full(
    hub: &Hub,
    sampler: &mut Sampler,
    revs: &mut Revs,
    now: Instant,
    reset_baselines: bool,
) {
    if reset_baselines {
        sampler.reset_baselines();
    }
    let _ = sampler.sample_all(now);
    let _ = sampler.take_dirty_histories();
    publish_snapshot(hub, sampler, revs);
}

fn run_service(
    hub: Arc<Hub>,
    root: SysRoot,
    cmd_rx: Receiver<Command>,
    mut active: HashSet<String>,
) {
    let mut sampler: Option<Sampler> = None;
    let mut schedule: Option<Schedule> = None;
    let mut revs = Revs::new();

    if !active.is_empty() {
        let now = Instant::now();
        let sampler = ensure_sampler(&mut sampler, &root);
        sample_and_publish_full(&hub, sampler, &mut revs, now, true);
        schedule = Some(Schedule::from_now(now));
    }

    loop {
        let command = if active.is_empty() {
            // 空闲路径：0 定时器、0 周期唤醒，阻塞等待生命周期或显式 refresh。
            match cmd_rx.recv() {
                Ok(command) => command,
                Err(_) => break,
            }
        } else {
            let now = Instant::now();
            let wait = schedule
                .as_ref()
                .map(|schedule| schedule.next_deadline().saturating_duration_since(now))
                .unwrap_or(Duration::ZERO);
            if wait.is_zero() {
                let now = Instant::now();
                let mut fields: FieldPatch = Vec::new();
                {
                    let schedule = schedule.as_mut().expect("active implies schedule");
                    let sampler = sampler.as_mut().expect("active implies sampler");
                    if now >= schedule.cpu_temp {
                        fields.extend(sampler.sample_cpu());
                        fields.extend(sampler.sample_cpu_temp());
                        schedule.cpu_temp = now + CPU_TEMP_INTERVAL;
                    }
                    if now >= schedule.net_freq {
                        fields.extend(sampler.sample_net(now));
                        fields.extend(sampler.sample_cpu_freq());
                        schedule.net_freq = now + NET_FREQ_INTERVAL;
                    }
                    if now >= schedule.mem_gpu {
                        fields.extend(sampler.sample_mem());
                        fields.extend(sampler.sample_gpu());
                        schedule.mem_gpu = now + MEM_GPU_INTERVAL;
                    }
                    if now >= schedule.load {
                        fields.extend(sampler.sample_load());
                        schedule.load = now + LOAD_INTERVAL;
                    }
                    if now >= schedule.disk {
                        fields.extend(sampler.sample_disk());
                        schedule.disk = now + DISK_INTERVAL;
                    }
                }
                if !fields.is_empty() {
                    let rev = revs.bump(TOPIC_SYSSTAT);
                    let _ = hub.publish_patch(TOPIC_SYSSTAT, rev, Value::object(fields));
                }
                if let Some(sampler) = sampler.as_mut() {
                    publish_dirty_histories(&hub, sampler, &mut revs);
                }
                continue;
            }
            match cmd_rx.recv_timeout(wait) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };

        match command {
            Command::Shutdown => break,
            Command::Lifecycle(TopicEvent::Activated(topic)) => {
                if !is_sysstat_topic(&topic) {
                    continue;
                }
                let was_empty = active.is_empty();
                active.insert(topic);
                if was_empty {
                    let now = Instant::now();
                    let sampler = ensure_sampler(&mut sampler, &root);
                    sample_and_publish_full(&hub, sampler, &mut revs, now, true);
                    schedule = Some(Schedule::from_now(now));
                }
            }
            Command::Lifecycle(TopicEvent::Deactivated(topic)) => {
                if !is_sysstat_topic(&topic) {
                    continue;
                }
                active.remove(&topic);
                if active.is_empty() {
                    schedule = None;
                    if let Some(sampler) = sampler.as_mut() {
                        sampler.reset_baselines();
                    }
                }
            }
            Command::Refresh(ack) => {
                let now = Instant::now();
                let sampler = ensure_sampler(&mut sampler, &root);
                sample_and_publish_full(&hub, sampler, &mut revs, now, false);
                if !active.is_empty() {
                    schedule = Some(Schedule::from_now(now));
                }
                let _ = ack.send(());
            }
        }
    }
}

//! 历史指标环形缓冲：每个 topic 固定保留最近 60 个采样点（磁盘每挂载点保留 10 点）。

use std::collections::{BTreeMap, VecDeque};

use nosd_protocol::Value;

use super::{
    DISK_HISTORY_PREFIX, TOPIC_CPU_HISTORY, TOPIC_CPU_TEMP_HISTORY, TOPIC_GPU_HISTORY,
    TOPIC_MEM_HISTORY, TOPIC_NET_RX_HISTORY, TOPIC_NET_TX_HISTORY,
};

/// 历史缓冲容量（60 点）。
pub const HISTORY_CAPACITY: usize = 60;

/// 磁盘历史缓冲容量（10 点，与旧 `diskHistoryLength` 对齐）。
pub(crate) const DISK_HISTORY_CAPACITY: usize = 10;

#[derive(Clone, Copy, Debug)]
pub(crate) enum HistoryKind {
    Cpu,
    CpuTemp,
    Mem,
    Gpu,
    NetRx,
    NetTx,
}

impl HistoryKind {
    pub(crate) fn topic(self) -> &'static str {
        match self {
            HistoryKind::Cpu => TOPIC_CPU_HISTORY,
            HistoryKind::CpuTemp => TOPIC_CPU_TEMP_HISTORY,
            HistoryKind::Mem => TOPIC_MEM_HISTORY,
            HistoryKind::Gpu => TOPIC_GPU_HISTORY,
            HistoryKind::NetRx => TOPIC_NET_RX_HISTORY,
            HistoryKind::NetTx => TOPIC_NET_TX_HISTORY,
        }
    }
}

struct Ring {
    values: VecDeque<f64>,
    capacity: usize,
}

impl Ring {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            values: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn push(&mut self, value: f64) {
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(value);
    }

    fn to_value(&self) -> Value {
        let samples = self.values.iter().map(|v| Value::Float(*v)).collect();
        Value::object([("samples", Value::Array(samples))])
    }
}

pub(crate) struct Histories {
    cpu: Ring,
    cpu_temp: Ring,
    mem: Ring,
    gpu: Ring,
    net_rx: Ring,
    net_tx: Ring,
    disk: BTreeMap<String, Ring>,
}

impl Histories {
    pub(crate) fn new() -> Self {
        Self {
            cpu: Ring::with_capacity(HISTORY_CAPACITY),
            cpu_temp: Ring::with_capacity(HISTORY_CAPACITY),
            mem: Ring::with_capacity(HISTORY_CAPACITY),
            gpu: Ring::with_capacity(HISTORY_CAPACITY),
            net_rx: Ring::with_capacity(HISTORY_CAPACITY),
            net_tx: Ring::with_capacity(HISTORY_CAPACITY),
            disk: BTreeMap::new(),
        }
    }

    pub(crate) fn push(&mut self, kind: HistoryKind, value: f64) {
        match kind {
            HistoryKind::Cpu => self.cpu.push(value),
            HistoryKind::CpuTemp => self.cpu_temp.push(value),
            HistoryKind::Mem => self.mem.push(value),
            HistoryKind::Gpu => self.gpu.push(value),
            HistoryKind::NetRx => self.net_rx.push(value),
            HistoryKind::NetTx => self.net_tx.push(value),
        }
    }

    pub(crate) fn push_disk(&mut self, mountpoint: &str, value: f64) {
        self.disk
            .entry(mountpoint.to_owned())
            .or_insert_with(|| Ring::with_capacity(DISK_HISTORY_CAPACITY))
            .push(value);
    }

    pub(crate) fn disk_mounts(&self) -> Vec<String> {
        self.disk.keys().cloned().collect()
    }

    pub(crate) fn value(&self, topic: &str) -> Option<Value> {
        let ring = match topic {
            TOPIC_CPU_HISTORY => &self.cpu,
            TOPIC_CPU_TEMP_HISTORY => &self.cpu_temp,
            TOPIC_MEM_HISTORY => &self.mem,
            TOPIC_GPU_HISTORY => &self.gpu,
            TOPIC_NET_RX_HISTORY => &self.net_rx,
            TOPIC_NET_TX_HISTORY => &self.net_tx,
            _ => {
                let mountpoint = topic.strip_prefix(DISK_HISTORY_PREFIX)?;
                return self.disk.get(mountpoint).map(Ring::to_value);
            }
        };
        Some(ring.to_value())
    }
}

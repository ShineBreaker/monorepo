//! `/proc` 与 `/sys` 原生采集引擎。
//!
//! 文件句柄在初始化时打开一次（`Sampler::new`），采样时只做 `seek(0)` 与
//! 读取到复用的 `Vec<u8>`；所有 `*_input`、hwmon 节点与 ZFS 状态都在初始化
//! 阶段探测一次并缓存结果。解析全部手写，不依赖正则或子进程。

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use nosd_protocol::Value;

use super::ring::{Histories, HistoryKind};
use super::{DISK_HISTORY_PREFIX, FieldPatch, HISTORY_TOPICS, SysRoot};


const PSEUDO_FSTYPES: &[&str] = &[
    "proc",
    "sysfs",
    "tmpfs",
    "devtmpfs",
    "devpts",
    "overlay",
    "squashfs",
    "cgroup",
    "cgroup2",
    "nsfs",
    "autofs",
    "efivarfs",
    "securityfs",
    "debugfs",
    "tracefs",
    "pstore",
    "bpf",
    "configfs",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "ramfs",
    "binfmt_misc",
    "rpc_pipefs",
    "selinuxfs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
    "fuse.lxcfs",
];

const CPU_HWMON_PRIORITY: [&str; 5] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "fam15h_power",
    "acpitz",
];
const CPU_TEMP_LABELS: [&str; 3] = ["Package id 0", "Tctl", "Tdie"];
const GPU_HWMON_PRIORITY: [(&str, &str); 3] = [("amdgpu", "amd"), ("xe", "intel"), ("i915", "intel")];
const GPU_TEMP_LABELS: [&str; 1] = ["edge"];

struct OpenFile {
    file: File,
    buf: Vec<u8>,
}

impl OpenFile {
    fn open(path: &Path, capacity: usize) -> Option<Self> {
        File::open(path).ok().map(|file| Self {
            file,
            buf: Vec::with_capacity(capacity),
        })
    }

    fn read_bytes(&mut self) -> Option<&[u8]> {
        self.file.seek(SeekFrom::Start(0)).ok()?;
        self.buf.clear();
        self.file.read_to_end(&mut self.buf).ok()?;
        Some(self.buf.as_slice())
    }

    fn read_trimmed(&mut self) -> Option<&str> {
        let bytes = self.read_bytes()?;
        std::str::from_utf8(bytes).ok().map(str::trim)
    }
}

#[derive(Clone, Copy)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

#[derive(Default)]
struct MemInfo {
    mem_total: u64,
    mem_available: u64,
    swap_total: u64,
    swap_free: u64,
}

struct Metrics {
    cpu_usage: f64,
    cores_usage: Vec<f64>,
    cpu_temp: f64,
    cpu_freq: String,
    cpu_freq_ratio: f64,
    cpu_global_max_freq: f64,
    gpu_available: bool,
    gpu_type: String,
    gpu_temp: f64,
    mem_gb: f64,
    mem_percent: f64,
    mem_total_gb: f64,
    swap_gb: f64,
    swap_percent: f64,
    swap_total_gb: f64,
    disk_percents: BTreeMap<String, f64>,
    disk_avail_percents: BTreeMap<String, f64>,
    disk_used_gb: BTreeMap<String, f64>,
    disk_available_gb: BTreeMap<String, f64>,
    disk_size_gb: BTreeMap<String, f64>,
    rx_speed: f64,
    tx_speed: f64,
    zfs_arc_size_kb: f64,
    zfs_arc_cmin_kb: f64,
    load_avg1: f64,
    load_avg5: f64,
    load_avg15: f64,
    nproc: u64,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            cpu_usage: 0.0,
            cores_usage: Vec::new(),
            cpu_temp: 0.0,
            cpu_freq: "0.0GHz".to_owned(),
            cpu_freq_ratio: 0.0,
            cpu_global_max_freq: 3.5,
            gpu_available: false,
            gpu_type: String::new(),
            gpu_temp: 0.0,
            mem_gb: 0.0,
            mem_percent: 0.0,
            mem_total_gb: 0.0,
            swap_gb: 0.0,
            swap_percent: 0.0,
            swap_total_gb: 0.0,
            disk_percents: BTreeMap::new(),
            disk_avail_percents: BTreeMap::new(),
            disk_used_gb: BTreeMap::new(),
            disk_available_gb: BTreeMap::new(),
            disk_size_gb: BTreeMap::new(),
            rx_speed: 0.0,
            tx_speed: 0.0,
            zfs_arc_size_kb: 0.0,
            zfs_arc_cmin_kb: 0.0,
            load_avg1: 0.0,
            load_avg5: 0.0,
            load_avg15: 0.0,
            nproc: 0,
        }
    }
}

impl Metrics {
    fn to_value(&self) -> Value {
        let cores = self
            .cores_usage
            .iter()
            .map(|value| Value::Float(*value))
            .collect();
        Value::object([
            ("cpuUsage", Value::Float(self.cpu_usage)),
            ("coresUsage", Value::Array(cores)),
            ("cpuTemp", Value::Float(self.cpu_temp)),
            ("cpuFreq", Value::Text(self.cpu_freq.clone())),
            ("cpuFreqRatio", Value::Float(self.cpu_freq_ratio)),
            (
                "cpuGlobalMaxFreq",
                Value::Float(self.cpu_global_max_freq),
            ),
            ("gpuAvailable", Value::Bool(self.gpu_available)),
            ("gpuType", Value::Text(self.gpu_type.clone())),
            ("gpuTemp", Value::Float(self.gpu_temp)),
            ("memGb", Value::Float(self.mem_gb)),
            ("memPercent", Value::Float(self.mem_percent)),
            ("memTotalGb", Value::Float(self.mem_total_gb)),
            ("swapGb", Value::Float(self.swap_gb)),
            ("swapPercent", Value::Float(self.swap_percent)),
            ("swapTotalGb", Value::Float(self.swap_total_gb)),
            ("diskPercents", map_to_value(&self.disk_percents)),
            ("diskAvailPercents", map_to_value(&self.disk_avail_percents)),
            ("diskUsedGb", map_to_value(&self.disk_used_gb)),
            ("diskAvailableGb", map_to_value(&self.disk_available_gb)),
            ("diskSizeGb", map_to_value(&self.disk_size_gb)),
            ("rxSpeed", Value::Float(self.rx_speed)),
            ("txSpeed", Value::Float(self.tx_speed)),
            ("zfsArcSizeKb", Value::Float(self.zfs_arc_size_kb)),
            ("zfsArcCminKb", Value::Float(self.zfs_arc_cmin_kb)),
            ("loadAvg1", Value::Float(self.load_avg1)),
            ("loadAvg5", Value::Float(self.load_avg5)),
            ("loadAvg15", Value::Float(self.load_avg15)),
            ("nproc", Value::Unsigned(self.nproc)),
        ])
    }
}

/// 可注入路径的采样器：`SysRoot::host()` 采集真实主机，测试可传入假 `/proc` 与 `/sys` 目录。
pub struct Sampler {
    cpu_stat: Option<OpenFile>,
    meminfo: Option<OpenFile>,
    loadavg: Option<OpenFile>,
    net_dev: Option<OpenFile>,
    mounts: Option<OpenFile>,
    zfs_arc: Option<OpenFile>,
    cpu_temp: Option<OpenFile>,
    cpu_freq_files: Vec<OpenFile>,
    cpuinfo: Option<OpenFile>,
    gpu_temp: Option<OpenFile>,
    prev_cpu_total: Option<CpuTimes>,
    prev_cpu_cores: Vec<CpuTimes>,
    prev_net: Option<(u64, u64, Instant)>,
    metrics: Metrics,
    histories: Histories,
    dirty_histories: Vec<String>,
    scratch_cpu_cores: Vec<CpuTimes>,
    scratch_cores_usage: Vec<f64>,
}

impl Sampler {
    /// 初始化采集器：一次性探测并打开所有文件句柄，此后采样不再扫描目录。
    pub fn new(root: SysRoot) -> Self {
        let proc_root = root.proc_root();
        let sys_root = root.sys_root();

        let hwmon_devices = scan_hwmon_dirs(sys_root);
        let cpu_temp = select_cpu_temp(&hwmon_devices);
        let gpu = select_gpu_temp(&hwmon_devices);
        let (cpu_freq_files, cpuinfo, max_freq) = probe_cpu_freq(sys_root, proc_root);

        let mut metrics = Metrics::default();
        if let Some(max_freq) = max_freq {
            metrics.cpu_global_max_freq = max_freq;
        }
        if let Some((_, kind)) = gpu.as_ref() {
            metrics.gpu_available = true;
            metrics.gpu_type = (*kind).to_owned();
        }

        Self {
            cpu_stat: OpenFile::open(&proc_root.join("stat"), 4096),
            meminfo: OpenFile::open(&proc_root.join("meminfo"), 4096),
            loadavg: OpenFile::open(&proc_root.join("loadavg"), 128),
            net_dev: OpenFile::open(&proc_root.join("net/dev"), 4096),
            mounts: OpenFile::open(&proc_root.join("mounts"), 8192),
            zfs_arc: OpenFile::open(&proc_root.join("spl/kstat/zfs/arcstats"), 8192),
            cpu_temp,
            cpu_freq_files,
            cpuinfo,
            gpu_temp: gpu.map(|(file, _)| file),
            prev_cpu_total: None,
            prev_cpu_cores: Vec::new(),
            prev_net: None,
            metrics,
            histories: Histories::new(),
            dirty_histories: Vec::new(),
            scratch_cpu_cores: Vec::new(),
            scratch_cores_usage: Vec::new(),
        }
    }

    /// 全量采样一次（激活与 `sysstat.refresh` 使用），返回相对上次快照变化的字段。
    pub fn sample_all(&mut self, now: Instant) -> FieldPatch {
        let mut patch = Vec::new();
        patch.extend(self.sample_cpu());
        patch.extend(self.sample_cpu_temp());
        patch.extend(self.sample_cpu_freq());
        patch.extend(self.sample_net(now));
        patch.extend(self.sample_mem());
        patch.extend(self.sample_gpu());
        patch.extend(self.sample_load());
        patch.extend(self.sample_disk());
        patch
    }

    /// 重置差分基线（退订休眠与重新激活之间避免把长空闲算进 CPU/网络速率）。
    pub fn reset_baselines(&mut self) {
        self.prev_cpu_total = None;
        self.prev_cpu_cores.clear();
        self.prev_net = None;
    }

    /// 当前完整快照，字段与旧 QML 监控快照对齐。
    pub fn snapshot(&self) -> Value {
        self.metrics.to_value()
    }

    /// 指定历史 topic 的 `{ samples: [...] }` 快照。
    pub fn history(&self, topic: &str) -> Option<Value> {
        self.histories.value(topic)
    }

    /// 取出自上次调用以来被推送过的历史 topic，用于发布增量。
    pub fn take_dirty_histories(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dirty_histories)
    }

    /// 当前所有历史 topic：固定 6 个加上已采样的每挂载点磁盘 topic。
    pub fn history_topics(&self) -> Vec<String> {
        HISTORY_TOPICS
            .iter()
            .map(|topic| (*topic).to_owned())
            .chain(
                self.histories
                    .disk_mounts()
                    .into_iter()
                    .map(|mount| format!("{DISK_HISTORY_PREFIX}{mount}")),
            )
            .collect()
    }

    pub fn sample_cpu(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let total = {
            let Some(bytes) = self.cpu_stat.as_mut().and_then(OpenFile::read_bytes) else {
                return out;
            };
            parse_proc_stat_into(bytes, &mut self.scratch_cpu_cores)
        };

        if let (Some(prev), Some(curr)) = (self.prev_cpu_total, total) {
            if let Some(usage) = cpu_usage_percent(prev, curr) {
                set_f64(&mut self.metrics.cpu_usage, usage, "cpuUsage", &mut out);
                self.histories.push(HistoryKind::Cpu, usage);
                self.mark_dirty(HistoryKind::Cpu);
            }
        }
        if let Some(curr) = total {
            self.prev_cpu_total = Some(curr);
        }

        let cores_len = self.scratch_cpu_cores.len();
        let mut usage_buf = std::mem::take(&mut self.scratch_cores_usage);
        usage_buf.clear();
        usage_buf.extend_from_slice(&self.metrics.cores_usage);
        usage_buf.resize(cores_len, 0.0);
        for (index, current) in self.scratch_cpu_cores.iter().enumerate() {
            if let Some(prev) = self.prev_cpu_cores.get(index) {
                if let Some(value) = cpu_usage_percent(*prev, *current) {
                    if let Some(slot) = usage_buf.get_mut(index) {
                        *slot = value;
                    }
                }
            }
        }
        if usage_buf != self.metrics.cores_usage {
            std::mem::swap(&mut self.metrics.cores_usage, &mut usage_buf);
            let encoded = self
                .metrics
                .cores_usage
                .iter()
                .map(|value| Value::Float(*value))
                .collect();
            out.push(("coresUsage", Value::Array(encoded)));
        }
        self.scratch_cores_usage = usage_buf;
        if cores_len > 0 {
            set_u64(&mut self.metrics.nproc, cores_len as u64, "nproc", &mut out);
        }
        std::mem::swap(&mut self.prev_cpu_cores, &mut self.scratch_cpu_cores);
        out
    }

    pub fn sample_cpu_temp(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let raw = self
            .cpu_temp
            .as_mut()
            .and_then(|file| file.read_trimmed())
            .and_then(|text| text.parse::<f64>().ok());
        let Some(raw) = raw else {
            return out;
        };
        let temp = (raw / 1000.0).round();
        set_f64(&mut self.metrics.cpu_temp, temp, "cpuTemp", &mut out);
        self.histories.push(HistoryKind::CpuTemp, temp);
        self.mark_dirty(HistoryKind::CpuTemp);
        out
    }

    pub fn sample_cpu_freq(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let mut sum_khz = 0.0f64;
        let mut count = 0usize;
        for file in &mut self.cpu_freq_files {
            if let Some(khz) = file
                .read_trimmed()
                .and_then(|text| text.parse::<f64>().ok())
            {
                sum_khz += khz;
                count += 1;
            }
        }
        let avg_ghz = if count > 0 {
            Some(sum_khz / count as f64 / 1_000_000.0)
        } else {
            self.cpuinfo
                .as_mut()
                .and_then(|file| file.read_bytes())
                .and_then(parse_cpuinfo_mhz)
        };
        let Some(avg_ghz) = avg_ghz else {
            return out;
        };

        if avg_ghz > self.metrics.cpu_global_max_freq {
            set_f64(
                &mut self.metrics.cpu_global_max_freq,
                avg_ghz,
                "cpuGlobalMaxFreq",
                &mut out,
            );
        }
        let max_freq = self.metrics.cpu_global_max_freq;
        let ratio = if max_freq > 0.0 {
            (avg_ghz / max_freq).min(1.0)
        } else {
            0.0
        };
        set_f64(&mut self.metrics.cpu_freq_ratio, ratio, "cpuFreqRatio", &mut out);
        let freq = format!("{avg_ghz:.1}GHz");
        if self.metrics.cpu_freq != freq {
            self.metrics.cpu_freq = freq.clone();
            out.push(("cpuFreq", Value::Text(freq)));
        }
        out
    }

    pub fn sample_net(&mut self, now: Instant) -> FieldPatch {
        let mut out = Vec::new();
        let parsed = self
            .net_dev
            .as_mut()
            .and_then(OpenFile::read_bytes)
            .map(parse_net_dev);
        let Some((total_rx, total_tx)) = parsed else {
            return out;
        };

        if let Some((prev_rx, prev_tx, prev_time)) = self.prev_net {
            if let Some(elapsed) = now.checked_duration_since(prev_time) {
                let seconds = elapsed.as_secs_f64();
                if seconds > 0.0 {
                    let rx_diff = total_rx.saturating_sub(prev_rx);
                    let tx_diff = total_tx.saturating_sub(prev_tx);
                    let rx_speed = (rx_diff as f64 / seconds).round();
                    let tx_speed = (tx_diff as f64 / seconds).round();
                    set_f64(&mut self.metrics.rx_speed, rx_speed, "rxSpeed", &mut out);
                    set_f64(&mut self.metrics.tx_speed, tx_speed, "txSpeed", &mut out);
                }
            }
        }
        self.prev_net = Some((total_rx, total_tx, now));
        self.histories
            .push(HistoryKind::NetRx, self.metrics.rx_speed);
        self.mark_dirty(HistoryKind::NetRx);
        self.histories
            .push(HistoryKind::NetTx, self.metrics.tx_speed);
        self.mark_dirty(HistoryKind::NetTx);
        out
    }

    pub fn sample_mem(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let zfs = self
            .zfs_arc
            .as_mut()
            .and_then(OpenFile::read_bytes)
            .map(parse_zfs_arc);
        if let Some((size, cmin)) = zfs {
            set_f64(&mut self.metrics.zfs_arc_size_kb, size, "zfsArcSizeKb", &mut out);
            set_f64(&mut self.metrics.zfs_arc_cmin_kb, cmin, "zfsArcCminKb", &mut out);
        }

        let info = self
            .meminfo
            .as_mut()
            .and_then(OpenFile::read_bytes)
            .map(parse_meminfo);
        let Some(info) = info else {
            return out;
        };

        let swap_total_gb = round1(info.swap_total as f64 / 1_048_576.0);
        set_f64(
            &mut self.metrics.swap_total_gb,
            swap_total_gb,
            "swapTotalGb",
            &mut out,
        );
        if info.swap_total > 0 {
            let used = info.swap_total.saturating_sub(info.swap_free) as f64;
            let swap_gb = round1(used / 1_048_576.0);
            let swap_percent = (used / info.swap_total as f64 * 100.0).round();
            set_f64(&mut self.metrics.swap_gb, swap_gb, "swapGb", &mut out);
            set_f64(
                &mut self.metrics.swap_percent,
                swap_percent,
                "swapPercent",
                &mut out,
            );
        } else {
            set_f64(&mut self.metrics.swap_gb, 0.0, "swapGb", &mut out);
            set_f64(
                &mut self.metrics.swap_percent,
                0.0,
                "swapPercent",
                &mut out,
            );
        }

        if info.mem_total > 0 {
            let mut usage_kb = info.mem_total.saturating_sub(info.mem_available) as f64;
            let arc_size = self.metrics.zfs_arc_size_kb;
            if arc_size > 0.0 {
                usage_kb = (usage_kb - arc_size + self.metrics.zfs_arc_cmin_kb).max(0.0);
            }
            let mem_total_gb = round1(info.mem_total as f64 / 1_048_576.0);
            let mem_gb = round1(usage_kb / 1_048_576.0);
            let mem_percent = (usage_kb / info.mem_total as f64 * 100.0).round();
            set_f64(
                &mut self.metrics.mem_total_gb,
                mem_total_gb,
                "memTotalGb",
                &mut out,
            );
            set_f64(&mut self.metrics.mem_gb, mem_gb, "memGb", &mut out);
            set_f64(
                &mut self.metrics.mem_percent,
                mem_percent,
                "memPercent",
                &mut out,
            );
            self.histories.push(HistoryKind::Mem, mem_percent);
            self.mark_dirty(HistoryKind::Mem);
        }
        out
    }

    pub fn sample_gpu(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        if !self.metrics.gpu_available {
            return out;
        }
        let raw = self
            .gpu_temp
            .as_mut()
            .and_then(|file| file.read_trimmed())
            .and_then(|text| text.parse::<f64>().ok());
        let Some(raw) = raw else {
            return out;
        };
        let temp = (raw / 1000.0).round();
        set_f64(&mut self.metrics.gpu_temp, temp, "gpuTemp", &mut out);
        self.histories.push(HistoryKind::Gpu, temp);
        self.mark_dirty(HistoryKind::Gpu);
        out
    }

    pub fn sample_load(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let parsed = self
            .loadavg
            .as_mut()
            .and_then(OpenFile::read_bytes)
            .and_then(parse_loadavg);
        let Some((one, five, fifteen)) = parsed else {
            return out;
        };
        set_f64(&mut self.metrics.load_avg1, one, "loadAvg1", &mut out);
        set_f64(&mut self.metrics.load_avg5, five, "loadAvg5", &mut out);
        set_f64(&mut self.metrics.load_avg15, fifteen, "loadAvg15", &mut out);
        out
    }

    pub fn sample_disk(&mut self) -> FieldPatch {
        let mut out = Vec::new();
        let parsed = self
            .mounts
            .as_mut()
            .and_then(OpenFile::read_bytes)
            .map(parse_mounts);
        let Some(mounts) = parsed else {
            return out;
        };

        let mut disk_percents = BTreeMap::new();
        let mut disk_avail_percents = BTreeMap::new();
        let mut disk_used_gb = BTreeMap::new();
        let mut disk_available_gb = BTreeMap::new();
        let mut disk_size_gb = BTreeMap::new();
        let mut seen_mounts = HashSet::new();
        let mut seen_devices = HashSet::new();

        let mut disk_points: Vec<(String, f64)> = Vec::new();

        for (device, mountpoint, fstype) in mounts {
            if is_pseudo_fstype(&fstype) {
                continue;
            }
            if seen_mounts.contains(&mountpoint) || seen_devices.contains(&device) {
                continue;
            }
            let Ok(stat) = rustix::fs::statvfs(mountpoint.as_str()) else {
                continue;
            };
            let block_size = if stat.f_frsize > 0 {
                stat.f_frsize
            } else {
                stat.f_bsize
            };
            let size_bytes = stat.f_blocks.saturating_mul(block_size);
            if size_bytes == 0 {
                continue;
            }
            seen_mounts.insert(mountpoint.clone());
            seen_devices.insert(device);
            let used_bytes = stat
                .f_blocks
                .saturating_sub(stat.f_bfree)
                .saturating_mul(block_size);
            let avail_bytes = stat.f_bavail.saturating_mul(block_size);
            let used_denom = used_bytes.saturating_add(avail_bytes);
            let used_percent = if used_denom > 0 {
                (used_bytes as f64 / used_denom as f64 * 100.0).round()
            } else {
                0.0
            };
            let avail_percent = (avail_bytes as f64 / size_bytes as f64 * 100.0).round();
            disk_points.push((mountpoint.clone(), used_percent));
            disk_percents.insert(mountpoint.clone(), used_percent);
            disk_avail_percents.insert(mountpoint.clone(), avail_percent);
            disk_used_gb.insert(mountpoint.clone(), used_bytes as f64 / 1_000_000_000.0);
            disk_available_gb.insert(mountpoint.clone(), avail_bytes as f64 / 1_000_000_000.0);
            disk_size_gb.insert(mountpoint, size_bytes as f64 / 1_000_000_000.0);
        }

        set_map(
            &mut self.metrics.disk_percents,
            disk_percents,
            "diskPercents",
            &mut out,
        );
        set_map(
            &mut self.metrics.disk_avail_percents,
            disk_avail_percents,
            "diskAvailPercents",
            &mut out,
        );
        set_map(
            &mut self.metrics.disk_used_gb,
            disk_used_gb,
            "diskUsedGb",
            &mut out,
        );
        set_map(
            &mut self.metrics.disk_available_gb,
            disk_available_gb,
            "diskAvailableGb",
            &mut out,
        );
        set_map(
            &mut self.metrics.disk_size_gb,
            disk_size_gb,
            "diskSizeGb",
            &mut out,
        );
        for (mountpoint, used_percent) in disk_points {
            self.histories.push_disk(&mountpoint, used_percent);
            self.mark_dirty_topic(&format!("{DISK_HISTORY_PREFIX}{mountpoint}"));
        }

        out
    }

    fn mark_dirty(&mut self, kind: HistoryKind) {
        self.mark_dirty_topic(kind.topic());
    }

    fn mark_dirty_topic(&mut self, topic: &str) {
        if !self.dirty_histories.iter().any(|dirty| dirty == topic) {
            self.dirty_histories.push(topic.to_owned());
        }
    }
}

fn set_f64(slot: &mut f64, value: f64, key: &'static str, out: &mut FieldPatch) {
    if *slot != value {
        *slot = value;
        out.push((key, Value::Float(value)));
    }
}

fn set_u64(slot: &mut u64, value: u64, key: &'static str, out: &mut FieldPatch) {
    if *slot != value {
        *slot = value;
        out.push((key, Value::Unsigned(value)));
    }
}

fn set_map(
    slot: &mut BTreeMap<String, f64>,
    value: BTreeMap<String, f64>,
    key: &'static str,
    out: &mut FieldPatch,
) {
    if *slot != value {
        let encoded = map_to_value(&value);
        *slot = value;
        out.push((key, encoded));
    }
}

fn map_to_value(map: &BTreeMap<String, f64>) -> Value {
    Value::Map(
        map.iter()
            .map(|(mount, value)| (Value::Text(mount.clone()), Value::Float(*value)))
            .collect(),
    )
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn scan_hwmon_dirs(sys_root: &Path) -> Vec<(PathBuf, String)> {
    let hwmon_root = sys_root.join("class/hwmon");
    let Ok(entries) = fs::read_dir(&hwmon_root) else {
        return Vec::new();
    };
    let mut dirs: Vec<(u32, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(index) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("hwmon"))
            .and_then(|rest| rest.parse::<u32>().ok())
        else {
            continue;
        };
        dirs.push((index, path));
    }
    dirs.sort_by_key(|(index, _)| *index);

    let mut devices = Vec::new();
    for (_, path) in dirs {
        let Ok(name) = fs::read_to_string(path.join("name")) else {
            continue;
        };
        let name = name.trim().to_owned();
        if !name.is_empty() {
            devices.push((path, name));
        }
    }
    devices
}

fn temp_inputs(device_dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = fs::read_dir(device_dir) else {
        return Vec::new();
    };
    let mut inputs = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("temp") else {
            continue;
        };
        let Some(num_str) = rest.strip_suffix("_input") else {
            continue;
        };
        let Ok(index) = num_str.parse::<u32>() else {
            continue;
        };
        inputs.push((index, entry.path()));
    }
    inputs.sort_by_key(|(index, _)| *index);
    inputs
}

fn select_temp_input(
    device_dir: &Path,
    preferred_labels: &[&str],
) -> Option<(Option<usize>, PathBuf)> {
    let inputs = temp_inputs(device_dir);
    let mut best: Option<(usize, u32, Option<usize>, PathBuf)> = None;
    for (index, path) in inputs {
        let label = fs::read_to_string(device_dir.join(format!("temp{index}_label")))
            .map(|text| text.trim().to_owned())
            .unwrap_or_default();
        let matched = preferred_labels.iter().position(|expected| label == *expected);
        let rank = matched.unwrap_or(usize::MAX);
        let replace = match &best {
            None => true,
            Some((best_rank, best_index, _, _)) => (rank, index) < (*best_rank, *best_index),
        };
        if replace {
            best = Some((rank, index, matched, path));
        }
    }
    best.map(|(_, _, matched, path)| (matched, path))
}

fn select_cpu_temp(devices: &[(PathBuf, String)]) -> Option<OpenFile> {
    for name in CPU_HWMON_PRIORITY {
        for (dir, device_name) in devices {
            if device_name != name {
                continue;
            }
            if let Some((_, path)) = select_temp_input(dir, &CPU_TEMP_LABELS) {
                if let Some(file) = OpenFile::open(&path, 64) {
                    return Some(file);
                }
            }
        }
    }
    let mut best: Option<(usize, usize, PathBuf)> = None;
    for (device_index, (dir, _)) in devices.iter().enumerate() {
        if let Some((Some(rank), path)) = select_temp_input(dir, &CPU_TEMP_LABELS) {
            let replace = match &best {
                None => true,
                Some((best_rank, best_device, _)) => {
                    (rank, device_index) < (*best_rank, *best_device)
                }
            };
            if replace {
                best = Some((rank, device_index, path));
            }
        }
    }
    let (_, _, path) = best?;
    OpenFile::open(&path, 64)
}

fn select_gpu_temp(devices: &[(PathBuf, String)]) -> Option<(OpenFile, &'static str)> {
    for (name, kind) in GPU_HWMON_PRIORITY {
        for (dir, device_name) in devices {
            if device_name != name {
                continue;
            }
            if let Some((_, path)) = select_temp_input(dir, &GPU_TEMP_LABELS) {
                if let Some(file) = OpenFile::open(&path, 64) {
                    return Some((file, kind));
                }
            }
        }
    }
    None
}

fn probe_cpu_freq(
    sys_root: &Path,
    proc_root: &Path,
) -> (Vec<OpenFile>, Option<OpenFile>, Option<f64>) {
    let cpu_dir = sys_root.join("devices/system/cpu");
    let mut cpu_paths: Vec<(u32, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&cpu_dir) {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            let Some(index) = name
                .strip_prefix("cpu")
                .and_then(|rest| rest.parse::<u32>().ok())
            else {
                continue;
            };
            cpu_paths.push((index, entry.path()));
        }
    }
    cpu_paths.sort_by_key(|(index, _)| *index);

    let mut freq_files = Vec::new();
    let mut max_khz: Option<u64> = None;
    for (_, cpu_path) in &cpu_paths {
        let cpufreq = cpu_path.join("cpufreq");
        if let Some(file) = OpenFile::open(&cpufreq.join("scaling_cur_freq"), 32) {
            freq_files.push(file);
        }
        if let Ok(text) = fs::read_to_string(cpufreq.join("scaling_max_freq")) {
            if let Ok(khz) = text.trim().parse::<u64>() {
                max_khz = Some(max_khz.map_or(khz, |current| current.max(khz)));
            }
        }
    }
    let cpuinfo = if freq_files.is_empty() {
        OpenFile::open(&proc_root.join("cpuinfo"), 8192)
    } else {
        None
    };
    let max_freq = max_khz
        .filter(|&khz| khz > 0)
        .map(|khz| khz as f64 / 1_000_000.0);
    (freq_files, cpuinfo, max_freq)
}

fn parse_proc_stat_into(bytes: &[u8], cores: &mut Vec<CpuTimes>) -> Option<CpuTimes> {
    cores.clear();
    let mut total = None;
    for line in bytes.split(|&byte| byte == b'\n') {
        if !line.starts_with(b"cpu") {
            continue;
        }
        match line.get(3) {
            Some(b' ') | Some(b'\t') => total = parse_cpu_times(line),
            Some(byte) if byte.is_ascii_digit() => {
                if let Some(times) = parse_cpu_times(line) {
                    cores.push(times);
                }
            }
            _ => {}
        }
    }
    total
}

fn parse_cpu_times(line: &[u8]) -> Option<CpuTimes> {
    let mut index = 0;
    while index < line.len() && !line[index].is_ascii_whitespace() {
        index += 1;
    }
    let mut total = 0u64;
    let mut idle = 0u64;
    let mut count = 0usize;
    while count < 10 {
        while index < line.len() && line[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= line.len() {
            break;
        }
        let start = index;
        let mut value = 0u64;
        while index < line.len() {
            let byte = line[index];
            if !byte.is_ascii_digit() {
                break;
            }
            value = value.wrapping_mul(10).wrapping_add(u64::from(byte - b'0'));
            index += 1;
        }
        if index == start {
            break;
        }
        total = total.wrapping_add(value);
        if count == 3 || count == 4 {
            idle = idle.wrapping_add(value);
        }
        count += 1;
    }
    if count < 4 {
        return None;
    }
    Some(CpuTimes { total, idle })
}

fn cpu_usage_percent(prev: CpuTimes, curr: CpuTimes) -> Option<f64> {
    let diff_total = curr.total.checked_sub(prev.total)?;
    if diff_total == 0 {
        return None;
    }
    let diff_idle = curr.idle.saturating_sub(prev.idle).min(diff_total);
    let busier = diff_total - diff_idle;
    let usage = (busier as f64 / diff_total as f64 * 100.0).clamp(0.0, 100.0);
    Some(round1(usage))
}

fn parse_meminfo(bytes: &[u8]) -> MemInfo {
    let mut info = MemInfo::default();
    for line in bytes.split(|&byte| byte == b'\n') {
        if line.len() < 10 {
            continue;
        }
        match &line[..5] {
            b"MemTo" => info.mem_total = parse_u64_prefix(&line[9..]).unwrap_or(0),
            b"MemAv" if line.len() >= 13 => {
                info.mem_available = parse_u64_prefix(&line[13..]).unwrap_or(0);
            }
            b"SwapT" => info.swap_total = parse_u64_prefix(&line[10..]).unwrap_or(0),
            b"SwapF" => info.swap_free = parse_u64_prefix(&line[9..]).unwrap_or(0),
            _ => {}
        }
    }
    info
}

fn parse_zfs_arc(bytes: &[u8]) -> (f64, f64) {
    let mut size = 0.0;
    let mut cmin = 0.0;
    let mut found_size = false;
    let mut found_cmin = false;
    for line in bytes.split(|&byte| byte == b'\n') {
        let mut fields = line
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|field| !field.is_empty());
        let Some(name) = fields.next() else {
            continue;
        };
        let Some(_kind) = fields.next() else {
            continue;
        };
        let Some(data) = fields.next() else {
            continue;
        };
        if name == b"size" {
            if let Some(value) = parse_u64_prefix(data) {
                size = (value / 1024) as f64;
                found_size = true;
            }
        } else if name == b"c_min" {
            if let Some(value) = parse_u64_prefix(data) {
                cmin = (value / 1024) as f64;
                found_cmin = true;
            }
        }
        if found_size && found_cmin {
            break;
        }
    }
    (size, cmin)
}

fn parse_loadavg(bytes: &[u8]) -> Option<(f64, f64, f64)> {
    let mut tokens = bytes
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|token| !token.is_empty());
    let one = parse_f64(tokens.next()?)?;
    let five = parse_f64(tokens.next()?)?;
    let fifteen = parse_f64(tokens.next()?)?;
    Some((one, five, fifteen))
}

fn parse_cpuinfo_mhz(bytes: &[u8]) -> Option<f64> {
    let mut total = 0.0;
    let mut count = 0usize;
    for line in bytes.split(|&byte| byte == b'\n') {
        if !line.starts_with(b"cpu MHz") {
            continue;
        }
        let Some(colon) = line.iter().position(|&byte| byte == b':') else {
            continue;
        };
        if let Some(value) = parse_f64(&line[colon + 1..]) {
            total += value;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(total / count as f64 / 1000.0)
    }
}

fn parse_net_dev(bytes: &[u8]) -> (u64, u64) {
    let mut total_rx = 0u64;
    let mut total_tx = 0u64;
    for line in bytes.split(|&byte| byte == b'\n').skip(2) {
        let Some(colon) = line.iter().position(|&byte| byte == b':') else {
            continue;
        };
        let iface = trim_ascii(&line[..colon]);
        if is_virtual_interface(iface) {
            continue;
        }
        let stats = &line[colon + 1..];
        let mut tokens = stats
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|token| !token.is_empty());
        let rx = tokens.next().and_then(parse_u64_prefix).unwrap_or(0);
        let tx = tokens.nth(7).and_then(parse_u64_prefix).unwrap_or(0);
        total_rx = total_rx.wrapping_add(rx);
        total_tx = total_tx.wrapping_add(tx);
    }
    (total_rx, total_tx)
}

fn is_virtual_interface(name: &[u8]) -> bool {
    let Some(&first) = name.first() else {
        return false;
    };
    match first {
        b'l' => name.starts_with(b"lo"),
        b'd' => name.starts_with(b"docker") || name.starts_with(b"dummy"),
        b'v' => {
            name.starts_with(b"veth")
                || name.starts_with(b"virbr")
                || name.starts_with(b"vnet")
                || name.starts_with(b"vxlan")
        }
        b'b' => name.starts_with(b"br-") || name.starts_with(b"bond"),
        b't' => {
            name.starts_with(b"tun")
                || name.starts_with(b"tap")
                || name.starts_with(b"tailscale")
        }
        b'w' => name.starts_with(b"wg"),
        b'n' => name.starts_with(b"nordlynx") || name.starts_with(b"nlmon"),
        b'p' => name.starts_with(b"proton"),
        b'm' => name.starts_with(b"mullvad"),
        b'f' => name.starts_with(b"flannel"),
        b'c' => name.starts_with(b"cni") || name.starts_with(b"cali"),
        b'g' => name.starts_with(b"genev") || name.starts_with(b"gre"),
        b's' => name.starts_with(b"sit"),
        b'i' => name.starts_with(b"ip6tnl") || name.starts_with(b"ifb"),
        _ => false,
    }
}

fn parse_mounts(bytes: &[u8]) -> Vec<(String, String, String)> {
    let mut mounts = Vec::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        let mut fields = line
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|field| !field.is_empty());
        let Some(device_raw) = fields.next() else {
            continue;
        };
        let Some(mountpoint_raw) = fields.next() else {
            continue;
        };
        let Some(fstype_raw) = fields.next() else {
            continue;
        };
        let Ok(fstype) = std::str::from_utf8(fstype_raw) else {
            continue;
        };
        mounts.push((
            unescape_mount_field(device_raw),
            unescape_mount_field(mountpoint_raw),
            fstype.to_owned(),
        ));
    }
    mounts
}

fn is_pseudo_fstype(fstype: &str) -> bool {
    PSEUDO_FSTYPES.contains(&fstype)
}

fn unescape_mount_field(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'\\' && index + 3 < raw.len() {
            let d0 = raw[index + 1].wrapping_sub(b'0');
            let d1 = raw[index + 2].wrapping_sub(b'0');
            let d2 = raw[index + 3].wrapping_sub(b'0');
            if d0 < 8 && d1 < 8 && d2 < 8 {
                let value = ((d0 as u16) << 6) | ((d1 as u16) << 3) | u16::from(d2);
                if value <= 255 {
                    out.push(value as u8);
                    index += 4;
                    continue;
                }
            }
        }
        out.push(raw[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some((first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn parse_u64_prefix(bytes: &[u8]) -> Option<u64> {
    let mut index = 0;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    let start = index;
    let mut value = 0u64;
    while index < bytes.len() {
        let byte = bytes[index];
        if !byte.is_ascii_digit() {
            break;
        }
        value = value.wrapping_mul(10).wrapping_add(u64::from(byte - b'0'));
        index += 1;
    }
    (index > start).then_some(value)
}

fn parse_f64(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(trim_ascii(bytes)).ok()?.parse().ok()
}

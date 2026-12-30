#![forbid(unsafe_code)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    empty_args, recv_sink_message, wait_until, welcomed_direct_client, TempDir,
};
use nosd_daemon::hub::Hub;
use nosd_daemon::sysstat::{
    start, Sampler, SysRoot, DISK_HISTORY_PREFIX, HISTORY_CAPACITY, HISTORY_TOPICS,
    TOPIC_CPU_HISTORY, TOPIC_CPU_TEMP_HISTORY, TOPIC_GPU_HISTORY, TOPIC_MEM_HISTORY,
    TOPIC_NET_RX_HISTORY, TOPIC_NET_TX_HISTORY, TOPIC_SYSSTAT,
};
use nosd_protocol::{decode_message, Call, Message, Reply, Topics, Value};

struct Fixture {
    dir: TempDir,
    proc_root: PathBuf,
    sys_root: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let proc_root = dir.path().join("proc");
        let sys_root = dir.path().join("sys");
        fs::create_dir_all(&proc_root).expect("create proc fixture");
        fs::create_dir_all(&sys_root).expect("create sys fixture");
        Self {
            dir,
            proc_root,
            sys_root,
        }
    }

    fn root(&self) -> SysRoot {
        SysRoot::new(&self.proc_root, &self.sys_root)
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write_proc(&self, relative: &str, content: &str) {
        write_fixture_file(&self.proc_root.join(relative), content);
    }

    fn write_sys(&self, relative: &str, content: &str) {
        write_fixture_file(&self.sys_root.join(relative), content);
    }
}

fn write_fixture_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture parent dir");
    }
    fs::write(path, content).expect("write fixture file");
}

fn f64_field(value: &Value, key: &str) -> f64 {
    match value.get(key) {
        Some(Value::Float(number)) => *number,
        other => panic!("expected float field {key}, got {other:?}"),
    }
}

fn u64_field(value: &Value, key: &str) -> u64 {
    match value.get(key) {
        Some(Value::Unsigned(number)) => *number,
        other => panic!("expected unsigned field {key}, got {other:?}"),
    }
}

fn bool_field(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(flag)) => *flag,
        other => panic!("expected bool field {key}, got {other:?}"),
    }
}

fn text_field<'a>(value: &'a Value, key: &str) -> &'a str {
    match value.get(key) {
        Some(Value::Text(text)) => text.as_str(),
        other => panic!("expected text field {key}, got {other:?}"),
    }
}

fn array_f64(value: &Value, key: &str) -> Vec<f64> {
    let items = value.as_array(key).expect("array field");
    items
        .iter()
        .map(|item| match item {
            Value::Float(number) => *number,
            other => panic!("expected float array item, got {other:?}"),
        })
        .collect()
}

fn map_f64(value: &Value, key: &str) -> BTreeMap<String, f64> {
    match value.get(key) {
        Some(Value::Map(entries)) => entries
            .iter()
            .map(|(k, v)| match (k, v) {
                (Value::Text(name), Value::Float(number)) => (name.clone(), *number),
                other => panic!("expected text->float map entry {key}, got {other:?}"),
            })
            .collect(),
        other => panic!("expected map field {key}, got {other:?}"),
    }
}

fn samples_f64(value: &Value) -> Vec<f64> {
    array_f64(value, "samples")
}

fn patch_has(patch: &[(&'static str, Value)], key: &str) -> bool {
    patch.iter().any(|(name, _)| *name == key)
}

fn net_dev_text(interfaces: &[(&str, u64, u64)]) -> String {
    let mut text = String::from(
        "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n",
    );
    for (name, rx, tx) in interfaces {
        text.push_str(&format!(
            "{name}: {rx} 0 0 0 0 0 0 0 {tx} 0 0 0 0 0 0 0\n"
        ));
    }
    text
}

const CPU_STAT_INITIAL: &str = "\
cpu  100 0 100 800 0 0 0 0 0 0
cpu0 50 0 50 400 0 0 0 0 0 0
cpu1 50 0 50 400 0 0 0 0 0 0
intr 0
";
const CPU_STAT_SECOND: &str = "\
cpu  200 0 150 850 0 0 0 0 0 0
cpu0 150 0 50 420 0 0 0 0 0 0
cpu1 50 0 100 430 0 0 0 0 0 0
intr 0
";
const CPU_STAT_THIRD: &str = "\
cpu  200 0 150 950 0 0 0 0 0 0
cpu0 150 0 50 470 0 0 0 0 0 0
cpu1 50 0 100 480 0 0 0 0 0 0
intr 0
";
const CPU_STAT_FOURTH: &str = "\
cpu  250 0 175 1000 0 0 0 0 0 0
cpu0 175 0 65 500 0 0 0 0 0 0
cpu1 75 0 110 520 0 0 0 0 0 0
intr 0
";
const MEMINFO_FIXTURE: &str = "\
MemTotal:        1048576 kB
MemFree:          100000 kB
MemAvailable:     262144 kB
SwapTotal:        524288 kB
SwapFree:         131072 kB
";

fn wait_for_reply(rx: &Receiver<Vec<u8>>, id: u64) -> Reply {
    for _ in 0..16 {
        let frame = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("reply frame in sink");
        match decode_message(&frame).expect("decode reply frame") {
            Message::Reply(reply) if reply.id == id => return reply,
            Message::Reply(other) => panic!("unexpected reply id {}", other.id),
            _ => {}
        }
    }
    panic!("reply id {id} not received");
}

fn drain(rx: &Receiver<Vec<u8>>) {
    while rx.try_recv().is_ok() {}
}

#[test]
fn snapshot_has_defaults_and_gracefully_skips_missing_files() {
    let fixture = Fixture::new("empty");
    let mut sampler = Sampler::new(fixture.root());
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "cpuUsage"), 0.0);
    assert!(array_f64(&snapshot, "coresUsage").is_empty());
    assert_eq!(f64_field(&snapshot, "cpuTemp"), 0.0);
    assert_eq!(text_field(&snapshot, "cpuFreq"), "0.0GHz");
    assert_eq!(f64_field(&snapshot, "cpuFreqRatio"), 0.0);
    assert_eq!(f64_field(&snapshot, "cpuGlobalMaxFreq"), 3.5);
    assert!(!bool_field(&snapshot, "gpuAvailable"));
    assert_eq!(text_field(&snapshot, "gpuType"), "");
    assert_eq!(f64_field(&snapshot, "gpuTemp"), 0.0);
    assert_eq!(f64_field(&snapshot, "memGb"), 0.0);
    assert_eq!(f64_field(&snapshot, "memPercent"), 0.0);
    assert_eq!(f64_field(&snapshot, "memTotalGb"), 0.0);
    assert_eq!(f64_field(&snapshot, "swapGb"), 0.0);
    assert_eq!(f64_field(&snapshot, "swapPercent"), 0.0);
    assert_eq!(f64_field(&snapshot, "swapTotalGb"), 0.0);
    for key in [
        "diskPercents",
        "diskAvailPercents",
        "diskUsedGb",
        "diskAvailableGb",
        "diskSizeGb",
    ] {
        assert!(map_f64(&snapshot, key).is_empty());
    }
    assert_eq!(f64_field(&snapshot, "rxSpeed"), 0.0);
    assert_eq!(f64_field(&snapshot, "txSpeed"), 0.0);
    assert_eq!(f64_field(&snapshot, "zfsArcSizeKb"), 0.0);
    assert_eq!(f64_field(&snapshot, "zfsArcCminKb"), 0.0);
    assert_eq!(f64_field(&snapshot, "loadAvg1"), 0.0);
    assert_eq!(f64_field(&snapshot, "loadAvg5"), 0.0);
    assert_eq!(f64_field(&snapshot, "loadAvg15"), 0.0);
    assert_eq!(u64_field(&snapshot, "nproc"), 0);

    // 所有采样入口面对缺失文件都不应 panic 或产生伪变化。
    let patch = sampler.sample_all(Instant::now());
    assert!(patch.is_empty(), "empty fixture produced patch: {patch:?}");
    for topic in HISTORY_TOPICS {
        assert!(sampler.history(topic).is_some(), "missing history {topic}");
    }
}

#[test]
fn fixture_cpu_delta_multicore_and_nproc() {
    let fixture = Fixture::new("cpu");
    fixture.write_proc("stat", CPU_STAT_INITIAL);
    let mut sampler = Sampler::new(fixture.root());

    let first = sampler.sample_cpu();
    assert!(!patch_has(&first, "cpuUsage"));
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "cpuUsage"), 0.0);
    assert_eq!(array_f64(&snapshot, "coresUsage"), vec![0.0, 0.0]);
    assert_eq!(u64_field(&snapshot, "nproc"), 2);
    assert!(samples_f64(&sampler.history(TOPIC_CPU_HISTORY).unwrap()).is_empty());

    fixture.write_proc("stat", CPU_STAT_SECOND);
    let second = sampler.sample_cpu();
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "cpuUsage"), 75.0);
    assert_eq!(array_f64(&snapshot, "coresUsage"), vec![83.3, 62.5]);
    assert_eq!(u64_field(&snapshot, "nproc"), 2);
    assert!(patch_has(&second, "cpuUsage"));
    assert!(patch_has(&second, "coresUsage"));
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_CPU_HISTORY).unwrap()),
        vec![75.0]
    );

    // 无计数器变化时不应凭推测发布 0 或 NaN。
    let third = sampler.sample_cpu();
    assert!(third.is_empty(), "unchanged counters must not patch: {third:?}");
    assert_eq!(f64_field(&sampler.snapshot(), "cpuUsage"), 75.0);
}

#[test]
fn fixture_mem_swap_and_zfs_arc_probe_once() {
    let fixture = Fixture::new("mem");
    fixture.write_proc("meminfo", MEMINFO_FIXTURE);
    let mut sampler = Sampler::new(fixture.root());
    let patch = sampler.sample_mem();
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "memGb"), 0.8);
    assert_eq!(f64_field(&snapshot, "memPercent"), 75.0);
    assert_eq!(f64_field(&snapshot, "memTotalGb"), 1.0);
    assert_eq!(f64_field(&snapshot, "swapGb"), 0.4);
    assert_eq!(f64_field(&snapshot, "swapPercent"), 75.0);
    assert_eq!(f64_field(&snapshot, "swapTotalGb"), 0.5);
    assert_eq!(f64_field(&snapshot, "zfsArcSizeKb"), 0.0);
    assert_eq!(f64_field(&snapshot, "zfsArcCminKb"), 0.0);
    assert!(!patch_has(&patch, "zfsArcSizeKb"));
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_MEM_HISTORY).unwrap()),
        vec![75.0]
    );

    // 启动探测时缺失的 arcstats 必须永久跳过，之后出现也不再打开。
    fixture.write_proc(
        "spl/kstat/zfs/arcstats",
        "name type data\nsize 4 4194304\nc_min 4 2097152\n",
    );
    let patch = sampler.sample_mem();
    assert!(!patch_has(&patch, "zfsArcSizeKb"));
    assert_eq!(f64_field(&sampler.snapshot(), "zfsArcSizeKb"), 0.0);

    let zfs_fixture = Fixture::new("zfs");
    zfs_fixture.write_proc("meminfo", MEMINFO_FIXTURE);
    zfs_fixture.write_proc(
        "spl/kstat/zfs/arcstats",
        "name type data\nsize 4 4194304\nc_min 4 2097152\n",
    );
    let mut zfs_sampler = Sampler::new(zfs_fixture.root());
    zfs_sampler.sample_mem();
    let snapshot = zfs_sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "zfsArcSizeKb"), 4096.0);
    assert_eq!(f64_field(&snapshot, "zfsArcCminKb"), 2048.0);
    assert_eq!(f64_field(&snapshot, "memGb"), 0.7);
    assert_eq!(f64_field(&snapshot, "memPercent"), 75.0);
}

#[test]
fn fixture_loadavg_parses_first_three_columns() {
    let fixture = Fixture::new("load");
    fixture.write_proc("loadavg", "0.52 0.33 0.12 1/234 5678\n");
    let mut sampler = Sampler::new(fixture.root());
    let patch = sampler.sample_load();
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "loadAvg1"), 0.52);
    assert_eq!(f64_field(&snapshot, "loadAvg5"), 0.33);
    assert_eq!(f64_field(&snapshot, "loadAvg15"), 0.12);
    assert!(patch_has(&patch, "loadAvg1"));

    fixture.write_proc("loadavg", "1.50 0.75 0.50 2/300 9000\n");
    let patch = sampler.sample_load();
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "loadAvg1"), 1.5);
    assert_eq!(f64_field(&snapshot, "loadAvg5"), 0.75);
    assert_eq!(f64_field(&snapshot, "loadAvg15"), 0.5);
    assert!(patch_has(&patch, "loadAvg5"));
}

#[test]
fn fixture_hwmon_priority_label_and_cached_temp_path() {
    let fixture = Fixture::new("hwmon");
    fixture.write_sys("class/hwmon/hwmon0/name", "acpitz\n");
    fixture.write_sys("class/hwmon/hwmon0/temp1_input", "30000\n");
    fixture.write_sys("class/hwmon/hwmon1/name", "k10temp\n");
    fixture.write_sys("class/hwmon/hwmon1/temp1_input", "42000\n");
    fixture.write_sys("class/hwmon/hwmon1/temp1_label", "Tctl\n");
    fixture.write_sys("class/hwmon/hwmon1/temp2_input", "43000\n");
    fixture.write_sys("class/hwmon/hwmon1/temp2_label", "Tccd1\n");
    fixture.write_sys("class/hwmon/hwmon2/name", "coretemp\n");
    fixture.write_sys("class/hwmon/hwmon2/temp1_input", "52000\n");
    fixture.write_sys("class/hwmon/hwmon2/temp1_label", "Package id 0\n");
    fixture.write_sys("class/hwmon/hwmon2/temp2_input", "48000\n");
    fixture.write_sys("class/hwmon/hwmon2/temp2_label", "Core 0\n");

    let mut sampler = Sampler::new(fixture.root());
    sampler.sample_cpu_temp();
    assert_eq!(f64_field(&sampler.snapshot(), "cpuTemp"), 52.0);
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_CPU_TEMP_HISTORY).unwrap()),
        vec![52.0]
    );

    // 缓存的是精确的 temp1_input fd；改写同一路径后立即生效，无需重新扫描。
    fixture.write_sys("class/hwmon/hwmon2/temp1_input", "56000\n");
    sampler.sample_cpu_temp();
    assert_eq!(f64_field(&sampler.snapshot(), "cpuTemp"), 56.0);
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_CPU_TEMP_HISTORY).unwrap()),
        vec![52.0, 56.0]
    );

    // 无已知 name 时按 label 优先级：Tctl 优于 Tdie。
    let label_fixture = Fixture::new("hwmon-label");
    label_fixture.write_sys("class/hwmon/hwmon0/name", "vendor\n");
    label_fixture.write_sys("class/hwmon/hwmon0/temp1_input", "39000\n");
    label_fixture.write_sys("class/hwmon/hwmon0/temp1_label", "ambient\n");
    label_fixture.write_sys("class/hwmon/hwmon3/name", "chip\n");
    label_fixture.write_sys("class/hwmon/hwmon3/temp1_input", "44000\n");
    label_fixture.write_sys("class/hwmon/hwmon3/temp1_label", "Tdie\n");
    label_fixture.write_sys("class/hwmon/hwmon2/name", "chip2\n");
    label_fixture.write_sys("class/hwmon/hwmon2/temp1_input", "45000\n");
    label_fixture.write_sys("class/hwmon/hwmon2/temp1_label", "Tctl\n");
    let mut label_sampler = Sampler::new(label_fixture.root());
    label_sampler.sample_cpu_temp();
    assert_eq!(f64_field(&label_sampler.snapshot(), "cpuTemp"), 45.0);
}

#[test]
fn fixture_gpu_hwmon_probe_and_missing_gpu_skip() {
    let fixture = Fixture::new("gpu");
    fixture.write_sys("class/hwmon/hwmon0/name", "i915\n");
    fixture.write_sys("class/hwmon/hwmon0/temp1_input", "41000\n");
    fixture.write_sys("class/hwmon/hwmon1/name", "amdgpu\n");
    fixture.write_sys("class/hwmon/hwmon1/temp1_label", "edge\n");
    fixture.write_sys("class/hwmon/hwmon1/temp1_input", "47000\n");

    let mut sampler = Sampler::new(fixture.root());
    let snapshot = sampler.snapshot();
    assert!(bool_field(&snapshot, "gpuAvailable"));
    assert_eq!(text_field(&snapshot, "gpuType"), "amd");
    assert_eq!(f64_field(&snapshot, "gpuTemp"), 0.0);
    let patch = sampler.sample_gpu();
    assert!(patch_has(&patch, "gpuTemp"));
    assert_eq!(f64_field(&sampler.snapshot(), "gpuTemp"), 47.0);
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_GPU_HISTORY).unwrap()),
        vec![47.0]
    );

    fixture.write_sys("class/hwmon/hwmon1/temp1_input", "51000\n");
    sampler.sample_gpu();
    assert_eq!(f64_field(&sampler.snapshot(), "gpuTemp"), 51.0);
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_GPU_HISTORY).unwrap()),
        vec![47.0, 51.0]
    );

    let intel_fixture = Fixture::new("gpu-intel");
    intel_fixture.write_sys("class/hwmon/hwmon0/name", "i915\n");
    intel_fixture.write_sys("class/hwmon/hwmon0/temp1_input", "43000\n");
    let mut intel_sampler = Sampler::new(intel_fixture.root());
    intel_sampler.sample_gpu();
    assert_eq!(text_field(&intel_sampler.snapshot(), "gpuType"), "intel");
    assert_eq!(f64_field(&intel_sampler.snapshot(), "gpuTemp"), 43.0);

    let none_fixture = Fixture::new("gpu-none");
    none_fixture.write_sys("class/hwmon/hwmon0/name", "acpitz\n");
    none_fixture.write_sys("class/hwmon/hwmon0/temp1_input", "32000\n");
    let mut none_sampler = Sampler::new(none_fixture.root());
    let snapshot = none_sampler.snapshot();
    assert!(!bool_field(&snapshot, "gpuAvailable"));
    assert_eq!(text_field(&snapshot, "gpuType"), "");
    assert_eq!(f64_field(&snapshot, "gpuTemp"), 0.0);
    assert!(none_sampler.sample_gpu().is_empty());
    assert!(samples_f64(&none_sampler.history(TOPIC_GPU_HISTORY).unwrap()).is_empty());
}

#[test]
fn fixture_cpu_freq_scaling_and_cpuinfo_fallback() {
    let fixture = Fixture::new("freq");
    fixture.write_sys(
        "devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
        "3200000\n",
    );
    fixture.write_sys(
        "devices/system/cpu/cpu0/cpufreq/scaling_max_freq",
        "4000000\n",
    );
    fixture.write_sys(
        "devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
        "3000000\n",
    );
    fixture.write_sys(
        "devices/system/cpu/cpu1/cpufreq/scaling_max_freq",
        "4000000\n",
    );

    let mut sampler = Sampler::new(fixture.root());
    assert_eq!(f64_field(&sampler.snapshot(), "cpuGlobalMaxFreq"), 4.0);
    let patch = sampler.sample_cpu_freq();
    let snapshot = sampler.snapshot();
    assert_eq!(text_field(&snapshot, "cpuFreq"), "3.1GHz");
    assert!((f64_field(&snapshot, "cpuFreqRatio") - 0.775).abs() < 1e-9);
    assert!(patch_has(&patch, "cpuFreq"));
    assert!(patch_has(&patch, "cpuFreqRatio"));

    fixture.write_sys(
        "devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
        "3600000\n",
    );
    fixture.write_sys(
        "devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
        "3400000\n",
    );
    sampler.sample_cpu_freq();
    let snapshot = sampler.snapshot();
    assert_eq!(text_field(&snapshot, "cpuFreq"), "3.5GHz");
    assert!((f64_field(&snapshot, "cpuFreqRatio") - 0.875).abs() < 1e-9);
    assert_eq!(f64_field(&snapshot, "cpuGlobalMaxFreq"), 4.0);

    let fallback = Fixture::new("freq-cpuinfo");
    fallback.write_proc(
        "cpuinfo",
        "processor\t: 0\ncpu MHz\t\t: 2800.000\n\nprocessor\t: 1\ncpu MHz\t\t: 3000.000\n",
    );
    let mut fallback_sampler = Sampler::new(fallback.root());
    fallback_sampler.sample_cpu_freq();
    let snapshot = fallback_sampler.snapshot();
    assert_eq!(text_field(&snapshot, "cpuFreq"), "2.9GHz");
    assert_eq!(f64_field(&snapshot, "cpuGlobalMaxFreq"), 3.5);
}

#[test]
fn fixture_network_speed_filters_virtual_and_handles_reset() {
    let fixture = Fixture::new("net");
    fixture.write_proc(
        "net/dev",
        &net_dev_text(&[
            ("lo", 5_000_000, 5_000_000),
            ("eth0", 1000, 500),
            ("enp1s0", 2000, 300),
            ("docker0", 99_999, 99_999),
            ("wg0", 77_777, 77_777),
            ("br-1234", 88_888, 88_888),
            ("tailscale0", 66_666, 66_666),
        ]),
    );
    let mut sampler = Sampler::new(fixture.root());
    let t0 = Instant::now();
    let first = sampler.sample_net(t0);
    assert!(first.is_empty());
    assert_eq!(f64_field(&sampler.snapshot(), "rxSpeed"), 0.0);
    assert_eq!(f64_field(&sampler.snapshot(), "txSpeed"), 0.0);
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_NET_RX_HISTORY).unwrap()),
        vec![0.0]
    );
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_NET_TX_HISTORY).unwrap()),
        vec![0.0]
    );

    fixture.write_proc(
        "net/dev",
        &net_dev_text(&[
            ("lo", 9_000_000, 9_000_000),
            ("eth0", 6000, 900),
            ("enp1s0", 3000, 600),
            ("docker0", 123_456, 123_456),
            ("wg0", 99_999, 99_999),
            ("br-1234", 99_999, 99_999),
            ("tailscale0", 99_999, 99_999),
        ]),
    );
    let t1 = t0 + Duration::from_secs(2);
    let patch = sampler.sample_net(t1);
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "rxSpeed"), 3000.0);
    assert_eq!(f64_field(&snapshot, "txSpeed"), 350.0);
    assert!(patch_has(&patch, "rxSpeed"));
    assert!(patch_has(&patch, "txSpeed"));
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_NET_RX_HISTORY).unwrap()),
        vec![0.0, 3000.0]
    );
    assert_eq!(
        samples_f64(&sampler.history(TOPIC_NET_TX_HISTORY).unwrap()),
        vec![0.0, 350.0]
    );

    // 计数器重置（如 WiFi 重连）不得产生负速率。
    fixture.write_proc(
        "net/dev",
        &net_dev_text(&[("eth0", 10, 10), ("enp1s0", 0, 0)]),
    );
    sampler.sample_net(t1 + Duration::from_secs(1));
    let snapshot = sampler.snapshot();
    assert_eq!(f64_field(&snapshot, "rxSpeed"), 0.0);
    assert_eq!(f64_field(&snapshot, "txSpeed"), 0.0);
}

#[test]
fn fixture_mounts_filtering_dedupe_and_statvfs_disk_maps() {
    let fixture = Fixture::new("disk");
    let disk_root = fixture.path().join("disk root");
    let disk_boot = fixture.path().join("disk_boot");
    let disk_ssh = fixture.path().join("disk_ssh");
    let disk_bind = fixture.path().join("disk_bind");
    let disk_tmp = fixture.path().join("disk_tmp");
    let disk_overlay = fixture.path().join("disk_overlay");
    let disk_snap = fixture.path().join("disk_snap");
    for dir in [
        &disk_root,
        &disk_boot,
        &disk_ssh,
        &disk_bind,
        &disk_tmp,
        &disk_overlay,
        &disk_snap,
    ] {
        fs::create_dir_all(dir).expect("create mountpoint fixture dir");
    }
    let root_escaped = disk_root.to_string_lossy().replace(' ', "\\040");
    let boot = disk_boot.to_string_lossy();
    let ssh = disk_ssh.to_string_lossy();
    let bind = disk_bind.to_string_lossy();
    let tmp = disk_tmp.to_string_lossy();
    let overlay = disk_overlay.to_string_lossy();
    let snap = disk_snap.to_string_lossy();
    fixture.write_proc(
        "mounts",
        &format!(
            "\
/dev/sda2 {root_escaped} ext4 rw,relatime 0 0
proc {tmp} proc rw 0 0
sysfs {tmp} sysfs rw 0 0
tmpfs {tmp} tmpfs rw 0 0
devtmpfs {tmp} devtmpfs rw 0 0
overlay {overlay} overlay rw 0 0
squashfs {snap} squashfs ro 0 0
/dev/sda2 {bind} ext4 rw 0 0
/dev/sda1 {boot} vfat rw 0 0
user@host:/ {ssh} fuse.sshfs rw 0 0
/dev/sda1 {boot} vfat rw 0 0
"
        ),
    );
    let mut sampler = Sampler::new(fixture.root());
    let patch = sampler.sample_disk();
    let snapshot = sampler.snapshot();

    let percents = map_f64(&snapshot, "diskPercents");
    let avail_percents = map_f64(&snapshot, "diskAvailPercents");
    let used_gb = map_f64(&snapshot, "diskUsedGb");
    let available_gb = map_f64(&snapshot, "diskAvailableGb");
    let size_gb = map_f64(&snapshot, "diskSizeGb");
    let expected_keys: Vec<String> = [&disk_root, &disk_boot, &disk_ssh]
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(percents.len(), 3, "pseudo/duplicate mounts leaked: {percents:?}");
    for key in &expected_keys {
        assert!(percents.contains_key(key), "missing mount {key}");
        assert!(avail_percents.contains_key(key));
        assert!(used_gb.contains_key(key));
        assert!(available_gb.contains_key(key));
        assert!(size_gb.contains_key(key));
        assert!((0.0..=100.0).contains(&percents[key]));
        assert!((0.0..=100.0).contains(&avail_percents[key]));
        assert!(size_gb[key] > 0.0);
        assert!(used_gb[key] >= 0.0);
        assert!(available_gb[key] >= 0.0);
    }
    assert_eq!(percents.keys().collect::<Vec<_>>(), size_gb.keys().collect::<Vec<_>>());
    assert!(!percents.contains_key(&disk_tmp.to_string_lossy().into_owned()));
    assert!(!percents.contains_key(&disk_overlay.to_string_lossy().into_owned()));
    assert!(!percents.contains_key(&disk_snap.to_string_lossy().into_owned()));
    assert!(!percents.contains_key(&disk_bind.to_string_lossy().into_owned()));
    assert!(patch_has(&patch, "diskPercents"));
    assert!(patch_has(&patch, "diskSizeGb"));
    for key in &expected_keys {
        let topic = format!("{DISK_HISTORY_PREFIX}{key}");
        assert_eq!(
            samples_f64(&sampler.history(&topic).unwrap()),
            vec![percents[key]]
        );
        assert!(sampler.history_topics().contains(&topic));
    }
    assert!(sampler
        .history(&format!("{DISK_HISTORY_PREFIX}/proc"))
        .is_none());

    let second = sampler.sample_disk();
    assert!(second.is_empty(), "unchanged disk must not patch: {second:?}");
    let root_topic = format!("{DISK_HISTORY_PREFIX}{}", disk_root.to_string_lossy());
    assert_eq!(samples_f64(&sampler.history(&root_topic).unwrap()).len(), 2);
    for _ in 0..12 {
        sampler.sample_disk();
    }
    assert_eq!(samples_f64(&sampler.history(&root_topic).unwrap()).len(), 10);
}

#[test]
fn fixture_ring_histories_cap_at_sixty_samples() {
    let fixture = Fixture::new("ring");
    fixture.write_proc("meminfo", MEMINFO_FIXTURE);
    fixture.write_proc("net/dev", &net_dev_text(&[("eth0", 0, 0)]));
    let mut sampler = Sampler::new(fixture.root());
    let t0 = Instant::now();
    sampler.sample_net(t0);

    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    for step in 1..=65u64 {
        rx_total += step * 1000;
        tx_total += step * 500;
        fixture.write_proc("net/dev", &net_dev_text(&[("eth0", rx_total, tx_total)]));
        sampler.sample_net(t0 + Duration::from_secs(step));
        let snapshot = sampler.snapshot();
        assert_eq!(f64_field(&snapshot, "rxSpeed"), (step * 1000) as f64);
        assert_eq!(f64_field(&snapshot, "txSpeed"), (step * 500) as f64);
    }
    assert_eq!(HISTORY_CAPACITY, 60);
    let rx_samples = samples_f64(&sampler.history(TOPIC_NET_RX_HISTORY).unwrap());
    assert_eq!(rx_samples.len(), 60);
    assert_eq!(rx_samples[0], 6000.0);
    assert_eq!(rx_samples[59], 65000.0);
    let tx_samples = samples_f64(&sampler.history(TOPIC_NET_TX_HISTORY).unwrap());
    assert_eq!(tx_samples.len(), 60);
    assert_eq!(tx_samples[0], 3000.0);
    assert_eq!(tx_samples[59], 32500.0);

    for _ in 0..65 {
        sampler.sample_mem();
    }
    let mem_samples = samples_f64(&sampler.history(TOPIC_MEM_HISTORY).unwrap());
    assert_eq!(mem_samples.len(), 60);
    assert!(mem_samples.iter().all(|value| *value == 75.0));
}

#[test]
fn lifecycle_dormant_on_demand_refcount_and_unsubscribe_silence() {
    let fixture = Fixture::new("life");
    fixture.write_proc("stat", CPU_STAT_INITIAL);
    fixture.write_proc("meminfo", MEMINFO_FIXTURE);
    fixture.write_proc("loadavg", "0.10 0.20 0.30 1/10 100\n");
    fixture.write_proc("net/dev", &net_dev_text(&[("eth0", 1000, 500)]));
    fixture.write_proc("mounts", "proc /proc proc rw 0 0\n");

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["sysstat".to_owned()]));
    let mut handle = start(hub.clone(), fixture.root()).expect("start sysstat");
    let (client1, rx1) = welcomed_direct_client(&hub, 128);

    // 0 订阅：线程保持休眠，不发布任何状态与帧。
    thread::sleep(Duration::from_millis(150));
    assert!(hub.cached_topics().is_empty());
    assert!(matches!(
        rx1.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));

    // 0 -> 1：立即收到完整快照。
    let subscribed_at = Instant::now();
    hub.handle(
        client1,
        Message::Sub(Topics {
            topics: vec![TOPIC_SYSSTAT.to_owned()],
        }),
    )
    .expect("subscribe sysstat");
    let snapshot = match recv_sink_message(&rx1) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, TOPIC_SYSSTAT);
            assert!(subscribed_at.elapsed() < Duration::from_millis(800));
            snapshot
        }
        other => panic!("expected immediate snapshot, got {other:?}"),
    };
    assert_eq!(f64_field(&snapshot.state, "loadAvg1"), 0.1);
    assert_eq!(f64_field(&snapshot.state, "memTotalGb"), 1.0);
    assert_eq!(u64_field(&snapshot.state, "nproc"), 2);

    // 1s 节拍只发变化字段的 patch。
    fixture.write_proc("stat", CPU_STAT_SECOND);
    let patch = match recv_sink_message(&rx1) {
        Message::Patch(patch) => {
            assert_eq!(patch.topic, TOPIC_SYSSTAT);
            patch
        }
        other => panic!("expected cpu patch, got {other:?}"),
    };
    assert_eq!(
        patch.fields.get("cpuUsage"),
        Some(&Value::Float(75.0))
    );
    assert_eq!(
        patch.fields.get("coresUsage").map(|v| array_f64(&Value::object([("coresUsage", v.clone())]), "coresUsage")),
        Some(vec![83.3, 62.5])
    );
    assert!(
        wait_until(
            || {
                hub.cached_state(TOPIC_CPU_HISTORY)
                    .map(|(_, state)| samples_f64(&state) == vec![75.0])
                    .unwrap_or(false)
            },
            Duration::from_secs(1)
        ),
        "cpu_history did not update"
    );

    // 历史 topic 订阅也计入活跃引用；此时退订 sysstat 仍应继续采样。
    let (client2, rx2) = welcomed_direct_client(&hub, 128);
    hub.handle(
        client2,
        Message::Sub(Topics {
            topics: vec![TOPIC_CPU_HISTORY.to_owned()],
        }),
    )
    .expect("subscribe cpu_history");
    match recv_sink_message(&rx2) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, TOPIC_CPU_HISTORY);
            assert_eq!(samples_f64(&snapshot.state), vec![75.0]);
        }
        other => panic!("expected cached history snapshot, got {other:?}"),
    }
    hub.handle(
        client1,
        Message::Unsub(Topics {
            topics: vec![TOPIC_SYSSTAT.to_owned()],
        }),
    )
    .expect("unsubscribe sysstat");
    fixture.write_proc("stat", CPU_STAT_THIRD);
    assert!(
        wait_until(
            || {
                hub.cached_state(TOPIC_SYSSTAT)
                    .map(|(_, state)| f64_field(&state, "cpuUsage") == 0.0)
                    .unwrap_or(false)
            },
            Duration::from_secs(3)
        ),
        "sampler stopped while a history topic was still subscribed"
    );

    // 退订最后一个 sysstat* topic：立即停止发布，即使夹具继续变化。
    hub.handle(
        client2,
        Message::Unsub(Topics {
            topics: vec![TOPIC_CPU_HISTORY.to_owned()],
        }),
    )
    .expect("unsubscribe cpu_history");
    thread::sleep(Duration::from_millis(120));
    let (cached_rev, _) = hub.cached_state(TOPIC_SYSSTAT).expect("cached sysstat");
    drain(&rx1);
    drain(&rx2);
    fixture.write_proc("stat", CPU_STAT_FOURTH);
    thread::sleep(Duration::from_millis(1250));
    assert_eq!(
        hub.cached_state(TOPIC_SYSSTAT).expect("cached sysstat").0,
        cached_rev,
        "idle sampler kept publishing"
    );
    assert_eq!(
        f64_field(&hub.cached_state(TOPIC_SYSSTAT).unwrap().1, "cpuUsage"),
        0.0
    );
    assert!(matches!(
        rx2.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));

    handle.shutdown();
}

#[test]
fn refresh_rpc_samples_immediately_even_when_idle() {
    let fixture = Fixture::new("refresh");
    fixture.write_proc("stat", CPU_STAT_INITIAL);
    fixture.write_proc("meminfo", MEMINFO_FIXTURE);
    fixture.write_proc("loadavg", "0.10 0.20 0.30 1/10 100\n");
    fixture.write_proc("net/dev", &net_dev_text(&[("eth0", 1000, 500)]));
    fixture.write_proc("mounts", "proc /proc proc rw 0 0\n");

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["sysstat".to_owned()]));
    let mut handle = start(hub.clone(), fixture.root()).expect("start sysstat");
    let (client, rx) = welcomed_direct_client(&hub, 256);

    fixture.write_proc("loadavg", "1.23 2.34 3.45 1/2 3\n");
    hub.handle(
        client,
        Message::Call(Call {
            id: 1,
            method: "sysstat.refresh".to_owned(),
            args: empty_args(),
        }),
    )
    .expect("call refresh");
    let reply = wait_for_reply(&rx, 1);
    assert!(reply.ok, "refresh failed: {:?}", reply.error);
    assert_eq!(
        reply
            .result
            .as_ref()
            .and_then(|value| value.as_bool("refreshed")),
        Some(true)
    );
    let (_, cached) = hub.cached_state(TOPIC_SYSSTAT).expect("refresh cached state");
    assert_eq!(f64_field(&cached, "loadAvg1"), 1.23);
    for topic in HISTORY_TOPICS {
        assert!(
            hub.cached_state(topic).is_some(),
            "refresh did not publish history {topic}"
        );
    }
    assert_eq!(
        samples_f64(&hub.cached_state(TOPIC_MEM_HISTORY).unwrap().1),
        vec![75.0]
    );

    // 订阅后刷新：进入分层节拍并立即发布最新全量快照。
    hub.handle(
        client,
        Message::Sub(Topics {
            topics: vec![TOPIC_SYSSTAT.to_owned()],
        }),
    )
    .expect("subscribe sysstat");
    let _activation = match recv_sink_message(&rx) {
        Message::Snapshot(snapshot) => snapshot,
        other => panic!("expected activation snapshot, got {other:?}"),
    };
    thread::sleep(Duration::from_millis(120));
    drain(&rx);

    fixture.write_proc("stat", CPU_STAT_SECOND);
    fixture.write_proc("loadavg", "2.34 3.45 4.56 1/2 3\n");
    hub.handle(
        client,
        Message::Call(Call {
            id: 2,
            method: "sysstat.refresh".to_owned(),
            args: empty_args(),
        }),
    )
    .expect("call active refresh");
    let mut saw_refreshed_snapshot = false;
    loop {
        let frame = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("refresh response frame");
        match decode_message(&frame).expect("decode refresh frame") {
            Message::Reply(reply) if reply.id == 2 => {
                assert!(reply.ok, "active refresh failed: {:?}", reply.error);
                break;
            }
            Message::Snapshot(snapshot) if snapshot.topic == TOPIC_SYSSTAT => {
                if f64_field(&snapshot.state, "loadAvg1") == 2.34 {
                    assert_eq!(f64_field(&snapshot.state, "cpuUsage"), 75.0);
                    saw_refreshed_snapshot = true;
                }
            }
            _ => {}
        }
    }
    assert!(
        saw_refreshed_snapshot,
        "active refresh did not publish updated snapshot"
    );
    let (_, cached) = hub.cached_state(TOPIC_SYSSTAT).expect("cached after refresh");
    assert_eq!(f64_field(&cached, "loadAvg1"), 2.34);
    assert_eq!(f64_field(&cached, "cpuUsage"), 75.0);
    let cpu_history = samples_f64(&hub.cached_state(TOPIC_CPU_HISTORY).unwrap().1);
    assert_eq!(cpu_history.last().copied(), Some(75.0));
    let mem_history = samples_f64(&hub.cached_state(TOPIC_MEM_HISTORY).unwrap().1);
    assert!(mem_history.len() >= 2);
    let net_rx_history = samples_f64(&hub.cached_state(TOPIC_NET_RX_HISTORY).unwrap().1);
    assert!(net_rx_history.len() >= 2);

    handle.shutdown();
}

#[test]
fn host_fast_path_sampling_latency_is_low() {
    let mut sampler = Sampler::new(SysRoot::host());
    let start = Instant::now();
    let _ = sampler.sample_all(start);
    let mut timings = Vec::with_capacity(100);
    for index in 0..100u64 {
        let now = start + Duration::from_secs(index + 1);
        let begin = Instant::now();
        let _ = sampler.sample_cpu();
        let _ = sampler.sample_cpu_temp();
        let _ = sampler.sample_mem();
        let _ = sampler.sample_net(now);
        let _ = sampler.sample_load();
        timings.push(begin.elapsed().as_nanos() as f64 / 1000.0);
        thread::sleep(Duration::from_millis(2));
    }
    timings.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = timings[timings.len() / 2];
    let p95 = timings[timings.len() * 95 / 100];
    println!(
        "sysstat host fast path (CPU+Temp+Mem+Net+Load): median {median:.1} µs, p95 {p95:.1} µs, min {:.1} µs",
        timings[0]
    );
    assert!(
        median < 500.0,
        "fast path median {median:.1} µs is not well below 1 ms"
    );
}

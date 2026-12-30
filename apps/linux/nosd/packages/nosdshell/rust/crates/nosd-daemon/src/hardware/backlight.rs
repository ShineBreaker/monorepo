//! 亮度域：sysfs 背光扫描、login1 SetBrightness 优先写入与按需 DDC 外部显示器控制。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use nosd_protocol::{Call, Value};

use crate::hub::SharedHub;
use crate::rpc::{error_reply, ok_reply};

use super::{
    arg_f64, check_args, connect_system_blocking, opt_f64, opt_text, TopicState, TOPIC_BRIGHTNESS,
};

const DEFAULT_STEP: f64 = 0.05;

#[derive(Clone, Debug, PartialEq)]
pub struct BacklightDevice {
    pub name: String,
    pub path: PathBuf,
    pub device_type: String,
    pub raw: u32,
    pub max: u32,
}

impl BacklightDevice {
    pub fn brightness(&self) -> f64 {
        if self.max == 0 {
            return 0.0;
        }
        (self.raw as f64 / self.max as f64).clamp(0.0, 1.0)
    }

    pub fn percent(&self) -> u32 {
        (self.brightness() * 100.0).round().clamp(0.0, 100.0) as u32
    }

    pub fn to_row(&self) -> Value {
        Value::object([
            ("key", Value::from(self.name.clone())),
            ("device", Value::from(self.name.clone())),
            ("path", Value::from(self.path.to_string_lossy().into_owned())),
            ("type", Value::from(self.device_type.clone())),
            ("brightness", Value::from(self.brightness())),
            ("percent", Value::from(self.percent())),
            ("rawBrightness", Value::from(self.raw)),
            ("maxBrightness", Value::from(self.max)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DdcMonitor {
    pub bus: String,
    pub model: String,
    pub connector: String,
    pub brightness: f64,
}

impl DdcMonitor {
    pub fn percent(&self) -> u32 {
        (self.brightness * 100.0).round().clamp(0.0, 100.0) as u32
    }

    pub fn to_value(&self) -> Value {
        Value::object([
            ("device", Value::from(format!("ddc:{}", self.bus))),
            ("bus", Value::from(self.bus.clone())),
            ("model", Value::from(self.model.clone())),
            ("connector", Value::from(self.connector.clone())),
            ("type", Value::from("ddc")),
            ("brightness", Value::from(self.brightness.clamp(0.0, 1.0))),
            ("percent", Value::from(self.percent())),
        ])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BacklightSnapshot {
    pub devices: Vec<BacklightDevice>,
    pub ddc: Vec<DdcMonitor>,
}

impl BacklightSnapshot {
    pub fn empty() -> Self {
        Self {
            devices: Vec::new(),
            ddc: Vec::new(),
        }
    }

    pub fn available(&self) -> bool {
        !self.devices.is_empty()
    }

    pub fn primary(&self) -> Option<&BacklightDevice> {
        self.devices.first()
    }

    pub fn to_value(&self) -> Value {
        let primary = self.primary();
        Value::object([
            ("available", Value::Bool(self.available())),
            (
                "brightness",
                Value::from(primary.map(BacklightDevice::brightness).unwrap_or(0.0)),
            ),
            (
                "percent",
                Value::from(primary.map(BacklightDevice::percent).unwrap_or(0)),
            ),
            (
                "device",
                Value::from(
                    primary
                        .map(|device| device.name.clone())
                        .unwrap_or_default(),
                ),
            ),
            (
                "rows",
                Value::Array(self.devices.iter().map(BacklightDevice::to_row).collect()),
            ),
            (
                "ddc",
                Value::Array(self.ddc.iter().map(DdcMonitor::to_value).collect()),
            ),
        ])
    }
}

fn type_priority(kind: &str) -> u8 {
    match kind {
        "raw" => 3,
        "platform" => 2,
        "firmware" => 1,
        _ => 0,
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|text| text.trim().to_owned())
}

fn read_u32(path: &Path) -> Option<u32> {
    read_trimmed(path).and_then(|text| text.parse::<u32>().ok())
}

/// 扫描 `<sys_root>/class/backlight/*`，按 raw > platform > firmware（同级按最大亮度与名称）排序。
pub fn scan(sys_root: &Path) -> BacklightSnapshot {
    let base = sys_root.join("class/backlight");
    let Ok(entries) = fs::read_dir(&base) else {
        return BacklightSnapshot::empty();
    };
    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(raw) = read_u32(&path.join("brightness")) else {
            continue;
        };
        let Some(max) = read_u32(&path.join("max_brightness")) else {
            continue;
        };
        if max == 0 {
            continue;
        }
        let device_type = read_trimmed(&path.join("type"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        devices.push(BacklightDevice {
            name: name.to_owned(),
            path,
            device_type,
            raw: raw.min(max),
            max,
        });
    }
    devices.sort_by(|a, b| {
        type_priority(&b.device_type)
            .cmp(&type_priority(&a.device_type))
            .then_with(|| b.max.cmp(&a.max))
            .then_with(|| a.name.cmp(&b.name))
    });
    BacklightSnapshot {
        devices,
        ddc: Vec::new(),
    }
}

fn resolve_device<'a>(
    snapshot: &'a BacklightSnapshot,
    requested: Option<&str>,
) -> Result<&'a BacklightDevice, String> {
    match requested {
        None => snapshot
            .primary()
            .ok_or_else(|| "no backlight device available".to_owned()),
        Some(device) => {
            let trimmed = device.trim().trim_end_matches('/');
            let name = if trimmed.starts_with("/sys/class/backlight/") {
                trimmed
                    .strip_prefix("/sys/class/backlight/")
                    .unwrap_or(trimmed)
            } else {
                Path::new(trimmed)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(trimmed)
            };
            snapshot
                .devices
                .iter()
                .find(|candidate| candidate.name == name || candidate.path.ends_with(trimmed))
                .ok_or_else(|| format!("unknown backlight device: {device}"))
        }
    }
}

fn clamp_unit(value: f64) -> Result<f64, String> {
    if !value.is_finite() {
        return Err("brightness value must be finite".to_owned());
    }
    Ok(value.clamp(0.0, 1.0))
}

fn raw_value(device: &BacklightDevice, value: f64) -> u32 {
    (clamp_unit(value).unwrap_or(0.0) * device.max as f64)
        .round()
        .clamp(0.0, device.max as f64) as u32
}

fn write_sysfs(device: &BacklightDevice, raw: u32) -> Result<(), String> {
    let raw = raw.min(device.max);
    fs::write(device.path.join("brightness"), format!("{raw}\n"))
        .map_err(|err| format!("write {}: {err}", device.path.join("brightness").display()))
}

fn write_logind(bus: Option<&str>, device: &str, raw: u32) -> Result<(), String> {
    let conn = connect_system_blocking(bus)?;
    let call_session = |path: &str| -> Result<(), String> {
        conn.call_method(
            Some("org.freedesktop.login1"),
            path,
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("backlight", device, raw),
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
    };

    if call_session("/org/freedesktop/login1/session/self").is_ok() {
        return Ok(());
    }

    let session_path = conn
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "GetSessionByPID",
            &(u32::from(std::process::id()),),
        )
        .map_err(|err| err.to_string())?
        .body()
        .deserialize::<zbus::zvariant::OwnedObjectPath>()
        .map_err(|err| err.to_string())?
        .to_string();
    call_session(&session_path)
}

/// 构造 ddcutil setvcp 参数（纯函数便于测试）。
pub fn ddc_set_args(bus: &str, percent: u32) -> Vec<String> {
    vec![
        "-b".to_owned(),
        bus.to_owned(),
        "--noverify".to_owned(),
        "--async".to_owned(),
        "--enable-dynamic-sleep".to_owned(),
        "--sleep-multiplier=0.05".to_owned(),
        "setvcp".to_owned(),
        "10".to_owned(),
        percent.min(100).to_string(),
    ]
}

fn parse_ddc_device(device: &str) -> Option<&str> {
    let trimmed = device.trim();
    trimmed
        .strip_prefix("ddc:")
        .or_else(|| trimmed.strip_prefix("external:"))
        .map(str::trim)
        .filter(|bus| !bus.is_empty())
}

fn spawn_ddc_set(bus: &str, percent: u32) -> Result<(), String> {
    let args = ddc_set_args(bus, percent.min(100));
    let mut child = Command::new("ddcutil")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("ddcutil: {err}"))?;
    std::thread::Builder::new()
        .name("nosd-ddc".to_owned())
        .spawn(move || {
            let _ = child.wait();
        })
        .map(|_| ())
        .map_err(|err| format!("spawn ddc wait thread: {err}"))
}

/// 解析 `ddcutil detect` 文本为 DDC 显示器列表（跳过不支持 DDC/CI 的显示器）。
pub fn parse_ddc_detect(text: &str) -> Vec<DdcMonitor> {
    let mut monitors = Vec::new();
    for block in text.split("\n\n") {
        let trimmed = block.trim();
        if trimmed.is_empty()
            || block.contains("This monitor does not support DDC/CI")
            || block.contains("Invalid display")
        {
            continue;
        }
        let mut model = String::new();
        let mut bus = String::new();
        let mut connector = String::new();
        for line in block.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("Model:") {
                model = rest.trim().to_owned();
            }
            if let Some(pos) = line.find("I2C bus:") {
                let rest = &line[pos + "I2C bus:".len()..];
                if let Some(pos) = rest.find("i2c-") {
                    bus = rest[pos + "i2c-".len()..]
                        .chars()
                        .take_while(|ch| ch.is_ascii_digit())
                        .collect();
                }
            }
            let connector_pos = line
                .find("DRM connector:")
                .or_else(|| line.find("DRM_connector:"));
            if let Some(pos) = connector_pos {
                let rest = line[pos + "DRM connector:".len()..].trim();
                if let Some(after_card) = rest.strip_prefix("card") {
                    let after_digits: String = after_card
                        .chars()
                        .skip_while(|ch| ch.is_ascii_digit())
                        .collect();
                    connector = after_digits
                        .strip_prefix('-')
                        .unwrap_or(rest)
                        .trim()
                        .to_owned();
                } else {
                    connector = rest.to_owned();
                }
            }
        }
        if !bus.is_empty() {
            monitors.push(DdcMonitor {
                bus,
                model,
                connector,
                brightness: 0.5,
            });
        }
    }
    monitors
}

/// 解析 `ddcutil getvcp 10 --brief` 输出的 `VCP 10 C <cur> <max>`。
pub fn parse_ddc_brightness(text: &str) -> Option<f64> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() < 5 || tokens[0] != "VCP" {
        return None;
    }
    let current: f64 = tokens[3].parse().ok()?;
    let max: f64 = tokens[4].parse().ok()?;
    if !current.is_finite() || !max.is_finite() || max <= 0.0 {
        return None;
    }
    Some((current / max).clamp(0.0, 1.0))
}

fn read_ddc_brightness(bus: &str) -> Option<f64> {
    let output = Command::new("ddcutil")
        .args([
            "-b",
            bus,
            "--enable-dynamic-sleep",
            "--sleep-multiplier=0.05",
            "getvcp",
            "10",
            "--brief",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ddc_brightness(&String::from_utf8_lossy(&output.stdout))
}

fn detect_ddc_monitors() -> Vec<DdcMonitor> {
    let Ok(output) = Command::new("ddcutil")
        .args([
            "detect",
            "--enable-dynamic-sleep",
            "--sleep-multiplier=0.5",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let mut monitors = parse_ddc_detect(&String::from_utf8_lossy(&output.stdout));
    for monitor in &mut monitors {
        if let Some(level) = read_ddc_brightness(&monitor.bus) {
            monitor.brightness = level;
        }
    }
    monitors
}

struct BacklightInner {
    snapshot: BacklightSnapshot,
    topic: TopicState,
    ddc_levels: std::collections::HashMap<String, f64>,
}

pub struct BacklightService {
    sys_root: PathBuf,
    bus: Option<String>,
    inner: Mutex<BacklightInner>,
}

impl BacklightService {
    fn publish(&self) -> Value {
        let mut snapshot = scan(&self.sys_root);
        let mut inner = self.inner.lock().expect("backlight lock poisoned");
        snapshot.ddc = inner.snapshot.ddc.clone();
        for monitor in &mut snapshot.ddc {
            if let Some(level) = inner.ddc_levels.get(&monitor.bus) {
                monitor.brightness = *level;
            }
        }
        let value = snapshot.to_value();
        inner.snapshot = snapshot;
        inner.topic.update(value.clone());
        value
    }

    fn refresh(&self, detect_ddc: bool) -> Value {
        if detect_ddc {
            let monitors = detect_ddc_monitors();
            let levels: std::collections::HashMap<String, f64> = monitors
                .iter()
                .map(|monitor| (monitor.bus.clone(), monitor.brightness))
                .collect();
            let mut inner = self.inner.lock().expect("backlight lock poisoned");
            inner.ddc_levels = levels;
            inner.snapshot.ddc = monitors;
        }
        self.publish()
    }

    fn set_brightness_value(
        &self,
        value: f64,
        device: Option<&str>,
    ) -> Result<Value, String> {
        let clamped = clamp_unit(value)?;
        if let Some(requested) = device {
            if let Some(bus) = parse_ddc_device(requested) {
                let percent = (clamped * 100.0).round().clamp(0.0, 100.0) as u32;
                spawn_ddc_set(bus, percent)?;
                {
                    let mut inner = self.inner.lock().expect("backlight lock poisoned");
                    inner.ddc_levels.insert(bus.to_owned(), clamped);
                    if let Some(monitor) = inner.snapshot.ddc.iter_mut().find(|m| m.bus == bus) {
                        monitor.brightness = clamped;
                    }
                }
                self.publish();
                return Ok(Value::object([
                    ("device", Value::from(requested.to_owned())),
                    ("ddc", Value::Bool(true)),
                    ("brightness", Value::from(clamped)),
                    ("percent", Value::from(percent)),
                ]));
            }
        }

        let target = {
            let inner = self.inner.lock().expect("backlight lock poisoned");
            resolve_device(&inner.snapshot, device)?.clone()
        };
        let raw = raw_value(&target, clamped);
        if write_logind(self.bus.as_deref(), &target.name, raw).is_err() {
            write_sysfs(&target, raw)?;
        }
        self.publish();
        let updated = {
            let inner = self.inner.lock().expect("backlight lock poisoned");
            resolve_device(&inner.snapshot, Some(&target.name))
                .map(Clone::clone)
                .ok()
        };
        let (brightness, percent) = updated
            .as_ref()
            .map(|device| (device.brightness(), device.percent()))
            .unwrap_or((clamped, (clamped * 100.0).round() as u32));
        Ok(Value::object([
            ("device", Value::from(target.name)),
            ("brightness", Value::from(brightness)),
            ("percent", Value::from(percent)),
        ]))
    }

    fn step_brightness(&self, step: Option<f64>, device: Option<&str>, up: bool) -> Result<Value, String> {
        let step = step.unwrap_or(DEFAULT_STEP);
        if !step.is_finite() {
            return Err("step must be finite".to_owned());
        }
        let delta = if up { step } else { -step };

        if let Some(requested) = device {
            if let Some(bus) = parse_ddc_device(requested) {
                let current = {
                    let inner = self.inner.lock().expect("backlight lock poisoned");
                    inner
                        .ddc_levels
                        .get(bus)
                        .copied()
                        .or_else(|| {
                            inner
                                .snapshot
                                .ddc
                                .iter()
                                .find(|monitor| monitor.bus == bus)
                                .map(|monitor| monitor.brightness)
                        })
                        .unwrap_or(0.5)
                };
                let next = clamp_unit(current + delta)?;
                return self.set_brightness_value(next, Some(requested));
            }
        }

        let (current, name) = {
            let inner = self.inner.lock().expect("backlight lock poisoned");
            let target = resolve_device(&inner.snapshot, device)?;
            (target.brightness(), target.name.clone())
        };
        let next = clamp_unit(current + delta)?;
        self.set_brightness_value(next, Some(&name))
    }
}

pub fn start(hub: &SharedHub, options: &super::HardwareOptions) -> Arc<BacklightService> {
    let snapshot = scan(&options.sys_root);
    let topic = TopicState::new(hub, TOPIC_BRIGHTNESS);
    let service = Arc::new(BacklightService {
        sys_root: options.sys_root.clone(),
        bus: options.system_bus.clone(),
        inner: Mutex::new(BacklightInner {
            snapshot: snapshot.clone(),
            topic,
            ddc_levels: std::collections::HashMap::new(),
        }),
    });
    service.publish();

    let set_service = service.clone();
    hub.register_rpc("hardware.set_brightness", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let value = match arg_f64(call, "value") {
            Ok(value) => value,
            Err(err) => return error_reply(call, err),
        };
        let device = match opt_text(call, "device") {
            Ok(device) => device,
            Err(err) => return error_reply(call, err),
        };
        match set_service.set_brightness_value(value, device) {
            Ok(result) => ok_reply(call, result),
            Err(err) => error_reply(call, err),
        }
    });

    let inc_service = service.clone();
    hub.register_rpc("hardware.increase_brightness", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let step = match opt_f64(call, "step") {
            Ok(step) => step,
            Err(err) => return error_reply(call, err),
        };
        let device = match opt_text(call, "device") {
            Ok(device) => device,
            Err(err) => return error_reply(call, err),
        };
        match inc_service.step_brightness(step, device, true) {
            Ok(result) => ok_reply(call, result),
            Err(err) => error_reply(call, err),
        }
    });

    let dec_service = service.clone();
    hub.register_rpc("hardware.decrease_brightness", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let step = match opt_f64(call, "step") {
            Ok(step) => step,
            Err(err) => return error_reply(call, err),
        };
        let device = match opt_text(call, "device") {
            Ok(device) => device,
            Err(err) => return error_reply(call, err),
        };
        match dec_service.step_brightness(step, device, false) {
            Ok(result) => ok_reply(call, result),
            Err(err) => error_reply(call, err),
        }
    });

    let refresh_service = service.clone();
    hub.register_rpc("hardware.refresh_brightness", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let detect_ddc = match call.args.get("ddc") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return error_reply(call, "argument ddc must be a bool".to_owned()),
        };
        ok_reply(call, refresh_service.refresh(detect_ddc))
    });

    service
}

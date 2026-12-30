//! 主机信息域：一次性解析 os-release / hostname / 内核 / uptime，RPC 按需计算运行时长。

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nosd_protocol::{Call, Value};

use crate::hub::SharedHub;
use crate::rpc::{error_reply, ok_reply};

use super::{check_args, TopicState, TOPIC_HOST};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsRelease {
    pub id: String,
    pub name: String,
    pub pretty_name: String,
    pub logo: String,
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            let inner = &value[1..value.len() - 1];
            if first == b'"' {
                let mut out = String::with_capacity(inner.len());
                let mut chars = inner.chars();
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => out.push(escaped),
                            Some(other) => {
                                out.push('\\');
                                out.push(other);
                            }
                            None => out.push('\\'),
                        }
                    } else {
                        out.push(ch);
                    }
                }
                return out;
            }
            return inner.to_owned();
        }
    }
    value.to_owned()
}

/// 解析 os-release 文本（KEY=VALUE，支持单双引号与常见反斜杠转义）。
pub fn parse_os_release(text: &str) -> OsRelease {
    let mut values = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        values.insert(key.to_owned(), unquote(value));
    }
    let get = |key: &str| values.get(key).cloned().unwrap_or_default();
    let id = get("ID").to_ascii_lowercase();
    let name = get("NAME");
    let mut pretty = get("PRETTY_NAME");
    if pretty.is_empty() {
        pretty = if !name.is_empty() { name.clone() } else { id.clone() };
    }
    OsRelease {
        id,
        name,
        pretty_name: pretty,
        logo: get("LOGO"),
    }
}

fn read_first_line(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().and_then(|text| {
        text.lines()
            .next()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn read_conf_hostname(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut found = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.eq_ignore_ascii_case("HOSTNAME") {
            let value = unquote(value);
            if !value.trim().is_empty() {
                found = Some(value.trim().to_owned());
            }
        }
    }
    found
}

fn read_hostname(etc_root: &Path, proc_root: &Path) -> String {
    read_first_line(&etc_root.join("hostname"))
        .or_else(|| read_conf_hostname(&etc_root.join("conf.d/hostname")))
        .or_else(|| read_first_line(&proc_root.join("sys/kernel/hostname")))
        .unwrap_or_default()
}

fn read_uptime_seconds(proc_root: &Path) -> f64 {
    let Ok(text) = fs::read_to_string(proc_root.join("uptime")) else {
        return 0.0;
    };
    let Some(token) = text.split_whitespace().next() else {
        return 0.0;
    };
    token
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .unwrap_or(0.0)
}

/// 从 passwd 文本按用户名查找 GECOS 首段（姓名字段）。
pub fn parse_passwd_real_name(text: &str, username: &str) -> String {
    let username = username.trim();
    if username.is_empty() {
        return String::new();
    }
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 5 && fields[0] == username {
            return fields[4].split(',').next().unwrap_or("").trim().to_owned();
        }
    }
    String::new()
}

fn current_username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default()
}

fn read_real_name(etc_root: &Path, username: &str) -> String {
    let text = fs::read_to_string(etc_root.join("passwd")).unwrap_or_default();
    parse_passwd_real_name(&text, username)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInfo {
    pub os_id: String,
    pub os_name: String,
    pub os_pretty_name: String,
    pub os_logo: String,
    pub host_name: String,
    pub kernel_release: String,
    pub architecture: String,
    pub boot_time_unix_secs: u64,
    pub initial_uptime_seconds: u64,
    pub username: String,
    pub real_name: String,
}

impl HostInfo {
    /// 一次性读取 /etc/os-release、hostname、kernel、/proc/uptime 并计算启动时间。
    pub fn load(etc_root: &Path, proc_root: &Path) -> Self {
        let os_text = fs::read_to_string(etc_root.join("os-release")).unwrap_or_default();
        let os = parse_os_release(&os_text);
        let host_name = read_hostname(etc_root, proc_root);
        let kernel_release = read_first_line(&proc_root.join("sys/kernel/osrelease"))
            .unwrap_or_default();
        let uptime = read_uptime_seconds(proc_root);
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs_f64())
            .unwrap_or(0.0);
        let boot_time_unix_secs = (now_secs - uptime).max(0.0).floor() as u64;
        let username = current_username();
        let real_name = read_real_name(etc_root, &username);
        Self {
            os_id: os.id,
            os_name: os.name,
            os_pretty_name: os.pretty_name,
            os_logo: os.logo,
            host_name,
            kernel_release,
            architecture: std::env::consts::ARCH.to_owned(),
            boot_time_unix_secs,
            initial_uptime_seconds: uptime.floor() as u64,
            username,
            real_name,
        }
    }

    pub fn current_uptime_seconds(&self, now: SystemTime) -> u64 {
        let now_secs = now
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        now_secs.saturating_sub(self.boot_time_unix_secs)
    }

    pub fn value_with_uptime(&self, uptime_seconds: u64) -> Value {
        let is_nixos = self.os_id == "nixos"
            || self.os_pretty_name.to_ascii_lowercase().contains("nixos");
        Value::object([
            ("available", Value::Bool(true)),
            ("osId", Value::from(self.os_id.clone())),
            ("osName", Value::from(self.os_name.clone())),
            ("osPrettyName", Value::from(self.os_pretty_name.clone())),
            ("osLogo", Value::from(self.os_logo.clone())),
            ("hostname", Value::from(self.host_name.clone())),
            ("hostName", Value::from(self.host_name.clone())),
            ("kernelRelease", Value::from(self.kernel_release.clone())),
            ("username", Value::from(self.username.clone())),
            ("realName", Value::from(self.real_name.clone())),
            ("architecture", Value::from(self.architecture.clone())),
            (
                "bootTimeUnixSecs",
                Value::from(self.boot_time_unix_secs),
            ),
            ("uptimeSeconds", Value::from(uptime_seconds)),
            ("isReady", Value::Bool(true)),
            ("isNixOS", Value::Bool(is_nixos)),
        ])
    }

    pub fn to_value(&self, now: SystemTime) -> Value {
        self.value_with_uptime(self.current_uptime_seconds(now))
    }
}

pub fn start(hub: &SharedHub, options: &super::HardwareOptions) -> Arc<HostInfo> {
    let info = Arc::new(HostInfo::load(&options.etc_root, &options.proc_root));
    let mut topic = TopicState::new(hub, TOPIC_HOST);
    topic.update(info.to_value(SystemTime::now()));

    let service = info.clone();
    hub.register_rpc("hardware.get_host", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        ok_reply(call, service.to_value(SystemTime::now()))
    });
    info
}

#![forbid(unsafe_code)]

//! khal calendar event listing.
//! Ported from the removed Scripts/python/src/calendar/khal-events.py: read khal's
//! longdatetimeformat, ask `khal list --json ...` for a date range, and
//! rewrite the start/end-long-full fields to ISO-8601, one JSON array per
//! output line.
//!
//! Note: `%c` (locale's default format) renders through the platform locale
//! in both implementations; byte-identical output across python/chrono for
//! exotic locale formats is not guaranteed, field semantics are.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{NaiveDate, TimeZone};

const KHAL_ARGS: [&str; 15] = [
    "khal",
    "list",
    "--json",
    "uid",
    "--json",
    "title",
    "--json",
    "start-long-full",
    "--json",
    "end-long-full",
    "--json",
    "calendar",
    "--json",
    "description",
    "--json",
];

const KHAL_TAIL_ARGS: [&str; 3] = ["location", "--json", "repeat-pattern"];

fn khal_config_path() -> PathBuf {
    let base = env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join(".config"));
    base.join("khal/config")
}

fn home() -> PathBuf {
    env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/root"))
}

/// Extract `longdatetimeformat` from the khal config, defaulting to `%c`.
pub fn khal_date_format() -> String {
    khal_date_format_in(&khal_config_path())
}

fn khal_date_format_in(path: &std::path::Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return "%c".to_string();
    };
    for line in text.lines() {
        let t = line.trim_end();
        if let Some(rest) = t.strip_prefix("longdatetimeformat") {
            let rest = rest.trim_start();
            let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    "%c".to_string()
}

/// `YYYY-MM-DD` -> khal display format. Mirrors `to_khal`.
pub fn to_khal(date: &str, fmt: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    let d = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
        .map_err(|e| format!("bad start date {date:?}: {e}"))?;
    let dt = d.and_hms_opt(0, 0, 0).ok_or("bad start date")?;
    let mut s = String::new();
    write!(s, "{}", dt.format(fmt)).map_err(|_| format!("bad khal format {fmt:?}"))?;
    Ok(s)
}

/// khal display format -> ISO-8601 (`YYYY-MM-DDTHH:MM:SS`). Mirrors `from_khal`.
pub fn from_khal(date: &str, fmt: &str) -> Result<String, String> {
    if date.is_empty() {
        return Ok(String::new());
    }
    let dt = chrono::NaiveDateTime::parse_from_str(date, fmt)
        .map_err(|e| format!("bad khal date {date:?}: {e}"))?;
    Ok(dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// 检查给定路径是否为可执行文件。
pub fn executable_available(bin: &Path) -> bool {
    fs::metadata(bin)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// 在 PATH 中查找 khal。
pub fn find_khal() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|dir| dir.join(KHAL_ARGS[0]))
        .find(|candidate| executable_available(candidate))
}

/// `khal printcalendars` 的结构化版本：每行一个日历名。
pub fn list_calendars(bin: &Path) -> Result<Vec<serde_json::Value>, String> {
    let out = Command::new(bin)
        .arg("printcalendars")
        .output()
        .map_err(|e| format!("cannot run khal: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("khal printcalendars failed: {}", stderr.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut calendars = Vec::new();
    for line in text.lines() {
        let name = line.trim();
        if name.is_empty() {
            continue;
        }
        calendars.push(serde_json::json!({
            "uid": name,
            "name": name,
            "enabled": true,
        }));
    }
    Ok(calendars)
}

fn event_field(ev: &serde_json::Value, key: &str) -> String {
    ev.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn iso_to_epoch(iso: &str) -> i64 {
    if iso.is_empty() {
        return 0;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        return dt.timestamp();
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M:%S") {
        let zone = super::ical::local_zone();
        if let Some(dt) = zone.from_local_datetime(&naive).earliest() {
            return dt.timestamp();
        }
        return naive.and_utc().timestamp();
    }
    0
}

/// `khal list --json` 的结构化版本，事件字段与 QML Khal.qml 的 parseEvents 一致。
pub fn load_events(
    bin: &Path,
    start_ymd: &str,
    duration: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let fmt = khal_date_format();
    let khal_start = to_khal(start_ymd, &fmt)?;
    let out = Command::new(bin)
        .args(&KHAL_ARGS[1..])
        .args(KHAL_TAIL_ARGS)
        .arg(&khal_start)
        .arg(duration)
        .output()
        .map_err(|e| format!("cannot run khal: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("khal failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let day_events: Vec<serde_json::Value> =
            serde_json::from_str(line).map_err(|e| format!("bad khal output line: {e}"))?;
        for ev in &day_events {
            let uid = event_field(ev, "uid");
            let repeat_is_empty = ev
                .get("repeat-pattern")
                .and_then(|v| v.as_str())
                == Some("");
            if repeat_is_empty && !seen.insert(uid.clone()) {
                continue;
            }
            let start_iso = from_khal(&event_field(ev, "start-long-full"), &fmt)?;
            let end_iso = from_khal(&event_field(ev, "end-long-full"), &fmt)?;
            result.push(serde_json::json!({
                "uid": uid,
                "calendar": event_field(ev, "calendar"),
                "summary": event_field(ev, "title"),
                "start": iso_to_epoch(&start_iso),
                "end": iso_to_epoch(&end_iso),
                "location": event_field(ev, "location"),
                "description": event_field(ev, "description"),
            }));
        }
    }
    Ok(result)
}

pub fn run(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("Usage: nosd-helpers khal-events <YYYY-MM-DD> <duration>");
        return 2;
    }
    let fmt = khal_date_format();
    let khal_start = match to_khal(&args[0], &fmt) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("khal-events: {e}");
            return 1;
        }
    };
    let out = match Command::new(KHAL_ARGS[0])
        .args(&KHAL_ARGS[1..])
        .args(KHAL_TAIL_ARGS)
        .arg(&khal_start)
        .arg(&args[1])
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("khal-events: cannot run khal: {e}");
            return 1;
        }
    };
    if !out.status.success() {
        eprintln!(
            "khal-events: khal failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return 1;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut day_events: Vec<serde_json::Value> = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("khal-events: bad khal output line: {e}");
                return 1;
            }
        };
        for ev in &mut day_events {
            for key in ["start-long-full", "end-long-full"] {
                let raw = ev.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
                match from_khal(&raw, &fmt) {
                    Ok(conv) => ev[key] = serde_json::Value::String(conv),
                    Err(e) => {
                        eprintln!("khal-events: {e}");
                        return 1;
                    }
                }
            }
        }
        println!("{}", serde_json::to_string(&day_events).unwrap_or_default());
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_fixed_format() {
        let fmt = "%d.%m.%Y %H:%M";
        let khal = to_khal("2026-10-05", fmt).unwrap();
        assert_eq!(khal, "05.10.2026 00:00");
        assert_eq!(from_khal(&khal, fmt).unwrap(), "2026-10-05T00:00:00");
    }

    #[test]
    fn empty_stays_empty() {
        assert_eq!(from_khal("", "%d.%m.%Y %H:%M").unwrap(), "");
    }

    #[test]
    fn bad_date_is_error() {
        assert!(to_khal("not-a-date", "%d.%m.%Y").is_err());
    }

    #[test]
    fn config_format_parsing() {
        let d = env::temp_dir().join("nosd-khal-config-test");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let cfg = d.join("config");
        fs::write(&cfg, "[locale]\nlongdatetimeformat = %Y/%m/%d %H:%M\n").unwrap();
        assert_eq!(khal_date_format_in(&cfg), "%Y/%m/%d %H:%M");
        fs::write(&cfg, "[locale]\n# no format here\n").unwrap();
        assert_eq!(khal_date_format_in(&cfg), "%c");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_config_defaults() {
        assert_eq!(
            khal_date_format_in(std::path::Path::new("/nonexistent-nosd-khal-config")),
            "%c"
        );
    }
}

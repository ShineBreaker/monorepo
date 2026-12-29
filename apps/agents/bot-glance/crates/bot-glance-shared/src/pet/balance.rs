//! Magpie 额度查询：最低剩余解析、六档分档、气泡文案与周期/展示纯判定。
//!
//! 网络抓取在本模块的 [`fetch_body_blocking`] 中同步完成，调用方负责丢到后台线程并把结果
//! 经 `async_channel` 送回主线程；本模块不碰 GTK 主循环。失败一律返回 `None`，不抛错、
//! 不写响应体或错误正文到日志。

use super::config::{Animations, EventSlot};
use super::{lines, quota};
use crate::i18n;
use std::time::Duration;

/// 未配置 `pet.magpie_url` 时使用的本机默认地址。
pub const DEFAULT_MAGPIE_URL: &str = "http://127.0.0.1:3425";
/// `eventsRefreshSec.balance` 缺省时的周期（秒）。
pub const DEFAULT_REFRESH_SECS: f64 = 1800.0;
/// 启动后延迟首次周期查询，避免抢开机第一帧。
pub const FIRST_DELAY_SECS: f64 = 3.0;
/// 单次请求总超时。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Magpie 额度查询路径（拼在基址后）。
#[cfg(test)]
const QUOTAS_PATH: &str = "v1/magpie/quotas";

/// 桌宠只接收可展示的套餐与窗口，不携带账户标识。
#[derive(Clone, Debug, PartialEq)]
pub struct BalanceReading {
    pub remaining: f64,
    pub provider: Option<String>,
    pub window: Option<String>,
}

impl From<&quota::Reading> for BalanceReading {
    fn from(row: &quota::Reading) -> Self {
        Self {
            remaining: row.remaining,
            provider: Some(row.plan.clone()),
            window: (!row.window.is_empty()).then(|| row.window.clone()),
        }
    }
}

impl BalanceReading {
    /// 已用 `100 - remaining` 对应的六档下标（0..=5）。
    pub fn tier(&self) -> usize {
        tier_for_remaining(self.remaining).unwrap_or(0)
    }

    /// 来源文案：`provider · window`，缺段省段，两段都缺退回品牌名。
    pub fn source_label(&self) -> String {
        let parts: Vec<&str> = [self.provider.as_deref(), self.window.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        if parts.is_empty() {
            i18n::t("pb.balance.brand")
        } else {
            parts.join(" · ")
        }
    }

    pub fn line(&self, scene: &str, source: &str, threshold: Option<u8>) -> Option<String> {
        let percent = if self.remaining > 0.0 && self.remaining < 1.0 {
            "<1".to_owned()
        } else {
            self.remaining.floor().to_string()
        };
        let name = if source == quota::SOURCE_USAGEBAR {
            i18n::t("common.quota_source_usagebar")
        } else {
            i18n::t("common.quota_source_magpie")
        };
        let source = name.as_str();
        let fallback = i18n::t("pb.balance.period");
        let boundary = threshold.map(|n| n.to_string()).unwrap_or_default();
        lines::balance_line(
            scene,
            &[
                ("source", source),
                ("plan", self.provider.as_deref().unwrap_or(source)),
                ("window", self.window.as_deref().unwrap_or(&fallback)),
                ("remaining", &percent),
                ("threshold", &boundary),
            ],
        )
    }
}

/// 配置值是否为空；空则用默认地址，否则去掉尾部 `/`。
pub fn resolved_magpie_url(configured: &str) -> String {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        DEFAULT_MAGPIE_URL.to_owned()
    } else {
        trimmed.trim_end_matches('/').to_owned()
    }
}

/// 仅接受 loopback `http://`（127.0.0.1 / localhost / [::1]）且不带凭据的基址。
pub fn is_valid_magpie_base_url(url: &str) -> bool {
    bot_glance_backend_api::normalize_loopback_http_base_url(url).is_ok()
}

#[cfg(test)]
fn parse_quotas(body: &[u8]) -> Option<BalanceReading> {
    quota::select(&quota::parse_magpie(body)?, "").map(BalanceReading::from)
}

/// 已用百分比分档：每 20% 一档，共六档；`used = 100`（remaining = 0）独占下标 5。
pub fn tier_for_remaining(remaining: f64) -> Option<usize> {
    if !remaining.is_finite() || !(0.0..=100.0).contains(&remaining) {
        return None;
    }
    if remaining <= 0.0 {
        return Some(5);
    }
    let used = 100.0 - remaining;
    Some(((used / 20.0).floor() as usize).min(4))
}

/// 取 `animations.events.balance` 对应档位的动画名；缺失或空名返回 `None`。
pub fn balance_animation(animations: &Animations, tier: usize) -> Option<String> {
    let slot = animations.events.get("balance")?.get(tier)?;
    match slot {
        EventSlot::One(name) if !name.is_empty() => Some(name.clone()),
        EventSlot::Many(names) => names.iter().find(|name| !name.is_empty()).cloned(),
        _ => None,
    }
}

/// `eventsRefreshSec.balance` 的周期：缺省 1800 秒；`<= 0` 或非有限视为关闭周期。
pub fn refresh_interval_secs(configured: Option<f64>) -> Option<f64> {
    let value = configured.unwrap_or(DEFAULT_REFRESH_SECS);
    (value.is_finite() && value > 0.0).then_some(value)
}

/// 周期查询是否到期：首次延迟、周期间隔、开关、素材条目开关与进行中闸门都在这里判定。
pub fn should_query_periodic(
    enabled: bool,
    any_balance_enabled_pet: bool,
    in_flight: bool,
    interval_secs: Option<f64>,
    elapsed_since_start: f64,
    elapsed_since_last_query: Option<f64>,
) -> bool {
    if !enabled || !any_balance_enabled_pet || in_flight {
        return false;
    }
    let Some(interval) = interval_secs.filter(|value| value.is_finite() && *value > 0.0) else {
        return false;
    };
    match elapsed_since_last_query {
        None => elapsed_since_start >= FIRST_DELAY_SECS,
        Some(elapsed) => elapsed >= interval,
    }
}

/// 展示闸门的既成事实（避免长裸布尔参数列表）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DisplayGate {
    pub sleeping: bool,
    pub work_on: bool,
    pub work_terminal: bool,
    pub work_text_present: bool,
    pub work_status_enabled: bool,
}

/// 展示闸门：睡觉中或终态工作气泡正占位时，不出余额气泡也不抢动画。
pub fn display_allowed(gate: DisplayGate) -> bool {
    let terminal_occupied =
        gate.work_on && gate.work_terminal && gate.work_text_present && gate.work_status_enabled;
    !gate.sleeping && !terminal_occupied
}

/// 在后台线程调用：限时 5 秒、禁重定向、禁代理，只接受 loopback HTTP 基址；失败静默返回 `None`。
pub fn fetch_body_blocking(base_url: &str, path: &str) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    use std::time::Instant;
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let remaining = || deadline.checked_duration_since(Instant::now());

    let normalized = bot_glance_backend_api::normalize_loopback_http_base_url(base_url).ok()?;
    let url = url::Url::parse(&format!("{normalized}{path}")).ok()?;
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    // Url::host_str 已含 IPv6 方括号；连接用类型化地址，localhost 不经 DNS。
    let addr = format!("{host}:{port}");
    let v4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let ips = match url.host()? {
        url::Host::Ipv4(ip) if ip.is_loopback() => &[v4][..],
        url::Host::Ipv6(ip) if ip.is_loopback() => &[v6][..],
        url::Host::Domain("localhost") => &[v4, v6][..],
        _ => return None,
    };
    let mut stream = ips.iter().find_map(|ip| {
        TcpStream::connect_timeout(&SocketAddr::new(*ip, port), remaining()?).ok()
    })?;
    let target = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_owned(),
    };
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    let mut bytes = request.as_bytes();
    while !bytes.is_empty() {
        stream.set_write_timeout(Some(remaining()?)).ok()?;
        let written = stream.write(bytes).ok()?;
        if written == 0 {
            return None;
        }
        bytes = &bytes[written..];
    }

    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    const MAX_BYTES: usize = 4 * 1024 * 1024 + 16 * 1024;
    let mut expected = None;
    loop {
        stream.set_read_timeout(Some(remaining()?)).ok()?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len() + n > MAX_BYTES {
                    return None;
                }
                let previous = raw.len();
                raw.extend_from_slice(&chunk[..n]);
                if expected.is_none() {
                    if let Some(i) = raw[previous.saturating_sub(3)..]
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                    {
                        let head_len = previous.saturating_sub(3) + i + 4;
                        let header = std::str::from_utf8(&raw[..head_len]).ok()?;
                        for (name, value) in header.lines().filter_map(|line| line.split_once(':'))
                        {
                            if name.eq_ignore_ascii_case("content-length") {
                                expected = Some(
                                    head_len.checked_add(value.trim().parse::<usize>().ok()?)?,
                                );
                            }
                        }
                    }
                }
                if expected.is_some_and(|len| raw.len() >= len) {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    if expected.is_some_and(|len| raw.len() != len) {
        return None;
    }
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..sep]).ok()?;
    let status_line = head.lines().next()?;
    let status_code: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    if !(200..300).contains(&status_code) {
        log::debug!("pet: balance request returned HTTP {status_code}");
        return None;
    }
    let is_chunked = head.lines().skip(1).any(|line| {
        let Some((k, v)) = line.split_once(':') else {
            return false;
        };
        k.trim().eq_ignore_ascii_case("transfer-encoding")
            && v.to_ascii_lowercase().contains("chunked")
    });
    let body = if is_chunked {
        decode_chunked(&raw[sep + 4..])?
    } else {
        raw.drain(..sep + 4);
        raw
    };
    if body.len() > 4 * 1024 * 1024 {
        return None;
    }
    Some(body)
}

fn decode_chunked(mut input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let crlf = input.windows(2).position(|w| w == b"\r\n")?;
        let size_str = std::str::from_utf8(&input[..crlf])
            .ok()?
            .split(';')
            .next()?
            .trim();
        let size = usize::from_str_radix(size_str, 16).ok()?;
        input = &input[crlf + 2..];
        if size == 0 {
            break;
        }
        if input.get(size..size.checked_add(2)?)? != b"\r\n" {
            return None;
        }
        if out.len() + size > 4 * 1024 * 1024 {
            return None;
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size + 2..];
    }
    Some(out)
}

/// 在后台线程调用：限时 5 秒、禁重定向、禁代理，失败静默返回 `None`。
#[cfg(test)]
fn fetch_blocking(base_url: &str) -> Option<BalanceReading> {
    let body = fetch_body_blocking(base_url, QUOTAS_PATH)?;
    let reading = parse_quotas(&body);
    if reading.is_none() {
        log::debug!("pet: balance response has no usable quota");
    }
    reading
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn spawn_server(
        status: &'static str,
        headers: &'static str,
        body: String,
    ) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept request");
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let read = stream.read(&mut chunk).expect("read request");
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let head = String::from_utf8_lossy(&buffer).into_owned();
            let response = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(response.as_bytes())
                .expect("write response");
            stream.flush().expect("flush response");
            head
        });
        (format!("http://{address}"), handle)
    }

    #[test]
    fn parse_quotas_picks_lowest_valid_remaining_and_skips_invalid_values() {
        let body = br#"{
            "data": [
                {
                    "provider": "claude",
                    "name": "Claude",
                    "windows": [
                        {"name": "5 hours", "remaining": 88.2},
                        {"name": "Weekly", "remaining": 42.9},
                        {"name": "missing", "remaining": null},
                        {"name": "text", "remaining": "40"},
                        {"name": "negative", "remaining": -3},
                        {"name": "over", "remaining": 101}
                    ]
                },
                {
                    "provider": "codex",
                    "windows": [
                        {"name": "daily", "remaining": 42.9},
                        {"name": "unknown", "used": 0}
                    ]
                }
            ]
        }"#;
        let reading = parse_quotas(body).expect("valid reading");
        assert_eq!(reading.remaining, 42.9);
        assert_eq!(reading.provider.as_deref(), Some("Claude"));
        assert_eq!(reading.window.as_deref(), Some("Weekly"));
        assert_eq!(reading.tier(), 2);
        assert_eq!(reading.source_label(), "Claude · Weekly");
    }

    #[test]
    fn parse_quotas_rejects_invalid_json_and_no_valid_window() {
        assert!(parse_quotas(br#"{"data":["#).is_none());
        assert!(parse_quotas(br#"{"data":[]}"#).is_none());
        assert!(parse_quotas(br#"{"quota": []}"#).is_none());
        let body = br#"{"data":[{"provider":"p","name":"P","windows":[
            {"name":"none"},
            {"name":"null","remaining":null},
            {"name":"neg","remaining":-0.1},
            {"name":"high","remaining":100.1},
            {"name":"str","remaining":"50"},
            {"name":"bool","remaining":true}
        ]}]}"#;
        assert!(parse_quotas(body).is_none());
    }

    #[test]
    fn reading_source_and_bubble_text_handle_missing_parts_and_floor() {
        let full = BalanceReading {
            remaining: 86.99,
            provider: Some("Command Code".to_owned()),
            window: Some("Weekly".to_owned()),
        };
        assert_eq!(full.source_label(), "Command Code · Weekly");
        let text = full.line("balance.query", "magpie", None).unwrap();
        assert!(
            text.contains("Command Code") && text.contains("Weekly"),
            "{text}"
        );
        assert!(text.contains("86%"), "{text}");
        assert!(!text.contains("87%"), "{text}");

        let provider_only = BalanceReading {
            remaining: 100.0,
            provider: Some("P".to_owned()),
            window: None,
        };
        assert_eq!(provider_only.source_label(), "P");
        let window_only = BalanceReading {
            remaining: 0.0,
            provider: None,
            window: Some("W".to_owned()),
        };
        assert_eq!(window_only.source_label(), "W");
        assert!(window_only
            .line("balance.query", "magpie", None)
            .unwrap()
            .contains("0%"));
        assert!(BalanceReading {
            remaining: 0.1,
            ..window_only
        }
        .line("balance.query", "magpie", None)
        .unwrap()
        .contains("<1%"));
        let bare = BalanceReading {
            remaining: 12.0,
            provider: None,
            window: None,
        };
        assert_eq!(bare.source_label(), "BOT Glance");
    }

    #[test]
    fn tier_boundaries_follow_used_twenty_percent_bands() {
        assert_eq!(tier_for_remaining(100.0), Some(0));
        assert_eq!(tier_for_remaining(80.01), Some(0));
        assert_eq!(tier_for_remaining(80.0), Some(1));
        assert_eq!(tier_for_remaining(79.99), Some(1));
        assert_eq!(tier_for_remaining(60.0), Some(2));
        assert_eq!(tier_for_remaining(40.0), Some(3));
        assert_eq!(tier_for_remaining(20.0), Some(4));
        assert_eq!(tier_for_remaining(0.01), Some(4));
        assert_eq!(tier_for_remaining(0.0), Some(5));
        assert_eq!(tier_for_remaining(-0.1), None);
        assert_eq!(tier_for_remaining(100.1), None);
        assert_eq!(tier_for_remaining(f64::NAN), None);
        assert_eq!(tier_for_remaining(f64::INFINITY), None);
    }

    #[test]
    fn balance_animation_picks_tier_slot_and_tolerates_missing_entries() {
        let mut animations = Animations::default();
        assert_eq!(balance_animation(&animations, 0), None);
        animations.events.insert(
            "balance".to_owned(),
            (0..6)
                .map(|tier| EventSlot::One(format!("bal-{tier}")))
                .collect(),
        );
        for tier in 0..6 {
            assert_eq!(
                balance_animation(&animations, tier),
                Some(format!("bal-{tier}"))
            );
        }
        assert_eq!(balance_animation(&animations, 6), None);

        let mut many = Animations::default();
        many.events.insert(
            "balance".to_owned(),
            vec![EventSlot::Many(vec![
                "".to_owned(),
                "first".to_owned(),
                "second".to_owned(),
            ])],
        );
        assert_eq!(balance_animation(&many, 0), Some("first".to_owned()));
    }

    #[test]
    fn refresh_interval_defaults_and_disables_non_positive_or_non_finite() {
        assert_eq!(refresh_interval_secs(None), Some(1800.0));
        assert_eq!(refresh_interval_secs(Some(60.0)), Some(60.0));
        assert_eq!(refresh_interval_secs(Some(0.0)), None);
        assert_eq!(refresh_interval_secs(Some(-5.0)), None);
        assert_eq!(refresh_interval_secs(Some(f64::NAN)), None);
        assert_eq!(refresh_interval_secs(Some(f64::INFINITY)), None);
    }

    #[test]
    fn periodic_query_waits_for_first_delay_interval_and_gates() {
        let enabled = true;
        let any_pet = true;
        let interval = Some(1800.0);
        assert!(!should_query_periodic(
            enabled, any_pet, false, interval, 2.9, None
        ));
        assert!(should_query_periodic(
            enabled, any_pet, false, interval, 3.0, None
        ));
        assert!(!should_query_periodic(
            enabled,
            any_pet,
            false,
            interval,
            100.0,
            Some(1799.9)
        ));
        assert!(should_query_periodic(
            enabled,
            any_pet,
            false,
            interval,
            100.0,
            Some(1800.0)
        ));
        // 开关、素材条目开关、进行中、关闭周期都抑制查询。
        assert!(!should_query_periodic(
            false, any_pet, false, interval, 100.0, None
        ));
        assert!(!should_query_periodic(
            enabled, false, false, interval, 100.0, None
        ));
        assert!(!should_query_periodic(
            enabled, any_pet, true, interval, 100.0, None
        ));
        assert!(!should_query_periodic(
            enabled, any_pet, false, None, 100.0, None
        ));
    }

    #[test]
    fn display_gate_blocks_sleeping_and_visible_terminal_work_bubble() {
        let base = DisplayGate {
            work_status_enabled: true,
            ..DisplayGate::default()
        };
        assert!(display_allowed(base));
        assert!(display_allowed(DisplayGate {
            work_on: true,
            work_text_present: true,
            ..base
        }));
        assert!(display_allowed(DisplayGate {
            work_on: true,
            work_terminal: true,
            work_text_present: true,
            work_status_enabled: false,
            ..base
        }));
        assert!(display_allowed(DisplayGate {
            work_terminal: true,
            work_text_present: true,
            ..base
        }));
        assert!(display_allowed(DisplayGate {
            work_on: true,
            work_terminal: true,
            ..base
        }));
        assert!(!display_allowed(DisplayGate {
            sleeping: true,
            ..base
        }));
        assert!(!display_allowed(DisplayGate {
            work_on: true,
            work_terminal: true,
            work_text_present: true,
            ..base
        }));
    }

    #[test]
    fn magpie_url_validation_accepts_only_loopback_http_without_credentials() {
        for valid in [
            "http://127.0.0.1:3425",
            "http://localhost:3425/",
            "http://[::1]:3425/prefix/",
        ] {
            assert!(is_valid_magpie_base_url(valid), "{valid}");
        }
        for invalid in [
            "http://example.com:3425",
            "https://127.0.0.1:3425",
            "http://alice:pw@127.0.0.1:3425",
            "http://user@localhost:3425",
            "http://127.0.0.1:3425/?token=1",
            "127.0.0.1:3425",
        ] {
            assert!(!is_valid_magpie_base_url(invalid), "{invalid}");
        }
    }

    #[test]
    fn ipv6_loopback_includes_exactly_one_pair_of_brackets() {
        let listener = match TcpListener::bind("[::1]:0") {
            Ok(socket) => socket,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::Unsupported
                ) =>
            {
                return
            }
            Err(e) => panic!("{e}"),
        };
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(&peer);
            let mut header = String::new();
            while !header.ends_with("\r\n\r\n") {
                assert!(std::io::BufRead::read_line(&mut reader, &mut header).unwrap() > 0);
            }
            peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
            header
        });
        assert_eq!(
            fetch_body_blocking(&format!("http://{address}/prefix"), QUOTAS_PATH).as_deref(),
            Some(&b"{}"[..])
        );
        let header = handle.join().unwrap();
        assert!(header.contains(&format!("Host: {address}\r\n")));
        assert!(header.starts_with("GET /prefix/v1/magpie/quotas "));
    }

    #[test]
    fn chunked_quota_accepts_extensions_and_rejects_truncated_data() {
        assert_eq!(
            decode_chunked(b"2;key=value\r\n{}\r\n0\r\n\r\n").unwrap(),
            b"{}"
        );
        assert!(decode_chunked(b"3\r\n{}").is_none());
    }

    #[test]
    fn fetch_blocking_reads_200_quota_response_and_path() {
        let body =
            r#"{"data":[{"provider":"p","name":"P","windows":[{"name":"w","remaining":23.5}]}]}"#
                .to_owned();
        let (base, server) = spawn_server("200 OK", "Content-Type: application/json\r\n", body);
        let reading = fetch_blocking(&base).expect("200 reading");
        let request = server.join().expect("server joined");
        assert!(request.starts_with("GET /v1/magpie/quotas "), "{request}");
        assert_eq!(reading.remaining, 23.5);
        assert_eq!(reading.source_label(), "P · w");
    }

    #[test]
    fn fetch_blocking_rejects_http_error_invalid_json_and_empty_windows() {
        let (base, server) = spawn_server("500 Internal Server Error", "", String::new());
        assert!(fetch_blocking(&base).is_none());
        let _ = server.join();

        let (base, server) = spawn_server(
            "200 OK",
            "Content-Type: application/json\r\n",
            "{oops".to_owned(),
        );
        assert!(fetch_blocking(&base).is_none());
        let _ = server.join();

        let body =
            r#"{"data":[{"provider":"p","windows":[{"name":"w","remaining":null}]}]}"#.to_owned();
        let (base, server) = spawn_server("200 OK", "Content-Type: application/json\r\n", body);
        assert!(fetch_blocking(&base).is_none());
        let _ = server.join();
    }

    #[test]
    fn fetch_blocking_does_not_follow_redirects() {
        let target = TcpListener::bind("127.0.0.1:0").expect("bind target");
        let target_addr = target.local_addr().unwrap();
        let followed = Arc::new(AtomicUsize::new(0));
        let followed_thread = Arc::clone(&followed);
        let target_handle = std::thread::spawn(move || {
            target.set_nonblocking(true).expect("nonblocking");
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < deadline {
                match target.accept() {
                    Ok((_stream, _)) => {
                        followed_thread.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind redirect server");
        let address = listener.local_addr().unwrap();
        let redirect_handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept request");
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/v1/magpie/quotas\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(response.as_bytes()).expect("write 302");
            stream.flush().expect("flush 302");
        });

        let result = fetch_blocking(&format!("http://{address}"));
        redirect_handle.join().expect("redirect server joined");
        target_handle.join().expect("target server joined");
        assert!(result.is_none(), "3xx must be treated as failure");
        assert_eq!(
            followed.load(Ordering::SeqCst),
            0,
            "redirect target must not be requested"
        );
    }

    #[test]
    fn fetch_blocking_refuses_non_loopback_without_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).expect("nonblocking");
        assert!(fetch_blocking(&format!("http://example.com:{}/", address.port())).is_none());
        assert!(fetch_blocking(&format!("https://{address}/")).is_none());
        assert!(fetch_blocking(&format!("http://alice:pw@{address}/")).is_none());
        // 本地 listener 不应收到任何请求。
        assert!(listener.accept().is_err());
    }
}

mod common;

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use common::TempDir;
use nosd_daemon::calendar::{self, ical, CalendarConfig, CalendarController, ProviderPreference};
use nosd_daemon::fonts::{self, sfnt, FontsConfig, FontsController};
use nosd_daemon::helpers;
use nosd_daemon::hub::Hub;
use nosd_daemon::json;
use nosd_daemon::notifications::rules::{self, Regex, Rule, RuleAction};
use nosd_daemon::notifications::store::NotificationStore;
use nosd_daemon::notifications::{self, NotificationConfig, NotificationController};
use nosd_daemon::weather::client::Endpoints;
use nosd_daemon::weather::{self, WeatherConfig, WeatherController};
use nosd_protocol::{Call, Message, Reply, Topics, Value};

static WEATHER_ENV_LOCK: Mutex<()> = Mutex::new(());

fn value_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(value) => serde_json::Value::Bool(*value),
        Value::Unsigned(value) => serde_json::Value::from(*value),
        Value::Negative(value) => {
            serde_json::Value::from((-1i128 - i128::from(*value)) as i64)
        }
        Value::Float(value) => serde_json::Number::from_f64(*value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::Bytes(_) => serde_json::Value::Null,
        Value::Text(value) => serde_json::Value::String(value.clone()),
        Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(value_to_json).collect())
        }
        Value::Map(entries) => {
            let mut object = serde_json::Map::new();
            for (key, value) in entries {
                if let Value::Text(key) = key {
                    object.insert(key.clone(), value_to_json(value));
                }
            }
            serde_json::Value::Object(object)
        }
    }
}

fn proto_json(value: serde_json::Value) -> Value {
    json::parse(&value.to_string()).expect("JSON -> protocol value")
}

fn invoke_rpc(hub: &Hub, method: &str, args: Value) -> Reply {
    let (client, rx) = common::welcomed_direct_client(hub, 64);
    hub.handle(
        client,
        Message::Call(Call {
            id: 7,
            method: method.to_owned(),
            args,
        }),
    )
    .expect("dispatch rpc");
    match common::recv_sink_message(&rx) {
        Message::Reply(reply) => reply,
        other => panic!("expected reply, got {other:?}"),
    }
}

fn ok_reply_json(reply: Reply) -> serde_json::Value {
    assert!(reply.ok, "rpc failed: {:?}", reply.error);
    let result = reply.result.expect("reply result");
    value_to_json(&result)
}

fn subscribe_direct(hub: &Hub, topic: &str) -> (u64, std::sync::mpsc::Receiver<Vec<u8>>) {
    let (client, rx) = common::welcomed_direct_client(hub, 256);
    hub.handle(
        client,
        Message::Sub(Topics {
            topics: vec![topic.to_owned()],
        }),
    )
    .expect("subscribe");
    (client, rx)
}

fn unsubscribe_direct(hub: &Hub, client: u64, topic: &str) {
    hub.handle(
        client,
        Message::Unsub(Topics {
            topics: vec![topic.to_owned()],
        }),
    )
    .expect("unsubscribe");
}

fn assert_no_temp_files(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(
                !name.contains(".tmp-"),
                "leaked temp file: {}",
                entry.path().display()
            );
            if entry.path().is_dir() {
                stack.push(entry.path());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Mock HTTP server
// ---------------------------------------------------------------------------

struct MockServer {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockServer {
    fn start(handler: impl Fn(&str) -> (u16, String) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        listener
            .set_nonblocking(true)
            .expect("mock server nonblocking");
        let addr = listener.local_addr().expect("mock server addr");
        let base = format!("http://{addr}");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let requests_thread = requests.clone();
        let stop_thread = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 1024];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buffer.extend_from_slice(&chunk[..n]);
                                    if buffer.windows(4).any(|w| w == b"\r\n\r\n")
                                        || buffer.len() > 16_384
                                    {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let text = String::from_utf8_lossy(&buffer).into_owned();
                        let path = text
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_owned();
                        requests_thread
                            .lock()
                            .expect("mock requests lock")
                            .push(path.clone());
                        let (status, body) = handler(&path);
                        let reason = match status {
                            200 => "OK",
                            404 => "Not Found",
                            _ => "Status",
                        };
                        let response = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn base(&self) -> String {
        self.base.clone()
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("mock requests lock").clone()
    }

    fn request_count(&self) -> usize {
        self.requests.lock().expect("mock requests lock").len()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn weather_routes(path: &str) -> (u16, String) {
    if path.starts_with("/v1/search?") {
        (
            200,
            serde_json::json!({
                "results": [{
                    "latitude": 40.7128,
                    "longitude": -74.006,
                    "name": "New York",
                    "country": "United States"
                }]
            })
            .to_string(),
        )
    } else if path.starts_with("/v1/forecast?") {
        (
            200,
            serde_json::json!({
                "latitude": 40.7128,
                "longitude": -74.006,
                "current_weather": {
                    "temperature": 20.5,
                    "weathercode": 1,
                    "is_day": 1
                },
                "current": { "relativehumidity_2m": 50 },
                "daily": { "time": ["2026-01-01"] }
            })
            .to_string(),
        )
    } else if path == "/" {
        (
            200,
            serde_json::json!({
                "success": true,
                "latitude": 31.2304,
                "longitude": 121.4737,
                "city": "Shanghai",
                "country": "China"
            })
            .to_string(),
        )
    } else {
        (404, "{}".to_owned())
    }
}

fn mock_endpoints(base: &str) -> Endpoints {
    Endpoints {
        geocoding: base.to_owned(),
        forecast: base.to_owned(),
        ip_locate: base.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

#[test]
fn calendar_ical_parsing_and_recurrence() {
    let zone = chrono_tz::Tz::UTC;
    let raw = "BEGIN:VEVENT\r\nUID:e1\r\nSUMMARY:Standup\r\nDTSTART:20261005T090000Z\r\nDTEND:20261005T093000Z\r\nEND:VEVENT";
    let components = ical::parse_components(raw);
    assert_eq!(components.len(), 1);
    let normal = ical::expand_normal(&components[0], zone);
    assert_eq!(normal.len(), 1);
    assert_eq!(
        normal[0],
        (
            Some(
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5)
                    .unwrap()
                    .and_hms_opt(9, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            ),
            Some(
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5)
                    .unwrap()
                    .and_hms_opt(9, 30, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            )
        )
    );

    let recurring = ical::parse_components(
        "BEGIN:VEVENT\r\nUID:e2\r\nSUMMARY:Weekly\r\nDTSTART:20261001T080000Z\r\nDTEND:20261001T090000Z\r\nRRULE:FREQ=WEEKLY;INTERVAL=1;COUNT=3\r\nEND:VEVENT",
    );
    assert_eq!(recurring.len(), 1);
    let spec = ical::parse_rrule(recurring[0].rrule_text.as_deref().unwrap()).expect("rrule");
    let occurrences = ical::expand_recurrent(&recurring[0], &spec, zone, 9_999_999_999).expect("expand");
    assert_eq!(occurrences.len(), 3);
    assert_eq!(
        occurrences[1].0.unwrap() - occurrences[0].0.unwrap(),
        7 * 86_400
    );

    let all_day = ical::parse_components(
        "BEGIN:VEVENT\r\nUID:e3\r\nDTSTART;VALUE=DATE:20261006\r\nEND:VEVENT",
    );
    let span = ical::expand_normal(&all_day[0], zone);
    assert_eq!(span.len(), 1);
    assert_eq!(span[0].1.unwrap() - span[0].0.unwrap(), 86_400);

    let missing_start = ical::parse_components("BEGIN:VEVENT\r\nUID:e4\r\nEND:VEVENT");
    assert_eq!(ical::expand_normal(&missing_start[0], zone), vec![(None, None)]);
    assert!(ical::parse_rrule("BLAH").is_none());

    let calendar = vec![
        "BEGIN:VEVENT\r\nUID:raw1\r\nSUMMARY:Meeting\r\nDTSTART:20261005T090000Z\r\nDTEND:20261005T093000Z\r\nEND:VEVENT".to_owned(),
        "BEGIN:VEVENT\r\nUID:raw2\r\nDTSTART:20261005T100000Z\r\nRRULE:FREQ=WEEKLY;COUNT=2\r\nEND:VEVENT".to_owned(),
    ];
    let (events, error) = calendar::eds::convert_calendar(&calendar, "Cal", "cid", 9_999_999_999);
    assert!(error.is_none());
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].get("calendar").and_then(|v| v.as_str()), Some("Cal"));
    assert_eq!(
        events[0].get("summary").and_then(|v| v.as_str()),
        Some("Meeting")
    );
    assert_eq!(
        events[1].get("summary").and_then(|v| v.as_str()),
        Some("(No title)")
    );
}

#[test]
fn calendar_cache_load_and_missing_provider_degrade() {
    let dir = TempDir::new("calendar-cache");
    let cache_file = dir.path().join("calendar.json");
    let cached = serde_json::json!({
        "cachedEvents": [{
            "calendar": "Personal",
            "summary": "Cached event",
            "start": 1000,
            "end": 2000,
            "location": "",
            "description": "",
            "calendar_uid": "p1",
            "uid": "u1"
        }],
        "cachedCalendars": [{"uid": "p1", "name": "Personal", "enabled": true}],
        "lastUpdate": "2026-01-01T00:00:00.000Z"
    });
    fs::write(&cache_file, cached.to_string()).unwrap();

    assert!(calendar::default_cache_file().ends_with("nosd/calendar.json"));
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["calendar".to_owned()]));
    let controller = CalendarController::spawn(
        hub.clone(),
        CalendarConfig {
            enabled: true,
            cache_file: Some(cache_file.clone()),
            provider: ProviderPreference::Khal,
            khal_bin: Some(dir.path().join("missing-khal")),
            refresh_interval: Duration::from_secs(300),
        },
    );

    let initial = value_to_json(&controller.state());
    assert_eq!(initial["available"], false);
    assert_eq!(initial["events"].as_array().unwrap().len(), 1);
    assert_eq!(initial["calendars"].as_array().unwrap().len(), 1);

    let checked = value_to_json(&controller.check_availability());
    assert_eq!(checked["available"], false);
    assert_eq!(checked["loading"], false);
    assert!(checked["lastError"].as_str().unwrap().contains("khal"));
    assert_eq!(checked["events"].as_array().unwrap().len(), 1);

    let refreshed = value_to_json(&controller.refresh(7, 14));
    assert_eq!(refreshed["available"], false);
    assert_eq!(refreshed["loading"], false);
    assert!(!refreshed["lastError"].as_str().unwrap().is_empty());
    // 缺失提供方时保留缓存事件，不崩溃。
    assert_eq!(refreshed["events"].as_array().unwrap().len(), 1);
    assert_eq!(controller.refresh_count(), 1);

    let rpc_cache = dir.path().join("rpc-calendar.json");
    let reply = invoke_rpc(
        &hub,
        "calendar.refresh",
        proto_json(serde_json::json!({
            "daysBehind": 3,
            "daysAhead": 5,
            "cacheFile": rpc_cache.to_string_lossy()
        })),
    );
    let result = ok_reply_json(reply);
    assert_eq!(result["available"], false);
    assert_eq!(result["events"].as_array().unwrap().len(), 1);
    assert_eq!(controller.refresh_count(), 2);

    let list_reply = invoke_rpc(&hub, "calendar.list_calendars", proto_json(serde_json::json!({})));
    let list_result = ok_reply_json(list_reply);
    assert_eq!(list_result["calendars"].as_array().unwrap().len(), 1);

    let check_reply = invoke_rpc(
        &hub,
        "calendar.check_availability",
        proto_json(serde_json::json!({})),
    );
    assert_eq!(ok_reply_json(check_reply)["available"], false);
    assert_eq!(controller.refresh_count(), 2);
}

#[test]
fn calendar_subscription_drives_refresh_and_stops_after_unsubscribe() {
    let dir = TempDir::new("calendar-runtime");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["calendar".to_owned()]));
    let controller = CalendarController::spawn(
        hub.clone(),
        CalendarConfig {
            enabled: true,
            cache_file: Some(dir.path().join("calendar.json")),
            provider: ProviderPreference::Khal,
            khal_bin: Some(dir.path().join("missing-khal")),
            refresh_interval: Duration::from_millis(20),
        },
    );

    let (client, _rx) = subscribe_direct(&hub, calendar::TOPIC);
    assert!(common::wait_until(
        || controller.refresh_count() >= 2,
        Duration::from_secs(2)
    ));
    unsubscribe_direct(&hub, client, calendar::TOPIC);
    thread::sleep(Duration::from_millis(60));
    let settled = controller.refresh_count();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(controller.refresh_count(), settled);

    // 未启用时即使有订阅者也不刷新，只发布当前状态。
    let disabled_hub = Arc::new(Hub::new("test".to_owned(), vec!["calendar".to_owned()]));
    let disabled = CalendarController::spawn(
        disabled_hub.clone(),
        CalendarConfig {
            enabled: false,
            cache_file: Some(dir.path().join("disabled.json")),
            provider: ProviderPreference::Khal,
            khal_bin: Some(dir.path().join("missing-khal")),
            refresh_interval: Duration::from_millis(10),
        },
    );
    let (disabled_client, _disabled_rx) = subscribe_direct(&disabled_hub, calendar::TOPIC);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(disabled.refresh_count(), 0);
    let (_, cached) = disabled_hub
        .cached_state(calendar::TOPIC)
        .expect("calendar state published on activation");
    let cached_json = value_to_json(&cached);
    assert_eq!(cached_json["available"], false);
    unsubscribe_direct(&disabled_hub, disabled_client, calendar::TOPIC);
}

// ---------------------------------------------------------------------------
// Weather
// ---------------------------------------------------------------------------

#[test]
fn weather_cache_file_resolution() {
    let _guard = WEATHER_ENV_LOCK.lock().expect("weather env lock");
    let previous = std::env::var_os("NOSD_WEATHER_FILE");
    std::env::set_var("NOSD_WEATHER_FILE", "/tmp/p34-env-location.json");
    assert_eq!(
        weather::resolve_cache_file(None),
        PathBuf::from("/tmp/p34-env-location.json")
    );
    assert_eq!(
        weather::resolve_cache_file(Some(PathBuf::from("/tmp/p34-explicit.json"))),
        PathBuf::from("/tmp/p34-explicit.json")
    );
    match previous {
        Some(value) => std::env::set_var("NOSD_WEATHER_FILE", value),
        None => std::env::remove_var("NOSD_WEATHER_FILE"),
    }
    assert_eq!(
        weather::cache_file_from(
            None,
            Some(OsStr::new("/x/y.json")),
            Path::new("/cache")
        ),
        PathBuf::from("/x/y.json")
    );
    assert_eq!(
        weather::cache_file_from(None, None, Path::new("/cache")),
        PathBuf::from("/cache/location.json")
    );
    assert_eq!(
        weather::cache_file_from(
            Some(Path::new("/explicit.json")),
            Some(OsStr::new("/env.json")),
            Path::new("/cache")
        ),
        PathBuf::from("/explicit.json")
    );
}

#[test]
fn weather_mock_http_geocode_weather_geolocate_and_cache() {
    let server = MockServer::start(weather_routes);
    let dir = TempDir::new("weather-mock");
    let cache_file = dir.path().join("location.json");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["weather".to_owned()]));
    let _controller = WeatherController::spawn(
        hub.clone(),
        WeatherConfig {
            cache_file: Some(cache_file.clone()),
            endpoints: mock_endpoints(&server.base()),
            timeout: Duration::from_secs(2),
            ..WeatherConfig::default()
        },
    );

    let configure = invoke_rpc(
        &hub,
        "weather.configure",
        proto_json(serde_json::json!({
            "name": "New York",
            "weatherEnabled": true,
            "autoLocate": false,
            "schedulingMode": "off",
            "cacheFile": cache_file.to_string_lossy()
        })),
    );
    assert!(configure.ok, "configure failed: {:?}", configure.error);

    let refreshed = ok_reply_json(invoke_rpc(
        &hub,
        "weather.refresh",
        proto_json(serde_json::json!({})),
    ));
    assert_eq!(refreshed["coordinatesReady"], true);
    assert_eq!(refreshed["name"], "New York");
    assert_eq!(refreshed["stableName"], "New York, United States");
    assert_eq!(refreshed["latitude"], "40.7128");
    assert_eq!(refreshed["longitude"], "-74.006");
    assert!(refreshed["weatherLastFetch"].as_i64().unwrap() > 0);
    assert!(refreshed["weather"].is_object());
    assert_eq!(refreshed["isFetching"], false);
    assert_eq!(refreshed["lastError"], "");

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0].starts_with("/v1/search?count=1&language=en&format=json&name=New%20York"),
        "geocode path was {}",
        requests[0]
    );
    assert!(
        requests[1].starts_with(
            "/v1/forecast?latitude=40.7128&longitude=-74.006&current_weather=true&current=relativehumidity_2m,surface_pressure,is_day"
        ),
        "forecast path was {}",
        requests[1]
    );

    let cached_text = fs::read_to_string(&cache_file).expect("location.json written");
    let cached: serde_json::Value = serde_json::from_str(&cached_text).expect("cache json");
    assert_eq!(cached["latitude"], "40.7128");
    assert_eq!(cached["longitude"], "-74.006");
    assert_eq!(cached["name"], "New York");
    assert!(cached["weatherLastFetch"].as_i64().unwrap() > 0);
    assert!(cached["weather"].is_object());
    assert_no_temp_files(dir.path());

    // 从 location.json 重新载入后恢复坐标与天气（QML 加载时 stableName=name）。
    let hub2 = Arc::new(Hub::new("test".to_owned(), vec!["weather".to_owned()]));
    let reloaded = WeatherController::spawn(
        hub2,
        WeatherConfig {
            cache_file: Some(cache_file.clone()),
            endpoints: mock_endpoints(&server.base()),
            timeout: Duration::from_secs(2),
            ..WeatherConfig::default()
        },
    );
    let reloaded_state = value_to_json(&reloaded.state());
    assert_eq!(reloaded_state["coordinatesReady"], true);
    assert_eq!(reloaded_state["name"], "New York");
    assert_eq!(reloaded_state["stableName"], "New York");
    assert_eq!(reloaded_state["latitude"], "40.7128");
    assert!(reloaded_state["weather"].is_object());

    // reset 清空状态与缓存。
    let reset = ok_reply_json(invoke_rpc(
        &hub,
        "weather.reset",
        proto_json(serde_json::json!({})),
    ));
    assert_eq!(reset["coordinatesReady"], false);
    assert_eq!(reset["latitude"], "");
    assert_eq!(reset["longitude"], "");
    assert_eq!(reset["weatherLastFetch"], 0);
    assert_eq!(reset["weather"], serde_json::Value::Null);
    let reset_cache: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cache_file).unwrap()).unwrap();
    assert_eq!(reset_cache["latitude"], "");
    assert_eq!(reset_cache["weather"], serde_json::Value::Null);

    // IP 定位 + 随后的天气拉取。
    let located = ok_reply_json(invoke_rpc(
        &hub,
        "weather.geolocate",
        proto_json(serde_json::json!({})),
    ));
    assert_eq!(located["coordinatesReady"], true);
    assert_eq!(located["name"], "Shanghai");
    assert_eq!(located["stableName"], "Shanghai, China");
    assert!(located["weather"].is_object());
    let all_requests = server.requests();
    assert!(all_requests.iter().any(|path| path == "/"));
    assert!(all_requests.len() >= 4);
}

#[test]
fn weather_offline_degrades_gracefully() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    let base = format!("http://{addr}");
    let dir = TempDir::new("weather-offline");
    let cache_file = dir.path().join("location.json");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["weather".to_owned()]));
    let controller = WeatherController::spawn(
        hub,
        WeatherConfig {
            name: "Nowhere".to_owned(),
            cache_file: Some(cache_file.clone()),
            endpoints: mock_endpoints(&base),
            timeout: Duration::from_millis(500),
            ..WeatherConfig::default()
        },
    );
    let refreshed = value_to_json(&controller.refresh());
    assert_eq!(refreshed["coordinatesReady"], false);
    assert_eq!(refreshed["isFetching"], false);
    assert_eq!(refreshed["weather"], serde_json::Value::Null);
    assert!(!refreshed["lastError"].as_str().unwrap().is_empty());

    let located = value_to_json(&controller.geolocate());
    assert_eq!(located["coordinatesReady"], false);
    assert_eq!(located["weather"], serde_json::Value::Null);
    assert!(!located["lastError"].as_str().unwrap().is_empty());
    assert!(!cache_file.exists());
}

#[test]
fn weather_subscription_runtime_stops_after_unsubscribe() {
    let server = MockServer::start(weather_routes);
    let dir = TempDir::new("weather-runtime");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["weather".to_owned()]));
    let controller = WeatherController::spawn(
        hub.clone(),
        WeatherConfig {
            name: "Runtime City".to_owned(),
            weather_enabled: true,
            auto_locate: false,
            scheduling_mode: "off".to_owned(),
            cache_file: Some(dir.path().join("location.json")),
            endpoints: mock_endpoints(&server.base()),
            timeout: Duration::from_secs(2),
            weather_interval: Duration::from_millis(60),
            auto_locate_interval: Duration::from_secs(1),
            retry_interval: Duration::from_millis(20),
        },
    );
    let (client, _rx) = subscribe_direct(&hub, weather::TOPIC);
    assert!(common::wait_until(
        || server.request_count() >= 3,
        Duration::from_secs(3)
    ));
    unsubscribe_direct(&hub, client, weather::TOPIC);
    thread::sleep(Duration::from_millis(150));
    let settled = server.request_count();
    thread::sleep(Duration::from_millis(220));
    assert_eq!(server.request_count(), settled);
    drop(controller);
}

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

struct NameRec {
    name_id: u16,
    platform: u16,
    encoding: u16,
    lang: u16,
    bytes: Vec<u8>,
}

impl NameRec {
    fn windows(name_id: u16, text: &str) -> Self {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .flat_map(|unit| unit.to_be_bytes())
            .collect();
        Self {
            name_id,
            platform: 3,
            encoding: 1,
            lang: 0x0409,
            bytes,
        }
    }

    fn mac_roman(name_id: u16, bytes: &[u8]) -> Self {
        Self {
            name_id,
            platform: 1,
            encoding: 0,
            lang: 0,
            bytes: bytes.to_vec(),
        }
    }
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn build_sfnt(
    records: &[NameRec],
    fixed_pitch: bool,
    panose_mono: bool,
    offset_delta: usize,
) -> Vec<u8> {
    let count = records.len();
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, count as u16);
    push_u16(&mut name, (6 + 12 * count) as u16);
    let mut strings = Vec::new();
    for record in records {
        push_u16(&mut name, record.platform);
        push_u16(&mut name, record.encoding);
        push_u16(&mut name, record.lang);
        push_u16(&mut name, record.name_id);
        push_u16(&mut name, record.bytes.len() as u16);
        push_u16(&mut name, strings.len() as u16);
        strings.extend_from_slice(&record.bytes);
    }
    name.extend_from_slice(&strings);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0002_0000u32.to_be_bytes());
    post[12..16].copy_from_slice(&u32::from(fixed_pitch).to_be_bytes());

    let mut os2 = vec![0u8; 78];
    if panose_mono {
        os2[35] = 9;
    }

    let tables: [(&[u8; 4], Vec<u8>); 3] = [(b"OS/2", os2), (b"name", name), (b"post", post)];
    let header_len = 12 + 16 * tables.len();
    let mut data = vec![0u8; header_len];
    data[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    data[4..6].copy_from_slice(&(tables.len() as u16).to_be_bytes());
    let mut cursor = header_len;
    for (index, (tag, table)) in tables.iter().enumerate() {
        let record = 12 + index * 16;
        data[record..record + 4].copy_from_slice(*tag);
        let absolute_offset = offset_delta + cursor;
        data[record + 8..record + 12].copy_from_slice(&(absolute_offset as u32).to_be_bytes());
        data[record + 12..record + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
        data.extend_from_slice(table);
        cursor = data.len();
        while !cursor.is_multiple_of(4) {
            data.push(0);
            cursor += 1;
        }
    }
    data
}

fn build_ttc(faces: &[(&[NameRec], bool, bool)]) -> Vec<u8> {
    let header_len = 12 + 4 * faces.len();
    let mut cursor = header_len;
    let mut offsets = Vec::new();
    let mut faces_bytes = Vec::new();
    for (records, fixed_pitch, panose_mono) in faces {
        offsets.push(cursor);
        let face = build_sfnt(records, *fixed_pitch, *panose_mono, cursor);
        cursor += face.len();
        faces_bytes.push(face);
    }
    let mut data = vec![0u8; header_len];
    data[0..4].copy_from_slice(b"ttcf");
    data[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    data[8..12].copy_from_slice(&(faces.len() as u32).to_be_bytes());
    for (index, offset) in offsets.iter().enumerate() {
        let pos = 12 + index * 4;
        data[pos..pos + 4].copy_from_slice(&(*offset as u32).to_be_bytes());
    }
    for face in faces_bytes {
        data.extend_from_slice(&face);
    }
    data
}

#[test]
fn fonts_sfnt_sync_parse_and_monospace_detection() {
    let records = [NameRec::windows(1, "Mono Sans")];
    let data = build_sfnt(&records, true, false, 0);
    let faces = sfnt::parse_font_data(&data);
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].family, "Mono Sans");
    assert!(faces[0].monospace);

    // nameID=16 优先于 nameID=1。
    let pref = build_sfnt(
        &[
            NameRec::windows(1, "Base Family"),
            NameRec::windows(16, "Typographic Family"),
        ],
        false,
        true,
        0,
    );
    let faces = sfnt::parse_font_data(&pref);
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].family, "Typographic Family");
    assert!(faces[0].monospace);

    // MacRoman 解码。
    let mac = build_sfnt(&[NameRec::mac_roman(1, b"Caf\x8E")], false, false, 0);
    let faces = sfnt::parse_font_data(&mac);
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].family, "Café");
    assert!(!faces[0].monospace);

    // OS/2 panose[3] == 9 单独也判等宽。
    let os2_mono = build_sfnt(&[NameRec::windows(1, "Panose Mono")], false, true, 0);
    assert!(sfnt::parse_font_data(&os2_mono)[0].monospace);

    // TTC 集合：两个字体面。
    let ttc = build_ttc(&[
        (&[NameRec::windows(1, "Alpha")], false, false),
        (&[NameRec::windows(1, "Beta")], true, false),
    ]);
    let faces = sfnt::parse_font_data(&ttc);
    assert_eq!(faces.len(), 2);
    assert_eq!(faces[0].family, "Alpha");
    assert!(!faces[0].monospace);
    assert_eq!(faces[1].family, "Beta");
    assert!(faces[1].monospace);

    // 截断与损坏输入只返回空结果，不 panic。
    for cut in [0usize, 1, 4, 8, 12, 20, 40, data.len() / 2, data.len() - 1] {
        let _ = sfnt::parse_font_data(&data[..cut]);
    }
    assert!(sfnt::parse_font_data(&[]).is_empty());
    assert!(sfnt::parse_font_data(&[0u8; 4]).is_empty());
    let mut bad = data.clone();
    let first_record = 12;
    bad[first_record + 8..first_record + 12].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    let _ = sfnt::parse_font_data(&bad);
    let mut bad_count = data.clone();
    bad_count[4..6].copy_from_slice(&0xFFFFu16.to_be_bytes());
    let _ = sfnt::parse_font_data(&bad_count);
}

#[test]
fn fonts_scan_directory_loop_and_lazy_controller() {
    let dir = TempDir::new("fonts-scan");
    let regular = build_sfnt(&[NameRec::windows(1, "Zeta")], false, false, 0);
    let mono = build_sfnt(&[NameRec::windows(1, "Mono Test")], true, false, 0);
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("regular.ttf"), &regular).unwrap();
    fs::write(sub.join("mono.otf"), &mono).unwrap();
    fs::write(sub.join("duplicate.ttf"), &regular).unwrap();
    // 制造 symlink 循环。
    std::os::unix::fs::symlink(dir.path(), sub.join("loop")).unwrap();

    let catalog = fonts::scan_font_dirs(&[dir.path().to_path_buf()]);
    let available: Vec<&str> = catalog
        .available
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(available, vec!["Mono Test", "Zeta"]);
    let mono_names: Vec<&str> = catalog
        .monospace
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(mono_names, vec!["Mono Test"]);

    // 本机字体目录扫描 smoke：不 panic、去重、等宽是可用列表子集。
    let host = fonts::scan_fonts();
    let keys: HashSet<String> = host.available.iter().map(|entry| entry.key.clone()).collect();
    assert_eq!(keys.len(), host.available.len());
    for entry in &host.monospace {
        assert!(keys.contains(&entry.key));
    }
    let mut sorted = host.available.clone();
    sorted.sort_by(|a, b| {
        a.key
            .to_lowercase()
            .cmp(&b.key.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    assert_eq!(
        host.available.iter().map(|e| &e.key).collect::<Vec<_>>(),
        sorted.iter().map(|e| &e.key).collect::<Vec<_>>()
    );

    // 延迟加载 + 订阅触发一次 + 显式 refresh 重扫。
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["fonts".to_owned()]));
    let controller = FontsController::spawn(
        hub.clone(),
        FontsConfig {
            dirs: Some(vec![dir.path().to_path_buf()]),
        },
    );
    let initial = value_to_json(&controller.state());
    assert_eq!(initial["loaded"], false);
    assert_eq!(controller.scan_count(), 0);

    let (client, _rx) = subscribe_direct(&hub, fonts::TOPIC);
    assert!(common::wait_until(
        || controller.scan_count() == 1,
        Duration::from_secs(2)
    ));
    let loaded = value_to_json(&controller.state());
    assert_eq!(loaded["loaded"], true);
    assert_eq!(loaded["loading"], false);
    assert_eq!(loaded["available"].as_array().unwrap().len(), 2);

    unsubscribe_direct(&hub, client, fonts::TOPIC);
    thread::sleep(Duration::from_millis(30));
    let (client2, _rx2) = subscribe_direct(&hub, fonts::TOPIC);
    thread::sleep(Duration::from_millis(120));
    assert_eq!(controller.scan_count(), 1);
    unsubscribe_direct(&hub, client2, fonts::TOPIC);

    fs::write(
        sub.join("later.ttf"),
        build_sfnt(&[NameRec::windows(1, "Later Mono")], false, true, 0),
    )
    .unwrap();
    let refreshed = value_to_json(&controller.refresh());
    assert_eq!(controller.scan_count(), 2);
    assert_eq!(refreshed["available"].as_array().unwrap().len(), 3);
    assert!(refreshed["monospace"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["key"] == "Later Mono"));

    let reply = invoke_rpc(&hub, "fonts.refresh", proto_json(serde_json::json!({})));
    let rpc_state = ok_reply_json(reply);
    assert_eq!(controller.scan_count(), 3);
    assert_eq!(rpc_state["loaded"], true);
    assert_eq!(rpc_state["available"].as_array().unwrap().len(), 3);
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

#[test]
fn notifications_rules_regex_glob_substring_and_redos_safety() {
    assert!(Regex::compile("^foo[0-9]+bar$")
        .unwrap()
        .is_match("foo123bar"));
    assert!(!Regex::compile("^foo[0-9]+bar$")
        .unwrap()
        .is_match("xfoo123bar"));
    assert!(Regex::compile("a.c").unwrap().is_match("abc"));
    assert!(!Regex::compile("a.c").unwrap().is_match("a\nc"));
    assert!(Regex::compile("(ab|c)d*").unwrap().is_match("cddd"));
    assert!(Regex::compile(r"\d+\s+\w+").unwrap().is_match("123 abc_def"));
    assert!(Regex::compile("[^0-9]+").unwrap().is_match("abc"));
    assert!(!Regex::compile("[^0-9]+").unwrap().is_match("123"));
    assert!(Regex::compile(r"a\.b").unwrap().is_match("a.b"));
    assert!(!Regex::compile(r"a\.b").unwrap().is_match("axb"));
    assert!(Regex::compile("colou?r").unwrap().is_match("color"));

    for invalid in [
        "(",
        "[a-",
        "*abc",
        "abc)",
        "[z-a]",
        "abc\\",
        "(?i)abc",
        "[a-\\d]",
    ] {
        assert!(
            Regex::compile(invalid).is_err(),
            "invalid regex accepted: {invalid}"
        );
        let pattern = format!("/{invalid}/");
        assert!(!rules::pattern_matches(&pattern, "anything"));
    }

    assert!(rules::pattern_matches("/error/", "prefix error suffix"));
    assert!(!rules::pattern_matches("/error/", "Error"));
    assert!(rules::pattern_matches("/[Ee]rror/", "Error"));
    assert!(rules::pattern_matches("DisCord*", "discord notification"));
    assert!(rules::pattern_matches("*discord*", "app: Discord"));
    assert!(rules::pattern_matches("foo*bar", "xxfooYYbarzz"));
    assert!(!rules::pattern_matches("foo*bar", "barfoo"));
    assert!(rules::pattern_matches("a.b*c", "a.bZZc"));
    assert!(!rules::pattern_matches("a.b*c", "axbZZc"));
    assert!(rules::pattern_matches("*", "anything"));
    assert!(rules::pattern_matches("Gmail", "new gmail message"));
    assert!(!rules::pattern_matches("Gmail", "mail"));
    assert!(!rules::pattern_matches("   ", "anything"));

    let rules = vec![
        Rule::new("", Some("mute")),
        Rule::new("/alarm/", Some("MUTE")),
        Rule::new("*discord*", Some("silence")),
        Rule::new("newsletter", Some("hide")),
        Rule::new("*", Some("weird")),
    ];
    assert_eq!(
        rules::evaluate(&rules, "app", "alarm bell", "body"),
        Some(RuleAction::Mute)
    );
    assert_eq!(
        rules::evaluate(&rules, "Discord", "x", ""),
        Some(RuleAction::Hide)
    );
    assert_eq!(
        rules::evaluate(&rules, "app", "newsletter", ""),
        Some(RuleAction::Hide)
    );
    assert_eq!(
        rules::evaluate(&rules, "other", "x", ""),
        Some(RuleAction::Block)
    );
    let no_match = vec![Rule::new("needle", Some("mute"))];
    assert_eq!(rules::evaluate(&no_match, "app", "haystack", ""), None);

    // ReDoS 经典灾难回溯模式必须在线性时间内完成。
    let redos = Regex::compile("(a+)+$").unwrap();
    let haystack = format!("{}b", "a".repeat(60));
    let started = Instant::now();
    assert!(!redos.is_match(&haystack));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "NFA took {:?}",
        started.elapsed()
    );
    let long = format!("{}b", "a".repeat(20_000));
    let started = Instant::now();
    assert!(!redos.is_match(&long));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "long NFA took {:?}",
        started.elapsed()
    );
    let alternate = Regex::compile("(a|aa)+$").unwrap();
    assert!(!alternate.is_match(&haystack));
    assert!(Regex::compile("(a*)*$").unwrap().is_match(&long));
}

#[test]
fn notifications_rpc_persistence_and_shared_image_reference_counts() {
    let dir = TempDir::new("notifications-rpc");
    let notifications_dir = dir.path().join("images/notifications");
    fs::create_dir_all(&notifications_dir).unwrap();
    let a_png = notifications_dir.join("a.png");
    let b_png = notifications_dir.join("b.png");
    let outside = dir.path().join("outside.png");
    fs::write(&a_png, b"a").unwrap();
    fs::write(&b_png, b"b").unwrap();
    fs::write(&outside, b"outside").unwrap();

    let history_file = dir.path().join("cache/notifications.json");
    let rules_file = dir.path().join("config/notification-rules.json");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["notifications".to_owned()]));
    let controller = NotificationController::spawn(
        hub.clone(),
        NotificationConfig {
            history_file: Some(history_file.clone()),
            rules_file: Some(rules_file.clone()),
            notifications_dir: Some(notifications_dir.clone()),
            max_history: 100,
            dnd: false,
            last_seen_ts: 0,
        },
    );

    let initial = value_to_json(&controller.state());
    assert_eq!(initial["dnd"], false);
    assert_eq!(initial["count"], 0);
    assert_eq!(initial["unreadCount"], 0);

    let dnd = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.set_dnd",
        proto_json(serde_json::json!({ "dnd": true })),
    ));
    assert_eq!(dnd["dnd"], true);

    let rules_reply = invoke_rpc(
        &hub,
        "notifications.set_rules",
        proto_json(serde_json::json!({
            "rules": [
                {"pattern": "*discord*", "action": "silence", "extra": 1},
                {"pattern": "/alarm/", "action": "mute"},
                {"pattern": "   "},
                {"pattern": "newsletter", "action": "hide"}
            ]
        })),
    );
    let rules_state = ok_reply_json(rules_reply);
    assert_eq!(rules_state["rules"].as_array().unwrap().len(), 3);
    let rules_disk: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&rules_file).expect("rules file")).unwrap();
    assert_eq!(rules_disk["rules"].as_array().unwrap().len(), 3);
    assert_eq!(rules_disk["rules"][0]["extra"], 1);
    assert_no_temp_files(dir.path());

    let eval_hide = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.evaluate_rule",
        proto_json(serde_json::json!({ "appName": "Discord", "summary": "", "body": "" })),
    ));
    assert_eq!(eval_hide["action"], "hide");
    let eval_mute = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.evaluate_rule",
        proto_json(serde_json::json!({ "appName": "Clock", "summary": "alarm bell", "body": "" })),
    ));
    assert_eq!(eval_mute["action"], "mute");
    let eval_hide2 = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.evaluate_rule",
        proto_json(serde_json::json!({ "appName": "Mail", "summary": "Newsletter", "body": "" })),
    ));
    assert_eq!(eval_hide2["action"], "hide");
    let eval_none = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.evaluate_rule",
        proto_json(serde_json::json!({ "appName": "Other", "summary": "x", "body": "" })),
    ));
    assert_eq!(eval_none["action"], serde_json::Value::Null);

    let a_cached_uri = format!("file://{}", a_png.to_string_lossy());
    let record = |value: serde_json::Value| {
        ok_reply_json(invoke_rpc(
            &hub,
            "notifications.record",
            proto_json(value),
        ))
    };
    let a1 = record(serde_json::json!({
        "id": "a1",
        "summary": "Hello",
        "body": "World",
        "appName": "App",
        "urgency": 1,
        "timestamp": 1000,
        "originalImage": a_cached_uri,
        "cachedImage": a_cached_uri,
        "actionsJson": "[]",
        "originalId": 9
    }));
    assert_eq!(a1["count"], 1);
    assert_eq!(a1["unreadCount"], 1);
    let a2 = record(serde_json::json!({
        "id": "a2",
        "summary": "Hello again",
        "body": "World",
        "appName": "App",
        "urgency": 9,
        "timestamp": 2000,
        "originalImage": a_png.to_string_lossy(),
        "cachedImage": a_png.to_string_lossy(),
        "actionsJson": "[]",
        "originalId": 10
    }));
    assert_eq!(a2["count"], 2);
    record(serde_json::json!({
        "id": "b3",
        "summary": "B",
        "body": "",
        "appName": "App",
        "urgency": 2,
        "timestamp": 3000,
        "originalImage": b_png.to_string_lossy(),
        "cachedImage": b_png.to_string_lossy(),
        "actionsJson": "[]",
        "originalId": 11
    }));
    let c4 = record(serde_json::json!({
        "id": "c4",
        "summary": "Outside",
        "body": "",
        "appName": "App",
        "urgency": 0,
        "timestamp": 4000,
        "originalImage": outside.to_string_lossy(),
        "cachedImage": outside.to_string_lossy(),
        "actionsJson": "[]",
        "originalId": 12
    }));
    assert_eq!(c4["count"], 4);
    assert_eq!(c4["unreadCount"], 4);

    let history_disk: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&history_file).expect("history file")).unwrap();
    let rows = history_disk["notifications"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["id"], "c4");
    assert_eq!(rows[1]["id"], "b3");
    assert_eq!(rows[2]["id"], "a2");
    assert_eq!(rows[2]["urgency"], 1);
    assert_eq!(rows[3]["id"], "a1");
    assert_eq!(rows[3]["actionsJson"], "[]");

    let (_, state_cached) = hub
        .cached_state(notifications::STATE_TOPIC)
        .expect("state topic cached");
    let state_json = value_to_json(&state_cached);
    assert_eq!(state_json["dnd"], true);
    assert_eq!(state_json["count"], 4);
    assert_eq!(state_json["rules"].as_array().unwrap().len(), 3);
    let (_, history_cached) = hub
        .cached_state(notifications::HISTORY_TOPIC)
        .expect("history topic cached");
    let history_json = value_to_json(&history_cached);
    let topic_rows = history_json["rows"].as_array().unwrap();
    assert_eq!(topic_rows.len(), 4);
    assert_eq!(topic_rows[0]["key"], "c4");
    assert_eq!(topic_rows[0]["id"], "c4");

    // 共享 cachedImage 引用计数：删除 a1 时 a2 仍引用 a.png，文件必须保留。
    let removed = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.remove",
        proto_json(serde_json::json!({ "id": "a1" })),
    ));
    assert_eq!(removed["count"], 3);
    assert!(a_png.exists(), "a.png deleted while a2 still references it");
    let removed = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.remove",
        proto_json(serde_json::json!({ "id": "a2" })),
    ));
    assert_eq!(removed["count"], 2);
    assert!(!a_png.exists(), "a.png should be removed with last reference");
    assert!(b_png.exists());
    let removed = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.remove",
        proto_json(serde_json::json!({ "id": "b3" })),
    ));
    assert_eq!(removed["count"], 1);
    assert!(!b_png.exists());
    let removed = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.remove",
        proto_json(serde_json::json!({ "id": "c4" })),
    ));
    assert_eq!(removed["count"], 0);
    assert!(outside.exists(), "non-cache image must never be deleted");
    assert_no_temp_files(dir.path());

    // load：外部写入旧数据，缺失缓存图片回退 originalImage 并写回修正。
    let legacy = serde_json::json!({
        "notifications": [
            {
                "id": "legacy1",
                "summary": "Legacy",
                "body": "B",
                "appName": "Old",
                "urgency": 7,
                "timestamp": 5000,
                "originalImage": "/orig/legacy.png",
                "cachedImage": notifications_dir.join("missing.png").to_string_lossy(),
                "actionsJson": "[]",
                "originalId": 42
            },
            {
                "id": "legacy2",
                "summary": "S",
                "body": "",
                "appName": "A",
                "urgency": 0,
                "timestamp": 6000,
                "originalImage": "/orig/other.png",
                "cachedImage": "nonsense-not-uri",
                "originalId": 0
            }
        ]
    });
    fs::write(&history_file, legacy.to_string()).unwrap();
    let loaded = ok_reply_json(invoke_rpc(
        &hub,
        "notifications.load",
        proto_json(serde_json::json!({})),
    ));
    assert_eq!(loaded["count"], 2);
    assert_eq!(loaded["unreadCount"], 2);
    assert_eq!(loaded["rules"].as_array().unwrap().len(), 3);
    let corrected: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&history_file).unwrap()).unwrap();
    let corrected_rows = corrected["notifications"].as_array().unwrap();
    assert_eq!(corrected_rows[0]["id"], "legacy1");
    assert_eq!(corrected_rows[0]["cachedImage"], "/orig/legacy.png");
    assert_eq!(corrected_rows[0]["urgency"], 1);
    assert_eq!(corrected_rows[1]["id"], "legacy2");
    assert_eq!(corrected_rows[1]["cachedImage"], "/orig/other.png");
    assert_eq!(corrected_rows[1]["urgency"], 0);
    assert_no_temp_files(dir.path());
}

#[test]
fn notifications_store_trim_clear_and_replace_cache() {
    let dir = TempDir::new("notifications-store");
    let notifications_dir = dir.path().join("images/notifications");
    fs::create_dir_all(&notifications_dir).unwrap();
    let shared = notifications_dir.join("shared.png");
    let other = notifications_dir.join("other.png");
    let third = notifications_dir.join("third.png");
    let outside = dir.path().join("outside.png");
    fs::write(&shared, b"s").unwrap();
    fs::write(&other, b"o").unwrap();
    fs::write(&third, b"t").unwrap();
    fs::write(&outside, b"x").unwrap();

    let history_file = dir.path().join("notifications.json");
    let mut store = NotificationStore::open(history_file.clone(), notifications_dir.clone(), 2);
    store.record(serde_json::json!({
        "id": "e1",
        "timestamp": 1,
        "cachedImage": shared.to_string_lossy()
    }));
    store.record(serde_json::json!({
        "id": "e2",
        "timestamp": 2,
        "cachedImage": shared.to_string_lossy()
    }));
    assert_eq!(store.count(), 2);
    assert!(shared.exists());
    store.record(serde_json::json!({
        "id": "e3",
        "timestamp": 3,
        "cachedImage": other.to_string_lossy()
    }));
    assert_eq!(store.count(), 2);
    assert_eq!(store.rows()[0]["id"], "e3");
    assert_eq!(store.rows()[1]["id"], "e2");
    assert!(
        shared.exists(),
        "shared.png still referenced by e2 after e1 trimmed"
    );
    store.record(serde_json::json!({
        "id": "e4",
        "timestamp": 4,
        "cachedImage": outside.to_string_lossy()
    }));
    assert_eq!(store.count(), 2);
    assert_eq!(store.rows()[0]["id"], "e4");
    assert_eq!(store.rows()[1]["id"], "e3");
    assert!(
        !shared.exists(),
        "shared.png should be removed after e2 trimmed"
    );
    assert!(other.exists());
    assert!(outside.exists());

    // replace_cached_image 释放旧路径。
    store.replace_cached_image("e4", &third.to_string_lossy());
    assert!(third.exists());
    assert!(outside.exists());
    store.replace_cached_image("e4", "");
    assert!(!third.exists());
    assert_eq!(store.rows()[0]["cachedImage"], "");

    // clear 释放所有仍被引用的缓存文件，非缓存路径不动。
    store.record(serde_json::json!({
        "id": "e5",
        "timestamp": 5,
        "cachedImage": other.to_string_lossy()
    }));
    let cleared = store.clear();
    assert_eq!(cleared, 2);
    assert_eq!(store.count(), 0);
    assert!(!other.exists());
    assert!(outside.exists());
    assert_no_temp_files(dir.path());
    let disk: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&history_file).unwrap()).unwrap();
    assert_eq!(disk["notifications"].as_array().unwrap().len(), 0);
}

// ---------------------------------------------------------------------------
// Migrated helper subcommands
// ---------------------------------------------------------------------------

#[test]
fn helpers_subcommand_dispatch() {
    assert_eq!(helpers::try_run_helper_subcommand(&[]), None);
    assert_eq!(
        helpers::try_run_helper_subcommand(&["bluetooth-pair".to_owned()]),
        None
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["unknown-command".to_owned()]),
        None
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["vscode-themes".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&[
            "vscode-themes".to_owned(),
            "/nonexistent-p34-extensions".to_owned()
        ]),
        Some(ExitCode::from(1))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["kde-apply".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["kde-apply-scheme".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["khal-events".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&[
            "khal-events".to_owned(),
            "not-a-date".to_owned(),
            "1d".to_owned()
        ]),
        Some(ExitCode::from(1))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["apply".to_owned()]),
        Some(ExitCode::from(1))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["gtk-refresh".to_owned()]),
        Some(ExitCode::from(1))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["eds".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["eds".to_owned(), "bogus".to_owned()]),
        Some(ExitCode::from(2))
    );
    assert_eq!(
        helpers::try_run_helper_subcommand(&["wl-probe".to_owned(), "extra".to_owned()]),
        Some(ExitCode::from(1))
    );
}

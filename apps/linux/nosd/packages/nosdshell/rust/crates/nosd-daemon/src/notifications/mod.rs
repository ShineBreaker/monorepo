//! 通知服务域：规则引擎、历史持久化、共享缓存引用清理与 DND 状态。

pub mod rules;
pub mod store;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nosd_protocol::{Call, ListOp, Reply, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply, RpcContext};
use crate::support::{args_to_json, atomic_write, json_to_proto, shell_cache_dir, shell_config_dir};

use self::rules::{evaluate, Rule};
use self::store::NotificationStore;

pub const STATE_TOPIC: &str = "notifications.state";
pub const HISTORY_TOPIC: &str = "notifications.history";
pub const DEFAULT_MAX_HISTORY: usize = 100;

#[derive(Debug, Clone)]
pub struct NotificationConfig {
    pub history_file: Option<PathBuf>,
    pub rules_file: Option<PathBuf>,
    pub notifications_dir: Option<PathBuf>,
    pub max_history: usize,
    pub dnd: bool,
    pub last_seen_ts: i64,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            history_file: None,
            rules_file: None,
            notifications_dir: None,
            max_history: DEFAULT_MAX_HISTORY,
            dnd: false,
            last_seen_ts: 0,
        }
    }
}

/// 默认历史文件：`NOSD_NOTIF_HISTORY_FILE` 或 cacheDir/notifications.json。
pub fn default_history_file() -> PathBuf {
    if let Some(explicit) = env::var_os("NOSD_NOTIF_HISTORY_FILE").filter(|value| !value.is_empty())
    {
        return PathBuf::from(explicit);
    }
    shell_cache_dir().join("notifications.json")
}

/// 默认规则文件：configDir/notification-rules.json。
pub fn default_rules_file() -> PathBuf {
    shell_config_dir().join("notification-rules.json")
}

/// 默认通知图片缓存目录：cacheDir/images/notifications。
pub fn default_notifications_dir() -> PathBuf {
    shell_cache_dir().join("images").join("notifications")
}

struct ServiceState {
    store: NotificationStore,
    rules: Vec<serde_json::Value>,
    dnd: bool,
    last_seen_ts: i64,
    rules_file: PathBuf,
}

struct Inner {
    hub: Arc<Hub>,
    state: Mutex<ServiceState>,
    state_rev: AtomicU64,
    history_rev: AtomicU64,
}

pub struct NotificationController {
    inner: Arc<Inner>,
}

impl NotificationController {
    pub fn spawn(hub: Arc<Hub>, config: NotificationConfig) -> Self {
        let history_file = config.history_file.unwrap_or_else(default_history_file);
        let rules_file = config.rules_file.unwrap_or_else(default_rules_file);
        let notifications_dir = config
            .notifications_dir
            .unwrap_or_else(default_notifications_dir);
        let max_history = if config.max_history == 0 {
            DEFAULT_MAX_HISTORY
        } else {
            config.max_history
        };
        let store = NotificationStore::open(history_file, notifications_dir, max_history);
        let rules = load_rules_file(&rules_file);
        let inner = Arc::new(Inner {
            hub: hub.clone(),
            state: Mutex::new(ServiceState {
                store,
                rules,
                dnd: config.dnd,
                last_seen_ts: config.last_seen_ts,
                rules_file,
            }),
            state_rev: AtomicU64::new(0),
            history_rev: AtomicU64::new(0),
        });

        for method in [
            "notifications.record",
            "notifications.remove",
            "notifications.clear",
            "notifications.set_dnd",
            "notifications.evaluate_rule",
            "notifications.set_rules",
            "notifications.load",
            "notifications.replace_cached_image",
            "notifications.clear_actions",
        ] {
            register_method(&hub, &inner, method);
        }

        inner.publish_state();
        inner.publish_history();
        Self { inner }
    }

    /// 当前 `notifications.state` 快照。
    pub fn state(&self) -> Value {
        self.inner.state_proto()
    }

    /// 通过统一分发入口调用 RPC（测试与未来 ctl 直连用）。
    pub fn handle_rpc(&self, method: &str, args: &Value) -> Result<Value, String> {
        dispatch(&self.inner, method, args)
    }
}

impl Inner {
    fn unread_count(&self, state: &ServiceState) -> usize {
        state
            .store
            .rows()
            .iter()
            .filter(|row| {
                row.get("timestamp")
                    .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
                    .unwrap_or(0)
                    > state.last_seen_ts
            })
            .count()
    }

    fn state_json(&self) -> serde_json::Value {
        let state = self.state.lock().expect("notifications state lock poisoned");
        let unread = self.unread_count(&state);
        serde_json::json!({
            "dnd": state.dnd,
            "count": state.store.count(),
            "unreadCount": unread,
            "rules": state.rules,
        })
    }

    fn state_proto(&self) -> Value {
        json_to_proto(&self.state_json())
    }

    fn history_rows_proto(&self) -> Vec<Value> {
        let state = self.state.lock().expect("notifications state lock poisoned");
        state
            .store
            .rows()
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let mut object = row.as_object().cloned().unwrap_or_default();
                let id = object
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let key = if id.is_empty() {
                    format!("row-{index}")
                } else {
                    id
                };
                object.insert("key".to_owned(), serde_json::Value::String(key));
                json_to_proto(&serde_json::Value::Object(object))
            })
            .collect()
    }

    fn publish_state(&self) {
        let snapshot = self.state_json();
        let rev = self.state_rev.fetch_add(1, Ordering::SeqCst) + 1;
        self.hub
            .publish_snapshot(STATE_TOPIC, rev, json_to_proto(&snapshot));
    }

    fn publish_history(&self) {
        let rows = self.history_rows_proto();
        let rev = self.history_rev.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self
            .hub
            .publish_list_delta(HISTORY_TOPIC, rev, vec![ListOp::Reset { rows }]);
    }

    fn save_rules(&self, rules_file: &std::path::Path, rules: &[serde_json::Value]) {
        let payload = serde_json::json!({ "rules": rules });
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = atomic_write(rules_file, &bytes);
        }
    }
}

fn load_rules_file(path: &std::path::Path) -> Vec<serde_json::Value> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(items) = value.get("rules").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    filter_rules(items)
}

fn filter_rules(items: &[serde_json::Value]) -> Vec<serde_json::Value> {
    items
        .iter()
        .filter(|item| Rule::from_json(item).is_some())
        .cloned()
        .collect()
}

fn register_method(hub: &Hub, inner: &Arc<Inner>, method: &'static str) {
    let weak = Arc::downgrade(inner);
    hub.register_rpc(
        method,
        move |call: &Call, _ctx: &RpcContext<'_>| -> Reply {
            let Some(inner) = weak.upgrade() else {
                return error_reply(call, "notifications service unavailable");
            };
            match dispatch(&inner, method, &call.args) {
                Ok(result) => ok_reply(call, result),
                Err(err) => error_reply(call, err),
            }
        },
    );
}

fn dispatch(inner: &Inner, method: &str, args: &Value) -> Result<Value, String> {
    match method {
        "notifications.record" => {
            let args_json = args_to_json(args);
            let object = match &args_json {
                serde_json::Value::Object(map) => {
                    if let Some(nested) = map.get("notification").and_then(|v| v.as_object()) {
                        nested.clone()
                    } else {
                        map.clone()
                    }
                }
                _ => {
                    return Err("notifications.record requires a notification object".to_owned())
                }
            };
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                let stored = state
                    .store
                    .record(serde_json::Value::Object(object));
                if stored.is_null() {
                    return Err("notifications.record: invalid notification".to_owned());
                }
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        "notifications.remove" => {
            let args_json = args_to_json(args);
            let id = args_json
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "notifications.remove requires string id".to_owned())?;
            let keep_images = args_json
                .get("keepImages")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                if keep_images {
                    state.store.remove_keep_images(id);
                } else {
                    state.store.remove(id);
                }
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        "notifications.clear" => {
            let args_json = args_to_json(args);
            let keep_images = args_json
                .get("keepImages")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                if keep_images {
                    state.store.clear_keep_images();
                } else {
                    state.store.clear();
                }
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        "notifications.set_dnd" => {
            let args_json = args_to_json(args);
            let dnd = args_json
                .get("dnd")
                .or_else(|| args_json.get("doNotDisturb"))
                .or_else(|| args_json.get("enabled"))
                .and_then(|v| v.as_bool())
                .ok_or_else(|| "notifications.set_dnd requires bool dnd".to_owned())?;
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                state.dnd = dnd;
            }
            inner.publish_state();
            Ok(inner.state_proto())
        }
        "notifications.evaluate_rule" => {
            let args_json = args_to_json(args);
            let app = args_json
                .get("appName")
                .or_else(|| args_json.get("app"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let summary = args_json
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let body = args_json
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let action = {
                let state = inner.state.lock().expect("notifications state lock poisoned");
                let parsed: Vec<Rule> = state
                    .rules
                    .iter()
                    .filter_map(Rule::from_json)
                    .collect();
                evaluate(&parsed, app, summary, body)
            };
            let action_value = match action {
                Some(action) => serde_json::Value::String(action.as_str().to_owned()),
                None => serde_json::Value::Null,
            };
            let result = serde_json::json!({ "action": action_value });
            Ok(json_to_proto(&result))
        }
        "notifications.set_rules" => {
            let args_json = args_to_json(args);
            let items = match &args_json {
                serde_json::Value::Array(items) => items.as_slice(),
                serde_json::Value::Object(map) => map
                    .get("rules")
                    .and_then(|v| v.as_array())
                    .map(Vec::as_slice)
                    .ok_or_else(|| "notifications.set_rules requires rules array".to_owned())?,
                _ => return Err("notifications.set_rules requires rules array".to_owned()),
            };
            let filtered = filter_rules(items);
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                state.rules = filtered.clone();
                let rules_file = state.rules_file.clone();
                inner.save_rules(&rules_file, &state.rules);
            }
            inner.publish_state();
            Ok(inner.state_proto())
        }
        "notifications.replace_cached_image" => {
            let args_json = args_to_json(args);
            let id = args_json
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    "notifications.replace_cached_image requires string id".to_owned()
                })?;
            let cached = args_json
                .get("cachedImage")
                .or_else(|| args_json.get("path"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    "notifications.replace_cached_image requires cachedImage".to_owned()
                })?;
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                state.store.replace_cached_image(id, cached);
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        "notifications.clear_actions" => {
            let args_json = args_to_json(args);
            let id = args_json
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "notifications.clear_actions requires string id".to_owned())?;
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                state.store.clear_actions(id);
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        "notifications.load" => {
            {
                let mut state = inner.state.lock().expect("notifications state lock poisoned");
                state.store.reload();
                let rules_file = state.rules_file.clone();
                state.rules = load_rules_file(&rules_file);
            }
            inner.publish_state();
            inner.publish_history();
            Ok(inner.state_proto())
        }
        _ => Err(format!("unknown notifications method: {method}")),
    }
}

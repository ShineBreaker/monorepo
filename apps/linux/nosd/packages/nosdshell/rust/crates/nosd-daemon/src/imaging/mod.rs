//! 原生成像管线：壁纸索引、多线程缩略图/预模糊/通知图标缓存与主题配色。
//!
//! 彻底替代旧 QML 成像/壁纸服务的 `convert`、`identify`、`find`、`stat`、
//! `rm` 等外部子进程调用，所有解码、缩放、模糊、配色与原子写盘均在
//! daemon 进程内完成。

pub mod cache;
pub mod hash;
pub mod theme;
pub mod theme_engine;
pub mod wallpaper;

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nosd_protocol::{Call, Reply, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply, RpcContext};
use cache::{Fit, ImageCache};
use wallpaper::{ScanOptions, WallpaperIndex};

pub const TOPIC_THEME_STATE: &str = "theme.state";
pub const TOPIC_IMAGING: &str = "imaging";

struct ThemeSnapshot {
    rev: u64,
    state: Value,
}

#[derive(Default)]
struct AutomationState {
    enabled: bool,
    interval_secs: u64,
}

struct AutomationControl {
    state: Mutex<AutomationState>,
    wake: Condvar,
}

impl AutomationControl {
    fn new() -> Self {
        Self {
            state: Mutex::new(AutomationState {
                enabled: false,
                interval_secs: 300,
            }),
            wake: Condvar::new(),
        }
    }
}

/// 成像域服务：聚合壁纸索引、图像缓存与主题状态，并把 RPC 注册到 Hub。
pub struct ImagingService {
    pub wallpaper: WallpaperIndex,
    pub cache: ImageCache,
    theme_state: Mutex<Option<ThemeSnapshot>>,
    hub: Option<Weak<Hub>>,
    automation: Arc<AutomationControl>,
    automation_thread: Mutex<Option<JoinHandle<()>>>,
}

impl ImagingService {
    /// 独立构造（不绑定 Hub；供库调用与测试直接使用）。
    pub fn new(cache_root: PathBuf) -> Self {
        Self {
            wallpaper: WallpaperIndex::new(),
            cache: ImageCache::new(cache_root),
            theme_state: Mutex::new(None),
            hub: None,
            automation: Arc::new(AutomationControl::new()),
            automation_thread: Mutex::new(None),
        }
    }

    /// 使用默认缓存根 `$XDG_CACHE_HOME/nosdshell/images` 注册到 Hub。
    pub fn attach(hub: &Arc<Hub>) -> Arc<Self> {
        Self::attach_with_cache_root(hub, ImageCache::default_root())
    }

    /// 使用指定缓存根注册到 Hub，返回共享服务句柄。
    pub fn attach_with_cache_root(hub: &Arc<Hub>, cache_root: PathBuf) -> Arc<Self> {
        let service = Arc::new(Self {
            wallpaper: WallpaperIndex::new(),
            cache: ImageCache::new(cache_root),
            theme_state: Mutex::new(None),
            hub: Some(Arc::downgrade(hub)),
            automation: Arc::new(AutomationControl::new()),
            automation_thread: Mutex::new(None),
        });
        service.register_rpcs(hub);
        service
    }

    fn register_rpcs(self: &Arc<Self>, hub: &Hub) {
        let service = Arc::clone(self);
        hub.register_rpc("wallpaper.scan", move |call, ctx| {
            service.handle_wallpaper_scan(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("wallpaper.set", move |call, ctx| {
            service.handle_wallpaper_set(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("wallpaper.random", move |call, ctx| {
            service.handle_wallpaper_random(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("wallpaper.configure_automation", move |call, ctx| {
            service.handle_wallpaper_configure_automation(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.thumbnail", move |call, ctx| {
            service.handle_thumbnail(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.blur", move |call, ctx| {
            service.handle_blur(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.cache_notification_icon", move |call, ctx| {
            service.handle_cache_notification_icon(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.release_notification_icon", move |call, _ctx| {
            service.handle_release_notification_icon(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.warm_thumbnails", move |call, _ctx| {
            service.handle_warm_thumbnails(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.prune_cache", move |call, _ctx| {
            service.handle_prune_cache(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.prune_notifications", move |call, _ctx| {
            service.handle_prune_notifications(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("imaging.clear_cache", move |call, _ctx| {
            service.handle_clear_cache(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("theme.extract_wallpaper", move |call, ctx| {
            service.handle_theme_extract(call, ctx)
        });
        let service = Arc::clone(self);
        hub.register_rpc("theme.get_palette", move |call, _ctx| {
            service.handle_theme_get_palette(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("theme.render_templates", move |call, _ctx| {
            service.handle_theme_render_templates(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("theme.ensure_user_templates", move |call, _ctx| {
            service.handle_theme_ensure_user_templates(call)
        });
        let service = Arc::clone(self);
        hub.register_rpc("theme.detect_installed", move |call, _ctx| {
            service.handle_theme_detect_installed(call)
        });
    }

    fn handle_wallpaper_scan(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let directory = required_text(&call.args, "directory")?;
            let options = ScanOptions {
                recursive: optional_bool(&call.args, "recursive", false)?,
                show_hidden: optional_bool(&call.args, "showHidden", false)?,
                sort_order: optional_text(&call.args, "sortOrder")?
                    .unwrap_or("name")
                    .to_owned(),
                with_dirs: optional_bool(&call.args, "withDirs", false)?,
            };
            self.wallpaper.scan_with_options(directory, &options, ctx.hub())
        })
    }

    fn handle_wallpaper_set(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let path = required_text(&call.args, "path")?;
            let output = optional_text(&call.args, "output")?;
            self.wallpaper.set(path, output, ctx.hub())
        })
    }

    fn handle_wallpaper_random(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let output = optional_text(&call.args, "output")?;
            self.wallpaper.random(output, ctx.hub())
        })
    }

    fn handle_thumbnail(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let path = required_text_any(&call.args, &["path", "source"])?;
            let width = required_u32(&call.args, "width")?;
            let height = required_u32(&call.args, "height")?;
            let fit = optional_fit(&call.args)?;
            let kind = optional_text(&call.args, "kind")?.unwrap_or("thumb");
            let entry = if kind == "large" {
                self.cache.large(std::path::Path::new(path), width, height, fit)?
            } else {
                self.cache.thumbnail(std::path::Path::new(path), width, height, fit)?
            };
            let value = entry.to_value();
            ctx.hub().publish_event(TOPIC_IMAGING, "thumbnail_ready", value.clone());
            Ok(value)
        })
    }

    fn handle_blur(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let path = required_text_any(&call.args, &["path", "source"])?;
            let width = required_u32(&call.args, "width")?;
            let height = required_u32(&call.args, "height")?;
            let sigma = optional_f64(&call.args, "sigma")?.map(|value| value as f32);
            let entry = self
                .cache
                .blur(std::path::Path::new(path), width, height, sigma)?;
            let value = entry.to_value();
            ctx.hub().publish_event(TOPIC_IMAGING, "thumbnail_ready", value.clone());
            Ok(value)
        })
    }

    fn handle_cache_notification_icon(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let path = required_text(&call.args, "path")?;
            let key_source = optional_text(&call.args, "uri")?
                .or(optional_text(&call.args, "key")?);
            let owner = optional_text(&call.args, "owner")?.unwrap_or("default");
            let entry = self.cache.cache_notification_icon_with_key(
                std::path::Path::new(path),
                key_source,
                owner,
            )?;
            let value = entry.to_value();
            ctx.hub().publish_event(TOPIC_IMAGING, "notification_icon_ready", value.clone());
            Ok(value)
        })
    }

    fn handle_release_notification_icon(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let owner = optional_text(&call.args, "owner")?;
            let target = optional_text(&call.args, "cachePath")?
                .or(optional_text(&call.args, "hash")?)
                .or(optional_text(&call.args, "path")?);
            let release = match owner.filter(|value| !value.is_empty()) {
                Some(owner) => self.cache.release_notification_icon(owner, target)?,
                None => {
                    let Some(target) = target else {
                        return Err("release_notification_icon requires cachePath or owner".to_owned());
                    };
                    self.cache.release_notification_icon_all(target)?
                }
            };
            Ok(release.to_value())
        })
    }

    fn handle_warm_thumbnails(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let paths = required_text_array(&call.args, "paths")?;
            let width = required_u32(&call.args, "width")?;
            let height = required_u32(&call.args, "height")?;
            let fit = optional_fit(&call.args)?;
            let queued = self.cache.warm_thumbnails(
                &paths,
                width,
                height,
                fit,
                self.hub.clone(),
            )?;
            Ok(Value::object([
                ("queued", Value::Unsigned(queued as u64)),
                ("workerCount", Value::Unsigned(self.cache.worker_count() as u64)),
            ]))
        })
    }

    fn handle_prune_cache(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let max_age_days = optional_f64(&call.args, "maxAgeDays")?;
            let max_bytes = optional_u64(&call.args, "maxBytes")?;
            let report = self.cache.prune_cache(max_age_days, max_bytes)?;
            Ok(report.to_value())
        })
    }

    fn handle_prune_notifications(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let max_age_days = optional_f64(&call.args, "maxAgeDays")?.or(Some(15.0));
            let protect = match call.args.get("protect") {
                Some(Value::Array(items)) => {
                    let mut out = Vec::with_capacity(items.len());
                    for (index, item) in items.iter().enumerate() {
                        match item {
                            Value::Text(text) => out.push(text.clone()),
                            _ => return Err(format!("argument protect[{index}] must be text")),
                        }
                    }
                    out
                }
                Some(Value::Null) | None => Vec::new(),
                Some(_) => return Err("argument protect must be an array of strings".to_owned()),
            };
            self.cache.prune_notifications(max_age_days, &protect)
        })
    }

    fn handle_clear_cache(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let scope = optional_text(&call.args, "scope")?.unwrap_or("all");
            let report = self.cache.clear_cache(scope)?;
            Ok(report.to_value())
        })
    }

    fn handle_theme_extract(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let state = theme::extract_request(&call.args)?;
            let mut guard = self.theme_state.lock().expect("theme state poisoned");
            let rev = guard.as_ref().map(|snapshot| snapshot.rev + 1).unwrap_or(1);
            *guard = Some(ThemeSnapshot {
                rev,
                state: state.clone(),
            });
            ctx.hub().publish_snapshot(TOPIC_THEME_STATE, rev, state.clone());
            Ok(state)
        })
    }

    fn handle_theme_get_palette(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let guard = self.theme_state.lock().expect("theme state poisoned");
            Ok(guard
                .as_ref()
                .map(|snapshot| snapshot.state.clone())
                .unwrap_or_else(|| Value::Map(Vec::new())))
        })
    }

    fn handle_theme_render_templates(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            theme::render_templates_request(&call.args)
        })
    }

    fn handle_theme_ensure_user_templates(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            theme::ensure_user_templates_request(&call.args)
        })
    }

    fn handle_theme_detect_installed(&self, call: &Call) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            theme::detect_installed_request(&call.args)
        })
    }
    fn handle_wallpaper_configure_automation(
        &self,
        call: &Call,
        ctx: &RpcContext<'_>,
    ) -> Reply {
        finish(call, || {
            ensure_args_map(&call.args)?;
            let enabled = optional_bool(&call.args, "enabled", false)?;
            let interval_secs = optional_u64(&call.args, "intervalSec")?
                .unwrap_or(300)
                .max(1);
            {
                let mut state = self
                    .automation
                    .state
                    .lock()
                    .expect("automation state poisoned");
                state.enabled = enabled;
                state.interval_secs = interval_secs;
                self.automation.wake.notify_all();
            }
            let mut handle = self
                .automation_thread
                .lock()
                .expect("automation thread lock poisoned");
            let active = handle
                .as_ref()
                .map(|join| !join.is_finished())
                .unwrap_or(false);
            if enabled && !active {
                let control = Arc::clone(&self.automation);
                let hub = self.hub.clone();
                let join = thread::Builder::new()
                    .name("nosd-wallpaper-automation".to_owned())
                    .spawn(move || automation_loop(control, hub))
                    .map_err(|err| format!("spawn wallpaper automation: {err}"))?;
                *handle = Some(join);
            }
            let _ = ctx;
            Ok(Value::object([
                ("enabled", Value::Bool(enabled)),
                ("intervalSec", Value::Unsigned(interval_secs)),
            ]))
        })
    }
}

fn automation_loop(control: Arc<AutomationControl>, hub: Option<Weak<Hub>>) {
    let step = Duration::from_millis(500);
    let mut elapsed = Duration::ZERO;
    loop {
        let (guard, woken) = {
            let state = control
                .state
                .lock()
                .expect("automation state poisoned");
            if !state.enabled {
                let guard = control
                    .wake
                    .wait(state)
                    .expect("automation state poisoned");
                (guard, true)
            } else {
                let (guard, timeout) = control
                    .wake
                    .wait_timeout(state, step)
                    .expect("automation state poisoned");
                let woken = !timeout.timed_out();
                (guard, woken)
            }
        };
        if !guard.enabled {
            elapsed = Duration::ZERO;
            continue;
        }
        let interval = Duration::from_secs(guard.interval_secs.max(1));
        let interval_secs = guard.interval_secs.max(1);
        drop(guard);
        if woken {
            elapsed = Duration::ZERO;
            continue;
        }
        elapsed += step;
        if elapsed >= interval {
            elapsed = Duration::ZERO;
            if let Some(hub) = hub.as_ref().and_then(Weak::upgrade) {
                hub.publish_event(
                    TOPIC_IMAGING,
                    "wallpaper_tick",
                    Value::object([("intervalSec", Value::Unsigned(interval_secs))]),
                );
            }
        }
    }
}


fn finish(call: &Call, result: impl FnOnce() -> Result<Value, String>) -> Reply {
    match result() {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

fn ensure_args_map(args: &Value) -> Result<(), String> {
    if matches!(args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn required_text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    match args.get(key) {
        Some(Value::Text(text)) => Ok(text.as_str()),
        Some(_) => Err(format!("argument {key} must be text")),
        None => Err(format!("missing argument: {key}")),
    }
}

fn required_text_any<'a>(args: &'a Value, keys: &[&str]) -> Result<&'a str, String> {
    for key in keys {
        if let Some(Value::Text(text)) = args.get(key) {
            return Ok(text.as_str());
        }
    }
    Err(format!("missing argument: {}", keys[0]))
}

fn optional_text<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(format!("argument {key} must be text")),
    }
}

fn optional_bool(args: &Value, key: &str, default: bool) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("argument {key} must be a bool")),
    }
}

fn optional_u64(args: &Value, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Unsigned(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("argument {key} must be an unsigned integer")),
    }
}

fn required_u32(args: &Value, key: &str) -> Result<u32, String> {
    let raw = optional_u64(args, key)?.ok_or_else(|| format!("missing argument: {key}"))?;
    u32::try_from(raw).map_err(|_| format!("argument {key} is out of range for u32"))
}

fn optional_f64(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Float(value)) => Ok(Some(*value)),
        Some(Value::Unsigned(value)) => Ok(Some(*value as f64)),
        Some(Value::Negative(value)) => Ok(Some(-1.0 - (*value as f64))),
        Some(_) => Err(format!("argument {key} must be a number")),
    }
}

fn optional_fit(args: &Value) -> Result<Fit, String> {
    match optional_text(args, "fit")?.or(optional_text(args, "mode")?) {
        Some(raw) => Fit::parse(raw),
        None => Ok(Fit::Cover),
    }
}

fn required_text_array(args: &Value, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                match item {
                    Value::Text(text) => out.push(text.clone()),
                    _ => return Err(format!("argument {key}[{index}] must be text")),
                }
            }
            Ok(out)
        }
        Some(_) => Err(format!("argument {key} must be an array of strings")),
        None => Err(format!("missing argument: {key}")),
    }
}

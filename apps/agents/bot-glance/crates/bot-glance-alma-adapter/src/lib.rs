//! Alma 本地服务后端适配器：HTTP 控制 + `/ws/threads` 实时事件 + 本地 Unix Socket 宠物桥。
//!
//! 协议依据本机 Alma 0.4 源码实勘（见 `research-alma.md` 与 `alma-protocol-details.md`）：
//! - 探测：`ALMA_PORT` → `~/.config/alma/native-server-*.pid` → 配置的 `backends.alma.url`；
//! - 控制：`GET /api/health`、`GET /api/bots`、`POST /api/bots/:id/dm`、
//!   `POST /api/threads/:threadId/send`、`GET /api/threads/:threadId/messages`、
//!   `POST /api/threads/:id/activate`；
//! - 插件：`GET/POST /api/plugins`、`POST /api/plugins/bot-glance/enable|disable`、
//!   `POST /api/plugins/refresh`、`DELETE /api/plugins/bot-glance`；
//! - 取消：WS `/ws/threads` 发送 `{"type":"stop_generation","data":{"threadId":"..."}}`；
//! - 桥接：`$XDG_RUNTIME_DIR/bot-glance-alma.sock` 接收 `bot-glance-alma-plugin` 的
//!   NDJSON `pet_directive` / `hook_event`。
//!
//! Alma 不提供审批/提问协议，`approvals`/`questions` 能力为 `false`；`activate_thread`
//! 仅激活服务端线程，不伪造桌面窗口聚焦。

use async_channel::Sender;
use bot_glance_backend_api::{
    ActionResponse, Attachment, BackendAdapter, BackendCapabilities, BackendConfigConstraint,
    BackendConfigField, BackendConfigSchema, BackendConfigValueType, BackendDetection,
    BackendError, BackendId, BotClient, BotEvent, BotEventStream, BotProfile, BotRunState,
    HistoryMessage, HistoryPage, MessageRole, PetAction, PluginInstaller, PluginState, StreamKind,
};
use bot_glance_core::backend::http::http_get_sync;
use bot_glance_core::security;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

/// 随包 Alma 插件 ID。
pub const PLUGIN_ID: &str = "bot-glance";
/// 默认 Alma 本地服务基址。
pub const DEFAULT_URL: &str = "http://127.0.0.1:23001/";

/// Alma-owned fields for the registered [backends.alma] section.
pub fn backend_config_schema() -> BackendConfigSchema {
    BackendConfigSchema {
        fields: vec![BackendConfigField {
            key: "url".to_owned(),
            value_type: BackendConfigValueType::String,
            required: false,
            default: Some(toml::Value::String(DEFAULT_URL.to_owned())),
            constraint: BackendConfigConstraint::LoopbackHttpBaseUrl,
        }],
        reject_unknown_fields: false,
    }
}

pub fn normalize_config_url(value: &str) -> Result<String, BackendError> {
    let mut values = toml::Table::new();
    values.insert("url".to_owned(), toml::Value::String(value.to_owned()));
    config_url(&values)
}

fn config_url(values: &toml::Table) -> Result<String, BackendError> {
    backend_config_schema()
        .validate(values)?
        .get("url")
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            BackendError::InvalidInput("Alma config schema did not provide a URL".to_owned())
        })
}

/// 覆盖随包插件目录（测试与开发用）。
const PLUGIN_DIR_ENV: &str = "BOT_GLANCE_ALMA_PLUGIN_DIR";
/// 覆盖 Unix Socket 路径（测试与开发用）。
const SOCKET_PATH_ENV: &str = "BOT_GLANCE_ALMA_SOCKET";
/// Alma 本地服务端口环境变量。
const PORT_ENV: &str = "ALMA_PORT";
/// 同步探测单次 HTTP 请求超时。
const DETECT_TIMEOUT: Duration = Duration::from_secs(2);
/// 事件摘要最大字符数。
const MAX_SUMMARY_CHARS: usize = 120;
/// 线程标题缓存有效期：Alma 的自动标题可能在一轮对话后才生成。
const THREAD_TITLE_TTL: Duration = Duration::from_secs(60);
/// 线程标题查询单次请求上限，避免 Alma 无响应时拖慢事件投递。
const THREAD_TITLE_TIMEOUT: Duration = Duration::from_millis(800);

/// Alma 适配器的连接与测试选项。
#[derive(Clone, Debug)]
pub struct AlmaOptions {
    /// 配置中的 `[backends.alma].url`。
    pub url: String,
    /// 显式端口（来自 `ALMA_PORT`）；优先于 pid 文件与配置。
    pub port: Option<u16>,
    /// `native-server-*.pid` 所在目录（默认 `~/.config/alma`）。
    pub pid_dir: Option<PathBuf>,
    /// 随包 `bot-glance-alma-plugin` 目录。
    pub plugin_dir: Option<PathBuf>,
    /// 本地 NDJSON 桥接 Socket 路径。
    pub socket_path: PathBuf,
    /// 覆盖安装探针；`None` 时按本机痕迹判断。
    pub installed: Option<bool>,
}

impl AlmaOptions {
    /// 从进程环境与配置 URL 构造默认选项。
    pub fn from_config_url(url: &str) -> Self {
        let port = env_port();
        let home = std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let pid_dir = xdg_config
            .or_else(|| home.map(|home| home.join(".config")))
            .map(|root| root.join("alma"));
        let socket_path = std::env::var_os(SOCKET_PATH_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_socket_path);
        Self {
            url: url.to_owned(),
            port,
            pid_dir,
            plugin_dir: locate_plugin_dir(),
            socket_path,
            installed: None,
        }
    }
}

fn env_port() -> Option<u16> {
    std::env::var(PORT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
}

fn default_socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("bot-glance-alma.sock")
}

/// 查找随包 `bot-glance-alma-plugin` 目录：环境变量 → 安装前缀 → 源码树。
fn locate_plugin_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(PLUGIN_DIR_ENV).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let mut candidates = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("plugins")
        .join("bot-glance-alma-plugin")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(prefix) = exe.parent().and_then(|bin| bin.parent()) {
            candidates.push(prefix.join("share/bot-glance/alma-plugin"));
        }
    }
    candidates.push(PathBuf::from("/usr/share/bot-glance/alma-plugin"));
    candidates.push(PathBuf::from("/usr/local/share/bot-glance/alma-plugin"));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("plugins/bot-glance-alma-plugin"));
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("manifest.json").is_file())
}

struct ActiveRuntime {
    shutdown: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    socket_path: PathBuf,
}

struct AlmaShared {
    options: AlmaOptions,
    http: reqwest::Client,
    dm_cache: Mutex<HashMap<String, String>>,
    /// thread id → (可读标题, 抓取时间)；`None` 也缓存，避免对非线程 id 反复查询。
    thread_titles: Mutex<HashMap<String, (Option<String>, Instant)>>,
    subscribers: Mutex<Vec<Sender<BotEvent>>>,
    runtime: Mutex<Option<ActiveRuntime>>,
    /// 每次启停都会递增；任务只在代际仍属于自己时才清理 socket 文件。
    runtime_generation: Arc<AtomicU64>,
}

impl AlmaShared {
    fn cached_dm(&self, bot: &str) -> Option<String> {
        let cache = self.dm_cache.lock().ok()?;
        cache.get(bot).cloned()
    }

    fn cache_dm(&self, bot: &str, thread_id: &str) {
        if bot.is_empty() || thread_id.is_empty() {
            return;
        }
        if let Ok(mut cache) = self.dm_cache.lock() {
            cache.insert(bot.to_owned(), thread_id.to_owned());
        }
    }

    fn cached_thread_title(&self, thread_id: &str) -> Option<Option<String>> {
        let cache = self.thread_titles.lock().ok()?;
        let (title, fetched_at) = cache.get(thread_id)?;
        (fetched_at.elapsed() < THREAD_TITLE_TTL).then(|| title.clone())
    }

    fn cache_thread_title(&self, thread_id: &str, title: Option<String>) {
        if thread_id.is_empty() {
            return;
        }
        if let Ok(mut cache) = self.thread_titles.lock() {
            cache.insert(thread_id.to_owned(), (title, Instant::now()));
        }
    }

    fn register_subscriber(&self, sender: Sender<BotEvent>) {
        let mut subscribers = match self.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        subscribers.push(sender);
    }

    fn emit(&self, event: BotEvent) {
        let mut subscribers = match self.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        for sender in subscribers.iter() {
            let _ = sender.try_send(event.clone());
        }
    }

    fn local_plugin_version(&self) -> Option<String> {
        let dir = self.options.plugin_dir.as_ref()?;
        let text = fs::read_to_string(dir.join("manifest.json")).ok()?;
        let manifest: Value = serde_json::from_str(&text).ok()?;
        manifest
            .get("version")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|version| !version.is_empty())
            .map(ToOwned::to_owned)
    }
}

impl Drop for AlmaShared {
    fn drop(&mut self) {
        self.runtime_generation.fetch_add(1, Ordering::SeqCst);
        let Ok(mut runtime) = self.runtime.lock() else {
            return;
        };
        if let Some(active) = runtime.take() {
            let _ = fs::remove_file(&active.socket_path);
            let _ = active.shutdown.send(true);
            for task in active.tasks {
                task.abort();
            }
        }
    }
}

/// Alma 后端适配器；同时实现探测、插件安装/Bot 客户端与事件流。
#[derive(Clone)]
pub struct AlmaBackend {
    shared: Arc<AlmaShared>,
}

impl AlmaBackend {
    pub const DISPLAY_NAME: &'static str = "Alma";

    /// 校验并归一化 adapter-owned 配置后，构造 Alma 连接选项。
    pub fn from_config(values: &toml::Table) -> Result<Self, BackendError> {
        Self::from_validated_options(AlmaOptions::from_config_url(&config_url(values)?))
    }

    /// 用显式选项构造（供测试与自定义环境使用）。
    pub fn with_options(mut options: AlmaOptions) -> Result<Self, BackendError> {
        options.url = normalize_config_url(&options.url)?;
        Self::from_validated_options(options)
    }

    fn from_validated_options(options: AlmaOptions) -> Result<Self, BackendError> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        Ok(Self {
            shared: Arc::new(AlmaShared {
                options,
                http,
                dm_cache: Mutex::new(HashMap::new()),
                thread_titles: Mutex::new(HashMap::new()),
                subscribers: Mutex::new(Vec::new()),
                runtime: Mutex::new(None),
                runtime_generation: Arc::new(AtomicU64::new(0)),
            }),
        })
    }

    /// 当前选用的服务基址：`ALMA_PORT` → pid 文件 → 配置 URL。
    pub fn base_url(&self) -> Url {
        self.candidate_base_urls()
            .into_iter()
            .next()
            .unwrap_or_else(|| Url::parse(DEFAULT_URL).expect("default Alma URL is valid"))
    }

    /// 干净停止实时事件流（WS `/ws/threads` 与 Unix Socket 监听）；关闭后端开关时调用。
    /// 重复调用无副作用；之后再次 `subscribe()` 会重新拉起监听。
    pub fn stop_runtime(&self) {
        let active = {
            let mut guard = match self.shared.runtime.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            // 先递增代际：上一代任务退出时失去 socket 清理权，不会误删新监听。
            self.shared
                .runtime_generation
                .fetch_add(1, Ordering::SeqCst);
            let active = guard.take();
            if let Some(active) = &active {
                // 持锁删除旧代际 socket，避免新 ensure_runtime 在删除前绑定同一路径。
                let _ = fs::remove_file(&active.socket_path);
            }
            active
        };
        if let Some(active) = active {
            let _ = active.shutdown.send(true);
            for task in active.tasks {
                task.abort();
            }
        }
    }
    /// 激活服务端线程（Alma 唯一可证实的“打开会话”动作，不保证拉起桌面窗口）。
    pub async fn activate_thread(&self, thread_id: &str) -> Result<(), BackendError> {
        let thread = thread_id.trim();
        if thread.is_empty() {
            return Err(BackendError::InvalidInput(
                "thread id is required".to_string(),
            ));
        }
        let path = format!("api/threads/{}/activate", encode_segment(thread));
        let (status, _) = self
            .request_json(reqwest::Method::POST, &path, None)
            .await?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(BackendError::Unavailable(format!(
                "POST /api/threads/{thread}/activate failed: HTTP {status}"
            )))
        }
    }

    /// 带显式条数上限的历史查询。
    pub async fn fetch_history_with_limit(
        &self,
        target_bot: &str,
        limit: u32,
    ) -> Result<HistoryPage, BackendError> {
        let limit = limit.clamp(1, 500);
        self.fetch_history(target_bot, Some(&limit.to_string()))
            .await
    }

    fn candidate_base_urls(&self) -> Vec<Url> {
        let mut urls = Vec::new();
        let mut push = |url: Url| {
            let text = url.to_string();
            if !urls.iter().any(|existing: &Url| existing.as_str() == text) {
                urls.push(url);
            }
        };
        if let Some(port) = self.shared.options.port {
            if let Ok(url) = Url::parse(&format!("http://127.0.0.1:{port}/")) {
                push(url);
            }
        }
        if let Some(port) = self.pid_port() {
            if let Ok(url) = Url::parse(&format!("http://127.0.0.1:{port}/")) {
                push(url);
            }
        }
        if let Ok(url) = Url::parse(&self.shared.options.url) {
            push(url);
        }
        urls
    }

    fn pid_port(&self) -> Option<u16> {
        let dir = self.shared.options.pid_dir.as_ref()?;
        let mut ports = Vec::new();
        for entry in fs::read_dir(dir).ok()?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(port) = name
                .strip_prefix("native-server-")
                .and_then(|rest| rest.strip_suffix(".pid"))
                .and_then(|digits| digits.parse::<u16>().ok())
            else {
                continue;
            };
            if port > 0 {
                ports.push(port);
            }
        }
        ports.sort_unstable();
        ports.first().copied()
    }

    fn installed_hint(&self) -> bool {
        if let Some(installed) = self.shared.options.installed {
            return installed;
        }
        if self.shared.options.port.is_some() {
            return true;
        }
        if self
            .shared
            .options
            .pid_dir
            .as_ref()
            .is_some_and(|dir| dir.exists())
        {
            return true;
        }
        if alma_on_path() {
            return true;
        }
        false
    }

    fn plugin_directory(&self) -> Option<PathBuf> {
        self.shared.options.plugin_dir.clone()
    }

    async fn request_json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), BackendError> {
        let url = self
            .base_url()
            .join(path)
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let mut request = self.shared.http.request(method, url);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let status = response.status().as_u16();
        let text = response
            .text()
            .await
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };
        Ok((status, value))
    }

    async fn resolve_dm_thread(&self, target: &str) -> Result<String, BackendError> {
        if let Some(thread) = self.shared.cached_dm(target) {
            return Ok(thread);
        }
        let bots = self.list_bots().await?;
        if let Some(thread) = self.shared.cached_dm(target) {
            return Ok(thread);
        }
        let bot_id = bots
            .iter()
            .find(|bot| bot.bot_id == target || bot.slug == target)
            .map(|bot| bot.bot_id.clone())
            .unwrap_or_else(|| target.to_owned());
        let path = format!("api/bots/{}/dm", encode_segment(&bot_id));
        let (status, json) = self
            .request_json(reqwest::Method::POST, &path, Some(&json!({})))
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::Unavailable(format!(
                "POST /api/bots/{bot_id}/dm failed: HTTP {status}"
            )));
        }
        let thread = string_field(&json, &["threadId", "thread_id", "id"])
            .or_else(|| {
                json.get("thread")
                    .and_then(|thread| string_field(thread, &["id", "threadId"]))
            })
            .ok_or_else(|| {
                BackendError::Unavailable("POST /api/bots/:id/dm returned no thread id".to_string())
            })?;
        self.shared.cache_dm(&bot_id, &thread);
        self.shared.cache_dm(target, &thread);
        Ok(thread)
    }

    fn ensure_runtime(&self) -> Result<(), BackendError> {
        let mut runtime = self
            .shared
            .runtime
            .lock()
            .map_err(|_| BackendError::Unavailable("Alma runtime lock poisoned".to_string()))?;
        if runtime.is_some() {
            return Ok(());
        }
        let base_url = self.base_url();
        let ws_url = ws_threads_url(&base_url)?;
        let generation = self
            .shared
            .runtime_generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        let (shutdown, shutdown_rx) = watch::channel(false);
        let socket_path = self.shared.options.socket_path.clone();
        let weak = Arc::downgrade(&self.shared);
        let runtime_generation = Arc::clone(&self.shared.runtime_generation);
        let tasks = vec![
            tokio::spawn(run_ws_loop(
                weak.clone(),
                base_url.clone(),
                ws_url,
                shutdown_rx.clone(),
            )),
            tokio::spawn(run_unix_socket(
                weak,
                base_url,
                socket_path.clone(),
                shutdown_rx,
                generation,
                runtime_generation,
            )),
        ];
        // 检查与登记在同一临界区内完成：并发 subscribe 只创建一个 runtime，
        // 且 stop_runtime 不会落在两次取锁之间留下关不掉的孤儿任务。
        *runtime = Some(ActiveRuntime {
            shutdown,
            tasks,
            socket_path,
        });
        Ok(())
    }
}

impl std::fmt::Debug for AlmaBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AlmaBackend")
            .field("url", &self.shared.options.url)
            .field("socket_path", &self.shared.options.socket_path)
            .finish()
    }
}

impl BackendAdapter for AlmaBackend {
    fn id(&self) -> BackendId {
        BackendId::Alma
    }

    fn display_name(&self) -> &str {
        Self::DISPLAY_NAME
    }

    fn config_schema(&self) -> BackendConfigSchema {
        backend_config_schema()
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            multi_bot: true,
            streaming: true,
            approvals: false,
            questions: false,
            workspace_mode: false,
            pet_control_tool: true,
        }
    }

    fn shutdown(&self) {
        self.stop_runtime();
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.clear();
    }

    fn detect(&self) -> BackendDetection {
        if !self.installed_hint() {
            return BackendDetection::NotInstalled;
        }
        for base in self.candidate_base_urls() {
            let Ok((health_status, health_body)) =
                http_get_sync(&base, "api/health", DETECT_TIMEOUT)
            else {
                continue;
            };
            if !(200..300).contains(&health_status) {
                continue;
            }
            if serde_json::from_slice::<Value>(&health_body).is_err() {
                continue;
            }
            let Ok((bots_status, bots_body)) = http_get_sync(&base, "api/bots", DETECT_TIMEOUT)
            else {
                continue;
            };
            if !(200..300).contains(&bots_status) {
                continue;
            }
            let Ok(json) = serde_json::from_slice::<Value>(&bots_body) else {
                continue;
            };
            let bots_count = extract_bots_array(&json)
                .into_iter()
                .filter(|bot| bot.get("enabled").and_then(Value::as_bool) != Some(false))
                .count();
            return BackendDetection::Ready { bots_count };
        }
        BackendDetection::Stopped
    }
}

impl PluginInstaller for AlmaBackend {
    fn plugin_state(&self) -> PluginState {
        let base = self.base_url();
        let Ok((status, body)) = http_get_sync(&base, "api/plugins/bot-glance", DETECT_TIMEOUT)
        else {
            return PluginState::NotInstalled;
        };
        if !(200..300).contains(&status) {
            return PluginState::NotInstalled;
        }
        let Ok(json) = serde_json::from_slice::<Value>(&body) else {
            return PluginState::NotInstalled;
        };
        classify_plugin_state(&json, self.shared.local_plugin_version().as_deref())
    }

    async fn enable_backend(&self) -> Result<(), BackendError> {
        let backend = self.clone();
        let detection = tokio::task::spawn_blocking(move || backend.detect())
            .await
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        match detection {
            BackendDetection::Ready { .. } => {}
            BackendDetection::NotInstalled => return Err(BackendError::NotInstalled),
            BackendDetection::Stopped | BackendDetection::NeedsAuth => {
                return Err(BackendError::NotReady);
            }
        }
        let state = {
            let backend = self.clone();
            tokio::task::spawn_blocking(move || backend.plugin_state())
                .await
                .map_err(|error| BackendError::Unavailable(error.to_string()))?
        };
        if matches!(state, PluginState::NotInstalled | PluginState::Outdated) {
            let dir = self.plugin_directory().ok_or_else(|| {
                BackendError::PluginInstallFailed(
                    "bundled Alma plugin directory is unavailable".to_string(),
                )
            })?;
            if !dir.join("manifest.json").is_file() {
                return Err(BackendError::PluginInstallFailed(format!(
                    "plugin manifest missing under {}",
                    dir.display()
                )));
            }
            if state == PluginState::Outdated {
                let (status, _) = self
                    .request_json(reqwest::Method::DELETE, "api/plugins/bot-glance", None)
                    .await?;
                if !(200..300).contains(&status) && status != 404 {
                    return Err(BackendError::PluginInstallFailed(format!(
                        "DELETE /api/plugins/bot-glance failed: HTTP {status}"
                    )));
                }
            }
            let body = json!({
                "sourcePath": dir.to_string_lossy(),
                "source": "global",
            });
            let (status, _) = self
                .request_json(reqwest::Method::POST, "api/plugins", Some(&body))
                .await?;
            if !(200..300).contains(&status) {
                return Err(BackendError::PluginInstallFailed(format!(
                    "POST /api/plugins failed: HTTP {status}"
                )));
            }
        }
        let (status, _) = self
            .request_json(reqwest::Method::POST, "api/plugins/bot-glance/enable", None)
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::PluginInstallFailed(format!(
                "POST /api/plugins/bot-glance/enable failed: HTTP {status}"
            )));
        }
        let (status, _) = self
            .request_json(reqwest::Method::POST, "api/plugins/refresh", None)
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::PluginInstallFailed(format!(
                "POST /api/plugins/refresh failed: HTTP {status}"
            )));
        }
        let (status, json) = self
            .request_json(reqwest::Method::GET, "api/plugins/bot-glance", None)
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::PluginInstallFailed(format!(
                "GET /api/plugins/bot-glance failed: HTTP {status}"
            )));
        }
        let enabled = json.get("enabled").and_then(Value::as_bool) == Some(true);
        let status_text = json.get("status").and_then(Value::as_str).unwrap_or("");
        if !(enabled && status_text.eq_ignore_ascii_case("enabled")) {
            return Err(BackendError::PluginInstallFailed(format!(
                "Alma plugin did not report enabled after refresh (status={status_text:?}, enabled={enabled})"
            )));
        }
        Ok(())
    }

    async fn disable_backend(&self) -> Result<(), BackendError> {
        let (status, _) = self
            .request_json(
                reqwest::Method::POST,
                "api/plugins/bot-glance/disable",
                None,
            )
            .await?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(BackendError::Unavailable(format!(
                "POST /api/plugins/bot-glance/disable failed: HTTP {status}"
            )))
        }
    }

    async fn uninstall_plugin(&self) -> Result<(), BackendError> {
        let (status, _) = self
            .request_json(reqwest::Method::DELETE, "api/plugins/bot-glance", None)
            .await?;
        if (200..300).contains(&status) || status == 404 {
            Ok(())
        } else {
            Err(BackendError::Unavailable(format!(
                "DELETE /api/plugins/bot-glance failed: HTTP {status}"
            )))
        }
    }
}

impl BotClient for AlmaBackend {
    async fn list_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
        let (status, json) = self
            .request_json(reqwest::Method::GET, "api/bots", None)
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::Unavailable(format!(
                "GET /api/bots failed: HTTP {status}"
            )));
        }
        let mut profiles = Vec::new();
        for bot in extract_bots_array(&json) {
            if bot.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let Some(id) = string_field(&bot, &["id"]).filter(|id| !id.trim().is_empty()) else {
                continue;
            };
            let slug = string_field(&bot, &["slug"])
                .filter(|slug| !slug.trim().is_empty())
                .unwrap_or_else(|| id.clone());
            let name = string_field(&bot, &["name"])
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| slug.clone());
            let avatar = string_field(&bot, &["avatar"]);
            let color = string_field(&bot, &["color"]);
            let dm_thread_id = string_field(&bot, &["dmThreadId", "dm_thread_id", "dmThread"]);
            let status = string_field(&bot, &["status"]);
            let state = status
                .as_deref()
                .map(run_state_from_status)
                .unwrap_or(BotRunState::Idle);
            if let Some(thread) = &dm_thread_id {
                self.shared.cache_dm(&id, thread);
                self.shared.cache_dm(&slug, thread);
            }
            profiles.push(BotProfile {
                backend: BackendId::Alma,
                bot_id: id,
                name,
                slug,
                avatar,
                color,
                state,
                dm_thread_id,
                status,
            });
        }
        Ok(profiles)
    }

    async fn send_message(
        &self,
        target_bot: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<(), BackendError> {
        let target = target_bot.trim();
        if target.is_empty() || (text.trim().is_empty() && attachments.is_empty()) {
            return Err(BackendError::InvalidInput(
                "target_bot and message payload are required".to_string(),
            ));
        }
        let thread_id = self.resolve_dm_thread(target).await?;
        let payload = compose_message_text(text, attachments);
        let path = format!("api/threads/{}/send", encode_segment(&thread_id));
        let (status, _) = self
            .request_json(
                reqwest::Method::POST,
                &path,
                Some(&json!({ "text": payload })),
            )
            .await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::Unavailable(format!(
                "POST /api/threads/{thread_id}/send failed: HTTP {status}"
            )));
        }
        Ok(())
    }

    async fn fetch_history(
        &self,
        target_bot: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPage, BackendError> {
        let target = target_bot.trim();
        if target.is_empty() {
            return Err(BackendError::InvalidInput(
                "target_bot is required".to_string(),
            ));
        }
        let thread_id = self.resolve_dm_thread(target).await?;
        let mut path = format!("api/threads/{}/messages", encode_segment(&thread_id));
        if let Some(cursor) = cursor.map(str::trim).filter(|value| !value.is_empty()) {
            path.push('?');
            if cursor.chars().all(|ch| ch.is_ascii_digit()) {
                path.push_str(&format!("limit={cursor}"));
            } else {
                path.push_str(&format!("cursor={}", encode_segment(cursor)));
            }
        }
        let (status, json) = self.request_json(reqwest::Method::GET, &path, None).await?;
        if !(200..300).contains(&status) {
            return Err(BackendError::Unavailable(format!(
                "GET /api/threads/{thread_id}/messages failed: HTTP {status}"
            )));
        }
        Ok(parse_history_page(&json))
    }

    async fn respond_action(
        &self,
        _action_id: &str,
        _answer: ActionResponse,
    ) -> Result<(), BackendError> {
        Err(BackendError::Unavailable(
            "Alma does not support approvals or questions".to_string(),
        ))
    }

    async fn cancel_run(&self, run_id: &str) -> Result<(), BackendError> {
        let thread = run_id.trim();
        if thread.is_empty() {
            return Err(BackendError::InvalidInput(
                "thread id is required".to_string(),
            ));
        }
        let ws_url = ws_threads_url(&self.base_url())?;
        let (mut socket, _) = tokio_tungstenite::connect_async(ws_url.as_str())
            .await
            .map_err(|error| {
                BackendError::Unavailable(format!("WS /ws/threads connect failed: {error}"))
            })?;
        let message = json!({
            "type": "stop_generation",
            "data": { "threadId": thread },
        });
        socket
            .send(Message::Text(message.to_string().into()))
            .await
            .map_err(|error| {
                BackendError::Unavailable(format!("WS stop_generation send failed: {error}"))
            })?;
        let _ = socket.close(None).await;
        Ok(())
    }

    async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
        let (sender, receiver) = async_channel::unbounded();
        self.shared.register_subscriber(sender);
        self.ensure_runtime()?;
        Ok(receiver)
    }
}

fn alma_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join("alma").is_file())
}

fn classify_plugin_state(value: &Value, local_version: Option<&str>) -> PluginState {
    let enabled = value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let status = value
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if status == "outdated" {
        return PluginState::Outdated;
    }
    if let (Some(local), Some(installed)) =
        (local_version, value.get("version").and_then(Value::as_str))
    {
        if local != installed {
            return PluginState::Outdated;
        }
    }
    if enabled && status == "enabled" {
        PluginState::Active
    } else {
        PluginState::InstalledDisabled
    }
}

fn extract_bots_array(json: &Value) -> Vec<Value> {
    if let Some(bots) = json.get("bots").and_then(Value::as_array) {
        return bots.clone();
    }
    if let Some(bots) = json.as_array() {
        return bots.clone();
    }
    Vec::new()
}

fn string_field(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        let Some(field) = value.get(*key) else {
            continue;
        };
        match field {
            Value::String(text) if !text.trim().is_empty() => return Some(text.trim().to_owned()),
            Value::Number(number) => return Some(number.to_string()),
            _ => {}
        }
    }
    None
}

fn run_state_from_status(status: &str) -> BotRunState {
    let status = status.to_ascii_lowercase();
    if status.contains("generating")
        || status.contains("working")
        || status.contains("busy")
        || status.contains("running")
    {
        BotRunState::Working
    } else if status.contains("error") || status.contains("failed") {
        BotRunState::Error
    } else if status.contains("needs_input")
        || status.contains("waiting")
        || status.contains("input")
    {
        BotRunState::NeedsInput
    } else if status.contains("done") || status.contains("completed") {
        BotRunState::Done
    } else {
        BotRunState::Idle
    }
}

fn compose_message_text(text: &str, attachments: &[Attachment]) -> String {
    if attachments.is_empty() {
        return text.to_owned();
    }
    let mut out = text.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str("Attachments:\n");
    for attachment in attachments {
        out.push_str(&format!("- {}: {}\n", attachment.name, attachment.path));
    }
    out
}

fn parse_history_page(json: &Value) -> HistoryPage {
    let messages = json
        .get("messages")
        .or_else(|| json.get("items"))
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| json.as_array().cloned())
        .unwrap_or_default();
    let mut parsed = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        let id = string_field(message, &["id", "messageId"])
            .unwrap_or_else(|| format!("message-{index}"));
        let role_text = string_field(message, &["role", "kind"])
            .unwrap_or_default()
            .to_ascii_lowercase();
        let role = if role_text.contains("user") {
            MessageRole::User
        } else if role_text.contains("assistant")
            || role_text.contains("bot")
            || role_text.contains("model")
        {
            MessageRole::Assistant
        } else {
            MessageRole::System
        };
        let text = extract_message_text(message);
        let timestamp_ms = message
            .get("timestamp_ms")
            .or_else(|| message.get("timestamp"))
            .or_else(|| message.get("createdAt"))
            .or_else(|| message.get("created_at"))
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.parse::<u64>().ok()))
            })
            .unwrap_or(0);
        parsed.push(HistoryMessage {
            id,
            role,
            text,
            timestamp_ms,
        });
    }
    let next_cursor = string_field(json, &["next_cursor", "nextCursor", "cursor"]);
    HistoryPage {
        messages: parsed,
        next_cursor,
    }
}

fn extract_message_text(message: &Value) -> String {
    if let Some(text) = message.get("text").and_then(Value::as_str) {
        return text.to_owned();
    }
    if let Some(text) = message.get("content").and_then(Value::as_str) {
        return text.to_owned();
    }
    let parts = message
        .get("parts")
        .or_else(|| message.get("content"))
        .and_then(Value::as_array);
    let Some(parts) = parts else {
        return String::new();
    };
    let mut chunks = Vec::new();
    for part in parts {
        match part {
            Value::String(text) => chunks.push(text.clone()),
            Value::Object(object) => {
                let text = object
                    .get("text")
                    .or_else(|| object.get("content"))
                    .and_then(Value::as_str);
                if let Some(text) = text {
                    if !text.is_empty() {
                        chunks.push(text.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    chunks.join("")
}

fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn ws_threads_url(base: &Url) -> Result<String, BackendError> {
    let host = base
        .host_str()
        .ok_or_else(|| BackendError::InvalidInput("Alma URL is missing a host".to_string()))?;
    let port = base.port_or_known_default().unwrap_or(23001);
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Ok(format!("ws://{host}:{port}/ws/threads"))
}

fn sanitize_summary(text: &str) -> String {
    let redacted = security::redact_text(text.trim());
    let mut out: String = redacted.chars().take(MAX_SUMMARY_CHARS).collect();
    if redacted.chars().count() > MAX_SUMMARY_CHARS {
        out.push('…');
    }
    out
}

fn status_event(
    bot_id: impl Into<String>,
    state: BotRunState,
    summary: impl Into<String>,
) -> BotEvent {
    status_event_with_task(bot_id, state, summary, None)
}

/// 与 [`status_event`] 相同，另带一条安全任务摘要（工具级人话文案）。
fn status_event_with_task(
    bot_id: impl Into<String>,
    state: BotRunState,
    summary: impl Into<String>,
    task: Option<String>,
) -> BotEvent {
    BotEvent::StatusChanged {
        backend: BackendId::Alma,
        bot_id: bot_id.into(),
        state,
        summary: sanitize_summary(&summary.into()),
        title: None,
        task,
    }
}

/// 从 `message_added` 的消息 parts 里取一条工具级安全摘要。
///
/// 只认 `tool-*` / `tool_*` part 的工具名与 `input`，交给 `core::tool_summary` 折叠成
/// 人话文案：路径只留文件名、命令只留简单词元、搜索词/参数/正文/凭据一律不出现在结果里。
/// 非工具消息（纯文字回复等）返回 `None`，UI 回落到本地台词池。
fn tool_task_from_message(data: &Value) -> Option<String> {
    let parts = data
        .pointer("/message/parts")
        .or_else(|| data.get("parts"))
        .and_then(Value::as_array)?;
    for part in parts {
        let kind = part.get("type").and_then(Value::as_str).unwrap_or("");
        let normalized = kind.to_ascii_lowercase();
        if !(normalized.starts_with("tool-") || normalized.starts_with("tool_")) {
            continue;
        }
        let name = kind
            .split_once(['-', '_'])
            .map(|(_, rest)| rest)
            .unwrap_or("");
        let input = part.get("input").or_else(|| part.get("arguments"));
        if let Some(task) = bot_glance_core::tool_summary::tool_summary(name, input) {
            return Some(task);
        }
    }
    None
}

/// 给 Alma 线程状态事件补上可读标题：Alma 的 WS / 插件事件只带 thread id，
/// UI 找不到对应 Bot 档案时会把它当标题显示。
async fn with_thread_title(shared: &AlmaShared, base_url: &Url, event: BotEvent) -> BotEvent {
    match event {
        BotEvent::StatusChanged {
            backend: BackendId::Alma,
            bot_id,
            state,
            summary,
            title: None,
            task,
        } => {
            let title = resolve_thread_title(shared, base_url, &bot_id).await;
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id,
                state,
                summary,
                title,
                task,
            }
        }
        other => other,
    }
}

async fn resolve_thread_title(
    shared: &AlmaShared,
    base_url: &Url,
    thread_id: &str,
) -> Option<String> {
    let thread_id = thread_id.trim();
    if thread_id.is_empty() {
        return None;
    }
    if let Some(cached) = shared.cached_thread_title(thread_id) {
        return cached;
    }
    let title = request_thread_title(shared, base_url, thread_id).await;
    shared.cache_thread_title(thread_id, title.clone());
    title
}

async fn request_thread_title(
    shared: &AlmaShared,
    base_url: &Url,
    thread_id: &str,
) -> Option<String> {
    let url = base_url
        .join(&format!("api/threads/{}", encode_segment(thread_id)))
        .ok()?;
    let response = shared
        .http
        .get(url)
        .timeout(THREAD_TITLE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: Value = response.json().await.ok()?;
    string_field(&json, &["title"])
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
}

/// 解析一条 WS `/ws/threads` 广播文本为统一 `BotEvent`。
pub(crate) fn parse_ws_event(text: &str) -> Vec<BotEvent> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let data = value
        .get("data")
        .filter(|data| data.is_object() || data.is_array())
        .unwrap_or(&value);
    let thread = string_field(data, &["threadId", "thread_id", "id"])
        .or_else(|| string_field(&value, &["threadId", "thread_id"]));
    match kind {
        "generating_snapshot" => {
            let mut events = Vec::new();
            let mut ids = Vec::new();
            collect_snapshot_ids(data, &mut ids);
            ids.sort();
            ids.dedup();
            for id in ids {
                events.push(status_event(id, BotRunState::Working, "generating"));
            }
            events
        }
        "thread_generating" => {
            let Some(thread) = thread else {
                return Vec::new();
            };
            let generating = data
                .get("isGenerating")
                .or_else(|| data.get("generating"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let summary = if generating { "generating" } else { "idle" };
            vec![status_event(
                thread,
                if generating {
                    BotRunState::Working
                } else {
                    BotRunState::Idle
                },
                summary,
            )]
        }
        "message_added" => {
            let Some(thread) = thread.or_else(|| {
                data.pointer("/message/threadId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }) else {
                return Vec::new();
            };
            let task = tool_task_from_message(data);
            vec![status_event_with_task(
                thread,
                BotRunState::Working,
                "message added",
                task,
            )]
        }
        "message_delta" => {
            let run_id = thread
                .or_else(|| string_field(data, &["messageId", "message_id"]))
                .unwrap_or_default();
            delta_events(&run_id, data)
        }
        "tool_output_streaming" => {
            let run_id = thread
                .or_else(|| string_field(data, &["messageId", "message_id"]))
                .unwrap_or_default();
            let chunk = data
                .get("stream")
                .or_else(|| data.get("chunk"))
                .or_else(|| data.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if chunk.is_empty() {
                return Vec::new();
            }
            vec![BotEvent::StreamDelta {
                backend: BackendId::Alma,
                run_id: run_id.clone(),
                conversation_id: Some(run_id),
                kind: StreamKind::ToolProgress,
                chunk: chunk.to_owned(),
            }]
        }
        "subagent_message_added" => {
            let run_id = subagent_thread(data).unwrap_or_else(|| "subagent".to_owned());
            let task = tool_task_from_message(data);
            vec![status_event_with_task(
                run_id,
                BotRunState::Working,
                "subagent message added",
                task,
            )]
        }
        "subagent_message_delta" => {
            let run_id = subagent_thread(data).unwrap_or_else(|| "subagent".to_owned());
            delta_events(&run_id, data)
        }
        "subagent_message_completed" => {
            let run_id = subagent_thread(data).unwrap_or_else(|| "subagent".to_owned());
            vec![status_event(
                run_id,
                BotRunState::Working,
                "subagent completed",
            )]
        }
        "generation_completed" => {
            let Some(thread) = thread else {
                return Vec::new();
            };
            vec![status_event(
                thread,
                BotRunState::Done,
                "generation completed",
            )]
        }
        "generation_stopped" => {
            let Some(thread) = thread else {
                return Vec::new();
            };
            vec![status_event(
                thread,
                BotRunState::Idle,
                "generation stopped",
            )]
        }
        "generation_error" => {
            let Some(thread) = thread else {
                return Vec::new();
            };
            let detail = data
                .get("error")
                .or_else(|| data.get("message"))
                .and_then(|error| {
                    error
                        .as_str()
                        .map(ToOwned::to_owned)
                        .or_else(|| string_field(error, &["message", "code"]))
                })
                .unwrap_or_default();
            let summary = if detail.is_empty() {
                "generation error".to_owned()
            } else {
                format!("generation error: {detail}")
            };
            vec![status_event(thread, BotRunState::Error, summary)]
        }
        _ => Vec::new(),
    }
}

fn subagent_thread(data: &Value) -> Option<String> {
    data.pointer("/context/threadId")
        .and_then(Value::as_str)
        .or_else(|| {
            data.pointer("/context/parentThreadId")
                .and_then(Value::as_str)
        })
        .or_else(|| data.get("threadId").and_then(Value::as_str))
        .map(ToOwned::to_owned)
}

fn collect_snapshot_ids(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.is_empty() => out.push(text.clone()),
        Value::Array(items) => {
            for item in items {
                collect_snapshot_ids(item, out);
            }
        }
        Value::Object(map) => {
            for key in ["threadIds", "threads", "generating", "items"] {
                if let Some(nested) = map.get(key) {
                    match nested {
                        Value::Object(inner) => {
                            for (id, state) in inner {
                                if state.as_bool() != Some(false) {
                                    out.push(id.clone());
                                }
                            }
                        }
                        other => collect_snapshot_ids(other, out),
                    }
                }
            }
            if let Some(id) = string_field(value, &["threadId", "thread_id", "id"]) {
                out.push(id);
            }
        }
        _ => {}
    }
}

fn delta_events(run_id: &str, data: &Value) -> Vec<BotEvent> {
    let deltas = data.get("deltas").and_then(Value::as_array);
    let mut events = Vec::new();
    if let Some(deltas) = deltas {
        for delta in deltas {
            match delta {
                Value::String(text) if !text.is_empty() => {
                    events.push(BotEvent::StreamDelta {
                        backend: BackendId::Alma,
                        run_id: run_id.to_owned(),
                        conversation_id: Some(run_id.to_owned()),
                        kind: StreamKind::Text,
                        chunk: text.clone(),
                    });
                }
                Value::Object(_) => {
                    let kind = delta_kind(delta);
                    let chunk = string_field(
                        delta,
                        &["text", "thinking", "delta", "partial_json", "content"],
                    );
                    if let Some(chunk) = chunk {
                        events.push(BotEvent::StreamDelta {
                            backend: BackendId::Alma,
                            run_id: run_id.to_owned(),
                            conversation_id: Some(run_id.to_owned()),
                            kind,
                            chunk,
                        });
                    }
                }
                _ => {}
            }
        }
        return events;
    }
    if let Some(chunk) = string_field(data, &["text", "delta", "thinking", "content"]) {
        events.push(BotEvent::StreamDelta {
            backend: BackendId::Alma,
            run_id: run_id.to_owned(),
            conversation_id: Some(run_id.to_owned()),
            kind: delta_kind(data),
            chunk,
        });
    }
    events
}

fn delta_kind(delta: &Value) -> StreamKind {
    let kind = delta
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if kind.contains("thinking")
        || kind.contains("reasoning")
        || delta.get("thinking").is_some()
        || delta.get("reasoning").is_some()
    {
        StreamKind::Thinking
    } else if kind.contains("tool")
        || kind.contains("input_json")
        || kind.contains("call")
        || delta.get("partial_json").is_some()
        || delta.get("toolCallId").is_some()
        || delta.get("toolName").is_some()
    {
        StreamKind::ToolProgress
    } else {
        StreamKind::Text
    }
}

/// 解析来自 `bot-glance-alma-plugin` 的一行 NDJSON 桥接消息。
pub(crate) fn parse_bridge_line(line: &str) -> Vec<BotEvent> {
    let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
        return Vec::new();
    };
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "pet_directive" => {
            let action = value.get("action").and_then(Value::as_str).unwrap_or("");
            let mut events = Vec::new();
            match action {
                "notify" => {
                    let message = value
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|text| !text.is_empty());
                    if let Some(message) = message {
                        events.push(BotEvent::PetDirective(PetAction::Say {
                            text: message.chars().take(240).collect(),
                        }));
                    }
                }
                "express" => {
                    let reaction = value
                        .get("reaction")
                        .and_then(Value::as_str)
                        .unwrap_or("happy");
                    let reaction = match reaction {
                        "happy" | "sleepy" | "curious" | "alert" | "celebrate" => reaction,
                        _ => "happy",
                    };
                    events.push(BotEvent::PetDirective(PetAction::Emote {
                        name: reaction.to_owned(),
                    }));
                    if let Some(text) = value
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|text| !text.is_empty())
                    {
                        events.push(BotEvent::PetDirective(PetAction::Say {
                            text: text.chars().take(240).collect(),
                        }));
                    }
                }
                _ => {}
            }
            events
        }
        "hook_event" => {
            let event = value.get("event").and_then(Value::as_str).unwrap_or("");
            let data = value.get("data").cloned().unwrap_or(Value::Null);
            let thread = string_field(&data, &["threadId", "thread_id", "botId", "bot_id"])
                .unwrap_or_else(|| "alma".to_owned());
            let mapped = match event {
                "chat.message.willSend" => Some((BotRunState::Working, "message will send")),
                "chat.message.didReceive" => Some((BotRunState::Done, "message received")),
                "tool.didExecute" => Some((BotRunState::Working, "tool executed")),
                "tool.onError" => Some((BotRunState::Error, "tool error")),
                "thread.activated" => Some((BotRunState::Idle, "thread activated")),
                "chat.subagent.didComplete" => Some((BotRunState::Working, "subagent completed")),
                "app.willQuit" => Some((BotRunState::Idle, "app will quit")),
                _ => None,
            };
            // 工具钩子只带工具名（不带参数）：同样走安全摘要，拿不到就是「这工具是干嘛的」。
            let task = match event {
                "tool.didExecute" | "tool.onError" => {
                    string_field(&data, &["toolName", "tool_name", "toolId", "tool"])
                        .and_then(|name| bot_glance_core::tool_summary::tool_summary(&name, None))
                }
                _ => None,
            };
            mapped
                .map(|(state, summary)| vec![status_event_with_task(thread, state, summary, task)])
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

async fn run_ws_loop(
    shared: Weak<AlmaShared>,
    base_url: Url,
    ws_url: String,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut backoff = Duration::from_millis(200);
    loop {
        if *shutdown.borrow() {
            break;
        }
        if let Ok((stream, _)) = tokio_tungstenite::connect_async(ws_url.as_str()).await {
            backoff = Duration::from_millis(200);
            let (mut write, mut read) = stream.split();
            loop {
                tokio::select! {
                    _ = shutdown.changed() => {
                        let _ = write.close().await;
                        return;
                    }
                    message = read.next() => {
                        match message {
                            Some(Ok(Message::Text(text))) => {
                                if let Some(shared) = shared.upgrade() {
                                    for event in parse_ws_event(text.as_str()) {
                                        let event = with_thread_title(&shared, &base_url, event).await;
                                        shared.emit(event);
                                    }
                                }
                            }
                            Some(Ok(Message::Binary(bytes))) => {
                                if let Some(shared) = shared.upgrade() {
                                    if let Ok(text) = String::from_utf8(bytes.to_vec()) {
                                        for event in parse_ws_event(&text) {
                                            let event = with_thread_title(&shared, &base_url, event).await;
                                            shared.emit(event);
                                        }
                                    }
                                }
                            }
                            Some(Ok(Message::Close(_))) | None => break,
                            Some(Err(_)) => break,
                            Some(Ok(_)) => {}
                        }
                    }
                }
            }
        }
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = tokio::time::sleep(backoff) => {}
        }
        backoff = (backoff * 2).min(Duration::from_secs(5));
    }
}

async fn run_unix_socket(
    shared: Weak<AlmaShared>,
    base_url: Url,
    socket_path: PathBuf,
    mut shutdown: watch::Receiver<bool>,
    generation: u64,
    runtime_generation: Arc<AtomicU64>,
) {
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if socket_path.exists() {
        if std::os::unix::net::UnixStream::connect(&socket_path).is_ok() {
            return;
        }
        let _ = fs::remove_file(&socket_path);
    }
    let Ok(listener) = tokio::net::UnixListener::bind(&socket_path) else {
        return;
    };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));
    }
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                tokio::spawn(handle_unix_client(shared.clone(), base_url.clone(), stream));
            }
        }
    }
    if runtime_generation.load(Ordering::SeqCst) == generation {
        let _ = fs::remove_file(&socket_path);
    }
}

async fn handle_unix_client(
    shared: Weak<AlmaShared>,
    base_url: Url,
    stream: tokio::net::UnixStream,
) {
    use tokio::io::AsyncBufReadExt;
    let mut lines = tokio::io::BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.len() > 64 * 1024 {
            continue;
        }
        if let Some(shared) = shared.upgrade() {
            for event in parse_bridge_line(&line) {
                let event = with_thread_title(&shared, &base_url, event).await;
                shared.emit(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bot_glance_backend_api::{BackendPort, BackendRegistration};
    use bot_glance_core::backend::http::{
        decode_chunked, http_get_sync_with_headers, parse_loopback_ip,
    };
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, TcpStream};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    // ===== 轻量 mock Alma HTTP 服务（独立线程，兼容同步与异步客户端） =====

    struct MockState {
        healthy: bool,
        bots: Vec<Value>,
        plugin: Option<Value>,
        requests: Vec<(String, String, Option<Value>)>,
        dm_requests: usize,
        send_bodies: Vec<Value>,
    }

    struct MockServer {
        base_url: String,
        state: Arc<Mutex<MockState>>,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockServer {
        fn start(state: MockState) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock server");
            listener
                .set_nonblocking(true)
                .expect("nonblocking mock listener");
            let address = listener.local_addr().expect("mock address");
            let state = Arc::new(Mutex::new(state));
            let stop = Arc::new(AtomicBool::new(false));
            let thread_state = state.clone();
            let thread_stop = stop.clone();
            let handle = std::thread::spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            if let Some((method, path, body)) = read_request(&mut stream) {
                                let response = {
                                    let mut guard = thread_state.lock().expect("mock state lock");
                                    guard.requests.push((
                                        method.clone(),
                                        path.clone(),
                                        body.clone(),
                                    ));
                                    respond(&mut guard, &method, &path, body.as_ref())
                                };
                                write_response(&mut stream, response.0, &response.1);
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                base_url: format!("http://{address}/"),
                state,
                stop,
                handle: Some(handle),
            }
        }

        fn requests(&self) -> Vec<(String, String, Option<Value>)> {
            self.state.lock().expect("mock state lock").requests.clone()
        }

        fn requests_matching(&self, method: &str, path: &str) -> usize {
            self.requests()
                .iter()
                .filter(|(m, p, _)| m == method && p == path)
                .count()
        }

        fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
            self.state.lock().expect("mock state lock")
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn read_request(stream: &mut TcpStream) -> Option<(String, String, Option<Value>)> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        let header_end = loop {
            let read = stream.read(&mut chunk).ok()?;
            if read == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break position;
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let mut parts = head.lines().next()?.split_whitespace();
        let method = parts.next()?.to_owned();
        let target = parts.next()?.to_owned();
        let mut content_length = 0usize;
        for line in head.lines().skip(1) {
            if let Some((name, value)) = line.split_once(':') {
                if name.trim().eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = buffer[header_end + 4..].to_vec();
        while body.len() < content_length {
            let read = stream.read(&mut chunk).ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read]);
        }
        let body = if content_length == 0 && body.is_empty() {
            None
        } else {
            serde_json::from_slice(&body).ok()
        };
        Some((method, target, body))
    }

    fn write_response(stream: &mut TcpStream, status: u16, body: &Value) {
        let text = body.to_string();
        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "Status",
        };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    fn respond(
        state: &mut MockState,
        method: &str,
        target: &str,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let path = target.split('?').next().unwrap_or(target);
        if method == "GET" && path == "/api/health" {
            if state.healthy {
                return (200, json!({"status": "ok", "version": "0.4.3050"}));
            }
            return (503, json!({"status": "unavailable"}));
        }
        if method == "GET" && path == "/api/bots" {
            if !state.healthy {
                return (503, json!({"error": "unavailable"}));
            }
            return (200, json!({ "bots": state.bots.clone(), "proposals": [] }));
        }
        if method == "GET" && path == "/api/plugins/bot-glance" {
            return match &state.plugin {
                Some(plugin) => (200, plugin.clone()),
                None => (404, json!({"error": "plugin not found"})),
            };
        }
        if method == "POST" && path == "/api/plugins" {
            let Some(body) = body else {
                return (400, json!({"error": "missing body"}));
            };
            let source_path = body.get("sourcePath").and_then(Value::as_str).unwrap_or("");
            if !Path::new(source_path).join("manifest.json").is_file() {
                return (400, json!({"error": "invalid plugin directory"}));
            }
            let manifest: Value = fs::read_to_string(Path::new(source_path).join("manifest.json"))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_else(|| json!({}));
            let version = manifest
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("0.0.0");
            state.plugin = Some(json!({
                "id": "bot-glance",
                "enabled": false,
                "status": "disabled",
                "version": version,
            }));
            return (200, json!({"ok": true}));
        }
        if method == "POST" && path == "/api/plugins/bot-glance/enable" {
            if let Some(plugin) = state.plugin.as_mut() {
                plugin["enabled"] = json!(true);
                plugin["status"] = json!("enabled");
                return (200, json!({"ok": true}));
            }
            return (404, json!({"error": "plugin not found"}));
        }
        if method == "POST" && path == "/api/plugins/bot-glance/disable" {
            if let Some(plugin) = state.plugin.as_mut() {
                plugin["enabled"] = json!(false);
                plugin["status"] = json!("disabled");
                return (200, json!({"ok": true}));
            }
            return (404, json!({"error": "plugin not found"}));
        }
        if method == "POST" && path == "/api/plugins/refresh" {
            return (200, json!({"ok": true}));
        }
        if method == "DELETE" && path == "/api/plugins/bot-glance" {
            if state.plugin.take().is_some() {
                return (200, json!({"ok": true}));
            }
            return (404, json!({"error": "plugin not found"}));
        }
        if method == "POST" && path.starts_with("/api/bots/") && path.ends_with("/dm") {
            state.dm_requests += 1;
            let bot_id = path
                .trim_start_matches("/api/bots/")
                .trim_end_matches("/dm");
            return (200, json!({"threadId": format!("dm-{bot_id}")}));
        }
        if method == "POST" && path.starts_with("/api/threads/") && path.ends_with("/send") {
            if let Some(body) = body {
                state.send_bodies.push(body.clone());
            }
            return (200, json!({"ok": true}));
        }
        if method == "GET" && path.starts_with("/api/threads/") && path.ends_with("/messages") {
            return (
                200,
                json!({
                    "messages": [
                        {"id": "m1", "role": "user", "text": "你好", "timestamp": 1000},
                        {"id": "m2", "role": "assistant", "parts": [{"type": "text", "text": "在呢"}], "timestamp": 2000}
                    ],
                    "nextCursor": "cursor-2"
                }),
            );
        }
        if method == "POST" && path.starts_with("/api/threads/") && path.ends_with("/activate") {
            return (200, json!({"ok": true}));
        }
        if method == "GET" && path.starts_with("/api/threads/") && !path.contains("?") {
            let thread_id = path.trim_start_matches("/api/threads/");
            if thread_id.starts_with("thread-") && !thread_id.contains('/') {
                return (
                    200,
                    json!({"id": thread_id, "title": format!("Thread {thread_id}")}),
                );
            }
        }
        (404, json!({"error": "not found"}))
    }

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bot-glance-alma-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_plugin_manifest(dir: &Path, version: &str) {
        fs::create_dir_all(dir).expect("create plugin dir");
        fs::write(
            dir.join("manifest.json"),
            format!(r#"{{"id": "bot-glance", "version": "{version}"}}"#),
        )
        .expect("write plugin manifest");
    }

    fn test_backend(
        server: &MockServer,
        plugin_dir: Option<PathBuf>,
        socket_path: PathBuf,
    ) -> AlmaBackend {
        AlmaBackend::with_options(AlmaOptions {
            url: server.base_url.clone(),
            port: None,
            pid_dir: None,
            plugin_dir,
            socket_path,
            installed: Some(true),
        })
        .expect("build Alma backend")
    }

    #[test]
    fn capabilities_match_alma_contract() {
        let backend = AlmaBackend::with_options(AlmaOptions {
            url: DEFAULT_URL.to_owned(),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: temp_dir("sock").join("test.sock"),
            installed: Some(false),
        })
        .expect("build backend");
        assert_eq!(backend.id(), BackendId::Alma);
        assert_eq!(backend.display_name(), "Alma");
        let capabilities = backend.capabilities();
        assert!(capabilities.multi_bot);
        assert!(capabilities.streaming);
        assert!(!capabilities.approvals);
        assert!(!capabilities.questions);
        assert!(!capabilities.workspace_mode);
        assert!(capabilities.pet_control_tool);
    }

    #[tokio::test]
    async fn alma_adapter_obeys_shared_backend_contract() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![json!({"id": "bot-1", "name": "Bot One"})],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let backend = AlmaBackend::with_options(AlmaOptions {
            url: server.base_url.clone(),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: temp_dir("conformance").join("bot-glance-alma.sock"),
            installed: Some(true),
        })
        .expect("build Alma backend");
        let registered: Arc<dyn BackendPort> =
            Arc::new(BackendRegistration::new(Arc::new(backend)));
        bot_glance_backend_testkit::assert_backend_conformance(registered, BackendId::Alma).await;
    }

    #[test]
    fn with_options_rejects_non_loopback_urls() {
        for url in [
            "https://127.0.0.1:23001/",
            "http://example.com:23001/",
            "http://127.0.0.1:23001/?x=1",
        ] {
            let error = AlmaBackend::with_options(AlmaOptions {
                url: url.to_owned(),
                port: None,
                pid_dir: None,
                plugin_dir: None,
                socket_path: temp_dir("sock").join("test.sock"),
                installed: Some(true),
            })
            .expect_err("reject non-loopback url");
            assert!(
                matches!(error, BackendError::InvalidInput(_)),
                "{url}: {error:?}"
            );
        }
    }

    #[test]
    fn detect_reports_ready_stopped_and_not_installed() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![
                json!({"id": "alma", "slug": "alma", "name": "Alma", "enabled": true}),
                json!({"id": "helper", "slug": "helper", "name": "Helper", "enabled": true}),
                json!({"id": "hidden", "slug": "hidden", "name": "Hidden", "enabled": false}),
            ],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let backend = test_backend(&server, None, temp_dir("sock").join("test.sock"));
        assert_eq!(backend.detect(), BackendDetection::Ready { bots_count: 2 });

        let mut unhealthy_state = MockState {
            healthy: false,
            bots: Vec::new(),
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        };
        let unhealthy = MockServer::start(MockState {
            healthy: unhealthy_state.healthy,
            bots: std::mem::take(&mut unhealthy_state.bots),
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let stopped = test_backend(&unhealthy, None, temp_dir("sock").join("test.sock"));
        assert_eq!(stopped.detect(), BackendDetection::Stopped);

        let missing = AlmaBackend::with_options(AlmaOptions {
            url: server.base_url.clone(),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: temp_dir("sock").join("test.sock"),
            installed: Some(false),
        })
        .expect("build missing backend");
        assert_eq!(missing.detect(), BackendDetection::NotInstalled);
    }

    #[test]
    fn plugin_state_classifies_all_four_states() {
        assert_eq!(
            classify_plugin_state(
                &json!({"enabled": true, "status": "enabled", "version": "0.1.0"}),
                Some("0.1.0")
            ),
            PluginState::Active
        );
        assert_eq!(
            classify_plugin_state(
                &json!({"enabled": false, "status": "disabled", "version": "0.1.0"}),
                Some("0.1.0")
            ),
            PluginState::InstalledDisabled
        );
        assert_eq!(
            classify_plugin_state(
                &json!({"enabled": true, "status": "enabled", "version": "0.0.9"}),
                Some("0.1.0")
            ),
            PluginState::Outdated
        );
        assert_eq!(
            classify_plugin_state(
                &json!({"enabled": false, "status": "outdated", "version": "0.1.0"}),
                None
            ),
            PluginState::Outdated
        );
    }

    #[tokio::test]
    async fn enable_disable_and_uninstall_are_idempotent_and_ordered() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![json!({"id": "alma", "slug": "alma", "name": "Alma"})],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let plugin_dir = temp_dir("plugin");
        write_plugin_manifest(&plugin_dir, "0.1.0");
        let backend = test_backend(
            &server,
            Some(plugin_dir.clone()),
            temp_dir("sock").join("test.sock"),
        );
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);

        backend
            .enable_backend()
            .await
            .expect("enable installs plugin");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        let requests = server.requests();
        let paths: Vec<(String, String)> = requests
            .iter()
            .map(|(method, path, _)| (method.clone(), path.clone()))
            .collect();
        for expected in [
            ("POST", "/api/plugins"),
            ("POST", "/api/plugins/bot-glance/enable"),
            ("POST", "/api/plugins/refresh"),
            ("GET", "/api/plugins/bot-glance"),
        ] {
            assert!(
                paths
                    .iter()
                    .any(|(method, path)| method == expected.0 && path == expected.1),
                "missing {expected:?} in {paths:?}"
            );
        }
        let install_call = requests
            .iter()
            .find(|(method, path, _)| method == "POST" && path == "/api/plugins")
            .expect("install call");
        let body = install_call.2.as_ref().expect("install body");
        assert_eq!(body.get("source").and_then(Value::as_str), Some("global"));
        assert_eq!(
            body.get("sourcePath").and_then(Value::as_str),
            Some(plugin_dir.to_string_lossy().as_ref())
        );

        backend
            .enable_backend()
            .await
            .expect("second enable is idempotent");
        assert_eq!(server.requests_matching("POST", "/api/plugins"), 1);

        backend.disable_backend().await.expect("disable plugin");
        assert_eq!(backend.plugin_state(), PluginState::InstalledDisabled);

        // 版本落后时进入 Outdated，enable 会先 DELETE 再重新安装。
        {
            let mut state = server.state();
            let plugin = state.plugin.as_mut().expect("plugin installed");
            plugin["version"] = json!("0.0.1");
        }
        assert_eq!(backend.plugin_state(), PluginState::Outdated);
        backend
            .enable_backend()
            .await
            .expect("outdated plugin is reinstalled");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        assert_eq!(
            server.requests_matching("DELETE", "/api/plugins/bot-glance"),
            1
        );
        assert_eq!(server.requests_matching("POST", "/api/plugins"), 2);

        backend.uninstall_plugin().await.expect("uninstall plugin");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);
        backend
            .uninstall_plugin()
            .await
            .expect("uninstall is idempotent");
    }

    #[tokio::test]
    async fn enable_without_bundled_plugin_fails_cleanly() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![json!({"id": "alma", "slug": "alma", "name": "Alma"})],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let backend = test_backend(&server, None, temp_dir("sock").join("test.sock"));
        let error = backend
            .enable_backend()
            .await
            .expect_err("missing plugin directory");
        assert!(
            matches!(error, BackendError::PluginInstallFailed(_)),
            "{error:?}"
        );

        let healthy_stopped = MockServer::start(MockState {
            healthy: false,
            bots: Vec::new(),
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let not_ready = test_backend(&healthy_stopped, None, temp_dir("sock").join("test.sock"));
        assert!(matches!(
            not_ready.enable_backend().await,
            Err(BackendError::NotReady)
        ));
    }

    #[tokio::test]
    async fn bot_client_lists_bots_sends_messages_and_fetches_history() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![
                json!({
                    "id": "alma", "slug": "alma", "name": "Alma", "avatar": "/a.png",
                    "color": "#123456", "dmThreadId": "thread-alma", "status": "idle", "enabled": true
                }),
                json!({"id": "beta", "slug": "beta", "name": "Beta", "enabled": true}),
                json!({"id": "off", "slug": "off", "name": "Off", "enabled": false}),
            ],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let backend = test_backend(&server, None, temp_dir("sock").join("test.sock"));
        let bots = backend.list_bots().await.expect("list bots");
        assert_eq!(bots.len(), 2);
        assert_eq!(bots[0].bot_id, "alma");
        assert_eq!(bots[0].slug, "alma");
        assert_eq!(bots[0].dm_thread_id.as_deref(), Some("thread-alma"));
        assert_eq!(bots[0].status.as_deref(), Some("idle"));
        assert_eq!(bots[0].avatar.as_deref(), Some("/a.png"));
        assert_eq!(bots[0].color.as_deref(), Some("#123456"));
        assert_eq!(bots[1].bot_id, "beta");
        assert!(bots[1].dm_thread_id.is_none());

        // 带附件发送给没有 dmThreadId 的 bot：先 POST /api/bots/beta/dm，再发消息。
        backend
            .send_message(
                "beta",
                "整理一下",
                &[Attachment {
                    name: "note.txt".to_string(),
                    path: "/tmp/note.txt".to_string(),
                }],
            )
            .await
            .expect("send message with attachment");
        assert_eq!(server.state().dm_requests, 1);
        let sends = server.state().send_bodies.clone();
        assert_eq!(sends.len(), 1);
        let sent_text = sends[0].get("text").and_then(Value::as_str).unwrap_or("");
        assert!(sent_text.contains("整理一下"));
        assert!(sent_text.contains("note.txt"));
        assert!(sent_text.contains("/tmp/note.txt"));

        // 第二次发送复用缓存 threadId，不再调 /dm。
        backend
            .send_message("beta", "继续", &[])
            .await
            .expect("second message");
        assert_eq!(server.state().dm_requests, 1);
        assert_eq!(server.state().send_bodies.len(), 2);
        assert!(server
            .requests()
            .iter()
            .any(|(method, path, _)| { method == "POST" && path == "/api/threads/dm-beta/send" }));

        let page = backend
            .fetch_history("beta", Some("10"))
            .await
            .expect("fetch history");
        assert_eq!(page.messages.len(), 2);
        assert_eq!(page.messages[0].role, MessageRole::User);
        assert_eq!(page.messages[0].text, "你好");
        assert_eq!(page.messages[1].role, MessageRole::Assistant);
        assert_eq!(page.messages[1].text, "在呢");
        assert_eq!(page.next_cursor.as_deref(), Some("cursor-2"));
        assert!(server.requests().iter().any(|(method, target, _)| {
            method == "GET" && target == "/api/threads/dm-beta/messages?limit=10"
        }));

        backend
            .activate_thread("thread-alma")
            .await
            .expect("activate thread");
        assert!(server.requests().iter().any(|(method, target, _)| {
            method == "POST" && target == "/api/threads/thread-alma/activate"
        }));

        assert!(matches!(
            backend
                .respond_action("action-1", ActionResponse::Approve)
                .await,
            Err(BackendError::Unavailable(_))
        ));
        assert!(matches!(
            backend.send_message("", "hi", &[]).await,
            Err(BackendError::InvalidInput(_))
        ));
    }

    #[test]
    fn ws_event_parser_maps_all_documented_events() {
        let snapshot =
            parse_ws_event(r#"{"type":"generating_snapshot","data":{"threadIds":["t1","t2"]}}"#);
        assert_eq!(
            snapshot,
            vec![
                status_event("t1", BotRunState::Working, "generating"),
                status_event("t2", BotRunState::Working, "generating"),
            ]
        );

        assert_eq!(
            parse_ws_event(
                r#"{"type":"thread_generating","data":{"id":"t1","isGenerating":true}}"#
            ),
            vec![status_event("t1", BotRunState::Working, "generating")]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"thread_generating","data":{"id":"t1","isGenerating":false}}"#
            ),
            vec![status_event("t1", BotRunState::Idle, "idle")]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"message_added","data":{"id":"m1","threadId":"t1","role":"assistant","parts":[{"text":"secret"}]}}"#
            ),
            vec![status_event("t1", BotRunState::Working, "message added")]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"message_delta","data":{"threadId":"t1","messageId":"m1","deltas":[{"type":"text_delta","text":"你好"},{"type":"thinking_delta","thinking":"思考"},{"type":"reasoning-delta","delta":"推理"},{"partial_json":"/home/user/a.rs"}]}}"#
            ),
            vec![
                BotEvent::StreamDelta {
                    backend: BackendId::Alma,
                    run_id: "t1".to_string(),
                    conversation_id: Some("t1".to_string()),
                    kind: StreamKind::Text,
                    chunk: "你好".to_string(),
                },
                BotEvent::StreamDelta {
                    backend: BackendId::Alma,
                    run_id: "t1".to_string(),
                    conversation_id: Some("t1".to_string()),
                    kind: StreamKind::Thinking,
                    chunk: "思考".to_string(),
                },
                BotEvent::StreamDelta {
                    backend: BackendId::Alma,
                    run_id: "t1".to_string(),
                    conversation_id: Some("t1".to_string()),
                    kind: StreamKind::Thinking,
                    chunk: "推理".to_string(),
                },
                BotEvent::StreamDelta {
                    backend: BackendId::Alma,
                    run_id: "t1".to_string(),
                    conversation_id: Some("t1".to_string()),
                    kind: StreamKind::ToolProgress,
                    chunk: "/home/user/a.rs".to_string(),
                },
            ]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"tool_output_streaming","data":{"threadId":"t1","messageId":"m1","stream":"stdout line\n"}}"#
            ),
            vec![BotEvent::StreamDelta {
                backend: BackendId::Alma,
                run_id: "t1".to_string(),
                conversation_id: Some("t1".to_string()),
                kind: StreamKind::ToolProgress,
                chunk: "stdout line\n".to_string(),
            }]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"subagent_message_delta","data":{"context":{"threadId":"t1"},"deltas":[{"type":"text_delta","text":"子代理"}]}}"#
            ),
            vec![BotEvent::StreamDelta {
                backend: BackendId::Alma,
                run_id: "t1".to_string(),
                conversation_id: Some("t1".to_string()),
                kind: StreamKind::Text,
                chunk: "子代理".to_string(),
            }]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"subagent_message_added","data":{"context":{"threadId":"t1"}}}"#
            ),
            vec![status_event(
                "t1",
                BotRunState::Working,
                "subagent message added"
            )]
        );
        assert_eq!(
            parse_ws_event(
                r#"{"type":"subagent_message_completed","data":{"context":{"threadId":"t1"}}}"#
            ),
            vec![status_event(
                "t1",
                BotRunState::Working,
                "subagent completed"
            )]
        );
        assert_eq!(
            parse_ws_event(r#"{"type":"generation_completed","data":{"threadId":"t1"}}"#),
            vec![status_event(
                "t1",
                BotRunState::Done,
                "generation completed"
            )]
        );
        assert_eq!(
            parse_ws_event(r#"{"type":"generation_stopped","data":{"threadId":"t1"}}"#),
            vec![status_event("t1", BotRunState::Idle, "generation stopped")]
        );
        let error = parse_ws_event(
            r#"{"type":"generation_error","data":{"threadId":"t1","error":"upstream failed"}}"#,
        );
        match &error[0] {
            BotEvent::StatusChanged { state, summary, .. } => {
                assert_eq!(*state, BotRunState::Error);
                assert!(summary.contains("upstream failed"), "{summary}");
                assert!(summary.contains("generation error"));
            }
            other => panic!("unexpected event {other:?}"),
        }
        assert!(parse_ws_event("not json").is_empty());
        assert!(parse_ws_event(r#"{"type":"unrelated","data":{}}"#).is_empty());
    }

    #[test]
    fn message_added_tool_parts_become_safe_task_summaries() {
        // tool-* part：只给安全摘要，原命令/路径/正文都不进文案。
        let events = parse_ws_event(
            r#"{"type":"message_added","data":{"threadId":"t1","role":"assistant","parts":[
                {"type":"text","text":"我来跑一下"},
                {"type":"tool-Bash","input":{"command":"git status --short && cat /etc/passwd"}},
                {"type":"tool-Read","input":{"file_path":"/home/me/Projects/app/src/main.rs"}}
            ]}}"#,
        );
        match &events[0] {
            BotEvent::StatusChanged { task, state, .. } => {
                assert_eq!(*state, BotRunState::Working);
                let task = task.as_deref().expect("task summary");
                assert_eq!(
                    task,
                    bot_glance_core::tool_summary::tool_summary(
                        "Bash",
                        Some(
                            &serde_json::json!({"command": "git status --short && cat /etc/passwd"})
                        )
                    )
                    .unwrap()
                );
                for needle in ["git status", "/etc/passwd", "cat", "main.rs", "我来跑一下"] {
                    assert!(!task.contains(needle), "task leaks {needle:?}: {task}");
                }
            }
            other => panic!("unexpected event {other:?}"),
        }

        // 单独的文件工具：只显示最后一段名字。
        let events = parse_ws_event(
            r#"{"type":"message_added","data":{"threadId":"t1","parts":[{"type":"tool-Edit","input":{"file_path":"/home/me/app/src/main.rs"}}]}}"#,
        );
        match &events[0] {
            BotEvent::StatusChanged { task, .. } => {
                let task = task.as_deref().unwrap();
                assert!(task.contains("main.rs"), "{task}");
                assert!(!task.contains("/home/me"), "{task}");
                assert!(!task.contains("src/"), "{task}");
            }
            other => panic!("unexpected event {other:?}"),
        }

        // 纯文字消息（没有任何 tool-* part）不产出任务，UI 回落到本地台词池。
        let events = parse_ws_event(
            r#"{"type":"message_added","data":{"threadId":"t1","role":"assistant","parts":[{"text":"secret body"}]}}"#,
        );
        match &events[0] {
            BotEvent::StatusChanged { task, summary, .. } => {
                assert_eq!(task, &None);
                assert_eq!(summary, "message added");
            }
            other => panic!("unexpected event {other:?}"),
        }

        // 凭据类的工具参数不会出现在摘要里。
        let events = parse_ws_event(
            r#"{"type":"message_added","data":{"threadId":"t1","parts":[{"type":"tool-WebFetch","input":{"url":"https://alice:pw@example.com/secret?token=abc"}}]}}"#,
        );
        match &events[0] {
            BotEvent::StatusChanged { task, .. } => {
                let task = task.as_deref().unwrap();
                assert!(task.contains("example.com"), "{task}");
                for needle in ["alice", "pw", "secret", "token", "abc"] {
                    assert!(!task.contains(needle), "leaks {needle:?}: {task}");
                }
            }
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn tool_hook_events_carry_safe_task_summaries() {
        for (event, expected_state) in [
            ("tool.didExecute", BotRunState::Working),
            ("tool.onError", BotRunState::Error),
        ] {
            let events = parse_bridge_line(&format!(
                r#"{{"type":"hook_event","event":"{event}","data":{{"threadId":"t9","toolName":"Bash","command":"rm -rf /"}}}}"#
            ));
            match &events[0] {
                BotEvent::StatusChanged { task, state, .. } => {
                    assert_eq!(*state, expected_state);
                    let task = task.as_deref().expect("tool hook summary");
                    assert_eq!(
                        task,
                        &bot_glance_core::tool_summary::tool_summary("Bash", None).unwrap()
                    );
                    assert!(!task.contains("rm -rf"));
                }
                other => panic!("unexpected event {other:?}"),
            }
        }
        // 非工具钩子不带任务摘要。
        let events = parse_bridge_line(
            r#"{"type":"hook_event","event":"chat.message.didReceive","data":{"threadId":"t9"}}"#,
        );
        match &events[0] {
            BotEvent::StatusChanged { task, .. } => assert_eq!(task, &None),
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn bridge_line_parser_maps_pet_directives_and_hook_events() {
        assert_eq!(
            parse_bridge_line(
                r#"{"type":"pet_directive","action":"notify","message":"任务完成","mood":"success"}"#
            ),
            vec![BotEvent::PetDirective(PetAction::Say {
                text: "任务完成".to_string(),
            })]
        );
        assert_eq!(
            parse_bridge_line(
                r#"{"type":"pet_directive","action":"express","reaction":"celebrate","text":"好耶"}"#
            ),
            vec![
                BotEvent::PetDirective(PetAction::Emote {
                    name: "celebrate".to_string(),
                }),
                BotEvent::PetDirective(PetAction::Say {
                    text: "好耶".to_string(),
                }),
            ]
        );
        assert_eq!(
            parse_bridge_line(
                r#"{"type":"pet_directive","action":"express","reaction":"unknown"}"#
            ),
            vec![BotEvent::PetDirective(PetAction::Emote {
                name: "happy".to_string(),
            })]
        );
        let hooks = [
            (
                "chat.message.willSend",
                BotRunState::Working,
                "message will send",
            ),
            (
                "chat.message.didReceive",
                BotRunState::Done,
                "message received",
            ),
            ("tool.didExecute", BotRunState::Working, "tool executed"),
            ("tool.onError", BotRunState::Error, "tool error"),
            ("thread.activated", BotRunState::Idle, "thread activated"),
            (
                "chat.subagent.didComplete",
                BotRunState::Working,
                "subagent completed",
            ),
            ("app.willQuit", BotRunState::Idle, "app will quit"),
        ];
        for (event, state, summary) in hooks {
            let line = json!({
                "type": "hook_event",
                "event": event,
                "data": {"threadId": "thread-9", "text": "should not leak"},
            });
            assert_eq!(
                parse_bridge_line(&line.to_string()),
                vec![status_event("thread-9", state, summary)]
            );
        }
        assert!(parse_bridge_line("not json").is_empty());
        assert!(parse_bridge_line(r#"{"type":"other"}"#).is_empty());
    }

    #[tokio::test]
    async fn cancel_run_sends_stop_generation_over_ws() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let address = listener.local_addr().expect("ws address");
        let received: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let server_received = received.clone();
        let server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            let (_, mut read) = ws.split();
            while let Some(Ok(message)) = read.next().await {
                if let Message::Text(text) = message {
                    server_received
                        .lock()
                        .expect("received lock")
                        .push(text.to_string());
                }
            }
        });

        let backend = AlmaBackend::with_options(AlmaOptions {
            url: format!("http://{address}/"),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: temp_dir("sock").join("test.sock"),
            installed: Some(true),
        })
        .expect("build backend");
        backend.cancel_run("thread-1").await.expect("cancel run");

        let mut message = None;
        for _ in 0..100 {
            if let Some(found) = received.lock().expect("received lock").first().cloned() {
                message = Some(found);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let message = message.expect("stop_generation message received");
        let parsed: Value = serde_json::from_str(&message).expect("valid json");
        assert_eq!(parsed["type"], "stop_generation");
        assert_eq!(parsed["data"]["threadId"], "thread-1");
        server.abort();
    }

    #[tokio::test]
    async fn subscribe_receives_ws_events_and_unix_socket_directives() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let address = listener.local_addr().expect("ws address");
        let ws_server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            let script = [
                json!({"type":"thread_generating","data":{"id":"t1","isGenerating":true}}),
                json!({"type":"message_delta","data":{"threadId":"t1","messageId":"m1","deltas":[{"type":"text_delta","text":"hello"}]}}),
                json!({"type":"generation_completed","data":{"threadId":"t1"}}),
            ];
            for frame in script {
                let _ = ws.send(Message::Text(frame.to_string().into())).await;
            }
            // 后续连接是事件补标题时的线程标题查询（HTTP GET /api/threads/:id）。
            let http = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mut request = [0u8; 1024];
                    let read = stream.read(&mut request).await.unwrap_or(0);
                    let text = String::from_utf8_lossy(&request[..read]).into_owned();
                    let thread_id = text
                        .split_whitespace()
                        .nth(1)
                        .and_then(|path| path.rsplit('/').next())
                        .unwrap_or("t1")
                        .to_owned();
                    let body = format!(r#"{{"id":"{thread_id}","title":"标题 {thread_id}"}}"#);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.flush().await;
                }
            });
            let mut read_half = ws;
            while read_half.next().await.is_some() {}
            http.abort();
        });

        let socket_dir = temp_dir("runtime");
        let socket_path = socket_dir.join("bot-glance-alma.sock");
        let backend = AlmaBackend::with_options(AlmaOptions {
            url: format!("http://{address}/"),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: socket_path.clone(),
            installed: Some(true),
        })
        .expect("build backend");
        let stream = backend.subscribe().await.expect("subscribe");

        let mut events = Vec::new();
        for _ in 0..3 {
            let event = tokio::time::timeout(Duration::from_secs(2), stream.recv())
                .await
                .expect("ws event timeout")
                .expect("ws event");
            events.push(event);
        }
        assert_eq!(
            events,
            vec![
                BotEvent::StatusChanged {
                    backend: BackendId::Alma,
                    bot_id: "t1".to_string(),
                    state: BotRunState::Working,
                    summary: "generating".to_string(),
                    title: Some("标题 t1".to_string()),
                    task: None,
                },
                BotEvent::StreamDelta {
                    backend: BackendId::Alma,
                    run_id: "t1".to_string(),
                    conversation_id: Some("t1".to_string()),
                    kind: StreamKind::Text,
                    chunk: "hello".to_string(),
                },
                BotEvent::StatusChanged {
                    backend: BackendId::Alma,
                    bot_id: "t1".to_string(),
                    state: BotRunState::Done,
                    summary: "generation completed".to_string(),
                    title: Some("标题 t1".to_string()),
                    task: None,
                },
            ]
        );

        // 等待 Unix socket 就绪后发送两条桥接指令与一行无效 JSON。
        let mut found_socket = false;
        for _ in 0..200 {
            if socket_path.exists() {
                found_socket = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(found_socket, "unix socket should be created");
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&socket_path)
                .expect("socket metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "bridge socket must be 0600");
        }
        let client_stream = tokio::net::UnixStream::connect(&socket_path)
            .await
            .expect("connect unix socket");
        let lines = [
            json!({"type":"pet_directive","action":"notify","message":"任务完成"}).to_string(),
            "not json at all".to_string(),
            json!({"type":"hook_event","event":"tool.onError","data":{"threadId":"t2"}})
                .to_string(),
        ];
        let mut writer = client_stream;
        for line in lines {
            writer
                .write_all(format!("{line}\n").as_bytes())
                .await
                .expect("write bridge line");
        }
        writer.flush().await.expect("flush bridge lines");
        // 留出一点时间让 listener 读取。
        let first = tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("bridge event timeout")
            .expect("bridge event");
        assert_eq!(
            first,
            BotEvent::PetDirective(PetAction::Say {
                text: "任务完成".to_string(),
            })
        );
        let second = tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("bridge hook timeout")
            .expect("bridge hook");
        assert_eq!(
            second,
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "t2".to_string(),
                state: BotRunState::Error,
                summary: "tool error".to_string(),
                title: Some("标题 t2".to_string()),
                task: None,
            }
        );

        drop(backend);
        let mut cleaned = false;
        for _ in 0..100 {
            if !socket_path.exists() {
                cleaned = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(cleaned, "bridge socket should be removed on exit");
        ws_server.abort();
    }

    #[tokio::test]
    async fn thread_status_events_carry_readable_titles_and_cache_them() {
        let server = MockServer::start(MockState {
            healthy: true,
            bots: vec![json!({"id": "alma", "name": "瑞树"})],
            plugin: None,
            requests: Vec::new(),
            dm_requests: 0,
            send_bodies: Vec::new(),
        });
        let backend = test_backend(&server, None, temp_dir("sock").join("t.sock"));
        let base_url = backend.base_url();

        let event = with_thread_title(
            &backend.shared,
            &base_url,
            status_event("thread-abc", BotRunState::Error, "generation error: boom"),
        )
        .await;
        assert_eq!(
            event,
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "thread-abc".to_string(),
                state: BotRunState::Error,
                summary: "generation error: boom".to_string(),
                title: Some("Thread thread-abc".to_string()),
                task: None,
            }
        );
        // 第二次命中缓存，不再重复请求标题。
        let again = with_thread_title(
            &backend.shared,
            &base_url,
            status_event("thread-abc", BotRunState::Done, "generation completed"),
        )
        .await;
        assert!(matches!(
            again,
            BotEvent::StatusChanged {
                title: Some(ref title),
                ..
            } if title == "Thread thread-abc"
        ));
        assert_eq!(
            server.requests_matching("GET", "/api/threads/thread-abc"),
            1
        );
        // 非线程 id（如 Bot 档案 id）查不到标题时也缓存失败结果，避免每个事件都重试。
        let missing = with_thread_title(
            &backend.shared,
            &base_url,
            status_event("alma", BotRunState::Working, "generating"),
        )
        .await;
        assert!(matches!(
            missing,
            BotEvent::StatusChanged { title: None, .. }
        ));
        let _ = with_thread_title(
            &backend.shared,
            &base_url,
            status_event("alma", BotRunState::Working, "generating"),
        )
        .await;
        assert_eq!(server.requests_matching("GET", "/api/threads/alma"), 1);
    }

    async fn wait_for_socket(path: &Path) {
        for _ in 0..200 {
            if path.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("unix socket was not created: {}", path.display());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_subscribe_and_stop_keep_new_socket_isolated() {
        use tokio::io::AsyncWriteExt;
        let socket_dir = temp_dir("runtime-restart");
        let socket_path = socket_dir.join("bot-glance-alma.sock");
        let backend = AlmaBackend::with_options(AlmaOptions {
            url: "http://127.0.0.1:9/".to_owned(),
            port: None,
            pid_dir: None,
            plugin_dir: None,
            socket_path: socket_path.clone(),
            installed: Some(true),
        })
        .expect("build backend");

        // 并发 subscribe 只应创建一个 ActiveRuntime 与一份 Unix Socket 监听。
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let first = {
            let backend = backend.clone();
            let barrier = Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                backend.subscribe().await
            })
        };
        let second = {
            let backend = backend.clone();
            let barrier = Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                backend.subscribe().await
            })
        };
        let _stream_a = first.await.expect("join first").expect("first subscribe");
        let _stream_b = second
            .await
            .expect("join second")
            .expect("second subscribe");
        wait_for_socket(&socket_path).await;
        assert!(
            backend
                .shared
                .runtime
                .lock()
                .expect("runtime lock")
                .is_some(),
            "subscribe should install exactly one runtime"
        );

        // 停止后 socket 必须清理，且再次订阅建立新代际监听。
        backend.stop_runtime();
        assert!(
            !socket_path.exists(),
            "stop_runtime must remove the bridge socket"
        );
        assert!(
            backend
                .shared
                .runtime
                .lock()
                .expect("runtime lock")
                .is_none(),
            "stop_runtime must take the active runtime"
        );

        let stream_c = backend.subscribe().await.expect("resubscribe after stop");
        wait_for_socket(&socket_path).await;
        // 留出时间让上一代任务完成退出：代际保护阻止它删除新 socket。
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            socket_path.exists(),
            "old task must not delete the new generation socket"
        );

        let mut client = tokio::net::UnixStream::connect(&socket_path)
            .await
            .expect("connect new socket");
        let line = json!({"type":"pet_directive","action":"notify","message":"新代际"}).to_string();
        client
            .write_all(format!("{line}\n").as_bytes())
            .await
            .expect("write bridge line");
        client.flush().await.expect("flush bridge line");
        let event = tokio::time::timeout(Duration::from_secs(2), stream_c.recv())
            .await
            .expect("new socket event timeout")
            .expect("new socket event");
        assert_eq!(
            event,
            BotEvent::PetDirective(PetAction::Say {
                text: "新代际".to_string(),
            })
        );

        backend.stop_runtime();
        assert!(
            !socket_path.exists(),
            "final stop must remove the bridge socket"
        );
        let _ = fs::remove_dir_all(&socket_dir);
    }

    #[test]
    fn loopback_host_guard_accepts_loopback_and_rejects_non_loopback_ips() {
        let loopback_v4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(parse_loopback_ip("localhost"), Ok(loopback_v4));
        assert_eq!(parse_loopback_ip("LOCALHOST"), Ok(loopback_v4));
        assert_eq!(parse_loopback_ip("127.0.0.1"), Ok(loopback_v4));
        assert_eq!(
            parse_loopback_ip("[::1]"),
            Ok(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST))
        );
        for host in [
            "10.0.0.1",
            "192.168.1.1",
            "8.8.8.8",
            "example.com",
            "[fe80::1]",
        ] {
            assert!(parse_loopback_ip(host).is_err(), "{host} must be rejected");
        }
        let base = Url::parse("http://10.0.0.1:23001/").expect("parse non-loopback url");
        let error = http_get_sync_with_headers(&base, "api/health", &[], Duration::from_millis(50))
            .expect_err("non-loopback host must be rejected before connecting");
        assert!(error.contains("loopback"), "{error}");
    }

    #[test]
    fn decode_chunked_rejects_overflowing_chunk_size_without_panicking() {
        let error = decode_chunked(b"ffffffffffffffff\r\n").expect_err("huge chunk size");
        assert!(
            error.contains("overflow") || error.contains("invalid chunk size"),
            "{error}"
        );
        assert_eq!(
            decode_chunked(b"2\r\nhi\r\n0\r\n").expect("decode valid chunks"),
            b"hi"
        );
    }

    #[test]
    fn config_backends_drive_alma_options() {
        let mut config = toml::Table::new();
        config.insert("url".into(), toml::Value::String(DEFAULT_URL.into()));
        let backend = AlmaBackend::from_config(&config).expect("backend from config");
        assert_eq!(backend.base_url().as_str(), "http://127.0.0.1:23001/");
    }
}

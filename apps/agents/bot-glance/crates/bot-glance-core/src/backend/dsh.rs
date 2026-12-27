//! DSH / DS-Bot 后端适配器：把既有 `dsh_client`、`ds_bot`、`onboarding` 封装为统一契约。
//!
//! - 探测：`dsh.home` / `dsh web` TCP 可达性 / `launch-url` 凭据 / DS-Bot 本地端点；
//! - 插件：复用 `onboarding` 的 `dsh plugin --profile web add/remove` 安装与移除
//!   `bot-glance-dsh-plugin` 与 `bot-glance-dsbot-plugin`；
//! - BotClient：列出 DS-Bot 列表并附加默认 DSH Workspace 会话入口；消息按目标路由到
//!   DS-Bot 本地 API 或 DSH 会话桥。

use super::alma::http_get_sync_with_headers;
use super::{
    ActionResponse, Attachment, BackendAdapter, BackendCapabilities, BackendDetection,
    BackendError, BackendId, BotClient, BotEvent, BotEventStream, BotProfile, BotRunState,
    HistoryMessage, HistoryPage, MessageRole, PluginInstaller, PluginState, StreamKind,
};
use crate::config::Config;
use crate::ds_bot::{self, DsBotEndpoint};
use crate::i18n::Locale;
use crate::{auth, dsh_client, onboarding};
use async_channel::Sender;
use serde_json::Value;
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

/// 默认 DSH Workspace 会话入口的 bot id。
pub const WORKSPACE_BOT_ID: &str = "workspace";
/// 默认 DSH Workspace 会话入口的别名。
const WORKSPACE_ALIAS: &str = "dsh";
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const DETECT_TIMEOUT: Duration = Duration::from_secs(2);

/// DSH 适配器的连接与测试选项。
#[derive(Clone, Debug)]
pub struct DshOptions {
    /// DSH 主目录（`[dsh].home`）。
    pub home: PathBuf,
    /// DSH Web 服务基址（已规范化为带尾斜杠）。
    pub url: String,
    /// 登录凭据文件 `launch-url`。
    pub launch_url_path: PathBuf,
    /// 会话凭据文件 `session`。
    pub session_path: PathBuf,
    /// 已解析的 DS-Bot 端点（未配置或未发现时为 `None`）。
    pub ds_bot: Option<DsBotEndpoint>,
    /// 覆盖 `dsh` 可执行文件查找；`None` 时走 `onboarding::find_dsh`。
    pub dsh_binary: Option<PathBuf>,
    /// 覆盖随包 DSH 设置插件目录；`None` 时走 `onboarding::locate_glance_bundle`。
    pub glance_bundle: Option<PathBuf>,
    /// 覆盖安装探针；`None` 时按本机痕迹判断。
    pub installed: Option<bool>,
}

impl DshOptions {
    /// 从应用配置构造选项（读取进程环境、凭据路径与随包插件）。
    pub fn from_config(config: &Config) -> Self {
        let home = config.dsh.home.clone();
        let launch_url_path = auth::launch_url_path().unwrap_or_else(|_| home.join("launch-url"));
        let session_path = auth::session_path().unwrap_or_else(|_| home.join("session"));
        let ds_bot = ds_bot::resolve(
            &config.pet.ds_bot_endpoint,
            &config.pet.ds_bot_token,
            &home,
            std::env::var(ds_bot::TOKEN_ENV).ok(),
        );
        Self {
            home,
            url: config.dsh.url.to_string(),
            launch_url_path,
            session_path,
            ds_bot,
            dsh_binary: onboarding::find_dsh(),
            glance_bundle: onboarding::locate_glance_bundle(),
            installed: None,
        }
    }
}

struct DshShared {
    options: DshOptions,
    http: reqwest::Client,
    workspace_session: Mutex<Option<String>>,
    subscribers: Mutex<Vec<Sender<BotEvent>>>,
}

/// DSH / DS-Bot 后端适配器。
#[derive(Clone)]
pub struct DshBackend {
    shared: Arc<DshShared>,
}

impl std::fmt::Debug for DshBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DshBackend")
            .field("url", &self.shared.options.url)
            .field("home", &self.shared.options.home)
            .finish()
    }
}

impl DshBackend {
    /// 从应用配置构造适配器。
    pub fn from_config(config: &Config) -> Result<Self, BackendError> {
        Self::with_options(DshOptions::from_config(config))
    }

    /// 用显式选项构造（测试与自定义环境）。
    pub fn with_options(options: DshOptions) -> Result<Self, BackendError> {
        Url::parse(&options.url)
            .map_err(|error| BackendError::InvalidInput(format!("invalid DSH URL: {error}")))?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        Ok(Self {
            shared: Arc::new(DshShared {
                options,
                http,
                workspace_session: Mutex::new(None),
                subscribers: Mutex::new(Vec::new()),
            }),
        })
    }

    /// 把连接桥事件广播给当前订阅者；供 `main.rs` 的单一 DSH bridge 调用，不新建第二条连接。
    pub fn publish_bridge_event(&self, event: &dsh_client::BridgeEvent) {
        for bot_event in bridge_event_to_bot_events(event) {
            self.emit(bot_event);
        }
    }

    /// 向所有订阅者非阻塞发送一条统一事件，并顺手清理已关闭的接收端。
    fn emit(&self, event: BotEvent) {
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        for sender in subscribers.iter() {
            let _ = sender.try_send(event.clone());
        }
    }

    fn environment(&self) -> onboarding::Environment {
        onboarding::Environment::probe_with(
            &self.shared.options.home,
            self.shared.options.dsh_binary.clone(),
            self.shared.options.glance_bundle.clone(),
        )
    }

    async fn send_workspace(
        &self,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<(), BackendError> {
        let base = Url::parse(&self.shared.options.url)
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let paths: Vec<PathBuf> = attachments
            .iter()
            .map(|attachment| PathBuf::from(&attachment.path))
            .collect();
        let client = dsh_client::connect_from(
            &dsh_client::CredentialPaths {
                launch_url: self.shared.options.launch_url_path.clone(),
                session: self.shared.options.session_path.clone(),
            },
            base,
        )
        .await
        .map_err(|error| BackendError::Unavailable(format!("DSH connect failed: {error}")))?;
        let existing = self
            .shared
            .workspace_session
            .lock()
            .ok()
            .and_then(|session| session.clone());
        if let Some(session_id) = existing {
            client
                .send_to_session(&session_id, text, &paths)
                .await
                .map_err(|error| {
                    BackendError::Unavailable(format!("DSH session/prompt failed: {error}"))
                })?;
            return Ok(());
        }
        let session_id = client.start_session(text, &paths).await.map_err(|error| {
            BackendError::Unavailable(format!("DSH session/create failed: {error}"))
        })?;
        if let Ok(mut guard) = self.shared.workspace_session.lock() {
            *guard = Some(session_id);
        }
        Ok(())
    }
}

impl BackendAdapter for DshBackend {
    fn id(&self) -> BackendId {
        BackendId::Dsh
    }

    fn display_name(&self) -> &str {
        "DSH"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            // DS-Bot 提供多 Bot；没有 DS-Bot 时仍保留默认 DSH Workspace 入口。
            multi_bot: self.shared.options.ds_bot.is_some(),
            streaming: true,
            approvals: true,
            questions: true,
            workspace_mode: true,
            webview_host: true,
            pet_control_tool: false,
        }
    }

    fn detect(&self) -> BackendDetection {
        if let Some(installed) = self.shared.options.installed {
            if !installed {
                return BackendDetection::NotInstalled;
            }
        } else {
            let environment = self.environment();
            let any_trace = environment.dsh_home.is_dir()
                || environment.dsh_binary.is_some()
                || self.shared.options.ds_bot.is_some()
                || self.shared.options.launch_url_path.is_file()
                || self.shared.options.session_path.is_file();
            if !any_trace {
                return BackendDetection::NotInstalled;
            }
        }
        let Ok(base) = Url::parse(&self.shared.options.url) else {
            return BackendDetection::Stopped;
        };
        if !tcp_reachable(&base, PROBE_TIMEOUT) {
            return BackendDetection::Stopped;
        }
        let has_launch_url =
            auth::load_launch_url_from_path(&self.shared.options.launch_url_path).is_ok();
        if !has_launch_url {
            return BackendDetection::NeedsAuth;
        }
        let bots_count = match &self.shared.options.ds_bot {
            Some(endpoint) => 1 + sync_ds_bot_count(endpoint),
            None => 1,
        };
        BackendDetection::Ready { bots_count }
    }
}

impl PluginInstaller for DshBackend {
    fn plugin_state(&self) -> PluginState {
        let environment = self.environment();
        if !environment.status(onboarding::PluginId::Glance).installed {
            return PluginState::NotInstalled;
        }
        let installed_glance = environment
            .profile_dir
            .join("node_modules")
            .join(onboarding::PluginId::Glance.package());
        if let Some(bundle) = environment.glance_bundle.as_ref() {
            if package_json(bundle) != package_json(&installed_glance) {
                return PluginState::Outdated;
            }
        }
        let adapter = onboarding::PluginId::GlanceAdapter;
        if environment.status(adapter).installed {
            let installed_adapter = environment
                .profile_dir
                .join("node_modules")
                .join(adapter.package());
            if let Ok(argument) = environment.install_argument(adapter) {
                let bundle = PathBuf::from(argument.trim_start_matches("file:"));
                if package_json(&bundle) != package_json(&installed_adapter) {
                    return PluginState::Outdated;
                }
            }
        }
        PluginState::Active
    }

    async fn enable_backend(&self) -> Result<(), BackendError> {
        let environment = self.environment();
        let Some(dsh) = environment.dsh_binary.clone() else {
            return Err(BackendError::PluginInstallFailed(
                "dsh executable was not found".to_string(),
            ));
        };
        if !environment.broken_bundles.is_empty() {
            return Err(BackendError::PluginInstallFailed(format!(
                "broken DSH bundles must be repaired first: {}",
                environment.broken_bundles.join(", ")
            )));
        }
        let state = self.plugin_state();
        if state == PluginState::Active {
            return Ok(());
        }
        let glance_argument = environment
            .install_argument(onboarding::PluginId::Glance)
            .map_err(|message| BackendError::PluginInstallFailed(message.render(Locale::En)))?;
        run_install(dsh.clone(), environment.dsh_home.clone(), glance_argument).await?;
        if let Ok(adapter_argument) =
            environment.install_argument(onboarding::PluginId::GlanceAdapter)
        {
            if state == PluginState::Outdated
                || !environment
                    .status(onboarding::PluginId::GlanceAdapter)
                    .installed
            {
                run_install(dsh, environment.dsh_home.clone(), adapter_argument).await?;
            }
        }
        Ok(())
    }

    async fn disable_backend(&self) -> Result<(), BackendError> {
        let environment = self.environment();
        if !environment.status(onboarding::PluginId::Glance).installed {
            return Ok(());
        }
        let Some(dsh) = environment.dsh_binary.clone() else {
            return Err(BackendError::Unavailable(
                "dsh executable was not found".to_string(),
            ));
        };
        let package = onboarding::PluginId::Glance.package().to_owned();
        let outcome = tokio::task::spawn_blocking(move || {
            onboarding::remove_plugin(&dsh, &environment.dsh_home, &package)
        })
        .await
        .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        if outcome.ok {
            Ok(())
        } else {
            Err(BackendError::Unavailable(install_detail(&outcome)))
        }
    }

    async fn uninstall_plugin(&self) -> Result<(), BackendError> {
        let environment = self.environment();
        let Some(dsh) = environment.dsh_binary.clone() else {
            if !environment.status(onboarding::PluginId::Glance).installed {
                return Ok(());
            }
            return Err(BackendError::Unavailable(
                "dsh executable was not found".to_string(),
            ));
        };
        for id in [
            onboarding::PluginId::Glance,
            onboarding::PluginId::GlanceAdapter,
        ] {
            if !environment.status(id).installed {
                continue;
            }
            let package = id.package().to_owned();
            let dsh = dsh.clone();
            let home = environment.dsh_home.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                onboarding::remove_plugin(&dsh, &home, &package)
            })
            .await
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
            if !outcome.ok {
                return Err(BackendError::Unavailable(install_detail(&outcome)));
            }
        }
        Ok(())
    }
}

impl BotClient for DshBackend {
    async fn list_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
        let mut profiles = vec![workspace_profile()];
        let Some(endpoint) = self.shared.options.ds_bot.as_ref() else {
            return Ok(profiles);
        };
        let bots = ds_bot::fetch_bots(&self.shared.http, endpoint)
            .await
            .map_err(|error| {
                BackendError::Unavailable(format!("DS-Bot list bots failed: {error:?}"))
            })?;
        for bot in bots {
            let name = if bot.name.trim().is_empty() {
                bot.id.clone()
            } else {
                bot.name.clone()
            };
            let state = if bot.busy {
                BotRunState::Working
            } else {
                BotRunState::Idle
            };
            let status = if bot.busy { "busy" } else { "idle" };
            profiles.push(BotProfile {
                backend: BackendId::Dsh,
                bot_id: bot.id.clone(),
                name,
                slug: bot.id,
                avatar: None,
                color: None,
                state,
                dm_thread_id: bot.session_id,
                status: Some(status.to_string()),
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
        let workspace = target == WORKSPACE_BOT_ID || target == WORKSPACE_ALIAS;
        let bot_id = if workspace { WORKSPACE_BOT_ID } else { target };
        self.emit(status_event(bot_id, BotRunState::Working, "sending"));
        let result = if workspace {
            self.send_workspace(text, attachments).await
        } else {
            match self.shared.options.ds_bot.as_ref() {
                Some(endpoint) => {
                    let payload = compose_message_text(text, attachments);
                    match ds_bot::send_message(&self.shared.http, endpoint, target, &payload).await
                    {
                        Ok(response) => {
                            if let Some(delta) = ds_bot_response_delta(bot_id, &response) {
                                self.emit(delta);
                            }
                            Ok(())
                        }
                        Err(error) => Err(BackendError::Unavailable(format!(
                            "DS-Bot send failed: {error}"
                        ))),
                    }
                }
                None => Err(BackendError::Unavailable(
                    "DS-Bot endpoint is not configured".to_string(),
                )),
            }
        };
        match &result {
            Ok(()) => self.emit(status_event(bot_id, BotRunState::Done, "done")),
            Err(error) => self.emit(status_event(bot_id, BotRunState::Error, error.to_string())),
        }
        result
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
        if target == WORKSPACE_BOT_ID || target == WORKSPACE_ALIAS {
            return Err(BackendError::Unavailable(
                "DSH workspace history requires an active session bridge".to_string(),
            ));
        }
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        let (history_cursor, limit) = match cursor.map(str::trim).filter(|value| !value.is_empty())
        {
            Some(value) if value.chars().all(|ch| ch.is_ascii_digit()) => {
                let limit = value.parse::<u32>().ok().map(|limit| limit.clamp(1, 200));
                (None, limit)
            }
            Some(value) => {
                let parsed: ds_bot::HistoryCursor = serde_json::from_str(value).map_err(|_| {
                    BackendError::InvalidInput("invalid DS-Bot history cursor".to_string())
                })?;
                (Some(parsed), None)
            }
            None => (None, None),
        };
        let response = ds_bot::fetch_history(
            &self.shared.http,
            endpoint,
            target,
            history_cursor.as_ref(),
            limit,
        )
        .await
        .map_err(|error| BackendError::Unavailable(format!("DS-Bot history failed: {error:?}")))?;
        let messages = response
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let id = item
                    .seq
                    .map(|seq| format!("seq-{seq}"))
                    .unwrap_or_else(|| format!("item-{index}"));
                let kind = item.kind.to_ascii_lowercase();
                let role = if kind.contains("user") {
                    MessageRole::User
                } else if kind.contains("assistant")
                    || kind.contains("bot")
                    || kind.contains("agent")
                {
                    MessageRole::Assistant
                } else {
                    MessageRole::System
                };
                let timestamp_ms = item
                    .time
                    .as_ref()
                    .and_then(|time| {
                        time.as_u64()
                            .or_else(|| time.as_str().and_then(|text| text.parse::<u64>().ok()))
                    })
                    .unwrap_or(0);
                HistoryMessage {
                    id,
                    role,
                    text: item.text,
                    timestamp_ms,
                }
            })
            .collect();
        let next_cursor = response
            .cursor
            .and_then(|cursor| serde_json::to_string(&cursor).ok());
        Ok(HistoryPage {
            messages,
            next_cursor,
        })
    }

    async fn respond_action(
        &self,
        action_id: &str,
        answer: ActionResponse,
    ) -> Result<(), BackendError> {
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        let Some((run_id, action)) = action_id.split_once(':') else {
            return Err(BackendError::InvalidInput(
                "DSH action id must use the run_id:action_id form".to_string(),
            ));
        };
        if run_id.trim().is_empty() || action.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "DSH action id must use the run_id:action_id form".to_string(),
            ));
        }
        let respond = match answer {
            ActionResponse::Approve => {
                ds_bot::RespondAnswer::Approval(ds_bot::ApprovalChoice::Allow)
            }
            ActionResponse::Reject { .. } => {
                ds_bot::RespondAnswer::Approval(ds_bot::ApprovalChoice::Reject)
            }
            ActionResponse::Text(text) => ds_bot::RespondAnswer::Text(text),
            ActionResponse::Choice { index } => {
                ds_bot::RespondAnswer::Selected(vec![index.to_string()])
            }
        };
        ds_bot::respond_run(&self.shared.http, endpoint, run_id, action, respond)
            .await
            .map(|_| ())
            .map_err(|error| BackendError::Unavailable(format!("DS-Bot respond failed: {error:?}")))
    }

    async fn cancel_run(&self, run_id: &str) -> Result<(), BackendError> {
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        ds_bot::cancel_run(&self.shared.http, endpoint, run_id)
            .await
            .map(|_| ())
            .map_err(|error| BackendError::Unavailable(format!("DS-Bot cancel failed: {error:?}")))
    }

    async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
        let (sender, receiver) = async_channel::unbounded();
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        subscribers.push(sender);
        Ok(receiver)
    }
}

/// 把连接桥事件映射为统一后端事件；DSH 侧事件由现有单一 bridge 广播进来。
pub fn bridge_event_to_bot_events(event: &dsh_client::BridgeEvent) -> Vec<BotEvent> {
    match event {
        dsh_client::BridgeEvent::Session(session) => vec![session_event_to_bot_event(session)],
        dsh_client::BridgeEvent::Work(dsh_client::WorkStreamMsg::Event(raw)) => {
            stream_delta_from_work_event(raw).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn session_event_to_bot_event(event: &dsh_client::SessionEvent) -> BotEvent {
    let (bot_id, state, summary) = match event {
        dsh_client::SessionEvent::Working { session_id, .. } => {
            (session_id, BotRunState::Working, "working")
        }
        dsh_client::SessionEvent::NeedsInput {
            session_id,
            summary,
            ..
        } => {
            let summary = if summary.trim().is_empty() {
                "needs-input"
            } else {
                summary.as_str()
            };
            (session_id, BotRunState::NeedsInput, summary)
        }
        dsh_client::SessionEvent::Done { session_id, .. } => {
            (session_id, BotRunState::Done, "done")
        }
        dsh_client::SessionEvent::Error {
            session_id,
            message,
            ..
        } => {
            let summary = if message.trim().is_empty() {
                "error"
            } else {
                message.as_str()
            };
            (session_id, BotRunState::Error, summary)
        }
        dsh_client::SessionEvent::Removed { session_id } => {
            (session_id, BotRunState::Idle, "removed")
        }
    };
    status_event(bot_id, state, summary)
}

/// 从 observe 事件中提取可用的文本/流式增量；形状不符时返回 `None`。
fn stream_delta_from_work_event(raw: &dsh_client::WorkEvent) -> Option<BotEvent> {
    let event_type = raw.event_type.to_ascii_lowercase();
    let streaming = event_type.contains("delta")
        || event_type.contains("chunk")
        || event_type.contains("stream");
    let message = event_type == "assistant/message" || event_type == "message";
    if !streaming && !message {
        return None;
    }
    let chunk = work_event_text(&raw.data)?;
    let kind = if event_type.contains("thinking") {
        StreamKind::Thinking
    } else if event_type.contains("tool") {
        StreamKind::ToolProgress
    } else {
        StreamKind::Text
    };
    Some(BotEvent::StreamDelta {
        run_id: raw.session_id.clone(),
        kind,
        chunk,
    })
}

fn work_event_text(data: &Value) -> Option<String> {
    let direct = ["text", "delta", "chunk", "content"]
        .iter()
        .find_map(|key| text_from_value(data.get(*key)));
    let nested = data
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(|content| text_from_value(Some(content)));
    direct.or(nested).filter(|text| !text.is_empty())
}

fn text_from_value(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => (!text.is_empty()).then(|| text.clone()),
        Value::Array(items) => {
            let joined = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.as_str()),
                    Value::Object(map) => {
                        let block_type = map.get("type").and_then(Value::as_str);
                        let text = match block_type {
                            Some("text") | None => map.get("text"),
                            Some("thinking") => map.get("thinking").or_else(|| map.get("text")),
                            _ => None,
                        };
                        text.and_then(Value::as_str)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            (!joined.is_empty()).then_some(joined)
        }
        _ => None,
    }
}

fn status_event(bot_id: &str, state: BotRunState, summary: impl Into<String>) -> BotEvent {
    BotEvent::StatusChanged {
        backend: BackendId::Dsh,
        bot_id: bot_id.to_string(),
        state,
        summary: summary.into(),
    }
}

/// DS-Bot 非流式响应体里若带文本，转成 `StreamDelta` 供统一事件流消费。
fn ds_bot_response_delta(bot_id: &str, response: &Value) -> Option<BotEvent> {
    let run_id = ["runId", "run_id"]
        .iter()
        .find_map(|key| response.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(bot_id)
        .to_owned();
    let chunk = ["text", "reply", "content"]
        .iter()
        .find_map(|key| response.get(*key).and_then(Value::as_str))
        .or_else(|| {
            response
                .get("message")
                .and_then(|message| message.get("text"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_owned();
    Some(BotEvent::StreamDelta {
        run_id,
        kind: StreamKind::Text,
        chunk,
    })
}

fn workspace_profile() -> BotProfile {
    BotProfile {
        backend: BackendId::Dsh,
        bot_id: WORKSPACE_BOT_ID.to_string(),
        name: "DSH Workspace".to_string(),
        slug: "dsh-workspace".to_string(),
        avatar: None,
        color: None,
        state: BotRunState::Idle,
        dm_thread_id: None,
        status: Some("workspace".to_string()),
    }
}

fn package_json(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join("package.json")).ok()
}

fn install_detail(outcome: &onboarding::InstallOutcome) -> String {
    outcome
        .detail
        .as_ref()
        .map(|detail| detail.render(Locale::En))
        .unwrap_or_else(|| "dsh plugin command failed".to_string())
}

async fn run_install(dsh: PathBuf, home: PathBuf, argument: String) -> Result<(), BackendError> {
    let outcome =
        tokio::task::spawn_blocking(move || onboarding::install_plugin(&dsh, &home, &argument))
            .await
            .map_err(|error| BackendError::PluginInstallFailed(error.to_string()))?;
    if outcome.ok {
        Ok(())
    } else {
        Err(BackendError::PluginInstallFailed(install_detail(&outcome)))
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

fn tcp_reachable(base: &Url, timeout: Duration) -> bool {
    let Some(host) = base.host_str() else {
        return false;
    };
    let port = base
        .port_or_known_default()
        .unwrap_or(if base.scheme() == "https" { 443 } else { 80 });
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    for address in addresses {
        if TcpStream::connect_timeout(&address, timeout).is_ok() {
            return true;
        }
    }
    false
}

fn sync_ds_bot_count(endpoint: &DsBotEndpoint) -> usize {
    let Ok(base) = Url::parse(&format!("{}/", endpoint.base_url.trim_end_matches('/'))) else {
        return 0;
    };
    let authorization = format!("Bearer {}", endpoint.token);
    let Ok((status, body)) = http_get_sync_with_headers(
        &base,
        "v1/bots",
        &[("Authorization", authorization.as_str())],
        DETECT_TIMEOUT,
    ) else {
        return 0;
    };
    if !(200..300).contains(&status) {
        return 0;
    }
    let Ok(json) = serde_json::from_slice::<Value>(&body) else {
        return 0;
    };
    json.get("bots")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    async fn next_event(stream: &BotEventStream) -> BotEvent {
        tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("event timeout")
            .expect("event")
    }

    struct MockDsServer {
        base_url: String,
        requests: Arc<Mutex<Vec<(String, String, String)>>>,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockDsServer {
        fn start(bots: Value) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock ds");
            listener.set_nonblocking(true).expect("nonblocking mock ds");
            let address = listener.local_addr().expect("mock ds address");
            let bots = Arc::new(Mutex::new(bots));
            let requests: Arc<Mutex<Vec<(String, String, String)>>> =
                Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let thread_bots = bots.clone();
            let thread_requests = requests.clone();
            let thread_stop = stop.clone();
            let handle = std::thread::spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let Some((method, target, authorization, body)) =
                                read_http_request(&mut stream)
                            else {
                                continue;
                            };
                            let (status, response) = respond(&method, &target, &thread_bots, &body);
                            thread_requests.lock().expect("requests lock").push((
                                method,
                                target,
                                format!("auth={authorization} body={body}"),
                            ));
                            write_http_response(&mut stream, status, &response);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                base_url: format!("http://{address}"),
                requests,
                stop,
                handle: Some(handle),
            }
        }

        fn requests(&self) -> Vec<(String, String, String)> {
            self.requests.lock().expect("requests lock").clone()
        }
    }

    impl Drop for MockDsServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, String, String)> {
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
        let mut authorization = String::new();
        for line in head.lines().skip(1) {
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim().to_ascii_lowercase();
                if name == "content-length" {
                    content_length = value.trim().parse().unwrap_or(0);
                } else if name == "authorization" {
                    authorization = value.trim().to_owned();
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
        Some((
            method,
            target,
            authorization,
            String::from_utf8_lossy(&body).into_owned(),
        ))
    }

    fn write_http_response(stream: &mut TcpStream, status: u16, body: &Value) {
        let text = body.to_string();
        let reason = match status {
            200 => "OK",
            404 => "Not Found",
            _ => "Status",
        };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    fn respond(method: &str, target: &str, bots: &Arc<Mutex<Value>>, _body: &str) -> (u16, Value) {
        let path = target.split('?').next().unwrap_or(target);
        if method == "GET" && path == "/v1/bots" {
            return (200, bots.lock().expect("bots lock").clone());
        }
        if method == "POST" && path.ends_with("/messages") {
            return (
                200,
                serde_json::json!({"ok": true, "runId": "run-1", "text": "pong"}),
            );
        }
        if method == "POST" && path.ends_with("/cancel") {
            return (
                200,
                serde_json::json!({"runId": "run-1", "status": "cancelled"}),
            );
        }
        if method == "POST" && path.ends_with("/respond") {
            return (
                200,
                serde_json::json!({"runId": "run-1", "status": "running"}),
            );
        }
        if method == "GET" && path.ends_with("/messages") {
            return (
                200,
                serde_json::json!({
                    "botId": "bot-1",
                    "items": [
                        {"kind": "user", "text": "hello", "seq": 1},
                        {"kind": "assistant", "text": "world", "seq": 2}
                    ],
                    "cursor": {"part": 1}
                }),
            );
        }
        (404, serde_json::json!({"error": "not found"}))
    }

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bot-glance-dsh-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_launch_url(path: &Path, port: u16) {
        fs::create_dir_all(path.parent().expect("launch url parent")).expect("create config dir");
        let contents = format!("http://127.0.0.1:{port}/?token=abcdefghijklmnop\n");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).expect("create launch url");
        file.write_all(contents.as_bytes())
            .expect("write launch url");
    }

    fn create_bundle(root: &Path, name: &str, version: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("lib")).expect("create bundle");
        fs::write(
            dir.join("package.json"),
            format!(r#"{{"name": "{name}", "version": "{version}"}}"#),
        )
        .expect("write bundle manifest");
        dir
    }

    fn backend_for(server: &MockDsServer, home: PathBuf, launch_url: PathBuf) -> DshBackend {
        DshBackend::with_options(DshOptions {
            home,
            url: format!("{}/", server.base_url),
            launch_url_path: launch_url,
            session_path: temp_dir("session").join("session"),
            ds_bot: Some(DsBotEndpoint {
                base_url: server.base_url.clone(),
                token: "test-token".to_string(),
            }),
            dsh_binary: None,
            glance_bundle: None,
            installed: Some(true),
        })
        .expect("build DSH backend")
    }

    #[test]
    fn detect_reports_not_installed_stopped_needs_auth_and_ready() {
        let server = MockDsServer::start(serde_json::json!({
            "bots": [{"id": "bot-1", "name": "Bot 1", "busy": false}]
        }));
        let home = temp_dir("home");
        let launch_url = temp_dir("config").join("launch-url");
        write_launch_url(
            &launch_url,
            server
                .base_url
                .rsplit(':')
                .next()
                .and_then(|tail| tail.trim_end_matches('/').parse().ok())
                .expect("port"),
        );

        let backend = backend_for(&server, home.clone(), launch_url.clone());
        assert_eq!(backend.detect(), BackendDetection::Ready { bots_count: 2 });
        assert!(backend.capabilities().multi_bot);
        assert!(backend.capabilities().streaming);
        assert!(backend.capabilities().approvals);
        assert!(backend.capabilities().questions);
        assert!(backend.capabilities().webview_host);
        assert!(!backend.capabilities().pet_control_tool);

        // 没有 launch-url → NeedsAuth。
        let needs_auth = backend_for(&server, home.clone(), temp_dir("config").join("launch-url"));
        assert_eq!(needs_auth.detect(), BackendDetection::NeedsAuth);

        // 未安装探针 → NotInstalled。
        let mut options = DshOptions::from_config(&Config::default());
        options.installed = Some(false);
        options.url = format!("{}/", server.base_url);
        let not_installed = DshBackend::with_options(options).expect("build backend");
        assert_eq!(not_installed.detect(), BackendDetection::NotInstalled);

        // 不可达端口 → Stopped。
        let unused_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind unused");
        let unused_port = unused_listener.local_addr().expect("unused addr").port();
        drop(unused_listener);
        let stopped = DshBackend::with_options(DshOptions {
            home,
            url: format!("http://127.0.0.1:{unused_port}/"),
            launch_url_path: launch_url,
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            glance_bundle: None,
            installed: Some(true),
        })
        .expect("build stopped backend");
        assert_eq!(stopped.detect(), BackendDetection::Stopped);
    }

    #[tokio::test]
    async fn list_bots_includes_workspace_entry_and_ds_bot_bots() {
        let server = MockDsServer::start(serde_json::json!({
            "bots": [
                {"id": "bot-1", "name": "Bot 1", "busy": false},
                {"id": "bot-2", "name": "", "busy": true, "sessionId": "sess-2"}
            ]
        }));
        let home = temp_dir("home");
        let launch_url = temp_dir("config").join("launch-url");
        let backend = backend_for(&server, home, launch_url);
        let bots = backend.list_bots().await.expect("list bots");
        assert_eq!(bots.len(), 3);
        assert_eq!(bots[0].bot_id, WORKSPACE_BOT_ID);
        assert_eq!(bots[0].name, "DSH Workspace");
        assert_eq!(bots[0].state, BotRunState::Idle);
        assert_eq!(bots[1].bot_id, "bot-1");
        assert_eq!(bots[1].name, "Bot 1");
        assert_eq!(bots[1].state, BotRunState::Idle);
        assert_eq!(bots[2].bot_id, "bot-2");
        assert_eq!(bots[2].name, "bot-2");
        assert_eq!(bots[2].state, BotRunState::Working);
        assert_eq!(bots[2].dm_thread_id.as_deref(), Some("sess-2"));
        assert_eq!(bots[2].status.as_deref(), Some("busy"));

        // 无 DS-Bot 端点时也至少包含默认 Workspace 入口。
        let no_ds_bot = DshBackend::with_options(DshOptions {
            home: temp_dir("home"),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            glance_bundle: None,
            installed: Some(true),
        })
        .expect("build backend");
        assert!(!no_ds_bot.capabilities().multi_bot);
        let bots = no_ds_bot.list_bots().await.expect("workspace only");
        assert_eq!(bots.len(), 1);
        assert_eq!(bots[0].bot_id, WORKSPACE_BOT_ID);
    }

    #[tokio::test]
    async fn send_message_routes_to_ds_bot_and_history_cancel_respond_work() {
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let backend = backend_for(
            &server,
            temp_dir("home"),
            temp_dir("config").join("launch-url"),
        );
        backend
            .send_message(
                "bot-1",
                "hello",
                &[Attachment {
                    name: "file.txt".to_string(),
                    path: "/tmp/file.txt".to_string(),
                }],
            )
            .await
            .expect("send ds-bot message");
        let requests = server.requests();
        let send = requests
            .iter()
            .find(|(method, target, _)| method == "POST" && target == "/v1/bots/bot-1/messages")
            .expect("POST /v1/bots/bot-1/messages");
        assert!(send.2.contains("Bearer test-token"), "{}", send.2);
        assert!(send.2.contains("hello"), "{}", send.2);
        assert!(send.2.contains("file.txt"), "{}", send.2);

        let page = backend
            .fetch_history("bot-1", Some("10"))
            .await
            .expect("fetch history");
        assert_eq!(page.messages.len(), 2);
        assert_eq!(page.messages[0].role, MessageRole::User);
        assert_eq!(page.messages[0].text, "hello");
        assert_eq!(page.messages[1].role, MessageRole::Assistant);
        assert_eq!(page.messages[1].text, "world");
        assert!(page.next_cursor.is_some());

        backend.cancel_run("run-1").await.expect("cancel run");
        assert!(server
            .requests()
            .iter()
            .any(|(method, target, _)| method == "POST" && target == "/v1/runs/run-1/cancel"));

        backend
            .respond_action("run-1:action-1", ActionResponse::Approve)
            .await
            .expect("respond run");
        assert!(server.requests().iter().any(|(method, target, body)| {
            method == "POST"
                && target == "/v1/runs/run-1/respond"
                && body.contains("\"choice\":\"allow\"")
        }));
        assert!(matches!(
            backend
                .respond_action("missing-colon", ActionResponse::Approve)
                .await,
            Err(BackendError::InvalidInput(_))
        ));

        // Workspace 路由在没有 launch-url 时失败并保留现场。
        let workspace_error = backend
            .send_message(WORKSPACE_BOT_ID, "hi", &[])
            .await
            .expect_err("workspace send requires credentials");
        assert!(matches!(workspace_error, BackendError::Unavailable(_)));

        // 空目标或空载荷被拒绝。
        assert!(matches!(
            backend.send_message("", "hi", &[]).await,
            Err(BackendError::InvalidInput(_))
        ));
        assert!(matches!(
            backend.send_message("bot-1", "   ", &[]).await,
            Err(BackendError::InvalidInput(_))
        ));

        let stream = backend.subscribe().await.expect("subscribe");
        assert!(!stream.is_closed());
    }

    #[test]
    fn plugin_state_tracks_installed_bundle_versions() {
        let root = temp_dir("bundles");
        let glance_bundle = create_bundle(&root, "bot-glance-dsh-plugin", "0.1.0");
        let dsbot_bundle = create_bundle(&root, "bot-glance-dsbot-plugin", "0.1.0");
        let home = temp_dir("home");
        let profile = home.join("profiles").join("web");
        fs::create_dir_all(profile.join("node_modules/bot-glance-dsh-plugin"))
            .expect("create profile");
        fs::create_dir_all(profile.join("node_modules/bot-glance-dsbot-plugin"))
            .expect("create profile");
        fs::write(
            profile.join("package.json"),
            r#"{"dsh":{"profile":{"bundles":["bot-glance-dsh-plugin","bot-glance-dsbot-plugin"]}}}"#,
        )
        .expect("write profile manifest");
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let build = |glance_version: &str, dsbot_version: &str| {
            fs::write(
                profile.join("node_modules/bot-glance-dsh-plugin/package.json"),
                format!(r#"{{"name": "bot-glance-dsh-plugin", "version": "{glance_version}"}}"#),
            )
            .expect("write installed glance");
            fs::write(
                profile.join("node_modules/bot-glance-dsbot-plugin/package.json"),
                format!(r#"{{"name": "bot-glance-dsbot-plugin", "version": "{dsbot_version}"}}"#),
            )
            .expect("write installed dsbot");
            DshBackend::with_options(DshOptions {
                home: home.clone(),
                url: format!("{}/", server.base_url),
                launch_url_path: temp_dir("config").join("launch-url"),
                session_path: temp_dir("session").join("session"),
                ds_bot: None,
                dsh_binary: None,
                glance_bundle: Some(glance_bundle.clone()),
                installed: Some(true),
            })
            .expect("build backend")
        };
        assert_eq!(build("0.1.0", "0.1.0").plugin_state(), PluginState::Active);
        assert_eq!(
            build("0.0.9", "0.1.0").plugin_state(),
            PluginState::Outdated
        );
        assert_eq!(
            build("0.1.0", "0.0.9").plugin_state(),
            PluginState::Outdated
        );
        fs::remove_file(profile.join("package.json")).expect("remove profile manifest");
        assert_eq!(
            build("0.1.0", "0.1.0").plugin_state(),
            PluginState::NotInstalled
        );
        let _ = dsbot_bundle;
    }

    #[tokio::test]
    async fn enable_backend_invokes_dsh_plugin_add_for_both_bundles() {
        let root = temp_dir("bundles");
        let glance_bundle = create_bundle(&root, "bot-glance-dsh-plugin", "0.1.0");
        create_bundle(&root, "bot-glance-dsbot-plugin", "0.1.0");
        let home = temp_dir("home");
        let log = temp_dir("log").join("calls.log");
        let fake_dsh = temp_dir("bin").join("dsh");
        fs::write(
            &fake_dsh,
            format!(
                "#!/usr/bin/env bash\necho \"$@\" >> \"{}\"\nexit 0\n",
                log.display()
            ),
        )
        .expect("write fake dsh");
        fs::set_permissions(&fake_dsh, fs::Permissions::from_mode(0o755)).expect("chmod fake dsh");
        let backend = DshBackend::with_options(DshOptions {
            home: home.clone(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: Some(fake_dsh),
            glance_bundle: Some(glance_bundle.clone()),
            installed: Some(true),
        })
        .expect("build backend");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);
        backend
            .enable_backend()
            .await
            .expect("enable installs plugins");
        let calls = fs::read_to_string(&log).expect("read fake dsh log");
        let lines: Vec<&str> = calls.lines().collect();
        assert_eq!(
            lines.len(),
            2,
            "expected glance and dsbot installs: {lines:?}"
        );
        assert!(
            lines[0].contains("plugin --profile web add file:"),
            "{}",
            lines[0]
        );
        assert!(
            lines[0].contains(glance_bundle.to_string_lossy().as_ref()),
            "{}",
            lines[0]
        );
        assert!(lines[1].contains("bot-glance-dsbot-plugin"), "{}", lines[1]);
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);

        // 缺少随包插件目录时干净报错。
        let missing = DshBackend::with_options(DshOptions {
            home: home.clone(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            glance_bundle: None,
            installed: Some(true),
        })
        .expect("build backend");
        assert!(matches!(
            missing.enable_backend().await,
            Err(BackendError::PluginInstallFailed(_))
        ));
    }

    #[test]
    fn bridge_event_to_bot_events_maps_states_and_stream_deltas() {
        let session_event = |event: crate::dsh_client::SessionEvent| {
            bridge_event_to_bot_events(&crate::dsh_client::BridgeEvent::Session(event))
        };
        assert_eq!(
            session_event(crate::dsh_client::SessionEvent::Working {
                session_id: "s1".to_string(),
                title: Some("fix".to_string()),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
            }]
        );
        assert_eq!(
            session_event(crate::dsh_client::SessionEvent::NeedsInput {
                session_id: "s1".to_string(),
                title: None,
                summary: "choose one".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::NeedsInput,
                summary: "choose one".to_string(),
            }]
        );
        assert_eq!(
            session_event(crate::dsh_client::SessionEvent::Done {
                session_id: "s1".to_string(),
                title: None,
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Done,
                summary: "done".to_string(),
            }]
        );
        assert_eq!(
            session_event(crate::dsh_client::SessionEvent::Error {
                session_id: "s1".to_string(),
                title: None,
                message: "boom".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Error,
                summary: "boom".to_string(),
            }]
        );
        assert_eq!(
            session_event(crate::dsh_client::SessionEvent::Removed {
                session_id: "s1".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Idle,
                summary: "removed".to_string(),
            }]
        );

        let work_event = |event_type: &str, data: Value| {
            bridge_event_to_bot_events(&crate::dsh_client::BridgeEvent::Work(
                crate::dsh_client::WorkStreamMsg::Event(crate::dsh_client::WorkEvent {
                    session_id: "s1".to_string(),
                    meta: crate::dsh_client::SessionMeta {
                        session_id: "s1".to_string(),
                        origin: None,
                        delegation_depth: None,
                    },
                    event_type: event_type.to_string(),
                    seq: 1,
                    data,
                }),
            ))
        };
        assert_eq!(
            work_event(
                "assistant/message",
                serde_json::json!({
                    "message": {
                        "content": [
                            {"type": "text", "text": "hello "},
                            {"type": "text", "text": "world"}
                        ]
                    }
                })
            ),
            vec![BotEvent::StreamDelta {
                run_id: "s1".to_string(),
                kind: StreamKind::Text,
                chunk: "hello world".to_string(),
            }]
        );
        assert_eq!(
            work_event("message/delta", serde_json::json!({ "delta": "lo" })),
            vec![BotEvent::StreamDelta {
                run_id: "s1".to_string(),
                kind: StreamKind::Text,
                chunk: "lo".to_string(),
            }]
        );
        assert!(work_event("message/delta", Value::Null).is_empty());
        assert!(work_event("turn/start", serde_json::json!({})).is_empty());
        assert!(
            bridge_event_to_bot_events(&crate::dsh_client::BridgeEvent::Work(
                crate::dsh_client::WorkStreamMsg::Ready {
                    session_id: "s1".to_string(),
                }
            ))
            .is_empty()
        );
    }

    #[tokio::test]
    async fn subscribe_receives_published_bridge_events_and_send_message_status() {
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let backend = backend_for(
            &server,
            temp_dir("home"),
            temp_dir("config").join("launch-url"),
        );
        let stream = backend.subscribe().await.expect("subscribe");

        backend.publish_bridge_event(&crate::dsh_client::BridgeEvent::Session(
            crate::dsh_client::SessionEvent::Working {
                session_id: "session-live".to_string(),
                title: None,
            },
        ));
        backend.publish_bridge_event(&crate::dsh_client::BridgeEvent::Work(
            crate::dsh_client::WorkStreamMsg::Event(crate::dsh_client::WorkEvent {
                session_id: "session-live".to_string(),
                meta: crate::dsh_client::SessionMeta {
                    session_id: "session-live".to_string(),
                    origin: None,
                    delegation_depth: None,
                },
                event_type: "assistant/message".to_string(),
                seq: 7,
                data: serde_json::json!({
                    "message": {"content": [{"type": "text", "text": "streamed"}]}
                }),
            }),
        ));
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "session-live".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StreamDelta {
                run_id: "session-live".to_string(),
                kind: StreamKind::Text,
                chunk: "streamed".to_string(),
            }
        );

        backend
            .send_message("bot-1", "hello", &[])
            .await
            .expect("send ds-bot message");
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Working,
                summary: "sending".to_string(),
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StreamDelta {
                run_id: "run-1".to_string(),
                kind: StreamKind::Text,
                chunk: "pong".to_string(),
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Done,
                summary: "done".to_string(),
            }
        );

        // 失败路径同样推送 Working → Error；已关闭的订阅者不会阻塞其他订阅者。
        let no_ds_bot = DshBackend::with_options(DshOptions {
            home: temp_dir("home"),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            glance_bundle: None,
            installed: Some(true),
        })
        .expect("build backend");
        let closed = no_ds_bot.subscribe().await.expect("closed subscribe");
        let active = no_ds_bot.subscribe().await.expect("active subscribe");
        drop(closed);
        let error = no_ds_bot
            .send_message("bot-1", "hello", &[])
            .await
            .expect_err("missing DS-Bot endpoint");
        assert!(matches!(error, BackendError::Unavailable(_)));
        assert_eq!(
            next_event(&active).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Working,
                summary: "sending".to_string(),
            }
        );
        match next_event(&active).await {
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id,
                state: BotRunState::Error,
                summary,
            } => {
                assert_eq!(bot_id, "bot-1");
                assert!(summary.contains("DS-Bot endpoint"), "{summary}");
            }
            other => panic!("expected an error status event, got {other:?}"),
        }
    }

    #[test]
    fn config_builds_dsh_options() {
        let config = Config::default();
        let options = DshOptions::from_config(&config);
        assert_eq!(options.url, config.dsh.url.to_string());
        assert_eq!(options.home, config.dsh.home);
    }
}

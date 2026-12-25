use crate::auth::{self, LaunchUrl, SessionCookie};
use crate::i18n::{self, Localizable, LocalizedMessage};
use crate::pet::status::WorkState;
use crate::retry::{connect_with_retries, RetryFailure};
use crate::session_tracker::{EventsFrame, SessionTracker};
use async_channel::{Receiver, Sender};
use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
use url::Url;

/// Gateway 转发 Host 事件的内部逻辑流端点。
const EVENTS_ENDPOINT: &str = "$events";

/// 单会话事件观察流端点（DSH 0.3.0；旧版不支持时走四态回退）。
const OBSERVE_ENDPOINT: &str = "session/observeEvent";

/// observe 流打开后等待首帧 `ready` 的上限；超时说明对端不支持或协议异常。
const OBSERVE_READY_TIMEOUT: Duration = Duration::from_secs(5);

/// 同时打开的 observe 流超过此数量时告警一次，便于评估历史会话过多的开销。
const OBSERVE_STREAM_WARN_THRESHOLD: usize = 64;

/// WebSocket 升级可能被黑洞（TCP 接受却不回 101）；有上限才不会永远停在 Connecting。
const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// 由 `$events` 流归一化出的会话状态变化，供悬浮窗与提醒条消费。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionEvent {
    Working {
        session_id: String,
        title: Option<String>,
    },
    NeedsInput {
        session_id: String,
        title: Option<String>,
        summary: String,
    },
    Error {
        session_id: String,
        title: Option<String>,
        message: String,
    },
    Done {
        session_id: String,
        title: Option<String>,
    },
    /// 会话被删除了：把它的状态从界面上收走。
    Removed { session_id: String },
}

impl SessionEvent {
    pub fn session_id(&self) -> &str {
        match self {
            Self::Working { session_id, .. }
            | Self::NeedsInput { session_id, .. }
            | Self::Error { session_id, .. }
            | Self::Done { session_id, .. }
            | Self::Removed { session_id } => session_id,
        }
    }

    fn with_title(self, title: String) -> Self {
        match self {
            Self::Working { session_id, .. } => Self::Working {
                session_id,
                title: Some(title),
            },
            Self::NeedsInput {
                session_id,
                summary,
                ..
            } => Self::NeedsInput {
                session_id,
                title: Some(title),
                summary,
            },
            Self::Error {
                session_id,
                message,
                ..
            } => Self::Error {
                session_id,
                title: Some(title),
                message,
            },
            Self::Done { session_id, .. } => Self::Done {
                session_id,
                title: Some(title),
            },
            Self::Removed { session_id } => Self::Removed { session_id },
        }
    }
}

/// 会话元数据：由 bridge 从 `session/list` 快照与 `api-session/added/removed` 事件维护，
/// 随每条 `WorkEvent` / 回退消息一起送到 UI 线程；缺失或非法时字段为 `None`（fail-open）。
#[derive(Clone, Debug, PartialEq)]
pub struct SessionMeta {
    pub session_id: String,
    pub origin: Option<String>,
    pub delegation_depth: Option<u32>,
}

/// 已连接 mux 上一条 `session/observeEvent` 事件（原始 `data` 保留 JSON 供状态归约）。
///
/// 不变量：`meta.session_id == session_id`（双字段便于现有调用点直接读会话 id）。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkEvent {
    pub session_id: String,
    pub meta: SessionMeta,
    pub event_type: String,
    pub seq: u64,
    pub data: Value,
}

/// 连接桥推给 UI 线程的工作状态协议消息。
#[derive(Clone, Debug, PartialEq)]
pub enum WorkStreamMsg {
    /// observe 流订阅就绪；不代表会话存在。
    Ready { session_id: String },
    /// 一条原始会话事件，携带当时元数据目录中的 `meta`。
    Event(WorkEvent),
    /// observe 流关闭；error 帧关闭时带错误说明。
    Closed {
        session_id: String,
        error: Option<String>,
    },
    /// 进入四态回退（每次连接全局一次，直到重连）。
    Fallback { reason: String },
    /// 回退期间每条 `$events` 会话事件映射出的状态更新（带 `meta`）。
    FallbackUpdate {
        meta: SessionMeta,
        update: FallbackUpdate,
    },
}

/// 四态回退映射结果。
#[derive(Clone, Debug, PartialEq)]
pub enum FallbackUpdate {
    State {
        session_id: String,
        state: WorkState,
        seq: u64,
    },
    Clear {
        session_id: String,
    },
}

/// `session/observeEvent` 打开请求的 `payload`：`{"args":{"request":{"address":…}}}`。
///
/// 0.3.0 形状；0.2.2-rc.3 仅核实到 `{request:{address}}`，按真机对待，失败即切回退。
pub fn observe_open_args(session_id: &str) -> Value {
    json!({
        "args": {
            "request": {
                "address": { "kind": "session", "sessionId": session_id }
            }
        }
    })
}

/// 只构造 observe 请求的 `args` 内层值；写端统一包成 `{"args": …}`。
fn observe_request_args(session_id: &str) -> Value {
    json!({
        "request": {
            "address": { "kind": "session", "sessionId": session_id }
        }
    })
}

/// 把四态 `$events` 映射成工作状态更新；每次调用使 `next_seq` 自增，保证连续 `Working`
/// 也有新的 seq 可写入 `WorkStatusStore`。
pub fn fallback_work_update(event: &SessionEvent, next_seq: &mut u64) -> FallbackUpdate {
    *next_seq += 1;
    let seq = *next_seq;
    let session_id = event.session_id().to_owned();
    match event {
        SessionEvent::Working { .. } => FallbackUpdate::State {
            session_id,
            state: WorkState::Working,
            seq,
        },
        SessionEvent::NeedsInput { .. } => FallbackUpdate::State {
            session_id,
            state: WorkState::Waiting,
            seq,
        },
        SessionEvent::Error { .. } => FallbackUpdate::State {
            session_id,
            state: WorkState::Error,
            seq,
        },
        SessionEvent::Done { .. } => FallbackUpdate::State {
            session_id,
            state: WorkState::Success,
            seq,
        },
        SessionEvent::Removed { .. } => FallbackUpdate::Clear { session_id },
    }
}

/// DSH 协议响应的展示细节：只有在需要向用户解释「响应为何无法识别」时才进入界面。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtocolDetail {
    LoginStatus { status: u16 },
    UnexpectedValue { endpoint: String },
    BaseUrl,
    HttpStatus { status: u16, body: String },
    NotEnvelope,
    RpcIdMismatch,
    MissingOk,
}

impl Localizable for ProtocolDetail {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::LoginStatus { status } => {
                LocalizedMessage::new("mw.connect.protocol.login_status")
                    .text("status", status.to_string())
            }
            Self::UnexpectedValue { endpoint } => {
                LocalizedMessage::new("mw.connect.protocol.unexpected_value")
                    .text("endpoint", endpoint.clone())
            }
            Self::BaseUrl => LocalizedMessage::new("mw.connect.protocol.base_url"),
            Self::HttpStatus { status, body } => {
                LocalizedMessage::new("mw.connect.protocol.http_status")
                    .text("status", status.to_string())
                    .text("body", body.clone())
            }
            Self::NotEnvelope => LocalizedMessage::new("mw.connect.protocol.not_envelope"),
            Self::RpcIdMismatch => LocalizedMessage::new("mw.connect.protocol.rpc_id_mismatch"),
            Self::MissingOk => LocalizedMessage::new("mw.connect.protocol.missing_ok"),
        }
    }
}

/// 与 DSH 通信失败的原因；任何变体都不携带凭据片段，可以直接展示或写日志。
#[derive(Debug)]
pub enum ConnectError {
    /// 凭据文件缺失、权限不安全或内容无法解析。
    Credentials(auth::AuthError),
    /// 没有可用的会话 cookie，或 DSH 已将其作废：需要用户重新登录。
    Unauthorized,
    /// DSH 的信任栅栏拒绝了请求（HTTP 403）。
    Forbidden,
    /// 连接失败或超时：`dsh web` 没有在运行。
    Unreachable,
    /// 已建立的连接中断。
    Disconnected,
    /// DSH 的响应不是约定的信封或帧。
    Protocol(ProtocolDetail),
    /// RPC 以业务错误失败。
    Rejected { code: String, message: String },
    /// mux/observe 诊断，只进日志，不进入界面文案。
    Diagnostic(String),
}

impl Localizable for ConnectError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::Credentials(error) => error.localize(),
            Self::Unauthorized => LocalizedMessage::new("mw.connect.unauthorized"),
            Self::Forbidden => LocalizedMessage::new("mw.connect.forbidden"),
            Self::Unreachable => LocalizedMessage::new("mw.connect.unreachable"),
            Self::Disconnected => LocalizedMessage::new("mw.connect.disconnected"),
            Self::Protocol(detail) => LocalizedMessage::new("mw.connect.protocol_unknown")
                .message("detail", detail.localize()),
            Self::Rejected { code, message } => LocalizedMessage::new("mw.connect.rejected")
                .text("code", code.clone())
                .text("message", message.clone()),
            Self::Diagnostic(detail) => {
                // Diagnostic 只进日志；借用动态原文模板直出，不新增字典项。
                LocalizedMessage::new("mw.webview.dynamic").text("error", detail.clone())
            }
        }
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 日志兼容：Display 固定输出英文技术诊断，不随界面语言变化。
        formatter.write_str(&self.localize().render(i18n::Locale::En))
    }
}

impl std::error::Error for ConnectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Credentials(error) => Some(error),
            _ => None,
        }
    }
}

impl From<auth::AuthError> for ConnectError {
    fn from(error: auth::AuthError) -> Self {
        Self::Credentials(error)
    }
}

/// 凭据缺失或失效不属于网络抖动：遇到这两类错误应该直接给出设置引导，
/// 不进入 5 次退避，也不在后台空等。
fn needs_setup(error: &ConnectError) -> bool {
    matches!(
        error,
        ConnectError::Credentials(_) | ConnectError::Unauthorized
    )
}

/// 凭据文件位置，默认在应用配置目录下。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CredentialPaths {
    pub launch_url: PathBuf,
    pub session: PathBuf,
}

impl CredentialPaths {
    /// 应用配置目录下的默认位置；没有可用的配置目录时与读不出凭据同样报告。
    fn resolve() -> Result<Self, ConnectError> {
        Ok(Self {
            launch_url: auth::launch_url_path()?,
            session: auth::session_path()?,
        })
    }
}

/// 一次连接尝试所需的全部输入：服务基址、可选的登录引导、已保存的会话。
#[derive(Clone)]
pub struct Credentials {
    paths: CredentialPaths,
    /// 最近一次粘贴的启动行最能代表 DSH 当前的地址（例如端口变了），其次是配置。
    pub base: Url,
    launch_url: Option<LaunchUrl>,
    session: Option<SessionCookie>,
}

/// 缺失的凭据等于尚未登录；其余错误原样上报。
fn present<T>(result: Result<T, auth::AuthError>) -> Result<T, ConnectError> {
    result.map_err(|error| match error {
        auth::AuthError::NotFound(_) => ConnectError::Unauthorized,
        error => ConnectError::Credentials(error),
    })
}

impl Credentials {
    /// 重新读取磁盘上的凭据。两份凭据互不拖累：launch URL 读不出来时仍可用有效的会话
    /// 直接连，会话文件损坏时仍可用 launch URL 重新登录；两份都不可用才失败。
    fn load(paths: &CredentialPaths, configured_base: Url) -> Result<Self, ConnectError> {
        let launch_url = present(auth::load_launch_url_from_path(&paths.launch_url));
        let base = auth::dsh_base(launch_url.as_ref().ok(), &configured_base);
        // 给别的 host:port 签发的 cookie 不会生效，也不能发出去；有 launch URL 就重新交换。
        let session = present(auth::load_session_from_path(&paths.session))
            .ok()
            .filter(|cookie| cookie.is_valid_at(SystemTime::now()) && cookie.matches_base(&base));
        match (launch_url, session) {
            (Ok(launch_url), session) => Ok(Self {
                paths: paths.clone(),
                base,
                launch_url: Some(launch_url),
                session,
            }),
            // 启动行缺失或读不出来时，有效的会话仍能直接连。
            (Err(error), Some(session)) => {
                if !matches!(error, ConnectError::Unauthorized) {
                    log::warn!("ignoring the saved launch URL: {error}");
                }
                Ok(Self {
                    paths: paths.clone(),
                    base,
                    launch_url: None,
                    session: Some(session),
                })
            }
            // 两份都不可用：报出启动行为什么读不出来；它只是缺失就是尚未登录。
            (Err(error), None) => Err(error),
        }
    }
}

/// 读取指定位置的凭据并连接；连接桥自己走的也是这条路。
pub async fn connect_from(
    paths: &CredentialPaths,
    configured_base: Url,
) -> Result<DshClient, ConnectError> {
    connect(&Credentials::load(paths, configured_base)?).await
}

/// 完成登录交换并用一次轻量 RPC 校验会话，成功即表示 `dsh web` 可用且凭据有效。
pub async fn connect(credentials: &Credentials) -> Result<DshClient, ConnectError> {
    connect_with(credentials, true).await
}

/// TUI 原生工作区模式：读取默认凭据并连接；不把登录交换得到的新 cookie 写回磁盘。
pub async fn connect_for_tui(configured_base: Url) -> Result<DshClient, ConnectError> {
    let paths = CredentialPaths::resolve()?;
    let credentials = Credentials::load(&paths, configured_base)?;
    connect_with(&credentials, false).await
}

async fn connect_with(
    credentials: &Credentials,
    persist_session: bool,
) -> Result<DshClient, ConnectError> {
    let http = http_client(&credentials.base);
    let mut session = credentials.session.clone();
    if let Some(launch_url) = &credentials.launch_url {
        match exchange(&http, launch_url).await {
            Ok(cookie) => {
                if persist_session {
                    auth::save_session_to_path(&credentials.paths.session, &cookie)?;
                }
                session = Some(cookie);
            }
            // DSH 重启后旧 launch token 作废，但已保存的会话 cookie 仍然有效。
            Err(ConnectError::Unauthorized) if session.is_some() => {}
            Err(error) => return Err(error),
        }
    }
    let cookie = session.ok_or(ConnectError::Unauthorized)?;
    let mut client = DshClient {
        http,
        base: credentials.base.clone(),
        cookie,
        snapshot: Vec::new(),
    };
    // 健康检查同时留下快照：`$events` 不重放 `api-session/added`，重连后只能靠它恢复运行中会话。
    client.snapshot = client
        .rpc::<SessionList>("session/list", json!({ "_request": {} }))
        .await?
        .items;
    Ok(client)
}

/// `GET <启动行 URL>`：DSH 以 303 回应并在 `Set-Cookie` 里签发会话。
async fn exchange(
    http: &reqwest::Client,
    launch_url: &LaunchUrl,
) -> Result<SessionCookie, ConnectError> {
    let response = http
        .get(launch_url.launch_url())
        .send()
        .await
        .map_err(|_| ConnectError::Unreachable)?;
    match response.status().as_u16() {
        // 反向代理可能先加自己的 Set-Cookie；逐个尝试，直到找到为这个地址签发的那个。
        303 => session_cookie_from_headers(response.headers(), launch_url.base_url()),
        401 => Err(ConnectError::Unauthorized),
        status => Err(ConnectError::Protocol(ProtocolDetail::LoginStatus {
            status,
        })),
    }
}

fn session_cookie_from_headers(
    headers: &reqwest::header::HeaderMap,
    base: &Url,
) -> Result<SessionCookie, ConnectError> {
    let now = SystemTime::now();
    for value in headers.get_all(reqwest::header::SET_COOKIE) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        // 另一个 authority 的 cookie 即使形状正确也不能收下：它不会被当前地址接受。
        if let Ok(cookie) = auth::parse_session_cookie(value, now) {
            if cookie.matches_base(base) {
                return Ok(cookie);
            }
        }
    }
    Err(auth::AuthError::InvalidCookie.into())
}

fn http_client(base: &Url) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("dsh-glance/", env!("CARGO_PKG_VERSION")));
    // 本机的 DSH 不该被系统代理环境变量劫走。
    if base
        .host_str()
        .is_some_and(|host| host == "localhost" || host.starts_with("127.") || host == "[::1]")
    {
        builder = builder.no_proxy();
    }
    builder.build().expect("the reqwest configuration is valid")
}

/// `session/list` 的单项快照：`running` 与标题足以在重连后恢复 Working。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionListItem {
    session_id: String,
    #[serde(default)]
    running: bool,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    projections: Option<SessionProjections>,
}

#[derive(Clone, Debug, Deserialize)]
struct SessionProjections {
    #[serde(default)]
    values: Option<Value>,
}

impl SessionListItem {
    fn title(&self) -> Option<&str> {
        self.projections.as_ref()?.values.as_ref()?["title"].as_str()
    }
}

#[derive(Deserialize)]
struct SessionList {
    #[serde(default)]
    items: Vec<SessionListItem>,
}

/// 已通过健康检查的 DSH 客户端；可克隆，所有请求共用同一份会话 cookie。
#[derive(Clone)]
pub struct DshClient {
    http: reqwest::Client,
    base: Url,
    cookie: SessionCookie,
    /// 连接时 `session/list` 的快照；`$events` 不重放历史，重连后靠它补回运行中的会话。
    snapshot: Vec<SessionListItem>,
}

impl DshClient {
    /// 调用 unary RPC：`POST /api/<endpoint>`，`args` 即方法参数的 wire 名到值的映射。
    pub async fn rpc<Output: DeserializeOwned>(
        &self,
        endpoint: &str,
        args: Value,
    ) -> Result<Output, ConnectError> {
        let value = self.call(endpoint, args).await?;
        serde_json::from_value(value).map_err(|_| {
            ConnectError::Protocol(ProtocolDetail::UnexpectedValue {
                endpoint: endpoint.to_owned(),
            })
        })
    }

    async fn call(&self, endpoint: &str, args: Value) -> Result<Value, ConnectError> {
        let url = self
            .base
            .join("api/")
            .and_then(|api| api.join(endpoint))
            .map_err(|_| ConnectError::Protocol(ProtocolDetail::BaseUrl))?;
        let rpc_id = request_id("rpc");
        let body = json!({
            "type": "client-request",
            "rpcId": rpc_id,
            "method": endpoint,
            "payload": { "args": args },
        });
        let response = self
            .http
            .post(url)
            .header(reqwest::header::COOKIE, self.cookie.header_value())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| ConnectError::Unreachable)?;
        let status = response.status().as_u16();
        let text = response
            .text()
            .await
            .map_err(|_| ConnectError::Unreachable)?;
        decode_response(status, &text, &rpc_id)
    }

    /// 新建会话并提交第一条提示词，返回会话 id。
    pub async fn start_session(
        &self,
        prompt: &str,
        paths: &[PathBuf],
    ) -> Result<String, ConnectError> {
        self.start_session_with_cwd(prompt, paths, None).await
    }

    /// 新建会话并提交第一条提示词；`default_cwd` 在未拖入文件时作为会话工作目录。
    pub async fn start_session_with_cwd(
        &self,
        prompt: &str,
        paths: &[PathBuf],
        default_cwd: Option<&str>,
    ) -> Result<String, ConnectError> {
        // 会话需要写权限落在拖入文件所在的目录，DSH 才能直接读取它们；否则回落到配置的默认工作区。
        let mut request = json!({});
        let cwd = paths
            .first()
            .map(std::path::PathBuf::as_path)
            .and_then(std::path::Path::parent)
            .and_then(|directory| directory.to_str())
            .map(str::to_owned)
            .or_else(|| {
                default_cwd
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            });
        if let Some(cwd) = cwd {
            request["cwd"] = json!(cwd);
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Created {
            session_id: String,
        }
        let created: Created = self
            .rpc("session/create", json!({ "request": request }))
            .await?;
        self.rpc::<Value>(
            "session/prompt",
            json!({
                "request": {
                    "requestId": request_id("prompt"),
                    "sessionId": created.session_id,
                    "mode": "queue",
                    "content": [{ "type": "text", "text": compose_prompt(prompt, paths) }],
                }
            }),
        )
        .await?;
        Ok(created.session_id)
    }

    /// 向已有会话追加一条提示词（插话/排队），不新建会话。
    pub async fn send_to_session(
        &self,
        session_id: &str,
        prompt: &str,
        paths: &[PathBuf],
    ) -> Result<(), ConnectError> {
        self.rpc::<Value>(
            "session/prompt",
            json!({
                "request": {
                    "requestId": request_id("prompt"),
                    "sessionId": session_id,
                    "mode": "queue",
                    "content": [{ "type": "text", "text": compose_prompt(prompt, paths) }],
                }
            }),
        )
        .await?;
        Ok(())
    }

    /// 订阅 `$events`，把归一化后的事件推入 `events`；连接中断时返回错误，由调用方重连。
    ///
    /// 兼容入口：不启用 `session/observeEvent` 工作状态流，行为与旧版单流订阅一致。
    pub async fn subscribe(&self, events: &Sender<SessionEvent>) -> Result<(), ConnectError> {
        self.subscribe_with_work(events, None).await
    }

    /// 在同一 mux 连接上同时维护 `$events` 与每会话 `session/observeEvent` 流。
    ///
    /// WebSocket 读、写各由一个任务负责：读循环持续 poll socket 自动回 Pong，写任务通过
    /// channel 接收 open/cancel 命令；标题 RPC 仍在本循环按事件顺序串行执行。
    /// `work` 为 `None` 时不打开 observe 流；`Some` 时若对端不支持 observe，全局切到四态回退
    /// （每次连接只进入一次），此后每条 `$events` 会话事件额外映射为 `FallbackUpdate`。
    pub async fn subscribe_with_work(
        &self,
        events: &Sender<SessionEvent>,
        work: Option<&Sender<WorkStreamMsg>>,
    ) -> Result<(), ConnectError> {
        self.subscribe_with_work_timeout(events, work, OBSERVE_READY_TIMEOUT)
            .await
    }

    async fn subscribe_with_work_timeout(
        &self,
        events: &Sender<SessionEvent>,
        work: Option<&Sender<WorkStreamMsg>>,
        observe_ready_timeout: Duration,
    ) -> Result<(), ConnectError> {
        let mut request = mux_url(&self.base)
            .as_str()
            .into_client_request()
            .map_err(|error| {
                ConnectError::Diagnostic(format!("cannot build mux request target: {error}"))
            })?;
        let cookie = HeaderValue::from_str(&self.cookie.header_value()).map_err(|_| {
            ConnectError::Diagnostic("the session cookie is not a valid header value".to_owned())
        })?;
        request.headers_mut().insert("Cookie", cookie);
        let (sink, stream) = connect_mux(request, WS_CONNECT_TIMEOUT).await?.split();

        let (commands, command_receiver) = async_channel::unbounded();
        let _writer = AbortOnDrop(tokio::spawn(write_mux_commands(sink, command_receiver)));
        let (frames, frame_receiver) = async_channel::unbounded::<Result<MuxFrame, ConnectError>>();
        let _reader = AbortOnDrop(tokio::spawn(read_mux_frames(stream, frames)));

        let mut routes: HashMap<String, StreamRoute> = HashMap::new();
        let events_stream = request_id("events");
        routes.insert(events_stream.clone(), StreamRoute::Events);
        if commands
            .send(MuxCommand::Open {
                stream_id: events_stream,
                endpoint: EVENTS_ENDPOINT,
                args: json!({}),
            })
            .await
            .is_err()
        {
            return Err(ConnectError::Disconnected);
        }

        let mut tracker = SessionTracker::default();
        let mut session_meta: HashMap<String, SessionMeta> = self
            .snapshot
            .iter()
            .map(|session| {
                (
                    session.session_id.clone(),
                    SessionMeta {
                        session_id: session.session_id.clone(),
                        origin: session.origin.clone(),
                        delegation_depth: None,
                    },
                )
            })
            .collect();
        let mut observed: HashSet<String> = HashSet::new();
        let mut pending_ready: HashMap<String, tokio::time::Instant> = HashMap::new();
        // 已确认为 DS-Bot 群聊中继（仅跑 group_relay）的会话：抑制假「已完成」提醒与状态闪动。
        let mut group_relay_sessions: HashSet<String> = HashSet::new();
        // 已向 UI 发送过 Working 且尚未收尾的会话；抑制其首轮 Done 时改发 Removed 清回空闲。
        let mut working_reported: HashSet<String> = HashSet::new();
        let mut mode = if work.is_some() {
            WorkMode::Observe
        } else {
            WorkMode::Inactive
        };
        let mut fallback_seq = 0u64;

        if matches!(mode, WorkMode::Observe) {
            for session in &self.snapshot {
                // 只为此刻在跑的会话开 observe 流：历史会话不会产生工作事件，
                // 全量订阅会让 DSH 为每条会话事件遍历上千个监听器。
                if !session.running {
                    continue;
                }
                if !open_observe(
                    &session.session_id,
                    &mut routes,
                    &mut observed,
                    &mut pending_ready,
                    &commands,
                    observe_ready_timeout,
                )
                .await
                {
                    return Err(ConnectError::Disconnected);
                }
            }
        }
        // 先用连接时的 session/list 快照恢复状态，再接续实时事件，UI 看到的顺序与之一致。
        let summaries: Vec<_> = self
            .snapshot
            .iter()
            .map(|session| crate::session_tracker::SessionSummaryView {
                id: &session.session_id,
                running: session.running,
                title: session.title(),
            })
            .collect();
        for event in tracker.seed(&summaries) {
            if matches!(&event, SessionEvent::Working { .. }) {
                working_reported.insert(event.session_id().to_owned());
            }
            if events.send(event).await.is_err() {
                return Ok(());
            }
        }

        loop {
            let next_deadline = pending_ready.values().min().copied();
            tokio::select! {
                frame = frame_receiver.recv() => match frame {
                    Ok(Ok(MuxFrame::Item { stream_id, value })) => {
                        match routes.get(&stream_id).cloned() {
                            Some(StreamRoute::Events) => {
                                let Ok(events_frame) = serde_json::from_value::<EventsFrame>(value) else {
                                    // 未知帧型留给未来的 DSH 版本，忽略即可。
                                    continue;
                                };
                                if let Some(meta) = added_session_meta(&events_frame) {
                                    let session_id = meta.session_id.clone();
                                    session_meta.insert(session_id.clone(), meta);
                                    if matches!(mode, WorkMode::Observe)
                                        && work.is_some()
                                        && !open_observe(
                                            &session_id,
                                            &mut routes,
                                            &mut observed,
                                            &mut pending_ready,
                                            &commands,
                                            observe_ready_timeout,
                                        )
                                        .await
                                    {
                                        return Err(ConnectError::Disconnected);
                                    }
                                }
                                let removed_session = removed_session_id(&events_frame);
                                for event in tracker.ingest(&events_frame) {
                                    let session_id = event.session_id().to_owned();
                                    let event = match event {
                                        SessionEvent::Working { .. } => {
                                            if matches!(mode, WorkMode::Observe)
                                                && work.is_some()
                                                && !open_observe(
                                                    &session_id,
                                                    &mut routes,
                                                    &mut observed,
                                                    &mut pending_ready,
                                                    &commands,
                                                    observe_ready_timeout,
                                                )
                                                .await
                                            {
                                                return Err(ConnectError::Disconnected);
                                            }
                                            if group_relay_sessions.contains(&session_id) {
                                                continue;
                                            }
                                            working_reported.insert(session_id.clone());
                                            event
                                        }
                                        SessionEvent::Done { .. } => {
                                            let is_relay = if group_relay_sessions
                                                .contains(&session_id)
                                            {
                                                true
                                            } else if self
                                                .last_turn_was_group_relay(&session_id)
                                                .await
                                            {
                                                group_relay_sessions.insert(session_id.clone());
                                                true
                                            } else {
                                                false
                                            };
                                            if is_relay {
                                                log::debug!(
                                                    "suppressing DS-Bot group relay completion for {session_id}"
                                                );
                                                // 若首轮 observe 流晚到错过了 tool/call(group_relay) 但收到了 turn/end，
                                                // 立即通知桌宠状态机清掉待判定的 1.5s 完成闸，避免误触发庆祝。
                                                if matches!(mode, WorkMode::Observe) {
                                                    if let Some(work_sender) = work {
                                                        if work_sender
                                                            .send(WorkStreamMsg::Closed {
                                                                session_id: session_id.clone(),
                                                                error: None,
                                                            })
                                                            .await
                                                            .is_err()
                                                        {
                                                            return Ok(());
                                                        }
                                                    }
                                                }
                                                if working_reported.remove(&session_id) {
                                                    SessionEvent::Removed {
                                                        session_id: session_id.clone(),
                                                    }
                                                } else {
                                                    continue;
                                                }
                                            } else {
                                                working_reported.remove(&session_id);
                                                self.with_fresh_title(event).await
                                            }
                                        }
                                        SessionEvent::Error { .. }
                                        | SessionEvent::Removed { .. } => {
                                            working_reported.remove(&session_id);
                                            self.with_fresh_title(event).await
                                        }
                                        SessionEvent::NeedsInput { .. } => {
                                            self.with_fresh_title(event).await
                                        }
                                    };
                                    if matches!(mode, WorkMode::Observe)
                                        && work.is_some()
                                        && matches!(
                                            &event,
                                            SessionEvent::NeedsInput { .. }
                                                | SessionEvent::Error { .. }
                                        )
                                        && !open_observe(
                                            &session_id,
                                            &mut routes,
                                            &mut observed,
                                            &mut pending_ready,
                                            &commands,
                                            observe_ready_timeout,
                                        )
                                        .await
                                    {
                                        return Err(ConnectError::Disconnected);
                                    }
                                    let update = if matches!(mode, WorkMode::Fallback)
                                        && work.is_some()
                                    {
                                        Some(fallback_work_update(&event, &mut fallback_seq))
                                    } else {
                                        None
                                    };
                                    if events.send(event).await.is_err() {
                                        return Ok(());
                                    }
                                    if let (Some(work_sender), Some(update)) = (work, update) {
                                        let meta = meta_for(&session_meta, &session_id);
                                        if work_sender
                                            .send(WorkStreamMsg::FallbackUpdate { meta, update })
                                            .await
                                            .is_err()
                                        {
                                            return Ok(());
                                        }
                                    }
                                }
                                if let Some(session_id) = removed_session {
                                    let notify_closed = matches!(mode, WorkMode::Observe);
                                    cancel_observe_session(
                                        &session_id,
                                        &mut routes,
                                        &mut observed,
                                        &mut pending_ready,
                                        &commands,
                                    )
                                    .await;
                                    session_meta.remove(&session_id);
                                    group_relay_sessions.remove(&session_id);
                                    working_reported.remove(&session_id);
                                    if notify_closed {
                                        if let Some(work_sender) = work {
                                            if work_sender
                                                .send(WorkStreamMsg::Closed {
                                                    session_id,
                                                    error: None,
                                                })
                                                .await
                                                .is_err()
                                            {
                                                return Ok(());
                                            }
                                        }
                                    }
                                }
                            }
                            Some(StreamRoute::Observe { session_id }) => {
                                let parsed = parse_observe_frame(value);
                                if pending_ready.contains_key(&stream_id) {
                                    match parsed {
                                        Some(ObserveFrame::Ready) => {
                                            pending_ready.remove(&stream_id);
                                            if let Some(work_sender) = work {
                                                if work_sender
                                                    .send(WorkStreamMsg::Ready { session_id })
                                                    .await
                                                    .is_err()
                                                {
                                                    return Ok(());
                                                }
                                            }
                                        }
                                        Some(ObserveFrame::Event(_)) => {
                                            let reason = format!(
                                                "session/observeEvent for {session_id} sent an event before ready"
                                            );
                                            if !start_fallback(
                                                reason,
                                                &mut routes,
                                                &mut observed,
                                                &mut pending_ready,
                                                &commands,
                                                work,
                                                &mut fallback_seq,
                                            )
                                            .await
                                            {
                                                return Ok(());
                                            }
                                            mode = WorkMode::Fallback;
                                        }
                                        None => {
                                            let reason = format!(
                                                "session/observeEvent for {session_id} sent an unreadable first frame"
                                            );
                                            if !start_fallback(
                                                reason,
                                                &mut routes,
                                                &mut observed,
                                                &mut pending_ready,
                                                &commands,
                                                work,
                                                &mut fallback_seq,
                                            )
                                            .await
                                            {
                                                return Ok(());
                                            }
                                            mode = WorkMode::Fallback;
                                        }
                                    }
                                } else {
                                    match parsed {
                                        Some(ObserveFrame::Event(event)) => {
                                            if event.event_type == "tool/call" {
                                                if crate::pet::status::is_group_relay_tool_call(
                                                    &event.data,
                                                ) {
                                                    group_relay_sessions
                                                        .insert(session_id.clone());
                                                } else {
                                                    group_relay_sessions.remove(&session_id);
                                                }
                                            } else if event.event_type == "user/message"
                                                && crate::pet::status::is_group_relay_post_message(
                                                    &event.data,
                                                )
                                            {
                                                group_relay_sessions.insert(session_id.clone());
                                            }
                                            let meta = meta_for(&session_meta, &session_id);
                                            let work_event = WorkEvent {
                                                session_id,
                                                meta,
                                                event_type: event.event_type,
                                                seq: event.seq,
                                                data: event.data,
                                            };
                                            if let Some(work_sender) = work {
                                                if work_sender
                                                    .send(WorkStreamMsg::Event(work_event))
                                                    .await
                                                    .is_err()
                                                {
                                                    return Ok(());
                                                }
                                            }
                                        }
                                        Some(ObserveFrame::Ready) => {
                                            log::debug!(
                                                "ignoring duplicate ready on observe stream {stream_id}"
                                            );
                                        }
                                        None => {
                                            log::debug!(
                                                "ignoring unreadable frame on observe stream {stream_id}"
                                            );
                                        }
                                    }
                                }
                            }
                            None => {
                                log::debug!("ignoring item for unknown mux stream {stream_id}");
                            }
                        }
                    }
                    Ok(Ok(MuxFrame::Error { stream_id, error })) => {
                        match routes.get(&stream_id).cloned() {
                            Some(StreamRoute::Events) => {
                                return Err(ConnectError::Rejected {
                                    code: error.code,
                                    message: error.message,
                                });
                            }
                            Some(StreamRoute::Observe { session_id }) => {
                                routes.remove(&stream_id);
                                observed.remove(&session_id);
                                pending_ready.remove(&stream_id);
                                let detail = format!("{}: {}", error.code, error.message);
                                if let Some(work_sender) = work {
                                    if work_sender
                                        .send(WorkStreamMsg::Closed {
                                            session_id: session_id.clone(),
                                            error: Some(detail.clone()),
                                        })
                                        .await
                                        .is_err()
                                    {
                                        return Ok(());
                                    }
                                }
                                if matches!(mode, WorkMode::Observe) {
                                    let reason = format!(
                                        "session/observeEvent failed for {session_id}: {detail}"
                                    );
                                    if !start_fallback(
                                        reason,
                                        &mut routes,
                                        &mut observed,
                                        &mut pending_ready,
                                        &commands,
                                        work,
                                        &mut fallback_seq,
                                    )
                                    .await
                                    {
                                        return Ok(());
                                    }
                                    mode = WorkMode::Fallback;
                                }
                            }
                            None => {
                                log::debug!(
                                    "ignoring error for unknown mux stream {stream_id}: {}",
                                    error.message
                                );
                            }
                        }
                    }
                    Ok(Ok(MuxFrame::End { stream_id })) => match routes.remove(&stream_id) {
                        Some(StreamRoute::Events) => return Err(ConnectError::Disconnected),
                        Some(StreamRoute::Observe { session_id }) => {
                            observed.remove(&session_id);
                            pending_ready.remove(&stream_id);
                            if let Some(work_sender) = work {
                                if work_sender
                                    .send(WorkStreamMsg::Closed {
                                        session_id,
                                        error: None,
                                    })
                                    .await
                                    .is_err()
                                {
                                    return Ok(());
                                }
                            }
                        }
                        None => {
                            log::debug!("ignoring end for unknown mux stream {stream_id}");
                        }
                    },
                    Ok(Err(error)) => return Err(error),
                    Err(_) => return Err(ConnectError::Disconnected),
                },
                _ = wait_for_deadline(next_deadline) => {
                    let now = tokio::time::Instant::now();
                    let expired = pending_ready
                        .iter()
                        .find(|(_, deadline)| **deadline <= now)
                        .map(|(stream_id, _)| stream_id.clone());
                    if let Some(stream_id) = expired {
                        let session_id = match routes.get(&stream_id) {
                            Some(StreamRoute::Observe { session_id }) => session_id.clone(),
                            _ => stream_id.clone(),
                        };
                        let reason =
                            format!("session/observeEvent ready timeout for {session_id}");
                        if !start_fallback(
                            reason,
                            &mut routes,
                            &mut observed,
                            &mut pending_ready,
                            &commands,
                            work,
                            &mut fallback_seq,
                        )
                        .await
                        {
                            return Ok(());
                        }
                        mode = WorkMode::Fallback;
                    }
                }
            }
        }
    }

    /// 标题不随事件推送，展示前再读一次最新投影。
    async fn with_fresh_title(&self, event: SessionEvent) -> SessionEvent {
        if matches!(
            event,
            SessionEvent::Working { .. } | SessionEvent::Removed { .. }
        ) {
            return event;
        }
        let session_id = event.session_id().to_owned();
        match self.session_title(&session_id).await {
            Ok(Some(title)) => event.with_title(title),
            _ => event,
        }
    }

    /// 查询该会话刚刚结束的回合是否为 DS-Bot 群聊中继回合（`group_relay`）；
    /// 接口缺失或读取失败一律按 `false` 放行，兼容旧版 DSH。
    async fn last_turn_was_group_relay(&self, session_id: &str) -> bool {
        #[derive(Deserialize)]
        struct EventsPage {
            #[serde(default)]
            records: Vec<Value>,
        }
        let page: Result<EventsPage, _> = self
            .rpc(
                "session/events",
                json!({
                    "request": {
                        "address": { "kind": "session", "sessionId": session_id },
                        "maxMessages": 6,
                    }
                }),
            )
            .await;
        match page {
            Ok(page) => crate::pet::status::is_group_relay_turn_records(&page.records),
            Err(_) => false,
        }
    }

    async fn session_title(&self, session_id: &str) -> Result<Option<String>, ConnectError> {
        #[derive(Deserialize)]
        struct Projections {
            values: Value,
        }
        let projections: Option<Projections> = self
            .rpc(
                "session/projections",
                json!({ "request": { "sessionId": session_id } }),
            )
            .await?;
        Ok(projections.and_then(|projections| {
            projections
                .values
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }))
    }
}

/// TUI 原生 DSH 模式使用的 mux 事件；原始 JSON 值透传，由 TUI 状态机解析业务字段。
#[derive(Debug)]
pub enum NativeMuxEvent {
    /// `$events` 流的一帧（ready / emit / waterfall / cancel）。
    Events(Value),
    /// `workspace/follow` 流的一帧（baseline / replace / upsert / remove / order ...）。
    Workspace(Value),
    /// 当前 follow 会话的一帧（snapshot / event / assistant-stream）。
    Follow { session_id: String, value: Value },
    /// follow 流结束或出错；主动切换会话时的取消不发此事件。
    FollowEnded {
        session_id: String,
        error: Option<String>,
    },
}

#[derive(Debug)]
pub enum NativeMuxCommand {
    OpenFollow { session_id: String },
    CloseFollow,
}

impl DshClient {
    pub fn base(&self) -> &Url {
        &self.base
    }

    /// `$events/result`：回应 Host 经 `$events` 推下来的 approval / user-question waterfall。
    pub async fn events_result(
        &self,
        client_id: &str,
        event_id: &str,
        outcome: Value,
    ) -> Result<(), ConnectError> {
        let _: Value = self
            .rpc(
                "$events/result",
                json!({
                    "clientId": client_id,
                    "eventId": event_id,
                    "outcome": outcome,
                }),
            )
            .await?;
        Ok(())
    }

    /// 原生模式 mux：同时保持 `$events`、`workspace/follow` 与当前会话的 `session/follow`。
    /// `session/follow` 由 `commands` 动态切换；mux 断开返回错误，由桥重连。
    pub async fn run_native_mux(
        &self,
        events: &Sender<NativeMuxEvent>,
        commands: &Receiver<NativeMuxCommand>,
    ) -> Result<(), ConnectError> {
        let mut request = mux_url(&self.base)
            .as_str()
            .into_client_request()
            .map_err(|error| {
                ConnectError::Diagnostic(format!("cannot build mux request target: {error}"))
            })?;
        let cookie = HeaderValue::from_str(&self.cookie.header_value()).map_err(|_| {
            ConnectError::Diagnostic("the session cookie is not a valid header value".to_owned())
        })?;
        request.headers_mut().insert("Cookie", cookie);
        let (sink, stream) = connect_mux(request, WS_CONNECT_TIMEOUT).await?.split();
        let (mux_tx, mux_rx) = async_channel::unbounded::<MuxCommand>();
        let _writer = AbortOnDrop(tokio::spawn(write_mux_commands(sink, mux_rx)));
        let (frame_tx, frame_rx) = async_channel::unbounded::<Result<MuxFrame, ConnectError>>();
        let _reader = AbortOnDrop(tokio::spawn(read_mux_frames(stream, frame_tx)));

        #[derive(Clone)]
        enum NativeRoute {
            Events,
            Workspace,
            Follow(String),
        }
        let mut routes: HashMap<String, NativeRoute> = HashMap::new();
        let events_stream = request_id("events");
        routes.insert(events_stream.clone(), NativeRoute::Events);
        let workspace_stream = request_id("workspace");
        routes.insert(workspace_stream.clone(), NativeRoute::Workspace);
        for (stream_id, endpoint) in [
            (events_stream, "$events"),
            (workspace_stream, "workspace/follow"),
        ] {
            mux_tx
                .send(MuxCommand::Open {
                    stream_id,
                    endpoint,
                    args: json!({}),
                })
                .await
                .map_err(|_| ConnectError::Disconnected)?;
        }
        let mut follow: Option<(String, String)> = None;
        loop {
            tokio::select! {
                frame = frame_rx.recv() => match frame {
                    Ok(Ok(MuxFrame::Item { stream_id, value })) => {
                        match routes.get(&stream_id).cloned() {
                            Some(NativeRoute::Events) => {
                                if events.send(NativeMuxEvent::Events(value)).await.is_err() {
                                    return Ok(());
                                }
                            }
                            Some(NativeRoute::Workspace) => {
                                if events.send(NativeMuxEvent::Workspace(value)).await.is_err() {
                                    return Ok(());
                                }
                            }
                            Some(NativeRoute::Follow(session_id)) => {
                                if events.send(NativeMuxEvent::Follow { session_id, value }).await.is_err() {
                                    return Ok(());
                                }
                            }
                            None => {}
                        }
                    }
                    Ok(Ok(MuxFrame::Error { stream_id, error })) => {
                        let message = format!("{}: {}", error.code, error.message);
                        match routes.remove(&stream_id) {
                            Some(NativeRoute::Follow(session_id)) => {
                                if follow.as_ref().is_some_and(|(id, _)| id == &stream_id) {
                                    follow = None;
                                }
                                let _ = events
                                    .send(NativeMuxEvent::FollowEnded {
                                        session_id,
                                        error: Some(message),
                                    })
                                    .await;
                            }
                            Some(_) => {
                                return Err(ConnectError::Rejected {
                                    code: error.code,
                                    message: error.message,
                                });
                            }
                            None => {}
                        }
                    }
                    Ok(Ok(MuxFrame::End { stream_id })) => {
                        match routes.remove(&stream_id) {
                            Some(NativeRoute::Follow(session_id)) => {
                                if follow.as_ref().is_some_and(|(id, _)| id == &stream_id) {
                                    follow = None;
                                }
                                let _ = events
                                    .send(NativeMuxEvent::FollowEnded {
                                        session_id,
                                        error: None,
                                    })
                                    .await;
                            }
                            Some(_) => return Err(ConnectError::Disconnected),
                            None => {}
                        }
                    }
                    Ok(Err(error)) => return Err(error),
                    Err(_) => return Err(ConnectError::Disconnected),
                },
                command = commands.recv() => match command {
                    Ok(NativeMuxCommand::OpenFollow { session_id }) => {
                        if let Some((old_stream, _)) = follow.take() {
                            routes.remove(&old_stream);
                            let _ = mux_tx.send(MuxCommand::Cancel { stream_id: old_stream }).await;
                        }
                        let stream_id = request_id("follow");
                        routes.insert(stream_id.clone(), NativeRoute::Follow(session_id.clone()));
                        follow = Some((stream_id.clone(), session_id.clone()));
                        let args = json!({
                            "request": {
                                "address": { "kind": "session", "sessionId": session_id },
                                "assistantStream": true,
                                "maxMessages": 100
                            }
                        });
                        if mux_tx
                            .send(MuxCommand::Open {
                                stream_id,
                                endpoint: "session/follow",
                                args,
                            })
                            .await
                            .is_err()
                        {
                            return Err(ConnectError::Disconnected);
                        }
                    }
                    Ok(NativeMuxCommand::CloseFollow) => {
                        if let Some((old_stream, _)) = follow.take() {
                            routes.remove(&old_stream);
                            let _ = mux_tx.send(MuxCommand::Cancel { stream_id: old_stream }).await;
                        }
                    }
                    Err(_) => return Ok(()),
                }
            }
        }
    }
}

type MuxStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// 订阅结束时一并停掉读任务，避免留下仍收心跳的 socket。
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// 只读、只解析 WebSocket 帧；这里绝不等待 HTTP RPC，Ping/Pong 因此不会被标题查询饿死。
async fn read_mux_frames(
    mut stream: futures_util::stream::SplitStream<MuxStream>,
    frames: Sender<Result<MuxFrame, ConnectError>>,
) {
    loop {
        let parsed = match stream.next().await {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<MuxFrame>(&text) {
                Ok(frame) => Ok(frame),
                Err(_) => continue,
            },
            // tungstenite 自动回 Pong，但必须在读循环里持续 poll 才会发生。
            Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
            Some(Ok(_)) | None | Some(Err(_)) => Err(ConnectError::Disconnected),
        };
        let terminal = parsed.is_err();
        if frames.send(parsed).await.is_err() || terminal {
            return;
        }
    }
}

/// 独占 mux 写端：把主循环发来的 open/cancel 命令序列化成严格键帧。
async fn write_mux_commands(
    mut sink: futures_util::stream::SplitSink<MuxStream, Message>,
    commands: Receiver<MuxCommand>,
) {
    while let Ok(command) = commands.recv().await {
        let frame = match command {
            MuxCommand::Open {
                stream_id,
                endpoint,
                args,
            } => json!({
                "type": "open",
                "streamId": stream_id,
                "endpoint": endpoint,
                "payload": { "args": args },
            }),
            MuxCommand::Cancel { stream_id } => json!({
                "type": "cancel",
                "streamId": stream_id,
            }),
        };
        if sink.send(Message::text(frame.to_string())).await.is_err() {
            break;
        }
    }
}

/// mux 写端命令。
enum MuxCommand {
    Open {
        stream_id: String,
        endpoint: &'static str,
        /// 传给远端方法的 `args` 对象；写端包成 `payload: { args }`。
        args: Value,
    },
    Cancel {
        stream_id: String,
    },
}

/// 当前连接上各 mux 流的业务归属。
#[derive(Clone, Debug, PartialEq)]
enum StreamRoute {
    Events,
    Observe { session_id: String },
}

/// 工作状态协议模式：无 work 通道时只跑 `$events`；否则先尝试 observe，失败后全局回退。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkMode {
    Inactive,
    Observe,
    Fallback,
}

/// 为会话打开一条 `session/observeEvent` 流；已打开过则直接返回 true。
async fn open_observe(
    session_id: &str,
    routes: &mut HashMap<String, StreamRoute>,
    observed: &mut HashSet<String>,
    pending_ready: &mut HashMap<String, tokio::time::Instant>,
    commands: &Sender<MuxCommand>,
    ready_timeout: Duration,
) -> bool {
    if !observed.insert(session_id.to_owned()) {
        return true;
    }
    let stream_id = request_id("observe");
    routes.insert(
        stream_id.clone(),
        StreamRoute::Observe {
            session_id: session_id.to_owned(),
        },
    );
    pending_ready.insert(
        stream_id.clone(),
        tokio::time::Instant::now() + ready_timeout,
    );
    log::debug!(
        "opening {OBSERVE_ENDPOINT} stream {stream_id} for {session_id} ({} active)",
        observed.len()
    );
    if observed.len() == OBSERVE_STREAM_WARN_THRESHOLD + 1 {
        log::warn!(
            "more than {OBSERVE_STREAM_WARN_THRESHOLD} session/observeEvent streams open; a large history may be expensive"
        );
    }
    commands
        .send(MuxCommand::Open {
            stream_id,
            endpoint: OBSERVE_ENDPOINT,
            args: observe_request_args(session_id),
        })
        .await
        .is_ok()
}

/// 取消某会话的 observe 流并清理路由（`api-session/removed`）。
async fn cancel_observe_session(
    session_id: &str,
    routes: &mut HashMap<String, StreamRoute>,
    observed: &mut HashSet<String>,
    pending_ready: &mut HashMap<String, tokio::time::Instant>,
    commands: &Sender<MuxCommand>,
) {
    observed.remove(session_id);
    let stream_ids: Vec<String> = routes
        .iter()
        .filter_map(|(stream_id, route)| match route {
            StreamRoute::Observe { session_id: id } if id == session_id => Some(stream_id.clone()),
            _ => None,
        })
        .collect();
    for stream_id in stream_ids {
        routes.remove(&stream_id);
        pending_ready.remove(&stream_id);
        let _ = commands.send(MuxCommand::Cancel { stream_id }).await;
    }
}

/// 全局切入四态回退：取消并移除所有 observe 流、重置 seq，向 UI 发一次 `Fallback`。
/// 返回 false 表示 work 通道已关闭（订阅应优雅结束）。
async fn start_fallback(
    reason: String,
    routes: &mut HashMap<String, StreamRoute>,
    observed: &mut HashSet<String>,
    pending_ready: &mut HashMap<String, tokio::time::Instant>,
    commands: &Sender<MuxCommand>,
    work: Option<&Sender<WorkStreamMsg>>,
    fallback_seq: &mut u64,
) -> bool {
    let observe_streams: Vec<String> = routes
        .iter()
        .filter(|(_, route)| matches!(route, StreamRoute::Observe { .. }))
        .map(|(stream_id, _)| stream_id.clone())
        .collect();
    routes.retain(|_, route| matches!(route, StreamRoute::Events));
    observed.clear();
    pending_ready.clear();
    *fallback_seq = 0;
    for stream_id in observe_streams {
        let _ = commands.send(MuxCommand::Cancel { stream_id }).await;
    }
    match work {
        Some(sender) => sender
            .send(WorkStreamMsg::Fallback { reason })
            .await
            .is_ok(),
        None => true,
    }
}

/// 等到最近的 observe 首帧超时点；没有待就绪流时永不唤醒。
async fn wait_for_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

fn meta_for(session_meta: &HashMap<String, SessionMeta>, session_id: &str) -> SessionMeta {
    session_meta
        .get(session_id)
        .cloned()
        .unwrap_or_else(|| SessionMeta {
            session_id: session_id.to_owned(),
            origin: None,
            delegation_depth: None,
        })
}

fn added_session_meta(frame: &EventsFrame) -> Option<SessionMeta> {
    let EventsFrame::Emit { event, args } = frame else {
        return None;
    };
    if event != "api-session/added" {
        return None;
    }
    let summary = args.first()?;
    let session_id = string_field(&summary["sessionId"])?;
    Some(SessionMeta {
        session_id,
        origin: string_field(&summary["origin"]),
        delegation_depth: None,
    })
}

fn removed_session_id(frame: &EventsFrame) -> Option<String> {
    match frame {
        EventsFrame::Emit { event, args } if event == "api-session/removed" => {
            args.first().and_then(Value::as_str).map(str::to_owned)
        }
        _ => None,
    }
}

/// observe 流上 `item.value` 的两种已知帧：`ready` 或 `event`。
#[derive(Debug)]
enum ObserveFrame {
    Ready,
    Event(SessionWireEvent),
}

#[derive(Debug, Deserialize)]
struct SessionWireEvent {
    #[serde(rename = "type")]
    event_type: String,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    data: Value,
}

/// 先按 `type` 匹配；未知帧型/解析失败返回 `None`，由调用处决定忽略或触发回退。
fn parse_observe_frame(value: Value) -> Option<ObserveFrame> {
    match value.get("type")?.as_str()? {
        "ready" => Some(ObserveFrame::Ready),
        "event" => {
            let event = value.get("event")?.clone();
            serde_json::from_value::<SessionWireEvent>(event)
                .ok()
                .map(ObserveFrame::Event)
        }
        _ => None,
    }
}

async fn connect_mux(
    request: tokio_tungstenite::tungstenite::handshake::client::Request,
    timeout: Duration,
) -> Result<MuxStream, ConnectError> {
    match tokio::time::timeout(timeout, tokio_tungstenite::connect_async(request)).await {
        Ok(Ok((socket, _response))) => Ok(socket),
        Ok(Err(error)) => Err(map_websocket_error(error)),
        Err(_) => Err(ConnectError::Unreachable),
    }
}

fn map_websocket_error(error: tokio_tungstenite::tungstenite::Error) -> ConnectError {
    match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => match response.status().as_u16() {
            401 => ConnectError::Unauthorized,
            403 => ConnectError::Forbidden,
            status => {
                ConnectError::Diagnostic(format!("event stream upgrade returned HTTP {status}"))
            }
        },
        _ => ConnectError::Unreachable,
    }
}

fn mux_url(base: &Url) -> Url {
    let mut url = base
        .join("api/remote.mux")
        .expect("the base URL ends with a slash");
    url.set_scheme(if base.scheme() == "https" {
        "wss"
    } else {
        "ws"
    })
    .expect("ws is a special scheme");
    url
}

/// DSH 的提示词没有本机路径附件，拖入的文件以文本形式列出绝对路径。
pub fn compose_prompt(prompt: &str, paths: &[PathBuf]) -> String {
    let mut text = prompt.trim().to_owned();
    if !paths.is_empty() {
        text.push_str(&i18n::t("mw.prompt.attached_header"));
        let prefix = i18n::t("mw.prompt.file_prefix");
        for path in paths {
            text.push_str(&prefix);
            text.push_str(&path.display().to_string());
            text.push('\n');
        }
        text.pop();
    }
    text
}

fn decode_response(status: u16, text: &str, rpc_id: &str) -> Result<Value, ConnectError> {
    match status {
        401 => return Err(ConnectError::Unauthorized),
        403 => return Err(ConnectError::Forbidden),
        200..=299 => {}
        _ => {
            return Err(ConnectError::Protocol(ProtocolDetail::HttpStatus {
                status,
                body: text.chars().take(120).collect::<String>(),
            }))
        }
    }
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "rpcId")]
        rpc_id: String,
        result: Value,
    }
    let envelope: Envelope = serde_json::from_str(text)
        .map_err(|_| ConnectError::Protocol(ProtocolDetail::NotEnvelope))?;
    if envelope.rpc_id != rpc_id {
        return Err(ConnectError::Protocol(ProtocolDetail::RpcIdMismatch));
    }
    let result = envelope.result;
    match result.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(result.get("value").cloned().unwrap_or(Value::Null)),
        Some(false) => Err(ConnectError::Rejected {
            code: string_field(&result["error"]["code"]).unwrap_or_default(),
            message: string_field(&result["error"]["message"]).unwrap_or_default(),
        }),
        _ => Err(ConnectError::Protocol(ProtocolDetail::MissingOk)),
    }
}

fn string_field(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn request_id(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static START: OnceLock<u128> = OnceLock::new();
    let start = *START.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    });
    format!(
        "{prefix}-{start}-{}",
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// mux 的下行帧；`streamId` 决定路由，业务内容在 `item.value`。
#[derive(Deserialize)]
#[serde(rename_all = "lowercase", tag = "type")]
enum MuxFrame {
    Item {
        #[serde(rename = "streamId")]
        stream_id: String,
        value: Value,
    },
    Error {
        #[serde(rename = "streamId")]
        stream_id: String,
        error: FrameError,
    },
    End {
        #[serde(rename = "streamId")]
        stream_id: String,
    },
}

#[derive(Deserialize)]
struct FrameError {
    code: String,
    message: String,
}

/// 连接桥对外报告的状态。
#[derive(Debug)]
pub enum BridgeStatus {
    /// 第 `attempt` 次重试（1..=5）前的等待中；0 表示初次尝试。
    Connecting {
        attempt: usize,
    },
    Connected,
    /// 读不到凭据或会话失效：不再重试，等用户安装插件、重启 dsh web 或手动提供启动行。
    NeedsSetup(ConnectError),
    Failed(ConnectError),
}

/// 连接桥推给 UI 线程的全部消息。
#[derive(Debug)]
pub enum BridgeEvent {
    Status(BridgeStatus),
    Session(SessionEvent),
    PromptSubmitted { session_id: String },
    PromptFailed { error: LocalizedMessage },
    // 工作状态协议消息（observe / fallback 回退），由 `PetWorld` 消费。
    Work(WorkStreamMsg),
}

/// 快捷输入如何对接 DS-Bot：未绑定、可用，或绑定配置有误。
/// 有误时明确报错，不静默回退到原生会话。
#[derive(Clone, Debug, PartialEq)]
pub enum DsBotRouting {
    Off,
    Ready {
        endpoint: crate::ds_bot::DsBotEndpoint,
        bot_id: String,
    },
    Misconfigured(crate::ds_bot::DsBotBindingError),
}

/// 快捷输入的会话绑定策略：由调用侧（UI）传入配置值，桥内不读配置文件。
#[derive(Clone, Debug)]
pub struct PromptRouting {
    /// 新建会话时的默认工作目录（空串表示不指定）。
    pub default_cwd: String,
    /// 绑定会话在多久无活动后自动新建（秒）；0 表示始终新建。
    pub auto_new_session_secs: u64,
    /// 绑定的 DS-Bot 端点与 bot id；Ready 时快捷输入全部交给 DS-Bot，上下文由插件管理。
    pub ds_bot: DsBotRouting,
}

impl Default for PromptRouting {
    fn default() -> Self {
        Self {
            default_cwd: String::new(),
            auto_new_session_secs: 3600,
            ds_bot: DsBotRouting::Off,
        }
    }
}

/// UI 线程发给连接桥的命令。
#[derive(Debug)]
pub enum BridgeCommand {
    QuickPrompt {
        prompt: String,
        paths: Vec<PathBuf>,
    },
    /// 放弃当前绑定会话，下一条快捷输入将新建会话。
    NewChatSession,
    /// 配置热重载后更新路由（默认工作目录、新会话间隔与 DS-Bot 绑定）。
    UpdateRouting(PromptRouting),
    /// 5 次重试都失败后由「立即重试」触发：清零计数从头再来。
    Retry,
}

/// 维持与 DSH 的连接：初次立即尝试，失败后按 5/10/15/20/25 秒重试 5 次；事件流断开就
/// 重新开始。命令通道关闭（应用退出）即返回。
pub async fn run_bridge(
    configured_base: Url,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
) {
    run_bridge_with_routing(configured_base, events, commands, PromptRouting::default()).await
}

/// 同 [`run_bridge`]，但显式指定快捷输入的会话路由策略。
pub async fn run_bridge_with_routing(
    configured_base: Url,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
    routing: PromptRouting,
) {
    run_bridge_with_wait(configured_base, None, events, commands, routing, |delay| {
        tokio::time::sleep(delay)
    })
    .await
}

/// `paths` 为 `None` 时每次重新解析应用配置目录下的默认位置。
async fn run_bridge_with_wait<S, SleepFuture>(
    configured_base: Url,
    paths: Option<&CredentialPaths>,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
    mut routing: PromptRouting,
    sleep: S,
) where
    S: Fn(Duration) -> SleepFuture + Send + Sync + 'static,
    SleepFuture: std::future::Future<Output = ()> + Send + 'static,
{
    loop {
        let client = match establish_connection(&configured_base, paths, &events, &sleep).await {
            Ok(client) => client,
            Err(error) => {
                let status = if needs_setup(&error) {
                    log::info!("dsh web needs credential setup: {error}");
                    BridgeStatus::NeedsSetup(error)
                } else {
                    log::warn!("giving up on dsh web for now: {error}");
                    BridgeStatus::Failed(error)
                };
                let _ = events.send(BridgeEvent::Status(status)).await;
                match wait_for_retry(&commands, &events, &mut routing).await {
                    true => continue,
                    false => return,
                }
            }
        };
        log::info!("connected to dsh web");
        let _ = events
            .send(BridgeEvent::Status(BridgeStatus::Connected))
            .await;
        if serve(&client, &events, &commands, &mut routing).await {
            return;
        }
        log::info!("the event stream ended; reconnecting");
    }
}

/// 初次立即尝试；失败后进入 5 次线性退避，每次重试前重新读取磁盘上的凭据。
async fn establish_connection<S, SleepFuture>(
    configured_base: &Url,
    paths: Option<&CredentialPaths>,
    events: &Sender<BridgeEvent>,
    sleep: &S,
) -> Result<DshClient, ConnectError>
where
    S: Fn(Duration) -> SleepFuture + Send + Sync,
    SleepFuture: std::future::Future<Output = ()> + Send,
{
    let _ = events
        .send(BridgeEvent::Status(BridgeStatus::Connecting { attempt: 0 }))
        .await;
    let mut attempt = 0;
    let wait = |delay: Duration| {
        attempt += 1;
        let number = attempt;
        let events = events.clone();
        let sleeping = sleep(delay);
        async move {
            let _ = events
                .send(BridgeEvent::Status(BridgeStatus::Connecting {
                    attempt: number,
                }))
                .await;
            sleeping.await;
        }
    };
    let reload = || {
        // 配置目录不可用与读不出凭据同样进入重试，并如实报告原因。
        match paths {
            Some(paths) => Ok(paths.clone()),
            None => CredentialPaths::resolve(),
        }
        .and_then(|paths| Credentials::load(&paths, configured_base.clone()))
    };
    connect_with_retries(
        reload,
        |credentials| async move { connect(&credentials).await },
        wait,
        |failure| match failure {
            RetryFailure::CredentialLoad(error) | RetryFailure::Connection(error) => {
                needs_setup(error)
            }
        },
    )
    .await
    .map_err(|failure| {
        log::info!("dsh web is not reachable yet: {failure}");
        match failure {
            RetryFailure::CredentialLoad(error) | RetryFailure::Connection(error) => error,
        }
    })
}

#[cfg(all(test, unix))]
async fn run_bridge_with_sleep_routing(
    configured_base: Url,
    paths: CredentialPaths,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
    routing: PromptRouting,
    sleep: impl Fn(Duration) + Send + Sync + 'static,
) {
    let sleep = std::sync::Arc::new(sleep);
    run_bridge_with_wait(
        configured_base,
        Some(&paths),
        events,
        commands,
        routing,
        move |delay| {
            let sleep = sleep.clone();
            async move { sleep(delay) }
        },
    )
    .await
}

#[cfg(all(test, unix))]
async fn run_bridge_with_sleep(
    configured_base: Url,
    paths: CredentialPaths,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
    sleep: impl Fn(Duration) + Send + Sync + 'static,
) {
    run_bridge_with_sleep_routing(
        configured_base,
        paths,
        events,
        commands,
        PromptRouting::default(),
        sleep,
    )
    .await
}

/// 失败后只有「立即重试」能重新开始，期间收到的其他命令如实回执。
/// 返回 false 表示命令通道已关闭。
async fn wait_for_retry(
    commands: &Receiver<BridgeCommand>,
    events: &Sender<BridgeEvent>,
    routing: &mut PromptRouting,
) -> bool {
    loop {
        match commands.recv().await {
            Ok(BridgeCommand::Retry) => return true,
            Ok(BridgeCommand::NewChatSession) => {
                // 未连接时无会话可清；忽略即可。
            }
            Ok(BridgeCommand::UpdateRouting(next)) => {
                *routing = next;
            }
            Ok(BridgeCommand::QuickPrompt { .. }) => {
                let _ = events
                    .send(BridgeEvent::PromptFailed {
                        error: LocalizedMessage::new("mw.connect.not_connected"),
                    })
                    .await;
            }
            Err(_) => return false,
        }
    }
}

/// 已连接时转发会话事件并执行命令。返回 true 表示命令通道已关闭，
/// false 表示事件流断开、需要重连。
async fn serve(
    client: &DshClient,
    events: &Sender<BridgeEvent>,
    commands: &Receiver<BridgeCommand>,
    routing: &mut PromptRouting,
) -> bool {
    let (session_events, session_receiver) = async_channel::unbounded();
    let (work_messages, work_receiver) = async_channel::unbounded::<WorkStreamMsg>();
    let mut subscriber = tokio::spawn({
        let client = client.clone();
        async move {
            client
                .subscribe_with_work(&session_events, Some(&work_messages))
                .await
        }
    });
    let mut bound_session: Option<String> = None;
    // 绑定会话最近一次“完成/空闲”的时刻；只在会话跑完时更新，用于“完成多久后自动新会话”。
    let mut completed_at: Option<std::time::Instant> = None;
    loop {
        tokio::select! {
            event = session_receiver.recv() => match event {
                Ok(event) => {
                    log::debug!("session event: {event:?}");
                    let bound = bound_session.as_deref();
                    let finished = match &event {
                        SessionEvent::Done { session_id, .. } | SessionEvent::Error { session_id, .. } => {
                            bound == Some(session_id.as_str())
                        }
                        _ => false,
                    };
                    if finished {
                        completed_at = Some(std::time::Instant::now());
                    }
                    if events.send(BridgeEvent::Session(event)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            },
            message = work_receiver.recv() => match message {
                Ok(message) => {
                    if events.send(BridgeEvent::Work(message)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            },
            _ = &mut subscriber => break,
            command = commands.recv() => match command {
                Ok(BridgeCommand::NewChatSession) => {
                    bound_session = None;
                    completed_at = None;
                    log::info!("pet chat: bound session cleared (next prompt will start a new session)");
                }
                Ok(BridgeCommand::UpdateRouting(next)) => {
                    let ds_bot_changed = routing.ds_bot != next.ds_bot;
                    *routing = next;
                    if ds_bot_changed {
                        bound_session = None;
                        completed_at = None;
                    }
                    log::info!("prompt routing updated (ds_bot_changed={ds_bot_changed})");
                }
                Ok(BridgeCommand::QuickPrompt { prompt, paths }) => {
                    // 绑定 DS-Bot 时上下文全交给插件：直接发到 bot，不维护会话/超时。
                    match routing.ds_bot.clone() {
                        DsBotRouting::Ready { endpoint, bot_id } => {
                            let http = reqwest::Client::new();
                            let text = compose_prompt(&prompt, &paths);
                            match crate::ds_bot::send_message(&http, &endpoint, &bot_id, &text).await {
                                Ok(_) => {
                                    log::info!("prompt submitted to DS-Bot {bot_id}");
                                    let _ = events
                                        .send(BridgeEvent::PromptSubmitted {
                                            session_id: format!("ds-bot:{bot_id}"),
                                        })
                                        .await;
                                }
                                Err(detail) => {
                                    log::warn!("DS-Bot prompt rejected: {detail}");
                                    let _ = events
                                        .send(BridgeEvent::PromptFailed {
                                            error: LocalizedMessage::new("mw.dsbot.send_failed")
                                                .text("detail", detail),
                                        })
                                        .await;
                                }
                            }
                            continue;
                        }
                        DsBotRouting::Misconfigured(error) => {
                            log::warn!("DS-Bot binding is not usable: {error:?}");
                            let error = match error {
                                crate::ds_bot::DsBotBindingError::EndpointMissing => {
                                    LocalizedMessage::new("mw.dsbot.endpoint_missing")
                                }
                                crate::ds_bot::DsBotBindingError::EndpointInvalid => {
                                    LocalizedMessage::new("mw.dsbot.endpoint_invalid")
                                }
                                crate::ds_bot::DsBotBindingError::TokenMissing => {
                                    LocalizedMessage::new("mw.dsbot.token_missing")
                                }
                            };
                            let _ = events
                                .send(BridgeEvent::PromptFailed { error })
                                .await;
                            continue;
                        }
                        DsBotRouting::Off => {}
                    }
                    // 只有在「绑定会话已完成且超过 auto_new_session_secs」时才新建；
                    // 会话还在跑（无 completed_at）时继续插话，符合同一对话内追加的语义。
                    let timeout = routing.auto_new_session_secs;
                    let expired = timeout > 0
                        && completed_at.is_some_and(|at| {
                            at.elapsed() >= std::time::Duration::from_secs(timeout)
                        });
                    if expired {
                        bound_session = None;
                        completed_at = None;
                    }
                    let result = if let Some(session_id) = bound_session.as_deref() {
                        match client.send_to_session(session_id, &prompt, &paths).await {
                            Ok(()) => Ok(session_id.to_owned()),
                            Err(_) => {
                                // 绑定会话失效则回退为新建一次。
                                bound_session = None;
                                completed_at = None;
                                client.start_session_with_cwd(&prompt, &paths, Some(&routing.default_cwd)).await
                            }
                        }
                    } else {
                        client.start_session_with_cwd(&prompt, &paths, Some(&routing.default_cwd)).await
                    };
                    match result {
                        Ok(session_id) => {
                            log::info!("prompt submitted to session {session_id}");
                            bound_session = Some(session_id.clone());
                            completed_at = None;
                            let _ = events
                                .send(BridgeEvent::PromptSubmitted { session_id })
                                .await;
                        }
                        Err(error) => {
                            log::warn!("prompt rejected: {error}");
                            let _ = events
                                .send(BridgeEvent::PromptFailed {
                                    error: error.localize(),
                                })
                                .await;
                        }
                    }
                }
                // 「立即重试」在已经连上时意味着从头再来：重读凭据、重新连接，页面随之重新挂载。
                Ok(BridgeCommand::Retry) => break,
                Err(_) => {
                    subscriber.abort();
                    return true;
                }
            },
        }
    }
    subscriber.abort();
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::{
        compose_prompt, connect, decode_response, fallback_work_update, observe_open_args,
        parse_observe_frame, run_bridge_with_sleep, run_bridge_with_sleep_routing, BridgeCommand,
        BridgeEvent, BridgeStatus, ConnectError, CredentialPaths, Credentials, DsBotRouting,
        FallbackUpdate, ObserveFrame, PromptRouting, ProtocolDetail, SessionEvent, SessionMeta,
        WorkEvent, WorkStreamMsg,
    };
    use crate::pet::status::WorkState;
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use std::collections::HashSet;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
    use tokio::sync::Mutex as AsyncMutex;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;

    /// 真实 dsh web 的最小替身：启动行登录交换、`session/*` RPC 与 `$events` 流。
    struct MockDsh {
        base: url::Url,
        state: Arc<MockState>,
        frames: UnboundedSender<MockPush>,
    }

    /// mock 推向 mux 的东西：按流路由的业务帧、error/end 帧，或 WebSocket Ping。
    enum MockPush {
        /// `stream_id` 为空串时发往当前 `$events` 流（保持旧测试的 `push` 用法）。
        Item {
            stream_id: String,
            value: Value,
        },
        Error {
            stream_id: String,
            code: String,
            message: String,
        },
        End {
            stream_id: String,
        },
        Ping,
    }

    /// mock 收到的一次 `open` 记录（含精确 payload 供测试断言）。
    #[derive(Clone, Debug)]
    struct MockOpen {
        stream_id: String,
        endpoint: String,
        payload: Value,
    }

    struct MockState {
        launch_token: Mutex<String>,
        /// 与真实 DSH 一样，按本实例的 host:port 给会话 cookie 命名。
        cookie_name: String,
        valid_cookies: Mutex<HashSet<String>>,
        calls: Mutex<Vec<(String, Value)>>,
        frames: AsyncMutex<UnboundedReceiver<MockPush>>,
        sessions: Mutex<Vec<Value>>,
        session_events: Mutex<std::collections::HashMap<String, Vec<Value>>>,
        projections_delay: Mutex<Duration>,
        proxy_login_cookie: std::sync::atomic::AtomicBool,
        pongs: AtomicUsize,
        opens: Mutex<Vec<MockOpen>>,
        cancelled: Mutex<Vec<String>>,
    }

    impl MockDsh {
        fn launch_token(&self) -> String {
            self.state.launch_token.lock().unwrap().clone()
        }

        /// 模拟 DSH 重启：launch token 轮换，已签发的会话 cookie 继续有效。
        fn rotate_launch_token(&self, token: &str) {
            *self.state.launch_token.lock().unwrap() = token.to_owned();
        }

        /// 模拟 DSH 端吊销登录。
        fn revoke_sessions(&self) {
            self.state.valid_cookies.lock().unwrap().clear();
        }

        fn calls(&self) -> Vec<(String, Value)> {
            self.state.calls.lock().unwrap().clone()
        }

        fn call_args(&self, endpoint: &str) -> Value {
            self.calls()
                .iter()
                .find(|(called, _)| called == endpoint)
                .map(|(_, args)| args.clone())
                .unwrap_or_else(|| panic!("no call to {endpoint}"))
        }

        /// 向 `$events` 流推送一帧；`Value::Null` 表示关闭连接（旧测试的重连触发方式）。
        fn push(&self, value: Value) {
            self.frames
                .send(MockPush::Item {
                    stream_id: String::new(),
                    value,
                })
                .expect("the mock stream is alive");
        }

        /// 向指定 streamId 推送一帧（observe 流或测试未知流路由）。
        fn push_stream(&self, stream_id: &str, value: Value) {
            self.frames
                .send(MockPush::Item {
                    stream_id: stream_id.to_owned(),
                    value,
                })
                .expect("the mock stream is alive");
        }

        fn push_error(&self, stream_id: &str, code: &str, message: &str) {
            self.frames
                .send(MockPush::Error {
                    stream_id: stream_id.to_owned(),
                    code: code.to_owned(),
                    message: message.to_owned(),
                })
                .expect("the mock stream is alive");
        }

        fn push_end(&self, stream_id: &str) {
            self.frames
                .send(MockPush::End {
                    stream_id: stream_id.to_owned(),
                })
                .expect("the mock stream is alive");
        }

        fn ping(&self) {
            self.frames
                .send(MockPush::Ping)
                .expect("the mock stream is alive");
        }

        fn opens(&self) -> Vec<MockOpen> {
            self.state.opens.lock().unwrap().clone()
        }

        fn observe_opens(&self) -> Vec<MockOpen> {
            self.opens()
                .into_iter()
                .filter(|open| open.endpoint == "session/observeEvent")
                .collect()
        }

        fn cancelled(&self) -> Vec<String> {
            self.state.cancelled.lock().unwrap().clone()
        }

        /// 等客户端为指定会话打开 observe 流，返回它的 streamId。
        async fn wait_for_observe(&self, session_id: &str) -> String {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(open) = self.observe_opens().into_iter().rev().find(|open| {
                    open.payload["args"]["request"]["address"]["sessionId"].as_str()
                        == Some(session_id)
                }) {
                    return open.stream_id;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "observe stream for {session_id} was never opened"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// 等客户端发送指定流的 cancel 帧。
        async fn wait_for_cancel(&self, stream_id: &str) {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                if self.cancelled().iter().any(|id| id == stream_id) {
                    return;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "stream {stream_id} was never cancelled"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// `session/list` 返回的快照项。
        fn set_sessions(&self, sessions: Vec<Value>) {
            *self.state.sessions.lock().unwrap() = sessions;
        }

        fn set_session_events(&self, session_id: &str, records: Vec<Value>) {
            self.state
                .session_events
                .lock()
                .unwrap()
                .insert(session_id.to_owned(), records);
        }

        fn set_projections_delay(&self, delay: Duration) {
            *self.state.projections_delay.lock().unwrap() = delay;
        }

        /// 让反向代理在 DSH 的 `Set-Cookie` 之前插一个形状正确、却为别的 authority 签发的 cookie。
        fn enable_proxy_login_cookie(&self) {
            self.state.proxy_login_cookie.store(true, Ordering::SeqCst);
        }

        fn pongs(&self) -> usize {
            self.state.pongs.load(Ordering::SeqCst)
        }
    }

    async fn spawn_mock() -> MockDsh {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let (frames, receiver) = unbounded_channel();
        let state = Arc::new(MockState {
            launch_token: Mutex::new("token-a".to_owned()),
            cookie_name: crate::auth::session_cookie_name(&base),
            valid_cookies: Mutex::new(HashSet::new()),
            calls: Mutex::new(Vec::new()),
            frames: AsyncMutex::new(receiver),
            sessions: Mutex::new(Vec::new()),
            session_events: Mutex::new(std::collections::HashMap::new()),
            projections_delay: Mutex::new(Duration::ZERO),
            proxy_login_cookie: std::sync::atomic::AtomicBool::new(false),
            pongs: AtomicUsize::new(0),
            opens: Mutex::new(Vec::new()),
            cancelled: Mutex::new(Vec::new()),
        });
        tokio::spawn(serve(listener, state.clone()));
        MockDsh {
            base,
            state,
            frames,
        }
    }

    async fn serve(listener: TcpListener, state: Arc<MockState>) {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(handle(stream, state.clone()));
        }
    }

    /// 窥视（不消费）完整请求头：普通请求随后按长度读走，WebSocket 升级则把流原样交给握手。
    async fn peek_head(stream: &mut TcpStream) -> Option<String> {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let length = stream.peek(&mut buffer).await.ok()?;
            let head = &buffer[..length];
            if let Some(at) = head.windows(4).position(|window| window == b"\r\n\r\n") {
                return Some(String::from_utf8_lossy(&head[..at + 4]).into_owned());
            }
            if length == buffer.len() {
                return None;
            }
        }
    }

    async fn handle(mut stream: TcpStream, state: Arc<MockState>) {
        loop {
            let Some(head) = peek_head(&mut stream).await else {
                return;
            };
            let mut lines = head.lines();
            let mut request_line = lines.next().unwrap_or_default().split_whitespace();
            let (method, target) = (
                request_line.next().unwrap_or_default().to_owned(),
                request_line.next().unwrap_or_default().to_owned(),
            );
            let headers: Vec<(String, String)> = lines
                .filter_map(|line| line.split_once(':'))
                .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
                .collect();
            let header = |name: &str| {
                headers
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
            };
            let cookie = header("cookie").unwrap_or_default().to_owned();
            if header("upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket")) {
                if !state.valid_cookies.lock().unwrap().contains(&cookie) {
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\n\r\nunauthorized",
                        )
                        .await;
                    return;
                }
                let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                stream_events(socket, &state).await;
                return;
            }
            let mut consumed = vec![0u8; head.len()];
            if stream.read_exact(&mut consumed).await.is_err() {
                return;
            }
            let body = match header("content-length").and_then(|value| value.parse::<usize>().ok())
            {
                Some(length) => {
                    let mut bytes = vec![0u8; length];
                    if stream.read_exact(&mut bytes).await.is_err() {
                        return;
                    }
                    String::from_utf8_lossy(&bytes).into_owned()
                }
                None => String::new(),
            };
            let response = respond(
                &state,
                &method,
                &target,
                &cookie,
                header("content-type"),
                &body,
            )
            .await;
            if stream.write_all(response.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    async fn stream_events(
        socket: tokio_tungstenite::WebSocketStream<TcpStream>,
        state: &MockState,
    ) {
        let (mut writer, mut reader) = socket.split();
        let item = |stream_id: &str, value: Value| {
            Message::text(
                json!({ "type": "item", "streamId": stream_id, "value": value }).to_string(),
            )
        };
        let mut events_stream: Option<String> = None;
        let mut pending_events: Vec<Value> = Vec::new();
        loop {
            let mut frames = state.frames.lock().await;
            tokio::select! {
                frame = frames.recv() => match frame {
                    // `$events` 上推入 null 表示 DSH 侧关闭了连接。
                    Some(MockPush::Item { stream_id, value }) if stream_id.is_empty() => {
                        if value.is_null() {
                            return;
                        }
                        match &events_stream {
                            Some(id) => {
                                if writer.send(item(id, value)).await.is_err() {
                                    return;
                                }
                            }
                            None => pending_events.push(value),
                        }
                    }
                    Some(MockPush::Item { stream_id, value }) => {
                        if writer.send(item(&stream_id, value)).await.is_err() {
                            return;
                        }
                    }
                    Some(MockPush::Error { stream_id, code, message }) => {
                        let frame = Message::text(
                            json!({
                                "type": "error",
                                "streamId": stream_id,
                                "error": { "code": code, "message": message, "details": {} },
                            })
                            .to_string(),
                        );
                        if writer.send(frame).await.is_err() {
                            return;
                        }
                    }
                    Some(MockPush::End { stream_id }) => {
                        let frame = Message::text(
                            json!({ "type": "end", "streamId": stream_id }).to_string(),
                        );
                        if writer.send(frame).await.is_err() {
                            return;
                        }
                    }
                    Some(MockPush::Ping) => {
                        if writer.send(Message::Ping(Vec::new().into())).await.is_err() {
                            return;
                        }
                    }
                    None => return,
                },
                message = reader.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                            continue;
                        };
                        match frame["type"].as_str() {
                            Some("open") => {
                                let stream_id = frame["streamId"].as_str().unwrap_or_default().to_owned();
                                let endpoint = frame["endpoint"].as_str().unwrap_or_default().to_owned();
                                let payload = frame["payload"].clone();
                                state.opens.lock().unwrap().push(MockOpen {
                                    stream_id: stream_id.clone(),
                                    endpoint: endpoint.clone(),
                                    payload,
                                });
                                if endpoint == "$events" {
                                    events_stream = Some(stream_id.clone());
                                    let ready = item(
                                        &stream_id,
                                        json!({
                                            "type": "ready",
                                            "clientId": "mock",
                                            "host": { "home": "/mock" },
                                        }),
                                    );
                                    if writer.send(ready).await.is_err() {
                                        return;
                                    }
                                    for value in pending_events.drain(..) {
                                        if writer.send(item(&stream_id, value)).await.is_err() {
                                            return;
                                        }
                                    }
                                }
                            }
                            Some("cancel") => {
                                let stream_id = frame["streamId"].as_str().unwrap_or_default().to_owned();
                                state.cancelled.lock().unwrap().push(stream_id);
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {
                        state.pongs.fetch_add(1, Ordering::SeqCst);
                    }
                    Some(Ok(Message::Ping(_))) => {}
                    Some(Ok(_)) | None | Some(Err(_)) => return,
                },
            }
        }
    }

    fn http_response(status: u16, reason: &str, headers: &[(&str, &str)], body: &str) -> String {
        let mut response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            response.push_str(&format!("{name}: {value}\r\n"));
        }
        response.push_str("\r\n");
        response.push_str(body);
        response
    }

    async fn respond(
        state: &MockState,
        method: &str,
        target: &str,
        cookie: &str,
        content_type: Option<&str>,
        body: &str,
    ) -> String {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path == "/" {
            let token = query
                .split('&')
                .find_map(|pair| pair.strip_prefix("token="));
            if method == "GET" && token == Some(state.launch_token.lock().unwrap().as_str()) {
                let issued = format!(
                    "{}=v1.{}.sig",
                    state.cookie_name,
                    state.valid_cookies.lock().unwrap().len()
                );
                state.valid_cookies.lock().unwrap().insert(issued.clone());
                let set_cookie =
                    format!("{issued}; Max-Age=2592000; Path=/; HttpOnly; SameSite=Strict");
                let mut headers: Vec<(&str, &str)> = vec![("location", "./")];
                if state.proxy_login_cookie.load(Ordering::SeqCst) {
                    headers.push((
                        "set-cookie",
                        "dsh-auth-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=v1.a.sig; Max-Age=60; Path=/",
                    ));
                }
                headers.push(("set-cookie", &set_cookie));
                return http_response(303, "See Other", &headers, "");
            }
            return http_response(
                401,
                "Unauthorized",
                &[],
                "dsh web authentication required; reopen the URL printed by dsh web.\n",
            );
        }
        let Some(endpoint) = path.strip_prefix("/api/") else {
            return http_response(404, "Not Found", &[], "not found");
        };
        if !state.valid_cookies.lock().unwrap().contains(cookie) {
            return http_response(401, "Unauthorized", &[], "unauthorized");
        }
        if method != "POST" {
            return http_response(404, "Not Found", &[], "not found");
        }
        let is_json = content_type
            .and_then(|value| value.split(';').next())
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"));
        if !is_json {
            return http_response(
                415,
                "Unsupported Media Type",
                &[],
                "content type must be application/json",
            );
        }
        let Some(envelope) = serde_json::from_str::<Value>(body).ok() else {
            return http_response(400, "Bad Request", &[], "body is not JSON");
        };
        let rpc_id = envelope["rpcId"].as_str().unwrap_or_default().to_owned();
        state
            .calls
            .lock()
            .unwrap()
            .push((endpoint.to_owned(), envelope["payload"]["args"].clone()));
        let reply = |result: Value| {
            http_response(
                200,
                "OK",
                &[],
                &json!({ "type": "server-response", "rpcId": rpc_id, "result": result })
                    .to_string(),
            )
        };
        if method != "POST" || envelope["method"].as_str() != Some(endpoint) {
            return reply(json!({
                "ok": false,
                "error": { "code": "gateway/bad-request", "message": "method does not match endpoint", "details": { "issues": [] } },
            }));
        }
        match endpoint {
            "session/list" => reply(json!({
                "ok": true,
                "value": { "items": state.sessions.lock().unwrap().clone() },
            })),
            "session/create" => reply(
                json!({ "ok": true, "value": { "sessionId": "session-mock", "agentPreset": "standard" } }),
            ),
            "session/projections" => {
                let delay = *state.projections_delay.lock().unwrap();
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                reply(json!({
                    "ok": true,
                    "value": { "kind": "sequenced", "asOfSeq": 3, "values": { "title": "最新标题" } },
                }))
            }
            "session/events" => {
                let sid = envelope["payload"]["args"]["request"]["address"]["sessionId"]
                    .as_str()
                    .unwrap_or("");
                let records = state.session_events.lock().unwrap().get(sid).cloned();
                match records {
                    Some(records) => reply(json!({
                        "ok": true,
                        "value": { "cursor": records.len(), "records": records, "hasMore": false },
                    })),
                    None => http_response(404, "Not Found", &[], "not found"),
                }
            }
            "session/prompt" => reply(json!({ "ok": true, "value": { "accepted": true } })),
            _ => http_response(404, "Not Found", &[], "not found"),
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "dsh-glance-client-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn paths(&self) -> CredentialPaths {
            CredentialPaths {
                launch_url: self.0.join("launch-url"),
                session: self.0.join("session"),
            }
        }

        fn write_launch_url(&self, mock: &MockDsh, token: &str) {
            let path = self.0.join("launch-url");
            std::fs::write(&path, format!("{}?token={token}\n", mock.base)).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn connect_to(
        mock: &MockDsh,
        paths: CredentialPaths,
    ) -> Result<super::DshClient, ConnectError> {
        connect(&Credentials::load(&paths, mock.base.clone())?).await
    }

    async fn next_event(receiver: &async_channel::Receiver<SessionEvent>) -> Option<SessionEvent> {
        tokio::time::timeout(Duration::from_secs(5), receiver.recv())
            .await
            .ok()
            .and_then(Result::ok)
    }

    async fn next_work(receiver: &async_channel::Receiver<WorkStreamMsg>) -> Option<WorkStreamMsg> {
        tokio::time::timeout(Duration::from_secs(5), receiver.recv())
            .await
            .ok()
            .and_then(Result::ok)
    }

    fn session_meta(session_id: &str, origin: Option<&str>) -> SessionMeta {
        SessionMeta {
            session_id: session_id.to_owned(),
            origin: origin.map(str::to_owned),
            delegation_depth: None,
        }
    }

    #[test]
    fn compose_prompt_lists_dropped_paths() {
        let paths = [
            PathBuf::from("/home/me/a b.txt"),
            PathBuf::from("/tmp/笔记.md"),
        ];
        assert_eq!(
            compose_prompt("  看看这些文件  ", &paths),
            "看看这些文件\n\n附带的本地文件（绝对路径）：\n- /home/me/a b.txt\n- /tmp/笔记.md"
        );
        assert_eq!(compose_prompt("只有一句话", &[]), "只有一句话");
        assert_eq!(
            crate::i18n::t_in(crate::i18n::Locale::En, "mw.prompt.attached_header"),
            "\n\nAttached local files (absolute paths):\n"
        );
        assert_eq!(
            crate::i18n::t_in(crate::i18n::Locale::En, "mw.prompt.file_prefix"),
            "- "
        );
    }

    #[test]
    fn prompt_routing_defaults_to_hourly_rollover_and_no_cwd() {
        let routing = PromptRouting::default();
        assert_eq!(routing.default_cwd, "");
        assert_eq!(routing.auto_new_session_secs, 3600);
    }

    #[test]
    fn tracker_follows_the_real_event_sequence() {
        let frame = |value: Value| {
            serde_json::from_value::<crate::session_tracker::EventsFrame>(value).unwrap()
        };
        let none = Vec::<SessionEvent>::new();
        let mut tracker = crate::session_tracker::SessionTracker::default();
        let session = "session-1";

        // 实测序列：空会话被创建 → 开始运行 → 报错 → 停止。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "ready", "clientId": "c", "host": {} })
            )),
            none
        );
        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "emit", "event": "api-session/added", "args": [{ "sessionId": session, "running": false, "projections": { "values": { "title": null } } }] }))),
            none
        );
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, true] })
            )),
            vec![SessionEvent::Working {
                session_id: session.into(),
                title: None
            }]
        );
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/activity", "args": [session, 1] })
            )),
            none
        );
        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "emit", "event": "api-session/error", "args": [session, "no API key"] }))),
            vec![SessionEvent::Error { session_id: session.into(), title: None, message: "no API key".into() }]
        );
        // 出错后 DSH 补发的 status(false) 不是「完成」。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, false] })
            )),
            none
        );

        // 正常完成：标题取自 added 摘要，停止即 Done。
        tracker.ingest(&frame(json!({ "type": "emit", "event": "api-session/added", "args": [{ "sessionId": session, "running": true, "projections": { "values": { "title": "修个 bug" } } }] })));
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, false] })
            )),
            vec![SessionEvent::Done {
                session_id: session.into(),
                title: Some("修个 bug".into())
            }]
        );
        // 没有在运行的会话收到 status(false) 不算完成。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, false] })
            )),
            none
        );

        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "waterfall", "event": "user-questions/request", "eventId": "e", "agentId": session, "request": { "questions": [{ "id": "q", "question": "用哪个方案？" }] } }))),
            vec![SessionEvent::NeedsInput { session_id: session.into(), title: Some("修个 bug".into()), summary: "用哪个方案？".into() }]
        );
        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "waterfall", "event": "approval/request", "eventId": "e2", "agentId": session, "request": { "toolName": "Bash" } }))),
            vec![SessionEvent::NeedsInput { session_id: session.into(), title: Some("修个 bug".into()), summary: "Bash".into() }]
        );
    }

    /// 会话等过回答、又被删掉：回答后重新开始要报回 Working，删除要通知界面把它收走。
    #[test]
    fn tracker_reports_a_waiting_session_running_again_and_removed_sessions() {
        let frame = |value: Value| {
            serde_json::from_value::<crate::session_tracker::EventsFrame>(value).unwrap()
        };
        let none = Vec::<SessionEvent>::new();
        let mut tracker = crate::session_tracker::SessionTracker::default();
        let session = "session-2";

        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "emit", "event": "api-session/added", "args": [{ "sessionId": session, "running": true, "projections": { "values": { "title": "修个 bug" } } }] }))),
            vec![SessionEvent::Working { session_id: session.into(), title: Some("修个 bug".into()) }]
        );
        assert_eq!(
            tracker.ingest(&frame(json!({ "type": "waterfall", "event": "approval/request", "eventId": "e", "agentId": session, "request": { "toolName": "Bash" } }))),
            vec![SessionEvent::NeedsInput { session_id: session.into(), title: Some("修个 bug".into()), summary: "Bash".into() }]
        );
        // 用户回答了：DSH 只重发一次 status(true)，不能因为已经在 working 里就被吞掉。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, true] })
            )),
            vec![SessionEvent::Working {
                session_id: session.into(),
                title: Some("修个 bug".into())
            }]
        );
        // 重复的 status(true) 不会再报一遍。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, true] })
            )),
            none
        );
        // 出错之后同样是等回答状态被清掉；随后删除会话要发 Removed。
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/removed", "args": [session] })
            )),
            vec![SessionEvent::Removed {
                session_id: session.into()
            }]
        );
        assert_eq!(
            tracker.ingest(&frame(
                json!({ "type": "emit", "event": "api-session/status", "args": [session, false] })
            )),
            none
        );
    }

    #[test]
    fn observe_open_args_match_the_wire_shape() {
        assert_eq!(
            observe_open_args("session-1"),
            json!({
                "args": {
                    "request": {
                        "address": { "kind": "session", "sessionId": "session-1" }
                    }
                }
            })
        );
    }

    #[test]
    fn observe_frames_parse_ready_event_and_ignore_unknown_shapes() {
        assert!(matches!(
            parse_observe_frame(json!({ "type": "ready" })),
            Some(ObserveFrame::Ready)
        ));
        let Some(ObserveFrame::Event(event)) = parse_observe_frame(json!({
            "type": "event",
            "event": {
                "type": "turn/start",
                "seq": 4,
                "time": 99,
                "data": { "cwd": "/tmp" },
                "ignorable": true
            }
        })) else {
            panic!("an event frame must parse");
        };
        assert_eq!(event.event_type, "turn/start");
        assert_eq!(event.seq, 4);
        assert_eq!(event.data, json!({ "cwd": "/tmp" }));

        let Some(ObserveFrame::Event(defaulted)) = parse_observe_frame(json!({
            "type": "event",
            "event": { "type": "user/message" }
        })) else {
            panic!("seq/data default to 0/null");
        };
        assert_eq!(defaulted.seq, 0);
        assert_eq!(defaulted.data, Value::Null);

        // 未知帧型与解析失败都忽略（不杀连接）。
        assert!(parse_observe_frame(json!({ "type": "projection", "data": {} })).is_none());
        assert!(parse_observe_frame(json!({ "type": "event", "event": { "seq": 1 } })).is_none());
        assert!(parse_observe_frame(json!({ "type": "event" })).is_none());
        assert!(parse_observe_frame(json!("ready")).is_none());
    }

    #[test]
    fn fallback_work_update_maps_four_states_with_monotonic_seq() {
        let working = SessionEvent::Working {
            session_id: "session-1".into(),
            title: None,
        };
        let mut seq = 0;
        assert_eq!(
            fallback_work_update(&working, &mut seq),
            FallbackUpdate::State {
                session_id: "session-1".into(),
                state: WorkState::Working,
                seq: 1,
            }
        );
        // 连续 Working 也必须拿到新的 seq，否则 store 同态同 seq 会拒绝写入。
        assert_eq!(
            fallback_work_update(&working, &mut seq),
            FallbackUpdate::State {
                session_id: "session-1".into(),
                state: WorkState::Working,
                seq: 2,
            }
        );
        assert_eq!(
            fallback_work_update(
                &SessionEvent::NeedsInput {
                    session_id: "session-1".into(),
                    title: None,
                    summary: "继续？".into(),
                },
                &mut seq
            ),
            FallbackUpdate::State {
                session_id: "session-1".into(),
                state: WorkState::Waiting,
                seq: 3,
            }
        );
        assert_eq!(
            fallback_work_update(
                &SessionEvent::Error {
                    session_id: "session-1".into(),
                    title: None,
                    message: "boom".into(),
                },
                &mut seq
            ),
            FallbackUpdate::State {
                session_id: "session-1".into(),
                state: WorkState::Error,
                seq: 4,
            }
        );
        assert_eq!(
            fallback_work_update(
                &SessionEvent::Done {
                    session_id: "session-1".into(),
                    title: None,
                },
                &mut seq
            ),
            FallbackUpdate::State {
                session_id: "session-1".into(),
                state: WorkState::Success,
                seq: 5,
            }
        );
        assert_eq!(
            fallback_work_update(
                &SessionEvent::Removed {
                    session_id: "session-1".into(),
                },
                &mut seq
            ),
            FallbackUpdate::Clear {
                session_id: "session-1".into(),
            }
        );
        assert_eq!(seq, 6, "每次事件都推进 fallback seq");
    }

    #[test]
    fn decode_response_maps_statuses_and_envelopes() {
        let ok = r#"{"type":"server-response","rpcId":"r1","result":{"ok":true,"value":{"accepted":true}}}"#;
        assert_eq!(
            decode_response(200, ok, "r1").unwrap(),
            json!({ "accepted": true })
        );
        let void = r#"{"type":"server-response","rpcId":"r1","result":{"ok":true}}"#;
        assert_eq!(decode_response(200, void, "r1").unwrap(), Value::Null);
        let rejected = r#"{"type":"server-response","rpcId":"r1","result":{"ok":false,"error":{"code":"session/agent-busy","message":"busy","details":{}}}}"#;
        assert!(
            matches!(decode_response(200, rejected, "r1"), Err(ConnectError::Rejected { code, message }) if code == "session/agent-busy" && message == "busy")
        );
        assert!(matches!(
            decode_response(401, "unauthorized", "r1"),
            Err(ConnectError::Unauthorized)
        ));
        assert!(matches!(
            decode_response(403, "forbidden", "r1"),
            Err(ConnectError::Forbidden)
        ));
        assert!(matches!(
            decode_response(500, "handler failure", "r1"),
            Err(ConnectError::Protocol(ProtocolDetail::HttpStatus { status: 500, body }))
                if body == "handler failure"
        ));
        assert!(matches!(
            decode_response(200, "not json", "r1"),
            Err(ConnectError::Protocol(ProtocolDetail::NotEnvelope))
        ));
        assert!(matches!(
            decode_response(200, ok, "other"),
            Err(ConnectError::Protocol(ProtocolDetail::RpcIdMismatch))
        ));
        let missing_ok = r#"{"type":"server-response","rpcId":"r1","result":{"value":1}}"#;
        assert!(matches!(
            decode_response(200, missing_ok, "r1"),
            Err(ConnectError::Protocol(ProtocolDetail::MissingOk))
        ));
    }

    #[test]
    fn connect_errors_localize_protocol_details_and_nested_credentials() {
        use crate::i18n::{Locale, Localizable};
        for detail in [
            ProtocolDetail::LoginStatus { status: 502 },
            ProtocolDetail::UnexpectedValue {
                endpoint: "session/list".to_owned(),
            },
            ProtocolDetail::BaseUrl,
            ProtocolDetail::HttpStatus {
                status: 500,
                body: "boom".to_owned(),
            },
            ProtocolDetail::NotEnvelope,
            ProtocolDetail::RpcIdMismatch,
            ProtocolDetail::MissingOk,
        ] {
            let message = detail.localize();
            for locale in Locale::SUPPORTED {
                let rendered = message.render(locale);
                assert!(!rendered.is_empty(), "{rendered}");
                assert!(
                    !rendered.contains(message.key),
                    "{}: {rendered}",
                    locale.id()
                );
            }
        }

        let http = ConnectError::Protocol(ProtocolDetail::HttpStatus {
            status: 500,
            body: "boom".to_owned(),
        });
        assert_eq!(http.localize().key, "mw.connect.protocol_unknown");
        assert_eq!(
            http.localize().render(Locale::ZhCn),
            "DSH 返回了无法识别的响应：HTTP 500：boom"
        );
        assert_eq!(
            http.localize().render(Locale::En),
            "DSH returned an unrecognized response: HTTP 500: boom"
        );

        let rejected = ConnectError::Rejected {
            code: "session/agent-busy".to_owned(),
            message: "busy".to_owned(),
        };
        assert_eq!(
            rejected.localize().render(Locale::ZhCn),
            "DSH 拒绝了请求（session/agent-busy）：busy"
        );
        assert_eq!(
            rejected.localize().render(Locale::En),
            "DSH rejected the request (session/agent-busy): busy"
        );

        let credentials = ConnectError::Credentials(crate::auth::AuthError::InvalidUrl);
        assert_eq!(credentials.localize().key, "mw.auth.invalid_url");
        assert_eq!(
            credentials.localize().render(Locale::En),
            "Launch URL must be an HTTP(S) URL with a non-empty token parameter"
        );

        let diagnostic = ConnectError::Diagnostic("mux diagnostic".to_owned());
        assert_eq!(diagnostic.localize().render(Locale::En), "mux diagnostic");
        assert_eq!(diagnostic.localize().render(Locale::ZhCn), "mux diagnostic");
        assert_eq!(diagnostic.to_string(), "mux diagnostic");

        let unreachable = ConnectError::Unreachable;
        assert_eq!(
            unreachable.to_string(),
            unreachable.localize().render(Locale::En),
            "Display 保持英文技术诊断，不随当前界面语言变化"
        );
        assert_ne!(
            unreachable.to_string(),
            unreachable.localize().render(Locale::ZhCn)
        );
    }

    #[tokio::test]
    async fn connect_requires_a_login_when_nothing_is_saved() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();

        let result = connect_to(&mock, dir.paths()).await;

        assert!(matches!(result, Err(ConnectError::Unauthorized)));
        assert!(mock.calls().is_empty());
    }

    #[tokio::test]
    async fn connect_exchanges_the_launch_url_then_survives_a_token_rotation() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());

        connect_to(&mock, dir.paths()).await.unwrap();

        let session = dir.0.join("session");
        assert!(session.is_file());
        assert_eq!(
            std::fs::metadata(&session).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::read_dir(&dir.0).unwrap().count(),
            2,
            "交换后不应留下临时文件"
        );

        // DSH 重启：启动行里的旧 token 不再有效，已保存的会话仍然可以登录。
        mock.rotate_launch_token("token-b");
        connect_to(&mock, dir.paths()).await.unwrap();
        assert_eq!(mock.call_args("session/list"), json!({ "_request": {} }));
    }

    #[tokio::test]
    async fn connect_reports_revoked_sessions_and_dead_servers() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        connect_to(&mock, dir.paths()).await.unwrap();

        // DSH 重启后启动行已过期，会话又被吊销：只能请用户重新登录。
        mock.rotate_launch_token("token-b");
        mock.revoke_sessions();
        let result = connect_to(&mock, dir.paths()).await;
        assert!(matches!(result, Err(ConnectError::Unauthorized)));

        // 没有在运行的 dsh web：只有会话 cookie，没有启动行可回退。
        let dead = url::Url::parse("http://127.0.0.1:9/").unwrap();
        let orphan = TempDir::new();
        let cookie = crate::auth::parse_session_cookie(
            &format!(
                "{}=v1.a.sig; Max-Age=60",
                crate::auth::session_cookie_name(&dead)
            ),
            std::time::SystemTime::now(),
        )
        .unwrap();
        crate::auth::save_session_to_path(&orphan.paths().session, &cookie).unwrap();
        let result = connect(&Credentials::load(&orphan.paths(), dead).unwrap()).await;
        assert!(matches!(result, Err(ConnectError::Unreachable)));
    }

    #[tokio::test]
    async fn login_exchange_skips_cookies_minted_for_another_authority() {
        let mock = spawn_mock().await;
        mock.enable_proxy_login_cookie();
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());

        connect_to(&mock, dir.paths())
            .await
            .expect("only the cookie minted for this host:port is accepted");
    }

    /// 会话文件损坏不该挡住重新登录：启动行仍然有效就能换到新会话。
    #[tokio::test]
    async fn a_corrupt_session_file_does_not_block_a_fresh_login() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let session = dir.0.join("session");
        std::fs::write(&session, "{ not a cookie\n").unwrap();
        std::fs::set_permissions(&session, std::fs::Permissions::from_mode(0o600)).unwrap();

        connect_to(&mock, dir.paths())
            .await
            .expect("the launch URL replaces the corrupt session");
        crate::auth::load_session_from_path(&session)
            .expect("the session file now holds the freshly issued cookie");
    }

    /// 启动行文件读不出来时，已保存的会话 cookie 仍能直接连上（DSH 重启后的常态）。
    #[tokio::test]
    async fn an_unreadable_launch_url_does_not_block_a_saved_session() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        connect_to(&mock, dir.paths()).await.unwrap();
        // DSH 重启后启动行已过期，而启动行文件又被改坏了。
        mock.rotate_launch_token("token-b");
        std::fs::write(dir.0.join("launch-url"), "not a url\n").unwrap();

        connect(&Credentials::load(&dir.paths(), mock.base.clone()).unwrap())
            .await
            .expect("the saved session still works without the launch URL");
    }

    /// 给别的 host:port 签发的会话不会被发出去；没有启动行可换新会话时如实报告尚未登录。
    #[tokio::test]
    async fn a_session_minted_for_another_authority_is_never_sent() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        connect_to(&mock, dir.paths()).await.unwrap();
        std::fs::remove_file(dir.0.join("launch-url")).unwrap();
        let elsewhere = url::Url::parse("http://127.0.0.1:9/").unwrap();

        // 配置指向另一个端口：对这个地址而言没有可用凭据，旧 cookie 不会被发出去。
        match Credentials::load(&dir.paths(), elsewhere) {
            Err(ConnectError::Unauthorized) => {}
            Err(error) => panic!("unexpected failure: {error}"),
            Ok(_) => panic!("a cookie minted for another authority must not load"),
        }

        // 指回原来的地址时，同一份会话照常可用。
        let credentials = Credentials::load(&dir.paths(), mock.base.clone()).unwrap();
        assert!(credentials.session.is_some());
        connect(&credentials)
            .await
            .expect("the saved session still answers for its own authority");

        // 启动行换成另一个地址：为旧地址签发的会话被丢弃，换成新地址签发的。
        let moved = spawn_mock().await;
        dir.write_launch_url(&moved, &moved.launch_token());
        let credentials = Credentials::load(&dir.paths(), mock.base.clone()).unwrap();
        assert_eq!(credentials.base, moved.base);
        assert!(
            credentials.session.is_none(),
            "a cookie for another authority is dropped before it can be sent"
        );
        connect(&credentials)
            .await
            .expect("a fresh cookie is minted for the new address");
        assert_eq!(
            std::fs::read_dir(&dir.0).unwrap().count(),
            2,
            "launch URL and the replaced session, nothing else"
        );
    }

    /// 两份凭据都不可用时，报出用户能处理的那一个原因。
    #[tokio::test]
    async fn two_unusable_credentials_report_why_the_launch_url_failed() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        // 其他用户可读的启动行不能当凭据用，此时也没有会话。
        std::fs::set_permissions(
            dir.0.join("launch-url"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();

        match connect_to(&mock, dir.paths()).await {
            Err(ConnectError::Credentials(error)) => assert!(
                matches!(error, crate::auth::AuthError::UnsafePermissions(_)),
                "{error}"
            ),
            Err(error) => panic!("unexpected failure: {error}"),
            Ok(_) => panic!("an unsafe launch URL must not be used as a credential"),
        }
    }

    #[tokio::test]
    async fn mux_upgrade_gives_up_after_the_connect_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let holder = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.unwrap();
            // 接受 TCP 但永不应答 HTTP 升级：只有客户端超时能结束等待。
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let target = format!("ws://{address}/api/remote.mux");
        let request = target.as_str().into_client_request().unwrap();

        let started = tokio::time::Instant::now();
        let result = super::connect_mux(request, Duration::from_millis(200)).await;

        assert!(matches!(result, Err(ConnectError::Unreachable)));
        assert!(started.elapsed() >= Duration::from_millis(150));
        holder.abort();
    }

    #[tokio::test]
    async fn start_session_creates_in_the_files_directory_then_prompts_with_paths() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let paths = [
            PathBuf::from("/tmp/proj/笔记.md"),
            PathBuf::from("/tmp/other.txt"),
        ];

        let session_id = client.start_session("帮我看看", &paths).await.unwrap();

        assert_eq!(session_id, "session-mock");
        let endpoints: Vec<String> = mock
            .calls()
            .into_iter()
            .map(|(endpoint, _)| endpoint)
            .collect();
        assert_eq!(
            endpoints,
            ["session/list", "session/create", "session/prompt"]
        );
        assert_eq!(
            mock.call_args("session/create"),
            json!({ "request": { "cwd": "/tmp/proj" } })
        );
        let prompt = mock.call_args("session/prompt")["request"].clone();
        assert_eq!(prompt["sessionId"], "session-mock");
        assert_eq!(prompt["mode"], "queue");
        assert_eq!(prompt["content"][0]["type"], "text");
        assert_eq!(
            prompt["content"][0]["text"],
            compose_prompt("帮我看看", &paths)
        );
        assert!(!prompt["requestId"].as_str().unwrap().is_empty());
    }

    #[tokio::test]
    async fn subscribe_normalizes_events_and_refreshes_titles() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (sender, receiver) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe(&sender).await }
        });

        mock.push(json!({ "type": "emit", "event": "api-session/added", "args": [{ "sessionId": "session-mock", "running": true, "projections": { "values": { "title": "旧标题" } } }] }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Working {
                session_id: "session-mock".into(),
                title: Some("旧标题".into())
            })
        );
        mock.push(json!({ "type": "waterfall", "event": "approval/request", "eventId": "e", "agentId": "session-mock", "request": { "toolName": "Bash", "reason": "需要联网" } }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::NeedsInput {
                session_id: "session-mock".into(),
                title: Some("最新标题".into()),
                summary: "需要联网".into()
            })
        );
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-mock", false] }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Done {
                session_id: "session-mock".into(),
                title: Some("最新标题".into())
            })
        );
        assert_eq!(
            mock.call_args("session/projections"),
            json!({ "request": { "sessionId": "session-mock" } })
        );

        // 消费者离开后订阅应当自行结束，而不是一直挂着。
        drop(receiver);
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-mock", true] }));
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn subscribe_seeds_running_sessions_from_the_session_list_snapshot() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![json!({
            "sessionId": "session-running",
            "running": true,
            "projections": { "values": { "title": "重连前的会话" } },
        })]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (sender, receiver) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe(&sender).await }
        });

        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Working {
                session_id: "session-running".into(),
                title: Some("重连前的会话".into()),
            })
        );
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-running", false] }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Done {
                session_id: "session-running".into(),
                title: Some("最新标题".into()),
            })
        );

        drop(receiver);
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-running", true] }));
        let _ = task.await.unwrap();
        assert!(
            mock.observe_opens().is_empty(),
            "subscribe() 兼容入口不应打开 observe 流"
        );
    }

    #[tokio::test]
    async fn subscribe_answers_heartbeats_while_a_title_rpc_is_in_flight() {
        let mock = spawn_mock().await;
        mock.set_projections_delay(Duration::from_millis(750));
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (sender, receiver) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe(&sender).await }
        });

        mock.push(json!({ "type": "waterfall", "event": "approval/request", "eventId": "e", "agentId": "session-mock", "request": { "toolName": "Bash" } }));
        // 等标题 RPC 真正发出，再让服务端 Ping：读循环若被标题查询占住，Pong 就回不来。
        let rpc_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !mock
            .calls()
            .iter()
            .any(|(endpoint, _)| endpoint == "session/projections")
        {
            assert!(
                tokio::time::Instant::now() < rpc_deadline,
                "the title RPC never started"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        mock.ping();
        let pong_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        while mock.pongs() == 0 {
            assert!(
                tokio::time::Instant::now() < pong_deadline,
                "the client must answer Ping while a title RPC is pending"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::NeedsInput {
                session_id: "session-mock".into(),
                title: Some("最新标题".into()),
                summary: "Bash".into(),
            })
        );
        drop(receiver);
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-mock", true] }));
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn subscribe_with_work_routes_events_and_observe_frames_with_metadata() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![json!({
            "sessionId": "session-a",
            "running": true,
            "origin": "subagent",
            "projections": { "values": { "title": "子会话" } },
        })]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });

        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-a".into(),
                title: Some("子会话".into()),
            })
        );
        let observe_id = mock.wait_for_observe("session-a").await;
        let opens = mock.opens();
        assert_eq!(opens.len(), 2);
        assert_eq!(opens[0].endpoint, "$events");
        assert_eq!(opens[0].payload, json!({ "args": {} }));
        assert!(opens[0].stream_id.starts_with("events-"));
        assert_eq!(opens[1].endpoint, "session/observeEvent");
        assert_eq!(opens[1].payload, observe_open_args("session-a"));
        assert!(opens[1].stream_id.starts_with("observe-"));
        assert_ne!(opens[0].stream_id, opens[1].stream_id);
        assert_eq!(observe_id, opens[1].stream_id);

        mock.push_stream(&observe_id, json!({ "type": "ready" }));
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Ready {
                session_id: "session-a".into(),
            })
        );

        mock.push_stream(
            &observe_id,
            json!({
                "type": "event",
                "event": {
                    "type": "tool/call",
                    "seq": 7,
                    "time": 1700,
                    "data": { "name": "Bash", "arguments": "{}" }
                }
            }),
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Event(WorkEvent {
                session_id: "session-a".into(),
                meta: session_meta("session-a", Some("subagent")),
                event_type: "tool/call".into(),
                seq: 7,
                data: json!({ "name": "Bash", "arguments": "{}" }),
            }))
        );

        // 未知帧型与损坏帧被忽略，后续有效事件仍按同一流路由。
        mock.push_stream(&observe_id, json!({ "type": "projection", "data": {} }));
        mock.push_stream(
            &observe_id,
            json!({ "type": "event", "event": { "seq": 8 } }),
        );
        mock.push_stream(
            &observe_id,
            json!({
                "type": "event",
                "event": {
                    "type": "turn/end",
                    "seq": 9,
                    "data": { "reason": { "kind": "completed" } }
                }
            }),
        );
        let Some(WorkStreamMsg::Event(last)) = next_work(&work_rx).await else {
            panic!("expected the valid event after ignored frames");
        };
        assert_eq!(last.event_type, "turn/end");
        assert_eq!(last.seq, 9);
        assert_eq!(last.meta, session_meta("session-a", Some("subagent")));

        // `$events` 路由不受 observe 帧影响。
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-a", false] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Done {
                session_id: "session-a".into(),
                title: Some("最新标题".into()),
            })
        );

        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-a", true] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn subscribe_with_work_tracks_added_updated_and_removed_sessions() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });

        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{
                "sessionId": "session-new",
                "running": true,
                "origin": "side",
                "projections": { "values": { "title": "新会话" } }
            }]
        }));
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-new".into(),
                title: Some("新会话".into()),
            })
        );
        let observe_id = mock.wait_for_observe("session-new").await;
        assert_eq!(mock.observe_opens().len(), 1);
        assert_eq!(
            mock.observe_opens()[0].payload,
            observe_open_args("session-new")
        );

        // 重复 added（即便元数据变了）不重复开流，但更新元数据目录。
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{
                "sessionId": "session-new",
                "running": true,
                "origin": "rewind",
                "projections": { "values": { "title": "新会话" } }
            }]
        }));
        mock.push_stream(&observe_id, json!({ "type": "ready" }));
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Ready {
                session_id: "session-new".into(),
            })
        );
        mock.push_stream(
            &observe_id,
            json!({
                "type": "event",
                "event": { "type": "turn/start", "seq": 1, "data": {} }
            }),
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Event(WorkEvent {
                session_id: "session-new".into(),
                meta: session_meta("session-new", Some("rewind")),
                event_type: "turn/start".into(),
                seq: 1,
                data: json!({}),
            }))
        );
        assert_eq!(
            mock.observe_opens().len(),
            1,
            "同一会话不重复 open observe stream"
        );

        // removed：取消 observe 流并删除元数据目录。
        mock.push(json!({
            "type": "emit",
            "event": "api-session/removed",
            "args": ["session-new"]
        }));
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Removed {
                session_id: "session-new".into(),
            })
        );
        mock.wait_for_cancel(&observe_id).await;
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Closed {
                session_id: "session-new".into(),
                error: None,
            }),
            "removed in observe mode must notify the work channel so the session clears"
        );

        // 重新 added（无 origin）：开新流，旧元数据已删，按 fail-open 构造。
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-new", "running": false }]
        }));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while mock.observe_opens().len() < 2 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "re-added session must open a new observe stream"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let reopened = mock.wait_for_observe("session-new").await;
        assert_ne!(reopened, observe_id);
        assert_eq!(mock.observe_opens().len(), 2);
        mock.push_stream(&reopened, json!({ "type": "ready" }));
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Ready {
                session_id: "session-new".into(),
            })
        );
        mock.push_stream(
            &reopened,
            json!({
                "type": "event",
                "event": {
                    "type": "user/message",
                    "seq": 2,
                    "data": { "source": { "kind": "user" } }
                }
            }),
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Event(WorkEvent {
                session_id: "session-new".into(),
                meta: session_meta("session-new", None),
                event_type: "user/message".into(),
                seq: 2,
                data: json!({ "source": { "kind": "user" } }),
            }))
        );

        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-new", true] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn subscribe_with_work_observes_only_running_snapshot_sessions_and_opens_on_demand() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![
            json!({ "sessionId": "session-running", "running": true }),
            json!({ "sessionId": "session-idle", "running": false }),
        ]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, _work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });

        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-running".into(),
                title: None,
            })
        );
        let running_observe = mock.wait_for_observe("session-running").await;
        assert_eq!(mock.observe_opens().len(), 1);
        assert_eq!(
            mock.observe_opens()[0].payload,
            observe_open_args("session-running")
        );

        // 快照里没在跑的会话开始运行：先收到 Working 事件，再按需补开 observe 流。
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-idle", true] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-idle".into(),
                title: None,
            })
        );
        let idle_observe = mock.wait_for_observe("session-idle").await;
        assert_eq!(mock.observe_opens().len(), 2);
        assert_eq!(
            mock.observe_opens()[1].payload,
            observe_open_args("session-idle")
        );
        assert_ne!(running_observe, idle_observe);

        drop(events_rx);
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-idle", false] }));
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn observe_error_switches_to_fallback_once_and_emits_fallback_updates() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-a", "running": false, "origin": "subagent" }]
        }));
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-b", "running": false }]
        }));
        let observe_a = mock.wait_for_observe("session-a").await;
        let observe_b = mock.wait_for_observe("session-b").await;
        assert_ne!(observe_a, observe_b);
        assert_eq!(mock.observe_opens().len(), 2);
        let all_ids: HashSet<_> = mock
            .opens()
            .into_iter()
            .map(|open| open.stream_id)
            .collect();
        assert_eq!(all_ids.len(), 3, "同连接中 streamId 不重复");

        mock.push_error(&observe_a, "gateway/not-found", "unknown endpoint");
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Closed {
                session_id: "session-a".into(),
                error: Some("gateway/not-found: unknown endpoint".into()),
            })
        );
        assert!(matches!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Fallback { reason })
                if reason.contains("session-a") && reason.contains("gateway/not-found")
        ));
        mock.wait_for_cancel(&observe_b).await;
        assert_eq!(mock.cancelled(), vec![observe_b.clone()]);

        // fallback 状态下 `$events` 照常转发，并追加映射后的 FallbackUpdate。
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-a", true] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-a".into(),
                title: None,
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("session-a", Some("subagent")),
                update: FallbackUpdate::State {
                    session_id: "session-a".into(),
                    state: WorkState::Working,
                    seq: 1,
                },
            })
        );
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-a", false] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Done {
                session_id: "session-a".into(),
                title: Some("最新标题".into()),
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("session-a", Some("subagent")),
                update: FallbackUpdate::State {
                    session_id: "session-a".into(),
                    state: WorkState::Success,
                    seq: 2,
                },
            })
        );
        mock.push(json!({
            "type": "waterfall",
            "event": "approval/request",
            "eventId": "e",
            "agentId": "session-a",
            "request": { "toolName": "Bash" }
        }));
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::NeedsInput {
                session_id: "session-a".into(),
                title: Some("最新标题".into()),
                summary: "Bash".into(),
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("session-a", Some("subagent")),
                update: FallbackUpdate::State {
                    session_id: "session-a".into(),
                    state: WorkState::Waiting,
                    seq: 3,
                },
            })
        );
        mock.push(json!({
            "type": "emit",
            "event": "api-session/removed",
            "args": ["session-a"]
        }));
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Removed {
                session_id: "session-a".into(),
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("session-a", Some("subagent")),
                update: FallbackUpdate::Clear {
                    session_id: "session-a".into(),
                },
            })
        );
        // 元数据目录已删除：未知会话按 fail-open 构造 meta；seq 继续单调递增（Removed 也消耗一次自增）。
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["ghost", true] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "ghost".into(),
                title: None,
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("ghost", None),
                update: FallbackUpdate::State {
                    session_id: "ghost".into(),
                    state: WorkState::Working,
                    seq: 5,
                },
            })
        );
        // fallback 后不再为 added 会话新开 observe 流。
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-c", "running": true }]
        }));
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-c".into(),
                title: None,
            })
        );
        assert_eq!(mock.observe_opens().len(), 2);

        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-c", false] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn observe_first_frame_other_than_ready_falls_back() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-bad", "running": false }]
        }));
        let observe = mock.wait_for_observe("session-bad").await;
        mock.push_stream(
            &observe,
            json!({
                "type": "event",
                "event": { "type": "turn/start", "seq": 1, "data": {} }
            }),
        );
        assert!(matches!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Fallback { reason })
                if reason.contains("session-bad") && reason.contains("before ready")
        ));
        mock.wait_for_cancel(&observe).await;
        assert_eq!(mock.cancelled(), vec![observe.clone()]);

        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-bad", true] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-bad".into(),
                title: None,
            })
        );
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::FallbackUpdate {
                meta: session_meta("session-bad", None),
                update: FallbackUpdate::State {
                    session_id: "session-bad".into(),
                    state: WorkState::Working,
                    seq: 1,
                },
            })
        );
        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-bad", false] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn observe_unreadable_first_frame_falls_back() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-bad", "running": false }]
        }));
        let observe = mock.wait_for_observe("session-bad").await;
        mock.push_stream(&observe, json!(["not", "a", "frame"]));
        assert!(matches!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Fallback { reason })
                if reason.contains("session-bad") && reason.contains("unreadable")
        ));
        mock.wait_for_cancel(&observe).await;
        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-bad", true] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn observe_ready_timeout_falls_back() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .subscribe_with_work_timeout(
                        &events_tx,
                        Some(&work_tx),
                        Duration::from_millis(200),
                    )
                    .await
            }
        });
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-slow", "running": false }]
        }));
        let observe = mock.wait_for_observe("session-slow").await;
        assert!(matches!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Fallback { reason })
                if reason.contains("session-slow") && reason.contains("timeout")
        ));
        mock.wait_for_cancel(&observe).await;
        assert_eq!(mock.cancelled(), vec![observe.clone()]);
        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-slow", true] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn observe_end_emits_closed_without_fallback_and_reopens_on_new_activity() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&events_tx, Some(&work_tx)).await }
        });
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-end", "running": false }]
        }));
        let observe = mock.wait_for_observe("session-end").await;
        mock.push_stream(&observe, json!({ "type": "ready" }));
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Ready {
                session_id: "session-end".into(),
            })
        );
        mock.push_end(&observe);
        assert_eq!(
            next_work(&work_rx).await,
            Some(WorkStreamMsg::Closed {
                session_id: "session-end".into(),
                error: None,
            })
        );
        // Closed 不触发回退：`$events` 照常转发，work 通道无 Fallback/FallbackUpdate。
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-end", true] }),
        );
        assert_eq!(
            next_event(&events_rx).await,
            Some(SessionEvent::Working {
                session_id: "session-end".into(),
                title: None,
            })
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(100), work_rx.recv())
                .await
                .is_err(),
            "normal End must not switch to fallback"
        );
        // 流结束后不自动重开；新的运行事件按需再开一条新流。
        let reopened = mock.wait_for_observe("session-end").await;
        assert_ne!(reopened, observe);
        assert_eq!(mock.observe_opens().len(), 2);
        drop(events_rx);
        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-end", false] }),
        );
        let _ = task.await.unwrap();
    }

    #[tokio::test]
    async fn events_stream_error_is_a_connection_level_failure() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (events_tx, events_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe(&events_tx).await }
        });
        // 等 `$events` 打开后再对该流发 error 帧。
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let events_stream = loop {
            if let Some(open) = mock
                .opens()
                .into_iter()
                .find(|open| open.endpoint == "$events")
            {
                break open.stream_id;
            }
            assert!(tokio::time::Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        mock.push_error(&events_stream, "gateway/internal", "boom");
        match task.await.unwrap() {
            Err(ConnectError::Rejected { code, message }) => {
                assert_eq!(code, "gateway/internal");
                assert_eq!(message, "boom");
            }
            other => panic!("events stream errors must stay connection-level failures: {other:?}"),
        }
        drop(events_rx);
    }

    #[tokio::test]
    async fn bridge_reports_unusable_ds_bot_binding_and_applies_routing_updates() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let routing = PromptRouting {
            ds_bot: DsBotRouting::Misconfigured(crate::ds_bot::DsBotBindingError::TokenMissing),
            ..PromptRouting::default()
        };
        let bridge = tokio::spawn(run_bridge_with_sleep_routing(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            routing,
            |_| {},
        ));
        expect_connecting_then_connected(&receiver).await;

        // 绑定配置有误：明确报错，不创建原生会话。
        commands
            .send(BridgeCommand::QuickPrompt {
                prompt: "看看".to_owned(),
                paths: Vec::new(),
            })
            .await
            .unwrap();
        match next_bridge(&receiver).await {
            BridgeEvent::PromptFailed { error } => {
                assert_eq!(error.key, "mw.dsbot.token_missing");
            }
            other => panic!("expected a DS-Bot binding failure, got {other:?}"),
        }
        assert_eq!(
            mock.calls()
                .iter()
                .filter(|(endpoint, _)| endpoint == "session/create")
                .count(),
            0
        );

        // 热重载解除绑定后，下一条快捷输入走原生会话。
        commands
            .send(BridgeCommand::UpdateRouting(PromptRouting::default()))
            .await
            .unwrap();
        commands
            .send(BridgeCommand::QuickPrompt {
                prompt: "原生".to_owned(),
                paths: Vec::new(),
            })
            .await
            .unwrap();
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::PromptSubmitted { session_id } if session_id == "session-mock"
        ));
        assert_eq!(
            mock.calls()
                .iter()
                .filter(|(endpoint, _)| endpoint == "session/create")
                .count(),
            1
        );

        // 热重载绑定到 DS-Bot：消息发到本地 API，不创建原生会话。
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (request_tx, request_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let read = socket.read(&mut buf).await.unwrap();
            let request = String::from_utf8_lossy(&buf[..read]).into_owned();
            let body = "{}";
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            let _ = request_tx.send(request);
        });
        commands
            .send(BridgeCommand::UpdateRouting(PromptRouting {
                ds_bot: DsBotRouting::Ready {
                    endpoint: crate::ds_bot::DsBotEndpoint {
                        base_url: format!("http://{addr}"),
                        token: "tok".to_owned(),
                    },
                    bot_id: "瑞树".to_owned(),
                },
                ..PromptRouting::default()
            }))
            .await
            .unwrap();
        commands
            .send(BridgeCommand::QuickPrompt {
                prompt: "找瑞树".to_owned(),
                paths: Vec::new(),
            })
            .await
            .unwrap();
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::PromptSubmitted { session_id } if session_id == "ds-bot:瑞树"
        ));
        let request = tokio::time::timeout(Duration::from_secs(5), request_rx)
            .await
            .unwrap()
            .unwrap();
        assert!(
            request.starts_with("POST /v1/bots/%E7%91%9E%E6%A0%91/messages "),
            "{request}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer tok"),
            "{request}"
        );
        assert_eq!(
            mock.calls()
                .iter()
                .filter(|(endpoint, _)| endpoint == "session/create")
                .count(),
            1
        );

        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn bridge_forwards_work_messages_and_fallback_updates() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            |_| {},
        ));

        expect_connecting_then_connected(&receiver).await;
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-live", "running": false, "origin": "side" }]
        }));
        let observe = mock.wait_for_observe("session-live").await;
        mock.push_stream(&observe, json!({ "type": "ready" }));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Work(WorkStreamMsg::Ready { session_id }) if session_id == "session-live"
        ));
        mock.push_stream(
            &observe,
            json!({
                "type": "event",
                "event": {
                    "type": "turn/start",
                    "seq": 3,
                    "data": { "source": { "kind": "goal" } }
                }
            }),
        );
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Work(WorkStreamMsg::Event(event))
                if event.session_id == "session-live"
                    && event.meta.origin.as_deref() == Some("side")
                    && event.event_type == "turn/start"
                    && event.seq == 3
        ));

        mock.push_error(&observe, "gateway/not-found", "unknown endpoint");
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Work(WorkStreamMsg::Closed {
                session_id,
                error: Some(error),
            }) if session_id == "session-live" && error.contains("gateway/not-found")
        ));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Work(WorkStreamMsg::Fallback { .. })
        ));

        mock.push(
            json!({ "type": "emit", "event": "api-session/status", "args": ["session-live", true] }),
        );
        let mut saw_session = false;
        let mut saw_update = false;
        for _ in 0..2 {
            match next_bridge(&receiver).await {
                BridgeEvent::Session(SessionEvent::Working { session_id, .. })
                    if session_id == "session-live" =>
                {
                    saw_session = true;
                }
                BridgeEvent::Work(WorkStreamMsg::FallbackUpdate { meta, update }) => {
                    assert_eq!(meta, session_meta("session-live", Some("side")));
                    assert_eq!(
                        update,
                        FallbackUpdate::State {
                            session_id: "session-live".into(),
                            state: WorkState::Working,
                            seq: 1,
                        }
                    );
                    saw_update = true;
                }
                other => panic!("unexpected bridge event: {other:?}"),
            }
        }
        assert!(saw_session && saw_update);

        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    /// 对真实 dsh web 的往返验证：`DSH_GLANCE_TEST_LAUNCH_URL_FILE=<含启动行的 0600 文件> cargo test real_dsh_web -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn real_dsh_web_roundtrip() {
        let path = PathBuf::from(
            std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE"),
        );
        let dir = TempDir::new();
        std::fs::copy(&path, dir.0.join("launch-url")).unwrap();
        let mock_base = url::Url::parse("http://127.0.0.1:9/").unwrap();
        let client = connect(&Credentials::load(&dir.paths(), mock_base).unwrap())
            .await
            .unwrap();
        assert!(dir.0.join("session").is_file());

        // 先订阅再建会话，才能看到会话从开始运行到停止的完整过程。
        let (sender, receiver) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe(&sender).await }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let session_id = client
            .start_session("reply with the single word pong", &[])
            .await
            .unwrap();
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let event = match tokio::time::timeout_at(deadline, receiver.recv()).await {
                Err(_elapsed) => break,
                Ok(Ok(event)) => event,
                Ok(Err(_closed)) => break,
            };
            if event.session_id() == session_id {
                println!("{event:?}");
                seen.push(event);
            }
            if matches!(
                seen.last(),
                Some(SessionEvent::Done { .. }) | Some(SessionEvent::Error { .. })
            ) {
                break;
            }
        }
        task.abort();
        println!("event stream ended with {:?}", task.await.unwrap_err());
        assert!(
            matches!(seen.first(), Some(SessionEvent::Working { .. })),
            "a fresh session must start working, saw {seen:?}"
        );
        assert!(
            matches!(
                seen.last(),
                Some(SessionEvent::Done { .. }) | Some(SessionEvent::Error { .. })
            ),
            "the session must settle, saw {seen:?}"
        );
    }

    async fn next_bridge(receiver: &async_channel::Receiver<BridgeEvent>) -> BridgeEvent {
        tokio::time::timeout(Duration::from_secs(5), receiver.recv())
            .await
            .ok()
            .and_then(Result::ok)
            .expect("a bridge event")
    }

    async fn expect_connecting_then_connected(receiver: &async_channel::Receiver<BridgeEvent>) {
        assert!(matches!(
            next_bridge(receiver).await,
            BridgeEvent::Status(BridgeStatus::Connecting { attempt: 0 })
        ));
        assert!(matches!(
            next_bridge(receiver).await,
            BridgeEvent::Status(BridgeStatus::Connected)
        ));
    }

    #[tokio::test]
    async fn bridge_connects_forwards_events_and_runs_prompts() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            |_| {},
        ));

        expect_connecting_then_connected(&receiver).await;
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-mock", true] }));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Session(SessionEvent::Working { session_id, title: None })
                if session_id == "session-mock"
        ));
        commands
            .send(BridgeCommand::QuickPrompt {
                prompt: "看看".to_owned(),
                paths: vec![PathBuf::from("/tmp/proj/a.txt")],
            })
            .await
            .unwrap();
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::PromptSubmitted { session_id } if session_id == "session-mock"
        ));
        assert_eq!(
            mock.call_args("session/create"),
            json!({ "request": { "cwd": "/tmp/proj" } })
        );

        // 应用退出：关闭命令通道，连接桥随之收尾。
        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn bridge_retries_five_times_with_linear_backoff_then_waits_for_a_manual_retry() {
        let dead = url::Url::parse("http://127.0.0.1:9/").unwrap();
        let dir = TempDir::new();
        // 只有会话 cookie：每次尝试都会真的去连一个没人监听的端口。
        let cookie = crate::auth::parse_session_cookie(
            &format!(
                "{}=v1.a.sig; Max-Age=60",
                crate::auth::session_cookie_name(&dead)
            ),
            std::time::SystemTime::now(),
        )
        .unwrap();
        crate::auth::save_session_to_path(&dir.paths().session, &cookie).unwrap();
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let waits = Arc::new(Mutex::new(Vec::new()));
        let recorded = waits.clone();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            dead,
            dir.paths(),
            events,
            command_receiver,
            move |delay| recorded.lock().unwrap().push(delay),
        ));

        // 初次立即尝试，随后恰好 5 次重试。
        for attempt in 0..=5 {
            assert!(
                matches!(
                    next_bridge(&receiver).await,
                    BridgeEvent::Status(BridgeStatus::Connecting { attempt: seen }) if seen == attempt
                ),
                "attempt {attempt}"
            );
        }
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::Failed(ConnectError::Unreachable))
        ));
        assert_eq!(
            *waits.lock().unwrap(),
            [5, 10, 15, 20, 25].map(Duration::from_secs)
        );

        // 失败态：提示词被如实回执，只有「立即重试」能从头再来。
        commands
            .send(BridgeCommand::QuickPrompt {
                prompt: "看看".to_owned(),
                paths: Vec::new(),
            })
            .await
            .unwrap();
        match next_bridge(&receiver).await {
            BridgeEvent::PromptFailed { error } => {
                assert_eq!(error.key, "mw.connect.not_connected");
                assert_eq!(error.render(crate::i18n::Locale::ZhCn), "尚未连接 dsh web");
                assert_eq!(
                    error.render(crate::i18n::Locale::En),
                    "Not connected to dsh web"
                );
            }
            other => panic!("expected a prompt failure, got {other:?}"),
        }
        commands.send(BridgeCommand::Retry).await.unwrap();
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::Connecting { attempt: 0 })
        ));
        drop(commands);
        tokio::time::timeout(Duration::from_secs(10), bridge)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            waits.lock().unwrap().len(),
            10,
            "手动重试会重新走满 5 次线性退避"
        );
    }

    /// 凭据缺失不是网络抖动：初次读不出凭据就直接报 NeedsSetup，
    /// 不进入 5 次退避等待，等用户提供凭据或文件监视触发重连。
    #[tokio::test]
    async fn missing_credentials_report_needs_setup_without_retrying() {
        let dead = url::Url::parse("http://127.0.0.1:9/").unwrap();
        let dir = TempDir::new();
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let waits = Arc::new(Mutex::new(Vec::new()));
        let recorded = waits.clone();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            dead,
            dir.paths(),
            events,
            command_receiver,
            move |delay| recorded.lock().unwrap().push(delay),
        ));

        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::Connecting { attempt: 0 })
        ));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::NeedsSetup(ConnectError::Unauthorized))
        ));
        assert!(waits.lock().unwrap().is_empty(), "凭据缺失不应进入退避等待");

        // 「重新检测/立即重试」仍能从 NeedsSetup 状态重新开始。
        commands.send(BridgeCommand::Retry).await.unwrap();
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::Connecting { attempt: 0 })
        ));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Status(BridgeStatus::NeedsSetup(ConnectError::Unauthorized))
        ));
        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn bridge_reconnects_when_the_event_stream_ends() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            |_| {},
        ));

        expect_connecting_then_connected(&receiver).await;
        mock.push(Value::Null);
        expect_connecting_then_connected(&receiver).await;
        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    /// 页面起不来时错误页上的「立即重试」靠的是这条：连接桥已经连上也要从头再来，
    /// 否则重读凭据、重新挂载页面都无从发生。
    #[tokio::test]
    async fn a_manual_retry_reconnects_even_while_connected() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            |_| {},
        ));

        expect_connecting_then_connected(&receiver).await;
        commands.send(BridgeCommand::Retry).await.unwrap();
        expect_connecting_then_connected(&receiver).await;
        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn bridge_reconnect_reseeds_running_sessions_from_the_snapshot() {
        let mock = spawn_mock().await;
        mock.set_sessions(vec![json!({
            "sessionId": "session-running",
            "running": true,
            "projections": { "values": { "title": "运行中的会话" } },
        })]);
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let (events, receiver) = async_channel::unbounded();
        let (commands, command_receiver) = async_channel::unbounded();
        let bridge = tokio::spawn(run_bridge_with_sleep(
            mock.base.clone(),
            dir.paths(),
            events,
            command_receiver,
            |_| {},
        ));

        expect_connecting_then_connected(&receiver).await;
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Session(SessionEvent::Working { session_id, title })
                if session_id == "session-running" && title.as_deref() == Some("运行中的会话")
        ));

        // 事件流断开后重连：快照里的 running 会话必须重新报 Working，停止时才有 Done。
        mock.push(Value::Null);
        expect_connecting_then_connected(&receiver).await;
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Session(SessionEvent::Working { session_id, .. })
                if session_id == "session-running"
        ));
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-running", false] }));
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::Session(SessionEvent::Done { session_id, .. })
                if session_id == "session-running"
        ));

        drop(commands);
        tokio::time::timeout(Duration::from_secs(5), bridge)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn subscribe_suppresses_ds_bot_group_relay_done_and_cancels_pet_settle() {
        let mock = spawn_mock().await;
        mock.set_session_events(
            "session-room-systemg",
            vec![
                json!({ "type": "event", "event": { "seq": 1, "type": "turn/start", "data": {} } }),
                json!({ "type": "event", "event": { "seq": 2, "type": "user/message", "data": { "source": { "kind": "user" } } } }),
                json!({ "type": "event", "event": { "seq": 3, "type": "tool/call", "data": { "name": "group_relay", "arguments": "{\"roundId\":\"r1\"}" } } }),
                json!({ "type": "event", "event": { "seq": 4, "type": "tool/result", "data": {} } }),
                json!({ "type": "event", "event": { "seq": 5, "type": "turn/end", "data": { "reason": { "kind": "completed" } } } }),
            ],
        );
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        let client = connect_to(&mock, dir.paths()).await.unwrap();
        let (sender, receiver) = async_channel::unbounded();
        let (work_tx, work_rx) = async_channel::unbounded();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.subscribe_with_work(&sender, Some(&work_tx)).await }
        });

        // 模拟群中继在 15ms 内极速跑完（observe 流尚未就绪前状态已切回 false）：
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-room-systemg", "running": false, "projections": { "values": { "title": "SystemG" } } }],
        }));
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-room-systemg", true] }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Working {
                session_id: "session-room-systemg".into(),
                title: Some("SystemG".into()),
            })
        );
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-room-systemg", false] }));
        // 首次发现为群聊中继：把先前的 Working 静默清回空闲（Removed），绝不发 Done。
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Removed {
                session_id: "session-room-systemg".into(),
            })
        );
        // 同时给桌宠状态机发 Closed，清掉竞态下可能已排队的 1.5s 完成闸。
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), work_rx.recv())
                .await
                .unwrap()
                .ok(),
            Some(WorkStreamMsg::Closed {
                session_id: "session-room-systemg".into(),
                error: None,
            })
        );

        // 同一群第二条消息：已知是群中继会话，既不闪 Working 也不发 Done；紧接着普通成员 bot 仍正常报告 Done。
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-room-systemg", true] }));
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-room-systemg", false] }));
        mock.push(json!({
            "type": "emit",
            "event": "api-session/added",
            "args": [{ "sessionId": "session-member-1", "running": true, "projections": { "values": { "title": "瑞树 · SystemG" } } }],
        }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Working {
                session_id: "session-member-1".into(),
                title: Some("瑞树 · SystemG".into()),
            })
        );
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-member-1", false] }));
        assert_eq!(
            next_event(&receiver).await,
            Some(SessionEvent::Done {
                session_id: "session-member-1".into(),
                title: Some("最新标题".into()),
            })
        );

        drop(receiver);
        drop(work_rx);
        mock.push(json!({ "type": "emit", "event": "api-session/status", "args": ["session-member-1", true] }));
        let _ = task.await.unwrap();
    }
}

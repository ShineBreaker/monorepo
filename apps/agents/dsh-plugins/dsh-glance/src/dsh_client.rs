use crate::auth::{self, LaunchUrl, SessionCookie};
use crate::retry::{connect_with_retries, RetryFailure};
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
    Protocol(String),
    /// RPC 以业务错误失败。
    Rejected { code: String, message: String },
}

impl fmt::Display for ConnectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Credentials(error) => write!(formatter, "{error}"),
            Self::Unauthorized => {
                formatter.write_str("尚未登录或登录已失效，请重新粘贴 dsh web 的启动行")
            }
            Self::Forbidden => formatter.write_str(
                "DSH 拒绝了来自本机的请求（HTTP 403），请检查 dsh web 的 --trusted-host",
            ),
            Self::Unreachable => {
                formatter.write_str("dsh web 没有响应：请确认它正在运行，启动行里的地址也是最新的")
            }
            Self::Disconnected => formatter.write_str("与 dsh web 的连接已断开"),
            Self::Protocol(detail) => write!(formatter, "DSH 返回了无法识别的内容：{detail}"),
            Self::Rejected { code, message } => {
                write!(formatter, "DSH 拒绝了请求（{code}）：{message}")
            }
        }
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
    let http = http_client(&credentials.base);
    let mut session = credentials.session.clone();
    if let Some(launch_url) = &credentials.launch_url {
        match exchange(&http, launch_url).await {
            Ok(cookie) => {
                auth::save_session_to_path(&credentials.paths.session, &cookie)?;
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
        status => Err(ConnectError::Protocol(format!(
            "login exchange returned HTTP {status}"
        ))),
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
        serde_json::from_value(value)
            .map_err(|_| ConnectError::Protocol(format!("{endpoint} returned an unexpected value")))
    }

    async fn call(&self, endpoint: &str, args: Value) -> Result<Value, ConnectError> {
        let url = self
            .base
            .join("api/")
            .and_then(|api| api.join(endpoint))
            .map_err(|_| ConnectError::Protocol("DSH base URL is not usable".to_owned()))?;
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
        // 会话需要写权限落在拖入文件所在的目录，DSH 才能直接读取它们。
        let mut request = json!({});
        if let Some(cwd) = paths
            .first()
            .map(std::path::PathBuf::as_path)
            .and_then(std::path::Path::parent)
            .and_then(|directory| directory.to_str())
        {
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

    /// 订阅 `$events`，把归一化后的事件推入 `events`；连接中断时返回错误，由调用方重连。
    ///
    /// WebSocket 读取独立成一个任务：标题 RPC 仍按事件顺序在这里串行执行，但读循环持续
    /// poll socket，tungstenite 才能及时自动回 Pong（DSH 每 2 秒 Ping，连续两次缺席即断开）。
    pub async fn subscribe(&self, events: &Sender<SessionEvent>) -> Result<(), ConnectError> {
        let mut request = mux_url(&self.base)
            .as_str()
            .into_client_request()
            .expect("the mux URL is a valid request target");
        let cookie = HeaderValue::from_str(&self.cookie.header_value())
            .expect("the session cookie is a valid header value");
        request.headers_mut().insert("Cookie", cookie);
        let (mut sink, stream) = connect_mux(request, WS_CONNECT_TIMEOUT).await?.split();
        let open = json!({
            "type": "open",
            "streamId": request_id("events"),
            "endpoint": EVENTS_ENDPOINT,
            "payload": { "args": {} },
        });
        sink.send(Message::text(open.to_string()))
            .await
            .map_err(|_| ConnectError::Disconnected)?;
        drop(sink);

        let (frames, frame_receiver) = async_channel::unbounded();
        let _reader = AbortOnDrop(tokio::spawn(read_event_frames(stream, frames)));

        // 先用连接时的 session/list 快照恢复状态，再接续实时事件，UI 看到的顺序与之一致。
        let mut tracker = SessionTracker::default();
        for event in tracker.seed(&self.snapshot) {
            if events.send(event).await.is_err() {
                return Ok(());
            }
        }
        loop {
            match frame_receiver.recv().await {
                Ok(Ok(frame)) => {
                    for event in tracker.ingest(&frame) {
                        let event = self.with_fresh_title(event).await;
                        if events.send(event).await.is_err() {
                            return Ok(());
                        }
                    }
                }
                Ok(Err(error)) => return Err(error),
                Err(_) => return Err(ConnectError::Disconnected),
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
async fn read_event_frames(
    mut stream: futures_util::stream::SplitStream<MuxStream>,
    frames: Sender<Result<EventsFrame, ConnectError>>,
) {
    loop {
        let parsed = match stream.next().await {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<MuxFrame>(&text) {
                Ok(MuxFrame::Item { value }) => {
                    match serde_json::from_value::<EventsFrame>(value) {
                        Ok(frame) => Ok(frame),
                        // 未知帧型留给未来的 DSH 版本，忽略即可。
                        Err(_) => continue,
                    }
                }
                Ok(MuxFrame::Error { error }) => Err(ConnectError::Rejected {
                    code: error.code,
                    message: error.message,
                }),
                Ok(MuxFrame::End) => Err(ConnectError::Disconnected),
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
                ConnectError::Protocol(format!("event stream upgrade returned HTTP {status}"))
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
        text.push_str("\n\n附带的本地文件（绝对路径）：\n");
        for path in paths {
            text.push_str("- ");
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
            return Err(ConnectError::Protocol(format!(
                "HTTP {status}: {}",
                text.chars().take(120).collect::<String>()
            )))
        }
    }
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "rpcId")]
        rpc_id: String,
        result: Value,
    }
    let envelope: Envelope = serde_json::from_str(text)
        .map_err(|_| ConnectError::Protocol("response is not a JSON envelope".to_owned()))?;
    if envelope.rpc_id != rpc_id {
        return Err(ConnectError::Protocol(
            "response rpcId does not match the request".to_owned(),
        ));
    }
    let result = envelope.result;
    match result.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(result.get("value").cloned().unwrap_or(Value::Null)),
        Some(false) => Err(ConnectError::Rejected {
            code: string_field(&result["error"]["code"]).unwrap_or_default(),
            message: string_field(&result["error"]["message"]).unwrap_or_default(),
        }),
        _ => Err(ConnectError::Protocol(
            "result is neither ok nor an error".to_owned(),
        )),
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

/// mux 的下行帧；业务内容在 `item.value`，`$events` 流本身不会正常结束。
#[derive(Deserialize)]
#[serde(rename_all = "lowercase", tag = "type")]
enum MuxFrame {
    Item { value: Value },
    Error { error: FrameError },
    End,
}

#[derive(Deserialize)]
struct FrameError {
    code: String,
    message: String,
}

/// `$events` 流上 `item.value` 的三种形状。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
enum EventsFrame {
    Ready,
    Emit {
        event: String,
        args: Vec<Value>,
    },
    #[serde(rename_all = "camelCase")]
    Waterfall {
        event: String,
        agent_id: String,
        request: Value,
    },
}

/// 把事件流折叠成四态；记录哪些会话正在运行，才能把「停止」区分为完成、出错或无关。
/// 另记下正在等用户回答的会话：回答完后 DSH 可能只重发一次 `status(true)`，得把它报回运行中。
#[derive(Default)]
struct SessionTracker {
    titles: HashMap<String, String>,
    working: HashSet<String>,
    waiting: HashSet<String>,
}

impl SessionTracker {
    /// 用 `session/list` 快照补齐状态：运行中的会话要重新报告 Working，否则重连后的
    /// `status(false)` 会被当作无关事件，Done 永远不来。
    fn seed(&mut self, sessions: &[SessionListItem]) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        for session in sessions {
            if let Some(title) = session.title() {
                self.titles
                    .insert(session.session_id.clone(), title.to_owned());
            }
            if session.running && self.working.insert(session.session_id.clone()) {
                events.push(self.working_event(&session.session_id));
            }
        }
        events
    }

    fn ingest(&mut self, frame: &EventsFrame) -> Vec<SessionEvent> {
        match frame {
            EventsFrame::Ready => Vec::new(),
            EventsFrame::Emit { event, args } => self.ingest_emit(event, args),
            EventsFrame::Waterfall {
                event,
                agent_id,
                request,
            } => self.ingest_waterfall(event, agent_id, request),
        }
    }

    fn ingest_emit(&mut self, event: &str, args: &[Value]) -> Vec<SessionEvent> {
        let arg = |index: usize| args.get(index);
        match event {
            "api-session/added" => {
                let Some(summary) = arg(0) else {
                    return Vec::new();
                };
                let Some(session_id) = string_field(&summary["sessionId"]) else {
                    return Vec::new();
                };
                if let Some(title) = string_field(&summary["projections"]["values"]["title"]) {
                    self.titles.insert(session_id.clone(), title);
                }
                if summary["running"].as_bool() == Some(true)
                    && self.working.insert(session_id.clone())
                {
                    return vec![self.working_event(&session_id)];
                }
                Vec::new()
            }
            "api-session/status" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                match arg(1).and_then(Value::as_bool) {
                    Some(true) => {
                        let started = self.working.insert(session_id.to_owned());
                        let answered = self.waiting.remove(session_id);
                        if started || answered {
                            vec![self.working_event(session_id)]
                        } else {
                            Vec::new()
                        }
                    }
                    Some(false) => {
                        self.waiting.remove(session_id);
                        if self.working.remove(session_id) {
                            vec![SessionEvent::Done {
                                session_id: session_id.to_owned(),
                                title: self.titles.get(session_id).cloned(),
                            }]
                        } else {
                            Vec::new()
                        }
                    }
                    None => Vec::new(),
                }
            }
            "api-session/error" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                // 出错的回合到此为止；DSH 随后补发的 status(false) 不该再被当成「完成」。
                self.working.remove(session_id);
                self.waiting.remove(session_id);
                vec![SessionEvent::Error {
                    session_id: session_id.to_owned(),
                    title: self.titles.get(session_id).cloned(),
                    message: arg(1).and_then(value_text).unwrap_or_default(),
                }]
            }
            "api-session/removed" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                self.working.remove(session_id);
                self.waiting.remove(session_id);
                self.titles.remove(session_id);
                vec![SessionEvent::Removed {
                    session_id: session_id.to_owned(),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn working_event(&self, session_id: &str) -> SessionEvent {
        SessionEvent::Working {
            session_id: session_id.to_owned(),
            title: self.titles.get(session_id).cloned(),
        }
    }

    fn ingest_waterfall(
        &mut self,
        event: &str,
        agent_id: &str,
        request: &Value,
    ) -> Vec<SessionEvent> {
        let summary = match event {
            "approval/request" => {
                string_field(&request["reason"]).or_else(|| string_field(&request["toolName"]))
            }
            "user-questions/request" => request["questions"]
                .as_array()
                .and_then(|questions| questions.first())
                .and_then(|question| string_field(&question["question"])),
            _ => return Vec::new(),
        };
        self.waiting.insert(agent_id.to_owned());
        vec![SessionEvent::NeedsInput {
            session_id: agent_id.to_owned(),
            title: self.titles.get(agent_id).cloned(),
            summary: summary.unwrap_or_else(|| "等待你的确认".to_owned()),
        }]
    }
}

/// DSH 在不同版本里用字符串或错误链报告出错原因。
fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => items
            .iter()
            .filter_map(value_text)
            .reduce(|left, right| format!("{left}；{right}")),
        _ => None,
    }
}

/// 连接桥对外报告的状态。
#[derive(Debug)]
pub enum BridgeStatus {
    /// 第 `attempt` 次重试（1..=5）前的等待中；0 表示初次尝试。
    Connecting {
        attempt: usize,
    },
    Connected,
    Failed(ConnectError),
}

/// 连接桥推给 UI 线程的全部消息。
#[derive(Debug)]
pub enum BridgeEvent {
    Status(BridgeStatus),
    Session(SessionEvent),
    PromptSubmitted { session_id: String },
    PromptFailed { message: String },
}

/// UI 线程发给连接桥的命令。
#[derive(Debug)]
pub enum BridgeCommand {
    QuickPrompt {
        prompt: String,
        paths: Vec<PathBuf>,
    },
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
    run_bridge_with_wait(configured_base, None, events, commands, |delay| {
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
    sleep: S,
) where
    S: Fn(Duration) -> SleepFuture + Send + Sync + 'static,
    SleepFuture: std::future::Future<Output = ()> + Send + 'static,
{
    loop {
        let client = match establish_connection(&configured_base, paths, &events, &sleep).await {
            Ok(client) => client,
            Err(error) => {
                log::warn!("giving up on dsh web for now: {error}");
                let _ = events
                    .send(BridgeEvent::Status(BridgeStatus::Failed(error)))
                    .await;
                match wait_for_retry(&commands, &events).await {
                    true => continue,
                    false => return,
                }
            }
        };
        log::info!("connected to dsh web");
        let _ = events
            .send(BridgeEvent::Status(BridgeStatus::Connected))
            .await;
        if serve(&client, &events, &commands).await {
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
async fn run_bridge_with_sleep(
    configured_base: Url,
    paths: CredentialPaths,
    events: Sender<BridgeEvent>,
    commands: Receiver<BridgeCommand>,
    sleep: impl Fn(Duration) + Send + Sync + 'static,
) {
    let sleep = std::sync::Arc::new(sleep);
    run_bridge_with_wait(
        configured_base,
        Some(&paths),
        events,
        commands,
        move |delay| {
            let sleep = sleep.clone();
            async move { sleep(delay) }
        },
    )
    .await
}

/// 失败后只有「立即重试」能重新开始，期间收到的其他命令如实回执。
/// 返回 false 表示命令通道已关闭。
async fn wait_for_retry(commands: &Receiver<BridgeCommand>, events: &Sender<BridgeEvent>) -> bool {
    loop {
        match commands.recv().await {
            Ok(BridgeCommand::Retry) => return true,
            Ok(BridgeCommand::QuickPrompt { .. }) => {
                let _ = events
                    .send(BridgeEvent::PromptFailed {
                        message: "尚未连接 dsh web".to_owned(),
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
) -> bool {
    let (session_events, session_receiver) = async_channel::unbounded();
    let mut subscriber = tokio::spawn({
        let client = client.clone();
        async move { client.subscribe(&session_events).await }
    });
    loop {
        tokio::select! {
            event = session_receiver.recv() => match event {
                Ok(event) => {
                    log::debug!("session event: {event:?}");
                    if events.send(BridgeEvent::Session(event)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            },
            _ = &mut subscriber => break,
            command = commands.recv() => match command {
                Ok(BridgeCommand::QuickPrompt { prompt, paths }) => {
                    match client.start_session(&prompt, &paths).await {
                        Ok(session_id) => {
                            log::info!("prompt submitted to session {session_id}");
                            let _ = events
                                .send(BridgeEvent::PromptSubmitted { session_id })
                                .await;
                        }
                        Err(error) => {
                            log::warn!("prompt rejected: {error}");
                            let _ = events
                                .send(BridgeEvent::PromptFailed {
                                    message: error.to_string(),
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
        compose_prompt, connect, decode_response, run_bridge_with_sleep, BridgeCommand,
        BridgeEvent, BridgeStatus, ConnectError, CredentialPaths, Credentials, SessionEvent,
    };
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

    /// mock 推向事件流的东西：业务帧，或一条模拟 DSH 的 WebSocket Ping。
    enum MockPush {
        Item(Value),
        Ping,
    }

    struct MockState {
        launch_token: Mutex<String>,
        /// 与真实 DSH 一样，按本实例的 host:port 给会话 cookie 命名。
        cookie_name: String,
        valid_cookies: Mutex<HashSet<String>>,
        calls: Mutex<Vec<(String, Value)>>,
        frames: AsyncMutex<UnboundedReceiver<MockPush>>,
        sessions: Mutex<Vec<Value>>,
        projections_delay: Mutex<Duration>,
        proxy_login_cookie: std::sync::atomic::AtomicBool,
        pongs: AtomicUsize,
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

        fn push(&self, value: Value) {
            self.frames
                .send(MockPush::Item(value))
                .expect("the mock stream is alive");
        }

        fn ping(&self) {
            self.frames
                .send(MockPush::Ping)
                .expect("the mock stream is alive");
        }

        /// `session/list` 返回的快照项。
        fn set_sessions(&self, sessions: Vec<Value>) {
            *self.state.sessions.lock().unwrap() = sessions;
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
            projections_delay: Mutex::new(Duration::ZERO),
            proxy_login_cookie: std::sync::atomic::AtomicBool::new(false),
            pongs: AtomicUsize::new(0),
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
        let stream_id = match reader.next().await {
            Some(Ok(Message::Text(text))) => {
                serde_json::from_str::<Value>(&text).unwrap()["streamId"].clone()
            }
            _ => return,
        };
        let item = |value: Value| {
            Message::text(
                json!({ "type": "item", "streamId": stream_id, "value": value }).to_string(),
            )
        };
        let ready =
            item(json!({ "type": "ready", "clientId": "mock", "host": { "home": "/mock" } }));
        if writer.send(ready).await.is_err() {
            return;
        }
        loop {
            let mut frames = state.frames.lock().await;
            tokio::select! {
                frame = frames.recv() => match frame {
                    // 推入 null 表示 DSH 侧关闭了事件流。
                    Some(MockPush::Item(Value::Null)) => return,
                    Some(MockPush::Item(value)) => {
                        if writer.send(item(value)).await.is_err() {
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
    }

    #[test]
    fn tracker_follows_the_real_event_sequence() {
        let frame = |value: Value| serde_json::from_value::<super::EventsFrame>(value).unwrap();
        let none = Vec::<SessionEvent>::new();
        let mut tracker = super::SessionTracker::default();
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
        let frame = |value: Value| serde_json::from_value::<super::EventsFrame>(value).unwrap();
        let none = Vec::<SessionEvent>::new();
        let mut tracker = super::SessionTracker::default();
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
            Err(ConnectError::Protocol(_))
        ));
        assert!(matches!(
            decode_response(200, "not json", "r1"),
            Err(ConnectError::Protocol(_))
        ));
        assert!(matches!(
            decode_response(200, ok, "other"),
            Err(ConnectError::Protocol(_))
        ));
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
        assert!(matches!(
            next_bridge(&receiver).await,
            BridgeEvent::PromptFailed { .. }
        ));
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
}

//! DSH 原生工作区客户端：凭据加载、登录交换、RPC 与 `/api/remote.mux` 事件流。
//!
//! 本模块只保留 TUI 所需的路径：凭据只读（优先 `~/.config/dsh-tui`，其次只读探测
//! `~/.config/bot-glance`），登录交换得到的新 cookie 从不写回磁盘。

use crate::auth::{self, LaunchUrl, SessionCookie};
use crate::i18n::{self, Localizable, LocalizedMessage};
use async_channel::{Receiver, Sender};
use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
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
                LocalizedMessage::new("core.connect.protocol.login_status")
                    .text("status", status.to_string())
            }
            Self::UnexpectedValue { endpoint } => {
                LocalizedMessage::new("core.connect.protocol.unexpected_value")
                    .text("endpoint", endpoint.clone())
            }
            Self::BaseUrl => LocalizedMessage::new("core.connect.protocol.base_url"),
            Self::HttpStatus { status, body } => {
                LocalizedMessage::new("core.connect.protocol.http_status")
                    .text("status", status.to_string())
                    .text("body", body.clone())
            }
            Self::NotEnvelope => LocalizedMessage::new("core.connect.protocol.not_envelope"),
            Self::RpcIdMismatch => LocalizedMessage::new("core.connect.protocol.rpc_id_mismatch"),
            Self::MissingOk => LocalizedMessage::new("core.connect.protocol.missing_ok"),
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
    /// mux 诊断，只进日志，不进入界面文案。
    Diagnostic(String),
}

impl Localizable for ConnectError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::Credentials(error) => error.localize(),
            Self::Unauthorized => LocalizedMessage::new("core.connect.unauthorized"),
            Self::Forbidden => LocalizedMessage::new("core.connect.forbidden"),
            Self::Unreachable => LocalizedMessage::new("core.connect.unreachable"),
            Self::Disconnected => LocalizedMessage::new("core.connect.disconnected"),
            Self::Protocol(detail) => LocalizedMessage::new("core.connect.protocol_unknown")
                .message("detail", detail.localize()),
            Self::Rejected { code, message } => LocalizedMessage::new("core.connect.rejected")
                .text("code", code.clone())
                .text("message", message.clone()),
            Self::Diagnostic(detail) => {
                // Diagnostic 只进日志；借用动态原文模板直出，不新增字典项。
                LocalizedMessage::new("core.connect.diagnostic").text("error", detail.clone())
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

/// 凭据目录候选：优先 `dsh-tui` 自己的配置目录，只读探测 `bot-glance` 的配置目录。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CredentialPaths {
    pub dirs: Vec<std::path::PathBuf>,
}

impl CredentialPaths {
    fn resolve() -> Result<Self, ConnectError> {
        Ok(Self {
            dirs: auth::credential_dirs()?,
        })
    }
}

/// 一次连接尝试所需的全部输入：服务基址、可选的登录引导、已保存的会话。
#[derive(Clone)]
pub struct Credentials {
    /// 最近一次可用的启动行最能代表 DSH 当前的地址（例如端口变了），其次是配置。
    pub base: Url,
    launch_url: Option<LaunchUrl>,
    session: Option<SessionCookie>,
}

/// 按目录顺序读取同一种凭据：缺失继续探测下一个目录，其它错误原样上报。
fn read_credential<T>(
    dirs: &[std::path::PathBuf],
    name: &str,
    load: impl Fn(&std::path::Path) -> Result<T, auth::AuthError>,
) -> Result<T, ConnectError> {
    for dir in dirs {
        let path = dir.join(name);
        match load(&path) {
            Ok(value) => return Ok(value),
            Err(auth::AuthError::NotFound(_)) => continue,
            Err(error) => return Err(ConnectError::Credentials(error)),
        }
    }
    Err(ConnectError::Unauthorized)
}

impl Credentials {
    /// 重新读取磁盘上的凭据。两份凭据互不拖累：launch URL 读不出来时仍可用有效的会话
    /// 直接连，会话文件损坏时仍可用 launch URL 重新登录；两份都不可用才失败。
    fn load(paths: &CredentialPaths, configured_base: Url) -> Result<Self, ConnectError> {
        let launch_url = read_credential(&paths.dirs, "launch-url", |path| {
            auth::load_launch_url_from_path(path)
        });
        let base = auth::dsh_base(launch_url.as_ref().ok(), &configured_base);
        // 给别的 host:port 签发的 cookie 不会生效，也不能发出去；有 launch URL 就重新交换。
        let session = read_credential(&paths.dirs, "session", |path| {
            auth::load_session_from_path(path)
        })
        .ok()
        .filter(|cookie| cookie.is_valid_at(SystemTime::now()) && cookie.matches_base(&base));
        match (launch_url, session) {
            (Ok(launch_url), session) => Ok(Self {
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

/// TUI 原生工作区模式：读取默认凭据并连接；不把登录交换得到的新 cookie 写回磁盘。
pub async fn connect_for_tui(configured_base: Url) -> Result<DshClient, ConnectError> {
    let paths = CredentialPaths::resolve()?;
    let credentials = Credentials::load(&paths, configured_base)?;
    connect_without_persist(&credentials).await
}

async fn connect_without_persist(credentials: &Credentials) -> Result<DshClient, ConnectError> {
    let http = http_client(&credentials.base);
    let mut session = credentials.session.clone();
    if let Some(launch_url) = &credentials.launch_url {
        match exchange(&http, launch_url).await {
            Ok(cookie) => session = Some(cookie),
            // DSH 重启后旧 launch token 作废，但已保存的会话 cookie 仍然有效。
            Err(ConnectError::Unauthorized) if session.is_some() => {}
            Err(error) => return Err(error),
        }
    }
    let cookie = session.ok_or(ConnectError::Unauthorized)?;
    let client = DshClient {
        http,
        base: credentials.base.clone(),
        cookie,
    };
    // 健康检查：确认 cookie 有效且 `dsh web` 可用。
    let _: Value = client
        .rpc("session/list", json!({ "_request": {} }))
        .await?;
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
        .user_agent(concat!("dsh-tui/", env!("CARGO_PKG_VERSION")));
    // 本机的 DSH 不该被系统代理环境变量劫走。
    if base
        .host_str()
        .is_some_and(|host| host == "localhost" || host.starts_with("127.") || host == "[::1]")
    {
        builder = builder.no_proxy();
    }
    builder.build().expect("the reqwest configuration is valid")
}

/// 已通过健康检查的 DSH 客户端；可克隆，所有请求共用同一份会话 cookie。
#[derive(Clone)]
pub struct DshClient {
    http: reqwest::Client,
    base: Url,
    cookie: SessionCookie,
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
            (events_stream, EVENTS_ENDPOINT),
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

/// 只读、只解析 WebSocket 帧；这里绝不等待 HTTP RPC，Ping/Pong 因此不会被 RPC 饿死。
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

#[cfg(test)]
mod tests {
    use super::{
        connect_without_persist, decode_response, ConnectError, CredentialPaths, Credentials,
        DshClient, ProtocolDetail,
    };
    use crate::i18n::{Locale, Localizable};
    use serde_json::{json, Value};
    use std::collections::HashSet;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    struct MockDsh {
        base: url::Url,
        state: Arc<MockState>,
    }

    struct MockState {
        launch_token: Mutex<String>,
        /// 与真实 DSH 一样，按本实例的 host:port 给会话 cookie 命名。
        cookie_name: String,
        valid_cookies: Mutex<HashSet<String>>,
        calls: Mutex<Vec<(String, Value)>>,
        /// 让反向代理在 DSH 的 `Set-Cookie` 之前插一个形状正确、却为别的 authority 签发的 cookie。
        proxy_login_cookie: AtomicBool,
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

        /// 让反向代理在 DSH 的 `Set-Cookie` 之前插一个形状正确、却为别的 authority 签发的 cookie。
        fn enable_proxy_login_cookie(&self) {
            self.state.proxy_login_cookie.store(true, Ordering::SeqCst);
        }

        /// 签发一个当前 mock 认可的会话 cookie，返回 `name=value`。
        fn issue_cookie(&self) -> String {
            let sequence = self.state.valid_cookies.lock().unwrap().len();
            let issued = format!("{}=v1.{}.sig", self.state.cookie_name, sequence);
            self.state
                .valid_cookies
                .lock()
                .unwrap()
                .insert(issued.clone());
            issued
        }
    }

    async fn spawn_mock() -> MockDsh {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let state = Arc::new(MockState {
            launch_token: Mutex::new("token-a".to_owned()),
            cookie_name: crate::auth::session_cookie_name(&base),
            valid_cookies: Mutex::new(HashSet::new()),
            calls: Mutex::new(Vec::new()),
            proxy_login_cookie: AtomicBool::new(false),
        });
        tokio::spawn(serve(listener, state.clone()));
        MockDsh { base, state }
    }

    async fn serve(listener: TcpListener, state: Arc<MockState>) {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(handle(stream, state.clone()));
        }
    }

    /// 窥视（不消费）完整请求头：随后按长度读走请求头与请求体。
    async fn peek_head(stream: &mut tokio::net::TcpStream) -> Option<String> {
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

    async fn handle(mut stream: tokio::net::TcpStream, state: Arc<MockState>) {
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
            );
            if stream.write_all(response.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    fn http_response(status: u16, reason: &str, headers: &[(&str, &str)], body: &str) -> String {
        let mut response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in headers {
            response.push_str(&format!("{name}: {value}\r\n"));
        }
        response.push_str("\r\n");
        response.push_str(body);
        response
    }

    fn respond(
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
                let sequence = state.valid_cookies.lock().unwrap().len();
                let issued = format!("{}=v1.{}.sig", state.cookie_name, sequence);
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
        if envelope["method"].as_str() != Some(endpoint) {
            return reply(json!({
                "ok": false,
                "error": { "code": "gateway/bad-request", "message": "method does not match endpoint", "details": { "issues": [] } },
            }));
        }
        match endpoint {
            "session/list" => reply(json!({ "ok": true, "value": { "items": [] } })),
            _ => http_response(404, "Not Found", &[], "not found"),
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "dsh-tui-client-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn paths(&self) -> CredentialPaths {
            CredentialPaths {
                dirs: vec![self.0.clone()],
            }
        }

        fn write_launch_url_to(&self, directory: &PathBuf, base: &url::Url, token: &str) {
            std::fs::create_dir_all(directory).unwrap();
            let path = directory.join("launch-url");
            std::fs::write(&path, format!("{base}?token={token}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        fn write_launch_url(&self, mock: &MockDsh, token: &str) {
            self.write_launch_url_to(&self.0, &mock.base, token);
        }

        fn write_session_to(&self, directory: &PathBuf, base: &url::Url, value: &str) {
            std::fs::create_dir_all(directory).unwrap();
            let path = directory.join("session");
            let pair = format!("{}={value}", crate::auth::session_cookie_name(base));
            let cookie = crate::auth::parse_session_cookie(
                &format!("{pair}; Max-Age=3600"),
                SystemTime::now(),
            )
            .unwrap();
            std::fs::write(&path, serde_json::to_string(&cookie).unwrap()).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        fn write_valid_session(&self, mock: &MockDsh) {
            let issued = mock.issue_cookie();
            let (_, value) = issued.split_once('=').unwrap();
            self.write_session_to(&self.0, &mock.base, value);
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn connect_to(mock: &MockDsh, paths: CredentialPaths) -> Result<DshClient, ConnectError> {
        let credentials = Credentials::load(&paths, mock.base.clone())?;
        connect_without_persist(&credentials).await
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
        assert_eq!(http.localize().key, "core.connect.protocol_unknown");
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
        assert_eq!(credentials.localize().key, "core.auth.invalid_url");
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
    async fn connect_exchanges_the_launch_url_without_persisting_a_session() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());

        connect_to(&mock, dir.paths()).await.unwrap();

        assert!(
            !dir.0.join("session").exists(),
            "TUI never writes a newly exchanged cookie back to disk"
        );
        assert_eq!(
            std::fs::read_dir(&dir.0).unwrap().count(),
            1,
            "nonexistent parent directories must not be created"
        );
        assert_eq!(mock.call_args("session/list"), json!({ "_request": {} }));

        // DSH 重启后旧 token 作废；因为不落盘，只能等待新的启动行。
        mock.rotate_launch_token("token-b");
        let result = connect_to(&mock, dir.paths()).await;
        assert!(matches!(result, Err(ConnectError::Unauthorized)));
    }

    #[tokio::test]
    async fn connect_reports_revoked_sessions_and_dead_servers() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        dir.write_valid_session(&mock);
        connect_to(&mock, dir.paths()).await.unwrap();

        // 启动行已过期但保存的会话仍有效时，连接继续可用。
        mock.rotate_launch_token("token-b");
        connect_to(&mock, dir.paths())
            .await
            .expect("the saved session still works after the launch token rotates");

        // 会话又被吊销：只能请用户重新登录。
        mock.revoke_sessions();
        let result = connect_to(&mock, dir.paths()).await;
        assert!(matches!(result, Err(ConnectError::Unauthorized)));

        // 没有在运行的 dsh web：只有会话 cookie，没有启动行可回退。
        let dead = url::Url::parse("http://127.0.0.1:9/").unwrap();
        let orphan = TempDir::new();
        orphan.write_session_to(&orphan.0, &dead, "v1.a.sig");
        let result = connect_to_dead(&orphan.paths(), dead).await;
        assert!(matches!(result, Err(ConnectError::Unreachable)));
    }

    async fn connect_to_dead(
        paths: &CredentialPaths,
        base: url::Url,
    ) -> Result<DshClient, ConnectError> {
        let credentials = Credentials::load(paths, base)?;
        connect_without_persist(&credentials).await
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

    /// 会话文件损坏不该挡住重新登录：启动行仍然有效就能换到新会话，且不改写原文件。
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
        assert_eq!(
            std::fs::read_to_string(&session).unwrap(),
            "{ not a cookie\n",
            "the read-only TUI leaves the corrupt session file untouched"
        );
    }

    /// 启动行文件读不出来时，已保存的会话 cookie 仍能直接连上（DSH 重启后的常态）。
    #[tokio::test]
    async fn an_unreadable_launch_url_does_not_block_a_saved_session() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_launch_url(&mock, &mock.launch_token());
        dir.write_valid_session(&mock);
        connect_to(&mock, dir.paths()).await.unwrap();
        // DSH 重启后启动行已过期，而启动行文件又被改坏了。
        mock.rotate_launch_token("token-b");
        std::fs::write(dir.0.join("launch-url"), "not a url\n").unwrap();

        let credentials = Credentials::load(&dir.paths(), mock.base.clone()).unwrap();
        connect_without_persist(&credentials)
            .await
            .expect("the saved session still works without the launch URL");
    }

    /// 给别的 host:port 签发的会话不会被发出去；没有启动行可换新会话时如实报告尚未登录。
    #[tokio::test]
    async fn a_session_minted_for_another_authority_is_never_sent() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        dir.write_valid_session(&mock);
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
        connect_without_persist(&credentials)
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
        connect_without_persist(&credentials)
            .await
            .expect("a fresh cookie is minted for the new address");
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

    /// 优先使用 `dsh-tui` 自己的凭据目录；缺失时只读探测 `bot-glance`，绝不写入任何目录。
    #[tokio::test]
    async fn credentials_prefer_dsh_tui_and_fall_back_to_bot_glance_read_only() {
        let mock = spawn_mock().await;
        let dir = TempDir::new();
        let primary = dir.0.join("dsh-tui");
        let fallback = dir.0.join("bot-glance");
        let paths = CredentialPaths {
            dirs: vec![primary.clone(), fallback.clone()],
        };

        dir.write_launch_url_to(&fallback, &mock.base, &mock.launch_token());
        dir.write_valid_session(&mock);
        let fallback_session = std::fs::read_to_string(dir.0.join("session")).unwrap();
        std::fs::remove_file(dir.0.join("session")).unwrap();
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(fallback.join("session"), &fallback_session).unwrap();
        std::fs::set_permissions(
            fallback.join("session"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();

        // 只有 bot-glance 有凭据：只读加载并连接成功。
        let credentials = Credentials::load(&paths, mock.base.clone()).unwrap();
        assert_eq!(
            credentials.launch_url.as_ref().unwrap().token(),
            mock.launch_token()
        );
        assert!(credentials.session.is_some());
        connect_without_persist(&credentials).await.unwrap();
        assert!(
            !primary.exists(),
            "fallback connects must not create dsh-tui dir"
        );
        assert!(!fallback.join("launch-url.tmp").exists());
        let before: Vec<_> = std::fs::read_dir(&fallback)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(before.len(), 2, "bot-glance stays read-only");

        // dsh-tui 自己的 launch-url 优先于 bot-glance。
        dir.write_launch_url_to(&primary, &mock.base, "primary-token");
        let credentials = Credentials::load(&paths, mock.base.clone()).unwrap();
        assert_eq!(
            credentials.launch_url.as_ref().unwrap().token(),
            "primary-token"
        );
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
}

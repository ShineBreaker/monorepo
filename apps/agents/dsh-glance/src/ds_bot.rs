//! DS-Bot 插件对接：当 DS-Bot 装在 DSH 上且用户把桌宠绑定到某个 bot 时，
//! 快捷输入改走它的本地 API（`POST /v1/bots/{id}/messages`），上下文/会话/压缩全部交给插件管理。
//!
//! 端点发现顺序与 DS-Bot CLI 一致：显式配置 → `DS_BOT_API_ENDPOINT` → 候选 DSH home 的 `bot/api-endpoint.json`。
//! token 取显式配置，否则环境变量 [`TOKEN_ENV`]。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// DS-Bot API 默认监听端口（仅用于文档与默认值提示）。
pub const DEFAULT_PORT: u16 = 17830;
/// token 环境变量名。
pub const TOKEN_ENV: &str = "DS_BOT_API_TOKEN";
/// 普通（非流式）JSON 请求的总超时；SSE 请求不设总超时以免截断事件流。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// 已解析的 DS-Bot 连接信息。
#[derive(Clone, PartialEq, Eq)]
pub struct DsBotEndpoint {
    pub base_url: String,
    pub token: String,
}

impl std::fmt::Debug for DsBotEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DsBotEndpoint")
            .field("base_url", &self.base_url)
            .field("token", &"***")
            .finish()
    }
}

/// 从 `api-endpoint.json` 里读出的字段。
#[derive(Deserialize)]
struct EndpointFile {
    #[serde(rename = "baseUrl")]
    base_url: Option<String>,
}

/// 判断 URL 是否是本机 http 地址（与配置校验一致）。
pub fn is_loopback_http(value: &str) -> bool {
    match url::Url::parse(value) {
        Ok(url) => {
            url.scheme() == "http"
                && url.host_str().is_some_and(|host| {
                    host == "127.0.0.1" || host == "localhost" || host == "[::1]"
                })
        }
        Err(_) => false,
    }
}

/// 从单个 DSH home 的 `bot/api-endpoint.json` 里找端点；文件缺失或损坏返回 None。
pub fn discover_base_url(dsh_home: &Path) -> Option<String> {
    match discover_base_url_in(&[dsh_home.to_path_buf()]) {
        Discovery::Found(base_url) => Some(base_url),
        Discovery::Invalid | Discovery::Missing => None,
    }
}

enum Discovery {
    Found(String),
    Invalid,
    Missing,
}

fn discover_base_url_in(homes: &[PathBuf]) -> Discovery {
    let mut invalid = false;
    for home in homes {
        let file = home.join("bot").join("api-endpoint.json");
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<EndpointFile>(&text) else {
            continue;
        };
        let Some(base) = parsed.base_url else {
            continue;
        };
        if is_loopback_http(&base) {
            return Discovery::Found(base.trim_end_matches('/').to_owned());
        }
        invalid = true;
    }
    if invalid {
        Discovery::Invalid
    } else {
        Discovery::Missing
    }
}

/// 绑定配置无法使用时向用户解释的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsBotBindingError {
    EndpointMissing,
    EndpointInvalid,
    TokenMissing,
}

fn normalize_local_http(value: &str) -> Result<String, DsBotBindingError> {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.is_empty() || !is_loopback_http(trimmed) {
        return Err(DsBotBindingError::EndpointInvalid);
    }
    Ok(trimmed.to_owned())
}

/// 解析绑定所需的端点与 token；失败时区分端点缺失、端点非法与 token 缺失。
pub fn resolve_binding(
    configured_endpoint: &str,
    configured_token: &str,
    homes: &[PathBuf],
    env_endpoint: Option<&str>,
    env_token: Option<&str>,
) -> Result<DsBotEndpoint, DsBotBindingError> {
    let base_url = if !configured_endpoint.trim().is_empty() {
        normalize_local_http(configured_endpoint)?
    } else if let Some(endpoint) = env_endpoint
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        normalize_local_http(endpoint)?
    } else {
        match discover_base_url_in(homes) {
            Discovery::Found(base) => base,
            Discovery::Invalid => return Err(DsBotBindingError::EndpointInvalid),
            Discovery::Missing => return Err(DsBotBindingError::EndpointMissing),
        }
    };
    let token = if !configured_token.trim().is_empty() {
        configured_token.trim().to_owned()
    } else if let Some(token) = env_token.map(str::trim).filter(|value| !value.is_empty()) {
        token.to_owned()
    } else {
        return Err(DsBotBindingError::TokenMissing);
    };
    Ok(DsBotEndpoint { base_url, token })
}

/// 组合配置与环境变量得到最终端点；缺 token 或缺 base url 返回 None。
pub fn resolve(
    configured_endpoint: &str,
    configured_token: &str,
    dsh_home: &Path,
    env_token: Option<String>,
) -> Option<DsBotEndpoint> {
    let homes = [dsh_home.to_path_buf()];
    resolve_binding(
        configured_endpoint,
        configured_token,
        &homes,
        None,
        env_token.as_deref(),
    )
    .ok()
}

/// 按优先级构造 `api-endpoint.json` 的候选 DSH home 目录，并去重。
pub fn candidate_homes(
    configured_home: &Path,
    env_home: Option<&Path>,
    home_directory: Option<&Path>,
) -> Vec<PathBuf> {
    let mut homes = Vec::new();
    let mut push = |path: PathBuf| {
        if !path.as_os_str().is_empty() && !homes.iter().any(|existing| existing == &path) {
            homes.push(path);
        }
    };
    push(configured_home.to_path_buf());
    if let Some(home) = env_home {
        push(home.to_path_buf());
    }
    if let Some(home) = home_directory {
        push(home.join(".local").join("share").join("dsh"));
        push(home.join(".dsh"));
        push(home.join(".ds-bot"));
    }
    homes
}

/// `GET /v1/bots` 的单个 bot。
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct BotSummary {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default, rename = "isMain")]
    pub is_main: bool,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, rename = "activeTaskCount")]
    pub active_task_count: u32,
    #[serde(default, rename = "sessionId")]
    pub session_id: Option<String>,
}

#[derive(Deserialize)]
struct BotsResponse {
    #[serde(default)]
    bots: Vec<BotSummary>,
}

/// 列出可用 bot。网络/鉴权失败返回错误文本。
pub async fn list_bots(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
) -> Result<Vec<BotSummary>, String> {
    let response = http
        .get(format!("{}/v1/bots", endpoint.base_url))
        .bearer_auth(&endpoint.token)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let parsed: BotsResponse = response.json().await.map_err(|error| error.to_string())?;
    Ok(parsed.bots)
}

/// 向绑定的 bot 发一条消息（可选等待/流式）。返回原始 JSON 响应。
pub async fn send_message(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    bot_id: &str,
    text: &str,
) -> Result<Value, String> {
    let response = http
        .post(format!(
            "{}/v1/bots/{}/messages",
            endpoint.base_url,
            urlencode(bot_id)
        ))
        .bearer_auth(&endpoint.token)
        .json(&json!({ "text": text }))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    response.json().await.map_err(|error| error.to_string())
}

/// 最小百分号编码，只处理路径段里可能出现的保留字符。
fn urlencode(segment: &str) -> String {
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

// ===== 错误 =====

/// DS-Bot API 调用错误。`Http` 保留服务端 `{error:{code,message}}` 的 code/message；
/// `Config` 复用绑定解析错误；`Network` 为 reqwest/连接错误文本；`Protocol` 为响应/SSE 形状错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DsBotApiError {
    Config(DsBotBindingError),
    Network(String),
    Http {
        status: u16,
        code: Option<String>,
        message: Option<String>,
    },
    Protocol(String),
}

impl DsBotApiError {
    pub fn status(&self) -> Option<u16> {
        match self {
            DsBotApiError::Http { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn code(&self) -> Option<&str> {
        match self {
            DsBotApiError::Http { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            DsBotApiError::Http { message, .. } => message.as_deref(),
            _ => None,
        }
    }

    pub fn is_unauthorized(&self) -> bool {
        self.status() == Some(401)
    }

    pub fn is_forbidden(&self) -> bool {
        self.status() == Some(403)
    }

    pub fn is_conflict(&self) -> bool {
        self.status() == Some(409)
    }

    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }
}

fn network_error(error: reqwest::Error) -> DsBotApiError {
    DsBotApiError::Network(error.to_string())
}

#[derive(Deserialize)]
struct ApiErrorEnvelope {
    #[serde(default)]
    error: Option<ApiErrorBody>,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// 把非成功响应转成 `Http` 错误；错误体不是合法 `{error:{code?,message?}}` 时保留状态码。
/// 错误体读取有界超时，避免响应头后挂起的错误响应长期占用流任务。
async fn api_error_from_response(response: reqwest::Response) -> DsBotApiError {
    api_error_from_response_with_timeout(response, REQUEST_TIMEOUT).await
}

async fn api_error_from_response_with_timeout(
    response: reqwest::Response,
    timeout: Duration,
) -> DsBotApiError {
    let status = response.status().as_u16();
    let parsed = match tokio::time::timeout(timeout, response.text()).await {
        Ok(Ok(text)) => serde_json::from_str::<ApiErrorEnvelope>(&text).ok(),
        Ok(Err(_)) | Err(_) => None,
    };
    let (code, message) = match parsed.and_then(|envelope| envelope.error) {
        Some(body) => (body.code, body.message),
        None => (None, None),
    };
    DsBotApiError::Http {
        status,
        code,
        message,
    }
}

async fn send_with_timeout(
    request: reqwest::RequestBuilder,
) -> Result<reqwest::Response, DsBotApiError> {
    request
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(network_error)
}

async fn finish_json<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, DsBotApiError> {
    if !response.status().is_success() {
        return Err(api_error_from_response(response).await);
    }
    response
        .json::<T>()
        .await
        .map_err(|error| DsBotApiError::Protocol(error.to_string()))
}

fn ensure_event_stream(response: reqwest::Response) -> Result<reqwest::Response, DsBotApiError> {
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !content_type.starts_with("text/event-stream") {
        return Err(DsBotApiError::Protocol(format!(
            "unexpected-content-type:{content_type}"
        )));
    }
    Ok(response)
}

fn endpoint_url(endpoint: &DsBotEndpoint, path: &str) -> String {
    format!("{}{}", endpoint.base_url, path)
}

// ===== 健康 / 机器人列表 =====

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct DsBotHealth {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, rename = "apiVersion")]
    pub api_version: String,
    #[serde(default, rename = "pluginVersion")]
    pub plugin_version: String,
    #[serde(default, rename = "holdsLock")]
    pub holds_lock: bool,
    #[serde(default, rename = "uptimeSec")]
    pub uptime_sec: u64,
}

/// `GET /v1/health`（仅需有效 Bearer token；tokenId 等字段忽略，不进入 UI）。
pub async fn fetch_health(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
) -> Result<DsBotHealth, DsBotApiError> {
    let request = http
        .get(endpoint_url(endpoint, "/v1/health"))
        .bearer_auth(&endpoint.token);
    let response = send_with_timeout(request).await?;
    finish_json(response).await
}

/// `GET /v1/bots`（需要 `read` scope）；与既有 `list_bots` 并存，后者保持原样。
pub async fn fetch_bots(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
) -> Result<Vec<BotSummary>, DsBotApiError> {
    #[derive(Deserialize)]
    struct BotsEnvelope {
        #[serde(default)]
        bots: Vec<BotSummary>,
    }
    let request = http
        .get(endpoint_url(endpoint, "/v1/bots"))
        .bearer_auth(&endpoint.token);
    let response = send_with_timeout(request).await?;
    let parsed: BotsEnvelope = finish_json(response).await?;
    Ok(parsed.bots)
}

// ===== 历史分页 =====

/// 服务端不透明游标（JSON 形状只允许 part 与可选 beforeSeq；服务端 validateCursor 会拒绝多余键）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryCursor {
    pub part: u64,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "beforeSeq")]
    pub before_seq: Option<u64>,
}

/// 历史消息条目。保留已知字段，未知字段进入 `extra`；文本/角色映射在 TUI 渲染层完成。
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct HistoryItem {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub time: Option<serde_json::Value>,
    #[serde(default)]
    pub images: Option<u32>,
    #[serde(default, rename = "imageRefs")]
    pub image_refs: Vec<serde_json::Value>,
    #[serde(default, rename = "fileRefs")]
    pub file_refs: Vec<serde_json::Value>,
    #[serde(default)]
    pub view: Option<serde_json::Value>,
    /// view/closed 等卡片类型的标题（服务端放在顶层 `title`，不是 view.title）。
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default)]
    pub turn: Option<u64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct HistoryResponse {
    #[serde(default, rename = "botId")]
    pub bot_id: String,
    #[serde(default)]
    pub items: Vec<HistoryItem>,
    #[serde(default)]
    pub cursor: Option<HistoryCursor>,
}

fn clamp_history_limit(limit: u32) -> u32 {
    limit.clamp(1, 200)
}

/// `GET /v1/bots/{bot_id}/messages?limit=&cursor=`（需要 `read` scope）。
/// `limit` 在本地夹到 1..=200（None 则省略，服务端默认 60）；`cursor` 序列化为 JSON 字符串放进 query。
pub async fn fetch_history(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    bot_id: &str,
    cursor: Option<&HistoryCursor>,
    limit: Option<u32>,
) -> Result<HistoryResponse, DsBotApiError> {
    let mut query: Vec<(&str, String)> = Vec::new();
    if let Some(limit) = limit {
        query.push(("limit", clamp_history_limit(limit).to_string()));
    }
    if let Some(cursor) = cursor {
        let encoded = serde_json::to_string(cursor)
            .map_err(|error| DsBotApiError::Protocol(error.to_string()))?;
        query.push(("cursor", encoded));
    }
    let mut request = http
        .get(endpoint_url(
            endpoint,
            &format!("/v1/bots/{}/messages", urlencode(bot_id)),
        ))
        .bearer_auth(&endpoint.token);
    if !query.is_empty() {
        request = request.query(&query);
    }
    let response = send_with_timeout(request).await?;
    finish_json(response).await
}

// ===== SSE 解码与 run 事件模型 =====

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseFrame {
    /// 当前帧显式携带的 SSE `id:` 值；没有 `id:` 行时为 `None`（不继承前帧，避免无 id 的控制/未知帧被按 seq 去重误丢）。
    pub id: Option<String>,
    /// `event:` 值，缺省为 `"message"`。
    pub event: String,
    /// 多行 `data:` 以 `\n` 连接后的原始文本。
    pub data: String,
}

/// 增量 SSE 解码器：输入可任意切分的字节片段（含 UTF-8 多字节字符被切断），输出完整帧。
/// 处理 `: keepalive` 注释、CRLF/LF/CR 行尾、多行 data、未知字段与空行分发；不认识的 event 原样保留。
#[derive(Clone, Debug, Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    skip_lf: bool,
    event: String,
    data: String,
    data_lines: usize,
    event_id: Option<String>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入字节分片；注释行按字节忽略（不要求 UTF-8），其余行在完整后才做 UTF-8 解码，
    /// 非法序列按 WHATWG SSE 规则替换为 U+FFFD（不因坏字节丢弃同批已解出的帧）；
    /// 只有空行才会提交事件帧（`data` 多行以 `\n` 连接）。
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<Vec<SseFrame>, DsBotApiError> {
        let mut frames = Vec::new();
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\n' => self.commit_line(&mut frames),
                b'\r' => {
                    self.commit_line(&mut frames);
                    self.skip_lf = true;
                }
                _ => self.line.push(byte),
            }
        }
        Ok(frames)
    }

    /// 流结束（EOF/断流）：按 SSE 规范丢弃未由空行提交的 pending event、残留未换行字节与临时缓冲；
    /// 不产生任何帧、不报错。
    pub fn finish(&mut self) {
        self.line.clear();
        self.skip_lf = false;
        self.event.clear();
        self.data.clear();
        self.data_lines = 0;
        self.event_id = None;
    }

    fn commit_line(&mut self, frames: &mut Vec<SseFrame>) {
        let line_bytes = std::mem::take(&mut self.line);
        if line_bytes.is_empty() {
            self.dispatch(frames);
            return;
        }
        // 注释行可能夹带任意坏字节，按字节识别后直接忽略，不做严格 UTF-8 解码。
        if line_bytes.starts_with(b":") {
            return;
        }
        let line = String::from_utf8_lossy(&line_bytes);
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => self.event = value.to_owned(),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.data_lines += 1;
            }
            "id" if !value.contains('\0') => {
                self.event_id = Some(value.to_owned());
            }
            _ => {}
        }
    }

    fn dispatch(&mut self, frames: &mut Vec<SseFrame>) {
        let id = self.event_id.take();
        if self.data_lines == 0 {
            self.event.clear();
            return;
        }
        let mut data = std::mem::take(&mut self.data);
        if data.ends_with('\n') {
            data.pop();
        }
        let event = if self.event.is_empty() {
            "message".to_owned()
        } else {
            std::mem::take(&mut self.event)
        };
        self.data_lines = 0;
        frames.push(SseFrame { id, event, data });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingKind {
    Approval,
    Question,
    View,
    Secret,
    BrowserHold,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOption {
    pub label: String,
    pub description: Option<String>,
}

/// `human.required` 的 `pendingAction`。`canRespondViaApi` 缺失按 false（安全默认，绝不假装可应答）。
#[derive(Clone, Debug, PartialEq)]
pub struct PendingAction {
    pub kind: PendingKind,
    pub action_id: String,
    pub summary: String,
    pub options: Vec<PendingOption>,
    pub can_respond_via_api: bool,
    pub bot_id: Option<String>,
    pub session_id: Option<String>,
    pub raw: serde_json::Value,
}

impl PendingAction {
    /// 由任意 JSON 对象/值构造；缺失或类型不符的字段按空/false 处理，保留原始 raw。
    pub fn from_value(value: &serde_json::Value) -> Self {
        let kind = match value.get("kind").and_then(Value::as_str) {
            Some("approval") => PendingKind::Approval,
            Some("question") => PendingKind::Question,
            Some("view") => PendingKind::View,
            Some("secret") => PendingKind::Secret,
            Some("browser_hold") => PendingKind::BrowserHold,
            Some(other) => PendingKind::Unknown(other.to_owned()),
            None => PendingKind::Unknown(String::new()),
        };
        let options = value
            .get("options")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_pending_option).collect())
            .unwrap_or_default();
        PendingAction {
            kind,
            action_id: value
                .get("actionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            summary: value
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            options,
            can_respond_via_api: value
                .get("canRespondViaApi")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            bot_id: value
                .get("botId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            session_id: value
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw: value.clone(),
        }
    }

    /// 仅 approval/question 且 canRespondViaApi == true 才允许走 API 应答。
    pub fn is_api_answerable(&self) -> bool {
        self.can_respond_via_api
            && matches!(self.kind, PendingKind::Approval | PendingKind::Question)
    }
}

fn parse_pending_option(value: &Value) -> Option<PendingOption> {
    match value {
        Value::String(label) if !label.is_empty() => Some(PendingOption {
            label: label.clone(),
            description: None,
        }),
        Value::Object(map) => {
            let label = map.get("label").and_then(Value::as_str)?;
            if label.is_empty() {
                return None;
            }
            Some(PendingOption {
                label: label.to_owned(),
                description: map
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        }
        _ => None,
    }
}

impl<'de> Deserialize<'de> for PendingAction {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::from_value(&value))
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct RunOutput {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, rename = "fullFileRef")]
    pub full_file_ref: Option<String>,
    #[serde(default)]
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub deliverables: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RunError {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Queued,
    Running,
    WaitingHuman,
    Completed,
    Failed,
    Stopped,
    NeedsVerification,
    Unknown(String),
}

impl RunStatus {
    fn from_wire(status: &str) -> Self {
        match status {
            "queued" => RunStatus::Queued,
            "running" => RunStatus::Running,
            "waiting_human" => RunStatus::WaitingHuman,
            "completed" => RunStatus::Completed,
            "failed" => RunStatus::Failed,
            "stopped" => RunStatus::Stopped,
            "needs_verification" => RunStatus::NeedsVerification,
            other => RunStatus::Unknown(other.to_owned()),
        }
    }
}

/// `GET /v1/runs/{id}` 与 respond/cancel 的返回体（`toPublicView`）。
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct RunView {
    #[serde(default, rename = "runId")]
    pub run_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub target: Option<serde_json::Value>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default, rename = "sessionId")]
    pub session_id: Option<String>,
    #[serde(default, rename = "partId")]
    pub part_id: Option<String>,
    #[serde(default, rename = "taskId")]
    pub task_id: Option<String>,
    #[serde(default)]
    pub output: RunOutput,
    #[serde(default, rename = "pendingAction")]
    pub pending_action: Option<PendingAction>,
    #[serde(default)]
    pub error: Option<RunError>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(default, rename = "finishedAt")]
    pub finished_at: Option<String>,
}

impl RunView {
    pub fn run_status(&self) -> RunStatus {
        RunStatus::from_wire(&self.status)
    }

    /// Completed | Failed | Stopped（与服务端 TERMINAL_STATUSES 一致）。
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.run_status(),
            RunStatus::Completed | RunStatus::Failed | RunStatus::Stopped
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunEvent {
    RunStarted {
        run_id: String,
        session_id: Option<String>,
        part_id: Option<String>,
        task_id: Option<String>,
        turn: Option<u64>,
    },
    Delta {
        run_id: String,
        session_id: Option<String>,
        text: String,
    },
    HumanRequired {
        run_id: String,
        pending_action: PendingAction,
    },
    RunResumed {
        run_id: String,
        status: Option<String>,
    },
    RunCompleted {
        run_id: String,
        output: RunOutput,
        error: Option<RunError>,
    },
    RunFailed {
        run_id: String,
        output: RunOutput,
        error: Option<RunError>,
    },
    RunStopped {
        run_id: String,
        output: RunOutput,
        error: Option<RunError>,
    },
    Unknown {
        event: String,
        run_id: Option<String>,
        data: serde_json::Value,
    },
}

impl RunEvent {
    pub fn run_id(&self) -> Option<&str> {
        match self {
            RunEvent::RunStarted { run_id, .. }
            | RunEvent::Delta { run_id, .. }
            | RunEvent::HumanRequired { run_id, .. }
            | RunEvent::RunResumed { run_id, .. }
            | RunEvent::RunCompleted { run_id, .. }
            | RunEvent::RunFailed { run_id, .. }
            | RunEvent::RunStopped { run_id, .. } => Some(run_id),
            RunEvent::Unknown { run_id, .. } => run_id.as_deref(),
        }
    }
}

/// 从帧的 data JSON 的 runId，或帧 id 的最后 `:` 之前部分提取 runId。
pub fn run_id_from_frame(frame: &SseFrame) -> Option<String> {
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&frame.data) {
        if let Some(run_id) = map
            .get("runId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            return Some(run_id.to_owned());
        }
    }
    let id = frame.id.as_deref()?;
    let (prefix, _) = id.rsplit_once(':')?;
    (!prefix.is_empty()).then(|| prefix.to_owned())
}

fn parse_event_object(data: &str) -> Result<serde_json::Map<String, Value>, DsBotApiError> {
    match serde_json::from_str::<Value>(data)
        .map_err(|error| DsBotApiError::Protocol(error.to_string()))?
    {
        Value::Object(map) => Ok(map),
        _ => Err(DsBotApiError::Protocol("event-data-not-object".to_owned())),
    }
}

fn event_run_id(map: &serde_json::Map<String, Value>) -> Result<String, DsBotApiError> {
    match map.get("runId") {
        Some(Value::String(run_id)) if !run_id.is_empty() => Ok(run_id.clone()),
        _ => Err(DsBotApiError::Protocol("missing-run-id".to_owned())),
    }
}

fn optional_event_string(
    map: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, DsBotApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(DsBotApiError::Protocol(format!("field-not-string:{key}"))),
    }
}

fn required_event_string(
    map: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, DsBotApiError> {
    match map.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        _ => Err(DsBotApiError::Protocol(format!("field-not-string:{key}"))),
    }
}

fn optional_event_u64(
    map: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<u64>, DsBotApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| DsBotApiError::Protocol(format!("field-not-u64:{key}"))),
        Some(_) => Err(DsBotApiError::Protocol(format!("field-not-u64:{key}"))),
    }
}

fn parse_event_output(map: &serde_json::Map<String, Value>) -> Result<RunOutput, DsBotApiError> {
    match map.get("output") {
        None | Some(Value::Null) => Ok(RunOutput::default()),
        Some(value) => serde_json::from_value::<RunOutput>(value.clone())
            .map_err(|error| DsBotApiError::Protocol(error.to_string())),
    }
}

fn parse_event_error(
    map: &serde_json::Map<String, Value>,
) -> Result<Option<RunError>, DsBotApiError> {
    match map.get("error") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value::<RunError>(value.clone())
            .map(Some)
            .map_err(|error| DsBotApiError::Protocol(error.to_string())),
    }
}

/// 解析一帧。已知事件：data 必须是 JSON 对象，关键字段缺失/类型错误返回 Protocol；
/// 未知事件：data 尽量解析为 JSON，解析失败则存 `Value::String(data)`，永不因未知事件报错。
pub fn parse_run_event(frame: &SseFrame) -> Result<RunEvent, DsBotApiError> {
    match frame.event.as_str() {
        "run.started" => {
            let map = parse_event_object(&frame.data)?;
            let run_id = event_run_id(&map)?;
            Ok(RunEvent::RunStarted {
                run_id,
                session_id: optional_event_string(&map, "sessionId")?,
                part_id: optional_event_string(&map, "partId")?,
                task_id: optional_event_string(&map, "taskId")?,
                turn: optional_event_u64(&map, "turn")?,
            })
        }
        "delta" => {
            let map = parse_event_object(&frame.data)?;
            let run_id = event_run_id(&map)?;
            Ok(RunEvent::Delta {
                run_id,
                session_id: optional_event_string(&map, "sessionId")?,
                text: required_event_string(&map, "text")?,
            })
        }
        "human.required" => {
            let map = parse_event_object(&frame.data)?;
            let run_id = event_run_id(&map)?;
            let pending_action = match map.get("pendingAction") {
                Some(value @ Value::Object(_)) => PendingAction::from_value(value),
                _ => return Err(DsBotApiError::Protocol("missing-pending-action".to_owned())),
            };
            Ok(RunEvent::HumanRequired {
                run_id,
                pending_action,
            })
        }
        "run.resumed" => {
            let map = parse_event_object(&frame.data)?;
            let run_id = event_run_id(&map)?;
            Ok(RunEvent::RunResumed {
                run_id,
                status: optional_event_string(&map, "status")?,
            })
        }
        // 服务端对重启后待核验的 run 发送 `run.needs_verification`（toPublicView），且不会自行结束 SSE；
        // TUI 将其作为失败终态处理，展示服务端 error 并结束本轮。
        "run.completed" | "run.failed" | "run.stopped" | "run.needs_verification" => {
            let map = parse_event_object(&frame.data)?;
            let run_id = event_run_id(&map)?;
            let output = parse_event_output(&map)?;
            let error = parse_event_error(&map)?;
            Ok(match frame.event.as_str() {
                "run.completed" => RunEvent::RunCompleted {
                    run_id,
                    output,
                    error,
                },
                "run.failed" | "run.needs_verification" => RunEvent::RunFailed {
                    run_id,
                    output,
                    error,
                },
                _ => RunEvent::RunStopped {
                    run_id,
                    output,
                    error,
                },
            })
        }
        _ => {
            let (data, data_run_id) = match serde_json::from_str::<Value>(&frame.data) {
                Ok(value) => {
                    let run_id = value
                        .get("runId")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned);
                    (value, run_id)
                }
                Err(_) => (Value::String(frame.data.clone()), None),
            };
            let run_id = data_run_id.or_else(|| run_id_from_frame(frame));
            Ok(RunEvent::Unknown {
                event: frame.event.clone(),
                run_id,
                data,
            })
        }
    }
}

// ===== 流式请求 / 续流 / 查询 / 控制 =====

/// `POST /v1/bots/{bot_id}/messages`，body `{"text": text, "stream": true}`，`Accept: text/event-stream`；
/// 需要 `message` scope。非 2xx 先读取错误体映射为 `DsBotApiError::Http`；成功返回原始 SSE `Response`，
/// 调用方用 `response.chunk().await` 读取并喂 `SseDecoder`（依赖 reqwest `stream` feature）。
pub async fn send_message_stream(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    bot_id: &str,
    text: &str,
) -> Result<reqwest::Response, DsBotApiError> {
    let request = http
        .post(endpoint_url(
            endpoint,
            &format!("/v1/bots/{}/messages", urlencode(bot_id)),
        ))
        .bearer_auth(&endpoint.token)
        .header(reqwest::header::ACCEPT, "text/event-stream")
        .json(&json!({ "text": text, "stream": true }));
    let response = request.send().await.map_err(network_error)?;
    if !response.status().is_success() {
        return Err(api_error_from_response(response).await);
    }
    ensure_event_stream(response)
}

/// `GET /v1/runs/{run_id}/events`，可选 `Last-Event-ID` 请求头（需要 `read` scope）。
pub async fn subscribe_run_events(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    run_id: &str,
    last_event_id: Option<&str>,
) -> Result<reqwest::Response, DsBotApiError> {
    let mut request = http
        .get(endpoint_url(
            endpoint,
            &format!("/v1/runs/{}/events", urlencode(run_id)),
        ))
        .bearer_auth(&endpoint.token)
        .header(reqwest::header::ACCEPT, "text/event-stream");
    if let Some(last_event_id) = last_event_id {
        request = request.header("Last-Event-ID", last_event_id);
    }
    let response = request.send().await.map_err(network_error)?;
    if !response.status().is_success() {
        return Err(api_error_from_response(response).await);
    }
    ensure_event_stream(response)
}

/// `GET /v1/runs/{run_id}`（需要 `read` scope）。
pub async fn fetch_run(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    run_id: &str,
) -> Result<RunView, DsBotApiError> {
    let request = http
        .get(endpoint_url(
            endpoint,
            &format!("/v1/runs/{}", urlencode(run_id)),
        ))
        .bearer_auth(&endpoint.token);
    let response = send_with_timeout(request).await?;
    finish_json(response).await
}

/// `POST /v1/runs/{run_id}/cancel`（需要 `message` scope）。
pub async fn cancel_run(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    run_id: &str,
) -> Result<RunView, DsBotApiError> {
    let request = http
        .post(endpoint_url(
            endpoint,
            &format!("/v1/runs/{}/cancel", urlencode(run_id)),
        ))
        .bearer_auth(&endpoint.token);
    let response = send_with_timeout(request).await?;
    finish_json(response).await
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalChoice {
    Allow,
    Reject,
}

/// 应答载荷：精确对应需求中的三种 question 形状与 approval choice。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RespondAnswer {
    /// body: {"actionId": ..., "choice": "allow" | "reject"}
    Approval(ApprovalChoice),
    /// body: {"actionId": ..., "answer": "<文本>"}
    Text(String),
    /// body: {"actionId": ..., "answer": {"selected": [...]}}
    Selected(Vec<String>),
    /// body: {"actionId": ..., "answer": {"custom": "..."}}
    Custom(String),
}

fn respond_body(action_id: &str, answer: &RespondAnswer) -> Value {
    match answer {
        RespondAnswer::Approval(choice) => json!({
            "actionId": action_id,
            "choice": match choice {
                ApprovalChoice::Allow => "allow",
                ApprovalChoice::Reject => "reject",
            },
        }),
        RespondAnswer::Text(text) => json!({ "actionId": action_id, "answer": text }),
        RespondAnswer::Selected(labels) => json!({
            "actionId": action_id,
            "answer": { "selected": labels },
        }),
        RespondAnswer::Custom(text) => json!({
            "actionId": action_id,
            "answer": { "custom": text },
        }),
    }
}

/// `POST /v1/runs/{run_id}/respond`（需要 `card:respond`；approval 动作另需 `approval` scope）。
/// 非 2xx 保留 400/403/409 的 code/message 供 UI 显示，绝不把错误当成成功。
pub async fn respond_run(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    run_id: &str,
    action_id: &str,
    answer: RespondAnswer,
) -> Result<RunView, DsBotApiError> {
    let request = http
        .post(endpoint_url(
            endpoint,
            &format!("/v1/runs/{}/respond", urlencode(run_id)),
        ))
        .bearer_auth(&endpoint.token)
        .json(&respond_body(action_id, &answer));
    let response = send_with_timeout(request).await?;
    finish_json(response).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_home(text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsbot-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("bot")).unwrap();
        std::fs::write(dir.join("bot").join("api-endpoint.json"), text).unwrap();
        dir
    }

    #[test]
    fn loopback_http_accepts_only_local_http() {
        assert!(is_loopback_http("http://127.0.0.1:17830"));
        assert!(is_loopback_http("http://localhost:17830"));
        assert!(!is_loopback_http("https://127.0.0.1:17830"));
        assert!(!is_loopback_http("http://example.com"));
    }

    #[test]
    fn discovers_endpoint_from_dsh_home() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830/"}"#);
        assert_eq!(
            discover_base_url(&home).as_deref(),
            Some("http://127.0.0.1:17830")
        );
    }

    #[test]
    fn missing_or_invalid_endpoint_file_yields_none() {
        let home = temp_home("not json");
        assert_eq!(discover_base_url(&home), None);
        assert_eq!(discover_base_url(Path::new("/nonexistent")), None);
    }

    #[test]
    fn resolve_prefers_configured_values_and_requires_token() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830"}"#);
        let resolved = resolve(
            "http://127.0.0.1:9000/",
            "tok",
            &home,
            Some("envtok".to_owned()),
        )
        .unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:9000");
        assert_eq!(resolved.token, "tok");
        // 未配置 token 时用环境变量。
        let from_env = resolve("", "", &home, Some("envtok".to_owned())).unwrap();
        assert_eq!(from_env.token, "envtok");
        // 都没有 token 则 None。
        assert_eq!(resolve("", "", &home, None), None);
        // 非 loopback 显式端点直接拒绝。
        assert_eq!(resolve("http://example.com", "tok", &home, None), None);
    }

    #[test]
    fn urlencode_escapes_reserved_characters() {
        assert_eq!(urlencode("bot-1"), "bot-1");
        assert_eq!(urlencode("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn resolve_binding_prefers_explicit_and_env_values_with_reasons() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830"}"#);
        let homes = [home.clone()];
        let explicit = resolve_binding(
            "http://127.0.0.1:9000/",
            "tok",
            &homes,
            Some("http://127.0.0.1:9001"),
            Some("envtok"),
        )
        .unwrap();
        assert_eq!(explicit.base_url, "http://127.0.0.1:9000");
        assert_eq!(explicit.token, "tok");

        let from_env = resolve_binding(
            "",
            "",
            &homes,
            Some("http://127.0.0.1:9001/"),
            Some("envtok"),
        )
        .unwrap();
        assert_eq!(from_env.base_url, "http://127.0.0.1:9001");
        assert_eq!(from_env.token, "envtok");

        assert_eq!(
            resolve_binding("", "", &homes, None, None),
            Err(DsBotBindingError::TokenMissing)
        );
        assert_eq!(
            resolve_binding("", "tok", &[], None, None),
            Err(DsBotBindingError::EndpointMissing)
        );
        assert_eq!(
            resolve_binding("http://example.com", "tok", &homes, None, None),
            Err(DsBotBindingError::EndpointInvalid)
        );
        assert_eq!(
            resolve_binding("", "tok", &homes, Some("http://example.com"), None),
            Err(DsBotBindingError::EndpointInvalid)
        );
    }

    #[test]
    fn resolve_binding_searches_candidate_homes_and_reports_invalid_endpoint_files() {
        let empty = temp_home("not json");
        let valid = temp_home(r#"{"baseUrl":"http://127.0.0.1:17831/"}"#);
        let homes = [empty.clone(), valid.clone()];
        let resolved = resolve_binding("", "tok", &homes, None, None).unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:17831");

        let invalid = temp_home(r#"{"baseUrl":"http://example.com"}"#);
        assert_eq!(
            resolve_binding("", "tok", std::slice::from_ref(&invalid), None, None),
            Err(DsBotBindingError::EndpointInvalid)
        );
        // 更靠前的候选文件损坏或地址非法时继续找后面的有效端点。
        let homes = [invalid, valid];
        let resolved = resolve_binding("", "tok", &homes, None, None).unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:17831");
    }

    #[test]
    fn candidate_homes_keep_order_and_dedupe() {
        let configured = PathBuf::from("/tmp/dsh-home");
        let user = PathBuf::from("/home/tester");
        let homes = candidate_homes(&configured, Some(&configured), Some(&user));
        assert_eq!(
            homes,
            vec![
                configured,
                user.join(".local").join("share").join("dsh"),
                user.join(".dsh"),
                user.join(".ds-bot"),
            ]
        );
        assert!(candidate_homes(Path::new(""), None, None).is_empty());
    }

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CapturedRequest {
        method: String,
        target: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl CapturedRequest {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }

        fn json_body(&self) -> Value {
            serde_json::from_slice(&self.body).expect("request body should be JSON")
        }

        fn query_pairs(&self) -> Vec<(String, String)> {
            let url = url::Url::parse(&format!("http://127.0.0.1{}", self.target))
                .expect("request target should be origin-form");
            url.query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect()
        }
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    fn test_endpoint(base_url: String) -> DsBotEndpoint {
        DsBotEndpoint {
            base_url,
            token: "test-token".to_owned(),
        }
    }

    fn raw_json_response(status: u16, body: &str) -> Vec<u8> {
        let reason = if (200..300).contains(&status) {
            "OK"
        } else {
            "Error"
        };
        format!(
            "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn json_response(status: u16, body: Value) -> Vec<u8> {
        raw_json_response(status, &body.to_string())
    }

    fn sse_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream; charset=utf-8\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    /// 最小单请求 HTTP mock：捕获完整请求后写回固定响应并关闭连接。
    async fn spawn_mock_http(response: Vec<u8>) -> (String, oneshot::Receiver<CapturedRequest>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let header_end = loop {
                let read = match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(read) => read,
                };
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    break position;
                }
            };
            let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let mut lines = head.split("\r\n");
            let mut request_line = lines.next().unwrap_or_default().split_whitespace();
            let method = request_line.next().unwrap_or_default().to_owned();
            let target = request_line.next().unwrap_or_default().to_owned();
            let mut headers = Vec::new();
            let mut content_length = 0usize;
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    let name = name.trim().to_ascii_lowercase();
                    let value = value.trim().to_owned();
                    if name == "content-length" {
                        content_length = value.parse().unwrap_or(0);
                    }
                    headers.push((name, value));
                }
            }
            let body_start = header_end + 4;
            while buffer.len() < body_start + content_length {
                let read = match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => read,
                };
                buffer.extend_from_slice(&chunk[..read]);
            }
            let body = buffer
                .get(body_start..body_start + content_length)
                .unwrap_or_default()
                .to_vec();
            let _ = sender.send(CapturedRequest {
                method,
                target,
                headers,
                body,
            });
            let _ = stream.write_all(&response).await;
            let _ = stream.shutdown().await;
        });
        (format!("http://{address}"), receiver)
    }

    fn sse(event: &str, data: &str) -> SseFrame {
        SseFrame {
            id: None,
            event: event.to_owned(),
            data: data.to_owned(),
        }
    }

    #[test]
    fn debug_output_redacts_endpoint_token() {
        let endpoint = DsBotEndpoint {
            base_url: "http://127.0.0.1:17830".to_owned(),
            token: "dsb_live_super_secret".to_owned(),
        };
        let debug = format!("{endpoint:?}");
        assert!(debug.contains("http://127.0.0.1:17830"));
        assert!(debug.contains("\"***\""));
        assert!(!debug.contains("dsb_live_super_secret"));
    }

    #[test]
    fn api_error_accessors_classify_http_status() {
        let unauthorized = DsBotApiError::Http {
            status: 401,
            code: Some("api/unauthorized".to_owned()),
            message: Some("Invalid API token".to_owned()),
        };
        assert_eq!(unauthorized.status(), Some(401));
        assert_eq!(unauthorized.code(), Some("api/unauthorized"));
        assert_eq!(unauthorized.message(), Some("Invalid API token"));
        assert!(unauthorized.is_unauthorized());
        assert!(!unauthorized.is_forbidden());
        assert!(!unauthorized.is_conflict());
        assert!(!unauthorized.is_not_found());

        let forbidden = DsBotApiError::Http {
            status: 403,
            code: Some("api/scope-required".to_owned()),
            message: None,
        };
        assert!(forbidden.is_forbidden());
        assert_eq!(forbidden.message(), None);

        let conflict = DsBotApiError::Http {
            status: 409,
            code: Some("run/stale-action".to_owned()),
            message: None,
        };
        assert!(conflict.is_conflict());

        let not_found = DsBotApiError::Http {
            status: 404,
            code: Some("run/not-found".to_owned()),
            message: None,
        };
        assert!(not_found.is_not_found());

        let network = DsBotApiError::Network("connection refused".to_owned());
        assert_eq!(network.status(), None);
        assert_eq!(network.code(), None);
        assert_eq!(network.message(), None);
        let protocol = DsBotApiError::Protocol("bad frame".to_owned());
        assert_eq!(protocol.status(), None);
        let config = DsBotApiError::Config(DsBotBindingError::TokenMissing);
        assert_eq!(config.status(), None);
    }

    #[test]
    fn bot_summary_accepts_minimal_and_extended_fields() {
        let minimal: BotSummary = serde_json::from_str(r#"{"id":"b1"}"#).unwrap();
        assert_eq!(
            minimal,
            BotSummary {
                id: "b1".to_owned(),
                name: String::new(),
                role: String::new(),
                busy: false,
                is_main: false,
                private: false,
                engine: String::new(),
                model: None,
                active_task_count: 0,
                session_id: None,
            }
        );

        let full: BotSummary = serde_json::from_str(
            r#"{"id":"瑞树","name":"瑞树","role":"assistant","busy":true,"isMain":true,"private":false,"engine":"dsh","model":"deepseek","activeTaskCount":2,"sessionId":"s-1","capabilities":[],"packs":[]}"#,
        )
        .unwrap();
        assert_eq!(full.id, "瑞树");
        assert_eq!(full.name, "瑞树");
        assert_eq!(full.role, "assistant");
        assert!(full.busy);
        assert!(full.is_main);
        assert!(!full.private);
        assert_eq!(full.engine, "dsh");
        assert_eq!(full.model.as_deref(), Some("deepseek"));
        assert_eq!(full.active_task_count, 2);
        assert_eq!(full.session_id.as_deref(), Some("s-1"));

        let null_model: BotSummary =
            serde_json::from_str(r#"{"id":"b2","model":null,"sessionId":null}"#).unwrap();
        assert_eq!(null_model.model, None);
        assert_eq!(null_model.session_id, None);
    }

    #[tokio::test]
    async fn fetch_health_uses_bearer_auth_and_parses_response() {
        let body = json!({
            "ok": true,
            "apiVersion": "v1",
            "pluginVersion": "0.4.15",
            "holdsLock": true,
            "boot": {"n": 1},
            "tokenId": "key_1",
            "uptimeSec": 42
        });
        let (base, request) = spawn_mock_http(json_response(200, body)).await;
        let health = fetch_health(&test_client(), &test_endpoint(base))
            .await
            .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "GET");
        assert_eq!(captured.target, "/v1/health");
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(
            health,
            DsBotHealth {
                ok: true,
                api_version: "v1".to_owned(),
                plugin_version: "0.4.15".to_owned(),
                holds_lock: true,
                uptime_sec: 42,
            }
        );
        assert!(!format!("{health:?}").contains("key_1"));
    }

    #[tokio::test]
    async fn fetch_bots_uses_bearer_auth_and_parses_extended_fields() {
        let body = json!({
            "bots": [
                {
                    "id": "b1",
                    "name": "Bot One",
                    "role": "assistant",
                    "busy": true,
                    "isMain": true,
                    "private": false,
                    "engine": "dsh",
                    "model": "deepseek",
                    "activeTaskCount": 1,
                    "sessionId": "s-1",
                    "capabilities": ["chat"],
                    "packs": []
                },
                {"id": "b2"}
            ]
        });
        let (base, request) = spawn_mock_http(json_response(200, body)).await;
        let bots = fetch_bots(&test_client(), &test_endpoint(base))
            .await
            .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "GET");
        assert_eq!(captured.target, "/v1/bots");
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(bots.len(), 2);
        assert_eq!(bots[0].id, "b1");
        assert!(bots[0].is_main);
        assert_eq!(bots[0].active_task_count, 1);
        assert_eq!(bots[1].id, "b2");
        assert_eq!(bots[1].name, "");
    }

    #[tokio::test]
    async fn fetch_bots_maps_forbidden_scope_error() {
        let (base, request) = spawn_mock_http(json_response(
            403,
            json!({"error": {"code": "api/scope-required", "message": "This endpoint requires the \"read\" scope", "details": {}}}),
        ))
        .await;
        let error = fetch_bots(&test_client(), &test_endpoint(base))
            .await
            .unwrap_err();
        assert_eq!(error.status(), Some(403));
        assert!(error.is_forbidden());
        assert_eq!(error.code(), Some("api/scope-required"));
        assert_eq!(
            error.message(),
            Some("This endpoint requires the \"read\" scope")
        );
        assert_eq!(request.await.unwrap().target, "/v1/bots");
    }

    #[tokio::test]
    async fn http_errors_keep_status_code_and_message() {
        let cases = [
            (401, "api/unauthorized", "Invalid API token"),
            (403, "api/scope-required", r#"The "read" scope is required"#),
            (429, "api/rate-limited", "Too many requests"),
            (500, "api/internal-error", "Internal server error"),
        ];
        for (status, code, message) in cases {
            let (base, request) = spawn_mock_http(json_response(
                status,
                json!({"error": {"code": code, "message": message, "details": {}}}),
            ))
            .await;
            let error = fetch_health(&test_client(), &test_endpoint(base))
                .await
                .unwrap_err();
            assert_eq!(
                error,
                DsBotApiError::Http {
                    status,
                    code: Some(code.to_owned()),
                    message: Some(message.to_owned()),
                }
            );
            assert_eq!(error.status(), Some(status));
            assert_eq!(request.await.unwrap().target, "/v1/health");
        }
    }

    #[tokio::test]
    async fn non_json_error_body_keeps_status_only() {
        let response = b"HTTP/1.1 502 Error\r\ncontent-type: text/plain\r\ncontent-length: 4\r\nconnection: close\r\n\r\nboom";
        let (base, request) = spawn_mock_http(response.to_vec()).await;
        let error = fetch_health(&test_client(), &test_endpoint(base))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            DsBotApiError::Http {
                status: 502,
                code: None,
                message: None,
            }
        );
        assert_eq!(request.await.unwrap().method, "GET");
    }

    #[tokio::test]
    async fn stalled_error_body_read_times_out_and_keeps_status_code() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 500 Error\r\ncontent-type: application/json\r\ncontent-length: 100000\r\nconnection: close\r\n\r\n",
                )
                .await;
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        let response = test_client()
            .get(format!("http://{address}/v1/health"))
            .send()
            .await
            .expect("headers arrive before the body");
        let started = std::time::Instant::now();
        let error =
            api_error_from_response_with_timeout(response, Duration::from_millis(100)).await;
        assert_eq!(
            error,
            DsBotApiError::Http {
                status: 500,
                code: None,
                message: None,
            }
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stalled error body must not block the stream task"
        );
    }

    #[tokio::test]
    async fn malformed_success_json_is_protocol_error() {
        let (base, _request) = spawn_mock_http(raw_json_response(200, "{not-json")).await;
        let error = fetch_health(&test_client(), &test_endpoint(base))
            .await
            .unwrap_err();
        assert!(matches!(error, DsBotApiError::Protocol(_)));
    }

    #[tokio::test]
    async fn network_failure_maps_to_network_without_leaking_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let endpoint = DsBotEndpoint {
            base_url: format!("http://{address}"),
            token: "dsb_live_network_secret".to_owned(),
        };
        let error = fetch_health(&test_client(), &endpoint).await.unwrap_err();
        assert!(matches!(error, DsBotApiError::Network(_)));
        assert!(!format!("{error:?}").contains("dsb_live_network_secret"));
    }

    #[test]
    fn history_cursor_serializes_only_known_fields() {
        let with_seq = HistoryCursor {
            part: 1,
            before_seq: Some(42),
        };
        assert_eq!(
            serde_json::to_string(&with_seq).unwrap(),
            r#"{"part":1,"beforeSeq":42}"#
        );
        let without_seq = HistoryCursor {
            part: 0,
            before_seq: None,
        };
        assert_eq!(
            serde_json::to_string(&without_seq).unwrap(),
            r#"{"part":0}"#
        );
        let parsed: HistoryCursor = serde_json::from_str(r#"{"part":2,"beforeSeq":9}"#).unwrap();
        assert_eq!(
            parsed,
            HistoryCursor {
                part: 2,
                before_seq: Some(9),
            }
        );
        let parsed_without: HistoryCursor = serde_json::from_str(r#"{"part":2}"#).unwrap();
        assert_eq!(parsed_without.before_seq, None);
    }

    #[test]
    fn history_limit_is_clamped_to_server_range() {
        assert_eq!(clamp_history_limit(0), 1);
        assert_eq!(clamp_history_limit(1), 1);
        assert_eq!(clamp_history_limit(60), 60);
        assert_eq!(clamp_history_limit(200), 200);
        assert_eq!(clamp_history_limit(999), 200);
    }

    #[tokio::test]
    async fn fetch_history_encodes_query_and_parses_items() {
        let body = json!({
            "botId": "bot 1",
            "items": [
                {"kind": "user", "text": "hello", "time": 123, "seq": 1},
                {
                    "kind": "view",
                    "title": "Card title",
                    "view": {"kind": "form"},
                    "extraField": "kept"
                },
                {"kind": "closed", "closed": {"question": "?"}, "title": "Closed title"}
            ],
            "cursor": {"part": 3, "beforeSeq": 17}
        });
        let (base, request) = spawn_mock_http(json_response(200, body)).await;
        let cursor = HistoryCursor {
            part: 3,
            before_seq: Some(17),
        };
        let history = fetch_history(
            &test_client(),
            &test_endpoint(base),
            "bot 1",
            Some(&cursor),
            Some(999),
        )
        .await
        .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "GET");
        let target_url = url::Url::parse(&format!("http://127.0.0.1{}", captured.target)).unwrap();
        assert_eq!(target_url.path(), "/v1/bots/bot%201/messages");
        let mut pairs = captured.query_pairs();
        pairs.sort();
        assert_eq!(
            pairs,
            vec![
                (
                    "cursor".to_owned(),
                    r#"{"part":3,"beforeSeq":17}"#.to_owned()
                ),
                ("limit".to_owned(), "200".to_owned()),
            ]
        );
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(history.bot_id, "bot 1");
        assert_eq!(
            history.cursor,
            Some(HistoryCursor {
                part: 3,
                before_seq: Some(17),
            })
        );
        assert_eq!(history.items.len(), 3);
        assert_eq!(history.items[0].kind, "user");
        assert_eq!(history.items[0].text, "hello");
        assert_eq!(history.items[0].seq, Some(1));
        assert_eq!(history.items[1].title.as_deref(), Some("Card title"));
        assert!(history.items[1].view.is_some());
        assert_eq!(
            history.items[1].extra.get("extraField"),
            Some(&Value::String("kept".to_owned()))
        );
        assert_eq!(history.items[2].title.as_deref(), Some("Closed title"));
    }

    #[tokio::test]
    async fn fetch_history_omits_optional_query_params_and_null_cursor() {
        let (base, request) = spawn_mock_http(json_response(
            200,
            json!({"botId": "b1", "items": [], "cursor": null}),
        ))
        .await;
        let history = fetch_history(&test_client(), &test_endpoint(base), "b1", None, None)
            .await
            .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.target, "/v1/bots/b1/messages");
        assert_eq!(history.cursor, None);
        assert!(history.items.is_empty());
    }

    #[test]
    fn sse_decoder_parses_multiple_frames_and_multiline_data() {
        let mut decoder = SseDecoder::new();
        let input = concat!(
            "event: delta\n",
            "data: {\"text\":\"第一\"}\n",
            "\n",
            "id: run_1:2\n",
            "data: {\"line1\":1,\n",
            "data: \"line2\":2}\n",
            "\n",
        );
        let frames = decoder.push_bytes(input.as_bytes()).unwrap();
        assert_eq!(
            frames,
            vec![
                SseFrame {
                    id: None,
                    event: "delta".to_owned(),
                    data: "{\"text\":\"第一\"}".to_owned(),
                },
                SseFrame {
                    id: Some("run_1:2".to_owned()),
                    event: "message".to_owned(),
                    data: "{\"line1\":1,\n\"line2\":2}".to_owned(),
                },
            ]
        );
        decoder.finish();
        // 已由空行提交的帧在 finish 后不会重复分发。
        assert!(decoder.push_bytes(b"\n").unwrap().is_empty());
    }

    #[test]
    fn sse_decoder_handles_byte_by_byte_utf8_and_crlf() {
        let input = "event: delta\r\nid: run_1:1\r\ndata: {\"text\":\"中文片段\"}\r\n\r\n";
        let mut decoder = SseDecoder::new();
        let mut frames = Vec::new();
        for byte in input.as_bytes() {
            frames.extend(decoder.push_bytes(std::slice::from_ref(byte)).unwrap());
        }
        assert_eq!(
            frames,
            vec![SseFrame {
                id: Some("run_1:1".to_owned()),
                event: "delta".to_owned(),
                data: "{\"text\":\"中文片段\"}".to_owned(),
            }]
        );
    }

    #[test]
    fn sse_decoder_accepts_bare_cr_and_ignores_comments_unknown_fields() {
        let input =
            ": keepalive\r\n\r\nevent: delta\runknown: ignored\rretry: 100\rdata: ok\r\n\r\n";
        let frames = SseDecoder::new().push_bytes(input.as_bytes()).unwrap();
        assert_eq!(
            frames,
            vec![SseFrame {
                id: None,
                event: "delta".to_owned(),
                data: "ok".to_owned(),
            }]
        );
    }

    #[test]
    fn sse_decoder_uses_only_explicit_id_for_each_frame() {
        let mut decoder = SseDecoder::new();
        let frames = decoder
            .push_bytes(b"id: run_1:1\nevent: delta\ndata: a\n\n")
            .unwrap();
        assert_eq!(frames[0].id.as_deref(), Some("run_1:1"));
        // 没有 id 行的事件不继承上一帧 id，避免无 id 的 shutdown/新事件被 seq 去重吞掉。
        let frames = decoder.push_bytes(b"event: delta\ndata: b\n\n").unwrap();
        assert_eq!(frames[0].id, None);
        let frames = decoder
            .push_bytes(b"event: shutdown\ndata: {\"reason\":\"server_shutdown\"}\n\n")
            .unwrap();
        assert_eq!(frames[0].id, None);
        // 只有 id 没有 data 的空行不分发帧，也不把 id 泄漏给下一条事件。
        let frames = decoder.push_bytes(b"id: run_1:9\n\n").unwrap();
        assert!(frames.is_empty());
        let frames = decoder.push_bytes(b"data: c\n\n").unwrap();
        assert_eq!(frames[0].id, None);
        assert_eq!(frames[0].event, "message");
    }

    #[test]
    fn sse_decoder_discards_unterminated_frame_on_finish() {
        let mut decoder = SseDecoder::new();
        let partial = b"event: human.required\ndata: {\"runId\":\"r1\",\"pendingAction\":";
        assert!(decoder.push_bytes(partial).unwrap().is_empty());
        decoder.finish();
        let frames = decoder
            .push_bytes(b"event: delta\ndata: {\"runId\":\"r1\",\"text\":\"ok\"}\n\n")
            .unwrap();
        assert_eq!(
            frames,
            vec![SseFrame {
                id: None,
                event: "delta".to_owned(),
                data: "{\"runId\":\"r1\",\"text\":\"ok\"}".to_owned(),
            }]
        );

        let mut decoder = SseDecoder::new();
        assert!(decoder
            .push_bytes(b"event: run.failed\ndata: {\"runId\":\"r1\",\"status\":\"failed\"}\n")
            .unwrap()
            .is_empty());
        decoder.finish();
        // finish 后的新分片不会复活被丢弃的半帧。
        assert!(decoder.push_bytes(b"\n").unwrap().is_empty());

        let mut decoder = SseDecoder::new();
        assert!(decoder
            .push_bytes(b"event: delta\ndata: {\"runId\":\"r1\",\"text\":\"cut")
            .unwrap()
            .is_empty());
        decoder.finish();
        assert!(decoder.push_bytes(b"\n").unwrap().is_empty());
    }

    #[test]
    fn sse_decoder_replaces_invalid_utf8_and_keeps_decoded_frames_in_same_chunk() {
        let mut decoder = SseDecoder::new();
        let frames = decoder
            .push_bytes(b"event: delta\ndata: ok\n\n: \xff bad comment\n\ndata: \xff\n\n")
            .unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].event, "delta");
        assert_eq!(frames[0].data, "ok");
        assert_eq!(frames[1].data, "\u{FFFD}");

        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: \xff").unwrap().is_empty());
        decoder.finish();
    }

    #[test]
    fn pending_action_from_value_is_lenient_and_classifies_kinds() {
        let action = PendingAction::from_value(&json!({
            "kind": "approval",
            "actionId": "a1",
            "summary": "bash: ls",
            "options": ["A", {"label": "B", "description": "desc"}, {"bad": 1}],
            "canRespondViaApi": true,
            "botId": "b1",
            "sessionId": "s1"
        }));
        assert_eq!(action.kind, PendingKind::Approval);
        assert_eq!(action.action_id, "a1");
        assert_eq!(action.summary, "bash: ls");
        assert_eq!(
            action.options,
            vec![
                PendingOption {
                    label: "A".to_owned(),
                    description: None,
                },
                PendingOption {
                    label: "B".to_owned(),
                    description: Some("desc".to_owned()),
                },
            ]
        );
        assert!(action.can_respond_via_api);
        assert!(action.is_api_answerable());
        assert_eq!(action.bot_id.as_deref(), Some("b1"));
        assert_eq!(action.session_id.as_deref(), Some("s1"));

        let empty = PendingAction::from_value(&json!({}));
        assert_eq!(empty.kind, PendingKind::Unknown(String::new()));
        assert_eq!(empty.action_id, "");
        assert_eq!(empty.summary, "");
        assert!(!empty.can_respond_via_api);
        assert!(!empty.is_api_answerable());
        assert_eq!(empty.raw, json!({}));

        let view = PendingAction::from_value(&json!({
            "kind": "view",
            "canRespondViaApi": true
        }));
        assert_eq!(view.kind, PendingKind::View);
        assert!(!view.is_api_answerable());

        let question = PendingAction::from_value(&json!({
            "kind": "question",
            "canRespondViaApi": true
        }));
        assert_eq!(question.kind, PendingKind::Question);
        assert!(question.is_api_answerable());
    }

    #[test]
    fn run_view_parses_and_classifies_status() {
        let view: RunView = serde_json::from_value(json!({
            "runId": "run_1",
            "target": {"kind": "bot", "id": "b1"},
            "mode": "chat",
            "status": "waiting_human",
            "createdAt": "2026-01-01T00:00:00.000Z",
            "finishedAt": null,
            "sessionId": "s1",
            "partId": "p1",
            "output": {
                "text": "partial",
                "truncated": false,
                "fullFileRef": null,
                "messages": [],
                "deliverables": []
            },
            "pendingAction": {
                "kind": "approval",
                "actionId": "a1",
                "summary": "tool",
                "options": ["allow", "reject"],
                "canRespondViaApi": true,
                "botId": "b1",
                "sessionId": "s1"
            },
            "usage": {},
            "error": null
        }))
        .unwrap();
        assert_eq!(view.run_id, "run_1");
        assert_eq!(view.run_status(), RunStatus::WaitingHuman);
        assert!(!view.is_terminal());
        assert_eq!(
            view.pending_action
                .as_ref()
                .map(|action| action.action_id.as_str()),
            Some("a1")
        );
        assert_eq!(view.output.text, "partial");
        assert_eq!(view.created_at.as_deref(), Some("2026-01-01T00:00:00.000Z"));

        let cases = [
            ("queued", RunStatus::Queued, false),
            ("running", RunStatus::Running, false),
            ("waiting_human", RunStatus::WaitingHuman, false),
            ("completed", RunStatus::Completed, true),
            ("failed", RunStatus::Failed, true),
            ("stopped", RunStatus::Stopped, true),
            ("needs_verification", RunStatus::NeedsVerification, false),
            ("paused", RunStatus::Unknown("paused".to_owned()), false),
        ];
        for (wire, expected, terminal) in cases {
            let view: RunView = serde_json::from_value(json!({
                "runId": "run-1",
                "status": wire
            }))
            .unwrap();
            assert_eq!(view.run_status(), expected);
            assert_eq!(view.is_terminal(), terminal);
            assert!(view.pending_action.is_none());
            assert!(view.error.is_none());
        }
    }

    #[test]
    fn parse_run_event_handles_started_delta_resumed_and_terminal_events() {
        let started = parse_run_event(&sse(
            "run.started",
            r#"{"runId":"run_1","sessionId":"s1","partId":"p1","taskId":"t1","turn":2}"#,
        ))
        .unwrap();
        assert_eq!(
            started,
            RunEvent::RunStarted {
                run_id: "run_1".to_owned(),
                session_id: Some("s1".to_owned()),
                part_id: Some("p1".to_owned()),
                task_id: Some("t1".to_owned()),
                turn: Some(2),
            }
        );
        assert_eq!(started.run_id(), Some("run_1"));

        let delta = parse_run_event(&sse(
            "delta",
            r#"{"runId":"run_1","sessionId":"s1","text":"你 好"}"#,
        ))
        .unwrap();
        assert_eq!(
            delta,
            RunEvent::Delta {
                run_id: "run_1".to_owned(),
                session_id: Some("s1".to_owned()),
                text: "你 好".to_owned(),
            }
        );
        assert_eq!(delta.run_id(), Some("run_1"));

        let resumed = parse_run_event(&sse(
            "run.resumed",
            r#"{"runId":"run_1","status":"running"}"#,
        ))
        .unwrap();
        assert_eq!(
            resumed,
            RunEvent::RunResumed {
                run_id: "run_1".to_owned(),
                status: Some("running".to_owned()),
            }
        );

        let completed = parse_run_event(&sse(
            "run.completed",
            r#"{"runId":"run_1","status":"completed","output":{"text":"done","truncated":false,"fullFileRef":null,"messages":[],"deliverables":[]},"usage":{},"error":null}"#,
        ))
        .unwrap();
        assert_eq!(
            completed,
            RunEvent::RunCompleted {
                run_id: "run_1".to_owned(),
                output: RunOutput {
                    text: "done".to_owned(),
                    ..RunOutput::default()
                },
                error: None,
            }
        );

        let failed = parse_run_event(&sse(
            "run.failed",
            r#"{"runId":"run_2","status":"failed","output":{"text":"partial","truncated":true,"fullFileRef":"file_1","messages":[{"text":"m"}],"deliverables":[{"name":"d"}]},"error":{"code":"api/error","message":"boom"}}"#,
        ))
        .unwrap();
        assert_eq!(
            failed,
            RunEvent::RunFailed {
                run_id: "run_2".to_owned(),
                output: RunOutput {
                    text: "partial".to_owned(),
                    truncated: true,
                    full_file_ref: Some("file_1".to_owned()),
                    messages: vec![json!({"text": "m"})],
                    deliverables: vec![json!({"name": "d"})],
                },
                error: Some(RunError {
                    code: Some("api/error".to_owned()),
                    message: Some("boom".to_owned()),
                }),
            }
        );

        let stopped = parse_run_event(&sse(
            "run.stopped",
            r#"{"runId":"run_3","status":"stopped","output":{"text":""},"error":{"code":"api/cancelled","message":"Cancelled via API"}}"#,
        ))
        .unwrap();
        assert_eq!(
            stopped,
            RunEvent::RunStopped {
                run_id: "run_3".to_owned(),
                output: RunOutput::default(),
                error: Some(RunError {
                    code: Some("api/cancelled".to_owned()),
                    message: Some("Cancelled via API".to_owned()),
                }),
            }
        );
        assert_eq!(stopped.run_id(), Some("run_3"));
    }

    #[test]
    fn parse_run_event_treats_needs_verification_snapshot_as_terminal_failure() {
        let event = parse_run_event(&sse(
            "run.needs_verification",
            r#"{"runId":"run_4","status":"needs_verification","output":{"text":"partial"},"pendingAction":null,"error":{"code":"api/needs-verification","message":"Run delivery requires verification after restart (consumed)"}}"#,
        ))
        .unwrap();
        assert_eq!(
            event,
            RunEvent::RunFailed {
                run_id: "run_4".to_owned(),
                output: RunOutput {
                    text: "partial".to_owned(),
                    ..RunOutput::default()
                },
                error: Some(RunError {
                    code: Some("api/needs-verification".to_owned()),
                    message: Some(
                        "Run delivery requires verification after restart (consumed)".to_owned()
                    ),
                }),
            }
        );
    }

    #[test]
    fn parse_run_event_handles_human_required_variants() {
        let approval = parse_run_event(&sse(
            "human.required",
            r#"{"runId":"run_1","pendingAction":{"kind":"approval","actionId":"act_1","botId":"b1","sessionId":"s1","summary":"bash: ls","options":["allow","reject"],"canRespondViaApi":true}}"#,
        ))
        .unwrap();
        let RunEvent::HumanRequired {
            run_id,
            pending_action,
        } = approval
        else {
            panic!("expected human.required");
        };
        assert_eq!(run_id, "run_1");
        assert_eq!(pending_action.kind, PendingKind::Approval);
        assert_eq!(pending_action.action_id, "act_1");
        assert_eq!(pending_action.summary, "bash: ls");
        assert!(pending_action.is_api_answerable());
        assert_eq!(pending_action.options.len(), 2);

        let question = parse_run_event(&sse(
            "human.required",
            r#"{"runId":"run_3","pendingAction":{"kind":"question","actionId":"q1","summary":"Pick","options":["A",{"label":"B","description":"second"}],"canRespondViaApi":true}}"#,
        ))
        .unwrap();
        let RunEvent::HumanRequired { pending_action, .. } = question else {
            panic!("expected human.required");
        };
        assert_eq!(pending_action.kind, PendingKind::Question);
        assert_eq!(
            pending_action.options,
            vec![
                PendingOption {
                    label: "A".to_owned(),
                    description: None,
                },
                PendingOption {
                    label: "B".to_owned(),
                    description: Some("second".to_owned()),
                },
            ]
        );
        assert!(pending_action.is_api_answerable());

        for (kind, expected) in [
            ("secret", PendingKind::Secret),
            ("browser_hold", PendingKind::BrowserHold),
            ("view", PendingKind::View),
            (
                "custom_kind",
                PendingKind::Unknown("custom_kind".to_owned()),
            ),
        ] {
            let payload = json!({
                "runId": "run_4",
                "pendingAction": {
                    "kind": kind,
                    "actionId": "a",
                    "summary": "s",
                    "options": ["allow", "reject"],
                    "canRespondViaApi": true
                }
            });
            let event = parse_run_event(&sse("human.required", &payload.to_string())).unwrap();
            let RunEvent::HumanRequired { pending_action, .. } = event else {
                panic!("expected human.required");
            };
            assert_eq!(pending_action.kind, expected);
            assert!(!pending_action.is_api_answerable());
        }

        // 缺失 canRespondViaApi 时按 false 处理。
        let missing_flag = parse_run_event(&sse(
            "human.required",
            r#"{"runId":"r","pendingAction":{"kind":"approval","actionId":"a","summary":"s"}}"#,
        ))
        .unwrap();
        let RunEvent::HumanRequired { pending_action, .. } = missing_flag else {
            panic!("expected human.required");
        };
        assert!(!pending_action.can_respond_via_api);
        assert!(!pending_action.is_api_answerable());

        for data in [
            r#"{"runId":"r"}"#,
            r#"{"runId":"r","pendingAction":"bad"}"#,
            r#"{"runId":"r","pendingAction":null}"#,
        ] {
            assert!(matches!(
                parse_run_event(&sse("human.required", data)),
                Err(DsBotApiError::Protocol(_))
            ));
        }
    }

    #[test]
    fn parse_run_event_handles_unknown_events_and_rejects_malformed_known_events() {
        let unknown =
            parse_run_event(&sse("tool.call", r#"{"runId":"run_5","name":"bash"}"#)).unwrap();
        assert_eq!(
            unknown,
            RunEvent::Unknown {
                event: "tool.call".to_owned(),
                run_id: Some("run_5".to_owned()),
                data: json!({"runId": "run_5", "name": "bash"}),
            }
        );
        assert_eq!(unknown.run_id(), Some("run_5"));

        let plain = parse_run_event(&sse("shutdown", "not json")).unwrap();
        assert_eq!(
            plain,
            RunEvent::Unknown {
                event: "shutdown".to_owned(),
                run_id: None,
                data: Value::String("not json".to_owned()),
            }
        );

        let with_id = parse_run_event(&SseFrame {
            id: Some("run_6:3".to_owned()),
            event: "tool.result".to_owned(),
            data: "plain".to_owned(),
        })
        .unwrap();
        assert_eq!(with_id.run_id(), Some("run_6"));

        for (event, data) in [
            ("delta", "not json"),
            ("delta", "[]"),
            ("delta", r#"{"runId":"r"}"#),
            ("delta", r#"{"runId":"r","text":5}"#),
            ("run.started", r#"{"sessionId":"s"}"#),
            ("run.completed", r#"{"runId":"r","output":"nope"}"#),
            ("run.completed", r#"{"runId":"r","error":"nope"}"#),
        ] {
            assert!(matches!(
                parse_run_event(&sse(event, data)),
                Err(DsBotApiError::Protocol(_))
            ));
        }
    }

    #[test]
    fn run_id_from_frame_prefers_data_then_id_prefix() {
        assert_eq!(
            run_id_from_frame(&SseFrame {
                id: Some("frame:1".to_owned()),
                event: "x".to_owned(),
                data: r#"{"runId":"run_data"}"#.to_owned(),
            }),
            Some("run_data".to_owned())
        );
        assert_eq!(
            run_id_from_frame(&SseFrame {
                id: Some("run_1:7".to_owned()),
                event: "x".to_owned(),
                data: r#"{"other":1}"#.to_owned(),
            }),
            Some("run_1".to_owned())
        );
        assert_eq!(
            run_id_from_frame(&SseFrame {
                id: Some("run_1:final".to_owned()),
                event: "x".to_owned(),
                data: "plain".to_owned(),
            }),
            Some("run_1".to_owned())
        );
        assert_eq!(
            run_id_from_frame(&SseFrame {
                id: Some("nocolon".to_owned()),
                event: "x".to_owned(),
                data: String::new(),
            }),
            None
        );
        assert_eq!(
            run_id_from_frame(&SseFrame {
                id: None,
                event: "x".to_owned(),
                data: r#"{"runId":5}"#.to_owned(),
            }),
            None
        );
    }

    #[tokio::test]
    async fn send_message_stream_posts_stream_request_and_reads_sse_bytes() {
        let sse_body = concat!(
            "id: run_1:1\n",
            "event: run.started\n",
            "data: {\"runId\":\"run_1\",\"sessionId\":\"s1\"}\n",
            "\n",
            "id: run_1:2\n",
            "event: delta\n",
            "data: {\"runId\":\"run_1\",\"text\":\"你好\"}\n",
            "\n",
        );
        let (base, request) = spawn_mock_http(sse_response(sse_body)).await;
        let mut response =
            send_message_stream(&test_client(), &test_endpoint(base), "bot-1", "你好")
                .await
                .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "POST");
        assert_eq!(captured.target, "/v1/bots/bot-1/messages");
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(captured.header("accept"), Some("text/event-stream"));
        assert!(captured
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")));
        assert_eq!(
            captured.json_body(),
            json!({"text": "你好", "stream": true})
        );
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.unwrap() {
            body.extend_from_slice(chunk.as_ref());
        }
        assert_eq!(String::from_utf8(body).unwrap(), sse_body);
        assert_eq!(response.status(), 200);
    }

    #[tokio::test]
    async fn send_message_stream_escapes_bot_id() {
        let (base, request) = spawn_mock_http(sse_response(": keepalive\n\n")).await;
        let response =
            send_message_stream(&test_client(), &test_endpoint(base), "bot/one two", "hi")
                .await
                .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            request.await.unwrap().target,
            "/v1/bots/bot%2Fone%20two/messages"
        );
    }

    #[tokio::test]
    async fn send_message_stream_rejects_non_sse_and_maps_http_errors() {
        let (base, request) = spawn_mock_http(json_response(
            200,
            json!({"runId": "run_1", "status": "completed"}),
        ))
        .await;
        let error = send_message_stream(&test_client(), &test_endpoint(base), "b1", "hi")
            .await
            .unwrap_err();
        assert!(matches!(error, DsBotApiError::Protocol(_)));
        assert_eq!(request.await.unwrap().target, "/v1/bots/b1/messages");

        let (base, request) = spawn_mock_http(json_response(
            429,
            json!({"error": {"code": "api/rate-limited", "message": "Slow down", "details": {}}}),
        ))
        .await;
        let error = send_message_stream(&test_client(), &test_endpoint(base), "b1", "hi")
            .await
            .unwrap_err();
        assert_eq!(
            error,
            DsBotApiError::Http {
                status: 429,
                code: Some("api/rate-limited".to_owned()),
                message: Some("Slow down".to_owned()),
            }
        );
        assert_eq!(request.await.unwrap().method, "POST");
    }

    #[tokio::test]
    async fn subscribe_run_events_sends_last_event_id_only_when_given() {
        for last_event_id in [None, Some("run_1:3")] {
            let (base, request) = spawn_mock_http(sse_response(": keepalive\n\n")).await;
            let response =
                subscribe_run_events(&test_client(), &test_endpoint(base), "run_1", last_event_id)
                    .await
                    .unwrap();
            assert_eq!(response.status(), 200);
            let captured = request.await.unwrap();
            assert_eq!(captured.method, "GET");
            assert_eq!(captured.target, "/v1/runs/run_1/events");
            assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
            assert_eq!(captured.header("accept"), Some("text/event-stream"));
            assert_eq!(captured.header("last-event-id"), last_event_id);
        }
    }

    #[tokio::test]
    async fn subscribe_run_events_maps_http_errors() {
        let (base, request) = spawn_mock_http(json_response(
            404,
            json!({"error": {"code": "run/not-found", "message": "Run not found", "details": {}}}),
        ))
        .await;
        let error = subscribe_run_events(&test_client(), &test_endpoint(base), "run_1", None)
            .await
            .unwrap_err();
        assert_eq!(error.status(), Some(404));
        assert_eq!(error.code(), Some("run/not-found"));
        assert_eq!(error.message(), Some("Run not found"));
        assert!(error.is_not_found());
        assert_eq!(request.await.unwrap().target, "/v1/runs/run_1/events");
    }

    #[tokio::test]
    async fn fetch_run_gets_and_parses_run_view() {
        let body = json!({
            "runId": "run_1",
            "status": "completed",
            "output": {"text": "final", "truncated": false, "fullFileRef": null, "messages": [], "deliverables": []},
            "pendingAction": null,
            "error": null
        });
        let (base, request) = spawn_mock_http(json_response(200, body)).await;
        let view = fetch_run(&test_client(), &test_endpoint(base), "run_1")
            .await
            .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "GET");
        assert_eq!(captured.target, "/v1/runs/run_1");
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(view.run_id, "run_1");
        assert_eq!(view.run_status(), RunStatus::Completed);
        assert!(view.is_terminal());
        assert_eq!(view.output.text, "final");
    }

    #[tokio::test]
    async fn cancel_run_posts_and_parses_stopped_view() {
        let body = json!({
            "runId": "run_1",
            "status": "stopped",
            "output": {"text": "partial"},
            "error": {"code": "api/cancelled", "message": "Cancelled via API"}
        });
        let (base, request) = spawn_mock_http(json_response(200, body)).await;
        let view = cancel_run(&test_client(), &test_endpoint(base), "run_1")
            .await
            .unwrap();
        let captured = request.await.unwrap();
        assert_eq!(captured.method, "POST");
        assert_eq!(captured.target, "/v1/runs/run_1/cancel");
        assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
        assert_eq!(view.run_status(), RunStatus::Stopped);
        assert!(view.is_terminal());
        assert_eq!(
            view.error,
            Some(RunError {
                code: Some("api/cancelled".to_owned()),
                message: Some("Cancelled via API".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn cancel_run_maps_http_errors() {
        let (base, request) = spawn_mock_http(json_response(
            409,
            json!({"error": {"code": "run/not-found", "message": "Run not found", "details": {}}}),
        ))
        .await;
        let error = cancel_run(&test_client(), &test_endpoint(base), "run_1")
            .await
            .unwrap_err();
        assert_eq!(error.status(), Some(409));
        assert_eq!(error.code(), Some("run/not-found"));
        assert!(error.is_conflict());
        assert_eq!(request.await.unwrap().target, "/v1/runs/run_1/cancel");
    }

    #[tokio::test]
    async fn respond_run_sends_exact_bodies_for_every_answer_shape() {
        let cases = [
            (
                RespondAnswer::Approval(ApprovalChoice::Allow),
                json!({"actionId": "act_1", "choice": "allow"}),
            ),
            (
                RespondAnswer::Approval(ApprovalChoice::Reject),
                json!({"actionId": "act_1", "choice": "reject"}),
            ),
            (
                RespondAnswer::Text("选项A".to_owned()),
                json!({"actionId": "act_1", "answer": "选项A"}),
            ),
            (
                RespondAnswer::Selected(vec!["选项A".to_owned()]),
                json!({"actionId": "act_1", "answer": {"selected": ["选项A"]}}),
            ),
            (
                RespondAnswer::Custom("自定义".to_owned()),
                json!({"actionId": "act_1", "answer": {"custom": "自定义"}}),
            ),
        ];
        for (answer, expected_body) in cases {
            let response_body = json!({
                "runId": "run_1",
                "status": "running",
                "output": {"text": ""},
                "pendingAction": null,
                "error": null
            });
            let (base, request) = spawn_mock_http(json_response(200, response_body)).await;
            let view = respond_run(
                &test_client(),
                &test_endpoint(base),
                "run_1",
                "act_1",
                answer,
            )
            .await
            .unwrap();
            let captured = request.await.unwrap();
            assert_eq!(captured.method, "POST");
            assert_eq!(captured.target, "/v1/runs/run_1/respond");
            assert_eq!(captured.header("authorization"), Some("Bearer test-token"));
            assert_eq!(captured.json_body(), expected_body);
            assert_eq!(view.run_id, "run_1");
            assert_eq!(view.run_status(), RunStatus::Running);
            assert!(!view.is_terminal());
        }
    }

    #[tokio::test]
    async fn respond_run_preserves_403_and_409_error_codes() {
        let cases = [
            (
                403,
                "api/scope-required",
                r#"The "approval" scope is required to answer tool approvals"#,
            ),
            (
                403,
                "api/action-not-permitted",
                r#"Action "secret" must be completed by the user on the computer or phone"#,
            ),
            (409, "run/stale-action", "Pending action id does not match"),
            (
                409,
                "run/not-waiting",
                "This run is not waiting for human input",
            ),
        ];
        for (status, code, message) in cases {
            let (base, request) = spawn_mock_http(json_response(
                status,
                json!({"error": {"code": code, "message": message, "details": {}}}),
            ))
            .await;
            let endpoint = DsBotEndpoint {
                base_url: base,
                token: "dsb_live_hidden_token".to_owned(),
            };
            let error = respond_run(
                &test_client(),
                &endpoint,
                "run_1",
                "act_1",
                RespondAnswer::Approval(ApprovalChoice::Allow),
            )
            .await
            .unwrap_err();
            assert_eq!(error.status(), Some(status));
            assert_eq!(error.code(), Some(code));
            assert_eq!(error.message(), Some(message));
            assert!(!format!("{error:?}").contains("dsb_live_hidden_token"));
            assert_eq!(request.await.unwrap().target, "/v1/runs/run_1/respond");
        }
    }
}

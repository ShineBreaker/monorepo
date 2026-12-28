//! 驱动协议 v1：本机 UDS 上的有界 NDJSON 文本帧。
//!
//! 一端一个 JSON 对象一行（LF 结尾），所有入站帧都先落到 [`parse_line`] 做一次校验：
//! 版本、帧长、字段类型与取值范围都在这里收口，后面的服务端与状态机只接收已定型的枚举。
//! 出站帧（响应与事件）的构造也集中在本模块，保证 `docs/bot-glance/DRIVER.md` 与代码是同一份
//! 形状。

use bot_glance_backend_api::progress::{
    parse_progress, ProgressList, MAX_PROGRESS_STEPS, PROGRESS_STEP_TEXT_MAX,
};
use serde_json::{json, Map, Value};

/// 协议版本；入站帧的 `v` 必须等于它。
pub const PROTOCOL_VERSION: u64 = 1;
/// 单帧上限（含换行符）。超限的连接会被回一条错误并关闭。
pub const MAX_FRAME_BYTES: usize = 8 * 1024;
/// 同时连接的服务端上限。
pub const MAX_CLIENTS: usize = 32;
/// 请求 `id` 最大字符数（回显用）。
pub const MAX_ID_CHARS: usize = 64;
/// `say` / `notify` 文本上限（字符数）。
pub const MAX_TEXT_CHARS: usize = 240;
/// `notify` 标题上限。
pub const MAX_TITLE_CHARS: usize = 80;
/// `work_status.task` 上限。
pub const MAX_TASK_CHARS: usize = 120;
/// 表情名 / 动画名 / 花名上限。
pub const MAX_NAME_CHARS: usize = 64;
/// 第三方菜单 owner 上限。
pub const MAX_OWNER_CHARS: usize = 32;
/// 单个 owner 的菜单条目上限。
pub const MAX_MENU_ITEMS: usize = 16;
/// 菜单条目文案上限。
pub const MAX_MENU_LABEL_CHARS: usize = 48;
/// 同时注册菜单的 owner 数量上限。
pub const MAX_MENU_OWNERS: usize = 8;
/// 占用锁时长下限（毫秒）。
pub const MIN_LOCK_TTL_MS: u64 = 100;
/// 占用锁时长上限（毫秒）。
pub const MAX_LOCK_TTL_MS: u64 = 3_600_000;
/// 默认占用锁时长（毫秒）：客户端不传 `ttl_ms` 时使用。
pub const DEFAULT_LOCK_TTL_MS: u64 = 30_000;
/// `say` 气泡停留时长下限（毫秒）。
pub const MIN_SAY_DURATION_MS: u64 = 500;
/// `say` 气泡停留时长上限（毫秒）。
pub const MAX_SAY_DURATION_MS: u64 = 60_000;
/// `position` 坐标绝对值上限（逻辑像素）。
pub const MAX_COORD: f64 = 100_000.0;
/// `throw` 速度分量绝对值上限。
pub const MAX_VELOCITY: f64 = 10_000.0;
/// 支持的 `express` 表情名。
pub const EXPRESS_REACTIONS: [&str; 5] = ["happy", "sleepy", "curious", "alert", "celebrate"];
/// 支持的 `work_status.state` 取值；`null` 表示清空。
pub const WORK_STATES: [&str; 6] = [
    "thinking", "working", "result", "waiting", "success", "error",
];
/// `notify` 的级别取值。
pub const NOTICE_LEVELS: [&str; 4] = ["info", "success", "warning", "error"];

/// 协议错误码；文档与 JSON Schema 共用这些字符串。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorCode {
    /// 未知或不支持的 `type`。
    Unsupported,
    /// 帧不是合法 JSON 对象、版本不符或缺少必填字段。
    InvalidRequest,
    /// 字段类型/取值越界或超出长度上限。
    InvalidField,
    /// 单帧超过 [`MAX_FRAME_BYTES`]；本连接随后被关闭。
    FrameTooLarge,
    /// 已达到 [`MAX_CLIENTS`] 上限；本连接随后被关闭。
    TooManyClients,
    /// 占用锁被其他连接持有，本次请求被拒绝。
    Locked,
    /// `lock_release` 的调用方没有持有占用锁。
    NotLockOwner,
    /// 没有可驱动的桌宠（徽章形态或桌宠未启动）。
    NoPet,
    /// 桌宠没有可用的睡觉动作套。
    NoSleepAnimations,
    /// 请求的动画名在素材包里不存在。
    UnknownAnimation,
    /// GTK 侧没在运行（headless / 退出中）。
    HostUnavailable,
    /// GTK 侧在超时内没有应答。
    HostTimeout,
    /// 内部错误。
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::InvalidRequest => "invalid_request",
            Self::InvalidField => "invalid_field",
            Self::FrameTooLarge => "frame_too_large",
            Self::TooManyClients => "too_many_clients",
            Self::Locked => "locked",
            Self::NotLockOwner => "not_lock_owner",
            Self::NoPet => "no_pet",
            Self::NoSleepAnimations => "no_sleep_animations",
            Self::UnknownAnimation => "unknown_animation",
            Self::HostUnavailable => "host_unavailable",
            Self::HostTimeout => "host_timeout",
            Self::Internal => "internal",
        }
    }
}

/// 一条协议错误：稳定的机器码 + 人类可读说明（不含凭据与正文回显）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolError {
    pub code: ErrorCode,
    pub message: String,
}

impl ProtocolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 序列化为响应里的 `error` 对象。
    pub fn to_json(&self) -> Value {
        json!({ "code": self.code.as_str(), "message": self.message })
    }
}

/// `say` 请求。
#[derive(Clone, Debug, PartialEq)]
pub struct SayRequest {
    pub text: String,
    /// 可选本地表情包名（对应 `LocalSay.image`）。
    pub image: Option<String>,
    pub duration_ms: Option<u64>,
    /// 是否同时播放 whisper 动画；默认 `false`（只弹气泡，不依赖 whisper 动画池）。
    pub anim: bool,
    /// 随请求一并占用锁的标签。
    pub lock: Option<String>,
}

/// `notify` 请求（走现有提醒条 Toast，不发系统通知）。
#[derive(Clone, Debug, PartialEq)]
pub struct NotifyRequest {
    pub title: String,
    pub text: String,
    pub level: String,
}

/// `work_status` 请求；`state: None` 表示清空外部写入的工作态。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkStatusRequest {
    pub state: Option<String>,
    pub task: Option<String>,
    pub title: Option<String>,
    pub backend: String,
    pub bot_id: String,
    pub conversation_id: Option<String>,
    /// 可选的只读任务清单（agent 真实步骤，不是工具调用次数）；空数组等于清空。
    pub steps: Option<ProgressList>,
}

/// 第三方菜单项。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuItem {
    pub id: String,
    pub label: String,
    pub action: Option<String>,
}

/// `menu` 请求：`items` 为空表示注销该 owner 的菜单。
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRequest {
    pub owner: String,
    pub items: Vec<MenuItem>,
}

/// 已通过校验的请求。
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Say(SayRequest),
    Notify(NotifyRequest),
    Express {
        reaction: String,
    },
    Anim {
        name: String,
        once: bool,
        lock: Option<String>,
    },
    Sleep {
        lock: Option<String>,
    },
    Wake,
    Position {
        x: f64,
        y: f64,
    },
    Throw {
        vx: f64,
        vy: f64,
    },
    WorkStatus(WorkStatusRequest),
    Menu(MenuRequest),
    Lock {
        label: Option<String>,
        ttl_ms: Option<u64>,
    },
    LockRelease,
    State,
}

impl Request {
    /// 稳定操作名（日志与错误说明共用）。
    pub fn op(&self) -> &'static str {
        match self {
            Self::Say(_) => "say",
            Self::Notify(_) => "notify",
            Self::Express { .. } => "express",
            Self::Anim { .. } => "anim",
            Self::Sleep { .. } => "sleep",
            Self::Wake => "wake",
            Self::Position { .. } => "position",
            Self::Throw { .. } => "throw",
            Self::WorkStatus(_) => "work_status",
            Self::Menu(_) => "menu",
            Self::Lock { .. } => "lock",
            Self::LockRelease => "lock_release",
            Self::State => "state",
        }
    }

    /// 这条请求是否要求先持有（或随请求取得）占用锁。
    pub fn requires_lock(&self) -> bool {
        matches!(
            self,
            Self::Say(_)
                | Self::Express { .. }
                | Self::Anim { .. }
                | Self::Sleep { .. }
                | Self::Wake
                | Self::Position { .. }
                | Self::Throw { .. }
        )
    }

    /// 请求携带的占用锁标签（`say` / `anim` / `sleep` 的 `lock` 字段）。
    pub fn lock_label(&self) -> Option<&str> {
        match self {
            Self::Say(say) => say.lock.as_deref(),
            Self::Anim { lock, .. } | Self::Sleep { lock } => lock.as_deref(),
            _ => None,
        }
    }
}

/// 入站帧解析结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedRequest {
    pub id: Option<String>,
    pub request: Request,
}

/// 入站帧错误：带 `id` 时服务端会回一条同 `id` 的错误响应。
#[derive(Clone, Debug, PartialEq)]
pub struct IncomingError {
    pub id: Option<String>,
    pub error: ProtocolError,
}

/// 解析并校验一行入站 NDJSON。
pub fn parse_line(line: &str) -> Result<ParsedRequest, IncomingError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(IncomingError {
            id: None,
            error: ProtocolError::new(ErrorCode::InvalidRequest, "empty frame"),
        });
    }
    if trimmed.len() > MAX_FRAME_BYTES {
        return Err(IncomingError {
            id: None,
            error: ProtocolError::new(
                ErrorCode::FrameTooLarge,
                format!("frame exceeds {MAX_FRAME_BYTES} bytes"),
            ),
        });
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|error| IncomingError {
        id: None,
        error: ProtocolError::new(ErrorCode::InvalidRequest, format!("invalid JSON: {error}")),
    })?;
    let object = value.as_object().ok_or_else(|| IncomingError {
        id: None,
        error: ProtocolError::new(ErrorCode::InvalidRequest, "frame must be a JSON object"),
    })?;
    let id = parse_id(object).map_err(|error| IncomingError { id: None, error })?;
    let parsed = parse_request(object, id.clone());
    parsed.map_err(|error| IncomingError { id, error })
}

fn parse_request(
    object: &Map<String, Value>,
    id: Option<String>,
) -> Result<ParsedRequest, ProtocolError> {
    let version = object.get("v").ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("frame is missing \"v\" (expected {PROTOCOL_VERSION})"),
        )
    })?;
    if version.as_u64() != Some(PROTOCOL_VERSION) {
        return Err(ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("unsupported protocol version; expected {PROTOCOL_VERSION}"),
        ));
    }
    let kind = required_str(object, "type", MAX_NAME_CHARS)?;
    let request = match kind.as_str() {
        "say" => Request::Say(parse_say(object)?),
        "notify" => Request::Notify(parse_notify(object)?),
        "express" => Request::Express {
            reaction: enum_field(object, "reaction", &EXPRESS_REACTIONS)?,
        },
        "anim" => Request::Anim {
            name: name_field(object, "name")?,
            once: optional_bool(object, "once")?.unwrap_or(true),
            lock: optional_label(object, "lock")?,
        },
        "sleep" => Request::Sleep {
            lock: optional_label(object, "lock")?,
        },
        "wake" => Request::Wake,
        "position" => Request::Position {
            x: bounded_number(object, "x", MAX_COORD)?,
            y: bounded_number(object, "y", MAX_COORD)?,
        },
        "throw" => Request::Throw {
            vx: bounded_number(object, "vx", MAX_VELOCITY)?,
            vy: bounded_number(object, "vy", MAX_VELOCITY)?,
        },
        "work_status" => Request::WorkStatus(parse_work_status(object)?),
        "menu" => Request::Menu(parse_menu(object)?),
        "lock" => Request::Lock {
            label: optional_label(object, "label")?,
            ttl_ms: optional_integer(object, "ttl_ms", MIN_LOCK_TTL_MS, MAX_LOCK_TTL_MS)?,
        },
        "lock_release" => Request::LockRelease,
        "state" => Request::State,
        other => {
            return Err(ProtocolError::new(
                ErrorCode::Unsupported,
                format!("unsupported request type {other:?}"),
            ))
        }
    };
    Ok(ParsedRequest { id, request })
}

fn parse_id(object: &Map<String, Value>) -> Result<Option<String>, ProtocolError> {
    let Some(value) = object.get("id") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let id = value
        .as_str()
        .ok_or_else(|| ProtocolError::new(ErrorCode::InvalidField, "\"id\" must be a string"))?;
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            "\"id\" is empty",
        ));
    }
    if trimmed.chars().count() > MAX_ID_CHARS {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"id\" exceeds {MAX_ID_CHARS} characters"),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            "\"id\" contains control characters",
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_say(object: &Map<String, Value>) -> Result<SayRequest, ProtocolError> {
    let text = text_field(object, "text", MAX_TEXT_CHARS)?;
    let image = match object.get("image") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let raw = value.as_str().ok_or_else(|| {
                ProtocolError::new(ErrorCode::InvalidField, "\"image\" must be a string")
            })?;
            let name = raw.trim();
            if name.is_empty() {
                None
            } else {
                Some(bounded_name(name, "image")?)
            }
        }
    };
    Ok(SayRequest {
        text,
        image,
        duration_ms: optional_integer(
            object,
            "duration_ms",
            MIN_SAY_DURATION_MS,
            MAX_SAY_DURATION_MS,
        )?,
        anim: optional_bool(object, "anim")?.unwrap_or(false),
        lock: optional_label(object, "lock")?,
    })
}

fn parse_notify(object: &Map<String, Value>) -> Result<NotifyRequest, ProtocolError> {
    Ok(NotifyRequest {
        title: text_field(object, "title", MAX_TITLE_CHARS)?,
        text: text_field(object, "text", MAX_TEXT_CHARS)?,
        level: match object.get("level") {
            None | Some(Value::Null) => "info".to_owned(),
            Some(_) => enum_field(object, "level", &NOTICE_LEVELS)?,
        },
    })
}

fn parse_work_status(object: &Map<String, Value>) -> Result<WorkStatusRequest, ProtocolError> {
    let state = match object.get("state") {
        None => {
            return Err(ProtocolError::new(
                ErrorCode::InvalidRequest,
                "missing \"state\" (use null to clear)",
            ))
        }
        Some(Value::Null) => None,
        Some(_) => Some(enum_field(object, "state", &WORK_STATES)?),
    };
    let backend = match object.get("backend") {
        None | Some(Value::Null) => "driver".to_owned(),
        Some(_) => {
            let raw = required_str(object, "backend", MAX_OWNER_CHARS)?;
            let id = bot_glance_backend_api::BackendId::parse(&raw).ok_or_else(|| {
                ProtocolError::new(
                    ErrorCode::InvalidField,
                    "\"backend\" must be a kebab-case backend id",
                )
            })?;
            id.as_str().to_owned()
        }
    };
    let bot_id = match object.get("bot_id") {
        None | Some(Value::Null) => "driver".to_owned(),
        Some(_) => bounded_name(&required_str(object, "bot_id", MAX_NAME_CHARS)?, "bot_id")?,
    };
    Ok(WorkStatusRequest {
        state,
        task: optional_text(object, "task", MAX_TASK_CHARS)?,
        title: optional_text(object, "title", MAX_TITLE_CHARS)?,
        backend,
        bot_id,
        conversation_id: optional_text(object, "conversation_id", MAX_NAME_CHARS)?,
        steps: parse_steps(object)?,
    })
}

/// `steps`：可选的只读清单数组，逐项校验后归一到 [`ProgressList`]；空数组等于清空。
///
/// 与其它字段一样不静默截断：超过 [`MAX_PROGRESS_STEPS`] 项、缺少步骤文案、文案超长、
/// 状态取值不在三档内，一律回 `invalid_field`。
fn parse_steps(object: &Map<String, Value>) -> Result<Option<ProgressList>, ProtocolError> {
    let raw = match object.get("steps") {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(ProgressList::default())),
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(ProtocolError::new(
                ErrorCode::InvalidField,
                "\"steps\" must be an array",
            ))
        }
    };
    if raw.len() > MAX_PROGRESS_STEPS {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"steps\" exceeds {MAX_PROGRESS_STEPS} entries"),
        ));
    }
    for entry in raw {
        let record = entry.as_object().ok_or_else(|| {
            ProtocolError::new(ErrorCode::InvalidField, "steps item must be an object")
        })?;
        if record
            .keys()
            .any(|key| !matches!(key.as_str(), "content" | "status"))
        {
            return Err(ProtocolError::new(
                ErrorCode::InvalidField,
                "unknown step field",
            ));
        }
        // 逐项过一遍文本边界：缺字段、空白或超长都按 invalid_field 拒绝。
        text_field(record, "content", PROGRESS_STEP_TEXT_MAX)?;
        if let Some(status) = record.get("status") {
            let text = status.as_str().ok_or_else(|| {
                ProtocolError::new(
                    ErrorCode::InvalidField,
                    "\"steps[].status\" must be a string",
                )
            })?;
            let normalized = text.trim().to_ascii_lowercase();
            if !matches!(normalized.as_str(), "pending" | "in_progress" | "completed") {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidField,
                    "\"steps[].status\" must be one of pending, in_progress, completed",
                ));
            }
        }
    }
    Ok(if raw.is_empty() {
        Some(ProgressList::default())
    } else {
        parse_progress(&Value::Array(raw.clone()))
    })
}

fn parse_menu(object: &Map<String, Value>) -> Result<MenuRequest, ProtocolError> {
    let owner = required_str(object, "owner", MAX_OWNER_CHARS)?.to_ascii_lowercase();
    if !is_kebab(&owner) {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            "\"owner\" must be lowercase kebab-case",
        ));
    }
    let items = match object.get("items") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(entries)) => {
            if entries.len() > MAX_MENU_ITEMS {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidField,
                    format!("\"items\" exceeds {MAX_MENU_ITEMS} entries"),
                ));
            }
            let mut items = Vec::with_capacity(entries.len());
            for entry in entries {
                let record = entry.as_object().ok_or_else(|| {
                    ProtocolError::new(ErrorCode::InvalidField, "menu item must be an object")
                })?;
                let id = bounded_name(&required_str(record, "id", MAX_NAME_CHARS)?, "items[].id")?;
                let label = text_field(record, "label", MAX_MENU_LABEL_CHARS)?;
                let action = optional_text(record, "action", MAX_NAME_CHARS)?;
                items.push(MenuItem { id, label, action });
            }
            items
        }
        Some(_) => {
            return Err(ProtocolError::new(
                ErrorCode::InvalidField,
                "\"items\" must be an array",
            ))
        }
    };
    Ok(MenuRequest { owner, items })
}

fn is_kebab(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn required_str(
    object: &Map<String, Value>,
    key: &str,
    max_chars: usize,
) -> Result<String, ProtocolError> {
    let value = object.get(key).ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("missing required field \"{key}\""),
        )
    })?;
    let raw = value.as_str().ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a string"),
        )
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" is empty"),
        ));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" exceeds {max_chars} characters"),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" contains control characters"),
        ));
    }
    Ok(trimmed.to_owned())
}

/// 允许换行的文本字段：折叠首尾空白、去掉控制字符（换行折成空格），长度按字符数校验。
fn text_field(
    object: &Map<String, Value>,
    key: &str,
    max_chars: usize,
) -> Result<String, ProtocolError> {
    let value = object.get(key).ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("missing required field \"{key}\""),
        )
    })?;
    let raw = value.as_str().ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a string"),
        )
    })?;
    let collapsed = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" is empty"),
        ));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" exceeds {max_chars} characters"),
        ));
    }
    Ok(trimmed)
}

fn optional_text(
    object: &Map<String, Value>,
    key: &str,
    max_chars: usize,
) -> Result<Option<String>, ProtocolError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(_)) => Ok(Some(text_field(object, key, max_chars)?)),
        Some(_) => Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a string"),
        )),
    }
}

fn enum_field(
    object: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
) -> Result<String, ProtocolError> {
    let raw = object.get(key).ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("missing required field \"{key}\""),
        )
    })?;
    let text = raw.as_str().ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a string"),
        )
    })?;
    let normalized = text.trim().to_ascii_lowercase();
    if allowed.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be one of {}", allowed.join(", ")),
        ))
    }
}

fn name_field(object: &Map<String, Value>, key: &str) -> Result<String, ProtocolError> {
    let raw = required_str(object, key, MAX_NAME_CHARS)?;
    bounded_name(&raw, key)
}

/// 名称类字段：只允许字母、数字与 `._-`，禁止路径分隔符与空白。
fn bounded_name(value: &str, key: &str) -> Result<String, ProtocolError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" is empty"),
        ));
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" exceeds {MAX_NAME_CHARS} characters"),
        ));
    }
    // 素材来自本地文件名，事件和菜单标识仍限定为 ASCII。
    if matches!(key, "image" | "name")
        && bot_glance_core::pet_assets::is_safe_animation_name(trimmed)
        && !trimmed.chars().any(char::is_control)
    {
        return Ok(trimmed.to_owned());
    }
    if !trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        || trimmed == "."
        || trimmed == ".."
    {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" may only contain letters, digits, '.', '_' and '-'"),
        ));
    }
    Ok(trimmed.to_owned())
}

fn optional_label(object: &Map<String, Value>, key: &str) -> Result<Option<String>, ProtocolError> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value.as_str().ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a string"),
        )
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" exceeds {MAX_NAME_CHARS} characters"),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" contains control characters"),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn optional_bool(object: &Map<String, Value>, key: &str) -> Result<Option<bool>, ProtocolError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a boolean"),
        )),
    }
}

fn bounded_number(
    object: &Map<String, Value>,
    key: &str,
    limit: f64,
) -> Result<f64, ProtocolError> {
    let value = object.get(key).ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidRequest,
            format!("missing required field \"{key}\""),
        )
    })?;
    let number = value.as_f64().ok_or_else(|| {
        ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a number"),
        )
    })?;
    if !number.is_finite() || number.abs() > limit {
        return Err(ProtocolError::new(
            ErrorCode::InvalidField,
            format!("\"{key}\" must be a finite number within ±{limit}"),
        ));
    }
    Ok(number)
}

fn optional_integer(
    object: &Map<String, Value>,
    key: &str,
    min: u64,
    max: u64,
) -> Result<Option<u64>, ProtocolError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let number = value.as_u64().ok_or_else(|| {
                ProtocolError::new(
                    ErrorCode::InvalidField,
                    format!("\"{key}\" must be a non-negative integer"),
                )
            })?;
            if number < min || number > max {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidField,
                    format!("\"{key}\" must be within {min}..={max}"),
                ));
            }
            Ok(Some(number))
        }
    }
}

/// 成功响应帧；`id` 为 `None` 时不带 `id` 字段。
pub fn response_ok(id: Option<&str>, result: Value) -> Value {
    let mut frame = Map::new();
    frame.insert("v".to_owned(), json!(PROTOCOL_VERSION));
    frame.insert("type".to_owned(), json!("response"));
    if let Some(id) = id {
        frame.insert("id".to_owned(), json!(id));
    }
    frame.insert("ok".to_owned(), json!(true));
    frame.insert("result".to_owned(), result);
    Value::Object(frame)
}

/// 错误响应帧。
pub fn response_error(id: Option<&str>, error: &ProtocolError) -> Value {
    let mut frame = Map::new();
    frame.insert("v".to_owned(), json!(PROTOCOL_VERSION));
    frame.insert("type".to_owned(), json!("response"));
    if let Some(id) = id {
        frame.insert("id".to_owned(), json!(id));
    }
    frame.insert("ok".to_owned(), json!(false));
    frame.insert("error".to_owned(), error.to_json());
    Value::Object(frame)
}

/// `state` 快照事件帧。
pub fn state_event(snapshot: &Value) -> Value {
    json!({ "v": PROTOCOL_VERSION, "type": "state", "state": snapshot })
}

/// `lock_revoked` 事件帧。
pub fn lock_revoked_event(owner: &str, label: Option<&str>, cause: &str) -> Value {
    json!({
        "v": PROTOCOL_VERSION,
        "type": "lock_revoked",
        "owner": owner,
        "label": label,
        "cause": cause,
    })
}

/// `menu_click` 事件帧。
pub fn menu_click_event(item: &MenuItem, owner: &str) -> Value {
    json!({
        "v": PROTOCOL_VERSION,
        "type": "menu_click",
        "owner": owner,
        "id": item.id,
        "label": item.label,
        "action": item.action,
    })
}

/// 握手时单独回给新连接的提示（版本与上限），作为 `state` 事件之前的固定首帧。
pub fn hello_event(socket_path: &str) -> Value {
    json!({
        "v": PROTOCOL_VERSION,
        "type": "hello",
        "protocol": PROTOCOL_VERSION,
        "socket": socket_path,
        "max_frame_bytes": MAX_FRAME_BYTES,
        "max_clients": MAX_CLIENTS,
        "requests": [
            "say", "notify", "express", "anim", "sleep", "wake", "position", "throw",
            "work_status", "menu", "lock", "lock_release", "state",
        ],
        "events": ["hello", "state", "menu_click", "lock_revoked"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: Value) -> Result<ParsedRequest, IncomingError> {
        parse_line(&value.to_string())
    }

    fn error_code(value: Value) -> ErrorCode {
        parse(value).expect_err("expected error").error.code
    }

    #[test]
    fn say_accepts_text_image_duration_and_lock() {
        let parsed = parse(json!({
            "v": 1,
            "id": "req-1",
            "type": "say",
            "text": "  任务\n完成  ",
            "image": "cat-happy",
            "duration_ms": 3000,
            "anim": true,
            "lock": "alma",
        }))
        .expect("say parses");
        assert_eq!(parsed.id.as_deref(), Some("req-1"));
        let Request::Say(say) = parsed.request else {
            panic!("expected say request");
        };
        assert_eq!(say.text, "任务 完成");
        assert_eq!(say.image.as_deref(), Some("cat-happy"));
        assert_eq!(say.duration_ms, Some(3000));
        assert!(say.anim);
        assert_eq!(say.lock.as_deref(), Some("alma"));
    }

    #[test]
    fn local_asset_names_are_not_machine_ids() {
        for name in ["可爱", "工作状态-思考冒泡", "是啊，吃什么", "午后·小憩"]
        {
            assert!(parse(json!({"v":1,"type":"say","text":"hi","image":name})).is_ok());
            assert!(parse(json!({"v":1,"type":"anim","name":name})).is_ok());
        }
        for name in [".", "..", "a/b", "a\\b", "a\nb"] {
            assert!(parse(json!({"v":1,"type":"anim","name":name})).is_err());
        }
    }

    #[test]
    fn say_rejects_oversized_or_traversing_image() {
        let long = "字".repeat(MAX_TEXT_CHARS + 1);
        assert_eq!(
            error_code(json!({ "v": 1, "type": "say", "text": long })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "say", "text": "hi", "image": "../etc/passwd" })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "say", "text": "" })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "say", "text": "hi", "duration_ms": 10 })),
            ErrorCode::InvalidField
        );
    }

    #[test]
    fn unknown_operations_and_versions_return_errors_with_id() {
        let failure =
            parse(json!({ "v": 1, "id": "7", "type": "teleport" })).expect_err("unknown op fails");
        assert_eq!(failure.id.as_deref(), Some("7"));
        assert_eq!(failure.error.code, ErrorCode::Unsupported);

        let failure = parse(json!({ "v": 2, "id": "8", "type": "wake" })).expect_err("bad version");
        assert_eq!(failure.id.as_deref(), Some("8"));
        assert_eq!(failure.error.code, ErrorCode::InvalidRequest);

        let failure = parse_line("not json").expect_err("bad json");
        assert_eq!(failure.id, None);
        assert_eq!(failure.error.code, ErrorCode::InvalidRequest);

        let failure = parse(json!({ "id": "9", "type": "wake" })).expect_err("missing version");
        assert_eq!(failure.id.as_deref(), Some("9"));
    }

    #[test]
    fn frame_over_limit_is_rejected_before_parsing() {
        let line = "x".repeat(MAX_FRAME_BYTES + 1);
        let failure = parse_line(&line).expect_err("oversized frame");
        assert_eq!(failure.error.code, ErrorCode::FrameTooLarge);
    }

    #[test]
    fn work_status_state_null_clears_and_backend_defaults_to_driver() {
        let parsed =
            parse(json!({ "v": 1, "type": "work_status", "state": null })).expect("clear parses");
        let Request::WorkStatus(work) = parsed.request else {
            panic!("expected work_status");
        };
        assert_eq!(work.state, None);
        assert_eq!(work.backend, "driver");
        assert_eq!(work.bot_id, "driver");

        let parsed = parse(json!({
            "v": 1,
            "type": "work_status",
            "state": "Working",
            "task": "翻翻 README",
            "title": "线程 A",
            "backend": "alma",
            "bot_id": "helper",
            "conversation_id": "thread-1",
        }))
        .expect("work status parses");
        let Request::WorkStatus(work) = parsed.request else {
            panic!("expected work_status");
        };
        assert_eq!(work.state.as_deref(), Some("working"));
        assert_eq!(work.task.as_deref(), Some("翻翻 README"));
        assert_eq!(work.title.as_deref(), Some("线程 A"));
        assert_eq!(work.backend, "alma");
        assert_eq!(work.conversation_id.as_deref(), Some("thread-1"));

        assert_eq!(
            error_code(json!({ "v": 1, "type": "work_status", "state": "dancing" })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "work_status" })),
            ErrorCode::InvalidRequest
        );
    }

    #[test]
    fn menu_validates_owner_and_item_bounds() {
        let parsed = parse(json!({
            "v": 1,
            "type": "menu",
            "owner": "Alma",
            "items": [{ "id": "open", "label": "打开 Alma", "action": "thread" }],
        }))
        .expect("menu parses");
        let Request::Menu(menu) = parsed.request else {
            panic!("expected menu");
        };
        assert_eq!(menu.owner, "alma");
        assert_eq!(menu.items.len(), 1);
        assert_eq!(menu.items[0].action.as_deref(), Some("thread"));

        let empty = parse(json!({ "v": 1, "type": "menu", "owner": "alma", "items": [] }))
            .expect("empty menu clears");
        let Request::Menu(menu) = empty.request else {
            panic!("expected menu");
        };
        assert!(menu.items.is_empty());

        assert_eq!(
            error_code(json!({ "v": 1, "type": "menu", "owner": "Alma Bot" })),
            ErrorCode::InvalidField
        );
        let too_many = (0..=MAX_MENU_ITEMS)
            .map(|index| json!({ "id": format!("i{index}"), "label": "项" }))
            .collect::<Vec<_>>();
        assert_eq!(
            error_code(json!({ "v": 1, "type": "menu", "owner": "alma", "items": too_many })),
            ErrorCode::InvalidField
        );
    }

    #[test]
    fn steps_omitted_keeps_progress_and_explicit_empty_clears_it() {
        let empty = serde_json::Map::new();
        assert_eq!(parse_steps(&empty).unwrap(), None);
        for value in [json!(null), json!([])] {
            let frame = json!({"steps": value});
            assert_eq!(
                parse_steps(frame.as_object().unwrap()).unwrap(),
                Some(ProgressList::default())
            );
        }
        let extra = json!({"steps": [{"content":"编译", "extra":true}]});
        assert!(parse_steps(extra.as_object().unwrap()).is_err());
    }

    #[test]
    fn remaining_operations_round_trip_through_parse() {
        let parsed = parse(json!({ "v": 1, "type": "express", "reaction": "Sleepy" }))
            .expect("express parses");
        assert_eq!(
            parsed.request,
            Request::Express {
                reaction: "sleepy".to_owned()
            }
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "anim", "name": "walk1" }))
                .expect("anim parses")
                .request,
            Request::Anim {
                name: "walk1".to_owned(),
                once: true,
                lock: None,
            }
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "position", "x": 10.5, "y": -20.0 }))
                .expect("position parses")
                .request,
            Request::Position { x: 10.5, y: -20.0 }
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "throw", "vx": 300.0, "vy": -120.0 }))
                .expect("throw parses")
                .request,
            Request::Throw {
                vx: 300.0,
                vy: -120.0
            }
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "lock", "label": "alma", "ttl_ms": 1200 }))
                .expect("lock parses")
                .request,
            Request::Lock {
                label: Some("alma".to_owned()),
                ttl_ms: Some(1200),
            }
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "lock_release" }))
                .expect("lock_release parses")
                .request,
            Request::LockRelease
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "wake" }))
                .expect("wake parses")
                .request,
            Request::Wake
        );
        assert_eq!(
            parse(json!({ "v": 1, "type": "state" }))
                .expect("state parses")
                .request,
            Request::State
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "position", "x": "left", "y": 1 })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(json!({ "v": 1, "type": "lock", "ttl_ms": 1 })),
            ErrorCode::InvalidField
        );
        assert_eq!(
            error_code(
                json!({ "v": 1, "type": "notify", "title": "t", "text": "b", "level": "loud" })
            ),
            ErrorCode::InvalidField
        );
    }

    #[test]
    fn responses_and_events_carry_protocol_version_and_type() {
        let ok = response_ok(Some("a"), json!({ "delivered": true }));
        assert_eq!(ok["v"], json!(PROTOCOL_VERSION));
        assert_eq!(ok["type"], json!("response"));
        assert_eq!(ok["id"], json!("a"));
        assert_eq!(ok["ok"], json!(true));

        let error = response_error(None, &ProtocolError::new(ErrorCode::Locked, "held"));
        assert!(error.get("id").is_none());
        assert_eq!(error["error"]["code"], json!("locked"));

        let event = lock_revoked_event("alma", Some("占用"), "user");
        assert_eq!(event["type"], json!("lock_revoked"));
        assert_eq!(event["cause"], json!("user"));
        assert_eq!(event["label"], json!("占用"));

        let click = menu_click_event(
            &MenuItem {
                id: "open".to_owned(),
                label: "打开".to_owned(),
                action: Some("thread".to_owned()),
            },
            "alma",
        );
        assert_eq!(click["type"], json!("menu_click"));
        assert_eq!(click["owner"], json!("alma"));
        assert_eq!(click["id"], json!("open"));

        let state = state_event(&json!({ "companion": "pet" }));
        assert_eq!(state["type"], json!("state"));
        assert_eq!(state["state"]["companion"], json!("pet"));

        let hello = hello_event("/run/user/1/bot-glance.sock");
        assert_eq!(hello["type"], json!("hello"));
        assert_eq!(hello["socket"], json!("/run/user/1/bot-glance.sock"));
    }
}

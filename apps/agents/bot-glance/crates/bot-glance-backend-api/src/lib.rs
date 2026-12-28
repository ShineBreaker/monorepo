//! 多后端领域契约：后端标识、能力、探测、插件状态、Bot 档案、事件与三个适配器 Trait。
//!
//! 本模块不依赖任何 GUI/终端/网络实现；各后端适配器（DSH/DS-Bot、Alma、后续 MiniMax）
//! 在实现这些 Trait 时保持外部输入只校验一次，内部传递已定型的类型。

use async_channel::Receiver;
use serde::de::Error as DeError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::future::Future;
use std::sync::Arc;

pub mod progress;

pub use progress::{parse_progress, ProgressList, ProgressStep, ProgressStepStatus};

/// 支持的后端标识。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BackendId {
    Dsh,
    Alma,
    Other(BackendName),
}

/// Canonical extension identifier, limited to 32 ASCII kebab-case bytes.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct BackendName {
    bytes: [u8; 32],
    len: u8,
}

impl BackendName {
    fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        if value.is_empty()
            || value.len() > 32
            || value.starts_with('-')
            || value.ends_with('-')
            || value.contains("--")
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return None;
        }
        let mut bytes = [0; 32];
        bytes[..value.len()].copy_from_slice(value.as_bytes());
        Some(Self {
            bytes,
            len: value.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)])
            .expect("backend name is validated as ASCII")
    }
}

impl fmt::Debug for BackendName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("BackendName")
            .field(&self.as_str())
            .finish()
    }
}

impl BackendId {
    /// 从配置、序列化或注册声明解析稳定的 kebab-case 标识。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "dsh" => Some(Self::Dsh),
            "alma" => Some(Self::Alma),
            _ => BackendName::parse(&normalized).map(Self::Other),
        }
    }

    /// 稳定的字符串标识（配置、日志与序列化共用）。
    pub fn as_str(&self) -> &str {
        match self {
            Self::Dsh => "dsh",
            Self::Alma => "alma",
            Self::Other(value) => value.as_str(),
        }
    }
}

impl Serialize for BackendId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for BackendId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).ok_or_else(|| D::Error::custom("invalid backend identifier"))
    }
}

impl fmt::Display for BackendId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 后端能力集合；UI 只按能力开关功能，不按后端名做特例分支。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackendCapabilities {
    pub multi_bot: bool,
    pub streaming: bool,
    pub approvals: bool,
    pub questions: bool,
    pub workspace_mode: bool,
    pub pet_control_tool: bool,
}

/// 零配置探测结果。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BackendDetection {
    NotInstalled,
    Stopped,
    NeedsAuth,
    Ready { bots_count: usize },
}

/// 内嵌/后端插件的当前状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    NotInstalled,
    InstalledDisabled,
    Active,
    Outdated,
}

/// 单个 Bot 的运行状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotRunState {
    Idle,
    Working,
    NeedsInput,
    Done,
    Error,
}

/// 后端暴露的统一 Bot 档案。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotProfile {
    pub backend: BackendId,
    pub bot_id: String,
    pub name: String,
    pub slug: String,
    pub avatar: Option<String>,
    pub color: Option<String>,
    pub state: BotRunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// 流式增量类型。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Text,
    Thinking,
    ToolProgress,
}

/// 需要用户处理的操作。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PendingAction {
    Approval {
        id: String,
        title: String,
        detail: String,
    },
    Question {
        id: String,
        prompt: String,
        choices: Vec<String>,
    },
}

impl PendingAction {
    /// 动作标识；响应时回传给对应后端。
    pub fn id(&self) -> &str {
        match self {
            Self::Approval { id, .. } | Self::Question { id, .. } => id,
        }
    }
}

/// 调用方对 [`PendingAction`] 的回答。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActionResponse {
    Approve,
    Reject { reason: Option<String> },
    Text(String),
    Choice { index: usize },
}

/// 后端插件可请求的桌宠动作。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PetAction {
    Emote { name: String },
    Say { text: String },
    Remind { text: String, after_secs: u64 },
}

/// 后端推给本体的统一事件。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BotEvent {
    StatusChanged {
        backend: BackendId,
        bot_id: String,
        state: BotRunState,
        summary: String,
        /// 事件来源的可读标题（如会话/线程标题）；缺省时由 UI 按 Bot 档案回退。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// 事件自带的安全任务摘要（如工具级人话文案）；缺省时 UI 用本地台词池。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
        /// 事件自带的只读任务清单（agent 真实清单事件才有）；缺省时气泡回到普通工作台词。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<ProgressList>,
    },
    StreamDelta {
        backend: BackendId,
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation_id: Option<String>,
        kind: StreamKind,
        chunk: String,
    },
    ActionRequired(PendingAction),
    PetDirective(PetAction),
}

/// 经后端事件流消费的接收端。
pub type BotEventStream = Receiver<BotEvent>;

/// 消息附件：本机文件名与路径。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub path: String,
}

/// 历史消息角色。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
    System,
}

/// 历史消息条目。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HistoryMessage {
    pub id: String,
    pub role: MessageRole,
    pub text: String,
    pub timestamp_ms: u64,
}

/// 一页历史记录。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub messages: Vec<HistoryMessage>,
    pub next_cursor: Option<String>,
}

/// 后端适配器调用失败的原因；失败保留现场，不吞成空成功。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackendError {
    NotInstalled,
    NotReady,
    PluginInstallFailed(String),
    Unavailable(String),
    InvalidInput(String),
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => formatter.write_str("backend is not installed"),
            Self::NotReady => formatter.write_str("backend is not ready"),
            Self::PluginInstallFailed(detail) => {
                write!(formatter, "plugin install failed: {detail}")
            }
            Self::Unavailable(detail) => write!(formatter, "backend unavailable: {detail}"),
            Self::InvalidInput(detail) => write!(formatter, "invalid input: {detail}"),
        }
    }
}

impl std::error::Error for BackendError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackendConfigValueType {
    Boolean,
    String,
    Integer,
    Float,
    Array,
    Table,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackendConfigConstraint {
    None,
    LoopbackHttpBaseUrl,
    NonEmptyString,
    IntegerRange { min: i64, max: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackendConfigField {
    pub key: String,
    pub value_type: BackendConfigValueType,
    pub required: bool,
    pub default: Option<toml::Value>,
    pub constraint: BackendConfigConstraint,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BackendConfigSchema {
    pub fields: Vec<BackendConfigField>,
    pub reject_unknown_fields: bool,
}

impl BackendConfigSchema {
    /// 校验声明字段并补齐默认值；默认保留未知字段以维持未来/旧版配置的 round-trip。
    pub fn validate(&self, values: &toml::Table) -> Result<toml::Table, BackendError> {
        let mut normalized = values.clone();
        let mut declared = std::collections::HashSet::new();
        for field in &self.fields {
            if field.key.is_empty() || !declared.insert(field.key.as_str()) {
                return Err(BackendError::InvalidInput(format!(
                    "invalid or duplicate backend config schema field {:?}",
                    field.key
                )));
            }
            validate_config_constraint(field)?;
            let value = normalized.get(&field.key).or(field.default.as_ref());
            if let Some(value) = value {
                if !field_matches_type(value, field.value_type) {
                    return Err(BackendError::InvalidInput(format!(
                        "backend config field {:?} must be {:?}",
                        field.key, field.value_type
                    )));
                }
                let value = match field.constraint {
                    BackendConfigConstraint::None => value.clone(),
                    BackendConfigConstraint::LoopbackHttpBaseUrl => {
                        let Some(url) = value.as_str() else {
                            return Err(BackendError::InvalidInput(format!(
                                "backend config field {:?} must be a string",
                                field.key
                            )));
                        };
                        toml::Value::String(normalize_loopback_http_base_url(url)?)
                    }
                    BackendConfigConstraint::NonEmptyString => {
                        if value.as_str().is_none_or(|value| value.trim().is_empty()) {
                            return Err(BackendError::InvalidInput(format!(
                                "backend config field {:?} must not be empty",
                                field.key
                            )));
                        }
                        value.clone()
                    }
                    BackendConfigConstraint::IntegerRange { min, max } => {
                        let Some(number) = value.as_integer() else {
                            return Err(BackendError::InvalidInput(format!(
                                "backend config field {:?} must be an integer",
                                field.key
                            )));
                        };
                        if !(min..=max).contains(&number) {
                            return Err(BackendError::InvalidInput(format!(
                                "backend config field {:?} must be between {min} and {max}",
                                field.key
                            )));
                        }
                        value.clone()
                    }
                };
                normalized.insert(field.key.clone(), value);
            } else if field.required {
                return Err(BackendError::InvalidInput(format!(
                    "missing required backend config field {:?}",
                    field.key
                )));
            }
        }
        if self.reject_unknown_fields {
            if let Some(key) = normalized
                .keys()
                .find(|key| !self.fields.iter().any(|field| &field.key == *key))
            {
                return Err(BackendError::InvalidInput(format!(
                    "unknown backend config field {key:?}"
                )));
            }
        }
        Ok(normalized)
    }
}

fn validate_config_constraint(field: &BackendConfigField) -> Result<(), BackendError> {
    let compatible = match field.constraint {
        BackendConfigConstraint::None => true,
        BackendConfigConstraint::LoopbackHttpBaseUrl | BackendConfigConstraint::NonEmptyString => {
            field.value_type == BackendConfigValueType::String
        }
        BackendConfigConstraint::IntegerRange { min, max } => {
            field.value_type == BackendConfigValueType::Integer && min <= max
        }
    };
    if compatible {
        Ok(())
    } else {
        Err(BackendError::InvalidInput(format!(
            "backend config constraint {:?} is incompatible with field {:?} type {:?}",
            field.constraint, field.key, field.value_type
        )))
    }
}

fn field_matches_type(value: &toml::Value, value_type: BackendConfigValueType) -> bool {
    match value_type {
        BackendConfigValueType::Boolean => value.is_bool(),
        BackendConfigValueType::String => value.is_str(),
        BackendConfigValueType::Integer => value.is_integer(),
        BackendConfigValueType::Float => value.is_float() || value.is_integer(),
        BackendConfigValueType::Array => value.is_array(),
        BackendConfigValueType::Table => value.is_table(),
    }
}

/// 归一化并验证仅 loopback 的 HTTP 基址。
pub fn normalize_loopback_http_base_url(value: &str) -> Result<String, BackendError> {
    let value = value.trim();
    let mut url = url::Url::parse(value).map_err(|_| {
        BackendError::InvalidInput(format!("{value:?} is not a valid loopback HTTP URL"))
    })?;
    let loopback = url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
    });
    if url.scheme() != "http"
        || !loopback
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(BackendError::InvalidInput(format!(
            "{value:?} must be a loopback HTTP URL without credentials or query"
        )));
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| {
                BackendError::InvalidInput(format!("{value:?} cannot be used as a base URL"))
            })?
            .push("");
    }
    Ok(url.to_string())
}

/// 后端元数据、能力与零配置探测。
pub trait BackendAdapter: Send + Sync {
    fn id(&self) -> BackendId;
    fn display_name(&self) -> &str;
    fn capabilities(&self) -> BackendCapabilities;
    fn detect(&self) -> BackendDetection;
    fn config_schema(&self) -> BackendConfigSchema {
        BackendConfigSchema::default()
    }
    fn can_enable_without_auth(&self) -> bool {
        false
    }
    fn is_workspace_target(&self, _bot_id: &str) -> bool {
        false
    }
    fn shutdown(&self) {}
}

/// 后端插件的一键启停与安装状态。
pub trait PluginInstaller: Send + Sync {
    fn plugin_state(&self) -> PluginState;
    fn enable_backend(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn disable_backend(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn uninstall_plugin(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
}

/// 统一 Bot 操作与实时事件流。
pub trait BotClient: Send + Sync {
    fn list_bots(&self) -> impl Future<Output = Result<Vec<BotProfile>, BackendError>> + Send;
    fn send_message(
        &self,
        target_bot: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn fetch_history(
        &self,
        target_bot: &str,
        cursor: Option<&str>,
    ) -> impl Future<Output = Result<HistoryPage, BackendError>> + Send;
    fn respond_action(
        &self,
        action_id: &str,
        answer: ActionResponse,
    ) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn cancel_run(&self, run_id: &str) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn subscribe(&self) -> impl Future<Output = Result<BotEventStream, BackendError>> + Send;
}

/// 已注册后端异步操作的对象安全返回类型。
pub type BackendFuture<'a, T> = futures_util::future::BoxFuture<'a, T>;

/// 对象安全的已注册后端操作面；把具体适配器的异步实现收敛到一个注册入口。
pub trait BackendPort: Send + Sync {
    fn id(&self) -> BackendId;
    fn display_name(&self) -> &str;
    fn capabilities(&self) -> BackendCapabilities;
    fn detect(&self) -> BackendDetection;
    fn config_schema(&self) -> BackendConfigSchema;
    fn can_enable_without_auth(&self) -> bool;
    fn is_workspace_target(&self, bot_id: &str) -> bool;
    fn shutdown(&self);
    fn plugin_state(&self) -> PluginState;
    fn enable_backend(&self) -> BackendFuture<'_, Result<(), BackendError>>;
    fn disable_backend(&self) -> BackendFuture<'_, Result<(), BackendError>>;
    fn uninstall_plugin(&self) -> BackendFuture<'_, Result<(), BackendError>>;
    fn list_bots(&self) -> BackendFuture<'_, Result<Vec<BotProfile>, BackendError>>;
    fn send_message<'a>(
        &'a self,
        target_bot: &'a str,
        text: &'a str,
        attachments: &'a [Attachment],
    ) -> BackendFuture<'a, Result<(), BackendError>>;
    fn fetch_history<'a>(
        &'a self,
        target_bot: &'a str,
        cursor: Option<&'a str>,
    ) -> BackendFuture<'a, Result<HistoryPage, BackendError>>;
    fn respond_action<'a>(
        &'a self,
        action_id: &'a str,
        answer: ActionResponse,
    ) -> BackendFuture<'a, Result<(), BackendError>>;
    fn cancel_run<'a>(&'a self, run_id: &'a str) -> BackendFuture<'a, Result<(), BackendError>>;
    fn subscribe(&self) -> BackendFuture<'_, Result<BotEventStream, BackendError>>;
}

/// 将任意符合领域契约的适配器包装成可放入注册表的对象。
pub struct BackendRegistration<T>(Arc<T>);

impl<T> BackendRegistration<T> {
    pub fn new(adapter: Arc<T>) -> Self {
        Self(adapter)
    }
}

impl<T> BackendPort for BackendRegistration<T>
where
    T: BackendAdapter + PluginInstaller + BotClient,
{
    fn id(&self) -> BackendId {
        self.0.id()
    }

    fn display_name(&self) -> &str {
        self.0.display_name()
    }

    fn capabilities(&self) -> BackendCapabilities {
        self.0.capabilities()
    }

    fn detect(&self) -> BackendDetection {
        self.0.detect()
    }

    fn config_schema(&self) -> BackendConfigSchema {
        self.0.config_schema()
    }

    fn can_enable_without_auth(&self) -> bool {
        self.0.can_enable_without_auth()
    }

    fn is_workspace_target(&self, bot_id: &str) -> bool {
        self.0.is_workspace_target(bot_id)
    }

    fn shutdown(&self) {
        BackendAdapter::shutdown(self.0.as_ref());
    }

    fn plugin_state(&self) -> PluginState {
        PluginInstaller::plugin_state(self.0.as_ref())
    }

    fn enable_backend(&self) -> BackendFuture<'_, Result<(), BackendError>> {
        Box::pin(PluginInstaller::enable_backend(self.0.as_ref()))
    }

    fn disable_backend(&self) -> BackendFuture<'_, Result<(), BackendError>> {
        Box::pin(PluginInstaller::disable_backend(self.0.as_ref()))
    }

    fn uninstall_plugin(&self) -> BackendFuture<'_, Result<(), BackendError>> {
        Box::pin(PluginInstaller::uninstall_plugin(self.0.as_ref()))
    }

    fn list_bots(&self) -> BackendFuture<'_, Result<Vec<BotProfile>, BackendError>> {
        Box::pin(BotClient::list_bots(self.0.as_ref()))
    }

    fn send_message<'a>(
        &'a self,
        target_bot: &'a str,
        text: &'a str,
        attachments: &'a [Attachment],
    ) -> BackendFuture<'a, Result<(), BackendError>> {
        Box::pin(BotClient::send_message(
            self.0.as_ref(),
            target_bot,
            text,
            attachments,
        ))
    }

    fn fetch_history<'a>(
        &'a self,
        target_bot: &'a str,
        cursor: Option<&'a str>,
    ) -> BackendFuture<'a, Result<HistoryPage, BackendError>> {
        Box::pin(BotClient::fetch_history(
            self.0.as_ref(),
            target_bot,
            cursor,
        ))
    }

    fn respond_action<'a>(
        &'a self,
        action_id: &'a str,
        answer: ActionResponse,
    ) -> BackendFuture<'a, Result<(), BackendError>> {
        Box::pin(BotClient::respond_action(
            self.0.as_ref(),
            action_id,
            answer,
        ))
    }

    fn cancel_run<'a>(&'a self, run_id: &'a str) -> BackendFuture<'a, Result<(), BackendError>> {
        Box::pin(BotClient::cancel_run(self.0.as_ref(), run_id))
    }

    fn subscribe(&self) -> BackendFuture<'_, Result<BotEventStream, BackendError>> {
        Box::pin(BotClient::subscribe(self.0.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn dsh_capabilities() -> BackendCapabilities {
        BackendCapabilities {
            multi_bot: true,
            streaming: true,
            approvals: true,
            questions: true,
            workspace_mode: true,
            pet_control_tool: false,
        }
    }

    struct MockBackend {
        id: BackendId,
        display_name: String,
        detection: BackendDetection,
        plugin_state: Mutex<PluginState>,
        bots: Vec<BotProfile>,
    }

    impl BackendAdapter for MockBackend {
        fn id(&self) -> BackendId {
            self.id
        }

        fn display_name(&self) -> &str {
            &self.display_name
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

        fn detect(&self) -> BackendDetection {
            self.detection.clone()
        }
    }

    impl PluginInstaller for MockBackend {
        fn plugin_state(&self) -> PluginState {
            *self.plugin_state.lock().expect("plugin state lock")
        }

        async fn enable_backend(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            match *state {
                PluginState::NotInstalled => Err(BackendError::PluginInstallFailed(
                    "no bundled plugin".to_string(),
                )),
                PluginState::InstalledDisabled | PluginState::Outdated => {
                    *state = PluginState::Active;
                    Ok(())
                }
                // 幂等：已经 Active 时再次启用不报错、不改变状态。
                PluginState::Active => Ok(()),
            }
        }

        async fn disable_backend(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            if *state == PluginState::Active {
                *state = PluginState::InstalledDisabled;
            }
            Ok(())
        }

        async fn uninstall_plugin(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            *state = PluginState::NotInstalled;
            Ok(())
        }
    }

    impl BotClient for MockBackend {
        fn list_bots(&self) -> impl Future<Output = Result<Vec<BotProfile>, BackendError>> + Send {
            let bots = self.bots.clone();
            async move { Ok(bots) }
        }

        fn send_message(
            &self,
            target_bot: &str,
            text: &str,
            attachments: &[Attachment],
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let valid = !target_bot.is_empty() && (!text.is_empty() || !attachments.is_empty());
            async move {
                if valid {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput(
                        "target_bot and message payload are required".to_string(),
                    ))
                }
            }
        }

        fn fetch_history(
            &self,
            _target_bot: &str,
            cursor: Option<&str>,
        ) -> impl Future<Output = Result<HistoryPage, BackendError>> + Send {
            let cursor = cursor.map(str::to_owned);
            async move {
                Ok(HistoryPage {
                    messages: Vec::new(),
                    next_cursor: cursor,
                })
            }
        }

        fn respond_action(
            &self,
            action_id: &str,
            _answer: ActionResponse,
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let accepted = !action_id.is_empty();
            async move {
                if accepted {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput("missing action id".to_string()))
                }
            }
        }

        fn cancel_run(
            &self,
            run_id: &str,
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let accepted = !run_id.is_empty();
            async move {
                if accepted {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput("missing run id".to_string()))
                }
            }
        }

        async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
            let (sender, receiver) = async_channel::unbounded();
            let event = BotEvent::StatusChanged {
                backend: self.id,
                bot_id: "main".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
                title: None,
                task: None,
                progress: None,
            };
            let _ = sender.try_send(event);
            drop(sender);
            Ok(receiver)
        }
    }

    #[test]
    fn backend_ids_serialize_to_stable_kebab_case() {
        assert_eq!(serde_json::to_string(&BackendId::Dsh).unwrap(), "\"dsh\"");
        assert_eq!(serde_json::to_string(&BackendId::Alma).unwrap(), "\"alma\"");
        assert_eq!(BackendId::Dsh.as_str(), "dsh");
        assert_eq!(BackendId::Alma.as_str(), "alma");
        assert_eq!(BackendId::Dsh.to_string(), "dsh");
        let extension = BackendId::parse(" MiniMax-Code ").expect("valid extension id");
        assert_eq!(extension.as_str(), "minimax-code");
        assert_eq!(
            serde_json::to_string(&extension).unwrap(),
            r#""minimax-code""#
        );
        assert_eq!(
            serde_json::from_str::<BackendId>(r#""minimax-code""#).unwrap(),
            extension
        );
        assert!(BackendId::parse("../minimax").is_none());
        assert!(BackendId::parse("mini--max").is_none());
        assert!(BackendId::parse("a-very-long-backend-identifier-exceeding-32").is_none());
    }

    #[test]
    fn detection_and_plugin_state_round_trip_through_json() {
        let cases = [
            BackendDetection::NotInstalled,
            BackendDetection::Stopped,
            BackendDetection::NeedsAuth,
            BackendDetection::Ready { bots_count: 3 },
        ];
        for case in cases {
            let encoded = serde_json::to_string(&case).expect("serialize detection");
            let decoded: BackendDetection =
                serde_json::from_str(&encoded).expect("deserialize detection");
            assert_eq!(decoded, case);
        }
        let ready: BackendDetection =
            serde_json::from_str(r#"{"state":"ready","bots_count":2}"#).unwrap();
        assert_eq!(ready, BackendDetection::Ready { bots_count: 2 });

        for state in [
            PluginState::NotInstalled,
            PluginState::InstalledDisabled,
            PluginState::Active,
            PluginState::Outdated,
        ] {
            let encoded = serde_json::to_string(&state).expect("serialize plugin state");
            let decoded: PluginState = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, state);
        }
    }

    #[test]
    fn bot_profile_and_events_round_trip() {
        let profile = BotProfile {
            backend: BackendId::Dsh,
            bot_id: "main".to_string(),
            name: "Cindy".to_string(),
            slug: "cindy".to_string(),
            avatar: Some("https://example.test/avatar.png".to_string()),
            color: Some("#4f8cc9".to_string()),
            state: BotRunState::Idle,
            dm_thread_id: None,
            status: None,
        };
        let decoded: BotProfile =
            serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
        assert_eq!(decoded, profile);

        let events = [
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "main".to_string(),
                state: BotRunState::NeedsInput,
                summary: "waiting for approval".to_string(),
                title: None,
                task: None,
                progress: None,
            },
            BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "run-1".to_string(),
                conversation_id: None,
                kind: StreamKind::Thinking,
                chunk: "分析中".to_string(),
            },
            BotEvent::ActionRequired(PendingAction::Approval {
                id: "action-1".to_string(),
                title: "运行命令".to_string(),
                detail: "ls -la".to_string(),
            }),
            BotEvent::ActionRequired(PendingAction::Question {
                id: "action-2".to_string(),
                prompt: "选哪一个？".to_string(),
                choices: vec!["A".to_string(), "B".to_string()],
            }),
            BotEvent::PetDirective(PetAction::Remind {
                text: "休息一下".to_string(),
                after_secs: 1800,
            }),
        ];
        for event in events {
            let encoded = serde_json::to_string(&event).unwrap();
            let decoded: BotEvent = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, event);
        }
        let legacy_delta = r#"{"event":"stream_delta","backend":"dsh","run_id":"run-1","kind":"text","chunk":"hello"}"#;
        let decoded: BotEvent = serde_json::from_str(legacy_delta).unwrap();
        assert_eq!(
            decoded,
            BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "run-1".to_string(),
                conversation_id: None,
                kind: StreamKind::Text,
                chunk: "hello".to_string(),
            }
        );
        let pending = PendingAction::Question {
            id: "action-2".to_string(),
            prompt: String::new(),
            choices: Vec::new(),
        };
        assert_eq!(pending.id(), "action-2");
    }

    #[tokio::test]
    async fn backend_adapter_and_installer_follow_contract() {
        let backend = MockBackend {
            id: BackendId::Alma,
            display_name: "Alma".to_owned(),
            detection: BackendDetection::Ready { bots_count: 2 },
            plugin_state: Mutex::new(PluginState::InstalledDisabled),
            bots: Vec::new(),
        };
        assert_eq!(backend.id(), BackendId::Alma);
        assert_eq!(backend.display_name(), "Alma");
        assert_eq!(backend.detect(), BackendDetection::Ready { bots_count: 2 });
        assert!(backend.capabilities().pet_control_tool);
        assert_ne!(backend.capabilities(), dsh_capabilities());

        assert_eq!(backend.plugin_state(), PluginState::InstalledDisabled);
        backend.enable_backend().await.expect("enable succeeds");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        backend
            .enable_backend()
            .await
            .expect("enable is idempotent");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        backend.disable_backend().await.expect("disable succeeds");
        assert_eq!(backend.plugin_state(), PluginState::InstalledDisabled);
        backend
            .uninstall_plugin()
            .await
            .expect("uninstall succeeds");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);
        let error = backend
            .enable_backend()
            .await
            .expect_err("not installed cannot enable");
        assert_eq!(
            error,
            BackendError::PluginInstallFailed("no bundled plugin".to_string())
        );
        assert!(error.to_string().contains("plugin install failed"));
    }

    #[tokio::test]
    async fn registered_adapter_exposes_the_shared_backend_contract() {
        let id = BackendId::parse("minimax-code").expect("valid extension id");
        let backend = MockBackend {
            id,
            display_name: "MiniMax Code".to_owned(),
            detection: BackendDetection::Ready { bots_count: 1 },
            plugin_state: Mutex::new(PluginState::InstalledDisabled),
            bots: vec![BotProfile {
                backend: id,
                bot_id: "main".to_owned(),
                name: "MiniMax Code".to_owned(),
                slug: "main".to_owned(),
                avatar: None,
                color: None,
                state: BotRunState::Idle,
                dm_thread_id: None,
                status: None,
            }],
        };
        let registered = BackendRegistration::new(Arc::new(backend));

        assert_eq!(registered.id(), id);
        assert_eq!(registered.display_name(), "MiniMax Code");
        assert_eq!(
            registered.detect(),
            BackendDetection::Ready { bots_count: 1 }
        );
        assert_eq!(registered.plugin_state(), PluginState::InstalledDisabled);
        registered
            .enable_backend()
            .await
            .expect("registered adapter enables");
        assert_eq!(registered.plugin_state(), PluginState::Active);
        assert_eq!(registered.list_bots().await.unwrap()[0].backend, id);
        registered
            .send_message("main", "hello", &[])
            .await
            .expect("registered adapter sends prompts");
        assert_eq!(
            registered
                .fetch_history("main", Some("next"))
                .await
                .unwrap()
                .next_cursor
                .as_deref(),
            Some("next")
        );
        registered
            .respond_action("action", ActionResponse::Approve)
            .await
            .expect("registered adapter responds to actions");
        registered
            .cancel_run("run")
            .await
            .expect("registered adapter cancels runs");
        let stream = registered.subscribe().await.expect("subscribe");
        let event = stream.recv().await.expect("event");
        assert!(matches!(event, BotEvent::StatusChanged { backend, .. } if backend == id));
    }

    #[tokio::test]
    async fn bot_client_lists_bots_and_streams_events() {
        let profile = BotProfile {
            backend: BackendId::Alma,
            bot_id: "main".to_string(),
            name: "Alma".to_string(),
            slug: "alma".to_string(),
            avatar: None,
            color: None,
            state: BotRunState::Idle,
            dm_thread_id: None,
            status: None,
        };
        let client = MockBackend {
            id: BackendId::Alma,
            display_name: "Alma".to_owned(),
            detection: BackendDetection::Ready { bots_count: 1 },
            plugin_state: Mutex::new(PluginState::Active),
            bots: vec![profile.clone()],
        };
        let bots = client.list_bots().await.expect("list bots");
        assert_eq!(bots, vec![profile]);
        client
            .send_message("main", "你好", &[])
            .await
            .expect("send message");
        let attachment = Attachment {
            name: "note.txt".to_string(),
            path: "/tmp/note.txt".to_string(),
        };
        client
            .send_message("main", "", &[attachment])
            .await
            .expect("attachment-only message");
        let error = client
            .send_message("", "hi", &[])
            .await
            .expect_err("empty target rejected");
        assert_eq!(
            error,
            BackendError::InvalidInput("target_bot and message payload are required".to_string())
        );
        let page = client.fetch_history("main", Some("next")).await.unwrap();
        assert_eq!(page.next_cursor.as_deref(), Some("next"));
        client
            .respond_action("action-1", ActionResponse::Approve)
            .await
            .expect("respond action");
        client.cancel_run("run-1").await.expect("cancel run");
        let stream = client.subscribe().await.expect("subscribe");
        let event = stream.recv().await.expect("event available");
        assert_eq!(
            event,
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "main".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
                title: None,
                task: None,
                progress: None,
            }
        );
    }

    #[test]
    fn adapter_configuration_schema_applies_defaults_validates_and_preserves_unknown_values() {
        let schema = BackendConfigSchema {
            fields: vec![
                BackendConfigField {
                    key: "enabled".to_owned(),
                    value_type: BackendConfigValueType::Boolean,
                    required: false,
                    default: Some(toml::Value::Boolean(false)),
                    constraint: BackendConfigConstraint::None,
                },
                BackendConfigField {
                    key: "url".to_owned(),
                    value_type: BackendConfigValueType::String,
                    required: true,
                    default: None,
                    constraint: BackendConfigConstraint::LoopbackHttpBaseUrl,
                },
                BackendConfigField {
                    key: "port".to_owned(),
                    value_type: BackendConfigValueType::Integer,
                    required: false,
                    default: Some(toml::Value::Integer(23001)),
                    constraint: BackendConfigConstraint::IntegerRange { min: 1, max: 65535 },
                },
            ],
            reject_unknown_fields: false,
        };
        let mut values = toml::Table::new();
        values.insert(
            "url".to_owned(),
            toml::Value::String("http://localhost:23001".to_owned()),
        );
        values.insert("future_key".to_owned(), toml::Value::Integer(7));
        let normalized = schema.validate(&values).expect("valid backend config");
        assert_eq!(normalized["enabled"].as_bool(), Some(false));
        assert_eq!(normalized["url"].as_str(), Some("http://localhost:23001/"));
        assert_eq!(normalized["port"].as_integer(), Some(23001));
        assert_eq!(normalized["future_key"].as_integer(), Some(7));

        values.insert("enabled".to_owned(), toml::Value::String("yes".to_owned()));
        assert!(matches!(
            schema.validate(&values),
            Err(BackendError::InvalidInput(_))
        ));
        values.insert("enabled".to_owned(), toml::Value::Boolean(true));
        values.insert(
            "url".to_owned(),
            toml::Value::String("https://example.com".to_owned()),
        );
        assert!(matches!(
            schema.validate(&values),
            Err(BackendError::InvalidInput(_))
        ));
        values.insert(
            "url".to_owned(),
            toml::Value::String("http://localhost".to_owned()),
        );
        values.insert("port".to_owned(), toml::Value::Integer(65536));
        assert!(matches!(
            schema.validate(&values),
            Err(BackendError::InvalidInput(_))
        ));
    }

    #[test]
    fn invalid_schema_constraint_combinations_return_errors_without_panicking() {
        let invalid_fields = [
            (
                BackendConfigValueType::Boolean,
                BackendConfigConstraint::LoopbackHttpBaseUrl,
                toml::Value::Boolean(true),
            ),
            (
                BackendConfigValueType::Float,
                BackendConfigConstraint::IntegerRange { min: 1, max: 9 },
                toml::Value::Float(1.5),
            ),
            (
                BackendConfigValueType::Integer,
                BackendConfigConstraint::IntegerRange { min: 9, max: 1 },
                toml::Value::Integer(5),
            ),
        ];
        for (value_type, constraint, value) in invalid_fields {
            let schema = BackendConfigSchema {
                fields: vec![BackendConfigField {
                    key: "value".to_owned(),
                    value_type,
                    required: true,
                    default: None,
                    constraint,
                }],
                reject_unknown_fields: false,
            };
            let values = toml::Table::from_iter([("value".to_owned(), value)]);
            assert!(matches!(
                schema.validate(&values),
                Err(BackendError::InvalidInput(_))
            ));
        }
    }
}

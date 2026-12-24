//! 原生 DSH 工作区模式：模型目录、工作区注册表、会话投影与 TUI 纯状态机。
//!
//! 这里不直接做网络 I/O；后台由 `native_bridge.rs` 负责连接 `dsh web` 并把
//! `$events` / `workspace/follow` / `session/follow` 与 unary RPC 结果作为事件送回。

use super::app::{ChatEntry, ChatRole, EntrySource, ScrollState};
use super::error::{SecretRedactor, UiError};
use super::input::{InputState, MultilineInput};
use crate::i18n;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub type EntryId = u64;
const NATIVE_ENTRY_BASE: EntryId = 1_000_000_000;

/// 原生工作区会话中可折叠条目的展示元数据（系统提示、上下文注入、思考、工具调用、代码编辑等）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NativeDiff {
    pub path: String,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NativeEntryMeta {
    ContextInjection {
        label: String,
    },
    SystemPrompt,
    Thinking,
    ToolCall {
        call_id: String,
        name: String,
        arguments: String,
        result: Option<String>,
        is_error: bool,
    },
    CodeEdit {
        call_id: String,
        diffs: Vec<NativeDiff>,
    },
    ToolResult {
        call_id: String,
        name: String,
        is_error: bool,
    },
}
const OLDER_PAGE_MESSAGES: u32 = 80;
pub const EFFORT_OPTIONS: [&str; 5] = ["default", "low", "medium", "high", "xhigh"];

fn default_scroll() -> ScrollState {
    ScrollState {
        follow: true,
        ..ScrollState::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeConnectPhase {
    Connecting { attempt: u32 },
    Connected,
    Failed(UiError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeConnection {
    Connecting { attempt: u32 },
    Connected,
    Failed(UiError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider: String,
    pub provider_name: String,
    pub model: String,
    pub model_name: String,
    pub reasoning_effort: Option<String>,
}

impl ModelChoice {
    pub fn display_name(&self) -> &str {
        if self.model_name.trim().is_empty() {
            &self.model
        } else {
            &self.model_name
        }
    }

    pub fn provider_display(&self) -> &str {
        if self.provider_name.trim().is_empty() {
            &self.provider
        } else {
            &self.provider_name
        }
    }

    pub fn selection_json(&self) -> Value {
        let mut object = serde_json::Map::new();
        object.insert("provider".to_owned(), json!(self.provider));
        object.insert("model".to_owned(), json!(self.model));
        if let Some(effort) = &self.reasoning_effort {
            object.insert("reasoningEffort".to_owned(), json!(effort));
        }
        Value::Object(object)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelGroup {
    pub provider: String,
    pub provider_name: String,
    pub models: Vec<ModelChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelCatalog {
    pub default: Option<ModelChoice>,
    pub groups: Vec<ModelGroup>,
    pub failures: Vec<String>,
}

impl ModelCatalog {
    pub fn from_value(value: &Value) -> Self {
        let default = value
            .get("default")
            .and_then(|default| parse_selection(default, None));
        let mut groups = Vec::new();
        if let Some(items) = value.get("groups").and_then(Value::as_array) {
            for group in items {
                let provider = group
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let provider_name = group
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| provider.clone());
                let mut models = Vec::new();
                if let Some(list) = group.get("models").and_then(Value::as_array) {
                    for model in list {
                        let id = model
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if id.is_empty() {
                            continue;
                        }
                        let name = model
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| id.clone());
                        models.push(ModelChoice {
                            provider: provider.clone(),
                            provider_name: provider_name.clone(),
                            model: id,
                            model_name: name,
                            reasoning_effort: None,
                        });
                    }
                }
                if !models.is_empty() {
                    groups.push(ModelGroup {
                        provider,
                        provider_name,
                        models,
                    });
                }
            }
        }
        let failures = value
            .get("failures")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|failure| {
                        let name = failure
                            .get("name")
                            .and_then(Value::as_str)
                            .or_else(|| failure.get("id").and_then(Value::as_str))?;
                        Some(name.to_owned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut catalog = Self {
            default,
            groups,
            failures,
        };
        if let Some(default) = &catalog.default {
            let resolved = catalog.resolve(default.clone());
            catalog.default = Some(resolved);
        }
        catalog
    }

    pub fn flat(&self) -> Vec<ModelChoice> {
        self.groups
            .iter()
            .flat_map(|group| group.models.iter().cloned())
            .collect()
    }

    pub fn resolve(&self, mut choice: ModelChoice) -> ModelChoice {
        if let Some(group) = self
            .groups
            .iter()
            .find(|group| group.provider == choice.provider)
        {
            choice.provider_name = group.provider_name.clone();
            if let Some(model) = group
                .models
                .iter()
                .find(|model| model.model == choice.model)
            {
                choice.model_name = model.model_name.clone();
            }
        }
        choice
    }

    pub fn find(&self, provider: &str, model: &str) -> Option<ModelChoice> {
        self.groups
            .iter()
            .find(|group| group.provider == provider)?
            .models
            .iter()
            .find(|candidate| candidate.model == model)
            .cloned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub id: String,
    pub path: String,
    pub title: String,
    pub session_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceRegistry {
    pub items: Vec<WorkspaceInfo>,
    pub archived_session_ids: Vec<String>,
    pub pinned_session_ids: Vec<String>,
    pub loaded: bool,
}

impl WorkspaceRegistry {
    pub fn apply(&mut self, frame: &Value) {
        let kind = frame
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "baseline" => {
                let value = frame.get("value").unwrap_or(&Value::Null);
                self.replace(value);
                self.loaded = true;
            }
            "replace" => {
                let value = frame.get("value").unwrap_or(&Value::Null);
                self.replace(value);
            }
            "upsert" => {
                if let Some(workspace) = frame.get("workspace") {
                    if let Some(parsed) = parse_workspace(workspace) {
                        if let Some(existing) = self
                            .items
                            .iter_mut()
                            .find(|candidate| candidate.id == parsed.id)
                        {
                            *existing = parsed;
                        } else {
                            self.items.push(parsed);
                        }
                    }
                }
            }
            "remove" => {
                if let Some(id) = frame.get("workspaceId").and_then(Value::as_str) {
                    self.items.retain(|workspace| workspace.id != id);
                }
            }
            "order" => {
                if let Some(ids) = frame.get("workspaceIds").and_then(Value::as_array) {
                    let order: Vec<String> = ids
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    let mut ordered = Vec::new();
                    for id in &order {
                        if let Some(pos) = self.items.iter().position(|item| &item.id == id) {
                            ordered.push(self.items.remove(pos));
                        }
                    }
                    ordered.append(&mut self.items);
                    self.items = ordered;
                }
            }
            "archived" => {
                self.archived_session_ids = frame
                    .get("archivedSessionIds")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "pinned" => {
                self.pinned_session_ids = frame
                    .get("pinnedSessionIds")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
            }
            _ => {}
        }
    }

    fn replace(&mut self, value: &Value) {
        let items = value
            .get("items")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_workspace).collect())
            .unwrap_or_default();
        let strings = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        self.items = items;
        self.archived_session_ids = strings("archivedSessionIds");
        self.pinned_session_ids = strings("pinnedSessionIds");
    }

    pub fn find_by_path(&self, path: &Path) -> Option<&WorkspaceInfo> {
        self.items
            .iter()
            .find(|workspace| same_directory(Path::new(&workspace.path), path))
    }

    pub fn session_ids(&self) -> HashSet<&str> {
        self.items
            .iter()
            .flat_map(|workspace| workspace.session_ids.iter())
            .map(String::as_str)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    pub title: String,
    pub cwd: Option<String>,
    pub updated_at: u64,
    pub running: bool,
    pub blank: bool,
    pub origin: Option<String>,
    pub model: Option<ModelChoice>,
}

impl SessionInfo {
    pub fn from_value(value: &Value, catalog: Option<&ModelCatalog>) -> Option<Self> {
        let id = value
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned)?;
        let projections = value.get("projections");
        let values = projections.and_then(|projections| projections.get("values"));
        let title = values
            .and_then(|values| values.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| i18n::t("tui.native.untitled_session"));
        let model = values.and_then(|values| parse_model_projection(values, catalog));
        Some(Self {
            id,
            title,
            cwd: value
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|cwd| !cwd.is_empty())
                .map(str::to_owned),
            updated_at: value
                .get("updatedAt")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
            running: value
                .get("running")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            blank: value.get("blank").and_then(Value::as_bool).unwrap_or(false),
            origin: value
                .get("origin")
                .and_then(Value::as_str)
                .map(str::to_owned),
            model,
        })
    }
}

/// DSH `commands/list` 返回的用户命令描述符。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCommandInfo {
    pub name: String,
    pub description: String,
    pub input_hint: Option<String>,
}

impl NativeCommandInfo {
    pub fn parse_list(value: &Value) -> Vec<Self> {
        value
            .as_array()
            .map(|items| items.iter().filter_map(Self::from_value).collect())
            .unwrap_or_default()
    }

    fn from_value(value: &Value) -> Option<Self> {
        let name = value.get("name").and_then(Value::as_str)?.trim().to_owned();
        if name.is_empty() {
            return None;
        }
        Some(Self {
            name,
            description: value
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            input_hint: value
                .pointer("/input/hint")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .filter(|hint| !hint.is_empty()),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionItem {
    pub id: String,
    pub header: Option<String>,
    pub question: String,
    pub detail: Option<String>,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeApprovalChoice {
    AllowOnce,
    AllowAlways,
    Reject,
}

impl NativeApprovalChoice {
    pub fn next(self, step: isize) -> Self {
        match (self, step.signum()) {
            (Self::AllowOnce, -1) | (Self::AllowOnce, 0) => Self::AllowOnce,
            (Self::AllowOnce, _) => Self::AllowAlways,
            (Self::AllowAlways, -1) => Self::AllowOnce,
            (Self::AllowAlways, 0) => Self::AllowAlways,
            (Self::AllowAlways, _) => Self::Reject,
            (Self::Reject, -1) => Self::AllowAlways,
            (Self::Reject, 0) => Self::Reject,
            (Self::Reject, _) => Self::AllowOnce,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub session_id: String,
    pub session_title: String,
    pub snippet: String,
}

#[derive(Clone, Debug)]
pub enum NativeModal {
    ModelPicker {
        selected: usize,
        query: InputState,
    },
    SessionPicker {
        selected: usize,
        query: InputState,
    },
    GlobalSearch {
        query: InputState,
        selected: usize,
        results: Vec<SearchHit>,
        loading: bool,
        request_id: Option<u64>,
    },
    EffortPicker {
        selected: usize,
        query: InputState,
    },
    RenameSession {
        session_id: String,
        input: InputState,
    },
    OpenDirectory {
        input: InputState,
        error: Option<String>,
    },
    WorkspaceConfirm {
        path: PathBuf,
        selected_add: bool,
    },
    Approval {
        client_id: String,
        event_id: String,
        session_id: String,
        tool_name: String,
        reason: Option<String>,
        selected: NativeApprovalChoice,
    },
    Question {
        client_id: String,
        event_id: String,
        questions: Vec<QuestionItem>,
        index: usize,
        selected: usize,
        custom: Option<InputState>,
        answers: Vec<Value>,
        checked: Vec<String>,
    },
}

#[derive(Clone, Debug)]
pub enum NativeCommand {
    Retry,
    RefreshCatalog,
    RefreshSessions,
    WorkspaceCreate {
        request_id: u64,
        path: String,
    },
    OpenFollow {
        session_id: String,
    },
    CloseFollow,
    CreateAndPrompt {
        request_id: u64,
        workspace_id: Option<String>,
        cwd: String,
        model: Option<ModelChoice>,
        text: String,
    },
    Prompt {
        request_id: u64,
        session_id: String,
        text: String,
    },
    SelectModel {
        request_id: u64,
        session_id: String,
        choice: ModelChoice,
    },
    RenameSession {
        request_id: u64,
        session_id: String,
        title: String,
    },
    ForkSession {
        request_id: u64,
        session_id: String,
    },
    ArchiveSession {
        request_id: u64,
        session_id: String,
    },
    PinSession {
        request_id: u64,
        session_id: String,
        pinned: bool,
    },
    SearchSessions {
        request_id: u64,
        query: String,
    },
    CancelSession {
        request_id: u64,
        session_id: String,
    },
    LoadPage {
        session_id: String,
        before_seq: u64,
        max_messages: u32,
    },
    ListCommands {
        request_id: u64,
        session_id: String,
    },
    ExecuteCommand {
        request_id: u64,
        session_id: String,
        line: String,
    },
    AnswerEvents {
        request_id: u64,
        client_id: String,
        event_id: String,
        outcome: Value,
    },
    AnswerQuestionRpc {
        request_id: u64,
        agent_id: String,
        call_id: String,
        answer: Value,
    },
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum NativeEvent {
    Connection {
        phase: NativeConnectPhase,
        base_url: Option<String>,
    },
    Catalog {
        result: Result<Value, UiError>,
    },
    Sessions {
        result: Result<Value, UiError>,
    },
    WorkspaceFrame {
        frame: Value,
    },
    EventsFrame {
        frame: Value,
    },
    FollowFrame {
        session_id: String,
        frame: Value,
    },
    FollowEnded {
        session_id: String,
        error: Option<UiError>,
    },
    WorkspaceCreated {
        request_id: u64,
        result: Result<Value, UiError>,
    },
    PromptStarted {
        request_id: u64,
        session_id: String,
    },
    PromptFailed {
        request_id: u64,
        error: UiError,
    },
    ModelSelected {
        request_id: u64,
        result: Result<Value, UiError>,
    },
    PageLoaded {
        session_id: String,
        result: Result<Value, UiError>,
    },
    CommandsLoaded {
        request_id: u64,
        session_id: String,
        result: Result<Value, UiError>,
    },
    CommandFinished {
        request_id: u64,
        session_id: String,
        result: Result<Value, UiError>,
    },
    SessionRenamed {
        request_id: u64,
        session_id: String,
        title: String,
        result: Result<Value, UiError>,
    },
    SessionForked {
        request_id: u64,
        source_id: String,
        result: Result<Value, UiError>,
    },
    SessionArchived {
        request_id: u64,
        session_id: String,
        result: Result<Value, UiError>,
    },
    SessionPinned {
        request_id: u64,
        session_id: String,
        pinned: bool,
        result: Result<Value, UiError>,
    },
    SessionsSearched {
        request_id: u64,
        query: String,
        result: Result<Value, UiError>,
    },
    OperationSettled {
        request_id: u64,
        result: Result<Value, UiError>,
    },
}

struct PendingPrompt {
    request_id: u64,
    user_entry_id: EntryId,
}

pub struct NativeState {
    pub connection: NativeConnection,
    pub base_url: String,
    pub active_dir: PathBuf,
    pub active_workspace_id: Option<String>,
    pub workspaces: WorkspaceRegistry,
    pub sessions: Vec<SessionInfo>,
    pub catalog: Option<ModelCatalog>,
    pub selected_model: Option<ModelChoice>,
    pub current_session: Option<String>,
    pub session_title: String,
    pub timeline: Vec<ChatEntry>,
    pub entry_meta: HashMap<EntryId, NativeEntryMeta>,
    pub meta_revisions: HashMap<EntryId, u64>,
    pub expanded_entries: HashSet<EntryId>,
    pub timeline_loading: bool,
    pub has_older: bool,
    pub oldest_seq: Option<u64>,
    pub running: bool,
    pub input: MultilineInput,
    pub commands: Vec<NativeCommandInfo>,
    pub commands_session: Option<String>,
    pub commands_loading: bool,
    commands_request_id: Option<u64>,
    pending_command: Option<u64>,
    pub scroll: ScrollState,
    pub modal: Option<NativeModal>,
    pub queued_modals: Vec<NativeModal>,
    pub notice: Option<String>,
    pub error: Option<UiError>,
    pub sidebar_scroll: usize,
    pub events_client_id: Option<String>,
    pub pending_commands: Vec<NativeCommand>,
    pending_prompts: Vec<PendingPrompt>,
    pending_cancel_request: Option<u64>,
    pub reasoning_effort: Option<String>,
    pub receipt: Option<String>,
    pub run_started_at: Option<Instant>,
    always_allowed_tools: HashSet<(String, String)>,
    redactor: SecretRedactor,
    pending_open_session: Option<String>,
    pending_workspace_create: Option<(u64, PathBuf)>,
    pending_model_request: Option<(u64, ModelChoice)>,
    next_entry_id: EntryId,
    next_request_id: u64,
    seen_seqs: HashSet<u64>,
    streaming_attempts: HashMap<String, EntryId>,
    streaming_thinking: HashMap<String, EntryId>,
    tool_calls: HashMap<String, EntryId>,
    ask_workspace_on_load: bool,
    pub show_home: bool,
}

impl NativeState {
    pub fn new(active_dir: PathBuf, ask_workspace_on_load: bool, redactor: SecretRedactor) -> Self {
        let active_dir = normalize_directory(&active_dir);
        Self {
            connection: NativeConnection::Connecting { attempt: 0 },
            base_url: String::new(),
            active_dir,
            active_workspace_id: None,
            workspaces: WorkspaceRegistry::default(),
            sessions: Vec::new(),
            catalog: None,
            selected_model: None,
            current_session: None,
            session_title: String::new(),
            timeline: Vec::new(),
            entry_meta: HashMap::new(),
            meta_revisions: HashMap::new(),
            expanded_entries: HashSet::new(),
            timeline_loading: false,
            has_older: false,
            oldest_seq: None,
            running: false,
            input: MultilineInput::new(),
            commands: Vec::new(),
            commands_session: None,
            commands_loading: false,
            commands_request_id: None,
            pending_command: None,
            scroll: default_scroll(),
            modal: None,
            queued_modals: Vec::new(),
            notice: None,
            error: None,
            sidebar_scroll: 0,
            events_client_id: None,
            pending_commands: Vec::new(),
            pending_prompts: Vec::new(),
            pending_cancel_request: None,
            reasoning_effort: None,
            receipt: None,
            run_started_at: None,
            always_allowed_tools: HashSet::new(),
            redactor,
            pending_open_session: None,
            pending_workspace_create: None,
            pending_model_request: None,
            next_entry_id: NATIVE_ENTRY_BASE,
            next_request_id: 1,
            seen_seqs: HashSet::new(),
            streaming_attempts: HashMap::new(),
            streaming_thinking: HashMap::new(),
            tool_calls: HashMap::new(),
            ask_workspace_on_load,
            show_home: true,
        }
    }

    pub fn drain_commands(&mut self) -> Vec<NativeCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    /// 输入以 `/` 开头时按需向 DSH 拉取当前会话的命令描述符。
    pub fn maybe_prepare_commands(&mut self) {
        if self.input.value().trim_start().starts_with('/') {
            self.ensure_commands_loaded();
        }
    }

    pub fn commands_loaded_for_current(&self) -> bool {
        self.current_session.is_some() && self.commands_session == self.current_session
    }

    pub fn ensure_commands_loaded(&mut self) {
        let Some(session_id) = self.current_session.clone() else {
            return;
        };
        if self.commands_loaded_for_current() || self.commands_loading {
            return;
        }
        let request_id = self.alloc_request_id();
        self.commands_loading = true;
        self.commands_request_id = Some(request_id);
        self.pending_commands.push(NativeCommand::ListCommands {
            request_id,
            session_id,
        });
    }

    pub fn invalidate_commands(&mut self) {
        self.commands.clear();
        self.commands_session = None;
        self.commands_loading = false;
        self.commands_request_id = None;
    }

    pub fn has_command(&self, name: &str) -> bool {
        self.commands.iter().any(|command| command.name == name)
    }

    pub fn execute_command(&mut self, line: String) {
        let Some(session_id) = self.current_session.clone() else {
            self.notice = Some(i18n::t("tui.native.not_connected"));
            return;
        };
        let request_id = self.alloc_request_id();
        self.pending_command = Some(request_id);
        self.notice = None;
        self.pending_commands.push(NativeCommand::ExecuteCommand {
            request_id,
            session_id,
            line,
        });
    }

    fn reset_commands(&mut self) {
        self.invalidate_commands();
        self.pending_command = None;
    }

    fn apply_command_result(
        &mut self,
        request_id: u64,
        session_id: &str,
        result: Result<Value, UiError>,
    ) {
        if self.pending_command != Some(request_id)
            || self.current_session.as_deref() != Some(session_id)
        {
            return;
        }
        self.pending_command = None;
        match result {
            Ok(Value::Null) => self.notice = Some(i18n::t("tui.command.unknown")),
            Ok(value) => {
                let outcome = value.get("result");
                let kind = outcome
                    .and_then(|outcome| outcome.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let text = super::app::sanitize_single_line(
                    &self.redactor.redact(
                        outcome
                            .and_then(|outcome| outcome.get("text"))
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    ),
                );
                if !text.is_empty() {
                    self.notice = Some(text);
                } else if kind == "error" {
                    self.notice = Some(i18n::t("tui.command.failed"));
                }
            }
            Err(error) => self.notice = Some(error.render_title(i18n::active())),
        }
    }

    fn alloc_entry_id(&mut self) -> EntryId {
        self.next_entry_id = self.next_entry_id.wrapping_add(1);
        self.next_entry_id
    }

    fn alloc_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        id
    }

    fn clear_entry_state(&mut self) {
        self.entry_meta.clear();
        self.meta_revisions.clear();
        self.expanded_entries.clear();
        self.tool_calls.clear();
    }

    pub(crate) fn set_entry_meta(&mut self, id: EntryId, meta: NativeEntryMeta) {
        self.entry_meta.insert(id, meta);
        let next = self
            .meta_revisions
            .get(&id)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        self.meta_revisions.insert(id, next);
    }

    pub(crate) fn meta_revision(&self, id: EntryId) -> u64 {
        self.meta_revisions.get(&id).copied().unwrap_or(0)
    }

    fn clear_streaming_state(&mut self) {
        self.streaming_attempts.clear();
        self.streaming_thinking.clear();
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "native entry constructor mirrors ChatEntry fields plus optional metadata"
    )]
    fn push_native_entry(
        &mut self,
        role: ChatRole,
        text: String,
        source: EntrySource,
        streaming: bool,
        time: Option<Value>,
        seq: Option<u64>,
        meta: Option<NativeEntryMeta>,
    ) -> EntryId {
        let id = self.alloc_entry_id();
        self.timeline.push(ChatEntry {
            id,
            role,
            text,
            source,
            streaming,
            time,
            seq,
            history_key: None,
            revision: 1,
        });
        if let Some(meta) = meta {
            self.set_entry_meta(id, meta);
        }
        id
    }

    /// 鼠标点击折叠/展开工作区时间线中的原生条目；未知条目忽略。
    pub fn toggle_entry_expanded(&mut self, id: EntryId) {
        if !self.entry_meta.contains_key(&id) {
            return;
        }
        if !self.expanded_entries.remove(&id) {
            self.expanded_entries.insert(id);
        }
    }

    pub fn current_model_label(&self) -> String {
        self.selected_model
            .as_ref()
            .map(|choice| choice.display_name().to_owned())
            .unwrap_or_else(|| i18n::t("tui.native.no_model"))
    }

    pub fn active_dir_display(&self) -> String {
        self.active_dir.display().to_string()
    }

    pub fn in_home(&self) -> bool {
        self.show_home
            && self.current_session.is_none()
            && self.timeline.is_empty()
            && self.pending_prompts.is_empty()
    }

    pub fn active_workspace(&self) -> Option<&WorkspaceInfo> {
        self.workspaces
            .items
            .iter()
            .find(|workspace| same_directory(Path::new(&workspace.path), &self.active_dir))
    }

    pub fn session_by_id(&self, id: &str) -> Option<&SessionInfo> {
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn is_unclassified(&self, session: &SessionInfo) -> bool {
        if self.workspaces.session_ids().contains(session.id.as_str()) {
            return false;
        }
        match &session.cwd {
            Some(cwd) => self.workspaces.find_by_path(Path::new(cwd)).is_none(),
            None => true,
        }
    }

    fn sync_workspace_binding(&mut self) {
        let matched = self
            .workspaces
            .find_by_path(&self.active_dir)
            .map(|workspace| workspace.id.clone());
        if let Some(id) = matched {
            self.active_workspace_id = Some(id);
        } else if self.active_workspace_id.as_ref().is_some_and(|id| {
            !self
                .workspaces
                .items
                .iter()
                .any(|workspace| &workspace.id == id)
        }) {
            self.active_workspace_id = None;
        }
        if self.ask_workspace_on_load && self.workspaces.loaded {
            self.ask_workspace_on_load = false;
            if self.active_workspace_id.is_none() && self.modal.is_none() {
                self.modal = Some(NativeModal::WorkspaceConfirm {
                    path: self.active_dir.clone(),
                    selected_add: true,
                });
            }
        }
    }

    pub fn open_modal(&mut self, modal: NativeModal) {
        if self.modal.is_none() {
            self.modal = Some(modal);
        } else {
            self.queued_modals.push(modal);
        }
    }

    pub fn close_modal(&mut self) {
        self.modal = if self.queued_modals.is_empty() {
            None
        } else {
            Some(self.queued_modals.remove(0))
        };
    }

    pub fn start_new_session(&mut self) {
        self.current_session = None;
        self.session_title.clear();
        self.timeline.clear();
        self.clear_entry_state();
        self.timeline_loading = false;
        self.has_older = false;
        self.oldest_seq = None;
        self.running = false;
        self.run_started_at = None;
        self.pending_prompts.clear();
        self.pending_cancel_request = None;
        self.always_allowed_tools.clear();
        self.seen_seqs.clear();
        self.streaming_attempts.clear();
        self.streaming_thinking.clear();
        self.input.clear();
        self.reset_commands();
        self.scroll = default_scroll();
        self.error = None;
        self.notice = None;
        self.modal = None;
        self.queued_modals.clear();
        self.pending_commands.push(NativeCommand::CloseFollow);
        self.show_home = true;
    }

    pub fn open_session(&mut self, session_id: &str) {
        if self.current_session.as_deref() == Some(session_id) && !self.timeline_loading {
            self.close_active_modal();
            return;
        }
        let Some(session) = self.session_by_id(session_id).cloned() else {
            return;
        };
        self.current_session = Some(session.id.clone());
        self.session_title = session.title.clone();
        self.timeline.clear();
        self.clear_entry_state();
        self.timeline_loading = true;
        self.has_older = false;
        self.oldest_seq = None;
        self.running = session.running;
        self.run_started_at = session.running.then(Instant::now);
        self.pending_prompts.clear();
        self.pending_cancel_request = None;
        self.always_allowed_tools.clear();
        self.pending_open_session = None;
        self.seen_seqs.clear();
        self.streaming_attempts.clear();
        self.streaming_thinking.clear();
        self.input.clear();
        self.reset_commands();
        self.scroll = default_scroll();
        self.error = None;
        self.notice = None;
        self.modal = None;
        self.queued_modals.clear();
        self.show_home = false;
        if let Some(cwd) = &session.cwd {
            self.active_dir = normalize_directory(Path::new(cwd));
            self.active_workspace_id = self
                .workspaces
                .find_by_path(&self.active_dir)
                .map(|workspace| workspace.id.clone());
        }
        if let Some(model) = &session.model {
            self.reasoning_effort = model.reasoning_effort.clone();
            let mut resolved = match &self.catalog {
                Some(catalog) => catalog.resolve(model.clone()),
                None => model.clone(),
            };
            resolved.reasoning_effort = self.reasoning_effort.clone();
            self.selected_model = Some(resolved);
        }
        self.pending_commands.push(NativeCommand::OpenFollow {
            session_id: session.id,
        });
        self.pending_commands.push(NativeCommand::RefreshSessions);
    }

    pub fn request_open_directory(&mut self, path: PathBuf) {
        let path = normalize_directory(&path);
        if self.workspaces.loaded {
            if let Some(workspace) = self.workspaces.find_by_path(&path).cloned() {
                self.activate_directory(path, Some(workspace.id));
                return;
            }
        }
        self.modal = Some(NativeModal::WorkspaceConfirm {
            path,
            selected_add: true,
        });
    }

    fn activate_directory(&mut self, path: PathBuf, workspace_id: Option<String>) {
        self.active_dir = normalize_directory(&path);
        self.active_workspace_id = workspace_id;
        self.start_new_session();
        self.modal = None;
        self.pending_commands.push(NativeCommand::RefreshSessions);
    }

    pub fn confirm_workspace(&mut self, add: bool) {
        let Some(NativeModal::WorkspaceConfirm { path, .. }) = self.modal.take() else {
            return;
        };
        if add {
            let request_id = self.alloc_request_id();
            self.pending_workspace_create = Some((request_id, path.clone()));
            self.pending_commands.push(NativeCommand::WorkspaceCreate {
                request_id,
                path: path.to_string_lossy().into_owned(),
            });
        } else {
            self.activate_directory(path, None);
            self.close_modal();
        }
    }

    pub fn submit_open_directory(&mut self) {
        let Some(NativeModal::OpenDirectory { input, error }) = self.modal.take() else {
            return;
        };
        let raw = input.value().trim();
        if raw.is_empty() {
            self.modal = Some(NativeModal::OpenDirectory {
                input,
                error: Some(i18n::t("tui.native.directory.empty")),
            });
            return;
        }
        let path = expand_home(raw);
        let resolved = if path.is_absolute() {
            path
        } else {
            self.active_dir.join(path)
        };
        let resolved = normalize_directory(&resolved);
        if !resolved.is_dir() {
            self.modal = Some(NativeModal::OpenDirectory {
                input,
                error: Some(i18n::t_args(
                    "tui.native.directory.invalid",
                    &[("path", resolved.to_string_lossy().as_ref())],
                )),
            });
            return;
        }
        let _ = error;
        self.request_open_directory(resolved);
    }

    pub fn select_model_index(&mut self, flat_index: usize) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        let Some(choice) = catalog.flat().get(flat_index).cloned() else {
            return;
        };
        let mut resolved = catalog.resolve(choice);
        resolved.reasoning_effort = self.reasoning_effort.clone();
        if let Some(session_id) = self.current_session.clone() {
            let request_id = self.alloc_request_id();
            self.selected_model = Some(resolved.clone());
            self.pending_model_request = Some((request_id, resolved.clone()));
            self.pending_commands.push(NativeCommand::SelectModel {
                request_id,
                session_id,
                choice: resolved,
            });
        } else {
            self.selected_model = Some(resolved);
        }
        self.close_modal();
    }

    pub fn take_receipt(&mut self) -> Option<String> {
        self.receipt.take()
    }

    pub fn reasoning_effort_label(&self) -> String {
        self.reasoning_effort
            .clone()
            .unwrap_or_else(|| "default".to_owned())
    }

    /// 更新思考强度并随 `session/selectModel` 下发；`None` 代表服务端默认。
    pub fn set_reasoning_effort(&mut self, effort: Option<&str>) {
        let normalized = effort
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("default"))
            .map(str::to_ascii_lowercase);
        if let Some(value) = &normalized {
            if !matches!(value.as_str(), "low" | "medium" | "high" | "xhigh") {
                return;
            }
        }
        self.reasoning_effort = normalized.clone();
        if let Some(model) = self.selected_model.as_mut() {
            model.reasoning_effort = normalized.clone();
        }
        if let (Some(session_id), Some(mut choice)) =
            (self.current_session.clone(), self.selected_model.clone())
        {
            choice.reasoning_effort = normalized;
            let request_id = self.alloc_request_id();
            self.pending_model_request = Some((request_id, choice.clone()));
            self.pending_commands.push(NativeCommand::SelectModel {
                request_id,
                session_id,
                choice,
            });
        }
        self.receipt = Some(i18n::t_args(
            "tui.toast.effort_set",
            &[("effort", self.reasoning_effort_label().as_str())],
        ));
    }

    pub fn rename_session(&mut self, session_id: &str, title: &str) {
        let title = title.trim();
        if title.is_empty() {
            self.notice = Some(i18n::t("tui.native.rename.empty"));
            return;
        }
        let request_id = self.alloc_request_id();
        self.pending_commands.push(NativeCommand::RenameSession {
            request_id,
            session_id: session_id.to_owned(),
            title: title.to_owned(),
        });
    }

    pub fn rename_current(&mut self, title: &str) {
        if let Some(session_id) = self.current_session.clone() {
            self.rename_session(&session_id, title);
        } else {
            self.notice = Some(i18n::t("tui.native.no_session"));
        }
    }

    pub fn fork_session(&mut self, session_id: &str) {
        let request_id = self.alloc_request_id();
        self.pending_commands.push(NativeCommand::ForkSession {
            request_id,
            session_id: session_id.to_owned(),
        });
    }

    pub fn fork_current(&mut self) {
        if let Some(session_id) = self.current_session.clone() {
            self.fork_session(&session_id);
        } else {
            self.notice = Some(i18n::t("tui.native.no_session"));
        }
    }

    pub fn archive_session(&mut self, session_id: &str) {
        let request_id = self.alloc_request_id();
        self.pending_commands.push(NativeCommand::ArchiveSession {
            request_id,
            session_id: session_id.to_owned(),
        });
    }

    pub fn archive_current(&mut self) {
        if let Some(session_id) = self.current_session.clone() {
            self.archive_session(&session_id);
        } else {
            self.notice = Some(i18n::t("tui.native.no_session"));
        }
    }

    pub fn is_pinned(&self, session_id: &str) -> bool {
        self.workspaces
            .pinned_session_ids
            .iter()
            .any(|id| id == session_id)
    }

    pub fn pin_session(&mut self, session_id: &str, pinned: bool) {
        let request_id = self.alloc_request_id();
        self.pending_commands.push(NativeCommand::PinSession {
            request_id,
            session_id: session_id.to_owned(),
            pinned,
        });
    }

    pub fn toggle_pin_session(&mut self, session_id: &str) {
        let pinned = !self.is_pinned(session_id);
        self.pin_session(session_id, pinned);
    }

    pub fn toggle_pin_current(&mut self) {
        if let Some(session_id) = self.current_session.clone() {
            self.toggle_pin_session(&session_id);
        } else {
            self.notice = Some(i18n::t("tui.native.no_session"));
        }
    }

    /// 发起全局内容搜索；响应通过当前 `GlobalSearch` 弹层的 requestId 匹配。
    pub fn run_search(&mut self, query: String) {
        let query = query.trim().to_owned();
        let request_id = self.alloc_request_id();
        if let Some(NativeModal::GlobalSearch {
            loading,
            request_id: slot,
            results,
            selected,
            ..
        }) = self.modal.as_mut()
        {
            results.clear();
            *selected = 0;
            *slot = Some(request_id);
            *loading = !query.is_empty();
            if query.is_empty() {
                return;
            }
        }
        if !query.is_empty() {
            self.pending_commands
                .push(NativeCommand::SearchSessions { request_id, query });
        }
    }

    /// 一键展开/收起全部思考与工具调用折叠条目，返回切换后的展开状态。
    pub fn toggle_all_details(&mut self) -> bool {
        let ids: Vec<EntryId> = self
            .entry_meta
            .iter()
            .filter(|(_, meta)| {
                matches!(
                    meta,
                    NativeEntryMeta::Thinking
                        | NativeEntryMeta::ToolCall { .. }
                        | NativeEntryMeta::ToolResult { .. }
                        | NativeEntryMeta::CodeEdit { .. }
                )
            })
            .map(|(id, _)| *id)
            .collect();
        if ids.is_empty() {
            return false;
        }
        let all_expanded = ids.iter().all(|id| self.expanded_entries.contains(id));
        if all_expanded {
            for id in ids {
                self.expanded_entries.remove(&id);
            }
            false
        } else {
            self.expanded_entries.extend(ids);
            true
        }
    }

    pub fn submit_prompt(&mut self) {
        let creating = self.current_session.is_none() && !self.pending_prompts.is_empty();
        if self.input.is_blank() || self.timeline_loading || creating {
            return;
        }
        if !matches!(self.connection, NativeConnection::Connected) {
            self.notice = Some(i18n::t("tui.native.not_connected"));
            return;
        }
        if self.modal.is_some() {
            return;
        }
        let text = self.input.value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let display_text = super::app::sanitize_display_text(&text);
        self.input.push_history(&text);
        self.input.clear();
        let user_entry_id = self.alloc_entry_id();
        self.timeline.push(ChatEntry {
            id: user_entry_id,
            role: ChatRole::User,
            text: display_text,
            source: EntrySource::LiveUser,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        self.show_home = false;
        if !self.running {
            self.run_started_at = Some(Instant::now());
        }
        self.running = true;
        self.notice = None;
        let request_id = self.alloc_request_id();
        self.pending_prompts.push(PendingPrompt {
            request_id,
            user_entry_id,
        });
        if let Some(session_id) = self.current_session.clone() {
            self.pending_commands.push(NativeCommand::Prompt {
                request_id,
                session_id,
                text,
            });
        } else {
            let workspace_id = self.active_workspace_id.clone();
            let cwd = self.active_dir.to_string_lossy().into_owned();
            let model = self.selected_model.clone();
            self.pending_commands.push(NativeCommand::CreateAndPrompt {
                request_id,
                workspace_id,
                cwd,
                model,
                text,
            });
        }
        self.scroll.follow = true;
        self.scroll.scroll_back = 0;
        self.scroll.new_content = false;
    }

    pub fn reload_current_session(&mut self) {
        if let Some(session_id) = self.current_session.clone() {
            self.timeline_loading = true;
            self.timeline.clear();
            self.clear_entry_state();
            self.seen_seqs.clear();
            self.streaming_attempts.clear();
            self.streaming_thinking.clear();
            self.has_older = false;
            self.oldest_seq = None;
            self.pending_commands
                .push(NativeCommand::OpenFollow { session_id });
        }
    }

    pub fn request_cancel(&mut self) {
        let Some(session_id) = self.current_session.clone() else {
            return;
        };
        if !self.running {
            return;
        }
        let request_id = self.alloc_request_id();
        self.pending_cancel_request = Some(request_id);
        self.pending_commands.push(NativeCommand::CancelSession {
            request_id,
            session_id,
        });
    }

    fn clear_stale_cancel_notice(&mut self) {
        if let Some(notice) = &self.notice {
            if notice == &i18n::t("tui.notice.ctrl_c_stop") {
                self.notice = None;
            }
        }
    }

    pub fn request_older_page(&mut self) {
        let Some(session_id) = self.current_session.clone() else {
            return;
        };
        let Some(before_seq) = self.oldest_seq else {
            return;
        };
        if !self.has_older || self.timeline_loading {
            return;
        }
        self.timeline_loading = true;
        self.pending_commands.push(NativeCommand::LoadPage {
            session_id,
            before_seq,
            max_messages: OLDER_PAGE_MESSAGES,
        });
    }

    pub fn on_event(&mut self, event: NativeEvent) {
        match event {
            NativeEvent::Connection { phase, base_url } => {
                self.connection = match phase {
                    NativeConnectPhase::Connecting { attempt } => {
                        NativeConnection::Connecting { attempt }
                    }
                    NativeConnectPhase::Connected => NativeConnection::Connected,
                    NativeConnectPhase::Failed(error) => NativeConnection::Failed(error),
                };
                if let Some(base_url) = base_url {
                    self.base_url = base_url;
                }
            }
            NativeEvent::Catalog { result } => match result {
                Ok(value) => {
                    let catalog = ModelCatalog::from_value(&value);
                    if let Some(selected) = &self.selected_model {
                        if let Some(resolved) = catalog.find(&selected.provider, &selected.model) {
                            self.selected_model = Some(ModelChoice {
                                reasoning_effort: resolved.reasoning_effort.clone(),
                                ..resolved
                            });
                        } else {
                            self.selected_model = catalog.default.clone();
                        }
                    } else {
                        self.selected_model = catalog.default.clone();
                    }
                    if let Some(model) = self.selected_model.as_mut() {
                        *model = catalog.resolve(model.clone());
                        if let Some(effort) = &self.reasoning_effort {
                            model.reasoning_effort = Some(effort.clone());
                        } else {
                            self.reasoning_effort = model.reasoning_effort.clone();
                        }
                    }
                    self.catalog = Some(catalog);
                }
                Err(error) => self.error = Some(error),
            },
            NativeEvent::Sessions { result } => match result {
                Ok(value) => {
                    let mut sessions: Vec<SessionInfo> = value
                        .get("items")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| {
                                    SessionInfo::from_value(item, self.catalog.as_ref())
                                })
                                .filter(|session| session.origin.as_deref() != Some("subagent"))
                                .collect()
                        })
                        .unwrap_or_default();
                    sessions.sort_by(|left, right| {
                        right
                            .updated_at
                            .cmp(&left.updated_at)
                            .then_with(|| right.id.cmp(&left.id))
                    });
                    self.sessions = sessions;
                    if let Some(current) = self.current_session.as_deref() {
                        if let Some(session) =
                            self.sessions.iter().find(|session| session.id == current)
                        {
                            self.session_title = session.title.clone();
                            self.running = session.running || !self.streaming_attempts.is_empty();
                        }
                    }
                    if let Some(pending) = self.pending_open_session.clone() {
                        if self.sessions.iter().any(|session| session.id == pending) {
                            self.open_session(&pending);
                        }
                    }
                    self.sync_workspace_binding();
                }
                Err(error) => self.error = Some(error),
            },
            NativeEvent::WorkspaceFrame { frame } => {
                self.workspaces.apply(&frame);
                self.sync_workspace_binding();
            }
            NativeEvent::EventsFrame { frame } => self.on_events_frame(&frame),
            NativeEvent::FollowFrame { session_id, frame } => {
                if self.current_session.as_deref() == Some(session_id.as_str()) {
                    self.on_follow_frame(&session_id, &frame);
                }
            }
            NativeEvent::FollowEnded { session_id, error } => {
                if self.current_session.as_deref() == Some(session_id.as_str()) {
                    self.timeline_loading = false;
                    if let Some(error) = error {
                        self.notice = Some(error.render_title(i18n::active()));
                    }
                }
            }
            NativeEvent::WorkspaceCreated { request_id, result } => {
                let pending_path = self
                    .pending_workspace_create
                    .as_ref()
                    .filter(|(pending, _)| *pending == request_id)
                    .map(|(_, path)| path.clone());
                if let Some(pending_path) = pending_path {
                    self.pending_workspace_create = None;
                    match result {
                        Ok(value) => {
                            let path = pending_path;
                            let workspace_id = value
                                .pointer("/workspace/workspaceId")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            let workspace_path = value
                                .pointer("/workspace/path")
                                .and_then(Value::as_str)
                                .map(PathBuf::from)
                                .unwrap_or(path);
                            if let Some(workspace_id) = workspace_id {
                                self.workspaces.items.push(WorkspaceInfo {
                                    id: workspace_id.clone(),
                                    path: workspace_path.to_string_lossy().into_owned(),
                                    title: value
                                        .pointer("/workspace/title")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_owned(),
                                    session_ids: Vec::new(),
                                });
                                self.activate_directory(workspace_path, Some(workspace_id));
                            }
                        }
                        Err(error) => {
                            self.notice = Some(error.render_title(i18n::active()));
                            self.modal = Some(NativeModal::WorkspaceConfirm {
                                path: pending_path,
                                selected_add: true,
                            });
                        }
                    }
                }
            }
            NativeEvent::PromptStarted {
                request_id,
                session_id,
            } => {
                if let Some(index) = self
                    .pending_prompts
                    .iter()
                    .position(|pending| pending.request_id == request_id)
                {
                    self.pending_prompts.remove(index);
                    let first = self.current_session.is_none();
                    self.current_session = Some(session_id.clone());
                    if self.session_title.is_empty() {
                        self.session_title = self
                            .session_by_id(&session_id)
                            .map(|session| session.title.clone())
                            .unwrap_or_else(|| i18n::t("tui.native.untitled_session"));
                    }
                    self.timeline_loading = false;
                    self.show_home = false;
                    if first {
                        self.reset_commands();
                        self.pending_commands
                            .push(NativeCommand::OpenFollow { session_id });
                    }
                    self.pending_commands.push(NativeCommand::RefreshSessions);
                }
            }
            NativeEvent::PromptFailed { request_id, error } => {
                if let Some(index) = self
                    .pending_prompts
                    .iter()
                    .position(|pending| pending.request_id == request_id)
                {
                    let pending = self.pending_prompts.remove(index);
                    self.timeline
                        .retain(|entry| entry.id != pending.user_entry_id);
                    if self.current_session.is_none() && self.timeline.is_empty() {
                        self.show_home = true;
                    }
                    if self.pending_prompts.is_empty() && self.streaming_attempts.is_empty() {
                        self.running = false;
                        self.run_started_at = None;
                        self.timeline_loading = false;
                        self.clear_stale_cancel_notice();
                    }
                    self.append_error_entry(&error);
                }
            }
            NativeEvent::ModelSelected { request_id, result } => {
                if self
                    .pending_model_request
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == request_id)
                {
                    let fallback = self.pending_model_request.take().map(|(_, choice)| choice);
                    match result {
                        Ok(value) => {
                            if let Some(selected) = value
                                .get("selected")
                                .and_then(|value| parse_selection(value, self.catalog.as_ref()))
                            {
                                self.selected_model = Some(selected);
                            } else if let Some(choice) = fallback {
                                self.selected_model = Some(choice);
                            }
                        }
                        Err(error) => {
                            self.append_error_entry(&error);
                        }
                    }
                }
            }
            NativeEvent::PageLoaded { session_id, result } => {
                if self.current_session.as_deref() == Some(session_id.as_str()) {
                    self.timeline_loading = false;
                    match result {
                        Ok(page) => self.prepend_page(&page),
                        Err(error) => self.append_error_entry(&error),
                    }
                }
            }
            NativeEvent::CommandsLoaded {
                request_id,
                session_id,
                result,
            } => {
                if self.commands_request_id != Some(request_id)
                    || self.current_session.as_deref() != Some(session_id.as_str())
                {
                    return;
                }
                self.commands_loading = false;
                self.commands_request_id = None;
                self.commands_session = Some(session_id);
                match result {
                    Ok(value) => self.commands = NativeCommandInfo::parse_list(&value),
                    Err(error) => {
                        self.commands.clear();
                        self.notice = Some(error.render_title(i18n::active()));
                    }
                }
            }
            NativeEvent::CommandFinished {
                request_id,
                session_id,
                result,
            } => self.apply_command_result(request_id, &session_id, result),
            NativeEvent::SessionRenamed {
                request_id,
                session_id,
                title,
                result,
            } => {
                let _ = request_id;
                match result {
                    Ok(value) => {
                        let accepted = value
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or(title);
                        if let Some(session) = self
                            .sessions
                            .iter_mut()
                            .find(|session| session.id == session_id)
                        {
                            session.title = accepted.clone();
                        }
                        if self.current_session.as_deref() == Some(session_id.as_str()) {
                            self.session_title = accepted.clone();
                        }
                        self.receipt = Some(i18n::t("tui.toast.renamed"));
                        self.pending_commands.push(NativeCommand::RefreshSessions);
                    }
                    Err(error) => self.notice = Some(error.render_title(i18n::active())),
                }
            }
            NativeEvent::SessionForked {
                request_id,
                source_id,
                result,
            } => {
                let _ = request_id;
                match result {
                    Ok(value) => {
                        if let Some(new_id) = value
                            .get("sessionId")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                        {
                            if self.session_by_id(&new_id).is_none() {
                                let mut child = self
                                    .session_by_id(&source_id)
                                    .cloned()
                                    .unwrap_or_else(|| SessionInfo {
                                        id: new_id.clone(),
                                        title: i18n::t("tui.native.forked_session"),
                                        cwd: Some(self.active_dir.to_string_lossy().into_owned()),
                                        updated_at: 0,
                                        running: false,
                                        blank: false,
                                        origin: None,
                                        model: self.selected_model.clone(),
                                    });
                                child.id = new_id.clone();
                                if child.title.trim().is_empty() {
                                    child.title = i18n::t("tui.native.forked_session");
                                }
                                child.running = false;
                                self.sessions.insert(0, child);
                            }
                            self.receipt = Some(i18n::t("tui.toast.forked"));
                            self.pending_commands.push(NativeCommand::RefreshSessions);
                            self.open_session(&new_id);
                        } else {
                            self.notice = Some(i18n::t("tui.native.error.protocol"));
                        }
                    }
                    Err(error) => self.notice = Some(error.render_title(i18n::active())),
                }
            }
            NativeEvent::SessionArchived {
                request_id,
                session_id,
                result,
            } => {
                let _ = request_id;
                match result {
                    Ok(_) => {
                        if !self
                            .workspaces
                            .archived_session_ids
                            .iter()
                            .any(|id| id == &session_id)
                        {
                            self.workspaces
                                .archived_session_ids
                                .push(session_id.clone());
                        }
                        if self.current_session.as_deref() == Some(session_id.as_str()) {
                            self.start_new_session();
                        }
                        self.receipt = Some(i18n::t("tui.toast.archived"));
                        self.pending_commands.push(NativeCommand::RefreshSessions);
                    }
                    Err(error) => self.notice = Some(error.render_title(i18n::active())),
                }
            }
            NativeEvent::SessionPinned {
                request_id,
                session_id,
                pinned,
                result,
            } => {
                let _ = request_id;
                match result {
                    Ok(_) => {
                        self.workspaces
                            .pinned_session_ids
                            .retain(|id| id != &session_id);
                        if pinned {
                            self.workspaces.pinned_session_ids.push(session_id);
                        }
                        self.receipt = Some(if pinned {
                            i18n::t("tui.toast.pinned")
                        } else {
                            i18n::t("tui.toast.unpinned")
                        });
                    }
                    Err(error) => self.notice = Some(error.render_title(i18n::active())),
                }
            }
            NativeEvent::SessionsSearched {
                request_id,
                query,
                result,
            } => {
                let current = matches!(
                    &self.modal,
                    Some(NativeModal::GlobalSearch {
                        request_id: Some(current),
                        ..
                    }) if *current == request_id
                );
                if current {
                    let hits = match (&result, &self.sessions) {
                        (Ok(value), sessions) => parse_search_hits(value, sessions, &self.redactor),
                        (Err(_), _) => Vec::new(),
                    };
                    if let Some(NativeModal::GlobalSearch {
                        loading,
                        results,
                        selected,
                        ..
                    }) = self.modal.as_mut()
                    {
                        *loading = false;
                        *results = hits;
                        *selected = 0;
                    }
                    let _ = query;
                    if let Err(error) = result {
                        self.notice = Some(error.render_title(i18n::active()));
                    }
                }
            }
            NativeEvent::OperationSettled { request_id, result } => {
                if self.pending_cancel_request == Some(request_id) {
                    self.pending_cancel_request = None;
                    if result.is_ok() && self.pending_prompts.is_empty() {
                        self.running = false;
                        self.run_started_at = None;
                        self.timeline_loading = false;
                        self.clear_stale_cancel_notice();
                    }
                }
                if let Err(error) = result {
                    let _ = request_id;
                    self.append_error_entry(&error);
                }
            }
        }
        if !self.running {
            self.clear_stale_cancel_notice();
        }
    }

    fn append_error_entry(&mut self, error: &UiError) {
        let locale = i18n::active();
        let mut text = error.render_title(locale);
        if let Some(detail) = error.render_detail(locale, &self.redactor) {
            text.push_str(": ");
            text.push_str(&detail);
        }
        let text = super::app::sanitize_display_text(&text);
        let id = self.alloc_entry_id();
        self.timeline.push(ChatEntry {
            id,
            role: ChatRole::Error,
            text,
            source: EntrySource::System,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
    }

    fn on_events_frame(&mut self, frame: &Value) {
        let kind = frame
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "ready" => {
                if let Some(client_id) = frame.get("clientId").and_then(Value::as_str) {
                    self.events_client_id = Some(client_id.to_owned());
                }
            }
            "waterfall" => {
                let event = frame
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let event_id = frame
                    .get("eventId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let client_id = self.events_client_id.clone().unwrap_or_default();
                match event {
                    "approval/request" => {
                        let request = frame.get("request").unwrap_or(&Value::Null);
                        let tool_name = request
                            .get("toolName")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let session_id = frame
                            .get("agentId")
                            .or_else(|| request.get("sessionId"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let reason = request
                            .get("reason")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .or_else(|| {
                                request
                                    .get("displayReason")
                                    .and_then(Value::as_object)
                                    .and_then(localized_text)
                            });
                        if self
                            .current_session
                            .as_deref()
                            .is_some_and(|current| current == session_id.as_str())
                            && self
                                .always_allowed_tools
                                .contains(&(session_id.clone(), tool_name.clone()))
                        {
                            let request_id = self.alloc_request_id();
                            self.pending_commands.push(NativeCommand::AnswerEvents {
                                request_id,
                                client_id,
                                event_id,
                                outcome: json!({ "kind": "result", "value": "allowed-once" }),
                            });
                            self.receipt = Some(i18n::t_args(
                                "tui.toast.auto_allowed",
                                &[("tool", tool_name.as_str())],
                            ));
                        } else {
                            self.open_modal(NativeModal::Approval {
                                client_id,
                                event_id,
                                session_id,
                                tool_name,
                                reason,
                                selected: NativeApprovalChoice::AllowOnce,
                            });
                        }
                    }
                    "user-questions/request" => {
                        let request = frame.get("request").unwrap_or(&Value::Null);
                        let questions = parse_questions(request);
                        if !questions.is_empty() {
                            self.open_modal(NativeModal::Question {
                                client_id,
                                event_id,
                                questions,
                                index: 0,
                                selected: 0,
                                custom: None,
                                answers: Vec::new(),
                                checked: Vec::new(),
                            });
                        }
                    }
                    _ => {
                        let request_id = self.alloc_request_id();
                        self.pending_commands.push(NativeCommand::AnswerEvents {
                            request_id,
                            client_id,
                            event_id,
                            outcome: json!({ "kind": "next" }),
                        });
                    }
                }
            }
            "cancel" => {
                if let Some(event_id) = frame.get("eventId").and_then(Value::as_str) {
                    let matches = match &self.modal {
                        Some(NativeModal::Approval {
                            event_id: current, ..
                        })
                        | Some(NativeModal::Question {
                            event_id: current, ..
                        }) => current == event_id,
                        _ => false,
                    };
                    if matches {
                        self.close_modal();
                    }
                }
            }
            "emit" => {
                let event = frame
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if matches!(
                    event,
                    "api-session/added" | "api-session/removed" | "session/title"
                ) {
                    self.pending_commands.push(NativeCommand::RefreshSessions);
                }
            }
            _ => {}
        }
    }

    fn on_follow_frame(&mut self, session_id: &str, frame: &Value) {
        let kind = frame
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "snapshot" => {
                self.timeline.clear();
                self.clear_entry_state();
                self.seen_seqs.clear();
                self.streaming_attempts.clear();
                self.streaming_thinking.clear();
                self.oldest_seq = None;
                if let Some(header_id) = frame.pointer("/header/id").and_then(Value::as_str) {
                    if header_id != session_id {
                        return;
                    }
                }
                if let Some(cwd) = frame
                    .pointer("/header/cwd")
                    .and_then(Value::as_str)
                    .filter(|cwd| !cwd.is_empty())
                {
                    self.active_dir = normalize_directory(Path::new(cwd));
                    self.active_workspace_id = self
                        .workspaces
                        .find_by_path(&self.active_dir)
                        .map(|workspace| workspace.id.clone());
                }
                if let Some(values) = frame.pointer("/projections/values") {
                    if let Some(title) = values
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|title| !title.is_empty())
                    {
                        self.session_title = title.to_owned();
                    }
                    if let Some(model) = parse_model_projection(values, self.catalog.as_ref()) {
                        if self.reasoning_effort.is_none() {
                            self.reasoning_effort = model.reasoning_effort.clone();
                        }
                        let mut model = model;
                        if let Some(effort) = &self.reasoning_effort {
                            model.reasoning_effort = Some(effort.clone());
                        }
                        self.selected_model = Some(model);
                    }
                }
                self.has_older = frame
                    .get("hasMore")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut first_seq: Option<u64> = None;
                if let Some(records) = frame.get("records").and_then(Value::as_array) {
                    for record in records {
                        if let Some(event) = record.get("event") {
                            if let Some(seq) = event.get("seq").and_then(Value::as_u64) {
                                first_seq = Some(first_seq.map_or(seq, |old| old.min(seq)));
                            }
                            self.apply_session_event(event, false);
                        }
                    }
                }
                self.oldest_seq = first_seq;
                self.timeline_loading = false;
                self.show_home = false;
                if let Some(stream) = frame.get("assistantStream") {
                    self.apply_stream_baseline(stream);
                }
                if let Some(session) = self.session_by_id(session_id) {
                    self.running = session.running || !self.streaming_attempts.is_empty();
                } else {
                    self.running = !self.streaming_attempts.is_empty();
                }
            }
            "event" => {
                if let Some(event) = frame.get("event") {
                    self.apply_session_event(event, true);
                }
            }
            "assistant-stream" => {
                if let Some(frame) = frame.get("frame") {
                    self.apply_assistant_stream(frame);
                }
            }
            _ => {}
        }
    }

    fn apply_stream_baseline(&mut self, baseline: &Value) {
        let Some(attempt) = baseline.get("activeAttempt") else {
            return;
        };
        let Some(attempt_id) = attempt.get("attemptId").and_then(Value::as_str) else {
            return;
        };
        let reasoning = stream_reasoning(attempt.get("stream"));
        if !reasoning.is_empty() {
            let thinking_id = self.push_native_entry(
                ChatRole::System,
                reasoning,
                EntrySource::LiveStream,
                true,
                None,
                None,
                Some(NativeEntryMeta::Thinking),
            );
            self.streaming_thinking
                .insert(attempt_id.to_owned(), thinking_id);
        }
        let text = stream_text(attempt.get("stream"));
        let entry_id = self.push_native_entry(
            ChatRole::Assistant,
            text,
            EntrySource::LiveStream,
            true,
            None,
            None,
            None,
        );
        self.streaming_attempts
            .insert(attempt_id.to_owned(), entry_id);
        self.running = true;
    }

    fn apply_assistant_stream(&mut self, frame: &Value) {
        let kind = frame
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let attempt_id = frame
            .get("attemptId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        match kind {
            "start" => {
                let entry_id = self.push_native_entry(
                    ChatRole::Assistant,
                    String::new(),
                    EntrySource::LiveStream,
                    true,
                    None,
                    None,
                    None,
                );
                self.streaming_attempts.insert(attempt_id, entry_id);
                if !self.running {
                    self.run_started_at = Some(Instant::now());
                }
                self.running = true;
            }
            "chunk" => {
                let Some(chunk) = frame.get("chunk") else {
                    return;
                };
                let chunk_type = chunk
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match chunk_type {
                    "text-delta" => {
                        let Some(text) = chunk.get("text").and_then(Value::as_str) else {
                            return;
                        };
                        if let Some(entry_id) = self.streaming_attempts.get(&attempt_id).copied() {
                            if let Some(entry) =
                                self.timeline.iter_mut().find(|entry| entry.id == entry_id)
                            {
                                entry.text.push_str(text);
                                entry.bump_revision();
                            }
                        }
                    }
                    "reasoning-delta" => {
                        let Some(text) = chunk.get("text").and_then(Value::as_str) else {
                            return;
                        };
                        let entry_id = if let Some(entry_id) =
                            self.streaming_thinking.get(&attempt_id).copied()
                        {
                            entry_id
                        } else {
                            let entry_id = self.push_native_entry(
                                ChatRole::System,
                                String::new(),
                                EntrySource::LiveStream,
                                true,
                                None,
                                None,
                                Some(NativeEntryMeta::Thinking),
                            );
                            self.streaming_thinking.insert(attempt_id.clone(), entry_id);
                            entry_id
                        };
                        if let Some(entry) =
                            self.timeline.iter_mut().find(|entry| entry.id == entry_id)
                        {
                            entry.text.push_str(text);
                            entry.bump_revision();
                        }
                    }
                    _ => {}
                }
            }
            "end" => {
                self.streaming_attempts.remove(&attempt_id);
                self.streaming_thinking.remove(&attempt_id);
                let abandoned = frame
                    .pointer("/outcome/kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind == "abandoned");
                if abandoned {
                    self.timeline.retain(|entry| !entry.streaming);
                    self.running = false;
                    self.clear_stale_cancel_notice();
                }
            }
            _ => {}
        }
    }

    fn apply_session_event(&mut self, event: &Value, live: bool) {
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let seq = event.get("seq").and_then(Value::as_u64);
        if let Some(seq) = seq {
            if !self.seen_seqs.insert(seq) {
                return;
            }
        }
        let data = event.get("data").unwrap_or(&Value::Null);
        let time = event.get("time").cloned();
        let source = if live {
            EntrySource::LiveStream
        } else {
            EntrySource::History
        };
        match kind {
            "user/message" => {
                let text = content_text(data.get("content"));
                if text.trim().is_empty() {
                    return;
                }
                let source_kind = data
                    .pointer("/source/kind")
                    .and_then(Value::as_str)
                    .unwrap_or("user");
                if source_kind == "user" {
                    if let Some(entry) = self.timeline.iter_mut().find(|entry| {
                        entry.role == ChatRole::User
                            && entry.source == EntrySource::LiveUser
                            && entry.seq.is_none()
                            && entry.text == text
                    }) {
                        entry.seq = seq;
                    } else {
                        self.push_native_entry(
                            ChatRole::User,
                            text,
                            if live {
                                EntrySource::LiveUser
                            } else {
                                EntrySource::History
                            },
                            false,
                            time,
                            seq,
                            None,
                        );
                    }
                } else {
                    self.push_native_entry(
                        ChatRole::System,
                        text,
                        source,
                        false,
                        time,
                        seq,
                        Some(NativeEntryMeta::ContextInjection {
                            label: source_kind.to_owned(),
                        }),
                    );
                }
            }
            "system/message" => {
                let text = content_text(data.pointer("/message/content"));
                if text.trim().is_empty() {
                    return;
                }
                self.push_native_entry(
                    ChatRole::System,
                    text,
                    source,
                    false,
                    time,
                    seq,
                    Some(NativeEntryMeta::SystemPrompt),
                );
            }
            "assistant/message" => {
                self.timeline.retain(|entry| !entry.streaming);
                self.clear_streaming_state();
                let mut parts: Vec<(bool, String)> = Vec::new();
                if let Some(blocks) = data.pointer("/message/content").and_then(Value::as_array) {
                    for block in blocks {
                        let block_type = block
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let thinking = match block_type {
                            "reasoning" => true,
                            "text" => false,
                            _ => continue,
                        };
                        let Some(text) = block.get("text").and_then(Value::as_str) else {
                            continue;
                        };
                        if text.is_empty() {
                            continue;
                        }
                        if let Some((last_thinking, last_text)) = parts.last_mut() {
                            if *last_thinking == thinking {
                                last_text.push_str(text);
                                continue;
                            }
                        }
                        parts.push((thinking, text.to_owned()));
                    }
                }
                if parts.is_empty() {
                    let text = content_text(data.pointer("/message/content"));
                    if !text.trim().is_empty() {
                        parts.push((false, text));
                    }
                }
                for (thinking, text) in parts {
                    if thinking {
                        self.push_native_entry(
                            ChatRole::System,
                            text,
                            source,
                            false,
                            time.clone(),
                            seq,
                            Some(NativeEntryMeta::Thinking),
                        );
                    } else {
                        self.push_native_entry(
                            ChatRole::Assistant,
                            text,
                            source,
                            false,
                            time.clone(),
                            seq,
                            None,
                        );
                    }
                }
            }
            "assistant/attempt" => {
                self.timeline.retain(|entry| !entry.streaming);
                self.clear_streaming_state();
            }
            "tool/call" => {
                let name = data
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let arguments = data
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let call_id = data
                    .get("callId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let id = self.push_native_entry(
                    ChatRole::System,
                    arguments.clone(),
                    EntrySource::System,
                    false,
                    time,
                    seq,
                    Some(NativeEntryMeta::ToolCall {
                        call_id: call_id.clone(),
                        name,
                        arguments,
                        result: None,
                        is_error: false,
                    }),
                );
                if !call_id.is_empty() {
                    self.tool_calls.insert(call_id, id);
                }
            }
            "tool/result" => {
                let call_id = data
                    .pointer("/message/toolCallId")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        data.pointer("/message/source/callId")
                            .and_then(Value::as_str)
                    })
                    .or_else(|| data.get("callId").and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_owned();
                let is_error = data
                    .pointer("/message/isError")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut result_text = content_text(data.pointer("/message/content"));
                if result_text.trim().is_empty() {
                    if let Some(reason) = data.pointer("/error/reason").and_then(Value::as_str) {
                        result_text = reason.to_owned();
                    }
                }
                let mut diffs = parse_diffs(data.get("meta"));
                let entry_id = self
                    .tool_calls
                    .get(&call_id)
                    .copied()
                    .filter(|id| self.timeline.iter().any(|entry| entry.id == *id));
                let existing_meta = entry_id.and_then(|id| self.entry_meta.get(&id).cloned());
                let (name, arguments) = match &existing_meta {
                    Some(NativeEntryMeta::ToolCall {
                        name, arguments, ..
                    }) => (name.clone(), arguments.clone()),
                    _ => (String::new(), String::new()),
                };
                if diffs.is_empty() && !is_error {
                    if let Some(synthesized) = synthesize_edit_diffs(&name, &arguments) {
                        diffs = synthesized;
                    }
                }
                if let Some(entry_id) = entry_id {
                    if !diffs.is_empty() {
                        self.set_entry_meta(entry_id, NativeEntryMeta::CodeEdit { call_id, diffs });
                        if let Some(entry) =
                            self.timeline.iter_mut().find(|entry| entry.id == entry_id)
                        {
                            entry.text = result_text;
                            entry.role = if is_error {
                                ChatRole::Error
                            } else {
                                ChatRole::System
                            };
                            entry.source = EntrySource::System;
                            entry.bump_revision();
                        }
                    } else if let Some(NativeEntryMeta::ToolCall {
                        call_id: existing_call,
                        name,
                        arguments,
                        ..
                    }) = existing_meta
                    {
                        let result = if result_text.trim().is_empty() {
                            None
                        } else {
                            Some(result_text)
                        };
                        self.set_entry_meta(
                            entry_id,
                            NativeEntryMeta::ToolCall {
                                call_id: existing_call,
                                name,
                                arguments,
                                result,
                                is_error,
                            },
                        );
                    }
                } else if !diffs.is_empty() {
                    self.push_native_entry(
                        ChatRole::System,
                        result_text,
                        EntrySource::System,
                        false,
                        time,
                        seq,
                        Some(NativeEntryMeta::CodeEdit { call_id, diffs }),
                    );
                } else {
                    self.push_native_entry(
                        if is_error {
                            ChatRole::Error
                        } else {
                            ChatRole::System
                        },
                        result_text,
                        EntrySource::System,
                        false,
                        time,
                        seq,
                        Some(NativeEntryMeta::ToolResult {
                            call_id,
                            name,
                            is_error,
                        }),
                    );
                }
            }
            "turn/end" => {
                self.running = false;
                self.timeline.retain(|entry| !entry.streaming);
                self.clear_streaming_state();
                self.clear_stale_cancel_notice();
            }
            _ => {}
        }
    }

    fn prepend_page(&mut self, page: &Value) {
        let mut records = Vec::new();
        if let Some(items) = page.get("records").and_then(Value::as_array) {
            for record in items {
                if let Some(event) = record.get("event") {
                    let seq = event.get("seq").and_then(Value::as_u64);
                    if seq.is_some_and(|seq| self.seen_seqs.contains(&seq)) {
                        continue;
                    }
                    if let Some(seq) = seq {
                        self.seen_seqs.insert(seq);
                        self.oldest_seq = Some(self.oldest_seq.map_or(seq, |old| old.min(seq)));
                    }
                    records.push(event.clone());
                }
            }
        }
        self.has_older = page
            .get("hasMore")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if records.is_empty() {
            return;
        }
        let saved_timeline = std::mem::take(&mut self.timeline);
        let saved_meta = std::mem::take(&mut self.entry_meta);
        let saved_meta_revisions = std::mem::take(&mut self.meta_revisions);
        let saved_expanded = std::mem::take(&mut self.expanded_entries);
        let saved_seen = std::mem::take(&mut self.seen_seqs);
        let saved_attempts = std::mem::take(&mut self.streaming_attempts);
        let saved_thinking = std::mem::take(&mut self.streaming_thinking);
        for event in records {
            if let Some(seq) = event.get("seq").and_then(Value::as_u64) {
                self.seen_seqs.insert(seq);
            }
            self.apply_session_event(&event, false);
        }
        let older_timeline = std::mem::take(&mut self.timeline);
        self.entry_meta.extend(saved_meta);
        self.meta_revisions.extend(saved_meta_revisions);
        self.expanded_entries = saved_expanded;
        self.timeline = older_timeline;
        self.timeline.extend(saved_timeline);
        self.seen_seqs = saved_seen;
        for (key, value) in saved_attempts {
            self.streaming_attempts.insert(key, value);
        }
        self.streaming_thinking = saved_thinking;
    }

    pub fn modal_model_choices(&self) -> Vec<ModelChoice> {
        self.catalog
            .as_ref()
            .map(ModelCatalog::flat)
            .unwrap_or_default()
    }

    pub fn modal_session_rows(&self) -> Vec<(String, String, bool)> {
        let mut rows = Vec::new();
        for workspace in &self.workspaces.items {
            for session_id in self.workspace_sessions(&workspace.id) {
                if let Some(session) = self.session_by_id(&session_id) {
                    rows.push((session.id.clone(), session.title.clone(), session.running));
                }
            }
        }
        for session in &self.sessions {
            if self.is_unclassified(session) {
                rows.push((session.id.clone(), session.title.clone(), session.running));
            }
        }
        rows
    }

    pub fn workspace_sessions(&self, workspace_id: &str) -> Vec<String> {
        let Some(workspace) = self
            .workspaces
            .items
            .iter()
            .find(|workspace| workspace.id == workspace_id)
        else {
            return Vec::new();
        };
        let archived: HashSet<&str> = self
            .workspaces
            .archived_session_ids
            .iter()
            .map(String::as_str)
            .collect();
        let mut result: Vec<String> = Vec::new();
        for session_id in &workspace.session_ids {
            if !archived.contains(session_id.as_str()) && self.session_by_id(session_id).is_some() {
                result.push(session_id.clone());
            }
        }
        for session in &self.sessions {
            if archived.contains(session.id.as_str()) || result.contains(&session.id) {
                continue;
            }
            if session
                .cwd
                .as_deref()
                .is_some_and(|cwd| same_directory(Path::new(cwd), Path::new(&workspace.path)))
            {
                result.push(session.id.clone());
            }
        }
        result
    }

    pub fn unclassified_sessions(&self) -> Vec<&SessionInfo> {
        self.sessions
            .iter()
            .filter(|session| {
                !self
                    .workspaces
                    .archived_session_ids
                    .iter()
                    .any(|id| id == &session.id)
                    && self.is_unclassified(session)
            })
            .collect()
    }

    pub fn workspaces_loaded(&self) -> bool {
        self.workspaces.loaded
    }

    pub fn close_active_modal(&mut self) {
        self.modal = None;
        if !self.queued_modals.is_empty() {
            self.modal = Some(self.queued_modals.remove(0));
        }
    }

    pub fn answer_approval(&mut self, allow: bool) {
        self.answer_approval_choice(if allow {
            NativeApprovalChoice::AllowOnce
        } else {
            NativeApprovalChoice::Reject
        });
    }

    pub fn answer_approval_choice(&mut self, choice: NativeApprovalChoice) {
        let Some(NativeModal::Approval {
            client_id,
            event_id,
            session_id,
            tool_name,
            ..
        }) = self.modal.take()
        else {
            return;
        };
        let request_id = self.alloc_request_id();
        let outcome = match choice {
            NativeApprovalChoice::Reject => "rejected",
            NativeApprovalChoice::AllowOnce | NativeApprovalChoice::AllowAlways => "allowed-once",
        };
        if choice == NativeApprovalChoice::AllowAlways
            && !tool_name.trim().is_empty()
            && !session_id.trim().is_empty()
        {
            self.always_allowed_tools
                .insert((session_id, tool_name.clone()));
            self.receipt = Some(i18n::t_args(
                "tui.toast.always_allowed",
                &[("tool", tool_name.as_str())],
            ));
        }
        if client_id.is_empty() || event_id.is_empty() {
            self.notice = Some(i18n::t("tui.native.error.unavailable"));
        } else {
            self.pending_commands.push(NativeCommand::AnswerEvents {
                request_id,
                client_id,
                event_id,
                outcome: json!({ "kind": "result", "value": outcome }),
            });
        }
        if !self.queued_modals.is_empty() {
            self.modal = Some(self.queued_modals.remove(0));
        }
    }

    pub fn answer_question_flow(&mut self, submit_text: Option<String>) {
        let Some(NativeModal::Question {
            client_id,
            event_id,
            questions,
            index,
            selected,
            custom,
            mut answers,
            checked,
        }) = self.modal.take()
        else {
            return;
        };
        let Some(question) = questions.get(index).cloned() else {
            return;
        };
        let submitted = submit_text.as_deref();
        let multi_selected: Vec<String> = if question.multi_select {
            if checked.is_empty() && selected < question.options.len() {
                vec![question.options[selected].label.clone()]
            } else {
                checked.clone()
            }
        } else {
            Vec::new()
        };
        let (answer_item, next_custom) = if let Some(text) = submitted {
            (
                json!({ "id": question.id, "selected": [], "custom": text }),
                None,
            )
        } else if !multi_selected.is_empty() {
            (
                json!({ "id": question.id, "selected": multi_selected }),
                None,
            )
        } else if selected < question.options.len() {
            (
                json!({ "id": question.id, "selected": [question.options[selected].label] }),
                None,
            )
        } else {
            (
                json!({ "id": question.id, "selected": [] }),
                Some(custom.unwrap_or_else(InputState::new)),
            )
        };
        if submitted.is_none() && selected >= question.options.len() {
            self.modal = Some(NativeModal::Question {
                client_id,
                event_id,
                questions,
                index,
                selected,
                custom: next_custom,
                answers,
                checked,
            });
            return;
        }
        answers.push(answer_item);
        if index + 1 < questions.len() {
            self.modal = Some(NativeModal::Question {
                client_id,
                event_id,
                questions,
                index: index + 1,
                selected: 0,
                custom: None,
                answers,
                checked: Vec::new(),
            });
            return;
        }
        let request_id = self.alloc_request_id();
        let answer = json!({ "answers": answers });
        if client_id.is_empty() || event_id.is_empty() {
            self.notice = Some(i18n::t("tui.native.error.unavailable"));
        } else {
            self.pending_commands.push(NativeCommand::AnswerEvents {
                request_id,
                client_id,
                event_id,
                outcome: json!({ "kind": "result", "value": answer }),
            });
        }
        if !self.queued_modals.is_empty() {
            self.modal = Some(self.queued_modals.remove(0));
        }
    }

    pub fn question_current(&self) -> Option<(&QuestionItem, usize, usize)> {
        let Some(NativeModal::Question {
            questions,
            index,
            selected,
            ..
        }) = &self.modal
        else {
            return None;
        };
        Some((
            questions.get(*index)?,
            *index,
            (*selected).min(questions[*index].options.len()),
        ))
    }
}

fn parse_search_hits(
    value: &Value,
    sessions: &[SessionInfo],
    redactor: &SecretRedactor,
) -> Vec<SearchHit> {
    value
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let session_id = item
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())?
                        .to_owned();
                    let session_title = sessions
                        .iter()
                        .find(|session| session.id == session_id)
                        .map(|session| session.title.clone())
                        .unwrap_or_else(|| i18n::t("tui.native.untitled_session"));
                    let session_title =
                        super::app::sanitize_single_line(&redactor.redact(&session_title));
                    let snippet = super::app::sanitize_single_line(
                        &redactor.redact(
                            item.get("snippet")
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                        ),
                    );
                    Some(SearchHit {
                        session_id,
                        session_title,
                        snippet,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_selection(value: &Value, catalog: Option<&ModelCatalog>) -> Option<ModelChoice> {
    let provider = value.get("provider").and_then(Value::as_str)?.to_owned();
    let model = value
        .get("model")
        .and_then(Value::as_str)
        .or_else(|| value.get("id").and_then(Value::as_str))?
        .to_owned();
    let effort = value
        .get("reasoningEffort")
        .or_else(|| value.get("reasoning_effort"))
        .and_then(Value::as_str)
        .filter(|effort| !effort.is_empty())
        .map(str::to_owned);
    let mut choice = ModelChoice {
        provider_name: provider.clone(),
        model_name: model.clone(),
        provider,
        model,
        reasoning_effort: effort,
    };
    if let Some(catalog) = catalog {
        choice = catalog.resolve(choice);
    }
    Some(choice)
}

fn parse_model_projection(values: &Value, catalog: Option<&ModelCatalog>) -> Option<ModelChoice> {
    let projection = values.get("modelSelection")?;
    let selection = projection
        .get("pending")
        .filter(|value| !value.is_null())
        .or_else(|| projection.get("lastUsed").filter(|value| !value.is_null()))?;
    parse_selection(selection, catalog)
}

fn parse_workspace(value: &Value) -> Option<WorkspaceInfo> {
    Some(WorkspaceInfo {
        id: value.get("workspaceId").and_then(Value::as_str)?.to_owned(),
        path: value
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        title: value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        session_ids: value
            .get("sessionIds")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn parse_questions(request: &Value) -> Vec<QuestionItem> {
    request
        .get("questions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id").and_then(Value::as_str)?.to_owned();
                    let question = item
                        .get("question")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let options = item
                        .get("options")
                        .and_then(Value::as_array)
                        .map(|options| {
                            options
                                .iter()
                                .filter_map(|option| {
                                    Some(QuestionOption {
                                        label: option
                                            .get("label")
                                            .and_then(Value::as_str)?
                                            .to_owned(),
                                        description: option
                                            .get("description")
                                            .and_then(Value::as_str)
                                            .map(str::to_owned),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(QuestionItem {
                        id,
                        header: item
                            .get("header")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        question,
                        detail: item
                            .get("detail")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        options,
                        multi_select: item
                            .get("multiSelect")
                            .or_else(|| item.get("multiple"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn localized_text(map: &serde_json::Map<String, Value>) -> Option<String> {
    let key = match i18n::active() {
        i18n::Locale::ZhCn => "zh",
        i18n::Locale::En => "en",
    };
    map.get(key)
        .or_else(|| map.get("en"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn parse_diffs(meta: Option<&Value>) -> Vec<NativeDiff> {
    let Some(items) = meta
        .and_then(|value| value.get("diffs"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut diffs = Vec::new();
    for item in items {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let old_text = match item.get("oldText") {
            Some(Value::Null) | None => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => continue,
        };
        let new_text = match item.get("newText") {
            Some(Value::Null) | None => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => continue,
        };
        if old_text.is_none() && new_text.is_none() {
            continue;
        }
        diffs.push(NativeDiff {
            path: path.to_owned(),
            old_text,
            new_text,
        });
    }
    diffs
}

fn synthesize_edit_diffs(name: &str, arguments: &str) -> Option<Vec<NativeDiff>> {
    let parsed: Value = serde_json::from_str(arguments).ok()?;
    let path = ["file_path", "filePath", "path"]
        .iter()
        .find_map(|key| parsed.get(*key).and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    match name {
        "write" => {
            let content = parsed.get("content").and_then(Value::as_str)?;
            Some(vec![NativeDiff {
                path,
                old_text: None,
                new_text: Some(content.to_owned()),
            }])
        }
        "edit" => {
            let old = parsed
                .get("old_string")
                .or_else(|| parsed.get("oldString"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let new = parsed
                .get("new_string")
                .or_else(|| parsed.get("newString"))
                .and_then(Value::as_str)?;
            Some(vec![NativeDiff {
                path,
                old_text: old,
                new_text: Some(new.to_owned()),
            }])
        }
        _ => None,
    }
}

fn stream_reasoning(stream: Option<&Value>) -> String {
    let mut output = String::new();
    if let Some(records) = stream.and_then(Value::as_array) {
        for record in records {
            match record.get("type").and_then(Value::as_str) {
                Some("reasoning-chunks") => {
                    if let Some(texts) = record.get("texts").and_then(Value::as_array) {
                        for text in texts.iter().filter_map(Value::as_str) {
                            output.push_str(text);
                        }
                    }
                }
                Some("chunk") => {
                    if let Some(chunk) = record.get("chunk") {
                        if chunk.get("type").and_then(Value::as_str) == Some("reasoning-delta") {
                            if let Some(text) = chunk.get("text").and_then(Value::as_str) {
                                output.push_str(text);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    output
}

fn content_text(content: Option<&Value>) -> String {
    let Some(blocks) = content.and_then(Value::as_array) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    parts.push(text.to_owned());
                }
            }
            Some("image") => parts.push(i18n::t("tui.native.image")),
            _ => {}
        }
    }
    parts.join("\n")
}

fn stream_text(stream: Option<&Value>) -> String {
    let mut output = String::new();
    if let Some(records) = stream.and_then(Value::as_array) {
        for record in records {
            match record.get("type").and_then(Value::as_str) {
                Some("text-chunks") => {
                    if let Some(texts) = record.get("texts").and_then(Value::as_array) {
                        for text in texts.iter().filter_map(Value::as_str) {
                            output.push_str(text);
                        }
                    }
                }
                Some("chunk") => {
                    if let Some(chunk) = record.get("chunk") {
                        if chunk.get("type").and_then(Value::as_str) == Some("text-delta") {
                            if let Some(text) = chunk.get("text").and_then(Value::as_str) {
                                output.push_str(text);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    output
}

pub fn normalize_directory(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    })
}

pub fn expand_home(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

pub fn same_directory(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => {
            let normalize = |path: &Path| path.to_string_lossy().trim_end_matches('/').to_owned();
            normalize(left) == normalize(right)
        }
    }
}

pub fn localize_error(error: &UiError) -> String {
    error.render_title(i18n::active())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace_frame() -> Value {
        json!({
            "type": "baseline",
            "value": {
                "items": [{
                    "workspaceId": "ws-1",
                    "path": "/tmp/project",
                    "title": "project",
                    "sessionIds": ["s-2"],
                    "createdAt": "2026-01-01T00:00:00Z",
                    "updatedAt": "2026-01-01T00:00:00Z"
                }],
                "archivedSessionIds": [],
                "pinnedSessionIds": []
            }
        })
    }

    fn sessions_value() -> Value {
        json!({
            "items": [
                {"sessionId": "s-2", "running": false, "blank": false, "cwd": "/tmp/project", "updatedAt": 200,
                 "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "修复登录", "modelSelection": {"lastUsed": {"provider": "p", "model": "m"}}}}},
                {"sessionId": "s-1", "running": true, "blank": false, "cwd": "/tmp/other", "updatedAt": 100,
                 "projections": {"kind": "sequenced", "asOfSeq": 2, "values": {"title": "未分类会话"}}},
                {"sessionId": "s-sub", "running": false, "blank": false, "origin": "subagent", "cwd": "/tmp/project", "updatedAt": 300}
            ]
        })
    }

    #[test]
    fn catalog_and_sessions_parse_and_group_by_workspace_and_unclassified() {
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.on_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: Some("http://127.0.0.1:3080".to_owned()),
        });
        state.on_event(NativeEvent::Catalog {
            result: Ok(json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [{"id": "m", "name": "Model M"}]}],
                "failures": []
            })),
        });
        state.on_event(NativeEvent::WorkspaceFrame {
            frame: workspace_frame(),
        });
        state.on_event(NativeEvent::Sessions {
            result: Ok(sessions_value()),
        });
        assert_eq!(
            state.selected_model.as_ref().unwrap().display_name(),
            "Model M"
        );
        assert_eq!(state.active_workspace_id.as_deref(), Some("ws-1"));
        assert_eq!(state.workspace_sessions("ws-1"), vec!["s-2".to_owned()]);
        let unclassified: Vec<&str> = state
            .unclassified_sessions()
            .iter()
            .map(|session| session.id.as_str())
            .collect();
        assert_eq!(unclassified, vec!["s-1"]);
        assert!(state.sessions.iter().all(|session| session.id != "s-sub"));
    }

    #[test]
    fn explicit_directory_asks_to_add_and_decline_moves_to_unclassified() {
        let mut state = NativeState::new(
            PathBuf::from("/tmp/new-place"),
            true,
            SecretRedactor::none(),
        );
        state.workspaces.apply(&workspace_frame());
        state.workspaces.loaded = true;
        state.sync_workspace_binding();
        let Some(NativeModal::WorkspaceConfirm { path, selected_add }) = &state.modal else {
            panic!("expected workspace confirm modal");
        };
        assert_eq!(path, &PathBuf::from("/tmp/new-place"));
        assert!(*selected_add);
        state.confirm_workspace(false);
        assert!(state.active_workspace_id.is_none());
        assert!(state.modal.is_none());
    }

    #[test]
    fn follow_snapshot_builds_timeline_and_stream_chunks_append_text() {
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.current_session = Some("s-1".to_owned());
        state.on_follow_frame(
            "s-1",
            &json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-1", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 4,
                "records": [
                    {"type": "event", "event": {"type": "user/message", "seq": 1, "time": 1, "data": {"id": "u1", "role": "user", "content": [{"type": "text", "text": "你好"}]}}},
                    {"type": "event", "event": {"type": "assistant/message", "seq": 2, "time": 2, "data": {"message": {"content": [{"type": "text", "text": "你好，有什么可以帮你？"}]}}}}
                ],
                "hasMore": false,
                "projections": {"asOfSeq": 2, "values": {"title": "问候"}}
            }),
        );
        assert_eq!(state.timeline.len(), 2);
        assert_eq!(state.timeline[0].role, ChatRole::User);
        assert_eq!(state.timeline[1].role, ChatRole::Assistant);
        assert_eq!(state.session_title, "问候");
        state.on_follow_frame(
            "s-1",
            &json!({
                "type": "assistant-stream",
                "frame": {"type": "start", "attemptId": "a1", "revision": 1, "startedAfterSeq": 2, "turn": 2, "step": 1}
            }),
        );
        state.on_follow_frame(
            "s-1",
            &json!({
                "type": "assistant-stream",
                "frame": {"type": "chunk", "attemptId": "a1", "revision": 1, "index": 0, "time": 3, "chunk": {"type": "text-delta", "index": 0, "text": "正在"}}
            }),
        );
        state.on_follow_frame(
            "s-1",
            &json!({
                "type": "assistant-stream",
                "frame": {"type": "chunk", "attemptId": "a1", "revision": 1, "index": 1, "time": 4, "chunk": {"type": "text-delta", "index": 0, "text": "处理"}}
            }),
        );
        assert!(state
            .timeline
            .iter()
            .any(|entry| entry.streaming && entry.text == "正在处理"));
    }

    #[test]
    fn snapshot_classifies_context_thinking_tools_and_code_edits() {
        use super::{NativeDiff, NativeEntryMeta};
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.current_session = Some("s-1".to_owned());
        state.on_follow_frame(
            "s-1",
            &json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-1", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 8,
                "records": [
                    {"type": "event", "event": {"type": "system/message", "seq": 1, "time": 1, "data": {"turn": 1, "step": 1, "message": {"role": "system", "content": [{"type": "text", "text": "SYS-PROMPT"}], "source": {"kind": "system-prompt"}}}}},
                    {"type": "event", "event": {"type": "user/message", "seq": 2, "time": 2, "data": {"id": "u1", "role": "user", "content": [{"type": "text", "text": "人类提问"}], "source": {"kind": "user"}}}},
                    {"type": "event", "event": {"type": "user/message", "seq": 3, "time": 3, "data": {"id": "c1", "role": "user", "content": [{"type": "text", "text": "CTX-BODY"}], "source": {"kind": "runtime-context", "form": "snapshot"}}}},
                    {"type": "event", "event": {"type": "assistant/message", "seq": 4, "time": 4, "data": {"turn": 1, "step": 1, "message": {"role": "assistant", "content": [{"type": "reasoning", "text": "THINK-BODY"}, {"type": "text", "text": "AGENT REPLY"}, {"type": "tool-call", "id": "tc1", "name": "bash", "arguments": "{}"}]}, "stream": []}}},
                    {"type": "event", "event": {"type": "tool/call", "seq": 5, "time": 5, "data": {"turn": 1, "step": 1, "callId": "tc1", "name": "bash", "arguments": "{\"command\":\"ls\",\"description\":\"List files\"}"}}},
                    {"type": "event", "event": {"type": "tool/result", "seq": 6, "time": 6, "data": {"message": {"role": "tool", "toolCallId": "tc1", "content": [{"type": "text", "text": "RESULT-TEXT"}]}, "meta": {"cwd": "/tmp"}}}},
                    {"type": "event", "event": {"type": "tool/call", "seq": 7, "time": 7, "data": {"turn": 1, "step": 1, "callId": "tc2", "name": "edit", "arguments": "{\"file_path\":\"src/lib.rs\",\"old_string\":\"old\",\"new_string\":\"new\"}"}}},
                    {"type": "event", "event": {"type": "tool/result", "seq": 8, "time": 8, "data": {"message": {"role": "tool", "toolCallId": "tc2", "content": [{"type": "text", "text": "Updated src/lib.rs"}]}, "meta": {"path": "src/lib.rs", "diffs": [{"path": "src/lib.rs", "oldText": "a\nold\nb", "newText": "a\nnew\nb"}]}}}},
                    {"type": "event", "event": {"type": "tool/call", "seq": 9, "time": 9, "data": {"turn": 1, "step": 1, "callId": "tc3", "name": "edit", "arguments": "{\"file_path\":\"fallback.rs\",\"old_string\":\"x\",\"new_string\":\"y\"}"}}},
                    {"type": "event", "event": {"type": "tool/result", "seq": 10, "time": 10, "data": {"message": {"role": "tool", "toolCallId": "tc3", "content": [{"type": "text", "text": "ok"}]}}}}
                ],
                "hasMore": false,
                "projections": {"asOfSeq": 10, "values": {"title": "折叠"}}
            }),
        );
        assert_eq!(state.timeline.len(), 8, "{:#?}", state.timeline);
        assert_eq!(state.timeline[1].role, ChatRole::User);
        assert_eq!(state.timeline[1].text, "人类提问");
        assert_eq!(
            state.entry_meta.get(&state.timeline[0].id),
            Some(&NativeEntryMeta::SystemPrompt)
        );
        assert_eq!(
            state.entry_meta.get(&state.timeline[2].id),
            Some(&NativeEntryMeta::ContextInjection {
                label: "runtime-context".to_owned()
            })
        );
        assert_eq!(
            state.entry_meta.get(&state.timeline[3].id),
            Some(&NativeEntryMeta::Thinking)
        );
        assert_eq!(state.timeline[4].role, ChatRole::Assistant);
        assert_eq!(state.timeline[4].text, "AGENT REPLY");
        match state.entry_meta.get(&state.timeline[5].id) {
            Some(NativeEntryMeta::ToolCall {
                name,
                result,
                is_error,
                ..
            }) => {
                assert_eq!(name, "bash");
                assert_eq!(result.as_deref(), Some("RESULT-TEXT"));
                assert!(!is_error);
            }
            other => panic!("expected merged tool call, got {other:?}"),
        }
        match state.entry_meta.get(&state.timeline[6].id) {
            Some(NativeEntryMeta::CodeEdit { diffs, .. }) => {
                assert_eq!(
                    diffs,
                    &vec![NativeDiff {
                        path: "src/lib.rs".to_owned(),
                        old_text: Some("a\nold\nb".to_owned()),
                        new_text: Some("a\nnew\nb".to_owned()),
                    }]
                );
            }
            other => panic!("expected code edit, got {other:?}"),
        }
        match state.entry_meta.get(&state.timeline[7].id) {
            Some(NativeEntryMeta::CodeEdit { diffs, .. }) => {
                assert_eq!(
                    diffs,
                    &vec![NativeDiff {
                        path: "fallback.rs".to_owned(),
                        old_text: Some("x".to_owned()),
                        new_text: Some("y".to_owned()),
                    }]
                );
            }
            other => panic!("expected synthesized code edit, got {other:?}"),
        }
        let id = state.timeline[0].id;
        state.toggle_entry_expanded(id);
        assert!(state.expanded_entries.contains(&id));
        state.toggle_entry_expanded(id);
        assert!(!state.expanded_entries.contains(&id));
    }

    #[test]
    fn streaming_reasoning_chunks_create_collapsed_thinking_entry() {
        use super::NativeEntryMeta;
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.current_session = Some("s-1".to_owned());
        state.on_follow_frame(
            "s-1",
            &json!({"type": "assistant-stream", "frame": {"type": "start", "attemptId": "a1", "revision": 1, "startedAfterSeq": 0, "turn": 1, "step": 1}}),
        );
        for (index, (chunk_type, text)) in [
            ("reasoning-delta", "推理"),
            ("reasoning-delta", "中"),
            ("text-delta", "回复"),
        ]
        .into_iter()
        .enumerate()
        {
            state.on_follow_frame(
                "s-1",
                &json!({
                    "type": "assistant-stream",
                    "frame": {
                        "type": "chunk",
                        "attemptId": "a1",
                        "revision": 1,
                        "index": index,
                        "time": 1,
                        "chunk": {"type": chunk_type, "index": 0, "text": text}
                    }
                }),
            );
        }
        let thinking = state
            .timeline
            .iter()
            .find(|entry| state.entry_meta.get(&entry.id) == Some(&NativeEntryMeta::Thinking))
            .expect("thinking entry");
        assert_eq!(thinking.text, "推理中");
        assert!(thinking.streaming);
        assert!(state
            .timeline
            .iter()
            .any(|entry| entry.role == ChatRole::Assistant && entry.text == "回复"));
    }

    #[test]
    fn approvals_and_questions_flow_to_answer_events() {
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.on_events_frame(&json!({"type": "ready", "clientId": "client-1", "host": {}}));
        state.on_events_frame(&json!({
            "type": "waterfall",
            "event": "approval/request",
            "eventId": "ev-1",
            "agentId": "s-1",
            "request": {"toolName": "Bash", "reason": "需要联网"}
        }));
        assert!(matches!(state.modal, Some(NativeModal::Approval { .. })));
        state.answer_approval(true);
        let command = state.drain_commands().pop().expect("answer command");
        match command {
            NativeCommand::AnswerEvents {
                client_id,
                event_id,
                outcome,
                ..
            } => {
                assert_eq!(client_id, "client-1");
                assert_eq!(event_id, "ev-1");
                assert_eq!(outcome, json!({"kind":"result","value":"allowed-once"}));
            }
            other => panic!("unexpected {other:?}"),
        }

        state.on_events_frame(&json!({
            "type": "waterfall",
            "event": "user-questions/request",
            "eventId": "ev-2",
            "agentId": "s-1",
            "request": {"questions": [{"id": "q1", "question": "选哪个？", "options": [{"label": "A"}, {"label": "B"}]}]}
        }));
        assert!(matches!(state.modal, Some(NativeModal::Question { .. })));
        if let Some(NativeModal::Question { selected, .. }) = &mut state.modal {
            *selected = 1;
        }
        state.answer_question_flow(None);
        let command = state
            .drain_commands()
            .pop()
            .expect("question answer command");
        match command {
            NativeCommand::AnswerEvents { outcome, .. } => {
                assert_eq!(
                    outcome,
                    json!({"kind":"result","value":{"answers":[{"id":"q1","selected":["B"]}]}})
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn prompt_from_home_creates_session_and_optimistic_user_entry() {
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false, SecretRedactor::none());
        state.on_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: Some("http://127.0.0.1:3080".to_owned()),
        });
        state.input.set_value("hello\nworld");
        state.submit_prompt();
        assert!(!state.in_home());
        assert_eq!(state.timeline.len(), 1);
        assert_eq!(state.timeline[0].text, "hello\nworld");
        assert!(state.running);
        let command = state.drain_commands().pop().expect("create command");
        let request_id = match command {
            NativeCommand::CreateAndPrompt {
                request_id,
                workspace_id,
                cwd,
                text,
                ..
            } => {
                assert_eq!(workspace_id, None);
                assert_eq!(cwd, "/tmp/proj");
                assert_eq!(text, "hello\nworld");
                request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        state.on_event(NativeEvent::PromptStarted {
            request_id,
            session_id: "s-1".to_owned(),
        });
        assert_eq!(state.current_session.as_deref(), Some("s-1"));
        let commands = state.drain_commands();
        assert!(commands
            .iter()
            .any(|command| matches!(command, NativeCommand::OpenFollow { session_id } if session_id == "s-1")));
        assert!(commands
            .iter()
            .any(|command| matches!(command, NativeCommand::RefreshSessions)));
        // PromptStarted 清掉 pending，下一次输入能继续排队。
        state.input.set_value("again");
        state.submit_prompt();
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::Prompt { session_id, text, .. }) if session_id == "s-1" && text == "again"
        ));
    }

    #[test]
    fn workspace_creation_activates_workspace_and_failure_reopens_confirm() {
        let mut state = NativeState::new(
            PathBuf::from("/tmp/new-project"),
            true,
            SecretRedactor::none(),
        );
        state.workspaces.apply(&workspace_frame());
        state.workspaces.loaded = true;
        state.sync_workspace_binding();
        assert!(matches!(
            state.modal,
            Some(NativeModal::WorkspaceConfirm { .. })
        ));
        state.confirm_workspace(true);
        let request_id = state.drain_commands().pop().expect("workspace create");
        let request_id = match request_id {
            NativeCommand::WorkspaceCreate { request_id, path } => {
                assert_eq!(path, "/tmp/new-project");
                request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        state.on_event(NativeEvent::WorkspaceCreated {
            request_id,
            result: Ok(json!({
                "created": true,
                "workspace": {"workspaceId": "ws-9", "path": "/tmp/new-project", "title": "new-project", "sessionIds": []}
            })),
        });
        assert_eq!(state.active_workspace_id.as_deref(), Some("ws-9"));
        assert_eq!(state.active_dir, PathBuf::from("/tmp/new-project"));
        assert!(state.modal.is_none());
    }

    #[test]
    fn open_session_sets_follow_epoch_state_and_model_from_snapshot() {
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false, SecretRedactor::none());
        state.on_event(NativeEvent::Catalog {
            result: Ok(json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [{"id": "m", "name": "Model M"}]}],
                "failures": []
            })),
        });
        state.on_event(NativeEvent::WorkspaceFrame {
            frame: workspace_frame(),
        });
        state.on_event(NativeEvent::Sessions {
            result: Ok(sessions_value()),
        });
        state.open_session("s-2");
        assert_eq!(state.current_session.as_deref(), Some("s-2"));
        assert!(state.timeline_loading);
        assert_eq!(state.active_dir, PathBuf::from("/tmp/project"));
        assert!(state
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::OpenFollow { session_id } if session_id == "s-2")));
        state.on_follow_frame(
            "s-2",
            &json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-2", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 2,
                "records": [],
                "hasMore": true,
                "projections": {"asOfSeq": 2, "values": {"modelSelection": {"pending": {"provider": "p", "model": "m"}}}}
            }),
        );
        assert!(!state.timeline_loading);
        assert!(state.has_older);
        assert_eq!(
            state.selected_model.as_ref().unwrap().display_name(),
            "Model M"
        );
    }

    #[test]
    fn select_model_with_session_queues_rpc_and_cancel_queues_cancel() {
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false, SecretRedactor::none());
        state.on_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        state.on_event(NativeEvent::Catalog {
            result: Ok(json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [{"id": "m", "name": "Model M"}, {"id": "n", "name": "Model N"}]}],
                "failures": []
            })),
        });
        state.current_session = Some("s-1".to_owned());
        state.running = true;
        state.select_model_index(1);
        match state.drain_commands().pop().expect("select command") {
            NativeCommand::SelectModel {
                session_id, choice, ..
            } => {
                assert_eq!(session_id, "s-1");
                assert_eq!(choice.model, "n");
            }
            other => panic!("unexpected {other:?}"),
        }
        state.request_cancel();
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::CancelSession { session_id, .. }) if session_id == "s-1"
        ));
    }

    #[test]
    fn command_descriptors_load_once_and_execute_applies_result_notice() {
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false, SecretRedactor::none());
        state.current_session = Some("s-1".to_owned());
        state.input.set_value("/");
        state.maybe_prepare_commands();
        let list_request = match state.drain_commands().pop().expect("list commands") {
            NativeCommand::ListCommands {
                request_id,
                session_id,
            } => {
                assert_eq!(session_id, "s-1");
                request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        state.on_event(NativeEvent::CommandsLoaded {
            request_id: list_request,
            session_id: "s-1".to_owned(),
            result: Ok(json!([
                {"name": "compact", "description": "Compress"},
                {"name": "goal", "description": "Set goal", "input": {"hint": "objective"}}
            ])),
        });
        assert!(state.commands_loaded_for_current());
        assert!(state.has_command("compact"));
        assert_eq!(state.commands[1].input_hint.as_deref(), Some("objective"));
        state.input.set_value("/compact");
        state.maybe_prepare_commands();
        assert!(
            state.drain_commands().is_empty(),
            "already loaded for this session"
        );
        state.execute_command("/compact".to_owned());
        let execute_request = match state.drain_commands().pop().expect("execute command") {
            NativeCommand::ExecuteCommand {
                request_id,
                session_id,
                line,
            } => {
                assert_eq!(session_id, "s-1");
                assert_eq!(line, "/compact");
                request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        state.on_event(NativeEvent::CommandFinished {
            request_id: execute_request,
            session_id: "s-1".to_owned(),
            result: Ok(json!({
                "commandId": "cmd-1",
                "result": {"kind": "success", "text": "  done \n ok "}
            })),
        });
        assert_eq!(state.notice.as_deref(), Some("done ok"));
        state.on_event(NativeEvent::CommandFinished {
            request_id: execute_request,
            session_id: "s-1".to_owned(),
            result: Ok(json!({
                "commandId": "cmd-2",
                "result": {"kind": "error", "text": "no"}
            })),
        });
        assert_eq!(
            state.notice.as_deref(),
            Some("done ok"),
            "stale result ignored"
        );
        state.start_new_session();
        assert!(state.commands.is_empty());
        assert!(!state.commands_loaded_for_current());
    }
    #[test]
    fn session_actions_and_effort_update_state_and_emit_commands() {
        let mut state =
            NativeState::new(PathBuf::from("/tmp/project"), false, SecretRedactor::none());
        state.current_session = Some("s-1".to_owned());
        state.session_title = "旧标题".to_owned();
        state.sessions.push(SessionInfo {
            id: "s-1".to_owned(),
            title: "旧标题".to_owned(),
            cwd: Some("/tmp/project".to_owned()),
            updated_at: 1,
            running: false,
            blank: false,
            origin: None,
            model: Some(ModelChoice {
                provider: "p".to_owned(),
                provider_name: "P".to_owned(),
                model: "m".to_owned(),
                model_name: "M".to_owned(),
                reasoning_effort: None,
            }),
        });
        state.selected_model = state.sessions[0].model.clone();
        state.catalog = Some(ModelCatalog {
            default: state.selected_model.clone(),
            groups: vec![ModelGroup {
                provider: "p".to_owned(),
                provider_name: "P".to_owned(),
                models: vec![state.selected_model.clone().unwrap()],
            }],
            failures: Vec::new(),
        });
        state.rename_current("新标题");
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::RenameSession { title, .. }) if title == "新标题"
        ));
        state.on_event(NativeEvent::SessionRenamed {
            request_id: 1,
            session_id: "s-1".to_owned(),
            title: "新标题".to_owned(),
            result: Ok(json!({"title": "新标题"})),
        });
        assert_eq!(state.session_title, "新标题");
        assert!(state.take_receipt().is_some());

        state.set_reasoning_effort(Some("high"));
        assert_eq!(state.reasoning_effort.as_deref(), Some("high"));
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::SelectModel { choice, .. })
                if choice.reasoning_effort.as_deref() == Some("high")
        ));
        assert!(state.take_receipt().is_some());

        state.toggle_pin_current();
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::PinSession { pinned: true, .. })
        ));
        state.on_event(NativeEvent::SessionPinned {
            request_id: 2,
            session_id: "s-1".to_owned(),
            pinned: true,
            result: Ok(json!({})),
        });
        assert!(state.is_pinned("s-1"));
        assert!(state.take_receipt().is_some());

        state.archive_current();
        assert!(matches!(
            state.drain_commands().pop(),
            Some(NativeCommand::ArchiveSession { .. })
        ));
        state.on_event(NativeEvent::SessionArchived {
            request_id: 3,
            session_id: "s-1".to_owned(),
            result: Ok(json!({})),
        });
        assert!(state
            .workspaces
            .archived_session_ids
            .contains(&"s-1".to_owned()));
        assert!(state.current_session.is_none());
        assert!(state.take_receipt().is_some());

        state.on_event(NativeEvent::SessionForked {
            request_id: 4,
            source_id: "s-1".to_owned(),
            result: Ok(json!({"sessionId": "s-fork"})),
        });
        assert_eq!(state.current_session.as_deref(), Some("s-fork"));
        assert!(state.take_receipt().is_some());
    }

    #[test]
    fn append_error_entry_and_search_hits_redact_tokens_and_controls() {
        let redactor = SecretRedactor::new(Some("unit-secret".to_owned()));
        let mut state = NativeState::new(PathBuf::from("/tmp"), false, redactor.clone());
        state.append_error_entry(&UiError::Network(
            "boom unit-secret dsb_live_secret_token \u{1b}[31m".to_owned(),
        ));
        let entry = state.timeline.last().expect("error entry");
        assert!(!entry.text.contains("unit-secret"));
        assert!(!entry.text.contains("dsb_live_secret_token"));
        assert!(!entry.text.contains('\u{1b}'));
        let sessions = vec![SessionInfo {
            id: "s-1".to_owned(),
            title: "标题 unit-secret \u{7}".to_owned(),
            cwd: None,
            updated_at: 0,
            running: false,
            blank: false,
            origin: None,
            model: None,
        }];
        let hits = parse_search_hits(
            &json!({"items": [{"sessionId": "s-1", "snippet": "片段 dsb_live_secret_token unit-secret \u{7}"}]}),
            &sessions,
            &redactor,
        );
        assert_eq!(hits.len(), 1);
        assert!(!hits[0].session_title.contains("unit-secret"));
        assert!(!hits[0].session_title.contains('\u{7}'));
        assert!(!hits[0].snippet.contains("unit-secret"));
        assert!(!hits[0].snippet.contains("dsb_live_secret_token"));
        assert!(!hits[0].snippet.contains('\u{7}'));
    }
}

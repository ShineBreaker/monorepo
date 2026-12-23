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

pub type EntryId = u64;
const NATIVE_ENTRY_BASE: EntryId = 1_000_000_000;
const OLDER_PAGE_MESSAGES: u32 = 80;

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

#[derive(Clone, Debug)]
pub enum NativeModal {
    ModelPicker {
        selected: usize,
    },
    SessionPicker {
        selected: usize,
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
        tool_name: String,
        reason: Option<String>,
        selected_allow: bool,
    },
    Question {
        client_id: String,
        event_id: String,
        questions: Vec<QuestionItem>,
        index: usize,
        selected: usize,
        custom: Option<InputState>,
        answers: Vec<Value>,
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
    CancelSession {
        request_id: u64,
        session_id: String,
    },
    LoadPage {
        session_id: String,
        before_seq: u64,
        max_messages: u32,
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
    pub timeline_loading: bool,
    pub has_older: bool,
    pub oldest_seq: Option<u64>,
    pub running: bool,
    pub input: MultilineInput,
    pub scroll: ScrollState,
    pub modal: Option<NativeModal>,
    pub queued_modals: Vec<NativeModal>,
    pub notice: Option<String>,
    pub error: Option<UiError>,
    pub sidebar_scroll: usize,
    pub events_client_id: Option<String>,
    pub pending_commands: Vec<NativeCommand>,
    pending_prompt: Option<PendingPrompt>,
    pending_workspace_create: Option<(u64, PathBuf)>,
    pending_model_request: Option<(u64, ModelChoice)>,
    next_entry_id: EntryId,
    next_request_id: u64,
    seen_seqs: HashSet<u64>,
    streaming_attempts: HashMap<String, EntryId>,
    ask_workspace_on_load: bool,
    pub show_home: bool,
}

impl NativeState {
    pub fn new(active_dir: PathBuf, ask_workspace_on_load: bool) -> Self {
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
            timeline_loading: false,
            has_older: false,
            oldest_seq: None,
            running: false,
            input: MultilineInput::new(),
            scroll: default_scroll(),
            modal: None,
            queued_modals: Vec::new(),
            notice: None,
            error: None,
            sidebar_scroll: 0,
            events_client_id: None,
            pending_commands: Vec::new(),
            pending_prompt: None,
            pending_workspace_create: None,
            pending_model_request: None,
            next_entry_id: NATIVE_ENTRY_BASE,
            next_request_id: 1,
            seen_seqs: HashSet::new(),
            streaming_attempts: HashMap::new(),
            ask_workspace_on_load,
            show_home: true,
        }
    }

    pub fn drain_commands(&mut self) -> Vec<NativeCommand> {
        std::mem::take(&mut self.pending_commands)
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
            && self.pending_prompt.is_none()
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
        self.timeline_loading = false;
        self.has_older = false;
        self.oldest_seq = None;
        self.running = false;
        self.seen_seqs.clear();
        self.streaming_attempts.clear();
        self.input.clear();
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
            return;
        }
        let Some(session) = self.session_by_id(session_id).cloned() else {
            return;
        };
        self.current_session = Some(session.id.clone());
        self.session_title = session.title.clone();
        self.timeline.clear();
        self.timeline_loading = true;
        self.has_older = false;
        self.oldest_seq = None;
        self.running = session.running;
        self.seen_seqs.clear();
        self.streaming_attempts.clear();
        self.input.clear();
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
            self.selected_model = Some(match &self.catalog {
                Some(catalog) => catalog.resolve(model.clone()),
                None => model.clone(),
            });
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
        let resolved = catalog.resolve(choice);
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

    pub fn submit_prompt(&mut self) {
        if self.input.is_blank() || self.timeline_loading || self.pending_prompt.is_some() {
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
        });
        self.show_home = false;
        self.running = true;
        self.notice = None;
        let request_id = self.alloc_request_id();
        self.pending_prompt = Some(PendingPrompt {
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
            self.seen_seqs.clear();
            self.streaming_attempts.clear();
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
        self.pending_commands.push(NativeCommand::CancelSession {
            request_id,
            session_id,
        });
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
                                reasoning_effort: selected.reasoning_effort.clone(),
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
                if self
                    .pending_prompt
                    .as_ref()
                    .is_some_and(|pending| pending.request_id == request_id)
                {
                    self.pending_prompt = None;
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
                        self.pending_commands
                            .push(NativeCommand::OpenFollow { session_id });
                    }
                    self.pending_commands.push(NativeCommand::RefreshSessions);
                }
            }
            NativeEvent::PromptFailed { request_id, error } => {
                if self
                    .pending_prompt
                    .as_ref()
                    .is_some_and(|pending| pending.request_id == request_id)
                {
                    if let Some(pending) = self.pending_prompt.take() {
                        self.timeline
                            .retain(|entry| entry.id != pending.user_entry_id);
                        if self.timeline.is_empty() {
                            self.show_home = true;
                        }
                    }
                    self.running = false;
                    self.timeline_loading = false;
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
            NativeEvent::OperationSettled { request_id, result } => {
                if let Err(error) = result {
                    let _ = request_id;
                    self.append_error_entry(&error);
                }
            }
        }
    }

    fn append_error_entry(&mut self, error: &UiError) {
        let locale = i18n::active();
        let mut text = error.render_title(locale);
        if let Some(detail) = error.render_detail(locale, &SecretRedactor::none()) {
            text.push_str(": ");
            text.push_str(&detail);
        }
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
                        self.open_modal(NativeModal::Approval {
                            client_id,
                            event_id,
                            tool_name,
                            reason,
                            selected_allow: true,
                        });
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
                self.seen_seqs.clear();
                self.streaming_attempts.clear();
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
        let text = stream_text(attempt.get("stream"));
        let entry_id = self.alloc_entry_id();
        self.timeline.push(ChatEntry {
            id: entry_id,
            role: ChatRole::Assistant,
            text,
            source: EntrySource::LiveStream,
            streaming: true,
            time: None,
            seq: None,
            history_key: None,
        });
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
                let entry_id = self.alloc_entry_id();
                self.timeline.push(ChatEntry {
                    id: entry_id,
                    role: ChatRole::Assistant,
                    text: String::new(),
                    source: EntrySource::LiveStream,
                    streaming: true,
                    time: None,
                    seq: None,
                    history_key: None,
                });
                self.streaming_attempts.insert(attempt_id, entry_id);
                self.running = true;
            }
            "chunk" => {
                let Some(entry_id) = self.streaming_attempts.get(&attempt_id).copied() else {
                    return;
                };
                let Some(chunk) = frame.get("chunk") else {
                    return;
                };
                let chunk_type = chunk
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let text = match chunk_type {
                    "text-delta" => chunk.get("text").and_then(Value::as_str),
                    "block-end" => chunk
                        .pointer("/block/text")
                        .and_then(Value::as_str)
                        .filter(|_| false),
                    _ => None,
                };
                if let Some(text) = text {
                    if let Some(entry) = self.timeline.iter_mut().find(|entry| entry.id == entry_id)
                    {
                        entry.text.push_str(text);
                    }
                }
            }
            "end" => {
                self.streaming_attempts.remove(&attempt_id);
                let abandoned = frame
                    .pointer("/outcome/kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind == "abandoned");
                if abandoned {
                    self.timeline.retain(|entry| !entry.streaming);
                    self.running = false;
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
        match kind {
            "user/message" => {
                let text = content_text(data.get("content"));
                if text.trim().is_empty() {
                    return;
                }
                if let Some(entry) = self.timeline.iter_mut().find(|entry| {
                    entry.role == ChatRole::User
                        && entry.source == EntrySource::LiveUser
                        && entry.seq.is_none()
                        && entry.text == text
                }) {
                    entry.seq = seq;
                } else {
                    let id = self.alloc_entry_id();
                    self.timeline.push(ChatEntry {
                        id,
                        role: ChatRole::User,
                        text,
                        source: if live {
                            EntrySource::LiveUser
                        } else {
                            EntrySource::History
                        },
                        streaming: false,
                        time,
                        seq,
                        history_key: None,
                    });
                }
            }
            "assistant/message" => {
                let text = content_text(data.pointer("/message/content"));
                self.timeline.retain(|entry| !entry.streaming);
                self.streaming_attempts.clear();
                if !text.trim().is_empty() {
                    let id = self.alloc_entry_id();
                    self.timeline.push(ChatEntry {
                        id,
                        role: ChatRole::Assistant,
                        text,
                        source: if live {
                            EntrySource::LiveStream
                        } else {
                            EntrySource::History
                        },
                        streaming: false,
                        time,
                        seq,
                        history_key: None,
                    });
                }
            }
            "assistant/attempt" => {
                self.timeline.retain(|entry| !entry.streaming);
                self.streaming_attempts.clear();
            }
            "tool/call" => {
                let name = data.get("name").and_then(Value::as_str).unwrap_or_default();
                let arguments = data.get("arguments").and_then(Value::as_str).unwrap_or("");
                let snippet = truncate_display(arguments.trim(), 120);
                let text = if snippet.is_empty() {
                    i18n::t_args("tui.native.tool_call", &[("name", name)])
                } else {
                    i18n::t_args(
                        "tui.native.tool_call_detail",
                        &[("name", name), ("detail", snippet.as_str())],
                    )
                };
                let id = self.alloc_entry_id();
                self.timeline.push(ChatEntry {
                    id,
                    role: ChatRole::System,
                    text,
                    source: EntrySource::System,
                    streaming: false,
                    time,
                    seq,
                    history_key: None,
                });
            }
            "tool/result" => {
                let text = content_text(data.pointer("/message/content"));
                let cleaned = truncate_display(text.trim(), 240);
                if !cleaned.is_empty() {
                    let id = self.alloc_entry_id();
                    self.timeline.push(ChatEntry {
                        id,
                        role: if data
                            .pointer("/message/isError")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            ChatRole::Error
                        } else {
                            ChatRole::System
                        },
                        text: cleaned,
                        source: EntrySource::System,
                        streaming: false,
                        time,
                        seq,
                        history_key: None,
                    });
                }
            }
            "turn/end" => {
                self.running = false;
                self.timeline.retain(|entry| !entry.streaming);
                self.streaming_attempts.clear();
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
        let saved_seen = std::mem::take(&mut self.seen_seqs);
        let saved_attempts = std::mem::take(&mut self.streaming_attempts);
        for event in records {
            if let Some(seq) = event.get("seq").and_then(Value::as_u64) {
                self.seen_seqs.insert(seq);
            }
            self.apply_session_event(&event, false);
        }
        let older_timeline = std::mem::take(&mut self.timeline);
        self.timeline = older_timeline;
        self.timeline.extend(saved_timeline);
        self.seen_seqs = saved_seen;
        for (key, value) in saved_attempts {
            self.streaming_attempts.insert(key, value);
        }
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
        let Some(NativeModal::Approval {
            client_id,
            event_id,
            ..
        }) = self.modal.take()
        else {
            return;
        };
        let request_id = self.alloc_request_id();
        let outcome = if allow { "allowed-once" } else { "rejected" };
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
        }) = self.modal.take()
        else {
            return;
        };
        let Some(question) = questions.get(index).cloned() else {
            return;
        };
        let submitted = submit_text.as_deref();
        let (answer_item, next_custom) = if let Some(text) = submitted {
            (
                json!({ "id": question.id, "selected": [], "custom": text }),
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

fn truncate_display(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut result: String = text.chars().take(max_chars).collect();
        result.push('…');
        result
    }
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
        let mut state = NativeState::new(PathBuf::from("/tmp/project"), false);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/new-place"), true);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/project"), false);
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
    fn approvals_and_questions_flow_to_answer_events() {
        let mut state = NativeState::new(PathBuf::from("/tmp/project"), false);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/new-project"), true);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false);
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
        let mut state = NativeState::new(PathBuf::from("/tmp/proj"), false);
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
}

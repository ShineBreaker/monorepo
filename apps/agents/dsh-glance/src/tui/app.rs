//! TUI 纯状态机：连接、bot 选择、会话时间线、run 生命周期、审批/提问 modal 与 OSC 信号。

use super::bridge::{BridgeCommand, BridgeEvent, ConnectionPhase, HISTORY_PAGE_LIMIT};
use super::commands::{BuiltinCommand, PickerRow};
use super::error::{SecretRedactor, UiError};
use super::files::scan_workspace_files;
use super::fuzzy::fuzzy_match;
use super::input::{key_to_input_request, InputState, MultilineInput};
use super::native::{
    NativeApprovalChoice, NativeCommand, NativeConnection, NativeEvent, NativeModal, NativeState,
};
use super::osc7501::{BlockedInfo, BlockedKind, LiveRound, OscTracker, StatusSignals};
use super::render::EntryRenderCache;
use super::theme::{self, ThemeMode};
use crate::ds_bot::{
    ApprovalChoice, BotSummary, DsBotApiError, DsBotHealth, HistoryCursor, HistoryItem,
    HistoryResponse, PendingAction, PendingKind, PendingOption, RespondAnswer, RunError, RunEvent,
    RunOutput, RunStatus, RunView,
};
use crate::i18n::{self, LocalizedMessage};
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub type EntryId = u64;
pub type SessionRow = (String, String, bool, bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMode {
    Workspace,
    Bot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClickAction {
    SwitchMode,
    ToggleSidebar,
    BotSelect(usize),
    NativeNewSession,
    NativeWorkspace(String),
    NativeSession(String),
    NativeToggleEntry(EntryId),
    OpenDirectory,
    OpenModelPicker,
    OpenSessionPicker,
    PromptFocus,
    PromptCaret { line: usize, col: u16, width: u16 },
    ModalChoice(usize),
    PaletteChoice(usize),
    CompletionChoice(usize),
    ModalAddWorkspace(bool),
    ModalApproval(bool),
    NativeApprovalChoice(NativeApprovalChoice),
    ModalConfirm,
    ModalCancel,
    SidebarBackdrop,
    DismissOverlay,
}

#[derive(Clone, Debug)]
pub struct HitRegion {
    pub rect: Rect,
    pub action: ClickAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionState {
    Connecting {
        attempt: u32,
    },
    Retrying {
        attempt: u32,
        max: u32,
        delay_ms: u64,
    },
    Connected,
    Failed(UiError),
    ConfigError(UiError),
}

impl ConnectionState {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotRowStatus {
    Unknown,
    Idle,
    Working,
    WaitingApproval,
    WaitingQuestion,
    WaitingExternal,
    Done,
    Error,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BotRow {
    pub summary: BotSummary,
    pub display_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatRole {
    User,
    Assistant,
    System,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntrySource {
    History,
    LiveUser,
    LiveStream,
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatEntry {
    pub id: EntryId,
    pub role: ChatRole,
    pub text: String,
    pub source: EntrySource,
    pub streaming: bool,
    pub time: Option<serde_json::Value>,
    pub seq: Option<u64>,
    /// 历史页生成时定型的去重键（含 part 作用域、seq、角色、清理后文本、time 与页内序号）；非历史条目为 None。
    pub(crate) history_key: Option<HistoryKey>,
    /// 单调递增的渲染修订号：创建、追加与最终替换文本时递增，渲染缓存键不再哈希全文。
    pub revision: u64,
}

impl ChatEntry {
    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConversationState {
    pub timeline: Vec<ChatEntry>,
    pub history_cursor: Option<HistoryCursor>,
    pub history_initial_loading: bool,
    pub history_initial_done: bool,
    pub history_earlier_loading: bool,
    pub history_error: Option<UiError>,
    pub history_loaded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunPhase {
    Starting,
    Streaming,
    WaitingHuman,
    Resuming,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActiveRun {
    pub request_id: u64,
    pub epoch: u64,
    pub bot_id: String,
    pub run_id: Option<String>,
    pub phase: RunPhase,
    pub pending: Option<PendingAction>,
    pub last_event_id: Option<String>,
    pub last_seq: Option<u64>,
    pub user_entry_id: EntryId,
    pub assistant_entry_id: EntryId,
    pub cancel_requested: bool,
    pub cancel_request_id: Option<u64>,
    pub respond_request_id: Option<u64>,
    pub respond_submitting: bool,
    pub interrupt: Option<UiError>,
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RoundOutcome {
    Completed,
    Failed { msg: Option<String> },
    Stopped,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    NotApiAnswerable,
    Secret,
    BrowserHold,
    View,
}

#[derive(Clone, Debug)]
pub enum ModalState {
    Approval {
        action: PendingAction,
        selected: ApprovalChoice,
        submitting: bool,
        error: Option<UiError>,
    },
    Question {
        action: PendingAction,
        selected: usize,
        options: Vec<PendingOption>,
        submitting: bool,
        error: Option<UiError>,
    },
    QuestionCustom {
        action: PendingAction,
        input: InputState,
        submitting: bool,
        error: Option<UiError>,
    },
    Unavailable {
        action: PendingAction,
        reason: UnavailableReason,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSetting {
    Auto,
    Dark,
    Light,
}

impl ThemeSetting {
    pub fn resolve(self) -> ThemeMode {
        match self {
            Self::Auto => theme::current_mode(),
            Self::Dark => ThemeMode::Dark,
            Self::Light => ThemeMode::Light,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Auto,
            Self::Auto => Self::Dark,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CommandPaletteState {
    pub query: InputState,
    pub selected: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Slash,
    File,
}

#[derive(Clone, Debug)]
pub struct CompletionState {
    pub kind: CompletionKind,
    pub selected: usize,
    key: String,
    rows: Vec<PickerRow>,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub expires_at: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMention {
    pub start: usize,
    pub replace_end: usize,
    pub query: String,
    pub suffix: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    BotNotFound { wanted: String },
    ConfigMissingFallback,
    Message(String),
}

#[derive(Clone, Debug, Default)]
pub struct ScrollState {
    pub follow: bool,
    pub scroll_back: usize,
    pub max_scroll: usize,
    pub viewport_lines: usize,
    pub new_content: bool,
}

impl ScrollState {
    fn new() -> Self {
        Self {
            follow: true,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitReason {
    Normal,
    StartupError,
    Interrupted,
    Terminated,
}

impl QuitReason {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::StartupError => 1,
            Self::Interrupted => 130,
            Self::Terminated => 143,
        }
    }
}

pub struct AppInit {
    pub preferred_bot_id: String,
    pub config_missing: bool,
    pub redactor: SecretRedactor,
    pub osc_enabled: bool,
    pub endpoint_display: Option<String>,
    pub config_error: Option<UiError>,
}

pub struct App {
    pub connection: ConnectionState,
    pub endpoint_display: Option<String>,
    pub bots: Vec<BotRow>,
    pub selected_bot: Option<usize>,
    pub conversation: ConversationState,
    pub active_run: Option<ActiveRun>,
    pub round_outcome: Option<RoundOutcome>,
    pub modal: Option<ModalState>,
    pub input: MultilineInput,
    pub notice: Option<Notice>,
    pub help_open: bool,
    pub help_scroll: usize,
    pub help_max_scroll: usize,
    pub help_viewport: usize,
    pub scroll: ScrollState,
    pub osc: OscTracker,
    pub pending_commands: Vec<BridgeCommand>,
    pub pending_osc: Vec<String>,
    pub next_entry_id: u64,
    pub next_request_id: u64,
    pub epoch: u64,
    pub quit: Option<QuitReason>,
    ctrl_c_cancel_requested: bool,
    pub redactor: SecretRedactor,
    pub osc_enabled: bool,
    pub config_missing: bool,
    pub preferred_bot_id: String,
    pub catalog_request_id: Option<u64>,
    pub catalog_loading: bool,
    pub catalog_loaded: bool,
    pub health: Option<DsBotHealth>,
    pub no_color: bool,
    /// 会话条目的 Markdown 渲染缓存（见 `render::EntryRenderCache`），只影响绘制、不参与状态机语义。
    pub render_cache: EntryRenderCache,
    pub viewport: (u16, u16),
    pub sidebar_hidden: bool,
    pub sidebar_overlay: bool,
    pub mode: ChatMode,
    pub native: NativeState,
    pub hit_regions: Vec<HitRegion>,
    pub sidebar_rect: Rect,
    pub command_palette: Option<CommandPaletteState>,
    pub completion: Option<CompletionState>,
    completion_dismissed: Option<String>,
    pub toast: Option<Toast>,
    pub leader_active: bool,
    pub theme_setting: ThemeSetting,
    pub spin_tick: u64,
    last_escape: Option<Instant>,
    external_editor_requested: bool,
    pub pending_terminal_osc: Vec<String>,
    /// 最近一次同步给终端的 OSC 11 背景 RGB；变化时才重发，退出或挂起时由 OSC 111 复原。
    last_terminal_bg: Option<(u8, u8, u8)>,
    deferred_selection: Option<DeferredSelection>,
}

#[derive(Clone, Debug)]
struct DeferredSelection {
    target_bot_id: Option<String>,
    stale_bot_id: Option<String>,
}

impl App {
    pub fn new(init: AppInit) -> Self {
        let config_error = init.config_error;
        let redactor = init.redactor;
        let native_redactor = redactor.clone();
        let endpoint_display = init
            .endpoint_display
            .map(|endpoint| sanitize_endpoint_display(&redactor, &endpoint));
        let mut app = Self {
            connection: match &config_error {
                Some(error) => ConnectionState::ConfigError(error.clone()),
                None => ConnectionState::Connecting { attempt: 0 },
            },
            endpoint_display,
            bots: Vec::new(),
            selected_bot: None,
            conversation: ConversationState::default(),
            active_run: None,
            round_outcome: None,
            modal: None,
            input: MultilineInput::new(),
            notice: None,
            help_open: false,
            help_scroll: 0,
            help_max_scroll: 0,
            help_viewport: 0,
            scroll: ScrollState::new(),
            osc: OscTracker::new(),
            pending_commands: Vec::new(),
            pending_osc: Vec::new(),
            next_entry_id: 0,
            next_request_id: 0,
            epoch: 0,
            quit: None,
            ctrl_c_cancel_requested: false,
            redactor,
            osc_enabled: init.osc_enabled,
            config_missing: init.config_missing,
            preferred_bot_id: init.preferred_bot_id,
            catalog_request_id: None,
            catalog_loading: false,
            catalog_loaded: false,
            health: None,
            no_color: false,
            render_cache: EntryRenderCache::default(),
            viewport: (80, 24),
            sidebar_hidden: false,
            sidebar_overlay: false,
            mode: ChatMode::Bot,
            native: NativeState::new(PathBuf::from("."), false, native_redactor),
            hit_regions: Vec::new(),
            sidebar_rect: Rect::default(),
            command_palette: None,
            completion: None,
            completion_dismissed: None,
            toast: None,
            leader_active: false,
            theme_setting: ThemeSetting::Auto,
            spin_tick: 0,
            last_escape: None,
            external_editor_requested: false,
            pending_terminal_osc: Vec::new(),
            last_terminal_bg: None,
            deferred_selection: None,
        };
        if config_error.is_some() {
            return app;
        }
        if let Some(sequence) = app.osc.switch_bot(None, None) {
            app.pending_osc.push(sequence);
        }
        if app.config_missing {
            app.notice = Some(Notice::ConfigMissingFallback);
        }
        app.request_catalog_refresh();
        app
    }

    pub fn drain_commands(&mut self) -> Vec<BridgeCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    pub fn drain_osc(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_osc)
    }

    pub fn take_quit(&mut self) -> Option<QuitReason> {
        self.quit.take()
    }

    pub fn drain_terminal_osc(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_terminal_osc)
    }

    /// 同步终端窗口原生背景色（OSC 11），让终端格网外的不足一行/一列余白与 TUI 底色一致，
    /// 避免浅色主题终端在侧栏展开或分屏时底部露出白色留白条。`NO_COLOR` 下不发颜色序列。
    pub fn sync_terminal_background(&mut self, bg: ratatui::style::Color) {
        if self.no_color {
            return;
        }
        let ratatui::style::Color::Rgb(r, g, b) = bg else {
            return;
        };
        if self.last_terminal_bg == Some((r, g, b)) {
            return;
        }
        self.last_terminal_bg = Some((r, g, b));
        self.pending_terminal_osc
            .push(format!("\x1b]11;#{r:02x}{g:02x}{b:02x}\x1b\\"));
    }

    /// 外部编辑器返回并恢复终端后强制重新同步一次 OSC 11 背景色。
    pub fn reset_terminal_bg_cache(&mut self) {
        self.last_terminal_bg = None;
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if self
            .toast
            .as_ref()
            .is_some_and(|toast| now >= toast.expires_at)
        {
            self.toast = None;
            return true;
        }
        false
    }

    pub fn set_toast(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.trim().is_empty() {
            self.toast = Some(Toast {
                text,
                expires_at: Instant::now() + Duration::from_millis(2500),
            });
        }
    }

    fn flush_receipt(&mut self) {
        if let Some(receipt) = self.native.take_receipt() {
            self.set_toast(receipt);
        }
    }

    pub fn in_config_error(&self) -> bool {
        matches!(self.connection, ConnectionState::ConfigError(_))
            || matches!(
                &self.native.connection,
                NativeConnection::Failed(UiError::Config(_))
            )
    }

    pub fn file_mention_at(value: &str, cursor: usize) -> Option<FileMention> {
        let cursor = cursor.min(value.len());
        if !value.is_char_boundary(cursor) {
            return None;
        }
        let head = &value[..cursor];
        let start = head.rfind('@')?;
        if start > 0 {
            let previous = head[..start].chars().next_back()?;
            if !previous.is_whitespace() {
                return None;
            }
        }
        let token = &head[start + 1..];
        if token.chars().any(char::is_whitespace) {
            return None;
        }
        let (query, suffix) = match token.find('#') {
            Some(index) => (&token[..index], &token[index..]),
            None => (token, ""),
        };
        Some(FileMention {
            start,
            replace_end: start + 1 + query.len(),
            query: query.to_owned(),
            suffix: suffix.to_owned(),
        })
    }

    fn active_input_parts(&self) -> (String, usize) {
        match self.mode {
            ChatMode::Workspace => (
                self.native.input.value().to_owned(),
                self.native.input.cursor(),
            ),
            ChatMode::Bot => (self.input.value().to_owned(), self.input.cursor()),
        }
    }

    fn active_input_is_disabled(&self) -> bool {
        match self.mode {
            ChatMode::Workspace => self.native.modal.is_some() || self.help_open,
            ChatMode::Bot => self.modal.is_some() || self.help_open,
        }
    }

    fn completion_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.native.active_dir.hash(&mut hasher);
        for command in &self.native.commands {
            command.name.hash(&mut hasher);
            command.description.hash(&mut hasher);
            command.input_hint.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn sync_completion(&mut self) {
        if self.in_config_error()
            || self.command_palette.is_some()
            || self.active_input_is_disabled()
        {
            self.completion = None;
            self.completion_dismissed = None;
            return;
        }
        let (value, cursor) = self.active_input_parts();
        let fingerprint = self.completion_fingerprint();
        let slash = value
            .strip_prefix('/')
            .filter(|rest| !rest.chars().any(char::is_whitespace));
        let (kind, key) = if let Some(rest) = slash {
            (CompletionKind::Slash, format!("slash:{rest}:{fingerprint}"))
        } else if self.mode == ChatMode::Workspace {
            match Self::file_mention_at(&value, cursor) {
                Some(mention) => (
                    CompletionKind::File,
                    format!(
                        "file:{}:{}:{}:{fingerprint}",
                        mention.start, mention.query, mention.suffix
                    ),
                ),
                None => {
                    self.completion = None;
                    self.completion_dismissed = None;
                    return;
                }
            }
        } else {
            self.completion = None;
            self.completion_dismissed = None;
            return;
        };
        if self.completion_dismissed.as_deref() == Some(key.as_str()) {
            self.completion = None;
            return;
        }
        self.completion_dismissed = None;
        let previous = self.completion.take();
        let (keep_selection, cached_rows) = match previous {
            Some(state) if state.kind == kind && state.key == key => {
                (state.selected, Some(state.rows))
            }
            _ => (0, None),
        };
        let rows = cached_rows.unwrap_or_else(|| self.completion_rows_for(kind, &value, cursor));
        self.completion = Some(CompletionState {
            kind,
            selected: keep_selection,
            key,
            rows,
        });
    }

    pub fn completion_rows(&self) -> Vec<PickerRow> {
        self.completion
            .as_ref()
            .map(|state| state.rows.clone())
            .unwrap_or_default()
    }

    fn completion_rows_for(
        &self,
        kind: CompletionKind,
        value: &str,
        cursor: usize,
    ) -> Vec<PickerRow> {
        match kind {
            CompletionKind::Slash => {
                let query = value.strip_prefix('/').unwrap_or("");
                let mut scored: Vec<(i32, usize, PickerRow)> = BuiltinCommand::ALL
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, command)| {
                        let name = command.name();
                        let description = command.description();
                        let score = fuzzy_match(query, name)
                            .map(|score| score + 20)
                            .or_else(|| fuzzy_match(query, &description))?;
                        Some((score, index, command.slash_row()))
                    })
                    .collect();
                scored
                    .sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
                let mut rows: Vec<PickerRow> = scored.into_iter().map(|(_, _, row)| row).collect();
                if self.mode == ChatMode::Workspace {
                    let mut dsh: Vec<(i32, usize, PickerRow)> = self
                        .native
                        .commands
                        .iter()
                        .enumerate()
                        .filter(|(_, command)| BuiltinCommand::from_name(&command.name).is_none())
                        .filter_map(|(index, command)| {
                            let description =
                                sanitize_single_line(&self.redactor.redact(&command.description));
                            let score = fuzzy_match(query, &command.name)
                                .map(|score| score + 15)
                                .or_else(|| fuzzy_match(query, &description))?;
                            Some((
                                score,
                                index,
                                PickerRow {
                                    label: format!(
                                        "/{}",
                                        sanitize_single_line(&self.redactor.redact(&command.name))
                                    ),
                                    detail: description,
                                    badge: command
                                        .input_hint
                                        .as_deref()
                                        .map(|hint| {
                                            sanitize_single_line(&self.redactor.redact(hint))
                                        })
                                        .unwrap_or_default(),
                                    value: command.name.clone(),
                                    command: None,
                                },
                            ))
                        })
                        .collect();
                    dsh.sort_by(|left, right| {
                        right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1))
                    });
                    rows.extend(dsh.into_iter().map(|(_, _, row)| row));
                }
                rows
            }
            CompletionKind::File => {
                let Some(mention) = Self::file_mention_at(value, cursor) else {
                    return Vec::new();
                };
                let files = scan_workspace_files(&self.native.active_dir, 5000);
                let mut scored: Vec<(i32, &str)> = files
                    .iter()
                    .filter_map(|path| {
                        let score = if mention.query.is_empty() {
                            Some(0)
                        } else {
                            fuzzy_match(&mention.query, path)
                        }?;
                        Some((score, path.as_str()))
                    })
                    .collect();
                scored
                    .sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(right.1)));
                scored
                    .into_iter()
                    .take(50)
                    .map(|(_, path)| PickerRow {
                        label: path.to_owned(),
                        detail: String::new(),
                        badge: String::new(),
                        value: path.to_owned(),
                        command: None,
                    })
                    .collect()
            }
        }
    }

    fn apply_completion(&mut self, index: usize, execute: bool) {
        let Some(kind) = self.completion.as_ref().map(|state| state.kind) else {
            return;
        };
        let rows = self.completion_rows();
        let Some(row) = rows.get(index).cloned() else {
            return;
        };
        match kind {
            CompletionKind::Slash => {
                if execute {
                    match self.mode {
                        ChatMode::Workspace => self.native.input.clear(),
                        ChatMode::Bot => self.input.clear(),
                    }
                    if let Some(command) = row.command {
                        self.execute_builtin(command, None);
                    } else if self.mode == ChatMode::Workspace {
                        self.native.execute_command(format!("/{}", row.value));
                    }
                } else {
                    let text = format!("/{} ", row.value);
                    match self.mode {
                        ChatMode::Workspace => self.native.input.set_value(text),
                        ChatMode::Bot => self.input.set_value(text),
                    }
                }
            }
            CompletionKind::File => {
                let (value, cursor) = self.active_input_parts();
                let Some(mention) = Self::file_mention_at(&value, cursor) else {
                    return;
                };
                let before = &value[..mention.start];
                let after = &value[mention.replace_end..];
                let (replacement, new_cursor) = if !mention.suffix.is_empty() {
                    let cursor = before.len() + 1 + row.value.len() + mention.suffix.len();
                    (format!("{before}@{}{after}", row.value), cursor)
                } else {
                    let spacer = if after
                        .chars()
                        .next()
                        .is_none_or(|character| !character.is_whitespace())
                    {
                        " "
                    } else {
                        ""
                    };
                    let cursor = before.len() + 1 + row.value.len() + spacer.len();
                    (format!("{before}@{}{spacer}{after}", row.value), cursor)
                };
                self.native
                    .input
                    .set_value_with_cursor(replacement, new_cursor);
            }
        }
        self.sync_completion();
        self.native.maybe_prepare_commands();
    }

    pub fn handle_completion_key(&mut self, key: &KeyEvent) -> bool {
        let (state_key, selected_state, count) = match self.completion.as_ref() {
            Some(state) => (state.key.clone(), state.selected, state.rows.len()),
            None => return false,
        };
        match key.code {
            KeyCode::Esc => {
                self.completion_dismissed = Some(state_key);
                self.completion = None;
                true
            }
            KeyCode::Up if count == 0 => false,
            KeyCode::Up => {
                let selected = if selected_state == 0 {
                    count - 1
                } else {
                    (selected_state - 1).min(count - 1)
                };
                if let Some(slot) = self.completion.as_mut() {
                    slot.selected = selected;
                }
                true
            }
            KeyCode::Down if count == 0 => false,
            KeyCode::Down => {
                let selected = (selected_state + 1) % count;
                if let Some(slot) = self.completion.as_mut() {
                    slot.selected = selected;
                }
                true
            }
            KeyCode::Tab if count == 0 => false,
            KeyCode::Tab => {
                let selected = selected_state.min(count.saturating_sub(1));
                self.apply_completion(selected, false);
                true
            }
            KeyCode::Enter
                if !key.modifiers.intersects(
                    KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT,
                ) =>
            {
                let selected = selected_state.min(count.saturating_sub(1));
                if count > 0 {
                    self.apply_completion(selected, true);
                    true
                } else {
                    self.completion = None;
                    false
                }
            }
            _ => false,
        }
    }

    pub fn toggle_command_palette(&mut self) {
        if self.in_config_error() {
            return;
        }
        if self.command_palette.is_some() {
            self.command_palette = None;
            return;
        }
        self.completion = None;
        self.command_palette = Some(CommandPaletteState {
            query: InputState::new(),
            selected: 0,
        });
    }

    pub fn command_palette_rows(&self) -> Vec<PickerRow> {
        let query = self
            .command_palette
            .as_ref()
            .map(|palette| palette.query.value().to_owned())
            .unwrap_or_default();
        super::commands::palette_rows(&query)
    }

    pub fn handle_palette_key(&mut self, key: KeyEvent) -> bool {
        let Some(mut palette) = self.command_palette.clone() else {
            return false;
        };
        let rows = self.command_palette_rows();
        let count = rows.len();
        match key.code {
            KeyCode::Esc => {
                self.command_palette = None;
            }
            KeyCode::Up => {
                if count > 0 {
                    palette.selected = if palette.selected == 0 {
                        count - 1
                    } else {
                        (palette.selected - 1).min(count - 1)
                    };
                }
                self.command_palette = Some(palette);
            }
            KeyCode::Down => {
                if count > 0 {
                    palette.selected = (palette.selected + 1) % count;
                }
                self.command_palette = Some(palette);
            }
            KeyCode::Enter
                if !key.modifiers.intersects(
                    KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT,
                ) =>
            {
                let selected = palette.selected.min(count.saturating_sub(1));
                self.command_palette = None;
                if let Some(command) = rows.get(selected).and_then(|row| row.command) {
                    self.execute_builtin(command, None);
                }
            }
            _ => {
                let previous = palette.query.value().to_owned();
                if key_to_input_request(&key).is_some() {
                    let _ = palette.query.handle_key(&key);
                }
                if palette.query.value() != previous {
                    palette.selected = 0;
                }
                self.command_palette = Some(palette);
            }
        }
        true
    }

    pub fn handle_leader_key(&mut self, key: KeyEvent) {
        self.leader_active = false;
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('x') {
            self.cancel_active_generation();
            return;
        }
        if key.code == KeyCode::Esc {
            return;
        }
        let KeyCode::Char(character) = key.code else {
            return;
        };
        let command = match character {
            'n' => Some((BuiltinCommand::New, None)),
            'l' => Some((BuiltinCommand::Sessions, None)),
            's' => Some((BuiltinCommand::Search, None)),
            'm' => Some((BuiltinCommand::Model, None)),
            't' => Some((BuiltinCommand::Effort, None)),
            'd' => Some((BuiltinCommand::Details, None)),
            'f' => Some((BuiltinCommand::Fork, None)),
            'r' => Some((BuiltinCommand::Rename, None)),
            'a' => Some((BuiltinCommand::Archive, None)),
            'p' => Some((BuiltinCommand::Pin, None)),
            'c' => Some((BuiltinCommand::Copy, None)),
            'x' => Some((BuiltinCommand::Export, None)),
            'e' => Some((BuiltinCommand::Editor, None)),
            'b' => Some((BuiltinCommand::Sidebar, None)),
            'q' => Some((BuiltinCommand::Quit, None)),
            _ => None,
        };
        if let Some((command, argument)) = command {
            self.execute_builtin(command, argument);
        }
    }

    fn cancel_active_generation(&mut self) {
        match self.mode {
            ChatMode::Workspace => {
                if self.native.running {
                    self.native.request_cancel();
                    self.native.notice = Some(i18n::t("tui.notice.ctrl_c_stop"));
                    self.set_toast(i18n::t("tui.toast.cancelling"));
                }
            }
            ChatMode::Bot => {
                if self.active_run.is_some() {
                    self.cancel_run();
                    self.set_notice_message(i18n::t("tui.notice.ctrl_c_stop"));
                    self.set_toast(i18n::t("tui.toast.cancelling"));
                }
            }
        }
    }

    pub fn execute_builtin(&mut self, command: BuiltinCommand, argument: Option<&str>) {
        let argument = argument.map(str::trim).filter(|value| !value.is_empty());
        match command {
            BuiltinCommand::New => match self.mode {
                ChatMode::Workspace => {
                    self.native.input.clear();
                    self.native.start_new_session();
                }
                ChatMode::Bot => self.set_toast(i18n::t("tui.notice.workspace_only")),
            },
            BuiltinCommand::Clear => match self.mode {
                ChatMode::Workspace => {
                    self.native.input.clear();
                    self.native.start_new_session();
                }
                ChatMode::Bot => self.input.clear(),
            },
            BuiltinCommand::Sessions | BuiltinCommand::Resume => {
                if self.mode == ChatMode::Workspace {
                    self.native.input.clear();
                    self.open_native_session_picker();
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Search => {
                if self.mode == ChatMode::Workspace {
                    self.native.input.clear();
                    self.open_native_search(argument);
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Rename => {
                if self.mode == ChatMode::Workspace {
                    if let Some(title) = argument {
                        self.native.input.clear();
                        self.native.rename_current(title);
                    } else {
                        self.native.input.clear();
                        self.open_native_rename_modal();
                    }
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Fork => {
                self.run_workspace_action(true, |app| app.native.fork_current())
            }
            BuiltinCommand::Archive => {
                self.run_workspace_action(true, |app| app.native.archive_current())
            }
            BuiltinCommand::Pin => {
                self.run_workspace_action(true, |app| app.native.toggle_pin_current())
            }
            BuiltinCommand::Models | BuiltinCommand::Model => {
                if self.mode == ChatMode::Workspace {
                    self.native.input.clear();
                    self.open_native_model_picker();
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Effort => {
                if self.mode == ChatMode::Workspace {
                    if let Some(effort) = argument {
                        self.native.input.clear();
                        self.native.set_reasoning_effort(Some(effort));
                    } else {
                        self.native.input.clear();
                        self.open_native_effort_picker();
                    }
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Copy => self.copy_last_assistant(),
            BuiltinCommand::Export => self.export_conversation(),
            BuiltinCommand::Editor => {
                if !self.active_input_is_disabled() {
                    self.external_editor_requested = true;
                }
            }
            BuiltinCommand::Details => {
                if self.mode == ChatMode::Workspace {
                    let expanded = self.native.toggle_all_details();
                    self.set_toast(if expanded {
                        i18n::t("tui.toast.details_expanded")
                    } else {
                        i18n::t("tui.toast.details_collapsed")
                    });
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Open => {
                if self.mode == ChatMode::Workspace {
                    self.native.input.clear();
                    if let Some(path) = argument {
                        let expanded = super::native::expand_home(path);
                        let resolved = if expanded.is_absolute() {
                            expanded
                        } else {
                            self.native.active_dir.join(expanded)
                        };
                        self.native
                            .request_open_directory(super::native::normalize_directory(&resolved));
                    } else {
                        self.open_native_directory_modal();
                    }
                } else {
                    self.set_toast(i18n::t("tui.notice.workspace_only"));
                }
            }
            BuiltinCommand::Sidebar => {
                match self.mode {
                    ChatMode::Workspace => self.native.input.clear(),
                    ChatMode::Bot => self.input.clear(),
                }
                self.toggle_sidebar();
            }
            BuiltinCommand::Theme => {
                let setting = match argument {
                    Some(value) => match ThemeSetting::parse(value) {
                        Some(setting) => setting,
                        None => {
                            self.set_toast(i18n::t("tui.toast.theme_invalid"));
                            return;
                        }
                    },
                    None => self.theme_setting.next(),
                };
                self.theme_setting = setting;
                let label = match setting {
                    ThemeSetting::Auto => i18n::t("tui.theme.auto"),
                    ThemeSetting::Dark => i18n::t("tui.theme.dark"),
                    ThemeSetting::Light => i18n::t("tui.theme.light"),
                };
                self.set_toast(i18n::t_args(
                    "tui.toast.theme_set",
                    &[("mode", label.as_str())],
                ));
            }
            BuiltinCommand::Mode => self.toggle_mode(),
            BuiltinCommand::Help => {
                match self.mode {
                    ChatMode::Workspace => self.native.input.clear(),
                    ChatMode::Bot => self.input.clear(),
                }
                self.help_open = true;
                self.help_scroll = 0;
                self.help_max_scroll = 0;
            }
            BuiltinCommand::Quit => match self.mode {
                ChatMode::Workspace => {
                    if self.native.modal.is_none() && !self.native.running {
                        self.quit = Some(QuitReason::Normal);
                    } else {
                        self.native.notice = Some(i18n::t("tui.notice.quit_blocked"));
                    }
                }
                ChatMode::Bot => {
                    if self.modal.is_none() && self.active_run.is_none() {
                        self.quit = Some(QuitReason::Normal);
                    } else {
                        self.set_notice_message(i18n::t("tui.notice.quit_blocked"));
                    }
                }
            },
        }
        self.sync_completion();
        self.native.maybe_prepare_commands();
    }

    fn run_workspace_action(&mut self, available: bool, action: impl FnOnce(&mut Self)) {
        if self.mode == ChatMode::Workspace && available {
            self.native.input.clear();
            action(self);
        } else if self.mode != ChatMode::Workspace {
            self.set_toast(i18n::t("tui.notice.workspace_only"));
        }
    }

    fn dispatch_slash_command(&mut self) -> bool {
        let raw = match self.mode {
            ChatMode::Workspace => self.native.input.value().trim().to_owned(),
            ChatMode::Bot => self.input.value().trim().to_owned(),
        };
        let Some((name, arguments)) = parse_slash_command(&raw) else {
            return false;
        };
        if let Some(command) = BuiltinCommand::from_name(name) {
            match self.mode {
                ChatMode::Workspace => self.native.input.clear(),
                ChatMode::Bot => self.input.clear(),
            }
            self.execute_builtin(command, (!arguments.is_empty()).then_some(arguments));
            return true;
        }
        if self.mode == ChatMode::Workspace {
            if self.native.has_command(name) {
                self.native.input.clear();
                self.native.execute_command(raw);
                return true;
            }
            if self.native.current_session.is_some() && !self.native.commands_loaded_for_current() {
                self.native.ensure_commands_loaded();
                self.native.notice = Some(i18n::t("tui.notice.commands_loading"));
                return true;
            }
        }
        false
    }

    fn last_assistant_text(&self) -> Option<String> {
        let entry =
            match self.mode {
                ChatMode::Workspace => self.native.timeline.iter().rev().find(|entry| {
                    entry.role == ChatRole::Assistant && !entry.text.trim().is_empty()
                }),
                ChatMode::Bot => self.conversation.timeline.iter().rev().find(|entry| {
                    entry.role == ChatRole::Assistant && !entry.text.trim().is_empty()
                }),
            }?;
        Some(sanitize_display_text(&self.redactor.redact(&entry.text)))
    }

    fn copy_last_assistant(&mut self) {
        let Some(text) = self.last_assistant_text() else {
            self.set_toast(i18n::t("tui.toast.nothing_to_copy"));
            return;
        };
        match super::clipboard::write_text(&text) {
            super::clipboard::ClipboardWrite::System => {
                self.set_toast(i18n::t("tui.toast.copied"));
            }
            super::clipboard::ClipboardWrite::Osc52(sequence) => {
                self.pending_terminal_osc.push(sequence);
                self.set_toast(i18n::t("tui.toast.copied_osc52"));
            }
        }
    }

    fn export_conversation(&mut self) {
        let title = match self.mode {
            ChatMode::Workspace if !self.native.session_title.trim().is_empty() => {
                self.native.session_title.clone()
            }
            _ => i18n::t("tui.export.title"),
        };
        let title = sanitize_single_line(&self.redactor.redact(&title));
        let mut content = format!("# {title}\n\n");
        let entries: Vec<&ChatEntry> = match self.mode {
            ChatMode::Workspace => self.native.timeline.iter().collect(),
            ChatMode::Bot => self.conversation.timeline.iter().collect(),
        };
        let include = |role: ChatRole| matches!(role, ChatRole::User | ChatRole::Assistant);
        for entry in entries.into_iter().filter(|entry| include(entry.role)) {
            let role = match entry.role {
                ChatRole::User => i18n::t("tui.chat.role_user"),
                ChatRole::Assistant => i18n::t("tui.chat.role_assistant"),
                ChatRole::System => i18n::t("tui.chat.role_system"),
                ChatRole::Error => i18n::t("tui.chat.role_error"),
            };
            let text = sanitize_display_text(&self.redactor.redact(&entry.text));
            content.push_str(&format!("## {role}\n\n{}\n\n", text.trim()));
        }
        let directory = match self.mode {
            ChatMode::Workspace => self.native.active_dir.clone(),
            ChatMode::Bot => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        };
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        let pid = std::process::id();
        let mut exported = None;
        for attempt in 0u32..4 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
                .wrapping_add(attempt as u128);
            let path = directory.join(format!("dsh-glance-export-{millis}-{pid}-{nanos}.md"));
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
            match opened {
                Ok(mut file) => {
                    if std::io::Write::write_all(&mut file, content.as_bytes()).is_ok() {
                        exported = Some(path);
                    }
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 3 => {
                    continue;
                }
                Err(_) => break,
            }
        }
        match exported {
            Some(path) => {
                let display = path.display().to_string();
                self.set_toast(i18n::t_args(
                    "tui.toast.exported",
                    &[("path", display.as_str())],
                ));
            }
            None => self.set_toast(i18n::t("tui.toast.export_failed")),
        }
    }

    pub fn take_external_editor_request(&mut self) -> Option<String> {
        if !self.external_editor_requested {
            return None;
        }
        self.external_editor_requested = false;
        Some(self.active_input_parts().0)
    }

    pub fn apply_external_editor_result(&mut self, text: String) {
        let cleaned = sanitize_display_text(&text);
        match self.mode {
            ChatMode::Workspace => self.native.input.set_value(cleaned),
            ChatMode::Bot => self.input.set_value(cleaned),
        }
        self.sync_completion();
    }

    pub fn selected_bot(&self) -> Option<&BotRow> {
        self.selected_bot.and_then(|index| self.bots.get(index))
    }

    pub fn selected_bot_id(&self) -> Option<&str> {
        self.selected_bot().map(|row| row.summary.id.as_str())
    }

    fn alloc_entry_id(&mut self) -> EntryId {
        self.next_entry_id = self.next_entry_id.wrapping_add(1);
        self.next_entry_id
    }

    fn alloc_request_id(&mut self) -> u64 {
        self.next_request_id = self.next_request_id.wrapping_add(1);
        self.next_request_id
    }

    pub fn bot_status(&self, index: usize) -> BotRowStatus {
        let Some(row) = self.bots.get(index) else {
            return BotRowStatus::Unknown;
        };
        if self.selected_bot == Some(index) {
            self.selected_status()
        } else if row.summary.busy || row.summary.active_task_count > 0 {
            BotRowStatus::Working
        } else {
            BotRowStatus::Idle
        }
    }

    pub fn selected_status(&self) -> BotRowStatus {
        if let Some(run) = &self.active_run {
            if let Some(pending) = &run.pending {
                return match pending.kind {
                    PendingKind::Approval => BotRowStatus::WaitingApproval,
                    PendingKind::Question => BotRowStatus::WaitingQuestion,
                    _ => BotRowStatus::WaitingExternal,
                };
            }
            if run.phase != RunPhase::Interrupted || run.respond_submitting || run.cancel_requested
            {
                return BotRowStatus::Working;
            }
            return BotRowStatus::Interrupted;
        }
        if matches!(self.round_outcome, Some(RoundOutcome::Failed { .. }))
            || matches!(self.connection, ConnectionState::Failed(_))
            || self.conversation.history_error.is_some()
        {
            return BotRowStatus::Error;
        }
        if matches!(self.round_outcome, Some(RoundOutcome::Completed)) {
            return BotRowStatus::Done;
        }
        if matches!(self.round_outcome, Some(RoundOutcome::Interrupted)) {
            return BotRowStatus::Interrupted;
        }
        if matches!(self.round_outcome, Some(RoundOutcome::Stopped)) {
            return BotRowStatus::Idle;
        }
        if !self.catalog_loaded
            && matches!(
                self.connection,
                ConnectionState::Connecting { .. } | ConnectionState::Retrying { .. }
            )
        {
            return BotRowStatus::Unknown;
        }
        BotRowStatus::Idle
    }

    pub fn blocked_kind_for(action: &PendingAction) -> BlockedKind {
        match action.kind {
            PendingKind::Approval => BlockedKind::Permission,
            PendingKind::Question => BlockedKind::Question,
            PendingKind::View => BlockedKind::Question,
            PendingKind::Secret | PendingKind::BrowserHold => BlockedKind::Auth,
            PendingKind::Unknown(_) => {
                if action.can_respond_via_api {
                    BlockedKind::Question
                } else {
                    BlockedKind::Auth
                }
            }
        }
    }

    fn compute_busy(&self) -> bool {
        if matches!(
            self.connection,
            ConnectionState::Connecting { .. } | ConnectionState::Retrying { .. }
        ) || self.catalog_loading
            || self.conversation.history_initial_loading
            || self.conversation.history_earlier_loading
        {
            return true;
        }
        self.active_run.as_ref().is_some_and(|run| {
            matches!(
                run.phase,
                RunPhase::Starting
                    | RunPhase::Streaming
                    | RunPhase::WaitingHuman
                    | RunPhase::Resuming
            ) || run.respond_submitting
                || (run.cancel_requested && run.phase != RunPhase::Interrupted)
        })
    }

    fn compute_live_round(&self) -> Option<LiveRound> {
        if let Some(run) = &self.active_run {
            return Some(if run.phase == RunPhase::Interrupted {
                LiveRound::Interrupted
            } else {
                LiveRound::Working
            });
        }
        match &self.round_outcome {
            Some(RoundOutcome::Completed) => Some(LiveRound::Completed { msg: None }),
            Some(RoundOutcome::Failed { msg }) => Some(LiveRound::Failed { msg: msg.clone() }),
            Some(RoundOutcome::Stopped) => Some(LiveRound::Stopped),
            Some(RoundOutcome::Interrupted) => Some(LiveRound::Interrupted),
            None => None,
        }
    }

    /// 每次状态变化后调用；内部 tracker 去重，重复调用幂等。
    pub fn sync_osc(&mut self) {
        if self.mode == ChatMode::Workspace {
            let bot_key = self
                .native
                .current_session
                .as_deref()
                .map(|id| sanitize_single_line(&self.redactor.redact(id)));
            let title_source = if !self.native.session_title.trim().is_empty() {
                self.native.session_title.clone()
            } else {
                self.native.active_dir_display()
            };
            let bot_title = Some(sanitize_single_line(&self.redactor.redact(&title_source)));
            let pending = match &self.native.modal {
                Some(NativeModal::Approval {
                    tool_name, reason, ..
                }) => {
                    let summary = reason.as_deref().unwrap_or(tool_name.as_str());
                    Some(BlockedInfo {
                        kind: BlockedKind::Permission,
                        summary: Some(self.redactor.redact(summary)),
                    })
                }
                Some(NativeModal::Question {
                    questions, index, ..
                }) => {
                    let summary = questions
                        .get(*index)
                        .map(|question| self.redactor.redact(&question.question));
                    Some(BlockedInfo {
                        kind: BlockedKind::Question,
                        summary,
                    })
                }
                _ => None,
            };
            let busy = matches!(self.native.connection, NativeConnection::Connecting { .. })
                || self.native.running
                || self.native.timeline_loading;
            let live_round = if self.native.running {
                Some(LiveRound::Working)
            } else {
                None
            };
            let signals = StatusSignals {
                bot_key,
                bot_title,
                pending,
                busy,
                live_round,
            };
            if let Some(sequence) = self.osc.observe(&signals) {
                self.pending_osc.push(sequence);
            }
            return;
        }
        if matches!(self.connection, ConnectionState::ConfigError(_)) {
            return;
        }
        let (bot_key, bot_title) = match self.selected_bot() {
            Some(row) => (
                Some(sanitize_single_line(&self.redactor.redact(&row.summary.id))),
                Some(display_title_for_row(row, &self.redactor)),
            ),
            None => (None, None),
        };
        let pending = self.active_run.as_ref().and_then(|run| {
            run.pending.as_ref().map(|action| {
                let summary = self.redactor.redact(&action.summary);
                BlockedInfo {
                    kind: Self::blocked_kind_for(action),
                    summary: (!summary.is_empty()).then_some(summary),
                }
            })
        });
        let signals = StatusSignals {
            bot_key,
            bot_title,
            pending,
            busy: self.compute_busy(),
            live_round: self.compute_live_round(),
        };
        if let Some(sequence) = self.osc.observe(&signals) {
            self.pending_osc.push(sequence);
        }
    }

    fn request_catalog_refresh(&mut self) {
        let request_id = self.alloc_request_id();
        self.catalog_request_id = Some(request_id);
        self.catalog_loading = true;
        self.connection = ConnectionState::Connecting { attempt: 0 };
        self.pending_commands
            .push(BridgeCommand::RefreshCatalog { request_id });
        self.sync_osc();
    }

    pub fn refresh_catalog(&mut self) {
        self.request_catalog_refresh();
    }

    fn selected_display_pair(&self) -> Option<(String, String)> {
        self.selected_bot().map(|row| {
            (
                sanitize_single_line(&row.summary.id),
                display_title_for_row(row, &self.redactor),
            )
        })
    }

    fn change_selected_bot(&mut self, selected: Option<usize>) {
        let current_id = self.selected_bot().map(|row| row.summary.id.clone());
        let target_id = selected
            .and_then(|index| self.bots.get(index))
            .map(|row| row.summary.id.clone());
        if self.selected_bot == selected && current_id == target_id {
            return;
        }
        self.reset_selected_bot(selected);
    }

    /// 切换到给定 bot 并重置会话/epoch/OSC 状态、发送首屏历史请求。
    /// 由 catalog 刷新选择变化、Tab 切换与延迟选择调用；调用方负责确认确实发生切换。
    fn reset_selected_bot(&mut self, selected: Option<usize>) {
        self.selected_bot = selected;
        self.epoch = self.epoch.wrapping_add(1);
        self.deferred_selection = None;
        self.conversation = ConversationState::default();
        self.modal = None;
        self.round_outcome = None;
        self.scroll = ScrollState::new();
        self.notice = if self.config_missing {
            Some(Notice::ConfigMissingFallback)
        } else {
            None
        };
        let pair = self.selected_display_pair();
        let (key, title) = match pair {
            Some((id, name)) => (Some(id), Some(name)),
            None => (None, None),
        };
        if let Some(sequence) = self.osc.switch_bot(key, title) {
            self.pending_osc.push(sequence);
        }
        if let Some(bot_id) = self.selected_bot().map(|row| row.summary.id.clone()) {
            self.conversation.history_initial_loading = true;
            self.conversation.history_initial_done = false;
            let epoch = self.epoch;
            self.pending_commands.push(BridgeCommand::LoadHistory {
                epoch,
                bot_id,
                cursor: None,
                limit: HISTORY_PAGE_LIMIT,
            });
        }
        self.sync_osc();
    }

    /// 活跃 run 期间 catalog 把原选中 bot 移除了：当时保留旧 bot 的流与对话，
    /// run 结束后再按最新 catalog/首选规则切换并加载历史。
    fn maybe_apply_deferred_selection(&mut self) {
        if self.active_run.is_some() {
            return;
        }
        let Some(deferred) = self.deferred_selection.take() else {
            return;
        };
        if let Some(stale_id) = deferred.stale_bot_id.as_deref() {
            if let Some(position) = self.bots.iter().position(|row| row.summary.id == stale_id) {
                self.bots.remove(position);
            }
        }
        let preferred = self.preferred_bot_id.trim().to_owned();
        let target_index = deferred
            .target_bot_id
            .as_deref()
            .and_then(|id| self.bots.iter().position(|row| row.summary.id == id));
        let (chosen_index, preferred_matched) = match target_index {
            Some(index) => (Some(index), true),
            None => choose_preferred_index(&self.bots, &preferred),
        };
        self.reset_selected_bot(chosen_index);
        if !preferred.is_empty() && !preferred_matched && !self.bots.is_empty() {
            self.notice = Some(Notice::BotNotFound { wanted: preferred });
            self.sync_osc();
        }
    }

    fn set_notice_message(&mut self, message: String) {
        self.notice = Some(Notice::Message(message));
    }

    fn append_entry(
        &mut self,
        role: ChatRole,
        text: String,
        source: EntrySource,
        time: Option<serde_json::Value>,
        seq: Option<u64>,
    ) -> EntryId {
        let id = self.alloc_entry_id();
        self.conversation.timeline.push(ChatEntry {
            id,
            role,
            text,
            source,
            streaming: false,
            time,
            seq,
            history_key: None,
            revision: 1,
        });
        self.note_content_activity();
        id
    }

    fn note_content_activity(&mut self) {
        if !self.scroll.follow {
            self.scroll.new_content = true;
        }
    }

    fn find_entry_mut(&mut self, id: EntryId) -> Option<&mut ChatEntry> {
        self.conversation
            .timeline
            .iter_mut()
            .find(|entry| entry.id == id)
    }

    fn mark_assistant_streaming(&mut self, streaming: bool) {
        if let Some(id) = self.active_run.as_ref().map(|run| run.assistant_entry_id) {
            if let Some(entry) = self.find_entry_mut(id) {
                if entry.streaming != streaming {
                    entry.streaming = streaming;
                    entry.bump_revision();
                }
            }
        }
    }

    fn format_error_text(&self, error: &UiError) -> String {
        let locale = i18n::active();
        let mut parts = vec![error.render_title(locale)];
        if let Some(detail) = error.render_detail(locale, &self.redactor) {
            parts.push(detail);
        }
        parts.extend(error.render_guidance(locale));
        sanitize_display_text(&parts.join("\n"))
    }

    fn append_error_entry(&mut self, error: &UiError) {
        let text = self.format_error_text(error);
        self.append_entry(ChatRole::Error, text, EntrySource::System, None, None);
    }

    fn apply_completed(&mut self, output: &RunOutput) {
        if let Some(id) = self.active_run.as_ref().map(|run| run.assistant_entry_id) {
            if let Some(entry) = self.find_entry_mut(id) {
                let output_text = sanitize_display_text(&output.text);
                let current = entry.text.clone();
                let final_text = if current.is_empty() || output_text.starts_with(&current) {
                    output_text
                } else {
                    current
                };
                let mut changed = entry.streaming;
                if !final_text.is_empty() && entry.text != final_text {
                    entry.text = final_text;
                    changed = true;
                }
                entry.streaming = false;
                if changed {
                    entry.bump_revision();
                }
            }
        }
        self.active_run = None;
        self.modal = None;
        self.round_outcome = Some(RoundOutcome::Completed);
        self.note_content_activity();
        self.sync_osc();
        self.maybe_apply_deferred_selection();
    }

    fn apply_failed(&mut self, error: Option<&RunError>) {
        self.mark_assistant_streaming(false);
        let redacted_message = error
            .and_then(|error| error.message.as_deref())
            .map(|message| self.redactor.redact(message))
            .filter(|message| !message.is_empty());
        let fallback = self.redactor.redact(&i18n::t("tui.error.run_failed"));
        let message_for_osc = redacted_message
            .clone()
            .filter(|message| !message.is_empty())
            .unwrap_or_else(|| fallback.clone());
        let chat_text = sanitize_display_text(&message_for_osc);
        self.active_run = None;
        self.modal = None;
        self.append_entry(ChatRole::Error, chat_text, EntrySource::System, None, None);
        self.round_outcome = Some(RoundOutcome::Failed {
            msg: Some(message_for_osc),
        });
        self.sync_osc();
        self.maybe_apply_deferred_selection();
    }

    fn apply_stopped(&mut self, cancelled: bool) {
        self.mark_assistant_streaming(false);
        self.active_run = None;
        self.modal = None;
        let text = if cancelled {
            i18n::t("tui.chat.run_cancelled")
        } else {
            i18n::t("tui.chat.run_stopped")
        };
        self.append_entry(ChatRole::System, text, EntrySource::System, None, None);
        self.round_outcome = Some(RoundOutcome::Stopped);
        self.sync_osc();
        self.maybe_apply_deferred_selection();
    }

    fn finish_view_terminal(&mut self, view: &RunView, cancelled: bool) -> bool {
        match view.run_status() {
            RunStatus::Completed => {
                self.apply_completed(&view.output);
                true
            }
            RunStatus::Failed => {
                self.apply_failed(view.error.as_ref());
                true
            }
            RunStatus::Stopped => {
                self.apply_stopped(cancelled);
                true
            }
            RunStatus::NeedsVerification => {
                self.apply_failed(view.error.as_ref());
                true
            }
            _ => false,
        }
    }

    fn apply_stream_interrupted(
        &mut self,
        error: UiError,
        run_id: Option<String>,
        last_event_id: Option<String>,
        can_resume: bool,
    ) {
        if let Some(active) = self.active_run.as_mut() {
            if let Some(run_id) = run_id {
                if !run_id.is_empty() {
                    active.run_id = Some(run_id);
                }
            }
            active.last_event_id = last_event_id;
        }
        let resumable = can_resume
            && self
                .active_run
                .as_ref()
                .is_some_and(|active| active.run_id.is_some());
        self.mark_assistant_streaming(false);
        if resumable {
            if let Some(active) = self.active_run.as_mut() {
                active.phase = RunPhase::Interrupted;
                active.interrupt = Some(error.clone());
            }
            self.append_error_entry(&error);
            self.round_outcome = Some(RoundOutcome::Interrupted);
            self.sync_osc();
        } else {
            self.active_run = None;
            self.modal = None;
            self.append_error_entry(&error);
            self.round_outcome = Some(RoundOutcome::Interrupted);
            self.sync_osc();
            self.maybe_apply_deferred_selection();
        }
    }

    fn modal_submitting(&self) -> bool {
        match &self.modal {
            Some(ModalState::Approval { submitting, .. })
            | Some(ModalState::Question { submitting, .. })
            | Some(ModalState::QuestionCustom { submitting, .. }) => *submitting,
            Some(ModalState::Unavailable { .. }) | None => false,
        }
    }

    fn set_modal_submitting(&mut self, submitting: bool) {
        match &mut self.modal {
            Some(ModalState::Approval {
                submitting: flag, ..
            })
            | Some(ModalState::Question {
                submitting: flag, ..
            })
            | Some(ModalState::QuestionCustom {
                submitting: flag, ..
            }) => *flag = submitting,
            Some(ModalState::Unavailable { .. }) | None => {}
        }
    }

    fn set_modal_error(&mut self, error: Option<UiError>) {
        match &mut self.modal {
            Some(ModalState::Approval { error: slot, .. })
            | Some(ModalState::Question { error: slot, .. })
            | Some(ModalState::QuestionCustom { error: slot, .. }) => {
                *slot = error;
            }
            Some(ModalState::Unavailable { .. }) | None => {}
        }
    }

    fn modal_action_id(&self) -> Option<&str> {
        match &self.modal {
            Some(ModalState::Approval { action, .. })
            | Some(ModalState::Question { action, .. })
            | Some(ModalState::QuestionCustom { action, .. })
            | Some(ModalState::Unavailable { action, .. }) => Some(action.action_id.as_str()),
            None => None,
        }
    }

    fn unavailable_reason_for(action: &PendingAction) -> UnavailableReason {
        match action.kind {
            PendingKind::Secret => UnavailableReason::Secret,
            PendingKind::BrowserHold => UnavailableReason::BrowserHold,
            PendingKind::View => UnavailableReason::View,
            _ => UnavailableReason::NotApiAnswerable,
        }
    }

    fn modal_for_pending(action: PendingAction) -> ModalState {
        if action.is_api_answerable() {
            match action.kind {
                PendingKind::Approval => ModalState::Approval {
                    action,
                    selected: ApprovalChoice::Reject,
                    submitting: false,
                    error: None,
                },
                PendingKind::Question => {
                    let options = action.options.clone();
                    ModalState::Question {
                        action,
                        selected: 0,
                        options,
                        submitting: false,
                        error: None,
                    }
                }
                _ => ModalState::Unavailable {
                    reason: Self::unavailable_reason_for(&action),
                    action,
                },
            }
        } else {
            ModalState::Unavailable {
                reason: Self::unavailable_reason_for(&action),
                action,
            }
        }
    }

    /// 同一 actionId 重复到达时原地更新 modal 内保存的 action/options/可用性，不重开、不丢提交/错误状态。
    fn update_modal_action(&mut self, pending: PendingAction) {
        let answerable = pending.is_api_answerable();
        match self.modal.as_mut() {
            Some(ModalState::Approval { action, .. })
                if answerable && matches!(pending.kind, PendingKind::Approval) =>
            {
                *action = pending;
            }
            Some(ModalState::Question {
                action,
                selected,
                options,
                ..
            }) if answerable && matches!(pending.kind, PendingKind::Question) => {
                let new_options = pending.options.clone();
                *action = pending;
                *options = new_options;
                if *selected > options.len() {
                    *selected = options.len();
                }
            }
            Some(ModalState::QuestionCustom { action, .. })
                if answerable && matches!(pending.kind, PendingKind::Question) =>
            {
                *action = pending;
            }
            Some(ModalState::Unavailable { action, reason }) if !answerable => {
                let new_reason = Self::unavailable_reason_for(&pending);
                *action = pending;
                *reason = new_reason;
            }
            Some(_) => {
                self.modal = Some(Self::modal_for_pending(pending));
            }
            None => {}
        }
    }

    fn submit_respond(&mut self, action_id: String, answer: RespondAnswer) -> bool {
        let Some(active) = self.active_run.as_ref() else {
            return false;
        };
        if active.respond_submitting || active.cancel_requested {
            return false;
        }
        let matches_pending = active
            .pending
            .as_ref()
            .is_some_and(|pending| pending.action_id == action_id && pending.is_api_answerable());
        if !matches_pending {
            return false;
        }
        let Some(run_id) = active.run_id.clone() else {
            self.set_notice_message(i18n::t("tui.notice.respond_waiting_run_id"));
            return false;
        };
        let epoch = active.epoch;
        let bot_id = active.bot_id.clone();
        let request_id = self.alloc_request_id();
        if let Some(active) = self.active_run.as_mut() {
            active.respond_submitting = true;
            active.respond_request_id = Some(request_id);
        }
        self.set_modal_submitting(true);
        self.set_modal_error(None);
        self.pending_commands.push(BridgeCommand::Respond {
            request_id,
            epoch,
            bot_id,
            run_id,
            action_id,
            answer,
        });
        self.sync_osc();
        true
    }

    fn cancel_run(&mut self) {
        if self.active_run.is_none() {
            return;
        }
        let Some(active_snapshot) = self.active_run.as_ref().map(|active| {
            (
                active.request_id,
                active.epoch,
                active.bot_id.clone(),
                active.run_id.clone(),
                active.cancel_requested,
            )
        }) else {
            return;
        };
        let (stream_request_id, epoch, bot_id, run_id, cancel_requested) = active_snapshot;
        if let Some(run_id) = run_id {
            if cancel_requested {
                return;
            }
            let request_id = self.alloc_request_id();
            if let Some(active) = self.active_run.as_mut() {
                active.cancel_requested = true;
                active.cancel_request_id = Some(request_id);
            }
            self.pending_commands.push(BridgeCommand::CancelRun {
                request_id,
                epoch,
                bot_id,
                run_id,
            });
            self.sync_osc();
        } else {
            self.pending_commands.push(BridgeCommand::AbortStream {
                request_id: stream_request_id,
            });
            self.mark_assistant_streaming(false);
            self.active_run = None;
            self.modal = None;
            let text = i18n::t("tui.chat.aborted_before_run_id");
            self.append_entry(ChatRole::System, text, EntrySource::System, None, None);
            self.round_outcome = Some(RoundOutcome::Stopped);
            self.sync_osc();
            self.maybe_apply_deferred_selection();
        }
    }

    fn resume_run_if_interrupted(&mut self) -> bool {
        let Some(active) = self.active_run.as_ref() else {
            return false;
        };
        if active.phase != RunPhase::Interrupted {
            return false;
        }
        let Some(run_id) = active.run_id.clone() else {
            return false;
        };
        let epoch = active.epoch;
        let bot_id = active.bot_id.clone();
        let last_event_id = active.last_event_id.clone();
        let request_id = self.alloc_request_id();
        if let Some(active) = self.active_run.as_mut() {
            active.request_id = request_id;
            active.phase = RunPhase::Resuming;
            active.interrupt = None;
        }
        self.mark_assistant_streaming(true);
        self.pending_commands.push(BridgeCommand::ResumeRun {
            request_id,
            epoch,
            bot_id,
            run_id,
            last_event_id,
        });
        self.sync_osc();
        true
    }

    fn send_input(&mut self) {
        if self.input.is_blank() {
            return;
        }
        if self.selected_bot().is_none() {
            self.set_notice_message(i18n::t("tui.notice.no_bot_selected"));
            return;
        }
        if self.active_run.is_some() {
            self.set_notice_message(i18n::t("tui.notice.run_active"));
            return;
        }
        if !matches!(self.connection, ConnectionState::Connected) {
            self.set_notice_message(i18n::t("tui.notice.not_connected"));
            return;
        }
        if !self.conversation.history_initial_done {
            self.set_notice_message(i18n::t("tui.input.disabled_history_loading"));
            return;
        }
        if self.modal.is_some() {
            return;
        }
        let text = self.input.value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(bot_id) = self.selected_bot().map(|row| row.summary.id.clone()) else {
            return;
        };
        self.input.push_history(&text);
        self.input.clear();
        let epoch = self.epoch;
        let request_id = self.alloc_request_id();
        let user_entry_id = self.alloc_entry_id();
        let assistant_entry_id = self.alloc_entry_id();
        let display_text = sanitize_display_text(&text);
        self.conversation.timeline.push(ChatEntry {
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
        self.conversation.timeline.push(ChatEntry {
            id: assistant_entry_id,
            role: ChatRole::Assistant,
            text: String::new(),
            source: EntrySource::LiveStream,
            streaming: true,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        self.active_run = Some(ActiveRun {
            request_id,
            epoch,
            bot_id: bot_id.clone(),
            run_id: None,
            phase: RunPhase::Starting,
            pending: None,
            last_event_id: None,
            last_seq: None,
            user_entry_id,
            assistant_entry_id,
            cancel_requested: false,
            cancel_request_id: None,
            respond_request_id: None,
            respond_submitting: false,
            interrupt: None,
            session_id: None,
        });
        self.round_outcome = None;
        self.modal = None;
        self.notice = None;
        self.scroll.follow = true;
        self.scroll.scroll_back = 0;
        self.scroll.new_content = false;
        self.ctrl_c_cancel_requested = false;
        self.osc.begin_round();
        self.pending_commands.push(BridgeCommand::SendMessage {
            request_id,
            epoch,
            bot_id,
            text,
        });
        self.sync_osc();
    }

    fn request_earlier_history(&mut self) {
        if !self.conversation.history_initial_done
            || self.conversation.history_initial_loading
            || self.conversation.history_earlier_loading
        {
            return;
        }
        let Some(bot_id) = self.selected_bot().map(|row| row.summary.id.clone()) else {
            return;
        };
        let Some(cursor) = self.conversation.history_cursor.clone() else {
            return;
        };
        let epoch = self.epoch;
        self.conversation.history_earlier_loading = true;
        self.conversation.history_error = None;
        self.pending_commands.push(BridgeCommand::LoadHistory {
            epoch,
            bot_id,
            cursor: Some(cursor),
            limit: HISTORY_PAGE_LIMIT,
        });
        self.sync_osc();
    }

    fn reload_history(&mut self) {
        if self.active_run.is_some() {
            self.set_notice_message(i18n::t("tui.notice.reload_during_run"));
            return;
        }
        let Some(bot_id) = self.selected_bot().map(|row| row.summary.id.clone()) else {
            self.set_notice_message(i18n::t("tui.notice.no_bot_selected"));
            return;
        };
        self.conversation.history_initial_loading = true;
        self.conversation.history_initial_done = false;
        self.conversation.history_earlier_loading = false;
        self.conversation.history_error = None;
        // 重载属于新的历史会话代次：旧首屏或更早页响应即使仍在途，也会因 epoch 不匹配被丢弃。
        self.epoch = self.epoch.wrapping_add(1);
        let epoch = self.epoch;
        self.pending_commands.push(BridgeCommand::LoadHistory {
            epoch,
            bot_id,
            cursor: None,
            limit: HISTORY_PAGE_LIMIT,
        });
        self.sync_osc();
    }

    fn scroll_up(&mut self, lines: usize) {
        if self.scroll.max_scroll == 0 {
            return;
        }
        self.scroll.scroll_back = self
            .scroll
            .scroll_back
            .saturating_add(lines)
            .min(self.scroll.max_scroll);
        if self.scroll.scroll_back > 0 {
            self.scroll.follow = false;
        }
    }

    fn scroll_down(&mut self, lines: usize) {
        if self.scroll.follow {
            return;
        }
        self.scroll.scroll_back = self.scroll.scroll_back.saturating_sub(lines);
        if self.scroll.scroll_back == 0 {
            self.scroll.follow = true;
            self.scroll.new_content = false;
        }
    }

    fn page_up(&mut self) {
        let was_at_top = self.scroll.scroll_back >= self.scroll.max_scroll;
        let page = self.scroll.viewport_lines.max(1);
        if self.scroll.max_scroll > 0 {
            self.scroll.follow = false;
            self.scroll.scroll_back = self
                .scroll
                .scroll_back
                .saturating_add(page)
                .min(self.scroll.max_scroll);
        }
        if was_at_top {
            self.request_earlier_history();
        }
    }

    fn page_down(&mut self) {
        if self.scroll.follow {
            return;
        }
        let page = self.scroll.viewport_lines.max(1);
        self.scroll_down(page);
    }

    fn scroll_to_bottom(&mut self) {
        self.scroll.follow = true;
        self.scroll.scroll_back = 0;
        self.scroll.new_content = false;
    }

    fn switch_bot_relative(&mut self, forward: bool) {
        if self.active_run.is_some() {
            self.set_notice_message(i18n::t("tui.notice.run_active"));
            return;
        }
        if self.bots.is_empty() {
            return;
        }
        let current = self.selected_bot.unwrap_or(0);
        let next = if forward {
            (current + 1) % self.bots.len()
        } else {
            (current + self.bots.len() - 1) % self.bots.len()
        };
        if self.bots.len() > 1 {
            self.change_selected_bot(Some(next));
        }
    }

    fn close_or_back_modal(&mut self) {
        if self.modal_submitting() {
            return;
        }
        let modal = self.modal.take();
        if let Some(ModalState::QuestionCustom { action, error, .. }) = modal {
            let options = action.options.clone();
            let selected = options.len();
            self.modal = Some(ModalState::Question {
                action,
                selected,
                options,
                submitting: false,
                error,
            });
        }
    }

    fn handle_modal_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            self.set_notice_message(i18n::t("tui.notice.quit_blocked"));
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('x') {
            self.cancel_run();
            return;
        }
        if key.code == KeyCode::Esc {
            self.close_or_back_modal();
            self.sync_osc();
            return;
        }
        if self.modal_submitting() {
            return;
        }
        match self.modal.clone() {
            Some(ModalState::Approval {
                action,
                selected,
                submitting: _,
                error: _,
            }) => match key.code {
                KeyCode::Up | KeyCode::Left | KeyCode::Char('k') => {
                    if let Some(ModalState::Approval { selected: slot, .. }) = self.modal.as_mut() {
                        *slot = ApprovalChoice::Allow;
                    }
                }
                KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                    if let Some(ModalState::Approval { selected: slot, .. }) = self.modal.as_mut() {
                        *slot = ApprovalChoice::Reject;
                    }
                }
                KeyCode::Enter => {
                    let _ = self.submit_respond(
                        action.action_id.clone(),
                        RespondAnswer::Approval(selected.clone()),
                    );
                }
                _ => {}
            },
            Some(ModalState::Question {
                action,
                selected,
                options,
                submitting: _,
                error: _,
            }) => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(ModalState::Question { selected: slot, .. }) = self.modal.as_mut() {
                        *slot = slot.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max_index = options.len();
                    if let Some(ModalState::Question { selected: slot, .. }) = self.modal.as_mut() {
                        *slot = (*slot + 1).min(max_index);
                    }
                }
                KeyCode::Enter => {
                    if selected < options.len() {
                        let label = options[selected].label.clone();
                        let _ = self.submit_respond(
                            action.action_id.clone(),
                            RespondAnswer::Selected(vec![label]),
                        );
                    } else {
                        self.modal = Some(ModalState::QuestionCustom {
                            action,
                            input: InputState::new(),
                            submitting: false,
                            error: None,
                        });
                    }
                }
                _ => {}
            },
            Some(ModalState::QuestionCustom {
                action,
                mut input,
                submitting: _,
                error,
            }) => match key.code {
                KeyCode::Enter => {
                    let text = input.value().trim().to_owned();
                    if text.is_empty() {
                        self.modal = Some(ModalState::QuestionCustom {
                            action,
                            input,
                            submitting: false,
                            error,
                        });
                        self.set_notice_message(i18n::t("tui.input.empty_custom"));
                        return;
                    }
                    let _ =
                        self.submit_respond(action.action_id.clone(), RespondAnswer::Custom(text));
                }
                _ => {
                    if key_to_input_request(&key).is_some() {
                        let _ = input.handle_key(&key);
                    }
                    self.modal = Some(ModalState::QuestionCustom {
                        action,
                        input,
                        submitting: false,
                        error,
                    });
                }
            },
            Some(ModalState::Unavailable { .. }) if key.code == KeyCode::Enter => {
                self.set_notice_message(i18n::t("tui.notice.external_action_required"));
            }
            Some(ModalState::Unavailable { .. }) | None => {}
        }
    }

    /// 提示框文本区可用宽度：与 render 的边距/边框/内边距保持同一口径。
    fn prompt_input_width(&self) -> usize {
        if self.mode == ChatMode::Workspace && self.native.in_home() {
            let padding: u16 = if self.viewport.0 < 44 { 1 } else { 2 };
            let home_width = 74
                .min(self.viewport.0.saturating_sub(padding.saturating_mul(2)))
                .max(1);
            return usize::from(home_width.saturating_sub(5)).max(1);
        }
        let sidebar = self.sidebar_width();
        let pane = usize::from(self.viewport.0.saturating_sub(sidebar));
        let margin = if pane < 20 {
            0
        } else if pane < 44 {
            1
        } else {
            2
        };
        let padding = if pane < 44 { 1 } else { 2 };
        pane.saturating_sub(margin * 2)
            .saturating_sub(1 + padding * 2)
            .max(1)
    }

    /// 与 opencode 会话视图同一阈值：大于 120 列才停靠右侧栏。
    pub fn is_wide_terminal(&self) -> bool {
        self.viewport.0 > 120
    }

    /// 当前模式是否满足侧栏停靠宽度：工作区沿用 >120 列停靠右侧栏，
    /// Bot 模式默认显示左侧机器人栏（≥48 列停靠，极窄终端退回浮层抽屉）。
    pub fn can_dock_sidebar(&self) -> bool {
        match self.mode {
            ChatMode::Workspace => self.viewport.0 > 120,
            ChatMode::Bot => self.viewport.0 >= 48,
        }
    }

    pub fn sidebar_docked(&self) -> bool {
        !self.sidebar_hidden && self.can_dock_sidebar()
    }

    pub fn sidebar_width(&self) -> u16 {
        if !self.sidebar_docked() {
            return 0;
        }
        match self.mode {
            ChatMode::Workspace => 42.min(self.viewport.0),
            ChatMode::Bot => 24.min(self.viewport.0),
        }
    }

    pub fn sidebar_overlay_open(&self) -> bool {
        !self.can_dock_sidebar() && self.sidebar_overlay
    }

    pub fn sidebar_visible(&self) -> bool {
        self.sidebar_docked() || self.sidebar_overlay_open()
    }

    pub fn set_viewport(&mut self, width: u16, height: u16) {
        self.viewport = (width, height);
        if self.can_dock_sidebar() {
            self.sidebar_overlay = false;
        }
    }

    fn toggle_sidebar(&mut self) {
        if self.can_dock_sidebar() {
            self.sidebar_hidden = !self.sidebar_hidden;
        } else {
            self.sidebar_overlay = !self.sidebar_overlay;
        }
    }

    /// 生产入口在 Bot 状态机建好后切换到原生工作区模式；单元测试默认仍从 Bot 模式开始。
    pub fn enable_workspace_mode(
        &mut self,
        initial_dir: PathBuf,
        ask_workspace_on_load: bool,
        start_error: Option<UiError>,
    ) {
        self.mode = ChatMode::Workspace;
        let mut native =
            NativeState::new(initial_dir, ask_workspace_on_load, self.redactor.clone());
        if let Some(error) = start_error {
            native.connection = NativeConnection::Failed(error);
        }
        self.native = native;
        self.help_open = false;
        self.help_scroll = 0;
        self.sidebar_overlay = false;
        self.sync_osc();
    }

    pub fn drain_native_commands(&mut self) -> Vec<NativeCommand> {
        if let Some(receipt) = self.native.take_receipt() {
            self.set_toast(receipt);
        }
        self.native.drain_commands()
    }

    pub fn on_native_event(&mut self, event: NativeEvent) {
        self.native.on_event(event);
        if let Some(receipt) = self.native.take_receipt() {
            self.set_toast(receipt);
        }
        if !self.native.running {
            self.ctrl_c_cancel_requested = false;
        }
        self.sync_osc();
        self.sync_completion();
    }

    pub fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            ChatMode::Workspace => ChatMode::Bot,
            ChatMode::Bot => ChatMode::Workspace,
        };
        self.sidebar_overlay = false;
        self.sync_osc();
        self.sync_completion();
    }

    fn native_scroll_up(&mut self, lines: usize) {
        let total = self.native.scroll.max_scroll;
        if total == 0 {
            return;
        }
        self.native.scroll.scroll_back = self
            .native
            .scroll
            .scroll_back
            .saturating_add(lines)
            .min(total);
        self.native.scroll.follow = false;
    }

    fn native_scroll_down(&mut self, lines: usize) {
        if self.native.scroll.follow && self.native.scroll.scroll_back == 0 {
            return;
        }
        self.native.scroll.scroll_back = self.native.scroll.scroll_back.saturating_sub(lines);
        if self.native.scroll.scroll_back == 0 {
            self.native.scroll.follow = true;
            self.native.scroll.new_content = false;
        }
    }

    fn native_page_up(&mut self) {
        let view = self.native.scroll.viewport_lines.max(1);
        self.native_scroll_up(view);
        if self.native.scroll.scroll_back >= self.native.scroll.max_scroll && self.native.has_older
        {
            self.native.request_older_page();
        }
    }

    fn native_page_down(&mut self) {
        let view = self.native.scroll.viewport_lines.max(1);
        self.native_scroll_down(view);
        if self.native.scroll.scroll_back == 0 {
            self.native_scroll_to_bottom();
        }
    }

    fn native_scroll_to_bottom(&mut self) {
        self.native.scroll.follow = true;
        self.native.scroll.scroll_back = 0;
        self.native.scroll.new_content = false;
    }

    fn open_native_directory_modal(&mut self) {
        let current = self.native.active_dir.display().to_string();
        self.native.modal = Some(NativeModal::OpenDirectory {
            input: InputState::from_value(current),
            error: None,
        });
    }

    fn open_native_session_picker(&mut self) {
        let rows = self.native.modal_session_rows();
        let selected = self
            .native
            .current_session
            .as_deref()
            .and_then(|id| rows.iter().position(|(session_id, _, _)| session_id == id))
            .map(|index| index + 1)
            .unwrap_or(0);
        self.native.modal = Some(NativeModal::SessionPicker {
            selected,
            query: InputState::new(),
        });
    }

    fn open_native_model_picker(&mut self) {
        let Some(catalog) = &self.native.catalog else {
            self.native.notice = Some(i18n::t("tui.native.model_pending"));
            return;
        };
        let flat = catalog.flat();
        if flat.is_empty() {
            self.native.notice = Some(i18n::t("tui.native.model_empty"));
            return;
        }
        let selected = self
            .native
            .selected_model
            .as_ref()
            .and_then(|choice| {
                flat.iter().position(|model| {
                    model.provider == choice.provider && model.model == choice.model
                })
            })
            .unwrap_or(0);
        self.native.modal = Some(NativeModal::ModelPicker {
            selected,
            query: InputState::new(),
        });
    }

    fn open_native_effort_picker(&mut self) {
        let current = self.native.reasoning_effort_label();
        let selected = super::native::EFFORT_OPTIONS
            .iter()
            .position(|option| option.eq_ignore_ascii_case(&current))
            .unwrap_or(0);
        self.native.modal = Some(NativeModal::EffortPicker {
            selected,
            query: InputState::new(),
        });
    }

    fn open_native_rename_modal(&mut self) {
        let Some(session_id) = self.native.current_session.clone() else {
            self.native.notice = Some(i18n::t("tui.native.no_session"));
            return;
        };
        let input = InputState::from_value(self.native.session_title.clone());
        self.native.modal = Some(NativeModal::RenameSession { session_id, input });
    }

    fn open_native_search(&mut self, initial: Option<&str>) {
        let initial = initial.unwrap_or_default().trim().to_owned();
        self.native.modal = Some(NativeModal::GlobalSearch {
            query: InputState::from_value(initial.clone()),
            selected: 0,
            results: Vec::new(),
            loading: false,
            request_id: None,
        });
        if !initial.is_empty() {
            self.native.run_search(initial);
        }
    }

    pub fn filtered_session_rows(&self, query: &str) -> Vec<SessionRow> {
        let mut rows: Vec<(i32, usize, SessionRow)> = self
            .native
            .modal_session_rows()
            .into_iter()
            .enumerate()
            .filter_map(|(index, (id, title, running))| {
                let pinned = self.native.is_pinned(&id);
                let score = if query.trim().is_empty() {
                    Some(0)
                } else {
                    fuzzy_match(query, &title).or_else(|| fuzzy_match(query, &id))
                }?;
                Some((score, index, (id, title, running, pinned)))
            })
            .collect();
        rows.sort_by(|left, right| {
            (right.2)
                .3
                .cmp(&(left.2).3)
                .then_with(|| right.0.cmp(&left.0))
                .then_with(|| left.1.cmp(&right.1))
        });
        rows.into_iter().map(|(_, _, row)| row).collect()
    }

    pub fn filtered_model_choices(&self, query: &str) -> Vec<super::native::ModelChoice> {
        let mut scored: Vec<(i32, usize, super::native::ModelChoice)> = self
            .native
            .modal_model_choices()
            .into_iter()
            .enumerate()
            .filter_map(|(index, choice)| {
                let haystack = format!(
                    "{} {} {}",
                    choice.display_name(),
                    choice.provider_display(),
                    choice.model
                );
                let score = if query.trim().is_empty() {
                    Some(0)
                } else {
                    fuzzy_match(query, &haystack)
                }?;
                Some((score, index, choice))
            })
            .collect();
        scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        scored.into_iter().map(|(_, _, choice)| choice).collect()
    }

    pub fn filtered_effort_options(&self, query: &str) -> Vec<&'static str> {
        super::native::EFFORT_OPTIONS
            .into_iter()
            .filter(|option| {
                query.trim().is_empty()
                    || fuzzy_match(query, option).is_some()
                    || (option.eq(&"default")
                        && fuzzy_match(query, &i18n::t("tui.effort.default")).is_some())
            })
            .collect()
    }

    fn handle_help_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc || key.code == KeyCode::F(1) {
            self.help_open = false;
            self.help_scroll = 0;
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            self.set_notice_message(i18n::t("tui.notice.quit_blocked"));
            return;
        }
        let page = self.help_viewport.max(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.help_scroll = self.help_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.help_scroll = self.help_scroll.saturating_add(1).min(self.help_max_scroll);
            }
            KeyCode::PageUp => {
                self.help_scroll = self.help_scroll.saturating_sub(page);
            }
            KeyCode::PageDown => {
                self.help_scroll = self
                    .help_scroll
                    .saturating_add(page)
                    .min(self.help_max_scroll);
            }
            _ => {}
        }
    }

    fn handle_workspace_key(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let input_width = self.prompt_input_width();
        if control && key.code == KeyCode::Char('q') {
            if self.native.modal.is_none() && !self.native.running {
                self.quit = Some(QuitReason::Normal);
            } else {
                self.native.notice = Some(i18n::t("tui.notice.quit_blocked"));
            }
            return;
        }
        if control && key.code == KeyCode::Char('n') {
            self.execute_builtin(BuiltinCommand::New, None);
            return;
        }
        if control && key.code == KeyCode::Char('o') {
            self.open_native_directory_modal();
            return;
        }
        if control && key.code == KeyCode::Char('s') {
            self.open_native_session_picker();
            return;
        }
        if control && key.code == KeyCode::Char('g') {
            self.open_native_model_picker();
            return;
        }
        if control && key.code == KeyCode::Char('b') {
            self.toggle_sidebar();
            return;
        }
        if (control && key.code == KeyCode::Char('r')) || key.code == KeyCode::F(5) {
            self.native.invalidate_commands();
            if matches!(
                self.native.connection,
                NativeConnection::Failed(_) | NativeConnection::Connecting { .. }
            ) {
                self.native.pending_commands.push(NativeCommand::Retry);
            } else {
                self.native
                    .pending_commands
                    .push(NativeCommand::RefreshCatalog);
                self.native
                    .pending_commands
                    .push(NativeCommand::RefreshSessions);
            }
            return;
        }
        if control && key.code == KeyCode::Char('l') {
            self.native.reload_current_session();
            return;
        }
        if control && key.code == KeyCode::Char('j') {
            self.native.input.handle_key(&key, input_width);
            return;
        }
        if control && key.code == KeyCode::End {
            self.native_scroll_to_bottom();
            return;
        }
        if self.sidebar_overlay_open() {
            if key.code == KeyCode::Esc {
                self.sidebar_overlay = false;
            }
            return;
        }
        if self.handle_completion_key(&key) {
            return;
        }
        match key.code {
            KeyCode::F(1) => {
                self.help_open = true;
                self.help_scroll = 0;
                self.help_max_scroll = 0;
            }
            KeyCode::Up => {
                if !self.native.input.handle_key(&key, input_width) {
                    self.native_scroll_up(1);
                }
            }
            KeyCode::Down => {
                if !self.native.input.handle_key(&key, input_width) {
                    self.native_scroll_down(1);
                }
            }
            KeyCode::PageUp => self.native_page_up(),
            KeyCode::PageDown => self.native_page_down(),
            KeyCode::Esc => {}
            KeyCode::Enter => {
                if shift || control || alt {
                    self.native.input.handle_key(&key, input_width);
                } else if !self.dispatch_slash_command() {
                    self.ctrl_c_cancel_requested = false;
                    self.native.submit_prompt();
                }
            }
            _ => {
                self.native.input.handle_key(&key, input_width);
            }
        }
        self.native.maybe_prepare_commands();
    }

    fn handle_native_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.native.modal.clone() else {
            return;
        };
        match modal {
            NativeModal::ModelPicker {
                mut selected,
                mut query,
            } => {
                let rows = self.filtered_model_choices(query.value());
                match key.code {
                    KeyCode::Esc => self.native.close_active_modal(),
                    KeyCode::Up => {
                        selected = selected.saturating_sub(1);
                        self.native.modal = Some(NativeModal::ModelPicker { selected, query });
                    }
                    KeyCode::Down => {
                        if !rows.is_empty() {
                            selected = (selected + 1).min(rows.len() - 1);
                        }
                        self.native.modal = Some(NativeModal::ModelPicker { selected, query });
                    }
                    KeyCode::Enter => {
                        let index = selected.min(rows.len().saturating_sub(1));
                        if let Some(choice) = rows.get(index).cloned() {
                            let flat = self.native.modal_model_choices();
                            if let Some(flat_index) = flat.iter().position(|model| {
                                model.provider == choice.provider && model.model == choice.model
                            }) {
                                self.native.select_model_index(flat_index);
                            }
                        }
                    }
                    _ => {
                        let previous = query.value().to_owned();
                        if key_to_input_request(&key).is_some() {
                            let _ = query.handle_key(&key);
                        }
                        if query.value() != previous {
                            selected = 0;
                        }
                        self.native.modal = Some(NativeModal::ModelPicker { selected, query });
                    }
                }
            }
            NativeModal::SessionPicker {
                mut selected,
                mut query,
            } => {
                let rows = self.filtered_session_rows(query.value());
                let count = rows.len();
                if selected >= count && count > 0 {
                    selected = count - 1;
                }
                let control = key.modifiers.contains(KeyModifiers::CONTROL);
                match (key.code, control) {
                    (KeyCode::Esc, _) => self.native.close_active_modal(),
                    (KeyCode::Up, _) => {
                        selected = selected.saturating_sub(1);
                        self.native.modal = Some(NativeModal::SessionPicker { selected, query });
                    }
                    (KeyCode::Down, _) => {
                        if count > 0 {
                            selected = (selected + 1).min(count - 1);
                        }
                        self.native.modal = Some(NativeModal::SessionPicker { selected, query });
                    }
                    (KeyCode::Enter, _) => {
                        if let Some((session_id, _, _, _)) = rows.get(selected) {
                            self.native.open_session(&session_id.clone());
                        }
                    }
                    (KeyCode::Char('r') | KeyCode::Char('R'), true) => {
                        if let Some((session_id, title, _, _)) = rows.get(selected) {
                            self.native.modal = Some(NativeModal::RenameSession {
                                session_id: session_id.clone(),
                                input: InputState::from_value(title.clone()),
                            });
                        }
                    }
                    (KeyCode::Char('p') | KeyCode::Char('P'), true) => {
                        if let Some((session_id, _, _, _)) = rows.get(selected) {
                            self.native.toggle_pin_session(session_id);
                            self.native.modal =
                                Some(NativeModal::SessionPicker { selected, query });
                        }
                    }
                    (KeyCode::Char('d') | KeyCode::Char('D'), true) => {
                        if let Some((session_id, _, _, _)) = rows.get(selected) {
                            self.native.archive_session(session_id);
                            self.native.modal =
                                Some(NativeModal::SessionPicker { selected, query });
                        }
                    }
                    (KeyCode::Char('f') | KeyCode::Char('F'), true) => {
                        if let Some((session_id, _, _, _)) = rows.get(selected) {
                            self.native.fork_session(session_id);
                            self.native.modal =
                                Some(NativeModal::SessionPicker { selected, query });
                        }
                    }
                    (KeyCode::Char('n') | KeyCode::Char('N'), true) => {
                        self.native.start_new_session();
                    }
                    _ => {
                        let previous = query.value().to_owned();
                        if key_to_input_request(&key).is_some() {
                            let _ = query.handle_key(&key);
                        }
                        if query.value() != previous {
                            selected = 0;
                        }
                        self.native.modal = Some(NativeModal::SessionPicker { selected, query });
                    }
                }
            }
            NativeModal::GlobalSearch {
                mut query,
                mut selected,
                mut results,
                mut loading,
                mut request_id,
            } => match key.code {
                KeyCode::Esc => self.native.close_active_modal(),
                KeyCode::Up => {
                    selected = selected.saturating_sub(1);
                    self.native.modal = Some(NativeModal::GlobalSearch {
                        query,
                        selected,
                        results,
                        loading,
                        request_id,
                    });
                }
                KeyCode::Down => {
                    if !results.is_empty() {
                        selected = (selected + 1).min(results.len() - 1);
                    }
                    self.native.modal = Some(NativeModal::GlobalSearch {
                        query,
                        selected,
                        results,
                        loading,
                        request_id,
                    });
                }
                KeyCode::Enter => {
                    if let Some(hit) = results.get(selected).cloned() {
                        self.native.open_session(&hit.session_id);
                        self.native.close_active_modal();
                    } else if !query.is_blank() {
                        let text = query.value().to_owned();
                        self.native.modal = Some(NativeModal::GlobalSearch {
                            query,
                            selected,
                            results,
                            loading,
                            request_id,
                        });
                        self.native.run_search(text);
                    }
                }
                _ => {
                    let previous = query.value().to_owned();
                    if key_to_input_request(&key).is_some() {
                        let _ = query.handle_key(&key);
                    }
                    let changed = query.value() != previous;
                    let next_query = query.value().trim().to_owned();
                    if changed {
                        selected = 0;
                        results.clear();
                        loading = !next_query.is_empty();
                        request_id = None;
                    }
                    self.native.modal = Some(NativeModal::GlobalSearch {
                        query,
                        selected,
                        results,
                        loading,
                        request_id,
                    });
                    if changed && !next_query.is_empty() {
                        self.native.run_search(next_query);
                    }
                }
            },
            NativeModal::EffortPicker {
                mut selected,
                mut query,
            } => {
                let rows = self.filtered_effort_options(query.value());
                match key.code {
                    KeyCode::Esc => self.native.close_active_modal(),
                    KeyCode::Up => {
                        selected = selected.saturating_sub(1);
                        self.native.modal = Some(NativeModal::EffortPicker { selected, query });
                    }
                    KeyCode::Down => {
                        if !rows.is_empty() {
                            selected = (selected + 1).min(rows.len() - 1);
                        }
                        self.native.modal = Some(NativeModal::EffortPicker { selected, query });
                    }
                    KeyCode::Enter => {
                        let index = selected.min(rows.len().saturating_sub(1));
                        if let Some(option) = rows.get(index) {
                            let effort = if *option == "default" {
                                None
                            } else {
                                Some(*option)
                            };
                            self.native.set_reasoning_effort(effort);
                            self.native.close_active_modal();
                        }
                    }
                    _ => {
                        let previous = query.value().to_owned();
                        if key_to_input_request(&key).is_some() {
                            let _ = query.handle_key(&key);
                        }
                        if query.value() != previous {
                            selected = 0;
                        }
                        self.native.modal = Some(NativeModal::EffortPicker { selected, query });
                    }
                }
            }
            NativeModal::RenameSession {
                session_id,
                mut input,
            } => match key.code {
                KeyCode::Esc => self.native.close_active_modal(),
                KeyCode::Enter => {
                    let title = input.value().trim().to_owned();
                    if title.is_empty() {
                        self.native.notice = Some(i18n::t("tui.native.rename.empty"));
                    } else {
                        self.native.rename_session(&session_id, &title);
                        self.native.close_active_modal();
                    }
                }
                _ => {
                    if key_to_input_request(&key).is_some() {
                        let _ = input.handle_key(&key);
                    }
                    self.native.modal = Some(NativeModal::RenameSession { session_id, input });
                }
            },
            NativeModal::OpenDirectory { mut input, .. } => match key.code {
                KeyCode::Esc => self.native.close_active_modal(),
                KeyCode::Enter => self.native.submit_open_directory(),
                _ => {
                    if key_to_input_request(&key).is_some() {
                        let _ = input.handle_key(&key);
                    }
                    if let Some(NativeModal::OpenDirectory { input: slot, error }) =
                        &mut self.native.modal
                    {
                        *slot = input;
                        *error = None;
                    }
                }
            },
            NativeModal::WorkspaceConfirm { selected_add, .. } => match key.code {
                KeyCode::Esc => self.native.close_active_modal(),
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => {
                    if let Some(NativeModal::WorkspaceConfirm {
                        selected_add: slot, ..
                    }) = &mut self.native.modal
                    {
                        *slot = !*slot;
                    }
                }
                KeyCode::Char('y') | KeyCode::Char('Y') => self.native.confirm_workspace(true),
                KeyCode::Char('n') | KeyCode::Char('N') => self.native.confirm_workspace(false),
                KeyCode::Enter => self.native.confirm_workspace(selected_add),
                _ => {}
            },
            NativeModal::Approval { selected, .. } => match key.code {
                KeyCode::Left => {
                    if let Some(NativeModal::Approval { selected: slot, .. }) =
                        &mut self.native.modal
                    {
                        *slot = slot.next(-1);
                    }
                }
                KeyCode::Right | KeyCode::Tab => {
                    if let Some(NativeModal::Approval { selected: slot, .. }) =
                        &mut self.native.modal
                    {
                        *slot = slot.next(1);
                    }
                }
                KeyCode::BackTab | KeyCode::Char('h') => {
                    if let Some(NativeModal::Approval { selected: slot, .. }) =
                        &mut self.native.modal
                    {
                        *slot = slot.next(-1);
                    }
                }
                KeyCode::Char('l') => {
                    if let Some(NativeModal::Approval { selected: slot, .. }) =
                        &mut self.native.modal
                    {
                        *slot = slot.next(1);
                    }
                }
                KeyCode::Char('y') | KeyCode::Char('Y') => self
                    .native
                    .answer_approval_choice(NativeApprovalChoice::AllowOnce),
                KeyCode::Char('a') | KeyCode::Char('A') => self
                    .native
                    .answer_approval_choice(NativeApprovalChoice::AllowAlways),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self
                    .native
                    .answer_approval_choice(NativeApprovalChoice::Reject),
                KeyCode::Enter => self.native.answer_approval_choice(selected),
                _ => {}
            },
            NativeModal::Question {
                questions,
                index,
                selected,
                custom,
                ..
            } => {
                let question = questions.get(index).cloned();
                let option_count = question
                    .as_ref()
                    .map(|question| question.options.len())
                    .unwrap_or(0);
                if selected >= option_count {
                    let mut input = custom.unwrap_or_else(InputState::new);
                    match key.code {
                        KeyCode::Esc => {}
                        KeyCode::Enter => {
                            let text = input.value().trim().to_owned();
                            if text.is_empty() {
                                if let Some(NativeModal::Question { custom: slot, .. }) =
                                    &mut self.native.modal
                                {
                                    *slot = Some(input);
                                }
                            } else {
                                self.native.answer_question_flow(Some(text));
                            }
                        }
                        _ => {
                            if key_to_input_request(&key).is_some() {
                                let _ = input.handle_key(&key);
                            }
                            if let Some(NativeModal::Question { custom: slot, .. }) =
                                &mut self.native.modal
                            {
                                *slot = Some(input);
                            }
                        }
                    }
                } else {
                    match key.code {
                        KeyCode::Up => {
                            let next = selected.saturating_sub(1);
                            if let Some(NativeModal::Question { selected: slot, .. }) =
                                &mut self.native.modal
                            {
                                *slot = next;
                            }
                        }
                        KeyCode::Down => {
                            let next = (selected + 1).min(option_count);
                            if let Some(NativeModal::Question {
                                selected: slot,
                                custom,
                                ..
                            }) = &mut self.native.modal
                            {
                                *slot = next;
                                if next == option_count && custom.is_none() {
                                    *custom = Some(InputState::new());
                                }
                            }
                        }
                        KeyCode::Char(' ')
                            if question
                                .as_ref()
                                .is_some_and(|question| question.multi_select) =>
                        {
                            if let Some(question) = &question {
                                if let Some(option) = question.options.get(selected) {
                                    if let Some(NativeModal::Question { checked: slot, .. }) =
                                        &mut self.native.modal
                                    {
                                        if let Some(position) =
                                            slot.iter().position(|label| label == &option.label)
                                        {
                                            slot.remove(position);
                                        } else {
                                            slot.push(option.label.clone());
                                        }
                                    }
                                }
                            }
                        }
                        KeyCode::Enter => self.native.answer_question_flow(None),
                        _ => {}
                    }
                }
            }
        }
    }

    fn rect_contains(x: u16, y: u16, rect: Rect) -> bool {
        x >= rect.x
            && x < rect.x.saturating_add(rect.width)
            && y >= rect.y
            && y < rect.y.saturating_add(rect.height)
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollUp => self.on_mouse_wheel(mouse.column, mouse.row, -3),
            MouseEventKind::ScrollDown => self.on_mouse_wheel(mouse.column, mouse.row, 3),
            MouseEventKind::Down(MouseButton::Middle) => self.paste_from_clipboard(),
            MouseEventKind::Down(MouseButton::Left) => self.click_at(mouse.column, mouse.row),
            _ => {}
        }
    }

    fn on_mouse_wheel(&mut self, column: u16, row: u16, delta: i32) {
        if self.help_open {
            if delta < 0 {
                self.help_scroll = self.help_scroll.saturating_sub(3);
            } else {
                self.help_scroll = self.help_scroll.saturating_add(3).min(self.help_max_scroll);
            }
            return;
        }
        if self.mode == ChatMode::Workspace {
            if self.native.modal.is_some() {
                let modal = self.native.modal.clone();
                match modal {
                    Some(NativeModal::ModelPicker { selected, query }) => {
                        let count = self.filtered_model_choices(query.value()).len();
                        if count > 0 {
                            let next = if delta < 0 {
                                selected.saturating_sub(1)
                            } else {
                                (selected + 1).min(count - 1)
                            };
                            if let Some(NativeModal::ModelPicker { selected, .. }) =
                                &mut self.native.modal
                            {
                                *selected = next;
                            }
                        }
                    }
                    Some(NativeModal::SessionPicker { selected, query }) => {
                        let count = self.filtered_session_rows(query.value()).len();
                        if count > 0 {
                            let next = if delta < 0 {
                                selected.saturating_sub(1)
                            } else {
                                (selected + 1).min(count - 1)
                            };
                            if let Some(NativeModal::SessionPicker { selected, .. }) =
                                &mut self.native.modal
                            {
                                *selected = next;
                            }
                        }
                    }
                    Some(NativeModal::EffortPicker { selected, query }) => {
                        let count = self.filtered_effort_options(query.value()).len();
                        if count > 0 {
                            let next = if delta < 0 {
                                selected.saturating_sub(1)
                            } else {
                                (selected + 1).min(count - 1)
                            };
                            if let Some(NativeModal::EffortPicker { selected, .. }) =
                                &mut self.native.modal
                            {
                                *selected = next;
                            }
                        }
                    }
                    Some(NativeModal::GlobalSearch {
                        selected, results, ..
                    }) => {
                        let count = results.len();
                        if count > 0 {
                            let next = if delta < 0 {
                                selected.saturating_sub(1)
                            } else {
                                (selected + 1).min(count - 1)
                            };
                            if let Some(NativeModal::GlobalSearch { selected, .. }) =
                                &mut self.native.modal
                            {
                                *selected = next;
                            }
                        }
                    }
                    _ => {}
                }
                return;
            }
            if !self.sidebar_rect.is_empty() && Self::rect_contains(column, row, self.sidebar_rect)
            {
                if delta < 0 {
                    self.native.sidebar_scroll = self.native.sidebar_scroll.saturating_sub(3);
                } else {
                    self.native.sidebar_scroll = self.native.sidebar_scroll.saturating_add(3);
                }
                return;
            }
            if delta < 0 {
                self.native_scroll_up(3);
            } else {
                self.native_scroll_down(3);
            }
        } else if self.modal.is_none() {
            if delta < 0 {
                self.scroll_up(3);
            } else {
                self.scroll_down(3);
            }
        }
    }

    fn click_at(&mut self, x: u16, y: u16) {
        let target = self
            .hit_regions
            .iter()
            .rev()
            .find(|region| Self::rect_contains(x, y, region.rect))
            .map(|region| (region.rect, region.action.clone()));
        let Some((rect, action)) = target else {
            return;
        };
        self.perform_click(action, x.saturating_sub(rect.x), y);
        self.sync_completion();
        self.flush_receipt();
    }

    fn perform_click(&mut self, action: ClickAction, local_x: u16, y: u16) {
        let _ = y;
        match action {
            ClickAction::SwitchMode => self.toggle_mode(),
            ClickAction::ToggleSidebar => self.toggle_sidebar(),
            ClickAction::BotSelect(index) => {
                if self.active_run.is_some() {
                    self.set_notice_message(i18n::t("tui.notice.run_active"));
                } else if index < self.bots.len() {
                    if self.selected_bot != Some(index) {
                        self.change_selected_bot(Some(index));
                    }
                    self.sidebar_overlay = false;
                }
            }
            ClickAction::NativeNewSession => {
                self.native.start_new_session();
                self.native.close_active_modal();
            }
            ClickAction::NativeWorkspace(id) => {
                if let Some(workspace) = self
                    .native
                    .workspaces
                    .items
                    .iter()
                    .find(|workspace| workspace.id == id)
                    .cloned()
                {
                    self.native.active_dir =
                        super::native::normalize_directory(Path::new(&workspace.path));
                    self.native.active_workspace_id = Some(id);
                    self.native.close_active_modal();
                    self.native.start_new_session();
                }
            }
            ClickAction::NativeSession(id) => {
                self.native.open_session(&id);
            }
            ClickAction::NativeToggleEntry(id) => {
                if self.mode == ChatMode::Workspace
                    && self.native.modal.is_none()
                    && !self.help_open
                {
                    self.native.toggle_entry_expanded(id);
                }
            }
            ClickAction::OpenDirectory => self.open_native_directory_modal(),
            ClickAction::OpenModelPicker => self.open_native_model_picker(),
            ClickAction::OpenSessionPicker => self.open_native_session_picker(),
            ClickAction::PromptFocus => {}
            ClickAction::PromptCaret {
                line,
                col,
                width: caret_width,
            } => {
                let width = usize::from(caret_width).max(1);
                let column = col as usize + local_x as usize;
                if self.mode == ChatMode::Workspace
                    && self.native.modal.is_none()
                    && !self.help_open
                {
                    self.native.input.cursor_to_visual_line(line, column, width);
                } else if self.mode == ChatMode::Bot && self.modal.is_none() && !self.help_open {
                    self.input.cursor_to_visual_line(line, column, width);
                }
            }
            ClickAction::ModalChoice(index) => match self.mode {
                ChatMode::Workspace => {
                    if self.command_palette.is_some() {
                        self.select_palette_row(index);
                    } else if self.completion.is_some() {
                        self.apply_completion_selected(index);
                    } else {
                        self.click_native_modal_choice(index);
                    }
                }
                ChatMode::Bot => {
                    if self.command_palette.is_some() {
                        self.select_palette_row(index);
                    } else if self.completion.is_some() {
                        self.apply_completion_selected(index);
                    } else {
                        self.click_bot_modal_choice(index);
                    }
                }
            },
            ClickAction::PaletteChoice(index) => self.select_palette_row(index),
            ClickAction::CompletionChoice(index) => self.apply_completion_selected(index),
            ClickAction::ModalAddWorkspace(add) => self.native.confirm_workspace(add),
            ClickAction::ModalApproval(allow) => match self.mode {
                ChatMode::Workspace => self.native.answer_approval(allow),
                ChatMode::Bot => self.click_bot_modal_approval(allow),
            },
            ClickAction::NativeApprovalChoice(choice) => self.native.answer_approval_choice(choice),
            ClickAction::ModalConfirm => match self.mode {
                ChatMode::Workspace => self.confirm_native_modal(),
                ChatMode::Bot => self.confirm_bot_modal(),
            },
            ClickAction::ModalCancel => match self.mode {
                ChatMode::Workspace => self.cancel_native_modal(),
                ChatMode::Bot => {
                    if !self.modal_submitting() {
                        self.close_or_back_modal();
                        self.sync_osc();
                    }
                }
            },
            ClickAction::SidebarBackdrop => {
                self.sidebar_overlay = false;
            }
            ClickAction::DismissOverlay => {
                if self.command_palette.is_some() {
                    self.command_palette = None;
                } else if self.help_open {
                    self.help_open = false;
                    self.help_scroll = 0;
                } else if self.sidebar_overlay_open() {
                    self.sidebar_overlay = false;
                } else if self.mode == ChatMode::Workspace && self.native.modal.is_some() {
                    self.cancel_native_modal();
                } else if self.mode == ChatMode::Bot
                    && self.modal.is_some()
                    && !self.modal_submitting()
                {
                    self.close_or_back_modal();
                    self.sync_osc();
                }
            }
        }
    }

    fn click_bot_modal_approval(&mut self, allow: bool) {
        if self.modal_submitting() {
            return;
        }
        let Some(ModalState::Approval { action, .. }) = self.modal.clone() else {
            return;
        };
        let choice = if allow {
            ApprovalChoice::Allow
        } else {
            ApprovalChoice::Reject
        };
        if let Some(ModalState::Approval { selected, .. }) = &mut self.modal {
            *selected = choice.clone();
        }
        let _ = self.submit_respond(action.action_id.clone(), RespondAnswer::Approval(choice));
        self.sync_osc();
    }

    fn click_bot_modal_choice(&mut self, index: usize) {
        if self.modal_submitting() {
            return;
        }
        match self.modal.clone() {
            Some(ModalState::Approval { action, .. }) => {
                self.click_bot_modal_approval(index == 0);
                let _ = action;
            }
            Some(ModalState::Question {
                action, options, ..
            }) => {
                if index < options.len() {
                    let label = options[index].label.clone();
                    let _ = self.submit_respond(
                        action.action_id.clone(),
                        RespondAnswer::Selected(vec![label]),
                    );
                } else {
                    self.modal = Some(ModalState::QuestionCustom {
                        action,
                        input: InputState::new(),
                        submitting: false,
                        error: None,
                    });
                }
                self.sync_osc();
            }
            _ => {}
        }
    }

    fn confirm_bot_modal(&mut self) {
        if self.modal_submitting() {
            return;
        }
        match self.modal.clone() {
            Some(ModalState::Approval {
                action, selected, ..
            }) => {
                let _ = self
                    .submit_respond(action.action_id.clone(), RespondAnswer::Approval(selected));
            }
            Some(ModalState::Question {
                action,
                selected,
                options,
                ..
            }) => {
                if selected < options.len() {
                    let label = options[selected].label.clone();
                    let _ = self.submit_respond(
                        action.action_id.clone(),
                        RespondAnswer::Selected(vec![label]),
                    );
                } else {
                    self.modal = Some(ModalState::QuestionCustom {
                        action,
                        input: InputState::new(),
                        submitting: false,
                        error: None,
                    });
                }
            }
            Some(ModalState::QuestionCustom { .. }) => {
                if let Some(ModalState::QuestionCustom { action, input, .. }) = self.modal.clone() {
                    let text = input.value().trim().to_owned();
                    if !text.is_empty() {
                        let _ = self
                            .submit_respond(action.action_id.clone(), RespondAnswer::Custom(text));
                    }
                }
            }
            Some(ModalState::Unavailable { .. }) => {
                self.set_notice_message(i18n::t("tui.notice.external_action_required"));
            }
            None => {}
        }
        self.sync_osc();
    }

    fn select_palette_row(&mut self, index: usize) {
        let rows = self.command_palette_rows();
        self.command_palette = None;
        if let Some(command) = rows.get(index).and_then(|row| row.command) {
            self.execute_builtin(command, None);
        }
    }

    fn apply_completion_selected(&mut self, index: usize) {
        self.apply_completion(index, true);
    }

    fn click_native_modal_choice(&mut self, index: usize) {
        match self.native.modal.clone() {
            Some(NativeModal::ModelPicker { query, .. }) => {
                let rows = self.filtered_model_choices(query.value());
                if let Some(choice) = rows.get(index).cloned() {
                    let flat = self.native.modal_model_choices();
                    if let Some(flat_index) = flat.iter().position(|model| {
                        model.provider == choice.provider && model.model == choice.model
                    }) {
                        self.native.select_model_index(flat_index);
                    }
                }
            }
            Some(NativeModal::SessionPicker { query, .. }) => {
                let rows = self.filtered_session_rows(query.value());
                if let Some((id, _, _, _)) = rows.get(index).cloned() {
                    self.native.open_session(&id);
                }
            }
            Some(NativeModal::EffortPicker { query, .. }) => {
                let rows = self.filtered_effort_options(query.value());
                if let Some(option) = rows.get(index) {
                    let effort = if *option == "default" {
                        None
                    } else {
                        Some(*option)
                    };
                    self.native.set_reasoning_effort(effort);
                    self.native.close_active_modal();
                }
            }
            Some(NativeModal::GlobalSearch { results, .. }) => {
                if let Some(hit) = results.get(index).cloned() {
                    self.native.open_session(&hit.session_id);
                    self.native.close_active_modal();
                }
            }
            Some(NativeModal::Question {
                questions,
                index: question_index,
                ..
            }) => {
                let question = questions.get(question_index).cloned();
                let option_count = question
                    .as_ref()
                    .map(|question| question.options.len())
                    .unwrap_or(0);
                if index < option_count {
                    let multi = question
                        .as_ref()
                        .is_some_and(|question| question.multi_select);
                    if multi {
                        if let Some(option) = question
                            .as_ref()
                            .and_then(|question| question.options.get(index))
                        {
                            if let Some(NativeModal::Question {
                                selected, checked, ..
                            }) = &mut self.native.modal
                            {
                                *selected = index;
                                if let Some(position) =
                                    checked.iter().position(|label| label == &option.label)
                                {
                                    checked.remove(position);
                                } else {
                                    checked.push(option.label.clone());
                                }
                            }
                        }
                    } else {
                        if let Some(NativeModal::Question { selected, .. }) = &mut self.native.modal
                        {
                            *selected = index;
                        }
                        self.native.answer_question_flow(None);
                    }
                } else {
                    if let Some(NativeModal::Question {
                        selected, custom, ..
                    }) = &mut self.native.modal
                    {
                        *selected = option_count;
                        if custom.is_none() {
                            *custom = Some(InputState::new());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn confirm_native_modal(&mut self) {
        match self.native.modal.clone() {
            Some(NativeModal::OpenDirectory { .. }) => self.native.submit_open_directory(),
            Some(NativeModal::WorkspaceConfirm { selected_add, .. }) => {
                self.native.confirm_workspace(selected_add)
            }
            Some(NativeModal::Approval { selected, .. }) => {
                self.native.answer_approval_choice(selected)
            }
            Some(NativeModal::ModelPicker { selected, query }) => {
                let rows = self.filtered_model_choices(query.value());
                let index = selected.min(rows.len().saturating_sub(1));
                if let Some(choice) = rows.get(index).cloned() {
                    let flat = self.native.modal_model_choices();
                    if let Some(flat_index) = flat.iter().position(|model| {
                        model.provider == choice.provider && model.model == choice.model
                    }) {
                        self.native.select_model_index(flat_index);
                    }
                }
            }
            Some(NativeModal::SessionPicker { selected, query }) => {
                let rows = self.filtered_session_rows(query.value());
                if let Some((id, _, _, _)) = rows.get(selected).cloned() {
                    self.native.open_session(&id);
                }
            }
            Some(NativeModal::EffortPicker { selected, query }) => {
                let rows = self.filtered_effort_options(query.value());
                let index = selected.min(rows.len().saturating_sub(1));
                if let Some(option) = rows.get(index) {
                    let effort = if *option == "default" {
                        None
                    } else {
                        Some(*option)
                    };
                    self.native.set_reasoning_effort(effort);
                    self.native.close_active_modal();
                }
            }
            Some(NativeModal::GlobalSearch {
                selected, results, ..
            }) => {
                if let Some(hit) = results.get(selected).cloned() {
                    self.native.open_session(&hit.session_id);
                    self.native.close_active_modal();
                }
            }
            Some(NativeModal::RenameSession { session_id, input }) => {
                let title = input.value().trim().to_owned();
                if !title.is_empty() {
                    self.native.rename_session(&session_id, &title);
                    self.native.close_active_modal();
                }
            }
            Some(NativeModal::Question { .. }) => {
                self.native.answer_question_flow(None);
            }
            None => {}
        }
    }

    fn cancel_native_modal(&mut self) {
        match self.native.modal.clone() {
            Some(NativeModal::Approval { .. }) => self
                .native
                .answer_approval_choice(NativeApprovalChoice::Reject),
            Some(NativeModal::Question { .. }) => {}
            _ => self.native.close_active_modal(),
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let input_width = self.prompt_input_width();
        if control && key.code == KeyCode::Char('q') {
            if self.active_run.is_none() {
                self.quit = Some(QuitReason::Normal);
            } else {
                self.set_notice_message(i18n::t("tui.notice.quit_blocked"));
            }
            return;
        }
        if control && key.code == KeyCode::Char('a') {
            if let Some(pending) = self.active_run.as_ref().and_then(|run| run.pending.clone()) {
                self.modal = Some(Self::modal_for_pending(pending));
                return;
            }
        }
        if control && key.code == KeyCode::Char('n') {
            self.execute_builtin(BuiltinCommand::New, None);
            return;
        }
        if control && key.code == KeyCode::Char('s') {
            self.execute_builtin(BuiltinCommand::Sessions, None);
            return;
        }
        if control && key.code == KeyCode::Char('g') {
            self.execute_builtin(BuiltinCommand::Model, None);
            return;
        }
        if control && key.code == KeyCode::Char('o') {
            self.execute_builtin(BuiltinCommand::Open, None);
            return;
        }
        if (control && key.code == KeyCode::Char('r')) || key.code == KeyCode::F(5) {
            self.resume_run_if_interrupted();
            self.request_catalog_refresh();
            return;
        }
        if control && key.code == KeyCode::Char('l') {
            self.reload_history();
            return;
        }
        if control && key.code == KeyCode::Char('b') {
            self.toggle_sidebar();
            return;
        }
        if self.sidebar_overlay_open() {
            match key.code {
                KeyCode::Esc => self.sidebar_overlay = false,
                KeyCode::Tab => self.switch_bot_relative(true),
                KeyCode::BackTab => self.switch_bot_relative(false),
                _ => {}
            }
            return;
        }
        if control && key.code == KeyCode::Char('j') {
            self.input.handle_key(&key, input_width);
            return;
        }
        if control && key.code == KeyCode::End {
            self.scroll_to_bottom();
            return;
        }
        if self.handle_completion_key(&key) {
            return;
        }
        match key.code {
            KeyCode::F(1) => {
                self.help_open = true;
                self.help_scroll = 0;
                self.help_max_scroll = 0;
            }
            KeyCode::Tab => self.switch_bot_relative(true),
            KeyCode::BackTab => self.switch_bot_relative(false),
            KeyCode::Up => {
                if !self.input.handle_key(&key, input_width) {
                    self.scroll_up(1);
                }
            }
            KeyCode::Down => {
                if !self.input.handle_key(&key, input_width) {
                    self.scroll_down(1);
                }
            }
            KeyCode::PageUp => self.page_up(),
            KeyCode::PageDown => self.page_down(),
            KeyCode::Esc => {
                if self.sidebar_overlay_open() {
                    self.sidebar_overlay = false;
                }
            }
            KeyCode::Enter => {
                if shift || control || alt {
                    self.input.handle_key(&key, input_width);
                } else if !self.dispatch_slash_command() {
                    self.send_input();
                }
            }
            _ => {
                self.input.handle_key(&key, input_width);
            }
        }
    }

    fn handle_ctrl_c(&mut self) {
        let active = match self.mode {
            ChatMode::Workspace => self.native.running,
            ChatMode::Bot => self.active_run.is_some(),
        };
        if active && !self.ctrl_c_cancel_requested {
            match self.mode {
                ChatMode::Workspace => {
                    self.native.request_cancel();
                    self.native.notice = Some(i18n::t("tui.notice.ctrl_c_stop"));
                }
                ChatMode::Bot => {
                    self.cancel_run();
                    self.set_notice_message(i18n::t("tui.notice.ctrl_c_stop"));
                }
            }
            let still_active = match self.mode {
                ChatMode::Workspace => self.native.running,
                ChatMode::Bot => self.active_run.is_some(),
            };
            self.ctrl_c_cancel_requested = still_active;
            return;
        }
        self.quit = Some(QuitReason::Interrupted);
    }

    /// Ctrl+V / 中键：读取系统剪贴板并复用 bracketed paste 的输入分发。
    pub fn paste_from_clipboard(&mut self) {
        if self.help_open {
            return;
        }
        if let Some(text) = super::clipboard::read_clipboard() {
            self.on_paste(text);
        }
    }

    fn generation_active(&self) -> bool {
        match self.mode {
            ChatMode::Workspace => self.native.running,
            ChatMode::Bot => self.active_run.is_some(),
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            if key.kind == KeyEventKind::Press {
                self.handle_ctrl_c();
            }
            return;
        }
        if self.leader_active {
            self.handle_leader_key(key);
            self.sync_completion();
            self.flush_receipt();
            return;
        }
        if self.command_palette.is_some() {
            if control && key.code == KeyCode::Char('p') {
                self.toggle_command_palette();
                return;
            }
            self.handle_palette_key(key);
            self.flush_receipt();
            return;
        }
        if control && key.code == KeyCode::Char('v') {
            if key.kind == KeyEventKind::Press {
                self.paste_from_clipboard();
            }
            return;
        }
        if control && (key.code == KeyCode::Char('t') || key.code == KeyCode::Char('m')) {
            self.toggle_mode();
            return;
        }
        if control && key.code == KeyCode::Char('x') && !self.in_config_error() {
            self.leader_active = true;
            self.sync_completion();
            return;
        }
        let overlay_open = match self.mode {
            ChatMode::Workspace => self.native.modal.is_some() || self.sidebar_overlay_open(),
            ChatMode::Bot => self.modal.is_some() || self.sidebar_overlay_open(),
        };
        let inline_pin_modal = self.mode == ChatMode::Workspace
            && matches!(&self.native.modal, Some(NativeModal::SessionPicker { .. }));
        if control && key.code == KeyCode::Char('p') && !inline_pin_modal && !self.in_config_error()
        {
            self.toggle_command_palette();
            if self.mode == ChatMode::Workspace {
                self.native.maybe_prepare_commands();
            }
            return;
        }
        if key.code == KeyCode::Esc
            && !overlay_open
            && !self.help_open
            && self.completion.is_none()
            && self.generation_active()
        {
            let now = Instant::now();
            let repeated = self
                .last_escape
                .take()
                .is_some_and(|previous| now.duration_since(previous) <= Duration::from_millis(500));
            if repeated {
                self.cancel_active_generation();
            } else {
                self.last_escape = Some(now);
                self.set_toast(i18n::t("tui.toast.esc_stop_hint"));
            }
            return;
        }
        match self.mode {
            ChatMode::Workspace => {
                if self.native.modal.is_some() {
                    if control && key.code == KeyCode::Char('q') {
                        self.native.notice = Some(i18n::t("tui.notice.quit_blocked"));
                        return;
                    }
                    self.handle_native_modal_key(key);
                } else if self.help_open {
                    self.handle_help_key(key);
                } else {
                    self.handle_workspace_key(key);
                }
            }
            ChatMode::Bot => {
                if matches!(self.connection, ConnectionState::ConfigError(_)) {
                    if control && key.code == KeyCode::Char('q') {
                        self.quit = Some(QuitReason::StartupError);
                    }
                    return;
                }
                if self.modal.is_some() {
                    self.handle_modal_key(key);
                } else if self.help_open {
                    self.handle_help_key(key);
                } else {
                    self.handle_normal_key(key);
                }
            }
        }
        self.sync_completion();
        self.flush_receipt();
        if self.mode == ChatMode::Workspace {
            self.native.maybe_prepare_commands();
        }
    }

    /// bracketed paste：聊天输入保留换行（绝不把换行当作 Enter 提交），弹层自定义输入折成单行。
    pub fn on_paste(&mut self, text: String) {
        if self.mode == ChatMode::Workspace {
            if self.help_open {
                return;
            }
            let normalized = super::clipboard::normalize_pasted_text(&text);
            let single_line = sanitize_single_line(&normalized);
            let mut pending_search = None;
            match self.native.modal.as_mut() {
                Some(NativeModal::OpenDirectory { input, error }) => {
                    if !single_line.is_empty() {
                        input.insert_text(&single_line);
                        *error = None;
                    }
                    return;
                }
                Some(NativeModal::ModelPicker { selected, query }) => {
                    if !single_line.is_empty() {
                        query.insert_text(&single_line);
                        *selected = 0;
                    }
                    return;
                }
                Some(NativeModal::SessionPicker { selected, query })
                | Some(NativeModal::EffortPicker { selected, query }) => {
                    if !single_line.is_empty() {
                        query.insert_text(&single_line);
                        *selected = 0;
                    }
                    return;
                }
                Some(NativeModal::RenameSession { input, .. }) => {
                    if !single_line.is_empty() {
                        input.insert_text(&single_line);
                    }
                    return;
                }
                Some(NativeModal::GlobalSearch {
                    query,
                    selected,
                    results,
                    loading,
                    request_id,
                }) => {
                    if !single_line.is_empty() {
                        query.insert_text(&single_line);
                        *selected = 0;
                        results.clear();
                        *loading = true;
                        *request_id = None;
                        pending_search = Some(query.value().trim().to_owned());
                    }
                }
                Some(NativeModal::Question {
                    questions,
                    index,
                    selected,
                    custom,
                    ..
                }) => {
                    let option_count = questions
                        .get(*index)
                        .map(|question| question.options.len())
                        .unwrap_or(0);
                    if *selected >= option_count && !single_line.is_empty() {
                        custom
                            .get_or_insert_with(InputState::new)
                            .insert_text(&single_line);
                    }
                    return;
                }
                Some(_) => return,
                None => {}
            }
            if let Some(query) = pending_search {
                if !query.is_empty() {
                    self.native.run_search(query);
                }
                return;
            }
            if self.native.modal.is_some() {
                return;
            }
            let cleaned = sanitize_display_text(&normalized);
            if cleaned.is_empty() {
                return;
            }
            self.native.input.insert_text(&cleaned);
            self.sync_completion();
            self.native.maybe_prepare_commands();
            return;
        }
        if matches!(self.connection, ConnectionState::ConfigError(_)) {
            return;
        }
        if let Some(modal) = self.modal.as_mut() {
            let normalized = super::clipboard::normalize_pasted_text(&text);
            let cleaned = sanitize_single_line(&normalized);
            if cleaned.is_empty() {
                return;
            }
            if let ModalState::QuestionCustom {
                input, submitting, ..
            } = modal
            {
                if !*submitting {
                    input.insert_text(&cleaned);
                }
            }
            return;
        }
        if self.help_open {
            return;
        }
        let normalized = super::clipboard::normalize_pasted_text(&text);
        let cleaned = sanitize_display_text(&normalized);
        if cleaned.is_empty() {
            return;
        }
        self.input.insert_text(&cleaned);
        self.sync_completion();
    }

    pub fn on_resize(&mut self) {
        self.scroll.scroll_back = self.scroll.scroll_back.min(self.scroll.max_scroll);
        if self.scroll.scroll_back == 0 {
            self.scroll.follow = true;
            self.scroll.new_content = false;
        }
        self.native.scroll.scroll_back = self
            .native
            .scroll
            .scroll_back
            .min(self.native.scroll.max_scroll);
        if self.native.scroll.scroll_back == 0 {
            self.native.scroll.follow = true;
            self.native.scroll.new_content = false;
        }
        self.help_scroll = self.help_scroll.min(self.help_max_scroll);
    }

    fn apply_catalog_loaded(
        &mut self,
        request_id: u64,
        bots: Vec<BotSummary>,
        health: Option<DsBotHealth>,
        error: Option<DsBotApiError>,
    ) {
        if self.catalog_request_id != Some(request_id) {
            return;
        }
        self.catalog_loading = false;
        if let Some(error) = error {
            self.connection = ConnectionState::Failed(UiError::from_api(error, &self.redactor));
            self.sync_osc();
            return;
        }
        if let Some(health) = health {
            self.health = Some(health);
        }
        self.catalog_loaded = true;
        if !matches!(self.connection, ConnectionState::Connected) {
            self.connection = ConnectionState::Connected;
        }
        let old_row = self.selected_bot().cloned();
        let old_index = self.selected_bot;
        let old_selected_id = old_row.as_ref().map(|row| row.summary.id.clone());
        let rows: Vec<BotRow> = bots
            .into_iter()
            .map(|summary| {
                let display_name = display_name_for(&summary);
                BotRow {
                    summary,
                    display_name,
                }
            })
            .collect();
        let preferred = self.preferred_bot_id.trim().to_owned();
        let kept_index = old_selected_id
            .as_deref()
            .and_then(|id| rows.iter().position(|row| row.summary.id == id));
        let (chosen_index, preferred_matched) = match kept_index {
            Some(index) => (Some(index), true),
            None => choose_preferred_index(&rows, &preferred),
        };
        let new_selected_id = chosen_index
            .and_then(|index| rows.get(index))
            .map(|row| row.summary.id.clone());
        let selection_changed = new_selected_id != old_selected_id;
        if selection_changed && self.active_run.is_some() {
            // 活跃 run 仍属于旧 bot；此时不切换选中 bot/对话/OSC。
            // 保留旧 bot 行继续显示并等待 run 结束后再切换、重置与加载新 bot 历史。
            let stale_id = old_selected_id.clone();
            let mut rows = rows;
            let keep_index = if let (Some(stale_id), Some(stale_row)) = (stale_id.clone(), old_row)
            {
                match rows.iter().position(|row| row.summary.id == stale_id) {
                    Some(position) => Some(position),
                    None => {
                        let position = old_index.unwrap_or(0).min(rows.len());
                        rows.insert(position, stale_row);
                        Some(position)
                    }
                }
            } else {
                None
            };
            self.bots = rows;
            self.selected_bot = keep_index;
            self.deferred_selection = Some(DeferredSelection {
                target_bot_id: new_selected_id,
                stale_bot_id: stale_id,
            });
            if !preferred.is_empty() && !preferred_matched && !self.bots.is_empty() {
                self.notice = Some(Notice::BotNotFound { wanted: preferred });
            }
        } else if selection_changed {
            self.bots = rows;
            self.reset_selected_bot(chosen_index);
            if !preferred.is_empty() && !preferred_matched && !self.bots.is_empty() {
                self.notice = Some(Notice::BotNotFound { wanted: preferred });
            }
        } else {
            self.bots = rows;
            self.deferred_selection = None;
            self.selected_bot = chosen_index;
            if !preferred.is_empty()
                && !preferred_matched
                && old_selected_id.is_none()
                && !self.bots.is_empty()
            {
                self.notice = Some(Notice::BotNotFound { wanted: preferred });
            }
        }
        self.sync_osc();
    }

    fn apply_history_loaded(
        &mut self,
        epoch: u64,
        bot_id: String,
        requested_cursor: Option<HistoryCursor>,
        result: Result<HistoryResponse, DsBotApiError>,
    ) {
        if epoch != self.epoch {
            return;
        }
        if self.selected_bot_id() != Some(bot_id.as_str()) {
            return;
        }
        let initial = requested_cursor.is_none();
        match result {
            Err(error) => {
                let ui = UiError::from_api(error, &self.redactor);
                if initial {
                    self.conversation.history_initial_loading = false;
                    self.conversation.history_initial_done = true;
                } else {
                    self.conversation.history_earlier_loading = false;
                }
                self.conversation.history_error = Some(ui);
                self.sync_osc();
            }
            Ok(response) => {
                let part_scope = if let Some(cursor) = &requested_cursor {
                    format!("part:{}", cursor.part)
                } else if let Some(cursor) = &response.cursor {
                    match cursor.before_seq {
                        Some(_) => format!("part:{}", cursor.part),
                        None => format!("part:{}", cursor.part.saturating_add(1)),
                    }
                } else {
                    self.selected_bot()
                        .and_then(|row| row.summary.session_id.as_deref())
                        .filter(|session_id| !session_id.is_empty())
                        .map(|session_id| format!("session:{session_id}"))
                        .unwrap_or_else(|| "part:current".to_owned())
                };
                let drafts = history_drafts(&response.items, &part_scope);
                if initial {
                    self.replace_history_first_page(drafts);
                    self.conversation.history_initial_loading = false;
                    self.conversation.history_initial_done = true;
                    self.conversation.history_loaded = true;
                    self.conversation.history_earlier_loading = false;
                } else {
                    self.prepend_history_page(drafts);
                    self.conversation.history_earlier_loading = false;
                }
                self.conversation.history_cursor = response.cursor;
                self.conversation.history_error = None;
                self.sync_osc();
            }
        }
    }

    fn replace_history_first_page(&mut self, drafts: Vec<DraftEntry>) {
        let mut seen = HashSet::new();
        let mut new_history = Vec::new();
        for draft in drafts {
            if seen.insert(draft.key.clone()) {
                new_history.push(self.instantiate_draft(draft, EntrySource::History));
            }
        }
        let old_timeline = std::mem::take(&mut self.conversation.timeline);
        let mut used = vec![false; new_history.len()];
        let mut remaining_live = Vec::new();
        let mut trailing = Vec::new();
        for entry in old_timeline {
            match entry.source {
                EntrySource::History => {}
                EntrySource::LiveUser | EntrySource::LiveStream => {
                    let matched = new_history.iter().enumerate().find_map(|(index, history)| {
                        (!used[index] && history.role == entry.role && history.text == entry.text)
                            .then_some(index)
                    });
                    if let Some(index) = matched {
                        used[index] = true;
                    } else {
                        remaining_live.push(entry);
                    }
                }
                EntrySource::System => trailing.push(entry),
            }
        }
        let mut timeline =
            Vec::with_capacity(new_history.len() + remaining_live.len() + trailing.len());
        timeline.extend(new_history);
        timeline.extend(remaining_live);
        timeline.extend(trailing);
        self.conversation.timeline = timeline;
    }

    fn prepend_history_page(&mut self, drafts: Vec<DraftEntry>) {
        let mut seen: HashSet<HistoryKey> = self
            .conversation
            .timeline
            .iter()
            .filter(|entry| entry.source == EntrySource::History)
            .map(history_key_for_entry)
            .collect();
        let mut prefix = Vec::new();
        for draft in drafts {
            if seen.insert(draft.key.clone()) {
                prefix.push(self.instantiate_draft(draft, EntrySource::History));
            }
        }
        if !prefix.is_empty() {
            // 滚动锚点由 render 按 max_scroll 的真实换行增量推进（含条目换行/角色前缀/宽字符），
            // 这里不按条目数猜行数。
            self.conversation.timeline.splice(0..0, prefix);
        }
    }

    fn instantiate_draft(&mut self, draft: DraftEntry, source: EntrySource) -> ChatEntry {
        let id = self.alloc_entry_id();
        ChatEntry {
            id,
            role: draft.role,
            text: draft.text,
            source,
            streaming: false,
            time: draft.time,
            seq: draft.seq,
            history_key: Some(draft.key),
            revision: 1,
        }
    }

    fn apply_respond_finished(
        &mut self,
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        action_id: String,
        result: Result<RunView, DsBotApiError>,
    ) {
        let matches_request = self.active_run.as_ref().is_some_and(|active| {
            active.respond_request_id == Some(request_id)
                && active.epoch == epoch
                && active.epoch == self.epoch
                && active.bot_id == bot_id
                && active.run_id.as_deref() == Some(run_id.as_str())
        });
        if !matches_request {
            return;
        }
        let pending_matches = self.active_run.as_ref().is_some_and(|active| {
            active
                .pending
                .as_ref()
                .is_some_and(|pending| pending.action_id == action_id)
        });
        if let Some(active) = self.active_run.as_mut() {
            active.respond_submitting = false;
            active.respond_request_id = None;
        }
        if !pending_matches {
            // 应答在途时 pending 已被新的 human.required 替换或已清除：迟到结果幂等忽略，
            // 但提交标志必须已清理，否则新弹层会永久无法提交。
            return;
        }
        match result {
            Ok(view) => {
                if !view.run_id.is_empty() {
                    if let Some(active) = self.active_run.as_mut() {
                        active.run_id = Some(view.run_id.clone());
                    }
                }
                if self.finish_view_terminal(&view, false) {
                    return;
                }
                let preserve_interrupted = self
                    .active_run
                    .as_ref()
                    .is_some_and(|active| active.phase == RunPhase::Interrupted);
                if let Some(pending) = view.pending_action.clone() {
                    if let Some(active) = self.active_run.as_mut() {
                        active.pending = Some(pending.clone());
                        if !preserve_interrupted {
                            active.phase = RunPhase::WaitingHuman;
                        }
                    }
                    let same_modal = self.modal_action_id() == Some(pending.action_id.as_str());
                    if same_modal {
                        self.update_modal_action(pending);
                        self.set_modal_submitting(false);
                        self.set_modal_error(None);
                    } else {
                        self.modal = Some(Self::modal_for_pending(pending));
                    }
                } else {
                    if let Some(active) = self.active_run.as_mut() {
                        active.pending = None;
                        if !preserve_interrupted {
                            active.phase = RunPhase::Streaming;
                        }
                    }
                    self.modal = None;
                }
                self.sync_osc();
            }
            Err(error) => {
                let conflict = error.is_conflict();
                let stale_code = matches!(
                    error.code(),
                    Some("run/stale-action") | Some("run/not-waiting")
                );
                let ui = UiError::from_api(error, &self.redactor);
                if conflict || stale_code {
                    if let Some(active) = self.active_run.as_mut() {
                        active.pending = None;
                        if active.phase == RunPhase::WaitingHuman {
                            active.phase = RunPhase::Streaming;
                        }
                    }
                    self.modal = None;
                    self.append_error_entry(&ui);
                    self.sync_osc();
                } else {
                    let pending = self
                        .active_run
                        .as_ref()
                        .and_then(|active| active.pending.clone());
                    if self.modal.is_none() {
                        if let Some(pending) = pending {
                            let mut modal = Self::modal_for_pending(pending);
                            modal_set_error_slot(&mut modal, ui.clone());
                            self.modal = Some(modal);
                        }
                    } else {
                        self.set_modal_submitting(false);
                        self.set_modal_error(Some(ui));
                    }
                    self.sync_osc();
                }
            }
        }
    }

    fn apply_cancel_finished(
        &mut self,
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        result: Result<RunView, DsBotApiError>,
    ) {
        let matches = self.active_run.as_ref().is_some_and(|active| {
            active.cancel_request_id == Some(request_id)
                && active.epoch == epoch
                && active.epoch == self.epoch
                && active.bot_id == bot_id
                && active.run_id.as_deref() == Some(run_id.as_str())
        });
        if !matches {
            return;
        }
        let cancelled = self
            .active_run
            .as_ref()
            .is_some_and(|active| active.cancel_requested);
        match result {
            Ok(view) => {
                if !view.run_id.is_empty() {
                    if let Some(active) = self.active_run.as_mut() {
                        active.run_id = Some(view.run_id.clone());
                    }
                }
                if self.finish_view_terminal(&view, cancelled) {
                    return;
                }
                if let Some(active) = self.active_run.as_mut() {
                    active.cancel_request_id = None;
                }
                self.sync_osc();
            }
            Err(error) => {
                let not_found = error.is_not_found() || error.code() == Some("run/not-found");
                let ui = UiError::from_api(error, &self.redactor);
                if not_found {
                    self.mark_assistant_streaming(false);
                    self.active_run = None;
                    self.modal = None;
                    self.append_error_entry(&ui);
                    self.round_outcome = Some(RoundOutcome::Stopped);
                    self.sync_osc();
                    self.maybe_apply_deferred_selection();
                } else {
                    if let Some(active) = self.active_run.as_mut() {
                        active.cancel_requested = false;
                        active.cancel_request_id = None;
                    }
                    self.append_error_entry(&ui);
                    self.sync_osc();
                }
            }
        }
    }

    fn apply_human_required(&mut self, pending_action: PendingAction) {
        let previous_pending_id = self.active_run.as_ref().and_then(|active| {
            active
                .pending
                .as_ref()
                .map(|pending| pending.action_id.clone())
        });
        let same_pending =
            previous_pending_id.as_deref() == Some(pending_action.action_id.as_str());
        if let Some(active) = self.active_run.as_mut() {
            if !same_pending {
                // 新 pending 替换旧 pending 时，旧应答结果已无意义，立即释放提交锁以便新弹层可提交。
                active.respond_submitting = false;
                active.respond_request_id = None;
            }
            active.pending = Some(pending_action.clone());
            if active.phase != RunPhase::Interrupted {
                active.phase = RunPhase::WaitingHuman;
            }
        }
        if same_pending {
            // 同一 actionId 重复只更新，不重开；用户按 Esc 关闭后也必须保持关闭，等待 Ctrl+A。
            if self.modal.is_some() {
                if self.modal_action_id() == Some(pending_action.action_id.as_str()) {
                    self.update_modal_action(pending_action);
                } else {
                    self.modal = Some(Self::modal_for_pending(pending_action));
                }
            }
        } else {
            self.modal = Some(Self::modal_for_pending(pending_action));
        }
        self.sync_osc();
    }

    fn apply_stream_frame(
        &mut self,
        request_id: u64,
        epoch: u64,
        bot_id: String,
        frame_id: Option<String>,
        event: RunEvent,
    ) {
        let matches = self.active_run.as_ref().is_some_and(|active| {
            active.request_id == request_id
                && active.epoch == epoch
                && active.epoch == self.epoch
                && active.bot_id == bot_id
        });
        if !matches {
            return;
        }
        if let Some(active) = self.active_run.as_mut() {
            if let Some(id) = &frame_id {
                if let Some(seq) = frame_seq(id) {
                    if active.last_seq.is_some_and(|last| seq <= last) {
                        return;
                    }
                    active.last_seq = Some(active.last_seq.map_or(seq, |last| last.max(seq)));
                }
                active.last_event_id = Some(id.clone());
            }
            if let Some(run_id) = event.run_id() {
                if !run_id.is_empty() {
                    active.run_id = Some(run_id.to_owned());
                }
            }
        }
        match event {
            RunEvent::RunStarted { session_id, .. } => {
                if let Some(active) = self.active_run.as_mut() {
                    active.session_id = session_id;
                    if active.phase != RunPhase::WaitingHuman {
                        active.phase = RunPhase::Streaming;
                    }
                }
                self.sync_osc();
            }
            RunEvent::Delta { text, .. } => {
                if let Some(id) = self
                    .active_run
                    .as_ref()
                    .map(|active| active.assistant_entry_id)
                {
                    let cleaned = sanitize_display_text(&text);
                    if !cleaned.is_empty() {
                        if let Some(entry) = self.find_entry_mut(id) {
                            entry.text.push_str(&cleaned);
                            entry.streaming = true;
                            entry.bump_revision();
                        }
                        self.note_content_activity();
                    }
                }
                self.sync_osc();
            }
            RunEvent::HumanRequired { pending_action, .. } => {
                self.apply_human_required(pending_action);
            }
            RunEvent::RunResumed { .. } => {
                if let Some(active) = self.active_run.as_mut() {
                    active.pending = None;
                    active.phase = RunPhase::Streaming;
                    active.respond_submitting = false;
                    active.respond_request_id = None;
                }
                self.modal = None;
                self.sync_osc();
            }
            RunEvent::RunCompleted { output, .. } => {
                self.apply_completed(&output);
            }
            RunEvent::RunFailed { error, .. } => {
                self.apply_failed(error.as_ref());
            }
            RunEvent::RunStopped { .. } => {
                let cancelled = self
                    .active_run
                    .as_ref()
                    .is_some_and(|active| active.cancel_requested);
                self.apply_stopped(cancelled);
            }
            RunEvent::Unknown { .. } => {}
        }
    }

    pub fn on_bridge_event(&mut self, event: BridgeEvent) {
        match event {
            BridgeEvent::Connection { request_id, phase } => {
                if let Some(request_id) = request_id {
                    if self.catalog_request_id != Some(request_id) {
                        return;
                    }
                }
                match phase {
                    ConnectionPhase::Connecting { attempt } => {
                        self.connection = ConnectionState::Connecting { attempt };
                        self.sync_osc();
                    }
                    ConnectionPhase::Connected => {
                        self.connection = ConnectionState::Connected;
                        self.sync_osc();
                    }
                    ConnectionPhase::Retrying {
                        attempt,
                        max,
                        delay_ms,
                    } => {
                        self.connection = ConnectionState::Retrying {
                            attempt,
                            max,
                            delay_ms,
                        };
                        self.sync_osc();
                    }
                    ConnectionPhase::Failed { error } => {
                        self.connection =
                            ConnectionState::Failed(UiError::from_api(error, &self.redactor));
                        self.catalog_loading = false;
                        self.sync_osc();
                    }
                }
            }
            BridgeEvent::CatalogLoaded {
                request_id,
                bots,
                health,
                error,
            } => {
                self.apply_catalog_loaded(request_id, bots, health, error);
            }
            BridgeEvent::HistoryLoaded {
                epoch,
                bot_id,
                requested_cursor,
                result,
            } => {
                self.apply_history_loaded(epoch, bot_id, requested_cursor, result);
            }
            BridgeEvent::StreamOpened {
                request_id,
                epoch,
                bot_id,
                resumed,
            } => {
                let matches = self.active_run.as_ref().is_some_and(|active| {
                    active.request_id == request_id
                        && active.epoch == epoch
                        && active.epoch == self.epoch
                        && active.bot_id == bot_id
                });
                if !matches {
                    return;
                }
                let has_pending = self
                    .active_run
                    .as_ref()
                    .is_some_and(|active| active.pending.is_some());
                if let Some(active) = self.active_run.as_mut() {
                    active.phase = if has_pending {
                        RunPhase::WaitingHuman
                    } else {
                        RunPhase::Streaming
                    };
                    if resumed {
                        active.interrupt = None;
                    }
                }
                if resumed {
                    self.mark_assistant_streaming(!has_pending);
                }
                self.sync_osc();
            }
            BridgeEvent::RunFrame {
                request_id,
                epoch,
                bot_id,
                frame_id,
                event,
            } => {
                self.apply_stream_frame(request_id, epoch, bot_id, frame_id, event);
            }
            BridgeEvent::SendFailed {
                request_id,
                epoch,
                bot_id,
                error,
            } => {
                let matches = self.active_run.as_ref().is_some_and(|active| {
                    active.request_id == request_id
                        && active.epoch == epoch
                        && active.epoch == self.epoch
                        && active.bot_id == bot_id
                });
                if !matches {
                    return;
                }
                let ui = UiError::from_api(error, &self.redactor);
                self.mark_assistant_streaming(false);
                self.active_run = None;
                self.modal = None;
                self.append_error_entry(&ui);
                let msg = self.redactor.redact(&ui.render_title(i18n::active()));
                self.round_outcome = Some(RoundOutcome::Failed {
                    msg: (!msg.is_empty()).then_some(msg),
                });
                self.sync_osc();
                self.maybe_apply_deferred_selection();
            }
            BridgeEvent::StreamInterrupted {
                request_id,
                epoch,
                bot_id,
                run_id,
                last_event_id,
                error,
                can_resume,
            } => {
                let matches = self.active_run.as_ref().is_some_and(|active| {
                    active.request_id == request_id
                        && active.epoch == epoch
                        && active.epoch == self.epoch
                        && active.bot_id == bot_id
                });
                if !matches {
                    return;
                }
                let ui = UiError::from_api(error, &self.redactor);
                self.apply_stream_interrupted(ui, run_id, last_event_id, can_resume);
            }
            BridgeEvent::StreamFinished {
                request_id,
                epoch,
                bot_id,
            } => {
                let matches = self.active_run.as_ref().is_some_and(|active| {
                    active.request_id == request_id
                        && active.epoch == epoch
                        && active.epoch == self.epoch
                        && active.bot_id == bot_id
                });
                if !matches {
                    return;
                }
                let run_id = self
                    .active_run
                    .as_ref()
                    .and_then(|active| active.run_id.clone());
                let last_event_id = self
                    .active_run
                    .as_ref()
                    .and_then(|active| active.last_event_id.clone());
                let can_resume = run_id.is_some();
                let error = UiError::Localized(LocalizedMessage::new("tui.error.stream_ended"));
                self.apply_stream_interrupted(error, run_id, last_event_id, can_resume);
            }
            BridgeEvent::RespondFinished {
                request_id,
                epoch,
                bot_id,
                run_id,
                action_id,
                result,
            } => {
                self.apply_respond_finished(request_id, epoch, bot_id, run_id, action_id, result);
            }
            BridgeEvent::CancelFinished {
                request_id,
                epoch,
                bot_id,
                run_id,
                result,
            } => {
                self.apply_cancel_finished(request_id, epoch, bot_id, run_id, result);
            }
        }
    }
}

fn display_name_for(summary: &BotSummary) -> String {
    let name = summary.name.trim();
    if name.is_empty() {
        summary.id.clone()
    } else {
        name.to_owned()
    }
}

fn display_title_for_row(row: &BotRow, redactor: &SecretRedactor) -> String {
    let raw = if row.display_name.trim().is_empty() {
        row.summary.id.as_str()
    } else {
        row.display_name.as_str()
    };
    let cleaned = sanitize_single_line(&redactor.redact(raw));
    if cleaned.is_empty() {
        sanitize_single_line(&redactor.redact(&row.summary.id))
    } else {
        cleaned
    }
}

/// 端点在 UI/帮助层展示前去掉 userinfo 并脱敏，防止把 URL 中的凭据原样写进页脚/侧栏。
pub(crate) fn sanitize_endpoint_display(redactor: &SecretRedactor, endpoint: &str) -> String {
    let stripped = match url::Url::parse(endpoint) {
        Ok(mut parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.as_str().trim_end_matches('/').to_owned()
        }
        Err(_) => endpoint.to_owned(),
    };
    sanitize_single_line(&redactor.redact(&stripped))
}

fn choose_preferred_index(rows: &[BotRow], preferred: &str) -> (Option<usize>, bool) {
    if rows.is_empty() {
        return (None, preferred.is_empty());
    }
    if preferred.is_empty() {
        return (Some(0), true);
    }
    if let Some(index) = rows.iter().position(|row| row.summary.id == preferred) {
        return (Some(index), true);
    }
    if let Some(index) = rows
        .iter()
        .position(|row| row.summary.name.trim() == preferred)
    {
        return (Some(index), true);
    }
    (Some(0), false)
}

fn modal_set_error_slot(modal: &mut ModalState, error: UiError) {
    match modal {
        ModalState::Approval {
            submitting,
            error: slot,
            ..
        }
        | ModalState::Question {
            submitting,
            error: slot,
            ..
        }
        | ModalState::QuestionCustom {
            submitting,
            error: slot,
            ..
        } => {
            *submitting = false;
            *slot = Some(error);
        }
        ModalState::Unavailable { .. } => {}
    }
}

fn frame_seq(frame_id: &str) -> Option<u64> {
    match frame_id.rsplit_once(':') {
        Some((_, suffix)) if suffix != "final" => suffix.parse::<u64>().ok(),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct HistoryKey {
    part: String,
    seq: Option<u64>,
    role: ChatRole,
    text: String,
    time: Option<String>,
    ordinal: u32,
}

fn history_key_for_entry(entry: &ChatEntry) -> HistoryKey {
    entry.history_key.clone().unwrap_or_else(|| HistoryKey {
        part: String::new(),
        seq: entry.seq,
        role: entry.role,
        text: entry.text.clone(),
        time: entry.time.as_ref().map(|value| value.to_string()),
        ordinal: 0,
    })
}

struct DraftEntry {
    role: ChatRole,
    text: String,
    time: Option<serde_json::Value>,
    seq: Option<u64>,
    key: HistoryKey,
}

fn history_drafts(items: &[HistoryItem], part_scope: &str) -> Vec<DraftEntry> {
    let mut counts: HashMap<HistoryKey, u32> = HashMap::new();
    let mut drafts = Vec::new();
    for item in items {
        let Some(mut draft) = history_item_to_draft(item) else {
            continue;
        };
        let base = HistoryKey {
            part: part_scope.to_owned(),
            seq: draft.seq,
            role: draft.role,
            text: draft.text.clone(),
            time: draft.time.as_ref().map(|value| value.to_string()),
            ordinal: 0,
        };
        let ordinal = counts.get(&base).copied().unwrap_or(0);
        draft.key = HistoryKey {
            ordinal,
            ..base.clone()
        };
        counts.insert(base, ordinal.saturating_add(1));
        drafts.push(draft);
    }
    drafts
}

fn history_item_to_draft(item: &HistoryItem) -> Option<DraftEntry> {
    if item.kind == "divider" {
        return None;
    }
    let role = match item.kind.as_str() {
        "user" => ChatRole::User,
        "bot" | "answer" => ChatRole::Assistant,
        "post" | "view" | "closed" => ChatRole::System,
        _ => ChatRole::System,
    };
    let raw = if !item.text.trim().is_empty() {
        item.text.clone()
    } else if let Some(title) = item
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
    {
        title.to_owned()
    } else if item.kind == "closed" {
        closed_question_text(item.extra.get("question"))
    } else {
        match item.kind.as_str() {
            "answer" => structured_answer_text(item),
            "post" => structured_post_text(item),
            "event" => structured_event_text(item),
            _ => String::new(),
        }
    };
    let images = item
        .images
        .unwrap_or(0)
        .max(u32::try_from(item.image_refs.len()).unwrap_or(u32::MAX));
    let files = u32::try_from(item.file_refs.len()).unwrap_or(u32::MAX);
    let mut text = if raw.trim().is_empty() {
        String::new()
    } else {
        sanitize_display_text(&raw)
    };
    if images > 0 || files > 0 {
        let images = images.to_string();
        let files = files.to_string();
        let hint = sanitize_display_text(&i18n::t_args(
            "tui.attachments.hint",
            &[("images", images.as_str()), ("files", files.as_str())],
        ));
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&hint);
    }
    if text.trim().is_empty() {
        return None;
    }
    let time_key = item.time.as_ref().map(|value| value.to_string());
    Some(DraftEntry {
        role,
        text: text.clone(),
        time: item.time.clone(),
        seq: item.seq,
        key: HistoryKey {
            part: String::new(),
            seq: item.seq,
            role,
            text,
            time: time_key,
            ordinal: 0,
        },
    })
}

/// `answer` 条目的结构化回复（ask_user 的问题与回答，无顶层 text）。
fn structured_answer_text(item: &HistoryItem) -> String {
    let Some(questions) = item
        .extra
        .get("questions")
        .and_then(serde_json::Value::as_array)
    else {
        return String::new();
    };
    let empty = Vec::new();
    let answers = item
        .extra
        .get("answers")
        .and_then(serde_json::Value::as_array)
        .unwrap_or(&empty);
    let mut lines = Vec::new();
    for (index, question) in questions.iter().enumerate() {
        let question_id = question.get("id").and_then(serde_json::Value::as_str);
        let question_text = question
            .get("question")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim();
        let answer = question_id
            .and_then(|id| {
                answers
                    .iter()
                    .find(|entry| entry.get("id").and_then(serde_json::Value::as_str) == Some(id))
            })
            .or_else(|| answers.get(index));
        let mut values = Vec::new();
        if let Some(selected) = answer
            .and_then(|entry| entry.get("selected"))
            .and_then(serde_json::Value::as_array)
        {
            for label in selected {
                if let Some(label) = label
                    .as_str()
                    .map(str::trim)
                    .filter(|label| !label.is_empty())
                {
                    values.push(label.to_owned());
                }
            }
        }
        if let Some(custom) = answer
            .and_then(|entry| entry.get("custom"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|custom| !custom.is_empty())
        {
            values.push(custom.to_owned());
        }
        if question_text.is_empty() && values.is_empty() {
            continue;
        }
        let answer_text = if values.is_empty() {
            i18n::t("tui.history.answer_skipped")
        } else {
            values.join(", ")
        };
        lines.push(i18n::t_args(
            "tui.history.answer_qa",
            &[
                ("question", question_text),
                ("answer", answer_text.as_str()),
            ],
        ));
    }
    lines.join("\n")
}

/// `post` 条目在部分分支用 `texts` 数组而非顶层 `text`。
fn structured_post_text(item: &HistoryItem) -> String {
    item.extra
        .get("texts")
        .and_then(serde_json::Value::as_array)
        .map(|texts| {
            texts
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// `event` 条目可能没有文本，仅有 role/name/botId/roomId；构造本地化占位说明，避免整条丢失。
fn structured_event_text(item: &HistoryItem) -> String {
    let role = item
        .extra
        .get("role")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    let name = item
        .extra
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| {
            item.extra
                .get("botId")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
        })
        .unwrap_or_default();
    match (role.is_empty(), name.is_empty()) {
        (false, false) => i18n::t_args(
            "tui.history.event_with_name",
            &[("role", role), ("name", name)],
        ),
        (false, true) => i18n::t_args("tui.history.event", &[("role", role)]),
        (true, false) => i18n::t_args("tui.history.event_name", &[("name", name)]),
        (true, true) => i18n::t("tui.history.event_plain"),
    }
}

fn closed_question_text(value: Option<&serde_json::Value>) -> String {
    let Some(question) = value.and_then(serde_json::Value::as_object) else {
        return String::new();
    };
    let question_text = question
        .get("question")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    let detail_text = question
        .get("detail")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    match (question_text.is_empty(), detail_text.is_empty()) {
        (true, true) => String::new(),
        (false, true) => question_text.to_owned(),
        (true, false) => detail_text.to_owned(),
        (false, false) => {
            let mut combined = question_text.to_owned();
            combined.push('\n');
            combined.push_str(detail_text);
            combined
        }
    }
}

/// 解析工作区斜杠命令：`/name rest`，name 必须是 DSH 命令名语法（小写字母/数字/-/_）。
fn parse_slash_command(input: &str) -> Option<(&str, &str)> {
    let trimmed = input.trim();
    let rest = trimmed.strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty()
        || !name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
    {
        return None;
    }
    Some((name, rest[end..].trim_start()))
}

/// 展示文本安全清理：统一换行、去掉 C0/DEL/C1/ESC、Tab 变 4 空格，并限制行数/字节数。
pub fn sanitize_display_text(input: &str) -> String {
    const MAX_DISPLAY_LINES: usize = 2000;
    const MAX_DISPLAY_BYTES: usize = 200_000;
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut output = String::with_capacity(normalized.len().min(MAX_DISPLAY_BYTES));
    let mut line_count = 1usize;
    let mut truncated = false;
    for character in normalized.chars() {
        if character == '\n' {
            if line_count >= MAX_DISPLAY_LINES || output.len() + 1 > MAX_DISPLAY_BYTES {
                truncated = true;
                break;
            }
            output.push('\n');
            line_count += 1;
            continue;
        }
        if character == '\t' {
            for _ in 0..4 {
                if output.len() + 1 > MAX_DISPLAY_BYTES {
                    truncated = true;
                    break;
                }
                output.push(' ');
            }
            if truncated {
                break;
            }
            continue;
        }
        let code = character as u32;
        let bidi_control = matches!(code, 0x061C | 0x200E | 0x200F)
            || (0x202A..=0x202E).contains(&code)
            || (0x2066..=0x2069).contains(&code);
        if code < 0x20 || (0x7F..=0x9F).contains(&code) || bidi_control {
            continue;
        }
        if output.len() + character.len_utf8() > MAX_DISPLAY_BYTES {
            truncated = true;
            break;
        }
        output.push(character);
    }
    if truncated {
        output.push('\n');
        output.push_str(&i18n::t("tui.chat.truncated"));
    }
    output
}

/// 单行展示字段清理：复用 `sanitize_display_text` 并把换行折叠为空格。
pub(crate) fn sanitize_single_line(input: &str) -> String {
    sanitize_display_text(input)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use crate::tui::native::{NativeConnectPhase, NativeEntryMeta};

    use super::*;
    use crate::tui::error::ConfigProblem;
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    use serde_json::json;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn ctrl(character: char) -> KeyEvent {
        key(KeyCode::Char(character), KeyModifiers::CONTROL)
    }

    fn plain(code: KeyCode) -> KeyEvent {
        key(code, KeyModifiers::NONE)
    }

    fn summary(id: &str, name: &str, busy: bool) -> BotSummary {
        BotSummary {
            id: id.to_owned(),
            name: name.to_owned(),
            role: "main".to_owned(),
            busy,
            is_main: id == "bot-a",
            private: false,
            engine: "ds".to_owned(),
            model: None,
            active_task_count: if busy { 1 } else { 0 },
            session_id: None,
        }
    }

    fn init_app(preferred: &str) -> App {
        App::new(AppInit {
            preferred_bot_id: preferred.to_owned(),
            config_missing: false,
            redactor: SecretRedactor::new(Some("unit-secret".to_owned())),
            osc_enabled: true,
            endpoint_display: Some("http://127.0.0.1:17830".to_owned()),
            config_error: None,
        })
    }

    fn load_catalog(app: &mut App, bots: Vec<BotSummary>) {
        let request_id = app.catalog_request_id.expect("catalog request id");
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(request_id),
            phase: ConnectionPhase::Connected,
        });
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id,
            bots,
            health: None,
            error: None,
        });
    }

    fn deliver_history(
        app: &mut App,
        requested_cursor: Option<HistoryCursor>,
        result: Result<HistoryResponse, DsBotApiError>,
    ) {
        let epoch = app.epoch;
        let bot_id = app.selected_bot_id().unwrap_or_default().to_owned();
        app.on_bridge_event(BridgeEvent::HistoryLoaded {
            epoch,
            bot_id,
            requested_cursor,
            result,
        });
    }

    fn finish_history(app: &mut App, items: Vec<HistoryItem>, cursor: Option<HistoryCursor>) {
        let bot_id = app.selected_bot_id().unwrap_or_default().to_owned();
        deliver_history(
            app,
            None,
            Ok(HistoryResponse {
                bot_id,
                items,
                cursor,
            }),
        );
    }

    fn ready_app() -> App {
        let mut app = init_app("bot-a");
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        load_catalog(
            &mut app,
            vec![
                summary("bot-a", "Bot A", false),
                summary("bot-b", "Bot B", true),
            ],
        );
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        finish_history(&mut app, vec![], None);
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        app
    }

    fn item(kind: &str, text: &str, seq: Option<u64>) -> HistoryItem {
        HistoryItem {
            kind: kind.to_owned(),
            text: text.to_owned(),
            time: None,
            images: None,
            image_refs: Vec::new(),
            file_refs: Vec::new(),
            view: None,
            title: None,
            seq,
            turn: None,
            extra: serde_json::Map::new(),
        }
    }

    fn send_text(app: &mut App, text: &str) -> (u64, u64) {
        app.input.set_value(text);
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let mut found = None;
        for command in commands {
            match command {
                BridgeCommand::SendMessage {
                    request_id, epoch, ..
                } => found = Some((request_id, epoch)),
                other => panic!("unexpected command {other:?}"),
            }
        }
        found.expect("SendMessage command")
    }

    fn stream_opened(app: &mut App, request_id: u64, epoch: u64, resumed: bool) {
        app.on_bridge_event(BridgeEvent::StreamOpened {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
            resumed,
        });
    }

    fn frame(app: &mut App, request_id: u64, epoch: u64, frame_id: Option<&str>, event: RunEvent) {
        app.on_bridge_event(BridgeEvent::RunFrame {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
            frame_id: frame_id.map(str::to_owned),
            event,
        });
    }

    fn pending_json(
        kind: &str,
        action_id: &str,
        summary_text: &str,
        can_api: bool,
    ) -> PendingAction {
        PendingAction::from_value(&json!({
            "kind": kind,
            "actionId": action_id,
            "summary": summary_text,
            "canRespondViaApi": can_api,
        }))
    }

    fn running_view(pending: Option<PendingAction>) -> RunView {
        RunView {
            run_id: "run-1".to_owned(),
            status: "running".to_owned(),
            target: None,
            mode: None,
            session_id: None,
            part_id: None,
            task_id: None,
            output: RunOutput::default(),
            pending_action: pending,
            error: None,
            created_at: None,
            finished_at: None,
        }
    }

    fn terminal_view(status: &str) -> RunView {
        RunView {
            run_id: "run-1".to_owned(),
            status: status.to_owned(),
            target: None,
            mode: None,
            session_id: None,
            part_id: None,
            task_id: None,
            output: RunOutput::default(),
            pending_action: None,
            error: Some(RunError {
                code: None,
                message: Some("failed".to_owned()),
            }),
            created_at: None,
            finished_at: None,
        }
    }

    fn osc_value<'a>(sequence: &'a str, key: &str) -> Option<&'a str> {
        let body = sequence
            .strip_prefix("\x1b]7501;")?
            .strip_suffix("\x1b\\")?;
        body.split(':').find_map(|pair| {
            pair.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
        })
    }

    fn osc_decoded(sequence: &str, key: &str) -> String {
        let raw = osc_value(sequence, key).expect("field present");
        let bytes = STANDARD.decode(raw.as_bytes()).expect("valid base64");
        String::from_utf8(bytes).expect("valid utf8")
    }

    #[test]
    fn initial_app_queues_idle_working_catalog_and_config_error_quits() {
        let mut app = init_app("");
        let sequences = app.drain_osc();
        assert_eq!(sequences[0], "\x1b]7501;state=idle:app=dsh-glance\x1b\\");
        assert!(sequences[1].contains("state=working:app=dsh-glance"));
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::RefreshCatalog { request_id: 1 }]
        ));
        app.sync_osc();
        assert!(app.drain_osc().is_empty());

        let mut config_error_app = App::new(AppInit {
            preferred_bot_id: String::new(),
            config_missing: false,
            redactor: SecretRedactor::none(),
            osc_enabled: false,
            endpoint_display: None,
            config_error: Some(UiError::Config(ConfigProblem::Invalid)),
        });
        assert!(matches!(
            config_error_app.connection,
            ConnectionState::ConfigError(_)
        ));
        assert!(config_error_app.drain_commands().is_empty());
        assert!(config_error_app.drain_osc().is_empty());
        config_error_app.on_key(plain(KeyCode::Char('q')));
        assert!(config_error_app.take_quit().is_none());
        config_error_app.on_key(ctrl('q'));
        assert_eq!(config_error_app.take_quit(), Some(QuitReason::StartupError));
        assert_eq!(QuitReason::StartupError.exit_code(), 1);
        config_error_app.on_key(ctrl('c'));
        assert_eq!(config_error_app.take_quit(), Some(QuitReason::Interrupted));
        assert_eq!(QuitReason::Interrupted.exit_code(), 130);

        let mut app = ready_app();
        app.on_key(ctrl('c'));
        assert_eq!(app.take_quit(), Some(QuitReason::Interrupted));
    }

    #[test]
    fn connection_retry_failure_auth_mapping_and_refresh_retry() {
        let mut app = init_app("");
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        let request_id = app.catalog_request_id.expect("catalog id");
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(request_id),
            phase: ConnectionPhase::Retrying {
                attempt: 2,
                max: 3,
                delay_ms: 2000,
            },
        });
        assert!(matches!(
            app.connection,
            ConnectionState::Retrying {
                attempt: 2,
                max: 3,
                delay_ms: 2000
            }
        ));
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(request_id),
            phase: ConnectionPhase::Failed {
                error: DsBotApiError::Http {
                    status: 401,
                    code: Some("api/unauthorized".to_owned()),
                    message: Some("token=unit-secret".to_owned()),
                },
            },
        });
        assert!(app.connection.is_failed());
        assert_eq!(app.selected_status(), BotRowStatus::Error);
        let debug = format!("{:?}", app.connection);
        assert!(!debug.contains("unit-secret"), "{debug}");
        assert!(app.drain_commands().is_empty());

        let stale_request = app.catalog_request_id.expect("catalog id");
        app.on_key(ctrl('r'));
        let commands = app.drain_commands();
        let new_request = match commands.as_slice() {
            [BridgeCommand::RefreshCatalog { request_id }] => *request_id,
            other => panic!("unexpected commands {other:?}"),
        };
        assert!(new_request > stale_request);
        assert!(matches!(app.connection, ConnectionState::Connecting { .. }));
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: stale_request,
            bots: vec![summary("bot-a", "Bot A", false)],
            health: None,
            error: None,
        });
        assert!(app.bots.is_empty(), "stale catalog ignored");

        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: new_request,
            bots: Vec::new(),
            health: None,
            error: Some(DsBotApiError::Http {
                status: 403,
                code: Some("api/scope-required".to_owned()),
                message: Some("missing read scope".to_owned()),
            }),
        });
        match &app.connection {
            ConnectionState::Failed(UiError::Api { status, code, .. }) => {
                assert_eq!(*status, Some(403));
                assert_eq!(code.as_deref(), Some("api/scope-required"));
            }
            other => panic!("unexpected connection state {other:?}"),
        }
    }

    #[test]
    fn catalog_prefers_id_then_name_then_first_with_notice_and_empty_state() {
        for (preferred, expected_index) in [
            ("bot-b", 1usize),
            ("Bot B", 1usize),
            ("  Bot A  ", 0usize),
            ("", 0usize),
        ] {
            let mut app = init_app(preferred);
            let _ = app.drain_commands();
            let _ = app.drain_osc();
            load_catalog(
                &mut app,
                vec![
                    summary("bot-a", "Bot A", false),
                    summary("bot-b", "Bot B", false),
                ],
            );
            assert_eq!(
                app.selected_bot_id(),
                Some(if expected_index == 0 {
                    "bot-a"
                } else {
                    "bot-b"
                }),
                "preferred {preferred:?}"
            );
            let commands = app.drain_commands();
            assert!(matches!(
                commands.as_slice(),
                [BridgeCommand::LoadHistory {
                    cursor: None,
                    limit: 200,
                    ..
                }]
            ));
            if preferred.is_empty() {
                assert_ne!(app.notice, Some(Notice::ConfigMissingFallback));
            }
        }

        let mut missing = init_app("missing-bot");
        let _ = missing.drain_commands();
        let _ = missing.drain_osc();
        load_catalog(
            &mut missing,
            vec![
                summary("bot-a", "Bot A", false),
                summary("bot-b", "Bot B", false),
            ],
        );
        assert_eq!(missing.selected_bot_id(), Some("bot-a"));
        assert_eq!(
            missing.notice,
            Some(Notice::BotNotFound {
                wanted: "missing-bot".to_owned()
            })
        );

        let mut empty = init_app("missing-bot");
        let _ = empty.drain_commands();
        let _ = empty.drain_osc();
        load_catalog(&mut empty, Vec::new());
        assert!(empty.bots.is_empty());
        assert_eq!(empty.selected_bot, None);
        assert!(empty.drain_commands().is_empty());
        assert_eq!(empty.selected_status(), BotRowStatus::Idle);
    }

    #[test]
    fn bot_status_sources_only_selected_bot_reflects_local_waiting_and_errors() {
        let mut app = ready_app();
        assert_eq!(app.bot_status(0), BotRowStatus::Idle);
        assert_eq!(app.bot_status(1), BotRowStatus::Working);
        let (request_id, epoch) = send_text(&mut app, "run please");
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("approval", "a1", "allow?", true),
            },
        );
        assert_eq!(app.bot_status(0), BotRowStatus::WaitingApproval);
        assert_eq!(app.bot_status(1), BotRowStatus::Working);

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("question", "q1", "which?", true),
            },
        );
        assert_eq!(app.bot_status(0), BotRowStatus::WaitingQuestion);

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:3"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("secret", "s1", "secret?", false),
            },
        );
        assert_eq!(app.bot_status(0), BotRowStatus::WaitingExternal);

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:4"),
            RunEvent::RunResumed {
                run_id: "run-1".to_owned(),
                status: Some("running".to_owned()),
            },
        );
        assert_eq!(app.bot_status(0), BotRowStatus::Working);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:5"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "ok".to_owned(),
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:6"),
            RunEvent::RunCompleted {
                run_id: "run-1".to_owned(),
                output: RunOutput::default(),
                error: None,
            },
        );
        assert_eq!(app.bot_status(0), BotRowStatus::Done);
        assert_eq!(app.bot_status(1), BotRowStatus::Working);
        app.round_outcome = Some(RoundOutcome::Failed { msg: None });
        assert_eq!(app.bot_status(0), BotRowStatus::Error);
        assert_eq!(app.bot_status(1), BotRowStatus::Working);
        app.connection = ConnectionState::Failed(UiError::Config(ConfigProblem::Invalid));
        assert_eq!(app.bot_status(0), BotRowStatus::Error);
        assert_eq!(app.bot_status(1), BotRowStatus::Working);
    }

    #[test]
    fn switching_bot_resets_conversation_epoch_and_emits_idle_with_title() {
        let mut app = ready_app();
        assert_eq!(app.selected_bot_id(), Some("bot-a"));
        let old_epoch = app.epoch;
        app.conversation.timeline.push(ChatEntry {
            id: 900,
            role: ChatRole::User,
            text: "old".to_owned(),
            source: EntrySource::LiveUser,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        app.on_key(plain(KeyCode::Tab));
        assert_eq!(app.selected_bot_id(), Some("bot-b"));
        assert_eq!(app.epoch, old_epoch + 1);
        assert!(app.conversation.timeline.is_empty());
        assert!(app.conversation.history_initial_loading);
        assert!(!app.conversation.history_initial_done);
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::LoadHistory {
                epoch,
                bot_id,
                cursor: None,
                limit: 200,
            }] if *epoch == app.epoch && bot_id == "bot-b"
        ));
        let sequences = app.drain_osc();
        assert!(sequences[0].contains("state=idle"));
        assert_eq!(osc_decoded(&sequences[0], "title"), "Bot B");
        assert!(sequences
            .last()
            .is_some_and(|seq| seq.contains("state=working")));

        app.on_key(plain(KeyCode::BackTab));
        assert_eq!(app.selected_bot_id(), Some("bot-a"));
        assert_eq!(app.epoch, old_epoch + 2);
        let _ = app.drain_commands();
        let _ = app.drain_osc();

        finish_history(&mut app, vec![], None);
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        let (_req, _epoch) = send_text(&mut app, "busy");
        let _ = app.drain_osc();
        app.on_key(plain(KeyCode::Tab));
        assert_eq!(app.selected_bot_id(), Some("bot-a"));
        assert!(matches!(app.notice, Some(Notice::Message(_))));
        assert!(app.drain_commands().is_empty());
    }

    #[test]
    fn send_requires_finished_history_and_tracks_active_run() {
        let mut app = init_app("bot-a");
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        load_catalog(&mut app, vec![summary("bot-a", "Bot A", false)]);
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        assert!(app.conversation.history_initial_loading);
        assert!(!app.conversation.history_initial_done);

        app.input.set_value("hello");
        app.on_key(plain(KeyCode::Enter));
        assert!(app.active_run.is_none());
        assert!(app.drain_commands().is_empty());
        assert_eq!(app.input.value(), "hello");
        assert!(matches!(app.notice, Some(Notice::Message(_))));

        finish_history(&mut app, vec![], None);
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        let (request_id, epoch) = send_text(&mut app, "hello");
        assert_eq!(app.input.value(), "");
        assert_eq!(app.conversation.timeline.len(), 2);
        assert_eq!(app.conversation.timeline[0].role, ChatRole::User);
        assert_eq!(app.conversation.timeline[0].text, "hello");
        assert_eq!(app.conversation.timeline[0].source, EntrySource::LiveUser);
        assert_eq!(app.conversation.timeline[1].role, ChatRole::Assistant);
        assert!(app.conversation.timeline[1].streaming);
        let active = app.active_run.as_ref().expect("active run");
        assert_eq!(active.request_id, request_id);
        assert_eq!(active.epoch, epoch);
        assert_eq!(active.phase, RunPhase::Starting);
        assert_eq!(active.bot_id, "bot-a");
        let sequences = app.drain_osc();
        assert!(sequences
            .last()
            .is_some_and(|seq| seq.contains("state=working")));

        app.input.set_value("second");
        app.on_key(plain(KeyCode::Enter));
        assert!(app.drain_commands().is_empty());
        assert_eq!(app.input.value(), "second");
        assert!(matches!(app.notice, Some(Notice::Message(_))));

        app.input.set_value("   ");
        app.on_key(plain(KeyCode::Enter));
        assert!(app.drain_commands().is_empty());
    }

    #[test]
    fn stream_delta_human_required_respond_and_terminal_lifecycle() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "hello");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Streaming)
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: Some("sess-1".to_owned()),
                part_id: None,
                task_id: None,
                turn: Some(1),
            },
        );
        assert_eq!(
            app.active_run
                .as_ref()
                .and_then(|run| run.run_id.as_deref()),
            Some("run-1")
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "你".to_owned(),
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:3"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "好".to_owned(),
            },
        );
        assert_eq!(app.conversation.timeline[1].text, "你好");
        // 重复 seq 与陈旧 request_id 均被忽略。
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "!".to_owned(),
            },
        );
        assert_eq!(app.conversation.timeline[1].text, "你好");
        frame(
            &mut app,
            request_id + 100,
            epoch,
            Some("run-1:4"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "x".to_owned(),
            },
        );
        assert_eq!(app.conversation.timeline[1].text, "你好");
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:4"),
            RunEvent::Unknown {
                event: "ignored.event".to_owned(),
                run_id: Some("run-1".to_owned()),
                data: json!({}),
            },
        );

        let approval = pending_json("approval", "act-1", "允许执行工具？", true);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:5"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: approval.clone(),
            },
        );
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::WaitingHuman)
        );
        assert!(matches!(app.modal, Some(ModalState::Approval { .. })));
        let blocked = app.drain_osc();
        assert!(blocked
            .iter()
            .any(|seq| seq.contains("state=blocked") && seq.contains("kind=permission")));

        // 默认拒绝；Up 选中允许后 Enter 提交。
        app.on_key(plain(KeyCode::Up));
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let respond_request = match commands.as_slice() {
            [BridgeCommand::Respond {
                request_id,
                epoch: command_epoch,
                bot_id,
                run_id,
                action_id,
                answer: RespondAnswer::Approval(ApprovalChoice::Allow),
            }] => {
                assert_eq!(*command_epoch, epoch);
                assert_eq!(bot_id, "bot-a");
                assert_eq!(run_id, "run-1");
                assert_eq!(action_id, "act-1");
                *request_id
            }
            other => panic!("unexpected respond command {other:?}"),
        };
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        app.on_key(plain(KeyCode::Enter));
        assert!(app.drain_commands().is_empty(), "duplicate submit ignored");

        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: respond_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "act-1".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 403,
                code: Some("api/scope-required".to_owned()),
                message: Some("missing approval scope".to_owned()),
            }),
        });
        assert!(app.active_run.is_some());
        assert!(app.modal.is_some(), "403 must not pretend success");
        let debug = format!("{:?}", app.modal);
        assert!(
            debug.contains("scope_required") || debug.contains("Scope") || debug.contains("scope")
        );
        assert!(!app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let second_respond = match commands.as_slice() {
            [BridgeCommand::Respond { request_id, .. }] => *request_id,
            other => panic!("unexpected retry command {other:?}"),
        };
        assert_ne!(second_respond, respond_request);

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:6"),
            RunEvent::RunResumed {
                run_id: "run-1".to_owned(),
                status: Some("running".to_owned()),
            },
        );
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.is_none()));
        assert!(app.modal.is_none());
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: second_respond,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "act-1".to_owned(),
            result: Ok(running_view(None)),
        });
        assert!(app.active_run.is_some(), "late respond result ignored");

        let mut question_action = pending_json("question", "q-1", "选哪个？", true);
        question_action.options = vec![
            PendingOption {
                label: "A".to_owned(),
                description: None,
            },
            PendingOption {
                label: "B".to_owned(),
                description: None,
            },
        ];
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:7"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: question_action,
            },
        );
        assert!(matches!(app.modal, Some(ModalState::Question { .. })));
        app.on_key(plain(KeyCode::Down));
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let question_request = match commands.as_slice() {
            [BridgeCommand::Respond {
                request_id,
                answer: RespondAnswer::Selected(labels),
                ..
            }] => {
                assert_eq!(labels, &vec!["B".to_owned()]);
                *request_id
            }
            other => panic!("unexpected question command {other:?}"),
        };
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: question_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "q-1".to_owned(),
            result: Ok(running_view(None)),
        });
        assert!(app.modal.is_none());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.is_none()));
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Streaming)
        );

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:8"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "最终".to_owned(),
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:9"),
            RunEvent::RunCompleted {
                run_id: "run-1".to_owned(),
                output: RunOutput {
                    text: "你好最终完成".to_owned(),
                    ..RunOutput::default()
                },
                error: None,
            },
        );
        assert!(app.active_run.is_none());
        assert!(app.modal.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Completed));
        assert_eq!(app.conversation.timeline[1].text, "你好最终完成");
        assert!(!app.conversation.timeline[1].streaming);
        let done = app.drain_osc();
        assert!(done.iter().any(|seq| seq.contains("state=done")));
        app.sync_osc();
        assert!(app.drain_osc().is_empty(), "done stays terminal");
        app.on_bridge_event(BridgeEvent::StreamFinished {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
        });
        app.sync_osc();
        assert!(app.drain_osc().is_empty());
        assert!(app
            .drain_osc()
            .iter()
            .all(|seq| !seq.contains("state=idle")));
    }

    #[test]
    fn run_failed_stopped_and_no_latch_projection_osc_behavior() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "fail please");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "partial".to_owned(),
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::RunFailed {
                run_id: "run-1".to_owned(),
                output: RunOutput::default(),
                error: Some(RunError {
                    code: Some("x".to_owned()),
                    message: Some("boom unit-secret dsb_live_abc".to_owned()),
                }),
            },
        );
        assert!(app.active_run.is_none());
        assert_eq!(
            app.round_outcome,
            Some(RoundOutcome::Failed {
                msg: Some("boom *** ***".to_owned())
            })
        );
        let error_entry = app.conversation.timeline.last().expect("error entry");
        assert_eq!(error_entry.role, ChatRole::Error);
        assert!(!error_entry.text.contains("unit-secret"));
        assert!(!error_entry.text.contains("dsb_live_"));
        let sequences = app.drain_osc();
        let error_seq = sequences
            .iter()
            .find(|seq| seq.contains("state=error"))
            .expect("error osc");
        let msg = osc_decoded(error_seq, "msg");
        assert!(!msg.contains("unit-secret"));
        assert!(!msg.contains("dsb_live_"));
        app.sync_osc();
        assert!(app.drain_osc().is_empty());

        let (request_id, epoch) = send_text(&mut app, "stop please");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-2:1"),
            RunEvent::Delta {
                run_id: "run-2".to_owned(),
                session_id: None,
                text: "partial".to_owned(),
            },
        );
        app.on_key(ctrl('x'));
        app.on_key(ctrl('x'));
        let _ = app.drain_commands();
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-2:2"),
            RunEvent::RunStopped {
                run_id: "run-2".to_owned(),
                output: RunOutput::default(),
                error: None,
            },
        );
        assert!(app.active_run.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Stopped));
        let sequences = app.drain_osc();
        assert!(sequences.iter().any(|seq| seq.contains("state=idle")));
        assert!(!sequences.iter().any(|seq| seq.contains("state=done")));

        // 没有观察到 live working 时，Completed 只是历史/投影，不报 done。
        let mut projection = ready_app();
        projection.round_outcome = Some(RoundOutcome::Completed);
        projection.sync_osc();
        let sequences = projection.drain_osc();
        assert!(sequences.iter().all(|seq| !seq.contains("state=done")));
    }

    #[test]
    fn cancel_paths_with_and_without_run_id_and_modal_cancel() {
        let mut app = ready_app();
        let (request_id, _epoch) = send_text(&mut app, "no run id yet");
        let _ = app.drain_osc();
        app.on_key(ctrl('x'));
        app.on_key(ctrl('x'));
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::AbortStream { request_id: stream_id }] if *stream_id == request_id
        ));
        assert!(app.active_run.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Stopped));
        assert!(app
            .conversation
            .timeline
            .iter()
            .any(|entry| entry.text == i18n::t("tui.chat.aborted_before_run_id")));
        assert!(app.drain_osc().iter().any(|seq| seq.contains("state=idle")));

        let (request_id, epoch) = send_text(&mut app, "cancel with id");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-3:1"),
            RunEvent::RunStarted {
                run_id: "run-3".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        let approval = pending_json("approval", "act-3", "cancel while modal?", true);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-3:2"),
            RunEvent::HumanRequired {
                run_id: "run-3".to_owned(),
                pending_action: approval,
            },
        );
        app.on_key(ctrl('x'));
        app.on_key(ctrl('x'));
        let commands = app.drain_commands();
        let cancel_request = match commands.as_slice() {
            [BridgeCommand::CancelRun {
                request_id,
                epoch: command_epoch,
                bot_id,
                run_id,
            }] => {
                assert_eq!(*command_epoch, epoch);
                assert_eq!(bot_id, "bot-a");
                assert_eq!(run_id, "run-3");
                *request_id
            }
            other => panic!("unexpected cancel command {other:?}"),
        };
        assert!(app.modal.is_some());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.cancel_requested));

        app.on_bridge_event(BridgeEvent::CancelFinished {
            request_id: cancel_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-3".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 500,
                code: None,
                message: Some("cancel failed".to_owned()),
            }),
        });
        assert!(app.active_run.is_some());
        assert!(app.modal.is_some());
        assert!(!app
            .active_run
            .as_ref()
            .is_some_and(|run| run.cancel_requested));
        assert!(app
            .conversation
            .timeline
            .iter()
            .any(|entry| entry.role == ChatRole::Error));

        app.on_key(ctrl('x'));
        app.on_key(ctrl('x'));
        let commands = app.drain_commands();
        let cancel_request = match commands.as_slice() {
            [BridgeCommand::CancelRun { request_id, .. }] => *request_id,
            other => panic!("unexpected retry cancel {other:?}"),
        };
        app.on_bridge_event(BridgeEvent::CancelFinished {
            request_id: cancel_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-3".to_owned(),
            result: Ok(terminal_view("stopped")),
        });
        assert!(app.active_run.is_none());
        assert!(app.modal.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Stopped));
        let sequences = app.drain_osc();
        assert!(sequences.iter().any(|seq| seq.contains("state=idle")));

        // 404 取消视为已结束并清理 active。
        let (request_id, epoch) = send_text(&mut app, "cancel 404");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-4:1"),
            RunEvent::RunStarted {
                run_id: "run-4".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        app.on_key(ctrl('x'));
        app.on_key(ctrl('x'));
        let commands = app.drain_commands();
        let cancel_request = match commands.as_slice() {
            [BridgeCommand::CancelRun { request_id, .. }] => *request_id,
            other => panic!("unexpected cancel {other:?}"),
        };
        app.on_bridge_event(BridgeEvent::CancelFinished {
            request_id: cancel_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-4".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 404,
                code: Some("run/not-found".to_owned()),
                message: None,
            }),
        });
        assert!(app.active_run.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Stopped));
    }

    #[test]
    fn stream_interruption_resume_and_stream_finished_fallback() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "resume me");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "partial".to_owned(),
            },
        );
        app.on_bridge_event(BridgeEvent::StreamInterrupted {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: Some("run-1".to_owned()),
            last_event_id: Some("run-1:2".to_owned()),
            error: DsBotApiError::Network("connection reset".to_owned()),
            can_resume: true,
        });
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Interrupted)
        );
        assert_eq!(app.round_outcome, Some(RoundOutcome::Interrupted));
        assert_eq!(app.conversation.timeline[1].text, "partial");
        assert!(app.drain_osc().iter().any(|seq| seq.contains("state=idle")));
        assert_eq!(app.selected_status(), BotRowStatus::Interrupted);

        app.on_key(ctrl('r'));
        let commands = app.drain_commands();
        let (resume_request, resume_last_id) = commands
            .iter()
            .find_map(|command| match command {
                BridgeCommand::ResumeRun {
                    request_id,
                    run_id,
                    last_event_id,
                    ..
                } => {
                    assert_eq!(run_id, "run-1");
                    Some((*request_id, last_event_id.clone()))
                }
                _ => None,
            })
            .expect("ResumeRun command");
        assert_eq!(resume_last_id.as_deref(), Some("run-1:2"));
        assert!(commands
            .iter()
            .any(|command| matches!(command, BridgeCommand::RefreshCatalog { .. })));
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Resuming)
        );
        let catalog_id = app.catalog_request_id.expect("refresh request id");
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(catalog_id),
            phase: ConnectionPhase::Connected,
        });
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: catalog_id,
            bots: vec![
                summary("bot-a", "Bot A", false),
                summary("bot-b", "Bot B", true),
            ],
            health: None,
            error: None,
        });
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        stream_opened(&mut app, resume_request, epoch, true);
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Streaming)
        );
        frame(
            &mut app,
            resume_request,
            epoch,
            Some("run-1:3"),
            RunEvent::RunCompleted {
                run_id: "run-1".to_owned(),
                output: RunOutput::default(),
                error: None,
            },
        );
        assert!(app.active_run.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Completed));
        let sequences = app.drain_osc();
        assert!(sequences.iter().any(|seq| seq.contains("state=done")));

        // 非可续流中断清理 active；无终态的 StreamFinished 转为可续流中断。
        let (request_id, epoch) = send_text(&mut app, "non resumable");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-2:1"),
            RunEvent::RunStarted {
                run_id: "run-2".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        app.on_bridge_event(BridgeEvent::StreamInterrupted {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: Some("run-2".to_owned()),
            last_event_id: None,
            error: DsBotApiError::Http {
                status: 403,
                code: Some("api/scope-required".to_owned()),
                message: None,
            },
            can_resume: false,
        });
        assert!(app.active_run.is_none());
        assert_eq!(app.round_outcome, Some(RoundOutcome::Interrupted));
        assert!(app.drain_osc().iter().any(|seq| seq.contains("state=idle")));

        let (request_id, epoch) = send_text(&mut app, "stream finished");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-3:1"),
            RunEvent::RunStarted {
                run_id: "run-3".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        app.on_bridge_event(BridgeEvent::StreamFinished {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
        });
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Interrupted)
        );
        assert_eq!(app.round_outcome, Some(RoundOutcome::Interrupted));
    }

    #[test]
    fn history_mapping_first_page_duplicate_seq_and_earlier_prepend_during_stream() {
        let mut app = ready_app();
        let mut items = vec![
            item("user", "你好", Some(1)),
            item("bot", "回复", Some(2)),
            item("answer", "答案", Some(3)),
            item("post", "帖子", Some(4)),
        ];
        items[0].time = Some(json!({"ts": 1}));
        let mut view_item = item("view", "", Some(5));
        view_item.title = Some("视图标题".to_owned());
        view_item.view = Some(json!({"kind": "view"}));
        items.push(view_item);
        let mut closed = item("closed", "", Some(6));
        closed.extra.insert(
            "question".to_owned(),
            json!({"question": "问题？", "detail": "详情"}),
        );
        items.push(closed);
        items.push(item("divider", "", Some(7)));
        items.push(item("mystery", "未知文本", Some(8)));
        let mut titled_closed = item("closed", "", Some(9));
        titled_closed.title = Some("已关闭".to_owned());
        items.push(titled_closed);
        let mut attachment = item("bot", "带附件", Some(10));
        attachment.images = Some(2);
        attachment.image_refs = vec![json!({})];
        attachment.file_refs = vec![json!({}), json!({})];
        items.push(attachment);
        let mut attachment_only = item("bot", "", Some(11));
        attachment_only.images = Some(1);
        items.push(attachment_only);
        let cursor = HistoryCursor {
            part: 1,
            before_seq: Some(0),
        };
        finish_history(&mut app, items, Some(cursor.clone()));
        assert!(app.conversation.history_initial_done);
        assert!(!app.conversation.history_initial_loading);
        assert!(app.conversation.history_loaded);
        assert_eq!(app.conversation.history_cursor, Some(cursor.clone()));
        let timeline = &app.conversation.timeline;
        assert_eq!(timeline.len(), 10);
        assert_eq!(timeline[0].role, ChatRole::User);
        assert_eq!(timeline[0].text, "你好");
        assert_eq!(timeline[0].seq, Some(1));
        assert_eq!(timeline[1].role, ChatRole::Assistant);
        assert_eq!(timeline[1].seq, Some(2));
        assert_eq!(timeline[2].role, ChatRole::Assistant);
        assert_eq!(timeline[3].role, ChatRole::System);
        assert_eq!(timeline[4].text, "视图标题");
        assert!(timeline[5].text.contains("问题？"));
        assert!(timeline[5].text.contains("详情"));
        assert_eq!(timeline[6].text, "未知文本");
        assert_eq!(timeline[6].role, ChatRole::System);
        assert_eq!(timeline[7].text, "已关闭");
        assert_eq!(timeline[7].role, ChatRole::System);
        assert_eq!(timeline[8].role, ChatRole::Assistant);
        assert!(timeline[8].text.contains("2"));
        assert_eq!(timeline[9].role, ChatRole::Assistant);
        assert!(timeline[9].text.contains(&i18n::t_args(
            "tui.attachments.hint",
            &[("images", "1"), ("files", "0")]
        )));
        let attachment_entry = timeline
            .iter()
            .find(|entry| entry.text.starts_with("带附件"))
            .expect("attachment entry");
        assert!(attachment_entry.text.contains("2"));
        assert!(attachment_entry.text.contains(
            &i18n::t("tui.attachments.hint")
                .chars()
                .take(3)
                .collect::<String>()
        ));
        assert!(!timeline.iter().any(|entry| entry.text.is_empty()));
        let _ = app.drain_commands();
        let _ = app.drain_osc();

        // 活跃 run 期间 PageUp 加载更早页：前置不破坏 assistant_entry_id。
        let (request_id, epoch) = send_text(&mut app, "live");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        let assistant_id = app.active_run.as_ref().expect("active").assistant_entry_id;
        app.scroll.max_scroll = 12;
        app.scroll.viewport_lines = 5;
        app.scroll.scroll_back = 12;
        app.on_key(plain(KeyCode::PageUp));
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::LoadHistory { epoch: command_epoch, cursor: Some(requested), limit: 200, .. }]
                if *command_epoch == epoch && *requested == cursor
        ));
        assert!(app.conversation.history_earlier_loading);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "delta".to_owned(),
            },
        );
        assert_eq!(
            app.conversation
                .timeline
                .iter()
                .find(|entry| entry.id == assistant_id)
                .expect("assistant entry")
                .text,
            "delta"
        );
        let next_cursor = HistoryCursor {
            part: 1,
            before_seq: None,
        };
        let mut repeated = item("user", "你好", Some(1));
        repeated.time = Some(json!({"ts": 1}));
        deliver_history(
            &mut app,
            Some(cursor.clone()),
            Ok(HistoryResponse {
                bot_id: "bot-a".to_owned(),
                items: vec![
                    item("user", "更早", Some(0)),
                    repeated,
                    item("user", "更早", Some(0)),
                ],
                cursor: Some(next_cursor.clone()),
            }),
        );
        assert!(!app.conversation.history_earlier_loading);
        assert_eq!(app.conversation.history_cursor, Some(next_cursor));
        assert_eq!(app.conversation.timeline[0].text, "更早");
        assert_eq!(app.conversation.timeline[0].source, EntrySource::History);
        assert_eq!(
            app.conversation
                .timeline
                .iter()
                .filter(|entry| entry.text == "你好")
                .count(),
            1,
            "duplicate seq deduped against existing history"
        );
        assert_eq!(
            app.conversation
                .timeline
                .iter()
                .find(|entry| entry.id == assistant_id)
                .expect("assistant entry preserved")
                .text,
            "delta"
        );
    }

    #[test]
    fn history_first_page_fingerprint_dedup_and_reload_removes_matching_live_entries() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "你好");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::Delta {
                run_id: "run-1".to_owned(),
                session_id: None,
                text: "回复".to_owned(),
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::RunCompleted {
                run_id: "run-1".to_owned(),
                output: RunOutput {
                    text: "回复".to_owned(),
                    ..RunOutput::default()
                },
                error: None,
            },
        );
        let _ = app.drain_osc();
        app.append_entry(
            ChatRole::User,
            "未入历史".to_owned(),
            EntrySource::LiveUser,
            None,
            None,
        );
        app.append_entry(
            ChatRole::System,
            "系统条目".to_owned(),
            EntrySource::System,
            None,
            None,
        );
        app.on_key(ctrl('l'));
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::LoadHistory { cursor: None, .. }]
        ));
        assert!(app.conversation.history_initial_loading);
        assert!(!app.conversation.history_initial_done);
        let mut user_item = item("user", "你好", Some(10));
        user_item.time = Some(json!({"ts": 10}));
        let bot_item = item("bot", "回复", Some(11));
        finish_history(&mut app, vec![user_item, bot_item], None);
        let timeline = &app.conversation.timeline;
        assert_eq!(timeline.len(), 4);
        assert_eq!(timeline[0].role, ChatRole::User);
        assert_eq!(timeline[0].text, "你好");
        assert_eq!(timeline[0].source, EntrySource::History);
        assert_eq!(timeline[0].seq, Some(10));
        assert_eq!(timeline[0].time, Some(json!({"ts": 10})));
        assert_eq!(timeline[1].role, ChatRole::Assistant);
        assert_eq!(timeline[1].text, "回复");
        assert_eq!(timeline[1].source, EntrySource::History);
        assert_eq!(timeline[2].text, "未入历史");
        assert_eq!(timeline[2].source, EntrySource::LiveUser);
        assert_eq!(timeline[3].text, "系统条目");
        assert_eq!(timeline[3].source, EntrySource::System);
        assert_eq!(
            timeline
                .iter()
                .filter(|entry| entry.role == ChatRole::User && entry.text == "你好")
                .count(),
            1
        );
        assert_eq!(
            timeline
                .iter()
                .filter(|entry| entry.role == ChatRole::Assistant && entry.text == "回复")
                .count(),
            1
        );
    }

    #[test]
    fn history_errors_allow_send_and_reload_during_run_is_blocked() {
        let mut app = init_app("bot-a");
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        load_catalog(&mut app, vec![summary("bot-a", "Bot A", false)]);
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        deliver_history(
            &mut app,
            None,
            Err(DsBotApiError::Http {
                status: 500,
                code: None,
                message: Some("history failed".to_owned()),
            }),
        );
        assert!(app.conversation.history_initial_done);
        assert!(app.conversation.history_error.is_some());
        assert_eq!(app.selected_status(), BotRowStatus::Error);
        send_text(&mut app, "still allowed");
        app.on_key(ctrl('l'));
        assert!(app.drain_commands().is_empty());
        assert!(matches!(app.notice, Some(Notice::Message(_))));
    }

    #[test]
    fn modal_unavailable_question_custom_and_keyboard_semantics() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "questions");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        let unavailable = pending_json("secret", "sec-1", "输入秘密", false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: unavailable,
            },
        );
        assert!(matches!(
            app.modal,
            Some(ModalState::Unavailable {
                reason: UnavailableReason::Secret,
                ..
            })
        ));
        app.on_key(plain(KeyCode::Enter));
        assert!(
            app.drain_commands().is_empty(),
            "unavailable must not submit"
        );
        assert!(matches!(app.notice, Some(Notice::Message(_))));
        app.on_key(plain(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.is_some()));
        app.on_key(ctrl('a'));
        assert!(app.modal.is_some());
        app.on_key(ctrl('q'));
        assert!(app.take_quit().is_none());
        assert!(app.modal.is_some());
        app.on_key(plain(KeyCode::Esc));
        assert!(app.modal.is_none());

        let mut question = pending_json("question", "q-2", "自定义？", true);
        question.options = vec![PendingOption {
            label: "选项一".to_owned(),
            description: Some("说明".to_owned()),
        }];
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:3"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: question,
            },
        );
        app.on_key(plain(KeyCode::Down));
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(app.modal, Some(ModalState::QuestionCustom { .. })));
        app.on_key(plain(KeyCode::Enter));
        assert!(app.drain_commands().is_empty());
        assert!(app.modal.is_some());
        app.on_key(plain(KeyCode::Char('自')));
        app.on_key(plain(KeyCode::Char('定')));
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let respond_request = match commands.as_slice() {
            [BridgeCommand::Respond {
                request_id,
                answer: RespondAnswer::Custom(text),
                ..
            }] => {
                assert_eq!(text, "自定");
                *request_id
            }
            other => panic!("unexpected custom answer {other:?}"),
        };
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        app.on_key(ctrl('c'));
        assert!(app.take_quit().is_none());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.cancel_requested));
        app.on_key(ctrl('c'));
        assert_eq!(app.take_quit(), Some(QuitReason::Interrupted));

        // 409 stale action 清理 pending/modal 并恢复流。
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "stale");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-2:1"),
            RunEvent::RunStarted {
                run_id: "run-2".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-2:2"),
            RunEvent::HumanRequired {
                run_id: "run-2".to_owned(),
                pending_action: pending_json("approval", "act-x", "allow?", true),
            },
        );
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let _respond_request = match commands.as_slice() {
            [BridgeCommand::Respond { request_id, .. }] => *request_id,
            other => panic!("unexpected {other:?}"),
        };
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: respond_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-2".to_owned(),
            action_id: "act-x".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 409,
                code: Some("run/stale-action".to_owned()),
                message: None,
            }),
        });
        assert!(app.modal.is_none());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.is_none()));
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Streaming)
        );

        // Esc 在提交中忽略；追问自定义 Esc 返回选项列表；Ctrl+Q 普通状态退出。
        let mut app = ready_app();
        assert_eq!(app.selected_bot_id(), Some("bot-a"));
        app.on_key(plain(KeyCode::Char('q')));
        assert_eq!(app.input.value(), "q");
        assert!(app.take_quit().is_none());
        app.on_key(plain(KeyCode::Esc));
        assert!(app.take_quit().is_none());
        app.input.clear();
        app.on_key(plain(KeyCode::Enter));
        assert!(app.drain_commands().is_empty());
        app.on_key(ctrl('q'));
        assert_eq!(app.take_quit(), Some(QuitReason::Normal));
        assert_eq!(QuitReason::Normal.exit_code(), 0);

        let mut help_app = ready_app();
        help_app.on_key(plain(KeyCode::F(1)));
        assert!(help_app.help_open);
        help_app.on_key(plain(KeyCode::Down));
        assert_eq!(help_app.help_scroll, 0);
        help_app.help_max_scroll = 10;
        help_app.on_key(plain(KeyCode::Down));
        assert_eq!(help_app.help_scroll, 1);
        help_app.on_key(plain(KeyCode::PageDown));
        help_app.on_key(plain(KeyCode::Esc));
        assert!(!help_app.help_open);
        help_app.on_key(plain(KeyCode::F(1)));
        help_app.on_key(plain(KeyCode::F(1)));
        assert!(!help_app.help_open);

        let mut scroll_app = ready_app();
        scroll_app.scroll.max_scroll = 5;
        scroll_app.scroll.viewport_lines = 2;
        scroll_app.on_key(plain(KeyCode::Up));
        assert_eq!(scroll_app.scroll.scroll_back, 1);
        assert!(!scroll_app.scroll.follow);
        scroll_app.on_key(plain(KeyCode::PageDown));
        assert_eq!(scroll_app.scroll.scroll_back, 0);
        scroll_app.on_key(plain(KeyCode::PageUp));
        assert_eq!(scroll_app.scroll.scroll_back, 2);
        scroll_app.on_key(key(KeyCode::End, KeyModifiers::CONTROL));
        assert!(scroll_app.scroll.follow);
        assert_eq!(scroll_app.scroll.scroll_back, 0);
    }

    #[test]
    fn blocked_kind_mapping_and_sanitize_display_text() {
        for (kind, can_api, expected) in [
            ("approval", true, BlockedKind::Permission),
            ("question", true, BlockedKind::Question),
            ("view", true, BlockedKind::Question),
            ("secret", false, BlockedKind::Auth),
            ("browser_hold", false, BlockedKind::Auth),
            ("unknown", false, BlockedKind::Auth),
            ("unknown", true, BlockedKind::Question),
        ] {
            let action = pending_json(kind, "a", "s", can_api);
            assert_eq!(
                App::blocked_kind_for(&action),
                expected,
                "kind={kind} can_api={can_api}"
            );
        }
        let raw = "\u{1b}[31m红\r\n\t蓝\u{7f}\u{1}";
        let sanitized = sanitize_display_text(raw);
        assert!(!sanitized.contains('\u{1b}'));
        assert!(!sanitized.contains('\u{7}'));
        assert!(sanitized.contains("红\n"));
        assert!(sanitized.contains("    蓝"));
        let long = "a".repeat(200_100);
        let truncated = sanitize_display_text(&long);
        assert!(truncated.ends_with(&i18n::t("tui.chat.truncated")));
    }

    #[test]
    fn osc_pending_summary_redacts_secret_and_controls() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "secret run");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json(
                    "approval",
                    "act-s",
                    "use unit-secret and dsb_live_abc\u{1b}\nds_bot_token = \"hidden\"",
                    true,
                ),
            },
        );
        let sequences = app.drain_osc();
        let blocked = sequences
            .iter()
            .find(|seq| seq.contains("state=blocked"))
            .expect("blocked sequence");
        assert!(blocked.contains("app=dsh-glance"));
        assert!(blocked.contains("kind=permission"));
        let msg = osc_decoded(blocked, "msg");
        assert!(!msg.contains("unit-secret"));
        assert!(!msg.contains("dsb_live_"));
        assert!(!msg.contains("hidden"));
        assert!(!msg.contains('\u{1b}'));
        assert!(!msg.contains('\n'));
    }

    #[test]
    fn history_same_seq_blocks_cross_part_structured_entries_and_attachment_only() {
        let mut app = ready_app();
        let mut first_block = item("bot", "第一段", Some(1));
        first_block.time = Some(json!({"ts": 1}));
        let mut second_block = item("bot", "第二段", Some(1));
        second_block.time = Some(json!({"ts": 1}));
        let cursor = HistoryCursor {
            part: 1,
            before_seq: Some(1),
        };
        finish_history(&mut app, vec![first_block, second_block], Some(cursor));
        assert_eq!(
            app.conversation
                .timeline
                .iter()
                .filter(|entry| entry.seq == Some(1))
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            vec!["第一段", "第二段"],
            "multi-block assistant message with the same event seq must keep every block"
        );

        // 不同 part（part 0）里同样 seq=1 的消息必须保留，不能与当前 part 冲突被丢弃。
        let mut earlier = item("user", "其他 part", Some(1));
        earlier.time = Some(json!({"ts": 1}));
        deliver_history(
            &mut app,
            Some(HistoryCursor {
                part: 0,
                before_seq: None,
            }),
            Ok(HistoryResponse {
                bot_id: "bot-a".to_owned(),
                items: vec![earlier],
                cursor: None,
            }),
        );
        assert!(app
            .conversation
            .timeline
            .iter()
            .any(|entry| entry.text == "其他 part"));
        assert_eq!(
            app.conversation
                .timeline
                .iter()
                .filter(|entry| entry.seq == Some(1))
                .count(),
            3
        );

        let mut structured = ready_app();
        let mut answer = item("answer", "", Some(2));
        answer.extra.insert(
            "questions".to_owned(),
            json!([{"id": "q1", "question": "选哪个？", "options": ["A", "B"]}]),
        );
        answer.extra.insert(
            "answers".to_owned(),
            json!([{"id": "q1", "selected": ["A"]}]),
        );
        let mut post = item("post", "", Some(3));
        post.extra
            .insert("texts".to_owned(), json!(["帖子一", "帖子二"]));
        let mut event = item("event", "", Some(4));
        event.extra.insert("role".to_owned(), json!("request"));
        event.extra.insert("name".to_owned(), json!("瑞树"));
        let mut event_generic = item("event", "", Some(5));
        event_generic
            .extra
            .insert("role".to_owned(), json!("reply"));
        let mut attachment_only = item("user", "", Some(6));
        attachment_only.images = Some(1);
        finish_history(
            &mut structured,
            vec![answer, post, event, event_generic, attachment_only],
            None,
        );
        let timeline = &structured.conversation.timeline;
        assert_eq!(timeline.len(), 5);
        assert_eq!(
            timeline[0].text,
            i18n::t_args(
                "tui.history.answer_qa",
                &[("question", "选哪个？"), ("answer", "A")]
            )
        );
        assert_eq!(timeline[0].role, ChatRole::Assistant);
        assert_eq!(timeline[1].text, "帖子一\n帖子二");
        assert_eq!(timeline[1].role, ChatRole::System);
        assert_eq!(
            timeline[2].text,
            i18n::t_args(
                "tui.history.event_with_name",
                &[("role", "request"), ("name", "瑞树")]
            )
        );
        assert_eq!(
            timeline[3].text,
            i18n::t_args("tui.history.event", &[("role", "reply")])
        );
        assert_eq!(
            timeline[4].text,
            i18n::t_args("tui.attachments.hint", &[("images", "1"), ("files", "0")])
        );
        assert_eq!(timeline[4].role, ChatRole::User);
    }

    #[test]
    fn reload_history_increments_epoch_and_drops_inflight_earlier_page() {
        let mut app = ready_app();
        let cursor = HistoryCursor {
            part: 1,
            before_seq: Some(0),
        };
        finish_history(
            &mut app,
            vec![item("user", "首页", Some(2))],
            Some(cursor.clone()),
        );
        let old_epoch = app.epoch;
        app.scroll.max_scroll = 10;
        app.scroll.viewport_lines = 2;
        app.scroll.scroll_back = 10;
        app.on_key(plain(KeyCode::PageUp));
        let commands = app.drain_commands();
        assert!(matches!(
            commands.as_slice(),
            [BridgeCommand::LoadHistory { epoch, cursor: Some(_), .. }] if *epoch == old_epoch
        ));
        assert!(app.conversation.history_earlier_loading);

        app.on_key(ctrl('l'));
        let commands = app.drain_commands();
        let new_epoch = match commands.as_slice() {
            [BridgeCommand::LoadHistory {
                epoch,
                bot_id,
                cursor: None,
                limit: 200,
            }] => {
                assert_eq!(bot_id, "bot-a");
                *epoch
            }
            other => panic!("unexpected commands {other:?}"),
        };
        assert_eq!(new_epoch, old_epoch + 1);
        assert!(app.conversation.history_initial_loading);
        assert!(!app.conversation.history_earlier_loading);

        // 旧 epoch 的在途更早页响应（即使先到或后到）必须被丢弃。
        let stale_cursor = cursor.clone();
        app.on_bridge_event(BridgeEvent::HistoryLoaded {
            epoch: old_epoch,
            bot_id: "bot-a".to_owned(),
            requested_cursor: Some(stale_cursor),
            result: Ok(HistoryResponse {
                bot_id: "bot-a".to_owned(),
                items: vec![item("user", "迟到旧页", Some(1))],
                cursor: Some(HistoryCursor {
                    part: 0,
                    before_seq: None,
                }),
            }),
        });
        assert_eq!(
            app.conversation.timeline.len(),
            1,
            "stale earlier page must not prepend into the new timeline"
        );
        assert_eq!(app.conversation.timeline[0].text, "首页");
        assert!(app.conversation.history_initial_loading);

        deliver_history(
            &mut app,
            None,
            Ok(HistoryResponse {
                bot_id: "bot-a".to_owned(),
                items: vec![item("user", "新首页", Some(3))],
                cursor: None,
            }),
        );
        assert_eq!(app.conversation.timeline.len(), 1);
        assert_eq!(app.conversation.timeline[0].text, "新首页");
    }

    #[test]
    fn replacing_pending_releases_respond_submit_lock_and_same_action_modal_stays_closed() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "pending switch");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("approval", "a1", "first?", true),
            },
        );
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let old_request = match commands.as_slice() {
            [BridgeCommand::Respond {
                request_id,
                action_id,
                ..
            }] => {
                assert_eq!(action_id, "a1");
                *request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));

        // 旧应答仍在途时新 pending 替换：立即释放提交锁，新弹层可提交。
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:3"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("approval", "a2", "second?", true),
            },
        );
        assert!(!app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_request_id.is_none()));
        assert!(matches!(app.modal, Some(ModalState::Approval { .. })));
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let new_request = match commands.as_slice() {
            [BridgeCommand::Respond {
                request_id,
                action_id,
                ..
            }] => {
                assert_eq!(action_id, "a2");
                *request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_ne!(old_request, new_request);
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));

        // 旧应答迟到结果不匹配新请求，被忽略且不影响新请求的提交态。
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: old_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "a1".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 403,
                code: Some("api/scope-required".to_owned()),
                message: None,
            }),
        });
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: new_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "a2".to_owned(),
            result: Err(DsBotApiError::Http {
                status: 403,
                code: Some("api/scope-required".to_owned()),
                message: None,
            }),
        });
        assert!(!app
            .active_run
            .as_ref()
            .is_some_and(|run| run.respond_submitting));
        assert!(app.modal.is_some());

        let mut question = pending_json("question", "q1", "选哪个？", true);
        question.options = vec![
            PendingOption {
                label: "A".to_owned(),
                description: None,
            },
            PendingOption {
                label: "B".to_owned(),
                description: None,
            },
        ];
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:4"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: question.clone(),
            },
        );
        app.on_key(plain(KeyCode::Down));
        let selected_before = match app.modal {
            Some(ModalState::Question { selected, .. }) => selected,
            _ => panic!("expected question modal"),
        };
        assert_eq!(selected_before, 1);
        let mut updated = question.clone();
        updated.summary = "更新后的问题".to_owned();
        updated.options.push(PendingOption {
            label: "C".to_owned(),
            description: None,
        });
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:5"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: updated.clone(),
            },
        );
        match &app.modal {
            Some(ModalState::Question {
                action,
                selected,
                options,
                ..
            }) => {
                assert_eq!(action.summary, "更新后的问题");
                assert_eq!(options.len(), 3);
                assert_eq!(*selected, 1);
            }
            other => panic!("unexpected modal {other:?}"),
        }

        // Esc 关闭后同 actionId 的合成/重复 human.required 不得强行重开 modal；Ctrl+A 才可重开。
        app.on_key(plain(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.as_ref().is_some_and(|p| p.action_id == "q1")));
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:6"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: updated,
            },
        );
        assert!(app.modal.is_none());
        app.on_key(ctrl('a'));
        assert!(app.modal.is_some());
    }

    #[test]
    fn respond_ok_while_interrupted_keeps_phase_resumable() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "respond interrupted");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("approval", "a1", "allow?", true),
            },
        );
        app.on_key(plain(KeyCode::Enter));
        let commands = app.drain_commands();
        let respond_request = match commands.as_slice() {
            [BridgeCommand::Respond { request_id, .. }] => *request_id,
            other => panic!("unexpected {other:?}"),
        };
        app.on_bridge_event(BridgeEvent::StreamInterrupted {
            request_id,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: Some("run-1".to_owned()),
            last_event_id: Some("run-1:2".to_owned()),
            error: DsBotApiError::Network("reset".to_owned()),
            can_resume: true,
        });
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Interrupted)
        );
        app.on_bridge_event(BridgeEvent::RespondFinished {
            request_id: respond_request,
            epoch,
            bot_id: "bot-a".to_owned(),
            run_id: "run-1".to_owned(),
            action_id: "a1".to_owned(),
            result: Ok(running_view(None)),
        });
        assert!(app.active_run.is_some());
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Interrupted),
            "late respond result must not erase the resumable interrupted phase"
        );
        assert!(app
            .active_run
            .as_ref()
            .is_some_and(|run| run.pending.is_none()));
        assert!(app.modal.is_none());
        app.on_key(ctrl('r'));
        let commands = app.drain_commands();
        assert!(commands
            .iter()
            .any(|command| matches!(command, BridgeCommand::ResumeRun { .. })));
    }

    #[test]
    fn active_run_catalog_disappearance_defers_switch_until_run_ends() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "still running");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        let old_epoch = app.epoch;
        app.refresh_catalog();
        let catalog_request = app.catalog_request_id.expect("catalog request");
        let _ = app.drain_commands();
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: catalog_request,
            bots: vec![summary("bot-b", "Bot B", false)],
            health: None,
            error: None,
        });
        assert_eq!(app.selected_bot_id(), Some("bot-a"));
        assert_eq!(app.epoch, old_epoch);
        assert_eq!(app.conversation.timeline.len(), 2);
        assert!(
            app.drain_commands().is_empty(),
            "no history reload while run active"
        );
        let retained_index = app
            .selected_bot
            .expect("old bot remains selected while run active");
        assert_eq!(app.bots[retained_index].summary.id, "bot-a");

        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunCompleted {
                run_id: "run-1".to_owned(),
                output: RunOutput::default(),
                error: None,
            },
        );
        assert!(app.active_run.is_none());
        assert_eq!(app.selected_bot_id(), Some("bot-b"));
        assert_eq!(app.epoch, old_epoch + 1);
        assert!(app.conversation.timeline.is_empty());
        let commands = app.drain_commands();
        assert!(commands.iter().any(|command| matches!(
            command,
            BridgeCommand::LoadHistory { bot_id, epoch, cursor: None, .. }
                if bot_id == "bot-b" && *epoch == app.epoch
        )));
        let sequences = app.drain_osc();
        assert!(sequences.iter().any(|sequence| {
            osc_value(sequence, "title")
                .and_then(|value| STANDARD.decode(value).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .as_deref()
                == Some("Bot B")
        }));
    }

    #[test]
    fn catalog_replacement_at_same_index_still_resets_and_loads_new_history() {
        let mut app = ready_app();
        let old_epoch = app.epoch;
        app.refresh_catalog();
        let request_id = app.catalog_request_id.expect("catalog id");
        let _ = app.drain_commands();
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id,
            bots: vec![summary("bot-b", "Bot B", false)],
            health: None,
            error: None,
        });
        assert_eq!(app.selected_bot_id(), Some("bot-b"));
        assert_eq!(app.epoch, old_epoch + 1);
        assert!(app.conversation.timeline.is_empty());
        let commands = app.drain_commands();
        assert!(commands.iter().any(|command| matches!(
            command,
            BridgeCommand::LoadHistory { bot_id, cursor: None, .. } if bot_id == "bot-b"
        )));
    }

    #[test]
    fn modal_takes_keyboard_priority_over_help_and_paste_never_submits() {
        let mut app = ready_app();
        let (request_id, epoch) = send_text(&mut app, "open help then modal");
        let _ = app.drain_osc();
        stream_opened(&mut app, request_id, epoch, false);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        app.on_key(plain(KeyCode::F(1)));
        assert!(app.help_open);
        frame(
            &mut app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending_json("secret", "s1", "输入秘密", false),
            },
        );
        assert!(app.modal.is_some());
        app.on_key(plain(KeyCode::Enter));
        assert!(
            matches!(app.notice, Some(Notice::Message(_))),
            "Enter must reach the visible modal instead of hidden help"
        );
        app.on_key(plain(KeyCode::Esc));
        assert!(app.modal.is_none(), "Esc closes the modal first");
        assert!(
            app.help_open,
            "help remains underneath until its own Esc/F1"
        );
        app.on_key(plain(KeyCode::Esc));
        assert!(!app.help_open);

        let mut paste_app = ready_app();
        paste_app.on_paste("第一行\n第二行".to_owned());
        assert_eq!(paste_app.input.value(), "第一行\n第二行");
        assert!(paste_app.active_run.is_none());
        assert!(paste_app.drain_commands().is_empty());
        paste_app.input.clear();
        let (request_id, epoch) = send_text(&mut paste_app, "question");
        let _ = paste_app.drain_osc();
        stream_opened(&mut paste_app, request_id, epoch, false);
        frame(
            &mut paste_app,
            request_id,
            epoch,
            Some("run-1:1"),
            RunEvent::RunStarted {
                run_id: "run-1".to_owned(),
                session_id: None,
                part_id: None,
                task_id: None,
                turn: None,
            },
        );
        let mut question = pending_json("question", "q1", "回答？", true);
        question.options = vec![PendingOption {
            label: "A".to_owned(),
            description: None,
        }];
        frame(
            &mut paste_app,
            request_id,
            epoch,
            Some("run-1:2"),
            RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: question,
            },
        );
        paste_app.on_key(plain(KeyCode::Down));
        paste_app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            paste_app.modal,
            Some(ModalState::QuestionCustom { .. })
        ));
        paste_app.on_paste("答案\n第二行".to_owned());
        match &paste_app.modal {
            Some(ModalState::QuestionCustom { input, .. }) => {
                assert_eq!(input.value(), "答案 第二行");
            }
            other => panic!("unexpected modal {other:?}"),
        }
        assert!(paste_app.drain_commands().is_empty());
    }

    #[test]
    fn connection_events_from_stale_catalog_request_are_ignored_and_endpoint_hides_userinfo() {
        let mut app = init_app("");
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        let stale_request = app.catalog_request_id.expect("catalog id");
        app.on_key(ctrl('r'));
        let fresh_request = app.catalog_request_id.expect("new catalog id");
        assert_ne!(stale_request, fresh_request);
        let _ = app.drain_commands();
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(stale_request),
            phase: ConnectionPhase::Failed {
                error: DsBotApiError::Network("stale".to_owned()),
            },
        });
        assert!(matches!(app.connection, ConnectionState::Connecting { .. }));
        assert!(app.catalog_loading);
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(fresh_request),
            phase: ConnectionPhase::Connected,
        });
        assert!(matches!(app.connection, ConnectionState::Connected));
        let _ = app.drain_osc();

        let mut with_endpoint = App::new(AppInit {
            preferred_bot_id: String::new(),
            config_missing: false,
            redactor: SecretRedactor::new(Some("unit-secret".to_owned())),
            osc_enabled: true,
            endpoint_display: Some("http://user:pass@127.0.0.1:17830".to_owned()),
            config_error: None,
        });
        assert_eq!(
            with_endpoint.endpoint_display.as_deref(),
            Some("http://127.0.0.1:17830")
        );
        let _ = with_endpoint.drain_osc();
    }

    #[test]
    fn modified_enter_controls_insert_multiline_text_before_plain_enter_sends() {
        let mut app = ready_app();
        app.input.set_value("第一行");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(app.input.value(), "第一行\n");
        assert!(app.active_run.is_none());
        app.input.set_value("第一行");
        app.on_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        assert_eq!(app.input.value(), "第一行\n");
        assert!(app.active_run.is_none());
        app.input.set_value("第一行");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert_eq!(app.input.value(), "第一行\n");

        let _ = send_text(&mut app, "第一行\n第二行");
        assert_eq!(app.input.value(), "");
        assert_eq!(
            app.active_run.as_ref().map(|run| run.phase),
            Some(RunPhase::Starting)
        );
        let user = app
            .conversation
            .timeline
            .iter()
            .find(|entry| entry.role == ChatRole::User && entry.source == EntrySource::LiveUser)
            .expect("user entry");
        assert_eq!(user.text, "第一行\n第二行");
    }

    #[test]
    fn ctrl_b_toggles_bot_left_sidebar_and_workspace_overlay() {
        let mut app = ready_app();
        // Bot 模式 ≥48 列默认显示左侧栏，Ctrl+B / Ctrl+X b / /sidebar 均可收缩与展开。
        app.set_viewport(100, 30);
        assert!(app.sidebar_docked());
        assert_eq!(app.sidebar_width(), 24);
        app.on_key(ctrl('b'));
        assert!(app.sidebar_hidden);
        assert!(!app.sidebar_docked());
        assert_eq!(app.sidebar_width(), 0);
        app.on_key(ctrl('b'));
        assert!(!app.sidebar_hidden);
        assert!(app.sidebar_docked());
        app.execute_builtin(BuiltinCommand::Sidebar, None);
        assert!(app.sidebar_hidden);
        app.perform_click(ClickAction::ToggleSidebar, 0, 0);
        assert!(!app.sidebar_hidden);

        // 极窄终端（<48 列）下 Bot 侧栏退回左侧浮层抽屉，Ctrl+B 呼出、Esc 收起。
        app.set_viewport(40, 24);
        assert!(!app.sidebar_docked());
        assert_eq!(app.sidebar_width(), 0);
        app.on_key(ctrl('b'));
        assert!(app.sidebar_overlay);
        assert!(app.sidebar_overlay_open());
        app.on_key(plain(KeyCode::Esc));
        assert!(!app.sidebar_overlay);
        assert!(!app.sidebar_overlay_open());

        app.enable_workspace_mode(std::path::PathBuf::from("/tmp/project"), false, None);
        app.set_viewport(80, 24);
        assert!(!app.sidebar_docked());
        app.on_key(ctrl('b'));
        assert!(app.sidebar_overlay);
        assert!(app.sidebar_overlay_open());
        app.on_key(plain(KeyCode::Esc));
        assert!(!app.sidebar_overlay);
        assert!(!app.sidebar_overlay_open());
    }

    #[test]
    fn up_and_down_move_multiline_cursor_before_scrolling() {
        let mut app = ready_app();
        app.set_viewport(80, 24);
        app.input.set_value("aa\nbb");
        app.on_key(plain(KeyCode::Up));
        assert_eq!(app.input.cursor(), 2);
        app.on_key(plain(KeyCode::Down));
        assert_eq!(app.input.cursor(), 5);
    }

    #[test]
    fn workspace_mode_toggles_with_ctrl_t_and_keeps_each_draft() {
        let mut app = ready_app();
        assert_eq!(app.mode, ChatMode::Bot);
        app.input.set_value("bot draft");
        app.on_key(ctrl('t'));
        assert_eq!(app.mode, ChatMode::Workspace);
        app.native.input.set_value("native draft");
        app.on_key(ctrl('t'));
        assert_eq!(app.mode, ChatMode::Bot);
        assert_eq!(app.input.value(), "bot draft");
        app.on_key(ctrl('t'));
        assert_eq!(app.mode, ChatMode::Workspace);
        assert_eq!(app.native.input.value(), "native draft");
        app.on_key(ctrl('m'));
        assert_eq!(app.mode, ChatMode::Bot);
    }

    #[test]
    fn workspace_open_directory_asks_to_add_and_decline_keeps_unclassified() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: Some("http://127.0.0.1:3080".to_owned()),
        });
        app.on_native_event(NativeEvent::WorkspaceFrame {
            frame: serde_json::json!({
                "type": "baseline",
                "value": {"items": [], "archivedSessionIds": [], "pinnedSessionIds": []}
            }),
        });
        let target =
            std::env::temp_dir().join(format!("glance-workspace-open-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&target);
        let target_text = target.to_string_lossy().into_owned();
        app.native.modal = Some(NativeModal::OpenDirectory {
            input: InputState::from_value(target_text.clone()),
            error: None,
        });
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::WorkspaceConfirm { .. })
        ));
        app.on_key(plain(KeyCode::Char('n')));
        assert!(app.native.modal.is_none());
        assert!(app.native.active_workspace_id.is_none());
        assert_eq!(
            app.native.active_dir,
            std::fs::canonicalize(&target).unwrap()
        );
        assert!(app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::CloseFollow)));
        let _ = std::fs::remove_dir_all(&target);
    }

    #[test]
    fn workspace_open_registered_directory_switches_without_question() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        app.on_native_event(NativeEvent::WorkspaceFrame {
            frame: serde_json::json!({
                "type": "baseline",
                "value": {
                    "items": [{"workspaceId": "ws-1", "path": "/", "title": "root", "sessionIds": []}],
                    "archivedSessionIds": [],
                    "pinnedSessionIds": []
                }
            }),
        });
        app.native.modal = Some(NativeModal::OpenDirectory {
            input: InputState::from_value("/"),
            error: None,
        });
        app.on_key(plain(KeyCode::Enter));
        assert!(app.native.modal.is_none());
        assert_eq!(app.native.active_workspace_id.as_deref(), Some("ws-1"));
        assert_eq!(app.native.active_dir, PathBuf::from("/"));
    }

    #[test]
    fn workspace_model_session_and_approval_modals_use_keyboard() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp/project"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        app.on_native_event(NativeEvent::Catalog {
            result: Ok(serde_json::json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [{"id": "m", "name": "Model M"}, {"id": "n", "name": "Model N"}]}],
                "failures": []
            })),
        });
        app.on_native_event(NativeEvent::WorkspaceFrame {
            frame: serde_json::json!({
                "type": "baseline",
                "value": {"items": [{"workspaceId": "ws-1", "path": "/tmp/project", "title": "project", "sessionIds": ["s-1"]}], "archivedSessionIds": [], "pinnedSessionIds": []}
            }),
        });
        app.on_native_event(NativeEvent::Sessions {
            result: Ok(serde_json::json!({"items": [{"sessionId": "s-1", "cwd": "/tmp/project", "updatedAt": 1, "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "旧会话"}}}]})),
        });
        app.on_key(ctrl('g'));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::ModelPicker { .. })
        ));
        app.on_key(plain(KeyCode::Down));
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(
            app.native.selected_model.as_ref().unwrap().display_name(),
            "Model N"
        );

        app.on_key(ctrl('s'));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::SessionPicker { .. })
        ));
        app.on_key(plain(KeyCode::Down));
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(app.native.current_session.as_deref(), Some("s-1"));
        assert!(app.native.timeline_loading);

        app.on_native_event(NativeEvent::EventsFrame {
            frame: serde_json::json!({"type": "ready", "clientId": "client-1", "host": {}}),
        });
        app.on_native_event(NativeEvent::EventsFrame {
            frame: serde_json::json!({
                "type": "waterfall",
                "event": "approval/request",
                "eventId": "ev-1",
                "agentId": "s-1",
                "request": {"toolName": "bash", "reason": "需要权限"}
            }),
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::Approval { .. })
        ));
        app.on_key(plain(KeyCode::Char('n')));
        let commands = app.native.drain_commands();
        assert!(commands.iter().any(|command| matches!(
            command,
            NativeCommand::AnswerEvents { client_id, event_id, outcome, .. }
                if client_id == "client-1" && event_id == "ev-1" && outcome == &serde_json::json!({"kind": "result", "value": "rejected"})
        )));
    }

    #[test]
    fn workspace_prompt_enter_shift_enter_ctrl_j_paste_and_cancel() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp/project"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        app.on_key(plain(KeyCode::Char('a')));
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        app.on_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        app.on_key(plain(KeyCode::Char('b')));
        app.on_paste("第一行\n第二行".to_owned());
        assert_eq!(app.native.input.value(), "a\n\nb第一行\n第二行");
        app.on_key(plain(KeyCode::Enter));
        let commands = app.native.drain_commands();
        assert!(commands.iter().any(|command| matches!(command, NativeCommand::CreateAndPrompt { text, .. } if text == "a\n\nb第一行\n第二行")));
        assert_eq!(app.native.input.value(), "");
        app.native.current_session = Some("s-1".to_owned());
        app.native.running = true;
        app.on_key(ctrl('x'));
        assert!(app.leader_active);
        app.on_key(ctrl('x'));
        assert!(app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::CancelSession { .. })));
        app.on_key(ctrl('n'));
        assert!(app.native.current_session.is_none());
        assert!(app.native.timeline.is_empty());
    }

    #[test]
    fn workspace_slash_resume_and_dsh_commands_work() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp/project"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        app.on_paste("/resume".to_owned());
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::SessionPicker { .. })
        ));
        assert_eq!(app.native.input.value(), "");
        app.on_key(plain(KeyCode::Esc));
        assert!(app.native.modal.is_none());

        app.native.current_session = Some("s-1".to_owned());
        app.on_paste("/compact".to_owned());
        let list_request = match app.native.drain_commands().pop().expect("list commands") {
            NativeCommand::ListCommands {
                request_id,
                session_id,
            } => {
                assert_eq!(session_id, "s-1");
                request_id
            }
            other => panic!("unexpected {other:?}"),
        };
        app.on_native_event(NativeEvent::CommandsLoaded {
            request_id: list_request,
            session_id: "s-1".to_owned(),
            result: Ok(serde_json::json!([
                {"name": "compact", "description": "Compress older conversation history"}
            ])),
        });
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::ExecuteCommand { session_id, line, .. })
                if session_id == "s-1" && line == "/compact"
        ));
        assert_eq!(app.native.input.value(), "");

        app.on_paste("/tmp/a path/file.txt".to_owned());
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::Prompt { session_id, text, .. })
                if session_id == "s-1" && text == "/tmp/a path/file.txt"
        ));
    }

    #[test]
    fn workspace_ctrl_c_cancels_first_and_quits_on_second() {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from("/tmp/project"), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: None,
        });
        app.native.current_session = Some("s-1".to_owned());
        app.native.running = true;
        app.on_key(ctrl('c'));
        assert!(app.take_quit().is_none());
        assert!(app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::CancelSession { .. })));
        app.on_key(ctrl('c'));
        assert_eq!(app.take_quit(), Some(QuitReason::Interrupted));
    }

    fn workspace_ready(dir: &str) -> App {
        let mut app = ready_app();
        app.enable_workspace_mode(PathBuf::from(dir), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: Some("http://127.0.0.1:3080".to_owned()),
        });
        app.on_native_event(NativeEvent::Catalog {
            result: Ok(json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [
                    {"id": "m", "name": "Model M"},
                    {"id": "n", "name": "Model N"}
                ]}],
                "failures": []
            })),
        });
        app.on_native_event(NativeEvent::Sessions {
            result: Ok(json!({
                "items": [
                    {"sessionId": "s-1", "running": false, "blank": false, "cwd": dir, "updatedAt": 200,
                     "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "修复登录"}}},
                    {"sessionId": "s-2", "running": true, "blank": false, "cwd": dir, "updatedAt": 100,
                     "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "其他会话"}}}
                ]
            })),
        });
        app.native.current_session = Some("s-1".to_owned());
        app.native.session_title = "修复登录".to_owned();
        let _ = app.native.drain_commands();
        app
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dsh-glance-{tag}-{unique}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn command_palette_filters_executes_and_theme_switches_at_runtime() {
        let mut app = workspace_ready("/tmp/project");
        app.native.timeline.push(ChatEntry {
            id: 42,
            role: ChatRole::System,
            text: "思考内容".to_owned(),
            source: EntrySource::System,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        app.native.entry_meta.insert(42, NativeEntryMeta::Thinking);
        app.on_key(ctrl('p'));
        assert!(app.command_palette.is_some());
        for character in "details".chars() {
            app.on_key(plain(KeyCode::Char(character)));
        }
        let rows = app.command_palette_rows();
        assert_eq!(
            rows.first().and_then(|row| row.command),
            Some(BuiltinCommand::Details)
        );
        app.on_key(plain(KeyCode::Enter));
        assert!(app.command_palette.is_none());
        assert!(app.native.expanded_entries.contains(&42));
        assert!(app.toast.is_some());

        app.on_paste("/theme light".to_owned());
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(app.theme_setting, ThemeSetting::Light);
        assert_eq!(app.native.input.value(), "");
        app.on_paste("/theme dark".to_owned());
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(app.theme_setting, ThemeSetting::Dark);
        app.on_paste("/theme auto".to_owned());
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(app.theme_setting, ThemeSetting::Auto);

        let mut error_app = App::new(AppInit {
            preferred_bot_id: String::new(),
            config_missing: false,
            redactor: SecretRedactor::none(),
            osc_enabled: false,
            endpoint_display: None,
            config_error: Some(UiError::Config(ConfigProblem::Invalid)),
        });
        error_app.on_key(ctrl('p'));
        assert!(error_app.command_palette.is_none());
    }

    #[test]
    fn leader_sequences_emit_session_commands_and_double_esc_cancels() {
        let mut app = workspace_ready("/tmp/project");
        app.on_key(ctrl('x'));
        assert!(app.leader_active);
        app.on_key(plain(KeyCode::Char('r')));
        assert!(!app.leader_active);
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::RenameSession { .. })
        ));
        app.on_key(plain(KeyCode::Esc));

        app.native.input.set_value("/rename 新标题");
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::RenameSession { title, .. }) if title == "新标题"
        ));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('f')));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::ForkSession { session_id, .. }) if session_id == "s-1"
        ));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('a')));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::ArchiveSession { session_id, .. }) if session_id == "s-1"
        ));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('p')));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::PinSession { session_id, pinned: true, .. })
                if session_id == "s-1"
        ));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('s')));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::GlobalSearch { .. })
        ));
        app.on_key(plain(KeyCode::Esc));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('t')));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::EffortPicker { .. })
        ));
        app.on_key(plain(KeyCode::Esc));

        app.native.running = true;
        app.on_key(plain(KeyCode::Esc));
        assert!(app.toast.is_some());
        assert!(!app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::CancelSession { .. })));
        app.on_key(plain(KeyCode::Esc));
        assert!(app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, NativeCommand::CancelSession { .. })));
    }

    #[test]
    fn slash_and_file_popups_complete_and_preserve_line_suffix() {
        let root = temp_dir("completion");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("README.md"), "# readme").unwrap();
        std::fs::write(root.join("target/ignored.rs"), "x").unwrap();
        std::fs::write(root.join(".hidden/secret.txt"), "x").unwrap();
        let mut app = workspace_ready(&root.to_string_lossy());
        app.on_key(plain(KeyCode::Char('/')));
        assert_eq!(
            app.completion.as_ref().map(|state| state.kind),
            Some(CompletionKind::Slash)
        );
        let rows = app.completion_rows();
        assert!(rows.len() >= 21);
        assert!(rows.iter().any(|row| row.label == "/effort"));
        app.on_key(plain(KeyCode::Tab));
        assert_eq!(app.native.input.value(), "/new ");
        assert!(app.completion.is_none());

        app.native.input.clear();
        app.on_key(plain(KeyCode::Char('@')));
        assert_eq!(
            app.completion.as_ref().map(|state| state.kind),
            Some(CompletionKind::File)
        );
        for character in "src".chars() {
            app.on_key(plain(KeyCode::Char(character)));
        }
        let rows = app.completion_rows();
        assert!(rows.iter().any(|row| row.label == "src/main.rs"));
        assert!(!rows.iter().any(|row| row.label.contains("target/")));
        assert!(!rows.iter().any(|row| row.label.contains(".hidden/")));
        app.on_key(plain(KeyCode::Tab));
        assert_eq!(app.native.input.value(), "@src/main.rs ");

        app.native.input.set_value("@sr#L10-L20");
        app.sync_completion();
        let rows = app.completion_rows();
        let index = rows
            .iter()
            .position(|row| row.label == "src/main.rs")
            .expect("filtered file row");
        app.apply_completion(index, false);
        assert_eq!(app.native.input.value(), "@src/main.rs#L10-L20");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn session_picker_search_inline_keys_models_effort_and_global_search() {
        let mut app = workspace_ready("/tmp/project");
        app.on_key(ctrl('s'));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::SessionPicker { .. })
        ));
        app.on_key(plain(KeyCode::Char('修')));
        assert_eq!(app.filtered_session_rows("修").len(), 1);
        app.on_key(ctrl('r'));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::RenameSession { .. })
        ));
        app.on_key(plain(KeyCode::Esc));
        app.on_key(ctrl('s'));
        app.on_key(ctrl('p'));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::PinSession { pinned: true, .. })
        ));
        app.on_key(ctrl('d'));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::ArchiveSession { .. })
        ));
        app.on_key(ctrl('f'));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::ForkSession { .. })
        ));
        app.on_key(ctrl('n'));
        assert!(app.native.current_session.is_none());

        app.native.current_session = Some("s-1".to_owned());
        app.on_key(ctrl('g'));
        for character in "model n".chars() {
            app.on_key(plain(KeyCode::Char(character)));
        }
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::SelectModel { choice, .. }) if choice.model == "n"
        ));

        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('t')));
        for character in "high".chars() {
            app.on_key(plain(KeyCode::Char(character)));
        }
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::SelectModel { choice, .. })
                if choice.reasoning_effort.as_deref() == Some("high")
        ));
        assert_eq!(app.native.reasoning_effort.as_deref(), Some("high"));

        app.native.input.set_value("/search 登录");
        app.on_key(plain(KeyCode::Enter));
        let search_commands = app.native.drain_commands();
        let (request_id, query) = search_commands
            .into_iter()
            .find_map(|command| match command {
                NativeCommand::SearchSessions { request_id, query } => Some((request_id, query)),
                _ => None,
            })
            .expect("search command");
        assert_eq!(query, "登录");
        app.on_native_event(NativeEvent::SessionsSearched {
            request_id,
            query,
            result: Ok(json!({"items": [{"sessionId": "s-2", "snippet": "修复登录"}]})),
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::GlobalSearch { ref results, .. }) if results.len() == 1
        ));
        app.on_key(plain(KeyCode::Enter));
        assert_eq!(app.native.current_session.as_deref(), Some("s-2"));
    }

    #[test]
    fn approval_always_and_question_multi_select_flow() {
        let mut app = workspace_ready("/tmp/project");
        app.on_native_event(NativeEvent::EventsFrame {
            frame: json!({"type": "ready", "clientId": "client-1", "host": {}}),
        });
        let approval_frame = json!({
            "type": "waterfall",
            "event": "approval/request",
            "eventId": "ev-1",
            "agentId": "s-1",
            "request": {"toolName": "Bash", "reason": "需要联网"}
        });
        app.on_native_event(NativeEvent::EventsFrame {
            frame: approval_frame.clone(),
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::Approval { .. })
        ));
        app.on_key(plain(KeyCode::Char('a')));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::AnswerEvents { outcome, .. })
                if outcome == json!({"kind": "result", "value": "allowed-once"})
        ));
        assert!(app.toast.is_some());
        let mut second = approval_frame;
        second["eventId"] = json!("ev-2");
        app.on_native_event(NativeEvent::EventsFrame { frame: second });
        assert!(app.native.modal.is_none());
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::AnswerEvents { outcome, .. })
                if outcome == json!({"kind": "result", "value": "allowed-once"})
        ));

        app.on_native_event(NativeEvent::EventsFrame {
            frame: json!({
                "type": "waterfall",
                "event": "user-questions/request",
                "eventId": "ev-3",
                "agentId": "s-1",
                "request": {"questions": [{
                    "id": "q1",
                    "question": "选择多个？",
                    "multiple": true,
                    "options": [{"label": "A"}, {"label": "B"}, {"label": "C"}]
                }]}
            }),
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::Question { .. })
        ));
        app.on_key(plain(KeyCode::Char(' ')));
        app.on_key(plain(KeyCode::Down));
        app.on_key(plain(KeyCode::Char(' ')));
        app.on_key(plain(KeyCode::Enter));
        assert!(matches!(
            app.native.drain_commands().pop(),
            Some(NativeCommand::AnswerEvents { outcome, .. })
                if outcome == json!({"kind": "result", "value": {"answers": [{"id": "q1", "selected": ["A", "B"]}]}})
        ));
    }

    #[test]
    fn export_editor_and_toast_ticks() {
        let root = temp_dir("export");
        let mut app = workspace_ready(&root.to_string_lossy());
        app.native.timeline.push(ChatEntry {
            id: 7,
            role: ChatRole::Assistant,
            text: "导出正文".to_owned(),
            source: EntrySource::LiveStream,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('x')));
        let exported: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "md"))
            .collect();
        assert_eq!(exported.len(), 1);
        let content = std::fs::read_to_string(exported[0].path()).unwrap();
        assert!(content.contains("导出正文"));
        assert!(app.toast.is_some());

        app.native.input.set_value("原始提示");
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('e')));
        let initial = app.take_external_editor_request().expect("editor request");
        assert_eq!(initial, "原始提示");
        app.apply_external_editor_result("新的提示".to_owned());
        assert_eq!(app.native.input.value(), "新的提示");

        app.set_toast("淡出提示");
        assert!(app.toast.is_some());
        let future = Instant::now() + Duration::from_secs(3);
        assert!(app.tick(future));
        assert!(app.toast.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prompt_failed_existing_session_clears_running_and_allows_quit() {
        let mut app = workspace_ready("/tmp/project");
        app.native.input.set_value("重试");
        app.native.submit_prompt();
        let request_id = match app.native.drain_commands().pop() {
            Some(NativeCommand::Prompt { request_id, .. }) => request_id,
            other => panic!("unexpected {other:?}"),
        };
        assert!(app.native.running);
        app.native.timeline_loading = true;
        app.on_native_event(NativeEvent::PromptFailed {
            request_id,
            error: UiError::Network("boom unit-secret dsb_live_secret_token".to_owned()),
        });
        assert!(!app.native.running);
        assert!(app.native.run_started_at.is_none());
        assert!(!app.native.timeline_loading);
        let error_entry = app.native.timeline.last().expect("error entry");
        assert!(!error_entry.text.contains("unit-secret"));
        assert!(!error_entry.text.contains("dsb_live_secret_token"));
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('q')));
        assert_eq!(app.take_quit(), Some(QuitReason::Normal));
    }

    #[test]
    fn always_allowed_approval_is_scoped_to_session() {
        let mut app = workspace_ready("/tmp/project");
        app.on_native_event(NativeEvent::EventsFrame {
            frame: json!({"type": "ready", "clientId": "client-1", "host": {}}),
        });
        let approval = |agent: &str, event_id: &str| {
            json!({
                "type": "waterfall",
                "event": "approval/request",
                "eventId": event_id,
                "agentId": agent,
                "request": {"toolName": "Bash", "reason": "需要联网"}
            })
        };
        app.on_native_event(NativeEvent::EventsFrame {
            frame: approval("s-1", "ev-1"),
        });
        app.on_key(plain(KeyCode::Char('a')));
        assert!(app.native.drain_commands().iter().any(|command| matches!(
            command,
            NativeCommand::AnswerEvents { outcome, .. }
                if outcome == &json!({"kind": "result", "value": "allowed-once"})
        )));
        app.on_native_event(NativeEvent::EventsFrame {
            frame: approval("s-2", "ev-2"),
        });
        assert!(
            matches!(app.native.modal, Some(NativeModal::Approval { .. })),
            "another session's approval must not be auto-allowed"
        );
        app.on_key(plain(KeyCode::Esc));
        app.native.open_session("s-2");
        app.native.open_session("s-1");
        app.native.timeline_loading = false;
        app.on_native_event(NativeEvent::EventsFrame {
            frame: approval("s-1", "ev-3"),
        });
        assert!(
            matches!(app.native.modal, Some(NativeModal::Approval { .. })),
            "session switch clears always-allowed tools"
        );
    }

    #[test]
    fn copy_export_and_osc_redact_tokens_and_controls() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = temp_dir("redact-export");
        let mut app = workspace_ready(&root.to_string_lossy());
        app.native.timeline.push(ChatEntry {
            id: 50,
            role: ChatRole::Assistant,
            text: "正文 unit-secret dsb_live_secret_token \u{1b}[31m\u{7}".to_owned(),
            source: EntrySource::LiveStream,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let copied = app.last_assistant_text().expect("assistant text");
        assert!(!copied.contains("unit-secret"));
        assert!(!copied.contains("dsb_live_secret_token"));
        assert!(!copied.contains('\u{1b}'));
        assert!(!copied.contains('\u{7}'));

        app.native.session_title = "标题 unit-secret \u{7}".to_owned();
        app.sync_osc();
        let sequences = app.drain_osc();
        let title_sequence = sequences
            .iter()
            .find(|sequence| sequence.contains("title="))
            .expect("title osc");
        let decoded = osc_decoded(title_sequence, "title");
        assert!(!decoded.contains("unit-secret"));
        assert!(!decoded.contains('\u{7}'));

        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('x')));
        let exported: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "md"))
            .collect();
        assert_eq!(exported.len(), 1);
        let path = exported[0].path();
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.contains(&std::process::id().to_string()));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("正文"));
        assert!(!content.contains("unit-secret"));
        assert!(!content.contains("dsb_live_secret_token"));
        assert!(!content.contains('\u{1b}'));
        assert!(!content.contains('\u{7}'));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn global_search_clears_results_on_edit_and_ignores_stale_request_ids() {
        let mut app = workspace_ready("/tmp/project");
        app.on_key(ctrl('x'));
        app.on_key(plain(KeyCode::Char('s')));
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::GlobalSearch { .. })
        ));
        app.on_key(plain(KeyCode::Char('a')));
        let request_a = match app.native.drain_commands().pop() {
            Some(NativeCommand::SearchSessions { request_id, .. }) => request_id,
            other => panic!("unexpected {other:?}"),
        };
        app.on_key(plain(KeyCode::Char('b')));
        let request_b = match app.native.drain_commands().pop() {
            Some(NativeCommand::SearchSessions { request_id, .. }) => request_id,
            other => panic!("unexpected {other:?}"),
        };
        let response = |request_id: u64, snippet: &str| NativeEvent::SessionsSearched {
            request_id,
            query: "ab".to_owned(),
            result: Ok(json!({"items": [{"sessionId": "s-1", "snippet": snippet}]})),
        };
        app.on_native_event(response(request_a, "stale"));
        match &app.native.modal {
            Some(NativeModal::GlobalSearch {
                results, loading, ..
            }) => {
                assert!(results.is_empty());
                assert!(*loading);
            }
            _ => panic!("expected global search modal"),
        }
        app.on_native_event(response(request_b, "latest"));
        match &app.native.modal {
            Some(NativeModal::GlobalSearch {
                results, loading, ..
            }) => {
                assert_eq!(results.len(), 1);
                assert_eq!(results[0].snippet, "latest");
                assert!(!*loading);
            }
            _ => panic!("expected global search modal"),
        }
        app.on_key(plain(KeyCode::Char('c')));
        match &app.native.modal {
            Some(NativeModal::GlobalSearch { results, .. }) => {
                assert!(
                    results.is_empty(),
                    "editing query clears old results immediately"
                );
            }
            _ => panic!("expected global search modal"),
        };
        let request_c = match app.native.drain_commands().pop() {
            Some(NativeCommand::SearchSessions { request_id, .. }) => request_id,
            other => panic!("unexpected {other:?}"),
        };
        app.on_native_event(response(request_b, "stale-again"));
        match &app.native.modal {
            Some(NativeModal::GlobalSearch { results, .. }) => assert!(results.is_empty()),
            _ => panic!("expected global search modal"),
        }
        app.on_native_event(response(request_c, "third"));
        match &app.native.modal {
            Some(NativeModal::GlobalSearch { results, .. }) => {
                assert_eq!(results.len(), 1);
                assert_eq!(results[0].snippet, "third");
            }
            _ => panic!("expected global search modal"),
        }
    }

    #[test]
    fn completion_cache_reuses_rows_and_empty_list_passes_keys_through() {
        let mut app = workspace_ready("/tmp/project");
        app.native.input.set_value("/");
        app.sync_completion();
        let state = app.completion.as_ref().expect("completion");
        assert!(state.rows.len() > 1);
        let row_count = state.rows.len();
        app.completion.as_mut().unwrap().selected = 1;
        app.sync_completion();
        assert_eq!(app.completion.as_ref().unwrap().selected, 1);
        assert_eq!(app.completion.as_ref().unwrap().rows.len(), row_count);

        app.native.input.set_value("/zzzzzzzz");
        app.sync_completion();
        assert!(app.completion.is_some());
        assert!(app.completion_rows().is_empty());
        let cached_rows = app.completion.as_ref().unwrap().rows.clone();
        app.sync_completion();
        assert_eq!(app.completion.as_ref().unwrap().rows, cached_rows);
        assert!(!app.handle_completion_key(&key(KeyCode::Up, KeyModifiers::NONE)));
        assert!(!app.handle_completion_key(&key(KeyCode::Down, KeyModifiers::NONE)));
        assert!(!app.handle_completion_key(&key(KeyCode::Tab, KeyModifiers::NONE)));
        assert!(app.completion.is_some());
    }

    #[test]
    fn sync_terminal_background_emits_osc11_only_on_change_and_respects_no_color() {
        let mut app = workspace_ready("/tmp/project");
        app.drain_terminal_osc();
        app.sync_terminal_background(ratatui::style::Color::Rgb(8, 8, 8));
        assert_eq!(app.drain_terminal_osc(), vec!["\x1b]11;#080808\x1b\\"]);

        // 相同底色去重不重复发射
        app.sync_terminal_background(ratatui::style::Color::Rgb(8, 8, 8));
        assert!(app.drain_terminal_osc().is_empty());

        // 切换到浅色主题时发射新底色
        app.sync_terminal_background(ratatui::style::Color::Rgb(250, 250, 250));
        assert_eq!(app.drain_terminal_osc(), vec!["\x1b]11;#fafafa\x1b\\"]);

        // 外部编辑器返回清空缓存后应重新同步
        app.reset_terminal_bg_cache();
        app.sync_terminal_background(ratatui::style::Color::Rgb(250, 250, 250));
        assert_eq!(app.drain_terminal_osc(), vec!["\x1b]11;#fafafa\x1b\\"]);

        // NO_COLOR 模式下不发 OSC 11
        let mut plain = workspace_ready("/tmp/project");
        plain.drain_terminal_osc();
        plain.no_color = true;
        plain.sync_terminal_background(ratatui::style::Color::Rgb(8, 8, 8));
        assert!(plain.drain_terminal_osc().is_empty());
    }
}

//! 多后端运行时桥接：共享 `BackendManager`、动态启停后端事件流、异步控制命令与
//! Quick Prompt 多 Bot 目标路由。
//!
//! - UI 线程只持有 [`BackendRuntime`]（`Rc`），所有探测/安装/发送等阻塞或异步操作在专用
//!   tokio 后台线程执行，结果经 GTK 主循环回调回 UI 线程；
//! - DSH 保持单一 bridge（`BridgeEvent` 喂入共享 `DshBackend::publish_bridge_event`），
//!   没有任何后端启用时不建立任何连接，桌宠/徽章与托盘照常运行。

use crate::config::Config;
use crate::dsh_client::{BridgeCommand, BridgeEvent, SessionEvent};
use crate::i18n;
use crate::{backend_display_name, create_backend_registry};
use bot_glance_backend_api::BackendAdapter;
use bot_glance_core::backend::manager::{BackendManager, TargetBot};
use bot_glance_core::backend::{
    Attachment, BackendCapabilities, BackendDetection, BackendError, BackendId, BotEvent,
    BotProfile, BotRunState, PluginState,
};
use bot_glance_core::status::WorkState;
use bot_glance_dsh_adapter::DshBackend;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Quick Prompt 多 Bot 目标
// ---------------------------------------------------------------------------

/// Quick Prompt 的发送目标：「跟随最近活跃」或指定的 `(后端, bot_id)`。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum PromptTarget {
    #[default]
    Auto,
    Bot {
        backend: BackendId,
        bot_id: String,
    },
}

impl PromptTarget {
    /// 后端是否仍处于启用集合内；固定 Bot 的目标在后端停用后自动退回 `Auto`。
    pub fn normalized(self, enabled_backends: &[BackendId]) -> Self {
        match self {
            Self::Bot { backend, .. } if !enabled_backends.contains(&backend) => Self::Auto,
            other => other,
        }
    }
}

/// 快速输入芯片下拉列表中的一项。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PromptTargetOption {
    pub target: PromptTarget,
    pub label: String,
}

/// 快速输入芯片所需的全部状态快照（由运行时在 UI 线程生成）。
#[derive(Clone, Debug, Default)]
pub struct PromptTargetState {
    pub enabled_backends: Vec<BackendId>,
    pub bots: Vec<BotProfile>,
    pub selected: PromptTarget,
    pub last_active: Option<PromptTarget>,
    pub workspace_backends: Vec<BackendId>,
    pub workspace_targets: Vec<(BackendId, String)>,
}

impl PromptTargetState {
    /// 尚未启用任何后端：芯片应呈现建设性空态（原因 + 打开后端设置按钮）。
    pub fn is_empty(&self) -> bool {
        self.enabled_backends.is_empty()
    }

    /// 当前选中目标的展示文案。
    pub fn selected_label(&self) -> String {
        prompt_target_label(&self.selected, &self.bots)
    }

    /// 目标 Bot 是否由后端声明为工作区目标。
    pub fn is_workspace_target(&self, backend: BackendId, bot_id: &str) -> bool {
        self.workspace_targets
            .iter()
            .any(|(target_backend, target_id)| *target_backend == backend && target_id == bot_id)
    }

    /// 当前目标是否是原生工作区会话（只有原生工作区需要「新建对话」按钮）。
    pub fn is_workspace_selected(&self) -> bool {
        match &self.selected {
            PromptTarget::Bot { backend, bot_id } => self.is_workspace_target(*backend, bot_id),
            PromptTarget::Auto => match &self.last_active {
                Some(PromptTarget::Bot { backend, bot_id }) => {
                    self.is_workspace_target(*backend, bot_id)
                }
                _ => {
                    self.enabled_backends.len() == 1
                        && self.workspace_backends.contains(&self.enabled_backends[0])
                }
            },
        }
    }

    /// 当前目标是否为 Bot 对话（Alma Bot 或 DS-Bot）；用于在 Quick Prompt 芯片上区分图标与强调色。
    pub fn is_bot_selected(&self) -> bool {
        !self.is_empty() && !self.is_workspace_selected()
    }

    /// 下拉列表选项：首项「跟随最近活跃」，随后按后端标识及 Bot/Workspace 排列。
    pub fn options(&self) -> Vec<PromptTargetOption> {
        if self.enabled_backends.is_empty() {
            return Vec::new();
        }
        let mut options = vec![PromptTargetOption {
            target: PromptTarget::Auto,
            label: prompt_target_label(&PromptTarget::Auto, &self.bots),
        }];
        let mut sorted: Vec<&BotProfile> = self
            .bots
            .iter()
            .filter(|bot| self.enabled_backends.contains(&bot.backend))
            .collect();
        sorted.sort_by_key(|bot| {
            (
                bot.backend.as_str().to_owned(),
                u8::from(self.is_workspace_target(bot.backend, &bot.bot_id)),
                bot.name.to_lowercase(),
            )
        });
        for bot in sorted {
            let target = PromptTarget::Bot {
                backend: bot.backend,
                bot_id: bot.bot_id.clone(),
            };
            options.push(PromptTargetOption {
                label: prompt_target_label(&target, &self.bots),
                target,
            });
        }
        options
    }
}

/// 目标展示文案：`自动 · 最近活跃` 或 `<后端> · <Bot 名>`；找不到 Bot 时退回 bot_id。
pub fn prompt_target_label(target: &PromptTarget, bots: &[BotProfile]) -> String {
    match target {
        PromptTarget::Auto => i18n::t("wt.prompt.target_auto"),
        PromptTarget::Bot { backend, bot_id } => {
            let name = bots
                .iter()
                .find(|bot| {
                    bot.backend == *backend && (bot.bot_id == *bot_id || bot.slug == *bot_id)
                })
                .map(|bot| bot.name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| bot_id.clone());
            i18n::t_args(
                "wt.prompt.target_bot",
                &[("backend", &backend_display_name(backend)), ("bot", &name)],
            )
        }
    }
}
/// Quick Prompt「打开」按钮当前应打开的通用后端窗口目标。
pub type PromptOpenTarget = crate::window_router::BackendWindowTarget;

fn event_profile<'a>(
    backend: BackendId,
    event_id: &str,
    bots: &'a [BotProfile],
) -> Option<&'a BotProfile> {
    let mut candidates = bots.iter().filter(|bot| bot.backend == backend);
    candidates
        .clone()
        .find(|bot| bot.bot_id == event_id || bot.slug == event_id)
        .or_else(|| candidates.find(|bot| bot.dm_thread_id.as_deref() == Some(event_id)))
}

pub(crate) struct EventBot<'a> {
    backend: BackendId,
    event_id: &'a str,
    profile: Option<BotProfile>,
    title: Option<&'a str>,
}

impl<'a> EventBot<'a> {
    pub(crate) fn lookup(backend: BackendId, event_id: &'a str) -> Self {
        let event_id = event_id.trim();
        let profile = crate::runtime()
            .and_then(|runtime| event_profile(backend, event_id, &runtime.bots.borrow()).cloned());
        Self {
            backend,
            event_id,
            profile,
            title: None,
        }
    }

    /// 事件携带的可读标题（如 Alma 线程标题）；没有对应 Bot 档案时用它。
    pub(crate) fn with_title(mut self, title: Option<&'a str>) -> Self {
        self.title = title.map(str::trim).filter(|title| !title.is_empty());
        self
    }

    /// 展示名：Bot 档案名 → 事件标题 → 本地化的「未命名会话」。
    ///
    /// 事件 id 是线程/会话的内部标识（Alma 线程 id 形如 UUID），没有标题时宁可显示
    /// 通用占位名，也不把裸 id 摆给用户看。
    pub(crate) fn name(&self) -> String {
        self.profile
            .as_ref()
            .map(|bot| bot.name.trim())
            .filter(|name| !name.is_empty())
            .or(self.title)
            .map(str::to_owned)
            .unwrap_or_else(|| i18n::t("wt.bot.untitled"))
    }

    pub(crate) fn conversation(&self) -> Option<String> {
        crate::configured_window_router(&crate::current_config()).event_conversation(
            self.backend,
            self.event_id,
            self.profile.as_ref(),
        )
    }
}

/// 按注册 launcher 的可用性解析目标；窗口协议不在目标选择逻辑中分叉。
pub fn resolve_prompt_open_target(
    state: &PromptTargetState,
    is_available: &dyn Fn(BackendId) -> bool,
) -> Option<PromptOpenTarget> {
    let (backend, bot_id, recent) = match &state.selected {
        PromptTarget::Bot { backend, bot_id } => (*backend, bot_id, false),
        PromptTarget::Auto => match &state.last_active {
            Some(PromptTarget::Bot { backend, bot_id })
                if state.enabled_backends.contains(backend) =>
            {
                (*backend, bot_id, true)
            }
            _ => {
                return state
                    .enabled_backends
                    .iter()
                    .copied()
                    .find(|backend| is_available(*backend))
                    .map(PromptOpenTarget::main)
            }
        },
    };
    if !state.enabled_backends.contains(&backend) || !is_available(backend) {
        return None;
    }
    if let Some(bot) = state
        .bots
        .iter()
        .find(|bot| bot.backend == backend && (bot.bot_id == *bot_id || bot.slug == *bot_id))
    {
        return Some(PromptOpenTarget::bot(
            backend,
            bot.bot_id.clone(),
            bot.dm_thread_id.clone().filter(|id| !id.trim().is_empty()),
        ));
    }
    if recent {
        if let Some(conversation) = crate::configured_window_router(&crate::current_config())
            .event_conversation(backend, bot_id, event_profile(backend, bot_id, &state.bots))
        {
            return Some(PromptOpenTarget::conversation(backend, conversation));
        }
    }
    Some(PromptOpenTarget::main(backend))
}

/// 配置里固定的默认目标；`default_backend` 为空或无效时返回 `Auto`。
pub fn initial_prompt_target(config: &Config) -> PromptTarget {
    let Some(backend) = BackendId::parse(&config.backends.default_backend) else {
        return PromptTarget::Auto;
    };
    let bot_id = config.backends.default_bot_id.trim();
    if bot_id.is_empty() {
        return PromptTarget::Auto;
    }
    PromptTarget::Bot {
        backend,
        bot_id: bot_id.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// BotEvent → 桌宠 / 徽章 / Toast 状态映射（纯函数，便于单测）
// ---------------------------------------------------------------------------

/// `BotEvent::StatusChanged` 的 `BotRunState` 映射到桌宠工作态动画档位。
#[cfg(test)]
pub fn bot_state_to_work_state(state: BotRunState) -> Option<WorkState> {
    match state {
        BotRunState::Working => Some(WorkState::Working),
        BotRunState::NeedsInput => Some(WorkState::Waiting),
        BotRunState::Done => Some(WorkState::Success),
        BotRunState::Error => Some(WorkState::Error),
        BotRunState::Idle => None,
    }
}

/// 将事件摘要归一化为 snake_case 协议标识符，便于匹配内部事件标记。
fn normalize_event_token(summary: &str) -> String {
    summary.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

/// 结合当前状态与后端事件摘要，将跨后端状态映射成更自然的桌宠工作档位：
/// 刚开跑先进入「思考」，进入工具/子代理或后续轮询自然切到「干活」，子代理收尾走「阶段结果」。
pub fn bot_event_work_state(
    state: BotRunState,
    summary: &str,
    current: Option<WorkState>,
) -> Option<WorkState> {
    match state {
        BotRunState::Idle => None,
        BotRunState::NeedsInput => Some(WorkState::Waiting),
        BotRunState::Done => Some(WorkState::Success),
        BotRunState::Error => Some(WorkState::Error),
        BotRunState::Working => {
            let token = normalize_event_token(summary);
            if token == "thinking" {
                Some(WorkState::Thinking)
            } else if token == "subagent_completed" {
                Some(WorkState::Result)
            } else if matches!(
                token.as_str(),
                "tool_executed" | "subagent_message_added" | "working"
            ) || matches!(current, Some(WorkState::Working | WorkState::Result))
            {
                Some(WorkState::Working)
            } else {
                Some(WorkState::Thinking)
            }
        }
    }
}

/// 工作台词是否应保持当前这一句：进行中的高频事件（档位切换/重复状态）在轮换间隔内
/// 只更新动画档位，不重新抽台词，避免气泡文字被闪成走马灯。终态切换或换会话时允许立即刷新。
pub fn should_keep_bot_work_phrase(
    active: bool,
    current: Option<WorkState>,
    next: WorkState,
    target_changed: bool,
    within_interval: bool,
) -> bool {
    active
        && (current == Some(WorkState::Waiting)) == (next == WorkState::Waiting)
        && !next.is_terminal()
        && !current.is_some_and(WorkState::is_terminal)
        && !target_changed
        && within_interval
}

/// 别的会话正在等待/终态时，是否忽略这条低优先级工作态事件：跨会话高频消息
/// （如另一个线程的 `message_added`）不该把等待或终态从气泡上挤掉。
pub fn should_ignore_bot_work_update(
    active: bool,
    current: Option<WorkState>,
    other_session: bool,
    next: WorkState,
) -> bool {
    active && other_session && current.is_some_and(|current| current.priority() > next.priority())
}

/// 流式增量是否应重新点亮工作态：仅在尚未进入工作态或切换到另一会话时；
/// 同一会话的 token 级 delta 不应反复触发台词轮换。
pub fn should_republish_bot_work_from_stream(
    active: bool,
    current_session: Option<&str>,
    session: &str,
) -> bool {
    !active || current_session.is_some_and(|current| current != session)
}

/// 内置人性化多语言桌宠工作台词池（每个档位多句轮询，避免冰冷的内部事件名）。
pub fn humanized_work_phrases(state: WorkState) -> Vec<String> {
    humanized_work_phrases_in(i18n::active(), state)
}

/// 按指定语言取内置工作台词池（便于测试固定语言，不受进程当前语言影响）。
pub fn humanized_work_phrases_in(locale: i18n::Locale, state: WorkState) -> Vec<String> {
    let lines: Vec<String> = match state {
        WorkState::Thinking => vec![
            i18n::t_in(locale, "wt.pet_work.thinking_1"),
            i18n::t_in(locale, "wt.pet_work.thinking_2"),
            i18n::t_in(locale, "wt.pet_work.thinking_3"),
            i18n::t_in(locale, "wt.pet_work.thinking_4"),
            i18n::t_in(locale, "wt.pet_work.thinking_5"),
        ],
        WorkState::Working => vec![
            i18n::t_in(locale, "wt.pet_work.working_1"),
            i18n::t_in(locale, "wt.pet_work.working_2"),
            i18n::t_in(locale, "wt.pet_work.working_3"),
            i18n::t_in(locale, "wt.pet_work.working_4"),
            i18n::t_in(locale, "wt.pet_work.working_5"),
            i18n::t_in(locale, "wt.pet_work.working_6"),
        ],
        WorkState::Result => vec![
            i18n::t_in(locale, "wt.pet_work.result_1"),
            i18n::t_in(locale, "wt.pet_work.result_2"),
            i18n::t_in(locale, "wt.pet_work.result_3"),
        ],
        WorkState::Waiting => vec![
            i18n::t_in(locale, "wt.pet_work.waiting_1"),
            i18n::t_in(locale, "wt.pet_work.waiting_2"),
            i18n::t_in(locale, "wt.pet_work.waiting_3"),
        ],
        WorkState::Success => vec![
            i18n::t_in(locale, "wt.pet_work.success_1"),
            i18n::t_in(locale, "wt.pet_work.success_2"),
            i18n::t_in(locale, "wt.pet_work.success_3"),
            i18n::t_in(locale, "wt.pet_work.success_4"),
        ],
        WorkState::Error => vec![
            i18n::t_in(locale, "wt.pet_work.error_1"),
            i18n::t_in(locale, "wt.pet_work.error_2"),
            i18n::t_in(locale, "wt.pet_work.error_3"),
        ],
    };
    lines
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

/// 工作态台词池：中文界面优先用素材包 `workStatusTexts` 的同档台词，英文界面或素材缺失/
/// 空组时回退内置本地化台词池。Alma/Bot 状态路径与 DSH 工作态路径共用这一条取材规则。
pub fn work_phrase_pool(state: WorkState, pack_texts: &[Vec<String>]) -> Vec<String> {
    work_phrase_pool_in(i18n::active(), state, pack_texts)
}

/// 与 [`work_phrase_pool`] 相同，但显式指定语言。
pub fn work_phrase_pool_in(
    locale: i18n::Locale,
    state: WorkState,
    pack_texts: &[Vec<String>],
) -> Vec<String> {
    if locale == i18n::Locale::ZhCn {
        if let Some(group) = pack_texts.get(state.index()) {
            let mut lines: Vec<String> = Vec::new();
            for line in group {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !lines.iter().any(|existing| existing == trimmed) {
                    lines.push(trimmed.to_owned());
                }
            }
            if !lines.is_empty() {
                return lines;
            }
        }
    }
    humanized_work_phrases_in(locale, state)
}

/// 按游标轮询抽取下一句工作台词，避免相邻两句重复。
pub fn next_rotating_work_phrase(
    state: WorkState,
    pack_texts: &[Vec<String>],
    prev: Option<&str>,
    cursor: usize,
) -> String {
    let pool = work_phrase_pool(state, pack_texts);
    if pool.is_empty() {
        return i18n::t("wt.bot.state_working");
    }
    let idx = cursor % pool.len();
    if pool.len() > 1 && prev == Some(pool[idx].as_str()) {
        return pool[(idx + 1) % pool.len()].clone();
    }
    pool[idx].clone()
}

/// 过滤内部事件名/机器噪声，仅把真正可读的错误或提示透传给 Toast，其余回落本地化文案。
pub fn sanitize_bot_toast_summary(summary: &str) -> Option<String> {
    let trimmed = summary.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((head, rest)) = trimmed.split_once(':') {
        if normalize_event_token(head) == "generation_error" {
            let detail = rest.trim();
            if detail.is_empty() || looks_like_machine_noise(detail) {
                return None;
            }
            return Some(compact_bubble_text(detail, 80));
        }
    }
    let token = normalize_event_token(trimmed);
    if matches!(
        token.as_str(),
        "generating"
            | "idle"
            | "working"
            | "done"
            | "error"
            | "needs_input"
            | "waiting"
            | "message_added"
            | "subagent_message_added"
            | "subagent_completed"
            | "generation_completed"
            | "generation_stopped"
            | "generation_error"
            | "message_will_send"
            | "message_received"
            | "tool_executed"
            | "tool_error"
            | "thread_activated"
            | "app_will_quit"
    ) || looks_like_machine_noise(trimmed)
    {
        return None;
    }
    Some(compact_bubble_text(trimmed, 80))
}

/// 折叠空白与换行并按字符上限截断气泡文案，避免过长文本把桌宠气泡撑成高柱。
pub fn compact_bubble_text(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = normalized.chars().count();
    if count <= max_chars || max_chars <= 1 {
        return normalized;
    }
    let mut out: String = normalized.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// 判断一段文本是否属于原始路径/JSON/工具参数等机器噪声（不应直接塞进桌宠气泡或提醒条）。
pub fn looks_like_machine_noise(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    // 裸 JSON 对象/数组片段或代码块围栏
    if trimmed.starts_with("{\"")
        || trimmed.starts_with("```")
        || trimmed.contains("\":\"")
        || trimmed.contains("\":")
    {
        return true;
    }
    // 典型绝对路径前缀或高密度路径分隔符（例如连续拼接的文件路径）
    for prefix in [
        "/home/",
        "/usr/",
        "/tmp/",
        "/var/",
        "/etc/",
        "/gnu/store/",
        "C:\\",
    ] {
        if trimmed.contains(prefix) {
            return true;
        }
    }
    let slash_count = trimmed.chars().filter(|&ch| ch == '/').count();
    if slash_count >= 3 && trimmed.split_whitespace().count() <= 2 {
        return true;
    }
    // 单个超长无空格标识符（路径拼接、哈希、base64 等）
    trimmed
        .split_whitespace()
        .any(|token| token.chars().count() >= 28 && !token.starts_with("http"))
}

/// 桌宠表情反应的五种合法情绪名。
pub const PET_REACTIONS: [&str; 5] = ["happy", "sleepy", "curious", "alert", "celebrate"];

/// 规范化情绪名：只接受五种合法值，其余（含空串）回退 `happy`。
pub fn normalize_pet_reaction(reaction: &str) -> &'static str {
    match reaction.trim().to_ascii_lowercase().as_str() {
        "sleepy" => "sleepy",
        "curious" => "curious",
        "alert" => "alert",
        "celebrate" => "celebrate",
        _ => "happy",
    }
}

/// `PetAction::Emote` 的桌宠动作反馈。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PetReactionBehavior {
    /// `sleepy` 走睡眠状态机。
    Sleep,
    /// 其余情绪播放对应一次性动画（缺失素材时由桌宠播放器回退 idle）。
    PlayOnce(String),
}

/// 情绪 → 桌宠动作反馈映射。
pub fn pet_reaction_behavior(reaction: &str) -> PetReactionBehavior {
    match normalize_pet_reaction(reaction) {
        "sleepy" => PetReactionBehavior::Sleep,
        other => PetReactionBehavior::PlayOnce(other.to_owned()),
    }
}

// ---------------------------------------------------------------------------
// 运行时命令与结果
// ---------------------------------------------------------------------------

/// 原生设置中心发出的控制命令。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimeCommand {
    EnableBackend(BackendId),
    DisableBackend(BackendId),
    ResyncPlugin(BackendId),
    UninstallPlugin(BackendId),
    DetectAll,
    ListAllBots,
    RefreshBackend(BackendId),
}

/// 失败的操作类型（供设置中心拼出可本地化的三要素报错）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackendOpKind {
    Enable(BackendId),
    Disable(BackendId),
    ResyncPlugin(BackendId),
    UninstallPlugin(BackendId),
    DetectAll,
    ListAllBots,
    RefreshBackend(BackendId),
}

/// 失败原因：操作 + 阶段 + 具体原因（界面补上「重试 / 查看日志」下一步）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackendOpError {
    pub operation: BackendOpKind,
    pub stage: &'static str,
    pub detail: String,
}

/// 单个后端的状态快照。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackendStatusSnapshot {
    pub id: BackendId,
    pub enabled: bool,
    pub detection: BackendDetection,
    pub plugin_state: PluginState,
    pub capabilities: BackendCapabilities,
    pub bots: Vec<BotProfile>,
    pub bots_error: Option<String>,
}

/// 全部后端的状态快照。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BackendSnapshot {
    pub statuses: Vec<BackendStatusSnapshot>,
}

impl BackendSnapshot {
    pub fn status(&self, id: BackendId) -> Option<&BackendStatusSnapshot> {
        self.statuses.iter().find(|status| status.id == id)
    }
}

/// 异步控制命令的回调结果：成功快照与可选的失败原因。
#[derive(Clone, Debug)]
pub struct RuntimeOutcome {
    pub snapshot: BackendSnapshot,
    pub error: Option<BackendOpError>,
}

/// 后台运行事件与 UI 回调的共享句柄。
type RuntimeCallback = Rc<dyn Fn(RuntimeOutcome)>;
type BotEventSink = Rc<dyn Fn(BotEvent)>;
type BridgeSink = Rc<dyn Fn(BridgeEvent)>;

struct DshBridge {
    prompt_pending: bool,
    commands: async_channel::Sender<BridgeCommand>,
    task: tokio::task::JoinHandle<()>,
    ui_task: glib::JoinHandle<()>,
}

impl Drop for DshBridge {
    fn drop(&mut self) {
        self.task.abort();
        self.ui_task.abort();
    }
}

/// 每后端独立串行锁：同一后端的 Enable/Disable/Resync/Uninstall 不并发执行。
struct BackendLocks {
    locks: RefCell<HashMap<BackendId, Arc<tokio::sync::Mutex<()>>>>,
}

impl BackendLocks {
    fn new() -> Self {
        Self {
            locks: RefCell::new(HashMap::new()),
        }
    }

    fn for_backend(&self, id: BackendId) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(
            self.locks
                .borrow_mut()
                .entry(id)
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }
}

/// 多后端运行时：共享适配器实例、动态事件流与异步操作分发。
pub struct BackendRuntime {
    manager: RefCell<Arc<BackendManager>>,
    dsh_backend: RefCell<Arc<DshBackend>>,
    worker: tokio::runtime::Runtime,
    bot_events_tx: async_channel::Sender<(BackendId, BotEvent)>,
    bot_events_rx: RefCell<Option<async_channel::Receiver<(BackendId, BotEvent)>>>,
    bot_event_sink: Rc<RefCell<Option<BotEventSink>>>,
    subscriptions: RefCell<HashMap<BackendId, tokio::task::JoinHandle<()>>>,
    backend_locks: BackendLocks,
    bridge_sink: Rc<RefCell<Option<BridgeSink>>>,
    bridge: RefCell<Option<DshBridge>>,
    prompt_target: RefCell<PromptTarget>,
    last_active: RefCell<Option<PromptTarget>>,
    bots: RefCell<Vec<BotProfile>>,
}

impl Drop for BackendRuntime {
    fn drop(&mut self) {
        self.bridge.get_mut().take();
        for (_, task) in self.subscriptions.get_mut().drain() {
            task.abort();
        }
        self.manager.get_mut().shutdown_all();
    }
}

impl BackendRuntime {
    /// 用应用配置构造共享适配器与专用 tokio 后台线程。
    pub fn new(config: &Config) -> Result<Rc<Self>, BackendError> {
        let (manager, dsh_backend) = create_backend_registry(config)?;
        let worker = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("bot-glance-backend")
            .enable_all()
            .build()
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let (bot_events_tx, bot_events_rx) = async_channel::unbounded();
        Ok(Rc::new(Self {
            manager: RefCell::new(Arc::new(manager)),
            dsh_backend: RefCell::new(dsh_backend),
            worker,
            bot_events_tx,
            bot_events_rx: RefCell::new(Some(bot_events_rx)),
            bot_event_sink: Rc::new(RefCell::new(None)),
            subscriptions: RefCell::new(HashMap::new()),
            backend_locks: BackendLocks::new(),
            bridge_sink: Rc::new(RefCell::new(None)),
            bridge: RefCell::new(None),
            prompt_target: RefCell::new(initial_prompt_target(config)),
            last_active: RefCell::new(None),
            bots: RefCell::new(Vec::new()),
        }))
    }

    /// 当前共享的 `BackendManager` 克隆（内部全是 `Arc`）。
    pub fn manager(&self) -> Arc<BackendManager> {
        self.manager.borrow().clone()
    }

    /// 注册统一 `BotEvent` 回调（在 GTK 主线程调用）。
    pub fn set_bot_event_sink(&self, sink: BotEventSink) {
        *self.bot_event_sink.borrow_mut() = Some(sink);
    }

    /// 注册 DSH `BridgeEvent` 回调（companion、主窗口状态与托盘逻辑）。
    pub fn set_bridge_sink(&self, sink: BridgeSink) {
        *self.bridge_sink.borrow_mut() = Some(sink);
    }

    /// 启动统一事件消费循环（`glib::spawn_local`），必须在 GTK 主线程调用一次。
    pub fn start_event_pump(self: &Rc<Self>) {
        let Some(receiver) = self.bot_events_rx.borrow_mut().take() else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            while let Ok((id, event)) = receiver.recv().await {
                let Some(runtime) = weak.upgrade() else {
                    break;
                };
                if runtime.config_enabled_backends().contains(&id) {
                    runtime.dispatch_bot_event(event);
                }
            }
        });
    }

    fn start_subscription(&self, id: BackendId) {
        let mut subscriptions = self.subscriptions.borrow_mut();
        if subscriptions
            .get(&id)
            .is_some_and(|task| !task.is_finished())
        {
            return;
        }
        let manager = self.manager();
        let sender = self.bot_events_tx.clone();
        let task = self.worker.spawn(async move {
            match manager.subscribe(id).await {
                Ok(stream) => {
                    while let Ok(event) = stream.recv().await {
                        if sender.send((id, event)).await.is_err() {
                            break;
                        }
                    }
                }
                Err(error) => log::warn!("backend {id}: subscription failed: {error}"),
            }
        });
        subscriptions.insert(id, task);
    }

    fn stop_subscription(&self, id: BackendId) {
        if let Some(task) = self.subscriptions.borrow_mut().remove(&id) {
            task.abort();
            if let Err(error) = self.manager().shutdown_backend(id) {
                log::warn!("backend {id}: shutdown failed: {error}");
            }
        }
    }

    pub(crate) fn apply_streams_from_config(self: &Rc<Self>) {
        let config = crate::current_config();
        let enabled = self.config_enabled_backends();
        let bridge_owner = self.dsh_backend.borrow().id();
        for id in self.manager().backends() {
            if enabled.contains(&id) || id == bridge_owner {
                self.start_subscription(id);
            } else if self.subscriptions.borrow().contains_key(&id) {
                self.stop_subscription(id);
                crate::clear_companion_backend(id);
            }
        }
        if enabled.contains(&bridge_owner) {
            self.start_dsh_bridge();
            self.update_dsh_routing(&config);
        } else if self.dsh_bridge_active() {
            self.stop_dsh_bridge();
            crate::clear_companion_backend(bridge_owner);
        }
        let selected = self.prompt_target.take().normalized(&enabled);
        self.prompt_target.replace(selected);
        self.last_active.borrow_mut().take_if(|target| matches!(target, PromptTarget::Bot { backend, .. } if !enabled.contains(backend)));
        self.bots
            .borrow_mut()
            .retain(|bot| enabled.contains(&bot.backend));
    }

    pub fn apply_startup(self: &Rc<Self>) {
        let enabled = self.config_enabled_backends();
        match enabled.as_slice() {
            [] => log::info!(
                "backend runtime: no backend enabled; running companion without live streams"
            ),
            enabled => log::info!("backend runtime: starting enabled backends: {enabled:?}"),
        }
        self.apply_streams_from_config();
        if !enabled.is_empty() {
            self.refresh(RuntimeCommand::DetectAll, Rc::new(|_| {}));
        }
    }

    /// 静默刷新已启用后端的 Bot 列表，完成后在 GTK 主线程触发轻量回调（供 Quick Prompt 下拉框实时刷新）。
    pub fn refresh_bots_silently(self: &Rc<Self>, on_done: Rc<dyn Fn()>) {
        if self.config_enabled_backends().is_empty() {
            on_done();
            return;
        }
        self.refresh(
            RuntimeCommand::ListAllBots,
            Rc::new(move |_| {
                on_done();
            }),
        );
    }

    /// 配置热重载后更新已运行 DSH bridge 的快捷输入路由。
    fn update_dsh_routing(&self, config: &Config) {
        let bridge = self.bridge.borrow();
        let Some(bridge) = bridge.as_ref() else {
            return;
        };
        let routing = crate::prompt_routing_from_config(config, &mut |key| std::env::var(key).ok());
        let _ = bridge
            .commands
            .try_send(BridgeCommand::UpdateRouting(routing));
    }

    /// 启动单一 DSH bridge，事件喂入共享 `DshBackend::publish_bridge_event`。
    fn start_dsh_bridge(self: &Rc<Self>) {
        if self.bridge.borrow().is_some() {
            return;
        }
        let config = crate::current_config();
        let base = config.dsh.url.clone();
        let routing =
            crate::prompt_routing_from_config(&config, &mut |key| std::env::var(key).ok());
        let (events, bridge_rx) = async_channel::unbounded::<BridgeEvent>();
        let (commands, command_rx) = async_channel::unbounded::<BridgeCommand>();
        let task = self.worker.spawn(async move {
            crate::dsh_client::run_bridge_with_routing(base, events, command_rx, routing).await;
        });
        let weak = Rc::downgrade(self);
        let ui_task = glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = bridge_rx.recv().await {
                let Some(runtime) = weak.upgrade() else {
                    break;
                };
                runtime.handle_bridge_event(event);
            }
        });
        *self.bridge.borrow_mut() = Some(DshBridge {
            prompt_pending: false,
            commands,
            task,
            ui_task,
        });
        log::info!("DSH bridge started");
    }

    /// 干净停止 DSH bridge（关闭命令通道并取消后台与 UI 消费任务）。
    fn stop_dsh_bridge(&self) {
        let Some(bridge) = self.bridge.borrow_mut().take() else {
            return;
        };
        if bridge.prompt_pending {
            crate::notify_prompt_result(Err(i18n::t("wt.prompt.interrupted")));
        }
        log::info!("DSH bridge stopped");
    }

    fn handle_bridge_event(self: &Rc<Self>, event: BridgeEvent) {
        match &event {
            BridgeEvent::PromptFailed { .. } | BridgeEvent::PromptSubmitted { .. } => {
                if let Some(bridge) = self.bridge.borrow_mut().as_mut() {
                    bridge.prompt_pending = false;
                }
            }
            BridgeEvent::Session(SessionEvent::Removed { .. }) => {}
            BridgeEvent::Session(_) => {
                let backend = self.dsh_backend.borrow().id();
                self.last_active.replace(Some(PromptTarget::Bot {
                    backend,
                    bot_id: bot_glance_dsh_adapter::WORKSPACE_BOT_ID.to_owned(),
                }));
                self.manager.borrow().mark_active(backend);
            }
            _ => self.dsh_backend.borrow().publish_bridge_event(&event),
        }
        if let Some(sink) = self.bridge_sink.borrow().as_ref() {
            let sink = Rc::clone(sink);
            sink(event);
        }
    }

    /// DSH bridge 是否处于运行状态。
    pub fn dsh_bridge_active(&self) -> bool {
        self.bridge.borrow().is_some()
    }

    /// 向正在运行的 DSH bridge 发起立即重连。
    pub fn reconnect_dsh(&self) {
        if let Some(bridge) = self.bridge.borrow().as_ref() {
            let _ = bridge.commands.try_send(BridgeCommand::Retry);
        }
    }

    /// 清除当前绑定的 DSH 会话，下一条快捷输入将新建会话。
    pub fn new_chat_session(&self) {
        if let Some(bridge) = self.bridge.borrow().as_ref() {
            let _ = bridge.commands.try_send(BridgeCommand::NewChatSession);
        }
    }

    fn dispatch_bot_event(self: &Rc<Self>, event: BotEvent) {
        if let BotEvent::StatusChanged {
            backend,
            bot_id,
            state,
            ..
        } = &event
        {
            if *state != BotRunState::Idle {
                let canonical_bot_id = event_profile(*backend, bot_id, &self.bots.borrow())
                    .map(|bot| bot.bot_id.clone())
                    .unwrap_or_else(|| bot_id.clone());
                *self.last_active.borrow_mut() = Some(PromptTarget::Bot {
                    backend: *backend,
                    bot_id: canonical_bot_id,
                });
                self.manager().mark_active(*backend);
            }
        }
        if let Some(sink) = self.bot_event_sink.borrow().as_ref() {
            let sink = Rc::clone(sink);
            sink(event);
        }
    }

    // -----------------------------------------------------------------------
    // 配置与目标状态
    // -----------------------------------------------------------------------

    fn config_enabled_backends(&self) -> Vec<BackendId> {
        let registered = self.manager.borrow().backends();
        crate::current_config()
            .backends
            .enabled_ids()
            .into_iter()
            .filter(|id| registered.contains(id))
            .collect()
    }

    fn absorb_snapshot(&self, snapshot: &BackendSnapshot) {
        let mut cache = self.bots.borrow_mut();
        for status in &snapshot.statuses {
            cache.retain(|bot| bot.backend != status.id);
            if status.enabled && status.bots_error.is_none() {
                cache.extend(status.bots.iter().cloned());
            }
        }
    }

    /// 构造当前 Quick Prompt 目标状态（启用后端、缓存 Bot、当前选中目标与最近活跃）。
    pub fn prompt_target_state(&self) -> PromptTargetState {
        let enabled_backends = self.config_enabled_backends();
        let bots: Vec<BotProfile> = self
            .bots
            .borrow()
            .iter()
            .filter(|bot| enabled_backends.contains(&bot.backend))
            .cloned()
            .collect();
        let manager = self.manager();
        let workspace_backends = enabled_backends
            .iter()
            .copied()
            .filter(|id| manager.capabilities(*id).workspace_mode)
            .collect();
        let workspace_targets = bots
            .iter()
            .filter(|bot| manager.is_workspace_target(bot.backend, &bot.bot_id))
            .map(|bot| (bot.backend, bot.bot_id.clone()))
            .collect();
        let selected = self
            .prompt_target
            .borrow()
            .clone()
            .normalized(&enabled_backends);
        PromptTargetState {
            enabled_backends,
            bots,
            selected,
            last_active: self.last_active.borrow().clone(),
            workspace_backends,
            workspace_targets,
        }
    }

    /// 切换 Quick Prompt 当前目标；停用后端上的固定 Bot 目标会被规范化为 `Auto`。
    pub fn select_prompt_target(&self, target: PromptTarget) {
        let enabled = self.config_enabled_backends();
        *self.prompt_target.borrow_mut() = target.normalized(&enabled);
    }

    // -----------------------------------------------------------------------
    // 异步控制命令
    // -----------------------------------------------------------------------

    /// 统一命令入口：由原生设置中心调用，结果在 GTK 主线程回调。
    pub fn dispatch(self: &Rc<Self>, command: RuntimeCommand, callback: RuntimeCallback) {
        match command {
            RuntimeCommand::EnableBackend(id) => self.enable_backend(id, callback),
            RuntimeCommand::DisableBackend(id) => self.disable_backend(id, callback),
            RuntimeCommand::ResyncPlugin(id) => self.resync_plugin(id, callback),
            RuntimeCommand::UninstallPlugin(id) => self.uninstall_plugin(id, callback),
            RuntimeCommand::DetectAll => self.refresh(RuntimeCommand::DetectAll, callback),
            RuntimeCommand::ListAllBots => self.refresh(RuntimeCommand::ListAllBots, callback),
            RuntimeCommand::RefreshBackend(id) => self.refresh_backend(id, callback),
        }
    }

    /// 在 tokio 后台执行 future，完成后在 GTK 主线程调用 `on_done`。
    fn background<T, F>(&self, future: F, on_done: impl FnOnce(T) + 'static)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let (sender, receiver) = async_channel::bounded::<T>(1);
        self.worker.spawn(async move {
            let _ = sender.send(future.await).await;
        });
        #[cfg(test)]
        on_done(receiver.recv_blocking().expect("background operation"));
        #[cfg(not(test))]
        glib::MainContext::default().spawn_local(async move {
            if let Ok(value) = receiver.recv().await {
                on_done(value);
            }
        });
    }

    /// 探测全部后端（并在已启用且就绪时拉取 Bot 列表）。
    pub fn refresh(self: &Rc<Self>, command: RuntimeCommand, callback: RuntimeCallback) {
        let manager = self.manager();
        let enabled = self.config_enabled_backends();
        let list_bots = matches!(command, RuntimeCommand::ListAllBots);
        let op = if list_bots {
            BackendOpKind::ListAllBots
        } else {
            BackendOpKind::DetectAll
        };
        let weak = Rc::downgrade(self);
        let cb = Rc::clone(&callback);
        self.background(
            async move {
                let statuses = probe_statuses(&manager, &enabled, true).await;
                let error = if list_bots {
                    statuses.iter().find_map(|status| {
                        status.bots_error.as_ref().map(|detail| BackendOpError {
                            operation: op.clone(),
                            stage: "connect",
                            detail: detail.clone(),
                        })
                    })
                } else {
                    None
                };
                let snapshot = BackendSnapshot { statuses };
                (snapshot, error)
            },
            move |(snapshot, error)| {
                if let Some(runtime) = weak.upgrade() {
                    runtime.absorb_snapshot(&snapshot);
                }
                cb(RuntimeOutcome { snapshot, error });
            },
        );
    }

    /// 仅重新探测单个后端并刷新它的 Bot 列表（供卡片内「重新连接」与刷新使用）。
    pub fn refresh_backend(self: &Rc<Self>, id: BackendId, callback: RuntimeCallback) {
        let manager = self.manager();
        let enabled = self.config_enabled_backends();
        let op = BackendOpKind::RefreshBackend(id);
        let weak = Rc::downgrade(self);
        let cb = Rc::clone(&callback);
        self.background(
            async move {
                let status = probe_status_for(&manager, &enabled, id, true).await;
                let error = status.bots_error.as_ref().map(|detail| BackendOpError {
                    operation: op,
                    stage: "connect",
                    detail: detail.clone(),
                });
                (
                    BackendSnapshot {
                        statuses: vec![status],
                    },
                    error,
                )
            },
            move |(snapshot, error)| {
                if let Some(runtime) = weak.upgrade() {
                    runtime.absorb_snapshot(&snapshot);
                }
                cb(RuntimeOutcome { snapshot, error });
            },
        );
    }

    /// 开关打开即连通：探测 → 安装/更新随包插件 → 启用并刷新 → 校验连通 → 写配置 → 起事件流。
    pub fn enable_backend(self: &Rc<Self>, id: BackendId, callback: RuntimeCallback) {
        self.enable_or_resync(id, BackendOpKind::Enable(id), callback);
    }

    pub fn reconnect_backend(&self, id: BackendId) {
        if !self.config_enabled_backends().contains(&id) {
            return;
        }
        if id == self.dsh_backend.borrow().id() {
            self.reconnect_dsh();
        } else {
            self.stop_subscription(id);
            self.start_subscription(id);
        }
    }

    /// 重新同步插件（要求后端已启用；不改配置开关）。
    pub fn resync_plugin(self: &Rc<Self>, id: BackendId, callback: RuntimeCallback) {
        self.enable_or_resync(id, BackendOpKind::ResyncPlugin(id), callback);
    }

    fn enable_or_resync(
        self: &Rc<Self>,
        id: BackendId,
        op: BackendOpKind,
        callback: RuntimeCallback,
    ) {
        let manager = self.manager();
        let backend_lock = self.backend_locks.for_backend(id);
        let old_enabled = self.config_enabled_backends();
        let mut new_enabled = old_enabled.clone();
        if !new_enabled.contains(&id) {
            new_enabled.push(id);
        }
        let change_config = matches!(op, BackendOpKind::Enable(_));
        let probe_enabled = if change_config {
            new_enabled
        } else {
            old_enabled.clone()
        };
        let probe_enabled_on_error = old_enabled;
        let op_for_future = op.clone();
        let weak = Rc::downgrade(self);
        let cb = Rc::clone(&callback);
        self.background(
            async move {
                let _guard = backend_lock.lock().await;
                let mut detection = blocking_detect(manager.clone(), id).await;
                let auth_setup = manager.can_enable_without_auth(id)
                    && matches!(detection, BackendDetection::NeedsAuth);
                if !matches!(detection, BackendDetection::Ready { .. }) && !auth_setup {
                    let snapshot = BackendSnapshot {
                        statuses: probe_statuses(&manager, &probe_enabled_on_error, true).await,
                    };
                    return (
                        snapshot,
                        Some(BackendOpError {
                            operation: op_for_future,
                            stage: "detect",
                            detail: detection_detail(detection),
                        }),
                    );
                }
                if let Err(error) = manager.enable_backend(id).await {
                    let snapshot = BackendSnapshot {
                        statuses: probe_statuses(&manager, &probe_enabled_on_error, true).await,
                    };
                    return (
                        snapshot,
                        Some(BackendOpError {
                            operation: op_for_future,
                            stage: "plugin",
                            detail: error.to_string(),
                        }),
                    );
                }
                if auth_setup {
                    detection = blocking_detect(manager.clone(), id).await;
                    if !matches!(detection, BackendDetection::Ready { .. }) {
                        let snapshot = BackendSnapshot {
                            statuses: probe_statuses(&manager, &probe_enabled_on_error, true).await,
                        };
                        return (
                            snapshot,
                            Some(BackendOpError {
                                operation: op_for_future,
                                stage: "connect",
                                detail: i18n::t("wt.settings.backend_setup_needs_auth"),
                            }),
                        );
                    }
                }
                match manager.list_bots(id).await {
                    Err(error) => {
                        let snapshot = BackendSnapshot {
                            statuses: probe_statuses(&manager, &probe_enabled_on_error, true).await,
                        };
                        (
                            snapshot,
                            Some(BackendOpError {
                                operation: op_for_future,
                                stage: "connect",
                                detail: error.to_string(),
                            }),
                        )
                    }
                    Ok(_) => {
                        let statuses = probe_statuses(&manager, &probe_enabled, true).await;
                        (BackendSnapshot { statuses }, None)
                    }
                }
            },
            move |(snapshot, error)| {
                let Some(runtime) = weak.upgrade() else {
                    return;
                };
                let mut snapshot = snapshot;
                let mut error = error;
                if error.is_none() && change_config {
                    if let Err(detail) = crate::set_backend_enabled(id, true) {
                        error = Some(BackendOpError {
                            operation: op.clone(),
                            stage: "config",
                            detail,
                        });
                        for status in &mut snapshot.statuses {
                            if status.id == id {
                                status.enabled = false;
                                status.bots.clear();
                            }
                        }
                    }
                } else if error.is_none() {
                    runtime.apply_streams_from_config();
                }

                runtime.absorb_snapshot(&snapshot);
                cb(RuntimeOutcome { snapshot, error });
            },
        );
    }

    /// 关闭后端：本地先干净停流并落盘 `enabled = false`，远端插件停用失败照实上报。
    pub fn disable_backend(self: &Rc<Self>, id: BackendId, callback: RuntimeCallback) {
        let manager = self.manager();
        let backend_lock = self.backend_locks.for_backend(id);
        let mut new_enabled = self.config_enabled_backends();
        new_enabled.retain(|backend| *backend != id);
        let enabled_for_probe = new_enabled.clone();
        let weak = Rc::downgrade(self);
        let cb = Rc::clone(&callback);
        self.background(
            async move {
                let _guard = backend_lock.lock().await;
                let remote = manager.disable_backend(id).await;
                let statuses = probe_statuses(&manager, &enabled_for_probe, true).await;
                (statuses, remote)
            },
            move |(statuses, remote)| {
                let Some(runtime) = weak.upgrade() else {
                    return;
                };
                let mut error = remote.err().map(|error| BackendOpError {
                    operation: BackendOpKind::Disable(id),
                    stage: "plugin",
                    detail: error.to_string(),
                });
                if let Err(detail) = crate::set_backend_enabled(id, false) {
                    if error.is_none() {
                        error = Some(BackendOpError {
                            operation: BackendOpKind::Disable(id),
                            stage: "config",
                            detail,
                        });
                    }
                }
                let snapshot = BackendSnapshot { statuses };
                runtime.absorb_snapshot(&snapshot);
                cb(RuntimeOutcome { snapshot, error });
            },
        );
    }

    /// 卸载随包插件：成功后关闭该后端并保存配置；失败保留开关状态并返回原因。
    pub fn uninstall_plugin(self: &Rc<Self>, id: BackendId, callback: RuntimeCallback) {
        let manager = self.manager();
        let backend_lock = self.backend_locks.for_backend(id);
        let old_enabled = self.config_enabled_backends();
        let mut new_enabled = old_enabled.clone();
        new_enabled.retain(|backend| *backend != id);
        let new_enabled_for_probe = new_enabled.clone();
        let old_enabled_for_probe = old_enabled.clone();
        let weak = Rc::downgrade(self);
        let cb = Rc::clone(&callback);
        self.background(
            async move {
                let _guard = backend_lock.lock().await;
                match manager.uninstall_plugin(id).await {
                    Ok(()) => {
                        let statuses = probe_statuses(&manager, &new_enabled_for_probe, true).await;
                        (BackendSnapshot { statuses }, None, true)
                    }
                    Err(error) => {
                        let statuses = probe_statuses(&manager, &old_enabled_for_probe, true).await;
                        (
                            BackendSnapshot { statuses },
                            Some(BackendOpError {
                                operation: BackendOpKind::UninstallPlugin(id),
                                stage: "plugin",
                                detail: error.to_string(),
                            }),
                            false,
                        )
                    }
                }
            },
            move |(snapshot, error, changed)| {
                let Some(runtime) = weak.upgrade() else {
                    return;
                };
                let mut error = error;
                if changed && error.is_none() {
                    if let Err(detail) = crate::set_backend_enabled(id, false) {
                        error = Some(BackendOpError {
                            operation: BackendOpKind::UninstallPlugin(id),
                            stage: "config",
                            detail,
                        });
                    }
                }
                runtime.absorb_snapshot(&snapshot);
                cb(RuntimeOutcome { snapshot, error });
            },
        );
    }

    pub(crate) fn prepare_reload(
        &self,
        previous: &Config,
        config: &Config,
    ) -> Result<(), BackendError> {
        let mut rebuild = previous.dsh.url != config.dsh.url
            || previous.dsh.home != config.dsh.home
            || previous.pet.ds_bot_endpoint != config.pet.ds_bot_endpoint
            || previous.pet.ds_bot_token != config.pet.ds_bot_token;
        if !rebuild && previous.backends != config.backends {
            for id in self.manager.borrow().backends() {
                if previous.backends.adapter_values(id)? != config.backends.adapter_values(id)? {
                    rebuild = true;
                    break;
                }
            }
        }
        if !rebuild {
            return Ok(());
        }
        let enabled = config.backends.enabled_ids();
        let (manager, dsh) = create_backend_registry(config)?;
        self.stop_dsh_bridge();
        for (id, task) in self.subscriptions.borrow_mut().drain() {
            task.abort();
            if !enabled.contains(&id) {
                crate::clear_companion_backend(id);
            }
        }
        self.manager.replace(Arc::new(manager)).shutdown_all();
        self.last_active.take();
        self.prompt_target.replace(initial_prompt_target(config));
        self.dsh_backend.replace(dsh);
        self.bots.borrow_mut().clear();
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Quick Prompt 目标路由
    // -----------------------------------------------------------------------

    /// 提交速记输入：按选中目标经 `BackendManager` 路由到 Alma Bot 或 DSH / DS-Bot。
    /// 返回 `Err` 表示同步校验未通过（未启用任何后端/命令无法入队）；异步结果经
    /// `crate::notify_prompt_result` 回传给面板。
    pub fn submit_prompt(
        self: &Rc<Self>,
        text: String,
        paths: Vec<PathBuf>,
        target: PromptTarget,
    ) -> Result<(), String> {
        let config = crate::current_config();
        let enabled = self.config_enabled_backends();
        if enabled.is_empty() {
            return Err(i18n::t("wt.prompt.target_empty"));
        }
        let target = target.normalized(&enabled);
        let manager = self.manager();
        let preferred = BackendId::parse(&config.backends.default_backend);
        let default_bot_id = config.backends.default_bot_id.clone();
        // 跟随最近活跃：优先本运行时记录，其次配置里固定默认，最后交由 manager 自动挑选。
        let explicit = match target {
            PromptTarget::Bot { backend, bot_id } => Some((backend, bot_id)),
            PromptTarget::Auto => match self.last_active.borrow().clone() {
                Some(PromptTarget::Bot { backend, bot_id }) if enabled.contains(&backend) => {
                    Some((backend, bot_id))
                }
                _ => match initial_prompt_target(&config) {
                    PromptTarget::Bot { backend, bot_id } if enabled.contains(&backend) => {
                        Some((backend, bot_id))
                    }
                    _ => None,
                },
            },
        };
        if let Some((backend, bot_id)) = explicit {
            return self.send_prompt(manager, backend, bot_id, text, paths);
        }
        let weak = Rc::downgrade(self);
        let resolver = manager.clone();
        self.background(
            async move {
                resolver
                    .resolve_target_bot(&enabled, preferred, &default_bot_id)
                    .await
            },
            move |resolved| {
                let Some(runtime) = weak.upgrade() else {
                    return;
                };
                let result =
                    resolved
                        .map_err(prompt_error)
                        .and_then(|TargetBot { backend, bot }| {
                            runtime.send_prompt(manager, backend, bot.bot_id, text, paths)
                        });
                if let Err(error) = result {
                    crate::notify_prompt_result(Err(error));
                }
            },
        );
        Ok(())
    }

    fn send_prompt(
        &self,
        manager: Arc<BackendManager>,
        backend: BackendId,
        bot_id: String,
        text: String,
        paths: Vec<PathBuf>,
    ) -> Result<(), String> {
        if !self.config_enabled_backends().contains(&backend) {
            return Err(i18n::t("wt.prompt.target_empty"));
        }
        if !Arc::ptr_eq(&manager, &self.manager.borrow()) {
            return Err(i18n::t("wt.prompt.interrupted"));
        }
        if backend == self.dsh_backend.borrow().id()
            && manager.is_workspace_target(backend, &bot_id)
        {
            let mut slot = self.bridge.borrow_mut();
            let bridge = slot
                .as_mut()
                .ok_or_else(|| i18n::t("wt.prompt.interrupted"))?;
            bridge
                .commands
                .try_send(BridgeCommand::QuickPrompt {
                    prompt: text,
                    paths,
                })
                .map_err(|_| i18n::t("wt.prompt.interrupted"))?;
            bridge.prompt_pending = true;
            return Ok(());
        }
        self.background(
            async move {
                manager
                    .send_message(backend, &bot_id, &text, &paths_to_attachments(&paths))
                    .await
            },
            |result| crate::notify_prompt_result(result.map_err(prompt_error)),
        );
        Ok(())
    }
}

fn prompt_error(error: BackendError) -> String {
    i18n::t_args("wt.prompt.send_failed", &[("reason", &error.to_string())])
}

fn paths_to_attachments(paths: &[PathBuf]) -> Vec<Attachment> {
    paths
        .iter()
        .map(|path| Attachment {
            name: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file")
                .to_owned(),
            path: path.to_string_lossy().into_owned(),
        })
        .collect()
}

async fn blocking_detect(manager: Arc<BackendManager>, id: BackendId) -> BackendDetection {
    tokio::task::spawn_blocking(move || manager.detect(id))
        .await
        .unwrap_or(BackendDetection::Stopped)
}

async fn probe_statuses(
    manager: &BackendManager,
    enabled: &[BackendId],
    fetch_bots: bool,
) -> Vec<BackendStatusSnapshot> {
    let mut statuses = Vec::new();
    for id in manager.backends() {
        statuses.push(probe_status_for(manager, enabled, id, fetch_bots).await);
    }
    statuses
}

async fn probe_status_for(
    manager: &BackendManager,
    enabled: &[BackendId],
    id: BackendId,
    fetch_bots: bool,
) -> BackendStatusSnapshot {
    let worker = manager.clone();
    let (detection, plugin_state) =
        tokio::task::spawn_blocking(move || (worker.detect(id), worker.plugin_state(id)))
            .await
            .unwrap_or((BackendDetection::Stopped, PluginState::NotInstalled));
    let capabilities = manager.capabilities(id);
    let is_enabled = enabled.contains(&id);
    let mut bots = Vec::new();
    let mut bots_error = None;
    if fetch_bots && is_enabled && matches!(detection, BackendDetection::Ready { .. }) {
        match manager.list_bots(id).await {
            Ok(list) => bots = list,
            Err(error) => bots_error = Some(error.to_string()),
        }
    }
    BackendStatusSnapshot {
        id,
        enabled: is_enabled,
        detection,
        plugin_state,
        capabilities,
        bots,
        bots_error,
    }
}

fn detection_detail(detection: BackendDetection) -> String {
    match detection {
        BackendDetection::Ready { bots_count } => i18n::t_args(
            "wt.backend.detection_ready",
            &[("bots_count", &bots_count.to_string())],
        ),
        BackendDetection::NotInstalled => i18n::t("wt.backend.detection_not_installed"),
        BackendDetection::Stopped => i18n::t("wt.backend.detection_stopped"),
        BackendDetection::NeedsAuth => i18n::t("wt.backend.detection_needs_auth"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup_opens_main_window;
    use bot_glance_core::backend::BackendRegistration;

    fn profile(backend: BackendId, bot_id: &str, name: &str) -> BotProfile {
        BotProfile {
            backend,
            bot_id: bot_id.to_owned(),
            name: name.to_owned(),
            slug: bot_id.to_owned(),
            avatar: None,
            color: None,
            state: BotRunState::Idle,
            dm_thread_id: None,
            status: None,
        }
    }

    #[test]
    fn bot_work_phrase_rotation_keeps_phrases_stable_within_the_interval() {
        for (from, to) in [
            (WorkState::Waiting, WorkState::Working),
            (WorkState::Working, WorkState::Waiting),
        ] {
            assert!(!should_keep_bot_work_phrase(
                true,
                Some(from),
                to,
                false,
                true
            ));
        }
        // 同会话进行中的档位切换在轮换间隔内保留当前台词。
        assert!(should_keep_bot_work_phrase(
            true,
            Some(WorkState::Working),
            WorkState::Result,
            false,
            true
        ));
        // 终态立即刷新。
        assert!(!should_keep_bot_work_phrase(
            true,
            Some(WorkState::Working),
            WorkState::Success,
            false,
            true
        ));
        // 终态后的新工作立即刷新。
        assert!(!should_keep_bot_work_phrase(
            true,
            Some(WorkState::Success),
            WorkState::Working,
            false,
            true
        ));
        // 切换目标或超过轮换间隔时刷新。
        assert!(!should_keep_bot_work_phrase(
            true,
            Some(WorkState::Working),
            WorkState::Working,
            true,
            true
        ));
        assert!(!should_keep_bot_work_phrase(
            true,
            Some(WorkState::Working),
            WorkState::Working,
            false,
            false
        ));
        // 尚未进入工作态时正常点亮。
        assert!(!should_keep_bot_work_phrase(
            false,
            None,
            WorkState::Working,
            false,
            true
        ));

        // 流式 delta：同会话进行中不重复点亮，换会话或尚未点亮时才发布。
        assert!(should_republish_bot_work_from_stream(false, None, "t1"));
        assert!(!should_republish_bot_work_from_stream(
            true,
            Some("t1"),
            "t1"
        ));
        assert!(should_republish_bot_work_from_stream(
            true,
            Some("t1"),
            "t2"
        ));
    }

    #[test]
    fn event_titles_are_used_when_no_bot_profile_matches() {
        let titled = EventBot::lookup(BackendId::Alma, "thread-123")
            .with_title(Some("Monorepo 结构梳理与优化建议"));
        assert_eq!(titled.name(), "Monorepo 结构梳理与优化建议");
        let blank = EventBot::lookup(BackendId::Alma, "thread-123").with_title(Some("   "));
        assert_eq!(
            blank.name(),
            crate::i18n::t("wt.bot.untitled"),
            "没有标题时不显示裸线程 id"
        );
        let untitled = EventBot::lookup(BackendId::Alma, "thread-123");
        assert_eq!(untitled.name(), crate::i18n::t("wt.bot.untitled"));
        assert_ne!(untitled.name(), "thread-123");
    }

    #[test]
    fn startup_enabled_backends_follows_config_flags_and_defaults_to_none() {
        let mut config = Config::default();
        assert!(config.backends.enabled_ids().is_empty());
        assert!(!startup_opens_main_window(&config));

        config.backends.dsh.enabled = true;
        assert_eq!(config.backends.enabled_ids(), vec![BackendId::Dsh]);
        config.backends.alma.enabled = true;
        assert_eq!(
            config.backends.enabled_ids(),
            vec![BackendId::Dsh, BackendId::Alma]
        );
        config.backends.dsh.enabled = false;
        assert_eq!(config.backends.enabled_ids(), vec![BackendId::Alma]);

        config.dsh.open_on_startup = true;
        assert!(!startup_opens_main_window(&config));
        config.backends.dsh.enabled = true;
        assert!(startup_opens_main_window(&config));
    }

    #[test]
    fn prompt_target_state_is_empty_only_when_no_backend_is_enabled() {
        let mut config = Config::default();
        assert!(config.backends.enabled_ids().is_empty());
        let state = PromptTargetState::default();
        assert!(state.is_empty());
        assert!(state.options().is_empty());

        config.backends.alma.enabled = true;
        let enabled = config.backends.enabled_ids();
        let state = PromptTargetState {
            enabled_backends: enabled,
            bots: vec![profile(BackendId::Alma, "helper", "小帮手")],
            selected: PromptTarget::Auto,
            last_active: None,
            workspace_backends: Vec::new(),
            workspace_targets: Vec::new(),
        };
        assert!(!state.is_empty());
        let options = state.options();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].target, PromptTarget::Auto);
        assert_eq!(options[0].label, i18n::t("wt.prompt.target_auto"));
        assert_eq!(
            options[1].target,
            PromptTarget::Bot {
                backend: BackendId::Alma,
                bot_id: "helper".to_owned(),
            }
        );
        assert_eq!(options[1].label, "Alma · 小帮手");
    }

    #[test]
    fn prompt_target_label_falls_back_to_bot_id_and_normalizes_disabled_backend() {
        let bots = vec![profile(BackendId::Dsh, "bot-1", "")];
        let label = prompt_target_label(
            &PromptTarget::Bot {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_owned(),
            },
            &bots,
        );
        assert_eq!(label, "DSH · bot-1");

        let disabled = PromptTarget::Bot {
            backend: BackendId::Alma,
            bot_id: "helper".to_owned(),
        };
        assert_eq!(
            disabled.clone().normalized(&[BackendId::Dsh]),
            PromptTarget::Auto
        );
        assert_eq!(disabled.clone().normalized(&[BackendId::Alma]), disabled);
    }

    #[test]
    fn initial_prompt_target_uses_fixed_config_default_only_when_complete() {
        let mut config = Config::default();
        assert_eq!(initial_prompt_target(&config), PromptTarget::Auto);
        config.backends.default_backend = "alma".to_owned();
        assert_eq!(initial_prompt_target(&config), PromptTarget::Auto);
        config.backends.default_bot_id = "helper".to_owned();
        assert_eq!(
            initial_prompt_target(&config),
            PromptTarget::Bot {
                backend: BackendId::Alma,
                bot_id: "helper".to_owned(),
            }
        );
        config.backends.default_backend = "unknown".to_owned();
        assert_eq!(
            initial_prompt_target(&config),
            PromptTarget::Bot {
                backend: BackendId::parse("unknown").expect("extension backend id"),
                bot_id: "helper".to_owned(),
            }
        );
    }

    #[test]
    fn cross_session_lower_priority_updates_do_not_displace_waiting_or_terminal() {
        // 别的会话正在等待/终态：低优先级的工作态事件被忽略，等待与终态不被挤掉。
        for held in [WorkState::Waiting, WorkState::Success, WorkState::Error] {
            for incoming in [WorkState::Working, WorkState::Thinking, WorkState::Result] {
                assert!(should_ignore_bot_work_update(
                    true,
                    Some(held),
                    true,
                    incoming
                ));
            }
        }
        // 同会话（等待后继续干活）与新事件优先级更高时照常更新。
        assert!(!should_ignore_bot_work_update(
            true,
            Some(WorkState::Waiting),
            false,
            WorkState::Working
        ));
        assert!(!should_ignore_bot_work_update(
            true,
            Some(WorkState::Working),
            true,
            WorkState::Waiting
        ));
        assert!(!should_ignore_bot_work_update(
            true,
            Some(WorkState::Working),
            true,
            WorkState::Error
        ));
        // 尚未点亮时永远照常点亮。
        assert!(!should_ignore_bot_work_update(
            false,
            None,
            true,
            WorkState::Working
        ));
    }

    #[test]
    fn bot_work_phrases_rotate_without_repeating_and_filter_machine_summaries() {
        assert_eq!(
            bot_event_work_state(BotRunState::Working, "message added", None),
            Some(WorkState::Thinking)
        );
        assert_eq!(
            bot_event_work_state(
                BotRunState::Working,
                "tool executed",
                Some(WorkState::Thinking)
            ),
            Some(WorkState::Working)
        );
        assert_eq!(
            bot_event_work_state(
                BotRunState::Working,
                "message added",
                Some(WorkState::Working)
            ),
            Some(WorkState::Working)
        );
        assert_eq!(
            bot_event_work_state(
                BotRunState::Working,
                "subagent completed",
                Some(WorkState::Working)
            ),
            Some(WorkState::Result)
        );

        let first = next_rotating_work_phrase(WorkState::Working, &[], None, 0);
        let second = next_rotating_work_phrase(WorkState::Working, &[], Some(&first), 0);
        assert!(!first.is_empty());
        assert_ne!(
            first, second,
            "rotating work phrase must not repeat back-to-back"
        );
        assert!(!first.contains("message added"));
        assert!(!second.contains("message added"));

        // 原始内部事件名和路径噪声在 Toast 摘要里一律过滤，真实错误原因保留。
        assert_eq!(sanitize_bot_toast_summary("message added"), None);
        assert_eq!(sanitize_bot_toast_summary("tool error"), None);
        assert_eq!(sanitize_bot_toast_summary("generation error"), None);
        assert_eq!(
            sanitize_bot_toast_summary("generation error: rate limit exceeded"),
            Some("rate limit exceeded".to_owned())
        );
        assert!(looks_like_machine_noise(
            "glance/src/settings/assistant_page.rs/home/brokenshine/Projects/monorepo/apps/agents/bot-glance/crates/bot-glance/src/settings/general_page.rs"
        ));
        assert!(looks_like_machine_noise(
            r#"{"path":"/tmp/a.rs","line":10}"#
        ));
        assert!(!looks_like_machine_noise("正在帮你整理今天的待办事项"));

        let compacted = compact_bubble_text("第一行\n\n第二行   第三行", 10);
        assert_eq!(compacted.chars().count(), 10);
        assert!(compacted.ends_with('…'));
    }

    #[test]
    fn prompt_target_state_distinguishes_workspace_and_bots() {
        let state = PromptTargetState {
            enabled_backends: vec![BackendId::Alma, BackendId::Dsh],
            bots: vec![
                profile(BackendId::Dsh, "workspace", "工作区"),
                profile(BackendId::Dsh, "ruishu", "瑞树"),
                profile(BackendId::Alma, "alma", "Alma"),
            ],
            selected: PromptTarget::Bot {
                backend: BackendId::Alma,
                bot_id: "alma".to_owned(),
            },
            last_active: None,
            workspace_backends: vec![BackendId::Dsh],
            workspace_targets: vec![(BackendId::Dsh, "workspace".to_owned())],
        };
        assert!(state.is_bot_selected());
        assert!(!state.is_workspace_selected());
        // 下拉顺序：自动 -> Alma -> DSH Bot -> DSH Workspace
        let labels: Vec<String> = state.options().into_iter().map(|opt| opt.label).collect();
        assert_eq!(
            labels,
            vec![
                i18n::t("wt.prompt.target_auto"),
                "Alma · Alma".to_owned(),
                "DSH · 瑞树".to_owned(),
                "DSH · 工作区".to_owned(),
            ]
        );

        let extension = BackendId::parse("custom-workspace").expect("extension backend id");
        let extension_state = PromptTargetState {
            enabled_backends: vec![extension],
            bots: vec![profile(extension, "root", "Custom workspace")],
            selected: PromptTarget::Bot {
                backend: extension,
                bot_id: "root".to_owned(),
            },
            last_active: None,
            workspace_backends: vec![extension],
            workspace_targets: vec![(extension, "root".to_owned())],
        };
        assert!(extension_state.is_workspace_selected());
        assert!(!extension_state.is_bot_selected());
    }

    #[test]
    fn prompt_open_target_uses_generic_launcher_availability() {
        let mut alma = profile(BackendId::Alma, "alma", "Alma");
        alma.dm_thread_id = Some("thread-alma-dm".to_owned());
        let state = PromptTargetState {
            enabled_backends: vec![BackendId::Alma, BackendId::Dsh],
            bots: vec![alma, profile(BackendId::Dsh, "workspace", "Workspace")],
            selected: PromptTarget::Bot {
                backend: BackendId::Alma,
                bot_id: "alma".to_owned(),
            },
            last_active: None,
            workspace_backends: vec![BackendId::Dsh],
            workspace_targets: vec![(BackendId::Dsh, "workspace".to_owned())],
        };
        let alma_available = |backend| backend == BackendId::Alma;
        assert_eq!(
            resolve_prompt_open_target(&state, &alma_available),
            Some(PromptOpenTarget::bot(
                BackendId::Alma,
                "alma",
                Some("thread-alma-dm".to_owned())
            ))
        );
        let none_available = |_| false;
        assert_eq!(resolve_prompt_open_target(&state, &none_available), None);

        let auto = PromptTargetState {
            selected: PromptTarget::Auto,
            ..state.clone()
        };
        assert_eq!(
            resolve_prompt_open_target(&auto, &alma_available),
            Some(PromptOpenTarget::main(BackendId::Alma))
        );
        let extension = BackendId::parse("custom-workspace").unwrap();
        let extension_state = PromptTargetState {
            enabled_backends: vec![extension],
            selected: PromptTarget::Auto,
            ..PromptTargetState::default()
        };
        let extension_available = |backend| backend == extension;
        assert_eq!(
            resolve_prompt_open_target(&extension_state, &extension_available),
            Some(PromptOpenTarget::main(extension))
        );
    }

    #[test]
    fn recent_targets_never_open_an_unrelated_window() {
        let other = BackendId::parse("headless").unwrap();
        let mut state = PromptTargetState {
            enabled_backends: vec![other, BackendId::Alma],
            last_active: Some(PromptTarget::Bot {
                backend: other,
                bot_id: "helper".into(),
            }),
            ..PromptTargetState::default()
        };
        let available = |id| id == BackendId::Alma;
        assert_eq!(resolve_prompt_open_target(&state, &available), None);
        state.last_active = Some(PromptTarget::Bot {
            backend: BackendId::Alma,
            bot_id: "thread-new".into(),
        });
        assert_eq!(
            resolve_prompt_open_target(&state, &available),
            Some(PromptOpenTarget::conversation(
                BackendId::Alma,
                "thread-new"
            ))
        );
        state.selected = state.last_active.take().unwrap();
        assert_eq!(
            resolve_prompt_open_target(&state, &available),
            Some(PromptOpenTarget::main(BackendId::Alma))
        );
    }

    #[test]
    fn alma_thread_ids_without_a_cached_dm_route_to_the_original_conversation() {
        let alma = profile(BackendId::Alma, "alma", "Alma");
        let mut conflicting = profile(BackendId::Alma, "other", "Other");
        conflicting.dm_thread_id = Some("helper".into());
        let mut helper = profile(BackendId::Alma, "helper", "Helper");
        helper.dm_thread_id = Some("cached-thread".to_owned());
        let bots = vec![alma, conflicting, helper];
        let router = crate::configured_window_router(&crate::current_config());
        let conversation_for_backend = |backend, event_id: &str, bots: &[BotProfile]| {
            router.event_conversation(backend, event_id, event_profile(backend, event_id, bots))
        };
        assert_eq!(
            conversation_for_backend(BackendId::Alma, "helper", &bots),
            Some("cached-thread".to_owned())
        );
        assert_eq!(
            conversation_for_backend(BackendId::Alma, "alma", &bots),
            None
        );
        assert_eq!(
            conversation_for_backend(BackendId::Alma, "thread-not-cached", &bots),
            Some("thread-not-cached".to_owned())
        );
        assert_eq!(
            conversation_for_backend(BackendId::Alma, "cached-thread", &bots),
            Some("cached-thread".to_owned())
        );
        assert_eq!(
            conversation_for_backend(BackendId::Alma, "alma", &bots),
            None,
            "a known Bot without a DM thread must not be mistaken for a thread id"
        );
        assert_eq!(
            conversation_for_backend(BackendId::Dsh, "unknown", &bots),
            None
        );
    }

    #[test]
    fn bot_run_states_map_to_pet_work_states() {
        assert_eq!(
            bot_state_to_work_state(BotRunState::Working),
            Some(WorkState::Working)
        );
        assert_eq!(
            bot_state_to_work_state(BotRunState::NeedsInput),
            Some(WorkState::Waiting)
        );
        assert_eq!(
            bot_state_to_work_state(BotRunState::Done),
            Some(WorkState::Success)
        );
        assert_eq!(
            bot_state_to_work_state(BotRunState::Error),
            Some(WorkState::Error)
        );
        assert_eq!(bot_state_to_work_state(BotRunState::Idle), None);
    }

    #[test]
    fn pet_reactions_cover_the_five_emotions_with_happy_fallback() {
        assert_eq!(normalize_pet_reaction("happy"), "happy");
        assert_eq!(normalize_pet_reaction(" Sleepy "), "sleepy");
        assert_eq!(normalize_pet_reaction("curious"), "curious");
        assert_eq!(normalize_pet_reaction("alert"), "alert");
        assert_eq!(normalize_pet_reaction("celebrate"), "celebrate");
        assert_eq!(normalize_pet_reaction("unknown"), "happy");
        assert_eq!(normalize_pet_reaction(""), "happy");

        assert_eq!(pet_reaction_behavior("sleepy"), PetReactionBehavior::Sleep);
        assert_eq!(
            pet_reaction_behavior("celebrate"),
            PetReactionBehavior::PlayOnce("celebrate".to_owned())
        );
        assert_eq!(
            pet_reaction_behavior("nonsense"),
            PetReactionBehavior::PlayOnce("happy".to_owned())
        );
        for reaction in PET_REACTIONS {
            assert_eq!(normalize_pet_reaction(reaction), reaction);
        }
    }

    #[test]
    fn paths_become_attachments_with_file_names() {
        let paths = vec![PathBuf::from("/tmp/shot.png"), PathBuf::from("/tmp")];
        let attachments = paths_to_attachments(&paths);
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[0].name, "shot.png");
        assert_eq!(attachments[0].path, "/tmp/shot.png");
        assert_eq!(attachments[1].path, "/tmp");
    }

    #[test]
    fn backend_names_and_parsing_are_stable() {
        assert_eq!(backend_display_name(&BackendId::Alma), "Alma");
        assert_eq!(backend_display_name(&BackendId::Dsh), "DSH");
        assert_eq!(BackendId::parse("alma"), Some(BackendId::Alma));
        assert_eq!(BackendId::parse(" dsh "), Some(BackendId::Dsh));
        assert_eq!(BackendId::parse(""), None);
        assert_eq!(BackendId::parse("minimax").unwrap().as_str(), "minimax");
        assert_eq!(
            BackendId::parse("MiniMax-Code").unwrap().as_str(),
            "minimax-code"
        );
    }

    #[tokio::test]
    async fn backend_locks_serialize_same_backend_and_not_others() {
        let locks = BackendLocks::new();
        let alma = locks.for_backend(BackendId::Alma);
        let guard = alma.lock().await;
        assert!(locks.for_backend(BackendId::Alma).try_lock().is_err());
        assert!(locks.for_backend(BackendId::Dsh).try_lock().is_ok());
        drop(guard);
        assert!(locks.for_backend(BackendId::Alma).try_lock().is_ok());
    }

    #[test]
    fn workspace_prompts_only_use_the_owning_bridge() {
        let owner = BackendId::Dsh;
        let other = BackendId::parse("custom-workspace").unwrap();
        let adapter = |id| {
            bot_glance_backend_testkit::MockBackend::new(
                id,
                BackendDetection::Ready { bots_count: 1 },
                &["workspace"],
            )
        };
        let other_backend = adapter(other);
        let manager = BackendManager::new(vec![
            Arc::new(BackendRegistration::new(adapter(owner))),
            Arc::new(BackendRegistration::new(other_backend.clone())),
        ])
        .unwrap();
        let (commands, receiver) = async_channel::unbounded();
        let mut config = Config::default();
        config.backends.set_enabled(owner, true);
        config.backends.set_enabled(other, true);
        let _scope = crate::use_test_config_file(std::path::PathBuf::new());
        let runtime = BackendRuntime::new(&config).unwrap();
        crate::CONFIG.with(|slot| slot.replace(Some(Rc::new(config))));
        let context = glib::MainContext::new();
        runtime.bridge.replace(Some(DshBridge {
            commands,
            prompt_pending: false,
            task: runtime.worker.spawn(std::future::pending()),
            ui_task: context.spawn_local(std::future::pending()),
        }));
        assert!(manager.is_workspace_target(other, "workspace"));
        let stale = runtime.manager.replace(Arc::new(manager));
        assert!(runtime
            .send_prompt(stale, owner, "workspace".into(), "stale".into(), vec![])
            .is_err());
        let send = |backend, text: &str| {
            runtime.submit_prompt(
                text.into(),
                vec![],
                PromptTarget::Bot {
                    backend,
                    bot_id: "workspace".into(),
                },
            )
        };
        send(other, "other").unwrap();
        assert_eq!(
            *other_backend.sent.lock().unwrap(),
            [("workspace".to_owned(), "other".to_owned())]
        );
        assert!(receiver.is_empty());
        send(owner, "mine").unwrap();
        assert!(
            matches!(receiver.try_recv(), Ok(BridgeCommand::QuickPrompt { prompt, .. }) if prompt == "mine")
        );
        assert!(runtime.bridge.borrow().as_ref().unwrap().prompt_pending);
        runtime.handle_bridge_event(BridgeEvent::PromptSubmitted {
            session_id: "session-1".into(),
        });
        assert!(!runtime.bridge.borrow().as_ref().unwrap().prompt_pending);
        runtime.handle_bridge_event(BridgeEvent::Session(SessionEvent::Working {
            session_id: "session-1".into(),
            title: None,
        }));
        assert_eq!(
            runtime.last_active.borrow().as_ref(),
            Some(&PromptTarget::Bot {
                backend: owner,
                bot_id: "workspace".into()
            })
        );
        send(owner, "pending").unwrap();
        runtime.stop_dsh_bridge();
        assert!(receiver.is_closed());
        assert!(send(owner, "stopped").is_err());
    }

    #[test]
    fn file_reload_reconciles_registered_streams_and_preserves_valid_state_on_error() {
        let dir =
            std::env::temp_dir().join(format!("bot-glance-stream-reload-{}", std::process::id()));
        let path = dir.join("config.toml");
        let _scope = crate::use_test_config_file(path.clone());
        // 先经一次空更新把当前配置归一化（~ 展开、DSH_HOME 覆盖）。否则在没有
        // DSH_HOME 的环境里，首次 update_config 会把默认的 `~/.dsh` 与重载后的
        // 绝对路径判成 dsh.home 变化，误触发连接重建并换掉本测试注册的 MockBackend。
        crate::update_config(|_| {}).unwrap();
        let initial = Config::default();
        initial.save_full(&path).unwrap();
        let runtime = BackendRuntime::new(&initial).unwrap();
        let id = BackendId::parse("custom-workspace").unwrap();
        let adapter = bot_glance_backend_testkit::MockBackend::new(
            id,
            BackendDetection::Ready { bots_count: 1 },
            &["workspace"],
        );
        runtime.manager.replace(Arc::new(
            BackendManager::new(vec![
                Arc::new(BackendRegistration::new(
                    runtime.dsh_backend.borrow().clone(),
                )),
                Arc::new(BackendRegistration::new(adapter.clone())),
            ])
            .unwrap(),
        ));
        crate::RUNTIME.with(|slot| slot.replace(Some(runtime.clone())));
        crate::update_config(|config| {
            config.backends.set_enabled(id, true);
            config
                .backends
                .set_enabled(BackendId::parse("unregistered").unwrap(), true);
        })
        .unwrap();
        assert_eq!(runtime.config_enabled_backends(), [id]);
        let task = runtime.subscriptions.borrow()[&id].id();
        let receiver = runtime.bot_events_rx.borrow_mut().take().unwrap();
        let (source, event) = runtime.worker.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while !adapter.publish_working() {
                    tokio::task::yield_now().await;
                }
                receiver.recv().await
            })
            .await
            .unwrap()
            .unwrap()
        });
        assert_eq!(source, id);
        runtime.dispatch_bot_event(event);
        assert!(runtime.last_active.borrow().is_some());
        runtime.select_prompt_target(PromptTarget::Bot {
            backend: id,
            bot_id: "workspace".into(),
        });
        crate::update_config(|config| config.widget.size = 50).unwrap();
        assert_eq!(runtime.subscriptions.borrow()[&id].id(), task);
        let previous = crate::current_config();
        std::fs::write(&path, "[backends.alma]\nurl = 'https://invalid.example'").unwrap();
        assert!(crate::reload_configuration_checked().is_err());
        assert!(Rc::ptr_eq(&previous, &crate::current_config()));
        assert_eq!(runtime.subscriptions.borrow()[&id].id(), task);
        initial.save_full(&path).unwrap();
        crate::reload_configuration();
        assert!(!runtime.subscriptions.borrow().contains_key(&id));
        assert!(runtime.last_active.borrow().is_none());
        crate::update_config(|config| config.backends.set_enabled(id, true)).unwrap();
        assert_eq!(runtime.prompt_target_state().selected, PromptTarget::Auto);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reload_config_rebuilds_dsh_subscriber_and_stops_old_task() {
        let dir =
            std::env::temp_dir().join(format!("bot-glance-runtime-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let initial = crate::config::Config::load_from_path_with_env(&path, |_| None)
            .expect("initial config");
        let runtime = BackendRuntime::new(&initial).expect("backend runtime");
        runtime.start_subscription(BackendId::Dsh);
        let receiver = runtime
            .bot_events_rx
            .borrow_mut()
            .take()
            .expect("event receiver");
        let old_dsh = runtime.dsh_backend.borrow().clone();
        let old_task = runtime.subscriptions.borrow()[&BackendId::Dsh].abort_handle();
        let probe = BridgeEvent::Session(crate::dsh_client::SessionEvent::Working {
            session_id: "old".to_owned(),
            title: None,
        });
        let mut seeded = false;
        for _ in 0..200 {
            old_dsh.publish_bridge_event(&probe);
            if receiver.try_recv().is_ok() {
                seeded = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(seeded, "initial DSH subscriber should receive events");
        while receiver.try_recv().is_ok() {}

        let _scope = crate::use_test_config_file(path.clone());
        crate::RUNTIME.with(|slot| slot.replace(Some(runtime.clone())));
        let mut next = initial;
        next.pet.ds_bot_endpoint = "http://127.0.0.1:32109".into();
        next.save_full(&path).unwrap();
        crate::reload_configuration_checked().expect("reload changed connection options");
        let new_dsh = runtime.dsh_backend.borrow().clone();
        let mut old_exited = false;
        for _ in 0..200 {
            if old_task.is_finished() {
                old_exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(old_exited, "old DSH subscriber task must exit after reload");
        while receiver.try_recv().is_ok() {}

        let fresh = BridgeEvent::Session(crate::dsh_client::SessionEvent::Done {
            session_id: "new".to_owned(),
            title: None,
        });
        let mut received = None;
        for _ in 0..200 {
            new_dsh.publish_bridge_event(&fresh);
            if let Ok(event) = receiver.try_recv() {
                assert_eq!(event.0, BackendId::Dsh);
                received = Some(event.1);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            received,
            Some(BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "new".to_owned(),
                state: BotRunState::Done,
                summary: "done".to_owned(),
                title: None,
                task: None,
                progress: None,
            })
        );

        // 等新订阅任务把重复探测产生的余量排空，再验证旧 manager 不再投递。
        std::thread::sleep(std::time::Duration::from_millis(80));
        while receiver.try_recv().is_ok() {}
        old_dsh.publish_bridge_event(&probe);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(
            receiver.try_recv().is_err(),
            "old DSH manager must not deliver events after reload"
        );
        drop(runtime);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

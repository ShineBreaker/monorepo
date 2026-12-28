//! 会话监听编排：把 observe 流事件与四态回退更新折叠成展示快照。
//!
//! 对应 dsh-pet 的 `host/plugin/session-watch.ts`、`session-notify.ts`、
//! `completion-settle.ts`、`schedule-rounds.ts` 与 `work-status-bridge.ts`。原生不依赖
//! Cordis 定时器：所有超时都折算为 `Instant` 截止时间，由 [`WorkStatusMachine::poll`] /
//! `WatchInput::Tick` 推进，便于注入合成时间测试。

use super::status::{WorkState, WorkStatusSnapshot, WorkStatusStore};
use crate::dsh_client::{FallbackUpdate, SessionMeta, WorkEvent};
use crate::i18n::{t, t_args};
use bot_glance_dsh_adapter::work_status::{
    current_task_from_todo, goal_update_action, is_group_relay_post_message,
    is_group_relay_tool_call, reduce_work_status, TurnContext, GOAL_UPDATE_TOOL, GROUP_RELAY_TOOL,
    TASK_TEXT_MAX,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// 完成态延迟判定时长（与通知活动门共用）。
pub const ACTIVITY_GATE_DELAY_MS: u64 = 1500;
/// 终态（success / error）展示窗口，到点清理会话条目。
pub const TERMINAL_KEEP_MS: u64 = 5000;
/// 发布去抖：`working → result` 在距上次写入不足该间隔时压住。
pub const WORK_STATE_GAP_MS: u64 = 5000;
/// 外部工作状态槽的哨兵会话 id：发布前转成 `None`（原生不会产生，保留规则）。
const EXTERNAL_WORK_SESSION: &str = "api";

/// 监听输入。
#[derive(Clone, Debug, PartialEq)]
pub enum WatchInput {
    Work {
        meta: SessionMeta,
        event: WorkEvent,
        now: Instant,
    },
    Fallback {
        meta: SessionMeta,
        update: FallbackUpdate,
        now: Instant,
    },
    ActivityChecked {
        session_id: String,
        generation: u64,
        running: bool,
        now: Instant,
    },
    /// observe 流被移除/永久关闭：只清理该会话并发布，不切换模式。
    SessionClosed {
        session_id: String,
        now: Instant,
    },
    /// 进入四态回退：清空全部会话/发布状态并把模式置为 fallback（直到重连）。
    EnterFallback,
    Tick(Instant),
    Disconnected,
}

/// 监听产出。
#[derive(Clone, Debug, PartialEq)]
pub enum WatchOutput {
    /// 发布快照（内部快照含 `ts`；对外 payload 用 [`WorkStatusSnapshot::publish_payload`]
    /// 只序列化 state/task/sessionId，不含 `ts`）。
    Publish(WorkStatusSnapshot),
    RequestActivityCheck {
        session_id: String,
        generation: u64,
    },
    FallbackReset,
}

/// 会话活动查询接口：`None` = 查询不可用/失败，按无活放行。
pub trait ActivityProbe {
    fn has_running_work(&self, session_id: &str) -> Option<bool>;
}

/// 原生默认探针：无活动查询源，恒返回空闲（等价上游“查询失败/不可用按放行”）。
#[derive(Clone, Copy, Debug, Default)]
pub struct NoActivityProbe;

impl ActivityProbe for NoActivityProbe {
    fn has_running_work(&self, _session_id: &str) -> Option<bool> {
        Some(false)
    }
}

/// 会话门：子代理（`origin == "subagent"`）与更深层委派（`delegation_depth > 0`）不发完成态；
/// 元数据缺失/非法一律放行。
pub fn should_notify_session(meta: Option<&SessionMeta>) -> bool {
    let Some(meta) = meta else {
        return true;
    };
    if meta.origin.as_deref() == Some("subagent") {
        return false;
    }
    if matches!(meta.delegation_depth, Some(depth) if depth > 0) {
        return false;
    }
    true
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WatchMode {
    Observe,
    Fallback,
}

/// 每会话在途工具账本：保序条目；`None` 键代表匿名占位（上游 Symbol）。
#[derive(Clone, Debug, Default)]
struct ToolLedger {
    entries: Vec<(Option<String>, String)>,
}

impl ToolLedger {
    fn insert(&mut self, call_id: Option<String>, detail: String) {
        if let Some(id) = &call_id {
            if let Some((_, value)) = self
                .entries
                .iter_mut()
                .find(|(key, _)| key.as_deref() == Some(id.as_str()))
            {
                *value = detail;
                return;
            }
        }
        self.entries.push((call_id, detail));
    }

    fn remove(&mut self, call_id: Option<&str>) {
        let pos = match call_id {
            Some(id) => self
                .entries
                .iter()
                .position(|(key, _)| key.as_deref() == Some(id)),
            None => self.entries.iter().position(|(key, _)| key.is_none()),
        };
        if let Some(pos) = pos {
            self.entries.remove(pos);
        }
    }

    fn last(&self) -> Option<&str> {
        self.entries.last().map(|(_, value)| value.as_str())
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 一次工具事件的记账输入。
struct TrackInput {
    event_type: String,
    call_id: Option<String>,
    detail: Option<String>,
    last_todo: Option<String>,
}

/// 记账之后气泡的去向；`task: None` = 不改文案，`Some(None)` = 清空回落档位文案。
#[derive(Debug)]
struct ToolOutcome {
    task: Option<Option<String>>,
    keep_working: bool,
}

fn track_tool_call(
    ledger: &mut BTreeMap<String, ToolLedger>,
    session_id: &str,
    call_id: Option<String>,
    detail: String,
) -> ToolOutcome {
    let entry = ledger.entry(session_id.to_owned()).or_default();
    entry.insert(call_id, detail.clone());
    ToolOutcome {
        task: Some(Some(detail)),
        keep_working: true,
    }
}

fn track_tool_result(
    ledger: &mut BTreeMap<String, ToolLedger>,
    session_id: &str,
    call_id: Option<&str>,
    last_todo: Option<String>,
) -> ToolOutcome {
    let mut removed = false;
    if let Some(entry) = ledger.get_mut(session_id) {
        entry.remove(call_id);
        if entry.is_empty() {
            removed = true;
        }
    }
    if removed {
        ledger.remove(session_id);
    }
    let active = ledger
        .get(session_id)
        .and_then(|entry| entry.last())
        .map(str::to_owned);
    if let Some(active) = active {
        ToolOutcome {
            task: Some(Some(active)),
            keep_working: true,
        }
    } else {
        ToolOutcome {
            task: Some(last_todo),
            keep_working: false,
        }
    }
}

fn track_tool_event(
    ledger: &mut BTreeMap<String, ToolLedger>,
    session_id: &str,
    input: TrackInput,
) -> Option<ToolOutcome> {
    if let Some(detail) = input.detail {
        return Some(track_tool_call(ledger, session_id, input.call_id, detail));
    }
    if input.event_type == "tool/result" {
        return Some(track_tool_result(
            ledger,
            session_id,
            input.call_id.as_deref(),
            input.last_todo,
        ));
    }
    None
}

fn tool_call_id_of(data: &Value) -> Option<String> {
    let message_call = data
        .get("message")
        .and_then(|message| message.get("source"))
        .and_then(|source| source.get("callId"));
    let raw = match message_call {
        None | Some(Value::Null) => data.get("callId"),
        Some(value) => Some(value),
    };
    raw.and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

// ---- 最小工具详情（完整文案表按规格 D20 可推迟；账本测试不依赖文案表） ----

const SILENT_TOOLS: [&str; 7] = [
    "todo_write",
    "ask_user_question",
    "create_goal",
    "get_goal",
    "update_goal",
    "exit_plan_mode",
    GROUP_RELAY_TOOL,
];
const MAX_ARGS_CHARS: usize = 64 * 1024;
const TARGET_DISPLAY_MAX: usize = 20;
const TARGET_MAX: usize = 22;

fn parse_tool_args(raw: Option<&Value>) -> Option<Map<String, Value>> {
    match raw? {
        Value::Object(map) => Some(map.clone()),
        Value::String(text) => {
            if text.is_empty() || text.chars().count() > MAX_ARGS_CHARS {
                return None;
            }
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Some(map),
                _ => None,
            }
        }
        _ => None,
    }
}

fn first_str(args: Option<&Map<String, Value>>, keys: &[&str]) -> Option<String> {
    let args = args?;
    for key in keys {
        if let Some(value) = args.get(*key).and_then(Value::as_str) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn compact_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.chars().count() <= TARGET_MAX {
        return trimmed.to_owned();
    }
    trimmed
        .rsplit('/')
        .find(|part| !part.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| trimmed.to_owned())
}

fn query_target(args: Option<&Map<String, Value>>) -> Option<String> {
    let args = args?;
    if let Some(Value::Array(items)) = args.get("queries") {
        for item in items {
            if let Some(text) = item.as_str() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
        }
        return None;
    }
    first_str(Some(args), &["queries", "query"])
}

fn files_target(args: Option<&Map<String, Value>>) -> Option<String> {
    let args = args?;
    let Value::Array(items) = args.get("files")? else {
        return None;
    };
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        for key in ["path", "description"] {
            if let Some(text) = object.get(key).and_then(Value::as_str) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
        }
    }
    None
}

fn url_host(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let rest = match raw.find("://") {
        Some(index) => &raw[index + 3..],
        None => raw,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or(authority);
    if host.is_empty() {
        None
    } else {
        Some(host.to_owned())
    }
}

fn pwsh_detail(args: Option<&Map<String, Value>>) -> Option<String> {
    let command = first_str(args, &["command"])?;
    if command.contains(';')
        || command.contains('|')
        || command.contains("&&")
        || command.contains('\n')
        || command.contains('\r')
    {
        return None;
    }
    let token = command.split_whitespace().next()?;
    let valid = token.chars().count() >= 2
        && token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if !valid {
        return None;
    }
    if token.chars().count() > TARGET_DISPLAY_MAX {
        return Some(t("pb.watch.pwsh_long"));
    }
    Some(t_args("pb.watch.pwsh_short", &[("token", token)]))
}

fn clip_task(text: &str) -> String {
    if text.chars().count() > TASK_TEXT_MAX {
        let prefix: String = text.chars().take(TASK_TEXT_MAX).collect();
        t_args("pb.task.truncated", &[("prefix", prefix.as_str())])
    } else {
        text.to_owned()
    }
}

fn tool_detail_from_event(data: &Value) -> Option<String> {
    let name = data
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    if SILENT_TOOLS.contains(&name) {
        return None;
    }
    let args = parse_tool_args(data.get("arguments"));
    let detail = match name {
        "pwsh" => pwsh_detail(args.as_ref())?,
        "read" | "read_image" | "write" | "edit" | "str_replace_editor" => {
            let target = first_str(args.as_ref(), &["file_path", "filePath", "path"])?;
            let target = compact_path(&target);
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(match name {
                    "read" | "read_image" => t("pb.watch.read_long"),
                    "write" => t("pb.watch.write_long"),
                    _ => t("pb.watch.edit_long"),
                });
            }
            match name {
                "read" | "read_image" => {
                    t_args("pb.watch.read_target", &[("target", target.as_str())])
                }
                "write" => t_args("pb.watch.write_target", &[("target", target.as_str())]),
                _ => t_args("pb.watch.edit_target", &[("target", target.as_str())]),
            }
        }
        "glob" | "grep" => {
            let target = first_str(args.as_ref(), &["pattern", "path"])?;
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.find_long"));
            }
            t_args("pb.watch.find_target", &[("target", target.as_str())])
        }
        "web_fetch" => {
            let target = first_str(args.as_ref(), &["url"]).and_then(|url| url_host(&url))?;
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.fetch_long"));
            }
            t_args("pb.watch.fetch_target", &[("target", target.as_str())])
        }
        "web_search" => {
            let target = query_target(args.as_ref())?;
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.search_long"));
            }
            t_args("pb.watch.search_target", &[("target", target.as_str())])
        }
        "present" => {
            let target = compact_path(&files_target(args.as_ref())?);
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.present_long"));
            }
            t_args("pb.watch.present_target", &[("target", target.as_str())])
        }
        "subagent" | "subagent_fork" => {
            let target = first_str(args.as_ref(), &["description"])?;
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.subagent_long"));
            }
            t_args("pb.watch.subagent_target", &[("target", target.as_str())])
        }
        "skill" => {
            let target = first_str(args.as_ref(), &["name"])?;
            if target.chars().count() > TARGET_DISPLAY_MAX {
                return Some(t("pb.watch.skill_long"));
            }
            t_args("pb.watch.skill_target", &[("target", target.as_str())])
        }
        "workflow" => match first_str(args.as_ref(), &["name", "description"]) {
            Some(target) if target.chars().count() <= TARGET_DISPLAY_MAX => {
                t_args("pb.watch.workflow_target", &[("target", target.as_str())])
            }
            Some(_) => t("pb.watch.workflow_long"),
            None => t("pb.watch.workflow_none"),
        },
        _ => t("pb.watch.unknown_tool"),
    };
    Some(clip_task(&detail))
}

/// 完成态 1.5s 延迟判定的待处理项。
#[derive(Clone, Debug)]
struct SettlePending {
    generation: u64,
    seq: u64,
    deadline: Option<Instant>,
    awaiting_check: bool,
}

/// 会话监听编排与发布状态机。
pub struct WorkStatusMachine {
    store: WorkStatusStore,
    automation_silent: bool,
    awaiting_first_user: BTreeSet<String>,
    turn_flags: BTreeMap<String, TurnContext>,
    tools_in_flight: BTreeMap<String, ToolLedger>,
    last_todo: BTreeMap<String, Option<String>>,
    settle_generations: BTreeMap<String, u64>,
    settle_pending: BTreeMap<String, SettlePending>,
    terminal_timers: BTreeMap<String, Instant>,
    flush_deadline: Option<Instant>,
    published_key: Option<String>,
    published_state: Option<WorkState>,
    published_at: Option<Instant>,
    mode: WatchMode,
    fallback_seq: u64,
    saw_user_message: BTreeSet<String>,
    silent_sessions: BTreeSet<String>,
    /// 已确认为 DS-Bot 群聊中继的会话：后续中继轮不再闪现 thinking/working 或庆祝完成；
    /// 若出现真实非中继工具调用则自动移出。
    relay_sessions: BTreeSet<String>,
    // 工具详情生成器：测试可注入 detail 字符串或未来替换文案表；None 用内置最小实现。
    tool_detail_provider: Option<ToolDetailProvider>,
    // completion-settle dispose 语义：禁用后续完成判定。
    settle_disposed: bool,
    // 把调用方注入的 Instant 折算成状态库的 now_ms；首次输入为 0 基准，重置不清。
    epoch: Option<Instant>,
}

/// 工具详情生成器类型（可测试注入）。
type ToolDetailProvider = Box<dyn Fn(&Value) -> Option<String>>;

impl WorkStatusMachine {
    /// 创建状态机；`automation_silent` 对应 main 配置 `automationSilent`（默认 false）。
    pub fn new(automation_silent: bool) -> Self {
        Self {
            store: WorkStatusStore::default(),
            automation_silent,
            awaiting_first_user: BTreeSet::new(),
            turn_flags: BTreeMap::new(),
            tools_in_flight: BTreeMap::new(),
            last_todo: BTreeMap::new(),
            settle_generations: BTreeMap::new(),
            settle_pending: BTreeMap::new(),
            terminal_timers: BTreeMap::new(),
            flush_deadline: None,
            published_key: None,
            published_state: None,
            published_at: None,
            mode: WatchMode::Observe,
            fallback_seq: 0,
            saw_user_message: BTreeSet::new(),
            silent_sessions: BTreeSet::new(),
            relay_sessions: BTreeSet::new(),
            tool_detail_provider: None,
            settle_disposed: false,
            epoch: None,
        }
    }

    /// 注入自定义工具详情生成器（测试注入 detail 字符串或未来替换文案表）；`None` 用内置最小实现。
    pub fn set_tool_detail_provider(&mut self, provider: Option<ToolDetailProvider>) {
        self.tool_detail_provider = provider;
    }

    /// 停止全部定时器并禁用后续完成闸（卸载/关闭时调用；不修改已发布快照）。
    pub fn dispose(&mut self) {
        self.settle_disposed = true;
        self.settle_pending.clear();
        self.settle_generations.clear();
        self.terminal_timers.clear();
        self.flush_deadline = None;
    }

    /// 当前输入模式字符串（`observe` / `fallback`），供 `--status` 摘要使用。
    pub fn mode(&self) -> &'static str {
        match self.mode {
            WatchMode::Observe => "observe",
            WatchMode::Fallback => "fallback",
        }
    }

    /// 当前展示快照。
    pub fn snapshot(&self) -> &WorkStatusSnapshot {
        self.store.snapshot()
    }

    /// 距离最近一个待处理定时器（完成闸 / 终态清理 / 发布补写）还有多久。
    pub fn next_deadline(&self) -> Option<Instant> {
        let settle = self
            .settle_pending
            .values()
            .filter_map(|pending| pending.deadline);
        let cleanup = self.terminal_timers.values().copied();
        let flush = self.flush_deadline.into_iter();
        settle.chain(cleanup).chain(flush).min()
    }

    /// 处理一条输入；返回需要上层执行的副作用。
    pub fn on_input(&mut self, input: WatchInput) -> Vec<WatchOutput> {
        let mut outputs = Vec::new();
        match input {
            WatchInput::Work { meta, event, now } => {
                let now_ms = self.now_ms(now);
                self.handle_work(meta, event, now, now_ms, &mut outputs);
            }
            WatchInput::Fallback { meta, update, now } => {
                let now_ms = self.now_ms(now);
                self.handle_fallback(meta, update, now, now_ms, &mut outputs);
            }
            WatchInput::ActivityChecked {
                session_id,
                generation,
                running,
                now,
            } => {
                let now_ms = self.now_ms(now);
                self.handle_activity_checked(
                    &session_id,
                    generation,
                    running,
                    now,
                    now_ms,
                    &mut outputs,
                );
            }
            WatchInput::SessionClosed { session_id, now } => {
                let now_ms = self.now_ms(now);
                self.reset_session(&session_id, now, now_ms, &mut outputs);
            }
            WatchInput::EnterFallback => {
                self.reset_all_state();
                self.mode = WatchMode::Fallback;
                outputs.push(WatchOutput::FallbackReset);
            }
            WatchInput::Tick(now) => {
                let now_ms = self.now_ms(now);
                self.advance_timers(now, now_ms, None, &mut outputs);
            }
            WatchInput::Disconnected => {
                self.reset_all_state();
                self.mode = WatchMode::Observe;
                outputs.push(WatchOutput::FallbackReset);
            }
        }
        outputs
    }

    /// 推进到期的 timer；`poll` 带注入探针同步完成活动判定，`Tick` 则不探查而请求异步检查。
    pub fn poll(&mut self, now: Instant, probe: &dyn ActivityProbe) -> Vec<WatchOutput> {
        let mut outputs = Vec::new();
        let now_ms = self.now_ms(now);
        self.advance_timers(now, now_ms, Some(probe), &mut outputs);
        outputs
    }

    fn now_ms(&mut self, now: Instant) -> u64 {
        let epoch = *self.epoch.get_or_insert(now);
        now.checked_duration_since(epoch)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }

    /// 清空全部会话与发布状态（不复位 `epoch` 与 `mode`，由调用方处理模式切换）。
    fn reset_all_state(&mut self) {
        self.store = WorkStatusStore::default();
        self.awaiting_first_user.clear();
        self.turn_flags.clear();
        self.tools_in_flight.clear();
        self.last_todo.clear();
        self.settle_generations.clear();
        self.settle_pending.clear();
        self.terminal_timers.clear();
        self.flush_deadline = None;
        self.published_key = None;
        self.published_state = None;
        self.published_at = None;
        self.fallback_seq = 0;
        self.saw_user_message.clear();
        self.silent_sessions.clear();
        self.relay_sessions.clear();
    }

    fn handle_work(
        &mut self,
        meta: SessionMeta,
        event: WorkEvent,
        now: Instant,
        now_ms: u64,
        outputs: &mut Vec<WatchOutput>,
    ) {
        let event_type = event.event_type.as_str();
        if event_type.is_empty() {
            return;
        }
        // Fallback 模式直到重连才退出：此时不应再有 observe 事件；若迟到则忽略。
        if self.mode == WatchMode::Fallback {
            return;
        }
        let session_id = if event.session_id.is_empty() {
            meta.session_id.clone()
        } else {
            event.session_id.clone()
        };
        let session_id = if session_id.is_empty() {
            "unknown".to_owned()
        } else {
            session_id
        };
        if self.observe_silent_round(&session_id, event_type, &event.data) {
            if event_type == "user/message" || event_type == "turn/end" {
                self.reset_session(&session_id, now, now_ms, outputs);
            }
            return;
        }
        // 任何后续事件都作废该会话待判定的完成态（1.5s 窗口里状态已变）。
        self.settle_invalidate(&session_id);
        let seq = event.seq;
        if event_type == "todo/write" {
            let text = current_task_from_todo(&event.data);
            // 无条件缓存：工具跑完要靠它把气泡恢复回来。
            self.last_todo.insert(session_id.clone(), text.clone());
            // 工具正在执行时不覆盖气泡。
            if self
                .tools_in_flight
                .get(&session_id)
                .is_some_and(|ledger| !ledger.is_empty())
            {
                return;
            }
            if self.store.has(&session_id) {
                self.store.set_task(&session_id, text, now_ms);
                self.publish(now, outputs);
            }
            return;
        }
        if event_type == "user/message" {
            if is_group_relay_post_message(&event.data) || self.relay_sessions.contains(&session_id)
            {
                self.relay_sessions.insert(session_id.clone());
                self.turn_flags
                    .entry(session_id.clone())
                    .or_default()
                    .group_relay = true;
                self.awaiting_first_user.remove(&session_id);
                return;
            }
            let kind = event
                .data
                .get("source")
                .and_then(|source| source.get("kind"))
                .and_then(Value::as_str);
            if kind == Some("goal") {
                self.turn_flags
                    .entry(session_id.clone())
                    .or_default()
                    .goal_round = true;
            }
            // 本轮首条用户消息：确认非静默轮后才写 thinking，避免自动化轮闪现。
            if self.awaiting_first_user.remove(&session_id)
                && self
                    .store
                    .set_state(&session_id, WorkState::Thinking, seq, now_ms)
            {
                self.publish(now, outputs);
            }
            return;
        }
        if event_type == "turn/start" {
            let group_relay = self.relay_sessions.contains(&session_id);
            self.turn_flags.insert(
                session_id.clone(),
                TurnContext {
                    group_relay,
                    ..TurnContext::default()
                },
            );
            self.awaiting_first_user.insert(session_id.clone());
            self.store.set_task(&session_id, None, now_ms);
            self.last_todo.remove(&session_id);
            self.tools_in_flight.remove(&session_id);
            self.publish(now, outputs);
            return;
        }
        if event_type == "tool/call" {
            if is_group_relay_tool_call(&event.data) {
                self.relay_sessions.insert(session_id.clone());
                // 撤回本轮首条用户消息触发的短暂 thinking，并保留本轮 group_relay 标记抑制后续 tool/result 与 turn/end completed。
                self.reset_session(&session_id, now, now_ms, outputs);
                self.turn_flags.insert(
                    session_id,
                    TurnContext {
                        group_relay: true,
                        ..TurnContext::default()
                    },
                );
                return;
            }
            // 出现真实非中继工具：自动纠正会话标记，避免误抑正常会话。
            self.relay_sessions.remove(&session_id);
            if let Some(flags) = self.turn_flags.get_mut(&session_id) {
                flags.group_relay = false;
            }
            if event.data.get("name").and_then(Value::as_str) == Some(GOAL_UPDATE_TOOL) {
                let args = event
                    .data
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(action) = goal_update_action(args) {
                    self.turn_flags
                        .entry(session_id.clone())
                        .or_default()
                        .closing = Some(action);
                }
            }
        }
        if event_type == "tool/result"
            && self
                .turn_flags
                .get(&session_id)
                .is_some_and(|flags| flags.group_relay)
        {
            return;
        }
        let mut next =
            match reduce_work_status(event_type, &event.data, self.turn_flags.get(&session_id)) {
                Some(next) => next,
                None => {
                    if event_type == "turn/end" {
                        self.reset_session(&session_id, now, now_ms, outputs);
                    }
                    return;
                }
            };
        if event_type == "turn/end" && next == WorkState::Success {
            if !should_notify_session(Some(&meta)) {
                self.reset_session(&session_id, now, now_ms, outputs);
                return;
            }
            self.settle_schedule(&session_id, seq, now);
            return;
        }
        let detail = if event_type == "tool/call" {
            match self.tool_detail_provider.as_ref() {
                Some(provider) => provider(&event.data),
                None => tool_detail_from_event(&event.data),
            }
        } else {
            None
        };
        let call_id = tool_call_id_of(&event.data);
        let last_todo = self.last_todo.get(&session_id).cloned().flatten();
        let outcome = track_tool_event(
            &mut self.tools_in_flight,
            &session_id,
            TrackInput {
                event_type: event_type.to_owned(),
                call_id,
                detail,
                last_todo,
            },
        );
        if outcome.as_ref().is_some_and(|outcome| outcome.keep_working) {
            next = WorkState::Working;
        }
        let changed = self.store.set_state(&session_id, next, seq, now_ms);
        if let Some(outcome) = outcome {
            if let Some(task) = outcome.task {
                self.store.set_task(&session_id, task, now_ms);
            }
        }
        self.publish(now, outputs);
        if !changed {
            return;
        }
        if next.is_terminal() {
            self.schedule_terminal_cleanup(&session_id, now);
        } else {
            self.cancel_terminal_cleanup(&session_id);
        }
    }

    fn handle_fallback(
        &mut self,
        meta: SessionMeta,
        update: FallbackUpdate,
        now: Instant,
        now_ms: u64,
        outputs: &mut Vec<WatchOutput>,
    ) {
        if self.mode != WatchMode::Fallback {
            self.reset_all_state();
            self.mode = WatchMode::Fallback;
            outputs.push(WatchOutput::FallbackReset);
        }
        self.fallback_seq = self.fallback_seq.saturating_add(1);
        match update {
            FallbackUpdate::State {
                session_id,
                state,
                seq,
            } => {
                if state == WorkState::Success && !should_notify_session(Some(&meta)) {
                    self.reset_session(&session_id, now, now_ms, outputs);
                    return;
                }
                let use_seq = self.fallback_seq.max(seq);
                self.fallback_seq = use_seq;
                let changed = self.store.set_state(&session_id, state, use_seq, now_ms);
                self.publish(now, outputs);
                if !changed {
                    return;
                }
                if state.is_terminal() {
                    self.schedule_terminal_cleanup(&session_id, now);
                } else {
                    self.cancel_terminal_cleanup(&session_id);
                }
            }
            FallbackUpdate::Clear { session_id } => {
                self.reset_session(&session_id, now, now_ms, outputs);
            }
        }
    }

    fn handle_activity_checked(
        &mut self,
        session_id: &str,
        generation: u64,
        running: bool,
        now: Instant,
        now_ms: u64,
        outputs: &mut Vec<WatchOutput>,
    ) {
        let matched = self
            .settle_pending
            .get(session_id)
            .is_some_and(|pending| pending.generation == generation);
        if !matched {
            return;
        }
        let Some(pending) = self.settle_pending.remove(session_id) else {
            return;
        };
        if running {
            self.release_generation(session_id, generation);
            return;
        }
        self.commit_success(session_id, generation, pending.seq, now, now_ms, outputs);
    }

    fn observe_silent_round(&mut self, session_id: &str, event_type: &str, data: &Value) -> bool {
        if event_type == "turn/start" {
            self.saw_user_message.remove(session_id);
            self.silent_sessions.remove(session_id);
            return false;
        }
        if event_type == "user/message" && !self.saw_user_message.contains(session_id) {
            self.saw_user_message.insert(session_id.to_owned());
            let kind = data
                .get("source")
                .and_then(|source| source.get("kind"))
                .and_then(Value::as_str);
            if kind == Some("schedule") && self.automation_silent {
                self.silent_sessions.insert(session_id.to_owned());
            }
        }
        let active = self.silent_sessions.contains(session_id);
        if event_type == "turn/end" {
            self.saw_user_message.remove(session_id);
            self.silent_sessions.remove(session_id);
        }
        active
    }

    fn reset_session(
        &mut self,
        session_id: &str,
        now: Instant,
        now_ms: u64,
        outputs: &mut Vec<WatchOutput>,
    ) {
        self.awaiting_first_user.remove(session_id);
        self.turn_flags.remove(session_id);
        self.settle_forget(session_id);
        self.cancel_terminal_cleanup(session_id);
        self.last_todo.remove(session_id);
        self.tools_in_flight.remove(session_id);
        self.store.clear(session_id, now_ms);
        self.publish(now, outputs);
    }

    fn settle_invalidate(&mut self, session_id: &str) {
        let next = self
            .settle_generations
            .get(session_id)
            .copied()
            .unwrap_or(0)
            .saturating_add(1);
        self.settle_generations.insert(session_id.to_owned(), next);
        self.settle_pending.remove(session_id);
    }

    fn settle_schedule(&mut self, session_id: &str, seq: u64, now: Instant) {
        if self.settle_disposed {
            return;
        }
        self.settle_invalidate(session_id);
        let generation = self
            .settle_generations
            .get(session_id)
            .copied()
            .unwrap_or(0);
        self.settle_pending.insert(
            session_id.to_owned(),
            SettlePending {
                generation,
                seq,
                deadline: Some(now + Duration::from_millis(ACTIVITY_GATE_DELAY_MS)),
                awaiting_check: false,
            },
        );
    }

    fn settle_forget(&mut self, session_id: &str) {
        self.settle_pending.remove(session_id);
        self.settle_generations.remove(session_id);
    }

    fn release_generation(&mut self, session_id: &str, generation: u64) {
        if self.settle_generations.get(session_id).copied() == Some(generation) {
            self.settle_generations.remove(session_id);
        }
    }

    fn commit_success(
        &mut self,
        session_id: &str,
        generation: u64,
        seq: u64,
        now: Instant,
        now_ms: u64,
        outputs: &mut Vec<WatchOutput>,
    ) {
        if self
            .store
            .set_state(session_id, WorkState::Success, seq, now_ms)
        {
            self.publish(now, outputs);
            self.schedule_terminal_cleanup(session_id, now);
        }
        self.release_generation(session_id, generation);
    }

    fn schedule_terminal_cleanup(&mut self, session_id: &str, now: Instant) {
        if self.terminal_timers.contains_key(session_id) {
            return;
        }
        self.terminal_timers.insert(
            session_id.to_owned(),
            now + Duration::from_millis(TERMINAL_KEEP_MS),
        );
    }

    fn cancel_terminal_cleanup(&mut self, session_id: &str) {
        self.terminal_timers.remove(session_id);
    }

    fn advance_timers(
        &mut self,
        now: Instant,
        now_ms: u64,
        probe: Option<&dyn ActivityProbe>,
        outputs: &mut Vec<WatchOutput>,
    ) {
        // 1) 完成闸：1.5s 到点。
        let due_settles: Vec<String> = self
            .settle_pending
            .iter()
            .filter(|(_, pending)| match pending.deadline {
                Some(deadline) => deadline <= now,
                None => probe.is_some() && pending.awaiting_check,
            })
            .map(|(session_id, _)| session_id.clone())
            .collect();
        for session_id in due_settles {
            if let Some(probe) = probe {
                let Some(pending) = self.settle_pending.remove(&session_id) else {
                    continue;
                };
                let generation = pending.generation;
                match probe.has_running_work(&session_id) {
                    // 有活：不写、不清理、不补发；本次判定作废并释放代际。
                    Some(true) => self.release_generation(&session_id, generation),
                    // 无活 / 查询不可用或失败：按放行处理。
                    Some(false) | None => self.commit_success(
                        &session_id,
                        generation,
                        pending.seq,
                        now,
                        now_ms,
                        outputs,
                    ),
                }
            } else if let Some(pending) = self.settle_pending.get_mut(&session_id) {
                if pending.awaiting_check {
                    continue;
                }
                pending.deadline = None;
                pending.awaiting_check = true;
                outputs.push(WatchOutput::RequestActivityCheck {
                    session_id: session_id.clone(),
                    generation: pending.generation,
                });
            }
        }
        // 2) 终态 5s 清理（已有定时器不重排）。
        let due_cleanups: Vec<String> = self
            .terminal_timers
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(session_id, _)| session_id.clone())
            .collect();
        for session_id in due_cleanups {
            self.terminal_timers.remove(&session_id);
            let still_terminal = matches!(
                self.store.state_of(&session_id),
                Some(WorkState::Success | WorkState::Error)
            );
            if still_terminal {
                self.store.clear(&session_id, now_ms);
                self.turn_flags.remove(&session_id);
                self.last_todo.remove(&session_id);
                self.tools_in_flight.remove(&session_id);
                self.publish(now, outputs);
            }
        }
        // 3) 发布去抖补写：到点重新取最新快照。
        if let Some(deadline) = self.flush_deadline {
            if deadline <= now {
                self.flush_deadline = None;
                self.publish(now, outputs);
            }
        }
    }

    fn publish(&mut self, now: Instant, outputs: &mut Vec<WatchOutput>) {
        let key = publish_key(self.store.snapshot());
        if self.published_key.as_deref() == Some(key.as_str()) {
            return;
        }
        let snapshot = self.store.snapshot();
        let busy_flip = self.published_state == Some(WorkState::Working)
            && snapshot.state == Some(WorkState::Result);
        if busy_flip {
            if let Some(published_at) = self.published_at {
                let elapsed = now.checked_duration_since(published_at).unwrap_or_default();
                if elapsed < Duration::from_millis(WORK_STATE_GAP_MS) {
                    if self.flush_deadline.is_none() {
                        self.flush_deadline =
                            Some(published_at + Duration::from_millis(WORK_STATE_GAP_MS));
                    }
                    // 整条不写（档位与文案一起压住），到点再取最新快照。
                    return;
                }
            }
        }
        if self.flush_deadline.is_some() {
            self.flush_deadline = None;
        }
        self.published_key = Some(key);
        self.published_state = snapshot.state;
        self.published_at = Some(now);
        let mut published = snapshot.clone();
        if published.session_id.as_deref() == Some(EXTERNAL_WORK_SESSION) {
            published.session_id = None;
        }
        outputs.push(WatchOutput::Publish(published));
    }
}

impl Default for WorkStatusMachine {
    fn default() -> Self {
        Self::new(false)
    }
}

/// 发布去抖的内容键：`state` / `task` 缺省按 JS `String(null) == "null"`，
/// `sessionId` 的 null/缺失与空串等价。
fn publish_key(snapshot: &WorkStatusSnapshot) -> String {
    let state = snapshot.state.map_or("null", WorkState::as_str);
    let task = snapshot.task.as_deref().unwrap_or("null");
    let session_id = snapshot.session_id.as_deref().unwrap_or("");
    format!("{state}\0{task}\0{session_id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsh_client::{FallbackUpdate, SessionMeta, WorkEvent};
    use crate::i18n::{t_args_in, t_in, Locale};
    use crate::pet::status::WorkState;
    use serde_json::{json, Value};
    use std::time::{Duration, Instant};

    fn meta(session_id: &str) -> SessionMeta {
        SessionMeta {
            session_id: session_id.to_owned(),
            origin: None,
            delegation_depth: None,
        }
    }

    fn meta_with(session_id: &str, origin: Option<&str>, depth: Option<u32>) -> SessionMeta {
        SessionMeta {
            session_id: session_id.to_owned(),
            origin: origin.map(str::to_owned),
            delegation_depth: depth,
        }
    }

    fn event(session_id: &str, event_type: &str, seq: u64, data: Value) -> WorkEvent {
        WorkEvent {
            session_id: session_id.to_owned(),
            meta: meta(session_id),
            event_type: event_type.to_owned(),
            seq,
            data,
        }
    }

    fn feed_work(
        machine: &mut WorkStatusMachine,
        session_id: &str,
        event_type: &str,
        seq: u64,
        data: Value,
        now: Instant,
    ) -> Vec<WatchOutput> {
        machine.on_input(WatchInput::Work {
            meta: meta(session_id),
            event: event(session_id, event_type, seq, data),
            now,
        })
    }

    fn feed_meta(
        machine: &mut WorkStatusMachine,
        session_meta: SessionMeta,
        event_type: &str,
        seq: u64,
        data: Value,
        now: Instant,
    ) -> Vec<WatchOutput> {
        let session_id = session_meta.session_id.clone();
        let ev = WorkEvent {
            session_id: session_id.clone(),
            meta: session_meta.clone(),
            event_type: event_type.to_owned(),
            seq,
            data,
        };
        machine.on_input(WatchInput::Work {
            meta: session_meta,
            event: ev,
            now,
        })
    }

    fn publishes(outputs: &[WatchOutput]) -> Vec<WorkStatusSnapshot> {
        outputs
            .iter()
            .filter_map(|output| match output {
                WatchOutput::Publish(snapshot) => Some(snapshot.clone()),
                _ => None,
            })
            .collect()
    }

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    struct FixedProbe(Option<bool>);

    impl ActivityProbe for FixedProbe {
        fn has_running_work(&self, _session_id: &str) -> Option<bool> {
            self.0
        }
    }

    fn todo_data(items: &[(&str, &str)]) -> Value {
        json!({
            "todos": items
                .iter()
                .map(|(status, content)| json!({ "status": status, "content": content }))
                .collect::<Vec<_>>()
        })
    }

    /// 测试默认状态机：工具详情生成器固定返回 `None`，测试不依赖内置文案表。
    fn test_machine(automation_silent: bool) -> WorkStatusMachine {
        let mut machine = WorkStatusMachine::new(automation_silent);
        machine.set_tool_detail_provider(Some(Box::new(|_| None)));
        machine
    }

    fn set_detail_provider(machine: &mut WorkStatusMachine, detail: Option<&str>) {
        let detail = detail.map(str::to_owned);
        machine.set_tool_detail_provider(Some(Box::new(move |_| detail.clone())));
    }

    fn tool_call_event(session_id: &str, seq: u64, call_id: Option<&str>) -> WorkEvent {
        let mut data = json!({ "name": "read" });
        if let Some(call_id) = call_id {
            data["callId"] = json!(call_id);
        }
        event(session_id, "tool/call", seq, data)
    }

    /// 发送一条 `tool/call`，用注入的 detail 字符串驱动账本（不经过工具详情文案表）。
    fn feed_tool_call(
        machine: &mut WorkStatusMachine,
        session_id: &str,
        seq: u64,
        call_id: Option<&str>,
        detail: Option<&str>,
        now: Instant,
    ) -> Vec<WatchOutput> {
        set_detail_provider(machine, detail);
        send_event(machine, tool_call_event(session_id, seq, call_id), now)
    }

    fn feed_tool_call_event(
        machine: &mut WorkStatusMachine,
        ev: WorkEvent,
        detail: Option<&str>,
        now: Instant,
    ) -> Vec<WatchOutput> {
        set_detail_provider(machine, detail);
        send_event(machine, ev, now)
    }

    fn tool_result(seq: u64, call_id: Option<&str>) -> WorkEvent {
        event(
            "s",
            "tool/result",
            seq,
            json!({ "message": { "role": "tool", "source": { "kind": "tool", "callId": call_id } } }),
        )
    }

    fn send_event(
        machine: &mut WorkStatusMachine,
        ev: WorkEvent,
        now: Instant,
    ) -> Vec<WatchOutput> {
        let meta = ev.meta.clone();
        machine.on_input(WatchInput::Work {
            meta,
            event: ev,
            now,
        })
    }

    #[test]
    fn should_notify_session_matrix() {
        assert!(should_notify_session(None));
        assert!(should_notify_session(Some(&meta("s1"))));
        assert!(!should_notify_session(Some(&meta_with(
            "s1",
            Some("subagent"),
            None
        ))));
        assert!(!should_notify_session(Some(&meta_with(
            "s1",
            None,
            Some(1)
        ))));
        assert!(should_notify_session(Some(&meta_with("s1", None, Some(0)))));
        assert!(should_notify_session(Some(&meta_with(
            "s1",
            Some("main"),
            None
        ))));
    }

    #[test]
    fn turn_start_waits_for_first_user_message_before_thinking() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        let outputs = feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        assert_eq!(machine.snapshot().state, None);
        // turn/start 在空 store 上只触发一次空快照发布
        assert!(!publishes(&outputs).is_empty());
        assert!(machine.awaiting_first_user.contains("s1"));

        let outputs = feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        let published = publishes(&outputs);
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].state, Some(WorkState::Thinking));
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
    }

    #[test]
    fn observe_basic_states_and_todo_task() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));

        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "phase1")]),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(machine.snapshot().task.as_deref(), Some("phase1"));

        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("in_progress", "phase1"), ("in_progress", "phase2")]),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().task.as_deref(), Some("phase2"));

        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            4,
            json!({ "name": "read" }),
            at(base, 40),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        feed_work(
            &mut machine,
            "s1",
            "approval/asked",
            5,
            json!({}),
            at(base, 50),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Waiting));
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            6,
            json!({ "name": "ask_user_question" }),
            at(base, 60),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Waiting));
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            7,
            json!({}),
            at(base, 70),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        // turn/start 清掉上一轮任务文案
        feed_work(&mut machine, "s1", "turn/start", 8, json!({}), at(base, 80));
        assert_eq!(machine.snapshot().task, None);
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
    }

    #[test]
    fn completed_waits_for_settle_and_uses_probe() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        let end_at = at(base, 100);
        let outputs = feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            end_at,
        );
        assert!(publishes(&outputs).is_empty(), "同步阶段不能写 success");
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert_eq!(machine.next_deadline(), Some(at(base, 1600)));

        // 未到点不提交
        let probe = FixedProbe(Some(false));
        let outputs = machine.poll(at(base, 1599), &probe);
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        let outputs = machine.poll(at(base, 1600), &probe);
        let published = publishes(&outputs);
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].state, Some(WorkState::Success));
        assert_eq!(machine.snapshot().state, Some(WorkState::Success));
        // 终态清理 5s
        assert_eq!(machine.next_deadline(), Some(at(base, 1600 + 5000)));
    }

    #[test]
    fn settle_probe_none_and_false_pass_and_true_blocks() {
        for probe_value in [None, Some(false)] {
            let base = Instant::now();
            let mut machine = test_machine(false);
            feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
            feed_work(
                &mut machine,
                "s1",
                "turn/end",
                2,
                json!({ "reason": { "kind": "completed" } }),
                at(base, 0),
            );
            let outputs = machine.poll(at(base, 1500), &FixedProbe(probe_value));
            assert_eq!(machine.snapshot().state, Some(WorkState::Success));
            assert_eq!(
                publishes(&outputs).last().unwrap().state,
                Some(WorkState::Success)
            );
        }

        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        let outputs = machine.poll(at(base, 1500), &FixedProbe(Some(true)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert!(machine.settle_pending.is_empty());
        assert!(machine.settle_generations.is_empty());
    }

    #[test]
    fn dispose_stops_timers_and_disables_future_settle_schedules() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        assert!(machine.next_deadline().is_some());
        machine
            .terminal_timers
            .insert("s1".to_owned(), at(base, 5000));
        machine.flush_deadline = Some(at(base, 4000));

        machine.dispose();
        assert!(machine.settle_disposed);
        assert!(machine.settle_pending.is_empty());
        assert!(machine.settle_generations.is_empty());
        assert!(machine.terminal_timers.is_empty());
        assert_eq!(machine.flush_deadline, None);
        assert_eq!(machine.next_deadline(), None);

        let outputs = machine.poll(at(base, 1500), &FixedProbe(Some(false)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        // dispose 后的新完成事件也不再挂 1500ms 判定
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 2000),
        );
        assert!(machine.settle_pending.is_empty());
        assert_eq!(machine.next_deadline(), None);
        let outputs = machine.poll(at(base, 3500), &FixedProbe(Some(false)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
    }

    #[test]
    fn tick_requests_activity_check_and_activity_checked_resolves() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        let outputs = feed_work(&mut machine, "s1", "noop", 0, json!({}), at(base, 0));
        // 上面的未知事件会 invalidate 掉 settle；重新走一遍干净的流程：
        assert!(publishes(&outputs).is_empty());

        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            1,
            json!({}),
            at(base, 1000),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 1000),
        );
        let outputs = machine.on_input(WatchInput::Tick(at(base, 2500)));
        let request = outputs
            .iter()
            .find_map(|output| match output {
                WatchOutput::RequestActivityCheck {
                    session_id,
                    generation,
                } => Some((session_id.clone(), *generation)),
                _ => None,
            })
            .expect("到点应请求活动检查");
        assert_eq!(request.0, "s1");
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        // 重复 Tick 不重复请求
        let outputs = machine.on_input(WatchInput::Tick(at(base, 2600)));
        assert!(!outputs
            .iter()
            .any(|output| matches!(output, WatchOutput::RequestActivityCheck { .. })));

        // 错误代际忽略
        let outputs = machine.on_input(WatchInput::ActivityChecked {
            session_id: "s1".to_owned(),
            generation: request.1 + 99,
            running: false,
            now: at(base, 2700),
        });
        assert!(publishes(&outputs).is_empty());

        let outputs = machine.on_input(WatchInput::ActivityChecked {
            session_id: "s1".to_owned(),
            generation: request.1,
            running: true,
            now: at(base, 2800),
        });
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        // 再走一次：空闲则提交 success
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            1,
            json!({}),
            at(base, 1000),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 1000),
        );
        let outputs = machine.on_input(WatchInput::Tick(at(base, 2500)));
        let generation = outputs
            .iter()
            .find_map(|output| match output {
                WatchOutput::RequestActivityCheck { generation, .. } => Some(*generation),
                _ => None,
            })
            .unwrap();
        let outputs = machine.on_input(WatchInput::ActivityChecked {
            session_id: "s1".to_owned(),
            generation,
            running: false,
            now: at(base, 2600),
        });
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Success));
    }

    #[test]
    fn settle_invalidated_by_subsequent_event_and_new_turn() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        // aborted 清掉会话且作废待判定
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "aborted" } }),
            at(base, 500),
        );
        let outputs = machine.poll(at(base, 2000), &FixedProbe(Some(false)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, None);

        // 等待期间来了新回合：旧判定作废，新回合接管
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/start",
            3,
            json!({}),
            at(base, 300),
        );
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            3,
            json!({ "source": { "kind": "user" } }),
            at(base, 310),
        );
        let outputs = machine.poll(at(base, 2000), &FixedProbe(Some(false)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));

        // 等待期间普通事件（todo/write）也作废判定
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("in_progress", "x")]),
            at(base, 200),
        );
        let outputs = machine.poll(at(base, 2000), &FixedProbe(Some(false)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
    }

    #[test]
    fn subagent_completion_is_gated_but_error_is_written() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        let sub = meta_with("sub1", Some("subagent"), None);
        feed_meta(
            &mut machine,
            sub.clone(),
            "tool/result",
            1,
            json!({}),
            at(base, 0),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));

        feed_meta(
            &mut machine,
            sub.clone(),
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 100),
        );
        assert_eq!(
            machine.snapshot().state,
            None,
            "子代理完成不写 success 且清条目"
        );
        assert!(machine.next_deadline().is_none());

        feed_meta(
            &mut machine,
            sub,
            "turn/end",
            3,
            json!({ "reason": { "kind": "error" } }),
            at(base, 200),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
        assert_eq!(machine.next_deadline(), Some(at(base, 200 + 5000)));
    }

    #[test]
    fn goal_rounds_closing_actions_change_completed_state() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "goal" } }),
            at(base, 10),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));

        // 中间轮 completed → result（不庆祝）
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert!(machine.next_deadline().is_none(), "result 不进完成闸");

        // 收尾轮：update_goal complete → success
        feed_work(&mut machine, "s1", "turn/start", 3, json!({}), at(base, 30));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            3,
            json!({ "source": { "kind": "goal" } }),
            at(base, 40),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            4,
            json!({ "name": "update_goal", "arguments": "{\"action\":\"complete\"}" }),
            at(base, 50),
        );
        // update_goal 是静默工具，但 tool/call 本身仍显示 working
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            5,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 60),
        );
        let outputs = machine.poll(at(base, 1560), &FixedProbe(Some(false)));
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );

        // blocked → error
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "goal" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            2,
            json!({ "name": "update_goal", "arguments": "{\"action\":\"blocked\"}" }),
            at(base, 20),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
    }

    #[test]
    fn turn_end_error_immediately_enters_terminal_with_cleanup() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "max-tokens" } }),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
        assert_eq!(machine.next_deadline(), Some(at(base, 20 + 5000)));
        let outputs = machine.on_input(WatchInput::Tick(at(base, 20 + 5000)));
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);
    }

    #[test]
    fn parallel_tool_ledger_and_todo_restore() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s",
            "todo/write",
            2,
            todo_data(&[("in_progress", "原清单")]),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().task.as_deref(), Some("原清单"));

        feed_tool_call(
            &mut machine,
            "s",
            3,
            Some("read-A"),
            Some("注入: active.ts"),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.snapshot().task.as_deref(), Some("注入: active.ts"));

        // 无详情工具（get_goal）不入账
        feed_tool_call_event(
            &mut machine,
            event(
                "s",
                "tool/call",
                4,
                json!({ "name": "get_goal", "callId": "goal-B", "arguments": "{}" }),
            ),
            None,
            at(base, 40),
        );
        // 无详情结果不会结束仍带详情的操作
        send_event(&mut machine, tool_result(5, Some("goal-B")), at(base, 50));
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.snapshot().task.as_deref(), Some("注入: active.ts"));

        // 工具在途时 todo/write 只进缓存、不覆盖气泡
        feed_work(
            &mut machine,
            "s",
            "todo/write",
            6,
            todo_data(&[("in_progress", "最新清单")]),
            at(base, 60),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.snapshot().task.as_deref(), Some("注入: active.ts"));

        let outputs = send_event(&mut machine, tool_result(7, Some("read-A")), at(base, 6100));
        let published = publishes(&outputs);
        assert_eq!(published.last().unwrap().state, Some(WorkState::Result));
        assert_eq!(published.last().unwrap().task.as_deref(), Some("最新清单"));
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert_eq!(machine.snapshot().task.as_deref(), Some("最新清单"));
    }

    #[test]
    fn tool_ledger_completion_order_and_unknown_ids() {
        let base = Instant::now();
        // 最后开始的先完成 → 立即显示仍在执行的那项
        let mut machine = test_machine(false);
        feed_tool_call(
            &mut machine,
            "s",
            1,
            Some("read-A"),
            Some("detail: active.ts"),
            at(base, 0),
        );
        feed_tool_call(
            &mut machine,
            "s",
            2,
            Some("read-B"),
            Some("detail: finished.ts"),
            at(base, 10),
        );
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("detail: finished.ts")
        );
        let outputs = send_event(&mut machine, tool_result(3, Some("read-B")), at(base, 20));
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Working)
        );
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("detail: active.ts")
        );

        // 先开始的先完成时，剩余最后入账项继续显示 working
        let mut machine = test_machine(false);
        feed_tool_call(
            &mut machine,
            "s",
            1,
            Some("read-A"),
            Some("detail: finished.ts"),
            at(base, 0),
        );
        feed_tool_call(
            &mut machine,
            "s",
            2,
            Some("read-B"),
            Some("detail: active.ts"),
            at(base, 10),
        );
        send_event(&mut machine, tool_result(3, Some("read-A")), at(base, 6100));
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("detail: active.ts")
        );

        // 未知/重复结果不能移除其他调用的详情
        let mut machine = test_machine(false);
        feed_tool_call(
            &mut machine,
            "s",
            1,
            Some("read-A"),
            Some("detail: finished.ts"),
            at(base, 0),
        );
        feed_tool_call(
            &mut machine,
            "s",
            2,
            Some("read-B"),
            Some("detail: active.ts"),
            at(base, 10),
        );
        send_event(&mut machine, tool_result(3, Some("read-A")), at(base, 6100));
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("detail: active.ts")
        );
        for (seq, call_id) in [(4, "read-A"), (5, "unknown")] {
            send_event(
                &mut machine,
                tool_result(seq, Some(call_id)),
                at(base, 6100 + seq * 10),
            );
            assert_eq!(machine.snapshot().state, Some(WorkState::Working));
            assert_eq!(
                machine.snapshot().task.as_deref(),
                Some("detail: active.ts")
            );
        }
    }

    #[test]
    fn tool_ledger_is_isolated_per_session_and_handles_anonymous() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_tool_call(
            &mut machine,
            "s",
            2,
            Some("same-id"),
            Some("s: first.ts"),
            at(base, 0),
        );
        let ev = WorkEvent {
            session_id: "b".to_owned(),
            meta: meta("b"),
            event_type: "tool/call".to_owned(),
            seq: 4,
            data: json!({ "name": "read", "callId": "same-id" }),
        };
        feed_tool_call_event(&mut machine, ev, Some("b: second.ts"), at(base, 10));
        // b 会话的结果只删 b 的账本
        let mut result = tool_result(5, Some("same-id"));
        result.session_id = "b".to_owned();
        result.meta = meta("b");
        send_event(&mut machine, result, at(base, 6100));
        // a 会话仍在 working，优先级压过 b 的 result
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.snapshot().task.as_deref(), Some("s: first.ts"));
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s"));

        // 缺标识的结果只释放匿名条目，不影响具名调用
        let mut machine = test_machine(false);
        feed_tool_call(
            &mut machine,
            "s",
            1,
            Some("identified"),
            Some("identified: active.ts"),
            at(base, 0),
        );
        feed_tool_call(
            &mut machine,
            "s",
            2,
            None,
            Some("anonymous: detail"),
            at(base, 10),
        );
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("anonymous: detail")
        );
        let mut result = event("s", "tool/result", 3, json!({}));
        result.data = json!({});
        send_event(&mut machine, result, at(base, 6100));
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(
            machine.snapshot().task.as_deref(),
            Some("identified: active.ts")
        );
    }

    #[test]
    fn new_turn_and_aborted_clear_in_flight_tools() {
        for aborted in [false, true] {
            let base = Instant::now();
            let mut machine = test_machine(false);
            feed_tool_call(
                &mut machine,
                "s",
                2,
                Some("old"),
                Some("detail: old"),
                at(base, 0),
            );
            if aborted {
                send_event(
                    &mut machine,
                    event(
                        "s",
                        "turn/end",
                        3,
                        json!({ "reason": { "kind": "aborted" } }),
                    ),
                    at(base, 10),
                );
            }
            feed_work(&mut machine, "s", "turn/start", 4, json!({}), at(base, 20));
            feed_tool_call(
                &mut machine,
                "s",
                5,
                Some("new"),
                Some("detail: new"),
                at(base, 30),
            );
            let outputs = send_event(&mut machine, tool_result(6, Some("new")), at(base, 6100));
            let published = publishes(&outputs);
            assert_eq!(published.last().unwrap().state, Some(WorkState::Result));
            assert_eq!(published.last().unwrap().task, None);
        }
    }

    #[test]
    fn silent_rounds_suppress_entire_round_when_enabled() {
        let base = Instant::now();
        let mut machine = test_machine(true);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        assert_eq!(machine.snapshot().state, None);
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "schedule" } }),
            at(base, 10),
        );
        assert_eq!(machine.snapshot().state, None, "静默轮不写 thinking");
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, None, "静默轮内不写档位");
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 30),
        );
        assert!(machine.next_deadline().is_none(), "静默轮不排完成闸");
        assert_eq!(machine.snapshot().state, None);

        // 开关关闭按普通轮
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "schedule" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 30),
        );
        let outputs = machine.poll(at(base, 1530), &FixedProbe(Some(false)));
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );
    }

    #[test]
    fn manual_round_ignores_late_schedule_message() {
        let base = Instant::now();
        let mut machine = test_machine(true);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        // 本轮已见过用户消息，后续 schedule 通知不触发静默
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            3,
            json!({ "source": { "kind": "schedule" } }),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            4,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 40),
        );
        let outputs = machine.poll(at(base, 1540), &FixedProbe(Some(false)));
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );
    }

    #[test]
    fn silent_round_state_clears_on_turn_boundaries() {
        let base = Instant::now();
        let mut machine = test_machine(true);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "schedule" } }),
            at(base, 10),
        );
        assert!(machine.silent_sessions.contains("s1"));
        assert_eq!(machine.snapshot().state, None);

        // 按会话隔离：s1 静默进行中，s2 的手动轮事件仍正常写入
        feed_work(
            &mut machine,
            "s2",
            "turn/start",
            10,
            json!({}),
            at(base, 20),
        );
        feed_work(
            &mut machine,
            "s2",
            "user/message",
            10,
            json!({ "source": { "kind": "user" } }),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s2"));
        assert!(
            machine.silent_sessions.contains("s1"),
            "s1 静默不受 s2 影响"
        );
        feed_work(
            &mut machine,
            "s2",
            "tool/result",
            11,
            json!({}),
            at(base, 40),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s2"));

        // turn/end 后清掉 s1 的静默状态
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 50),
        );
        assert!(!machine.silent_sessions.contains("s1"));
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s2"));

        // s1 下一个手动轮不再受静默影响
        feed_work(&mut machine, "s1", "turn/start", 3, json!({}), at(base, 60));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            3,
            json!({ "source": { "kind": "user" } }),
            at(base, 70),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s1"));
        assert_eq!(machine.store.state_of("s2"), Some(WorkState::Result));
    }

    #[test]
    fn silent_user_message_resets_existing_session_entry() {
        let base = Instant::now();
        let mut machine = test_machine(true);
        // 先由手动轮建立已有会话条目
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
        assert!(machine.store.has("s1"));

        // 新开一轮，首条用户消息来自 schedule：进入静默并清掉已有条目
        feed_work(&mut machine, "s1", "turn/start", 2, json!({}), at(base, 20));
        assert!(
            machine.store.has("s1"),
            "turn/start 不清旧条目，等首条用户消息定夺"
        );
        let outputs = feed_work(
            &mut machine,
            "s1",
            "user/message",
            2,
            json!({ "source": { "kind": "schedule" } }),
            at(base, 30),
        );
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert!(!machine.store.has("s1"));
        assert!(!machine.awaiting_first_user.contains("s1"));
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.snapshot().task, None);
        assert!(machine.silent_sessions.contains("s1"));

        // 轮末 turn/end 同样清理并结束静默
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 40),
        );
        assert!(!machine.silent_sessions.contains("s1"));
        assert_eq!(machine.snapshot().state, None);
        assert!(machine.next_deadline().is_none());
    }

    #[test]
    fn terminal_cleanup_timer_not_rescheduled_and_cancelled_by_non_terminal() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "error" } }),
            at(base, 20),
        );
        assert_eq!(machine.next_deadline(), Some(at(base, 5020)));
        // 再来一条终态事件，不重排已有清理定时器
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "error" } }),
            at(base, 1020),
        );
        assert_eq!(machine.next_deadline(), Some(at(base, 5020)));

        // 非终态事件取消清理定时器
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            4,
            json!({ "name": "read" }),
            at(base, 2020),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.next_deadline(), None);

        // 到原清理时间也不会清掉
        let outputs = machine.on_input(WatchInput::Tick(at(base, 6020)));
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
    }

    #[test]
    fn terminal_cleanup_clears_session_data_but_not_awaiting_or_settle() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "完成即清")]),
            at(base, 20),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "error" } }),
            at(base, 30),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
        assert_eq!(machine.snapshot().task.as_deref(), Some("完成即清"));
        assert_eq!(machine.next_deadline(), Some(at(base, 5030)));

        let outputs = machine.on_input(WatchInput::Tick(at(base, 5030)));
        let published = publishes(&outputs);
        assert_eq!(published.last().unwrap().state, None);
        assert_eq!(published.last().unwrap().task, None);
        assert!(!machine.store.has("s1"));
        assert!(!machine.turn_flags.contains_key("s1"));
        assert!(!machine.last_todo.contains_key("s1"));
        assert!(!machine.tools_in_flight.contains_key("s1"));

        // 白盒：终态清理不清 awaiting_first_user / settle
        let mut machine = test_machine(false);
        machine.awaiting_first_user.insert("s1".to_owned());
        machine.settle_generations.insert("s1".to_owned(), 7);
        machine.store.set_state("s1", WorkState::Success, 1, 0);
        machine.schedule_terminal_cleanup("s1", base);
        machine.on_input(WatchInput::Tick(at(base, 5000)));
        assert!(machine.awaiting_first_user.contains("s1"));
        assert_eq!(machine.settle_generations.get("s1"), Some(&7));
    }

    #[test]
    fn reset_session_clears_all_per_session_state_and_publishes() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_tool_call(
            &mut machine,
            "s1",
            2,
            Some("c1"),
            Some("重置前详情"),
            at(base, 20),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("in_progress", "任务")]),
            at(base, 30),
        );
        machine.settle_schedule("s1", 9, at(base, 30));
        machine
            .terminal_timers
            .insert("s1".to_owned(), at(base, 10000));
        let mut outputs = Vec::new();
        machine.reset_session("s1", at(base, 40), 40, &mut outputs);
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert!(!machine.store.has("s1"));
        assert!(machine.awaiting_first_user.is_empty());
        assert!(machine.turn_flags.is_empty());
        assert!(machine.settle_pending.is_empty());
        assert!(machine.settle_generations.is_empty());
        assert!(machine.terminal_timers.is_empty());
        assert!(machine.last_todo.is_empty());
        assert!(machine.tools_in_flight.is_empty());
    }

    #[test]
    fn aborted_turn_end_resets_session_to_idle() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "被打断的任务")]),
            at(base, 20),
        );
        let outputs = feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "aborted" } }),
            at(base, 30),
        );
        let published = publishes(&outputs);
        assert_eq!(published.last().unwrap().state, None);
        assert_eq!(published.last().unwrap().task, None);
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.snapshot().session_id, None);
    }

    #[test]
    fn todo_all_completed_clears_task_and_publishes() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "做点什么")]),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().task.as_deref(), Some("做点什么"));

        let outputs = feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("completed", "做点什么")]),
            at(base, 30),
        );
        let published = publishes(&outputs);
        assert_eq!(published.last().unwrap().state, Some(WorkState::Thinking));
        assert_eq!(
            published.last().unwrap().task,
            None,
            "清单全完成要发布清空文案"
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(machine.snapshot().task, None);
        assert_eq!(machine.store.task_of("s1"), None);
    }

    #[test]
    fn unrelated_new_turn_after_completion_does_not_keep_old_task() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "turn/start", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "user/message",
            1,
            json!({ "source": { "kind": "user" } }),
            at(base, 10),
        );
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "早就做完的旧任务")]),
            at(base, 20),
        );
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 30),
        );
        // 完成态展示窗口内仍显示最后做的事
        machine.poll(at(base, 1530), &FixedProbe(Some(false)));
        assert_eq!(machine.snapshot().state, Some(WorkState::Success));
        assert_eq!(machine.snapshot().task.as_deref(), Some("早就做完的旧任务"));

        // 完全无关的新一轮：不写 todo
        feed_work(
            &mut machine,
            "s1",
            "turn/start",
            4,
            json!({}),
            at(base, 2000),
        );
        assert_eq!(machine.snapshot().task, None);
        feed_tool_call(&mut machine, "s1", 5, None, None, at(base, 2010));
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        assert_eq!(machine.snapshot().task, None);
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            6,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 2020),
        );
        machine.poll(at(base, 3520), &FixedProbe(Some(false)));
        assert_eq!(machine.snapshot().state, Some(WorkState::Success));
        assert_eq!(
            machine.snapshot().task,
            None,
            "无关对话期间不得残留上一轮的旧任务文案"
        );
    }

    #[test]
    fn todo_without_active_session_has_no_effect() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        let outputs = feed_work(
            &mut machine,
            "ghost",
            "todo/write",
            1,
            todo_data(&[("in_progress", "幽灵任务")]),
            at(base, 0),
        );
        assert!(publishes(&outputs).is_empty());
        assert!(!machine.store.has("ghost"));
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.snapshot().task, None);
        assert_eq!(machine.snapshot().session_id, None);
        // 缓存仍无条件记录，供后续真实事件恢复
        assert_eq!(
            machine.last_todo.get("ghost").and_then(Option::as_deref),
            Some("幽灵任务")
        );
    }

    #[test]
    fn publish_debounce_suppresses_working_to_result_and_flushes_latest() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        // 发布 working
        let outputs = feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Working)
        );

        // 1s 后 tool/result：working → result 被压住，不立即发布
        let outputs = feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 1000),
        );
        assert!(publishes(&outputs).is_empty());
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        assert_eq!(machine.next_deadline(), Some(at(base, 5000)));

        // 期间 todo/write 改了文案：仍压住，到点取最新快照
        let outputs = feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("in_progress", "最新")]),
            at(base, 2000),
        );
        assert!(publishes(&outputs).is_empty());

        let outputs = machine.on_input(WatchInput::Tick(at(base, 5000)));
        let published = publishes(&outputs);
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].state, Some(WorkState::Result));
        assert_eq!(published[0].task.as_deref(), Some("最新"));
        assert_eq!(machine.next_deadline(), None);
    }

    #[test]
    fn publish_debounce_allows_other_directions_and_terminal_immediately() {
        let base = Instant::now();
        // 反向 result→working（同 key 不写，不同 key 立即写）
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 1000),
        );
        let outputs = feed_work(
            &mut machine,
            "s1",
            "tool/call",
            3,
            json!({ "name": "read" }),
            at(base, 1500),
        );
        // working key 与已发布 key 相同 → 无输出，但旧补写定时器仍在；到点 key 未变而不写
        assert!(publishes(&outputs).is_empty());
        let outputs = machine.on_input(WatchInput::Tick(at(base, 5000)));
        assert!(publishes(&outputs).is_empty());

        // 其他方向（waiting）立即写并清补写定时器
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 1000),
        );
        assert_eq!(machine.next_deadline(), Some(at(base, 5000)));
        let outputs = feed_work(
            &mut machine,
            "s1",
            "approval/asked",
            3,
            json!({}),
            at(base, 2000),
        );
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Waiting)
        );
        assert_eq!(machine.next_deadline(), None);

        // 终态立即写
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        let outputs = feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "error" } }),
            at(base, 1000),
        );
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Error)
        );
    }

    #[test]
    fn publish_key_null_and_empty_and_external_api_slot() {
        let snap_none = WorkStatusSnapshot {
            state: Some(WorkState::Working),
            task: None,
            session_id: None,
            ts: 0,
        };
        let snap_empty_session = WorkStatusSnapshot {
            state: Some(WorkState::Working),
            task: None,
            session_id: Some(String::new()),
            ts: 9,
        };
        assert_eq!(publish_key(&snap_none), publish_key(&snap_empty_session));
        assert_eq!(publish_key(&snap_none), "working\0null\0");
        let null_snap = WorkStatusSnapshot::default();
        assert_eq!(publish_key(&null_snap), "null\0null\0");

        // 外部槽 api 的 sessionId 输出前转 None
        let base = Instant::now();
        let mut machine = test_machine(false);
        let outputs = feed_work(
            &mut machine,
            "api",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        let published = publishes(&outputs);
        assert_eq!(published.last().unwrap().session_id, None);
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("api"));
        // 对外 payload 只含 state/task/sessionId，不含内部 ts
        let payload = published.last().unwrap().publish_payload();
        let object = payload.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert!(!object.contains_key("ts"));
        assert_eq!(payload["state"], json!("working"));
        assert_eq!(payload["task"], Value::Null);
        assert_eq!(payload["sessionId"], Value::Null);
    }

    #[test]
    fn publish_same_key_not_rewritten() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        let outputs = feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        assert_eq!(publishes(&outputs).len(), 1);
        // 同状态同 seq 被 store 拒绝，无新发布
        let outputs = feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 10),
        );
        assert!(publishes(&outputs).is_empty());
        // todo/write 写相同文案：key 不变，无发布
        feed_work(
            &mut machine,
            "s1",
            "todo/write",
            2,
            todo_data(&[("in_progress", "同文案")]),
            at(base, 20),
        );
        let outputs = feed_work(
            &mut machine,
            "s1",
            "todo/write",
            3,
            todo_data(&[("in_progress", "同文案")]),
            at(base, 30),
        );
        assert!(publishes(&outputs).is_empty());
    }

    #[test]
    fn disconnected_resets_gate_and_timers() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({ "name": "read" }),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "s1",
            "tool/result",
            2,
            json!({}),
            at(base, 1000),
        );
        assert_eq!(machine.next_deadline(), Some(at(base, 5000)));
        let outputs = machine.on_input(WatchInput::Disconnected);
        assert!(outputs.contains(&WatchOutput::FallbackReset));
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.next_deadline(), None);
        assert_eq!(machine.mode(), "observe");
        // 定时器清掉后再 Tick 不再补写
        let outputs = machine.on_input(WatchInput::Tick(at(base, 6000)));
        assert!(publishes(&outputs).is_empty());
    }

    #[test]
    fn fallback_mode_maps_updates_and_cleans_up() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        let outputs = machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::State {
                session_id: "s1".to_owned(),
                state: WorkState::Working,
                seq: 1,
            },
            now: at(base, 0),
        });
        assert!(outputs.contains(&WatchOutput::FallbackReset));
        assert_eq!(machine.mode(), "fallback");
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Working)
        );

        // 连续 Working（即便外部 seq 未增）也能重新写入 store
        machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::State {
                session_id: "s1".to_owned(),
                state: WorkState::Working,
                seq: 1,
            },
            now: at(base, 10),
        });
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));

        // Waiting / Error / Success 映射
        machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::State {
                session_id: "s1".to_owned(),
                state: WorkState::Waiting,
                seq: 2,
            },
            now: at(base, 20),
        });
        assert_eq!(machine.snapshot().state, Some(WorkState::Waiting));

        let outputs = machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::State {
                session_id: "s1".to_owned(),
                state: WorkState::Success,
                seq: 3,
            },
            now: at(base, 30),
        });
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );
        // Done → success 进入 5s 清理
        assert_eq!(machine.next_deadline(), Some(at(base, 5030)));
        let outputs = machine.on_input(WatchInput::Tick(at(base, 5030)));
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);

        // 四态回退的 Success 同样过子代理会话门：子代理 Done 清会话、不写 Success、不排终态清理
        let mut machine = test_machine(false);
        let sub = meta_with("sub1", Some("subagent"), None);
        machine.on_input(WatchInput::Fallback {
            meta: sub.clone(),
            update: FallbackUpdate::State {
                session_id: "sub1".to_owned(),
                state: WorkState::Working,
                seq: 1,
            },
            now: at(base, 0),
        });
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        let outputs = machine.on_input(WatchInput::Fallback {
            meta: sub.clone(),
            update: FallbackUpdate::State {
                session_id: "sub1".to_owned(),
                state: WorkState::Success,
                seq: 2,
            },
            now: at(base, 10),
        });
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.next_deadline(), None);
        // 更深层委派（delegationDepth > 0）同样过门
        let delegated = meta_with("deep1", None, Some(2));
        machine.on_input(WatchInput::Fallback {
            meta: delegated.clone(),
            update: FallbackUpdate::State {
                session_id: "deep1".to_owned(),
                state: WorkState::Working,
                seq: 1,
            },
            now: at(base, 20),
        });
        let outputs = machine.on_input(WatchInput::Fallback {
            meta: delegated,
            update: FallbackUpdate::State {
                session_id: "deep1".to_owned(),
                state: WorkState::Success,
                seq: 2,
            },
            now: at(base, 30),
        });
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);
        // Error 同样照常写入并排终态清理
        machine.on_input(WatchInput::Fallback {
            meta: sub,
            update: FallbackUpdate::State {
                session_id: "sub1".to_owned(),
                state: WorkState::Error,
                seq: 3,
            },
            now: at(base, 5020),
        });
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
        assert_eq!(machine.next_deadline(), Some(at(base, 10020)));

        // Removed → clear
        let mut machine = test_machine(false);
        machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::State {
                session_id: "s1".to_owned(),
                state: WorkState::Working,
                seq: 4,
            },
            now: at(base, 30),
        });
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        let outputs = machine.on_input(WatchInput::Fallback {
            meta: meta("s1"),
            update: FallbackUpdate::Clear {
                session_id: "s1".to_owned(),
            },
            now: at(base, 40),
        });
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);
    }

    #[test]
    fn enter_fallback_sets_mode_and_resets_until_reconnect() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        assert_eq!(machine.snapshot().state, Some(WorkState::Result));
        let outputs = machine.on_input(WatchInput::EnterFallback);
        assert!(outputs.contains(&WatchOutput::FallbackReset));
        assert_eq!(machine.mode(), "fallback");
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.next_deadline(), None);

        // fallback 直到重连：期间迟到的 Work 事件被忽略，不切回 observe
        let outputs = machine.on_input(WatchInput::Work {
            meta: meta("s2"),
            event: event("s2", "tool/result", 1, json!({})),
            now: at(base, 10),
        });
        assert!(outputs.is_empty());
        assert_eq!(machine.mode(), "fallback");
        assert_eq!(machine.snapshot().state, None);

        // 重连（Disconnected）重置模式回 observe，之后 Work 恢复生效
        let outputs = machine.on_input(WatchInput::Disconnected);
        assert!(outputs.contains(&WatchOutput::FallbackReset));
        assert_eq!(machine.mode(), "observe");
        let outputs = machine.on_input(WatchInput::Work {
            meta: meta("s2"),
            event: event("s2", "tool/result", 1, json!({})),
            now: at(base, 20),
        });
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Result)
        );
        assert_eq!(machine.snapshot().session_id.as_deref(), Some("s2"));
    }

    #[test]
    fn session_closed_resets_session_and_cancels_terminal_timer() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "s1",
            "tool/call",
            1,
            json!({"name": "pwsh"}),
            at(base, 0),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        let outputs = machine.on_input(WatchInput::SessionClosed {
            session_id: "s1".to_owned(),
            now: at(base, 10),
        });
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);

        // 终态会话被关闭时也要取消 5s 清理定时器
        feed_work(
            &mut machine,
            "s2",
            "turn/end",
            2,
            json!({"reason": {"kind": "error"}}),
            at(base, 20),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Error));
        assert!(machine.next_deadline().is_some());
        let outputs = machine.on_input(WatchInput::SessionClosed {
            session_id: "s2".to_owned(),
            now: at(base, 30),
        });
        assert_eq!(publishes(&outputs).last().unwrap().state, None);
        assert_eq!(machine.snapshot().state, None);
        assert_eq!(machine.next_deadline(), None);
    }

    #[test]
    fn tool_detail_minimal_boundaries() {
        assert_eq!(
            tool_detail_from_event(&json!({
                "name": "read",
                "arguments": json!({ "file_path": "src/active.ts" }).to_string(),
            })),
            Some(t_args(
                "pb.watch.read_target",
                &[("target", "src/active.ts")]
            ))
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "pb.watch.read_target",
                &[("target", "src/active.ts")]
            ),
            "Looking at src/active.ts"
        );
        assert_eq!(
            tool_detail_from_event(&json!({ "name": "read" })),
            None,
            "拿不到目标不覆盖已有文案"
        );
        assert_eq!(
            tool_detail_from_event(&json!({ "name": "get_goal", "arguments": "{}" })),
            None,
            "静默工具不产出详情"
        );
        assert_eq!(
            tool_detail_from_event(&json!({ "name": "unknown_tool" })),
            Some(t("pb.watch.unknown_tool"))
        );
        assert_eq!(
            t_in(Locale::ZhCn, "pb.watch.unknown_tool"),
            "这工具是干嘛的"
        );
        assert_eq!(
            t_in(Locale::En, "pb.watch.unknown_tool"),
            "Wondering what this tool does"
        );
        assert_eq!(
            tool_detail_from_event(&json!({
                "name": "pwsh",
                "arguments": json!({ "command": "git status" }).to_string(),
            })),
            Some(t_args("pb.watch.pwsh_short", &[("token", "git")]))
        );
        assert_eq!(
            t_args_in(Locale::En, "pb.watch.pwsh_short", &[("token", "git")]),
            "Running git now"
        );
        assert_eq!(
            tool_detail_from_event(&json!({
                "name": "pwsh",
                "arguments": json!({ "command": "git status && npm test" }).to_string(),
            })),
            None,
            "复合命令不猜"
        );
        assert_eq!(
            tool_detail_from_event(&json!({
                "name": "web_fetch",
                "arguments": json!({ "url": "https://example.com/path?q=1" }).to_string(),
            })),
            Some(t_args(
                "pb.watch.fetch_target",
                &[("target", "example.com")]
            ))
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "pb.watch.fetch_target",
                &[("target", "example.com")]
            ),
            "Seeing what's on example.com"
        );
        // 路径压缩后仍超长 → 换不带名字的兜底，不撑破气泡
        let long = "a".repeat(60);
        assert_eq!(
            tool_detail_from_event(&json!({
                "name": "read",
                "arguments": json!({ "file_path": format!("/very/long/path/{long}.ts") }).to_string(),
            })),
            Some(t("pb.watch.read_long"))
        );
        assert_eq!(t_in(Locale::En, "pb.watch.read_long"), "Checking the code");
        // 文案本身超长按码点截断到 40 + 省略号
        let clipped = clip_task(&"字".repeat(TASK_TEXT_MAX + 1));
        assert_eq!(clipped.chars().count(), TASK_TEXT_MAX + 1);
        let prefix = "字".repeat(TASK_TEXT_MAX);
        assert_eq!(
            clipped,
            t_args("pb.task.truncated", &[("prefix", prefix.as_str())])
        );
        assert!(clipped.ends_with('…'));
        assert_eq!(
            clip_task(&"字".repeat(TASK_TEXT_MAX)).chars().count(),
            TASK_TEXT_MAX
        );
        assert_eq!(
            t_args_in(Locale::En, "pb.task.truncated", &[("prefix", "abc")]),
            "abc…"
        );
    }

    #[test]
    fn no_activity_probe_passes() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(&mut machine, "s1", "tool/result", 1, json!({}), at(base, 0));
        feed_work(
            &mut machine,
            "s1",
            "turn/end",
            2,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 0),
        );
        let outputs = machine.poll(at(base, 1500), &NoActivityProbe);
        assert_eq!(
            publishes(&outputs).last().unwrap().state,
            Some(WorkState::Success)
        );
    }

    #[test]
    fn group_relay_turn_does_not_celebrate_success_while_member_bot_does() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        // 第 1 轮：用户在群聊 SystemG 发消息，房间会话调用 group_relay 后立即 completed。
        feed_work(
            &mut machine,
            "room-1",
            "turn/start",
            1,
            json!({}),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "room-1",
            "user/message",
            2,
            json!({ "source": { "kind": "user" } }),
            at(base, 1),
        );
        let relay_out = feed_work(
            &mut machine,
            "room-1",
            "tool/call",
            3,
            json!({ "name": "group_relay", "arguments": "{\"roundId\":\"r1\"}" }),
            at(base, 5),
        );
        assert_eq!(publishes(&relay_out).last().unwrap().state, None);
        let res_out = feed_work(
            &mut machine,
            "room-1",
            "tool/result",
            4,
            json!({}),
            at(base, 8),
        );
        assert!(publishes(&res_out).is_empty());
        feed_work(
            &mut machine,
            "room-1",
            "turn/end",
            5,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 10),
        );
        // 等满 1.5s 完成闸也不得庆祝 Success。
        let settled = machine.poll(at(base, 2000), &NoActivityProbe);
        assert!(publishes(&settled).is_empty());
        assert_eq!(machine.snapshot().state, None);

        // 第 2 轮（已知群中继会话）：再发消息甚至不闪现 Thinking。
        feed_work(
            &mut machine,
            "room-1",
            "turn/start",
            6,
            json!({}),
            at(base, 3000),
        );
        let user2 = feed_work(
            &mut machine,
            "room-1",
            "user/message",
            7,
            json!({ "source": { "kind": "user" } }),
            at(base, 3001),
        );
        assert!(publishes(&user2).is_empty());
        assert_eq!(machine.snapshot().state, None);

        // 成员 bot 真实工作回合（role=room + bash）仍正常触发 Working 与 Success。
        feed_work(
            &mut machine,
            "member-1",
            "turn/start",
            1,
            json!({}),
            at(base, 3100),
        );
        feed_work(
            &mut machine,
            "member-1",
            "user/message",
            2,
            json!({ "source": { "kind": "bot", "form": "relay", "role": "room" } }),
            at(base, 3101),
        );
        feed_work(
            &mut machine,
            "member-1",
            "tool/call",
            3,
            json!({ "name": "bash", "arguments": "{}" }),
            at(base, 3105),
        );
        assert_eq!(machine.snapshot().state, Some(WorkState::Working));
        feed_work(
            &mut machine,
            "member-1",
            "turn/end",
            4,
            json!({ "reason": { "kind": "completed" } }),
            at(base, 4000),
        );
        let member_done = machine.poll(at(base, 5600), &NoActivityProbe);
        assert_eq!(
            publishes(&member_done).last().unwrap().state,
            Some(WorkState::Success)
        );
    }

    #[test]
    fn group_relay_turn_still_surfaces_real_errors() {
        let base = Instant::now();
        let mut machine = test_machine(false);
        feed_work(
            &mut machine,
            "room-1",
            "turn/start",
            1,
            json!({}),
            at(base, 0),
        );
        feed_work(
            &mut machine,
            "room-1",
            "tool/call",
            2,
            json!({ "name": "group_relay" }),
            at(base, 5),
        );
        let err = feed_work(
            &mut machine,
            "room-1",
            "turn/end",
            3,
            json!({ "reason": { "kind": "error" } }),
            at(base, 10),
        );
        assert_eq!(
            publishes(&err).last().unwrap().state,
            Some(WorkState::Error)
        );
    }
}

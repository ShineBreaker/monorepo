//! 工作态人性化台词池、气泡文本压缩、机器噪声过滤与桌宠表情映射（纯函数，无 GUI/Tokio 依赖）。

use bot_glance_backend_api::BotRunState;
use bot_glance_core::i18n;
use bot_glance_core::status::WorkState;

/// 结合当前状态与后端事件摘要，将跨后端状态映射成更自然的桌宠工作档位。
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

/// 工作台词是否应保持当前这一句，避免高频事件把气泡文字闪成走马灯。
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

/// 别的会话正在等待/终态时，是否忽略这条低优先级工作态事件。
pub fn should_ignore_bot_work_update(
    active: bool,
    current: Option<WorkState>,
    other_session: bool,
    next: WorkState,
) -> bool {
    active && other_session && current.is_some_and(|cur| cur.priority() > next.priority())
}

/// 流式增量是否应重新点亮工作态。
pub fn should_republish_bot_work_from_stream(
    active: bool,
    current_session: Option<&str>,
    session: &str,
) -> bool {
    !active || current_session.is_some_and(|cur| cur != session)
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
/// 空组时回退内置本地化台词池。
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

fn normalize_event_token(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '.'], "_")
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

/// 判断一段文本是否属于原始路径/JSON/工具参数等机器噪声。
pub fn looks_like_machine_noise(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("{\"")
        || trimmed.starts_with("```")
        || trimmed.contains("\":\"")
        || trimmed.contains("\":")
    {
        return true;
    }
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
    Sleep,
    PlayOnce(String),
}

/// 情绪 → 桌宠动作反馈映射。
pub fn pet_reaction_behavior(reaction: &str) -> PetReactionBehavior {
    match normalize_pet_reaction(reaction) {
        "sleepy" => PetReactionBehavior::Sleep,
        other => PetReactionBehavior::PlayOnce(other.to_owned()),
    }
}

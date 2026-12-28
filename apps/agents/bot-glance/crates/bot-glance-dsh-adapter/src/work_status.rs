use bot_glance_core::i18n::t_args;
use bot_glance_core::status::WorkState;
use serde_json::Value;

/// 任务详情文案长度上限（按 Unicode 码点计，超出截断并追加省略号）。
pub const TASK_TEXT_MAX: usize = 40;
/// goal 收尾工具名：本轮是否为目标任务的收尾轮。
pub const GOAL_UPDATE_TOOL: &str = "update_goal";
/// 等待用户选择题答复的工具名：归为等待确认而非普通工作。
pub const USER_QUESTION_TOOL: &str = "ask_user_question";
/// DS-Bot 群聊中继会话的内部转发工具名：只把群消息派发给成员 bot，不代表真实任务完成。
pub const GROUP_RELAY_TOOL: &str = "group_relay";

/// `update_goal` 的收尾动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Closing {
    Complete,
    Blocked,
}

/// 本 turn 的 turn 级标志（不参与展示）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TurnContext {
    /// 本轮是否为自动目标续跑轮（`user/message` 的 `source.kind == "goal"` 时置位）。
    pub goal_round: bool,
    /// 本轮是否调用过 `update_goal` 收尾。
    pub closing: Option<Closing>,
    /// 本轮是否为 DS-Bot 群聊中继转发轮（仅调用 `group_relay` 或其 PTC 包装，非真实回答完成）。
    pub group_relay: bool,
}

fn is_valid_relay_arg_obj(inner: &str) -> bool {
    let inner = inner.trim();
    if inner.is_empty() {
        return true;
    }
    let Some(rest) = inner.strip_prefix("roundId:") else {
        return false;
    };
    let rest = rest.trim();
    let Some(quoted) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    !quoted.is_empty()
        && quoted
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn is_relay_dual_contract_tail(tail: &str) -> bool {
    const EXPECTED: [&str; 10] = [
        "if",
        "(typeof",
        "inspect",
        "===",
        "'function')",
        "{",
        "inspect(r);",
        "return",
        "}",
        "return",
    ];
    let tokens: Vec<&str> = tail.split_whitespace().collect();
    tokens.len() == EXPECTED.len() + 1
        && tokens[..EXPECTED.len()] == EXPECTED
        && tokens[EXPECTED.len()] == "r"
}

fn is_group_relay_run_code(code: &str) -> bool {
    let Some((prefix, rest)) = code.trim().split_once("tools.group_relay({") else {
        return false;
    };
    let Some((inner, after_call)) = rest.split_once("})") else {
        return false;
    };
    if !is_valid_relay_arg_obj(inner) {
        return false;
    }
    let prefix_tokens: Vec<&str> = prefix.split_whitespace().collect();
    let after = after_call.trim();
    if after.is_empty() {
        return prefix_tokens == ["await"] || prefix_tokens == ["return", "await"];
    }
    let Some(tail) = after.strip_prefix(';') else {
        return false;
    };
    if prefix_tokens == ["const", "r", "=", "await"] {
        return is_relay_dual_contract_tail(tail);
    }
    if prefix_tokens
        == [
            "await", "(async", "()", "=>", "{", "const", "r", "=", "await",
        ]
    {
        return tail
            .trim()
            .strip_suffix("})()")
            .is_some_and(is_relay_dual_contract_tail);
    }
    false
}

/// 判断一条 `tool/call` 事件（或 `assistant/message` 中的 `tool-call` 块）是否为 DS-Bot 群聊中继调用。
/// 精确匹配直调 `group_relay` 及 DS-Bot 合成的 `run_code` PTC 包装，避免误伤普通脚本。
pub fn is_group_relay_tool_call(data: &Value) -> bool {
    let Some(name) = data.get("name").and_then(Value::as_str) else {
        return false;
    };
    if name == GROUP_RELAY_TOOL {
        return true;
    }
    if name != "run_code" {
        return false;
    }
    let raw_args = data.get("arguments").or_else(|| data.get("input"));
    let parsed_owned;
    let args_obj = match raw_args {
        Some(Value::Object(map)) => map,
        Some(Value::String(text)) => {
            let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
                return false;
            };
            parsed_owned = map;
            &parsed_owned
        }
        _ => return false,
    };
    args_obj
        .get("code")
        .and_then(Value::as_str)
        .is_some_and(is_group_relay_run_code)
}

/// 判断一条 `user/message` 是否为成员 bot 回帖到群聊中继会话的内部消息（`kind=bot, form=relay, role=post`）。
/// 成员 bot 自身收到的群任务是 `role=room`，不会被误判。
pub fn is_group_relay_post_message(data: &Value) -> bool {
    let Some(source) = data.get("source") else {
        return false;
    };
    source.get("kind").and_then(Value::as_str) == Some("bot")
        && source.get("form").and_then(Value::as_str) == Some("relay")
        && source.get("role").and_then(Value::as_str) == Some("post")
}

/// 根据 `session/events` 返回的末尾记录判断刚刚结束的回合是否为 DS-Bot 群聊中继回合。
/// 仅在最后回合出现 `group_relay`（或 `role=post` 群回帖）且无其它真实工具调用时返回 `true`。
pub fn is_group_relay_turn_records(records: &[Value]) -> bool {
    if records.is_empty() {
        return false;
    }
    fn event_of(record: &Value) -> &Value {
        record.get("event").unwrap_or(record)
    }
    fn type_of(record: &Value) -> Option<&str> {
        event_of(record).get("type").and_then(Value::as_str)
    }

    let start = records
        .iter()
        .rposition(|record| type_of(record) == Some("turn/start"))
        .unwrap_or_else(|| {
            // 若分页窗口内未包含 turn/start，则截取最后一个非末尾 turn/end 之后的事件。
            let search_end = records
                .iter()
                .rposition(|record| type_of(record) != Some("turn/end"))
                .map_or(0, |index| index + 1);
            records[..search_end]
                .iter()
                .rposition(|record| type_of(record) == Some("turn/end"))
                .map_or(0, |index| index + 1)
        });

    let mut saw_relay_tool = false;
    let mut saw_relay_post = false;
    let mut saw_other_tool = false;

    for record in &records[start..] {
        let ev = event_of(record);
        let Some(event_type) = ev.get("type").and_then(Value::as_str) else {
            continue;
        };
        let data = ev.get("data").unwrap_or(&Value::Null);
        match event_type {
            "tool/call" => {
                if is_group_relay_tool_call(data) {
                    saw_relay_tool = true;
                } else {
                    saw_other_tool = true;
                }
            }
            "assistant/message" => {
                if let Some(blocks) = data
                    .get("message")
                    .and_then(|msg| msg.get("content"))
                    .and_then(Value::as_array)
                {
                    for block in blocks {
                        if block.get("type").and_then(Value::as_str) == Some("tool-call") {
                            if is_group_relay_tool_call(block) {
                                saw_relay_tool = true;
                            } else {
                                saw_other_tool = true;
                            }
                        }
                    }
                }
            }
            "user/message" if is_group_relay_post_message(data) => {
                saw_relay_post = true;
            }
            _ => {}
        }
    }

    (saw_relay_tool || saw_relay_post) && !saw_other_tool
}

/// 解析 `update_goal` 的 arguments（JSON 字符串）→ 收尾动作；非法 JSON/非收尾动作返回 `None`。
pub fn goal_update_action(args: &str) -> Option<Closing> {
    let parsed: Value = serde_json::from_str(args).ok()?;
    let action = parsed.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "complete" => Some(Closing::Complete),
        "blocked" => Some(Closing::Blocked),
        _ => None,
    }
}

/// `turn/end completed` 的终局判定：非 goal 轮直接 success；自动续跑轮中间轮 → result；
/// 收尾轮 complete → success，blocked → error。
pub fn completed_state(turn: Option<&TurnContext>) -> WorkState {
    let Some(turn) = turn else {
        return WorkState::Success;
    };
    if !turn.goal_round {
        return WorkState::Success;
    }
    match turn.closing {
        Some(Closing::Blocked) => WorkState::Error,
        Some(Closing::Complete) => WorkState::Success,
        None => WorkState::Result,
    }
}

/// 从会话事件压缩出工作状态；无变化/不关心返回 `None`。
///
/// `data` 是事件的 `data` 字段（不是整条事件）。`turn` 只影响 `turn/end completed` 的终局语义。
pub fn reduce_work_status(
    event_type: &str,
    data: &Value,
    turn: Option<&TurnContext>,
) -> Option<WorkState> {
    match event_type {
        "turn/start" => Some(WorkState::Thinking),
        "tool/call" => {
            if data.get("name").and_then(Value::as_str) == Some(USER_QUESTION_TOOL) {
                Some(WorkState::Waiting)
            } else {
                Some(WorkState::Working)
            }
        }
        "tool/result" => Some(WorkState::Result),
        "approval/asked" => Some(WorkState::Waiting),
        "turn/end" => {
            let kind = data
                .get("reason")
                .and_then(|reason| reason.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("");
            match kind {
                "completed" => {
                    if turn.is_some_and(|context| context.group_relay) {
                        None
                    } else {
                        Some(completed_state(turn))
                    }
                }
                "error" | "max-tokens" | "timeout" => Some(WorkState::Error),
                // aborted / blocked / interrupted / forked / 未知：结束并清理会话
                _ => None,
            }
        }
        _ => None,
    }
}

/// JS `String(value)` 语义：用于上游 `String(current?.content ?? '').trim()` 的宽松取值。
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Array(items) => items.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// `todo/write` 的 `data` → 当前任务详情文案；`None` 表示清单已全部完成或没有可用内容。
///
/// 优先取最后一个 `in_progress`（agent 常忘记收回上一步），没有时回落第一个 `pending`；
/// `content` 缺失/null 按空串，其余按 JS `String(value)` 归一后去首尾空白，空 → `None`；
/// 按 Unicode 码点超过 [`TASK_TEXT_MAX`] 截断并加 `…`。
pub fn current_task_from_todo(data: &Value) -> Option<String> {
    let todos = data.get("todos").and_then(Value::as_array)?;
    let mut current: Option<&Value> = None;
    for item in todos {
        if item.get("status").and_then(Value::as_str) == Some("in_progress") {
            current = Some(item);
        }
    }
    if current.is_none() {
        current = todos
            .iter()
            .find(|item| item.get("status").and_then(Value::as_str) == Some("pending"));
    }
    let content_raw = current
        .and_then(|item| item.get("content"))
        .map(js_string)
        .unwrap_or_default();
    let content = content_raw.trim();
    if content.is_empty() {
        return None;
    }
    let count = content.chars().count();
    if count > TASK_TEXT_MAX {
        let prefix: String = content.chars().take(TASK_TEXT_MAX).collect();
        Some(t_args("pb.task.truncated", &[("prefix", prefix.as_str())]))
    } else {
        Some(content.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{t_args_in, Locale};
    use serde_json::json;

    #[test]
    fn goal_update_action_parses_only_closing_actions() {
        assert_eq!(
            goal_update_action(r#"{"action":"complete","goal_id":"g1"}"#),
            Some(Closing::Complete)
        );
        assert_eq!(
            goal_update_action(r#"{"action":"blocked","blocked_reason":"x"}"#),
            Some(Closing::Blocked)
        );
        assert_eq!(goal_update_action(r#"{"action":"edit"}"#), None);
        assert_eq!(goal_update_action(r#"{"action":"pause"}"#), None);
        assert_eq!(goal_update_action(r#"{"action":42}"#), None);
        assert_eq!(goal_update_action(r#"{"action":null}"#), None);
        assert_eq!(goal_update_action(""), None);
        assert_eq!(goal_update_action("not json"), None);
        assert_eq!(goal_update_action("null"), None);
        assert_eq!(goal_update_action("[]"), None);
    }

    #[test]
    fn completed_state_and_goal_rounds() {
        assert_eq!(completed_state(None), WorkState::Success);
        assert_eq!(
            completed_state(Some(&TurnContext::default())),
            WorkState::Success
        );
        assert_eq!(
            completed_state(Some(&TurnContext {
                goal_round: true,
                closing: None,
                ..TurnContext::default()
            })),
            WorkState::Result
        );
        assert_eq!(
            completed_state(Some(&TurnContext {
                goal_round: true,
                closing: Some(Closing::Complete),
                ..TurnContext::default()
            })),
            WorkState::Success
        );
        assert_eq!(
            completed_state(Some(&TurnContext {
                goal_round: true,
                closing: Some(Closing::Blocked),
                ..TurnContext::default()
            })),
            WorkState::Error
        );
    }

    #[test]
    fn reduce_work_status_covers_all_branches() {
        let end = |kind: &str| json!({ "reason": { "kind": kind } });
        assert_eq!(
            reduce_work_status("turn/start", &json!({}), None),
            Some(WorkState::Thinking)
        );
        assert_eq!(
            reduce_work_status("tool/call", &json!({ "name": "read" }), None),
            Some(WorkState::Working)
        );
        assert_eq!(
            reduce_work_status("tool/call", &json!({ "name": "ask_user_question" }), None),
            Some(WorkState::Waiting)
        );
        assert_eq!(
            reduce_work_status("tool/result", &json!({}), None),
            Some(WorkState::Result)
        );
        assert_eq!(
            reduce_work_status("approval/asked", &json!({}), None),
            Some(WorkState::Waiting)
        );
        assert_eq!(
            reduce_work_status("turn/end", &end("completed"), None),
            Some(WorkState::Success)
        );
        assert_eq!(
            reduce_work_status("turn/end", &end("error"), None),
            Some(WorkState::Error)
        );
        assert_eq!(
            reduce_work_status("turn/end", &end("max-tokens"), None),
            Some(WorkState::Error)
        );
        assert_eq!(
            reduce_work_status("turn/end", &end("timeout"), None),
            Some(WorkState::Error)
        );
        for kind in ["blocked", "aborted", "interrupted", "forked", "other"] {
            assert_eq!(
                reduce_work_status("turn/end", &end(kind), None),
                None,
                "{kind} 应结束并清理会话"
            );
        }
        assert_eq!(reduce_work_status("turn/end", &json!({}), None), None);
        assert_eq!(reduce_work_status("todo/write", &json!({}), None), None);
        assert_eq!(reduce_work_status("user/message", &json!({}), None), None);
        assert_eq!(
            reduce_work_status("assistant/message", &json!({}), None),
            None
        );

        let goal_mid = TurnContext {
            goal_round: true,
            closing: None,
            ..TurnContext::default()
        };
        assert_eq!(
            reduce_work_status("turn/end", &end("completed"), Some(&goal_mid)),
            Some(WorkState::Result)
        );
        let goal_complete = TurnContext {
            goal_round: true,
            closing: Some(Closing::Complete),
            ..TurnContext::default()
        };
        assert_eq!(
            reduce_work_status("turn/end", &end("completed"), Some(&goal_complete)),
            Some(WorkState::Success)
        );
        let relay_turn = TurnContext {
            group_relay: true,
            ..TurnContext::default()
        };
        assert_eq!(
            reduce_work_status("turn/end", &end("completed"), Some(&relay_turn)),
            None
        );
        assert_eq!(
            reduce_work_status("turn/end", &end("error"), Some(&relay_turn)),
            Some(WorkState::Error)
        );
        assert_eq!(
            reduce_work_status("turn/start", &json!({}), Some(&goal_mid)),
            Some(WorkState::Thinking)
        );
        assert_eq!(
            reduce_work_status("tool/result", &json!({}), Some(&goal_mid)),
            Some(WorkState::Result)
        );
    }

    #[test]
    fn detects_group_relay_tool_calls_and_turn_records_without_false_positives() {
        // 直调 group_relay
        assert!(is_group_relay_tool_call(&json!({
            "name": "group_relay",
            "arguments": "{\"roundId\":\"1798166410810-2cfe698d\"}"
        })));
        // PTC run_code 合成包装（function-body / IIFE / legacy）
        assert!(is_group_relay_tool_call(&json!({
            "name": "run_code",
            "arguments": json!({
                "code": "const r = await tools.group_relay({ roundId: \"1798166410810-2cfe698d\" }); if (typeof inspect === 'function') { inspect(r); return } return r"
            }).to_string()
        })));
        assert!(is_group_relay_tool_call(&json!({
            "name": "run_code",
            "arguments": {
                "code": "await (async () => { const r = await tools.group_relay({ roundId: \"1798166410810-2cfe698d\" }); if (typeof inspect === 'function') { inspect(r); return } return r })()"
            }
        })));
        assert!(is_group_relay_tool_call(&json!({
            "name": "run_code",
            "arguments": { "code": "return await tools.group_relay({})" }
        })));
        // 普通 run_code 只是提到 group_relay 字样不得误判
        assert!(!is_group_relay_tool_call(&json!({
            "name": "run_code",
            "arguments": { "code": "console.log('group_relay')" }
        })));
        assert!(!is_group_relay_tool_call(
            &json!({ "name": "read_group_chat" })
        ));

        // 成员 bot 回帖到群中继会话（role=post）vs 成员 bot 自身收到的群任务（role=room）
        assert!(is_group_relay_post_message(&json!({
            "source": { "kind": "bot", "form": "relay", "role": "post" }
        })));
        assert!(!is_group_relay_post_message(&json!({
            "source": { "kind": "bot", "form": "relay", "role": "room" }
        })));

        // 群中继完整回合记录 → true
        assert!(is_group_relay_turn_records(&[
            json!({ "type": "event", "event": { "seq": 251, "type": "turn/start", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 254, "type": "user/message", "data": { "source": { "kind": "user" } } } }),
            json!({ "type": "event", "event": { "seq": 256, "type": "tool/call", "data": { "name": "group_relay", "arguments": "{\"roundId\":\"abc-1\"}" } } }),
            json!({ "type": "event", "event": { "seq": 257, "type": "tool/result", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 259, "type": "turn/end", "data": { "reason": { "kind": "completed" } } } }),
        ]));

        // 成员 bot 真实工作回合 → false
        assert!(!is_group_relay_turn_records(&[
            json!({ "type": "event", "event": { "seq": 10, "type": "turn/start", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 11, "type": "user/message", "data": { "source": { "kind": "bot", "form": "relay", "role": "room" } } } }),
            json!({ "type": "event", "event": { "seq": 12, "type": "tool/call", "data": { "name": "bash", "arguments": "{}" } } }),
            json!({ "type": "event", "event": { "seq": 13, "type": "tool/result", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 14, "type": "turn/end", "data": { "reason": { "kind": "completed" } } } }),
        ]));

        // 仅看最后一轮：前面有 group_relay、最后是普通工具调用时不得误判
        assert!(!is_group_relay_turn_records(&[
            json!({ "type": "event", "event": { "seq": 1, "type": "turn/start", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 2, "type": "tool/call", "data": { "name": "group_relay" } } }),
            json!({ "type": "event", "event": { "seq": 3, "type": "turn/end", "data": { "reason": { "kind": "completed" } } } }),
            json!({ "type": "event", "event": { "seq": 4, "type": "turn/start", "data": {} } }),
            json!({ "type": "event", "event": { "seq": 5, "type": "tool/call", "data": { "name": "read" } } }),
            json!({ "type": "event", "event": { "seq": 6, "type": "turn/end", "data": { "reason": { "kind": "completed" } } } }),
        ]));
    }

    #[test]
    fn current_task_from_todo_picks_last_in_progress_or_first_pending() {
        let todo = |items: &[(&str, &str)]| {
            json!({
                "todos": items
                    .iter()
                    .map(|(status, content)| json!({ "status": status, "content": content }))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            current_task_from_todo(&todo(&[
                ("completed", "第一步"),
                ("in_progress", "正在执行 phase1"),
            ])),
            Some("正在执行 phase1".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&todo(&[
                ("in_progress", "正在执行 phase1"),
                ("in_progress", "正在执行 phase2"),
            ])),
            Some("正在执行 phase2".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&todo(&[
                ("completed", "a"),
                ("pending", "b"),
                ("pending", "c"),
            ])),
            Some("b".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&todo(&[("completed", "a"), ("completed", "b")])),
            None
        );
        assert_eq!(current_task_from_todo(&todo(&[])), None);
        assert_eq!(current_task_from_todo(&json!({})), None);
        assert_eq!(current_task_from_todo(&json!({ "todos": "x" })), None);
        assert_eq!(
            current_task_from_todo(&todo(&[("in_progress", "   ")])),
            None
        );
        assert_eq!(current_task_from_todo(&todo(&[("in_progress", "")])), None);
        assert_eq!(current_task_from_todo(&json!(null)), None);
    }

    #[test]
    fn current_task_from_todo_truncates_by_code_points() {
        let make = |text: &str| json!({ "todos": [{ "status": "in_progress", "content": text }] });
        let long = "甲".repeat(TASK_TEXT_MAX + 1);
        let cut = current_task_from_todo(&make(&long)).unwrap();
        let prefix = "甲".repeat(TASK_TEXT_MAX);
        assert_eq!(
            cut,
            t_args_in(
                Locale::ZhCn,
                "pb.task.truncated",
                &[("prefix", prefix.as_str())]
            )
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "pb.task.truncated",
                &[("prefix", prefix.as_str())]
            ),
            format!("{prefix}…")
        );
        assert_eq!(cut.chars().count(), TASK_TEXT_MAX + 1);
        let exact = "乙".repeat(TASK_TEXT_MAX);
        assert_eq!(current_task_from_todo(&make(&exact)), Some(exact));

        let emoji = "🐟".repeat(TASK_TEXT_MAX + 5);
        let cut = current_task_from_todo(&make(&emoji)).unwrap();
        assert_eq!(cut.chars().count(), TASK_TEXT_MAX + 1);
        let prefix = "🐟".repeat(TASK_TEXT_MAX);
        assert_eq!(
            cut,
            t_args_in(
                Locale::ZhCn,
                "pb.task.truncated",
                &[("prefix", prefix.as_str())]
            )
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "pb.task.truncated",
                &[("prefix", prefix.as_str())]
            ),
            format!("{prefix}…")
        );
        assert!(!cut.contains('\u{FFFD}'));
    }

    #[test]
    fn current_task_from_todo_stringifies_non_string_content_like_js() {
        let make =
            |content: Value| json!({ "todos": [{ "status": "in_progress", "content": content }] });
        assert_eq!(
            current_task_from_todo(&make(json!(42))),
            Some("42".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&make(json!(true))),
            Some("true".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&make(json!([1, 2]))),
            Some("1,2".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&make(json!(["a", null, "b"]))),
            Some("a,,b".to_owned())
        );
        assert_eq!(
            current_task_from_todo(&make(json!({ "k": 1 }))),
            Some("[object Object]".to_owned())
        );
        assert_eq!(current_task_from_todo(&make(Value::Null)), None);
        assert_eq!(current_task_from_todo(&make(json!("  "))), None);
    }
}

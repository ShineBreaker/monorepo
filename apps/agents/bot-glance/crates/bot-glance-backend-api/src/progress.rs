//! Agent 执行的只读进度清单：模型与宽松解析。
//!
//! 清单只来自真实的 agent 清单事件——DSH 的 `todo/write`、Alma 消息里 `TodoWrite` /
//! `update_plan` 工具 parts、统一驱动协议的 `work_status.steps`。这里不按工具调用次数推算进度，
//! 不做个人待办、不持久化：清空、完成或切换会话后清单即消失。
//!
//! 只保留步骤文案（折叠空白、截断），不转发任何工具参数、路径或凭据。展示文案（完成数/总数、
//! 当前项）由 UI 用 i18n 模板拼装，本模块不依赖语言目录。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 清单最多保留的步骤数（超出丢弃尾部）。
pub const MAX_PROGRESS_STEPS: usize = 40;
/// 单条步骤文案的码点上限（超出截断并加省略号）。
pub const PROGRESS_STEP_TEXT_MAX: usize = 80;

/// 单条步骤的状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStepStatus {
    Pending,
    InProgress,
    Completed,
}

impl ProgressStepStatus {
    /// 宽松解析：认 `pending` / `in_progress` / `completed` 及其常见别名，其余按待做处理。
    pub fn parse(value: &str) -> Self {
        let normalized = value.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        match normalized.as_str() {
            "completed" | "complete" | "done" | "finished" | "success" => Self::Completed,
            "in_progress" | "inprogress" | "active" | "working" | "running" | "doing" => {
                Self::InProgress
            }
            _ => Self::Pending,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
        }
    }
}

/// 一条步骤。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProgressStep {
    pub content: String,
    pub status: ProgressStepStatus,
}

/// 一个会话当前生效的只读清单；`steps` 按 agent 给出的顺序排列。
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProgressList {
    pub steps: Vec<ProgressStep>,
}

impl ProgressList {
    /// 步骤总数。
    pub fn total(&self) -> usize {
        self.steps.len()
    }

    /// 已完成步骤数。
    pub fn completed(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status == ProgressStepStatus::Completed)
            .count()
    }

    /// 当前项下标：最后一个 `in_progress`，没有时回落第一个 `pending`。
    pub fn current_index(&self) -> Option<usize> {
        let in_progress = self
            .steps
            .iter()
            .rposition(|step| step.status == ProgressStepStatus::InProgress);
        in_progress.or_else(|| {
            self.steps
                .iter()
                .position(|step| step.status == ProgressStepStatus::Pending)
        })
    }

    /// 当前项文案。
    pub fn current(&self) -> Option<&str> {
        self.current_index()
            .and_then(|index| self.steps.get(index))
            .map(|step| step.content.as_str())
    }

    /// 是否还有未完成的步骤（全部完成即回到普通工作气泡）。
    pub fn is_active(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.status != ProgressStepStatus::Completed)
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// JS `String(value)` 语义的宽松取值：非字符串按上游 `String(x)` 归一。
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

/// 步骤文案归一：控制字符折成空格、折叠连续空白、去首尾空白。
fn normalize_content(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 按码点截断并加省略号。
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let prefix: String = text.chars().take(max_chars).collect();
    format!("{prefix}…")
}

/// 一条清单条目里取步骤文案的字段名（DSH / Claude Code / Alma `update_plan` 三套写法）。
const CONTENT_FIELDS: [&str; 7] = [
    "content",
    "step",
    "title",
    "text",
    "description",
    "task",
    "name",
];

fn content_of(item: &Value) -> Option<String> {
    let object = item.as_object()?;
    for key in CONTENT_FIELDS {
        let Some(value) = object.get(key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let normalized = normalize_content(&js_string(value));
        if !normalized.is_empty() {
            return Some(normalized);
        }
    }
    None
}

/// 清单数组所在的字段名：DSH `todo/write` 用 `todos`，`update_plan` 用 `plan`，协议用 `steps`。
const LIST_FIELDS: [&str; 4] = ["todos", "plan", "steps", "items"];

/// 解析一条清单载荷；空清单、找不到条目或全部条目无文案都返回 `None`（等于清空）。
pub fn parse_progress(value: &Value) -> Option<ProgressList> {
    let items = match value {
        Value::Array(items) => items,
        Value::Object(object) => {
            let mut found = None;
            for key in LIST_FIELDS {
                if let Some(Value::Array(items)) = object.get(key) {
                    found = Some(items);
                    break;
                }
            }
            found?
        }
        _ => return None,
    };
    let mut steps = Vec::new();
    for item in items {
        if steps.len() >= MAX_PROGRESS_STEPS {
            break;
        }
        let Some(content) = content_of(item) else {
            continue;
        };
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .map(ProgressStepStatus::parse)
            .unwrap_or(ProgressStepStatus::Pending);
        steps.push(ProgressStep {
            content: truncate_chars(&content, PROGRESS_STEP_TEXT_MAX),
            status,
        });
    }
    if steps.is_empty() {
        return None;
    }
    Some(ProgressList { steps })
}

/// 气泡摘要里的计数文案：`2/5`。
pub fn counts_label(progress: &ProgressList) -> String {
    format!("{}/{}", progress.completed(), progress.total())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn todo(items: &[(&str, &str)]) -> Value {
        json!({
            "todos": items
                .iter()
                .map(|(status, content)| json!({ "status": status, "content": content }))
                .collect::<Vec<_>>()
        })
    }

    #[test]
    fn parse_reads_dsh_todo_write_payload() {
        let progress = parse_progress(&todo(&[
            ("completed", "读代码"),
            ("in_progress", "改渲染"),
            ("pending", "跑测试"),
        ]))
        .expect("清单可解析");
        assert_eq!(progress.total(), 3);
        assert_eq!(progress.completed(), 1);
        assert_eq!(progress.current(), Some("改渲染"));
        assert_eq!(progress.current_index(), Some(1));
        assert!(progress.is_active());
    }

    #[test]
    fn parse_reads_plan_and_steps_aliases() {
        let plan = json!({ "plan": [
            { "step": "先跑一遍", "status": "done" },
            { "step": "再改代码", "status": "in-progress" },
        ] });
        let progress = parse_progress(&plan).expect("plan 可解析");
        assert_eq!(progress.completed(), 1);
        assert_eq!(progress.current(), Some("再改代码"));

        let steps = json!({ "steps": [{ "title": "只有待做" }] });
        let progress = parse_progress(&steps).expect("steps 可解析");
        assert_eq!(progress.total(), 1);
        assert_eq!(progress.steps[0].status, ProgressStepStatus::Pending);

        let bare = json!([{ "content": "数组直给" }]);
        assert_eq!(parse_progress(&bare).expect("数组可解析").total(), 1);
    }

    #[test]
    fn empty_or_unusable_lists_clear_the_progress() {
        assert_eq!(parse_progress(&todo(&[])), None);
        assert_eq!(parse_progress(&json!({})), None);
        assert_eq!(parse_progress(&json!({ "todos": "x" })), None);
        assert_eq!(parse_progress(&json!(null)), None);
        assert_eq!(
            parse_progress(&json!({ "todos": [{ "status": "pending" }] })),
            None
        );
        assert_eq!(
            parse_progress(&todo(&[("in_progress", "   "), ("pending", "")])),
            None
        );
    }

    #[test]
    fn completed_lists_are_inactive_without_current_item() {
        let progress =
            parse_progress(&todo(&[("completed", "a"), ("completed", "b")])).expect("清单可解析");
        assert!(!progress.is_active());
        assert_eq!(progress.current(), None);
        assert_eq!(counts_label(&progress), "2/2");
    }

    #[test]
    fn counts_label_reports_completed_over_total() {
        let progress = parse_progress(&todo(&[
            ("completed", "读代码"),
            ("in_progress", "改渲染"),
            ("pending", "跑测试"),
        ]))
        .expect("清单可解析");
        assert_eq!(counts_label(&progress), "1/3");
        assert_eq!(progress.current(), Some("改渲染"));
        assert_eq!(progress.current_index(), Some(1));
    }

    #[test]
    fn content_is_collapsed_and_truncated_by_code_points() {
        let long = "步".repeat(PROGRESS_STEP_TEXT_MAX + 5);
        let progress = parse_progress(&json!({ "todos": [
            { "status": "pending", "content": "  长\n任务\t清单  " },
            { "status": "pending", "content": long },
        ] }))
        .expect("清单可解析");
        assert_eq!(progress.steps[0].content, "长 任务 清单");
        assert_eq!(
            progress.steps[1].content.chars().count(),
            PROGRESS_STEP_TEXT_MAX + 1
        );
        assert!(progress.steps[1].content.ends_with('…'));
        let emoji = "😀".repeat(PROGRESS_STEP_TEXT_MAX + 1);
        let progress =
            parse_progress(&json!({ "steps": [{ "content": emoji }] })).expect("清单可解析");
        assert_eq!(
            progress.steps[0].content.chars().count(),
            PROGRESS_STEP_TEXT_MAX + 1
        );
    }

    #[test]
    fn non_string_content_is_stringified_like_js() {
        let progress = parse_progress(&json!({ "todos": [
            { "status": "pending", "content": 42 },
            { "status": "pending", "content": true },
        ] }))
        .expect("清单可解析");
        assert_eq!(progress.steps[0].content, "42");
        assert_eq!(progress.steps[1].content, "true");
    }

    #[test]
    fn step_count_is_bounded_and_checklist_round_trips_through_json() {
        let items = (0..MAX_PROGRESS_STEPS + 5)
            .map(|index| json!({ "content": format!("步 {index}"), "status": "pending" }))
            .collect::<Vec<_>>();
        let progress = parse_progress(&json!({ "steps": items })).expect("清单可解析");
        assert_eq!(progress.total(), MAX_PROGRESS_STEPS);

        let encoded = serde_json::to_value(&progress).expect("可序列化");
        assert!(encoded.is_array(), "清单序列化为裸数组");
        let decoded: ProgressList = serde_json::from_value(encoded).expect("可反序列化");
        assert_eq!(decoded, progress);
    }

    #[test]
    fn status_aliases_and_unknown_values() {
        assert_eq!(
            ProgressStepStatus::parse("Completed"),
            ProgressStepStatus::Completed
        );
        assert_eq!(
            ProgressStepStatus::parse("in_progress"),
            ProgressStepStatus::InProgress
        );
        assert_eq!(
            ProgressStepStatus::parse("pending"),
            ProgressStepStatus::Pending
        );
        assert_eq!(
            ProgressStepStatus::parse("whatever"),
            ProgressStepStatus::Pending
        );
        for status in [
            ProgressStepStatus::Pending,
            ProgressStepStatus::InProgress,
            ProgressStepStatus::Completed,
        ] {
            assert_eq!(ProgressStepStatus::parse(status.as_str()), status);
        }
    }

    #[test]
    fn truncate_chars_keeps_short_text_and_limits_long_text() {
        assert_eq!(truncate_chars("短", 4), "短");
        assert_eq!(truncate_chars("四字以内", 4), "四字以内");
        assert_eq!(truncate_chars("一二三四五", 4), "一二三四…");
    }
}

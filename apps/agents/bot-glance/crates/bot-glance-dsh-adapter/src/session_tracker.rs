//! 把 DSH 事件流折叠成悬浮窗与提醒条消费的四态会话事件。

use crate::dsh_client::SessionEvent;
use crate::i18n;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// `$events` 流上 `item.value` 的三种已知形状；未知形状由 serde 拒绝。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum EventsFrame {
    Ready,
    Emit {
        event: String,
        args: Vec<Value>,
    },
    Waterfall {
        event: String,
        #[serde(rename = "agentId")]
        agent_id: String,
        request: Value,
    },
}

/// 记录会话标题、运行中与等待回答的集合，才能把 `status(false)` 区分为完成、出错或无关。
#[derive(Default)]
pub struct SessionTracker {
    titles: HashMap<String, String>,
    working: HashSet<String>,
    waiting: HashSet<String>,
}

impl SessionTracker {
    /// 用 `session/list` 快照补齐状态：运行中的会话要重新报告 Working，否则重连后的
    /// `status(false)` 会被当作无关事件，Done 永远不来。
    pub fn seed(&mut self, sessions: &[impl SessionSummary]) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        for session in sessions {
            if let Some(title) = session.title() {
                self.titles
                    .insert(session.session_id().to_owned(), title.to_owned());
            }
            if session.is_running() && self.working.insert(session.session_id().to_owned()) {
                events.push(self.working_event(session.session_id()));
            }
        }
        events
    }

    pub fn ingest(&mut self, frame: &EventsFrame) -> Vec<SessionEvent> {
        match frame {
            EventsFrame::Ready => Vec::new(),
            EventsFrame::Emit { event, args } => self.ingest_emit(event, args),
            EventsFrame::Waterfall {
                event,
                agent_id,
                request,
                ..
            } => self.ingest_waterfall(event, agent_id, request),
        }
    }

    fn ingest_emit(&mut self, event: &str, args: &[Value]) -> Vec<SessionEvent> {
        let arg = |index: usize| args.get(index);
        match event {
            "api-session/added" => {
                let Some(summary) = arg(0) else {
                    return Vec::new();
                };
                let Some(session_id) = string_field(&summary["sessionId"]) else {
                    return Vec::new();
                };
                if let Some(title) = string_field(&summary["projections"]["values"]["title"]) {
                    self.titles.insert(session_id.clone(), title);
                }
                if summary["running"].as_bool() == Some(true)
                    && self.working.insert(session_id.clone())
                {
                    return vec![self.working_event(&session_id)];
                }
                Vec::new()
            }
            "api-session/status" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                match arg(1).and_then(Value::as_bool) {
                    Some(true) => {
                        let started = self.working.insert(session_id.to_owned());
                        let answered = self.waiting.remove(session_id);
                        if started || answered {
                            vec![self.working_event(session_id)]
                        } else {
                            Vec::new()
                        }
                    }
                    Some(false) => {
                        self.waiting.remove(session_id);
                        if self.working.remove(session_id) {
                            vec![SessionEvent::Done {
                                session_id: session_id.to_owned(),
                                title: self.titles.get(session_id).cloned(),
                            }]
                        } else {
                            Vec::new()
                        }
                    }
                    None => Vec::new(),
                }
            }
            "api-session/error" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                // 出错的回合到此为止；DSH 随后补发的 status(false) 不该再被当成「完成」。
                self.working.remove(session_id);
                self.waiting.remove(session_id);
                vec![SessionEvent::Error {
                    session_id: session_id.to_owned(),
                    title: self.titles.get(session_id).cloned(),
                    message: arg(1).and_then(value_text).unwrap_or_default(),
                }]
            }
            "api-session/removed" => {
                let Some(session_id) = arg(0).and_then(Value::as_str) else {
                    return Vec::new();
                };
                self.working.remove(session_id);
                self.waiting.remove(session_id);
                self.titles.remove(session_id);
                vec![SessionEvent::Removed {
                    session_id: session_id.to_owned(),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn working_event(&self, session_id: &str) -> SessionEvent {
        SessionEvent::Working {
            session_id: session_id.to_owned(),
            title: self.titles.get(session_id).cloned(),
        }
    }

    fn ingest_waterfall(
        &mut self,
        event: &str,
        agent_id: &str,
        request: &Value,
    ) -> Vec<SessionEvent> {
        let summary = match event {
            "approval/request" => {
                string_field(&request["reason"]).or_else(|| string_field(&request["toolName"]))
            }
            "user-questions/request" => request["questions"]
                .as_array()
                .and_then(|questions| questions.first())
                .and_then(|question| string_field(&question["question"])),
            _ => return Vec::new(),
        };
        self.waiting.insert(agent_id.to_owned());
        vec![SessionEvent::NeedsInput {
            session_id: agent_id.to_owned(),
            title: self.titles.get(agent_id).cloned(),
            summary: summary.unwrap_or_else(|| i18n::t("mw.session.needs_confirmation")),
        }]
    }
}

/// `session/list` 快照只需暴露这三个事实，无关字段留在网络层。
pub trait SessionSummary {
    fn session_id(&self) -> &str;
    fn is_running(&self) -> bool;
    fn title(&self) -> Option<&str>;
}

/// 不拥有快照数据的视图，供 `session/list` 的解析结果直接实现 trait。
pub struct SessionSummaryView<'a> {
    pub id: &'a str,
    pub running: bool,
    pub title: Option<&'a str>,
}

impl SessionSummary for SessionSummaryView<'_> {
    fn session_id(&self) -> &str {
        self.id
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn title(&self) -> Option<&str> {
        self.title
    }
}

/// DSH 在不同版本里用字符串或错误链报告出错原因。
fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => items.iter().filter_map(value_text).reduce(|left, right| {
            i18n::t_args(
                "mw.session.error_join",
                &[("left", left.as_str()), ("right", right.as_str())],
            )
        }),
        _ => None,
    }
}

fn string_field(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

//! 把驱动动作与快照接到原生 Wayland 守护进程主循环（零 GTK4）。
//!
//! 驱动服务跑在独立线程，动作通过无界 Tokio `mpsc` 通道排给守护进程主循环并同步等待上限 2 秒，
//! 保证 `ok`/错误与事实快照均严格反映实时伴侣状态。

use crate::driver::host::{DriverEffect, DriverFacts, DriverHost, EffectOutcome};
use crate::driver::protocol::{ErrorCode, ProtocolError, WorkStatusRequest};
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState};
use bot_glance_shared::work_phrases::compact_bubble_text;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::mpsc;

const HOST_TIMEOUT: Duration = Duration::from_secs(2);

/// 送往守护进程主循环的驱动请求。
pub enum DriverRequest {
    Apply {
        effect: DriverEffect,
        reply: std_mpsc::SyncSender<Result<EffectOutcome, ProtocolError>>,
    },
    Facts {
        reply: std_mpsc::SyncSender<DriverFacts>,
    },
}

/// 守护进程宿主：把 `DriverHost` 调用安全转发给单线程 Tokio 主循环。
pub struct DaemonDriverHost {
    tx: mpsc::UnboundedSender<DriverRequest>,
    main_thread: std::thread::ThreadId,
    cached_facts: std::sync::Arc<std::sync::Mutex<DriverFacts>>,
}

impl DaemonDriverHost {
    pub fn new(
        tx: mpsc::UnboundedSender<DriverRequest>,
        cached_facts: std::sync::Arc<std::sync::Mutex<DriverFacts>>,
    ) -> Self {
        Self {
            tx,
            main_thread: std::thread::current().id(),
            cached_facts,
        }
    }
}

impl DriverHost for DaemonDriverHost {
    fn apply(&self, effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError> {
        if std::thread::current().id() == self.main_thread {
            return Err(ProtocolError::new(
                ErrorCode::HostUnavailable,
                "cannot re-enter driver apply synchronously from main loop",
            ));
        }
        let (reply, rx) = std_mpsc::sync_channel(1);
        self.tx
            .send(DriverRequest::Apply {
                effect: effect.clone(),
                reply,
            })
            .map_err(|_| {
                ProtocolError::new(
                    ErrorCode::HostUnavailable,
                    "the desktop companion is not running",
                )
            })?;
        rx.recv_timeout(HOST_TIMEOUT).map_err(|error| match error {
            std_mpsc::RecvTimeoutError::Timeout => ProtocolError::new(
                ErrorCode::HostTimeout,
                "the desktop companion did not answer in time",
            ),
            std_mpsc::RecvTimeoutError::Disconnected => ProtocolError::new(
                ErrorCode::HostUnavailable,
                "the desktop companion is not running",
            ),
        })?
    }

    fn facts(&self) -> DriverFacts {
        if std::thread::current().id() == self.main_thread {
            return self
                .cached_facts
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| DriverFacts {
                    companion: "none".to_owned(),
                    pets: Vec::new(),
                    work_state: None,
                });
        }
        let (reply, rx) = std_mpsc::sync_channel(1);
        if self.tx.send(DriverRequest::Facts { reply }).is_err() {
            return self
                .cached_facts
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| DriverFacts {
                    companion: "none".to_owned(),
                    pets: Vec::new(),
                    work_state: None,
                });
        }
        rx.recv_timeout(HOST_TIMEOUT).unwrap_or_else(|_| {
            self.cached_facts
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| DriverFacts {
                    companion: "none".to_owned(),
                    pets: Vec::new(),
                    work_state: None,
                })
        })
    }
}

/// 工作详情只进气泡，标题与点击目标保留会话语义。
pub fn work_event(work: &WorkStatusRequest) -> BotEvent {
    let backend = BackendId::parse(&work.backend).unwrap_or_else(default_backend);
    let (state, token) = match work.state.as_deref() {
        None => (BotRunState::Idle, "idle"),
        Some("thinking") => (BotRunState::Working, "thinking"),
        Some("working") => (BotRunState::Working, "working"),
        Some("result") => (BotRunState::Working, "subagent_completed"),
        Some("waiting") => (BotRunState::NeedsInput, "waiting"),
        Some("success") => (BotRunState::Done, "done"),
        Some("error") => (BotRunState::Error, "error"),
        Some(_) => (BotRunState::Idle, "idle"),
    };
    BotEvent::StatusChanged {
        backend,
        bot_id: work
            .conversation_id
            .clone()
            .unwrap_or_else(|| work.bot_id.clone()),
        state,
        summary: token.to_owned(),
        title: work.title.clone(),
        task: work.task.as_ref().map(|text| compact_bubble_text(text, 72)),
        progress: work.steps.clone(),
    }
}

fn default_backend() -> BackendId {
    BackendId::parse("driver").unwrap_or(BackendId::Dsh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn work(value: serde_json::Value) -> WorkStatusRequest {
        let parsed = crate::driver::protocol::parse_line(&value.to_string()).expect("parse");
        match parsed.request {
            crate::driver::protocol::Request::WorkStatus(work) => work,
            other => panic!("expected work_status, got {}", other.op()),
        }
    }

    #[test]
    fn work_status_maps_every_state_onto_the_existing_event_fields() {
        let cases = [
            (
                json!({ "v": 1, "type": "work_status", "state": "thinking" }),
                BotRunState::Working,
                "thinking",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "working" }),
                BotRunState::Working,
                "working",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "result" }),
                BotRunState::Working,
                "subagent_completed",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "waiting" }),
                BotRunState::NeedsInput,
                "waiting",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "success" }),
                BotRunState::Done,
                "done",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "error" }),
                BotRunState::Error,
                "error",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": null }),
                BotRunState::Idle,
                "idle",
            ),
        ];
        for (frame, expected_state, expected_summary) in cases {
            let event = work_event(&work(frame.clone()));
            let BotEvent::StatusChanged {
                state,
                summary,
                title,
                ..
            } = event
            else {
                panic!("expected status change");
            };
            assert_eq!(state, expected_state, "frame {frame}");
            assert_eq!(summary, expected_summary, "frame {frame}");
            assert_eq!(title, None, "frame {frame}");
        }
    }

    #[test]
    fn work_status_carries_task_and_metadata_without_touching_the_event_contract() {
        let request = work(json!({
            "v": 1,
            "type": "work_status",
            "state": "working",
            "task": "翻翻 README",
            "backend": "alma",
            "bot_id": "helper",
            "conversation_id": "thread-1",
        }));
        let BotEvent::StatusChanged {
            backend,
            bot_id,
            summary,
            title,
            task,
            ..
        } = work_event(&request)
        else {
            panic!("expected status change");
        };
        assert_eq!(backend, BackendId::Alma);
        assert_eq!(bot_id, "thread-1");
        assert_eq!(summary, "working");
        assert_eq!(title, None);
        assert_eq!(task.as_deref(), Some("翻翻 README"));

        let default = work(json!({ "v": 1, "type": "work_status", "state": "working" }));
        let BotEvent::StatusChanged {
            backend, bot_id, ..
        } = work_event(&default)
        else {
            panic!("expected status change");
        };
        assert_eq!(backend.as_str(), "driver");
        assert_eq!(bot_id, "driver");
    }
}

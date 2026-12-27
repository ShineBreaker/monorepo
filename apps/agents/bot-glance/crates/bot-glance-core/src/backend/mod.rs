//! 多后端领域契约：后端标识、能力、探测、插件状态、Bot 档案、事件与三个适配器 Trait。
//!
//! 本模块不依赖任何 GUI/终端/网络实现；各后端适配器（DSH/DS-Bot、Alma、后续 MiniMax）
//! 在实现这些 Trait 时保持外部输入只校验一次，内部传递已定型的类型。

use async_channel::Receiver;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::future::Future;

pub mod alma;
pub mod dsh;
pub mod manager;

/// 支持的后端标识。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackendId {
    Dsh,
    Alma,
}

impl BackendId {
    /// 稳定的字符串标识（配置、日志与序列化共用）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dsh => "dsh",
            Self::Alma => "alma",
        }
    }
}

impl fmt::Display for BackendId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 后端能力集合；UI 只按能力开关功能，不按后端名做特例分支。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackendCapabilities {
    pub multi_bot: bool,
    pub streaming: bool,
    pub approvals: bool,
    pub questions: bool,
    pub workspace_mode: bool,
    pub webview_host: bool,
    pub pet_control_tool: bool,
}

/// 零配置探测结果。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BackendDetection {
    NotInstalled,
    Stopped,
    NeedsAuth,
    Ready { bots_count: usize },
}

/// 内嵌/后端插件的当前状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    NotInstalled,
    InstalledDisabled,
    Active,
    Outdated,
}

/// 单个 Bot 的运行状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotRunState {
    Idle,
    Working,
    NeedsInput,
    Done,
    Error,
}

/// 后端暴露的统一 Bot 档案。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotProfile {
    pub backend: BackendId,
    pub bot_id: String,
    pub name: String,
    pub slug: String,
    pub avatar: Option<String>,
    pub color: Option<String>,
    pub state: BotRunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// 流式增量类型。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Text,
    Thinking,
    ToolProgress,
}

/// 需要用户处理的操作。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PendingAction {
    Approval {
        id: String,
        title: String,
        detail: String,
    },
    Question {
        id: String,
        prompt: String,
        choices: Vec<String>,
    },
}

impl PendingAction {
    /// 动作标识；响应时回传给对应后端。
    pub fn id(&self) -> &str {
        match self {
            Self::Approval { id, .. } | Self::Question { id, .. } => id,
        }
    }
}

/// 调用方对 [`PendingAction`] 的回答。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActionResponse {
    Approve,
    Reject { reason: Option<String> },
    Text(String),
    Choice { index: usize },
}

/// 后端插件可请求的桌宠动作。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PetAction {
    Emote { name: String },
    Say { text: String },
    Remind { text: String, after_secs: u64 },
}

/// 后端推给本体的统一事件。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BotEvent {
    StatusChanged {
        backend: BackendId,
        bot_id: String,
        state: BotRunState,
        summary: String,
    },
    StreamDelta {
        run_id: String,
        kind: StreamKind,
        chunk: String,
    },
    ActionRequired(PendingAction),
    PetDirective(PetAction),
}

/// 经后端事件流消费的接收端。
pub type BotEventStream = Receiver<BotEvent>;

/// 消息附件：本机文件名与路径。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub path: String,
}

/// 历史消息角色。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
    System,
}

/// 历史消息条目。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HistoryMessage {
    pub id: String,
    pub role: MessageRole,
    pub text: String,
    pub timestamp_ms: u64,
}

/// 一页历史记录。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub messages: Vec<HistoryMessage>,
    pub next_cursor: Option<String>,
}

/// 后端适配器调用失败的原因；失败保留现场，不吞成空成功。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackendError {
    NotInstalled,
    NotReady,
    PluginInstallFailed(String),
    Unavailable(String),
    InvalidInput(String),
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => formatter.write_str("backend is not installed"),
            Self::NotReady => formatter.write_str("backend is not ready"),
            Self::PluginInstallFailed(detail) => {
                write!(formatter, "plugin install failed: {detail}")
            }
            Self::Unavailable(detail) => write!(formatter, "backend unavailable: {detail}"),
            Self::InvalidInput(detail) => write!(formatter, "invalid input: {detail}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// 后端元数据、能力与零配置探测。
pub trait BackendAdapter: Send + Sync {
    fn id(&self) -> BackendId;
    fn display_name(&self) -> &str;
    fn capabilities(&self) -> BackendCapabilities;
    fn detect(&self) -> BackendDetection;
}

/// 后端插件的一键启停与安装状态。
pub trait PluginInstaller: Send + Sync {
    fn plugin_state(&self) -> PluginState;
    fn enable_backend(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn disable_backend(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn uninstall_plugin(&self) -> impl Future<Output = Result<(), BackendError>> + Send;
}

/// 统一 Bot 操作与实时事件流。
pub trait BotClient: Send + Sync {
    fn list_bots(&self) -> impl Future<Output = Result<Vec<BotProfile>, BackendError>> + Send;
    fn send_message(
        &self,
        target_bot: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn fetch_history(
        &self,
        target_bot: &str,
        cursor: Option<&str>,
    ) -> impl Future<Output = Result<HistoryPage, BackendError>> + Send;
    fn respond_action(
        &self,
        action_id: &str,
        answer: ActionResponse,
    ) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn cancel_run(&self, run_id: &str) -> impl Future<Output = Result<(), BackendError>> + Send;
    fn subscribe(&self) -> impl Future<Output = Result<BotEventStream, BackendError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn dsh_capabilities() -> BackendCapabilities {
        BackendCapabilities {
            multi_bot: true,
            streaming: true,
            approvals: true,
            questions: true,
            workspace_mode: true,
            webview_host: true,
            pet_control_tool: false,
        }
    }

    struct MockBackend {
        detection: BackendDetection,
        plugin_state: Mutex<PluginState>,
    }

    impl BackendAdapter for MockBackend {
        fn id(&self) -> BackendId {
            BackendId::Alma
        }

        fn display_name(&self) -> &str {
            "Alma"
        }

        fn capabilities(&self) -> BackendCapabilities {
            BackendCapabilities {
                multi_bot: true,
                streaming: true,
                approvals: false,
                questions: false,
                workspace_mode: false,
                webview_host: false,
                pet_control_tool: true,
            }
        }

        fn detect(&self) -> BackendDetection {
            self.detection.clone()
        }
    }

    impl PluginInstaller for MockBackend {
        fn plugin_state(&self) -> PluginState {
            *self.plugin_state.lock().expect("plugin state lock")
        }

        async fn enable_backend(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            match *state {
                PluginState::NotInstalled => Err(BackendError::PluginInstallFailed(
                    "no bundled plugin".to_string(),
                )),
                PluginState::InstalledDisabled | PluginState::Outdated => {
                    *state = PluginState::Active;
                    Ok(())
                }
                // 幂等：已经 Active 时再次启用不报错、不改变状态。
                PluginState::Active => Ok(()),
            }
        }

        async fn disable_backend(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            if *state == PluginState::Active {
                *state = PluginState::InstalledDisabled;
            }
            Ok(())
        }

        async fn uninstall_plugin(&self) -> Result<(), BackendError> {
            let mut state = self.plugin_state.lock().expect("plugin state lock");
            *state = PluginState::NotInstalled;
            Ok(())
        }
    }

    struct MockBotClient {
        bots: Vec<BotProfile>,
    }

    impl BotClient for MockBotClient {
        fn list_bots(&self) -> impl Future<Output = Result<Vec<BotProfile>, BackendError>> + Send {
            let bots = self.bots.clone();
            async move { Ok(bots) }
        }

        fn send_message(
            &self,
            target_bot: &str,
            text: &str,
            attachments: &[Attachment],
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let valid = !target_bot.is_empty() && (!text.is_empty() || !attachments.is_empty());
            async move {
                if valid {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput(
                        "target_bot and message payload are required".to_string(),
                    ))
                }
            }
        }

        fn fetch_history(
            &self,
            _target_bot: &str,
            cursor: Option<&str>,
        ) -> impl Future<Output = Result<HistoryPage, BackendError>> + Send {
            let cursor = cursor.map(str::to_owned);
            async move {
                Ok(HistoryPage {
                    messages: Vec::new(),
                    next_cursor: cursor,
                })
            }
        }

        fn respond_action(
            &self,
            action_id: &str,
            _answer: ActionResponse,
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let accepted = !action_id.is_empty();
            async move {
                if accepted {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput("missing action id".to_string()))
                }
            }
        }

        fn cancel_run(
            &self,
            run_id: &str,
        ) -> impl Future<Output = Result<(), BackendError>> + Send {
            let accepted = !run_id.is_empty();
            async move {
                if accepted {
                    Ok(())
                } else {
                    Err(BackendError::InvalidInput("missing run id".to_string()))
                }
            }
        }

        async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
            let (sender, receiver) = async_channel::unbounded();
            let event = BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "main".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
            };
            let _ = sender.try_send(event);
            drop(sender);
            Ok(receiver)
        }
    }

    #[test]
    fn backend_ids_serialize_to_stable_kebab_case() {
        assert_eq!(serde_json::to_string(&BackendId::Dsh).unwrap(), "\"dsh\"");
        assert_eq!(serde_json::to_string(&BackendId::Alma).unwrap(), "\"alma\"");
        assert_eq!(BackendId::Dsh.as_str(), "dsh");
        assert_eq!(BackendId::Alma.as_str(), "alma");
        assert_eq!(BackendId::Dsh.to_string(), "dsh");
    }

    #[test]
    fn detection_and_plugin_state_round_trip_through_json() {
        let cases = [
            BackendDetection::NotInstalled,
            BackendDetection::Stopped,
            BackendDetection::NeedsAuth,
            BackendDetection::Ready { bots_count: 3 },
        ];
        for case in cases {
            let encoded = serde_json::to_string(&case).expect("serialize detection");
            let decoded: BackendDetection =
                serde_json::from_str(&encoded).expect("deserialize detection");
            assert_eq!(decoded, case);
        }
        let ready: BackendDetection =
            serde_json::from_str(r#"{"state":"ready","bots_count":2}"#).unwrap();
        assert_eq!(ready, BackendDetection::Ready { bots_count: 2 });

        for state in [
            PluginState::NotInstalled,
            PluginState::InstalledDisabled,
            PluginState::Active,
            PluginState::Outdated,
        ] {
            let encoded = serde_json::to_string(&state).expect("serialize plugin state");
            let decoded: PluginState = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, state);
        }
    }

    #[test]
    fn bot_profile_and_events_round_trip() {
        let profile = BotProfile {
            backend: BackendId::Dsh,
            bot_id: "main".to_string(),
            name: "Cindy".to_string(),
            slug: "cindy".to_string(),
            avatar: Some("https://example.test/avatar.png".to_string()),
            color: Some("#4f8cc9".to_string()),
            state: BotRunState::Idle,
            dm_thread_id: None,
            status: None,
        };
        let decoded: BotProfile =
            serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
        assert_eq!(decoded, profile);

        let events = [
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "main".to_string(),
                state: BotRunState::NeedsInput,
                summary: "waiting for approval".to_string(),
            },
            BotEvent::StreamDelta {
                run_id: "run-1".to_string(),
                kind: StreamKind::Thinking,
                chunk: "分析中".to_string(),
            },
            BotEvent::ActionRequired(PendingAction::Approval {
                id: "action-1".to_string(),
                title: "运行命令".to_string(),
                detail: "ls -la".to_string(),
            }),
            BotEvent::ActionRequired(PendingAction::Question {
                id: "action-2".to_string(),
                prompt: "选哪一个？".to_string(),
                choices: vec!["A".to_string(), "B".to_string()],
            }),
            BotEvent::PetDirective(PetAction::Remind {
                text: "休息一下".to_string(),
                after_secs: 1800,
            }),
        ];
        for event in events {
            let encoded = serde_json::to_string(&event).unwrap();
            let decoded: BotEvent = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, event);
        }
        let pending = PendingAction::Question {
            id: "action-2".to_string(),
            prompt: String::new(),
            choices: Vec::new(),
        };
        assert_eq!(pending.id(), "action-2");
    }

    #[tokio::test]
    async fn backend_adapter_and_installer_follow_contract() {
        let backend = MockBackend {
            detection: BackendDetection::Ready { bots_count: 2 },
            plugin_state: Mutex::new(PluginState::InstalledDisabled),
        };
        assert_eq!(backend.id(), BackendId::Alma);
        assert_eq!(backend.display_name(), "Alma");
        assert_eq!(backend.detect(), BackendDetection::Ready { bots_count: 2 });
        assert!(!backend.capabilities().webview_host);
        assert!(backend.capabilities().pet_control_tool);
        assert_ne!(backend.capabilities(), dsh_capabilities());

        assert_eq!(backend.plugin_state(), PluginState::InstalledDisabled);
        backend.enable_backend().await.expect("enable succeeds");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        backend
            .enable_backend()
            .await
            .expect("enable is idempotent");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        backend.disable_backend().await.expect("disable succeeds");
        assert_eq!(backend.plugin_state(), PluginState::InstalledDisabled);
        backend
            .uninstall_plugin()
            .await
            .expect("uninstall succeeds");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);
        let error = backend
            .enable_backend()
            .await
            .expect_err("not installed cannot enable");
        assert_eq!(
            error,
            BackendError::PluginInstallFailed("no bundled plugin".to_string())
        );
        assert!(error.to_string().contains("plugin install failed"));
    }

    #[tokio::test]
    async fn bot_client_lists_bots_and_streams_events() {
        let profile = BotProfile {
            backend: BackendId::Alma,
            bot_id: "main".to_string(),
            name: "Alma".to_string(),
            slug: "alma".to_string(),
            avatar: None,
            color: None,
            state: BotRunState::Idle,
            dm_thread_id: None,
            status: None,
        };
        let client = MockBotClient {
            bots: vec![profile.clone()],
        };
        let bots = client.list_bots().await.expect("list bots");
        assert_eq!(bots, vec![profile]);
        client
            .send_message("main", "你好", &[])
            .await
            .expect("send message");
        let attachment = Attachment {
            name: "note.txt".to_string(),
            path: "/tmp/note.txt".to_string(),
        };
        client
            .send_message("main", "", &[attachment])
            .await
            .expect("attachment-only message");
        let error = client
            .send_message("", "hi", &[])
            .await
            .expect_err("empty target rejected");
        assert_eq!(
            error,
            BackendError::InvalidInput("target_bot and message payload are required".to_string())
        );
        let page = client.fetch_history("main", Some("next")).await.unwrap();
        assert_eq!(page.next_cursor.as_deref(), Some("next"));
        client
            .respond_action("action-1", ActionResponse::Approve)
            .await
            .expect("respond action");
        client.cancel_run("run-1").await.expect("cancel run");
        let stream = client.subscribe().await.expect("subscribe");
        let event = stream.recv().await.expect("event available");
        assert_eq!(
            event,
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "main".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
            }
        );
    }
}

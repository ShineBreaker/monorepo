//! 原生 DSH 工作区模式后台桥：连接 `dsh web`、维持 mux 流并执行原生 RPC。

use super::error::{SecretRedactor, UiError};
use super::native::{ModelChoice, NativeCommand, NativeConnectPhase, NativeEvent};
use crate::dsh_client::{self, ConnectError, DshClient, NativeMuxCommand, NativeMuxEvent};
use crate::i18n::LocalizedMessage;
use async_channel::{Receiver, Sender};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

static PROMPT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub struct NativeBridgeHandle {
    commands: Sender<NativeCommand>,
    events: Receiver<NativeEvent>,
    _thread: Option<std::thread::JoinHandle<()>>,
}

impl NativeBridgeHandle {
    pub fn commands(&self) -> Sender<NativeCommand> {
        self.commands.clone()
    }

    pub fn try_recv_event(&self) -> Option<NativeEvent> {
        self.events.try_recv().ok()
    }

    pub fn shutdown(&self) {
        let _ = self.commands.try_send(NativeCommand::Shutdown);
    }
}

impl Drop for NativeBridgeHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 独立线程启动 Tokio current-thread runtime 并运行原生模式桥。
pub fn spawn(configured_base: Url, redactor: SecretRedactor) -> NativeBridgeHandle {
    let (command_tx, command_rx) = async_channel::unbounded();
    let (event_tx, event_rx) = async_channel::unbounded();
    let panic_tx = event_tx.clone();
    let _ = std::thread::Builder::new()
        .name("tui-native-bridge".to_owned())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(_) => {
                        let _ = panic_tx.try_send(NativeEvent::Connection {
                            phase: NativeConnectPhase::Failed(UiError::Localized(
                                LocalizedMessage::new("tui.native.error.bridge"),
                            )),
                            base_url: None,
                        });
                        return;
                    }
                };
                runtime.block_on(native_main(configured_base, command_rx, event_tx, redactor));
            }));
            if outcome.is_err() {
                let _ = panic_tx.try_send(NativeEvent::Connection {
                    phase: NativeConnectPhase::Failed(UiError::Localized(LocalizedMessage::new(
                        "tui.native.error.bridge",
                    ))),
                    base_url: None,
                });
            }
        });
    NativeBridgeHandle {
        commands: command_tx,
        events: event_rx,
        _thread: None,
    }
}

fn map_connect_error(error: &ConnectError, redactor: &SecretRedactor) -> UiError {
    match error {
        ConnectError::Credentials(_) | ConnectError::Unauthorized => {
            UiError::Localized(LocalizedMessage::new("tui.native.error.credentials"))
        }
        ConnectError::Forbidden => {
            UiError::Localized(LocalizedMessage::new("tui.native.error.forbidden"))
        }
        ConnectError::Unreachable | ConnectError::Disconnected => {
            UiError::Network(redactor.redact(&error.to_string()))
        }
        ConnectError::Protocol(_) => UiError::Protocol(redactor.redact(&error.to_string())),
        ConnectError::Rejected { code, message } => UiError::Api {
            status: None,
            code: Some(code.clone()),
            message: Some(redactor.redact(message)),
        },
        ConnectError::Diagnostic(detail) => UiError::Network(redactor.redact(detail)),
    }
}

fn next_prompt_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let seq = PROMPT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("tui-{nanos:x}-{seq:x}")
}

async fn send_initial_loads(
    client: &DshClient,
    events: &Sender<NativeEvent>,
    redactor: &SecretRedactor,
) {
    let catalog = client.rpc::<Value>("models/catalog", json!({})).await;
    let _ = events
        .send(NativeEvent::Catalog {
            result: catalog.map_err(|error| map_connect_error(&error, redactor)),
        })
        .await;
    let sessions = client
        .rpc::<Value>("session/list", json!({ "_request": {} }))
        .await;
    let _ = events
        .send(NativeEvent::Sessions {
            result: sessions.map_err(|error| map_connect_error(&error, redactor)),
        })
        .await;
}

enum ConnectedExit {
    Shutdown,
    Disconnected(ConnectError),
}

async fn connected_loop(
    client: DshClient,
    events: &Sender<NativeEvent>,
    commands: &Receiver<NativeCommand>,
    redactor: &SecretRedactor,
) -> ConnectedExit {
    let (mux_command_tx, mux_command_rx) = async_channel::unbounded::<NativeMuxCommand>();
    let (mux_event_tx, mux_event_rx) = async_channel::unbounded::<NativeMuxEvent>();
    let mux_client = client.clone();
    let mut mux_task = tokio::spawn(async move {
        mux_client
            .run_native_mux(&mux_event_tx, &mux_command_rx)
            .await
    });

    loop {
        tokio::select! {
            event = mux_event_rx.recv() => match event {
                Ok(event) => {
                    let native_event = match event {
                        NativeMuxEvent::Events(frame) => NativeEvent::EventsFrame { frame },
                        NativeMuxEvent::Workspace(frame) => NativeEvent::WorkspaceFrame { frame },
                        NativeMuxEvent::Follow { session_id, value } => NativeEvent::FollowFrame { session_id, frame: value },
                        NativeMuxEvent::FollowEnded { session_id, error } => NativeEvent::FollowEnded {
                            session_id,
                            error: error.map(|text| UiError::Network(redactor.redact(&text))),
                        },
                    };
                    if events.send(native_event).await.is_err() {
                        return ConnectedExit::Shutdown;
                    }
                }
                Err(_) => return ConnectedExit::Disconnected(ConnectError::Disconnected),
            },
            command = commands.recv() => match command {
                Ok(NativeCommand::Shutdown) | Err(_) => {
                    let _ = mux_command_tx.send(NativeMuxCommand::CloseFollow).await;
                    return ConnectedExit::Shutdown;
                }
                Ok(NativeCommand::SearchSessions { request_id, query }) => {
                    let client = client.clone();
                    let events = events.clone();
                    let redactor = redactor.clone();
                    tokio::spawn(async move {
                        let result = client
                            .rpc::<Value>("session/search", json!({ "request": { "query": query } }))
                            .await;
                        let _ = events
                            .send(NativeEvent::SessionsSearched {
                                request_id,
                                query,
                                result: result.map_err(|error| map_connect_error(&error, &redactor)),
                            })
                            .await;
                    });
                }
                Ok(command) => {
                    handle_command(&client, &mux_command_tx, command, events, redactor).await;
                }
            },
            outcome = &mut mux_task => {
                let error = match outcome {
                    Ok(Ok(())) => ConnectError::Disconnected,
                    Ok(Err(error)) => error,
                    Err(_) => ConnectError::Disconnected,
                };
                return ConnectedExit::Disconnected(error);
            }
        }
    }
}

async fn handle_command(
    client: &DshClient,
    mux_commands: &Sender<NativeMuxCommand>,
    command: NativeCommand,
    events: &Sender<NativeEvent>,
    redactor: &SecretRedactor,
) {
    match command {
        NativeCommand::Shutdown | NativeCommand::Retry => {}
        NativeCommand::RefreshCatalog => {
            let result = client.rpc::<Value>("models/catalog", json!({})).await;
            let _ = events
                .send(NativeEvent::Catalog {
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::RefreshSessions => {
            let result = client
                .rpc::<Value>("session/list", json!({ "_request": {} }))
                .await;
            let _ = events
                .send(NativeEvent::Sessions {
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::WorkspaceCreate { request_id, path } => {
            let result = client
                .rpc::<Value>("workspace/create", json!({ "request": { "path": path } }))
                .await;
            let created = result.is_ok();
            let _ = events
                .send(NativeEvent::WorkspaceCreated {
                    request_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
            if created {
                if let Ok(sessions) = client
                    .rpc::<Value>("session/list", json!({ "_request": {} }))
                    .await
                {
                    let _ = events
                        .send(NativeEvent::Sessions {
                            result: Ok(sessions),
                        })
                        .await;
                }
            }
        }
        NativeCommand::OpenFollow { session_id } => {
            if mux_commands
                .send(NativeMuxCommand::OpenFollow {
                    session_id: session_id.clone(),
                })
                .await
                .is_err()
            {
                let _ = events
                    .send(NativeEvent::FollowEnded {
                        session_id,
                        error: Some(UiError::Localized(LocalizedMessage::new(
                            "tui.native.error.bridge",
                        ))),
                    })
                    .await;
            }
        }
        NativeCommand::CloseFollow => {
            let _ = mux_commands.send(NativeMuxCommand::CloseFollow).await;
        }
        NativeCommand::CreateAndPrompt {
            request_id,
            workspace_id,
            cwd,
            model,
            text,
        } => {
            let result = create_and_prompt(client, workspace_id, cwd, model, text).await;
            match result {
                Ok(session_id) => {
                    let _ = events
                        .send(NativeEvent::PromptStarted {
                            request_id,
                            session_id,
                        })
                        .await;
                }
                Err(error) => {
                    let _ = events
                        .send(NativeEvent::PromptFailed {
                            request_id,
                            error: map_connect_error(&error, redactor),
                        })
                        .await;
                }
            }
        }
        NativeCommand::Prompt {
            request_id,
            session_id,
            text,
        } => {
            let result = client
                .rpc::<Value>(
                    "session/prompt",
                    json!({
                        "request": {
                            "requestId": next_prompt_id(),
                            "sessionId": session_id,
                            "mode": "queue",
                            "content": [{ "type": "text", "text": text }]
                        }
                    }),
                )
                .await;
            match result {
                Ok(_) => {
                    let _ = events
                        .send(NativeEvent::PromptStarted {
                            request_id,
                            session_id,
                        })
                        .await;
                }
                Err(error) => {
                    let _ = events
                        .send(NativeEvent::PromptFailed {
                            request_id,
                            error: map_connect_error(&error, redactor),
                        })
                        .await;
                }
            }
        }
        NativeCommand::SelectModel {
            request_id,
            session_id,
            choice,
        } => {
            let mut request = choice.selection_json();
            if let Some(object) = request.as_object_mut() {
                object.insert("sessionId".to_owned(), json!(session_id));
            }
            let result = client
                .rpc::<Value>("session/selectModel", json!({ "request": request }))
                .await;
            let _ = events
                .send(NativeEvent::ModelSelected {
                    request_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::RenameSession {
            request_id,
            session_id,
            title,
        } => {
            let result = client
                .rpc::<Value>(
                    "session/rename",
                    json!({ "request": { "sessionId": session_id, "title": title } }),
                )
                .await;
            let _ = events
                .send(NativeEvent::SessionRenamed {
                    request_id,
                    session_id,
                    title,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::ForkSession {
            request_id,
            session_id,
        } => {
            let result = client
                .rpc::<Value>(
                    "session/fork",
                    json!({ "request": { "sessionId": session_id } }),
                )
                .await;
            let _ = events
                .send(NativeEvent::SessionForked {
                    request_id,
                    source_id: session_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::ArchiveSession {
            request_id,
            session_id,
        } => {
            let result = client
                .rpc::<Value>(
                    "workspace/archiveSession",
                    json!({ "request": { "sessionId": session_id, "stopActivity": true } }),
                )
                .await;
            let _ = events
                .send(NativeEvent::SessionArchived {
                    request_id,
                    session_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::PinSession {
            request_id,
            session_id,
            pinned,
        } => {
            let method = if pinned {
                "workspace/pinSession"
            } else {
                "workspace/unpinSession"
            };
            let result = client
                .rpc::<Value>(method, json!({ "request": { "sessionId": session_id } }))
                .await;
            let _ = events
                .send(NativeEvent::SessionPinned {
                    request_id,
                    session_id,
                    pinned,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::SearchSessions { .. } => {}
        NativeCommand::CancelSession {
            request_id,
            session_id,
        } => {
            let result = client
                .rpc::<Value>(
                    "session/cancel",
                    json!({ "request": { "sessionId": session_id } }),
                )
                .await;
            let _ = events
                .send(NativeEvent::OperationSettled {
                    request_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::LoadPage {
            session_id,
            before_seq,
            max_messages,
        } => {
            let result = client
                .rpc::<Value>(
                    "session/page",
                    json!({
                        "request": {
                            "address": { "kind": "session", "sessionId": session_id },
                            "beforeSeq": before_seq,
                            "maxMessages": max_messages
                        }
                    }),
                )
                .await;
            let _ = events
                .send(NativeEvent::PageLoaded {
                    session_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::ListCommands {
            request_id,
            session_id,
        } => {
            let result = client
                .rpc::<Value>("commands/list", json!({ "agentId": session_id }))
                .await;
            let _ = events
                .send(NativeEvent::CommandsLoaded {
                    request_id,
                    session_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::ExecuteCommand {
            request_id,
            session_id,
            line,
        } => {
            let result = client
                .rpc::<Value>(
                    "commands/execute",
                    json!({
                        "agentId": session_id,
                        "line": line,
                        "submittedAttachments": []
                    }),
                )
                .await;
            let _ = events
                .send(NativeEvent::CommandFinished {
                    request_id,
                    session_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::AnswerEvents {
            request_id,
            client_id,
            event_id,
            outcome,
        } => {
            let result = client.events_result(&client_id, &event_id, outcome).await;
            let _ = events
                .send(NativeEvent::OperationSettled {
                    request_id,
                    result: result
                        .map(|_| Value::Null)
                        .map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
        NativeCommand::AnswerQuestionRpc {
            request_id,
            agent_id,
            call_id,
            answer,
        } => {
            let result = client
                .rpc::<Value>(
                    "userQuestions/answer",
                    json!({
                        "agentId": agent_id,
                        "callId": call_id,
                        "answer": answer
                    }),
                )
                .await;
            let _ = events
                .send(NativeEvent::OperationSettled {
                    request_id,
                    result: result.map_err(|error| map_connect_error(&error, redactor)),
                })
                .await;
        }
    }
}

async fn create_and_prompt(
    client: &DshClient,
    workspace_id: Option<String>,
    cwd: String,
    model: Option<ModelChoice>,
    text: String,
) -> Result<String, ConnectError> {
    let mut request = serde_json::Map::new();
    if let Some(workspace_id) = workspace_id.filter(|id| !id.is_empty()) {
        request.insert("workspaceId".to_owned(), json!(workspace_id));
    } else if !cwd.is_empty() {
        request.insert("cwd".to_owned(), json!(cwd));
    }
    let created: Value = client
        .rpc(
            "session/create",
            json!({ "request": Value::Object(request) }),
        )
        .await?;
    let session_id = created
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            ConnectError::Protocol(dsh_client::ProtocolDetail::UnexpectedValue {
                endpoint: "session/create".to_owned(),
            })
        })?;
    if let Some(choice) = model {
        let mut selection = choice.selection_json();
        if let Some(object) = selection.as_object_mut() {
            object.insert("sessionId".to_owned(), json!(session_id));
        }
        client
            .rpc::<Value>("session/selectModel", json!({ "request": selection }))
            .await?;
    }
    client
        .rpc::<Value>(
            "session/prompt",
            json!({
                "request": {
                    "requestId": next_prompt_id(),
                    "sessionId": session_id,
                    "mode": "queue",
                    "content": [{ "type": "text", "text": text }]
                }
            }),
        )
        .await?;
    Ok(session_id)
}

async fn wait_for_retry(commands: &Receiver<NativeCommand>) -> bool {
    loop {
        match commands.recv().await {
            Ok(NativeCommand::Retry) => return true,
            Ok(NativeCommand::Shutdown) | Err(_) => return false,
            Ok(_) => {}
        }
    }
}

async fn native_main(
    configured_base: Url,
    commands: Receiver<NativeCommand>,
    events: Sender<NativeEvent>,
    redactor: SecretRedactor,
) {
    let mut attempt = 0u32;
    loop {
        let _ = events
            .send(NativeEvent::Connection {
                phase: NativeConnectPhase::Connecting { attempt },
                base_url: None,
            })
            .await;
        match dsh_client::connect_for_tui(configured_base.clone()).await {
            Err(error) => {
                let ui_error = map_connect_error(&error, &redactor);
                let _ = events
                    .send(NativeEvent::Connection {
                        phase: NativeConnectPhase::Failed(ui_error),
                        base_url: None,
                    })
                    .await;
                if !wait_for_retry(&commands).await {
                    return;
                }
                attempt = attempt.saturating_add(1);
            }
            Ok(client) => {
                let base_url = client.base().as_str().trim_end_matches('/').to_owned();
                let _ = events
                    .send(NativeEvent::Connection {
                        phase: NativeConnectPhase::Connected,
                        base_url: Some(base_url),
                    })
                    .await;
                send_initial_loads(&client, &events, &redactor).await;
                match connected_loop(client, &events, &commands, &redactor).await {
                    ConnectedExit::Shutdown => return,
                    ConnectedExit::Disconnected(error) => {
                        let _ = events
                            .send(NativeEvent::Connection {
                                phase: NativeConnectPhase::Failed(map_connect_error(
                                    &error, &redactor,
                                )),
                                base_url: None,
                            })
                            .await;
                        if !wait_for_retry(&commands).await {
                            return;
                        }
                        attempt = attempt.saturating_add(1);
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::native::{NativeEvent, NativeState};
    use std::path::PathBuf;

    #[test]
    fn prompt_request_id_is_unique_and_prefixed() {
        let first = next_prompt_id();
        let second = next_prompt_id();
        assert_ne!(first, second);
        assert!(first.starts_with("tui-"));
    }

    #[test]
    fn connect_errors_map_to_stable_ui_errors_without_leaking_detail() {
        let redactor = SecretRedactor::new(Some("secret-token".to_owned()));
        for error in [
            ConnectError::Unauthorized,
            ConnectError::Forbidden,
            ConnectError::Unreachable,
            ConnectError::Disconnected,
            ConnectError::Rejected {
                code: "session/agent-busy".to_owned(),
                message: "secret-token busy".to_owned(),
            },
        ] {
            let mapped = map_connect_error(&error, &redactor);
            let rendered = format!(
                "{} {}",
                mapped.render_title(crate::i18n::Locale::ZhCn),
                mapped
                    .render_detail(crate::i18n::Locale::ZhCn, &redactor)
                    .unwrap_or_default()
            );
            assert!(!rendered.contains("secret-token"));
            assert!(!rendered.is_empty());
        }
        let mut state = NativeState::new(PathBuf::from("/tmp"), false, SecretRedactor::none());
        state.on_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Failed(map_connect_error(
                &ConnectError::Unauthorized,
                &redactor,
            )),
            base_url: None,
        });
        assert!(matches!(
            state.connection,
            super::super::native::NativeConnection::Failed(_)
        ));
    }
}

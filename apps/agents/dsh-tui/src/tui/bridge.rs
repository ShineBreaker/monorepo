//! TUI 后台桥线程：Tokio current-thread runtime + reqwest 客户端，负责 DS-Bot API 调用与 SSE。

use crate::ds_bot::{
    self, BotSummary, DsBotApiError, DsBotEndpoint, DsBotHealth, HistoryCursor, HistoryResponse,
    RespondAnswer, RunEvent, RunStatus, RunView, SseDecoder,
};
use async_channel::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CATALOG_RETRY_ATTEMPTS: u32 = 3;
pub const CATALOG_RETRY_DELAYS_MS: [u64; 3] = [1000, 2000, 4000];
pub const RESUME_ATTEMPTS: u32 = 3;
pub const RESUME_DELAYS_MS: [u64; 3] = [300, 800, 1500];
/// 服务端每页最多取 60 个 event 再按 `limit` 对展开后的 items 做 `slice(-cap)`；客户端用最大 cap
/// 200，避免同一事件展开成多条（多 text block / view / post）时最旧条目被服务端裁掉而永久跳过。
pub const HISTORY_PAGE_LIMIT: u32 = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionPhase {
    Connecting {
        attempt: u32,
    },
    Connected,
    Retrying {
        attempt: u32,
        max: u32,
        delay_ms: u64,
    },
    Failed {
        error: DsBotApiError,
    },
}

#[derive(Clone, Debug)]
pub enum BridgeCommand {
    RefreshCatalog {
        request_id: u64,
    },
    LoadHistory {
        epoch: u64,
        bot_id: String,
        cursor: Option<HistoryCursor>,
        limit: u32,
    },
    SendMessage {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        text: String,
    },
    ResumeRun {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        last_event_id: Option<String>,
    },
    Respond {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        action_id: String,
        answer: RespondAnswer,
    },
    CancelRun {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
    },
    AbortStream {
        request_id: u64,
    },
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum BridgeEvent {
    /// `request_id` 标识该连接阶段属于哪次 catalog 刷新；`None` 表示 bridge 启动/线程级致命错误。
    Connection {
        request_id: Option<u64>,
        phase: ConnectionPhase,
    },
    CatalogLoaded {
        request_id: u64,
        bots: Vec<BotSummary>,
        health: Option<DsBotHealth>,
        error: Option<DsBotApiError>,
    },
    HistoryLoaded {
        epoch: u64,
        bot_id: String,
        requested_cursor: Option<HistoryCursor>,
        result: Result<HistoryResponse, DsBotApiError>,
    },
    StreamOpened {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        resumed: bool,
    },
    RunFrame {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        frame_id: Option<String>,
        event: RunEvent,
    },
    SendFailed {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        error: DsBotApiError,
    },
    StreamInterrupted {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: Option<String>,
        last_event_id: Option<String>,
        error: DsBotApiError,
        can_resume: bool,
    },
    StreamFinished {
        request_id: u64,
        epoch: u64,
        bot_id: String,
    },
    RespondFinished {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        action_id: String,
        result: Result<RunView, DsBotApiError>,
    },
    CancelFinished {
        request_id: u64,
        epoch: u64,
        bot_id: String,
        run_id: String,
        result: Result<RunView, DsBotApiError>,
    },
}

pub struct BridgeHandle {
    commands: Sender<BridgeCommand>,
    events: Receiver<BridgeEvent>,
    _thread: Option<std::thread::JoinHandle<()>>,
}

impl BridgeHandle {
    pub fn commands(&self) -> Sender<BridgeCommand> {
        self.commands.clone()
    }

    #[cfg(test)]
    pub fn events(&self) -> &Receiver<BridgeEvent> {
        &self.events
    }

    pub fn try_recv_event(&self) -> Option<BridgeEvent> {
        self.events.try_recv().ok()
    }

    pub fn shutdown(&self) {
        let _ = self.commands.try_send(BridgeCommand::Shutdown);
    }
}

impl Drop for BridgeHandle {
    fn drop(&mut self) {
        let _ = self.commands.try_send(BridgeCommand::Shutdown);
    }
}

/// 在独立线程启动 runtime + reqwest client 并运行命令分发。
pub fn spawn(endpoint: DsBotEndpoint) -> BridgeHandle {
    let (command_tx, command_rx) = async_channel::unbounded();
    let (event_tx, event_rx) = async_channel::unbounded();
    let thread_event_tx = event_tx.clone();
    let panic_tx = event_tx.clone();
    let spawn_result = std::thread::Builder::new()
        .name("tui-bridge".to_owned())
        .spawn(move || {
            let after_tx = panic_tx.clone();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = panic_tx.try_send(BridgeEvent::Connection {
                            request_id: None,
                            phase: ConnectionPhase::Failed {
                                error: DsBotApiError::Network(error.to_string()),
                            },
                        });
                        return;
                    }
                };
                runtime.block_on(bridge_main(endpoint, command_rx, thread_event_tx));
            }));
            if outcome.is_err() {
                let _ = after_tx.try_send(BridgeEvent::Connection {
                    request_id: None,
                    phase: ConnectionPhase::Failed {
                        error: DsBotApiError::Protocol("bridge-panicked".to_owned()),
                    },
                });
            }
        });
    let thread = match spawn_result {
        Ok(join) => Some(join),
        Err(error) => {
            let _ = event_tx.try_send(BridgeEvent::Connection {
                request_id: None,
                phase: ConnectionPhase::Failed {
                    error: DsBotApiError::Network(error.to_string()),
                },
            });
            None
        }
    };
    BridgeHandle {
        commands: command_tx,
        events: event_rx,
        _thread: thread,
    }
}

fn build_client() -> Result<reqwest::Client, DsBotApiError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .no_proxy()
        .user_agent(concat!("dsh-tui/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| DsBotApiError::Network(error.to_string()))
}

fn emit(event_tx: &Sender<BridgeEvent>, event: BridgeEvent) -> bool {
    !event_tx.is_closed() && event_tx.try_send(event).is_ok()
}

async fn bridge_main(
    endpoint: DsBotEndpoint,
    command_rx: Receiver<BridgeCommand>,
    event_tx: Sender<BridgeEvent>,
) {
    let http = match build_client() {
        Ok(http) => http,
        Err(error) => {
            let _ = emit(
                &event_tx,
                BridgeEvent::Connection {
                    request_id: None,
                    phase: ConnectionPhase::Failed { error },
                },
            );
            return;
        }
    };
    let stream_abort: Arc<Mutex<Option<tokio::task::AbortHandle>>> = Arc::new(Mutex::new(None));
    let mut catalog_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut background: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    while let Ok(command) = command_rx.recv().await {
        background.retain(|task| !task.is_finished());
        if event_tx.is_closed() {
            break;
        }
        match command {
            BridgeCommand::RefreshCatalog { request_id } => {
                if let Some(task) = catalog_task.take() {
                    task.abort();
                }
                let http = http.clone();
                let endpoint = endpoint.clone();
                let event_tx = event_tx.clone();
                catalog_task = Some(tokio::spawn(run_catalog(
                    http, endpoint, event_tx, request_id,
                )));
            }
            BridgeCommand::LoadHistory {
                epoch,
                bot_id,
                cursor,
                limit,
            } => {
                let http = http.clone();
                let endpoint = endpoint.clone();
                let event_tx = event_tx.clone();
                background.push(tokio::spawn(async move {
                    let requested_cursor = cursor.clone();
                    let result = ds_bot::fetch_history(
                        &http,
                        &endpoint,
                        &bot_id,
                        cursor.as_ref(),
                        Some(limit),
                    )
                    .await;
                    let _ = emit(
                        &event_tx,
                        BridgeEvent::HistoryLoaded {
                            epoch,
                            bot_id,
                            requested_cursor,
                            result,
                        },
                    );
                }));
            }
            BridgeCommand::SendMessage {
                request_id,
                epoch,
                bot_id,
                text,
            } => {
                abort_stream_task(&stream_abort);
                let ctx = StreamContext {
                    http: http.clone(),
                    endpoint: endpoint.clone(),
                    event_tx: event_tx.clone(),
                    request_id,
                    epoch,
                    bot_id,
                };
                install_stream_task(&stream_abort, tokio::spawn(run_send_stream(ctx, text)));
            }
            BridgeCommand::ResumeRun {
                request_id,
                epoch,
                bot_id,
                run_id,
                last_event_id,
            } => {
                abort_stream_task(&stream_abort);
                let ctx = StreamContext {
                    http: http.clone(),
                    endpoint: endpoint.clone(),
                    event_tx: event_tx.clone(),
                    request_id,
                    epoch,
                    bot_id,
                };
                install_stream_task(
                    &stream_abort,
                    tokio::spawn(run_resume_stream(ctx, run_id, last_event_id)),
                );
            }
            BridgeCommand::Respond {
                request_id,
                epoch,
                bot_id,
                run_id,
                action_id,
                answer,
            } => {
                let http = http.clone();
                let endpoint = endpoint.clone();
                let event_tx = event_tx.clone();
                background.push(tokio::spawn(async move {
                    let result =
                        ds_bot::respond_run(&http, &endpoint, &run_id, &action_id, answer).await;
                    let _ = emit(
                        &event_tx,
                        BridgeEvent::RespondFinished {
                            request_id,
                            epoch,
                            bot_id,
                            run_id,
                            action_id,
                            result,
                        },
                    );
                }));
            }
            BridgeCommand::CancelRun {
                request_id,
                epoch,
                bot_id,
                run_id,
            } => {
                let http = http.clone();
                let endpoint = endpoint.clone();
                let event_tx = event_tx.clone();
                let stream_abort = Arc::clone(&stream_abort);
                background.push(tokio::spawn(async move {
                    let result = ds_bot::cancel_run(&http, &endpoint, &run_id).await;
                    let should_abort_stream = match &result {
                        Ok(view) => matches!(
                            view.run_status(),
                            RunStatus::Completed
                                | RunStatus::Failed
                                | RunStatus::Stopped
                                | RunStatus::NeedsVerification
                        ),
                        Err(error) => error.is_not_found() || error.code() == Some("run/not-found"),
                    };
                    if should_abort_stream {
                        abort_stream_task(&stream_abort);
                    }
                    let _ = emit(
                        &event_tx,
                        BridgeEvent::CancelFinished {
                            request_id,
                            epoch,
                            bot_id,
                            run_id,
                            result,
                        },
                    );
                }));
            }
            BridgeCommand::AbortStream {
                request_id: _request_id,
            } => {
                abort_stream_task(&stream_abort);
            }
            BridgeCommand::Shutdown => {
                if let Some(task) = catalog_task.take() {
                    task.abort();
                }
                abort_stream_task(&stream_abort);
                for task in background {
                    task.abort();
                }
                return;
            }
        }
    }
    if let Some(task) = catalog_task.take() {
        task.abort();
    }
    abort_stream_task(&stream_abort);
    for task in background {
        task.abort();
    }
}

fn abort_stream_task(slot: &Arc<Mutex<Option<tokio::task::AbortHandle>>>) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(handle) = guard.take() {
            handle.abort();
        }
    }
}

fn install_stream_task(
    slot: &Arc<Mutex<Option<tokio::task::AbortHandle>>>,
    task: tokio::task::JoinHandle<()>,
) {
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(task.abort_handle());
    }
}

fn should_retry_catalog(error: &DsBotApiError) -> bool {
    match error {
        DsBotApiError::Network(_) => true,
        DsBotApiError::Http { status, .. } => *status == 429 || *status >= 500,
        DsBotApiError::Config(_) | DsBotApiError::Protocol(_) => false,
    }
}

fn no_resume_error(error: &DsBotApiError) -> bool {
    matches!(error.status(), Some(401) | Some(403) | Some(404))
}

async fn run_catalog(
    http: reqwest::Client,
    endpoint: DsBotEndpoint,
    event_tx: Sender<BridgeEvent>,
    request_id: u64,
) {
    let _ = emit(
        &event_tx,
        BridgeEvent::Connection {
            request_id: Some(request_id),
            phase: ConnectionPhase::Connecting { attempt: 0 },
        },
    );
    let mut attempt = 0u32;
    loop {
        let result = async {
            let health = ds_bot::fetch_health(&http, &endpoint).await?;
            let bots = ds_bot::fetch_bots(&http, &endpoint).await?;
            Ok::<_, DsBotApiError>((health, bots))
        }
        .await;
        match result {
            Ok((health, bots)) => {
                let _ = emit(
                    &event_tx,
                    BridgeEvent::Connection {
                        request_id: Some(request_id),
                        phase: ConnectionPhase::Connected,
                    },
                );
                let _ = emit(
                    &event_tx,
                    BridgeEvent::CatalogLoaded {
                        request_id,
                        bots,
                        health: Some(health),
                        error: None,
                    },
                );
                return;
            }
            Err(error) => {
                if should_retry_catalog(&error) && attempt < CATALOG_RETRY_ATTEMPTS {
                    let delay_ms = CATALOG_RETRY_DELAYS_MS[attempt as usize];
                    attempt = attempt.saturating_add(1);
                    let _ = emit(
                        &event_tx,
                        BridgeEvent::Connection {
                            request_id: Some(request_id),
                            phase: ConnectionPhase::Retrying {
                                attempt,
                                max: CATALOG_RETRY_ATTEMPTS,
                                delay_ms,
                            },
                        },
                    );
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    if event_tx.is_closed() {
                        return;
                    }
                    let _ = emit(
                        &event_tx,
                        BridgeEvent::Connection {
                            request_id: Some(request_id),
                            phase: ConnectionPhase::Connecting { attempt },
                        },
                    );
                    continue;
                }
                let _ = emit(
                    &event_tx,
                    BridgeEvent::Connection {
                        request_id: Some(request_id),
                        phase: ConnectionPhase::Failed {
                            error: error.clone(),
                        },
                    },
                );
                let _ = emit(
                    &event_tx,
                    BridgeEvent::CatalogLoaded {
                        request_id,
                        bots: Vec::new(),
                        health: None,
                        error: Some(error),
                    },
                );
                return;
            }
        }
    }
}

fn split_event_id(id: &str) -> (Option<&str>, Option<u64>) {
    match id.rsplit_once(':') {
        Some((run_id, suffix)) => {
            let run_id = (!run_id.is_empty()).then_some(run_id);
            if suffix == "final" {
                (run_id, None)
            } else {
                (run_id, suffix.parse::<u64>().ok())
            }
        }
        None => (None, None),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct EventIdCursor {
    run_id: Option<String>,
    last_event_id: Option<String>,
    last_seq: Option<u64>,
}

impl EventIdCursor {
    fn from_last_event_id(last_event_id: Option<&str>) -> Self {
        let mut cursor = Self::default();
        if let Some(id) = last_event_id {
            cursor.last_event_id = Some(id.to_owned());
            let (run_id, seq) = split_event_id(id);
            cursor.run_id = run_id.map(str::to_owned);
            cursor.last_seq = seq;
        }
        cursor
    }

    /// 该帧是否属于已处理过的重放旧帧（只读判断，不推进游标）；解析失败时不更新游标，
    /// 使 Last-Event-ID 仍停在上一成功帧，续流可重放失败帧。
    fn would_skip(&self, frame_id: Option<&str>) -> bool {
        let Some(id) = frame_id else {
            return false;
        };
        let (_, seq) = split_event_id(id);
        seq.is_some_and(|seq| self.last_seq.is_some_and(|last| seq <= last))
    }

    /// 追加帧 id；同一 run 中 seq <= last_seq 的旧帧返回 false（续流重放去重）。
    fn observe_frame(&mut self, frame_id: Option<&str>) -> bool {
        let Some(id) = frame_id else {
            return true;
        };
        let (run_id, seq) = split_event_id(id);
        if self.run_id.is_none() {
            if let Some(run_id) = run_id.filter(|value| !value.is_empty()) {
                self.run_id = Some(run_id.to_owned());
            }
        }
        if let Some(seq) = seq {
            if self.last_seq.is_some_and(|last| seq <= last) {
                return false;
            }
            self.last_seq = Some(seq);
        }
        self.last_event_id = Some(id.to_owned());
        true
    }

    fn note_event_run_id(&mut self, run_id: Option<&str>) {
        if self.run_id.is_none() {
            if let Some(run_id) = run_id.filter(|value| !value.is_empty()) {
                self.run_id = Some(run_id.to_owned());
            }
        }
    }
}

struct StreamOutcome {
    terminal: bool,
    error: Option<DsBotApiError>,
}

#[derive(Clone)]
struct StreamContext {
    http: reqwest::Client,
    endpoint: DsBotEndpoint,
    event_tx: Sender<BridgeEvent>,
    request_id: u64,
    epoch: u64,
    bot_id: String,
}

async fn read_stream(
    mut response: reqwest::Response,
    ctx: &StreamContext,
    cursor: &mut EventIdCursor,
) -> StreamOutcome {
    let mut decoder = SseDecoder::new();
    loop {
        let bytes = match response.chunk().await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                decoder.finish();
                return StreamOutcome {
                    terminal: false,
                    error: None,
                };
            }
            Err(error) => {
                decoder.finish();
                return StreamOutcome {
                    terminal: false,
                    error: Some(DsBotApiError::Network(error.to_string())),
                };
            }
        };
        let frames = match decoder.push_bytes(&bytes) {
            Ok(frames) => frames,
            Err(error) => {
                decoder.finish();
                return StreamOutcome {
                    terminal: false,
                    error: Some(error),
                };
            }
        };
        for frame in frames {
            if cursor.would_skip(frame.id.as_deref()) {
                continue;
            }
            let event = match ds_bot::parse_run_event(&frame) {
                Ok(event) => event,
                Err(error) => {
                    // 解析失败不推进 last_seq/last_event_id，让 Last-Event-ID 继续指向上一成功帧；
                    // 否则该帧被游标吞掉，重放会跳过它，续流也无法自愈。
                    decoder.finish();
                    return StreamOutcome {
                        terminal: false,
                        error: Some(error),
                    };
                }
            };
            cursor.observe_frame(frame.id.as_deref());
            cursor.note_event_run_id(event.run_id());
            let terminal = matches!(
                event,
                RunEvent::RunCompleted { .. }
                    | RunEvent::RunFailed { .. }
                    | RunEvent::RunStopped { .. }
            );
            if !emit(
                &ctx.event_tx,
                BridgeEvent::RunFrame {
                    request_id: ctx.request_id,
                    epoch: ctx.epoch,
                    bot_id: ctx.bot_id.clone(),
                    frame_id: frame.id.clone(),
                    event,
                },
            ) {
                return StreamOutcome {
                    terminal,
                    error: None,
                };
            }
            if terminal {
                return StreamOutcome {
                    terminal: true,
                    error: None,
                };
            }
        }
    }
}

fn terminal_event_from_view(run_id: &str, view: &RunView) -> Option<RunEvent> {
    let id = if view.run_id.is_empty() {
        run_id.to_owned()
    } else {
        view.run_id.clone()
    };
    match view.run_status() {
        RunStatus::Completed => Some(RunEvent::RunCompleted {
            run_id: id,
            output: view.output.clone(),
            error: view.error.clone(),
        }),
        RunStatus::Failed => Some(RunEvent::RunFailed {
            run_id: id,
            output: view.output.clone(),
            error: view.error.clone(),
        }),
        RunStatus::Stopped => Some(RunEvent::RunStopped {
            run_id: id,
            output: view.output.clone(),
            error: view.error.clone(),
        }),
        // 重启后待核验的 run 在服务端不会自动结束，SSE 也可能只发合成帧/保持连接；
        // 对 TUI 而言这是不可续流的失败终态，携带服务端错误信息交给 App 展示。
        RunStatus::NeedsVerification => Some(RunEvent::RunFailed {
            run_id: id,
            output: view.output.clone(),
            error: view.error.clone(),
        }),
        _ => None,
    }
}

enum LookupOutcome {
    Terminal,
    Stop(DsBotApiError),
    Continue,
}

async fn lookup_run_state(ctx: &StreamContext, run_id: &str) -> LookupOutcome {
    match ds_bot::fetch_run(&ctx.http, &ctx.endpoint, run_id).await {
        Ok(view) => {
            if let Some(event) = terminal_event_from_view(run_id, &view) {
                let _ = emit(
                    &ctx.event_tx,
                    BridgeEvent::RunFrame {
                        request_id: ctx.request_id,
                        epoch: ctx.epoch,
                        bot_id: ctx.bot_id.clone(),
                        frame_id: None,
                        event,
                    },
                );
                return LookupOutcome::Terminal;
            }
            if view.run_status() == RunStatus::WaitingHuman {
                if let Some(pending_action) = view.pending_action.clone() {
                    let _ = emit(
                        &ctx.event_tx,
                        BridgeEvent::RunFrame {
                            request_id: ctx.request_id,
                            epoch: ctx.epoch,
                            bot_id: ctx.bot_id.clone(),
                            frame_id: None,
                            event: RunEvent::HumanRequired {
                                run_id: run_id.to_owned(),
                                pending_action,
                            },
                        },
                    );
                }
            }
            LookupOutcome::Continue
        }
        Err(error) if no_resume_error(&error) => LookupOutcome::Stop(error),
        Err(_) => LookupOutcome::Continue,
    }
}

enum ResumeOutcome {
    Finished,
    Interrupted,
    Closed,
}

async fn resume_with_attempts(
    ctx: StreamContext,
    run_id: String,
    cursor: &mut EventIdCursor,
    initial_error: Option<DsBotApiError>,
) -> ResumeOutcome {
    let mut last_error =
        initial_error.unwrap_or_else(|| DsBotApiError::Protocol("stream-ended".to_owned()));
    for attempt in 0..RESUME_ATTEMPTS {
        let delay_ms = RESUME_DELAYS_MS[attempt as usize];
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        if ctx.event_tx.is_closed() {
            return ResumeOutcome::Closed;
        }
        // 每次重试都重新查询 run 状态：断流后可能错过终态或 human.required，
        // 仅凭重放续流会挂在服务端 keepalive 上（尤其等待人工或 needs_verification）。
        match lookup_run_state(&ctx, &run_id).await {
            LookupOutcome::Terminal => {
                let _ = emit(
                    &ctx.event_tx,
                    BridgeEvent::StreamFinished {
                        request_id: ctx.request_id,
                        epoch: ctx.epoch,
                        bot_id: ctx.bot_id.clone(),
                    },
                );
                return ResumeOutcome::Finished;
            }
            LookupOutcome::Stop(error) => {
                let _ = emit(
                    &ctx.event_tx,
                    BridgeEvent::StreamInterrupted {
                        request_id: ctx.request_id,
                        epoch: ctx.epoch,
                        bot_id: ctx.bot_id.clone(),
                        run_id: Some(run_id),
                        last_event_id: cursor.last_event_id.clone(),
                        error,
                        can_resume: false,
                    },
                );
                return ResumeOutcome::Interrupted;
            }
            LookupOutcome::Continue => {}
        }
        match ds_bot::subscribe_run_events(
            &ctx.http,
            &ctx.endpoint,
            &run_id,
            cursor.last_event_id.as_deref(),
        )
        .await
        {
            Ok(response) => {
                if !emit(
                    &ctx.event_tx,
                    BridgeEvent::StreamOpened {
                        request_id: ctx.request_id,
                        epoch: ctx.epoch,
                        bot_id: ctx.bot_id.clone(),
                        resumed: true,
                    },
                ) {
                    return ResumeOutcome::Closed;
                }
                let outcome = read_stream(response, &ctx, cursor).await;
                if outcome.terminal {
                    let _ = emit(
                        &ctx.event_tx,
                        BridgeEvent::StreamFinished {
                            request_id: ctx.request_id,
                            epoch: ctx.epoch,
                            bot_id: ctx.bot_id.clone(),
                        },
                    );
                    return ResumeOutcome::Finished;
                }
                if let Some(error) = outcome.error {
                    if no_resume_error(&error) {
                        let _ = emit(
                            &ctx.event_tx,
                            BridgeEvent::StreamInterrupted {
                                request_id: ctx.request_id,
                                epoch: ctx.epoch,
                                bot_id: ctx.bot_id.clone(),
                                run_id: Some(run_id),
                                last_event_id: cursor.last_event_id.clone(),
                                error,
                                can_resume: false,
                            },
                        );
                        return ResumeOutcome::Interrupted;
                    }
                    last_error = error;
                } else {
                    last_error = DsBotApiError::Protocol("stream-ended".to_owned());
                }
            }
            Err(error) => {
                if no_resume_error(&error) {
                    let _ = emit(
                        &ctx.event_tx,
                        BridgeEvent::StreamInterrupted {
                            request_id: ctx.request_id,
                            epoch: ctx.epoch,
                            bot_id: ctx.bot_id.clone(),
                            run_id: Some(run_id),
                            last_event_id: cursor.last_event_id.clone(),
                            error,
                            can_resume: false,
                        },
                    );
                    return ResumeOutcome::Interrupted;
                }
                last_error = error;
            }
        }
    }
    let _ = emit(
        &ctx.event_tx,
        BridgeEvent::StreamInterrupted {
            request_id: ctx.request_id,
            epoch: ctx.epoch,
            bot_id: ctx.bot_id.clone(),
            run_id: Some(run_id),
            last_event_id: cursor.last_event_id.clone(),
            error: last_error,
            can_resume: true,
        },
    );
    ResumeOutcome::Interrupted
}

async fn run_send_stream(ctx: StreamContext, text: String) {
    let response =
        match ds_bot::send_message_stream(&ctx.http, &ctx.endpoint, &ctx.bot_id, &text).await {
            Ok(response) => response,
            Err(error) => {
                let _ = emit(
                    &ctx.event_tx,
                    BridgeEvent::SendFailed {
                        request_id: ctx.request_id,
                        epoch: ctx.epoch,
                        bot_id: ctx.bot_id.clone(),
                        error,
                    },
                );
                return;
            }
        };
    if !emit(
        &ctx.event_tx,
        BridgeEvent::StreamOpened {
            request_id: ctx.request_id,
            epoch: ctx.epoch,
            bot_id: ctx.bot_id.clone(),
            resumed: false,
        },
    ) {
        return;
    }
    let mut cursor = EventIdCursor::default();
    let outcome = read_stream(response, &ctx, &mut cursor).await;
    if outcome.terminal {
        let _ = emit(
            &ctx.event_tx,
            BridgeEvent::StreamFinished {
                request_id: ctx.request_id,
                epoch: ctx.epoch,
                bot_id: ctx.bot_id.clone(),
            },
        );
        return;
    }
    let Some(run_id) = cursor.run_id.clone() else {
        let error = outcome
            .error
            .unwrap_or_else(|| DsBotApiError::Protocol("stream-ended".to_owned()));
        let _ = emit(
            &ctx.event_tx,
            BridgeEvent::SendFailed {
                request_id: ctx.request_id,
                epoch: ctx.epoch,
                bot_id: ctx.bot_id.clone(),
                error,
            },
        );
        return;
    };
    let _ = resume_with_attempts(ctx, run_id, &mut cursor, outcome.error).await;
}

async fn run_resume_stream(ctx: StreamContext, run_id: String, last_event_id: Option<String>) {
    let mut cursor = EventIdCursor::from_last_event_id(last_event_id.as_deref());
    cursor.run_id = Some(run_id.clone());
    let _ = resume_with_attempts(ctx, run_id, &mut cursor, None).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds_bot::{DsBotEndpoint, RunError, RunEvent, RunOutput, RunStatus, RunView};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn event_id_parsing_and_cursor_dedupe_replayed_frames() {
        assert_eq!(split_event_id("run-1:42"), (Some("run-1"), Some(42)));
        assert_eq!(split_event_id("run-1:final"), (Some("run-1"), None));
        assert_eq!(split_event_id(":9"), (None, Some(9)));
        assert_eq!(split_event_id("opaque"), (None, None));

        let mut cursor = EventIdCursor::from_last_event_id(Some("run-1:5"));
        assert_eq!(cursor.run_id.as_deref(), Some("run-1"));
        assert_eq!(cursor.last_seq, Some(5));
        assert!(!cursor.observe_frame(Some("run-1:4")));
        assert!(!cursor.observe_frame(Some("run-1:5")));
        assert!(cursor.observe_frame(Some("run-1:6")));
        assert_eq!(cursor.last_event_id.as_deref(), Some("run-1:6"));
        assert_eq!(cursor.last_seq, Some(6));
        assert!(cursor.observe_frame(Some("run-1:final")));
        assert_eq!(cursor.last_event_id.as_deref(), Some("run-1:final"));
        assert_eq!(cursor.last_seq, Some(6));
        assert!(cursor.observe_frame(None));
    }

    #[test]
    fn fresh_cursor_records_sequence_and_skips_duplicate_sequence() {
        let mut cursor = EventIdCursor::default();
        assert!(cursor.observe_frame(Some("run-2:1")));
        assert!(cursor.observe_frame(Some("run-2:2")));
        assert!(!cursor.observe_frame(Some("run-2:2")));
        assert!(cursor.observe_frame(Some("run-2:3")));
        assert_eq!(cursor.run_id.as_deref(), Some("run-2"));
        assert_eq!(cursor.last_seq, Some(3));
    }

    #[test]
    fn catalog_retry_classification_only_retries_network_429_and_5xx() {
        assert!(should_retry_catalog(&DsBotApiError::Network(
            "refused".to_owned()
        )));
        for status in [429u16, 500, 502, 503] {
            assert!(should_retry_catalog(&DsBotApiError::Http {
                status,
                code: None,
                message: None,
            }));
        }
        for status in [400u16, 401, 403, 404, 409] {
            assert!(!should_retry_catalog(&DsBotApiError::Http {
                status,
                code: None,
                message: None,
            }));
        }
        assert!(!should_retry_catalog(&DsBotApiError::Protocol(
            "bad".to_owned()
        )));
        assert!(!should_retry_catalog(&DsBotApiError::Config(
            crate::ds_bot::DsBotBindingError::EndpointMissing
        )));
    }

    #[test]
    fn resume_error_classification_stops_on_auth_and_not_found() {
        for status in [401u16, 403, 404] {
            assert!(no_resume_error(&DsBotApiError::Http {
                status,
                code: None,
                message: None,
            }));
        }
        for status in [400u16, 409, 429, 500] {
            assert!(!no_resume_error(&DsBotApiError::Http {
                status,
                code: None,
                message: None,
            }));
        }
        assert!(!no_resume_error(&DsBotApiError::Network("x".to_owned())));
    }

    #[test]
    fn terminal_views_synthesize_matching_run_events() {
        let output = RunOutput {
            text: "final".to_owned(),
            ..RunOutput::default()
        };
        let error = Some(RunError {
            code: Some("x".to_owned()),
            message: Some("bad".to_owned()),
        });
        for (status, expect_completed, expect_failed, expect_stopped) in [
            ("completed", true, false, false),
            ("failed", false, true, false),
            ("stopped", false, false, true),
        ] {
            let view = RunView {
                run_id: String::new(),
                status: status.to_owned(),
                target: None,
                mode: None,
                session_id: None,
                part_id: None,
                task_id: None,
                output: output.clone(),
                pending_action: None,
                error: error.clone(),
                created_at: None,
                finished_at: None,
            };
            assert_eq!(
                view.run_status(),
                match status {
                    "completed" => RunStatus::Completed,
                    "failed" => RunStatus::Failed,
                    _ => RunStatus::Stopped,
                }
            );
            let event = terminal_event_from_view("run-9", &view).expect("terminal event");
            match event {
                RunEvent::RunCompleted {
                    run_id,
                    output: out,
                    error: err,
                } => {
                    assert!(expect_completed);
                    assert_eq!(run_id, "run-9");
                    assert_eq!(out.text, "final");
                    assert_eq!(err, error);
                }
                RunEvent::RunFailed { run_id, .. } => {
                    assert!(expect_failed);
                    assert_eq!(run_id, "run-9");
                }
                RunEvent::RunStopped { run_id, .. } => {
                    assert!(expect_stopped);
                    assert_eq!(run_id, "run-9");
                }
                other => panic!("unexpected event {other:?}"),
            }
        }
        let running = RunView {
            run_id: "run-9".to_owned(),
            status: "running".to_owned(),
            target: None,
            mode: None,
            session_id: None,
            part_id: None,
            task_id: None,
            output: RunOutput::default(),
            pending_action: None,
            error: None,
            created_at: None,
            finished_at: None,
        };
        assert_eq!(terminal_event_from_view("run-9", &running), None);
    }

    #[derive(Clone, Debug)]
    struct CapturedRequest {
        method: String,
        target: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl CapturedRequest {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }
    }

    fn http_response(status: u16, content_type: &str, body: &str) -> Vec<u8> {
        let reason = if (200..300).contains(&status) {
            "OK"
        } else {
            "Error"
        };
        format!(
            "HTTP/1.1 {status} {reason}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    async fn spawn_http_server<F>(mut handler: F) -> (String, Arc<Mutex<Vec<CapturedRequest>>>)
    where
        F: FnMut(&CapturedRequest) -> (u16, &'static str, String) + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&captured);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 1024];
                let header_end = loop {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => break None,
                        Ok(read) => {
                            buffer.extend_from_slice(&chunk[..read]);
                            if let Some(position) =
                                buffer.windows(4).position(|window| window == b"\r\n\r\n")
                            {
                                break Some(position);
                            }
                        }
                    }
                };
                let Some(header_end) = header_end else {
                    continue;
                };
                let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                let mut lines = head.split("\r\n");
                let mut request_line = lines.next().unwrap_or_default().split_whitespace();
                let method = request_line.next().unwrap_or_default().to_owned();
                let target = request_line.next().unwrap_or_default().to_owned();
                let mut headers = Vec::new();
                let mut content_length = 0usize;
                for line in lines {
                    if let Some((name, value)) = line.split_once(':') {
                        let name = name.trim().to_ascii_lowercase();
                        let value = value.trim().to_owned();
                        if name == "content-length" {
                            content_length = value.parse().unwrap_or(0);
                        }
                        headers.push((name, value));
                    }
                }
                let body_start = header_end + 4;
                while buffer.len() < body_start + content_length {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                    }
                }
                let body = buffer
                    .get(body_start..body_start + content_length)
                    .unwrap_or_default()
                    .to_vec();
                let request = CapturedRequest {
                    method,
                    target,
                    headers,
                    body,
                };
                if let Ok(mut guard) = recorded.lock() {
                    guard.push(request.clone());
                }
                let (status, content_type, body) = handler(&request);
                let _ = stream
                    .write_all(&http_response(status, content_type, &body))
                    .await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
            }
        });
        (format!("http://{address}"), captured)
    }

    fn test_ctx(base: String, tx: Sender<BridgeEvent>) -> StreamContext {
        StreamContext {
            http: build_client().expect("client"),
            endpoint: DsBotEndpoint {
                base_url: base,
                token: "unit-secret".to_owned(),
            },
            event_tx: tx,
            request_id: 7,
            epoch: 8,
            bot_id: "bot-a".to_owned(),
        }
    }

    #[tokio::test]
    async fn read_stream_does_not_advance_cursor_past_unparseable_frame() {
        let sse = concat!(
            "id: run-1:1\n",
            "event: delta\n",
            "data: {\"runId\":\"run-1\",\"text\":\"ok\"}\n",
            "\n",
            "id: run-1:2\n",
            "event: delta\n",
            "data: not-json\n",
            "\n",
        );
        let body = sse.to_owned();
        let (base, _requests) =
            spawn_http_server(move |_| (200, "text/event-stream", body.clone())).await;
        let (tx, rx) = async_channel::unbounded();
        let ctx = test_ctx(base, tx);
        let response = ds_bot::subscribe_run_events(&ctx.http, &ctx.endpoint, "run-1", None)
            .await
            .expect("stream response");
        let mut cursor = EventIdCursor::default();
        let outcome = read_stream(response, &ctx, &mut cursor).await;
        assert!(!outcome.terminal);
        assert!(matches!(outcome.error, Some(DsBotApiError::Protocol(_))));
        assert_eq!(
            cursor.last_event_id.as_deref(),
            Some("run-1:1"),
            "failed frame must remain replayable via Last-Event-ID"
        );
        assert_eq!(cursor.last_seq, Some(1));
        let first = rx.try_recv().expect("first frame emitted");
        match first {
            BridgeEvent::RunFrame {
                frame_id,
                event: RunEvent::Delta { text, .. },
                ..
            } => {
                assert_eq!(frame_id.as_deref(), Some("run-1:1"));
                assert_eq!(text, "ok");
            }
            other => panic!("unexpected event {other:?}"),
        }
        assert!(
            rx.try_recv().is_err(),
            "malformed frame must not be emitted"
        );
    }

    #[tokio::test]
    async fn read_stream_treats_needs_verification_frame_as_terminal_failure() {
        let sse = concat!(
            "id: run-1:final\n",
            "event: run.needs_verification\n",
            "data: {\"runId\":\"run-1\",\"status\":\"needs_verification\",\"output\":{\"text\":\"partial\"},\"error\":{\"code\":\"api/needs-verification\",\"message\":\"verify after restart\"}}\n",
            "\n",
        );
        let body = sse.to_owned();
        let (base, _requests) =
            spawn_http_server(move |_| (200, "text/event-stream", body.clone())).await;
        let (tx, rx) = async_channel::unbounded();
        let ctx = test_ctx(base, tx);
        let response = ds_bot::subscribe_run_events(&ctx.http, &ctx.endpoint, "run-1", None)
            .await
            .expect("stream response");
        let mut cursor = EventIdCursor::default();
        let outcome = read_stream(response, &ctx, &mut cursor).await;
        assert!(outcome.terminal);
        let frame = rx.try_recv().expect("terminal frame");
        match frame {
            BridgeEvent::RunFrame {
                event: RunEvent::RunFailed { error, .. },
                ..
            } => {
                assert_eq!(
                    error.and_then(|error| error.message).as_deref(),
                    Some("verify after restart")
                );
            }
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[tokio::test]
    async fn lookup_run_state_maps_needs_verification_to_terminal_failure_event() {
        let body = serde_json::json!({
            "runId": "run-1",
            "status": "needs_verification",
            "output": {"text": "partial"},
            "pendingAction": null,
            "error": {"code": "api/needs-verification", "message": "verify me"}
        })
        .to_string();
        let (base, requests) =
            spawn_http_server(move |_| (200, "application/json", body.clone())).await;
        let (tx, rx) = async_channel::unbounded();
        let ctx = test_ctx(base, tx);
        let outcome = lookup_run_state(&ctx, "run-1").await;
        assert!(matches!(outcome, LookupOutcome::Terminal));
        match rx.try_recv().expect("terminal frame") {
            BridgeEvent::RunFrame {
                event: RunEvent::RunFailed { error, .. },
                frame_id,
                ..
            } => {
                assert_eq!(frame_id, None);
                assert_eq!(
                    error.and_then(|error| error.message).as_deref(),
                    Some("verify me")
                );
            }
            other => panic!("unexpected event {other:?}"),
        }
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].target, "/v1/runs/run-1");
    }

    #[tokio::test]
    async fn resume_with_attempts_queries_run_before_each_subscribe() {
        let running_body = serde_json::json!({
            "runId": "run-1",
            "status": "running",
            "output": {"text": ""},
            "pendingAction": null,
            "error": null
        })
        .to_string();
        let sse = concat!(
            "id: run-1:2\n",
            "event: delta\n",
            "data: {\"runId\":\"run-1\",\"text\":\"resumed\"}\n",
            "\n",
            "id: run-1:3\n",
            "event: run.completed\n",
            "data: {\"runId\":\"run-1\",\"output\":{\"text\":\"resumed\"}}\n",
            "\n",
        )
        .to_owned();
        let (base, requests) = spawn_http_server(move |request| match request.target.as_str() {
            "/v1/runs/run-1" => (200, "application/json", running_body.clone()),
            "/v1/runs/run-1/events" => (200, "text/event-stream", sse.clone()),
            _ => (
                404,
                "application/json",
                r#"{"error":{"code":"run/not-found","message":"missing"}}"#.to_owned(),
            ),
        })
        .await;
        let (tx, rx) = async_channel::unbounded();
        let ctx = test_ctx(base, tx);
        let mut cursor = EventIdCursor {
            run_id: Some("run-1".to_owned()),
            ..EventIdCursor::default()
        };
        let outcome = resume_with_attempts(
            ctx,
            "run-1".to_owned(),
            &mut cursor,
            Some(DsBotApiError::Network("lost".to_owned())),
        )
        .await;
        assert!(matches!(outcome, ResumeOutcome::Finished));
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2, "lookup then subscribe");
        assert_eq!(requests[0].target, "/v1/runs/run-1");
        assert_eq!(requests[1].target, "/v1/runs/run-1/events");
        drop(requests);
        let mut saw_opened = false;
        let mut saw_delta = false;
        let mut saw_completed = false;
        let mut saw_finished = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                BridgeEvent::StreamOpened { resumed: true, .. } => saw_opened = true,
                BridgeEvent::RunFrame {
                    event: RunEvent::Delta { text, .. },
                    ..
                } => {
                    assert_eq!(text, "resumed");
                    saw_delta = true;
                }
                BridgeEvent::RunFrame {
                    event: RunEvent::RunCompleted { .. },
                    ..
                } => saw_completed = true,
                BridgeEvent::StreamFinished { .. } => saw_finished = true,
                other => panic!("unexpected event {other:?}"),
            }
        }
        assert!(saw_opened && saw_delta && saw_completed && saw_finished);
    }

    #[tokio::test]
    async fn bridge_dispatches_respond_and_cancel_commands() {
        let (base, requests) = spawn_http_server(move |request| {
            match (request.method.as_str(), request.target.as_str()) {
                ("POST", "/v1/runs/run-1/respond") => (
                    200,
                    "application/json",
                    serde_json::json!({
                        "runId": "run-1",
                        "status": "running",
                        "output": {"text": ""},
                        "pendingAction": null,
                        "error": null
                    })
                    .to_string(),
                ),
                ("POST", "/v1/runs/run-1/cancel") => (
                    200,
                    "application/json",
                    serde_json::json!({
                        "runId": "run-1",
                        "status": "stopped",
                        "output": {"text": ""},
                        "pendingAction": null,
                        "error": {"code": "api/cancelled", "message": "Cancelled via API"}
                    })
                    .to_string(),
                ),
                _ => (
                    404,
                    "application/json",
                    r#"{"error":{"code":"run/not-found","message":"missing"}}"#.to_owned(),
                ),
            }
        })
        .await;
        let handle = spawn(DsBotEndpoint {
            base_url: base,
            token: "unit-secret".to_owned(),
        });
        handle
            .commands()
            .try_send(BridgeCommand::Respond {
                request_id: 11,
                epoch: 22,
                bot_id: "bot-a".to_owned(),
                run_id: "run-1".to_owned(),
                action_id: "act-1".to_owned(),
                answer: crate::ds_bot::RespondAnswer::Approval(
                    crate::ds_bot::ApprovalChoice::Allow,
                ),
            })
            .expect("send respond command");
        handle
            .commands()
            .try_send(BridgeCommand::CancelRun {
                request_id: 33,
                epoch: 22,
                bot_id: "bot-a".to_owned(),
                run_id: "run-1".to_owned(),
            })
            .expect("send cancel command");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_respond = false;
        let mut saw_cancel = false;
        while Instant::now() < deadline && !(saw_respond && saw_cancel) {
            match tokio::time::timeout(Duration::from_millis(200), handle.events().recv()).await {
                Ok(Ok(BridgeEvent::RespondFinished {
                    request_id,
                    action_id,
                    result,
                    ..
                })) => {
                    assert_eq!(request_id, 11);
                    assert_eq!(action_id, "act-1");
                    assert!(result.is_ok());
                    saw_respond = true;
                }
                Ok(Ok(BridgeEvent::CancelFinished {
                    request_id, result, ..
                })) => {
                    assert_eq!(request_id, 33);
                    assert_eq!(
                        result.expect("cancel view").run_status(),
                        RunStatus::Stopped
                    );
                    saw_cancel = true;
                }
                Ok(Ok(_)) => {}
                _ => {}
            }
        }
        assert!(saw_respond, "RespondFinished must arrive");
        assert!(saw_cancel, "CancelFinished must arrive");
        let recorded = requests.lock().unwrap().clone();
        let respond = recorded
            .iter()
            .find(|request| request.target == "/v1/runs/run-1/respond")
            .expect("respond request");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&respond.body).unwrap(),
            serde_json::json!({"actionId": "act-1", "choice": "allow"})
        );
        assert_eq!(respond.header("authorization"), Some("Bearer unit-secret"));
        assert!(recorded
            .iter()
            .any(|request| request.target == "/v1/runs/run-1/cancel"));
        handle.shutdown();
    }

    #[test]
    fn needs_verification_view_synthesizes_failed_terminal_event() {
        let view = RunView {
            run_id: "run-9".to_owned(),
            status: "needs_verification".to_owned(),
            target: None,
            mode: None,
            session_id: None,
            part_id: None,
            task_id: None,
            output: RunOutput::default(),
            pending_action: None,
            error: Some(RunError {
                code: Some("api/needs-verification".to_owned()),
                message: Some("verify".to_owned()),
            }),
            created_at: None,
            finished_at: None,
        };
        assert_eq!(
            terminal_event_from_view("run-9", &view),
            Some(RunEvent::RunFailed {
                run_id: "run-9".to_owned(),
                output: RunOutput::default(),
                error: Some(RunError {
                    code: Some("api/needs-verification".to_owned()),
                    message: Some("verify".to_owned()),
                }),
            })
        );
    }
}

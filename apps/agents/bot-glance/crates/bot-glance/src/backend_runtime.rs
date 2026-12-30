//! 单线程 Tokio 多后端运行时：管理 `BackendManager`、动态事件流、DSH bridge 与 Quick Prompt 路由。
//!
//! 零 GTK4、零 GLib 主循环、零额外线程池：所有后端探测、插件同步、消息发送与实时流订阅
//! 均直接跑在守护进程唯一的单线程 Tokio 运行时上（少量阻塞探测走 `spawn_blocking`）。

use crate::window_router::BackendWindowRouter;
use bot_glance_backend_api::BackendAdapter;
use bot_glance_core::backend::manager::{BackendManager, TargetBot};
use bot_glance_core::backend::{
    Attachment, BackendCapabilities, BackendDetection, BackendError, BackendId, BotEvent,
    BotProfile, BotRunState, PluginState,
};
use bot_glance_core::i18n;
use bot_glance_dsh_adapter::dsh_client::{self, BridgeCommand, BridgeEvent, SessionEvent};
use bot_glance_dsh_adapter::{ds_bot, DshBackend};
use bot_glance_shared::config::Config;
use bot_glance_shared::ipc::{
    BackendCommandDto, BackendOpErrorDto, BackendSnapshotDto, BackendStatusDto, PromptTargetDto,
    PromptTargetStateDto,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex as AsyncMutex};

/// 运行时向守护进程主循环发出的异步事件。
pub enum RuntimeEvent {
    Bridge(BridgeEvent),
    Bot(BackendId, BotEvent),
    PromptDone(Result<(), String>),
    CommandFinished {
        request_id: Option<u64>,
        reply: Option<mpsc::UnboundedSender<bot_glance_shared::ipc::ServerMessage>>,
        snapshot: BackendSnapshotDto,
        error: Option<BackendOpErrorDto>,
        enable_config: Option<(BackendId, bool)>,
        resync_streams: bool,
    },
}

struct DshBridgeHandle {
    prompt_pending: AtomicBool,
    commands: async_channel::Sender<BridgeCommand>,
    task: tokio::task::JoinHandle<()>,
    pump_task: tokio::task::JoinHandle<()>,
}

impl DshBridgeHandle {
    fn submit(&self, prompt: String, paths: Vec<PathBuf>) -> Result<(), String> {
        self.commands
            .try_send(BridgeCommand::QuickPrompt { prompt, paths })
            .map_err(|_| i18n::t("wt.prompt.interrupted"))?;
        self.prompt_pending.store(true, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for DshBridgeHandle {
    fn drop(&mut self) {
        self.task.abort();
        self.pump_task.abort();
    }
}

pub fn untitled_bot_label() -> String {
    i18n::t("wt.bot.untitled")
}

/// 守护进程持有的多后端运行时。
pub struct BackendRuntime {
    manager: Arc<BackendManager>,
    dsh_backend: Arc<DshBackend>,
    events_tx: mpsc::UnboundedSender<RuntimeEvent>,
    subscriptions: HashMap<BackendId, tokio::task::JoinHandle<()>>,
    backend_locks: HashMap<BackendId, Arc<AsyncMutex<()>>>,
    bridge: Option<Arc<DshBridgeHandle>>,
    prompt_task: Option<tokio::task::JoinHandle<()>>,
    configured: Vec<BackendId>,
    prompt_target: PromptTargetDto,
    last_active: Option<PromptTargetDto>,
    bots: Vec<BotProfile>,
    last_snapshot: BackendSnapshotDto,
}

impl Drop for BackendRuntime {
    fn drop(&mut self) {
        if let Some(task) = self.prompt_task.take() {
            task.abort();
        }
        self.bridge = None;
        for (_, task) in self.subscriptions.drain() {
            task.abort();
        }
        self.manager.shutdown_all();
    }
}

impl BackendRuntime {
    pub fn new(
        config: &Config,
        events_tx: mpsc::UnboundedSender<RuntimeEvent>,
    ) -> Result<Self, BackendError> {
        let (manager, dsh_backend) = crate::create_backend_registry(config)?;
        Ok(Self {
            manager: Arc::new(manager),
            dsh_backend,
            events_tx,
            subscriptions: HashMap::new(),
            backend_locks: HashMap::new(),
            bridge: None,
            prompt_task: None,
            configured: config.backends.enabled_ids(),
            prompt_target: initial_prompt_target(config),
            last_active: None,
            bots: Vec::new(),
            last_snapshot: BackendSnapshotDto::default(),
        })
    }

    pub fn backend_display_name(&self, id: BackendId) -> String {
        if let Ok(name) = self.manager.display_name(&id) {
            return name.to_owned();
        }
        crate::default_display_name(id).to_owned()
    }

    fn backend_lock(&mut self, id: BackendId) -> Arc<AsyncMutex<()>> {
        Arc::clone(
            self.backend_locks
                .entry(id)
                .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
        )
    }

    pub fn enabled_backends(&self, config: &Config) -> Vec<BackendId> {
        let registered = self.manager.backends();
        config
            .backends
            .enabled_ids()
            .into_iter()
            .filter(|id| registered.contains(id))
            .collect()
    }

    pub fn apply_startup(&mut self, config: &Config) {
        let enabled = self.enabled_backends(config);
        match enabled.as_slice() {
            [] => log::info!("backend runtime: no backend enabled; running companion silently"),
            list => log::info!("backend runtime: starting enabled backends: {list:?}"),
        }
        self.apply_streams_from_config(config);
        self.dispatch_command(BackendCommandDto::DetectAll, config, None, None);
    }

    pub fn apply_streams_from_config(&mut self, config: &Config) -> Vec<BackendId> {
        let enabled = self.enabled_backends(config);
        let bridge_owner = self.dsh_backend.id();
        let mut disabled_backends = Vec::new();

        for id in self.manager.backends() {
            if enabled.contains(&id) || id == bridge_owner {
                self.start_subscription(id);
            } else if self.subscriptions.contains_key(&id) {
                self.stop_subscription(id);
                disabled_backends.push(id);
            }
        }
        if enabled.contains(&bridge_owner) {
            self.start_dsh_bridge(config);
            self.update_dsh_routing(config);
        } else if self.bridge.is_some() {
            self.stop_dsh_bridge();
            if !disabled_backends.contains(&bridge_owner) {
                disabled_backends.push(bridge_owner);
            }
        }
        self.prompt_target = normalize_target(self.prompt_target.clone(), &enabled);
        if matches!(&self.last_active, Some(PromptTargetDto::Bot { backend, .. }) if !enabled.contains(backend))
        {
            self.last_active = None;
        }
        self.bots.retain(|b| enabled.contains(&b.backend));
        self.configured = enabled;
        for status in &mut self.last_snapshot.statuses {
            status.enabled = self.configured.contains(&status.id);
            if !status.enabled {
                status.bots.clear();
                status.bots_error = None;
            }
        }
        disabled_backends
    }

    fn start_subscription(&mut self, id: BackendId) {
        if self
            .subscriptions
            .get(&id)
            .is_some_and(|task| !task.is_finished())
        {
            return;
        }
        let manager = Arc::clone(&self.manager);
        let tx = self.events_tx.clone();
        let task = tokio::spawn(async move {
            match manager.subscribe(id).await {
                Ok(stream) => {
                    while let Ok(event) = stream.recv().await {
                        if tx.send(RuntimeEvent::Bot(id, event)).is_err() {
                            break;
                        }
                    }
                }
                Err(error) => log::warn!("backend {id}: subscription failed: {error}"),
            }
        });
        self.subscriptions.insert(id, task);
    }

    fn stop_subscription(&mut self, id: BackendId) {
        if let Some(task) = self.subscriptions.remove(&id) {
            task.abort();
            if let Err(error) = self.manager.shutdown_backend(id) {
                log::warn!("backend {id}: shutdown failed: {error}");
            }
        }
    }

    fn start_dsh_bridge(&mut self, config: &Config) {
        if self.bridge.is_some() {
            return;
        }
        let base = config.dsh.url.clone();
        let routing = prompt_routing_from_config(config, &mut |key| std::env::var(key).ok());
        let (events, bridge_rx) = async_channel::unbounded::<BridgeEvent>();
        let (commands, command_rx) = async_channel::unbounded::<BridgeCommand>();
        let task = tokio::spawn(async move {
            dsh_client::run_bridge_with_routing(base, events, command_rx, routing).await;
        });
        let tx = self.events_tx.clone();
        let pump_task = tokio::spawn(async move {
            while let Ok(event) = bridge_rx.recv().await {
                if tx.send(RuntimeEvent::Bridge(event)).is_err() {
                    break;
                }
            }
        });
        self.bridge = Some(Arc::new(DshBridgeHandle {
            prompt_pending: AtomicBool::new(false),
            commands,
            task,
            pump_task,
        }));
        log::info!("DSH bridge started");
    }

    fn stop_dsh_bridge(&mut self) {
        if let Some(bridge) = self.bridge.take() {
            if bridge.prompt_pending.load(Ordering::Relaxed) {
                let _ = self.events_tx.send(RuntimeEvent::PromptDone(Err(i18n::t(
                    "wt.prompt.interrupted",
                ))));
            }
            log::info!("DSH bridge stopped");
        }
    }

    fn update_dsh_routing(&self, config: &Config) {
        let Some(bridge) = &self.bridge else {
            return;
        };
        let routing = prompt_routing_from_config(config, &mut |key| std::env::var(key).ok());
        let _ = bridge
            .commands
            .try_send(BridgeCommand::UpdateRouting(routing));
    }

    pub fn on_bridge_event(&mut self, event: &BridgeEvent) {
        match event {
            BridgeEvent::PromptFailed { .. } | BridgeEvent::PromptSubmitted { .. } => {
                if let Some(bridge) = self.bridge.as_mut() {
                    bridge.prompt_pending.store(false, Ordering::Relaxed);
                }
            }
            BridgeEvent::Session(SessionEvent::Removed { .. }) => {}
            BridgeEvent::Session(_) => {
                let backend = self.dsh_backend.id();
                self.last_active = Some(PromptTargetDto::Bot {
                    backend,
                    bot_id: bot_glance_dsh_adapter::WORKSPACE_BOT_ID.to_owned(),
                });
                self.manager.mark_active(backend);
            }
            _ => self.dsh_backend.publish_bridge_event(event),
        }
    }

    pub fn on_bot_event(&mut self, event: &BotEvent) {
        if let BotEvent::StatusChanged {
            backend,
            bot_id,
            state,
            ..
        } = event
        {
            if *state != BotRunState::Idle {
                let canonical = event_profile(*backend, bot_id, &self.bots)
                    .map(|b| b.bot_id.clone())
                    .unwrap_or_else(|| bot_id.clone());
                self.last_active = Some(PromptTargetDto::Bot {
                    backend: *backend,
                    bot_id: canonical,
                });
                self.manager.mark_active(*backend);
            }
        }
    }

    pub fn reconnect_dsh(&self) {
        if let Some(bridge) = &self.bridge {
            let _ = bridge.commands.try_send(BridgeCommand::Retry);
        }
    }

    pub fn reconnect_backend(&mut self, id: BackendId, config: &Config) {
        if !self.enabled_backends(config).contains(&id) {
            return;
        }
        if id == self.dsh_backend.id() {
            self.reconnect_dsh();
        } else {
            self.stop_subscription(id);
            self.start_subscription(id);
        }
    }

    pub fn new_chat_session(&self) {
        if let Some(bridge) = &self.bridge {
            let _ = bridge.commands.try_send(BridgeCommand::NewChatSession);
        }
    }

    pub fn prepare_reload(
        &mut self,
        previous: &Config,
        config: &Config,
    ) -> Result<Vec<BackendId>, BackendError> {
        let mut rebuild = previous.dsh.url != config.dsh.url
            || previous.dsh.home != config.dsh.home
            || previous.dsh.plugin_profile != config.dsh.plugin_profile
            || previous.pet.ds_bot_endpoint != config.pet.ds_bot_endpoint
            || previous.pet.ds_bot_token != config.pet.ds_bot_token;
        if !rebuild && previous.backends != config.backends {
            for id in self.manager.backends() {
                if previous.backends.adapter_values(id)? != config.backends.adapter_values(id)? {
                    rebuild = true;
                    break;
                }
            }
        }
        if !rebuild {
            return Ok(Vec::new());
        }
        let enabled = config.backends.enabled_ids();
        let (manager, dsh) = crate::create_backend_registry(config)?;
        self.stop_dsh_bridge();
        let mut disabled = Vec::new();
        for (id, task) in self.subscriptions.drain() {
            task.abort();
            if !enabled.contains(&id) {
                disabled.push(id);
            }
        }
        self.manager.shutdown_all();
        self.manager = Arc::new(manager);
        self.dsh_backend = dsh;
        self.last_active = None;
        self.prompt_target = initial_prompt_target(config);
        self.bots.clear();
        Ok(disabled)
    }

    pub fn absorb_snapshot(&mut self, snapshot: &BackendSnapshotDto) {
        for status in &snapshot.statuses {
            // 探测与落盘异步执行。配置保存失败或旧探测晚到时，不能覆盖已生效的开关。
            let mut updated = status.clone();
            updated.enabled = self.configured.contains(&status.id);
            let previous = self
                .last_snapshot
                .statuses
                .iter_mut()
                .find(|s| s.id == status.id);
            if !updated.enabled {
                updated.bots.clear();
                updated.bots_error = None;
            } else if !status.enabled {
                if let Some(old) = &previous {
                    updated.bots.clone_from(&old.bots);
                    updated.bots_error.clone_from(&old.bots_error);
                }
            }
            self.bots.retain(|b| b.backend != status.id);
            if updated.enabled && updated.bots_error.is_none() {
                self.bots.extend(updated.bots.iter().cloned());
            }
            if let Some(slot) = previous {
                *slot = updated;
            } else {
                self.last_snapshot.statuses.push(updated);
            }
        }
    }

    pub fn snapshot(&self) -> BackendSnapshotDto {
        self.last_snapshot.clone()
    }

    pub fn select_prompt_target(&mut self, target: PromptTargetDto, config: &Config) {
        let enabled = self.enabled_backends(config);
        self.prompt_target = normalize_target(target, &enabled);
    }

    pub fn prompt_target_state(
        &self,
        config: &Config,
        router: &BackendWindowRouter,
    ) -> PromptTargetStateDto {
        let enabled_backends = self.enabled_backends(config);
        let bots: Vec<BotProfile> = self
            .bots
            .iter()
            .filter(|b| enabled_backends.contains(&b.backend))
            .cloned()
            .collect();
        let workspace_backends = enabled_backends
            .iter()
            .copied()
            .filter(|id| self.manager.capabilities(*id).workspace_mode)
            .collect();
        let workspace_targets = bots
            .iter()
            .filter(|b| self.manager.is_workspace_target(b.backend, &b.bot_id))
            .map(|b| (b.backend, b.bot_id.clone()))
            .collect();
        let window_available_backends = enabled_backends
            .iter()
            .copied()
            .filter(|id| router.is_available(*id))
            .collect();
        PromptTargetStateDto {
            selected: normalize_target(self.prompt_target.clone(), &enabled_backends),
            last_active: self.last_active.clone(),
            enabled_backends,
            bots,
            workspace_backends,
            workspace_targets,
            window_available_backends,
        }
    }

    pub fn lookup_event_bot(
        &self,
        backend: BackendId,
        event_id: &str,
        title: Option<&str>,
        router: &BackendWindowRouter,
    ) -> (String, Option<String>) {
        let trimmed = event_id.trim();
        let profile = event_profile(backend, trimmed, &self.bots);
        let name = profile
            .map(|b| b.name.trim())
            .filter(|n| !n.is_empty())
            .or_else(|| title.map(str::trim).filter(|t| !t.is_empty()))
            .map(str::to_owned)
            .unwrap_or_else(|| i18n::t("wt.bot.untitled"));
        let conv = router.event_conversation(backend, trimmed, profile);
        (name, conv)
    }

    pub fn dispatch_command(
        &mut self,
        command: BackendCommandDto,
        config: &Config,
        request_id: Option<u64>,
        reply: Option<mpsc::UnboundedSender<bot_glance_shared::ipc::ServerMessage>>,
    ) {
        let manager = Arc::clone(&self.manager);
        let enabled = self.enabled_backends(config);
        let tx = self.events_tx.clone();

        match command {
            BackendCommandDto::ReconnectBackend { id } => {
                self.reconnect_backend(id, config);
                self.dispatch_command(
                    BackendCommandDto::RefreshBackend { id },
                    config,
                    request_id,
                    reply,
                );
            }
            BackendCommandDto::DetectAll | BackendCommandDto::ListAllBots => {
                let list_bots = matches!(command, BackendCommandDto::ListAllBots);
                tokio::spawn(async move {
                    let statuses = probe_statuses(&manager, &enabled, true).await;
                    let error = if list_bots {
                        statuses.iter().find_map(|s| {
                            s.bots_error.as_ref().map(|detail| BackendOpErrorDto {
                                action: "list_bots".to_owned(),
                                stage: "connect".to_owned(),
                                detail: detail.clone(),
                            })
                        })
                    } else {
                        None
                    };
                    let _ = tx.send(RuntimeEvent::CommandFinished {
                        request_id,
                        reply,
                        snapshot: BackendSnapshotDto { statuses },
                        error,
                        enable_config: None,
                        resync_streams: false,
                    });
                });
            }
            BackendCommandDto::RefreshBackend { id } => {
                tokio::spawn(async move {
                    let status = probe_status_for(&manager, &enabled, id, true).await;
                    let error = status.bots_error.as_ref().map(|detail| BackendOpErrorDto {
                        action: format!("refresh:{id}"),
                        stage: "connect".to_owned(),
                        detail: detail.clone(),
                    });
                    let _ = tx.send(RuntimeEvent::CommandFinished {
                        request_id,
                        reply,
                        snapshot: BackendSnapshotDto {
                            statuses: vec![status],
                        },
                        error,
                        enable_config: None,
                        resync_streams: false,
                    });
                });
            }
            BackendCommandDto::Enable { id } | BackendCommandDto::ResyncPlugin { id } => {
                let is_enable = matches!(command, BackendCommandDto::Enable { .. });
                let action_name = if is_enable {
                    format!("enable:{id}")
                } else {
                    format!("resync:{id}")
                };
                let lock = self.backend_lock(id);
                let old_enabled = enabled.clone();
                let mut new_enabled = enabled;
                if !new_enabled.contains(&id) {
                    new_enabled.push(id);
                }
                let probe_ok = if is_enable {
                    new_enabled
                } else {
                    old_enabled.clone()
                };
                tokio::spawn(async move {
                    let _guard = lock.lock().await;
                    let mut detection = blocking_detect(Arc::clone(&manager), id).await;
                    let auth_setup = manager.can_enable_without_auth(id)
                        && matches!(detection, BackendDetection::NeedsAuth);
                    if !matches!(detection, BackendDetection::Ready { .. }) && !auth_setup {
                        let statuses = probe_statuses(&manager, &old_enabled, true).await;
                        let _ = tx.send(RuntimeEvent::CommandFinished {
                            request_id,
                            reply,
                            snapshot: BackendSnapshotDto { statuses },
                            error: Some(BackendOpErrorDto {
                                action: action_name,
                                stage: "detect".to_owned(),
                                detail: detection_detail(detection),
                            }),
                            enable_config: None,
                            resync_streams: false,
                        });
                        return;
                    }
                    if let Err(err) = manager.enable_backend(id).await {
                        let statuses = probe_statuses(&manager, &old_enabled, true).await;
                        let _ = tx.send(RuntimeEvent::CommandFinished {
                            request_id,
                            reply,
                            snapshot: BackendSnapshotDto { statuses },
                            error: Some(BackendOpErrorDto {
                                action: action_name,
                                stage: "plugin".to_owned(),
                                detail: err.to_string(),
                            }),
                            enable_config: None,
                            resync_streams: false,
                        });
                        return;
                    }
                    if auth_setup {
                        detection = blocking_detect(Arc::clone(&manager), id).await;
                        if !matches!(detection, BackendDetection::Ready { .. }) {
                            let statuses = probe_statuses(&manager, &old_enabled, true).await;
                            let _ = tx.send(RuntimeEvent::CommandFinished {
                                request_id,
                                reply,
                                snapshot: BackendSnapshotDto { statuses },
                                error: Some(BackendOpErrorDto {
                                    action: action_name,
                                    stage: "connect".to_owned(),
                                    detail: i18n::t("wt.settings.backend_setup_needs_auth"),
                                }),
                                enable_config: None,
                                resync_streams: false,
                            });
                            return;
                        }
                    }
                    match manager.list_bots(id).await {
                        Err(err) => {
                            let statuses = probe_statuses(&manager, &old_enabled, true).await;
                            let _ = tx.send(RuntimeEvent::CommandFinished {
                                request_id,
                                reply,
                                snapshot: BackendSnapshotDto { statuses },
                                error: Some(BackendOpErrorDto {
                                    action: action_name,
                                    stage: "connect".to_owned(),
                                    detail: err.to_string(),
                                }),
                                enable_config: None,
                                resync_streams: false,
                            });
                        }
                        Ok(_) => {
                            let statuses = probe_statuses(&manager, &probe_ok, true).await;
                            let _ = tx.send(RuntimeEvent::CommandFinished {
                                request_id,
                                reply,
                                snapshot: BackendSnapshotDto { statuses },
                                error: None,
                                enable_config: is_enable.then_some((id, true)),
                                resync_streams: !is_enable,
                            });
                        }
                    }
                });
            }
            BackendCommandDto::Disable { id } | BackendCommandDto::UninstallPlugin { id } => {
                let uninstall = matches!(command, BackendCommandDto::UninstallPlugin { .. });
                let lock = self.backend_lock(id);
                tokio::spawn(async move {
                    let _guard = lock.lock().await;
                    let (action, result) = if uninstall {
                        ("uninstall", manager.uninstall_plugin(id).await)
                    } else {
                        ("disable", manager.disable_backend(id).await)
                    };
                    let (statuses, enable_config) =
                        probe_after_disable(&manager, enabled, id, &result).await;
                    let error = result.err().map(|err| BackendOpErrorDto {
                        action: format!("{action}:{id}"),
                        stage: "plugin".to_owned(),
                        detail: err.to_string(),
                    });
                    let _ = tx.send(RuntimeEvent::CommandFinished {
                        request_id,
                        reply,
                        snapshot: BackendSnapshotDto { statuses },
                        error,
                        enable_config,
                        resync_streams: false,
                    });
                });
            }
        }
    }

    pub fn submit_prompt(
        &mut self,
        config: &Config,
        text: String,
        paths: Vec<PathBuf>,
        explicit_target: Option<PromptTargetDto>,
    ) -> Result<(), String> {
        // 自动选路也算在途；交给桥之后，必须等桥回执而不是等发送任务退出。
        if self
            .prompt_task
            .as_ref()
            .is_some_and(|task| !task.is_finished())
            || self
                .bridge
                .as_ref()
                .is_some_and(|bridge| bridge.prompt_pending.load(Ordering::Relaxed))
        {
            return Err(i18n::t("wt.prompt.sending"));
        }
        let enabled = self.enabled_backends(config);
        if enabled.is_empty() {
            return Err(i18n::t("wt.prompt.target_empty"));
        }
        let target = normalize_target(
            explicit_target.unwrap_or_else(|| self.prompt_target.clone()),
            &enabled,
        );
        let preferred = BackendId::parse(&config.backends.default_backend);
        let default_bot_id = config.backends.default_bot_id.clone();

        let chosen = match target {
            PromptTargetDto::Bot { backend, bot_id } => Some((backend, bot_id)),
            PromptTargetDto::Auto => match &self.last_active {
                Some(PromptTargetDto::Bot { backend, bot_id }) if enabled.contains(backend) => {
                    Some((*backend, bot_id.clone()))
                }
                _ => match initial_prompt_target(config) {
                    PromptTargetDto::Bot { backend, bot_id } if enabled.contains(&backend) => {
                        Some((backend, bot_id))
                    }
                    _ => None,
                },
            },
        };
        let dsh_id = self.dsh_backend.id();
        let workspace = |id, bot: &str| id == dsh_id && self.manager.is_workspace_target(id, bot);
        if let Some((backend, bot_id)) = &chosen {
            if workspace(*backend, bot_id) {
                return self
                    .bridge
                    .as_ref()
                    .ok_or_else(|| i18n::t("wt.prompt.interrupted"))?
                    .submit(text, paths);
            }
        }

        let manager = Arc::clone(&self.manager);
        let tx = self.events_tx.clone();
        // 选路过程中可能发生禁用或重载，不能用强引用延长旧桥的生命。
        let bridge = self.bridge.as_ref().map(Arc::downgrade);
        self.prompt_task = Some(tokio::spawn(async move {
            let (backend, bot_id) = match chosen {
                Some(target) => target,
                None => match manager
                    .resolve_target_bot(&enabled, preferred, &default_bot_id)
                    .await
                {
                    Ok(TargetBot { backend, bot }) => (backend, bot.bot_id),
                    Err(err) => {
                        let _ = tx.send(RuntimeEvent::PromptDone(Err(prompt_error(err))));
                        return;
                    }
                },
            };
            if backend == dsh_id && manager.is_workspace_target(backend, &bot_id) {
                let result = bridge
                    .and_then(|weak| weak.upgrade())
                    .ok_or_else(|| i18n::t("wt.prompt.interrupted"))
                    .and_then(|bridge| bridge.submit(text, paths));
                if let Err(err) = result {
                    let _ = tx.send(RuntimeEvent::PromptDone(Err(err)));
                }
                return;
            }
            let res = manager
                .send_message(backend, &bot_id, &text, &paths_to_attachments(&paths))
                .await
                .map_err(prompt_error);
            let _ = tx.send(RuntimeEvent::PromptDone(res));
        }));
        Ok(())
    }
}

pub fn initial_prompt_target(config: &Config) -> PromptTargetDto {
    let Some(backend) = BackendId::parse(&config.backends.default_backend) else {
        return PromptTargetDto::Auto;
    };
    let bot_id = config.backends.default_bot_id.trim();
    if bot_id.is_empty() {
        return PromptTargetDto::Auto;
    }
    PromptTargetDto::Bot {
        backend,
        bot_id: bot_id.to_owned(),
    }
}

fn normalize_target(target: PromptTargetDto, enabled: &[BackendId]) -> PromptTargetDto {
    match target {
        PromptTargetDto::Bot { backend, .. } if !enabled.contains(&backend) => {
            PromptTargetDto::Auto
        }
        other => other,
    }
}

fn event_profile<'a>(
    backend: BackendId,
    event_id: &str,
    bots: &'a [BotProfile],
) -> Option<&'a BotProfile> {
    let mut candidates = bots.iter().filter(|b| b.backend == backend);
    candidates
        .clone()
        .find(|b| b.bot_id == event_id || b.slug == event_id)
        .or_else(|| candidates.find(|b| b.dm_thread_id.as_deref() == Some(event_id)))
}

pub fn prompt_routing_from_config<F>(
    config: &Config,
    env_value: &mut F,
) -> dsh_client::PromptRouting
where
    F: FnMut(&str) -> Option<String>,
{
    let env_home = env_value("DSH_HOME")
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from);
    let home_dir = env_value("HOME")
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from);
    let homes = ds_bot::candidate_homes(&config.dsh.home, env_home.as_deref(), home_dir.as_deref());
    let ds_bot = if config.pet.ds_bot_bound() {
        let env_endpoint = env_value("DS_BOT_API_ENDPOINT");
        let env_token = env_value(ds_bot::TOKEN_ENV);
        match ds_bot::resolve_binding(
            &config.pet.ds_bot_endpoint,
            &config.pet.ds_bot_token,
            &homes,
            env_endpoint.as_deref(),
            env_token.as_deref(),
        ) {
            Ok(endpoint) => dsh_client::DsBotRouting::Ready {
                endpoint,
                bot_id: config.pet.ds_bot_id.trim().to_owned(),
            },
            Err(error) => dsh_client::DsBotRouting::Misconfigured(error),
        }
    } else {
        dsh_client::DsBotRouting::Off
    };
    dsh_client::PromptRouting {
        default_cwd: config.pet.default_cwd.clone(),
        auto_new_session_secs: config.pet.auto_new_session_secs,
        ds_bot,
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
                .and_then(|n| n.to_str())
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

async fn probe_after_disable(
    manager: &BackendManager,
    mut enabled: Vec<BackendId>,
    id: BackendId,
    result: &Result<(), BackendError>,
) -> (Vec<BackendStatusDto>, Option<(BackendId, bool)>) {
    let change = result.is_ok().then(|| {
        enabled.retain(|b| *b != id);
        (id, false)
    });
    (probe_statuses(manager, &enabled, true).await, change)
}

async fn probe_statuses(
    manager: &BackendManager,
    enabled: &[BackendId],
    fetch_bots: bool,
) -> Vec<BackendStatusDto> {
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
) -> BackendStatusDto {
    let worker = manager.clone();
    let (detection, plugin_state) =
        tokio::task::spawn_blocking(move || (worker.detect(id), worker.plugin_state(id)))
            .await
            .unwrap_or((BackendDetection::Stopped, PluginState::NotInstalled));
    let capabilities: BackendCapabilities = manager.capabilities(id);
    let display_name = manager
        .display_name(&id)
        .map(str::to_owned)
        .unwrap_or_else(|_| crate::default_display_name(id).to_owned());
    let is_enabled = enabled.contains(&id);
    let mut bots = Vec::new();
    let mut bots_error = None;
    if fetch_bots && is_enabled && matches!(detection, BackendDetection::Ready { .. }) {
        match manager.list_bots(id).await {
            Ok(list) => bots = list,
            Err(error) => bots_error = Some(error.to_string()),
        }
    }
    BackendStatusDto {
        id,
        display_name,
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
    use bot_glance_backend_api::BackendRegistration;
    use bot_glance_backend_testkit::MockBackend;

    fn mock_manager(id: BackendId, bot: &str) -> (Arc<BackendManager>, Arc<MockBackend>) {
        let mock = MockBackend::new(id, BackendDetection::Ready { bots_count: 1 }, &[bot]);
        let manager =
            BackendManager::new(vec![Arc::new(BackendRegistration::new(mock.clone()))]).unwrap();
        (Arc::new(manager), mock)
    }

    #[tokio::test]
    async fn failed_enable_reports_the_original_switch() {
        let id = BackendId::Alma;
        let mut config = Config::default();
        config.backends.set_enabled(id, false);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut rt = BackendRuntime::new(&config, tx).unwrap();
        let mock = MockBackend::new(id, BackendDetection::Stopped, &[]);
        rt.manager =
            Arc::new(BackendManager::new(vec![Arc::new(BackendRegistration::new(mock))]).unwrap());
        rt.dispatch_command(BackendCommandDto::Enable { id }, &config, None, None);
        let Some(RuntimeEvent::CommandFinished {
            snapshot,
            error,
            enable_config,
            ..
        }) = rx.recv().await
        else {
            panic!("missing enable result");
        };
        assert_eq!(error.unwrap().stage, "detect");
        assert_eq!(enable_config, None);
        assert!(!snapshot.statuses[0].enabled);
        rt.absorb_snapshot(&snapshot);
        assert_eq!(rt.snapshot(), snapshot);
    }

    #[tokio::test]
    async fn failed_disable_preserves_enabled_bots_and_does_not_change_config() {
        let id = BackendId::Alma;
        let (manager, _) = mock_manager(id, "helper");
        manager.enable_backend(id).await.unwrap();
        let (statuses, change) =
            probe_after_disable(&manager, vec![id], id, &Err(BackendError::NotReady)).await;
        assert_eq!(change, None);
        assert!(statuses[0].enabled);
        assert_eq!(statuses[0].plugin_state, PluginState::Active);
        assert_eq!(statuses[0].bots[0].bot_id, "helper");

        let mut config = Config::default();
        config.backends.set_enabled(id, true);
        let mut rt = BackendRuntime::new(&config, mpsc::unbounded_channel().0).unwrap();
        rt.manager = manager;
        let active = BackendSnapshotDto { statuses };
        rt.absorb_snapshot(&active);
        let result = rt.manager.disable_backend(id).await;
        let (statuses, change) = probe_after_disable(&rt.manager, vec![id], id, &result).await;
        assert_eq!(change, Some((id, false)));
        assert!(!statuses[0].enabled);
        // 模拟配置写入失败，插件状态已变，运行时开关仍为开。
        rt.absorb_snapshot(&BackendSnapshotDto { statuses });
        let current = rt.snapshot();
        assert!(current.statuses[0].enabled);
        assert_eq!(
            current.statuses[0].plugin_state,
            PluginState::InstalledDisabled
        );
        assert_eq!(current.statuses[0].bots[0].bot_id, "helper");
        // 真正禁用后，旧的启用探测晚到也不能复活后端。
        config.backends.set_enabled(id, false);
        rt.apply_streams_from_config(&config);
        rt.absorb_snapshot(&active);
        assert!(!rt.snapshot().statuses[0].enabled);
        assert!(rt.snapshot().statuses[0].bots.is_empty());
        assert!(rt.bots.is_empty());
    }

    #[tokio::test]
    async fn workspace_auto_and_explicit_share_the_pending_receipt() {
        let id = BackendId::Dsh;
        let mut config = Config::default();
        config.backends.set_enabled(id, true);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut rt = BackendRuntime::new(&config, tx).unwrap();
        let (manager, mock) = mock_manager(id, "workspace");
        rt.manager = manager;
        let (commands, requests) = async_channel::unbounded();
        rt.bridge = Some(Arc::new(DshBridgeHandle {
            prompt_pending: AtomicBool::new(false),
            commands,
            task: tokio::spawn(std::future::pending()),
            pump_task: tokio::spawn(std::future::pending()),
        }));
        let target = Some(PromptTargetDto::Bot {
            backend: id,
            bot_id: "workspace".into(),
        });
        rt.submit_prompt(&config, "auto".into(), vec![], None)
            .unwrap();
        rt.prompt_task.as_mut().unwrap().await.unwrap();
        assert!(
            matches!(requests.try_recv(), Ok(BridgeCommand::QuickPrompt { prompt, .. }) if prompt == "auto")
        );
        assert!(rt
            .submit_prompt(&config, "duplicate".into(), vec![], target.clone())
            .is_err());
        assert!(requests.is_empty());
        rt.on_bridge_event(&BridgeEvent::PromptFailed {
            error: i18n::LocalizedMessage::new("wt.prompt.interrupted"),
        });
        rt.submit_prompt(&config, "retry".into(), vec![], target)
            .unwrap();
        assert!(rt
            .submit_prompt(&config, "duplicate".into(), vec![], None)
            .is_err());
        rt.stop_dsh_bridge();
        assert!(matches!(
            rx.try_recv(),
            Ok(RuntimeEvent::PromptDone(Err(_)))
        ));
        assert!(mock.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn pending_prompt_rejects_duplicates_and_can_retry_after_failure() {
        let mut config = Config::default();
        config.backends.set_enabled(BackendId::Alma, true);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut rt = BackendRuntime::new(&config, tx).unwrap();
        let (manager, mock) = mock_manager(BackendId::Alma, "helper");
        rt.manager = manager;
        let invalid = PromptTargetDto::Bot {
            backend: BackendId::Alma,
            bot_id: String::new(),
        };
        rt.submit_prompt(&config, "draft".into(), vec![], Some(invalid))
            .unwrap();
        assert!(rt
            .submit_prompt(&config, "duplicate".into(), vec![], None)
            .is_err());
        assert!(matches!(
            rx.recv().await,
            Some(RuntimeEvent::PromptDone(Err(_)))
        ));
        rt.submit_prompt(&config, "retry".into(), vec![], None)
            .unwrap();
        assert!(rt
            .submit_prompt(&config, "duplicate".into(), vec![], None)
            .is_err());
        assert!(matches!(
            rx.recv().await,
            Some(RuntimeEvent::PromptDone(Ok(())))
        ));
        assert_eq!(
            *mock.sent.lock().unwrap(),
            [("helper".into(), "retry".into())]
        );
    }

    #[test]
    fn initial_prompt_target_falls_back_to_auto_when_incomplete() {
        let mut cfg = Config::default();
        assert_eq!(initial_prompt_target(&cfg), PromptTargetDto::Auto);
        cfg.backends.default_backend = "alma".to_owned();
        assert_eq!(initial_prompt_target(&cfg), PromptTargetDto::Auto);
        cfg.backends.default_bot_id = "helper".to_owned();
        assert_eq!(
            initial_prompt_target(&cfg),
            PromptTargetDto::Bot {
                backend: BackendId::Alma,
                bot_id: "helper".to_owned()
            }
        );
    }

    #[test]
    fn normalize_target_resets_disabled_backend_to_auto() {
        let target = PromptTargetDto::Bot {
            backend: BackendId::Alma,
            bot_id: "helper".to_owned(),
        };
        assert_eq!(
            normalize_target(target.clone(), &[BackendId::Dsh]),
            PromptTargetDto::Auto
        );
        assert_eq!(normalize_target(target.clone(), &[BackendId::Alma]), target);
    }

    #[test]
    fn changing_plugin_profile_rebuilds_the_dsh_backend() {
        let config = Config::default();
        let mut rt = BackendRuntime::new(&config, mpsc::unbounded_channel().0).unwrap();
        let original = Arc::clone(&rt.dsh_backend);
        assert!(rt.prepare_reload(&config, &config).unwrap().is_empty());
        assert!(Arc::ptr_eq(&original, &rt.dsh_backend));

        let mut next = config.clone();
        next.dsh.plugin_profile = "web".to_owned();
        assert!(rt.prepare_reload(&config, &next).unwrap().is_empty());
        assert!(!Arc::ptr_eq(&original, &rt.dsh_backend));
    }
}

//! `bot-glance` 零 GTK 常驻守护进程入口。
//!
//! 架构职责：
//! - 单线程 Tokio 主循环（`new_current_thread`），按需拉起 UI 和各桌宠的解码线程；
//! - 原生 Wayland Layer-Shell 渲染紧贴尺寸桌宠（单线程 `libvpx` VP9-alpha）或极简悬浮徽章；
//! - 托管多后端适配器（Alma / DSH）、`bot-glance.sock` 统一驱动协议、`control.sock` 控制协议、
//!   Linux `inotify` 配置热重载与 SNI 系统托盘；
//! - 设置中心、快捷输入、大爆炸、右键菜单、提醒条等复杂 UI 均交由按需拉起的 `bot-glance-ui`
//!   进程承载，最后的窗口、待发送请求及素材下载结束后空闲 5 秒退出。

pub mod alma_focus;
pub mod backend_runtime;
pub mod control_server;
pub mod driver;
pub mod file_watch;
pub mod tray;
pub mod vpx_player;
pub mod wayland;
pub mod window_router;

use crate::backend_runtime::{BackendRuntime, RuntimeEvent};
use crate::control_server::{ControlEvent, UiBridge};
use crate::driver::daemon_host::{work_event, DaemonDriverHost, DriverRequest};
use crate::driver::host::{DriverEffect, DriverFacts};
use crate::file_watch::WatchEvent;
use crate::tray::{TrayAction, TrayHandle};
use crate::wayland::{CompanionAction, WaylandRuntime};
use crate::window_router::{BackendWindowRouter, BackendWindowTarget};
use bot_glance_alma_adapter::AlmaBackend;
use bot_glance_core::backend::manager::BackendManager;
use bot_glance_core::backend::{
    BackendError, BackendId, BackendPort, BackendRegistration, BotEvent, BotRunState,
};
use bot_glance_core::{i18n, security, ui_state};
use bot_glance_dsh_adapter::dsh_client::{BridgeEvent, SessionEvent};
use bot_glance_dsh_adapter::{auth, DshBackend, DshOptions};
use bot_glance_shared::config::{self, Config};
use bot_glance_shared::ipc::{
    CliCommand, DaemonPush, ServerMessage, UiRequestKind, UiStateSnapshot,
};
use bot_glance_shared::window_types::BridgeSnapshot;
use bot_glance_shared::{debug, dsh_frontend, logging};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

pub(crate) fn default_display_name(id: BackendId) -> &'static str {
    match id {
        BackendId::Dsh => DshBackend::DISPLAY_NAME,
        BackendId::Alma => AlmaBackend::DISPLAY_NAME,
        BackendId::Other(_) => "Backend",
    }
}

pub(crate) fn create_backend_registry(
    config: &Config,
) -> Result<(BackendManager, Arc<DshBackend>), BackendError> {
    let options = DshOptions::from_config(
        &config.dsh,
        &config.pet.ds_bot_endpoint,
        &config.pet.ds_bot_token,
    );
    let dsh = Arc::new(DshBackend::from_config(
        &config.backends.adapter_values(BackendId::Dsh)?,
        options,
    )?);
    let alma = Arc::new(AlmaBackend::from_config(
        &config.backends.adapter_values(BackendId::Alma)?,
    )?);
    let backends: Vec<Arc<dyn BackendPort>> = vec![
        Arc::new(BackendRegistration::new(Arc::clone(&dsh))),
        Arc::new(BackendRegistration::new(alma)),
    ];
    let manager = BackendManager::new(backends)?;
    Ok((manager, dsh))
}

fn build_window_router(config: &Config) -> BackendWindowRouter {
    let mut router = BackendWindowRouter::default();
    let _ = router.register(Arc::new(crate::window_router::dsh::DshWindowLauncher {
        frontend: config.dsh.frontend.clone(),
        enabled: config.backends.dsh.enabled,
    }));
    let _ = router.register(Arc::new(crate::window_router::alma::AlmaWindowLauncher));
    router
}

fn open_backend_window(
    config: &Config,
    backend: BackendId,
    bot_id: Option<String>,
    conversation_id: Option<String>,
) -> Result<(), String> {
    let router = build_window_router(config);
    let target = match (bot_id, conversation_id) {
        (Some(bot), conv) => BackendWindowTarget::bot(backend, bot, conv),
        (None, Some(conv)) => BackendWindowTarget::conversation(backend, conv),
        (None, None) => BackendWindowTarget::main(backend),
    };
    router.open(&target)
}

/// 解析程序名之后的命令行参数；无法识别的参数整条拒绝。
pub fn parse_command_line<I>(arguments: I) -> Result<Vec<CliCommand>, i18n::LocalizedMessage>
where
    I: IntoIterator<Item = OsString>,
{
    let mut commands = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--open-main") => commands.push(CliCommand::OpenMain),
            Some("--open-settings") => commands.push(CliCommand::OpenSettings { page: None }),
            Some("--open-session") => {
                let session_id = arguments
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| {
                        i18n::LocalizedMessage::new("core.cli.open_session_missing_id")
                    })?;
                commands.push(CliCommand::OpenSession { session_id });
            }
            Some("--toggle-prompt") => commands.push(CliCommand::TogglePrompt),
            Some("--big-bang") => commands.push(CliCommand::BigBang),
            Some("--status") => commands.push(CliCommand::Status),
            Some("--eval") => {
                let script = arguments
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| i18n::LocalizedMessage::new("core.cli.eval_missing_script"))?;
                commands.push(CliCommand::Eval { script });
            }
            Some("--quit") => commands.push(CliCommand::Quit),
            Some(other) => {
                return Err(
                    i18n::LocalizedMessage::new("core.cli.unknown_argument").text("other", other)
                );
            }
            None => return Err(i18n::LocalizedMessage::new("core.cli.invalid_utf8")),
        }
    }
    Ok(commands)
}

fn main() -> ExitCode {
    let init_locale = || {
        let path = config::config_path().unwrap_or_default();
        i18n::set_active(i18n::resolve_process_locale(
            &|key| std::env::var(key).ok(),
            &path,
        ));
    };

    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let commands = match parse_command_line(args) {
        Ok(cmds) => cmds,
        Err(message) => {
            init_locale();
            eprintln!("{}", message.render(i18n::active()));
            return ExitCode::FAILURE;
        }
    };

    // 快路径：如果守护进程已在运行，直接转发指令，不重复加载配置与翻译资源。
    match control_server::try_send_cli(&commands) {
        Ok(Some((ok, output))) => {
            if !output.is_empty() {
                println!("{output}");
            }
            return if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        Ok(None) => {
            // 若用户只传了 `--quit` 且没有在跑的实例，无需拉起新守护进程。
            if !commands.is_empty() && commands.iter().all(|c| matches!(c, CliCommand::Quit)) {
                return ExitCode::SUCCESS;
            }
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }

    init_locale();
    debug::init_from_env();
    logging::init();
    if debug::flags().log {
        log::debug!(
            "bot-glance {} daemon starting (debug: {})",
            env!("CARGO_PKG_VERSION"),
            debug::flags().summary()
        );
        log::debug!("environment:\n{}", logging::environment_summary());
    }

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(error) => {
            eprintln!("cannot start tokio runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    rt.block_on(run_daemon(commands))
}

struct DaemonState {
    config: Config,
    control_socket: PathBuf,
    last_bridge_status: Option<BridgeSnapshot>,
    wayland: Option<WaylandRuntime>,
    runtime: Option<BackendRuntime>,
    ui_bridge: UiBridge,
    dsh_main_visible: Arc<AtomicBool>,
    cached_driver_facts: Arc<Mutex<DriverFacts>>,
    should_quit: bool,
}

impl DaemonState {
    fn dsh_main_available(&self) -> bool {
        build_window_router(&self.config).is_available(BackendId::Dsh)
    }

    fn sync_flags(&mut self) {
        let dsh_ok = self.dsh_main_available();
        self.dsh_main_visible.store(dsh_ok, Ordering::Release);
        if let Some(wl) = &mut self.wayland {
            wl.set_menu_flags(dsh_ok, self.config.pet.ds_bot_bound());
        }
        self.refresh_cached_driver_facts();
    }

    fn refresh_cached_driver_facts(&self) {
        let facts = self
            .wayland
            .as_ref()
            .map(WaylandRuntime::driver_facts)
            .unwrap_or_else(|| DriverFacts {
                companion: "none".to_owned(),
                pets: Vec::new(),
                work_state: None,
            });
        if let Ok(mut guard) = self.cached_driver_facts.lock() {
            *guard = facts;
        }
    }

    fn anchor_rect(&self) -> (i32, i32, i32, i32) {
        self.wayland
            .as_ref()
            .map(WaylandRuntime::anchor_rect)
            .unwrap_or((1400, 820, 52, 52))
    }

    fn status_report(&self) -> String {
        let frontend = if dsh_frontend::supports(&self.config.dsh.frontend) {
            format!("dsh frontend: {}", self.config.dsh.frontend)
        } else {
            format!("dsh frontend: unsupported ({})", self.config.dsh.frontend)
        };
        let companion = self
            .wayland
            .as_ref()
            .map(WaylandRuntime::describe)
            .unwrap_or_else(|| "companion: headless (no Wayland layer-shell)".to_owned());
        format!(
            "bridge: {}\n{frontend}\n{companion}\nui_connected: {}",
            security::redact_text(&format!("{:?}", self.last_bridge_status)),
            self.ui_bridge.is_connected()
        )
    }

    fn ui_snapshot(&self) -> UiStateSnapshot {
        let router = build_window_router(&self.config);
        let (backend_snapshot, prompt_target) = match &self.runtime {
            Some(rt) => (rt.snapshot(), rt.prompt_target_state(&self.config, &router)),
            None => (Default::default(), Default::default()),
        };
        let quota_readings = self
            .wayland
            .as_ref()
            .map(WaylandRuntime::quota_readings)
            .unwrap_or_default();
        let companion_mode = self
            .wayland
            .as_ref()
            .map(|w| w.companion_mode_str().to_owned())
            .unwrap_or_else(|| "headless".to_owned());
        UiStateSnapshot {
            backend_snapshot,
            prompt_target,
            quota_readings,
            dsh_main_available: self.dsh_main_available(),
            ds_bot_bound: self.config.pet.ds_bot_bound(),
            status_summary: self.status_report(),
            companion_mode,
        }
    }

    fn push_state_if_ui_connected(&self) {
        if self.ui_bridge.is_connected() {
            self.ui_bridge.push_if_connected(DaemonPush::StateUpdated {
                state: self.ui_snapshot(),
            });
        }
    }

    fn open_ui(&mut self, event: DaemonPush) -> Result<(), String> {
        self.ui_bridge
            .push_or_launch(event, &self.control_socket)
            .then_some(())
            .ok_or_else(|| i18n::t("core.cli.unavailable"))
    }

    fn open_dsh_or_settings(&mut self, session_id: Option<String>) -> Result<(), String> {
        let router = build_window_router(&self.config);
        if !router.is_available(BackendId::Dsh) {
            return self.open_ui(DaemonPush::ShowSettings {
                page: "backends".to_owned(),
            });
        }
        let target = match session_id {
            Some(id) => BackendWindowTarget::conversation(BackendId::Dsh, id),
            None => BackendWindowTarget::main(BackendId::Dsh),
        };
        router.open(&target).inspect_err(|error| {
            if let Some(wl) = &mut self.wayland {
                wl.announce(error);
            }
        })
    }

    fn show_dsh_main(&mut self) {
        if let Err(error) = self.open_dsh_or_settings(None) {
            log::warn!("cannot open DSH frontend: {error}");
        }
    }

    fn reload_configuration(&mut self) -> Result<(), String> {
        let path = config::config_path().map_err(|e| e.to_string())?;
        if !path.is_file() {
            return Err(i18n::t_args(
                "core.config.missing_file",
                &[("path", &path.display().to_string())],
            ));
        }
        let next = Config::load_existing_from_path_with_env(&path, |k| std::env::var(k).ok())
            .map_err(|e| e.to_string())?;
        let previous = self.config.clone();
        if let Some(rt) = &mut self.runtime {
            let disabled_from_rebuild = rt
                .prepare_reload(&previous, &next)
                .map_err(|e| e.to_string())?;
            for id in disabled_from_rebuild {
                self.clear_backend_state(id);
            }
        }
        self.config = next;
        let lang = i18n::resolve_locale(&self.config.ui.language, &|key| std::env::var(key).ok());
        i18n::set_active(lang);
        if let Some(rt) = &mut self.runtime {
            let disabled = rt.apply_streams_from_config(&self.config);
            for id in disabled {
                self.clear_backend_state(id);
            }
        }
        if let Some(wl) = &mut self.wayland {
            wl.apply_config(&self.config, &previous);
        }
        self.sync_flags();
        self.push_state_if_ui_connected();
        Ok(())
    }

    fn set_backend_enabled(&mut self, id: BackendId, enabled: bool) -> Result<(), String> {
        // 从磁盘读取原始配置，不能以缓存覆盖外部修改或把进程环境写回配置文件。
        let path = config::config_path().map_err(|e| e.to_string())?;
        let mut next =
            Config::load_existing_from_path_with_env(&path, |_| None).map_err(|e| e.to_string())?;
        next.backends.set_enabled(id, enabled);
        next.save_full(&path).map_err(|e| e.to_string())?;
        self.reload_configuration()
    }

    fn clear_backend_state(&mut self, backend: BackendId) {
        self.ui_bridge.dismiss_toast(backend, None);
        if backend == BackendId::Dsh {
            self.last_bridge_status = None;
        }
        if let Some(wl) = &mut self.wayland {
            wl.on_backend_disabled(backend);
        }
    }

    fn handle_cli_commands(&mut self, commands: Vec<CliCommand>) -> (bool, String) {
        let mut outputs = Vec::new();
        let mut ok = true;
        for cmd in commands {
            let result = match cmd {
                CliCommand::OpenMain => self.open_dsh_or_settings(None),
                CliCommand::OpenSession { session_id } => {
                    self.open_dsh_or_settings(Some(session_id))
                }
                CliCommand::OpenSettings { page } => self.open_ui(DaemonPush::ShowSettings {
                    page: page.unwrap_or_else(|| "backends".to_owned()),
                }),
                CliCommand::TogglePrompt => self.open_ui(DaemonPush::TogglePrompt {
                    pet_id: None,
                    anchor: self.anchor_rect(),
                    text: None,
                    paths: Vec::new(),
                    force_open: false,
                }),
                CliCommand::BigBang => self.open_ui(DaemonPush::OpenBigBang {
                    pet_id: None,
                    anchor: self.anchor_rect(),
                    text: None,
                }),
                CliCommand::Status => {
                    outputs.push(self.status_report());
                    continue;
                }
                CliCommand::Eval { .. } => {
                    outputs.push(i18n::t("core.cli.eval_unavailable"));
                    continue;
                }
                CliCommand::Quit => {
                    self.should_quit = true;
                    continue;
                }
            };
            if let Err(error) = result {
                ok = false;
                outputs.push(error);
            }
        }
        (ok, outputs.join("\n"))
    }

    fn handle_ui_request(
        &mut self,
        id: u64,
        request: UiRequestKind,
        reply: mpsc::UnboundedSender<ServerMessage>,
    ) {
        let respond = |ok: bool, error: Option<String>, state: Option<UiStateSnapshot>| {
            let _ = reply.send(ServerMessage::Response {
                id,
                ok,
                error,
                op_error: None,
                state,
            });
        };
        let respond_open = |result: Result<(), String>| respond(result.is_ok(), result.err(), None);
        match request {
            UiRequestKind::GetState => respond(true, None, Some(self.ui_snapshot())),
            UiRequestKind::BackendCommand { command } => {
                if let Some(rt) = &mut self.runtime {
                    rt.dispatch_command(command, &self.config, Some(id), Some(reply));
                } else {
                    respond(false, Some("backend runtime unavailable".to_owned()), None);
                }
            }
            UiRequestKind::SubmitPrompt {
                text,
                paths,
                target,
            } => {
                let res = match &mut self.runtime {
                    Some(rt) => rt.submit_prompt(&self.config, text, paths, target),
                    None => Err(i18n::t("core.prompt.bridge_not_started")),
                };
                match res {
                    Ok(()) => respond(true, None, None),
                    // 同步拒绝只回应这个请求，不能解锁其他尚未收到回执的提交。
                    Err(err) => respond(false, Some(err), None),
                }
            }
            UiRequestKind::SelectPromptTarget { target } => {
                if let Some(rt) = &mut self.runtime {
                    rt.select_prompt_target(target, &self.config);
                }
                respond(true, None, Some(self.ui_snapshot()));
            }
            UiRequestKind::NewChat => {
                if let Some(rt) = &self.runtime {
                    rt.new_chat_session();
                }
                respond(true, None, None);
            }
            UiRequestKind::OpenDshMain => respond_open(self.open_dsh_or_settings(None)),
            UiRequestKind::OpenBackendWindow {
                backend,
                bot_id,
                conversation_id,
            } => match open_backend_window(&self.config, backend, bot_id, conversation_id) {
                Ok(()) => respond(true, None, None),
                Err(err) => {
                    if let Some(wl) = &mut self.wayland {
                        wl.announce(&err);
                    }
                    respond(false, Some(err), None);
                }
            },
            UiRequestKind::OpenSession { session_id } => {
                respond_open(self.open_dsh_or_settings(Some(session_id)));
            }
            UiRequestKind::SaveLaunchUrl { text } => match auth::save_launch_url(&text) {
                Ok(_) => {
                    if let Some(rt) = &self.runtime {
                        rt.reconnect_dsh();
                    }
                    respond(true, None, Some(self.ui_snapshot()));
                }
                Err(err) => respond(false, Some(err.to_string()), None),
            },
            UiRequestKind::ReloadConfig => match self.reload_configuration() {
                Ok(()) => respond(true, None, Some(self.ui_snapshot())),
                Err(err) => respond(false, Some(err), None),
            },
            UiRequestKind::PromotePet => {
                let promoted = self
                    .wayland
                    .as_mut()
                    .is_some_and(|wl| wl.promote_pet_if_available(&self.config));
                self.sync_flags();
                respond(promoted, None, Some(self.ui_snapshot()));
            }
            UiRequestKind::Reconnect => {
                if let Some(rt) = &self.runtime {
                    rt.reconnect_dsh();
                }
                respond(true, None, None);
            }
            UiRequestKind::ResetBadgePosition => {
                if let Some(wl) = &mut self.wayland {
                    wl.reset_badge_position();
                }
                respond(true, None, Some(self.ui_snapshot()));
            }
            UiRequestKind::PetMenuAction { pet_id, action } => {
                if let Some(wl) = &mut self.wayland {
                    wl.handle_menu_action(&pet_id, &action);
                }
                respond(true, None, None);
            }
            UiRequestKind::PickMeme { pet_id, name } => {
                if let Some(wl) = &mut self.wayland {
                    wl.pick_meme(&pet_id, &name);
                }
                respond(true, None, None);
            }
            UiRequestKind::Quit => {
                respond(true, None, None);
                self.should_quit = true;
            }
        }
    }

    fn handle_companion_action(&mut self, action: CompanionAction) {
        match action {
            CompanionAction::PushUi(push) => {
                self.ui_bridge.push_or_launch(*push, &self.control_socket);
            }
            CompanionAction::OpenDshMain => self.show_dsh_main(),
            CompanionAction::OpenBackendWindow {
                backend,
                bot_id,
                conversation_id,
            } => {
                if let Err(err) =
                    open_backend_window(&self.config, backend, bot_id, conversation_id)
                {
                    if let Some(wl) = &mut self.wayland {
                        wl.announce(&err);
                    }
                }
            }
            CompanionAction::OpenSettings => {
                self.ui_bridge.push_or_launch(
                    DaemonPush::ShowSettings {
                        page: "backends".to_owned(),
                    },
                    &self.control_socket,
                );
            }
            CompanionAction::NewChat => {
                if let Some(rt) = &self.runtime {
                    rt.new_chat_session();
                }
            }
            CompanionAction::Reconnect => {
                if let Some(rt) = &self.runtime {
                    rt.reconnect_dsh();
                }
            }
            CompanionAction::ReloadConfig => {
                let _ = self.reload_configuration();
            }
            CompanionAction::Quit => self.should_quit = true,
        }
    }

    fn handle_bot_event(&mut self, event: BotEvent) {
        if let Some(rt) = &mut self.runtime {
            rt.on_bot_event(&event);
        }
        let router = build_window_router(&self.config);
        match &event {
            BotEvent::StatusChanged {
                backend,
                bot_id,
                title,
                state,
                ..
            } => {
                if matches!(
                    state,
                    BotRunState::Working | BotRunState::Idle | BotRunState::Done
                ) {
                    self.ui_bridge.dismiss_toast(*backend, Some(bot_id));
                }
                let (name, conv) = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.lookup_event_bot(*backend, bot_id, title.as_deref(), &router))
                    .unwrap_or_else(|| (crate::backend_runtime::untitled_bot_label(), None));
                let label = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.backend_display_name(*backend))
                    .unwrap_or_else(|| backend.as_str().to_owned());
                if let Some(wl) = &mut self.wayland {
                    wl.on_bot_event(&event, &name, &label, conv);
                }
            }
            BotEvent::StreamDelta {
                backend,
                run_id,
                conversation_id,
                ..
            } => {
                let key = conversation_id.as_deref().unwrap_or(run_id.as_str());
                let (name, conv) = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.lookup_event_bot(*backend, key, None, &router))
                    .unwrap_or_else(|| {
                        (
                            crate::backend_runtime::untitled_bot_label(),
                            conversation_id.clone(),
                        )
                    });
                let label = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.backend_display_name(*backend))
                    .unwrap_or_else(|| backend.as_str().to_owned());
                if let Some(wl) = &mut self.wayland {
                    wl.on_bot_event(&event, &name, &label, conv);
                }
            }
            BotEvent::PetDirective(_) => {
                if let Some(wl) = &mut self.wayland {
                    wl.on_bot_event(&event, "", "", None);
                }
            }
            BotEvent::ActionRequired(_) => {}
        }
    }
}

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Release);
}

fn install_signal_handlers() {
    // SAFETY: `handle_stop_signal` 仅执行异步信号安全的 `AtomicBool::store`。
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
    }
}

async fn run_daemon(startup_commands: Vec<CliCommand>) -> ExitCode {
    install_signal_handlers();
    let (listener, control_socket) = match control_server::bind_control_listener() {
        Ok(pair) => pair,
        Err(error) => {
            log::error!("{error}");
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let (control_tx, mut control_rx) = mpsc::unbounded_channel::<ControlEvent>();
    control_server::spawn_accept_loop(listener, control_tx);

    let config = match Config::load() {
        Ok(cfg) => cfg,
        Err(error) => {
            log::error!("配置无法加载，暂用默认配置：{error}");
            Config::default()
        }
    };

    let (watch_tx, mut watch_rx) = mpsc::unbounded_channel::<WatchEvent>();
    file_watch::spawn_watcher(watch_tx);

    let (companion_tx, mut companion_rx) = mpsc::unbounded_channel::<CompanionAction>();
    let wayland = WaylandRuntime::try_connect(&config, companion_tx);

    let (driver_tx, mut driver_rx) = mpsc::unbounded_channel::<DriverRequest>();
    let cached_driver_facts = Arc::new(Mutex::new(DriverFacts {
        companion: "none".to_owned(),
        pets: Vec::new(),
        work_state: None,
    }));
    let driver_host = Arc::new(DaemonDriverHost::new(
        driver_tx,
        Arc::clone(&cached_driver_facts),
    ));
    if !driver::start(driver_host) {
        log::warn!(
            "driver: unified driver socket unavailable at {}",
            driver::socket_path().display()
        );
    }

    let (tray_tx, mut tray_rx) = mpsc::unbounded_channel::<TrayAction>();
    let dsh_main_visible = Arc::new(AtomicBool::new(false));
    let _tray_handle = TrayHandle::spawn(tray_tx, Arc::clone(&dsh_main_visible));

    let (backend_tx, mut backend_rx) = mpsc::unbounded_channel::<RuntimeEvent>();
    let mut runtime = match BackendRuntime::new(&config, backend_tx) {
        Ok(rt) => Some(rt),
        Err(error) => {
            log::error!("多后端运行时初始化失败：{error}");
            None
        }
    };
    if let Some(rt) = &mut runtime {
        rt.apply_startup(&config);
    }

    let mut state = DaemonState {
        config,
        control_socket: control_socket.clone(),
        last_bridge_status: None,
        wayland,
        runtime,
        ui_bridge: UiBridge::default(),
        dsh_main_visible,
        cached_driver_facts,
        should_quit: false,
    };
    state.sync_flags();

    if state.config.dsh.open_on_startup && state.dsh_main_available() {
        state.show_dsh_main();
    }

    let (startup_ok, output) = state.handle_cli_commands(startup_commands);
    if !startup_ok {
        eprintln!("{output}");
        state.should_quit = true;
    } else if !output.is_empty() {
        println!("{output}");
    }

    let mut popup_anchors = Vec::new();
    let mut frame_tick = tokio::time::interval(Duration::from_millis(16));
    frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut signal_check = tokio::time::interval(Duration::from_millis(250));
    signal_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    while !state.should_quit && !STOP_REQUESTED.load(Ordering::Acquire) {
        let wl_fast_tick = state
            .wayland
            .as_ref()
            .is_some_and(wayland::WaylandRuntime::needs_fast_tick);
        tokio::select! {
            _ = async {
                if let Some(wl) = &state.wayland {
                    wl.wait_readable().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                let alive = state
                    .wayland
                    .as_mut()
                    .is_none_or(|wl| {
                        let ok = wl.dispatch_events();
                        if ok {
                            wl.render_dirty();
                        }
                        ok
                    });
                if !alive {
                    state.wayland = None;
                }
            }
            _ = async {
                if wl_fast_tick {
                    frame_tick.tick().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                let alive = state.wayland.as_mut().is_none_or(|wl| {
                    let ok = wl.dispatch_events();
                    if ok {
                        wl.tick_and_render();
                    }
                    ok
                });
                if !alive {
                    state.wayland = None;
                }
                state.refresh_cached_driver_facts();
            }
            Some(ev) = control_rx.recv() => {
                match ev {
                    ControlEvent::Cli { commands, reply, flushed } => {
                        state.ui_bridge.check_children();
                        let queued = state.ui_bridge.pending_count();
                        let (ok, output) = state.handle_cli_commands(commands);
                        if ok && !state.should_quit && state.ui_bridge.pending_count() > queued {
                            state.ui_bridge.reply_after_registration(reply, output);
                        } else {
                            let _ = reply.send((ok, output));
                            if state.should_quit && !matches!(tokio::time::timeout(Duration::from_secs(1), flushed).await, Ok(Ok(()))) {
                                log::warn!("control: quit acknowledgement was not delivered");
                            }
                        }
                    }
                    ControlEvent::UiConnected { tx } => {
                        // 在出队打开指令前先给出当前位置，覆盖前端冷启动期间发生的移动。
                        popup_anchors.clear();
                        if let Some(wl) = &state.wayland {
                            wl.sync_popup_anchors(&mut popup_anchors);
                            if tx.send(ServerMessage::Push { event: DaemonPush::PopupAnchors { anchors: popup_anchors.clone() } }).is_err() { continue; }
                        }
                        // 先给前端当前快照，避免首次打开快捷输入时按默认目标构建。
                        if tx.send(ServerMessage::Push {event: DaemonPush::StateUpdated { state: state.ui_snapshot() }}).is_ok() {
                            state.ui_bridge.on_connected(tx);
                        }
                    }
                    ControlEvent::UiDisconnected { tx } => {
                        state.ui_bridge.on_disconnected(&tx);
                    }
                    ControlEvent::UiRequest { id, request, reply } => {
                        state.handle_ui_request(id, request, reply);
                    }
                }
            }
            Some(action) = companion_rx.recv() => {
                state.handle_companion_action(action);
            }
            Some(watch) = watch_rx.recv() => {
                match watch {
                    WatchEvent::ConfigChanged => {
                        if let Err(err) = state.reload_configuration() {
                            log::warn!("configuration reload failed: {err}");
                        }
                    }
                    WatchEvent::CredentialsChanged => {
                        if file_watch::should_retry_after_credentials(state.last_bridge_status.as_ref()) {
                            if let Some(rt) = &state.runtime {
                                rt.reconnect_dsh();
                            }
                        }
                    }
                    WatchEvent::PetAssetsChanged => {
                        if let Some(wl) = &mut state.wayland {
                            if wl.promote_pet_if_available(&state.config) {
                                state.sync_flags();
                                state.push_state_if_ui_connected();
                            }
                        }
                    }
                }
            }
            Some(tray_act) = tray_rx.recv() => {
                match tray_act {
                    TrayAction::OpenMain => state.show_dsh_main(),
                    TrayAction::QuickPrompt => { state.handle_cli_commands(vec![CliCommand::TogglePrompt]); }
                    TrayAction::BigBang => { state.handle_cli_commands(vec![CliCommand::BigBang]); }
                    TrayAction::Settings => { state.handle_cli_commands(vec![CliCommand::OpenSettings { page: None }]); }
                    TrayAction::ResetPosition => {
                        if let Some(wl) = &mut state.wayland {
                            wl.reset_companion_position();
                            state.refresh_cached_driver_facts();
                        }
                    }
                    TrayAction::ReloadConfig => {
                        if let Err(error) = state.reload_configuration() {
                            log::warn!("tray: configuration reload failed: {error}");
                        }
                    }
                    TrayAction::Reconnect => {
                        if let Some(rt) = &state.runtime {
                            rt.reconnect_dsh();
                        }
                    }
                    TrayAction::Quit => state.should_quit = true,
                }
            }
            Some(req) = driver_rx.recv() => {
                match req {
                    DriverRequest::Apply { effect, reply } => {
                        if let DriverEffect::WorkStatus(work) = &effect {
                            state.handle_bot_event(work_event(work));
                            let _ = reply.send(Ok(Default::default()));
                        } else {
                            let res = match &mut state.wayland {
                                Some(wl) => wl.apply_driver_effect(&effect),
                                None => Err(driver::protocol::ProtocolError::new(
                                    driver::protocol::ErrorCode::NoPet,
                                    "no desktop companion is running",
                                )),
                            };
                            state.refresh_cached_driver_facts();
                            let _ = reply.send(res);
                        }
                    }
                    DriverRequest::Facts { reply } => {
                        let facts = state
                            .wayland
                            .as_ref()
                            .map(WaylandRuntime::driver_facts)
                            .unwrap_or_else(|| DriverFacts {
                                companion: "none".to_owned(),
                                pets: Vec::new(),
                                work_state: None,
                            });
                        let _ = reply.send(facts);
                    }
                }
            }
            Some(rt_ev) = backend_rx.recv() => {
                match rt_ev {
                    RuntimeEvent::Bridge(event) => {
                        if let Some(rt) = &mut state.runtime {
                            rt.on_bridge_event(&event);
                        }
                        if let BridgeEvent::Session(session @ (SessionEvent::Working { .. } | SessionEvent::Removed { .. } | SessionEvent::Done { .. })) = &event {
                            state.ui_bridge.dismiss_toast(BackendId::Dsh, Some(session.session_id()));
                        }
                        // 提交回执属于快捷输入，即使没有可见桌宠也要且只能投递一次。
                        match &event {
                            BridgeEvent::PromptSubmitted { .. } => state.ui_bridge.push_if_connected(DaemonPush::PromptSubmitted),
                            BridgeEvent::PromptFailed { error } => state.ui_bridge.push_if_connected(DaemonPush::PromptFailed {
                                reason: error.render(i18n::active()),
                            }),
                            _ => if let Some(wl) = &mut state.wayland { wl.on_bridge_event(&event); },
                        }
                        if let BridgeEvent::Status(status) = &event {
                            let snap = BridgeSnapshot::from(status);
                            state.last_bridge_status = Some(snap.clone());
                            if matches!(snap, BridgeSnapshot::Connected) {
                                state.ui_bridge.dismiss_toast(BackendId::Dsh, None);
                                let mut ui_st = ui_state::load_state();
                                if !ui_st.widget_hint_shown {
                                    if let Some(wl) = &mut state.wayland {
                                        wl.announce(&i18n::t("core.hint.pet_text"));
                                        ui_st.widget_hint_shown = true;
                                        let _ = ui_state::save_state(&ui_st);
                                    }
                                }
                            }
                        }
                    }
                    RuntimeEvent::Bot(id, event) => {
                        if state.config.backends.enabled_ids().contains(&id) {
                            state.handle_bot_event(event);
                        }
                    }
                    RuntimeEvent::PromptDone(res) => {
                        match res {
                            Ok(()) => state.ui_bridge.push_if_connected(DaemonPush::PromptSubmitted),
                            Err(reason) => state.ui_bridge.push_if_connected(DaemonPush::PromptFailed { reason }),
                        }
                    }
                    RuntimeEvent::CommandFinished {
                        request_id,
                        reply,
                        snapshot,
                        mut error,
                        enable_config,
                        resync_streams,
                    } => {
                        if error.is_none() {
                            if let Some((backend_id, enable)) = enable_config {
                                if let Err(detail) = state.set_backend_enabled(backend_id, enable) {
                                    error = Some(bot_glance_shared::ipc::BackendOpErrorDto {
                                        action: format!("config:{backend_id}"),
                                        stage: "config".to_owned(),
                                        detail,
                                    });
                                    // absorb_snapshot 依据实际生效的配置和上次的 Bot 列表恢复。
                                }
                            } else if resync_streams {
                                if let Some(rt) = &mut state.runtime {
                                    let disabled = rt.apply_streams_from_config(&state.config);
                                    for id in disabled {
                                        state.clear_backend_state(id);
                                    }
                                }
                            }
                        }
                        if let Some(rt) = &mut state.runtime {
                            rt.absorb_snapshot(&snapshot);
                        }
                        let ui_state = state.ui_snapshot();
                        if let (Some(req_id), Some(tx)) = (request_id, reply) {
                            let _ = tx.send(ServerMessage::Response {
                                id: req_id,
                                ok: error.is_none(),
                                error: error.as_ref().map(|e| e.detail.clone()),
                                op_error: error,
                                state: Some(ui_state.clone()),
                            });
                        }
                        state.ui_bridge.push_if_connected(DaemonPush::StateUpdated {
                            state: ui_state,
                        });
                    }
                }
            }
            _ = signal_check.tick() => {
                state.ui_bridge.check_children();
                if STOP_REQUESTED.load(Ordering::Acquire) {
                    log::info!("bot-glance daemon received termination signal; shutting down");
                    state.should_quit = true;
                }
            }
        }
        // 统一覆盖指针、抛掷、漫游、驱动定位、归位和输出热插拔，不为位置变化启动 GTK。
        if state.ui_bridge.is_connected()
            && state
                .wayland
                .as_ref()
                .is_some_and(|wl| wl.sync_popup_anchors(&mut popup_anchors))
        {
            state.ui_bridge.push_if_connected(DaemonPush::PopupAnchors {
                anchors: popup_anchors.clone(),
            });
        }
    }

    state.ui_bridge.shutdown_ui();
    driver::shutdown();
    let _ = std::fs::remove_file(&control_socket);
    if startup_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsh_window_requires_an_enabled_backend_and_a_supported_frontend() {
        let mut config = Config::default();
        for frontend in dsh_frontend::SUPPORTED {
            config.dsh.frontend = (*frontend).to_owned();
            config.backends.dsh.enabled = false;
            assert!(!build_window_router(&config).is_available(BackendId::Dsh));
            config.backends.dsh.enabled = true;
            assert!(build_window_router(&config).is_available(BackendId::Dsh));
        }
        config.dsh.frontend = "unsupported".to_owned();
        assert!(!build_window_router(&config).is_available(BackendId::Dsh));
    }

    #[test]
    fn cli_parses_all_supported_commands_and_rejects_unknown() {
        let parsed = parse_command_line([
            OsString::from("--open-settings"),
            OsString::from("--status"),
            OsString::from("--open-session"),
            OsString::from("sess-1"),
            OsString::from("--toggle-prompt"),
            OsString::from("--big-bang"),
            OsString::from("--quit"),
        ])
        .expect("parse valid args");
        assert_eq!(parsed.len(), 6);
        assert!(parse_command_line([OsString::from("--bogus")]).is_err());
    }
}

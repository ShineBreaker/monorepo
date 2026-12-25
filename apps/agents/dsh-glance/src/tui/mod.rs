//! `dsh-glance --tui` 终端形态入口：参数校验、终端装配与主事件循环。

pub mod app;
pub mod bridge;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod error;
pub mod files;
pub mod fuzzy;
pub mod input;
pub mod markdown;
pub mod native;
pub mod native_bridge;
pub mod osc7501;
pub mod render;
pub mod status;
pub mod terminal;
pub mod theme;

use app::{App, AppInit};
use config::TuiRuntimeConfig;
use error::{SecretRedactor, UiError};
use native_bridge::NativeBridgeHandle;
use status::StatusEmitter;
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;
use url::Url;

/// 接受 `--tui` 或 `--tui <目录>`；第二个参数不能是另一个选项。
fn parse_tui_arguments(arguments: &[OsString]) -> Result<Option<PathBuf>, ()> {
    match arguments {
        [tui] if tui.to_str() == Some("--tui") => Ok(None),
        [tui, directory]
            if tui.to_str() == Some("--tui")
                && directory.to_str().is_some_and(|value| !value.is_empty())
                && !directory.to_string_lossy().starts_with('-') =>
        {
            Ok(Some(PathBuf::from(directory)))
        }
        _ => Err(()),
    }
}

#[cfg(test)]
fn valid_arguments(arguments: &[OsString]) -> bool {
    parse_tui_arguments(arguments).is_ok()
}

fn initial_workspace_directory(
    explicit: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(PathBuf, bool), ()> {
    let Some(explicit) = explicit else {
        let current = std::env::current_dir().map_err(|_| ())?;
        return Ok((native::normalize_directory(&current), false));
    };
    let raw = explicit.to_string_lossy();
    let expanded = native::expand_home(&raw);
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir().map_err(|_| ())?.join(expanded)
    };
    let normalized = native::normalize_directory(&absolute);
    if !normalized.is_dir() {
        return Err(());
    }
    let _ = env;
    Ok((normalized, true))
}

fn resolve_runtime(
    config_path: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<TuiRuntimeConfig, error::UiError> {
    config::resolve(config_path.as_deref(), env)
}

pub fn run(
    arguments: Vec<OsString>,
    config_path: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
) -> u8 {
    let explicit_dir = match parse_tui_arguments(&arguments) {
        Ok(directory) => directory,
        Err(()) => {
            eprintln!("{}", crate::i18n::t("tui.cli.tui_only"));
            return 2;
        }
    };
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("{}", crate::i18n::t("tui.error.not_a_tty"));
        return 1;
    }
    let (initial_dir, ask_workspace_on_load) = match initial_workspace_directory(explicit_dir, env)
    {
        Ok(value) => value,
        Err(()) => {
            eprintln!("{}", crate::i18n::t("tui.native.directory.invalid_start"));
            return 2;
        }
    };
    let resolved = resolve_runtime(config_path, env);
    let emitter = StatusEmitter::new(std::io::stdout().is_terminal(), env);
    let mut native_start_error: Option<UiError> = None;
    let mut native_bridge_config: Option<(Url, SecretRedactor)> = None;
    let mut runtime_endpoint = None;
    let mut app = match &resolved {
        Ok(runtime) => {
            let redactor = SecretRedactor::new(
                runtime
                    .endpoint
                    .as_ref()
                    .ok()
                    .map(|endpoint| endpoint.token.clone()),
            );
            let (endpoint_display, binding_error) = match &runtime.endpoint {
                Ok(endpoint) => (Some(endpoint.base_url.clone()), None),
                Err(error) => (None, Some(*error)),
            };
            runtime_endpoint = runtime.endpoint.as_ref().ok().cloned();
            native_bridge_config = Some((runtime.dsh_base.clone(), redactor.clone()));
            let mut app = App::new(AppInit {
                preferred_bot_id: runtime.preferred_bot_id.clone(),
                config_missing: runtime.config_missing,
                redactor,
                osc_enabled: emitter.is_enabled(),
                endpoint_display,
                config_error: binding_error.map(UiError::Binding),
            });
            app.no_color = env("NO_COLOR").is_some_and(|value| !value.is_empty());
            app
        }
        Err(error) => {
            native_start_error = Some(error.clone());
            let mut app = App::new(AppInit {
                preferred_bot_id: String::new(),
                config_missing: false,
                redactor: SecretRedactor::none(),
                osc_enabled: false,
                endpoint_display: None,
                config_error: Some(error.clone()),
            });
            app.no_color = env("NO_COLOR").is_some_and(|value| !value.is_empty());
            app
        }
    };
    app.enable_workspace_mode(initial_dir, ask_workspace_on_load, native_start_error);
    let mut emitter = emitter;
    terminal::install_signal_handlers();
    let mut session = match terminal::TerminalSession::<terminal::RealTerminalBackend>::enter(
        terminal::RealTerminalBackend,
    ) {
        Ok(session) => session,
        Err(error) => {
            let text = error.to_string();
            eprintln!(
                "{}",
                crate::i18n::t_args("tui.error.terminal_init", &[("error", text.as_str())])
            );
            return 1;
        }
    };
    let bridge = runtime_endpoint.map(bridge::spawn);
    let native_bridge =
        native_bridge_config.map(|(base, redactor)| native_bridge::spawn(base, redactor));
    let exit_code = event_loop(
        &mut session,
        &mut app,
        &mut emitter,
        bridge.as_ref(),
        native_bridge.as_ref(),
    );
    session.leave();
    if let Some(bridge) = &bridge {
        bridge.shutdown();
    }
    if let Some(bridge) = &native_bridge {
        bridge.shutdown();
    }
    exit_code
}

/// 空闲时最长等待（毫秒）：流式 run 期间缩短，让增量尽快上屏。
fn poll_timeout(busy: bool) -> Duration {
    if busy {
        Duration::from_millis(16)
    } else {
        Duration::from_millis(100)
    }
}

fn external_editor() -> String {
    ["EDITOR", "VISUAL"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "vi".to_owned())
}

fn write_private_editor_file(initial: &str) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let path = directory.join(format!(
        "dsh-glance-prompt-{}-{stamp}.md",
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    if let Err(error) = file.write_all(initial.as_bytes()) {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

fn run_external_editor(
    session: &mut terminal::TerminalSession<terminal::RealTerminalBackend>,
    app: &mut App,
    initial: String,
) -> Result<(), ()> {
    let Ok(path) = write_private_editor_file(&initial) else {
        app.set_toast(crate::i18n::t("tui.toast.editor_failed"));
        return Ok(());
    };
    let editor = external_editor();
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or("vi");
    session.suspend();
    let status = std::process::Command::new(program)
        .args(parts)
        .arg(&path)
        .status();
    let edited = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    session.resume().map_err(|_| ())?;
    app.reset_terminal_bg_cache();
    match (status, edited) {
        (Ok(status), Some(text)) if status.success() => {
            let cleaned = text
                .strip_suffix('\n')
                .map(|value| value.strip_suffix('\r').unwrap_or(value))
                .unwrap_or(&text)
                .to_owned();
            app.apply_external_editor_result(cleaned);
            app.set_toast(crate::i18n::t("tui.toast.editor_done"));
        }
        _ => app.set_toast(crate::i18n::t("tui.toast.editor_failed")),
    }
    Ok(())
}

fn event_loop(
    session: &mut terminal::TerminalSession<terminal::RealTerminalBackend>,
    app: &mut App,
    emitter: &mut StatusEmitter,
    bridge: Option<&bridge::BridgeHandle>,
    native_bridge: Option<&NativeBridgeHandle>,
) -> u8 {
    // 脏标记：只有状态真的变化（bridge 事件、按键、粘贴、缩放、鼠标）才重绘。
    let mut redraw = true;
    let mut last_spin = std::time::Instant::now();
    loop {
        if let Some(bridge) = bridge {
            while let Some(event) = bridge.try_recv_event() {
                app.on_bridge_event(event);
                redraw = true;
            }
        }
        if let Some(native) = native_bridge {
            while let Some(event) = native.try_recv_event() {
                app.on_native_event(event);
                redraw = true;
            }
        }
        for command in app.drain_commands() {
            if let Some(bridge) = bridge {
                let _ = bridge.commands().try_send(command);
            }
        }
        for command in app.drain_native_commands() {
            if let Some(bridge) = native_bridge {
                let _ = bridge.commands().try_send(command);
            }
        }
        if let Some(initial) = app.take_external_editor_request() {
            if run_external_editor(session, app, initial).is_err() {
                return 1;
            }
            redraw = true;
        }
        let now = std::time::Instant::now();
        if app.tick(now) {
            redraw = true;
        }
        let busy = app.active_run.is_some()
            || (app.mode == app::ChatMode::Workspace && app.native.running);
        if busy {
            if now.duration_since(last_spin) >= Duration::from_millis(100) {
                app.spin_tick = app.spin_tick.wrapping_add(1);
                last_spin = now;
                redraw = true;
            }
        } else {
            last_spin = now;
        }
        if redraw {
            let Some(terminal) = session.terminal_mut() else {
                return 1;
            };
            if terminal.draw(|frame| render::draw(frame, app)).is_err() {
                return 1;
            }
            redraw = false;
        }
        for sequence in app.drain_osc() {
            let _ = emitter.write_sequence(&sequence);
        }
        for sequence in app.drain_terminal_osc() {
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            let _ = lock.write_all(sequence.as_bytes());
            let _ = lock.flush();
        }
        if let Some(reason) = app.take_quit() {
            return reason.exit_code();
        }
        if let Some(code) = terminal::take_signal_exit() {
            return code;
        }
        match crossterm::event::poll(poll_timeout(busy)) {
            Ok(true) => match crossterm::event::read() {
                Ok(crossterm::event::Event::Key(key)) => {
                    app.on_key(key);
                    if app.mode == app::ChatMode::Workspace {
                        app.sync_osc();
                    }
                    redraw = true;
                }
                Ok(crossterm::event::Event::Resize(width, height)) => {
                    app.set_viewport(width, height);
                    app.on_resize();
                    redraw = true;
                }
                Ok(crossterm::event::Event::Paste(text)) => {
                    app.on_paste(text);
                    redraw = true;
                }
                Ok(crossterm::event::Event::Mouse(mouse)) => {
                    let ignored = matches!(mouse.kind, crossterm::event::MouseEventKind::Moved);
                    app.on_mouse(mouse);
                    if app.mode == app::ChatMode::Workspace {
                        app.sync_osc();
                    }
                    if !ignored {
                        redraw = true;
                    }
                }
                Ok(_) => {}
                Err(_) => return 1,
            },
            Ok(false) => {}
            Err(_) => return 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{poll_timeout, resolve_runtime, valid_arguments};
    use crate::tui::error::UiError;
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::time::Duration;

    fn args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_tui_and_optional_directory_arguments_are_accepted() {
        assert!(valid_arguments(&args(&["--tui"])));
        assert!(valid_arguments(&args(&["--tui", "/tmp/project"])));
        assert!(!valid_arguments(&args(&[])));
        assert!(!valid_arguments(&args(&["--tui", "--open-main"])));
        assert!(!valid_arguments(&args(&["--tui", "--tui"])));
        assert!(!valid_arguments(&args(&["--open-main"])));
        assert!(!valid_arguments(&args(&["--open-session", "--tui"])));
        assert!(!valid_arguments(&args(&["--tui", "/tmp/a", "extra"])));
    }

    #[test]
    fn runtime_resolution_uses_injected_env_without_touching_process_env() {
        let lookup = |key: &str| match key {
            "DS_BOT_API_ENDPOINT" => Some("http://127.0.0.1:17830".to_owned()),
            _ if key == crate::ds_bot::TOKEN_ENV => Some("injected-token".to_owned()),
            _ => None,
        };
        let missing = PathBuf::from("/nonexistent-dsh-glance-tui-test/config.toml");
        let runtime = resolve_runtime(Some(missing), &lookup).expect("fallback config");
        assert!(runtime.config_missing);
        assert_eq!(
            runtime.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:17830"
        );
        assert_eq!(
            runtime.endpoint.as_ref().expect("binding").token,
            "injected-token"
        );
    }

    #[test]
    fn poll_timeout_shortens_while_a_run_is_active() {
        assert_eq!(poll_timeout(true), Duration::from_millis(16));
        assert_eq!(poll_timeout(false), Duration::from_millis(100));
    }

    #[test]
    fn runtime_resolution_maps_missing_config_dir() {
        let error = resolve_runtime(None, &|_| None).expect_err("no dir");
        assert!(matches!(
            error,
            UiError::Config(crate::tui::error::ConfigProblem::NoDir)
        ));
    }
}

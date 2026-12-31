pub mod auth;
pub mod blur;
pub mod config;
pub mod connection;
pub mod crash;
pub mod debug;
pub mod dsh_client;
pub mod dsh_link;
pub mod file_watch;
pub mod i18n;
pub mod icons;
pub mod logging;
pub mod main_window;
pub mod onboarding;
pub mod retry;
pub mod style;
pub mod window_types;

use crate::main_window::{BridgeSnapshot, MainWindow};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

const APPLICATION_ID: &str = "org.dsh.Glance";

static RESIDENT: OnceLock<()> = OnceLock::new();
static CONNECTION_GEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static CONFIG: RefCell<Option<Rc<config::Config>>> = const { RefCell::new(None) };
    static APPLICATION: RefCell<Option<gtk4::Application>> = const { RefCell::new(None) };
    static MAIN_WINDOW: RefCell<Option<Rc<MainWindow>>> = const { RefCell::new(None) };
    static LAST_BRIDGE_STATUS: RefCell<Option<BridgeSnapshot>> = const { RefCell::new(None) };
    static STATUS_SENDER: RefCell<Option<async_channel::Sender<BridgeSnapshot>>> =
        const { RefCell::new(None) };
    static RECEIVER_STARTED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
#[allow(
    dead_code,
    reason = "shared GTK test helpers used by different test modules"
)]
pub(crate) mod test_ui {
    use gtk4::gio::prelude::*;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::OnceLock;
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    use std::time::{Duration, Instant};

    type Job = Box<dyn FnOnce() + Send + 'static>;

    /// `/proc/<pid>/stat` 形如 `pid (comm) state ppid …`，comm 里可能有空格和括号。
    fn split_stat(stat: &str) -> (&str, &str) {
        let open = stat.find('(').unwrap_or(0);
        let close = stat.rfind(')').unwrap_or(stat.len());
        let comm = &stat[open + 1..close];
        let ppid = stat[close + 1..].split_whitespace().nth(1).unwrap_or("");
        (comm, ppid)
    }

    /// 本进程的后代里由 WebKit 拉起的辅助进程。页面进程可能隔着 WebKit 沙箱（bwrap）那一层，
    /// 所以顺着进程树找，而不是只看直接子进程。
    pub(crate) fn webkit_processes() -> Vec<(u32, String)> {
        let me = std::process::id();
        let table: Vec<(u32, u32, String)> = std::fs::read_dir("/proc")
            .map(|entries| {
                entries
                    .flat_map(|entry| entry.ok())
                    .filter_map(|entry| {
                        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                        let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
                        let (comm, ppid) = split_stat(&stat);
                        Some((pid, ppid.parse().ok()?, comm.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut family = vec![me];
        while let Some(found) = table
            .iter()
            .find(|(pid, ppid, _)| family.contains(ppid) && !family.contains(pid))
        {
            family.push(found.0);
        }
        table
            .into_iter()
            .filter(|(pid, _, _)| family.contains(pid))
            .filter(|(_, _, comm)| comm.starts_with("WebKit"))
            .map(|(pid, _, comm)| (pid, comm))
            .collect()
    }

    /// 进程里唯一允许碰 GTK 的线程。
    fn gtk_thread() -> &'static Sender<Job> {
        static SENDER: OnceLock<Sender<Job>> = OnceLock::new();
        SENDER.get_or_init(|| {
            let (sender, jobs) = channel::<Job>();
            let context = glib::MainContext::default();
            std::thread::Builder::new()
                .name("gtk-test".to_owned())
                .spawn(move || {
                    gtk4::init().expect("GTK initializes");
                    // 守卫活到线程结束：默认主上下文始终由这个线程驱动。
                    let _owner = context
                        .acquire()
                        .expect("the GTK test thread owns the default main context");
                    loop {
                        context.iteration(true);
                        while let Ok(job) = jobs.try_recv() {
                            job();
                        }
                    }
                })
                .expect("the GTK test thread starts");
            sender
        })
    }

    /// 在 GTK 线程上运行 `body` 并返回它的值；`body` 里的断言失败会原样 panic 回调用线程。
    /// 返回 `None` 只表示没有显示服务器，调用方据此跳过。
    pub(crate) fn on_gtk_thread<R: Send + 'static>(
        body: impl FnOnce() -> R + Send + 'static,
    ) -> Option<R> {
        if skip_without_display() {
            return None;
        }
        let (done, result) = channel();
        let delivered = gtk_thread().send(Box::new(move || {
            let _ = done.send(catch_unwind(AssertUnwindSafe(body)));
        }));
        if delivered.is_err() {
            eprintln!("skipped: the GTK test thread is gone");
            return None;
        }
        glib::MainContext::default().wakeup();
        match result.recv() {
            Ok(Ok(value)) => Some(value),
            Ok(Err(panic)) => resume_unwind(panic),
            Err(_) => panic!("the GTK test thread dropped the result without reporting"),
        }
    }

    /// 没有显示服务器的环境（CI、容器）直接跳过，不算失败。
    pub(crate) fn skip_without_display() -> bool {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            eprintln!("skipped: no display");
            return true;
        }
        false
    }

    /// 跑主循环直到条件成立；5 秒仍未成立视为失败。只能在 GTK 线程上调用。
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    pub(crate) fn spin_until(mut condition: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the window"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 一个已经 startup 的应用：`ApplicationWindow` 要求这一点。
    /// 没有 D-Bus 会话总线（部分 CI）时返回 None，调用方跳过测试。
    pub(crate) fn registered_application(id: &str) -> Option<gtk4::Application> {
        let app = gtk4::Application::new(Some(id), gtk4::gio::ApplicationFlags::empty());
        app.register(gtk4::gio::Cancellable::NONE).ok()?;
        Some(app)
    }

    /// 系统的明暗偏好。GTK 4.20 起的属性，gtk-rs 0.10 的 feature 没开到这里，只能按名字读写。
    const COLOR_SCHEME: &str = "gtk-interface-color-scheme";

    /// GTK 的明暗只在真机测试里改；离开作用域时改回去。
    pub(crate) struct RestoreTheme {
        theme: Option<glib::GString>,
        prefer_dark: bool,
        scheme: glib::Value,
    }

    #[allow(
        deprecated,
        reason = "gtk4-rs 0.10 marks the GTK theme preference helpers deprecated while GTK 4.20+ still provides them"
    )]
    impl RestoreTheme {
        pub(crate) fn light() -> Self {
            Self::switch("light", false, "Default:light")
        }

        pub(crate) fn dark() -> Self {
            Self::switch("dark", true, "Default:dark")
        }

        /// 三处一起切：样式表的媒体查询看系统偏好，主题变体和 WebKit 报给页面的
        /// `prefers-color-scheme` 看另两处。
        fn switch(scheme: &str, prefer_dark: bool, theme: &str) -> Self {
            let settings = gtk4::Settings::default().expect("the display is open");
            settings
                .find_property(COLOR_SCHEME)
                .expect("this check needs GTK 4.20 or newer");
            let scheme = glib::EnumClass::with_type(settings.property_value(COLOR_SCHEME).type_())
                .and_then(|class| class.to_value_by_nick(scheme))
                .unwrap_or_else(|| panic!("the color scheme has a {scheme} value"));
            let previous = Self {
                theme: settings.gtk_theme_name(),
                prefer_dark: settings.is_gtk_application_prefer_dark_theme(),
                scheme: settings.property_value(COLOR_SCHEME),
            };
            settings.set_property(COLOR_SCHEME, &scheme);
            settings.set_gtk_application_prefer_dark_theme(prefer_dark);
            settings.set_gtk_theme_name(Some(theme));
            previous
        }
    }

    #[allow(
        deprecated,
        reason = "RestoreTheme::drop mirrors switch() and restores the same GTK theme preference helpers"
    )]
    impl Drop for RestoreTheme {
        fn drop(&mut self) {
            let settings = gtk4::Settings::default().expect("the display is open");
            settings.set_gtk_theme_name(self.theme.as_deref());
            settings.set_gtk_application_prefer_dark_theme(self.prefer_dark);
            settings.set_property(COLOR_SCHEME, &self.scheme);
        }
    }
}

/// 命令行参数：dsh-glance 只接受 `dsh://` 深链与帮助/版本参数。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Open,
    Session(String),
    Help,
    Version,
}

pub fn parse_command_line<I>(arguments: I) -> Result<Vec<Command>, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut commands = Vec::new();
    for argument in arguments {
        let Some(value) = argument.to_str() else {
            return Err(i18n::t("core.cli.invalid_utf8"));
        };
        match value {
            "--help" | "-h" => commands.push(Command::Help),
            "--version" | "-V" => commands.push(Command::Version),
            other if other.starts_with("dsh://") => match dsh_link::parse(other) {
                Ok(dsh_link::DshLink::Open) => commands.push(Command::Open),
                Ok(dsh_link::DshLink::Session(id)) => commands.push(Command::Session(id)),
                Err(reason) => {
                    return Err(i18n::t_args(
                        "core.cli.unknown_argument",
                        &[("other", reason.as_str())],
                    ))
                }
            },
            other if other.starts_with('-') => {
                return Err(i18n::t_args(
                    "core.cli.unknown_argument",
                    &[("other", other)],
                ))
            }
            // 桌面入口可能直接传一个 dsh:// 之外的本机路径？拒绝，交互只走 dsh://。
            other => {
                return Err(i18n::t_args(
                    "core.cli.unknown_argument",
                    &[("other", other)],
                ))
            }
        }
    }
    Ok(commands)
}

fn sanitize_guix_locpath() {
    let Some(value) = std::env::var_os("GUIX_LOCPATH") else {
        return;
    };
    let mut changed = false;
    let entries: Vec<PathBuf> = std::env::split_paths(&value)
        .map(|entry| match std::fs::canonicalize(&entry) {
            Ok(real) if real != entry => {
                changed = true;
                real
            }
            _ => entry,
        })
        .collect();
    if changed {
        if let Ok(normalized) = std::env::join_paths(entries) {
            std::env::set_var("GUIX_LOCPATH", normalized);
        }
    }
}

fn current_config() -> Rc<config::Config> {
    CONFIG.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(Rc::clone)
            .unwrap_or_else(|| Rc::new(config::Config::default()))
    })
}

fn load_config() -> Rc<config::Config> {
    let config = match config::Config::load() {
        Ok(config) => config,
        Err(error) => {
            log::error!("配置无法加载，暂用默认配置：{error}");
            config::Config::default()
        }
    };
    Rc::new(config)
}

fn main() -> glib::ExitCode {
    sanitize_guix_locpath();
    debug::init_from_env();
    logging::init();
    crash::init();
    let config_path = config::config_path().unwrap_or_default();
    let env_lookup = |key: &str| std::env::var(key).ok();
    i18n::set_active(i18n::resolve_process_locale(&env_lookup, &config_path));
    let application = gtk4::Application::builder()
        .application_id(APPLICATION_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    application.connect_activate(activate);
    application.connect_command_line(|application, command_line| {
        let remote = command_line.is_remote();
        let arguments = command_line
            .arguments()
            .into_iter()
            .skip(1)
            .collect::<Vec<_>>();
        log::debug!("command line received, remote={remote}: {arguments:?}");
        let commands = match parse_command_line(arguments) {
            Ok(commands) => commands,
            Err(message) => {
                command_line.printerr_literal(&format!("{message}\n"));
                return glib::ExitCode::FAILURE;
            }
        };
        application.activate();
        let exit = glib::ExitCode::SUCCESS;
        for command in commands {
            match command {
                Command::Open => show_main_window(),
                Command::Session(session_id) => open_session(&session_id),
                Command::Help => {
                    command_line.print_literal(&format!("{}\n", usage_text()));
                }
                Command::Version => {
                    command_line
                        .print_literal(&format!("dsh-glance {}\n", env!("CARGO_PKG_VERSION")));
                }
            }
        }
        if !remote {
            // 第一个实例以无参数启动时也要把窗口显示出来。
            show_main_window();
        }
        exit
    });
    application.run()
}

fn usage_text() -> String {
    i18n::t("core.cli.usage")
}

fn activate(application: &gtk4::Application) {
    if RESIDENT.set(()).is_err() {
        log::debug!("dsh-glance re-activated");
        show_main_window();
        return;
    }
    std::mem::forget(application.hold());
    gtk4::Window::set_default_icon_name("dsh-glance");
    log::info!("dsh-glance activated");
    APPLICATION.with(|slot| *slot.borrow_mut() = Some(application.clone()));
    log::info!("{}", blur::describe(gtk4::gdk::Display::default().as_ref()));
    let config = load_config();
    CONFIG.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&config)));
    file_watch::install(
        Rc::new(reload_configuration),
        Rc::new(on_credentials_changed),
    );
    start_status_receiver();
    ensure_main_window(application, &config);
    let window = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    if let Some(window) = &window {
        let state = onboarding::load_state();
        if !state.onboarding_completed {
            window.require_onboarding();
        }
        if let Some(status) = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone()) {
            window.on_bridge_status(&status);
        }
        window.show();
    }
    refresh_plugin_in_background(config.dsh.home.clone());
    request_connection();
}

fn ensure_main_window(
    application: &gtk4::Application,
    config: &Rc<config::Config>,
) -> Rc<MainWindow> {
    if let Some(window) = MAIN_WINDOW.with(|slot| slot.borrow().clone()) {
        return window;
    }
    let window = MainWindow::new(application, config, || {
        request_connection();
    });
    MAIN_WINDOW.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&window)));
    window
}

fn show_main_window() {
    let Some(application) = APPLICATION.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let config = current_config();
    let window = ensure_main_window(&application, &config);
    if let Some(status) = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone()) {
        window.on_bridge_status(&status);
    }
    window.show();
}

fn open_session(session_id: &str) {
    let Some(application) = APPLICATION.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let config = current_config();
    let window = ensure_main_window(&application, &config);
    if let Some(status) = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone()) {
        window.on_bridge_status(&status);
    }
    window.show();
    window.open_session(session_id);
}

fn reload_configuration() {
    let config = load_config();
    let previous_url = CONFIG.with(|slot| slot.borrow().as_ref().map(|cfg| cfg.dsh.url.clone()));
    let previous_language =
        CONFIG.with(|slot| slot.borrow().as_ref().map(|cfg| cfg.ui.language.clone()));
    if previous_url.as_ref() != Some(&config.dsh.url) {
        log::info!("dsh.url changed; reconnecting to the new DSH base");
    }
    if previous_language.as_ref() != Some(&config.ui.language) {
        log::info!("ui.language changed; restart dsh-glance to apply it");
    }
    CONFIG.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&config)));
    if let Some(window) = MAIN_WINDOW.with(|slot| slot.borrow().clone()) {
        window.apply_config(&config.main_window);
    }
    if previous_url.as_ref() != Some(&config.dsh.url) {
        request_connection();
    }
}

fn start_status_receiver() {
    if RECEIVER_STARTED.with(|slot| slot.replace(true)) {
        return;
    }
    let (sender, receiver) = async_channel::unbounded::<BridgeSnapshot>();
    STATUS_SENDER.with(|slot| *slot.borrow_mut() = Some(sender));
    glib::MainContext::default().spawn_local(async move {
        while let Ok(status) = receiver.recv().await {
            LAST_BRIDGE_STATUS.with(|slot| *slot.borrow_mut() = Some(status.clone()));
            if let Some(window) = MAIN_WINDOW.with(|slot| slot.borrow().clone()) {
                window.on_bridge_status(&status);
            }
        }
    });
}

fn request_connection() {
    let Some(sender) = STATUS_SENDER.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let config = current_config();
    let generation = CONNECTION_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    connection::spawn((*config).clone(), generation, move |status| {
        if CONNECTION_GEN.load(Ordering::SeqCst) == generation {
            let _ = sender.send_blocking(status);
        }
    });
}

/// 凭据文件变化：只有连接桥已经放弃或停在缺凭据状态才重连。已连接时不能重连：
/// 连接成功会写 `session`，文件监视又会把它当成凭据更新，重连一次写一次就成了死循环。
fn on_credentials_changed() {
    let status = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone());
    file_watch::retry_bridge_after_credentials(status.as_ref(), &request_connection);
}

fn refresh_plugin_in_background(dsh_home: PathBuf) {
    let result = std::thread::Builder::new()
        .name("dsh-glance-plugin-refresh".to_owned())
        .spawn(move || onboarding::refresh_installed_glance_plugin(&dsh_home));
    match result {
        Ok(handle) => {
            let weak = Rc::downgrade(
                &MAIN_WINDOW
                    .with(|slot| slot.borrow().clone())
                    .unwrap_or_else(|| unreachable!("main window exists")),
            );
            // 插件更新完成后页面需要重挂；用主线程轮询线程结果即可。
            glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
                if handle.is_finished() {
                    if let Some(window) = weak.upgrade() {
                        window.reload_after_plugin_update();
                    }
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
        Err(error) => log::warn!("cannot spawn the plugin refresh thread: {error}"),
    }
}

pub(crate) fn open_config_dir() {
    let Ok(path) = config::config_path() else {
        return;
    };
    let Some(dir) = path.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(dir);
    let Ok(url) = url::Url::from_directory_path(dir) else {
        return;
    };
    let _ = gtk4::gio::AppInfo::launch_default_for_uri(
        url.as_str(),
        None::<&gtk4::gio::AppLaunchContext>,
    );
}

#[cfg(test)]
mod tests {
    use super::{parse_command_line, Command, APPLICATION_ID};
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn command_line_accepts_upstream_open_and_plugin_session_extension() {
        assert_eq!(APPLICATION_ID, "org.dsh.Glance");
        assert_eq!(
            parse_command_line(args(&["dsh://open"])),
            Ok(vec![Command::Open])
        );
        assert_eq!(
            parse_command_line(args(&["dsh://open/"])),
            Ok(vec![Command::Open])
        );
        assert_eq!(
            parse_command_line(args(&["dsh://session/session-1"])),
            Ok(vec![Command::Session("session-1".to_owned())])
        );
        assert_eq!(
            parse_command_line(args(&["dsh://session/a%20b"])),
            Ok(vec![Command::Session("a b".to_owned())])
        );
        assert!(parse_command_line(args(&["--open-session", "x"])).is_err());
        assert!(parse_command_line(args(&["dsh://market/install/x"])).is_err());
    }
}

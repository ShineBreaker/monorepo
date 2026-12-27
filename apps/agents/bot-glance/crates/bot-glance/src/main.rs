pub use bot_glance_core::{
    auth, config, ds_bot, dsh_client, i18n, onboarding, retry, session_tracker,
};

pub mod alma_focus;
pub mod backend_runtime;
pub mod blur;
pub mod debug;
pub mod file_watch;
pub mod icons;
pub mod logging;
#[cfg(feature = "dsh-webview")]
pub mod main_window;
#[cfg(not(feature = "dsh-webview"))]
#[path = "main_window_stub.rs"]
pub mod main_window;
pub mod pet;
pub mod settings;
pub mod style;
pub mod tray;
pub mod widget;
pub mod window_types;

use crate::dsh_client::{BridgeEvent, BridgeStatus, SessionEvent, WorkStreamMsg};
use crate::i18n::Localizable;
use gtk4::prelude::*;
use main_window::{BridgeSnapshot, MainWindow};
use std::cell::RefCell;
use std::ffi::OsString;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

const APPLICATION_ID: &str = "org.botglance.App";

/// 常驻部分（保活与连接桥）只初始化一次；之后的激活只负责把界面带到前台。
static RESIDENT: OnceLock<()> = OnceLock::new();

thread_local! {
    /// 激活时加载的配置；连接桥、主窗口和悬浮窗共用同一份。
    static CONFIG: RefCell<Option<Rc<config::Config>>> = const { RefCell::new(None) };

    /// 当前 GTK 应用；插件安装完成后重建原生桌宠时需要它。
    static APPLICATION: RefCell<Option<gtk4::Application>> = const { RefCell::new(None) };

    /// 主窗口连同它的 WebView 都在第一次打开时才创建；只能在 UI 线程上访问。
    static MAIN_WINDOW: RefCell<Option<Rc<MainWindow>>> = const { RefCell::new(None) };

    /// 桌面伴侣：有可用桌宠素材时是桌宠，否则是默认形态的悬浮徽章。
    static COMPANION: RefCell<Option<Companion>> = const { RefCell::new(None) };

    /// 连接桥最近一次报告的状态；主窗口可能晚于那些事件才创建，创建后要补送一次。
    static LAST_BRIDGE_STATUS: RefCell<Option<BridgeSnapshot>> = const { RefCell::new(None) };

    /// 桌面通知栏里的托盘图标；有会话总线和 watcher 时才存在。
    static TRAY: RefCell<Option<tray::Tray>> = const { RefCell::new(None) };

    /// 多后端运行时（共享 BackendManager 与事件流）；应用激活后存在。
    static RUNTIME: RefCell<Option<Rc<backend_runtime::BackendRuntime>>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// 单测用配置路径覆盖：线程局部，避免改动进程环境变量影响并行测试。
    static TEST_CONFIG_PATH: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

/// 桌面伴侣的两种形态：桌宠是增强形态，悬浮徽章是默认/回退形态。
/// 对连接桥事件、快捷输入、提示条与状态报告的入口都在这里统一分发。
#[derive(Clone)]
enum Companion {
    Badge(Rc<widget::Widget>),
    Pet(Rc<pet::PetWorld>),
}

impl Companion {
    fn on_bridge_event(&self, event: &BridgeEvent) {
        match self {
            Self::Badge(widget) => widget.on_bridge_event(event),
            Self::Pet(pet) => pet.on_bridge_event(event),
        }
    }

    fn toggle_prompt(&self) {
        match self {
            Self::Badge(widget) => widget.toggle_prompt(),
            Self::Pet(pet) => pet.toggle_prompt(),
        }
    }

    fn open_big_bang(&self, text: String) {
        match self {
            Self::Badge(widget) => widget.open_big_bang(text),
            Self::Pet(pet) => pet.open_big_bang(text),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Badge(widget) => format!("companion: badge; {}", widget.describe()),
            Self::Pet(pet) => format!("companion: pet; {}", pet.describe()),
        }
    }

    fn on_bot_event(&self, event: &bot_glance_core::backend::BotEvent) {
        match self {
            Self::Badge(widget) => widget.on_bot_event(event),
            Self::Pet(pet) => pet.on_bot_event(event),
        }
    }

    fn on_backend_disabled(&self, backend: bot_glance_core::backend::BackendId) {
        match self {
            Self::Badge(widget) => widget.on_backend_disabled(backend),
            Self::Pet(pet) => pet.on_backend_disabled(backend),
        }
    }

    fn on_prompt_submitted(&self) {
        match self {
            Self::Badge(widget) => widget.on_prompt_submitted(),
            Self::Pet(pet) => pet.on_prompt_submitted(),
        }
    }

    fn on_prompt_failed(&self, reason: &str) {
        match self {
            Self::Badge(widget) => widget.on_prompt_failed(reason),
            Self::Pet(pet) => pet.on_prompt_failed(reason),
        }
    }

    fn announce(&self, text: &str) {
        match self {
            Self::Badge(widget) => {
                widget.announce(text);
            }
            Self::Pet(pet) => {
                pet.announce(text);
            }
        }
    }
}

/// 命令行指令。无参数启动只负责拉起常驻进程，不算指令。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    OpenMain,
    /// 打开（或聚焦）原生设置中心。
    OpenSettings,
    OpenSession(String),
    TogglePrompt,
    BigBang,
    /// 报告主窗口与连接桥此刻的状态，用来排查「窗口怎么没出来」。
    Status,
    /// 在已加载的页面里执行一段脚本并回显结果；只在调试模式点名 `eval` 时可用。
    Eval(String),
    Quit,
}

/// 解析程序名之后的参数；任何无法识别的输入都整条拒绝。
pub fn parse_command_line<I>(arguments: I) -> Result<Vec<Command>, i18n::LocalizedMessage>
where
    I: IntoIterator<Item = OsString>,
{
    let mut commands = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--open-main") => commands.push(Command::OpenMain),
            Some("--open-settings") => commands.push(Command::OpenSettings),
            Some("--open-session") => {
                let session_id = arguments
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        i18n::LocalizedMessage::new("core.cli.open_session_missing_id")
                    })?;
                commands.push(Command::OpenSession(session_id));
            }
            Some("--toggle-prompt") => commands.push(Command::TogglePrompt),
            Some("--big-bang") => commands.push(Command::BigBang),
            Some("--status") => commands.push(Command::Status),
            Some("--eval") => {
                let script = arguments
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| i18n::LocalizedMessage::new("core.cli.eval_missing_script"))?;
                commands.push(Command::Eval(script));
            }
            Some("--quit") => commands.push(Command::Quit),
            Some(other) => {
                return Err(
                    i18n::LocalizedMessage::new("core.cli.unknown_argument").text("other", other)
                )
            }
            None => return Err(i18n::LocalizedMessage::new("core.cli.invalid_utf8")),
        }
    }
    Ok(commands)
}

/// Guix 的 WebKit 补丁会把 `GUIX_LOCPATH` 的每一项用 `--ro-bind-try` 挂进 bwrap；
/// `guix shell` 与 profile 的首项 `…-profile/lib/locale` 常是符号链接，bwrap 拒绝在符号链接目标上挂载，
/// 导致 `xdg-dbus-proxy` 起不来（完成向导后第一次挂载 WebView 时进程直接退出）。
/// 启动时把符号链接解析成真实目录，保留沙箱而不降低安全策略。
fn sanitize_guix_locpath() {
    let Some(value) = std::env::var_os("GUIX_LOCPATH") else {
        return;
    };
    let Some(normalized) = normalize_locpath(&value) else {
        return;
    };
    std::env::set_var("GUIX_LOCPATH", normalized);
}

fn normalize_locpath(value: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    let mut changed = false;
    let entries: Vec<std::path::PathBuf> = std::env::split_paths(value)
        .map(|entry| match std::fs::canonicalize(&entry) {
            Ok(real) if real != entry => {
                changed = true;
                real
            }
            _ => entry,
        })
        .collect();
    changed
        .then(|| std::env::join_paths(entries).ok())
        .flatten()
}

fn main() -> glib::ExitCode {
    // 先于 GTK/WebKit 启动：把 GUIX_LOCPATH 里的符号链接换成真实目录，否则 bwrap 拒绝挂载。
    sanitize_guix_locpath();
    // 必须最先调用：协议跟踪靠环境变量传给 GDK、libwayland 和 Mesa。
    debug::init_from_env();
    logging::init();
    if debug::flags().log {
        log::debug!(
            "bot-glance {} starting (debug: {})",
            env!("CARGO_PKG_VERSION"),
            debug::flags().summary()
        );
        log::debug!("environment:\n{}", logging::environment_summary());
    }
    // 界面语言在创建应用与处理第一条命令行指令之前确定；配置目录不可用时只看环境变量与默认值。
    let config_path = config::config_path().unwrap_or_default();
    let env_lookup = |key: &str| std::env::var(key).ok();
    i18n::set_active(i18n::resolve_process_locale(&env_lookup, &config_path));
    let application = gtk4::Application::builder()
        .application_id(APPLICATION_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    application.connect_activate(|application| {
        if RESIDENT.set(()).is_err() {
            log::debug!("bot-glance re-activated");
            return;
        }
        // 常驻进程：即使暂时没有窗口也保持存活，直到 --quit。
        std::mem::forget(application.hold());
        gtk4::Window::set_default_icon_name("bot-glance");
        log::info!("bot-glance activated");
        APPLICATION.with(|slot| *slot.borrow_mut() = Some(application.clone()));
        // 此时 GDK 已打开默认 display，可以如实报告模糊后端在当前显示服务器上是否可用。
        log::info!("{}", blur::describe(gtk4::gdk::Display::default().as_ref()));
        let config = load_config();
        file_watch::install(
            Rc::new(reload_configuration),
            Rc::new(retry_bridge_after_credentials),
        );
        file_watch::watch_pet_assets(Rc::new(|| {
            promote_to_native_pet_if_available();
        }));
        // 桌面伴侣（桌宠或默认悬浮窗）与托盘永远先建起来：即使没有任何后端启用也能正常使用。
        let actions = shared_actions(application);
        if let Some(companion) = start_companion(application, &config, actions) {
            COMPANION.with(|slot| *slot.borrow_mut() = Some(companion));
        }
        install_tray(application);
        if dsh_main_available() && backend_runtime::startup_opens_main_window(&config) {
            main_window(application).show();
        }
        // 多后端运行时：共享一份 BackendManager；DSH bridge 只在 DSH 启用时启动，
        // Alma 实时流只在 Alma 启用时订阅；都关闭时保持静默常驻。
        match backend_runtime::BackendRuntime::new(&config) {
            Ok(runtime) => {
                RUNTIME.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&runtime)));
                runtime.set_bridge_sink(Rc::new(handle_bridge_event));
                runtime.set_bot_event_sink(Rc::new(handle_bot_event));
                runtime.start_dsh_subscriber();
                runtime.start_event_pump();
                runtime.apply_startup();
            }
            Err(error) => log::error!("多后端运行时初始化失败，后端能力不可用：{error}"),
        }
        if config.backends.dsh.enabled {
            refresh_glance_plugin_in_background(config.dsh.home.clone());
        }
    });
    application.connect_command_line(|application, command_line| {
        let remote = command_line.is_remote();
        // 首个参数是程序名。
        let arguments = command_line
            .arguments()
            .into_iter()
            .skip(1)
            .collect::<Vec<_>>();
        log::debug!("command line received, remote={remote}: {arguments:?}");
        let commands = match parse_command_line(arguments) {
            Ok(commands) => commands,
            Err(message) => {
                command_line.printerr_literal(&format!("{}\n", message.render(i18n::active())));
                return glib::ExitCode::FAILURE;
            }
        };
        // 接管 command-line 后 GIO 不再自动激活，每次调用都要显式激活主实例。
        application.activate();
        for command in commands {
            // 指令由主实例代为执行，它的回答要送回发起命令的这一端。
            if let Some(report) = dispatch(application, command) {
                command_line.print_literal(&format!("{report}\n"));
            }
        }
        glib::ExitCode::SUCCESS
    });
    application.run()
}

/// 执行一条指令；需要回显给调用方的文本作为返回值。
fn dispatch(application: &gtk4::Application, command: Command) -> Option<String> {
    match command {
        Command::OpenMain => {
            if dsh_main_available() {
                main_window(application).show();
            } else {
                log::info!(
                    "--open-main ignored: DSH main window unavailable; opening backend settings"
                );
                settings::open_settings(settings::SettingsPage::Backends);
            }
        }
        Command::OpenSettings => settings::open_settings(settings::SettingsPage::Backends),
        Command::OpenSession(session_id) => {
            if dsh_main_available() {
                main_window(application).open_session(&session_id);
            } else {
                log::info!(
                    "--open-session ignored: DSH main window unavailable; opening backend settings"
                );
                settings::open_settings(settings::SettingsPage::Backends);
            }
        }
        Command::TogglePrompt => {
            log::info!("command: toggle the quick prompt");
            toggle_prompt();
        }
        Command::BigBang => {
            log::info!("command: open the big bang popup");
            let companion = COMPANION.with(|slot| slot.borrow().clone());
            crate::widget::read_selection(move |text| {
                if let Some(companion) = &companion {
                    companion.open_big_bang(text);
                }
            });
        }
        Command::Status => return Some(status_report()),
        Command::Eval(script) => return Some(evaluate_in_page(&script)),
        Command::Quit => {
            log::info!("command: quit");
            // 先让这次命令行调用向调用方回执，再退出主实例。
            let application = application.clone();
            glib::timeout_add_local_once(Duration::from_millis(100), move || application.quit());
        }
    }
    None
}

/// `--status` 的回答：主窗口与连接桥此刻的状态。失败原因里带着服务端的原话，
/// 所以照日志的规矩先打码，保证这里永远不会出现凭据。
fn status_report() -> String {
    let bridge = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone());
    let window = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    let window = window.map_or_else(
        || "main window: not created".to_owned(),
        |window| window.describe(),
    );
    let companion = COMPANION.with(|slot| slot.borrow().clone());
    let companion = companion.map_or_else(
        || "companion: not created".to_owned(),
        |companion| companion.describe(),
    );
    format!(
        "bridge: {}\n{window}\n{companion}",
        auth::redact_text(&format!("{bridge:?}"))
    )
}

/// `--eval` 的回答。页面脚本等于在本机已登录的 DSH 会话里动手脚，
/// 所以常驻进程必须在 `BOT_GLANCE_DEBUG` 里点名 `eval` 才肯执行。
fn evaluate_in_page(script: &str) -> String {
    if !debug::flags().eval {
        return i18n::t("core.cli.eval_denied");
    }
    let window = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    let Some(window) = window else {
        return i18n::t("core.cli.no_main_window");
    };
    match window.evaluate(script) {
        Ok(value) => value,
        Err(error) => i18n::LocalizedMessage::new("core.cli.eval_failed")
            .message("error", error.localize())
            .render(i18n::active()),
    }
}

/// 当前 GTK 应用（设置中心窗口等按需创建窗口需要它）。
pub(crate) fn gtk_application() -> Option<gtk4::Application> {
    APPLICATION.with(|slot| slot.borrow().clone())
}

/// 打开 DSH 主窗口的守卫结果：不可用时温和降级到后端设置页，不强拉空 WebKit 窗口。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MainWindowRequest {
    Open,
    DegradeToSettings,
}

fn main_window_request(available: bool) -> MainWindowRequest {
    if available {
        MainWindowRequest::Open
    } else {
        MainWindowRequest::DegradeToSettings
    }
}

/// 统一守卫的「打开主窗口」入口：菜单/托盘/Quick Prompt 都走这里。
pub(crate) fn open_main_or_degrade() {
    match main_window_request(dsh_main_available()) {
        MainWindowRequest::Open => open_dsh_main_window(),
        MainWindowRequest::DegradeToSettings => {
            log::info!(
                "DSH main window unavailable (feature disabled or backend off); opening backend settings"
            );
            settings::open_settings(settings::SettingsPage::Backends);
        }
    }
}

/// 打开 DSH 主窗口（仅 `dsh-webview` feature 且 DSH 后端启用时有入口）。
pub(crate) fn open_dsh_main_window() {
    if !dsh_main_available() {
        log::debug!("open_dsh_main_window skipped: DSH main window unavailable");
        return;
    }
    if let Some(application) = gtk_application() {
        main_window(&application).show();
    }
}
/// 配置只加载一次；读不出来时用默认值继续，连接比配置文件更要紧。
fn load_config() -> Rc<config::Config> {
    let config = match config::Config::load() {
        Ok(config) => config,
        Err(error) => {
            log::error!("配置无法加载，暂用默认配置：{error}");
            config::Config::default()
        }
    };
    let config = Rc::new(config);
    CONFIG.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&config)));
    config
}

/// 当前配置快照（激活后必有；测试或异常路径退回默认配置）。
pub(crate) fn current_config() -> Rc<config::Config> {
    CONFIG
        .with(|slot| slot.borrow().clone())
        .unwrap_or_else(|| Rc::new(config::Config::default()))
}

/// 当前多后端运行时（激活前为 None；单测未激活时为 None）。
pub(crate) fn runtime() -> Option<Rc<backend_runtime::BackendRuntime>> {
    RUNTIME.with(|slot| slot.borrow().clone())
}

/// 把配置变更应用到可热生效的窗口、桌面伴侣与 DSH 快捷输入路由。
fn apply_config_effects(config: &Rc<config::Config>, previous: Option<&config::Config>) {
    if previous
        .map(|old| old.ui.language.as_str())
        .is_some_and(|language| language != config.ui.language.as_str())
    {
        // 原生界面语言在启动时已确定，热重载只更新配置并提示重启。
        log::info!("ui.language changed; restart bot-glance to apply it");
    }
    if let Some(runtime) = runtime() {
        runtime.update_dsh_routing(config);
    }
    if let Some(window) = MAIN_WINDOW.with(|slot| slot.borrow().clone()) {
        window.apply_config(&config.main_window);
    }
    reconcile_companion(config, previous);
}

/// 热同步桌面伴侣：切换桌宠/徽章/隐藏或更换已安装形象与图层时即时在桌面生效，无需重启。
fn reconcile_companion(config: &Rc<config::Config>, previous: Option<&config::Config>) {
    let mode_changed = previous.is_some_and(|old| {
        old.pet.resolved_mode() != config.pet.resolved_mode()
            || old.pet.selected != config.pet.selected
            || old.pet.layer != config.pet.layer
            || old.pet.assets_dir != config.pet.assets_dir
    });
    if mode_changed {
        if let Some(application) = APPLICATION.with(|slot| slot.borrow().clone()) {
            // 先释放旧伴侣窗口再建新伴侣，确保同位置无重影。
            COMPANION.with(|slot| *slot.borrow_mut() = None);
            let next = start_companion(&application, config, shared_actions(&application));
            COMPANION.with(|slot| *slot.borrow_mut() = next);
            return;
        }
    }
    if let Some(companion) = COMPANION.with(|slot| slot.borrow().clone()) {
        match companion {
            Companion::Badge(widget) => widget.apply_config(&config.widget),
            Companion::Pet(pet) => {
                pet.set_done_toast_secs(config.widget.done_toast_secs);
                pet.set_long_press_ms(config.widget.long_press_ms);
            }
        }
    }
}

/// 从磁盘读取配置并应用到内存；失败保留现场并返回原因。
pub(crate) fn reload_configuration_checked() -> Result<Rc<config::Config>, String> {
    let path = reload_config_path().map_err(|error| error.to_string())?;
    // 配置文件被删掉时 `Config::load` 会重新写一份默认配置；热重载不能因此把正在用的设置退回默认值。
    if !path.is_file() {
        return Err(i18n::t_args(
            "core.config.missing_file",
            &[("path", &path.display().to_string())],
        ));
    }
    let config = Rc::new(config::Config::load_from_path(&path).map_err(|error| error.to_string())?);
    let previous = CONFIG.with(|slot| slot.borrow().clone());
    CONFIG.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&config)));
    apply_config_effects(&config, previous.as_deref());
    Ok(config)
}

fn reload_config_path() -> Result<std::path::PathBuf, config::ConfigError> {
    #[cfg(test)]
    if let Some(path) = TEST_CONFIG_PATH.with(|slot| slot.borrow().clone()) {
        return Ok(path);
    }
    config::config_path()
}

/// 单测用：把配置路径临时重定向到指定文件，退出作用域时恢复线程局部路径与 CONFIG。
#[cfg(test)]
pub(crate) struct TestConfigScope {
    path: Option<std::path::PathBuf>,
    config: Option<Rc<config::Config>>,
}

#[cfg(test)]
impl Drop for TestConfigScope {
    fn drop(&mut self) {
        TEST_CONFIG_PATH.with(|slot| *slot.borrow_mut() = self.path.take());
        CONFIG.with(|slot| *slot.borrow_mut() = self.config.take());
    }
}

#[cfg(test)]
pub(crate) fn use_test_config_file(path: std::path::PathBuf) -> TestConfigScope {
    let previous = TEST_CONFIG_PATH.with(|slot| slot.borrow().clone());
    TEST_CONFIG_PATH.with(|slot| *slot.borrow_mut() = Some(path));
    let config = CONFIG.with(|slot| slot.borrow().clone());
    TestConfigScope {
        path: previous,
        config,
    }
}

/// 配置重新加载（文件监控入口）：读不出来就保留当前设置，能读就换掉内存里的那份。
fn reload_configuration() {
    match reload_configuration_checked() {
        Ok(_) => log::info!("configuration reloaded"),
        Err(reason) => log::error!("配置无法重新加载，保留当前设置：{reason}"),
    }
}

/// 原子更新配置：先写盘成功再替换内存，并让热生效字段立即应用。
pub(crate) fn update_config(
    update: impl FnOnce(&mut config::Config),
) -> Result<Rc<config::Config>, String> {
    let current = current_config();
    let mut next = (*current).clone();
    update(&mut next);
    let path = config::config_path().map_err(|error| error.to_string())?;
    next.save_full(&path).map_err(|error| error.to_string())?;
    let loaded = Rc::new(config::Config::load().map_err(|error| error.to_string())?);
    CONFIG.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&loaded)));
    apply_config_effects(&loaded, Some(&current));
    Ok(loaded)
}

/// 写入某个后端的启用开关并落盘；失败保留原配置并返回原因。
pub(crate) fn set_backend_enabled(
    id: bot_glance_core::backend::BackendId,
    enabled: bool,
) -> Result<(), String> {
    use bot_glance_core::backend::BackendId;
    update_config(|config| match id {
        BackendId::Dsh => config.backends.dsh.enabled = enabled,
        BackendId::Alma => config.backends.alma.enabled = enabled,
    })?;
    Ok(())
}

/// 快捷输入异步结果回执给当前桌宠/徽章的面板。
pub(crate) fn notify_prompt_result(result: Result<(), String>) {
    COMPANION.with(|slot| {
        if let Some(companion) = slot.borrow().as_ref() {
            match &result {
                Ok(()) => companion.on_prompt_submitted(),
                Err(reason) => companion.on_prompt_failed(reason),
            }
        }
    });
}

/// 在当前桌宠/徽章上显示一条诚实的跨后端提示。
pub(crate) fn announce_companion(text: &str) {
    COMPANION.with(|slot| {
        if let Some(companion) = slot.borrow().as_ref() {
            companion.announce(text);
        }
    });
}

/// 后端被关闭时清除它在桌宠/徽章上留下的状态。
pub(crate) fn clear_companion_backend(backend: bot_glance_core::backend::BackendId) {
    COMPANION.with(|slot| {
        if let Some(companion) = slot.borrow().as_ref() {
            companion.on_backend_disabled(backend);
        }
    });
}

/// 连接桥事件统一入口（由多后端运行时的 DSH bridge 回调）：日志、companion 与主窗口状态。
fn handle_bridge_event(event: BridgeEvent) {
    if let BridgeEvent::Work(message) = &event {
        log::debug!("bridge work message: {}", summarize_work(message));
    } else {
        log::debug!("bridge event: {event:?}");
    }
    log::info!("bridge: {}", summarize(&event));
    if let BridgeEvent::PromptSubmitted { session_id } = &event {
        log::info!("prompt submitted to session {session_id}");
    }
    if let Some(companion) = COMPANION.with(|slot| slot.borrow().clone()) {
        companion.on_bridge_event(&event);
    }
    if let BridgeEvent::Status(status) = &event {
        let status = BridgeSnapshot::from(status);
        LAST_BRIDGE_STATUS.with(|slot| *slot.borrow_mut() = Some(status.clone()));
        MAIN_WINDOW.with(|slot| {
            if let Some(window) = slot.borrow().as_ref() {
                window.on_bridge_status(&status);
            }
        });
        if matches!(status, BridgeSnapshot::Connected) {
            maybe_show_widget_hint();
        }
    }
}

/// 统一 `BotEvent` 入口：跨后端状态/流式增量/桌宠指令驱动 companion。
fn handle_bot_event(event: bot_glance_core::backend::BotEvent) {
    use bot_glance_core::backend::{BackendId, BotEvent};
    match &event {
        // DSH 会话与工作事件已由单一 bridge 的 `on_bridge_event` 处理，避免重复提醒条。
        BotEvent::StatusChanged {
            backend: BackendId::Dsh,
            ..
        } => {}
        BotEvent::StatusChanged { .. }
        | BotEvent::StreamDelta { .. }
        | BotEvent::PetDirective(_) => {
            if let Some(companion) = COMPANION.with(|slot| slot.borrow().clone()) {
                companion.on_bot_event(&event);
            }
        }
        BotEvent::ActionRequired(_) => {}
    }
}

/// 凭据文件（launch-url / session）出现或更新时，只有连接桥已经放弃（5 次重试都失败）
/// 或停在缺凭据的等待状态时才需要立即重连；正在重试期间它会自己重新读取凭据，已连接时也不必打断。
fn retry_bridge_after_credentials() {
    let status = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone());
    file_watch::retry_bridge_after_credentials(status.as_ref(), &reconnect_bridge);
}

/// 引导走完且首次连上 dsh web 后，在悬浮窗旁弹一次操作提示。
/// 只有真的弹出来了（有桌宠或悬浮徽章）才写入一次性标记。
pub(crate) fn maybe_show_widget_hint() {
    let state = crate::onboarding::load_state();
    if state.widget_hint_shown {
        return;
    }
    let shown = COMPANION.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|companion| match companion {
                Companion::Pet(pet) => pet.announce_widget_hint(&i18n::t("core.hint.pet_text")),
                Companion::Badge(widget) => {
                    let title = i18n::t("core.hint.widget_title");
                    let status = i18n::t("core.hint.widget_status");
                    widget.show_hint(&title, &status)
                }
            })
    });
    if !shown {
        return;
    }
    let mut state = crate::onboarding::load_state();
    state.widget_hint_shown = true;
    if let Err(error) = crate::onboarding::save_state(&state) {
        log::warn!("cannot save the widget hint state: {error}");
    }
}

/// 下载的素材就绪后，尝试立刻把悬浮徽章换成原生桌宠，免得用户为了素材再重启一次
/// bot-glance。没有可用素材、未启用桌宠或已经处于桌宠模式时返回 false/保持现状。
pub(crate) fn promote_to_native_pet_if_available() -> bool {
    if COMPANION.with(|slot| matches!(slot.borrow().as_ref(), Some(Companion::Pet(_)))) {
        return true;
    }
    let config = CONFIG.with(|slot| slot.borrow().clone());
    let Some(config) = config else {
        return false;
    };
    if config.pet.resolved_mode() != config::CompanionMode::Pet {
        return false;
    }
    let application = APPLICATION.with(|slot| slot.borrow().clone());
    let Some(application) = application else {
        return false;
    };
    let Some(pet) = pet::PetWorld::try_start_with(
        &application,
        &config,
        screen_size(),
        shared_actions(&application),
    ) else {
        return false;
    };
    // 替换掉默认悬浮窗（Drop 会销毁它的顶层窗口），让桌宠接管同一位置。
    log::info!("companion: native pet activated after asset download");
    COMPANION.with(|slot| *slot.borrow_mut() = Some(Companion::Pet(pet)));
    true
}

/// 主窗口只有一个，第一次打开时才创建。
fn main_window(application: &gtk4::Application) -> Rc<MainWindow> {
    let existing = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    if let Some(window) = existing {
        return window;
    }
    let config =
        CONFIG.with(|slot| Rc::clone(slot.borrow().as_ref().expect("配置在激活时已经加载")));
    let window = MainWindow::new(application, &config, reconnect_bridge);
    MAIN_WINDOW.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&window)));
    // 调试模式的 `heartbeat` 开关：主窗口开着时每两秒报一次状态。
    if debug::flags().heartbeat {
        let watched = Rc::downgrade(&window);
        glib::timeout_add_seconds_local(2, move || {
            if let Some(window) = watched.upgrade().filter(|window| window.is_visible()) {
                log::debug!("{}", window.describe());
            }
            glib::ControlFlow::Continue
        });
    }
    // 连接桥多半早已连上：把它最近的状态补给这个迟到的窗口。
    if let Some(status) = LAST_BRIDGE_STATUS.with(|slot| slot.borrow().clone()) {
        window.on_bridge_status(&status);
    }
    window
}

/// 「立即重试」：让 DSH 连接桥清零重试计数，从头再来。
fn reconnect_bridge() {
    if let Some(runtime) = runtime() {
        runtime.reconnect_dsh();
    }
}

/// 展开/收起快捷输入面板；当前形态（桌宠或默认悬浮窗）统一分发。
fn toggle_prompt() {
    COMPANION.with(|slot| {
        if let Some(companion) = slot.borrow().as_ref() {
            companion.toggle_prompt();
        }
    });
}

/// 在桌面通知栏里放一个托盘图标；没有会话总线或 watcher 时静默跳过。
fn install_tray(application: &gtk4::Application) {
    if TRAY.with(|slot| slot.borrow().is_some()) {
        return;
    }
    let hooks = tray::Hooks {
        open_main: Rc::new(open_main_or_degrade),
        open_main_visible: Rc::new(dsh_main_available),
        toggle_prompt: Rc::new(toggle_prompt),
        open_settings: Rc::new(|| settings::open_settings(settings::SettingsPage::Backends)),
        reconnect: Rc::new(reconnect_bridge),
        quit: Rc::new({
            let application = application.clone();
            move || {
                log::info!("tray: quit");
                let application = application.clone();
                glib::timeout_add_local_once(Duration::from_millis(50), move || application.quit());
            }
        }),
    };
    if let Some(tray) = tray::Tray::install(hooks) {
        log::debug!("tray: registered as {}", tray.bus_name());
        TRAY.with(|slot| *slot.borrow_mut() = Some(tray));
    }
}

/// 徽章与桌宠共用的应用层动作集合。
fn shared_actions(application: &gtk4::Application) -> widget::Actions {
    widget::Actions {
        // 右键菜单的「打开主窗口」从这里走；左键短按归输入面板。
        open_main: Rc::new(open_main_or_degrade),
        reconnect: Rc::new(reconnect_bridge),
        // 快捷输入按运行时的当前目标（芯片选择）路由；DSH workspace 仍走单一 bridge，
        // Alma / DS-Bot 经 BackendManager 发送。
        submit_prompt: Rc::new(|prompt, paths| {
            let Some(runtime) = runtime() else {
                return Err(i18n::t("core.prompt.bridge_not_started"));
            };
            let target = runtime.prompt_target_state().selected;
            runtime.submit_prompt(prompt, paths, target)
        }),
        submit_targeted_prompt: Rc::new(|prompt, paths, target| {
            let Some(runtime) = runtime() else {
                return Err(i18n::t("core.prompt.bridge_not_started"));
            };
            runtime.submit_prompt(prompt, paths, target)
        }),
        new_chat: Rc::new(|| {
            if let Some(runtime) = runtime() {
                runtime.new_chat_session();
            }
        }),
        // 每次现读 CONFIG：热重载后无需重建界面，绑定开关的状态立即反映到按钮与菜单上。
        ds_bot_bound: Rc::new(|| current_config().pet.ds_bot_bound()),
        open_session: Rc::new({
            let application = application.clone();
            move |session_id| main_window(&application).open_session(&session_id)
        }),
        open_settings: Rc::new(|| settings::open_settings(settings::SettingsPage::Backends)),
        open_settings_backends: Rc::new(|| {
            settings::open_settings(settings::SettingsPage::Backends);
        }),
        dsh_main_available: Rc::new(dsh_main_available),
        dsh_backend_enabled: Rc::new(|| current_config().backends.dsh.enabled),
        prompt_target_state: Rc::new(|| {
            runtime()
                .map(|runtime| runtime.prompt_target_state())
                .unwrap_or_default()
        }),
        select_prompt_target: Rc::new(|target| {
            if let Some(runtime) = runtime() {
                runtime.select_prompt_target(target);
            }
        }),
        refresh_prompt_targets: Rc::new(|on_done| {
            if let Some(runtime) = runtime() {
                runtime.refresh_bots_silently(on_done);
            } else {
                on_done();
            }
        }),
        open_alma_thread: Rc::new(|thread_id| {
            open_alma_window(thread_id.as_deref());
        }),
    }
}

/// 构造 Alma 桌面深度链接：有线程 id 时直达该会话，否则只唤起并前置 Alma 主窗口。
pub(crate) fn alma_deep_link(thread_id: Option<&str>) -> String {
    match thread_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => format!("alma://thread/{}", percent_encode_uri_segment(id)),
        None => "alma://thread".to_owned(),
    }
}

/// RFC 3986 非保留字符以外的字节做百分号编码，供 URI 单个 path segment 使用。
fn percent_encode_uri_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 用通用 XDG 激活流程启动 Alma 深链：通过当前 GDK 显示器的 `GAppLaunchContext`
/// 申请 xdg-activation token（Wayland 下自动带上最近一次用户输入的 serial），并注入
/// `XDG_ACTIVATION_TOKEN` / `DESKTOP_STARTUP_ID` 后再交给 GIO 拉起注册的 scheme handler。
/// Alma 的 URL handler desktop entry 没有声明 `StartupNotify=true`，所以不能依赖
/// `launch_default_for_uri` 自动申请 token，改为显式调用 `startup_notify_id`。
fn launch_alma_uri(uri: &str) -> Result<(), String> {
    let display = gtk4::gdk::Display::default().ok_or_else(|| i18n::t("core.alma.no_display"))?;
    let context = display.app_launch_context();
    let app = gtk4::gio::AppInfo::default_for_uri_scheme("alma")
        .ok_or_else(|| i18n::t("core.alma.no_handler"))?;
    if let Some(token) = context.startup_notify_id(Some(&app), &[]) {
        context.setenv("XDG_ACTIVATION_TOKEN", token.as_str());
        context.setenv("DESKTOP_STARTUP_ID", token.as_str());
    }
    app.launch_uris(&[uri], Some(&context))
        .map_err(|error| error.to_string())
}

/// 经 XDG scheme handler 唤起并前置 Alma 桌面窗口（`alma.desktop` 注册了 `x-scheme-handler/alma`）。
/// `alma://thread/<id>` 在 Alma 内部走 `menusDeliverLink`：先前置主窗口再切到对应会话。
pub(crate) fn open_alma_window(thread_id: Option<&str>) {
    let uri = alma_deep_link(thread_id);
    let result: Result<(), String> =
        launch_alma_uri(&uri).or_else(|gio_error| -> Result<(), String> {
            log::debug!("GIO launch for {uri} failed ({gio_error}); falling back to xdg-open");
            let mut child = std::process::Command::new("xdg-open")
                .arg(&uri)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|error| error.to_string())?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        });
    if let Err(error) = result {
        log::warn!("cannot open Alma window via {uri}: {error}");
        let text = i18n::t_args("core.alma.open_failed", &[("reason", &error)]);
        announce_companion(&text);
        return;
    }
    // 启动请求发出后，用标准 foreign-toplevel 管理协议再显式激活 Alma 主窗口：
    // xdg-activation token 在 Alma 的异步单实例回调里会被 GDK 清掉，而该协议由合成器直接
    // 执行窗口激活（niri / sway / Hyprland 等 wlroots 系合成器均实现），不依赖特定 CLI。
    std::thread::spawn(|| {
        for _ in 0..20 {
            match crate::alma_focus::activate_alma_window() {
                Ok(true) => return,
                Ok(false) => std::thread::sleep(Duration::from_millis(150)),
                Err(error) => {
                    log::debug!("foreign-toplevel activation unavailable: {error}");
                    return;
                }
            }
        }
    });
}

/// 「打开 DSH 主窗口」入口可用条件：`dsh-webview` feature 编译且 DSH 后端已启用。
fn dsh_main_available() -> bool {
    cfg!(feature = "dsh-webview") && current_config().backends.dsh.enabled
}

/// bot-glance 启动后后台刷新已安装的 DSH 设置插件：只更新已装副本，不自动补装，也不阻塞 UI。
fn refresh_glance_plugin_in_background(dsh_home: std::path::PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("dsh-plugin-refresh".to_owned())
        .spawn(move || match crate::onboarding::refresh_installed_glance_plugin(&dsh_home) {
            crate::onboarding::PluginRefresh::NotInstalled => {}
            crate::onboarding::PluginRefresh::UpToDate => {
                log::debug!("DSH settings plugin is up to date");
            }
            crate::onboarding::PluginRefresh::Updated => {
                log::info!("DSH settings plugin updated from the bundled copy");
                // 已打开的页面拿不到新插件：DSH 不向已加载的页面推送插件更新。回主循环重挂一次。
                glib::MainContext::default().invoke(|| {
                    MAIN_WINDOW.with(|slot| {
                        if let Some(window) = slot.borrow().clone() {
                            window.reload_after_plugin_update();
                        }
                    });
                });
            }
            crate::onboarding::PluginRefresh::Incompatible {
                runtime,
                requirement,
            } => {
                log::info!(
                    "DSH settings plugin update skipped: dsh {runtime} does not satisfy engines.dsh {requirement}; keeping the installed copy"
                );
            }
            crate::onboarding::PluginRefresh::Unavailable => {
                log::debug!(
                    "DSH settings plugin update skipped: bundled plugin, dsh, or version requirement unavailable"
                );
            }
            crate::onboarding::PluginRefresh::Failed(detail) => match detail {
                Some(detail) => {
                    log::warn!(
                        "DSH settings plugin update failed: {}",
                        detail.render(i18n::active())
                    );
                }
                None => log::warn!("DSH settings plugin update failed"),
            },
        });
    if let Err(error) = spawned {
        log::warn!("cannot start the DSH settings plugin update thread: {error}");
    }
}

/// 桌面伴侣只有一个：按 `pet.resolved_mode()` 决定桌宠、极简徽章或隐藏；
/// 选桌宠但没有可用素材时自动退回极简悬浮徽章。
fn start_companion(
    application: &gtk4::Application,
    config: &config::Config,
    actions: widget::Actions,
) -> Option<Companion> {
    let screen = screen_size();
    match config.pet.resolved_mode() {
        config::CompanionMode::Hidden => {
            log::info!("companion: hidden by pet mode");
            None
        }
        config::CompanionMode::Badge => {
            log::info!("companion: floating badge active");
            Some(Companion::Badge(widget::Widget::new(
                application,
                &config.widget,
                screen,
                actions,
            )))
        }
        config::CompanionMode::Pet => {
            if let Some(pet) =
                pet::PetWorld::try_start_with(application, config, screen, actions.clone())
            {
                log::info!("companion: native pet active: {}", pet.describe());
                return Some(Companion::Pet(pet));
            }
            log::info!("companion: no usable pet assets; showing the default floating badge");
            Some(Companion::Badge(widget::Widget::new(
                application,
                &config.widget,
                screen,
                actions,
            )))
        }
    }
}

/// 主显示器的逻辑尺寸；悬浮窗还没映射时问不到自己的输出，默认位置和活动范围按它算。
fn screen_size() -> (i32, i32) {
    gtk4::gdk::Display::default()
        .and_then(|display| {
            display
                .monitors()
                .item(0)
                .and_downcast::<gtk4::gdk::Monitor>()
        })
        .map(|monitor| monitor.geometry())
        .map_or((0, 0), |geometry| (geometry.width(), geometry.height()))
}

/// 由配置与环境变量解析快捷输入路由；绑定配置有误时保留原因，由桥向用户报告。
pub(crate) fn prompt_routing_from_config<F>(
    config: &config::Config,
    env_value: &mut F,
) -> dsh_client::PromptRouting
where
    F: FnMut(&str) -> Option<String>,
{
    let env_home = env_value("DSH_HOME")
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from);
    let home_directory = env_value("HOME")
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from);
    let homes = crate::ds_bot::candidate_homes(
        &config.dsh.home,
        env_home.as_deref(),
        home_directory.as_deref(),
    );
    let ds_bot = if config.pet.ds_bot_bound() {
        let env_endpoint = env_value("DS_BOT_API_ENDPOINT");
        let env_token = env_value(crate::ds_bot::TOKEN_ENV);
        match crate::ds_bot::resolve_binding(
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

/// info 级别的摘要只含事件类型与会话 id；标题、错误正文等留给 debug。
fn summarize(event: &BridgeEvent) -> String {
    match event {
        BridgeEvent::Status(status) => match status {
            BridgeStatus::Connecting { attempt: 0 } => "connecting（初次尝试）".to_owned(),
            BridgeStatus::Connecting { attempt } => {
                format!("connecting（第 {attempt}/5 次重试前）")
            }
            BridgeStatus::Connected => "connected".to_owned(),
            BridgeStatus::NeedsSetup(error) => format!("needs-setup：{error}"),
            BridgeStatus::Failed(error) => format!("failed：{error}"),
        },
        BridgeEvent::Session(event) => {
            let kind = match event {
                SessionEvent::Working { .. } => "working",
                SessionEvent::NeedsInput { .. } => "needs-input",
                SessionEvent::Error { .. } => "error",
                SessionEvent::Done { .. } => "done",
                SessionEvent::Removed { .. } => "removed",
            };
            format!("session {kind} {}", event.session_id())
        }
        BridgeEvent::PromptSubmitted { session_id } => {
            format!("prompt submitted {session_id}")
        }
        BridgeEvent::PromptFailed { .. } => "prompt failed".to_owned(),
        BridgeEvent::Work(message) => format!("work {}", summarize_work(message)),
    }
}

/// 工作状态协议消息的简短日志摘要：不含 raw data 与完整任务文本，文本截断到 80 字符。
fn summarize_work(message: &WorkStreamMsg) -> String {
    match message {
        WorkStreamMsg::Ready { session_id } => format!("ready {}", truncate_text(session_id)),
        WorkStreamMsg::Closed { session_id, error } => format!(
            "closed {} {:?}",
            truncate_text(session_id),
            error
                .as_deref()
                .map(|text| auth::redact_text(&truncate_text(text)))
        ),
        WorkStreamMsg::Fallback { reason } => {
            format!("fallback {}", auth::redact_text(&truncate_text(reason)))
        }
        WorkStreamMsg::Event(event) => format!(
            "event {} {} seq={}",
            truncate_text(&event.session_id),
            truncate_text(&event.event_type),
            event.seq
        ),
        WorkStreamMsg::FallbackUpdate { update, .. } => match update {
            dsh_client::FallbackUpdate::State {
                session_id,
                state,
                seq,
            } => format!(
                "fallback-update {} {} seq={seq}",
                truncate_text(session_id),
                state.as_str()
            ),
            dsh_client::FallbackUpdate::Clear { session_id } => {
                format!("fallback-clear {}", truncate_text(session_id))
            }
        },
    }
}

/// 日志用截断：只保留前 80 个 Unicode 码点。
fn truncate_text(text: &str) -> String {
    text.chars().take(80).collect()
}

/// 会创建控件或窗口的测试共用的支撑。gtk-rs 要求 GTK 永远只在首次初始化它的那个线程上
/// 使用，而 libtest 给每个测试各起一个线程；所以进程里只留一个 GTK 线程，测试把闭包交给它。
#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::{
        main_window_request, parse_command_line, status_report, Command, MainWindowRequest,
        LAST_BRIDGE_STATUS,
    };
    use crate::dsh_client::{BridgeStatus, ConnectError};
    use crate::i18n::{self, Locale, LocalizedMessage};
    use crate::main_window::BridgeSnapshot;
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    struct TempConfig {
        root: PathBuf,
        path: PathBuf,
    }

    impl TempConfig {
        fn new(contents: Option<&str>) -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("bot-glance-main-i18n-{}-{id}", std::process::id()));
            let path = root.join("config.toml");
            if let Some(contents) = contents {
                fs::create_dir_all(&root).expect("create temporary config directory");
                fs::write(&path, contents).expect("write temporary config");
            }
            Self { root, path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempConfig {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let values: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |key: &str| values.get(key).cloned()
    }

    fn parse(arguments: &[&str]) -> Result<Vec<Command>, LocalizedMessage> {
        parse_command_line(arguments.iter().map(OsString::from))
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_locale_paths_are_resolved_for_the_webkit_sandbox() {
        use std::os::unix::fs::symlink;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let base = std::env::temp_dir().join(format!(
            "bot-glance-locpath-{}-{unique}",
            std::process::id()
        ));
        let real = base.join("real-locale");
        std::fs::create_dir_all(&real).expect("create locale dir");
        let link = base.join("profile-locale");
        symlink(&real, &link).expect("create locale symlink");
        let missing = base.join("missing-locale");
        let value = std::env::join_paths([link, missing.clone()]).expect("join paths");

        let normalized = super::normalize_locpath(&value).expect("symlink is resolved");
        let entries: Vec<std::path::PathBuf> = std::env::split_paths(&normalized).collect();
        assert_eq!(
            entries[0],
            std::fs::canonicalize(&real).expect("canonical real locale")
        );
        assert_eq!(entries[1], missing);
        assert_eq!(
            super::normalize_locpath(&normalized),
            None,
            "already-real paths stay untouched"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn no_arguments_means_starting_the_daemon_only() {
        assert_eq!(parse(&[]), Ok(Vec::new()));
    }

    #[test]
    fn every_documented_command_is_recognized_in_order() {
        assert_eq!(
            parse(&["--toggle-prompt", "--open-session", "session-1", "--quit"]),
            Ok(vec![
                Command::TogglePrompt,
                Command::OpenSession("session-1".to_owned()),
                Command::Quit,
            ])
        );
        assert_eq!(parse(&["--open-main"]), Ok(vec![Command::OpenMain]));
        assert_eq!(parse(&["--open-settings"]), Ok(vec![Command::OpenSettings]));
        assert_eq!(parse(&["--status"]), Ok(vec![Command::Status]));
        assert_eq!(parse(&["--big-bang"]), Ok(vec![Command::BigBang]));
        assert_eq!(
            parse(&["--eval", "document.title"]),
            Ok(vec![Command::Eval("document.title".to_owned())])
        );
    }

    #[test]
    fn unknown_or_incomplete_input_is_rejected_as_a_whole() {
        assert!(parse(&["--open-main", "--nope"]).is_err());
        assert!(parse(&["--open-session"]).is_err());
        assert!(parse(&["--open-session", ""]).is_err());
        assert!(parse(&["--eval"]).is_err());
        assert!(parse(&["--eval", ""]).is_err());
        assert!(parse(&["extra"]).is_err());
    }

    #[test]
    fn command_line_errors_are_localized_in_both_languages() {
        let unknown = parse(&["--bogus"]).expect_err("unknown argument rejected");
        assert_eq!(unknown.render(Locale::ZhCn), "无法识别的参数：--bogus");
        assert_eq!(unknown.render(Locale::En), "Unknown argument: --bogus");

        let missing_session = parse(&["--open-session"]).expect_err("missing session id");
        assert_eq!(
            missing_session.render(Locale::ZhCn),
            "--open-session 缺少会话 ID"
        );
        assert_eq!(
            missing_session.render(Locale::En),
            "--open-session requires a session ID"
        );

        let missing_script = parse(&["--eval"]).expect_err("missing eval script");
        assert_eq!(missing_script.render(Locale::ZhCn), "--eval 缺少脚本参数");
        assert_eq!(
            missing_script.render(Locale::En),
            "--eval requires a script"
        );

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let invalid = OsString::from_vec(vec![0xff, 0xfe]);
            let error = parse_command_line([invalid]).expect_err("invalid UTF-8 rejected");
            assert_eq!(error.render(Locale::ZhCn), "命令行参数不是有效的 UTF-8");
            assert_eq!(error.render(Locale::En), "Arguments are not valid UTF-8");
        }
    }

    #[test]
    fn startup_locale_resolves_before_command_line_errors_are_rendered() {
        let no_config = TempConfig::new(None);
        let no_override = lookup(&[]);
        assert_eq!(
            i18n::resolve_process_locale(&no_override, no_config.path()),
            Locale::ZhCn
        );
        assert_eq!(
            parse(&["--bogus"])
                .expect_err("unknown argument rejected")
                .render(i18n::resolve_process_locale(&no_override, no_config.path())),
            "无法识别的参数：--bogus"
        );

        let env_english = lookup(&[("BOT_GLANCE_LANG", "en")]);
        assert_eq!(
            i18n::resolve_process_locale(&env_english, no_config.path()),
            Locale::En
        );
        assert_eq!(
            parse(&["--open-session"])
                .expect_err("missing session id")
                .render(i18n::resolve_process_locale(&env_english, no_config.path())),
            "--open-session requires a session ID"
        );

        let configured_english = TempConfig::new(Some("[ui]\nlanguage = \"en\"\n"));
        assert_eq!(
            i18n::resolve_process_locale(&no_override, configured_english.path()),
            Locale::En
        );
        assert_eq!(
            parse(&["--eval"]).expect_err("missing eval script").render(
                i18n::resolve_process_locale(&no_override, configured_english.path())
            ),
            "--eval requires a script"
        );
    }

    #[test]
    fn status_report_redacts_tokens_and_keeps_the_diagnostic_shape() {
        let status = BridgeStatus::Failed(ConnectError::Diagnostic(
            "token=SecretTokenAbCdEfGh".to_owned(),
        ));
        let snapshot = BridgeSnapshot::from(&status);
        let previous = LAST_BRIDGE_STATUS.with(|slot| slot.replace(Some(snapshot)));
        let report = status_report();
        LAST_BRIDGE_STATUS.with(|slot| slot.replace(previous));

        assert!(report.starts_with("bridge: Some(Failed(\""), "{report}");
        assert!(!report.contains("SecretTokenAbCdEfGh"), "{report}");
        assert!(report.contains("token=***EfGh"), "{report}");
        assert!(
            report.ends_with("\nmain window: not created\ncompanion: not created"),
            "{report}"
        );
    }

    #[test]
    fn prompt_routing_marks_unusable_ds_bot_bindings_instead_of_falling_back() {
        let mut config = crate::config::Config::default();
        config.pet.ds_bot_enabled = true;
        config.pet.ds_bot_id = "瑞树".to_owned();

        // 显式端点合法但缺 token：保留原因，桥会报错而不是走原生会话。
        config.pet.ds_bot_endpoint = "http://127.0.0.1:17830".to_owned();
        let routing = crate::prompt_routing_from_config(&config, &mut |_| None);
        assert_eq!(
            routing.ds_bot,
            crate::dsh_client::DsBotRouting::Misconfigured(
                crate::ds_bot::DsBotBindingError::TokenMissing
            )
        );

        // 显式端点 + token → Ready，bot id 去首尾空白。
        config.pet.ds_bot_token = "tok".to_owned();
        config.pet.ds_bot_id = " 瑞树 ".to_owned();
        let routing = crate::prompt_routing_from_config(&config, &mut |_| None);
        assert_eq!(
            routing.ds_bot,
            crate::dsh_client::DsBotRouting::Ready {
                endpoint: crate::ds_bot::DsBotEndpoint {
                    base_url: "http://127.0.0.1:17830".to_owned(),
                    token: "tok".to_owned(),
                },
                bot_id: "瑞树".to_owned(),
            }
        );

        // 环境变量端点与 token 也可用。
        config.pet.ds_bot_endpoint = String::new();
        config.pet.ds_bot_token = String::new();
        let routing = crate::prompt_routing_from_config(&config, &mut |key| match key {
            "DS_BOT_API_ENDPOINT" => Some("http://127.0.0.1:18000/".to_owned()),
            "DS_BOT_API_TOKEN" => Some("envtok".to_owned()),
            _ => None,
        });
        assert_eq!(
            routing.ds_bot,
            crate::dsh_client::DsBotRouting::Ready {
                endpoint: crate::ds_bot::DsBotEndpoint {
                    base_url: "http://127.0.0.1:18000".to_owned(),
                    token: "envtok".to_owned(),
                },
                bot_id: "瑞树".to_owned(),
            }
        );

        // 非法端点 → EndpointInvalid；未绑定 → Off。
        config.pet.ds_bot_endpoint = "http://example.com".to_owned();
        let routing = crate::prompt_routing_from_config(&config, &mut |_| None);
        assert_eq!(
            routing.ds_bot,
            crate::dsh_client::DsBotRouting::Misconfigured(
                crate::ds_bot::DsBotBindingError::EndpointInvalid
            )
        );
        config.pet.ds_bot_enabled = false;
        let routing = crate::prompt_routing_from_config(&config, &mut |_| None);
        assert_eq!(routing.ds_bot, crate::dsh_client::DsBotRouting::Off);
    }

    #[test]
    fn dsh_main_unavailable_degrades_to_settings_instead_of_opening_window() {
        assert_eq!(
            main_window_request(false),
            MainWindowRequest::DegradeToSettings
        );
        assert_eq!(main_window_request(true), MainWindowRequest::Open);
    }

    #[test]
    fn alma_deep_link_encodes_thread_ids_and_targets_the_home_window_without_one() {
        assert_eq!(
            crate::alma_deep_link(Some("thread-123")),
            "alma://thread/thread-123"
        );
        assert_eq!(
            crate::alma_deep_link(Some(" thread/a b?c ")),
            "alma://thread/thread%2Fa%20b%3Fc"
        );
        assert_eq!(crate::alma_deep_link(Some("  ")), "alma://thread");
        assert_eq!(crate::alma_deep_link(None), "alma://thread");
    }
}

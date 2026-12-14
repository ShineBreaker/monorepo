pub mod auth;
pub mod blur;
pub mod config;
pub mod debug;
pub mod dsh_client;
pub mod logging;
pub mod main_window;
pub mod retry;

use dsh_client::{BridgeCommand, BridgeEvent, BridgeStatus, SessionEvent};
use gtk4::prelude::*;
use main_window::{BridgeSnapshot, MainWindow};
use std::cell::RefCell;
use std::ffi::OsString;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

const APPLICATION_ID: &str = "org.dsh.Glance";

/// UI 线程持有的连接桥命令入口；应用激活后才存在。
static BRIDGE_COMMANDS: OnceLock<async_channel::Sender<BridgeCommand>> = OnceLock::new();

/// 常驻部分（保活与连接桥）只初始化一次；之后的激活只负责把界面带到前台。
static RESIDENT: OnceLock<()> = OnceLock::new();

thread_local! {
    /// 激活时加载的配置；连接桥和主窗口共用同一份。
    static CONFIG: RefCell<Option<Rc<config::Config>>> = const { RefCell::new(None) };

    /// 主窗口连同它的 WebView 都在第一次打开时才创建；只能在 UI 线程上访问。
    static MAIN_WINDOW: RefCell<Option<Rc<MainWindow>>> = const { RefCell::new(None) };

    /// 连接桥最近一次报告的状态；主窗口可能晚于那些事件才创建，创建后要补送一次。
    static LAST_BRIDGE_STATUS: RefCell<Option<BridgeSnapshot>> = const { RefCell::new(None) };
}

/// 命令行指令。无参数启动只负责拉起常驻进程，不算指令。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    OpenMain,
    OpenSession(String),
    TogglePrompt,
    /// 报告主窗口与连接桥此刻的状态，用来排查「窗口怎么没出来」。
    Status,
    /// 在已加载的页面里执行一段脚本并回显结果；只在调试模式点名 `eval` 时可用。
    Eval(String),
    Quit,
}

/// 解析程序名之后的参数；任何无法识别的输入都整条拒绝。
pub fn parse_command_line<I>(arguments: I) -> Result<Vec<Command>, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut commands = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--open-main") => commands.push(Command::OpenMain),
            Some("--open-session") => {
                let session_id = arguments
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .filter(|value| !value.is_empty())
                    .ok_or("--open-session 需要一个会话 id")?;
                commands.push(Command::OpenSession(session_id));
            }
            Some("--toggle-prompt") => commands.push(Command::TogglePrompt),
            Some("--status") => commands.push(Command::Status),
            Some("--eval") => {
                let script = arguments
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .filter(|value| !value.is_empty())
                    .ok_or("--eval 需要一段脚本")?;
                commands.push(Command::Eval(script));
            }
            Some("--quit") => commands.push(Command::Quit),
            Some(other) => return Err(format!("无法识别的参数：{other}")),
            None => return Err("命令行参数不是合法的 UTF-8".to_owned()),
        }
    }
    Ok(commands)
}

fn main() -> glib::ExitCode {
    // 必须最先调用：协议跟踪靠环境变量传给 GDK、libwayland 和 Mesa。
    debug::init_from_env();
    logging::init();
    let application = gtk4::Application::builder()
        .application_id(APPLICATION_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    application.connect_activate(|application| {
        if RESIDENT.set(()).is_err() {
            log::debug!("dsh-glance re-activated");
            return;
        }
        // 常驻进程：即使暂时没有窗口也保持存活，直到 --quit。
        std::mem::forget(application.hold());
        log::info!("dsh-glance activated");
        // 此时 GDK 已打开默认 display，可以如实报告模糊后端在当前显示服务器上是否可用。
        log::info!("{}", blur::describe(gtk4::gdk::Display::default().as_ref()));
        let config = load_config();
        if config.main_window.open_on_startup {
            main_window(application).show();
        }
        let receiver = start_bridge(config.dsh.url.clone());
        glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = receiver.recv().await {
                log::debug!("bridge event: {event:?}");
                log::info!("bridge: {}", summarize(&event));
                // 只有连接桥的状态变化才驱动主窗口：会话事件不该让它把旧状态重放一遍。
                let BridgeEvent::Status(status) = event else {
                    continue;
                };
                let status = BridgeSnapshot::from(&status);
                LAST_BRIDGE_STATUS.with(|slot| *slot.borrow_mut() = Some(status.clone()));
                MAIN_WINDOW.with(|slot| {
                    if let Some(window) = slot.borrow().as_ref() {
                        window.on_bridge_status(&status);
                    }
                });
            }
        });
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
                command_line.printerr_literal(&format!("{message}\n"));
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
        Command::OpenMain => main_window(application).show(),
        Command::OpenSession(session_id) => main_window(application).open_session(&session_id),
        Command::TogglePrompt => log::info!("command: toggle the quick prompt"),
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
    format!(
        "bridge: {}\n{window}",
        auth::redact_text(&format!("{bridge:?}"))
    )
}

/// `--eval` 的回答。页面脚本等于在本机已登录的 DSH 会话里动手脚，
/// 所以常驻进程必须在 `DSH_GLANCE_DEBUG` 里点名 `eval` 才肯执行。
fn evaluate_in_page(script: &str) -> String {
    if !debug::flags().eval {
        return "拒绝：仅在 DSH_GLANCE_DEBUG 含 eval 时可用，例如 DSH_GLANCE_DEBUG=1,eval"
            .to_owned();
    }
    let window = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    let Some(window) = window else {
        return "主窗口还没有创建".to_owned();
    };
    match window.evaluate(script) {
        Ok(value) => value,
        Err(error) => format!("页面没有回答：{error}"),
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

/// 主窗口只有一个，第一次打开时才创建。
fn main_window(application: &gtk4::Application) -> Rc<MainWindow> {
    let existing = MAIN_WINDOW.with(|slot| slot.borrow().clone());
    if let Some(window) = existing {
        return window;
    }
    let config =
        CONFIG.with(|slot| Rc::clone(slot.borrow().as_ref().expect("配置在激活时已经加载")));
    let window = MainWindow::new(application, &config, || {
        // 「立即重试」让连接桥清零重试计数，从头再来。
        if let Some(commands) = BRIDGE_COMMANDS.get() {
            let _ = commands.send_blocking(BridgeCommand::Retry);
        }
    });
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

/// 在独立线程上运行连接桥，返回给 UI 线程消费的事件流。
fn start_bridge(configured_base: url::Url) -> async_channel::Receiver<BridgeEvent> {
    let (events, receiver) = async_channel::unbounded();
    let (commands, command_receiver) = async_channel::unbounded();
    let _ = BRIDGE_COMMANDS.set(commands);
    std::thread::Builder::new()
        .name("dsh-bridge".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the tokio runtime builds");
            runtime.block_on(dsh_client::run_bridge(
                configured_base,
                events,
                command_receiver,
            ));
        })
        .expect("the DSH bridge thread starts");
    receiver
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
            BridgeStatus::Failed(error) => format!("failed：{error}"),
        },
        BridgeEvent::Session(event) => {
            let kind = match event {
                SessionEvent::Working { .. } => "working",
                SessionEvent::NeedsInput { .. } => "needs-input",
                SessionEvent::Error { .. } => "error",
                SessionEvent::Done { .. } => "done",
            };
            format!("session {kind} {}", event.session_id())
        }
        BridgeEvent::PromptSubmitted { session_id } => {
            format!("prompt submitted {session_id}")
        }
        BridgeEvent::PromptFailed { .. } => "prompt failed".to_owned(),
    }
}

/// 会创建控件或窗口的测试共用的支撑。gtk-rs 要求 GTK 永远只在首次初始化它的那个线程上
/// 使用，而 libtest 给每个测试各起一个线程；所以进程里只留一个 GTK 线程，测试把闭包交给它。
#[cfg(test)]
pub(crate) mod test_ui {
    use gtk4::gio::prelude::*;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    type Job = Box<dyn FnOnce() + Send + 'static>;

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
}

#[cfg(test)]
mod tests {
    use super::{parse_command_line, Command};
    use std::ffi::OsString;

    fn parse(arguments: &[&str]) -> Result<Vec<Command>, String> {
        parse_command_line(arguments.iter().map(OsString::from))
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
        assert_eq!(parse(&["--status"]), Ok(vec![Command::Status]));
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
}

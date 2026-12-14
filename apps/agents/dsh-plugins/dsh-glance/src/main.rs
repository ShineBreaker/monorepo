pub mod auth;
pub mod blur;
pub mod config;
pub mod dsh_client;
pub mod logging;
pub mod retry;

use dsh_client::{BridgeCommand, BridgeEvent, BridgeStatus, CredentialPaths, SessionEvent};
use gtk4::prelude::*;
use std::ffi::OsString;
use std::sync::OnceLock;
use std::time::Duration;

const APPLICATION_ID: &str = "org.dsh.Glance";

/// UI 线程持有的连接桥命令入口；应用激活后才存在。
static BRIDGE_COMMANDS: OnceLock<async_channel::Sender<BridgeCommand>> = OnceLock::new();

/// 常驻部分（保活与连接桥）只初始化一次；之后的激活只负责把界面带到前台。
static RESIDENT: OnceLock<()> = OnceLock::new();

/// 命令行指令。无参数启动只负责拉起常驻进程，不算指令。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    OpenMain,
    OpenSession(String),
    TogglePrompt,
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
            Some("--quit") => commands.push(Command::Quit),
            Some(other) => return Err(format!("无法识别的参数：{other}")),
            None => return Err("命令行参数不是合法的 UTF-8".to_owned()),
        }
    }
    Ok(commands)
}

fn main() -> glib::ExitCode {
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
        let receiver = start_bridge();
        glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = receiver.recv().await {
                log::debug!("bridge event: {event:?}");
                log::info!("bridge: {}", summarize(&event));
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
            dispatch(application, command);
        }
        glib::ExitCode::SUCCESS
    });
    application.run()
}

fn dispatch(application: &gtk4::Application, command: Command) {
    match command {
        Command::OpenMain => log::info!("command: open the main window"),
        Command::OpenSession(session_id) => log::info!("command: open session {session_id}"),
        Command::TogglePrompt => log::info!("command: toggle the quick prompt"),
        Command::Quit => {
            log::info!("command: quit");
            // 先让这次命令行调用向调用方回执，再退出主实例。
            let application = application.clone();
            glib::timeout_add_local_once(Duration::from_millis(100), move || application.quit());
        }
    }
}

/// 在独立线程上运行连接桥，返回给 UI 线程消费的事件流。
fn start_bridge() -> async_channel::Receiver<BridgeEvent> {
    let configured_base = match config::Config::load() {
        Ok(config) => config.dsh.url,
        Err(error) => {
            log::error!("配置无法加载，暂用默认配置：{error}");
            config::Config::default().dsh.url
        }
    };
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
                CredentialPaths::default(),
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
            BridgeStatus::Connecting { attempt } => {
                format!("connecting（第 {attempt}/5 次尝试前）")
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
    }

    #[test]
    fn unknown_or_incomplete_input_is_rejected_as_a_whole() {
        assert!(parse(&["--open-main", "--nope"]).is_err());
        assert!(parse(&["--open-session"]).is_err());
        assert!(parse(&["--open-session", ""]).is_err());
        assert!(parse(&["extra"]).is_err());
    }
}

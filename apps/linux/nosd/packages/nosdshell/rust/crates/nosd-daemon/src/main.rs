#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use nosd_daemon::hub::Hub;
use nosd_daemon::search::{register_search_rpc, SearchEngine};
use nosd_daemon::server::{
    env_debug_rpc_enabled, resolve_socket_path, Server, ServerConfig,
};

const USAGE: &str = "\
nosd-daemon — nosDshell 统一 UDS 核心服务与 ctl

用法:
  nosd-daemon daemon [--socket PATH] [--debug-rpc]
  nosd-daemon ctl [--socket PATH] [--trace] <command>
  nosd-daemon theme [THEME-OPTIONS...] [IMAGE_OR_JSON]
  nosd-daemon <helper-subcommand> [ARGS...]
  nosd-daemon --version | --help
  nosdctl [--socket PATH] [--trace] <command>

helper 子命令:
  portal | vinput | wl-probe | apply | gtk-refresh | kde-apply |
  kde-apply-scheme | vscode-themes | eds | khal-events

theme 子命令:
  渲染调色板与模板（原 nosd-theme CLI），`nosd-daemon theme --help` 查看选项

ctl 命令:
  ping
  status
  topics
  call <method> [json_args]
  sub <topic>... [--count N]

环境变量:
  NOSD_DAEMON_SOCKET        默认 socket 路径（--socket 优先）
  NOSD_DAEMON_DEBUG_RPC=1   启用 debug.* 集成测试 RPC
  XDG_RUNTIME_DIR           默认 socket 根目录（$XDG_RUNTIME_DIR/nosdshell/daemon.sock）";

fn main() -> ExitCode {
    let mut args = std::env::args();
    let argv0 = args.next().unwrap_or_else(|| "nosd-daemon".to_owned());
    let rest: Vec<String> = args.collect();
    let invoked_as_ctl = Path::new(&argv0)
        .file_name()
        .and_then(|name| name.to_str())
        == Some("nosdctl");
    if !invoked_as_ctl {
        if let Some(code) = nosd_daemon::helpers::try_run_helper_subcommand(&rest) {
            return code;
        }
    }
    if !invoked_as_ctl && rest.first().map(String::as_str) == Some("theme") {
        return ExitCode::from(nosd_daemon::theme_cli::run(&rest[1..]) as u8);
    }
    let result = if invoked_as_ctl {
        nosd_daemon::ctl::run(&rest)
    } else {
        dispatch(&rest)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("nosd-daemon: {err}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("-h") | Some("--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("-V") | Some("--version") => {
            println!("nosd-daemon {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("daemon") => run_daemon(&args[1..]),
        Some("ctl") => nosd_daemon::ctl::run(&args[1..]),
        Some(other) => Err(format!("unknown command: {other}\n\n{USAGE}")),
        None => Err(format!("missing command\n\n{USAGE}")),
    }
}

fn run_daemon(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut debug_rpc = env_debug_rpc_enabled();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--socket" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--socket requires a path".to_owned())?;
                socket = Some(PathBuf::from(value));
            }
            value if value.starts_with("--socket=") => {
                socket = Some(PathBuf::from(&value["--socket=".len()..]));
            }
            "--debug-rpc" => debug_rpc = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("nosd-daemon {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            other => return Err(format!("unknown daemon option: {other}")),
        }
        index += 1;
    }
    let mut config = ServerConfig::new(resolve_socket_path(socket));
    config.allow_debug_rpc = debug_rpc;
    let hub = Arc::new(Hub::new(
        env!("CARGO_PKG_VERSION").to_owned(),
        vec!["core".to_owned()],
    ));
    // 先绑定 UDS（客户端立即可连），再启动运行时并在后台探测 System bus；
    // 网络域的 RPC 在 server.run() 之前注册完成。
    let server = Server::bind(config, hub.clone()).map_err(|err| format!("{err}"))?;
    // 配置存储与 i18n 域在 UDS 绑定之后挂载：ConfigStore 加载 settings.json
    // （必要时执行 v27..=v86 迁移并原子落盘）并启动 inotify 热重载；i18n 按
    // 配置中的 general.language 或系统 locale 加载翻译包并发布 i18n.state。
    let config_store = nosd_daemon::config::store::ConfigStore::attach(
        &hub,
        nosd_daemon::config::store::resolve_settings_path(),
    );
    let user_language = config_store
        .get(Some("general.language"))
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|lang| !lang.is_empty());
    let _i18n = nosd_daemon::config::i18n::I18nStore::attach_with_user_language(
        &hub,
        nosd_daemon::config::i18n::default_translations_dir(),
        user_language.as_deref(),
    );
    let _config = config_store;
    // 频谱/日历/天气/字体/通知域在 UDS 绑定之后挂载：全部按需订阅驱动，
    // 无外部服务或未订阅时静默降级，不阻塞绑定；句柄随 daemon 生命周期持有。
    let _spectrum = nosd_daemon::spectrum::SpectrumController::spawn(
        hub.clone(),
        nosd_daemon::spectrum::SpectrumConfig::default(),
    );
    let calendar_config = nosd_daemon::calendar::CalendarConfig {
        cache_file: Some(nosd_daemon::calendar::shell_cache_file()),
        ..Default::default()
    };
    let _calendar = nosd_daemon::calendar::CalendarController::spawn(
        hub.clone(),
        calendar_config,
    );
    let _weather = nosd_daemon::weather::WeatherController::spawn(
        hub.clone(),
        nosd_daemon::weather::WeatherConfig::default(),
    );
    let _fonts = nosd_daemon::fonts::FontsController::spawn(
        hub.clone(),
        nosd_daemon::fonts::FontsConfig::default(),
    );
    let _notifications = nosd_daemon::notifications::NotificationController::spawn(
        hub.clone(),
        nosd_daemon::notifications::NotificationConfig::default(),
    );
    // 原生剪贴板域在 UDS 绑定之后挂载：默认不采集选区与复制内容，由 shell 按
    // appLauncher.enableClipboardHistory 下发 clipboard.configure 打开；无
    // WAYLAND_DISPLAY 或合成器不支持 data-control 时降级为 available=false；
    // 句柄随 daemon 生命周期持有。
    let _clipboard = nosd_daemon::clipboard::start(
        &hub,
        nosd_daemon::clipboard::ClipboardOptions::default(),
    );
    // 搜索引擎在 UDS 绑定之后挂载：初始应用扫描只在本地读 .desktop 文件，
    // 不阻塞 socket 绑定；RPC 处理器与初始 search.apps 快照在此同步就位。
    register_search_rpc(&hub, SearchEngine::from_env());
    // 成像域在 UDS 绑定之后挂载，随 daemon 生命周期持有。
    let _imaging = nosd_daemon::imaging::ImagingService::attach(&hub);
    // 系统监控域独立线程：首个 sysstat* 订阅到达前阻塞在 recv()，不做周期采样；
    // 句柄随 run_daemon 返回而 Drop，通知线程退出。
    let _sysstat = nosd_daemon::sysstat::start(
        hub.clone(),
        nosd_daemon::sysstat::SysRoot::host(),
    )
    .map_err(|err| format!("failed to start sysstat: {err}"))?;
    let runtime = nosd_daemon::runtime::Runtime::new()
        .map_err(|err| format!("failed to create runtime: {err}"))?;
    // 网络域与蓝牙域共用同一个 tokio Runtime；D-Bus 探测与订阅都在后台任务里，
    // 不阻塞主线程和已绑定的 UDS。
    nosd_daemon::network::install(&hub, &runtime);
    let _bluetooth = nosd_daemon::bluetooth::spawn(hub.clone(), runtime.handle());
    // 合成器域同样非阻塞：RPC 注册与状态发布都在后台线程里完成，
    // 句柄随 run_daemon 返回而 Drop，干净停止工作线程。
    let _compositor = nosd_daemon::compositor::start_with_paths(
        hub.clone(),
        nosd_daemon::compositor::CompositorPaths::from_env(),
    );
    // 硬件域复用同一个 tokio Runtime；初始扫描仅读 sysfs/文件，
    // 系统总线访问都进后台任务，不阻塞已绑定的 UDS。
    let _hardware = nosd_daemon::hardware::start_with_runtime(
        hub.clone(),
        runtime.handle(),
        nosd_daemon::hardware::HardwareOptions::default(),
    );
    server.run().map_err(|err| format!("{err}"))
}

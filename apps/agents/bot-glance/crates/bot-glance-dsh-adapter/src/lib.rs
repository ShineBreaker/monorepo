//! DSH / DS-Bot 后端适配器：把 DSH bridge 与 DS-Bot 客户端封装为统一契约。
//!
//! - 探测：`dsh.home` / `dsh web` TCP 可达性 / `launch-url` 凭据 / DS-Bot 本地端点；
//! - 插件：随包 `bot-glance-dsh-plugin` 通过 `dsh plugin --profile <name> add file:<dir>`
//!   装进 `[dsh].plugin_profile`（默认官方桌面端的 `desktop`），状态按该 profile 的
//!   bundles 与 node_modules 版本判定；
//! - BotClient：列出 DS-Bot 列表并附加默认 DSH Workspace 会话入口；消息按目标路由到
//!   DS-Bot 本地 API 或 DSH 会话桥。

pub mod auth;
pub mod ds_bot;
pub mod dsh_client;
pub mod dsh_link;
pub mod retry;
pub mod session_tracker;
pub mod work_status;

use self::ds_bot::DsBotEndpoint;
use async_channel::Sender;
use bot_glance_backend_api::{
    ActionResponse, Attachment, BackendAdapter, BackendCapabilities, BackendConfigSchema,
    BackendDetection, BackendError, BackendId, BotClient, BotEvent, BotEventStream, BotProfile,
    BotRunState, HistoryMessage, HistoryPage, MessageRole, PluginInstaller, PluginState,
    StreamKind,
};
use bot_glance_core::backend::http::http_get_sync_with_headers;
pub(crate) use bot_glance_core::{i18n, status};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::env;
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};

use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

/// 默认 DSH Workspace 会话入口的 bot id。
pub const WORKSPACE_BOT_ID: &str = "workspace";

/// DSH currently has no adapter-owned fields under [backends.dsh].
pub fn backend_config_schema() -> BackendConfigSchema {
    BackendConfigSchema::default()
}
/// 默认 DSH Workspace 会话入口的别名。
const WORKSPACE_ALIAS: &str = "dsh";
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const DETECT_TIMEOUT: Duration = Duration::from_secs(2);
/// 随包 DSH 插件的目录覆盖（测试与非常规安装布局用）。
const DSH_PLUGIN_DIR_ENV: &str = "BOT_GLANCE_DSH_PLUGIN_DIR";
/// 随包插件默认安装到官方 DeepSeek Harness Desktop 使用的 profile。
pub const DEFAULT_PLUGIN_PROFILE: &str = "desktop";
/// 随包 DSH 插件目录名（开发检出）。
const DSH_PLUGIN_DIR_NAME: &str = "bot-glance-dsh-plugin";

/// 官方桌面前端的配置标识，不是可执行文件名。
pub const DESKTOP_FRONTEND: &str = "deepseek-harness-desktop";

/// 与 DSH 自身的 profile 命名规则一致，避免把插件管理命令导向目录之外。
pub fn valid_plugin_profile(profile: &str) -> bool {
    !profile.is_empty()
        && profile.trim() == profile
        && !matches!(profile, "." | ".." | "node_modules")
        && !profile.contains(['/', '\\'])
        && !profile.chars().any(char::is_control)
}

fn canonical_plugin_profile(profile: &str) -> &str {
    if profile.eq_ignore_ascii_case("desktop") {
        "desktop"
    } else {
        profile
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct DshConfig {
    /// DSH Web 服务基址；加载后保证是 HTTP(S) 且以 `/` 结尾。
    pub url: Url,
    pub home: PathBuf,
    pub retry_max_attempts: usize,
    pub retry_step_secs: u64,
    /// 打开 DSH 前端时使用的实现 id。
    pub frontend: String,
    /// 启动 bot-glance 时是否自动拉起配置的 DSH 前端。
    pub open_on_startup: bool,
    /// 随包 DSH 插件安装、检测与卸载所在的 profile。
    pub plugin_profile: String,
}

impl Default for DshConfig {
    fn default() -> Self {
        Self {
            url: Url::parse("http://127.0.0.1:3080/").expect("the default DSH URL is valid"),
            home: env::var_os("DSH_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("~/.dsh")),
            retry_max_attempts: crate::retry::MAX_RETRIES,
            retry_step_secs: crate::retry::RETRY_STEP_SECS,
            frontend: DESKTOP_FRONTEND.to_owned(),
            open_on_startup: false,
            plugin_profile: DEFAULT_PLUGIN_PROFILE.to_owned(),
        }
    }
}

/// DSH 适配器的连接与测试选项。
#[derive(Clone, Debug)]
pub struct DshOptions {
    /// DSH 主目录（`[dsh].home`）。
    pub home: PathBuf,
    /// 随包插件安装、检测与卸载所在的 profile。
    pub plugin_profile: String,
    /// DSH Web 服务基址（已规范化为带尾斜杠）。
    pub url: String,
    /// 登录凭据文件 `launch-url`。
    pub launch_url_path: PathBuf,
    /// 会话凭据文件 `session`。
    pub session_path: PathBuf,
    /// 已解析的 DS-Bot 端点（未配置或未发现时为 `None`）。
    pub ds_bot: Option<DsBotEndpoint>,
    /// 插件管理 CLI；`desktop` 优先官方桌面端自带入口，其余 profile 优先 `dsh`。
    pub dsh_binary: Option<PathBuf>,
    /// 覆盖安装探针；`None` 时按本机痕迹判断。
    pub installed: Option<bool>,
    /// 随包 `bot-glance-dsh-plugin` 目录。
    pub plugin_dir: Option<PathBuf>,
}

impl DshOptions {
    /// 从应用配置构造选项（读取进程环境、凭据路径与随包插件）。
    pub fn from_config(config: &DshConfig, endpoint: &str, token: &str) -> Self {
        let home = config.home.clone();
        let launch_url_path =
            auth::resolve_launch_url_path().unwrap_or_else(|_| home.join("launch-url"));
        let session_path = auth::resolve_session_path().unwrap_or_else(|_| home.join("session"));
        let ds_bot = ds_bot::resolve(
            endpoint,
            token,
            &home,
            std::env::var(ds_bot::TOKEN_ENV).ok(),
        );
        Self {
            home,
            plugin_profile: config.plugin_profile.clone(),
            url: config.url.to_string(),
            launch_url_path,
            session_path,
            ds_bot,
            dsh_binary: find_plugin_cli(&config.plugin_profile),
            installed: None,
            plugin_dir: locate_dsh_plugin_dir(),
        }
    }
}

/// 查找随包 `bot-glance-dsh-plugin` 目录：环境变量 → 安装前缀 → 源码树。
fn locate_dsh_plugin_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DSH_PLUGIN_DIR_ENV).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let mut candidates = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("plugins")
        .join(DSH_PLUGIN_DIR_NAME)];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(prefix) = exe.parent().and_then(|bin| bin.parent()) {
            candidates.push(prefix.join("share/bot-glance/dsh-plugin"));
        }
    }
    candidates.push(PathBuf::from("/usr/share/bot-glance/dsh-plugin"));
    candidates.push(PathBuf::from("/usr/local/share/bot-glance/dsh-plugin"));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("plugins").join(DSH_PLUGIN_DIR_NAME));
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("package.json").is_file())
}

/// 日常 `dsh` CLI：PATH 优先，再查常见安装目录。
fn find_dsh() -> Option<PathBuf> {
    let mut candidates = std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .map(|directory| directory.join("dsh"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join(".local/bin/dsh"));
        candidates.push(home.join(".guix-profile/bin/dsh"));
    }
    candidates.push(PathBuf::from("/run/current-system/profile/bin/dsh"));
    candidates.push(PathBuf::from("/usr/local/bin/dsh"));
    candidates
        .into_iter()
        .find(|candidate| is_executable_file(candidate))
}

fn is_executable_file(candidate: &Path) -> bool {
    fs::metadata(candidate).is_ok_and(|metadata| {
        if !metadata.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            metadata.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            true
        }
    })
}

/// 官方桌面端自带 CLI 能管理其保留的 `desktop` profile；普通 `dsh` 会拒绝该操作。
fn find_plugin_cli(profile: &str) -> Option<PathBuf> {
    if canonical_plugin_profile(profile) == DEFAULT_PLUGIN_PROFILE {
        find_desktop_cli().or_else(find_dsh)
    } else {
        find_dsh().or_else(find_desktop_cli)
    }
}

fn find_desktop_cli() -> Option<PathBuf> {
    let mut executables = Vec::new();
    if let Some(configured) =
        std::env::var_os("DEEPSEEK_HARNESS_BIN").filter(|value| !value.is_empty())
    {
        executables.push(PathBuf::from(configured));
    }
    if let Some(path) = std::env::var_os("PATH") {
        executables.extend(
            std::env::split_paths(&path)
                .map(|directory| directory.join("deepseek-harness"))
                .collect::<Vec<_>>(),
        );
    }
    executables.extend(
        desktop_executable_candidates()
            .into_iter()
            .filter(|candidate| is_executable_file(candidate)),
    );
    executables
        .into_iter()
        .find_map(|executable| desktop_cli_for_executable(&executable))
}

fn desktop_executable_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join(".local/bin/deepseek-harness"));
        candidates.push(home.join(".guix-home/profile/bin/deepseek-harness"));
        candidates.push(home.join(".guix-profile/bin/deepseek-harness"));
        candidates.push(home.join(".local/share/deepseek-harness/deepseek-harness"));
    }
    candidates.push(PathBuf::from("/usr/local/bin/deepseek-harness"));
    candidates.push(PathBuf::from("/usr/bin/deepseek-harness"));
    candidates.push(PathBuf::from("/opt/DeepSeek Harness/deepseek-harness"));
    candidates.push(PathBuf::from("/opt/deepseek-harness/deepseek-harness"));
    candidates
}

fn desktop_cli_for_executable(executable: &Path) -> Option<PathBuf> {
    let resolved = fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    let mut directory = resolved.parent();
    for _ in 0..4 {
        let Some(current) = directory else {
            break;
        };
        for candidate in [
            current.join("resources/runtime/cli/bin/dsh"),
            current.join("lib/deepseek-harness-desktop/resources/runtime/cli/bin/dsh"),
        ] {
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        directory = current.parent();
    }
    None
}

struct DshShared {
    options: DshOptions,
    http: reqwest::Client,
    workspace_session: Mutex<Option<String>>,
    subscribers: Mutex<Vec<Sender<BotEvent>>>,
}

/// DSH / DS-Bot 后端适配器。
#[derive(Clone)]
pub struct DshBackend {
    shared: Arc<DshShared>,
}

impl std::fmt::Debug for DshBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DshBackend")
            .field("url", &self.shared.options.url)
            .field("home", &self.shared.options.home)
            .finish()
    }
}

impl DshBackend {
    pub const DISPLAY_NAME: &'static str = "DSH";

    /// 从应用配置构造适配器。
    pub fn from_config(values: &toml::Table, options: DshOptions) -> Result<Self, BackendError> {
        backend_config_schema().validate(values)?;
        Self::with_options(options)
    }

    /// 用显式选项构造（测试与自定义环境）。
    pub fn with_options(options: DshOptions) -> Result<Self, BackendError> {
        Url::parse(&options.url)
            .map_err(|error| BackendError::InvalidInput(format!("invalid DSH URL: {error}")))?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        Ok(Self {
            shared: Arc::new(DshShared {
                options,
                http,
                workspace_session: Mutex::new(None),
                subscribers: Mutex::new(Vec::new()),
            }),
        })
    }

    /// 把连接桥事件广播给当前订阅者；供 `main.rs` 的单一 DSH bridge 调用，不新建第二条连接。
    pub fn publish_bridge_event(&self, event: &dsh_client::BridgeEvent) {
        for bot_event in bridge_event_to_bot_events(event) {
            self.emit(bot_event);
        }
    }

    /// 向所有订阅者非阻塞发送一条统一事件，并顺手清理已关闭的接收端。
    fn emit(&self, event: BotEvent) {
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        for sender in subscribers.iter() {
            let _ = sender.try_send(event.clone());
        }
    }

    async fn send_workspace(
        &self,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<(), BackendError> {
        let base = Url::parse(&self.shared.options.url)
            .map_err(|error| BackendError::Unavailable(error.to_string()))?;
        let paths: Vec<PathBuf> = attachments
            .iter()
            .map(|attachment| PathBuf::from(&attachment.path))
            .collect();
        let client = dsh_client::connect_from(
            &dsh_client::CredentialPaths {
                launch_url: self.shared.options.launch_url_path.clone(),
                session: self.shared.options.session_path.clone(),
            },
            base,
        )
        .await
        .map_err(|error| BackendError::Unavailable(format!("DSH connect failed: {error}")))?;
        let existing = self
            .shared
            .workspace_session
            .lock()
            .ok()
            .and_then(|session| session.clone());
        if let Some(session_id) = existing {
            client
                .send_to_session(&session_id, text, &paths)
                .await
                .map_err(|error| {
                    BackendError::Unavailable(format!("DSH session/prompt failed: {error}"))
                })?;
            return Ok(());
        }
        let session_id = client.start_session(text, &paths).await.map_err(|error| {
            BackendError::Unavailable(format!("DSH session/create failed: {error}"))
        })?;
        if let Ok(mut guard) = self.shared.workspace_session.lock() {
            *guard = Some(session_id);
        }
        Ok(())
    }
}

impl BackendAdapter for DshBackend {
    fn id(&self) -> BackendId {
        BackendId::Dsh
    }

    fn display_name(&self) -> &str {
        Self::DISPLAY_NAME
    }

    fn config_schema(&self) -> BackendConfigSchema {
        backend_config_schema()
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            // DS-Bot 提供多 Bot；没有 DS-Bot 时仍保留默认 DSH Workspace 入口。
            multi_bot: self.shared.options.ds_bot.is_some(),
            streaming: true,
            approvals: true,
            questions: true,
            workspace_mode: true,
            pet_control_tool: false,
        }
    }

    fn detect(&self) -> BackendDetection {
        if let Some(installed) = self.shared.options.installed {
            if !installed {
                return BackendDetection::NotInstalled;
            }
        } else {
            let any_trace = self.shared.options.home.is_dir()
                || self.shared.options.dsh_binary.is_some()
                || self.shared.options.ds_bot.is_some()
                || self.shared.options.launch_url_path.is_file()
                || self.shared.options.session_path.is_file()
                || auth::resolve_launch_url_path().is_ok_and(|path| path.is_file());
            if !any_trace {
                return BackendDetection::NotInstalled;
            }
        }
        let Ok(base) = Url::parse(&self.shared.options.url) else {
            return BackendDetection::Stopped;
        };
        if !tcp_reachable(&base, PROBE_TIMEOUT) {
            return BackendDetection::Stopped;
        }
        let has_launch_url =
            auth::load_launch_url_from_path(&self.shared.options.launch_url_path).is_ok();
        if !has_launch_url {
            return BackendDetection::NeedsAuth;
        }
        let bots_count = match &self.shared.options.ds_bot {
            Some(endpoint) => 1 + sync_ds_bot_count(endpoint),
            None => 1,
        };
        BackendDetection::Ready { bots_count }
    }

    fn can_enable_without_auth(&self) -> bool {
        true
    }

    fn is_workspace_target(&self, bot_id: &str) -> bool {
        matches!(bot_id, WORKSPACE_BOT_ID | WORKSPACE_ALIAS)
    }

    fn shutdown(&self) {
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.clear();
    }
}

impl PluginInstaller for DshBackend {
    /// 按目标 profile 的 bundles 与 node_modules 安装版本判定插件状态。
    fn plugin_state(&self) -> PluginState {
        let Some(plugin_dir) = self.shared.options.plugin_dir.as_ref() else {
            return PluginState::NotInstalled;
        };
        let Some(local) = read_package_manifest(plugin_dir) else {
            return PluginState::NotInstalled;
        };
        let profile_dir = self.profile_dir();
        let Some(manifest) = read_json_file(&profile_dir.join("package.json")) else {
            return PluginState::NotInstalled;
        };
        if !profile_lists_bundle(&manifest, &local.name) {
            return PluginState::NotInstalled;
        }
        let Some(installed) =
            read_package_manifest(&profile_dir.join("node_modules").join(&local.name))
        else {
            return PluginState::NotInstalled;
        };
        if installed.version == local.version {
            PluginState::Active
        } else {
            PluginState::Outdated
        }
    }

    async fn enable_backend(&self) -> Result<(), BackendError> {
        let backend = self.clone();
        tokio::task::spawn_blocking(move || {
            if backend.plugin_state() == PluginState::Active {
                return Ok(());
            }
            backend.install_plugin()?;
            match backend.plugin_state() {
                PluginState::Active => Ok(()),
                state => Err(BackendError::PluginInstallFailed(format!(
                    "DSH plugin is still {state:?} after install"
                ))),
            }
        })
        .await
        .map_err(|error| BackendError::PluginInstallFailed(error.to_string()))?
    }

    async fn disable_backend(&self) -> Result<(), BackendError> {
        // DSH 插件没有独立的启停开关：关闭后端只断开连接，插件留在 profile 里。
        Ok(())
    }

    async fn uninstall_plugin(&self) -> Result<(), BackendError> {
        let backend = self.clone();
        tokio::task::spawn_blocking(move || backend.remove_plugin())
            .await
            .map_err(|error| BackendError::PluginInstallFailed(error.to_string()))?
    }
}

struct PackageManifest {
    name: String,
    version: String,
}

fn read_json_file(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn read_package_manifest(dir: &Path) -> Option<PackageManifest> {
    let json = read_json_file(&dir.join("package.json"))?;
    let name = json.get("name").and_then(Value::as_str)?.trim().to_owned();
    if name.is_empty() {
        return None;
    }
    let version = json
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    Some(PackageManifest { name, version })
}

/// DSH profile 的 `dsh.profile.bundles` 是否列了这个插件包。
fn profile_lists_bundle(manifest: &Value, name: &str) -> bool {
    manifest
        .pointer("/dsh/profile/bundles")
        .and_then(Value::as_array)
        .is_some_and(|bundles| {
            bundles
                .iter()
                .filter_map(Value::as_str)
                .any(|entry| entry == name)
        })
}

/// 跑一条 `dsh plugin --profile <name> <args...>`，把非零退出与输出尾巴拼成失败原因。
fn run_dsh_plugin(
    dsh: &Path,
    home: &Path,
    profile: &str,
    args: &[&str],
) -> Result<(), BackendError> {
    let output = std::process::Command::new(dsh)
        .arg("plugin")
        .arg("--profile")
        .arg(canonical_plugin_profile(profile))
        .args(args)
        .env("DSH_HOME", home)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| {
            BackendError::PluginInstallFailed(format!(
                "cannot run {} plugin: {error}",
                dsh.display()
            ))
        })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    let tail: String = detail
        .chars()
        .rev()
        .take(400)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Err(BackendError::PluginInstallFailed(format!(
        "dsh plugin {} failed ({}): {tail}",
        args.join(" "),
        output.status
    )))
}

impl DshBackend {
    fn profile_dir(&self) -> PathBuf {
        self.shared
            .options
            .home
            .join("profiles")
            .join(canonical_plugin_profile(
                &self.shared.options.plugin_profile,
            ))
    }

    /// 安装或更新随包插件：`dsh plugin --profile <name> add file:<dir>`。
    fn install_plugin(&self) -> Result<(), BackendError> {
        let dir = self
            .shared
            .options
            .plugin_dir
            .as_ref()
            .filter(|dir| dir.join("package.json").is_file())
            .ok_or_else(|| {
                BackendError::PluginInstallFailed(
                    "bundled DSH plugin directory is unavailable".to_string(),
                )
            })?;
        let dsh = self.plugin_cli().ok_or_else(|| {
            BackendError::PluginInstallFailed("dsh executable not found".to_string())
        })?;
        let argument = format!("file:{}", dir.display());
        run_dsh_plugin(
            dsh,
            &self.shared.options.home,
            &self.shared.options.plugin_profile,
            &["add", &argument],
        )
    }

    /// 卸载随包插件：`dsh plugin --profile <name> remove <package>`。
    fn remove_plugin(&self) -> Result<(), BackendError> {
        let dir = self.shared.options.plugin_dir.as_ref().ok_or_else(|| {
            BackendError::PluginInstallFailed(
                "bundled DSH plugin directory is unavailable".to_string(),
            )
        })?;
        let name = read_package_manifest(dir)
            .map(|package| package.name)
            .ok_or_else(|| {
                BackendError::PluginInstallFailed(
                    "bundled DSH plugin manifest is unreadable".to_string(),
                )
            })?;
        let dsh = self.plugin_cli().ok_or_else(|| {
            BackendError::PluginInstallFailed("dsh executable not found".to_string())
        })?;
        run_dsh_plugin(
            dsh,
            &self.shared.options.home,
            &self.shared.options.plugin_profile,
            &["remove", &name],
        )
    }

    fn plugin_cli(&self) -> Option<&Path> {
        self.shared.options.dsh_binary.as_deref()
    }
}

impl BotClient for DshBackend {
    async fn list_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
        let mut profiles = vec![workspace_profile()];
        let Some(endpoint) = self.shared.options.ds_bot.as_ref() else {
            return Ok(profiles);
        };
        let bots = ds_bot::fetch_bots(&self.shared.http, endpoint)
            .await
            .map_err(|error| {
                BackendError::Unavailable(format!("DS-Bot list bots failed: {error:?}"))
            })?;
        for bot in bots {
            let name = if bot.name.trim().is_empty() {
                bot.id.clone()
            } else {
                bot.name.clone()
            };
            let state = if bot.busy {
                BotRunState::Working
            } else {
                BotRunState::Idle
            };
            let status = if bot.busy { "busy" } else { "idle" };
            profiles.push(BotProfile {
                backend: BackendId::Dsh,
                bot_id: bot.id.clone(),
                name,
                slug: bot.id,
                avatar: None,
                color: None,
                state,
                dm_thread_id: bot.session_id,
                status: Some(status.to_string()),
            });
        }
        Ok(profiles)
    }

    async fn send_message(
        &self,
        target_bot: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<(), BackendError> {
        let target = target_bot.trim();
        if target.is_empty() || (text.trim().is_empty() && attachments.is_empty()) {
            return Err(BackendError::InvalidInput(
                "target_bot and message payload are required".to_string(),
            ));
        }
        let workspace = target == WORKSPACE_BOT_ID || target == WORKSPACE_ALIAS;
        let bot_id = if workspace { WORKSPACE_BOT_ID } else { target };
        self.emit(status_event(bot_id, BotRunState::Working, "sending"));
        let result = if workspace {
            self.send_workspace(text, attachments).await
        } else {
            match self.shared.options.ds_bot.as_ref() {
                Some(endpoint) => {
                    let payload = compose_message_text(text, attachments);
                    match ds_bot::send_message(&self.shared.http, endpoint, target, &payload).await
                    {
                        Ok(response) => {
                            if let Some(delta) = ds_bot_response_delta(bot_id, &response) {
                                self.emit(delta);
                            }
                            Ok(())
                        }
                        Err(error) => Err(BackendError::Unavailable(format!(
                            "DS-Bot send failed: {error}"
                        ))),
                    }
                }
                None => Err(BackendError::Unavailable(
                    "DS-Bot endpoint is not configured".to_string(),
                )),
            }
        };
        match &result {
            Ok(()) => self.emit(status_event(bot_id, BotRunState::Done, "done")),
            Err(error) => self.emit(status_event(bot_id, BotRunState::Error, error.to_string())),
        }
        result
    }

    async fn fetch_history(
        &self,
        target_bot: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPage, BackendError> {
        let target = target_bot.trim();
        if target.is_empty() {
            return Err(BackendError::InvalidInput(
                "target_bot is required".to_string(),
            ));
        }
        if target == WORKSPACE_BOT_ID || target == WORKSPACE_ALIAS {
            return Err(BackendError::Unavailable(
                "DSH workspace history requires an active session bridge".to_string(),
            ));
        }
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        let (history_cursor, limit) = match cursor.map(str::trim).filter(|value| !value.is_empty())
        {
            Some(value) if value.chars().all(|ch| ch.is_ascii_digit()) => {
                let limit = value.parse::<u32>().ok().map(|limit| limit.clamp(1, 200));
                (None, limit)
            }
            Some(value) => {
                let parsed: ds_bot::HistoryCursor = serde_json::from_str(value).map_err(|_| {
                    BackendError::InvalidInput("invalid DS-Bot history cursor".to_string())
                })?;
                (Some(parsed), None)
            }
            None => (None, None),
        };
        let response = ds_bot::fetch_history(
            &self.shared.http,
            endpoint,
            target,
            history_cursor.as_ref(),
            limit,
        )
        .await
        .map_err(|error| BackendError::Unavailable(format!("DS-Bot history failed: {error:?}")))?;
        let messages = response
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let id = item
                    .seq
                    .map(|seq| format!("seq-{seq}"))
                    .unwrap_or_else(|| format!("item-{index}"));
                let kind = item.kind.to_ascii_lowercase();
                let role = if kind.contains("user") {
                    MessageRole::User
                } else if kind.contains("assistant")
                    || kind.contains("bot")
                    || kind.contains("agent")
                {
                    MessageRole::Assistant
                } else {
                    MessageRole::System
                };
                let timestamp_ms = item
                    .time
                    .as_ref()
                    .and_then(|time| {
                        time.as_u64()
                            .or_else(|| time.as_str().and_then(|text| text.parse::<u64>().ok()))
                    })
                    .unwrap_or(0);
                HistoryMessage {
                    id,
                    role,
                    text: item.text,
                    timestamp_ms,
                }
            })
            .collect();
        let next_cursor = response
            .cursor
            .and_then(|cursor| serde_json::to_string(&cursor).ok());
        Ok(HistoryPage {
            messages,
            next_cursor,
        })
    }

    async fn respond_action(
        &self,
        action_id: &str,
        answer: ActionResponse,
    ) -> Result<(), BackendError> {
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        let Some((run_id, action)) = action_id.split_once(':') else {
            return Err(BackendError::InvalidInput(
                "DSH action id must use the run_id:action_id form".to_string(),
            ));
        };
        if run_id.trim().is_empty() || action.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "DSH action id must use the run_id:action_id form".to_string(),
            ));
        }
        let respond = match answer {
            ActionResponse::Approve => {
                ds_bot::RespondAnswer::Approval(ds_bot::ApprovalChoice::Allow)
            }
            ActionResponse::Reject { .. } => {
                ds_bot::RespondAnswer::Approval(ds_bot::ApprovalChoice::Reject)
            }
            ActionResponse::Text(text) => ds_bot::RespondAnswer::Text(text),
            ActionResponse::Choice { index } => {
                ds_bot::RespondAnswer::Selected(vec![index.to_string()])
            }
        };
        ds_bot::respond_run(&self.shared.http, endpoint, run_id, action, respond)
            .await
            .map(|_| ())
            .map_err(|error| BackendError::Unavailable(format!("DS-Bot respond failed: {error:?}")))
    }

    async fn cancel_run(&self, run_id: &str) -> Result<(), BackendError> {
        let endpoint = self.shared.options.ds_bot.as_ref().ok_or_else(|| {
            BackendError::Unavailable("DS-Bot endpoint is not configured".to_string())
        })?;
        ds_bot::cancel_run(&self.shared.http, endpoint, run_id)
            .await
            .map(|_| ())
            .map_err(|error| BackendError::Unavailable(format!("DS-Bot cancel failed: {error:?}")))
    }

    async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
        let (sender, receiver) = async_channel::unbounded();
        let mut subscribers = match self.shared.subscribers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        subscribers.retain(|sender| !sender.is_closed());
        subscribers.push(sender);
        Ok(receiver)
    }
}

/// 把连接桥事件映射为统一后端事件；DSH 侧事件由现有单一 bridge 广播进来。
pub fn bridge_event_to_bot_events(event: &dsh_client::BridgeEvent) -> Vec<BotEvent> {
    match event {
        dsh_client::BridgeEvent::Session(session) => vec![session_event_to_bot_event(session)],
        dsh_client::BridgeEvent::Work(dsh_client::WorkStreamMsg::Event(raw)) => {
            stream_delta_from_work_event(raw).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn session_event_to_bot_event(event: &dsh_client::SessionEvent) -> BotEvent {
    let (bot_id, state, summary) = match event {
        dsh_client::SessionEvent::Working { session_id, .. } => {
            (session_id, BotRunState::Working, "working")
        }
        dsh_client::SessionEvent::NeedsInput {
            session_id,
            summary,
            ..
        } => {
            let summary = if summary.trim().is_empty() {
                "needs-input"
            } else {
                summary.as_str()
            };
            (session_id, BotRunState::NeedsInput, summary)
        }
        dsh_client::SessionEvent::Done { session_id, .. } => {
            (session_id, BotRunState::Done, "done")
        }
        dsh_client::SessionEvent::Error {
            session_id,
            message,
            ..
        } => {
            let summary = if message.trim().is_empty() {
                "error"
            } else {
                message.as_str()
            };
            (session_id, BotRunState::Error, summary)
        }
        dsh_client::SessionEvent::Removed { session_id } => {
            (session_id, BotRunState::Idle, "removed")
        }
    };
    status_event(bot_id, state, summary)
}

/// 从 observe 事件中提取可用的文本/流式增量；形状不符时返回 `None`。
fn stream_delta_from_work_event(raw: &dsh_client::WorkEvent) -> Option<BotEvent> {
    let event_type = raw.event_type.to_ascii_lowercase();
    let streaming = event_type.contains("delta")
        || event_type.contains("chunk")
        || event_type.contains("stream");
    let message = event_type == "assistant/message" || event_type == "message";
    if !streaming && !message {
        return None;
    }
    let chunk = work_event_text(&raw.data)?;
    let kind = if event_type.contains("thinking") {
        StreamKind::Thinking
    } else if event_type.contains("tool") {
        StreamKind::ToolProgress
    } else {
        StreamKind::Text
    };
    Some(BotEvent::StreamDelta {
        backend: BackendId::Dsh,
        run_id: raw.session_id.clone(),
        conversation_id: Some(raw.session_id.clone()),
        kind,
        chunk,
    })
}

fn work_event_text(data: &Value) -> Option<String> {
    let direct = ["text", "delta", "chunk", "content"]
        .iter()
        .find_map(|key| text_from_value(data.get(*key)));
    let nested = data
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(|content| text_from_value(Some(content)));
    direct.or(nested).filter(|text| !text.is_empty())
}

fn text_from_value(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => (!text.is_empty()).then(|| text.clone()),
        Value::Array(items) => {
            let joined = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.as_str()),
                    Value::Object(map) => {
                        let block_type = map.get("type").and_then(Value::as_str);
                        let text = match block_type {
                            Some("text") | None => map.get("text"),
                            Some("thinking") => map.get("thinking").or_else(|| map.get("text")),
                            _ => None,
                        };
                        text.and_then(Value::as_str)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            (!joined.is_empty()).then_some(joined)
        }
        _ => None,
    }
}

fn status_event(bot_id: &str, state: BotRunState, summary: impl Into<String>) -> BotEvent {
    BotEvent::StatusChanged {
        backend: BackendId::Dsh,
        bot_id: bot_id.to_string(),
        state,
        summary: summary.into(),
        title: None,
        task: None,
        progress: None,
    }
}

/// DS-Bot 非流式响应体里若带文本，转成 `StreamDelta` 供统一事件流消费。
fn ds_bot_response_delta(bot_id: &str, response: &Value) -> Option<BotEvent> {
    let run_id = ["runId", "run_id"]
        .iter()
        .find_map(|key| response.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(bot_id)
        .to_owned();
    let chunk = ["text", "reply", "content"]
        .iter()
        .find_map(|key| response.get(*key).and_then(Value::as_str))
        .or_else(|| {
            response
                .get("message")
                .and_then(|message| message.get("text"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_owned();
    let conversation_id = ["sessionId", "session_id"]
        .iter()
        .find_map(|key| response.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Some(BotEvent::StreamDelta {
        backend: BackendId::Dsh,
        run_id,
        conversation_id,
        kind: StreamKind::Text,
        chunk,
    })
}

fn workspace_profile() -> BotProfile {
    BotProfile {
        backend: BackendId::Dsh,
        bot_id: WORKSPACE_BOT_ID.to_string(),
        name: "DSH Workspace".to_string(),
        slug: "dsh-workspace".to_string(),
        avatar: None,
        color: None,
        state: BotRunState::Idle,
        dm_thread_id: None,
        status: Some("workspace".to_string()),
    }
}

fn compose_message_text(text: &str, attachments: &[Attachment]) -> String {
    if attachments.is_empty() {
        return text.to_owned();
    }
    let mut out = text.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str("Attachments:\n");
    for attachment in attachments {
        out.push_str(&format!("- {}: {}\n", attachment.name, attachment.path));
    }
    out
}

fn tcp_reachable(base: &Url, timeout: Duration) -> bool {
    let Some(host) = base.host_str() else {
        return false;
    };
    let port = base
        .port_or_known_default()
        .unwrap_or(if base.scheme() == "https" { 443 } else { 80 });
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    for address in addresses {
        if TcpStream::connect_timeout(&address, timeout).is_ok() {
            return true;
        }
    }
    false
}

fn sync_ds_bot_count(endpoint: &DsBotEndpoint) -> usize {
    let Ok(base) = Url::parse(&format!("{}/", endpoint.base_url.trim_end_matches('/'))) else {
        return 0;
    };
    let authorization = format!("Bearer {}", endpoint.token);
    let Ok((status, body)) = http_get_sync_with_headers(
        &base,
        "v1/bots",
        &[("Authorization", authorization.as_str())],
        DETECT_TIMEOUT,
    ) else {
        return 0;
    };
    if !(200..300).contains(&status) {
        return 0;
    }
    let Ok(json) = serde_json::from_slice::<Value>(&body) else {
        return 0;
    };
    json.get("bots")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bot_glance_backend_api::{BackendPort, BackendRegistration};
    use std::fs;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    async fn next_event(stream: &BotEventStream) -> BotEvent {
        tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("event timeout")
            .expect("event")
    }

    struct MockDsServer {
        base_url: String,
        requests: Arc<Mutex<Vec<(String, String, String)>>>,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockDsServer {
        fn start(bots: Value) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock ds");
            listener.set_nonblocking(true).expect("nonblocking mock ds");
            let address = listener.local_addr().expect("mock ds address");
            let bots = Arc::new(Mutex::new(bots));
            let requests: Arc<Mutex<Vec<(String, String, String)>>> =
                Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let thread_bots = bots.clone();
            let thread_requests = requests.clone();
            let thread_stop = stop.clone();
            let handle = std::thread::spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let Some((method, target, authorization, body)) =
                                read_http_request(&mut stream)
                            else {
                                continue;
                            };
                            let (status, response) = respond(&method, &target, &thread_bots, &body);
                            thread_requests.lock().expect("requests lock").push((
                                method,
                                target,
                                format!("auth={authorization} body={body}"),
                            ));
                            write_http_response(&mut stream, status, &response);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                base_url: format!("http://{address}"),
                requests,
                stop,
                handle: Some(handle),
            }
        }

        fn requests(&self) -> Vec<(String, String, String)> {
            self.requests.lock().expect("requests lock").clone()
        }
    }

    impl Drop for MockDsServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, String, String)> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        let header_end = loop {
            let read = stream.read(&mut chunk).ok()?;
            if read == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break position;
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let mut parts = head.lines().next()?.split_whitespace();
        let method = parts.next()?.to_owned();
        let target = parts.next()?.to_owned();
        let mut content_length = 0usize;
        let mut authorization = String::new();
        for line in head.lines().skip(1) {
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim().to_ascii_lowercase();
                if name == "content-length" {
                    content_length = value.trim().parse().unwrap_or(0);
                } else if name == "authorization" {
                    authorization = value.trim().to_owned();
                }
            }
        }
        let mut body = buffer[header_end + 4..].to_vec();
        while body.len() < content_length {
            let read = stream.read(&mut chunk).ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read]);
        }
        Some((
            method,
            target,
            authorization,
            String::from_utf8_lossy(&body).into_owned(),
        ))
    }

    fn write_http_response(stream: &mut TcpStream, status: u16, body: &Value) {
        let text = body.to_string();
        let reason = match status {
            200 => "OK",
            404 => "Not Found",
            _ => "Status",
        };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    fn respond(method: &str, target: &str, bots: &Arc<Mutex<Value>>, _body: &str) -> (u16, Value) {
        let path = target.split('?').next().unwrap_or(target);
        if method == "GET" && path == "/v1/bots" {
            return (200, bots.lock().expect("bots lock").clone());
        }
        if method == "POST" && path.ends_with("/messages") {
            return (
                200,
                serde_json::json!({
                    "ok": true,
                    "runId": "run-1",
                    "sessionId": "session-bot-1",
                    "text": "pong"
                }),
            );
        }
        if method == "POST" && path.ends_with("/cancel") {
            return (
                200,
                serde_json::json!({"runId": "run-1", "status": "cancelled"}),
            );
        }
        if method == "POST" && path.ends_with("/respond") {
            return (
                200,
                serde_json::json!({"runId": "run-1", "status": "running"}),
            );
        }
        if method == "GET" && path.ends_with("/messages") {
            return (
                200,
                serde_json::json!({
                    "botId": "bot-1",
                    "items": [
                        {"kind": "user", "text": "hello", "seq": 1},
                        {"kind": "assistant", "text": "world", "seq": 2}
                    ],
                    "cursor": {"part": 1}
                }),
            );
        }
        (404, serde_json::json!({"error": "not found"}))
    }

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bot-glance-dsh-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_launch_url(path: &Path, port: u16) {
        fs::create_dir_all(path.parent().expect("launch url parent")).expect("create config dir");
        let contents = format!("http://127.0.0.1:{port}/?token=abcdefghijklmnop\n");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).expect("create launch url");
        file.write_all(contents.as_bytes())
            .expect("write launch url");
    }

    fn backend_for(server: &MockDsServer, home: PathBuf, launch_url: PathBuf) -> DshBackend {
        DshBackend::with_options(DshOptions {
            home,
            plugin_profile: DEFAULT_PLUGIN_PROFILE.to_owned(),
            url: format!("{}/", server.base_url),
            launch_url_path: launch_url,
            session_path: temp_dir("session").join("session"),
            ds_bot: Some(DsBotEndpoint {
                base_url: server.base_url.clone(),
                token: "test-token".to_string(),
            }),
            dsh_binary: None,
            installed: Some(true),
            plugin_dir: None,
        })
        .expect("build DSH backend")
    }

    #[test]
    fn detect_reports_not_installed_stopped_needs_auth_and_ready() {
        let server = MockDsServer::start(serde_json::json!({
            "bots": [{"id": "bot-1", "name": "Bot 1", "busy": false}]
        }));
        let home = temp_dir("home");
        let launch_url = temp_dir("config").join("launch-url");
        write_launch_url(
            &launch_url,
            server
                .base_url
                .rsplit(':')
                .next()
                .and_then(|tail| tail.trim_end_matches('/').parse().ok())
                .expect("port"),
        );

        let backend = backend_for(&server, home.clone(), launch_url.clone());
        assert_eq!(backend.detect(), BackendDetection::Ready { bots_count: 2 });
        assert!(backend.capabilities().multi_bot);
        assert!(backend.capabilities().streaming);
        assert!(backend.capabilities().approvals);
        assert!(backend.capabilities().questions);
        assert!(!backend.capabilities().pet_control_tool);

        // 没有 launch-url → NeedsAuth。
        let needs_auth = backend_for(&server, home.clone(), temp_dir("config").join("launch-url"));
        assert_eq!(needs_auth.detect(), BackendDetection::NeedsAuth);

        // 未安装探针 → NotInstalled。
        let mut options = DshOptions::from_config(&DshConfig::default(), "", "");
        options.installed = Some(false);
        options.url = format!("{}/", server.base_url);
        let not_installed = DshBackend::with_options(options).expect("build backend");
        assert_eq!(not_installed.detect(), BackendDetection::NotInstalled);

        // 不可达端口 → Stopped。
        let unused_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind unused");
        let unused_port = unused_listener.local_addr().expect("unused addr").port();
        drop(unused_listener);
        let stopped = DshBackend::with_options(DshOptions {
            home,
            plugin_profile: DEFAULT_PLUGIN_PROFILE.to_owned(),
            url: format!("http://127.0.0.1:{unused_port}/"),
            launch_url_path: launch_url,
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            installed: Some(true),
            plugin_dir: None,
        })
        .expect("build stopped backend");
        assert_eq!(stopped.detect(), BackendDetection::Stopped);
    }

    #[tokio::test]
    async fn list_bots_includes_workspace_entry_and_ds_bot_bots() {
        let server = MockDsServer::start(serde_json::json!({
            "bots": [
                {"id": "bot-1", "name": "Bot 1", "busy": false},
                {"id": "bot-2", "name": "", "busy": true, "sessionId": "sess-2"}
            ]
        }));
        let home = temp_dir("home");
        let launch_url = temp_dir("config").join("launch-url");
        let backend = backend_for(&server, home, launch_url);
        let bots = backend.list_bots().await.expect("list bots");
        assert_eq!(bots.len(), 3);
        assert_eq!(bots[0].bot_id, WORKSPACE_BOT_ID);
        assert_eq!(bots[0].name, "DSH Workspace");
        assert_eq!(bots[0].state, BotRunState::Idle);
        assert_eq!(bots[1].bot_id, "bot-1");
        assert_eq!(bots[1].name, "Bot 1");
        assert_eq!(bots[1].state, BotRunState::Idle);
        assert_eq!(bots[2].bot_id, "bot-2");
        assert_eq!(bots[2].name, "bot-2");
        assert_eq!(bots[2].state, BotRunState::Working);
        assert_eq!(bots[2].dm_thread_id.as_deref(), Some("sess-2"));
        assert_eq!(bots[2].status.as_deref(), Some("busy"));

        // 无 DS-Bot 端点时也至少包含默认 Workspace 入口。
        let no_ds_bot = DshBackend::with_options(DshOptions {
            home: temp_dir("home"),
            plugin_profile: DEFAULT_PLUGIN_PROFILE.to_owned(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            installed: Some(true),
            plugin_dir: None,
        })
        .expect("build backend");
        assert!(!no_ds_bot.capabilities().multi_bot);
        let bots = no_ds_bot.list_bots().await.expect("workspace only");
        assert_eq!(bots.len(), 1);
        assert_eq!(bots[0].bot_id, WORKSPACE_BOT_ID);
    }

    #[tokio::test]
    async fn send_message_routes_to_ds_bot_and_history_cancel_respond_work() {
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let backend = backend_for(
            &server,
            temp_dir("home"),
            temp_dir("config").join("launch-url"),
        );
        backend
            .send_message(
                "bot-1",
                "hello",
                &[Attachment {
                    name: "file.txt".to_string(),
                    path: "/tmp/file.txt".to_string(),
                }],
            )
            .await
            .expect("send ds-bot message");
        let requests = server.requests();
        let send = requests
            .iter()
            .find(|(method, target, _)| method == "POST" && target == "/v1/bots/bot-1/messages")
            .expect("POST /v1/bots/bot-1/messages");
        assert!(send.2.contains("Bearer test-token"), "{}", send.2);
        assert!(send.2.contains("hello"), "{}", send.2);
        assert!(send.2.contains("file.txt"), "{}", send.2);

        let page = backend
            .fetch_history("bot-1", Some("10"))
            .await
            .expect("fetch history");
        assert_eq!(page.messages.len(), 2);
        assert_eq!(page.messages[0].role, MessageRole::User);
        assert_eq!(page.messages[0].text, "hello");
        assert_eq!(page.messages[1].role, MessageRole::Assistant);
        assert_eq!(page.messages[1].text, "world");
        assert!(page.next_cursor.is_some());

        backend.cancel_run("run-1").await.expect("cancel run");
        assert!(server
            .requests()
            .iter()
            .any(|(method, target, _)| method == "POST" && target == "/v1/runs/run-1/cancel"));

        backend
            .respond_action("run-1:action-1", ActionResponse::Approve)
            .await
            .expect("respond run");
        assert!(server.requests().iter().any(|(method, target, body)| {
            method == "POST"
                && target == "/v1/runs/run-1/respond"
                && body.contains("\"choice\":\"allow\"")
        }));
        assert!(matches!(
            backend
                .respond_action("missing-colon", ActionResponse::Approve)
                .await,
            Err(BackendError::InvalidInput(_))
        ));

        // Workspace 路由在没有 launch-url 时失败并保留现场。
        let workspace_error = backend
            .send_message(WORKSPACE_BOT_ID, "hi", &[])
            .await
            .expect_err("workspace send requires credentials");
        assert!(matches!(workspace_error, BackendError::Unavailable(_)));

        // 空目标或空载荷被拒绝。
        assert!(matches!(
            backend.send_message("", "hi", &[]).await,
            Err(BackendError::InvalidInput(_))
        ));
        assert!(matches!(
            backend.send_message("bot-1", "   ", &[]).await,
            Err(BackendError::InvalidInput(_))
        ));

        let stream = backend.subscribe().await.expect("subscribe");
        assert!(!stream.is_closed());
    }

    #[test]
    fn bridge_event_to_bot_events_maps_states_and_stream_deltas() {
        let session_event = |event: dsh_client::SessionEvent| {
            bridge_event_to_bot_events(&dsh_client::BridgeEvent::Session(event))
        };
        assert_eq!(
            session_event(dsh_client::SessionEvent::Working {
                session_id: "s1".to_string(),
                title: Some("fix".to_string()),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
                title: None,
                task: None,
                progress: None,
            }]
        );
        assert_eq!(
            session_event(dsh_client::SessionEvent::NeedsInput {
                session_id: "s1".to_string(),
                title: None,
                summary: "choose one".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::NeedsInput,
                summary: "choose one".to_string(),
                title: None,
                task: None,
                progress: None,
            }]
        );
        assert_eq!(
            session_event(dsh_client::SessionEvent::Done {
                session_id: "s1".to_string(),
                title: None,
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Done,
                summary: "done".to_string(),
                title: None,
                task: None,
                progress: None,
            }]
        );
        assert_eq!(
            session_event(dsh_client::SessionEvent::Error {
                session_id: "s1".to_string(),
                title: None,
                message: "boom".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Error,
                summary: "boom".to_string(),
                title: None,
                task: None,
                progress: None,
            }]
        );
        assert_eq!(
            session_event(dsh_client::SessionEvent::Removed {
                session_id: "s1".to_string(),
            }),
            vec![BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "s1".to_string(),
                state: BotRunState::Idle,
                summary: "removed".to_string(),
                title: None,
                task: None,
                progress: None,
            }]
        );

        let work_event = |event_type: &str, data: Value| {
            bridge_event_to_bot_events(&dsh_client::BridgeEvent::Work(
                dsh_client::WorkStreamMsg::Event(dsh_client::WorkEvent {
                    session_id: "s1".to_string(),
                    meta: dsh_client::SessionMeta {
                        session_id: "s1".to_string(),
                        origin: None,
                        delegation_depth: None,
                    },
                    event_type: event_type.to_string(),
                    seq: 1,
                    data,
                }),
            ))
        };
        assert_eq!(
            work_event(
                "assistant/message",
                serde_json::json!({
                    "message": {
                        "content": [
                            {"type": "text", "text": "hello "},
                            {"type": "text", "text": "world"}
                        ]
                    }
                })
            ),
            vec![BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "s1".to_string(),
                conversation_id: Some("s1".to_string()),
                kind: StreamKind::Text,
                chunk: "hello world".to_string(),
            }]
        );
        assert_eq!(
            work_event("message/delta", serde_json::json!({ "delta": "lo" })),
            vec![BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "s1".to_string(),
                conversation_id: Some("s1".to_string()),
                kind: StreamKind::Text,
                chunk: "lo".to_string(),
            }]
        );
        assert!(work_event("message/delta", Value::Null).is_empty());
        assert!(work_event("turn/start", serde_json::json!({})).is_empty());
        assert!(bridge_event_to_bot_events(&dsh_client::BridgeEvent::Work(
            dsh_client::WorkStreamMsg::Ready {
                session_id: "s1".to_string(),
            }
        ))
        .is_empty());
    }

    #[tokio::test]
    async fn subscribe_receives_published_bridge_events_and_send_message_status() {
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let backend = backend_for(
            &server,
            temp_dir("home"),
            temp_dir("config").join("launch-url"),
        );
        let stream = backend.subscribe().await.expect("subscribe");

        backend.publish_bridge_event(&dsh_client::BridgeEvent::Session(
            dsh_client::SessionEvent::Working {
                session_id: "session-live".to_string(),
                title: None,
            },
        ));
        backend.publish_bridge_event(&dsh_client::BridgeEvent::Work(
            dsh_client::WorkStreamMsg::Event(dsh_client::WorkEvent {
                session_id: "session-live".to_string(),
                meta: dsh_client::SessionMeta {
                    session_id: "session-live".to_string(),
                    origin: None,
                    delegation_depth: None,
                },
                event_type: "assistant/message".to_string(),
                seq: 7,
                data: serde_json::json!({
                    "message": {"content": [{"type": "text", "text": "streamed"}]}
                }),
            }),
        ));
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "session-live".to_string(),
                state: BotRunState::Working,
                summary: "working".to_string(),
                title: None,
                task: None,
                progress: None,
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "session-live".to_string(),
                conversation_id: Some("session-live".to_string()),
                kind: StreamKind::Text,
                chunk: "streamed".to_string(),
            }
        );

        backend
            .send_message("bot-1", "hello", &[])
            .await
            .expect("send ds-bot message");
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Working,
                summary: "sending".to_string(),
                title: None,
                task: None,
                progress: None,
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StreamDelta {
                backend: BackendId::Dsh,
                run_id: "run-1".to_string(),
                conversation_id: Some("session-bot-1".to_string()),
                kind: StreamKind::Text,
                chunk: "pong".to_string(),
            }
        );
        assert_eq!(
            next_event(&stream).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Done,
                summary: "done".to_string(),
                title: None,
                task: None,
                progress: None,
            }
        );

        // 失败路径同样推送 Working → Error；已关闭的订阅者不会阻塞其他订阅者。
        let no_ds_bot = DshBackend::with_options(DshOptions {
            home: temp_dir("home"),
            plugin_profile: DEFAULT_PLUGIN_PROFILE.to_owned(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: temp_dir("config").join("launch-url"),
            session_path: temp_dir("session").join("session"),
            ds_bot: None,
            dsh_binary: None,
            installed: Some(true),
            plugin_dir: None,
        })
        .expect("build backend");
        let closed = no_ds_bot.subscribe().await.expect("closed subscribe");
        let active = no_ds_bot.subscribe().await.expect("active subscribe");
        drop(closed);
        let error = no_ds_bot
            .send_message("bot-1", "hello", &[])
            .await
            .expect_err("missing DS-Bot endpoint");
        assert!(matches!(error, BackendError::Unavailable(_)));
        assert_eq!(
            next_event(&active).await,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "bot-1".to_string(),
                state: BotRunState::Working,
                summary: "sending".to_string(),
                title: None,
                task: None,
                progress: None,
            }
        );
        match next_event(&active).await {
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id,
                state: BotRunState::Error,
                summary,
                ..
            } => {
                assert_eq!(bot_id, "bot-1");
                assert!(summary.contains("DS-Bot endpoint"), "{summary}");
            }
            other => panic!("expected an error status event, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn dsh_adapter_obeys_shared_backend_contract() {
        let server = MockDsServer::start(serde_json::json!({"bots": []}));
        let backend = backend_for(
            &server,
            temp_dir("conformance-home"),
            temp_dir("conformance-config").join("launch-url"),
        );
        let registered: Arc<dyn BackendPort> =
            Arc::new(BackendRegistration::new(Arc::new(backend)));
        bot_glance_backend_testkit::assert_backend_conformance(registered, BackendId::Dsh).await;
    }

    #[test]
    fn config_builds_dsh_options() {
        let config = DshConfig::default();
        let options = DshOptions::from_config(&config, "", "");
        assert_eq!(options.url, config.url.to_string());
        assert_eq!(options.home, config.home);
        assert_eq!(options.plugin_profile, DEFAULT_PLUGIN_PROFILE);
    }

    fn write_plugin_manifest(dir: &Path, name: &str, version: &str) {
        fs::create_dir_all(dir).expect("create plugin dir");
        fs::write(
            dir.join("package.json"),
            format!("{{\"name\":\"{name}\",\"version\":\"{version}\"}}"),
        )
        .expect("write plugin manifest");
    }

    fn plugin_backend(home: &Path, plugin_dir: &Path, profile: &str) -> DshBackend {
        DshBackend::with_options(DshOptions {
            home: home.to_path_buf(),
            plugin_profile: profile.to_owned(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: home.join("launch-url"),
            session_path: home.join("session"),
            ds_bot: None,
            dsh_binary: None,
            installed: Some(true),
            plugin_dir: Some(plugin_dir.to_path_buf()),
        })
        .expect("build plugin backend")
    }

    #[test]
    fn plugin_state_follows_profile_bundles_and_installed_version() {
        let home = temp_dir("plugin-home");
        let plugin = temp_dir("plugin-bundle");
        write_plugin_manifest(&plugin, "bot-glance-dsh-plugin", "0.2.0");
        let backend = plugin_backend(&home, &plugin, DEFAULT_PLUGIN_PROFILE);
        // 尚未有 desktop profile → 未安装。
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);

        let stale_web = home.join("profiles/web");
        write_plugin_manifest(
            &stale_web.join("node_modules/bot-glance-dsh-plugin"),
            "bot-glance-dsh-plugin",
            "0.2.0",
        );
        fs::write(
            stale_web.join("package.json"),
            r#"{"dsh":{"profile":{"bundles":["bot-glance-dsh-plugin"]}}}"#,
        )
        .expect("write stale web profile manifest");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);

        let profile = home.join("profiles/desktop");
        write_plugin_manifest(
            &profile.join("node_modules/bot-glance-dsh-plugin"),
            "bot-glance-dsh-plugin",
            "0.2.0",
        );
        fs::write(
            profile.join("package.json"),
            r#"{"dsh":{"profile":{"bundles":["bot-glance-dsh-plugin"]}}}"#,
        )
        .expect("write profile manifest");
        assert_eq!(backend.plugin_state(), PluginState::Active);

        // 本地插件升级后，profile 里装的还是旧版本 → 过期。
        write_plugin_manifest(
            &profile.join("node_modules/bot-glance-dsh-plugin"),
            "bot-glance-dsh-plugin",
            "0.1.0",
        );
        assert_eq!(backend.plugin_state(), PluginState::Outdated);

        // 从 bundles 移除 → 未安装。
        fs::write(
            profile.join("package.json"),
            r#"{"dsh":{"profile":{"bundles":[]}}}"#,
        )
        .expect("rewrite profile manifest");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);

        let web = plugin_backend(&home, &plugin, "web");
        assert_eq!(web.plugin_state(), PluginState::Active);
    }

    fn plugin_cli_fixture(profile: &str) -> (PathBuf, PathBuf, PathBuf) {
        let home = temp_dir("dsh-plugin-cli-home");
        let plugin = temp_dir("dsh-plugin-cli-bundle");
        write_plugin_manifest(&plugin, "bot-glance-dsh-plugin", "0.2.0");
        let profile_path = home.join("profiles").join(profile);
        let log = home.join("dsh-args.txt");
        // 假 CLI：记下参数，并把 profile 改成装好插件的样子，让 enable 后的状态校验通过。
        let bin = temp_dir("dsh-plugin-cli-bin").join("dsh");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {log}\nmkdir -p {profile}/node_modules/bot-glance-dsh-plugin\ncp {plugin}/package.json {profile}/node_modules/bot-glance-dsh-plugin/package.json\nprintf '%s' '{{\"dsh\":{{\"profile\":{{\"bundles\":[\"bot-glance-dsh-plugin\"]}}}}}}' > {profile}/package.json\n",
            log = log.display(),
            profile = profile_path.display(),
            plugin = plugin.display(),
        );
        fs::write(&bin, script).expect("write fake dsh");
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&bin).expect("stat fake dsh").permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&bin, permissions).expect("chmod fake dsh");
        }
        (home, plugin, bin)
    }

    async fn assert_plugin_commands_use_profile(profile: &str) {
        let (home, plugin, bin) = plugin_cli_fixture(profile);
        let log = home.join("dsh-args.txt");
        let backend = DshBackend::with_options(DshOptions {
            home: home.clone(),
            plugin_profile: profile.to_owned(),
            url: "http://127.0.0.1:3080/".to_string(),
            launch_url_path: home.join("launch-url"),
            session_path: home.join("session"),
            ds_bot: None,
            dsh_binary: Some(bin),
            installed: Some(true),
            plugin_dir: Some(plugin.clone()),
        })
        .expect("build plugin backend");
        assert_eq!(backend.plugin_state(), PluginState::NotInstalled);
        backend.enable_backend().await.expect("install plugin");
        assert_eq!(backend.plugin_state(), PluginState::Active);
        let add_args = fs::read_to_string(&log).expect("read add args");
        assert!(add_args.contains("plugin"), "{add_args}");
        assert!(
            add_args.contains(&format!("--profile\n{profile}\n")),
            "{add_args}"
        );
        assert!(add_args.contains("add\n"), "{add_args}");
        assert!(
            add_args.contains(&format!("file:{}", plugin.display())),
            "{add_args}"
        );

        backend.uninstall_plugin().await.expect("remove plugin");
        let remove_args = fs::read_to_string(&log).expect("read remove args");
        assert!(remove_args.contains("remove\n"), "{remove_args}");
        assert!(
            remove_args.contains("bot-glance-dsh-plugin"),
            "{remove_args}"
        );
    }

    #[tokio::test]
    async fn enable_and_uninstall_call_dsh_plugin_commands() {
        assert_plugin_commands_use_profile(DEFAULT_PLUGIN_PROFILE).await;
    }

    #[tokio::test]
    async fn plugin_commands_can_still_target_web_profile() {
        assert_plugin_commands_use_profile("web").await;
    }

    #[test]
    fn plugin_profile_validation_matches_dsh_directory_rules() {
        for valid in ["desktop", "web", "custom-profile", "team.profile"] {
            assert!(valid_plugin_profile(valid), "{valid}");
        }
        for invalid in [
            "",
            " ",
            " desktop",
            "desktop ",
            ".",
            "..",
            "node_modules",
            "a/b",
            "a\\b",
            "a\nb",
        ] {
            assert!(!valid_plugin_profile(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn desktop_cli_is_discovered_from_the_desktop_application_layout() {
        let root = temp_dir("desktop-cli-layout");
        let executable = root.join("bin/deepseek-harness");
        let desktop_cli = root.join("lib/deepseek-harness-desktop/resources/runtime/cli/bin/dsh");
        fs::create_dir_all(desktop_cli.parent().unwrap()).expect("create desktop cli directory");
        fs::write(&desktop_cli, "#!/bin/sh\n").expect("write fake desktop cli");
        fs::create_dir_all(executable.parent().unwrap()).expect("create bin directory");
        fs::write(&executable, "#!/bin/sh\n").expect("write fake desktop launcher");
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&desktop_cli)
                .expect("stat desktop cli")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&desktop_cli, permissions).expect("chmod desktop cli");
        }
        assert_eq!(desktop_cli_for_executable(&executable), Some(desktop_cli));
    }
}

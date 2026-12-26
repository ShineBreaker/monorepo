//! 首次打开引导的领域逻辑：一次性状态、DSH 插件探测与安装命令。
//!
//! 这里不依赖 GTK：状态文件读写、插件清单、DSH profile 探测和安装进程都在这一层，
//! UI 只负责把结果画出来并在 GTK 主线程上应用。

use crate::auth;
use crate::i18n::LocalizedMessage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// DSH 的网页 profile 名；`dsh web` 与设置插件都盯着这一份。
pub const DSH_PROFILE: &str = "web";

/// 状态文件放在应用配置目录里，不写进 `config.toml`：
/// 那里是用户配置（还会被设置插件读写），一次性引导标记不属于配置。
const STATE_FILE: &str = "ui-state";

/// 一次性的界面标记，文件存在且解析成功时生效。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct UiState {
    /// 欢迎向导走完过（或用户点过了完成）。
    pub onboarding_completed: bool,
    /// 悬浮窗旁的操作提示气泡已经弹过一次。
    pub widget_hint_shown: bool,
}

fn state_path() -> Result<PathBuf, String> {
    auth::config_dir()
        .map(|directory| directory.join(STATE_FILE))
        .map_err(|error| error.to_string())
}

/// 读取界面状态。文件不存在或坏掉都按还没引导过处理，下一次保存会覆盖它。
pub fn load_state() -> UiState {
    let Ok(path) = state_path() else {
        return UiState::default();
    };
    load_state_from(&path)
}

pub fn load_state_from(path: &Path) -> UiState {
    let Ok(contents) = fs::read_to_string(path) else {
        return UiState::default();
    };
    toml::from_str(&contents).unwrap_or_else(|error| {
        log::warn!("ui state {} is unreadable: {error}", path.display());
        UiState::default()
    })
}

pub fn save_state(state: &UiState) -> Result<(), String> {
    let path = state_path()?;
    save_state_to(&path, state)
}

/// 同目录临时文件落盘后 rename，避免读的一方看到写了一半的 TOML。
pub fn save_state_to(path: &Path, state: &UiState) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("无法创建配置目录 {}：{error}", parent.display()))?;
    let document =
        toml::to_string(state).map_err(|error| format!("无法序列化界面状态：{error}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let temporary = path.with_extension(format!("tmp-{}-{nanos}", std::process::id()));
    let written = fs::write(&temporary, document)
        .map_err(|error| format!("无法写入 {}：{error}", temporary.display()))
        .and_then(|()| {
            fs::rename(&temporary, path)
                .map_err(|error| format!("无法替换 {}：{error}", path.display()))
        });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// 引导清单里的项目：两个随包附带的 DSH 插件、推荐安装的 DS Bot，以及直接下载的桌宠素材。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginId {
    Glance,
    GlanceAdapter,
    DsBot,
    Pet,
}

impl PluginId {
    pub const ALL: [Self; 4] = [Self::Glance, Self::GlanceAdapter, Self::DsBot, Self::Pet];

    pub const fn package(self) -> &'static str {
        match self {
            Self::Glance => "bot-glance-dsh-plugin",
            Self::GlanceAdapter => "bot-glance-dsbot-plugin",
            Self::DsBot => "ds-bot",
            Self::Pet => "dsh-pet",
        }
    }

    pub fn title(self) -> LocalizedMessage {
        match self {
            Self::Glance => LocalizedMessage::new("mw.plugin.glance_title"),
            Self::GlanceAdapter => LocalizedMessage::new("mw.plugin.dsbot_adapter_title"),
            Self::DsBot => LocalizedMessage::new("mw.plugin.dsbot_title"),
            Self::Pet => LocalizedMessage::new("mw.plugin.pet_title"),
        }
    }

    pub fn description(self) -> LocalizedMessage {
        match self {
            Self::Glance => LocalizedMessage::new("mw.plugin.glance_description"),
            Self::GlanceAdapter => LocalizedMessage::new("mw.plugin.dsbot_adapter_description"),
            Self::DsBot => LocalizedMessage::new("mw.plugin.dsbot_description"),
            Self::Pet => LocalizedMessage::new("mw.plugin.pet_description"),
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Glance => 0,
            Self::GlanceAdapter => 1,
            Self::DsBot => 2,
            Self::Pet => 3,
        }
    }
}

/// DS Bot 0.4.15 在 DSH 0.4 上缺少 Cordis 4.2 的冒号服务名注入修复；
/// 0.4.16-alpha.11 是当前已验证可用的 DSH 0.4 版本，等上游稳定版跟上后再换回稳定通道。
const DS_BOT_INSTALL_SPEC: &str = "ds-bot@0.4.16-alpha.11";

/// 单个插件在 DSH web profile 里的状态。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PluginProbe {
    /// 已列进 profile 的 bundles 且 node_modules 里确实有它。
    pub installed: bool,
}

/// 探测结果：插件装没装、以及自动安装要用的 dsh 与本地插件目录。
#[derive(Clone, Debug)]
pub struct Environment {
    pub dsh_home: PathBuf,
    pub profile_dir: PathBuf,
    pub profile_exists: bool,
    pub dsh_binary: Option<PathBuf>,
    pub glance_bundle: Option<PathBuf>,
    /// 包内附带的第二个插件（DS Bot 适配）目录；只有安装前缀/开发检出带它时才有值。
    dsbot_bundle: Option<PathBuf>,
    /// 第二个插件是否已装进 profile（bundles 列出且 node_modules 存在）。
    dsbot_installed: bool,
    /// 已列入 bundles 但本地 `link:`/`file:` 目标已损坏的插件名。
    /// DSH 的 `dsh plugin add` 在 reconcile 时会对它们抛异常，必须先修复或移除。
    pub broken_bundles: Vec<String>,
    /// bot-glance 下载管理素材的目标目录。
    pub managed_assets: Option<PathBuf>,
    statuses: [PluginProbe; 4],
}

impl Environment {
    /// 按当前进程的环境探测：`dsh.home` 由配置决定，dsh 可执行文件在 PATH 与常见目录里找。
    pub fn probe(dsh_home: &Path) -> Self {
        let managed = crate::pet_assets::managed_root();
        Self::probe_with_managed(
            dsh_home,
            find_dsh(),
            locate_glance_bundle(),
            managed.as_deref(),
        )
    }

    pub fn probe_with(
        dsh_home: &Path,
        dsh_binary: Option<PathBuf>,
        glance_bundle: Option<PathBuf>,
    ) -> Self {
        Self::probe_with_managed(dsh_home, dsh_binary, glance_bundle, None)
    }

    pub fn probe_with_managed(
        dsh_home: &Path,
        dsh_binary: Option<PathBuf>,
        glance_bundle: Option<PathBuf>,
        managed_assets: Option<&Path>,
    ) -> Self {
        let profile_dir = dsh_home.join("profiles").join(DSH_PROFILE);
        let profile_exists = profile_dir.is_dir();
        let manifest = fs::read_to_string(profile_dir.join("package.json"))
            .ok()
            .and_then(|contents| serde_json::from_str::<serde_json::Value>(&contents).ok());
        let bundles: Vec<&str> = manifest
            .as_ref()
            .and_then(|value| value.pointer("/dsh/profile/bundles"))
            .and_then(serde_json::Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect()
            })
            .unwrap_or_default();
        let plugin_probe = |package: &str| PluginProbe {
            installed: bundles.contains(&package)
                && profile_dir
                    .join("node_modules")
                    .join(package)
                    .join("package.json")
                    .is_file(),
        };
        let glance_status = plugin_probe(PluginId::Glance.package());
        let adapter_status = plugin_probe(PluginId::GlanceAdapter.package());
        let dsbot_status = plugin_probe(PluginId::DsBot.package());
        let dsbot_installed = adapter_status.installed;
        let dsbot_bundle = glance_bundle
            .as_deref()
            .and_then(locate_glance_dsbot_bundle);
        let statuses = [
            glance_status,
            adapter_status,
            dsbot_status,
            PluginProbe {
                installed: managed_assets
                    .is_some_and(|root| crate::pet_assets::load_assets(root).is_ok()),
            },
        ];
        let mut broken_bundles: Vec<String> = manifest
            .as_ref()
            .and_then(|value| value.get("dependencies"))
            .and_then(serde_json::Value::as_object)
            .map(|dependencies| {
                dependencies
                    .iter()
                    .filter_map(|(name, spec)| {
                        let spec = spec.as_str()?;
                        let relative = spec
                            .strip_prefix("link:")
                            .or_else(|| spec.strip_prefix("file:"))?;
                        if !bundles.contains(&name.as_str()) {
                            return None;
                        }
                        let path = if Path::new(relative).is_absolute() {
                            PathBuf::from(relative)
                        } else {
                            profile_dir.join(relative)
                        };
                        (!path.join("package.json").is_file()).then(|| name.clone())
                    })
                    .collect()
            })
            .unwrap_or_default();
        broken_bundles.sort();
        Self {
            dsh_home: dsh_home.to_owned(),
            profile_dir,
            profile_exists,
            dsh_binary,
            glance_bundle,
            dsbot_bundle,
            dsbot_installed,
            broken_bundles,
            managed_assets: managed_assets.map(Path::to_path_buf),
            statuses,
        }
    }

    pub fn status(&self, id: PluginId) -> PluginProbe {
        self.statuses[id.index()]
    }

    /// `dsh plugin add` 参数；桌宠素材改为直接下载，不走这个参数。
    pub fn install_argument(&self, id: PluginId) -> Result<String, LocalizedMessage> {
        match id {
            PluginId::Glance => self
                .glance_bundle
                .as_ref()
                .map(|bundle| format!("file:{}", bundle.display()))
                .ok_or_else(|| LocalizedMessage::new("mw.plugin.glance_dir_missing")),
            PluginId::GlanceAdapter => self
                .dsbot_bundle
                .as_ref()
                .map(|bundle| format!("file:{}", bundle.display()))
                .ok_or_else(|| LocalizedMessage::new("mw.plugin.glance_dir_missing")),
            PluginId::DsBot => Ok(DS_BOT_INSTALL_SPEC.to_owned()),
            PluginId::Pet => Err(LocalizedMessage::new(
                "mw.plugin.pet_assets_direct_download",
            )),
        }
    }

    /// 能否对该项发起安装/下载。
    pub fn can_install(&self, id: PluginId) -> bool {
        match id {
            PluginId::Glance | PluginId::GlanceAdapter => {
                self.dsh_binary.is_some() && self.install_argument(id).is_ok()
            }
            PluginId::DsBot => self.dsh_binary.is_some(),
            PluginId::Pet => self.managed_assets.is_some() && !self.status(id).installed,
        }
    }

    /// 桌宠素材已下载好且可播时的目标目录。
    pub fn pet_assets_target(&self) -> Option<PathBuf> {
        self.managed_assets.clone()
    }
}

/// 在 `PATH` 与常见用户目录里找 `dsh` 可执行文件。桌面会话的 `PATH` 往往没有 `~/.local/bin`。
pub fn find_dsh() -> Option<PathBuf> {
    let from_path = std::env::var_os("PATH").map(|path| {
        std::env::split_paths(&path)
            .map(|directory| directory.join("dsh"))
            .collect::<Vec<_>>()
    });
    let mut candidates = from_path.unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join(".local/bin/dsh"));
        candidates.push(home.join(".guix-profile/bin/dsh"));
    }
    candidates.push(PathBuf::from("/run/current-system/profile/bin/dsh"));
    candidates.push(PathBuf::from("/usr/local/bin/dsh"));
    candidates
        .into_iter()
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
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
}

/// 本地 `bot-glance-dsh-plugin` 目录：优先安装前缀（Guix 包的 `share/bot-glance/plugin`），
/// 开发构建则回退到仓库工作区的 `plugins/bot-glance-dsh-plugin/`。
pub fn locate_glance_bundle() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok();
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // crates/bot-glance-core → workspace 根。
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(manifest_dir);
    locate_glance_bundle_with(executable.as_deref(), Some(workspace_root))
}

pub fn locate_glance_bundle_with(
    executable: Option<&Path>,
    manifest_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(executable) = executable {
        if let Ok(executable) = fs::canonicalize(executable) {
            if let Some(prefix) = executable.parent().and_then(Path::parent) {
                let candidate = prefix.join("share/bot-glance/plugin");
                if candidate.join("package.json").is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Some(manifest_dir) = manifest_dir {
        let candidate = manifest_dir.join("plugins/bot-glance-dsh-plugin");
        if candidate.join("package.json").is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 同包附带的 DS Bot 适配插件目录与主插件同级：安装前缀里是 `plugin` / `dsbot-plugin`，
/// 开发检出里是 `bot-glance-dsh-plugin` / `bot-glance-dsbot-plugin`。
fn locate_glance_dsbot_bundle(glance_bundle: &Path) -> Option<PathBuf> {
    let parent = glance_bundle.parent()?;
    let name = glance_bundle.file_name()?.to_str()?;
    let sibling = if name == "plugin" {
        "dsbot-plugin"
    } else {
        "bot-glance-dsbot-plugin"
    };
    let candidate = parent.join(sibling);
    candidate
        .join("package.json")
        .is_file()
        .then_some(candidate)
}

/// 一次插件安装的结果；`detail` 是失败时给用户看的命令输出摘要。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallOutcome {
    pub ok: bool,
    pub detail: Option<LocalizedMessage>,
}

const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
/// 只留命令输出的尾巴，够看清 pnpm 的错误就行。
const OUTPUT_TAIL_LIMIT: u64 = 64 * 1024;
const DETAIL_LIMIT: usize = 800;

/// 跑一条 `dsh plugin --profile web add <argument>`，带超时和输出摘要。
/// 必须在后台线程调用，因为它会一直等到命令结束。
pub fn install_plugin(dsh: &Path, dsh_home: &Path, argument: &str) -> InstallOutcome {
    match run_plugin_command(
        dsh,
        dsh_home,
        "add",
        LocalizedMessage::new("mw.setup.action_install"),
        argument,
    ) {
        Ok(outcome) => outcome,
        Err(detail) => InstallOutcome {
            ok: false,
            detail: Some(detail),
        },
    }
}

/// 从 profile 移除一个已损坏的插件条目（`dsh plugin --profile web remove <package>`）；
/// 同样必须在后台线程调用。
pub fn remove_plugin(dsh: &Path, dsh_home: &Path, package: &str) -> InstallOutcome {
    match run_plugin_command(
        dsh,
        dsh_home,
        "remove",
        LocalizedMessage::new("mw.setup.action_remove"),
        package,
    ) {
        Ok(outcome) => outcome,
        Err(detail) => InstallOutcome {
            ok: false,
            detail: Some(detail),
        },
    }
}

fn run_plugin_command(
    dsh: &Path,
    dsh_home: &Path,
    operation: &str,
    action: LocalizedMessage,
    argument: &str,
) -> Result<InstallOutcome, LocalizedMessage> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let output_path = std::env::temp_dir().join(format!(
        "bot-glance-dsh-plugin-{}-{nanos}.log",
        std::process::id(),
    ));
    let output_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&output_path)
        .map_err(|error| {
            LocalizedMessage::new("mw.setup.create_log_failed")
                .message("action", action.clone())
                .text("error", error.to_string())
        })?;
    let stderr_file = output_file.try_clone().map_err(|error| {
        LocalizedMessage::new("mw.setup.clone_log_failed")
            .message("action", action.clone())
            .text("error", error.to_string())
    })?;
    let mut command = Command::new(dsh);
    command
        .args(["plugin", "--profile", DSH_PROFILE, operation, argument])
        .env("DSH_HOME", dsh_home)
        .stdin(Stdio::null())
        .stdout(Stdio::from(output_file))
        .stderr(Stdio::from(stderr_file));
    prepend_dsh_directory(&mut command, dsh);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(&output_path);
            return Err(
                LocalizedMessage::new("mw.setup.spawn_dsh_failed").text("error", error.to_string())
            );
        }
    };
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= INSTALL_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&output_path);
                return Err(LocalizedMessage::new("mw.setup.wait_dsh_action_failed")
                    .message("action", action.clone())
                    .text("error", error.to_string()));
            }
        }
    };
    let tail = read_tail(&output_path);
    let _ = fs::remove_file(&output_path);
    match status {
        Some(status) if status.success() => Ok(InstallOutcome {
            ok: true,
            detail: None,
        }),
        Some(status) => {
            let code = status.code().map_or_else(
                || LocalizedMessage::new("mw.setup.terminated_by_signal"),
                |code| LocalizedMessage::new("mw.setup.exit_code").text("code", code.to_string()),
            );
            let detail = summarize_output(&tail);
            let failure = if detail.is_empty() {
                LocalizedMessage::new("mw.setup.action_failed")
            } else {
                LocalizedMessage::new("mw.setup.action_failed_detail").text("detail", detail)
            };
            Ok(InstallOutcome {
                ok: false,
                detail: Some(failure.message("action", action).message("code", code)),
            })
        }
        None => Ok(InstallOutcome {
            ok: false,
            detail: Some(
                LocalizedMessage::new("mw.setup.action_timeout")
                    .message("action", action)
                    .text("seconds", INSTALL_TIMEOUT.as_secs().to_string()),
            ),
        }),
    }
}

fn read_tail(path: &Path) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = length.saturating_sub(OUTPUT_TAIL_LIMIT);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buffer = Vec::new();
    if file.read_to_end(&mut buffer).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

fn summarize_output(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|character| {
            if character == '\n' {
                character
            } else if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let lines: Vec<&str> = cleaned
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let joined = lines.join(" ");
    if joined.chars().count() <= DETAIL_LIMIT {
        return joined;
    }
    // Node 异常或 pnpm 诊断的根因行在堆栈前面；只留输出尾巴会把真正原因截掉。
    let root = lines.iter().rev().find(|line| {
        let line = line.trim_start();
        line.starts_with("Error:")
            || line.starts_with("TypeError:")
            || line.starts_with("RangeError:")
            || line.starts_with("dsh: ")
            || line.contains("ERR_PNPM")
    });
    let mut summary = String::new();
    if let Some(root) = root {
        summary.extend(root.chars().take(DETAIL_LIMIT / 2));
        summary.push_str(" … ");
    }
    let remaining = DETAIL_LIMIT.saturating_sub(summary.chars().count() + 1);
    let count = joined.chars().count();
    summary.push('…');
    if count > remaining {
        summary.extend(joined.chars().skip(count - remaining));
    } else {
        summary.push_str(&joined);
    }
    summary
}

/// 已装 DSH 设置插件与内置副本的同步结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginRefresh {
    /// 未安装（或用户卸掉了）：不自动安装。
    NotInstalled,
    /// 已安装副本与内置副本一致。
    UpToDate,
    /// 已用内置副本更新。
    Updated,
    /// 当前 DSH 版本不满足内置插件的 `engines.dsh`，保留旧副本。
    Incompatible {
        runtime: String,
        requirement: String,
    },
    /// 缺少内置插件、dsh、版本要求，或 profile 有损坏的 bundle。
    Unavailable,
    /// 尝试更新但 `dsh plugin add` 失败。
    Failed(Option<LocalizedMessage>),
}

const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// 启动时调用：若 DSH web profile 已装本插件且副本与内置副本不同，先校验当前 DSH 版本满足
/// 内置插件的 `engines.dsh`，再执行 `dsh plugin add file:<内置目录>`。
/// 未安装时不自动补装；版本不满足时保留已装的旧副本，不绕过 DSH 的兼容性门槛。
/// 必须在后台线程调用，因为会读取 dsh --version 并等待 dsh plugin 命令结束。
pub fn refresh_installed_glance_plugin(dsh_home: &Path) -> PluginRefresh {
    let environment = Environment::probe(dsh_home);
    refresh_installed_glance_plugin_with(&environment)
}

fn refresh_installed_glance_plugin_with(environment: &Environment) -> PluginRefresh {
    if !environment.status(PluginId::Glance).installed {
        return PluginRefresh::NotInstalled;
    }
    // 损坏的 bundle 会让 dsh plugin add 的 reconcile 抛异常；交给向导/手工修复。
    if !environment.broken_bundles.is_empty() {
        return PluginRefresh::Unavailable;
    }
    let primary = refresh_installed_bundle(
        environment,
        environment.glance_bundle.as_ref(),
        PluginId::Glance.package(),
    );
    if !environment.dsbot_installed {
        return primary;
    }
    let companion = refresh_installed_bundle(
        environment,
        environment.dsbot_bundle.as_ref(),
        "bot-glance-dsbot-plugin",
    );
    combine_plugin_refresh(primary, companion)
}

/// 用包内副本刷新一个已装插件；未装/读到损坏副本时按旧行为放弃，不动 profile。
fn refresh_installed_bundle(
    environment: &Environment,
    bundle: Option<&PathBuf>,
    package: &str,
) -> PluginRefresh {
    let (Some(bundle), Some(dsh)) = (bundle, environment.dsh_binary.as_ref()) else {
        return PluginRefresh::Unavailable;
    };
    let Ok(bundled_files) = plugin_package_files(bundle) else {
        return PluginRefresh::Unavailable;
    };
    let installed_dir = environment.profile_dir.join("node_modules").join(package);
    let matches = plugin_package_files(&installed_dir)
        .is_ok_and(|installed_files| installed_files == bundled_files);
    if matches {
        return PluginRefresh::UpToDate;
    }
    let Some(requirement) = bundle_engines_dsh(bundle) else {
        return PluginRefresh::Unavailable;
    };
    let Some(runtime) = dsh_runtime_version(dsh, &environment.dsh_home) else {
        return PluginRefresh::Unavailable;
    };
    if !engine_allows_dsh(&runtime, &requirement) {
        return PluginRefresh::Incompatible {
            runtime,
            requirement,
        };
    }
    let argument = format!("file:{}", bundle.display());
    let outcome = install_plugin(dsh, &environment.dsh_home, &argument);
    if outcome.ok {
        PluginRefresh::Updated
    } else {
        PluginRefresh::Failed(outcome.detail)
    }
}

/// 两个已装插件各自刷新后的汇总：任意一个更新成功都返回 `Updated`（主窗需要重挂一次
/// 页面取新客户端），失败/不兼容优先暴露，其次才是 `UpToDate` / `Unavailable`。
fn combine_plugin_refresh(primary: PluginRefresh, companion: PluginRefresh) -> PluginRefresh {
    if matches!(primary, PluginRefresh::Failed(_)) {
        return primary;
    }
    if matches!(companion, PluginRefresh::Failed(_)) {
        return companion;
    }
    if matches!(primary, PluginRefresh::Updated) || matches!(companion, PluginRefresh::Updated) {
        return PluginRefresh::Updated;
    }
    if matches!(primary, PluginRefresh::Incompatible { .. }) {
        return primary;
    }
    if matches!(companion, PluginRefresh::Incompatible { .. }) {
        return companion;
    }
    if matches!(primary, PluginRefresh::Unavailable) {
        return primary;
    }
    if matches!(companion, PluginRefresh::Unavailable) {
        return companion;
    }
    if matches!(primary, PluginRefresh::UpToDate) || matches!(companion, PluginRefresh::UpToDate) {
        return PluginRefresh::UpToDate;
    }
    PluginRefresh::NotInstalled
}

/// 设置插件随包发布的文件（`package.json`、`cordis.patch.yml`、`lib/` 递归）；按路径与字节比较。
fn plugin_package_files(root: &Path) -> std::io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for name in ["package.json", "cordis.patch.yml"] {
        files.insert(PathBuf::from(name), fs::read(root.join(name))?);
    }
    collect_plugin_lib(root, &root.join("lib"), &mut files)?;
    Ok(files)
}

fn collect_plugin_lib(
    root: &Path,
    directory: &Path,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> std::io::Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_plugin_lib(root, &path, files)?;
        } else {
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            files.insert(relative.to_path_buf(), fs::read(&path)?);
        }
    }
    Ok(())
}

fn bundle_engines_dsh(bundle: &Path) -> Option<String> {
    let text = fs::read_to_string(bundle.join("package.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_str(&text).ok()?;
    let requirement = manifest.pointer("/engines/dsh")?.as_str()?.trim();
    (!requirement.is_empty()).then(|| requirement.to_owned())
}

/// 只接受 `>=` 下限写法；未知范围无法可靠判断兼容性，宁可跳过更新也不冒险运行。
fn engine_allows_dsh(runtime: &str, requirement: &str) -> bool {
    let Some(minimum) = requirement.trim().strip_prefix(">=") else {
        return false;
    };
    let (Ok(runtime), Ok(minimum)) = (
        semver::Version::parse(runtime.trim()),
        semver::Version::parse(minimum.trim()),
    ) else {
        return false;
    };
    runtime >= minimum
}

fn dsh_runtime_version(dsh: &Path, dsh_home: &Path) -> Option<String> {
    let mut command = Command::new(dsh);
    command
        .arg("--version")
        .env("DSH_HOME", dsh_home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    prepend_dsh_directory(&mut command, dsh);
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= VERSION_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let output = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            semver::Version::parse(trimmed).ok()?;
            Some(trimmed.to_owned())
        })
        .next_back()
}

/// 让 `dsh` 子进程找到它自己的目录，也找到由系统/Guix 管理的包管理器。
///
/// 桌面进程由会话启动，`PATH` 里没有 `~/.local/bin`；那里放的是 DSH Desktop 生成的
/// `pnpm` 包装脚本，属应用私有，不该让系统侧安装过程依赖它。缺了系统那一份，
/// `dsh plugin add` 会落到另一份 `pnpm`，那份认另一个 store，安装直接失败
/// （`ERR_PNPM_UNEXPECTED_STORE`），插件也就永远更新不了。
fn prepend_dsh_directory(command: &mut Command, dsh: &Path) {
    let mut paths = Vec::new();
    if let Some(directory) = dsh.parent() {
        paths.push(directory.to_path_buf());
    }
    // 只认系统与 Guix 层：这两处的 pnpm 与 profile 用的是同一个 store。
    for directory in [
        "/run/current-system/profile/bin",
        "/run/current-system/sw/bin",
    ] {
        let candidate = Path::new(directory);
        if candidate.is_dir() {
            paths.push(candidate.to_path_buf());
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for directory in [".guix-home/profile/bin", ".guix-profile/bin"] {
            let candidate = home.join(directory);
            if candidate.is_dir() {
                paths.push(candidate);
            }
        }
    }
    // 继承的 PATH 里要去掉应用私有的 shim 目录：它们指的那份 pnpm 认另一个 store。
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(
            std::env::split_paths(&path).filter(|directory| !directory.ends_with(".local/bin")),
        );
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        command.env("PATH", joined);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        engine_allows_dsh, load_state_from, locate_glance_bundle_with, plugin_package_files,
        refresh_installed_glance_plugin_with, remove_plugin, save_state_to, summarize_output,
        Environment, PluginId, PluginProbe, PluginRefresh, UiState, DETAIL_LIMIT,
    };
    use crate::i18n::Locale;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "bot-glance-onboarding-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create scratch directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_profile(home: &Path, bundles: &[&str], modules: &[&str]) -> PathBuf {
        let profile = home.join("profiles/web");
        fs::create_dir_all(profile.join("node_modules")).expect("create profile");
        let bundles = serde_json::to_string(bundles).expect("encode bundles");
        fs::write(
            profile.join("package.json"),
            format!("{{\"dsh\":{{\"profile\":{{\"bundles\":{bundles}}}}}}}"),
        )
        .expect("write profile manifest");
        for module in modules {
            let directory = profile.join("node_modules").join(module);
            fs::create_dir_all(&directory).expect("create module directory");
            fs::write(directory.join("package.json"), "{\"name\":\"placeholder\"}")
                .expect("write module manifest");
        }
        profile
    }

    #[test]
    fn state_round_trips_and_keeps_defaults_when_missing() {
        let scratch = Scratch::new("state");
        let path = scratch.path().join("ui-state");
        assert_eq!(load_state_from(&path), UiState::default());

        let state = UiState {
            onboarding_completed: true,
            widget_hint_shown: true,
        };
        save_state_to(&path, &state).expect("save state");
        assert_eq!(load_state_from(&path), state);

        fs::write(&path, "not toml").expect("write corrupt state");
        assert_eq!(load_state_from(&path), UiState::default());
    }

    #[test]
    fn probe_reads_bundles_and_installed_modules() {
        let scratch = Scratch::new("probe");
        let home = scratch.path();
        write_profile(home, &["bot-glance-dsh-plugin"], &["bot-glance-dsh-plugin"]);

        let environment = Environment::probe_with(
            home,
            None,
            Some(PathBuf::from("/opt/bot-glance-dsh-plugin")),
        );
        assert!(environment.profile_exists);
        assert_eq!(
            environment.status(PluginId::Glance),
            PluginProbe { installed: true }
        );
        assert_eq!(environment.status(PluginId::Pet), PluginProbe::default());
    }

    fn write_pet_assets(root: &Path) {
        fs::create_dir_all(root.join("webm")).expect("create webm directory");
        fs::write(
            root.join("config.jsonc"),
            r#"{"animations":{"idle":["待机"]}}"#,
        )
        .expect("write pet config");
        fs::write(root.join("webm/待机.webm"), b"fake").expect("write idle animation");
    }

    #[test]
    fn pet_assets_are_ready_when_managed_directory_is_valid() {
        let scratch = Scratch::new("pet-assets");
        let home = scratch.path();
        write_profile(home, &[], &[]);
        let managed = home.join("data/bot-glance/pet-assets");
        let before = Environment::probe_with_managed(
            home,
            Some(PathBuf::from("/usr/bin/dsh")),
            None,
            Some(&managed),
        );
        assert!(!before.status(PluginId::Pet).installed);
        assert!(before.can_install(PluginId::Pet));
        assert_eq!(before.pet_assets_target(), Some(managed.clone()));

        write_pet_assets(&managed);
        let ready = Environment::probe_with_managed(
            home,
            Some(PathBuf::from("/usr/bin/dsh")),
            None,
            Some(&managed),
        );
        assert!(ready.status(PluginId::Pet).installed);
        assert!(!ready.can_install(PluginId::Pet));

        let no_target = Environment::probe_with(home, Some(PathBuf::from("/usr/bin/dsh")), None);
        assert!(!no_target.status(PluginId::Pet).installed);
        assert!(!no_target.can_install(PluginId::Pet));
    }

    #[test]
    fn listed_bundles_without_files_do_not_count_as_installed() {
        let scratch = Scratch::new("missing-module");
        let home = scratch.path();
        write_profile(home, &["bot-glance-dsh-plugin"], &[]);

        let environment = Environment::probe_with(home, None, None);
        assert!(
            !environment.status(PluginId::Glance).installed,
            "a bundle entry without node_modules files is not an installed plugin"
        );
    }

    #[test]
    fn plugin_copy_is_localized_in_both_languages() {
        assert_eq!(PluginId::Glance.title().key, "mw.plugin.glance_title");
        assert_eq!(PluginId::Pet.title().key, "mw.plugin.pet_title");
        assert_eq!(
            PluginId::Glance.description().key,
            "mw.plugin.glance_description"
        );
        assert_eq!(PluginId::Pet.description().key, "mw.plugin.pet_description");
        assert_eq!(
            PluginId::Glance.title().render(Locale::ZhCn),
            "bot-glance 设置插件"
        );
        assert_eq!(
            PluginId::Glance.title().render(Locale::En),
            "bot-glance settings plugin"
        );
        assert_eq!(PluginId::Pet.title().render(Locale::ZhCn), "桌宠素材");
        assert_eq!(PluginId::Pet.title().render(Locale::En), "Pet assets");

        let scratch = Scratch::new("localized-args");
        let without_bundle = Environment::probe_with(scratch.path(), None, None);
        let error = without_bundle
            .install_argument(PluginId::Glance)
            .expect_err("no local bundle is configured");
        assert_eq!(error.key, "mw.plugin.glance_dir_missing");
        assert!(error.render(Locale::ZhCn).contains("找不到插件目录"));
        assert!(error
            .render(Locale::En)
            .contains("Cannot find the plugin directory"));
        let pet = without_bundle
            .install_argument(PluginId::Pet)
            .expect_err("pet assets are downloaded directly");
        assert_eq!(pet.key, "mw.plugin.pet_assets_direct_download");
    }

    #[test]
    fn setup_lists_both_bundled_plugins_and_recommends_dsbot() {
        assert_eq!(
            PluginId::ALL,
            [
                PluginId::Glance,
                PluginId::GlanceAdapter,
                PluginId::DsBot,
                PluginId::Pet,
            ]
        );
        assert_eq!(
            PluginId::GlanceAdapter.title().key,
            "mw.plugin.dsbot_adapter_title"
        );
        assert_eq!(PluginId::DsBot.title().key, "mw.plugin.dsbot_title");
        assert_eq!(
            PluginId::GlanceAdapter.title().render(Locale::ZhCn),
            "bot-glance DS Bot 适配插件"
        );
        assert_eq!(
            PluginId::DsBot.title().render(Locale::En),
            "DS Bot (recommended)"
        );

        let scratch = Scratch::new("setup-plugins");
        let home = scratch.path();
        write_profile(
            home,
            &["bot-glance-dsbot-plugin", "ds-bot"],
            &["bot-glance-dsbot-plugin", "ds-bot"],
        );
        let glance_bundle = scratch.path().join("bot-glance-dsh-plugin");
        let adapter_bundle = scratch.path().join("bot-glance-dsbot-plugin");
        write_plugin_copy(&glance_bundle, "v1");
        write_plugin_copy(&adapter_bundle, "v1");
        let environment = Environment::probe_with(
            home,
            Some(PathBuf::from("/usr/bin/dsh")),
            Some(glance_bundle.clone()),
        );
        assert_eq!(
            environment.install_argument(PluginId::Glance).unwrap(),
            format!("file:{}", glance_bundle.display())
        );
        assert_eq!(
            environment
                .install_argument(PluginId::GlanceAdapter)
                .unwrap(),
            format!("file:{}", adapter_bundle.display())
        );
        assert_eq!(
            environment.install_argument(PluginId::DsBot).unwrap(),
            "ds-bot@0.4.16-alpha.11"
        );
        assert!(environment.can_install(PluginId::GlanceAdapter));
        assert!(environment.can_install(PluginId::DsBot));
        assert!(environment.status(PluginId::GlanceAdapter).installed);
        assert!(environment.status(PluginId::DsBot).installed);
        assert!(!environment.status(PluginId::Glance).installed);
    }

    #[test]
    fn install_arguments_use_the_local_bundle() {
        let scratch = Scratch::new("arguments");
        let home = scratch.path();
        let environment = Environment::probe_with(
            home,
            Some(PathBuf::from("/usr/bin/dsh")),
            Some(PathBuf::from("/tmp/bundle")),
        );
        assert_eq!(
            environment.install_argument(PluginId::Glance).as_deref(),
            Ok("file:/tmp/bundle")
        );
        assert!(environment.install_argument(PluginId::Pet).is_err());
        assert!(environment.can_install(PluginId::Glance));

        let without_bundle = Environment::probe_with(home, None, None);
        assert!(without_bundle.install_argument(PluginId::Glance).is_err());
        assert!(!without_bundle.can_install(PluginId::Glance));
    }

    #[test]
    fn glance_bundle_prefers_the_install_prefix_then_the_repository() {
        let scratch = Scratch::new("bundle");
        let prefix = scratch.path().join("prefix");
        let installed = prefix.join("share/bot-glance/plugin");
        fs::create_dir_all(&installed).expect("create installed bundle");
        fs::write(installed.join("package.json"), "{}").expect("write installed manifest");
        let executable = prefix.join("bin/bot-glance");
        fs::create_dir_all(executable.parent().unwrap()).expect("create bin dir");
        fs::write(&executable, "").expect("write executable placeholder");

        assert_eq!(
            locate_glance_bundle_with(Some(&executable), None),
            Some(installed)
        );

        let repository = scratch.path().join("repo/plugins/bot-glance-dsh-plugin");
        fs::create_dir_all(&repository).expect("create repository plugin");
        fs::write(repository.join("package.json"), "{}").expect("write repository manifest");
        assert_eq!(
            locate_glance_bundle_with(None, Some(&scratch.path().join("repo"))),
            Some(repository)
        );
    }

    #[test]
    fn install_output_is_trimmed_to_a_readable_tail() {
        assert_eq!(summarize_output("a\nb\tc"), "a b c");
        let long = "x".repeat(DETAIL_LIMIT + 100);
        let summary = summarize_output(&long);
        assert!(summary.starts_with('…'));
        assert_eq!(summary.chars().count(), DETAIL_LIMIT);
        assert!(summary.ends_with('x'));
    }

    #[test]
    fn node_stack_traces_keep_the_root_error_line() {
        let output = format!(
            "{}\nError: dsh: cannot resolve profile bundle \"dsh-agent-extensions\" from the dsh installation or /profile; run 'dsh plugin --profile web install'\n    at resolveBundleDir (file:///x.js:9591:8)\n{}\nNode.js v24.22.1",
            "noise ".repeat(200),
            "    at frame (file:///y.js:1:1)\n".repeat(80)
        );
        let summary = summarize_output(&output);
        assert!(
            summary.contains("cannot resolve profile bundle \"dsh-agent-extensions\""),
            "{summary}"
        );
        assert!(summary.contains("Node.js v24.22.1"), "{summary}");
        assert!(summary.chars().count() <= DETAIL_LIMIT + 2, "{summary}");
    }

    #[cfg(unix)]
    #[test]
    fn remove_plugin_runs_dsh_plugin_remove_with_dsh_home() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("remove");
        let dsh = scratch.path().join("dsh");
        let log = scratch.path().join("dsh.log");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$DSH_HOME\" \"$*\" > '{}'\nexit 0\n",
            log.display()
        );
        fs::write(&dsh, script).expect("write fake dsh");
        fs::set_permissions(&dsh, fs::Permissions::from_mode(0o755)).expect("chmod fake dsh");
        let home = scratch.path().join("home");
        let outcome = remove_plugin(&dsh, &home, "broken-plugin");
        assert!(outcome.ok, "{outcome:?}");
        let written = fs::read_to_string(&log).expect("fake dsh log");
        let mut lines = written.lines();
        assert_eq!(lines.next(), Some(home.to_str().unwrap()));
        assert_eq!(
            lines.next(),
            Some("plugin --profile web remove broken-plugin")
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_plugin_commands_produce_structured_localized_details() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("command-failure");
        let dsh = scratch.path().join("dsh");
        fs::write(&dsh, "#!/bin/sh\nprintf 'boom\\n' >&2\nexit 7\n").expect("write fake dsh");
        fs::set_permissions(&dsh, fs::Permissions::from_mode(0o755)).expect("chmod fake dsh");
        let home = scratch.path().join("home");
        let outcome = remove_plugin(&dsh, &home, "broken-plugin");
        assert!(!outcome.ok);
        let detail = outcome.detail.expect("a failed outcome carries detail");
        assert_eq!(detail.key, "mw.setup.action_failed_detail");
        let zh = detail.render(Locale::ZhCn);
        assert!(zh.contains("清理失败（退出码 7）：boom"), "{zh}");
        let en = detail.render(Locale::En);
        assert!(en.contains("cleanup failed (exit code 7): boom"), "{en}");
    }

    #[test]
    fn broken_local_bundle_links_are_reported() {
        let scratch = Scratch::new("broken-bundle");
        let home = scratch.path();
        let profile = write_profile(home, &["broken-plugin"], &[]);
        fs::write(
            profile.join("package.json"),
            r#"{"dependencies":{"broken-plugin":"link:../missing"},"dsh":{"profile":{"bundles":["broken-plugin"]}}}"#,
        )
        .expect("write broken manifest");
        let environment = Environment::probe_with(home, None, None);
        assert_eq!(environment.broken_bundles, vec!["broken-plugin".to_owned()]);

        let target = home.join("profiles/missing");
        fs::create_dir_all(&target).expect("create repaired target");
        fs::write(target.join("package.json"), "{}").expect("write repaired manifest");
        let repaired = Environment::probe_with(home, None, None);
        assert!(repaired.broken_bundles.is_empty());
    }

    fn write_plugin_copy(root: &Path, index: &str) {
        fs::create_dir_all(root.join("lib/i18n")).expect("create plugin copy");
        fs::write(
            root.join("package.json"),
            r#"{"name":"bot-glance-dsh-plugin","version":"0.1.0","engines":{"dsh":">=0.2.2-rc.3"}}"#,
        )
        .expect("write plugin manifest");
        fs::write(root.join("cordis.patch.yml"), "[]").expect("write plugin patch");
        fs::write(root.join("lib/index.js"), index).expect("write plugin entry");
        fs::write(root.join("lib/i18n/en.json"), "{}").expect("write plugin locale");
    }

    #[test]
    fn plugin_copy_equality_uses_manifest_patch_and_lib_contents() {
        let scratch = Scratch::new("plugin-compare");
        let bundled = scratch.path().join("bundled");
        let installed = scratch.path().join("installed");
        write_plugin_copy(&bundled, "v1");
        write_plugin_copy(&installed, "v1");
        assert_eq!(
            plugin_package_files(&installed).expect("read installed"),
            plugin_package_files(&bundled).expect("read bundled")
        );

        fs::write(installed.join("lib/index.js"), "v2").expect("change installed entry");
        assert_ne!(
            plugin_package_files(&installed).expect("read installed"),
            plugin_package_files(&bundled).expect("read bundled")
        );

        write_plugin_copy(&installed, "v1");
        fs::remove_file(installed.join("lib/i18n/en.json")).expect("remove installed locale");
        assert_ne!(
            plugin_package_files(&installed).expect("read installed"),
            plugin_package_files(&bundled).expect("read bundled")
        );

        write_plugin_copy(&installed, "v1");
        fs::write(installed.join("lib/stale.js"), "stale").expect("add stale file");
        assert_ne!(
            plugin_package_files(&installed).expect("read installed"),
            plugin_package_files(&bundled).expect("read bundled")
        );
    }

    #[test]
    fn engine_gate_accepts_inclusive_minimum_and_rejects_other_ranges() {
        assert!(engine_allows_dsh("0.3.0-rc.1", ">=0.2.2-rc.3"));
        assert!(engine_allows_dsh("0.2.2", ">=0.2.2-rc.3"));
        assert!(!engine_allows_dsh("0.2.2-rc.2", ">=0.2.2-rc.3"));
        assert!(!engine_allows_dsh("0.1.9", ">=0.2.2-rc.3"));
        assert!(!engine_allows_dsh("0.3.0", "^0.2.2-rc.3"));
        assert!(!engine_allows_dsh("garbage", ">=0.2.2-rc.3"));
    }

    #[cfg(unix)]
    fn write_fake_dsh(path: &Path, version: &str, log: &Path, exit: i32) {
        use std::os::unix::fs::PermissionsExt;
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then printf '%s\\n' '{version}'; exit 0; fi\nprintf '%s\\n' \"$*\" >> '{log}'\nexit {exit}\n",
            log = log.display()
        );
        fs::write(path, script).expect("write fake dsh");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fake dsh");
    }

    #[cfg(unix)]
    #[test]
    fn refresh_updates_only_when_installed_differs_and_runtime_satisfies_engines() {
        let scratch = Scratch::new("plugin-refresh");
        let home = scratch.path().join("home");
        let profile = write_profile(&home, &["bot-glance-dsh-plugin"], &[]);
        let installed = profile.join("node_modules/bot-glance-dsh-plugin");
        let bundle = scratch.path().join("bundle");
        write_plugin_copy(&bundle, "v2");
        write_plugin_copy(&installed, "v2");
        let log = scratch.path().join("dsh.log");
        let current = scratch.path().join("dsh-current");
        write_fake_dsh(&current, "0.3.0-rc.1", &log, 0);
        let env = Environment::probe_with(&home, Some(current.clone()), Some(bundle.clone()));
        assert_eq!(
            refresh_installed_glance_plugin_with(&env),
            PluginRefresh::UpToDate
        );
        assert!(!log.exists(), "matching copies stay untouched");

        write_plugin_copy(&installed, "v1");
        let old = scratch.path().join("dsh-old");
        write_fake_dsh(&old, "0.2.2-rc.2", &log, 0);
        let env = Environment::probe_with(&home, Some(old), Some(bundle.clone()));
        assert_eq!(
            refresh_installed_glance_plugin_with(&env),
            PluginRefresh::Incompatible {
                runtime: "0.2.2-rc.2".to_owned(),
                requirement: ">=0.2.2-rc.3".to_owned(),
            }
        );
        assert!(
            !log.exists(),
            "incompatible updates never reach dsh plugin add"
        );

        let env = Environment::probe_with(&home, Some(current), Some(bundle.clone()));
        assert_eq!(
            refresh_installed_glance_plugin_with(&env),
            PluginRefresh::Updated
        );
        let logged = fs::read_to_string(&log).expect("fake dsh call was logged");
        assert!(
            logged.contains("plugin --profile web add file:"),
            "{logged}"
        );
        assert!(logged.contains(bundle.to_str().unwrap()), "{logged}");

        let empty_home = scratch.path().join("no-plugin");
        write_profile(&empty_home, &[], &[]);
        let env = Environment::probe_with(&empty_home, None, Some(bundle));
        assert_eq!(
            refresh_installed_glance_plugin_with(&env),
            PluginRefresh::NotInstalled
        );
    }

    #[cfg(unix)]
    #[test]
    fn refresh_also_updates_the_bundled_dsbot_plugin_when_installed() {
        let scratch = Scratch::new("dsbot-refresh");
        let home = scratch.path().join("home");
        let profile = write_profile(
            &home,
            &["bot-glance-dsh-plugin", "bot-glance-dsbot-plugin"],
            &["bot-glance-dsh-plugin", "bot-glance-dsbot-plugin"],
        );
        let installed = profile.join("node_modules/bot-glance-dsh-plugin");
        let installed_dsbot = profile.join("node_modules/bot-glance-dsbot-plugin");
        let bundle = scratch.path().join("bundle");
        let dsbot_bundle = scratch.path().join("bot-glance-dsbot-plugin");
        write_plugin_copy(&bundle, "v2");
        write_plugin_copy(&installed, "v2");
        write_plugin_copy(&dsbot_bundle, "v2");
        write_plugin_copy(&installed_dsbot, "v1");
        let log = scratch.path().join("dsh.log");
        let current = scratch.path().join("dsh-current");
        write_fake_dsh(&current, "0.3.0-rc.1", &log, 0);
        let env = Environment::probe_with(&home, Some(current), Some(bundle.clone()));

        assert_eq!(
            refresh_installed_glance_plugin_with(&env),
            PluginRefresh::Updated
        );
        let logged = fs::read_to_string(&log).expect("fake dsh call was logged");
        assert!(
            logged.contains(dsbot_bundle.to_str().unwrap()),
            "the companion plugin should be refreshed from its sibling bundle: {logged}"
        );
        assert!(
            !logged.contains(bundle.to_str().unwrap()),
            "the main plugin already matched and should not be reinstalled: {logged}"
        );
    }
}

use bot_glance_backend_api::{BackendError, BackendId};
use bot_glance_dsh_adapter::DshConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use url::Url;

const DEFAULT_CONFIG: &str = r#"[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5
frontend = "deepseek-harness-desktop" # main window only; use "dsh-glance" for session links
open_on_startup = false
plugin_profile = "desktop" # profile where the bundled DSH plugin is installed

[widget]
layer = "top" # "top" or "overlay"
size = 52
opacity = 0.92
long_press_ms = 280
pos_x = -1 # -1 aligns to the lower-right corner on first launch
pos_y = -1
icon_path = ""
done_toast_secs = 6

[pet]
enabled = true
mode = "pet" # "pet", "badge", or "hidden"
selected = "" # optional pet id to show; empty selects one available pet
assets_dir = "" # optional directory containing config.jsonc and webm/
layer = "overlay" # "overlay" or "top"
default_cwd = "" # optional working directory for new pet sessions (supports ~)
auto_new_session_secs = 3600 # idle seconds before a pet session is rotated
ds_bot_enabled = false # bind the pet to a DS-Bot bot when the plugin is installed
ds_bot_id = "" # bot id or name to bind; empty keeps the native session flow
ds_bot_endpoint = "" # DS-Bot API base URL; empty auto-discovers from $DSH_HOME/bot/api-endpoint.json
ds_bot_token = "" # DS-Bot Bearer token; empty reads the DS_BOT_API_TOKEN environment variable
balance_enabled = true # show the lowest remaining Magpie quota window on the pet
magpie_url = "" # Magpie API base URL; empty uses http://127.0.0.1:3425
lines_file = "" # optional external lines JSON file; empty uses built-in lines

[pet.quota]
source = "magpie" # "magpie" or "usagebar"
display = "" # empty shows lowest remaining; otherwise a stable plan/window ID
watch = [] # empty watches all, ["@display"] follows display, or a list of keys
thresholds = [20, 5] # remaining percentages 1..=99; empty disables low-threshold alerts
any_empty = true
all_empty = true
full = false

[ui]
language = "zh-CN"   # "zh-CN", "en", or "auto" (follow system locale)
"#;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub dsh: DshConfig,
    pub widget: WidgetConfig,
    pub pet: PetConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub backends: BackendsConfig,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct WidgetConfig {
    pub layer: String,
    pub size: i32,
    pub opacity: f64,
    pub long_press_ms: u64,
    pub pos_x: i32,
    pub pos_y: i32,
    /// 可选显示器稳定标识；存在时 `pos_x`/`pos_y` 为该显示器局部坐标，缺省兼容旧全局坐标。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    pub icon_path: String,
    pub done_toast_secs: u64,
}

/// 桌面伴侣的呈现形态：原生桌宠、极简悬浮徽章或仅托盘隐藏。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompanionMode {
    Pet,
    Badge,
    Hidden,
}

impl CompanionMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pet => "pet",
            Self::Badge => "badge",
            Self::Hidden => "hidden",
        }
    }
}

fn default_pet_mode() -> String {
    CompanionMode::Pet.as_str().to_owned()
}

/// 原生桌宠（dsh-pet 素材）的配置；位置支持运行时写回，形态与形象可在原生设置中心热切换。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PetConfig {
    pub enabled: bool,
    /// 桌面助手形态：`"pet"`（优先原生桌宠，缺素材退回徽章）、`"badge"`（强制极简徽章）、`"hidden"`（隐藏伴侣，仅留托盘）。
    #[serde(default = "default_pet_mode")]
    pub mode: String,
    /// 只显示指定 id 的桌宠；留空自动选 1 个（不做多宠同屏）。
    pub selected: String,
    /// 显式素材目录（含 `config.jsonc` 与 `webm/`）；留空时按 DSH profile 顺序查找。
    pub assets_dir: String,
    /// layer-shell 层：`overlay` 或 `top`。
    pub layer: String,
    /// 新会话的默认工作目录；留空沿用当前行为，支持 `~` 展开。
    pub default_cwd: String,
    /// 空闲多少秒后自动开新会话；1..=86400。
    pub auto_new_session_secs: u64,
    /// 装了 DS-Bot 插件时是否让桌宠绑定到某个 bot；绑定后上下文全部交给插件管理。
    pub ds_bot_enabled: bool,
    /// 绑定的 bot id 或名字；留空表示不绑定、走原生会话。
    pub ds_bot_id: String,
    /// DS-Bot API 基址；留空时从 `$DSH_HOME/bot/api-endpoint.json` 自动发现。
    pub ds_bot_endpoint: String,
    /// DS-Bot API Bearer token；留空时读 `DS_BOT_API_TOKEN` 环境变量。
    pub ds_bot_token: String,
    /// 是否在桌宠气泡显示本机 Magpie 余额并周期刷新。
    pub balance_enabled: bool,
    /// Magpie API 基址；留空使用 `http://127.0.0.1:3425`。
    pub magpie_url: String,
    /// `[pet.quota]`：额度来源、展示/提醒目标与提醒规则；与 `balance_enabled` 展示开关独立。
    #[serde(default)]
    pub quota: QuotaSettings,
    /// 外部台词 JSON 文件路径；留空使用内置台词。
    pub lines_file: String,
    /// `[pet.codex]`：Codex/Petdex 精灵表宠物的展示与行为偏好。
    #[serde(default)]
    pub codex: CodexPetConfig,
    /// `[pet.positions.<id>]`：指定 `monitor` 时为该显示器局部坐标，否则为相对主输出的旧全局逻辑像素。
    pub positions: BTreeMap<String, PetPosition>,
}

/// Codex/Petdex 精灵表宠物展示配置；缺省值保持轻量像素风默认。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct CodexPetConfig {
    pub size: u32,
    pub pixel_crisp: bool,
    pub patrol: bool,
    pub physics_throw: bool,
}

impl Default for CodexPetConfig {
    fn default() -> Self {
        Self {
            size: 160,
            pixel_crisp: true,
            patrol: true,
            physics_throw: true,
        }
    }
}

/// 套餐额度展示与提醒偏好；首次有效读数由运行时仅用于建立基线。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct QuotaSettings {
    /// 数据来源：`magpie` 或 `usagebar`。
    pub source: String,
    /// 展示目标：空为最低剩余，或稳定的套餐/窗口标识。
    pub display: String,
    /// 提醒范围：空为全部，单个 `@display` 跟随展示目标，否则为多个稳定标识。
    pub watch: Vec<String>,
    /// 低额剩余百分比阈值（1..=99，可多档）；空表示关闭低额提醒。
    pub thresholds: Vec<u8>,
    pub any_empty: bool,
    pub all_empty: bool,
    pub full: bool,
}

impl Default for QuotaSettings {
    fn default() -> Self {
        Self {
            source: "magpie".to_owned(),
            display: String::new(),
            watch: Vec::new(),
            thresholds: vec![20, 5],
            any_empty: true,
            all_empty: true,
            full: false,
        }
    }
}

/// 单个桌宠实例的持久化位置。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PetPosition {
    pub x: i32,
    pub y: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
}

/// 界面语言配置：`language` 仅接受 `"zh-CN"`、`"en"` 或 `"auto"`；重启生效。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct UiConfig {
    pub language: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            language: crate::i18n::Locale::DEFAULT.id().to_owned(),
        }
    }
}

/// 多后端选择与每后端连接配置；`default_backend` 为空表示自动选择最近活跃或已连通的后端。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct BackendsConfig {
    pub default_backend: String,
    pub default_bot_id: String,
    pub alma: AlmaBackendConfig,
    pub dsh: AdditionalBackendConfig,
    #[serde(flatten)]
    pub additional: BTreeMap<String, AdditionalBackendConfig>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct AdditionalBackendConfig {
    pub enabled: bool,
    #[serde(flatten)]
    pub values: BTreeMap<String, toml::Value>,
}

impl BackendsConfig {
    pub fn adapter_values(&self, id: BackendId) -> Result<toml::Table, BackendError> {
        let mut values = match id {
            BackendId::Dsh => toml::Table::try_from(&self.dsh),
            BackendId::Alma => toml::Table::try_from(&self.alma),
            BackendId::Other(name) => match self.additional.get(name.as_str()) {
                Some(config) => toml::Table::try_from(config),
                None => return Ok(toml::Table::new()),
            },
        }
        .map_err(|error| BackendError::InvalidInput(error.to_string()))?;
        values.remove("enabled");
        Ok(values)
    }

    pub fn set_enabled(&mut self, id: BackendId, enabled: bool) {
        match id {
            BackendId::Dsh => self.dsh.enabled = enabled,
            BackendId::Alma => self.alma.enabled = enabled,
            BackendId::Other(name) => {
                self.additional
                    .entry(name.as_str().to_owned())
                    .or_default()
                    .enabled = enabled
            }
        }
    }

    pub fn enabled_ids(&self) -> Vec<BackendId> {
        let mut enabled = Vec::new();
        if self.dsh.enabled {
            enabled.push(BackendId::Dsh);
        }
        if self.alma.enabled {
            enabled.push(BackendId::Alma);
        }
        enabled.extend(
            self.additional.iter().filter_map(|(name, config)| {
                config.enabled.then(|| BackendId::parse(name)).flatten()
            }),
        );
        enabled
    }
}

/// Alma 本地服务连接配置；`url` 仅允许 loopback `http://` 并规范化为带尾斜杠的基址。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct AlmaBackendConfig {
    pub enabled: bool,
    pub url: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, toml::Value>,
}

impl Default for AlmaBackendConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: bot_glance_alma_adapter::DEFAULT_URL.to_owned(),
            extra: BTreeMap::new(),
        }
    }
}

impl PetConfig {
    /// 解析桌面伴侣最终形态：`enabled = false` 始终视为隐藏；否则按 `mode` 区分桌宠或极简徽章。
    pub fn resolved_mode(&self) -> CompanionMode {
        if !self.enabled {
            return CompanionMode::Hidden;
        }
        match self.mode.trim() {
            "badge" => CompanionMode::Badge,
            "hidden" => CompanionMode::Hidden,
            _ => CompanionMode::Pet,
        }
    }

    /// 统一切换桌面伴侣形态并同步 `enabled` 与 `mode`，避免两字段语义分叉。
    pub fn set_companion_mode(&mut self, mode: CompanionMode) {
        self.mode = mode.as_str().to_owned();
        self.enabled = !matches!(mode, CompanionMode::Hidden);
    }

    /// 桌宠快捷输入是否交给 DS-Bot：开关打开且指定了 bot。绑定后原生会话管理（新建对话、
    /// 默认工作目录、自动新会话）全部让位给 DS-Bot。
    pub fn ds_bot_bound(&self) -> bool {
        self.ds_bot_enabled && !self.ds_bot_id.trim().is_empty()
    }
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: default_pet_mode(),
            selected: String::new(),
            assets_dir: String::new(),
            layer: "overlay".to_owned(),
            default_cwd: String::new(),
            auto_new_session_secs: 3600,
            ds_bot_enabled: false,
            ds_bot_id: String::new(),
            ds_bot_endpoint: String::new(),
            ds_bot_token: String::new(),
            balance_enabled: true,
            magpie_url: String::new(),
            quota: QuotaSettings::default(),
            lines_file: String::new(),
            codex: CodexPetConfig::default(),
            positions: BTreeMap::new(),
        }
    }
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            layer: "top".to_owned(),
            size: 52,
            opacity: 0.92,
            long_press_ms: 280,
            pos_x: -1,
            pos_y: -1,
            monitor: None,
            icon_path: String::new(),
            done_toast_secs: 6,
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    /// 既没有可用的 `XDG_CONFIG_HOME` 也没有可用的 `HOME`，配置无处安放。
    NoConfigDir(crate::security::PathError),
    Parse(toml::de::Error),
    Serialize(toml::ser::Error),
    InvalidDocument(&'static str),
    InvalidUrl(crate::security::InvalidBaseUrl),
    UnsupportedRetrySettings {
        max_attempts: usize,
        step_secs: u64,
    },
    /// 字段取值越界或不在允许集合内（见 SPEC §4.6 第 2 条）。
    OutOfRange {
        field: &'static str,
        message: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "configuration I/O error: {error}"),
            Self::NoConfigDir(error) => write!(formatter, "{error}"),
            Self::Parse(error) => write!(formatter, "invalid configuration: {error}"),
            Self::Serialize(error) => write!(formatter, "cannot serialize configuration: {error}"),
            Self::InvalidDocument(message) => write!(formatter, "invalid configuration document: {message}"),
            Self::InvalidUrl(error) => write!(formatter, "dsh.url is invalid: {error}"),
            Self::UnsupportedRetrySettings { max_attempts, step_secs } => write!(
                formatter,
                "retry settings are fixed at {} attempts with a {} second step (got {max_attempts} and {step_secs})",
                crate::retry::MAX_RETRIES,
                crate::retry::RETRY_STEP_SECS
            ),
            Self::OutOfRange { field, message } => {
                write!(formatter, "invalid {field}: {message}")
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Parse(error) => Some(error),
            Self::Serialize(error) => Some(error),
            Self::InvalidUrl(error) => Some(error),
            Self::NoConfigDir(error) => Some(error),
            Self::InvalidDocument(_)
            | Self::UnsupportedRetrySettings { .. }
            | Self::OutOfRange { .. } => None,
        }
    }
}

impl From<io::Error> for ConfigError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        Self::Parse(error)
    }
}

impl From<toml::ser::Error> for ConfigError {
    fn from(error: toml::ser::Error) -> Self {
        Self::Serialize(error)
    }
}

impl Config {
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from_path_with_env(config_path()?, |key| env::var(key).ok())
    }

    pub fn load_from_path_with_env<F>(
        path: impl AsRef<Path>,
        env_value: F,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::load_from_path_with_env_impl(path.as_ref(), env_value, true)
    }

    /// 只读加载：文件缺失时返回 `ConfigError::Io(NotFound)`，绝不创建目录或写入默认配置。
    pub fn load_existing_from_path_with_env<F>(
        path: impl AsRef<Path>,
        env_value: F,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::load_from_path_with_env_impl(path.as_ref(), env_value, false)
    }

    fn load_from_path_with_env_impl<F>(
        path: &Path,
        mut env_value: F,
        create_missing: bool,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !create_missing {
                    return Err(error.into());
                }
                crate::security::write_private(path, DEFAULT_CONFIG.as_bytes())?;
                DEFAULT_CONFIG.to_owned()
            }
            Err(error) => return Err(error.into()),
        };

        // 环境变量优先于文件：先把覆盖值写回原始文档，再反序列化，
        // 这样文件里写坏的 `url` 不会在 env 生效之前就让加载失败。
        let mut document: toml::Value = toml::from_str(&contents)?;
        if let Some(url) = env_value("DSH_URL") {
            let base = crate::security::parse_base_url(&url).map_err(ConfigError::InvalidUrl)?;
            let root = document
                .as_table_mut()
                .ok_or(ConfigError::InvalidDocument("top level must be a table"))?;
            let dsh = root
                .entry("dsh")
                .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
            dsh.as_table_mut()
                .ok_or(ConfigError::InvalidDocument("dsh must be a table"))?
                .insert("url".to_owned(), toml::Value::String(base.to_string()));
        }
        let mut config: Self = document.try_into()?;
        config.apply_environment(&mut env_value)?;
        config.validate_retry_settings()?;
        config.validate()?;
        // 空值或相对的 HOME 展开不了 `~`，保持字面量好过悄悄变成相对于当前目录的路径。
        let home_directory = env_value("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        config.dsh.home = expand_home(config.dsh.home.clone(), home_directory.clone());
        config.widget.icon_path = expand_home(
            PathBuf::from(config.widget.icon_path.clone()),
            home_directory.clone(),
        )
        .to_string_lossy()
        .into_owned();
        config.pet.assets_dir = expand_home(
            PathBuf::from(config.pet.assets_dir.clone()),
            home_directory.clone(),
        )
        .to_string_lossy()
        .into_owned();
        config.pet.default_cwd = expand_home(
            PathBuf::from(config.pet.default_cwd.clone()),
            home_directory.clone(),
        )
        .to_string_lossy()
        .into_owned();
        config.pet.lines_file =
            expand_home(PathBuf::from(config.pet.lines_file.clone()), home_directory)
                .to_string_lossy()
                .into_owned();
        Ok(config)
    }

    fn apply_environment<F>(&mut self, env_value: &mut F) -> Result<(), ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        if let Some(home) = env_value("DSH_HOME").filter(|home| !home.trim().is_empty()) {
            self.dsh.home = PathBuf::from(home);
        }
        // 文件里的值与环境变量在这里一并定型，之后各处拿到的都是可直接拼接的基址。
        self.dsh.url = crate::security::parse_base_url(self.dsh.url.as_str())
            .map_err(ConfigError::InvalidUrl)?;
        Ok(())
    }

    /// 全量保存配置到 `path`：保留文档中已有的未知表/键（以及运行时写回的 `[pet.positions]`），
    /// 已知节/字段按当前 `Config` 更新；写入走 0600 独占临时文件 + 原子 rename。
    pub fn save_full(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let mut config = self.clone();
        config.validate()?;
        let mut document = match fs::read_to_string(path) {
            Ok(contents) => toml::from_str::<toml::Value>(&contents)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                toml::Value::Table(toml::map::Map::new())
            }
            Err(error) => return Err(error.into()),
        };
        let serialized = toml::to_string_pretty(&config)?;
        let source: toml::Value = toml::from_str(&serialized)?;
        let root = document
            .as_table_mut()
            .ok_or(ConfigError::InvalidDocument("top level must be a table"))?;
        let source = source.as_table().ok_or(ConfigError::InvalidDocument(
            "serialized config must be a table",
        ))?;
        for (section, value) in source {
            let target = root
                .entry(section.clone())
                .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
            let target = target.as_table_mut().ok_or(ConfigError::InvalidDocument(
                "known section must be a table",
            ))?;
            let fields = value.as_table().ok_or(ConfigError::InvalidDocument(
                "known section must serialize to a table",
            ))?;
            for (key, field) in fields {
                if section == "pet" && key == "positions" {
                    let is_empty = field.as_table().is_some_and(toml::map::Map::is_empty);
                    if is_empty || target.contains_key("positions") {
                        continue;
                    }
                }
                target.insert(key.clone(), field.clone());
            }
        }
        write_document(path, &document)
    }

    fn validate_retry_settings(&self) -> Result<(), ConfigError> {
        if self.dsh.retry_max_attempts != crate::retry::MAX_RETRIES
            || self.dsh.retry_step_secs != crate::retry::RETRY_STEP_SECS
        {
            return Err(ConfigError::UnsupportedRetrySettings {
                max_attempts: self.dsh.retry_max_attempts,
                step_secs: self.dsh.retry_step_secs,
            });
        }
        Ok(())
    }

    /// 统一校验各字段的范围与取值（SPEC §4.6 第 2 条）；越界直接报错，不 clamp。
    fn validate(&mut self) -> Result<(), ConfigError> {
        if self.dsh.home.as_os_str().is_empty() {
            return Err(ConfigError::OutOfRange {
                field: "dsh.home",
                message: "must not be empty".to_owned(),
            });
        }
        if !bot_glance_dsh_adapter::valid_plugin_profile(&self.dsh.plugin_profile) {
            return Err(ConfigError::OutOfRange {
                field: "dsh.plugin_profile",
                message: "must be a single profile name, not empty or a reserved path".to_owned(),
            });
        }
        if !matches!(self.widget.layer.as_str(), "top" | "overlay") {
            return Err(ConfigError::OutOfRange {
                field: "widget.layer",
                message: format!("{:?} is not \"top\" or \"overlay\"", self.widget.layer),
            });
        }
        // 与悬浮徽章的最小边长（`src/widget/pill.rs` 的 `MIN_SIZE`）一致：再小描边长度会算成负数。
        check_range("widget.size", self.widget.size, 8, 256)?;
        check_range("widget.opacity", self.widget.opacity, 0.0, 1.0)?;
        check_range("widget.long_press_ms", self.widget.long_press_ms, 50, 2000)?;
        check_range("widget.done_toast_secs", self.widget.done_toast_secs, 0, 60)?;
        check_range("widget.pos_x", self.widget.pos_x, -1, 32768)?;
        check_range("widget.pos_y", self.widget.pos_y, -1, 32768)?;
        if let Some(key) = self.widget.monitor.as_deref() {
            validate_monitor_key("widget.monitor", key)?;
        }
        if !matches!(self.pet.mode.as_str(), "pet" | "badge" | "hidden") {
            return Err(ConfigError::OutOfRange {
                field: "pet.mode",
                message: format!(
                    "{:?} is not \"pet\", \"badge\", or \"hidden\"",
                    self.pet.mode
                ),
            });
        }
        if !matches!(self.pet.layer.as_str(), "overlay" | "top") {
            return Err(ConfigError::OutOfRange {
                field: "pet.layer",
                message: format!("{:?} is not \"overlay\" or \"top\"", self.pet.layer),
            });
        }
        check_range("pet.codex.size", self.pet.codex.size, 64, 480)?;
        if !self.pet.selected.is_empty() && !crate::pet::catalog::valid_id(&self.pet.selected) {
            return Err(ConfigError::OutOfRange {
                field: "pet.selected",
                message: format!("{:?} is not a valid pet id", self.pet.selected),
            });
        }
        // 校验在 expand_home 之前：允许字面 `~` / `~/...` 与绝对路径，拒绝相对路径。
        if !self.pet.assets_dir.is_empty()
            && !self.pet.assets_dir.starts_with('/')
            && self.pet.assets_dir != "~"
            && !self.pet.assets_dir.starts_with("~/")
        {
            return Err(ConfigError::OutOfRange {
                field: "pet.assets_dir",
                message: format!(
                    "{:?} must be an absolute path or start with ~",
                    self.pet.assets_dir
                ),
            });
        }
        // 与 assets_dir 同一路径规则：校验在 expand_home 之前，允许字面 `~` / `~/...` 与绝对路径，拒绝相对路径。
        if !self.pet.default_cwd.is_empty()
            && !self.pet.default_cwd.starts_with('/')
            && self.pet.default_cwd != "~"
            && !self.pet.default_cwd.starts_with("~/")
        {
            return Err(ConfigError::OutOfRange {
                field: "pet.default_cwd",
                message: format!(
                    "{:?} must be an absolute path or start with ~",
                    self.pet.default_cwd
                ),
            });
        }
        check_range(
            "pet.auto_new_session_secs",
            self.pet.auto_new_session_secs,
            1,
            86400,
        )?;
        if !self.pet.ds_bot_endpoint.is_empty() {
            let parsed = Url::parse(&self.pet.ds_bot_endpoint);
            let loopback = parsed.as_ref().ok().is_some_and(|url| {
                url.host_str().is_some_and(|host| {
                    host == "127.0.0.1" || host == "localhost" || host == "[::1]"
                })
            });
            if !loopback || parsed.map(|url| url.scheme() != "http").unwrap_or(true) {
                return Err(ConfigError::OutOfRange {
                    field: "pet.ds_bot_endpoint",
                    message: format!(
                        "{:?} must be an http URL on a loopback host",
                        self.pet.ds_bot_endpoint
                    ),
                });
            }
        }
        if !self.pet.magpie_url.is_empty()
            && bot_glance_backend_api::normalize_loopback_http_base_url(&self.pet.magpie_url)
                .is_err()
        {
            return Err(ConfigError::OutOfRange {
                field: "pet.magpie_url",
                message: "must be a loopback http URL without credentials".to_owned(),
            });
        }
        if !matches!(self.pet.quota.source.as_str(), "magpie" | "usagebar") {
            return Err(ConfigError::OutOfRange {
                field: "pet.quota.source",
                message: format!(
                    "{:?} is not \"magpie\" or \"usagebar\"",
                    self.pet.quota.source
                ),
            });
        }
        for &threshold in &self.pet.quota.thresholds {
            if !(1..=99).contains(&threshold) {
                return Err(ConfigError::OutOfRange {
                    field: "pet.quota.thresholds",
                    message: format!("threshold {threshold} is outside 1..=99"),
                });
            }
        }
        let follow_count = self
            .pet
            .quota
            .watch
            .iter()
            .filter(|key| key.as_str() == "@display")
            .count();
        let mut seen_keys = std::collections::BTreeSet::new();
        let invalid_watch = self.pet.quota.watch.iter().any(|key| {
            key.trim().is_empty() || key.trim() != key || !seen_keys.insert(key.as_str())
        });
        if invalid_watch || (follow_count > 0 && self.pet.quota.watch.len() != 1) {
            return Err(ConfigError::OutOfRange {
                field: "pet.quota.watch",
                message: "entries must be unique non-blank keys; @display must stand alone"
                    .to_owned(),
            });
        }
        if !self.pet.lines_file.is_empty()
            && !self.pet.lines_file.starts_with('/')
            && self.pet.lines_file != "~"
            && !self.pet.lines_file.starts_with("~/")
        {
            return Err(ConfigError::OutOfRange {
                field: "pet.lines_file",
                message: format!(
                    "{:?} must be an absolute path or start with ~",
                    self.pet.lines_file
                ),
            });
        }
        for (pet_id, position) in &self.pet.positions {
            if !crate::pet::catalog::valid_id(pet_id) {
                return Err(ConfigError::OutOfRange {
                    field: "pet.positions",
                    message: format!("pet id {pet_id:?} is not a valid pet id"),
                });
            }
            check_range("pet.positions", position.x, -32768, 32768)?;
            check_range("pet.positions", position.y, -32768, 32768)?;
            if let Some(key) = position.monitor.as_deref() {
                validate_monitor_key("pet.positions", key)?;
            }
        }
        if !crate::dsh_frontend::supports(&self.dsh.frontend) {
            return Err(ConfigError::OutOfRange {
                field: "dsh.frontend",
                message: format!(
                    "{:?} is not a supported DSH frontend (expected one of: {})",
                    self.dsh.frontend,
                    crate::dsh_frontend::SUPPORTED.join(", ")
                ),
            });
        }
        if !matches!(self.ui.language.as_str(), "zh-CN" | "en" | "auto") {
            return Err(ConfigError::OutOfRange {
                field: "ui.language",
                message: format!(
                    "{:?} is not \"zh-CN\", \"en\" or \"auto\"",
                    self.ui.language
                ),
            });
        }
        if !self.backends.default_backend.is_empty()
            && BackendId::parse(&self.backends.default_backend).is_none()
        {
            return Err(ConfigError::OutOfRange {
                field: "backends.default_backend",
                message: "not a valid backend identifier".to_owned(),
            });
        }
        for name in self.backends.additional.keys() {
            let is_canonical_extension = matches!(
                BackendId::parse(name),
                Some(BackendId::Other(backend)) if backend.as_str() == name
            );
            if !is_canonical_extension {
                return Err(ConfigError::OutOfRange {
                    field: "backends",
                    message: format!("{name:?} is not a canonical extension backend id"),
                });
            }
        }
        self.backends.alma.url = normalize_alma_url(&self.backends.alma.url)?;
        Ok(())
    }
}

/// 闭区间校验；`RangeInclusive::contains` 对 NaN 为 false，因此 NaN 与无穷也按越界拒绝。
fn check_range<T>(field: &'static str, value: T, min: T, max: T) -> Result<(), ConfigError>
where
    T: Copy + PartialOrd + fmt::Display,
{
    if !(min..=max).contains(&value) {
        return Err(ConfigError::OutOfRange {
            field,
            message: format!("{value} is outside {min}..={max}"),
        });
    }
    Ok(())
}

/// 校验并规范化 `[backends.alma].url`：仅允许 loopback `http://`，自动补齐尾斜杠。
pub(crate) fn normalize_alma_url(value: &str) -> Result<String, ConfigError> {
    bot_glance_alma_adapter::normalize_config_url(value).map_err(|error| ConfigError::OutOfRange {
        field: "backends.alma.url",
        message: error.to_string(),
    })
}

/// 应用配置目录（与凭据文件同一个目录）下的 `config.toml`。
pub fn config_path() -> Result<PathBuf, ConfigError> {
    crate::security::config_dir()
        .map(|dir| dir.join("config.toml"))
        .map_err(ConfigError::NoConfigDir)
}

fn expand_home(path: PathBuf, home_directory: Option<PathBuf>) -> PathBuf {
    let path_string = path.to_string_lossy();
    if path_string == "~" {
        return home_directory.unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(relative) = path_string.strip_prefix("~/") {
        return home_directory
            .map(|home| home.join(relative))
            .unwrap_or(path);
    }
    path
}

fn read_or_default_document(path: &Path) -> Result<toml::Value, ConfigError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_CONFIG.to_owned(),
        Err(error) => return Err(error.into()),
    };
    Ok(toml::from_str(&contents)?)
}

fn write_document(path: &Path, document: &toml::Value) -> Result<(), ConfigError> {
    let contents = toml::to_string_pretty(document)?;
    crate::security::write_private(path, contents.as_bytes())?;
    Ok(())
}

fn validate_monitor_key(field: &'static str, key: &str) -> Result<(), ConfigError> {
    if key.is_empty()
        || key.chars().count() > 128
        || key.chars().any(char::is_control)
        || key.trim() != key
    {
        return Err(ConfigError::OutOfRange {
            field,
            message:
                "monitor key must be 1..=128 visible characters without surrounding whitespace"
                    .to_owned(),
        });
    }
    Ok(())
}

fn set_optional_toml_string(
    table: &mut toml::map::Map<String, toml::Value>,
    key: &str,
    value: Option<&str>,
) {
    match value {
        Some(value) => {
            table.insert(key.to_owned(), toml::Value::String(value.to_owned()));
        }
        None => {
            table.remove(key);
        }
    }
}

pub fn save_widget_position(
    path: impl AsRef<Path>,
    pos_x: i32,
    pos_y: i32,
) -> Result<(), ConfigError> {
    save_widget_position_on_monitor(path, None, pos_x, pos_y)
}

/// 保存徽章位置；`monitor` 为 Some 时 pos_x/pos_y 是该显示器局部坐标，为 None 时写旧全局字段并清除 monitor。
pub fn save_widget_position_on_monitor(
    path: impl AsRef<Path>,
    monitor: Option<&str>,
    pos_x: i32,
    pos_y: i32,
) -> Result<(), ConfigError> {
    check_range("widget.pos_x", pos_x, -1, 32768)?;
    check_range("widget.pos_y", pos_y, -1, 32768)?;
    if let Some(key) = monitor {
        validate_monitor_key("widget.monitor", key)?;
    }
    let path = path.as_ref();
    let mut document = read_or_default_document(path)?;
    let root = document
        .as_table_mut()
        .ok_or(ConfigError::InvalidDocument("top level must be a table"))?;
    let widget = root
        .entry("widget")
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let widget = widget
        .as_table_mut()
        .ok_or(ConfigError::InvalidDocument("widget must be a table"))?;
    set_optional_toml_string(widget, "monitor", monitor);
    widget.insert("pos_x".to_owned(), toml::Value::Integer(i64::from(pos_x)));
    widget.insert("pos_y".to_owned(), toml::Value::Integer(i64::from(pos_y)));
    write_document(path, &document)
}

fn validate_pet_position(pet_id: &str, x: i32, y: i32) -> Result<(), ConfigError> {
    if !crate::pet::catalog::valid_id(pet_id) {
        return Err(ConfigError::OutOfRange {
            field: "pet.positions",
            message: format!("pet id {pet_id:?} is not a valid pet id"),
        });
    }
    check_range("pet.positions", x, -32768, 32768)?;
    check_range("pet.positions", y, -32768, 32768)?;
    Ok(())
}

/// 把某个桌宠的 body 全局位置写进 `[pet.positions.<id>]`（旧兼容接口，不携带 monitor key）。
pub fn save_pet_position(
    path: impl AsRef<Path>,
    pet_id: &str,
    x: i32,
    y: i32,
) -> Result<(), ConfigError> {
    save_pet_position_on_monitor(path, pet_id, None, x, y)
}

/// 按显示器保存桌宠局部位置（`monitor` = None 时按全局坐标写并清除 monitor 字段），保留未知键。
pub fn save_pet_position_on_monitor(
    path: impl AsRef<Path>,
    pet_id: &str,
    monitor: Option<&str>,
    x: i32,
    y: i32,
) -> Result<(), ConfigError> {
    validate_pet_position(pet_id, x, y)?;
    if let Some(key) = monitor {
        validate_monitor_key("pet.positions", key)?;
    }
    let path = path.as_ref();
    let mut document = read_or_default_document(path)?;
    let root = document
        .as_table_mut()
        .ok_or(ConfigError::InvalidDocument("top level must be a table"))?;
    let pet = root
        .entry("pet")
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let pet_table = pet
        .as_table_mut()
        .ok_or(ConfigError::InvalidDocument("pet must be a table"))?;
    let positions = pet_table
        .entry("positions")
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let positions_table = positions
        .as_table_mut()
        .ok_or(ConfigError::InvalidDocument(
            "pet.positions must be a table",
        ))?;
    let entry = positions_table
        .entry(pet_id.to_owned())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let entry = entry.as_table_mut().ok_or(ConfigError::InvalidDocument(
        "pet.positions.<id> must be a table",
    ))?;
    set_optional_toml_string(entry, "monitor", monitor);
    entry.insert("x".to_owned(), toml::Value::Integer(i64::from(x)));
    entry.insert("y".to_owned(), toml::Value::Integer(i64::from(y)));
    write_document(path, &document)
}

/// 移除某个桌宠的位置表项，保留 `[pet.positions]` 下的其它项与其它表/键。
/// 文件不存在时什么也不做。
pub fn clear_pet_position(path: impl AsRef<Path>, pet_id: &str) -> Result<(), ConfigError> {
    if !crate::pet::catalog::valid_id(pet_id) {
        return Err(ConfigError::OutOfRange {
            field: "pet.positions",
            message: format!("pet id {pet_id:?} is not a valid pet id"),
        });
    }
    let path = path.as_ref();
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut document: toml::Value = toml::from_str(&contents)?;
    let Some(root) = document.as_table_mut() else {
        return Err(ConfigError::InvalidDocument("top level must be a table"));
    };
    if let Some(pet) = root.get_mut("pet").and_then(toml::Value::as_table_mut) {
        if let Some(positions) = pet.get_mut("positions").and_then(toml::Value::as_table_mut) {
            positions.remove(pet_id);
            if positions.is_empty() {
                pet.remove("positions");
            }
        }
    }
    write_document(path, &document)
}

#[cfg(test)]
mod tests {
    use super::{
        clear_pet_position, save_pet_position, save_pet_position_on_monitor, save_widget_position,
        save_widget_position_on_monitor, AdditionalBackendConfig, CompanionMode, Config,
        ConfigError, QuotaSettings,
    };
    use crate::i18n::read_language_setting;
    use std::collections::{BTreeMap, HashMap};
    use std::error::Error;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("bot-glance-config-{}-{id}", std::process::id()))
            .join("config.toml")
    }

    fn load_document(contents: &str) -> Result<Config, ConfigError> {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, contents).expect("write fixture config");
        let result = Config::load_from_path_with_env(&path, |_| None);
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
        result
    }

    fn assert_out_of_range(contents: &str, field: &str) {
        match load_document(contents) {
            Err(ConfigError::OutOfRange { field: actual, .. }) => {
                assert_eq!(actual, field, "{contents}")
            }
            other => panic!("expected {field} to be out of range, got {other:?}"),
        }
    }

    #[test]
    fn ds_bot_bound_requires_the_switch_and_a_bot_id() {
        let mut pet = super::PetConfig::default();
        assert!(!pet.ds_bot_bound());
        pet.ds_bot_enabled = true;
        assert!(
            !pet.ds_bot_bound(),
            "an enabled switch without a bot id is not a binding"
        );
        pet.ds_bot_id = "  ".to_owned();
        assert!(!pet.ds_bot_bound(), "a blank bot id is not a binding");
        pet.ds_bot_id = " Chief ".to_owned();
        assert!(pet.ds_bot_bound());
        pet.ds_bot_enabled = false;
        assert!(!pet.ds_bot_bound(), "the switch still gates the binding");
    }

    #[test]
    fn environment_overrides_config_and_missing_file_gets_defaults() {
        let path = temp_file();
        let values = HashMap::from([
            ("DSH_URL".to_owned(), "https://example.test".to_owned()),
            ("DSH_HOME".to_owned(), "/tmp/custom-dsh".to_owned()),
        ]);

        let config = Config::load_from_path_with_env(&path, |key| values.get(key).cloned())
            .expect("load default config with overrides");

        assert_eq!(config.dsh.url.as_str(), "https://example.test/");
        assert_eq!(config.dsh.home, PathBuf::from("/tmp/custom-dsh"));
        assert_eq!(config.ui.language, "zh-CN");
        let written = fs::read_to_string(&path).expect("default config file exists");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(config.dsh.frontend, "deepseek-harness-desktop");
        assert!(written.contains("frontend = \"deepseek-harness-desktop\""));
        assert_eq!(config.dsh.plugin_profile, "desktop");
        assert!(written.contains("plugin_profile = \"desktop\""));
        assert!(written.contains("# -1 aligns to the lower-right corner"));
        assert!(written.contains("[ui]\nlanguage = \"zh-CN\""));
        // 文件里的 URL 与运行时形态一致，设置页原样读出再写回也不会产生第二种保存形态。
        assert!(written.contains("url = \"http://127.0.0.1:3080/\""));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn dsh_frontend_defaults_to_desktop_and_respects_explicit_glance() {
        for document in ["", "[dsh]\nopen_on_startup = false\n"] {
            let config = load_document(document).unwrap();
            assert_eq!(config.dsh.frontend, "deepseek-harness-desktop");
            assert!(!config.dsh.open_on_startup);
        }
        let config = load_document("[dsh]\nfrontend = \"dsh-glance\"\n").unwrap();
        assert_eq!(config.dsh.frontend, "dsh-glance");
        assert_out_of_range("[dsh]\nfrontend = \"other\"\n", "dsh.frontend");
    }

    #[test]
    fn dsh_plugin_profile_defaults_to_desktop_and_keeps_explicit_override() {
        for document in ["", "[dsh]\nopen_on_startup = false\n"] {
            let config = load_document(document).unwrap();
            assert_eq!(config.dsh.plugin_profile, "desktop");
        }
        let config = load_document("[dsh]\nplugin_profile = \"web\"\n").unwrap();
        assert_eq!(config.dsh.plugin_profile, "web");
        for invalid in [
            "[dsh]\nplugin_profile = \"\"\n",
            "[dsh]\nplugin_profile = \".\"\n",
            "[dsh]\nplugin_profile = \"..\"\n",
            "[dsh]\nplugin_profile = \"node_modules\"\n",
            "[dsh]\nplugin_profile = \"a/b\"\n",
            "[dsh]\nplugin_profile = \"a\\\\b\"\n",
            "[dsh]\nplugin_profile = \" web\"\n",
        ] {
            assert_out_of_range(invalid, "dsh.plugin_profile");
        }
    }

    #[test]
    fn read_only_load_returns_not_found_without_creating_directory_or_file() {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "bot-glance-config-readonly-{}-{id}",
            std::process::id()
        ));
        let path = root.join("nested").join("config.toml");
        let error = Config::load_existing_from_path_with_env(&path, |_| None)
            .expect_err("missing file must not fall back to defaults");
        assert!(matches!(
            error,
            ConfigError::Io(ref error) if error.kind() == std::io::ErrorKind::NotFound
        ));
        assert!(
            !root.exists(),
            "read-only load must not create directories or files"
        );
    }

    #[test]
    fn read_only_load_applies_env_and_validation_to_existing_file() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[pet]\nds_bot_enabled = false\n").expect("write fixture config");
        let config = Config::load_existing_from_path_with_env(&path, |key| match key {
            "DSH_HOME" => Some("/tmp/readonly-dsh".to_owned()),
            _ => None,
        })
        .expect("load existing config");
        assert_eq!(config.dsh.home, PathBuf::from("/tmp/readonly-dsh"));
        assert_eq!(
            fs::read_to_string(&path).expect("read config"),
            "[pet]\nds_bot_enabled = false\n"
        );
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn dsh_home_defaults_to_user_dsh_directory() {
        let path = temp_file();
        let config = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some("/tmp/test-home".to_owned()),
            _ => None,
        })
        .expect("load default config");

        assert_eq!(config.dsh.home, PathBuf::from("/tmp/test-home/.dsh"));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn a_literal_home_is_not_expanded_against_an_unusable_home_variable() {
        let path = temp_file();
        for home in [Some(String::new()), Some("relative".to_owned()), None] {
            let config = Config::load_from_path_with_env(&path, |key| match key {
                "HOME" => home.clone(),
                _ => None,
            })
            .expect("load default config");
            assert_eq!(config.dsh.home, PathBuf::from("~/.dsh"), "{home:?}");
        }
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    /// 桌宠素材目录里的 `~` 与图标路径一样按 HOME 展开。
    #[test]
    fn the_pet_assets_dir_expands_the_home_directory() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config parent");
        fs::write(&path, "[pet]\nassets_dir = \"~/pets\"\n").expect("write config");

        let config = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some("/tmp/test-home".to_owned()),
            _ => None,
        })
        .expect("load config");
        assert_eq!(config.pet.assets_dir, "/tmp/test-home/pets");

        let config = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some(String::new()),
            _ => None,
        })
        .expect("load config");
        assert_eq!(config.pet.assets_dir, "~/pets");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    /// 悬浮窗图标路径里的 `~` 按 HOME 展开；HOME 不可用时保持字面量。
    #[test]
    fn the_widget_icon_path_expands_the_home_directory() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config parent");
        fs::write(&path, "[widget]\nicon_path = \"~/pics/pet.png\"\n").expect("write config");

        let config = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some("/tmp/test-home".to_owned()),
            _ => None,
        })
        .expect("load config");
        assert_eq!(config.widget.icon_path, "/tmp/test-home/pics/pet.png");

        let config = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some(String::new()),
            _ => None,
        })
        .expect("load config");
        assert_eq!(config.widget.icon_path, "~/pics/pet.png");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn dsh_url_from_the_file_gets_a_trailing_slash() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[dsh]\nurl = \"http://10.0.0.7:8080/ui\"\n")
            .expect("write fixture config");

        let config = Config::load_from_path_with_env(&path, |_| None).expect("load config");

        assert_eq!(config.dsh.url.as_str(), "http://10.0.0.7:8080/ui/");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn environment_url_wins_over_an_invalid_file_url() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[dsh]\nurl = \"not a url\"\n").expect("write fixture config");
        let values = HashMap::from([("DSH_URL".to_owned(), "http://127.0.0.1:3080".to_owned())]);

        let config = Config::load_from_path_with_env(&path, |key| values.get(key).cloned())
            .expect("the environment variable must win before the file URL is parsed");

        assert_eq!(config.dsh.url.as_str(), "http://127.0.0.1:3080/");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn an_invalid_file_url_without_an_override_is_reported() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[dsh]\nurl = \"not a url\"\n").expect("write fixture config");

        let result = Config::load_from_path_with_env(&path, |_| None);

        assert!(
            matches!(result, Err(super::ConfigError::Parse(_))),
            "{result:?}"
        );
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn dsh_url_must_be_http_without_credentials() {
        for url in [
            "127.0.0.1:3080",
            "ftp://example.test",
            "http://user@example.test",
        ] {
            let path = temp_file();
            fs::create_dir_all(path.parent().expect("temporary config parent"))
                .expect("create temporary config directory");
            let result = Config::load_from_path_with_env(&path, |key| match key {
                "DSH_URL" => Some(url.to_owned()),
                _ => None,
            });
            assert!(
                matches!(result, Err(super::ConfigError::InvalidUrl(_))),
                "{url}"
            );
            fs::remove_dir_all(path.parent().expect("temporary config parent"))
                .expect("remove temporary config");
        }
    }

    #[test]
    fn coordinate_writeback_preserves_other_fields() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(
            &path,
            "[dsh]\nurl = \"http://localhost:3080\"\ncustom = \"keep me\"\n\n[widget]\nenabled = false\nsize = 64\npos_x = 10\npos_y = 20\n",
        )
        .expect("write fixture config");

        save_widget_position(&path, 135, 246).expect("persist widget position");
        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read updated config"))
                .expect("parse updated config");

        assert_eq!(document["dsh"]["custom"].as_str(), Some("keep me"));
        assert_eq!(
            document["dsh"]["url"].as_str(),
            Some("http://localhost:3080")
        );
        assert_eq!(document["widget"]["enabled"].as_bool(), Some(false));
        assert_eq!(document["widget"]["size"].as_integer(), Some(64));
        assert_eq!(document["widget"]["pos_x"].as_integer(), Some(135));
        assert_eq!(document["widget"]["pos_y"].as_integer(), Some(246));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn legacy_widget_enabled_key_is_ignored() {
        let config = load_document("[widget]\nenabled = false\nsize = 64\n")
            .expect("old config with widget.enabled still loads");
        assert_eq!(config.widget.size, 64);
        assert!(
            config.pet.enabled,
            "pet.enabled is the desktop companion master switch"
        );
    }

    #[test]
    fn boundary_values_are_accepted() {
        let lower = load_document(
            "[widget]\nlayer = \"overlay\"\nsize = 8\nopacity = 0.0\n\
             long_press_ms = 50\ndone_toast_secs = 0\npos_x = -1\npos_y = -1\n\n[pet]\nlayer = \"top\"\n",
        )
        .expect("lower bounds are accepted");
        assert_eq!(lower.widget.layer, "overlay");
        assert_eq!(lower.widget.size, 8);
        assert_eq!(lower.widget.opacity, 0.0);
        assert_eq!(lower.widget.long_press_ms, 50);
        assert_eq!(lower.widget.done_toast_secs, 0);
        assert_eq!((lower.widget.pos_x, lower.widget.pos_y), (-1, -1));
        assert!(lower.pet.enabled);
        assert_eq!(lower.pet.assets_dir, "");
        assert_eq!(lower.pet.layer, "top");

        let upper = load_document(
            "[widget]\nlayer = \"top\"\nsize = 256\nopacity = 1.0\n\
             long_press_ms = 2000\ndone_toast_secs = 60\npos_x = 32768\npos_y = 32768\n",
        )
        .expect("upper bounds are accepted");
        assert_eq!(upper.widget.layer, "top");
        assert_eq!(upper.widget.size, 256);
        assert_eq!(upper.widget.opacity, 1.0);
        assert_eq!(upper.widget.long_press_ms, 2000);
        assert_eq!(upper.widget.done_toast_secs, 60);
        assert_eq!((upper.widget.pos_x, upper.widget.pos_y), (32768, 32768));
    }

    #[test]
    fn out_of_range_values_are_rejected_with_the_field_name() {
        for (field, contents) in [
            ("dsh.home", "[dsh]\nhome = \"\"\n"),
            ("widget.layer", "[widget]\nlayer = \"middle\"\n"),
            ("widget.layer", "[widget]\nlayer = \"Top\"\n"),
            ("widget.size", "[widget]\nsize = 7\n"),
            ("widget.size", "[widget]\nsize = 257\n"),
            ("widget.opacity", "[widget]\nopacity = -0.01\n"),
            ("widget.opacity", "[widget]\nopacity = 1.01\n"),
            ("widget.opacity", "[widget]\nopacity = nan\n"),
            ("widget.long_press_ms", "[widget]\nlong_press_ms = 49\n"),
            ("widget.long_press_ms", "[widget]\nlong_press_ms = 2001\n"),
            ("widget.done_toast_secs", "[widget]\ndone_toast_secs = 61\n"),
            ("widget.pos_x", "[widget]\npos_x = -2\n"),
            ("widget.pos_x", "[widget]\npos_x = 32769\n"),
            ("widget.pos_y", "[widget]\npos_y = -2\n"),
            ("widget.pos_y", "[widget]\npos_y = 32769\n"),
            ("pet.layer", "[pet]\nlayer = \"bottom\"\n"),
            ("pet.layer", "[pet]\nlayer = \"Overlay\"\n"),
            ("pet.assets_dir", "[pet]\nassets_dir = \"relative/pets\"\n"),
            ("pet.assets_dir", "[pet]\nassets_dir = \"pets\"\n"),
        ] {
            assert_out_of_range(contents, field);
        }
    }

    #[test]
    fn wrong_value_types_are_rejected_while_parsing() {
        for contents in [
            "[widget]\nsize = 52.5\n",
            "[widget]\nlayer = 1\n",
            "[pet]\nenabled = \"yes\"\n",
            "[widget]\nlong_press_ms = true\n",
            "[ui]\nlanguage = 1\n",
        ] {
            assert!(
                matches!(load_document(contents), Err(ConfigError::Parse(_))),
                "{contents}"
            );
        }
    }

    #[test]
    fn out_of_range_errors_name_the_field_and_have_no_source() {
        let error = load_document("[widget]\nsize = 7\n").expect_err("out of range");
        let message = error.to_string();
        assert!(message.contains("widget.size"), "{message}");
        assert!(message.contains("8..=256"), "{message}");
        assert!(error.source().is_none());
    }

    #[test]
    fn retry_settings_stay_fixed() {
        match load_document("[dsh]\nretry_max_attempts = 6\n") {
            Err(ConfigError::UnsupportedRetrySettings {
                max_attempts: 6,
                step_secs: 5,
            }) => {}
            other => panic!("unexpected: {other:?}"),
        }
        match load_document("[dsh]\nretry_step_secs = 4\n") {
            Err(ConfigError::UnsupportedRetrySettings {
                max_attempts: 5,
                step_secs: 4,
            }) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn saving_the_position_is_atomic_and_leaves_no_temporary_file() {
        let path = temp_file();
        let parent = path
            .parent()
            .expect("temporary config parent")
            .to_path_buf();
        fs::create_dir_all(&parent).expect("create temporary config directory");
        fs::write(&path, "[widget]\npos_x = 1\npos_y = 2\n").expect("write fixture config");

        save_widget_position(&path, 30, 40).expect("persist widget position");

        let names: Vec<String> = fs::read_dir(&parent)
            .expect("read temporary config directory")
            .map(|entry| {
                entry
                    .expect("directory entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["config.toml".to_owned()]);
        fs::remove_dir_all(&parent).expect("remove temporary config");
    }

    #[cfg(unix)]
    #[test]
    fn the_saved_config_file_is_only_readable_by_its_owner() {
        use std::os::unix::fs::PermissionsExt;

        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[widget]\npos_x = 1\n").expect("write fixture config");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
            .expect("make the fixture readable by others");

        save_widget_position(&path, 10, 20).expect("persist widget position");

        let mode = fs::metadata(&path)
            .expect("stat saved config")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn saving_to_a_missing_file_starts_from_the_defaults() {
        let path = temp_file();
        save_widget_position(&path, 12, 34).expect("create config on first save");
        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read created config"))
                .expect("parse created config");
        assert_eq!(document["widget"]["size"].as_integer(), Some(52));
        assert_eq!(document["widget"]["pos_x"].as_integer(), Some(12));
        assert_eq!(document["widget"]["pos_y"].as_integer(), Some(34));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn pet_assets_dir_accepts_only_empty_absolute_or_tilde_paths() {
        for valid in ["", "/tmp/dsh-pet-assets", "~", "~/pets"] {
            let contents = format!("[pet]\nassets_dir = {valid:?}\n");
            let config = load_document(&contents).expect("valid assets_dir");
            assert_eq!(config.pet.assets_dir, valid);
        }
        for invalid in ["relative", "./pets", "../pets", "pets/assets", " ~/pets"] {
            assert_out_of_range(
                &format!("[pet]\nassets_dir = {invalid:?}\n"),
                "pet.assets_dir",
            );
        }
    }
    #[test]
    fn pet_selected_accepts_empty_or_valid_pet_id() {
        for valid in ["", "main", "蓝毛小女仆"] {
            let contents = format!("[pet]\nselected = {valid:?}\n");
            let config = load_document(&contents).expect("valid selected");
            assert_eq!(config.pet.selected, valid);
        }
        for invalid in [".", "..", "a/b", "a\\b", "a:b"] {
            assert_out_of_range(&format!("[pet]\nselected = {invalid:?}\n"), "pet.selected");
        }
    }

    #[test]
    fn pet_positions_parse_and_validate_ids_and_ranges() {
        let config = load_document("").expect("default config");
        assert!(config.pet.positions.is_empty());

        let config = load_document(
            "[pet.positions.main]\nx = 100\ny = 200\n\n[pet.positions.\"蓝毛小女仆\"]\nx = -24\ny = 5\n",
        )
        .expect("valid positions");
        assert_eq!(config.pet.positions["main"].x, 100);
        assert_eq!(config.pet.positions["main"].y, 200);
        assert_eq!(config.pet.positions["蓝毛小女仆"].x, -24);
        assert_eq!(config.pet.positions["蓝毛小女仆"].y, 5);

        for id in ["a/b", ".", "..", ""] {
            let contents = format!("[pet.positions.{id:?}]\nx = 1\ny = 2\n");
            assert_out_of_range(&contents, "pet.positions");
        }
        assert_out_of_range("[pet.positions.main]\nx = 32769\ny = 0\n", "pet.positions");
        assert_out_of_range("[pet.positions.main]\nx = 0\ny = -32769\n", "pet.positions");
    }

    #[cfg(unix)]
    #[test]
    fn save_pet_position_preserves_other_tables_keys_and_siblings() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_file();
        let parent = path
            .parent()
            .expect("temporary config parent")
            .to_path_buf();
        fs::create_dir_all(&parent).expect("create temporary config directory");
        fs::write(
            &path,
            "# 注释\n[dsh]\nurl = \"http://127.0.0.1:3080\"\ncustom = \"keep\"\n\n\
             [widget]\npos_x = 5\nhandwritten = true\n\n\
             [pet]\nlayer = \"top\"\nhandwritten = 9\n\n\
             [pet.positions.other]\nx = 1\ny = 2\n\n\
             [pet.positions.\"蓝毛小女仆\"]\nx = 0\ny = 0\nhair = \"blue\"\nnote = \"keep me\"\n\n\
             [pet.positions.\"a.b\"]\nx = 3\ny = 4\n\n\
             [extra]\nfoo = 7\n",
        )
        .expect("write fixture config");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
            .expect("make readable by others");

        save_pet_position(&path, "蓝毛小女仆", 321, -45).expect("save pet position");
        let mode = fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let names: Vec<String> = fs::read_dir(&parent)
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["config.toml".to_owned()]);
        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read config")).expect("parse");
        assert_eq!(document["dsh"]["custom"].as_str(), Some("keep"));
        assert_eq!(document["widget"]["handwritten"].as_bool(), Some(true));
        assert_eq!(document["widget"]["pos_x"].as_integer(), Some(5));
        assert_eq!(document["pet"]["layer"].as_str(), Some("top"));
        assert_eq!(document["pet"]["handwritten"].as_integer(), Some(9));
        assert_eq!(document["extra"]["foo"].as_integer(), Some(7));
        assert_eq!(
            document["pet"]["positions"]["other"]["x"].as_integer(),
            Some(1)
        );
        assert_eq!(
            document["pet"]["positions"]["a.b"]["y"].as_integer(),
            Some(4)
        );
        assert_eq!(
            document["pet"]["positions"]["蓝毛小女仆"]["x"].as_integer(),
            Some(321)
        );
        assert_eq!(
            document["pet"]["positions"]["蓝毛小女仆"]["y"].as_integer(),
            Some(-45)
        );
        assert_eq!(
            document["pet"]["positions"]["蓝毛小女仆"]["hair"].as_str(),
            Some("blue"),
            "target position table's extra keys must be preserved"
        );
        assert_eq!(
            document["pet"]["positions"]["蓝毛小女仆"]["note"].as_str(),
            Some("keep me")
        );
        // 往返一致，带点/中文键自动加引号。
        let config = Config::load_from_path_with_env(&path, |_| None).expect("reload");
        assert_eq!(config.pet.positions["蓝毛小女仆"].x, 321);
        assert_eq!(config.pet.positions["蓝毛小女仆"].y, -45);

        // clear 只删目标项，保留其余位置与其它键；清空后不残留空 positions 表。
        clear_pet_position(&path, "蓝毛小女仆").expect("clear pet position");
        let config = Config::load_from_path_with_env(&path, |_| None).expect("reload after clear");
        assert!(!config.pet.positions.contains_key("蓝毛小女仆"));
        assert!(config.pet.positions.contains_key("other"));
        assert!(config.pet.positions.contains_key("a.b"));
        let text = fs::read_to_string(&path).expect("read after clear");
        assert!(!text.contains("蓝毛小女仆"));
        assert!(!text.contains("hair"));
        clear_pet_position(&path, "other").expect("clear other");
        clear_pet_position(&path, "a.b").expect("clear dotted");
        let text = fs::read_to_string(&path).expect("read after clearing all");
        assert!(!text.contains("positions"));
        let config = Config::load_from_path_with_env(&path, |_| None).expect("reload all cleared");
        assert!(config.pet.positions.is_empty());
        assert_eq!(config.pet.layer, "top");
        fs::remove_dir_all(&parent).expect("remove temporary config");
    }

    #[test]
    fn save_and_clear_pet_position_validate_ids_and_handle_missing_files() {
        let path = temp_file();
        let parent = path
            .parent()
            .expect("temporary config parent")
            .to_path_buf();
        // 缺失文件保存会补默认值并创建文件；clear 不创建文件。
        clear_pet_position(&path, "main").expect("clear missing file is a no-op");
        assert!(!path.exists());
        save_pet_position(&path, "main", 12, 34).expect("create config on first save");
        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read created config"))
                .expect("parse created config");
        assert_eq!(document["widget"]["size"].as_integer(), Some(52));
        assert_eq!(
            document["pet"]["positions"]["main"]["x"].as_integer(),
            Some(12)
        );
        assert_eq!(
            document["pet"]["positions"]["main"]["y"].as_integer(),
            Some(34)
        );

        for invalid in ["", ".", "..", "a/b", "a\\b", "a:b", "a\nb"] {
            match save_pet_position(&path, invalid, 1, 2) {
                Err(ConfigError::OutOfRange { field, .. }) => assert_eq!(field, "pet.positions"),
                other => panic!("expected invalid id {invalid:?} rejected, got {other:?}"),
            }
            assert!(matches!(
                clear_pet_position(&path, invalid),
                Err(ConfigError::OutOfRange {
                    field: "pet.positions",
                    ..
                })
            ));
        }
        assert!(matches!(
            save_pet_position(&path, "main", 40000, 0),
            Err(ConfigError::OutOfRange {
                field: "pet.positions",
                ..
            })
        ));
        fs::remove_dir_all(&parent).expect("remove temporary config");
    }

    #[test]
    fn ui_language_defaults_to_zh_cn_and_validates_allowed_values() {
        let default = load_document("").expect("default config");
        assert_eq!(default.ui.language, "zh-CN");

        let legacy = load_document("[widget]\nsize = 64\n").expect("legacy config without [ui]");
        assert_eq!(legacy.ui.language, "zh-CN");

        for language in ["zh-CN", "en", "auto"] {
            let config = load_document(&format!("[ui]\nlanguage = {language:?}\n"))
                .expect("supported ui.language");
            assert_eq!(config.ui.language, language);
        }
        for invalid in ["fr", "zh-cn", "EN", "", "english", "auto "] {
            assert_out_of_range(&format!("[ui]\nlanguage = {invalid:?}\n"), "ui.language");
        }
    }

    #[test]
    fn pet_new_fields_validate_paths_and_idle_seconds() {
        let default = load_document("").expect("default config");
        assert_eq!(default.pet.default_cwd, "");
        assert_eq!(default.pet.auto_new_session_secs, 3600);

        for directory in ["/tmp/work", "~/work", "~"] {
            let config = load_document(&format!("[pet]\ndefault_cwd = {directory:?}\n"))
                .expect("absolute or ~ working directory");
            assert_eq!(config.pet.default_cwd, directory);
        }
        assert_out_of_range(
            "[pet]\ndefault_cwd = \"relative/path\"\n",
            "pet.default_cwd",
        );

        let config =
            load_document("[pet]\nauto_new_session_secs = 60\n").expect("valid idle seconds");
        assert_eq!(config.pet.auto_new_session_secs, 60);
        assert_out_of_range(
            "[pet]\nauto_new_session_secs = 0\n",
            "pet.auto_new_session_secs",
        );
        assert_out_of_range(
            "[pet]\nauto_new_session_secs = 86401\n",
            "pet.auto_new_session_secs",
        );
    }

    #[test]
    fn magpie_balance_settings_validate_loopback_and_credentials() {
        let default = load_document("").expect("default config");
        assert!(default.pet.balance_enabled);
        assert_eq!(default.pet.magpie_url, "");
        let off = load_document("[pet]\nbalance_enabled = false\n").expect("off switch");
        assert!(!off.pet.balance_enabled);
        for valid in [
            "http://127.0.0.1:3425",
            "http://localhost:3425/",
            "http://[::1]:3425/prefix/",
        ] {
            let config = load_document(&format!("[pet]\nmagpie_url = {valid:?}\n"))
                .expect("valid magpie url");
            assert_eq!(config.pet.magpie_url, valid);
        }
        for invalid in [
            "http://example.com:3425",
            "https://127.0.0.1:3425",
            "http://alice:pw@127.0.0.1:3425",
            "http://alice@localhost:3425",
            "http://127.0.0.1:3425/?token=1",
        ] {
            assert_out_of_range(
                &format!("[pet]\nmagpie_url = {invalid:?}\n"),
                "pet.magpie_url",
            );
        }
    }

    #[test]
    fn ui_language_is_preserved_by_position_writebacks() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(
            &path,
            "[ui]\nlanguage = \"en\"\n\n[widget]\npos_x = 1\npos_y = 2\n",
        )
        .expect("write fixture config");

        save_widget_position(&path, 30, 40).expect("persist widget position");
        save_pet_position(&path, "main", 5, 6).expect("persist pet position");
        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read updated config"))
                .expect("parse updated config");
        assert_eq!(document["ui"]["language"].as_str(), Some("en"));
        let config = Config::load_from_path_with_env(&path, |_| None).expect("reload");
        assert_eq!(config.ui.language, "en");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn read_language_setting_is_side_effect_free_and_defaults_to_zh_cn() {
        let missing = temp_file();
        assert_eq!(read_language_setting(&missing), "zh-CN");
        assert!(!missing.exists(), "reading must not create the config file");

        for language in ["zh-CN", "en", "auto"] {
            let path = temp_file();
            fs::create_dir_all(path.parent().expect("temporary config parent"))
                .expect("create temporary config directory");
            let contents = format!("[ui]\nlanguage = {language:?}\n");
            fs::write(&path, &contents).expect("write fixture config");
            assert_eq!(read_language_setting(&path), language);
            assert_eq!(
                fs::read_to_string(&path).expect("read fixture config"),
                contents,
                "reading must not rewrite the config file"
            );
            fs::remove_dir_all(path.parent().expect("temporary config parent"))
                .expect("remove temporary config");
        }

        for contents in [
            "[widget]\nsize = 64\n",
            "[ui]\nlanguage = \"fr\"\n",
            "[ui]\nlanguage = 1\n",
            "[ui\n",
        ] {
            let path = temp_file();
            fs::create_dir_all(path.parent().expect("temporary config parent"))
                .expect("create temporary config directory");
            fs::write(&path, contents).expect("write fixture config");
            assert_eq!(read_language_setting(&path), "zh-CN", "{contents}");
            fs::remove_dir_all(path.parent().expect("temporary config parent"))
                .expect("remove temporary config");
        }
    }

    #[test]
    fn adapter_values_keep_private_fields_separate_from_activation() {
        let mut config = load_document("[backends.example]\nenabled = true\ncount = 7\n").unwrap();
        let id = super::BackendId::parse("example").unwrap();
        let values = config.backends.adapter_values(id).unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(values["count"].as_integer(), Some(7));
        config.backends.set_enabled(id, false);
        assert!(!config.backends.enabled_ids().contains(&id));
        assert_eq!(config.backends.adapter_values(id).unwrap(), values);
        assert!(config
            .backends
            .adapter_values(super::BackendId::Dsh)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn backends_defaults_and_normalization() {
        let config = load_document("");
        let config = config.expect("empty document uses defaults");
        assert_eq!(config.backends.default_backend, "");
        assert_eq!(config.backends.default_bot_id, "");
        assert!(!config.backends.alma.enabled);
        assert!(!config.backends.dsh.enabled);
        assert_eq!(config.backends.alma.url, "http://127.0.0.1:23001/");

        let config = load_document(
            r#"[backends]
default_backend = "alma"
default_bot_id = "helper"

[backends.alma]
enabled = true
url = "http://localhost:24001"

[backends.dsh]
enabled = true

[backends.minimax-code]
enabled = true
command = "mcode"
"#,
        )
        .expect("backends parse and normalize trailing slash");
        assert_eq!(config.backends.default_backend, "alma");
        assert_eq!(config.backends.default_bot_id, "helper");
        assert!(config.backends.alma.enabled);
        assert_eq!(config.backends.alma.url, "http://localhost:24001/");
        assert!(config.backends.dsh.enabled);
        let extension = config
            .backends
            .additional
            .get("minimax-code")
            .expect("extension settings retained");
        assert!(extension.enabled);
        assert_eq!(extension.values["command"].as_str(), Some("mcode"));
        assert!(config
            .backends
            .enabled_ids()
            .iter()
            .any(|id| id.as_str() == "minimax-code"));

        let quoted_builtin = load_document("[backends.\"alma\"]\nenabled = true\n")
            .expect("a quoted TOML key for a built-in id is the same table");
        assert!(quoted_builtin.backends.alma.enabled);
        assert!(!quoted_builtin.backends.additional.contains_key("alma"));

        for contents in [
            "[backends]\ndefault_backend = \"minimax/code\"\n",
            "[backends.\"MiniMax\"]\nenabled = true\n",
            "[backends.alma]\nurl = \"https://127.0.0.1:23001/\"\n",
            "[backends.alma]\nurl = \"http://example.com:23001/\"\n",
            "[backends.alma]\nurl = \"http://user@127.0.0.1:23001/\"\n",
        ] {
            assert!(load_document(contents).is_err(), "{contents}");
        }
    }

    #[test]
    fn save_full_roundtrips_and_preserves_unknown_sections_and_positions() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(
            &path,
            r#"[theme]
palette = "dsh"
variant = "base24"
custom_colors = ""

[pet]
enabled = true

[pet.positions.main]
x = 11
y = 22

[backends.alma]
future_endpoint = "http://127.0.0.1:24500/"

[backends.dsh]
future_mode = "bridge-v2"

[future]
flag = true
"#,
        )
        .expect("write fixture config");
        let mut config = Config::load_from_path_with_env(&path, |_| None).expect("load fixture");
        config.backends.default_backend = "alma".to_owned();
        config.backends.alma.enabled = true;
        config.backends.alma.url = "http://127.0.0.1:23001".to_owned();
        config.backends.dsh.enabled = true;
        config.backends.additional.insert(
            "minimax-code".to_owned(),
            AdditionalBackendConfig {
                enabled: true,
                values: BTreeMap::from([(
                    "command".to_owned(),
                    toml::Value::String("mcode".to_owned()),
                )]),
            },
        );
        config.save_full(&path).expect("save full config");

        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read saved config"))
                .expect("parse saved config");
        assert_eq!(document["theme"]["palette"].as_str(), Some("dsh"));
        assert_eq!(
            document["backends"]["default_backend"].as_str(),
            Some("alma")
        );
        assert_eq!(
            document["backends"]["alma"]["enabled"].as_bool(),
            Some(true)
        );
        assert_eq!(
            document["backends"]["alma"]["url"].as_str(),
            Some("http://127.0.0.1:23001/")
        );
        assert_eq!(
            document["backends"]["alma"]["future_endpoint"].as_str(),
            Some("http://127.0.0.1:24500/")
        );
        assert_eq!(document["backends"]["dsh"]["enabled"].as_bool(), Some(true));
        assert_eq!(
            document["backends"]["dsh"]["future_mode"].as_str(),
            Some("bridge-v2")
        );
        assert_eq!(
            document["backends"]["minimax-code"]["enabled"].as_bool(),
            Some(true)
        );
        assert_eq!(
            document["backends"]["minimax-code"]["command"].as_str(),
            Some("mcode")
        );
        assert_eq!(document["future"]["flag"].as_bool(), Some(true));
        assert_eq!(
            document["pet"]["positions"]["main"]["x"].as_integer(),
            Some(11)
        );
        assert_eq!(
            document["pet"]["positions"]["main"]["y"].as_integer(),
            Some(22)
        );

        let reloaded = Config::load_from_path_with_env(&path, |_| None).expect("reload");
        assert_eq!(reloaded.backends.default_backend, "alma");
        assert_eq!(reloaded.backends.alma.url, "http://127.0.0.1:23001/");
        assert_eq!(
            reloaded.backends.alma.extra["future_endpoint"].as_str(),
            Some("http://127.0.0.1:24500/")
        );
        assert_eq!(
            reloaded.backends.dsh.values["future_mode"].as_str(),
            Some("bridge-v2")
        );
        assert!(reloaded.backends.additional["minimax-code"].enabled);
        assert_eq!(reloaded.pet.positions["main"].x, 11);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "config must be written 0600");
        }

        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn pet_companion_mode_resolution_and_validation() {
        let mut config = Config::default();
        assert_eq!(config.pet.resolved_mode(), CompanionMode::Pet);

        config.pet.set_companion_mode(CompanionMode::Badge);
        assert_eq!(config.pet.mode, "badge");
        assert!(config.pet.enabled);
        assert_eq!(config.pet.resolved_mode(), CompanionMode::Badge);

        config.pet.set_companion_mode(CompanionMode::Hidden);
        assert_eq!(config.pet.mode, "hidden");
        assert!(!config.pet.enabled);
        assert_eq!(config.pet.resolved_mode(), CompanionMode::Hidden);

        // 旧配置仅写 enabled = false、未显式写 mode 时，仍按隐藏处理。
        let legacy_off = load_document("[pet]\nenabled = false\n").expect("legacy off");
        assert_eq!(legacy_off.pet.resolved_mode(), CompanionMode::Hidden);

        // 显式写 mode = "badge" 时优先按极简徽章运行。
        let badge = load_document("[pet]\nmode = \"badge\"\n").expect("badge mode");
        assert_eq!(badge.pet.resolved_mode(), CompanionMode::Badge);

        // 非法 mode 必须被 validate 拒绝。
        let err =
            load_document("[pet]\nmode = \"floating\"\n").expect_err("invalid pet.mode must fail");
        assert!(matches!(
            err,
            ConfigError::OutOfRange {
                field: "pet.mode",
                ..
            }
        ));
    }

    #[cfg(unix)]
    #[test]
    fn monitor_qualified_positions_roundtrip_and_clear_cleanly() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "[widget]\npos_x = 1\npos_y = 2\nhand = \"keep\"\n\n[pet.positions.main]\nx = 5\ny = 6\nhair = \"blue\"\n",
        )
        .unwrap();

        save_widget_position_on_monitor(&path, Some("DP-2"), 120, 45).unwrap();
        let cfg = Config::load_from_path_with_env(&path, |_| None).unwrap();
        assert_eq!(cfg.widget.monitor.as_deref(), Some("DP-2"));
        assert_eq!((cfg.widget.pos_x, cfg.widget.pos_y), (120, 45));
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        save_pet_position_on_monitor(&path, "main", Some("DP-2"), -15, 220).unwrap();
        let cfg = Config::load_from_path_with_env(&path, |_| None).unwrap();
        assert_eq!(cfg.pet.positions["main"].monitor.as_deref(), Some("DP-2"));
        assert_eq!(
            (cfg.pet.positions["main"].x, cfg.pet.positions["main"].y),
            (-15, 220)
        );
        let doc: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc["widget"]["hand"].as_str(), Some("keep"));
        assert_eq!(
            doc["pet"]["positions"]["main"]["hair"].as_str(),
            Some("blue")
        );

        // 旧接口写回时清掉 monitor，避免旧全局坐标被误读成局部坐标。
        save_widget_position(&path, 30, 40).unwrap();
        save_pet_position(&path, "main", 50, 60).unwrap();
        let cfg = Config::load_from_path_with_env(&path, |_| None).unwrap();
        assert_eq!(cfg.widget.monitor, None);
        assert_eq!(cfg.pet.positions["main"].monitor, None);
        assert_eq!(cfg.widget.pos_x, 30);
        let doc2: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc2["widget"]["hand"].as_str(), Some("keep"));
        assert_eq!(
            doc2["pet"]["positions"]["main"]["hair"].as_str(),
            Some("blue")
        );
        assert!(doc2["widget"].get("monitor").is_none());
        assert!(doc2["pet"]["positions"]["main"].get("monitor").is_none());

        for bad in ["", " DP-1", "DP-1 ", "DP\n1"] {
            assert!(save_widget_position_on_monitor(&path, Some(bad), 1, 2).is_err());
            assert!(save_pet_position_on_monitor(&path, "main", Some(bad), 1, 2).is_err());
            let toml = format!("[widget]\nmonitor = {bad:?}\npos_x = 1\npos_y = 2\n");
            assert_out_of_range(&toml, "widget.monitor");
        }
        let long_key = "x".repeat(129);
        assert!(save_pet_position_on_monitor(&path, "main", Some(&long_key), 1, 2).is_err());
        let _ = fs::remove_file(path.parent().unwrap());
    }

    /// 旧配置没有 `[pet.quota]` 与 `lines_file` 时补齐默认值，原有的余额开关与 Magpie 地址原样保留。
    #[test]
    fn quota_settings_default_to_magpie_with_low_thresholds() {
        let config = load_document(
            "[pet]\nbalance_enabled = false\nmagpie_url = \"http://127.0.0.1:3425\"\n",
        )
        .expect("legacy config without quota settings");
        assert_eq!(config.pet.quota, QuotaSettings::default());
        assert_eq!(config.pet.quota.source, "magpie");
        assert!(config.pet.quota.display.is_empty());
        assert!(config.pet.quota.watch.is_empty());
        assert_eq!(config.pet.quota.thresholds, vec![20, 5]);
        assert!(config.pet.quota.any_empty);
        assert!(config.pet.quota.all_empty);
        assert!(!config.pet.quota.full);
        assert!(!config.pet.balance_enabled);
        assert_eq!(config.pet.magpie_url, "http://127.0.0.1:3425");
        assert!(config.pet.lines_file.is_empty());
    }

    /// 默认配置文档把 `[pet.quota]` 与 `lines_file` 一起落盘，设置页读到的就是运行时的默认值。
    #[test]
    fn the_default_config_document_documents_the_quota_table() {
        let path = temp_file();
        let config = Config::load_from_path_with_env(&path, |_| None).expect("load default config");
        let written = fs::read_to_string(&path).expect("default config file exists");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
        assert_eq!(config.pet.quota, QuotaSettings::default());
        assert!(written.contains("lines_file = \"\""), "{written}");
        assert!(written.contains("[pet.quota]"), "{written}");
        assert!(written.contains("thresholds = [20, 5]"), "{written}");
        // 写下去的内容必须能被读回同一份配置。
        let reparsed: Config = toml::from_str(&written).expect("round-trip default document");
        assert_eq!(reparsed.pet.quota, QuotaSettings::default());
    }

    /// 只写 `[pet.quota]` 的一部分时，其余字段仍取默认值，不会被整体覆盖成零值。
    #[test]
    fn a_partial_quota_table_keeps_the_other_defaults() {
        let config = load_document(
            "[pet.quota]\nsource = \"usagebar\"\ndisplay = \"magpie/claude/session\"\nwatch = [\"@display\"]\nthresholds = []\nfull = true\n",
        )
        .expect("load partial quota settings");
        assert_eq!(config.pet.quota.source, "usagebar");
        assert_eq!(config.pet.quota.display, "magpie/claude/session");
        assert_eq!(config.pet.quota.watch, vec!["@display".to_owned()]);
        assert!(
            config.pet.quota.thresholds.is_empty(),
            "an empty threshold list disables low-balance alerts"
        );
        assert!(
            config.pet.quota.any_empty,
            "unset booleans keep the default"
        );
        assert!(config.pet.quota.all_empty);
        assert!(config.pet.quota.full);
    }

    /// 全量保存会把额度设置与台词文件写回文件，重新加载后完全一致，未知键仍然保留。
    #[test]
    fn save_full_roundtrips_quota_settings_and_lines_file() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(
            &path,
            "[pet]\nbalance_enabled = true\n\n[pet.quota]\nsource = \"magpie\"\n\n[future]\nflag = true\n",
        )
        .expect("write fixture config");

        let mut config =
            Config::load_from_path_with_env(&path, |_| None).expect("load fixture config");
        config.pet.quota = QuotaSettings {
            source: "usagebar".to_owned(),
            display: "magpie/claude/weekly".to_owned(),
            watch: vec![
                "magpie/claude/session".to_owned(),
                "magpie/codex/weekly".to_owned(),
            ],
            thresholds: vec![30, 10, 1],
            any_empty: false,
            all_empty: true,
            full: true,
        };
        config.pet.lines_file = "~/lines/pet.json".to_owned();
        config.save_full(&path).expect("save full config");

        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read saved config"))
                .expect("parse saved config");
        assert_eq!(
            document["pet"]["quota"]["source"].as_str(),
            Some("usagebar")
        );
        assert_eq!(
            document["pet"]["quota"]["display"].as_str(),
            Some("magpie/claude/weekly")
        );
        assert_eq!(
            document["pet"]["quota"]["thresholds"]
                .as_array()
                .map(|v| v.len()),
            Some(3)
        );
        assert_eq!(document["pet"]["quota"]["any_empty"].as_bool(), Some(false));
        assert_eq!(document["pet"]["quota"]["full"].as_bool(), Some(true));
        assert_eq!(
            document["pet"]["lines_file"].as_str(),
            Some("~/lines/pet.json")
        );
        assert_eq!(
            document["future"]["flag"].as_bool(),
            Some(true),
            "unknown sections survive a full save"
        );

        let reloaded =
            Config::load_from_path_with_env(&path, |_| None).expect("reload saved config");
        assert_eq!(
            reloaded.pet.quota,
            QuotaSettings {
                source: "usagebar".to_owned(),
                display: "magpie/claude/weekly".to_owned(),
                watch: vec![
                    "magpie/claude/session".to_owned(),
                    "magpie/codex/weekly".to_owned()
                ],
                thresholds: vec![30, 10, 1],
                any_empty: false,
                all_empty: true,
                full: true,
            }
        );
        assert_eq!(reloaded.pet.lines_file, "~/lines/pet.json");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn quota_settings_reject_unknown_sources_and_out_of_range_thresholds() {
        assert_out_of_range("[pet.quota]\nsource = \"openrouter\"\n", "pet.quota.source");
        assert_out_of_range("[pet.quota]\nsource = \"\"\n", "pet.quota.source");
        for bad in ["0", "100", "20, 0", "20, 100"] {
            let contents = format!("[pet.quota]\nthresholds = [{bad}]\n");
            assert_out_of_range(&contents, "pet.quota.thresholds");
        }
        // 边界值 1 与 99 都是合法档位。
        let config =
            load_document("[pet.quota]\nthresholds = [99, 1]\n").expect("boundary thresholds");
        assert_eq!(config.pet.quota.thresholds, vec![99, 1]);
    }

    #[test]
    fn watch_entries_must_be_unique_and_follow_display_alone() {
        for bad in [
            "[\"\"]",
            "[\"   \"]",
            "[\" a\"]",
            "[\"a\", \"a\"]",
            "[\"@display\", \"magpie/claude/session\"]",
            "[\"@display\", \"@display\"]",
        ] {
            assert_out_of_range(&format!("[pet.quota]\nwatch = {bad}\n"), "pet.quota.watch");
        }
        let follow =
            load_document("[pet.quota]\nwatch = [\"@display\"]\n").expect("follow display");
        assert_eq!(follow.pet.quota.watch, vec!["@display".to_owned()]);
        let explicit = load_document(
            "[pet.quota]\nwatch = [\"magpie/claude/session\", \"magpie/codex/weekly\"]\n",
        )
        .expect("explicit watch keys");
        assert_eq!(explicit.pet.quota.watch.len(), 2);
    }

    #[test]
    fn lines_file_must_be_absolute_and_expands_the_home_directory() {
        assert_out_of_range("[pet]\nlines_file = \"lines.json\"\n", "pet.lines_file");
        assert_out_of_range("[pet]\nlines_file = \"./lines.json\"\n", "pet.lines_file");

        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[pet]\nlines_file = \"~/lines/pet.json\"\n").expect("write config");
        let expanded = Config::load_from_path_with_env(&path, |key| match key {
            "HOME" => Some("/tmp/test-home".to_owned()),
            _ => None,
        })
        .expect("load config");
        assert_eq!(expanded.pet.lines_file, "/tmp/test-home/lines/pet.json");
        // HOME 不可用时保持字面量，避免悄悄变成相对于当前目录的路径。
        let literal = Config::load_from_path_with_env(&path, |_| None).expect("load config");
        assert_eq!(literal.pet.lines_file, "~/lines/pet.json");

        fs::write(
            &path,
            "[pet]\nlines_file = \"/etc/bot-glance/lines.json\"\n",
        )
        .expect("write config");
        let absolute = Config::load_from_path_with_env(&path, |_| None).expect("load config");
        assert_eq!(absolute.pet.lines_file, "/etc/bot-glance/lines.json");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }
}

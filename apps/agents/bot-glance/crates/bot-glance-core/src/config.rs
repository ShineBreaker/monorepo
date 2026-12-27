use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use url::Url;

/// 界面语言的默认值，保持现有中文行为。
const DEFAULT_LANGUAGE: &str = "zh-CN";

const DEFAULT_CONFIG: &str = r#"[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5

[main_window]
width = 1100
height = 760
opacity = 0.90
blur = true
blur_radius = 20
inject_transparent_css = true
open_on_startup = false
idle_destroy_enabled = true
idle_destroy_secs = 600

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
selected = "" # optional pet id to show; empty shows all desktop pets
assets_dir = "" # optional directory containing config.jsonc and webm/
layer = "overlay" # "overlay" or "top"
default_cwd = "" # optional working directory for new pet sessions (supports ~)
auto_new_session_secs = 3600 # idle seconds before a pet session is rotated
ds_bot_enabled = false # bind the pet to a DS-Bot bot when the plugin is installed
ds_bot_id = "" # bot id or name to bind; empty keeps the native session flow
ds_bot_endpoint = "" # DS-Bot API base URL; empty auto-discovers from $DSH_HOME/bot/api-endpoint.json
ds_bot_token = "" # DS-Bot Bearer token; empty reads the DS_BOT_API_TOKEN environment variable

[theme]
palette = "dsh" # dsh, onedark, nord, solarized-dark, solarized-light, gruvbox-dark, gruvbox-light, github, default-dark, default-light, custom
variant = "base24" # "base24" or "base16"; base24 adds two darker backgrounds and bright accent variants
custom_colors = "" # 16 or 24 CSS colors as a JSON array string; used when palette = "custom"

[ui]
language = "zh-CN"   # "zh-CN", "en", or "auto" (follow system locale)
"#;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub dsh: DshConfig,
    pub main_window: MainWindowConfig,
    pub widget: WidgetConfig,
    pub pet: PetConfig,
    #[serde(default)]
    pub theme: ThemeConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub backends: BackendsConfig,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct DshConfig {
    /// DSH Web 服务基址；加载后保证是 HTTP(S) 且以 `/` 结尾。
    pub url: Url,
    pub home: PathBuf,
    pub retry_max_attempts: usize,
    pub retry_step_secs: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct MainWindowConfig {
    pub width: i32,
    pub height: i32,
    pub opacity: f64,
    pub blur: bool,
    pub blur_radius: u32,
    pub inject_transparent_css: bool,
    pub open_on_startup: bool,
    pub idle_destroy_enabled: bool,
    pub idle_destroy_secs: u64,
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
    /// 只显示指定 id 的桌宠；留空显示所有 `display` 为 desktop/both 的已配置宠物。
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
    /// `[pet.positions.<id>]`：body 画布左上角相对主输出的逻辑像素。
    pub positions: BTreeMap<String, PetPosition>,
}

/// 单个桌宠实例的持久化位置（body 画布左上角逻辑像素）。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PetPosition {
    pub x: i32,
    pub y: i32,
}

/// 由 DSH 设置插件注入主界面的配色方案；palette 为预设名，variant 为 base16/base24，
/// custom_colors 为 16 或 24 色 JSON 数组串。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub palette: String,
    pub variant: String,
    pub custom_colors: String,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            palette: "dsh".to_owned(),
            variant: "base24".to_owned(),
            custom_colors: String::new(),
        }
    }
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
            language: DEFAULT_LANGUAGE.to_owned(),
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
    pub dsh: DshBackendConfig,
}

/// Alma 本地服务连接配置；`url` 仅允许 loopback `http://` 并规范化为带尾斜杠的基址。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct AlmaBackendConfig {
    pub enabled: bool,
    pub url: String,
}

impl Default for AlmaBackendConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: "http://127.0.0.1:23001/".to_owned(),
        }
    }
}

/// DSH 后端总开关；DSH 连接细节仍由既有 `[dsh]` 节承载。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct DshBackendConfig {
    pub enabled: bool,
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
        }
    }
}

impl Default for MainWindowConfig {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 760,
            opacity: 0.90,
            blur: true,
            blur_radius: 20,
            inject_transparent_css: true,
            open_on_startup: false,
            idle_destroy_enabled: true,
            idle_destroy_secs: 600,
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
            icon_path: String::new(),
            done_toast_secs: 6,
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    /// 既没有可用的 `XDG_CONFIG_HOME` 也没有可用的 `HOME`，配置无处安放。
    NoConfigDir(crate::auth::AuthError),
    Parse(toml::de::Error),
    Serialize(toml::ser::Error),
    InvalidDocument(&'static str),
    InvalidUrl(crate::auth::AuthError),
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

    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        Self::load_from_path_with_env(path, |key| env::var(key).ok())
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
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent)?;
                    }
                }
                fs::write(path, DEFAULT_CONFIG)?;
                DEFAULT_CONFIG.to_owned()
            }
            Err(error) => return Err(error.into()),
        };

        // 环境变量优先于文件：先把覆盖值写回原始文档，再反序列化，
        // 这样文件里写坏的 `url` 不会在 env 生效之前就让加载失败。
        let mut document: toml::Value = toml::from_str(&contents)?;
        if let Some(url) = env_value("DSH_URL") {
            let base = crate::auth::parse_base_url(&url).map_err(ConfigError::InvalidUrl)?;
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
            home_directory,
        )
        .to_string_lossy()
        .into_owned();
        Ok(config)
    }

    fn apply_environment<F>(&mut self, env_value: &mut F) -> Result<(), ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        if let Some(url) = env_value("DSH_URL") {
            self.dsh.url = crate::auth::parse_base_url(&url).map_err(ConfigError::InvalidUrl)?;
        }
        if let Some(home) = env_value("DSH_HOME").filter(|home| !home.trim().is_empty()) {
            self.dsh.home = PathBuf::from(home);
        }
        // 文件里的值与环境变量在这里一并定型，之后各处拿到的都是可直接拼接的基址。
        self.dsh.url =
            crate::auth::parse_base_url(self.dsh.url.as_str()).map_err(ConfigError::InvalidUrl)?;
        self.backends.alma.url = normalize_alma_url(&self.backends.alma.url)?;
        Ok(())
    }

    /// 全量保存配置到 `path`：保留文档中已有的未知表/键（以及运行时写回的 `[pet.positions]`），
    /// 已知节/字段按当前 `Config` 更新；写入走 0600 独占临时文件 + 原子 rename。
    pub fn save_full(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let mut config = self.clone();
        config.backends.alma.url = normalize_alma_url(&config.backends.alma.url)?;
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
    fn validate(&self) -> Result<(), ConfigError> {
        if self.dsh.home.as_os_str().is_empty() {
            return Err(ConfigError::OutOfRange {
                field: "dsh.home",
                message: "must not be empty".to_owned(),
            });
        }
        check_range("main_window.width", self.main_window.width, 320, 7680)?;
        check_range("main_window.height", self.main_window.height, 240, 4320)?;
        check_range("main_window.opacity", self.main_window.opacity, 0.0, 1.0)?;
        check_range(
            "main_window.blur_radius",
            self.main_window.blur_radius,
            0,
            128,
        )?;
        check_range(
            "main_window.idle_destroy_secs",
            self.main_window.idle_destroy_secs,
            1,
            86400,
        )?;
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
        if !self.pet.selected.is_empty() && !crate::pet::is_valid_pet_id(&self.pet.selected) {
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
        for (pet_id, position) in &self.pet.positions {
            if !crate::pet::is_valid_pet_id(pet_id) {
                return Err(ConfigError::OutOfRange {
                    field: "pet.positions",
                    message: format!("pet id {pet_id:?} is not a valid pet id"),
                });
            }
            check_range("pet.positions", position.x, -32768, 32768)?;
            check_range("pet.positions", position.y, -32768, 32768)?;
        }
        if !matches!(
            self.theme.palette.as_str(),
            "dsh"
                | "onedark"
                | "nord"
                | "solarized-dark"
                | "solarized-light"
                | "gruvbox-dark"
                | "gruvbox-light"
                | "github"
                | "default-dark"
                | "default-light"
                | "custom"
        ) {
            return Err(ConfigError::OutOfRange {
                field: "theme.palette",
                message: format!("{:?} is not a supported palette", self.theme.palette),
            });
        }
        if !matches!(self.theme.variant.as_str(), "base24" | "base16") {
            return Err(ConfigError::OutOfRange {
                field: "theme.variant",
                message: format!("{:?} is not \"base24\" or \"base16\"", self.theme.variant),
            });
        }
        // 颜色值交给浏览器解析（与主题注入的 CSS 消费方式一致），这里只约束数组结构为 16 或 24 项非空字符串。
        if !self.theme.custom_colors.is_empty() {
            let valid = serde_json::from_str::<Vec<String>>(&self.theme.custom_colors)
                .map(|colors| {
                    matches!(colors.len(), 16 | 24)
                        && colors.iter().all(|color| !color.trim().is_empty())
                })
                .unwrap_or(false);
            if !valid {
                return Err(ConfigError::OutOfRange {
                    field: "theme.custom_colors",
                    message: "must be empty or a JSON array of 16 or 24 CSS colors".to_owned(),
                });
            }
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
        if !matches!(self.backends.default_backend.as_str(), "" | "alma" | "dsh") {
            return Err(ConfigError::OutOfRange {
                field: "backends.default_backend",
                message: format!(
                    "{:?} is not \"\", \"alma\" or \"dsh\"",
                    self.backends.default_backend
                ),
            });
        }
        normalize_alma_url(&self.backends.alma.url)?;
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
    let trimmed = value.trim();
    let mut url = Url::parse(trimmed).map_err(|_| ConfigError::OutOfRange {
        field: "backends.alma.url",
        message: format!("{trimmed:?} is not a valid loopback http URL"),
    })?;
    let loopback = url
        .host_str()
        .is_some_and(|host| host == "127.0.0.1" || host == "localhost" || host == "[::1]");
    if url.scheme() != "http"
        || !loopback
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(ConfigError::OutOfRange {
            field: "backends.alma.url",
            message: format!(
                "{trimmed:?} must be a loopback http URL without credentials or query"
            ),
        });
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| ConfigError::OutOfRange {
                field: "backends.alma.url",
                message: format!("{trimmed:?} cannot be used as a base URL"),
            })?
            .push("");
    }
    Ok(url.to_string())
}

/// 应用配置目录（与凭据文件同一个目录）下的 `config.toml`。
pub fn config_path() -> Result<PathBuf, ConfigError> {
    crate::auth::config_dir()
        .map(|dir| dir.join("config.toml"))
        .map_err(ConfigError::NoConfigDir)
}

/// 启动早期只读解析 `[ui].language`：缺文件、解析失败、缺键或非法值都按 `"zh-CN"`；
/// 不创建默认文件，也不改写原文件。
pub fn read_language_setting(path: impl AsRef<Path>) -> String {
    let Ok(contents) = fs::read_to_string(path) else {
        return DEFAULT_LANGUAGE.to_owned();
    };
    let Ok(document) = toml::from_str::<toml::Value>(&contents) else {
        return DEFAULT_LANGUAGE.to_owned();
    };
    let language = document
        .get("ui")
        .and_then(toml::Value::as_table)
        .and_then(|ui| ui.get("language"))
        .and_then(toml::Value::as_str);
    match language {
        Some("zh-CN") => "zh-CN".to_owned(),
        Some("en") => "en".to_owned(),
        Some("auto") => "auto".to_owned(),
        _ => DEFAULT_LANGUAGE.to_owned(),
    }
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
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let contents = toml::to_string_pretty(document)?;
    write_atomically(path, contents.as_bytes())
}

pub fn save_widget_position(
    path: impl AsRef<Path>,
    pos_x: i32,
    pos_y: i32,
) -> Result<(), ConfigError> {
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
    widget.insert("pos_x".to_owned(), toml::Value::Integer(i64::from(pos_x)));
    widget.insert("pos_y".to_owned(), toml::Value::Integer(i64::from(pos_y)));
    write_document(path, &document)
}

fn validate_pet_position(pet_id: &str, x: i32, y: i32) -> Result<(), ConfigError> {
    if !crate::pet::is_valid_pet_id(pet_id) {
        return Err(ConfigError::OutOfRange {
            field: "pet.positions",
            message: format!("pet id {pet_id:?} is not a valid pet id"),
        });
    }
    check_range("pet.positions", x, -32768, 32768)?;
    check_range("pet.positions", y, -32768, 32768)?;
    Ok(())
}

/// 把某个桌宠的 body 位置写进 `[pet.positions.<id>]`，保留其它表/键/未知表。
pub fn save_pet_position(
    path: impl AsRef<Path>,
    pet_id: &str,
    x: i32,
    y: i32,
) -> Result<(), ConfigError> {
    validate_pet_position(pet_id, x, y)?;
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
    entry.insert("x".to_owned(), toml::Value::Integer(i64::from(x)));
    entry.insert("y".to_owned(), toml::Value::Integer(i64::from(y)));
    write_document(path, &document)
}

/// 移除某个桌宠的位置表项，保留 `[pet.positions]` 下的其它项与其它表/键。
/// 文件不存在时什么也不做。
pub fn clear_pet_position(path: impl AsRef<Path>, pet_id: &str) -> Result<(), ConfigError> {
    if !crate::pet::is_valid_pet_id(pet_id) {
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

/// 同目录下写 0600 的唯一临时文件再 rename 覆盖：读取方（以及目录监视器）看到的永远是完整文件。
fn write_atomically(path: &Path, contents: &[u8]) -> Result<(), ConfigError> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name().map_or("config.toml".to_owned(), |name| {
        name.to_string_lossy().into_owned()
    });
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = directory.join(format!(".{name}.{}.{nanos}.tmp", std::process::id()));

    let options = {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
    };
    let mut file = options.open(&temporary)?;
    let written = (|| -> io::Result<()> {
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, path));
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        clear_pet_position, read_language_setting, save_pet_position, save_widget_position,
        CompanionMode, Config, ConfigError,
    };
    use std::collections::HashMap;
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
        assert!(written.contains("# -1 aligns to the lower-right corner"));
        assert!(written.contains("[ui]\nlanguage = \"zh-CN\""));
        // 文件里的 URL 与运行时形态一致，设置页原样读出再写回也不会产生第二种保存形态。
        assert!(written.contains("url = \"http://127.0.0.1:3080/\""));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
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
            "[main_window]\nwidth = 320\nheight = 240\nopacity = 0.0\nblur_radius = 0\n\
             idle_destroy_secs = 1\n\n[widget]\nlayer = \"overlay\"\nsize = 8\nopacity = 0.0\n\
             long_press_ms = 50\ndone_toast_secs = 0\npos_x = -1\npos_y = -1\n\n[pet]\nlayer = \"top\"\n",
        )
        .expect("lower bounds are accepted");
        assert_eq!(lower.main_window.width, 320);
        assert_eq!(lower.main_window.height, 240);
        assert_eq!(lower.main_window.opacity, 0.0);
        assert_eq!(lower.main_window.blur_radius, 0);
        assert_eq!(lower.main_window.idle_destroy_secs, 1);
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
            "[main_window]\nwidth = 7680\nheight = 4320\nopacity = 1.0\nblur_radius = 128\n\
             idle_destroy_secs = 86400\n\n[widget]\nlayer = \"top\"\nsize = 256\nopacity = 1.0\n\
             long_press_ms = 2000\ndone_toast_secs = 60\npos_x = 32768\npos_y = 32768\n",
        )
        .expect("upper bounds are accepted");
        assert_eq!(upper.main_window.width, 7680);
        assert_eq!(upper.main_window.height, 4320);
        assert_eq!(upper.main_window.opacity, 1.0);
        assert_eq!(upper.main_window.blur_radius, 128);
        assert_eq!(upper.main_window.idle_destroy_secs, 86400);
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
            ("main_window.width", "[main_window]\nwidth = 319\n"),
            ("main_window.width", "[main_window]\nwidth = 7681\n"),
            ("main_window.height", "[main_window]\nheight = 239\n"),
            ("main_window.height", "[main_window]\nheight = 4321\n"),
            ("main_window.opacity", "[main_window]\nopacity = -0.01\n"),
            ("main_window.opacity", "[main_window]\nopacity = 1.01\n"),
            ("main_window.opacity", "[main_window]\nopacity = nan\n"),
            ("main_window.opacity", "[main_window]\nopacity = inf\n"),
            (
                "main_window.blur_radius",
                "[main_window]\nblur_radius = 129\n",
            ),
            (
                "main_window.idle_destroy_secs",
                "[main_window]\nidle_destroy_secs = 0\n",
            ),
            (
                "main_window.idle_destroy_secs",
                "[main_window]\nidle_destroy_secs = 86401\n",
            ),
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
            "[main_window]\nwidth = \"wide\"\n",
            "[main_window]\nblur_radius = -1\n",
            "[main_window]\nopacity = \"high\"\n",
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
        let error = load_document("[main_window]\nwidth = 100\n").expect_err("out of range");
        let message = error.to_string();
        assert!(message.contains("main_window.width"), "{message}");
        assert!(message.contains("320..=7680"), "{message}");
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
    fn theme_defaults_and_validates_palette_variant_and_custom_colors() {
        let default = load_document("").expect("default config");
        assert_eq!(default.theme.palette, "dsh");
        assert_eq!(default.theme.variant, "base24");
        assert_eq!(default.theme.custom_colors, "");

        for palette in [
            "dsh",
            "onedark",
            "nord",
            "solarized-dark",
            "solarized-light",
            "gruvbox-dark",
            "gruvbox-light",
            "github",
            "default-dark",
            "default-light",
            "custom",
        ] {
            let config = load_document(&format!("[theme]\npalette = {palette:?}\n"))
                .expect("supported palette");
            assert_eq!(config.theme.palette, palette);
        }
        assert_out_of_range("[theme]\npalette = \"dracula\"\n", "theme.palette");

        for variant in ["base24", "base16"] {
            let config = load_document(&format!("[theme]\nvariant = {variant:?}\n"))
                .expect("supported variant");
            assert_eq!(config.theme.variant, variant);
        }
        assert_out_of_range("[theme]\nvariant = \"base30\"\n", "theme.variant");

        for count in [16, 24] {
            let colors = serde_json::to_string(&(0..count).map(|_| "#000000").collect::<Vec<_>>())
                .expect("serialize colors");
            let config = load_document(&format!("[theme]\ncustom_colors = {colors:?}\n"))
                .expect("valid color count");
            assert_eq!(config.theme.custom_colors, colors);
        }
        let twenty = serde_json::to_string(&vec!["#000000"; 20]).expect("serialize colors");
        for invalid in ["not json", "[]", "[\"#000000\"]", twenty.as_str()] {
            assert_out_of_range(
                &format!("[theme]\ncustom_colors = {invalid:?}\n"),
                "theme.custom_colors",
            );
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
"#,
        )
        .expect("backends parse and normalize trailing slash");
        assert_eq!(config.backends.default_backend, "alma");
        assert_eq!(config.backends.default_bot_id, "helper");
        assert!(config.backends.alma.enabled);
        assert_eq!(config.backends.alma.url, "http://localhost:24001/");
        assert!(config.backends.dsh.enabled);

        for contents in [
            "[backends]\ndefault_backend = \"minimax\"\n",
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

[future]
flag = true
"#,
        )
        .expect("write fixture config");
        let mut config = Config::load_from_path_with_env(&path, |_| None).expect("load fixture");
        config.theme.palette = "nord".to_owned();
        config.backends.default_backend = "alma".to_owned();
        config.backends.alma.enabled = true;
        config.backends.alma.url = "http://127.0.0.1:23001".to_owned();
        config.backends.dsh.enabled = true;
        config.save_full(&path).expect("save full config");

        let document: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("read saved config"))
                .expect("parse saved config");
        assert_eq!(document["theme"]["palette"].as_str(), Some("nord"));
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
        assert_eq!(document["backends"]["dsh"]["enabled"].as_bool(), Some(true));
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
        assert_eq!(reloaded.theme.palette, "nord");
        assert_eq!(reloaded.backends.default_backend, "alma");
        assert_eq!(reloaded.backends.alma.url, "http://127.0.0.1:23001/");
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
}

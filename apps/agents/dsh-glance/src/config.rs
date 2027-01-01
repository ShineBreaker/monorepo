use serde::{Deserialize, Serialize};
use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use url::Url;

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
idle_destroy_enabled = true
idle_destroy_secs = 600

[theme]
palette = "dsh"
variant = "base24"
custom_colors = ""

[ui]
language = "zh-CN"
"#;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub dsh: DshConfig,
    pub main_window: MainWindowConfig,
    #[serde(default)]
    pub theme: ThemeConfig,
    #[serde(default)]
    pub ui: UiConfig,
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

impl Default for DshConfig {
    fn default() -> Self {
        Self {
            url: Url::parse("http://127.0.0.1:3080/").expect("default DSH URL is valid"),
            home: PathBuf::from("~/.dsh"),
            retry_max_attempts: crate::retry::MAX_RETRIES,
            retry_step_secs: crate::retry::RETRY_STEP_SECS,
        }
    }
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
    pub idle_destroy_enabled: bool,
    pub idle_destroy_secs: u64,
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
            idle_destroy_enabled: true,
            idle_destroy_secs: 600,
        }
    }
}

impl MainWindowConfig {
    pub fn opacity_alpha(&self) -> f64 {
        self.opacity.clamp(0.0, 1.0)
    }
}

/// 由 DSH 外观插件注入主界面的配色方案。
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

#[derive(Debug)]
pub enum ConfigError {
    NoConfigDir,
    Io(io::Error),
    Toml(toml::de::Error),
    Serialize(toml::ser::Error),
    InvalidDocument(String),
    InvalidUrl(crate::auth::AuthError),
    OutOfRange {
        field: &'static str,
        message: String,
    },
    UnsupportedRetrySettings {
        max_attempts: usize,
        step_secs: u64,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConfigDir => formatter.write_str("no usable configuration directory"),
            Self::Io(error) => write!(formatter, "configuration I/O failed: {error}"),
            Self::Toml(error) => write!(formatter, "invalid config.toml: {error}"),
            Self::Serialize(error) => write!(formatter, "cannot serialize config.toml: {error}"),
            Self::InvalidDocument(message) => {
                write!(formatter, "invalid config document: {message}")
            }
            Self::InvalidUrl(error) => write!(formatter, "invalid DSH URL: {error}"),
            Self::OutOfRange { field, message } => write!(formatter, "{field}: {message}"),
            Self::UnsupportedRetrySettings {
                max_attempts,
                step_secs,
            } => write!(
                formatter,
                "dsh.retry_max_attempts/retry_step_secs must stay {max_attempts}/{step_secs} (5/5)"
            ),
        }
    }
}

impl Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        Self::Toml(error)
    }
}

impl From<toml::ser::Error> for ConfigError {
    fn from(error: toml::ser::Error) -> Self {
        Self::Serialize(error)
    }
}

impl From<crate::auth::AuthError> for ConfigError {
    fn from(_error: crate::auth::AuthError) -> Self {
        Self::NoConfigDir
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
        let mut document: toml::Value = toml::from_str(&contents)?;
        if let Some(url) = env_value("DSH_URL") {
            let base = crate::auth::parse_base_url(&url).map_err(ConfigError::InvalidUrl)?;
            let root = document.as_table_mut().ok_or_else(|| {
                ConfigError::InvalidDocument("top level must be a table".to_owned())
            })?;
            let dsh = root
                .entry("dsh")
                .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
            dsh.as_table_mut()
                .ok_or_else(|| ConfigError::InvalidDocument("dsh must be a table".to_owned()))?
                .insert("url".to_owned(), toml::Value::String(base.to_string()));
        }
        let mut config: Self = document.try_into()?;
        config.apply_environment(&mut env_value)?;
        config.validate_retry_settings()?;
        config.validate()?;
        let home_directory = env_value("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        config.dsh.home = expand_home(config.dsh.home.clone(), home_directory);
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
        self.dsh.url =
            crate::auth::parse_base_url(self.dsh.url.as_str()).map_err(ConfigError::InvalidUrl)?;
        Ok(())
    }

    pub fn save_full(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        self.validate()?;
        write_document(path.as_ref(), &toml::to_string_pretty(self)?)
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
        Ok(())
    }
}

fn check_range<T>(field: &'static str, value: T, min: T, max: T) -> Result<(), ConfigError>
where
    T: PartialOrd + fmt::Display + Copy,
{
    if !(min..=max).contains(&value) {
        return Err(ConfigError::OutOfRange {
            field,
            message: format!("{value} is outside {min}..={max}"),
        });
    }
    Ok(())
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

pub fn config_path() -> Result<PathBuf, ConfigError> {
    crate::auth::config_dir()
        .map(|dir| dir.join("config.toml"))
        .map_err(|_| ConfigError::NoConfigDir)
}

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

fn write_document(path: &Path, contents: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_validation_cover_main_window_and_theme() {
        let config = Config::default();
        assert_eq!(config.dsh.retry_max_attempts, crate::retry::MAX_RETRIES);
        assert_eq!(config.main_window.idle_destroy_secs, 600);
        assert_eq!(config.theme.palette, "dsh");
        assert_eq!(config.ui.language, "zh-CN");
        assert!(config.validate().is_ok());
        assert!(check_range("main_window.opacity", f64::NAN, 0.0, 1.0).is_err());
    }
}

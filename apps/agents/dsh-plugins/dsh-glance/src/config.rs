use serde::{Deserialize, Serialize};
use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use url::Url;

const DEFAULT_CONFIG: &str = r#"[dsh]
url = "http://127.0.0.1:3080"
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
enabled = true
layer = "top" # "top" or "overlay"
size = 52
opacity = 0.92
long_press_ms = 280
pos_x = -1 # -1 aligns to the lower-right corner on first launch
pos_y = -1
icon_path = ""
done_toast_secs = 6
"#;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub dsh: DshConfig,
    pub main_window: MainWindowConfig,
    pub widget: WidgetConfig,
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
    pub enabled: bool,
    pub layer: String,
    pub size: i32,
    pub opacity: f64,
    pub long_press_ms: u64,
    pub pos_x: i32,
    pub pos_y: i32,
    pub icon_path: String,
    pub done_toast_secs: u64,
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

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            enabled: true,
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
            Self::InvalidDocument(_) | Self::UnsupportedRetrySettings { .. } => None,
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
        mut env_value: F,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let path = path.as_ref();
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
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
        // 空值或相对的 HOME 展开不了 `~`，保持字面量好过悄悄变成相对于当前目录的路径。
        let home_directory = env_value("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        config.dsh.home = expand_home(config.dsh.home.clone(), home_directory.clone());
        config.widget.icon_path = expand_home(
            PathBuf::from(config.widget.icon_path.clone()),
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
        Ok(())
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
}

/// 应用配置目录（与凭据文件同一个目录）下的 `config.toml`。
pub fn config_path() -> Result<PathBuf, ConfigError> {
    crate::auth::config_dir()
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

pub fn save_widget_position(
    path: impl AsRef<Path>,
    pos_x: i32,
    pos_y: i32,
) -> Result<(), ConfigError> {
    let path = path.as_ref();
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_CONFIG.to_owned(),
        Err(error) => return Err(error.into()),
    };
    let mut document: toml::Value = toml::from_str(&contents)?;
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

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, toml::to_string_pretty(&document)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{save_widget_position, Config};
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("dsh-glance-config-{}-{id}", std::process::id()))
            .join("config.toml")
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
        assert!(fs::read_to_string(&path)
            .expect("default config file exists")
            .contains("# -1 aligns to the lower-right corner"));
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
}

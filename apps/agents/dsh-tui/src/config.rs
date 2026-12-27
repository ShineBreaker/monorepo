//! `dsh-tui` 启动时只读解析 `config.toml`：只保留 `[dsh]`、`[pet]` 中 DS-Bot 字段与 `[ui].language`。
//!
//! 本模块永不创建目录、写入默认配置或改写用户文件；文件缺失由调用方回退到环境变量。

use serde::Deserialize;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use url::Url;

/// 界面语言的默认值，保持现有中文行为。
const DEFAULT_LANGUAGE: &str = "zh-CN";

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub dsh: DshConfig,
    pub pet: PetConfig,
    pub ui: UiConfig,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct DshConfig {
    /// DSH Web 服务基址；加载后保证是 HTTP(S) 且以 `/` 结尾。
    pub url: Url,
    pub home: PathBuf,
    pub retry_max_attempts: usize,
    pub retry_step_secs: u64,
}

/// 仅保留 TUI 关心的 DS-Bot 绑定字段；桌宠/徽章等图形字段不再属于本应用。
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PetConfig {
    /// DS-Bot 插件是否绑定到某个 bot；TUI 读取 `ds_bot_id` 作为默认 bot。
    pub ds_bot_enabled: bool,
    /// 绑定的 bot id 或名字；留空表示不指定默认 bot。
    pub ds_bot_id: String,
    /// DS-Bot API 基址；留空时从候选 DSH home 的 `bot/api-endpoint.json` 自动发现。
    pub ds_bot_endpoint: String,
    /// DS-Bot API Bearer token；留空时读 `DS_BOT_API_TOKEN` 环境变量。
    pub ds_bot_token: String,
}

/// 界面语言配置：`language` 仅接受 `"zh-CN"`、`"en"` 或 `"auto"`；重启生效。
#[derive(Clone, Debug, Deserialize, PartialEq)]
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

impl Default for DshConfig {
    fn default() -> Self {
        Self {
            url: Url::parse("http://127.0.0.1:3080/").expect("the default DSH URL is valid"),
            home: PathBuf::from("~/.dsh"),
            retry_max_attempts: crate::retry::MAX_RETRIES,
            retry_step_secs: crate::retry::RETRY_STEP_SECS,
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    /// 既没有可用的 `XDG_CONFIG_HOME` 也没有可用的 `HOME`，配置无处安放。
    NoConfigDir(crate::auth::AuthError),
    Parse(toml::de::Error),
    InvalidDocument(&'static str),
    InvalidUrl(crate::auth::AuthError),
    UnsupportedRetrySettings {
        max_attempts: usize,
        step_secs: u64,
    },
    /// 字段取值越界或不在允许集合内。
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
            Self::InvalidDocument(message) => {
                write!(formatter, "invalid configuration document: {message}")
            }
            Self::InvalidUrl(error) => write!(formatter, "dsh.url is invalid: {error}"),
            Self::UnsupportedRetrySettings {
                max_attempts,
                step_secs,
            } => write!(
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

impl Config {
    /// 只读加载：文件缺失时返回 `ConfigError::Io(NotFound)`，绝不创建目录或写入默认配置。
    pub fn load_existing_from_path_with_env<F>(
        path: impl AsRef<Path>,
        env_value: F,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::load_existing_from_path_with_env_impl(path.as_ref(), env_value)
    }

    fn load_existing_from_path_with_env_impl<F>(
        path: &Path,
        mut env_value: F,
    ) -> Result<Self, ConfigError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let contents = fs::read_to_string(path)?;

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

    /// 统一校验各字段的范围与取值；越界直接报错，不 clamp。
    fn validate(&self) -> Result<(), ConfigError> {
        if self.dsh.home.as_os_str().is_empty() {
            return Err(ConfigError::OutOfRange {
                field: "dsh.home",
                message: "must not be empty".to_owned(),
            });
        }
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

#[cfg(test)]
mod tests {
    use super::{read_language_setting, Config, ConfigError};
    use std::collections::HashMap;
    use std::error::Error;
    use std::fs;
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("dsh-tui-config-{}-{id}", std::process::id()))
            .join("config.toml")
    }

    fn load_document(contents: &str) -> Result<Config, ConfigError> {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, contents).expect("write fixture config");
        let result = Config::load_existing_from_path_with_env(&path, |_| None);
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
    fn read_only_load_returns_not_found_without_creating_directory_or_file() {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "dsh-tui-config-readonly-{}-{id}",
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
            "DSH_URL" => Some("https://example.test".to_owned()),
            "DSH_HOME" => Some("/tmp/readonly-dsh".to_owned()),
            _ => None,
        })
        .expect("load existing config");
        assert_eq!(config.dsh.url.as_str(), "https://example.test/");
        assert_eq!(config.dsh.home, PathBuf::from("/tmp/readonly-dsh"));
        assert_eq!(config.ui.language, "zh-CN");
        assert_eq!(
            fs::read_to_string(&path).expect("read config"),
            "[pet]\nds_bot_enabled = false\n"
        );
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn defaults_apply_when_existing_file_omits_sections() {
        let config = load_document("# empty config\n").expect("load minimal config");
        assert_eq!(config.dsh.url.as_str(), "http://127.0.0.1:3080/");
        assert_eq!(config.dsh.home, PathBuf::from("~/.dsh"));
        assert_eq!(config.ui.language, "zh-CN");
        assert!(!config.pet.ds_bot_enabled);
        assert!(config.pet.ds_bot_endpoint.is_empty());
    }

    #[test]
    fn dsh_home_defaults_to_user_dsh_directory() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[pet]\n").expect("write fixture config");
        let config = Config::load_existing_from_path_with_env(&path, |key| match key {
            "HOME" => Some("/tmp/test-home".to_owned()),
            _ => None,
        })
        .expect("load config");

        assert_eq!(config.dsh.home, PathBuf::from("/tmp/test-home/.dsh"));
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn a_literal_home_is_not_expanded_against_an_unusable_home_variable() {
        for home in [Some(String::new()), Some("relative".to_owned()), None] {
            let path = temp_file();
            fs::create_dir_all(path.parent().expect("temporary config parent"))
                .expect("create temporary config directory");
            fs::write(&path, "[pet]\n").expect("write fixture config");
            let config = Config::load_existing_from_path_with_env(&path, |key| match key {
                "HOME" => home.clone(),
                _ => None,
            })
            .expect("load config");
            assert_eq!(config.dsh.home, PathBuf::from("~/.dsh"), "{home:?}");
            fs::remove_dir_all(path.parent().expect("temporary config parent"))
                .expect("remove temporary config");
        }
    }

    #[test]
    fn ds_bot_fields_parse_from_pet_section() {
        let config = load_document(
            r#"
[pet]
ds_bot_enabled = true
ds_bot_id = "  ruishu  "
ds_bot_endpoint = "http://127.0.0.1:17830"
ds_bot_token = "config-token"
[ui]
language = "en"
"#,
        )
        .expect("load DS-Bot fields");
        assert!(config.pet.ds_bot_enabled);
        assert_eq!(config.pet.ds_bot_id, "  ruishu  ");
        assert_eq!(config.pet.ds_bot_endpoint, "http://127.0.0.1:17830");
        assert_eq!(config.pet.ds_bot_token, "config-token");
        assert_eq!(config.ui.language, "en");
    }

    #[test]
    fn dsh_url_from_the_file_gets_a_trailing_slash() {
        let config =
            load_document("[dsh]\nurl = \"http://10.0.0.7:8080/ui\"\n").expect("load config");
        assert_eq!(config.dsh.url.as_str(), "http://10.0.0.7:8080/ui/");
    }

    #[test]
    fn environment_url_wins_over_an_invalid_file_url() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary config parent"))
            .expect("create temporary config directory");
        fs::write(&path, "[dsh]\nurl = \"not a url\"\n").expect("write fixture config");
        let values = HashMap::from([("DSH_URL".to_owned(), "http://127.0.0.1:3080".to_owned())]);

        let config =
            Config::load_existing_from_path_with_env(&path, |key| values.get(key).cloned())
                .expect("the environment variable must win before the file URL is parsed");

        assert_eq!(config.dsh.url.as_str(), "http://127.0.0.1:3080/");
        fs::remove_dir_all(path.parent().expect("temporary config parent"))
            .expect("remove temporary config");
    }

    #[test]
    fn an_invalid_file_url_without_an_override_is_reported() {
        let result = load_document("[dsh]\nurl = \"not a url\"\n");
        assert!(
            matches!(result, Err(super::ConfigError::Parse(_))),
            "{result:?}"
        );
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
            fs::write(&path, "[dsh]\n").expect("write fixture config");
            let result = Config::load_existing_from_path_with_env(&path, |key| match key {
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
    fn out_of_range_values_are_rejected_with_the_field_name() {
        assert_out_of_range("[dsh]\nhome = \"\"\n", "dsh.home");
        assert_out_of_range(
            "[pet]\nds_bot_endpoint = \"http://example.com:17830\"\n",
            "pet.ds_bot_endpoint",
        );
        assert_out_of_range(
            "[pet]\nds_bot_endpoint = \"https://127.0.0.1:17830\"\n",
            "pet.ds_bot_endpoint",
        );
        assert_out_of_range("[ui]\nlanguage = \"fr\"\n", "ui.language");
    }

    #[test]
    fn wrong_value_types_are_rejected_while_parsing() {
        let result = load_document("[ui]\nlanguage = 1\n");
        assert!(matches!(result, Err(ConfigError::Parse(_))), "{result:?}");
        let result = load_document("[pet]\nds_bot_enabled = \"yes\"\n");
        assert!(matches!(result, Err(ConfigError::Parse(_))), "{result:?}");
    }

    #[test]
    fn out_of_range_errors_name_the_field_and_have_no_source() {
        let error = load_document("[ui]\nlanguage = \"fr\"\n").expect_err("out of range");
        assert_eq!(
            error.to_string(),
            "invalid ui.language: \"fr\" is not \"zh-CN\", \"en\" or \"auto\""
        );
        assert!(error.source().is_none());
    }

    #[test]
    fn retry_settings_stay_fixed() {
        for contents in [
            "[dsh]\nretry_max_attempts = 3\n",
            "[dsh]\nretry_step_secs = 1\n",
        ] {
            let error = load_document(contents).expect_err("retry settings are fixed");
            assert!(
                matches!(error, ConfigError::UnsupportedRetrySettings { .. }),
                "{contents}: {error:?}"
            );
        }
    }

    #[test]
    fn ui_language_defaults_to_zh_cn_and_validates_allowed_values() {
        let config = load_document("[pet]\n").expect("default language");
        assert_eq!(config.ui.language, "zh-CN");
        for language in ["zh-CN", "en", "auto"] {
            let config =
                load_document(&format!("[ui]\nlanguage = \"{language}\"\n")).expect(language);
            assert_eq!(config.ui.language, language);
        }
    }

    #[test]
    fn read_language_setting_is_side_effect_free_and_defaults_to_zh_cn() {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("dsh-tui-lang-{}-{id}", std::process::id()));
        let missing = root.join("config.toml");
        assert_eq!(read_language_setting(&missing), "zh-CN");
        assert!(!root.exists());

        fs::create_dir_all(&root).expect("create temp root");
        for (contents, expected) in [
            ("[ui]\nlanguage = \"en\"\n", "en"),
            ("[ui]\nlanguage = \"auto\"\n", "auto"),
            ("[ui]\nlanguage = \"fr\"\n", "zh-CN"),
            ("[ui\n", "zh-CN"),
            ("", "zh-CN"),
        ] {
            let path = root.join("config.toml");
            let mut file = fs::File::create(&path).expect("create config");
            file.write_all(contents.as_bytes()).expect("write config");
            assert_eq!(read_language_setting(&path), expected, "{contents}");
        }
        fs::remove_dir_all(&root).expect("remove temp root");
    }
}

//! TUI 启动配置：只读解析已有 `config.toml`，缺失时回退到环境变量与候选 home。

use super::error::{ConfigProblem, UiError};
use crate::config::{Config, ConfigError};
use crate::ds_bot::{self, DsBotBindingError, DsBotEndpoint};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use url::Url;

/// TUI 启动时的只读配置快照；不实现 Debug，避免打印 token。
pub struct TuiRuntimeConfig {
    pub endpoint: Result<DsBotEndpoint, DsBotBindingError>,
    pub preferred_bot_id: String,
    pub dsh_base: Url,
    pub config_path: Option<PathBuf>,
    pub config_missing: bool,
}

struct RawConfig {
    endpoint: String,
    token: String,
    preferred_bot_id: String,
    dsh_home: PathBuf,
    dsh_url: Url,
    config_path: Option<PathBuf>,
    config_missing: bool,
    ds_bot_invalid: bool,
}

impl fmt::Debug for TuiRuntimeConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TuiRuntimeConfig")
            .field("endpoint", &self.endpoint.is_ok())
            .field("dsh_base", &self.dsh_base)
            .field("preferred_bot_id", &self.preferred_bot_id)
            .field("config_path", &self.config_path)
            .field("config_missing", &self.config_missing)
            .finish()
    }
}

/// 路径由 main 解析后传入；env 只使用注入闭包，不读进程环境。所有失败均为本地化错误。
pub fn resolve(
    config_path: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<TuiRuntimeConfig, UiError> {
    let Some(path) = config_path.filter(|path| !path.as_os_str().is_empty() && path.is_absolute())
    else {
        return Err(UiError::Config(ConfigProblem::NoDir));
    };
    let raw = match Config::load_existing_from_path_with_env(path, |key| env(key)) {
        Ok(config) => RawConfig {
            endpoint: config.pet.ds_bot_endpoint,
            token: config.pet.ds_bot_token,
            preferred_bot_id: config.pet.ds_bot_id.trim().to_owned(),
            dsh_home: config.dsh.home,
            dsh_url: config.dsh.url,
            config_path: Some(path.to_path_buf()),
            config_missing: false,
            ds_bot_invalid: false,
        },
        Err(ConfigError::Io(error)) if error.kind() == io::ErrorKind::NotFound => fallback_raw(env),
        Err(ConfigError::OutOfRange {
            field: "pet.ds_bot_endpoint",
            ..
        }) => {
            let mut raw = fallback_raw(env);
            raw.config_path = Some(path.to_path_buf());
            raw.config_missing = false;
            raw.ds_bot_invalid = true;
            raw
        }
        Err(ConfigError::Io(_)) => return Err(UiError::Config(ConfigProblem::Unreadable)),
        Err(ConfigError::NoConfigDir(_)) => return Err(UiError::Config(ConfigProblem::NoDir)),
        Err(_) => return Err(UiError::Config(ConfigProblem::Invalid)),
    };

    let env_dsh_home = env("DSH_HOME")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let env_home = env("HOME")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let env_home_path = env_home.as_deref().map(Path::new);
    let env_dsh_home_path = env_dsh_home.as_deref().map(Path::new);
    let homes = ds_bot::candidate_homes(&raw.dsh_home, env_dsh_home_path, env_home_path);
    let env_endpoint = env("DS_BOT_API_ENDPOINT");
    let env_token = env(ds_bot::TOKEN_ENV);
    // DS-Bot 绑定失败不再阻断整个 TUI：原生当前目录模式无需 DS-Bot，切到 Bot 模式时才提示。
    let endpoint = if raw.ds_bot_invalid {
        Err(DsBotBindingError::EndpointInvalid)
    } else {
        ds_bot::resolve_binding(
            &raw.endpoint,
            &raw.token,
            &homes,
            env_endpoint.as_deref(),
            env_token.as_deref(),
        )
    };

    Ok(TuiRuntimeConfig {
        endpoint,
        preferred_bot_id: raw.preferred_bot_id,
        dsh_base: raw.dsh_url,
        config_path: raw.config_path,
        config_missing: raw.config_missing,
    })
}

fn fallback_raw(env: &dyn Fn(&str) -> Option<String>) -> RawConfig {
    let env_dsh_home = env("DSH_HOME")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let env_home = env("HOME")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let home_directory = env_home
        .as_ref()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let dsh_home = match env_dsh_home {
        Some(home) => PathBuf::from(home),
        None => home_directory
            .map(|home| home.join(".dsh"))
            .unwrap_or_else(|| PathBuf::from("~/.dsh")),
    };
    RawConfig {
        endpoint: String::new(),
        token: String::new(),
        preferred_bot_id: String::new(),
        dsh_home,
        dsh_url: Url::parse("http://127.0.0.1:3080/").expect("the default DSH URL is valid"),
        config_path: None,
        config_missing: true,
        ds_bot_invalid: false,
    }
}

#[cfg(test)]
mod tests {
    use super::resolve;
    use crate::ds_bot::DsBotBindingError;
    use crate::i18n::Locale;
    use crate::tui::error::{ConfigProblem, SecretRedactor, UiError};
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new() -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "dsh-tui-runtime-config-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp root");
            Self { path }
        }

        fn config_path(&self) -> PathBuf {
            self.path.join("config.toml")
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let values: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |key: &str| values.get(key).cloned()
    }

    #[test]
    fn rejects_missing_empty_or_relative_config_paths() {
        let empty = env(&[]);
        for path in [
            None,
            Some(Path::new("")),
            Some(Path::new("relative/config.toml")),
        ] {
            let error = match resolve(path, &empty) {
                Ok(_) => panic!("expected NoDir for {path:?}"),
                Err(error) => error,
            };
            assert_eq!(error, UiError::Config(ConfigProblem::NoDir));
        }
    }

    #[test]
    fn missing_config_falls_back_to_environment_without_writing_files() {
        let root = TempRoot::new();
        let path = root.config_path();
        let lookup = env(&[
            ("DS_BOT_API_ENDPOINT", "http://127.0.0.1:17830/"),
            ("TOKEN_ENV_PLACEHOLDER", "ignored"),
            (crate::ds_bot::TOKEN_ENV, "env-token"),
        ]);
        let config = resolve(Some(&path), &lookup).expect("fallback resolves");
        assert!(config.config_missing);
        assert!(config.config_path.is_none());
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:17830"
        );
        assert_eq!(
            config.endpoint.as_ref().expect("binding").token,
            "env-token"
        );
        assert_eq!(config.preferred_bot_id, "");
        assert!(!path.exists(), "config.toml must not be created");
        assert_eq!(
            fs::read_dir(&root.path).expect("read root").count(),
            0,
            "fallback must not write any file"
        );
        assert!(format!("{:?}", config.endpoint).contains("***"));
        assert!(!format!("{:?}", config.endpoint).contains("env-token"));
    }

    #[test]
    fn missing_config_with_missing_parent_neither_creates_directory_nor_writes_file() {
        let root = TempRoot::new();
        let path = root.path.join("nested").join("config.toml");
        let lookup = env(&[
            ("DS_BOT_API_ENDPOINT", "http://127.0.0.1:17830"),
            (crate::ds_bot::TOKEN_ENV, "env-token"),
        ]);
        let config = resolve(Some(&path), &lookup).expect("fallback resolves");
        assert!(config.config_missing);
        assert!(!path.exists());
        assert!(
            !root.path.join("nested").exists(),
            "missing config parent must not be created"
        );
    }

    #[test]
    fn missing_config_uses_candidate_home_and_requires_token() {
        let root = TempRoot::new();
        let home = root.path.join("home");
        let dsh_home = root.path.join("dsh-home");
        fs::create_dir_all(dsh_home.join("bot")).expect("create bot dir");
        fs::write(
            dsh_home.join("bot").join("api-endpoint.json"),
            r#"{"baseUrl":"http://127.0.0.1:19000/"}"#,
        )
        .expect("write endpoint file");
        let home_text = home.to_string_lossy().into_owned();
        let dsh_home_text = dsh_home.to_string_lossy().into_owned();
        let lookup = env(&[
            ("HOME", home_text.as_str()),
            ("DSH_HOME", dsh_home_text.as_str()),
            (crate::ds_bot::TOKEN_ENV, "token-from-env"),
        ]);
        let config = resolve(Some(&root.config_path()), &lookup).expect("discover endpoint");
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:19000"
        );
        assert!(config.config_missing);

        let no_token = env(&[
            ("HOME", home_text.as_str()),
            ("DSH_HOME", dsh_home_text.as_str()),
        ]);
        let config =
            resolve(Some(&root.config_path()), &no_token).expect("native config still loads");
        assert_eq!(config.endpoint, Err(DsBotBindingError::TokenMissing));
        let no_endpoint = env(&[("HOME", home_text.as_str())]);
        let config =
            resolve(Some(&root.config_path()), &no_endpoint).expect("native config still loads");
        assert_eq!(config.endpoint, Err(DsBotBindingError::EndpointMissing));
    }

    #[test]
    fn loads_existing_config_and_respects_ds_bot_enabled_false() {
        let root = TempRoot::new();
        let path = root.config_path();
        fs::write(
            &path,
            r#"
[pet]
ds_bot_enabled = false
ds_bot_id = "  ruishu  "
ds_bot_endpoint = "http://127.0.0.1:17830"
ds_bot_token = "config-token"
[ui]
language = "zh-CN"
"#,
        )
        .expect("write config");
        let lookup = env(&[(crate::ds_bot::TOKEN_ENV, "env-token")]);
        let config = resolve(Some(&path), &lookup).expect("load existing");
        assert!(!config.config_missing);
        assert_eq!(config.config_path.as_deref(), Some(path.as_path()));
        assert_eq!(config.preferred_bot_id, "ruishu");
        assert_eq!(
            config.endpoint.as_ref().expect("binding").token,
            "config-token"
        );
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:17830"
        );
    }

    #[test]
    fn endpoint_and_token_priority_follows_config_then_env_then_home() {
        let root = TempRoot::new();
        let path = root.config_path();
        let dsh_home = root.path.join("dsh");
        fs::create_dir_all(dsh_home.join("bot")).expect("create bot dir");
        fs::write(
            dsh_home.join("bot").join("api-endpoint.json"),
            r#"{"baseUrl":"http://127.0.0.1:20000"}"#,
        )
        .expect("write endpoint");
        let dsh_text = dsh_home.to_string_lossy().into_owned();
        fs::write(
            &path,
            r#"
[dsh]
home = "~/.dsh"
[pet]
ds_bot_endpoint = "http://127.0.0.1:18000"
ds_bot_token = "config-token"
"#,
        )
        .expect("write config");
        let lookup = env(&[
            ("DSH_HOME", dsh_text.as_str()),
            ("DS_BOT_API_ENDPOINT", "http://127.0.0.1:18100"),
            (crate::ds_bot::TOKEN_ENV, "env-token"),
        ]);
        let config = resolve(Some(&path), &lookup).expect("config wins");
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:18000"
        );
        assert_eq!(
            config.endpoint.as_ref().expect("binding").token,
            "config-token"
        );

        fs::write(
            &path,
            r#"
[dsh]
home = "~/.dsh"
[pet]
ds_bot_enabled = true
"#,
        )
        .expect("rewrite config");
        let config = resolve(Some(&path), &lookup).expect("env endpoint and token");
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:18100"
        );
        assert_eq!(
            config.endpoint.as_ref().expect("binding").token,
            "env-token"
        );

        let lookup_home = env(&[
            ("DSH_HOME", dsh_text.as_str()),
            (crate::ds_bot::TOKEN_ENV, "env-token"),
        ]);
        let config = resolve(Some(&path), &lookup_home).expect("home endpoint");
        assert_eq!(
            config.endpoint.as_ref().expect("binding").base_url,
            "http://127.0.0.1:20000"
        );
    }

    #[test]
    fn invalid_endpoint_maps_to_binding_error_without_leaking_value() {
        let root = TempRoot::new();
        let path = root.config_path();
        fs::write(
            &path,
            r#"
[pet]
ds_bot_endpoint = "http://example.com:17830"
ds_bot_token = "secret-token-value"
"#,
        )
        .expect("write config");
        let config = resolve(Some(&path), &env(&[])).expect("config still loads");
        assert_eq!(config.endpoint, Err(DsBotBindingError::EndpointInvalid));
        let error = UiError::Binding(DsBotBindingError::EndpointInvalid);
        let rendered = format!(
            "{} {}",
            error.render_title(Locale::ZhCn),
            error.render_guidance(Locale::ZhCn).join(" ")
        );
        assert!(!rendered.contains("example.com"));
        assert!(!rendered.contains("secret-token-value"));
    }

    #[test]
    fn broken_toml_maps_to_config_invalid_without_leaking_token_lines() {
        let root = TempRoot::new();
        let path = root.config_path();
        fs::write(&path, "[pet\nsecret-token-value = \"ds_bot_token\"\n")
            .expect("write broken config");
        let error = resolve(Some(&path), &env(&[])).expect_err("broken toml");
        assert_eq!(error, UiError::Config(ConfigProblem::Invalid));
        let redactor = SecretRedactor::new(Some("secret-token-value".to_owned()));
        let rendered = format!(
            "{} {:?} {:?}",
            error.render_title(Locale::En),
            error.render_detail(Locale::En, &redactor),
            error.render_guidance(Locale::En)
        );
        assert!(!rendered.contains("secret-token-value"));
    }

    #[test]
    fn relative_home_is_not_expanded_to_process_directory() {
        let root = TempRoot::new();
        let path = root.config_path();
        let lookup = env(&[
            ("DS_BOT_API_ENDPOINT", "http://127.0.0.1:17830"),
            (crate::ds_bot::TOKEN_ENV, "token"),
        ]);
        let config = resolve(Some(&path), &lookup).expect("fallback");
        assert!(config.config_missing);
        let _ = root;
    }
}

//! 语言标识与解析：`Locale` 枚举、locale tag 归一化与进程语言解析。

use std::path::Path;

/// 受支持的语言。本轮只提供简体中文与英文，新增语言时在此登记。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Locale {
    ZhCn,
    En,
}

impl Locale {
    pub const SUPPORTED: [Locale; 2] = [Locale::ZhCn, Locale::En];
    pub const DEFAULT: Locale = Locale::ZhCn;

    /// 配置与语言目录使用的规范 id。
    pub fn id(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    /// 把 `zh_CN.UTF-8@euro`、`en-US` 这类 tag 归一化为受支持的语言；
    /// `C`、`POSIX` 与未知语言返回 `None`。
    pub fn parse_tag(tag: &str) -> Option<Self> {
        let normalized = tag.trim().to_ascii_lowercase().replace('_', "-");
        let without_suffix = normalized.split(['.', '@']).next()?;
        let primary = without_suffix.split('-').next()?;
        match primary {
            "zh" => Some(Self::ZhCn),
            "en" => Some(Self::En),
            _ => None,
        }
    }
}

/// 环境变量名：按方案覆盖配置里的界面语言。
const LANGUAGE_OVERRIDE_ENV: &str = "BOT_GLANCE_LANG";

/// 按优先级解析语言：`BOT_GLANCE_LANG` > `config.toml` 的 `[ui].language` > 系统 locale > `zh-CN`。
/// `configured` 由 [`read_language_setting`] 或 `Config::load` 归一化；只有精确值
/// `"auto"` 才读取系统 locale，非法值按缺失处理并回退 `zh-CN`。
pub fn resolve_locale(configured: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale {
    if let Some(value) = env_lookup(LANGUAGE_OVERRIDE_ENV).filter(|value| !value.trim().is_empty())
    {
        let tag = value.trim();
        if tag.eq_ignore_ascii_case("auto") {
            return system_locale(env_lookup);
        }
        if let Some(locale) = Locale::parse_tag(tag) {
            return locale;
        }
        log::warn!("ignoring unrecognized {LANGUAGE_OVERRIDE_ENV} value: {tag:?}");
    }
    match configured {
        "zh-CN" => Locale::ZhCn,
        "en" => Locale::En,
        "auto" => system_locale(env_lookup),
        _ => Locale::DEFAULT,
    }
}

/// 启动早期只读解析 `[ui].language`：缺文件、解析失败、缺键或非法值都按 `"zh-CN"`；
/// 不创建默认文件，也不改写原文件。
pub fn read_language_setting(path: impl AsRef<Path>) -> String {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return Locale::DEFAULT.id().to_owned();
    };
    let Ok(document) = toml::from_str::<toml::Value>(&contents) else {
        return Locale::DEFAULT.id().to_owned();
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
        _ => Locale::DEFAULT.id().to_owned(),
    }
}

/// 启动最早阶段解析进程语言：读取环境变量覆盖和原始配置文件里的 `[ui].language`，不创建或改写文件。
pub fn resolve_process_locale(
    env_lookup: &dyn Fn(&str) -> Option<String>,
    config_path: &Path,
) -> Locale {
    let configured = read_language_setting(config_path);
    resolve_locale(&configured, env_lookup)
}

fn system_locale(env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = env_lookup(key).filter(|value| !value.trim().is_empty()) {
            return Locale::parse_tag(&value).unwrap_or(Locale::DEFAULT);
        }
    }
    if let Some(value) = env_lookup("LANGUAGE").filter(|value| !value.trim().is_empty()) {
        for candidate in value.split(':') {
            if let Some(locale) = Locale::parse_tag(candidate) {
                return locale;
            }
        }
    }
    Locale::DEFAULT
}

#[cfg(test)]
mod tests {
    use super::{resolve_locale, resolve_process_locale, Locale};
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    struct TempConfig {
        root: PathBuf,
        path: PathBuf,
    }

    impl TempConfig {
        fn new(contents: Option<&str>) -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "bot-glance-i18n-locale-{}-{id}",
                std::process::id()
            ));
            let path = root.join("config.toml");
            if let Some(contents) = contents {
                fs::create_dir_all(&root).expect("create temporary config directory");
                fs::write(&path, contents).expect("write temporary config");
            }
            Self { root, path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempConfig {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let values: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |key: &str| values.get(key).cloned()
    }

    #[test]
    fn locale_ids_supported_set_and_default_are_stable() {
        assert_eq!(Locale::DEFAULT, Locale::ZhCn);
        assert_eq!(Locale::SUPPORTED, [Locale::ZhCn, Locale::En]);
        assert_eq!(Locale::ZhCn.id(), "zh-CN");
        assert_eq!(Locale::En.id(), "en");
    }

    #[test]
    fn parse_tag_accepts_language_variants_and_rejects_posix_or_unknown() {
        for tag in [
            "zh-CN",
            "zh_cn",
            "zh_CN.UTF-8",
            "ZH",
            " zh-CN@euro ",
            "zh-Hans-CN",
        ] {
            assert_eq!(Locale::parse_tag(tag), Some(Locale::ZhCn), "{tag:?}");
        }
        for tag in ["en", "en-US", "EN_us.UTF-8", "en@euro", " en-GB "] {
            assert_eq!(Locale::parse_tag(tag), Some(Locale::En), "{tag:?}");
        }
        for tag in [
            "",
            "   ",
            "C",
            "POSIX",
            "C.UTF-8",
            "fr",
            "fr_FR.UTF-8",
            "eng",
            "zhx",
            "enx",
        ] {
            assert_eq!(Locale::parse_tag(tag), None, "{tag:?}");
        }
    }

    #[test]
    fn environment_override_wins_over_config_and_unknown_env_falls_through() {
        let env_en = lookup(&[("BOT_GLANCE_LANG", "en")]);
        assert_eq!(resolve_locale("zh-CN", &env_en), Locale::En);
        assert_eq!(resolve_locale("auto", &env_en), Locale::En);

        let env_tag = lookup(&[("BOT_GLANCE_LANG", "en_US.UTF-8")]);
        assert_eq!(resolve_locale("zh-CN", &env_tag), Locale::En);

        let system_zh = lookup(&[("LANG", "zh_CN.UTF-8")]);
        assert_eq!(resolve_locale("en", &system_zh), Locale::En);
        assert_eq!(resolve_locale("auto", &system_zh), Locale::ZhCn);

        let invalid_env = lookup(&[("BOT_GLANCE_LANG", "fr")]);
        assert_eq!(resolve_locale("en", &invalid_env), Locale::En);
        assert_eq!(resolve_locale("zh-CN", &invalid_env), Locale::ZhCn);

        let blank_env = lookup(&[("BOT_GLANCE_LANG", "  "), ("LANG", "en_US.UTF-8")]);
        assert_eq!(resolve_locale("zh-CN", &blank_env), Locale::ZhCn);

        let env_auto = lookup(&[("BOT_GLANCE_LANG", "auto"), ("LANG", "en_US.UTF-8")]);
        assert_eq!(resolve_locale("zh-CN", &env_auto), Locale::En);
        let env_auto_upper = lookup(&[("BOT_GLANCE_LANG", "AUTO"), ("LANG", "en_US.UTF-8")]);
        assert_eq!(resolve_locale("zh-CN", &env_auto_upper), Locale::En);

        let invalid_config = lookup(&[("LANG", "en_US.UTF-8")]);
        assert_eq!(
            resolve_locale("fr", &invalid_config),
            Locale::ZhCn,
            "illegal config language must not be treated as auto"
        );
    }

    #[test]
    fn system_locale_uses_lc_all_lc_messages_lang_then_language() {
        let auto = "auto";
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[
                    ("LC_ALL", "en_US.UTF-8"),
                    ("LC_MESSAGES", "zh_CN.UTF-8"),
                    ("LANG", "zh_CN.UTF-8"),
                ])
            ),
            Locale::En
        );
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[("LC_MESSAGES", "en_US.UTF-8"), ("LANG", "zh_CN.UTF-8")])
            ),
            Locale::En
        );
        assert_eq!(
            resolve_locale(auto, &lookup(&[("LANG", "en_US.UTF-8")])),
            Locale::En
        );
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[("LC_ALL", ""), ("LC_MESSAGES", ""), ("LANG", "")])
            ),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(auto, &lookup(&[("LC_ALL", "C"), ("LANG", "en_US.UTF-8")])),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[("LC_MESSAGES", "POSIX"), ("LANG", "en_US.UTF-8")])
            ),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[
                    ("LC_ALL", "fr_FR.UTF-8"),
                    ("LANG", "en_US.UTF-8"),
                    ("LANGUAGE", "en_US.UTF-8"),
                ])
            ),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(auto, &lookup(&[("LANGUAGE", "fr_FR:en_US.UTF-8")])),
            Locale::En
        );
        assert_eq!(
            resolve_locale(auto, &lookup(&[("LANGUAGE", "fr_FR:zh_CN")])),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(auto, &lookup(&[("LANGUAGE", "C:POSIX")])),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_locale(
                auto,
                &lookup(&[("LANG", "zh_CN.UTF-8"), ("LANGUAGE", "en_US.UTF-8")])
            ),
            Locale::ZhCn
        );
        assert_eq!(resolve_locale(auto, &lookup(&[])), Locale::ZhCn);
    }

    #[test]
    fn process_locale_reads_raw_config_without_writing_and_defaults_to_zh_cn() {
        let missing = TempConfig::new(None);
        assert_eq!(
            resolve_process_locale(&lookup(&[]), missing.path()),
            Locale::ZhCn
        );
        assert!(
            !missing.path().exists(),
            "locale resolution must not create the config file"
        );
        assert_eq!(
            resolve_process_locale(&lookup(&[("BOT_GLANCE_LANG", "en")]), missing.path()),
            Locale::En
        );
        assert!(
            !missing.path().exists(),
            "locale resolution must stay side-effect free"
        );

        let old = TempConfig::new(Some("[widget]\nsize = 52\n"));
        assert_eq!(
            resolve_process_locale(&lookup(&[]), old.path()),
            Locale::ZhCn
        );

        let en = TempConfig::new(Some("[ui]\nlanguage = \"en\"\n"));
        assert_eq!(resolve_process_locale(&lookup(&[]), en.path()), Locale::En);
        assert_eq!(
            resolve_process_locale(&lookup(&[("LANG", "zh_CN.UTF-8")]), en.path()),
            Locale::En
        );
        assert_eq!(
            resolve_process_locale(&lookup(&[("BOT_GLANCE_LANG", "zh-CN")]), en.path()),
            Locale::ZhCn
        );

        let auto = TempConfig::new(Some("[ui]\nlanguage = \"auto\"\n"));
        assert_eq!(
            resolve_process_locale(&lookup(&[("LANG", "en_US.UTF-8")]), auto.path()),
            Locale::En
        );
        assert_eq!(
            resolve_process_locale(&lookup(&[("LANG", "zh_CN.UTF-8")]), auto.path()),
            Locale::ZhCn
        );
        assert_eq!(
            resolve_process_locale(
                &lookup(&[("BOT_GLANCE_LANG", "auto"), ("LANG", "en_US.UTF-8")]),
                auto.path()
            ),
            Locale::En
        );
        assert_eq!(
            resolve_process_locale(
                &lookup(&[("BOT_GLANCE_LANG", "fr"), ("LANG", "en_US.UTF-8")]),
                auto.path()
            ),
            Locale::En,
            "an unrecognized env override falls through to the config value"
        );

        let invalid = TempConfig::new(Some("[ui]\nlanguage = \"fr\"\n"));
        assert_eq!(
            resolve_process_locale(&lookup(&[("LANG", "en_US.UTF-8")]), invalid.path()),
            Locale::ZhCn,
            "illegal config value must not trigger system detection"
        );

        let malformed = TempConfig::new(Some("[ui\n"));
        assert_eq!(
            resolve_process_locale(&lookup(&[]), malformed.path()),
            Locale::ZhCn
        );

        let non_string = TempConfig::new(Some("[ui]\nlanguage = 1\n"));
        assert_eq!(
            resolve_process_locale(&lookup(&[]), non_string.path()),
            Locale::ZhCn
        );
    }
}

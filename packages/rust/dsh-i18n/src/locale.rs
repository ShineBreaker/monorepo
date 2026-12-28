//! 语言标识与解析：`Locale` 枚举、locale tag 归一化、进程语言解析与当前语言状态。

use std::sync::atomic::{AtomicU8, Ordering};

/// 受支持的语言。新增语言时在此登记，并同步各项目的语言目录与 i18n 检查配置。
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

/// 进程当前生效的语言；仅在 `main()` 启动最早阶段由 [`set_active`] 写入一次。
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// 当前进程生效的语言；未调用 [`set_active`] 时默认 `zh-CN`。
pub fn active() -> Locale {
    match ACTIVE.load(Ordering::SeqCst) {
        1 => Locale::En,
        _ => Locale::ZhCn,
    }
}

/// 设置进程生效语言；仅由 `main()` 在创建任何界面线程之前调用。
pub fn set_active(locale: Locale) {
    let value = match locale {
        Locale::ZhCn => 0,
        Locale::En => 1,
    };
    ACTIVE.store(value, Ordering::SeqCst);
}

/// 按优先级解析语言：`override_env` 环境变量 > `configured` > 系统 locale > `zh-CN`。
/// `configured` 是已归一化的配置值；只有精确值 `"auto"` 才读取系统 locale，非法值按缺失处理并回退 `zh-CN`。
pub fn resolve_locale(
    override_env: &str,
    configured: &str,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Locale {
    if let Some(value) = env_lookup(override_env).filter(|value| !value.trim().is_empty()) {
        let tag = value.trim();
        if tag.eq_ignore_ascii_case("auto") {
            return system_locale(env_lookup);
        }
        if let Some(locale) = Locale::parse_tag(tag) {
            return locale;
        }
        log::warn!("ignoring unrecognized {override_env} value: {tag:?}");
    }
    match configured {
        "zh-CN" => Locale::ZhCn,
        "en" => Locale::En,
        "auto" => system_locale(env_lookup),
        _ => Locale::DEFAULT,
    }
}

/// 按系统环境变量解析语言：`LC_ALL` / `LC_MESSAGES` / `LANG`，再 `LANGUAGE` 的冒号列表。
pub fn system_locale(env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale {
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
    use super::{active, resolve_locale, system_locale, Locale};
    use std::collections::HashMap;

    const OVERRIDE_ENV: &str = "TEST_LANG";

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
        let env_en = lookup(&[(OVERRIDE_ENV, "en")]);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "zh-CN", &env_en), Locale::En);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "auto", &env_en), Locale::En);

        let env_tag = lookup(&[(OVERRIDE_ENV, "en_US.UTF-8")]);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "zh-CN", &env_tag), Locale::En);

        let system_zh = lookup(&[("LANG", "zh_CN.UTF-8")]);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "en", &system_zh), Locale::En);
        assert_eq!(
            resolve_locale(OVERRIDE_ENV, "auto", &system_zh),
            Locale::ZhCn
        );

        let invalid_env = lookup(&[(OVERRIDE_ENV, "fr")]);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "en", &invalid_env), Locale::En);
        assert_eq!(
            resolve_locale(OVERRIDE_ENV, "zh-CN", &invalid_env),
            Locale::ZhCn
        );

        let blank_env = lookup(&[(OVERRIDE_ENV, "  "), ("LANG", "en_US.UTF-8")]);
        assert_eq!(
            resolve_locale(OVERRIDE_ENV, "zh-CN", &blank_env),
            Locale::ZhCn
        );

        let env_auto = lookup(&[(OVERRIDE_ENV, "auto"), ("LANG", "en_US.UTF-8")]);
        assert_eq!(resolve_locale(OVERRIDE_ENV, "zh-CN", &env_auto), Locale::En);
        let env_auto_upper = lookup(&[(OVERRIDE_ENV, "AUTO"), ("LANG", "en_US.UTF-8")]);
        assert_eq!(
            resolve_locale(OVERRIDE_ENV, "zh-CN", &env_auto_upper),
            Locale::En
        );

        let invalid_config = lookup(&[("LANG", "en_US.UTF-8")]);
        assert_eq!(
            resolve_locale(OVERRIDE_ENV, "fr", &invalid_config),
            Locale::ZhCn,
            "illegal config language must not be treated as auto"
        );
    }

    #[test]
    fn system_locale_uses_lc_all_lc_messages_lang_then_language() {
        assert_eq!(
            system_locale(&lookup(&[
                ("LC_ALL", "en_US.UTF-8"),
                ("LC_MESSAGES", "zh_CN.UTF-8"),
                ("LANG", "zh_CN.UTF-8"),
            ])),
            Locale::En
        );
        assert_eq!(
            system_locale(&lookup(&[
                ("LC_MESSAGES", "en_US.UTF-8"),
                ("LANG", "zh_CN.UTF-8")
            ])),
            Locale::En
        );
        assert_eq!(
            system_locale(&lookup(&[("LANG", "en_US.UTF-8")])),
            Locale::En
        );
        assert_eq!(
            system_locale(&lookup(&[
                ("LC_ALL", ""),
                ("LC_MESSAGES", ""),
                ("LANG", "")
            ])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[("LC_ALL", "C"), ("LANG", "en_US.UTF-8")])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[
                ("LC_MESSAGES", "POSIX"),
                ("LANG", "en_US.UTF-8")
            ])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[
                ("LC_ALL", "fr_FR.UTF-8"),
                ("LANG", "en_US.UTF-8"),
                ("LANGUAGE", "en_US.UTF-8"),
            ])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[("LANGUAGE", "fr_FR:en_US.UTF-8")])),
            Locale::En
        );
        assert_eq!(
            system_locale(&lookup(&[("LANGUAGE", "fr_FR:zh_CN")])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[("LANGUAGE", "C:POSIX")])),
            Locale::ZhCn
        );
        assert_eq!(
            system_locale(&lookup(&[
                ("LANG", "zh_CN.UTF-8"),
                ("LANGUAGE", "en_US.UTF-8")
            ])),
            Locale::ZhCn
        );
        assert_eq!(system_locale(&lookup(&[])), Locale::ZhCn);
    }

    #[test]
    fn default_active_locale_is_zh_cn_without_set_active() {
        assert_eq!(
            active(),
            Locale::ZhCn,
            "unit tests must not call set_active and leave the default untouched"
        );
    }
}

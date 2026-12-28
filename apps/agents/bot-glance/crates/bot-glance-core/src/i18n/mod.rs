//! 项目语言目录与共享多语言运行时的绑定：字典内容在本项目，语言/目录/插值/消息运行时在 `dsh-i18n`。

use std::path::Path;
use std::sync::OnceLock;

use dsh_i18n::{Catalog, CatalogSource};

const ZH_CN_GROUPS: [(&str, &str); 5] = [
    ("core", include_str!("locales/zh-CN/core.json")),
    (
        "main_window",
        include_str!("locales/zh-CN/main_window.json"),
    ),
    (
        "widget_tray",
        include_str!("locales/zh-CN/widget_tray.json"),
    ),
    ("pet_a", include_str!("locales/zh-CN/pet_a.json")),
    ("pet_b", include_str!("locales/zh-CN/pet_b.json")),
];
const EN_GROUPS: [(&str, &str); 5] = [
    ("core", include_str!("locales/en/core.json")),
    ("main_window", include_str!("locales/en/main_window.json")),
    ("widget_tray", include_str!("locales/en/widget_tray.json")),
    ("pet_a", include_str!("locales/en/pet_a.json")),
    ("pet_b", include_str!("locales/en/pet_b.json")),
];

/// 环境变量名：按方案覆盖配置里的界面语言。
const LANGUAGE_OVERRIDE_ENV: &str = "BOT_GLANCE_LANG";

/// 本项目语言目录的标记类型：`LocalizedMessage` 通过它取模板。
pub struct ProjectCatalog;

impl CatalogSource for ProjectCatalog {
    fn catalog() -> &'static Catalog {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| Catalog::from_groups(&ZH_CN_GROUPS, &EN_GROUPS))
    }
}

pub type LocalizedMessage = dsh_i18n::LocalizedMessage<ProjectCatalog>;
pub type Argument = dsh_i18n::Argument<ProjectCatalog>;

pub use dsh_i18n::{active, set_active, Locale};

/// 实现者提供可本地化的结构化消息，供展示点按当前语言渲染。
pub trait Localizable {
    fn localize(&self) -> LocalizedMessage;
}

/// 按优先级解析语言：`BOT_GLANCE_LANG` > `config.toml` 的 `[ui].language` > 系统 locale > `zh-CN`。
/// `configured` 由 [`read_language_setting`] 或 `Config::load` 归一化；只有精确值
/// `"auto"` 才读取系统 locale，非法值按缺失处理并回退 `zh-CN`。
pub fn resolve_locale(configured: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale {
    dsh_i18n::resolve_locale(LANGUAGE_OVERRIDE_ENV, configured, env_lookup)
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

/// 用当前生效语言翻译 `key`；缺 key 回退 `zh-CN`，再缺失返回 `key` 本身。
pub fn t(key: &str) -> String {
    ProjectCatalog::catalog().translate(active(), key)
}

/// 用当前生效语言翻译 `key` 并替换 `{name}` 占位符；缺参保留原样。
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    ProjectCatalog::catalog().interpolate(active(), key, args)
}

/// 按指定语言翻译 `key`；查找顺序为 `locale -> zh-CN -> key`。
pub fn t_in(locale: Locale, key: &str) -> String {
    ProjectCatalog::catalog().translate(locale, key)
}

/// 按指定语言翻译并插值；缺参保留原样。
pub fn t_args_in(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    ProjectCatalog::catalog().interpolate(locale, key, args)
}

/// 指定语言的字典是否直接包含 `key`。
pub fn has_key(locale: Locale, key: &str) -> bool {
    ProjectCatalog::catalog().table(locale).contains_key(key)
}

#[cfg(test)]
mod tests {
    use super::{
        active, has_key, resolve_locale, resolve_process_locale, t, t_args, t_args_in, t_in,
        Locale, EN_GROUPS, ZH_CN_GROUPS,
    };
    use serde::de::Error as _;
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Entries(Vec<(String, String)>);

    impl<'de> serde::Deserialize<'de> for Entries {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct MapVisitor;
            impl<'de> serde::de::Visitor<'de> for MapVisitor {
                type Value = Entries;

                fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str("a flat JSON object of non-empty strings")
                }

                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Self::Value, A::Error> {
                    let mut seen = HashSet::new();
                    let mut entries = Vec::new();
                    while let Some((key, value)) = map.next_entry::<String, String>()? {
                        if !seen.insert(key.clone()) {
                            return Err(A::Error::custom(format!("duplicate key {key}")));
                        }
                        entries.push((key, value));
                    }
                    Ok(Entries(entries))
                }
            }
            deserializer.deserialize_map(MapVisitor)
        }
    }

    fn groups_for(locale: Locale) -> &'static [(&'static str, &'static str)] {
        match locale {
            Locale::ZhCn => &ZH_CN_GROUPS,
            Locale::En => &EN_GROUPS,
        }
    }

    fn is_valid_key(key: &str) -> bool {
        let segments: Vec<&str> = key.split('.').collect();
        segments.len() >= 2
            && segments.iter().all(|segment| {
                !segment.is_empty()
                    && segment.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                    })
            })
    }

    fn is_valid_placeholder(name: &str) -> bool {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    }

    fn placeholders(template: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            let after_open = &rest[open + 1..];
            if let Some(close) = after_open.find('}') {
                let name = &after_open[..close];
                if is_valid_placeholder(name) {
                    found.insert(name.to_owned());
                    rest = &after_open[close + 1..];
                    continue;
                }
            }
            rest = after_open;
        }
        found
    }

    fn group_prefix(group: &str) -> Option<&'static str> {
        match group {
            "core" => None,
            "main_window" => Some("mw."),
            "widget_tray" => Some("wt."),
            "pet_a" => Some("pa."),
            "pet_b" => Some("pb."),
            other => panic!("unexpected locale group {other}"),
        }
    }

    fn sorted_keys(map: &HashMap<String, String>) -> Vec<&String> {
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        keys
    }

    #[test]
    fn all_locale_groups_are_flat_valid_aligned_and_duplicate_free() {
        let mut per_locale: HashMap<Locale, HashMap<&'static str, HashMap<String, String>>> =
            HashMap::new();
        for locale in Locale::SUPPORTED {
            let mut groups = HashMap::new();
            let mut seen_keys = HashSet::new();
            for &(group, contents) in groups_for(locale) {
                let Entries(entries) = serde_json::from_str::<Entries>(contents)
                    .unwrap_or_else(|error| panic!("{}/{group}: {error}", locale.id()));
                let mut map = HashMap::new();
                for (key, value) in entries {
                    assert!(
                        is_valid_key(&key),
                        "{}/{group}: invalid key {key:?}",
                        locale.id()
                    );
                    assert!(
                        !value.trim().is_empty(),
                        "{}/{group}: empty value for {key}",
                        locale.id()
                    );
                    match group_prefix(group) {
                        Some(prefix) => assert!(
                            key.starts_with(prefix),
                            "{}/{group}: key {key} must start with {prefix}",
                            locale.id()
                        ),
                        None => assert!(
                            key.starts_with("core.") || key.starts_with("common."),
                            "{}/{group}: key {key} must start with core. or common.",
                            locale.id()
                        ),
                    }
                    assert!(
                        map.insert(key.clone(), value.clone()).is_none(),
                        "{}/{group}: duplicate key {key}",
                        locale.id()
                    );
                    assert!(
                        seen_keys.insert(key.clone()),
                        "{}/{}: duplicate key {key} across groups",
                        locale.id(),
                        group
                    );
                }
                groups.insert(group, map);
            }
            per_locale.insert(locale, groups);
        }

        let zh_groups = &per_locale[&Locale::ZhCn];
        let en_groups = &per_locale[&Locale::En];
        assert_eq!(
            zh_groups.keys().copied().collect::<BTreeSet<_>>(),
            en_groups.keys().copied().collect::<BTreeSet<_>>()
        );
        for (group, zh_map) in zh_groups {
            let en_map = &en_groups[group];
            assert_eq!(
                sorted_keys(zh_map),
                sorted_keys(en_map),
                "locale key alignment mismatch in {group}"
            );
            for (key, zh) in zh_map {
                let en = &en_map[key];
                assert_eq!(
                    placeholders(zh),
                    placeholders(en),
                    "placeholder mismatch for {key}"
                );
            }
        }
    }

    #[test]
    fn core_copy_preserves_the_existing_chinese_text_and_english_translation() {
        let expected = [
            (
                "core.cli.eval_denied",
                "已拒绝：需设置 BOT_GLANCE_DEBUG 包含 eval（例如 BOT_GLANCE_DEBUG=1,eval）",
                "Refused: requires BOT_GLANCE_DEBUG to include eval (e.g. BOT_GLANCE_DEBUG=1,eval)",
            ),
            (
                "core.cli.eval_failed",
                "页面未响应：{error}",
                "Page did not respond: {error}",
            ),
            (
                "core.cli.eval_missing_script",
                "--eval 缺少脚本参数",
                "--eval requires a script",
            ),
            (
                "core.cli.invalid_utf8",
                "命令行参数不是有效的 UTF-8",
                "Arguments are not valid UTF-8",
            ),
            (
                "core.cli.no_main_window",
                "主窗口尚未创建",
                "Main window is not open yet",
            ),
            (
                "core.cli.open_session_missing_id",
                "--open-session 缺少会话 ID",
                "--open-session requires a session ID",
            ),
            (
                "core.cli.unknown_argument",
                "无法识别的参数：{other}",
                "Unknown argument: {other}",
            ),
            (
                "core.hint.pet_text",
                "短按：快捷输入 · 长按：拖动 · 右键：菜单",
                "Click: quick prompt · Hold: drag · Right-click: menu",
            ),
            (
                "core.hint.widget_status",
                "短按输入 · 长按拖动 · 右键菜单",
                "Click: quick prompt · Hold: drag · Right-click: menu",
            ),
            ("core.hint.widget_title", "操作提示", "Quick tips"),
            (
                "core.prompt.bridge_closed",
                "连接已断开",
                "Connection closed.",
            ),
            (
                "core.prompt.bridge_not_started",
                "尚未连接，请稍后再试",
                "Not connected yet. Please try again in a moment.",
            ),
        ];
        for (key, zh, en) in expected {
            assert_eq!(t_in(Locale::ZhCn, key), zh, "{key}");
            assert_eq!(t_in(Locale::En, key), en, "{key}");
            assert!(has_key(Locale::ZhCn, key), "{key}");
            assert!(has_key(Locale::En, key), "{key}");
        }
    }

    #[test]
    fn lookup_apis_interpolate_in_the_requested_locale_and_keep_missing_values() {
        assert_eq!(
            t_args_in(
                Locale::ZhCn,
                "core.cli.unknown_argument",
                &[("other", "--nope")]
            ),
            "无法识别的参数：--nope"
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "core.cli.unknown_argument",
                &[("other", "--nope")]
            ),
            "Unknown argument: --nope"
        );
        assert_eq!(
            t_args_in(Locale::ZhCn, "core.cli.unknown_argument", &[]),
            "无法识别的参数：{other}"
        );
        assert_eq!(
            t_args_in(Locale::En, "core.cli.eval_failed", &[("error", "boom")]),
            "Page did not respond: boom"
        );
        assert_eq!(t_in(Locale::En, "core.missing"), "core.missing");
        assert_eq!(
            t_args_in(Locale::En, "core.missing", &[("x", "y")]),
            "core.missing"
        );

        assert_eq!(
            active(),
            Locale::ZhCn,
            "unit tests must not call set_active and leave the default untouched"
        );
        assert_eq!(t("core.cli.no_main_window"), "主窗口尚未创建");
        assert_eq!(
            t_args("core.cli.unknown_argument", &[("other", "value")]),
            "无法识别的参数：value"
        );
        assert_eq!(t("core.missing"), "core.missing");
        assert!(!has_key(Locale::En, "core.missing"));
    }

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
    fn environment_override_uses_bot_glance_lang() {
        assert_eq!(
            resolve_locale("zh-CN", &lookup(&[("BOT_GLANCE_LANG", "en")])),
            Locale::En
        );
        assert_eq!(
            resolve_locale("en", &lookup(&[("BOT_GLANCE_LANG", "zh-CN")])),
            Locale::ZhCn
        );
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

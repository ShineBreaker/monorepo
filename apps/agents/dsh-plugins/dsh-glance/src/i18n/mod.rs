//! Rust 侧多语言核心：编译期内嵌语言目录、翻译查找、参数插值与进程语言解析。

pub mod locale;
pub mod message;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

pub use locale::{resolve_locale, resolve_process_locale, Locale};
pub use message::{Argument, Localizable, LocalizedMessage};

/// 各语言的分组文件：迁移组只编辑自己组的两个 JSON。新增分组或语言时同步登记。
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

/// 进程当前生效的语言；仅在 `main()` 启动最早阶段由 [`set_active`] 写入一次。
static ACTIVE: AtomicU8 = AtomicU8::new(0);

struct Catalog {
    zh_cn: HashMap<String, String>,
    en: HashMap<String, String>,
}

impl Catalog {
    fn load() -> Self {
        Self {
            zh_cn: load_locale("zh-CN", &ZH_CN_GROUPS),
            en: load_locale("en", &EN_GROUPS),
        }
    }

    fn table(&self, locale: Locale) -> &HashMap<String, String> {
        match locale {
            Locale::ZhCn => &self.zh_cn,
            Locale::En => &self.en,
        }
    }

    /// 请求语言缺失时回退 `zh-CN`；两步都缺失返回 `None`。
    fn get(&self, locale: Locale, key: &str) -> Option<&str> {
        match locale {
            Locale::ZhCn => self.zh_cn.get(key),
            Locale::En => self.en.get(key).or_else(|| self.zh_cn.get(key)),
        }
        .map(String::as_str)
    }
}

fn load_locale(locale: &str, groups: &[(&str, &str)]) -> HashMap<String, String> {
    let mut messages = HashMap::new();
    for &(group, contents) in groups {
        let entries: HashMap<String, String> = serde_json::from_str(contents)
            .unwrap_or_else(|error| panic!("i18n catalog {locale}/{group} is invalid: {error}"));
        messages.extend(entries);
    }
    messages
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(Catalog::load)
}

fn translate(catalog: &Catalog, locale: Locale, key: &str) -> String {
    catalog.get(locale, key).unwrap_or(key).to_owned()
}

fn template(locale: Locale, key: &str) -> String {
    translate(catalog(), locale, key)
}

fn interpolate(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    let template = template(locale, key);
    message::interpolate(&template, args)
}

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

/// 用当前生效语言翻译 `key`；缺 key 回退 `zh-CN`，再缺失返回 `key` 本身。
pub fn t(key: &str) -> String {
    template(active(), key)
}

/// 用当前生效语言翻译 `key` 并替换 `{name}` 占位符；缺参保留原样。
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    interpolate(active(), key, args)
}

/// 按指定语言翻译 `key`；查找顺序为 `locale -> zh-CN -> key`。
pub fn t_in(locale: Locale, key: &str) -> String {
    template(locale, key)
}

/// 按指定语言翻译并插值；缺参保留原样。
pub fn t_args_in(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    interpolate(locale, key, args)
}

/// 指定语言的字典是否直接包含 `key`。
pub fn has_key(locale: Locale, key: &str) -> bool {
    catalog().table(locale).contains_key(key)
}

/// 供 [`LocalizedMessage::render`] 按字面量 key 取模板，避免核心实现里出现动态公共 API 调用。
pub(crate) fn render_template(locale: Locale, key: &str) -> String {
    template(locale, key)
}

#[cfg(test)]
mod tests {
    use super::{
        active, has_key, t, t_args, t_args_in, t_in, translate, Catalog, Locale, EN_GROUPS,
        ZH_CN_GROUPS,
    };
    use serde::de::Error as _;
    use std::collections::{BTreeSet, HashMap, HashSet};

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
                "拒绝：仅在 DSH_GLANCE_DEBUG 含 eval 时可用，例如 DSH_GLANCE_DEBUG=1,eval",
                "Refused: only available when DSH_GLANCE_DEBUG includes eval, for example DSH_GLANCE_DEBUG=1,eval",
            ),
            (
                "core.cli.eval_failed",
                "页面没有回答：{error}",
                "The page did not answer: {error}",
            ),
            (
                "core.cli.eval_missing_script",
                "--eval 需要一段脚本",
                "--eval requires a script",
            ),
            (
                "core.cli.invalid_utf8",
                "命令行参数不是合法的 UTF-8",
                "Command-line arguments are not valid UTF-8",
            ),
            (
                "core.cli.no_main_window",
                "主窗口还没有创建",
                "The main window has not been created yet",
            ),
            (
                "core.cli.open_session_missing_id",
                "--open-session 需要一个会话 id",
                "--open-session requires a session id",
            ),
            (
                "core.cli.unknown_argument",
                "无法识别的参数：{other}",
                "Unrecognized argument: {other}",
            ),
            (
                "core.hint.pet_text",
                "左键短按：快捷输入 · 长按拖动 · 右键菜单",
                "Left click: quick prompt · Long press: drag · Right click: menu",
            ),
            (
                "core.hint.widget_status",
                "短按输入·长按拖动·右键菜单",
                "Short press: type · Long press: drag · Right click: menu",
            ),
            (
                "core.hint.widget_title",
                "悬浮窗用法",
                "Floating badge tips",
            ),
            (
                "core.prompt.bridge_closed",
                "连接桥已关闭",
                "The connection bridge has been closed.",
            ),
            (
                "core.prompt.bridge_not_started",
                "连接桥尚未启动，请稍后再试",
                "The connection bridge has not started yet. Please try again later.",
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
    fn lookup_falls_back_from_requested_locale_to_zh_cn_to_key() {
        let mut zh_cn = HashMap::new();
        zh_cn.insert("core.sample".to_owned(), "示例".to_owned());
        let catalog = Catalog {
            zh_cn,
            en: HashMap::new(),
        };
        assert_eq!(translate(&catalog, Locale::En, "core.sample"), "示例");
        assert_eq!(
            translate(&catalog, Locale::En, "core.missing"),
            "core.missing"
        );
        assert_eq!(
            translate(&catalog, Locale::ZhCn, "core.missing"),
            "core.missing"
        );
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
            "Unrecognized argument: --nope"
        );
        assert_eq!(
            t_args_in(Locale::ZhCn, "core.cli.unknown_argument", &[]),
            "无法识别的参数：{other}"
        );
        assert_eq!(
            t_args_in(Locale::En, "core.cli.eval_failed", &[("error", "boom")]),
            "The page did not answer: boom"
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
        assert_eq!(t("core.cli.no_main_window"), "主窗口还没有创建");
        assert_eq!(
            t_args("core.cli.unknown_argument", &[("other", "value")]),
            "无法识别的参数：value"
        );
        assert_eq!(t("core.missing"), "core.missing");
        assert!(!has_key(Locale::En, "core.missing"));
    }
}

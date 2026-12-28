//! 项目语言目录与共享多语言运行时的绑定：字典内容在本项目，语言/目录/插值/消息运行时在 `dsh-i18n`。

use std::path::Path;
use std::sync::OnceLock;

use dsh_i18n::{Catalog, CatalogSource};

/// 各语言的分组文件：`core` 放凭据/连接公共错误，`tui` 放终端界面文案。新增分组或语言时同步登记。
const ZH_CN_GROUPS: [(&str, &str); 2] = [
    ("core", include_str!("locales/zh-CN/core.json")),
    ("tui", include_str!("locales/zh-CN/tui.json")),
];
const EN_GROUPS: [(&str, &str); 2] = [
    ("core", include_str!("locales/en/core.json")),
    ("tui", include_str!("locales/en/tui.json")),
];

/// 环境变量名：按方案覆盖配置里的界面语言。
const LANGUAGE_OVERRIDE_ENV: &str = "DSH_TUI_LANG";

/// 本项目语言目录的标记类型：`LocalizedMessage` 通过它取模板。
pub struct ProjectCatalog;

impl dsh_i18n::CatalogSource for ProjectCatalog {
    fn catalog() -> &'static Catalog {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| Catalog::from_groups(&ZH_CN_GROUPS, &EN_GROUPS))
    }
}

pub type LocalizedMessage = dsh_i18n::LocalizedMessage<ProjectCatalog>;

pub use dsh_i18n::{active, set_active, Locale};

/// 实现者提供可本地化的结构化消息，供展示点按当前语言渲染。
pub trait Localizable {
    fn localize(&self) -> LocalizedMessage;
}

/// 按优先级解析语言：`DSH_TUI_LANG` > `config.toml` 的 `[ui].language` > 系统 locale > `zh-CN`。
/// `configured` 由 [`crate::config::read_language_setting`] 或 `Config::load` 归一化；只有精确值
/// `"auto"` 才读取系统 locale，非法值按缺失处理并回退 `zh-CN`。
pub fn resolve_locale(configured: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale {
    dsh_i18n::resolve_locale(LANGUAGE_OVERRIDE_ENV, configured, env_lookup)
}

/// 启动最早阶段解析进程语言：读取环境变量覆盖和原始配置文件里的 `[ui].language`，不创建或改写文件。
pub fn resolve_process_locale(
    env_lookup: &dyn Fn(&str) -> Option<String>,
    config_path: &Path,
) -> Locale {
    let configured = crate::config::read_language_setting(config_path);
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
#[cfg(test)]
pub fn t_args_in(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    ProjectCatalog::catalog().interpolate(locale, key, args)
}

/// 指定语言的字典是否直接包含 `key`。
#[cfg(test)]
pub fn has_key(locale: Locale, key: &str) -> bool {
    ProjectCatalog::catalog().table(locale).contains_key(key)
}

#[cfg(test)]
mod tests {
    use super::{active, has_key, t, t_args, t_args_in, t_in, Locale, EN_GROUPS, ZH_CN_GROUPS};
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
            "tui" => Some("tui."),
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
    fn core_copy_preserves_shared_error_text_and_translations() {
        let expected = [
            (
                "core.auth.not_found",
                "找不到凭据文件：{path}",
                "Credential file not found: {path}",
            ),
            (
                "core.auth.unsafe_permissions",
                "凭据文件权限不安全，仅允许当前用户访问：{path}",
                "Credential file must be readable only by the owner: {path}",
            ),
            (
                "core.connect.unauthorized",
                "登录已失效，请重新获取启动行",
                "Session expired. Get a fresh dsh web startup line.",
            ),
            (
                "core.connect.rejected",
                "DSH 拒绝了请求（{code}）：{message}",
                "DSH rejected the request ({code}): {message}",
            ),
            (
                "core.connect.protocol.http_status",
                "HTTP {status}：{body}",
                "HTTP {status}: {body}",
            ),
            ("core.connect.diagnostic", "{error}", "{error}"),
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
                "core.connect.rejected",
                &[("code", "denied"), ("message", "--nope")]
            ),
            "DSH 拒绝了请求（denied）：--nope"
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "core.connect.rejected",
                &[("code", "denied"), ("message", "--nope")]
            ),
            "DSH rejected the request (denied): --nope"
        );
        assert_eq!(
            t_args_in(Locale::ZhCn, "core.connect.rejected", &[]),
            "DSH 拒绝了请求（{code}）：{message}"
        );
        assert_eq!(
            t_args_in(
                Locale::En,
                "core.connect.protocol.http_status",
                &[("status", "500"), ("body", "boom")]
            ),
            "HTTP 500: boom"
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
        assert_eq!(
            t("core.connect.unauthorized"),
            "登录已失效，请重新获取启动行"
        );
        assert_eq!(
            t_args(
                "core.connect.rejected",
                &[("code", "denied"), ("message", "value")]
            ),
            "DSH 拒绝了请求（denied）：value"
        );
        assert_eq!(t("core.missing"), "core.missing");
        assert!(!has_key(Locale::En, "core.missing"));
    }
}

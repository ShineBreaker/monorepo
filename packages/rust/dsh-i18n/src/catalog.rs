//! 语言目录：把各语言的分组 JSON 合并为扁平查找表，查找顺序为 `locale -> zh-CN -> key`。

use std::collections::HashMap;

use crate::locale::Locale;
use crate::message::interpolate;

/// 项目语言目录的来源：由各项目在 `i18n` 模块里用标记类型实现，首次使用时懒加载。
pub trait CatalogSource: 'static {
    fn catalog() -> &'static Catalog;
}

/// 已解析的语言目录（当前支持 `zh-CN` 与 `en`）。
pub struct Catalog {
    zh_cn: HashMap<String, String>,
    en: HashMap<String, String>,
}

impl Catalog {
    /// 从各语言的分组内容构建目录；每组是扁平的 JSON 对象（`{"key": "value"}`）。
    pub fn from_groups(zh_cn_groups: &[(&str, &str)], en_groups: &[(&str, &str)]) -> Self {
        Self {
            zh_cn: load_locale("zh-CN", zh_cn_groups),
            en: load_locale("en", en_groups),
        }
    }

    /// 指定语言的扁平表（不回落）。
    pub fn table(&self, locale: Locale) -> &HashMap<String, String> {
        match locale {
            Locale::ZhCn => &self.zh_cn,
            Locale::En => &self.en,
        }
    }

    /// 请求语言缺失时回退 `zh-CN`；两步都缺失返回 `None`。
    pub fn get(&self, locale: Locale, key: &str) -> Option<&str> {
        match locale {
            Locale::ZhCn => self.zh_cn.get(key),
            Locale::En => self.en.get(key).or_else(|| self.zh_cn.get(key)),
        }
        .map(String::as_str)
    }

    /// 翻译 `key`；缺 key 回退 `zh-CN`，再缺失返回 `key` 本身。
    pub fn translate(&self, locale: Locale, key: &str) -> String {
        self.get(locale, key).unwrap_or(key).to_owned()
    }

    /// 翻译 `key` 并替换 `{name}` 占位符；缺参保留原样。
    pub fn interpolate(&self, locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
        let template = self.translate(locale, key);
        interpolate(&template, args)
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

#[cfg(test)]
mod tests {
    use super::Catalog;
    use crate::locale::Locale;

    fn sample_catalog() -> Catalog {
        Catalog::from_groups(
            &[(
                "core",
                r#"{"core.greeting":"你好 {name}","core.only_zh":"只有中文"}"#,
            )],
            &[("core", r#"{"core.greeting":"Hello {name}"}"#)],
        )
    }

    #[test]
    fn lookup_falls_back_from_requested_locale_to_zh_cn_to_key() {
        let catalog = sample_catalog();
        assert_eq!(catalog.translate(Locale::En, "core.only_zh"), "只有中文");
        assert_eq!(
            catalog.translate(Locale::En, "core.missing"),
            "core.missing"
        );
        assert_eq!(
            catalog.translate(Locale::ZhCn, "core.missing"),
            "core.missing"
        );
        assert_eq!(catalog.get(Locale::En, "core.missing"), None);
        assert_eq!(catalog.get(Locale::ZhCn, "core.only_zh"), Some("只有中文"));
    }

    #[test]
    fn interpolate_translates_in_the_requested_locale_and_keeps_missing_values() {
        let catalog = sample_catalog();
        assert_eq!(
            catalog.interpolate(Locale::ZhCn, "core.greeting", &[("name", "小树")]),
            "你好 小树"
        );
        assert_eq!(
            catalog.interpolate(Locale::En, "core.greeting", &[("name", "tree")]),
            "Hello tree"
        );
        assert_eq!(
            catalog.interpolate(Locale::En, "core.greeting", &[]),
            "Hello {name}"
        );
        assert_eq!(
            catalog.interpolate(Locale::En, "core.missing", &[("name", "x")]),
            "core.missing"
        );
    }

    #[test]
    fn table_exposes_the_raw_locale_map() {
        let catalog = sample_catalog();
        assert!(catalog.table(Locale::ZhCn).contains_key("core.only_zh"));
        assert!(!catalog.table(Locale::En).contains_key("core.only_zh"));
    }
}

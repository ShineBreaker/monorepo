//! 设置搜索索引：延迟解析 `Assets/settings-search-index.json`，按 locale
//! 合并 `Translations/<locale>.json` 与英文兜底后预计算匹配字段。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value as JsonValue;

use super::desktop::normalize_locale;
use super::matcher::{Field, FieldSet, Query, WEIGHT_PRIMARY, WEIGHT_SECONDARY, WEIGHT_TERTIARY};

/// `settings-search-index.json` 的原始条目（保留 QML `SettingsProvider` 字段）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsItem {
    pub label_key: String,
    pub description_key: Option<String>,
    pub widget: String,
    pub tab: u64,
    pub tab_label: String,
    pub sub_tab: Option<u64>,
    pub sub_tab_label: Option<String>,
    pub visible_when: Vec<String>,
}

/// 按 locale 解析后的设置行，供搜索结果与前端展示使用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsRow {
    pub item: SettingsItem,
    pub label: String,
    pub description: String,
    pub tab_name: String,
    pub sub_tab_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsHit {
    pub row: SettingsRow,
    pub score: u64,
}

/// 轻量命中描述，供引擎在跨域合并后再按需构造结果行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsMatch {
    pub score: u64,
    pub index: usize,
}

struct PreparedRow {
    row: SettingsRow,
    fields: FieldSet,
}

/// 延迟准备 locale 的设置索引。
pub struct SettingsIndex {
    assets_dir: PathBuf,
    items: Vec<SettingsItem>,
    prepared: BTreeMap<String, Vec<PreparedRow>>,
}

impl SettingsIndex {
    /// 读取并解析设置索引文件；翻译文件留到首次查询对应 locale 时再加载。
    pub fn load(assets_dir: &Path) -> Result<Self, String> {
        let path = assets_dir.join("settings-search-index.json");
        let text = fs::read_to_string(&path)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        let items = parse_items(&text)?;
        Ok(Self {
            assets_dir: assets_dir.to_path_buf(),
            items,
            prepared: BTreeMap::new(),
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 搜索设置条目：空查询按索引原序返回，其余按模糊得分降序（同分按索引顺序）。
    pub fn search(
        &mut self,
        query: &Query,
        locale: &str,
        limit: usize,
    ) -> Result<Vec<SettingsHit>, String> {
        let matches = self.search_matches(query, locale, limit)?;
        let key = locale_key(locale);
        let rows = self
            .prepared
            .get(&key)
            .expect("search_matches prepared locale");
        Ok(matches
            .into_iter()
            .map(|hit| SettingsHit {
                row: rows[hit.index].row.clone(),
                score: hit.score,
            })
            .collect())
    }

    /// 只返回得分与行下标，行内容在跨域合并后通过 [`Self::row_at`] 按需读取。
    pub fn search_matches(
        &mut self,
        query: &Query,
        locale: &str,
        limit: usize,
    ) -> Result<Vec<SettingsMatch>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let key = locale_key(locale);
        self.ensure_locale(&key)?;
        let rows = self
            .prepared
            .get(&key)
            .expect("ensure_locale guarantees prepared locale");
        if query.is_empty() {
            return Ok(rows
                .iter()
                .take(limit)
                .enumerate()
                .map(|(index, _)| SettingsMatch { score: 0, index })
                .collect());
        }

        let mut candidates: Vec<SettingsMatch> = Vec::new();
        for (index, prepared) in rows.iter().enumerate() {
            if let Some(score) = prepared.fields.score(query) {
                candidates.push(SettingsMatch { score, index });
            }
        }
        candidates.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
        candidates.truncate(limit);
        Ok(candidates)
    }

    /// 读取已准备 locale 的指定行；locale 未准备时返回 `None`。
    pub fn row_at(&self, locale: &str, index: usize) -> Option<&SettingsRow> {
        let key = locale_key(locale);
        self.prepared
            .get(&key)
            .and_then(|rows| rows.get(index))
            .map(|prepared| &prepared.row)
    }

    fn ensure_locale(&mut self, key: &str) -> Result<(), String> {
        if self.prepared.contains_key(key) {
            return Ok(());
        }
        let translations = load_translations(&self.assets_dir, key)?;
        let mut rows = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let row = build_row(item, &translations);
            let fields = build_fields(item, &row);
            rows.push(PreparedRow { row, fields });
        }
        self.prepared.insert(key.to_owned(), rows);
        Ok(())
    }
}

fn parse_items(text: &str) -> Result<Vec<SettingsItem>, String> {
    let root: JsonValue =
        serde_json::from_str(text).map_err(|err| format!("parse settings index: {err}"))?;
    let entries = root
        .as_array()
        .ok_or_else(|| "settings index must be a JSON array".to_owned())?;
    let mut items = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let label_key = entry
            .get("labelKey")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| format!("settings index entry {index} missing labelKey"))?
            .to_owned();
        let description_key = optional_string(entry, "descriptionKey", index)?;
        let widget = entry
            .get("widget")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        let tab = entry.get("tab").and_then(JsonValue::as_u64).unwrap_or(0);
        let tab_label = entry
            .get("tabLabel")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        let sub_tab = entry.get("subTab").and_then(JsonValue::as_u64);
        let sub_tab_label = optional_string(entry, "subTabLabel", index)?;
        let visible_when = match entry.get("visibleWhen") {
            None | Some(JsonValue::Null) => Vec::new(),
            Some(JsonValue::Array(values)) => values
                .iter()
                .filter_map(|value| value.as_str().map(ToOwned::to_owned))
                .collect(),
            Some(_) => {
                return Err(format!(
                    "settings index entry {index} visibleWhen must be an array"
                ));
            }
        };
        items.push(SettingsItem {
            label_key,
            description_key,
            widget,
            tab,
            tab_label,
            sub_tab,
            sub_tab_label,
            visible_when,
        });
    }
    Ok(items)
}

fn optional_string(entry: &JsonValue, key: &str, index: usize) -> Result<Option<String>, String> {
    match entry.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!(
            "settings index entry {index} {key} must be a string or null"
        )),
    }
}

fn build_row(item: &SettingsItem, translations: &HashMap<String, String>) -> SettingsRow {
    let label = translate(translations, &item.label_key);
    let description = item
        .description_key
        .as_deref()
        .map(|key| translate(translations, key))
        .unwrap_or_default();
    let tab_name = translate(translations, &item.tab_label);
    let sub_tab_name = item
        .sub_tab_label
        .as_deref()
        .map(|key| translate(translations, key))
        .unwrap_or_default();
    SettingsRow {
        item: item.clone(),
        label,
        description,
        tab_name,
        sub_tab_name,
    }
}

fn build_fields(item: &SettingsItem, row: &SettingsRow) -> FieldSet {
    let mut fields = Vec::new();
    fields.push(Field::new(&row.label, WEIGHT_PRIMARY));
    if !item.label_key.is_empty() && item.label_key != row.label {
        fields.push(Field::new(&item.label_key, WEIGHT_TERTIARY));
    }
    if !row.description.is_empty() {
        fields.push(Field::new(&row.description, WEIGHT_TERTIARY));
    }
    if let Some(description_key) = &item.description_key {
        if !description_key.is_empty() && description_key != &row.description {
            fields.push(Field::new(description_key, WEIGHT_TERTIARY));
        }
    }
    if !row.tab_name.is_empty() {
        fields.push(Field::new(&row.tab_name, WEIGHT_SECONDARY));
    }
    if !item.tab_label.is_empty() && item.tab_label != row.tab_name {
        fields.push(Field::new(&item.tab_label, WEIGHT_TERTIARY));
    }
    if !row.sub_tab_name.is_empty() {
        fields.push(Field::new(&row.sub_tab_name, WEIGHT_SECONDARY));
    }
    if let Some(sub_tab_label) = &item.sub_tab_label {
        if !sub_tab_label.is_empty() && sub_tab_label != &row.sub_tab_name {
            fields.push(Field::new(sub_tab_label, WEIGHT_TERTIARY));
        }
    }
    FieldSet::new(fields)
}

fn translate(translations: &HashMap<String, String>, key: &str) -> String {
    translations
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}

fn load_translations(assets_dir: &Path, locale: &str) -> Result<HashMap<String, String>, String> {
    let dir = assets_dir.join("Translations");
    let mut merged = HashMap::new();
    let english = dir.join("en.json");
    merge_translation_file(&english, &mut merged)?;
    // 从泛到具体覆盖：完整 locale（zh-CN）优先于语言级文件（zh）。
    for code in translation_codes(locale).into_iter().rev() {
        if code == "en" {
            continue;
        }
        let path = dir.join(format!("{code}.json"));
        merge_translation_file(&path, &mut merged)?;
    }
    Ok(merged)
}

fn merge_translation_file(
    path: &Path,
    merged: &mut HashMap<String, String>,
) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let text =
        fs::read_to_string(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let value: JsonValue =
        serde_json::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))?;
    flatten_translations(&value, "", merged);
    Ok(())
}

fn flatten_translations(value: &JsonValue, prefix: &str, out: &mut HashMap<String, String>) {
    match value {
        JsonValue::Object(map) => {
            for (key, child) in map {
                let full_key = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_translations(child, &full_key, out);
            }
        }
        JsonValue::String(text) => {
            if !prefix.is_empty() {
                out.insert(prefix.to_owned(), text.clone());
            }
        }
        _ => {}
    }
}

fn locale_key(locale: &str) -> String {
    let normalized = normalize_locale(locale);
    if normalized.is_empty() {
        "en".to_owned()
    } else {
        normalized
    }
}

fn translation_codes(locale: &str) -> Vec<String> {
    let normalized = normalize_locale(locale);
    let base = normalized.split('@').next().unwrap_or("");
    let mut codes = Vec::new();
    let mut parts = base.split('_');
    let Some(language) = parts.next() else {
        return codes;
    };
    let language = language.to_ascii_lowercase();
    if language.is_empty() {
        return codes;
    }
    if let Some(region) = parts.next() {
        let region = region.to_ascii_uppercase();
        if !region.is_empty() {
            codes.push(format!("{language}-{region}"));
        }
    }
    codes.push(language);
    codes
}

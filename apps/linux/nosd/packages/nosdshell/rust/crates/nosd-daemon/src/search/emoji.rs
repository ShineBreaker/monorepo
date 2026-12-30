//! Emoji 索引：延迟加载 `Assets/Launcher/emoji.json`（兼容 `Assets/emoji.json`），
//! 合并用户覆盖文件，支持名称/关键词/分类模糊搜索与最近使用 LRU 持久化。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde_json::{Map as JsonMap, Value as JsonValue};

use super::desktop::{atomic_write, now_millis, UsageRecord};
use super::matcher::{Field, FieldSet, Query, WEIGHT_PRIMARY, WEIGHT_SECONDARY, WEIGHT_TERTIARY};

/// 最近使用气泡的固定上限。
pub const RECENT_LIMIT: usize = 25;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiItem {
    pub emoji: String,
    pub name: String,
    pub keywords: Vec<String>,
    pub category: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiHit {
    pub item: EmojiItem,
    pub usage_count: u64,
    pub last_used: u64,
    pub score: u64,
}

struct IndexedEmoji {
    item: EmojiItem,
    fields: FieldSet,
}

/// Emoji 搜索索引；字段在加载时预处理，查询走无分配的 matcher。
pub struct EmojiIndex {
    items: Vec<IndexedEmoji>,
}

impl EmojiIndex {
    /// 加载内置 emoji 列表；`user_emoji_path` 存在时按 emoji 字符覆盖内置条目。
    pub fn load(assets_dir: &Path, user_emoji_path: Option<&Path>) -> Result<Self, String> {
        let path = emoji_file_path(assets_dir);
        let text = fs::read_to_string(&path)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        let builtin = parse_emoji_array(&text, &path.display().to_string())?;

        let mut items: Vec<EmojiItem> = Vec::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        merge_emoji(&mut items, &mut positions, builtin);
        if let Some(user_path) = user_emoji_path {
            if user_path.is_file() {
                if let Ok(user_text) = fs::read_to_string(user_path) {
                    if let Ok(user_items) =
                        parse_emoji_array(&user_text, &user_path.display().to_string())
                    {
                        merge_emoji(&mut items, &mut positions, user_items);
                    }
                }
            }
        }
        let items = items
            .into_iter()
            .map(|item| IndexedEmoji {
                fields: FieldSet::new(build_fields(&item)),
                item,
            })
            .collect();
        Ok(Self { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 按 query/category 搜索；`category="recent"` 走最近使用气泡，普通分类按原序。
    pub fn search(
        &self,
        query: &Query,
        category: Option<&str>,
        usage: &EmojiUsage,
        limit: usize,
    ) -> Vec<EmojiHit> {
        self.search_matches(query, category, usage, limit)
            .into_iter()
            .map(|hit| EmojiHit {
                item: self.items[hit.index].item.clone(),
                usage_count: hit.usage_count,
                last_used: hit.last_used,
                score: hit.score,
            })
            .collect()
    }

    /// 轻量命中描述，供引擎跨域合并后再按需构造结果行。
    pub fn search_matches(
        &self,
        query: &Query,
        category: Option<&str>,
        usage: &EmojiUsage,
        limit: usize,
    ) -> Vec<EmojiMatch> {
        if limit == 0 {
            return Vec::new();
        }
        let category = category.map(str::trim).filter(|value| !value.is_empty());
        if query.is_empty() {
            return self.browse_matches(category, usage, limit);
        }

        let mut candidates: Vec<EmojiMatch> = Vec::new();
        match category {
            Some("recent") => {
                for index in self.recent_indexes(usage, RECENT_LIMIT) {
                    let entry = &self.items[index];
                    if let Some(score) = entry.fields.score(query) {
                        candidates.push(EmojiMatch {
                            score,
                            index,
                            usage_count: usage.count(&entry.item.emoji),
                            last_used: usage.last_used(&entry.item.emoji),
                        });
                    }
                }
            }
            Some(cat) if cat != "all" => {
                for (index, entry) in self.items.iter().enumerate() {
                    if entry.item.category != cat {
                        continue;
                    }
                    if let Some(score) = entry.fields.score(query) {
                        candidates.push(EmojiMatch {
                            score,
                            index,
                            usage_count: usage.count(&entry.item.emoji),
                            last_used: usage.last_used(&entry.item.emoji),
                        });
                    }
                }
            }
            _ => {
                for (index, entry) in self.items.iter().enumerate() {
                    if let Some(score) = entry.fields.score(query) {
                        candidates.push(EmojiMatch {
                            score,
                            index,
                            usage_count: usage.count(&entry.item.emoji),
                            last_used: usage.last_used(&entry.item.emoji),
                        });
                    }
                }
            }
        }
        candidates.sort_by(compare_matches);
        candidates.truncate(limit);
        candidates
    }

    /// 读取指定下标的 emoji 条目。
    pub fn item_at(&self, index: usize) -> Option<&EmojiItem> {
        self.items.get(index).map(|entry| &entry.item)
    }

    fn browse_matches(
        &self,
        category: Option<&str>,
        usage: &EmojiUsage,
        limit: usize,
    ) -> Vec<EmojiMatch> {
        match category {
            Some("recent") => {
                let cap = limit.min(RECENT_LIMIT);
                let mut used: Vec<(usize, u64, u64)> = Vec::new();
                for (index, entry) in self.items.iter().enumerate() {
                    let count = usage.count(&entry.item.emoji);
                    if count == 0 {
                        continue;
                    }
                    used.push((index, count, usage.last_used(&entry.item.emoji)));
                }
                used.sort_by(|a, b| {
                    b.2.cmp(&a.2)
                        .then(b.1.cmp(&a.1))
                        .then_with(|| self.items[a.0].item.name.cmp(&self.items[b.0].item.name))
                        .then(a.0.cmp(&b.0))
                });
                used.truncate(cap);
                used.into_iter()
                    .map(|(index, count, last_used)| EmojiMatch {
                        score: 0,
                        index,
                        usage_count: count,
                        last_used,
                    })
                    .collect()
            }
            Some(cat) if cat != "all" => self
                .items
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.item.category == cat)
                .take(limit)
                .map(|(index, entry)| EmojiMatch {
                    score: 0,
                    index,
                    usage_count: usage.count(&entry.item.emoji),
                    last_used: usage.last_used(&entry.item.emoji),
                })
                .collect(),
            _ => self
                .items
                .iter()
                .enumerate()
                .take(limit)
                .map(|(index, entry)| EmojiMatch {
                    score: 0,
                    index,
                    usage_count: usage.count(&entry.item.emoji),
                    last_used: usage.last_used(&entry.item.emoji),
                })
                .collect(),
        }
    }

    fn recent_indexes(&self, usage: &EmojiUsage, cap: usize) -> Vec<usize> {
        let mut used: Vec<(usize, u64, u64)> = Vec::new();
        for (index, entry) in self.items.iter().enumerate() {
            let count = usage.count(&entry.item.emoji);
            if count == 0 {
                continue;
            }
            used.push((index, count, usage.last_used(&entry.item.emoji)));
        }
        used.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.1.cmp(&a.1))
                .then_with(|| self.items[a.0].item.name.cmp(&self.items[b.0].item.name))
                .then(a.0.cmp(&b.0))
        });
        used.truncate(cap);
        used.into_iter().map(|(index, _, _)| index).collect()
    }
}

/// 轻量命中描述，供引擎跨域合并后再按需构造结果行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmojiMatch {
    pub score: u64,
    pub index: usize,
    pub usage_count: u64,
    pub last_used: u64,
}

fn compare_matches(a: &EmojiMatch, b: &EmojiMatch) -> std::cmp::Ordering {
    b.score
        .cmp(&a.score)
        .then_with(|| b.usage_count.cmp(&a.usage_count))
        .then_with(|| b.last_used.cmp(&a.last_used))
        .then_with(|| a.index.cmp(&b.index))
}

/// Emoji 使用记录：`emoji -> { count, lastUsed }`，沿用旧 `usageCounts` 文件结构。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EmojiUsage {
    entries: BTreeMap<String, UsageRecord>,
}

impl EmojiUsage {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(root) = serde_json::from_str::<JsonValue>(&text) else {
            return Self::default();
        };
        let Some(map) = root.as_object() else {
            return Self::default();
        };
        let mut usage = Self::default();
        for (emoji, value) in map {
            let count = value.get("count").and_then(JsonValue::as_u64).unwrap_or(0);
            let last_used = value
                .get("lastUsed")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0);
            if count > 0 || last_used > 0 {
                usage
                    .entries
                    .insert(emoji.clone(), UsageRecord { count, last_used });
            }
        }
        usage
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut root = JsonMap::new();
        for (emoji, record) in &self.entries {
            let mut fields = JsonMap::new();
            fields.insert("count".to_owned(), JsonValue::from(record.count));
            fields.insert("lastUsed".to_owned(), JsonValue::from(record.last_used));
            root.insert(emoji.clone(), JsonValue::Object(fields));
        }
        let mut text = serde_json::to_string_pretty(&JsonValue::Object(root))
            .map_err(|err| format!("serialize emoji usage: {err}"))?;
        text.push('\n');
        atomic_write(path, text.as_bytes())
    }

    pub fn record(&mut self, emoji: &str) -> u64 {
        let now = now_millis();
        let record = self.entries.entry(emoji.to_owned()).or_default();
        record.count += 1;
        record.last_used = now;
        record.count
    }

    pub fn count(&self, emoji: &str) -> u64 {
        self.entries.get(emoji).map_or(0, |record| record.count)
    }

    pub fn last_used(&self, emoji: &str) -> u64 {
        self.entries.get(emoji).map_or(0, |record| record.last_used)
    }
}

fn emoji_file_path(assets_dir: &Path) -> std::path::PathBuf {
    let launcher = assets_dir.join("Launcher").join("emoji.json");
    if launcher.is_file() {
        launcher
    } else {
        assets_dir.join("emoji.json")
    }
}

fn parse_emoji_array(text: &str, source: &str) -> Result<Vec<EmojiItem>, String> {
    let root: JsonValue =
        serde_json::from_str(text).map_err(|err| format!("parse {source}: {err}"))?;
    let entries = root
        .as_array()
        .ok_or_else(|| format!("{source} must be a JSON array"))?;
    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(emoji) = entry.get("emoji").and_then(JsonValue::as_str) else {
            continue;
        };
        if emoji.is_empty() {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        let category = entry
            .get("category")
            .and_then(JsonValue::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or("other")
            .to_owned();
        let keywords = entry
            .get("keywords")
            .and_then(JsonValue::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        items.push(EmojiItem {
            emoji: emoji.to_owned(),
            name,
            keywords,
            category,
        });
    }
    Ok(items)
}

fn merge_emoji(
    items: &mut Vec<EmojiItem>,
    positions: &mut HashMap<String, usize>,
    incoming: Vec<EmojiItem>,
) {
    for item in incoming {
        if let Some(&position) = positions.get(&item.emoji) {
            items[position] = item;
        } else {
            positions.insert(item.emoji.clone(), items.len());
            items.push(item);
        }
    }
}

fn build_fields(item: &EmojiItem) -> Vec<Field> {
    let mut fields = Vec::new();
    if !item.name.is_empty() {
        fields.push(Field::new(&item.name, WEIGHT_PRIMARY));
    }
    for keyword in &item.keywords {
        if !keyword.is_empty() {
            fields.push(Field::new(keyword, WEIGHT_SECONDARY));
        }
    }
    if !item.category.is_empty() {
        fields.push(Field::new(&item.category, WEIGHT_TERTIARY));
    }
    fields.push(Field::new(&item.emoji, WEIGHT_TERTIARY));
    fields
}

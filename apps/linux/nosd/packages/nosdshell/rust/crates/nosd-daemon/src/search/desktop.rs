//! XDG `.desktop` 索引器：轻量 `[Desktop Entry]` 解析、目录扫描与覆盖、
//! DDE 11 分类映射、Exec 占位符清理和应用使用频次/置顶持久化。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map as JsonMap, Value as JsonValue};

use super::matcher::{Field, WEIGHT_PRIMARY, WEIGHT_SECONDARY, WEIGHT_TERTIARY};

/// DDE 启动器的 11 个分类桶，顺序与 `ApplicationsProvider.qml` 一致。
pub const DDE_CATEGORIES: [&str; 11] = [
    "Internet",
    "Chat",
    "Music",
    "Video",
    "Graphics",
    "Game",
    "Office",
    "Reading",
    "Development",
    "System",
    "Others",
];

/// locale 键（`""` 为默认值，其余为规范化后的 `zh_CN` 等）到本地化文本的映射。
pub type LocalizedTextMap = BTreeMap<String, String>;
/// locale 键到关键词列表的映射。
pub type LocalizedKeywordsMap = BTreeMap<String, Vec<String>>;

/// `.desktop` 文件的原始解析结果（尚未做 NoDisplay/Hidden/TryExec/OnlyShowIn 过滤）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedDesktopEntry {
    pub name: LocalizedTextMap,
    pub generic_name: LocalizedTextMap,
    pub comment: LocalizedTextMap,
    pub keywords: LocalizedKeywordsMap,
    pub icon: String,
    /// 已清理字段码（`%U`、`%f` 等）的 Exec 值。
    pub exec: String,
    pub try_exec: String,
    pub path: String,
    pub terminal: bool,
    pub categories: Vec<String>,
    pub no_display: bool,
    pub hidden: bool,
    pub entry_type: String,
    pub startup_wm_class: String,
    pub actions: Vec<String>,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
}

/// 过滤后可供启动器搜索的桌面应用条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry {
    pub id: String,
    pub desktop_file: PathBuf,
    pub name: LocalizedTextMap,
    pub generic_name: LocalizedTextMap,
    pub comment: LocalizedTextMap,
    pub keywords: LocalizedKeywordsMap,
    pub icon: String,
    pub exec: String,
    pub try_exec: String,
    pub path: String,
    pub terminal: bool,
    pub categories: Vec<String>,
    pub no_display: bool,
    pub hidden: bool,
    pub entry_type: String,
    pub startup_wm_class: String,
    pub actions: Vec<String>,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    pub dde_category: &'static str,
}

/// 解析 `.desktop` 文本中的 `[Desktop Entry]` 组，忽略其余组与注释。
pub fn parse_desktop_entry(text: &str) -> ParsedDesktopEntry {
    let mut parsed = ParsedDesktopEntry::default();
    let mut in_desktop_entry = false;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r').trim_start_matches('\u{feff}');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let group = &trimmed[1..trimmed.len() - 1];
            in_desktop_entry = group.trim() == "Desktop Entry";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let value = raw_value.trim();

        match key {
            "Name" => {
                parsed.name.insert(String::new(), unescape_string(value));
            }
            "GenericName" => {
                parsed
                    .generic_name
                    .insert(String::new(), unescape_string(value));
            }
            "Comment" => {
                parsed.comment.insert(String::new(), unescape_string(value));
            }
            "Keywords" => {
                parsed.keywords.insert(String::new(), parse_list(value));
            }
            "Icon" => parsed.icon = unescape_string(value),
            "Exec" => parsed.exec = clean_exec(value),
            "TryExec" => parsed.try_exec = unescape_string(value),
            "Path" => parsed.path = unescape_string(value),
            "Terminal" => parsed.terminal = parse_bool(value),
            "Categories" => parsed.categories = parse_list(value),
            "NoDisplay" => parsed.no_display = parse_bool(value),
            "Hidden" => parsed.hidden = parse_bool(value),
            "Type" => parsed.entry_type = value.to_owned(),
            "StartupWMClass" => parsed.startup_wm_class = unescape_string(value),
            "Actions" => parsed.actions = parse_list(value),
            "OnlyShowIn" => parsed.only_show_in = parse_list(value),
            "NotShowIn" => parsed.not_show_in = parse_list(value),
            other => {
                let Some((base, locale)) = split_localized_key(other) else {
                    continue;
                };
                let locale = normalize_locale(locale);
                match base {
                    "Name" => {
                        parsed.name.insert(locale, unescape_string(value));
                    }
                    "GenericName" => {
                        parsed.generic_name.insert(locale, unescape_string(value));
                    }
                    "Comment" => {
                        parsed.comment.insert(locale, unescape_string(value));
                    }
                    "Keywords" => {
                        parsed.keywords.insert(locale, parse_list(value));
                    }
                    _ => {}
                }
            }
        }
    }
    parsed
}

/// 清理 freedesktop Exec 字段码（`%f %F %u %U %d %D %n %N %i %c %k %v %m` 与 `%%`）。
pub fn clean_exec(raw: &str) -> String {
    let mut out = String::new();
    for token in raw.split_whitespace() {
        let mut cleaned = String::with_capacity(token.len());
        let mut chars = token.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '%' {
                match chars.peek().copied() {
                    Some('%') => {
                        cleaned.push('%');
                        chars.next();
                    }
                    Some(code) if is_exec_field_code(code) => {
                        chars.next();
                    }
                    _ => cleaned.push('%'),
                }
            } else {
                cleaned.push(ch);
            }
        }
        if cleaned.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&cleaned);
    }
    out
}

/// 将清理后的 Exec 按 shell 引号规则拆成 argv，供前端启动路径直接使用。
pub fn parse_exec_command(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut chars = exec.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                    has_token = true;
                }
            }
            Some('"') => {
                if ch == '"' {
                    quote = None;
                } else if ch == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        has_token = true;
                    } else {
                        current.push('\\');
                    }
                } else {
                    current.push(ch);
                    has_token = true;
                }
            }
            _ => {
                if ch.is_whitespace() {
                    if has_token {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                } else if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    has_token = true;
                } else if ch == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        has_token = true;
                    }
                } else {
                    current.push(ch);
                    has_token = true;
                }
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// 规范化 locale：去掉 `.UTF-8` 编码后缀、`-` 统一为 `_`，保留 `@modifier`。
pub fn normalize_locale(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let without_modifier = match trimmed.split_once('@') {
        Some((base, modifier)) => format!("{base}@{modifier}"),
        None => trimmed.to_owned(),
    };
    let base = without_modifier
        .split('.')
        .next()
        .unwrap_or(without_modifier.as_str());
    base.replace('-', "_")
}

/// 按 locale 选择本地化文本：完整 locale（`zh_CN`）> 语言（`zh`）> 默认值。
pub fn localized<'a>(map: &'a LocalizedTextMap, locale: &str) -> Option<&'a str> {
    for candidate in locale_candidates(locale) {
        if let Some((_, value)) = map
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(&candidate))
        {
            return Some(value.as_str());
        }
    }
    map.get("").map(String::as_str)
}

/// 按 locale 选择本地化关键词列表，回退规则同 [`localized`]。
pub fn localized_keywords<'a>(
    map: &'a LocalizedKeywordsMap,
    locale: &str,
) -> Option<&'a [String]> {
    for candidate in locale_candidates(locale) {
        if let Some((_, value)) = map
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(&candidate))
        {
            return Some(value.as_slice());
        }
    }
    map.get("").map(Vec::as_slice)
}

/// 将 freedesktop Categories 映射为 DDE 11 分类桶，规则与 `ApplicationsProvider.qml`
/// 的 `getDDECategory` 完全一致：单分类直接映射，多分类取出现最多的映射桶
/// （平票保留先达到最大值的桶），忽略未映射项。
pub fn dde_category(categories: &[String]) -> &'static str {
    if categories.is_empty() {
        return "Others";
    }
    if categories.len() == 1 {
        return map_dde_category(&categories[0]).unwrap_or("Others");
    }
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    let mut best = "Others";
    let mut best_count = 0usize;
    for category in categories {
        let Some(mapped) = map_dde_category(category) else {
            continue;
        };
        if mapped == "Others" {
            continue;
        }
        let slot = match counts.iter_mut().find(|(name, _)| *name == mapped) {
            Some(slot) => slot,
            None => {
                counts.push((mapped, 0));
                let len = counts.len();
                &mut counts[len - 1]
            }
        };
        slot.1 += 1;
        if slot.1 > best_count {
            best_count = slot.1;
            best = mapped;
        }
    }
    best
}

/// 按 DDE 分类过滤：`all` 匹配全部，其余匹配主分类桶。
pub fn matches_dde_category(categories: &[String], category: &str) -> bool {
    if category == "all" {
        return true;
    }
    dde_category(categories) == category
}

/// 扫描全部 applications 目录并返回去重后的可见应用条目。
///
/// `applications_dirs` 按优先级从高到低排列：高优先级目录中的同名 desktop id
/// 遮蔽低优先级条目（包括 `Hidden=true` 的遮蔽条目）。目录不存在时跳过。
pub fn scan_applications(applications_dirs: &[PathBuf], desktops: &[String]) -> Vec<DesktopEntry> {
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    for dir in applications_dirs {
        let mut files = Vec::new();
        walk_desktop_files(dir, &mut files);
        for file in files {
            let Some(id) = desktop_id(dir, &file) else {
                continue;
            };
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&file) else {
                continue;
            };
            let parsed = parse_desktop_entry(&content);
            let Some(entry) = build_entry(parsed, id, file, desktops) else {
                continue;
            };
            entries.push(entry);
        }
    }
    entries
}

/// 记录各 applications 目录的 mtime，用于按需检测目录级增删变化。
pub fn applications_stamp(applications_dirs: &[PathBuf]) -> Vec<Option<SystemTime>> {
    applications_dirs
        .iter()
        .map(|dir| fs::metadata(dir).ok().and_then(|meta| meta.modified().ok()))
        .collect()
}

/// 从条目与 locale 构造匹配器字段：名称/别名/关键词/描述/命令行/ID/分类。
pub fn entry_fields(entry: &DesktopEntry, locale: &str) -> Vec<Field> {
    let mut fields = Vec::new();
    if let Some(name) = localized(&entry.name, locale) {
        if !name.is_empty() {
            fields.push(Field::new(name, WEIGHT_PRIMARY));
        }
    }
    if let Some(generic_name) = localized(&entry.generic_name, locale) {
        if !generic_name.is_empty() {
            fields.push(Field::new(generic_name, WEIGHT_SECONDARY));
        }
    }
    if let Some(keywords) = localized_keywords(&entry.keywords, locale) {
        for keyword in keywords {
            if !keyword.is_empty() {
                fields.push(Field::new(keyword, WEIGHT_SECONDARY));
            }
        }
    }
    if let Some(comment) = localized(&entry.comment, locale) {
        if !comment.is_empty() {
            fields.push(Field::new(comment, WEIGHT_TERTIARY));
        }
    }
    if !entry.exec.is_empty() {
        fields.push(Field::new(&entry.exec, WEIGHT_TERTIARY));
    }
    let id_stem = entry.id.strip_suffix(".desktop").unwrap_or(&entry.id);
    fields.push(Field::new(id_stem, WEIGHT_TERTIARY));
    fields.push(Field::new(entry.dde_category, WEIGHT_TERTIARY));
    fields
}

/// 单条使用记录。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageRecord {
    pub count: u64,
    pub last_used: u64,
}

/// 应用启动频次与置顶记录，持久化为 JSON。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherUsage {
    entries: BTreeMap<String, UsageRecord>,
    pinned: Vec<String>,
}

impl LauncherUsage {
    /// 从 `$XDG_CACHE_HOME/nosdshell/launcher-usage.json` 加载；缺失或损坏时按空记录处理。
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(root) = serde_json::from_str::<JsonValue>(&text) else {
            return Self::default();
        };
        let mut usage = Self::default();
        if let Some(entries) = root.get("usage").and_then(JsonValue::as_object) {
            for (id, value) in entries {
                let count = value.get("count").and_then(JsonValue::as_u64).unwrap_or(0);
                let last_used = value
                    .get("lastUsed")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0);
                if count > 0 || last_used > 0 {
                    usage
                        .entries
                        .insert(id.clone(), UsageRecord { count, last_used });
                }
            }
        }
        if let Some(pinned) = root.get("pinned").and_then(JsonValue::as_array) {
            for item in pinned {
                let Some(id) = item.as_str() else {
                    continue;
                };
                if !usage.pinned.iter().any(|existing| existing == id) {
                    usage.pinned.push(id.to_owned());
                }
            }
        }
        usage
    }

    /// 原子写盘；任何 IO 失败都会返回错误而不是静默忽略。
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = self.to_json()?;
        atomic_write(path, text.as_bytes())
    }

    pub fn record(&mut self, id: &str) -> u64 {
        let now = now_millis();
        let record = self.entries.entry(id.to_owned()).or_default();
        record.count += 1;
        record.last_used = now;
        record.count
    }

    pub fn count(&self, id: &str) -> u64 {
        self.entries.get(id).map_or(0, |record| record.count)
    }

    pub fn last_used(&self, id: &str) -> u64 {
        self.entries.get(id).map_or(0, |record| record.last_used)
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.iter().any(|existing| existing == id)
    }

    pub fn pinned(&self) -> &[String] {
        &self.pinned
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        if pinned {
            if !self.is_pinned(id) {
                self.pinned.push(id.to_owned());
            }
        } else {
            self.pinned.retain(|existing| existing != id);
        }
    }

    fn to_json(&self) -> Result<String, String> {
        let mut usage = JsonMap::new();
        for (id, record) in &self.entries {
            let mut fields = JsonMap::new();
            fields.insert("count".to_owned(), JsonValue::from(record.count));
            fields.insert("lastUsed".to_owned(), JsonValue::from(record.last_used));
            usage.insert(id.clone(), JsonValue::Object(fields));
        }
        let mut root = JsonMap::new();
        root.insert("usage".to_owned(), JsonValue::Object(usage));
        root.insert(
            "pinned".to_owned(),
            JsonValue::Array(
                self.pinned
                    .iter()
                    .map(|id| JsonValue::from(id.as_str()))
                    .collect(),
            ),
        );
        let mut text = serde_json::to_string_pretty(&JsonValue::Object(root))
            .map_err(|err| format!("serialize launcher usage: {err}"))?;
        text.push('\n');
        Ok(text)
    }
}

/// 同目录临时文件 + rename 的原子写盘，供 launcher/emoji 使用记录共用。
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create cache dir {}: {err}", parent.display()))?;
        }
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("invalid cache path: {}", path.display()))?;
    let tmp = path.with_file_name(format!("{}.tmp", file_name.to_string_lossy()));
    fs::write(&tmp, bytes).map_err(|err| format!("write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("rename {} -> {}: {err}", tmp.display(), path.display())
    })
}

fn build_entry(
    parsed: ParsedDesktopEntry,
    id: String,
    desktop_file: PathBuf,
    desktops: &[String],
) -> Option<DesktopEntry> {
    if parsed.entry_type != "Application" {
        return None;
    }
    if parsed.no_display || parsed.hidden {
        return None;
    }
    if parsed
        .name
        .get("")
        .map_or(true, |name| name.trim().is_empty())
    {
        return None;
    }
    if parsed.exec.trim().is_empty() {
        return None;
    }
    if !desktops.is_empty() {
        if !parsed.only_show_in.is_empty()
            && !parsed.only_show_in.iter().any(|entry_desktop| {
                desktops
                    .iter()
                    .any(|current| entry_desktop.eq_ignore_ascii_case(current))
            })
        {
            return None;
        }
        if parsed.not_show_in.iter().any(|entry_desktop| {
            desktops
                .iter()
                .any(|current| entry_desktop.eq_ignore_ascii_case(current))
        }) {
            return None;
        }
    }
    if !parsed.try_exec.is_empty() && !executable_exists(&parsed.try_exec) {
        return None;
    }

    let dde_category = dde_category(&parsed.categories);
    Some(DesktopEntry {
        id,
        desktop_file,
        name: parsed.name,
        generic_name: parsed.generic_name,
        comment: parsed.comment,
        keywords: parsed.keywords,
        icon: parsed.icon,
        exec: parsed.exec,
        try_exec: parsed.try_exec,
        path: parsed.path,
        terminal: parsed.terminal,
        categories: parsed.categories,
        no_display: parsed.no_display,
        hidden: parsed.hidden,
        entry_type: parsed.entry_type,
        startup_wm_class: parsed.startup_wm_class,
        actions: parsed.actions,
        only_show_in: parsed.only_show_in,
        not_show_in: parsed.not_show_in,
        dde_category,
    })
}

fn walk_desktop_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            walk_desktop_files(&path, out);
        } else if name.ends_with(".desktop") {
            out.push(path);
        }
    }
}

fn desktop_id(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut segments = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => segments.push(part.to_str()?.to_owned()),
            _ => return None,
        }
    }
    if segments.is_empty() {
        return None;
    }
    let joined = segments.join("-");
    if joined.ends_with(".desktop") {
        Some(joined)
    } else {
        None
    }
}

fn map_dde_category(category: &str) -> Option<&'static str> {
    let lower = category.trim().to_ascii_lowercase();
    match lower.as_str() {
        "network" | "webbrowser" | "email" => Some("Internet"),
        "instantmessaging" | "chat" => Some("Chat"),
        "audio" | "music" | "player" => Some("Music"),
        "video" | "audiovideo" => Some("Video"),
        "graphics" | "2dgraphics" | "3dgraphics" | "photography" => Some("Graphics"),
        "game" | "actiongame" | "adventuregame" | "arcadegame" | "boardgame" => Some("Game"),
        "office" | "wordprocessor" | "spreadsheet" | "science" | "education" => Some("Office"),
        "news" | "translation" => Some("Reading"),
        "development" | "ide" | "webdevelopment" => Some("Development"),
        "system" | "settings" | "utility" | "filemanager" | "terminalemulator" => Some("System"),
        _ => None,
    }
}

fn executable_exists(program: &str) -> bool {
    let path = Path::new(program);
    if program.contains('/') {
        return is_executable_file(path);
    }
    let Some(path_env) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_env).any(|dir| is_executable_file(&dir.join(program)))
}

fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

fn locale_candidates(locale: &str) -> Vec<String> {
    let normalized = normalize_locale(locale);
    let mut candidates = Vec::new();
    if !normalized.is_empty() {
        candidates.push(normalized.clone());
    }
    let language = normalized
        .split(['_', '@'])
        .next()
        .unwrap_or("")
        .to_owned();
    if !language.is_empty() && !candidates.iter().any(|key| key.eq_ignore_ascii_case(&language)) {
        candidates.push(language);
    }
    candidates
}

fn split_localized_key(key: &str) -> Option<(&str, &str)> {
    let open = key.find('[')?;
    if !key.ends_with(']') {
        return None;
    }
    let base = key[..open].trim();
    let locale = key[open + 1..key.len() - 1].trim();
    if base.is_empty() || locale.is_empty() {
        return None;
    }
    Some((base, locale))
}

fn parse_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(';') {
        let item = unescape_string(part.trim());
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn parse_bool(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

fn unescape_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_exec_field_code(ch: char) -> bool {
    matches!(
        ch,
        'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'i' | 'c' | 'k' | 'v' | 'm'
    )
}

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

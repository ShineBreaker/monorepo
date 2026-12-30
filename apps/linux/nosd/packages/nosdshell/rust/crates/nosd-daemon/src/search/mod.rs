//! `nosd-daemon` 原生搜索引擎：应用、设置与 Emoji 的模糊搜索、使用频次持久化、
//! `search.apps` 状态 topic 与 `search.*` RPC 注册。
//!
//! 设置索引与 Emoji 列表严格延迟加载：引擎构造时不读文件，首次对应域查询才
//! 加载进内存；`search.apps` 由 `reload_apps` / 按需刷新 / RPC 入口维护并发布。

pub mod desktop;
pub mod emoji;
pub mod matcher;
pub mod settings_index;

use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

use nosd_protocol::{Call, Reply, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply, RpcContext};

use desktop::{DesktopEntry, LauncherUsage};
use emoji::{EmojiIndex, EmojiItem, EmojiMatch, EmojiUsage};
use matcher::{score_field_slices, FieldMeta, FieldText, Query, DEFAULT_LIMIT};
use settings_index::{SettingsIndex, SettingsMatch, SettingsRow};

/// 启动器应用列表 topic 名称。
pub const TOPIC_APPS: &str = "search.apps";

/// 搜索引擎配置；测试可注入全部路径与 locale。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    /// 按优先级从高到低排列的 `applications/` 目录列表。
    pub applications_dirs: Vec<PathBuf>,
    /// 含 `settings-search-index.json`、`Launcher/emoji.json`、`Translations/` 的资产根目录。
    pub assets_dir: PathBuf,
    /// `$XDG_CACHE_HOME/nosdshell` 等价目录，存放 launcher-usage.json 与 emoji_usage.json。
    pub cache_dir: PathBuf,
    /// 默认应用本地化 locale（如 `zh_CN`）。
    pub locale: String,
    /// 当前桌面名列表（`XDG_CURRENT_DESKTOP` 按 `:` 拆分），用于 OnlyShowIn/NotShowIn。
    pub desktops: Vec<String>,
    /// 可选用户 emoji 覆盖文件（与 `nosdshell/emoji.json` 覆盖约定对齐）。
    pub user_emoji_path: Option<PathBuf>,
}

impl SearchOptions {
    pub fn from_env() -> Self {
        let applications_dirs = default_applications_dirs();
        let assets_dir = env::var_os("NOSD_ASSETS_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_assets_dir);
        let cache_dir = default_cache_dir();
        let locale = env_locale();
        let desktops = env_desktops();
        let user_emoji_path = default_user_emoji_path();
        Self {
            applications_dirs,
            assets_dir,
            cache_dir,
            locale,
            desktops,
            user_emoji_path,
        }
    }

    pub fn with_applications_dirs<I, P>(mut self, dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        self.applications_dirs = dirs.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = dir.into();
        self
    }

    pub fn with_cache_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = dir.into();
        self
    }

    pub fn with_locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = locale.into();
        self
    }

    pub fn with_desktops<I, S>(mut self, desktops: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.desktops = desktops.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_user_emoji_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.user_emoji_path = Some(path.into());
        self
    }

    pub fn without_user_emoji(mut self) -> Self {
        self.user_emoji_path = None;
        self
    }

    pub fn launcher_usage_path(&self) -> PathBuf {
        self.cache_dir.join("launcher-usage.json")
    }

    pub fn emoji_usage_path(&self) -> PathBuf {
        self.cache_dir.join("emoji_usage.json")
    }
}

/// 搜索引擎 TOML 无关的查询范围。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryScope {
    Apps,
    Settings,
    Emoji,
    All,
}

impl QueryScope {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "apps" => Some(Self::Apps),
            "settings" => Some(Self::Settings),
            "emoji" => Some(Self::Emoji),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRequest {
    pub scope: QueryScope,
    pub query: String,
    pub category: Option<String>,
    pub limit: Option<usize>,
    pub locale: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueryResponse {
    pub items: Vec<Value>,
    pub elapsed_us: u64,
}

/// 一次应用索引重载的结果：rev 与 `search.apps` topic 的完整状态。
#[derive(Clone, Debug, PartialEq)]
pub struct AppSnapshot {
    pub rev: u64,
    pub state: Value,
}

/// 可跨线程共享的搜索引擎句柄。
#[derive(Clone)]
pub struct SearchEngine {
    options: Arc<SearchOptions>,
    state: Arc<Mutex<SearchState>>,
}

struct SearchState {
    apps: Option<AppIndex>,
    apps_rev: u64,
    settings: Option<SettingsIndex>,
    emoji: Option<EmojiIndex>,
    launcher_usage: LauncherUsage,
    launcher_usage_loaded: bool,
    emoji_usage: EmojiUsage,
    emoji_usage_loaded: bool,
}

struct AppIndex {
    entries: Vec<DesktopEntry>,
    stamp: Vec<Option<SystemTime>>,
    locale_fields: HashMap<String, LocaleFieldIndex>,
}

struct LocaleFieldIndex {
    metas: Vec<FieldMeta>,
    texts: Vec<FieldText>,
    entries: Vec<AppFieldMeta>,
}

struct AppFieldMeta {
    start: usize,
    len: usize,
    ascii_mask: u128,
    byte_bloom: u64,
}

struct AppBrowseKey {
    index: usize,
    pinned: bool,
    count: u64,
    name_lower: String,
}

struct AppMatch {
    index: usize,
    score: u64,
    pinned: bool,
    count: u64,
}

enum PendingSource {
    App(AppMatch),
    Settings(SettingsMatch),
    Emoji(EmojiMatch),
}

impl SearchEngine {
    pub fn new(options: SearchOptions) -> Self {
        Self {
            options: Arc::new(options),
            state: Arc::new(Mutex::new(SearchState {
                apps: None,
                apps_rev: 0,
                settings: None,
                emoji: None,
                launcher_usage: LauncherUsage::default(),
                launcher_usage_loaded: false,
                emoji_usage: EmojiUsage::default(),
                emoji_usage_loaded: false,
            })),
        }
    }

    pub fn from_env() -> Self {
        Self::new(SearchOptions::from_env())
    }

    pub fn options(&self) -> &SearchOptions {
        &self.options
    }

    fn lock(&self) -> MutexGuard<'_, SearchState> {
        self.state.lock().expect("search lock poisoned")
    }

    /// 强制重新扫描 applications 目录并重读使用记录，返回新的 topic 快照。
    pub fn reload_apps(&self) -> AppSnapshot {
        let mut state = self.lock();
        self.load_apps_locked(&mut state)
    }

    /// 按需刷新：仅在 applications 目录 mtime 变化或尚未加载时重载。
    pub fn refresh_apps_if_stale(&self) -> Option<AppSnapshot> {
        let mut state = self.lock();
        let stale = match &state.apps {
            None => true,
            Some(apps) => {
                desktop::applications_stamp(&self.options.applications_dirs) != apps.stamp
            }
        };
        if !stale {
            return None;
        }
        Some(self.load_apps_locked(&mut state))
    }

    /// 确保应用索引已加载并返回当前快照。
    pub fn apps_snapshot(&self) -> AppSnapshot {
        let mut state = self.lock();
        if state.apps.is_none() {
            self.load_apps_locked(&mut state)
        } else {
            let value = self.build_apps_state(&state, &self.options.locale);
            AppSnapshot {
                rev: state.apps_rev,
                state: value,
            }
        }
    }

    pub fn settings_loaded(&self) -> bool {
        self.lock().settings.is_some()
    }

    pub fn emoji_loaded(&self) -> bool {
        self.lock().emoji.is_some()
    }

    /// 统一查询入口；`elapsed_us` 覆盖索引加载（仅首次）与结果 Value 组装。
    pub fn query(&self, request: &QueryRequest) -> Result<QueryResponse, String> {
        let started = Instant::now();
        let limit = request.limit.unwrap_or(DEFAULT_LIMIT);
        let locale = request
            .locale
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(self.options.locale.as_str());
        let parsed = Query::parse(&request.query);
        let category = request.category.as_deref();
        let mut state = self.lock();

        let mut pending: Vec<(u64, u8, usize, PendingSource)> = Vec::new();
        if limit > 0 {
            match request.scope {
                QueryScope::Apps => {
                    let matches =
                        self.search_apps_locked(&mut state, &parsed, category, locale, limit);
                    for (index, item) in matches.into_iter().enumerate() {
                        pending.push((item.score, 0, index, PendingSource::App(item)));
                    }
                }
                QueryScope::Settings => {
                    let matches =
                        self.search_settings_locked(&mut state, &parsed, locale, limit)?;
                    for (index, item) in matches.into_iter().enumerate() {
                        pending.push((item.score, 1, index, PendingSource::Settings(item)));
                    }
                }
                QueryScope::Emoji => {
                    let matches =
                        self.search_emoji_locked(&mut state, &parsed, category, limit)?;
                    for (index, item) in matches.into_iter().enumerate() {
                        pending.push((item.score, 2, index, PendingSource::Emoji(item)));
                    }
                }
                QueryScope::All => {
                    if parsed.is_empty() {
                        // 空查询的 all 等价于启动器默认应用浏览列表。
                        let matches =
                            self.search_apps_locked(&mut state, &parsed, category, locale, limit);
                        for (index, item) in matches.into_iter().enumerate() {
                            pending.push((item.score, 0, index, PendingSource::App(item)));
                        }
                    } else {
                        let app_matches =
                            self.search_apps_locked(&mut state, &parsed, category, locale, limit);
                        let settings_matches =
                            self.search_settings_locked(&mut state, &parsed, locale, limit)?;
                        let emoji_matches =
                            self.search_emoji_locked(&mut state, &parsed, None, limit)?;
                        for (index, item) in app_matches.into_iter().enumerate() {
                            pending.push((item.score, 0, index, PendingSource::App(item)));
                        }
                        for (index, item) in settings_matches.into_iter().enumerate() {
                            pending.push((item.score, 1, index, PendingSource::Settings(item)));
                        }
                        for (index, item) in emoji_matches.into_iter().enumerate() {
                            pending.push((item.score, 2, index, PendingSource::Emoji(item)));
                        }
                    }
                }
            }
        }
        if request.scope == QueryScope::All && !parsed.is_empty() {
            pending.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            pending.truncate(limit);
        } else {
            pending.truncate(limit);
        }
        let items: Vec<Value> = pending
            .into_iter()
            .filter_map(|(score, _, _, source)| self.build_item(&state, locale, score, source))
            .collect();
        let elapsed_us = started.elapsed().as_micros() as u64;
        Ok(QueryResponse { items, elapsed_us })
    }

    pub fn record_launch(&self, id: &str) -> Result<u64, String> {
        if id.trim().is_empty() {
            return Err("id must not be empty".to_owned());
        }
        let path = self.options.launcher_usage_path();
        let mut state = self.lock();
        if !state.launcher_usage_loaded {
            state.launcher_usage = LauncherUsage::load(&path);
            state.launcher_usage_loaded = true;
        }
        let mut next = state.launcher_usage.clone();
        let count = next.record(id);
        next.save(&path)?;
        state.launcher_usage = next;
        Ok(count)
    }

    pub fn record_emoji(&self, emoji: &str) -> Result<u64, String> {
        if emoji.is_empty() {
            return Err("emoji must not be empty".to_owned());
        }
        let path = self.options.emoji_usage_path();
        let mut state = self.lock();
        if !state.emoji_usage_loaded {
            state.emoji_usage = EmojiUsage::load(&path);
            state.emoji_usage_loaded = true;
        }
        let mut next = state.emoji_usage.clone();
        let count = next.record(emoji);
        next.save(&path)?;
        state.emoji_usage = next;
        Ok(count)
    }

    fn load_apps_locked(&self, state: &mut SearchState) -> AppSnapshot {
        let entries =
            desktop::scan_applications(&self.options.applications_dirs, &self.options.desktops);
        let stamp = desktop::applications_stamp(&self.options.applications_dirs);
        state.launcher_usage = LauncherUsage::load(&self.options.launcher_usage_path());
        state.launcher_usage_loaded = true;
        state.apps = Some(AppIndex {
            entries,
            stamp,
            locale_fields: HashMap::new(),
        });
        state.apps_rev += 1;
        let value = self.build_apps_state(state, &self.options.locale);
        AppSnapshot {
            rev: state.apps_rev,
            state: value,
        }
    }

    fn build_apps_state(&self, state: &SearchState, locale: &str) -> Value {
        let Some(apps) = &state.apps else {
            return Value::object([
                ("ready", Value::Bool(false)),
                ("count", Value::Unsigned(0)),
                ("locale", Value::from(locale)),
                ("rows", Value::Array(Vec::new())),
            ]);
        };
        let usage = &state.launcher_usage;
        let mut order: Vec<AppBrowseKey> = apps
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| AppBrowseKey {
                index,
                pinned: usage.is_pinned(&entry.id),
                count: usage.count(&entry.id),
                name_lower: localized_name_lower(entry, locale),
            })
            .collect();
        order.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.count.cmp(&a.count))
                .then(a.name_lower.cmp(&b.name_lower))
                .then_with(|| apps.entries[a.index].id.cmp(&apps.entries[b.index].id))
        });
        let rows: Vec<Value> = order
            .iter()
            .map(|key| {
                let entry = &apps.entries[key.index];
                app_value(entry, locale, key.count, key.pinned, None)
            })
            .collect();
        let count = rows.len() as u64;
        Value::object([
            ("ready", Value::Bool(true)),
            ("count", Value::Unsigned(count)),
            ("locale", Value::from(locale)),
            ("rows", Value::Array(rows)),
        ])
    }

    fn ensure_app_locale_fields(index: &mut AppIndex, locale: &str) -> String {
        let locale_key = desktop::normalize_locale(locale);
        if !index.locale_fields.contains_key(&locale_key) {
            let mut metas = Vec::new();
            let mut texts = Vec::new();
            let mut entries_meta = Vec::with_capacity(index.entries.len());
            for entry in &index.entries {
                let start = metas.len();
                let mut ascii_mask = 0u128;
                let mut byte_bloom = 0u64;
                for field in desktop::entry_fields(entry, locale) {
                    ascii_mask |= field.ascii_mask();
                    byte_bloom |= field.bloom();
                    let (meta, text) = field.into_parts();
                    metas.push(meta);
                    texts.push(text);
                }
                entries_meta.push(AppFieldMeta {
                    start,
                    len: metas.len() - start,
                    ascii_mask,
                    byte_bloom,
                });
            }
            index.locale_fields.insert(
                locale_key.clone(),
                LocaleFieldIndex {
                    metas,
                    texts,
                    entries: entries_meta,
                },
            );
        }
        locale_key
    }

    fn search_apps_locked(
        &self,
        state: &mut SearchState,
        query: &Query,
        category: Option<&str>,
        locale: &str,
        limit: usize,
    ) -> Vec<AppMatch> {
        if limit == 0 {
            return Vec::new();
        }
        if state.apps.is_none() {
            self.load_apps_locked(state);
        }
        let locale_key = {
            let apps = state.apps.as_mut().expect("apps loaded above");
            Self::ensure_app_locale_fields(apps, locale)
        };
        let apps = state.apps.as_ref().expect("apps loaded above");
        let prepared = apps
            .locale_fields
            .get(&locale_key)
            .expect("locale fields prepared above");
        let usage = &state.launcher_usage;
        let category = category
            .map(str::trim)
            .filter(|value| !value.is_empty() && *value != "all");

        if query.is_empty() {
            let mut browse: Vec<AppBrowseKey> = Vec::new();
            for (index, entry) in apps.entries.iter().enumerate() {
                if let Some(cat) = category {
                    if !desktop::matches_dde_category(&entry.categories, cat) {
                        continue;
                    }
                }
                browse.push(AppBrowseKey {
                    index,
                    pinned: usage.is_pinned(&entry.id),
                    count: usage.count(&entry.id),
                    name_lower: localized_name_lower(entry, locale),
                });
            }
            browse.sort_by(|a, b| {
                b.pinned
                    .cmp(&a.pinned)
                    .then(b.count.cmp(&a.count))
                    .then(a.name_lower.cmp(&b.name_lower))
                    .then_with(|| apps.entries[a.index].id.cmp(&apps.entries[b.index].id))
            });
            browse.truncate(limit);
            return browse
                .into_iter()
                .map(|key| AppMatch {
                    index: key.index,
                    score: 0,
                    pinned: key.pinned,
                    count: key.count,
                })
                .collect();
        }

        let mut matches: Vec<AppMatch> = Vec::new();
        for (index, entry) in apps.entries.iter().enumerate() {
            if let Some(cat) = category {
                if !desktop::matches_dde_category(&entry.categories, cat) {
                    continue;
                }
            }
            let meta = &prepared.entries[index];
            let end = meta.start + meta.len;
            let Some(score) = score_field_slices(
                query,
                &prepared.metas[meta.start..end],
                &prepared.texts[meta.start..end],
                meta.ascii_mask,
                meta.byte_bloom,
            ) else {
                continue;
            };
            matches.push(AppMatch {
                index,
                score,
                pinned: usage.is_pinned(&entry.id),
                count: usage.count(&entry.id),
            });
        }
        matches.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.score.cmp(&a.score))
                .then(b.count.cmp(&a.count))
                .then(a.index.cmp(&b.index))
        });
        matches.truncate(limit);
        matches
    }

    fn search_settings_locked(
        &self,
        state: &mut SearchState,
        query: &Query,
        locale: &str,
        limit: usize,
    ) -> Result<Vec<SettingsMatch>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if state.settings.is_none() {
            state.settings = Some(SettingsIndex::load(&self.options.assets_dir)?);
        }
        let settings = state.settings.as_mut().expect("settings loaded above");
        settings.search_matches(query, locale, limit)
    }

    fn search_emoji_locked(
        &self,
        state: &mut SearchState,
        query: &Query,
        category: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EmojiMatch>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if !state.emoji_usage_loaded {
            state.emoji_usage = EmojiUsage::load(&self.options.emoji_usage_path());
            state.emoji_usage_loaded = true;
        }
        if state.emoji.is_none() {
            state.emoji = Some(EmojiIndex::load(
                &self.options.assets_dir,
                self.options.user_emoji_path.as_deref(),
            )?);
        }
        let emoji = state.emoji.as_ref().expect("emoji loaded above");
        Ok(emoji.search_matches(query, category, &state.emoji_usage, limit))
    }

    fn build_item(
        &self,
        state: &SearchState,
        locale: &str,
        score: u64,
        source: PendingSource,
    ) -> Option<Value> {
        match source {
            PendingSource::App(item) => {
                let apps = state.apps.as_ref()?;
                let entry = apps.entries.get(item.index)?;
                Some(app_value(entry, locale, item.count, item.pinned, Some(score)))
            }
            PendingSource::Settings(item) => {
                let settings = state.settings.as_ref()?;
                let row = settings.row_at(locale, item.index)?;
                Some(settings_value(score, row))
            }
            PendingSource::Emoji(item) => {
                let emoji = state.emoji.as_ref()?;
                let item_ref = emoji.item_at(item.index)?;
                Some(emoji_value(score, item_ref, item.usage_count, item.last_used))
            }
        }
    }
}

/// 向 Hub 注册全部 `search.*` RPC 并发布初始 `search.apps` 快照。
pub fn register_search_rpc(hub: &Hub, engine: SearchEngine) {
    let query_engine = engine.clone();
    hub.register_rpc("search.query", move |call, ctx| {
        handle_query(call, ctx, &query_engine)
    });
    let apps_engine = engine.clone();
    hub.register_rpc("search.apps", move |call, ctx| {
        handle_apps(call, ctx, &apps_engine)
    });
    let settings_engine = engine.clone();
    hub.register_rpc("search.settings", move |call, ctx| {
        handle_settings(call, ctx, &settings_engine)
    });
    let emoji_engine = engine.clone();
    hub.register_rpc("search.emoji", move |call, ctx| {
        handle_emoji(call, ctx, &emoji_engine)
    });
    let record_launch_engine = engine.clone();
    hub.register_rpc("search.record_launch", move |call, _ctx| {
        handle_record_launch(call, &record_launch_engine)
    });
    let record_emoji_engine = engine.clone();
    hub.register_rpc("search.record_emoji", move |call, _ctx| {
        handle_record_emoji(call, &record_emoji_engine)
    });
    let reload_engine = engine.clone();
    hub.register_rpc("search.reload_apps", move |call, ctx| {
        handle_reload_apps(call, ctx, &reload_engine)
    });

    let snapshot = engine.reload_apps();
    hub.publish_snapshot(TOPIC_APPS, snapshot.rev, snapshot.state);
}

fn handle_query(call: &Call, ctx: &RpcContext<'_>, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let scope_text = match arg_required_text(call, "scope") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let Some(scope) = QueryScope::parse(scope_text) else {
        return error_reply(call, format!("invalid scope: {scope_text}"));
    };
    let query = match arg_required_text(call, "query") {
        Ok(value) => value.to_owned(),
        Err(err) => return error_reply(call, err),
    };
    let category = match arg_optional_text(call, "category") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    let locale = match arg_optional_text(call, "locale") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    let limit = match arg_optional_limit(call) {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    if matches!(scope, QueryScope::Apps | QueryScope::All) {
        publish_apps_if_stale(engine, ctx);
    }
    let request = QueryRequest {
        scope,
        query,
        category,
        limit,
        locale,
    };
    match engine.query(&request) {
        Ok(response) => ok_reply(call, query_response_value(response)),
        Err(err) => error_reply(call, err),
    }
}

fn handle_apps(call: &Call, ctx: &RpcContext<'_>, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let query = match arg_optional_text(call, "query") {
        Ok(value) => value.unwrap_or("").to_owned(),
        Err(err) => return error_reply(call, err),
    };
    let category = match arg_optional_text(call, "category") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    let limit = match arg_optional_limit(call) {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let locale = match arg_optional_text(call, "locale") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    publish_apps_if_stale(engine, ctx);
    let request = QueryRequest {
        scope: QueryScope::Apps,
        query,
        category,
        limit,
        locale,
    };
    match engine.query(&request) {
        Ok(response) => ok_reply(call, query_response_value(response)),
        Err(err) => error_reply(call, err),
    }
}

fn handle_settings(call: &Call, _ctx: &RpcContext<'_>, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let query = match arg_required_text(call, "query") {
        Ok(value) => value.to_owned(),
        Err(err) => return error_reply(call, err),
    };
    let limit = match arg_optional_limit(call) {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let locale = match arg_optional_text(call, "locale") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    let request = QueryRequest {
        scope: QueryScope::Settings,
        query,
        category: None,
        limit,
        locale,
    };
    match engine.query(&request) {
        Ok(response) => ok_reply(call, query_response_value(response)),
        Err(err) => error_reply(call, err),
    }
}

fn handle_emoji(call: &Call, _ctx: &RpcContext<'_>, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let query = match arg_optional_text(call, "query") {
        Ok(value) => value.unwrap_or("").to_owned(),
        Err(err) => return error_reply(call, err),
    };
    let category = match arg_optional_text(call, "category") {
        Ok(value) => value.map(ToOwned::to_owned),
        Err(err) => return error_reply(call, err),
    };
    let limit = match arg_optional_limit(call) {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let request = QueryRequest {
        scope: QueryScope::Emoji,
        query,
        category,
        limit,
        locale: None,
    };
    match engine.query(&request) {
        Ok(response) => ok_reply(call, query_response_value(response)),
        Err(err) => error_reply(call, err),
    }
}

fn handle_record_launch(call: &Call, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let id = match arg_required_text(call, "id") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    match engine.record_launch(id) {
        Ok(count) => ok_reply(
            call,
            Value::object([
                ("recorded", Value::Bool(true)),
                ("id", Value::from(id)),
                ("usageCount", Value::Unsigned(count)),
            ]),
        ),
        Err(err) => error_reply(call, err),
    }
}

fn handle_record_emoji(call: &Call, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let emoji = match arg_required_text(call, "emoji") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    match engine.record_emoji(emoji) {
        Ok(count) => ok_reply(
            call,
            Value::object([
                ("recorded", Value::Bool(true)),
                ("emoji", Value::from(emoji)),
                ("usageCount", Value::Unsigned(count)),
            ]),
        ),
        Err(err) => error_reply(call, err),
    }
}

fn handle_reload_apps(call: &Call, ctx: &RpcContext<'_>, engine: &SearchEngine) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let snapshot = engine.reload_apps();
    let count = snapshot.state.as_u64("count").unwrap_or(0);
    let locale = snapshot.state.as_str("locale").unwrap_or("").to_owned();
    let rev = snapshot.rev;
    ctx.hub()
        .publish_snapshot(TOPIC_APPS, rev, snapshot.state);
    ok_reply(
        call,
        Value::object([
            ("published", Value::Bool(true)),
            ("count", Value::Unsigned(count)),
            ("locale", Value::from(locale)),
            ("rev", Value::Unsigned(rev)),
        ]),
    )
}

fn publish_apps_if_stale(engine: &SearchEngine, ctx: &RpcContext<'_>) {
    if let Some(snapshot) = engine.refresh_apps_if_stale() {
        ctx.hub()
            .publish_snapshot(TOPIC_APPS, snapshot.rev, snapshot.state);
    }
}

fn query_response_value(response: QueryResponse) -> Value {
    Value::object([
        ("items", Value::Array(response.items)),
        ("elapsedUs", Value::Unsigned(response.elapsed_us)),
    ])
}

fn check_args(call: &Call) -> Result<(), String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn arg_required_text<'a>(call: &'a Call, key: &str) -> Result<&'a str, String> {
    match call
        .args
        .get(key)
        .ok_or_else(|| format!("missing argument: {key}"))?
    {
        Value::Text(text) => Ok(text.as_str()),
        _ => Err(format!("argument {key} must be text")),
    }
}

fn arg_optional_text<'a>(call: &'a Call, key: &str) -> Result<Option<&'a str>, String> {
    match call.args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(format!("argument {key} must be text")),
    }
}

fn arg_optional_limit(call: &Call) -> Result<Option<usize>, String> {
    match call.args.get("limit") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Unsigned(value)) => usize::try_from(*value)
            .map(Some)
            .map_err(|_| "argument limit is too large".to_owned()),
        Some(_) => Err("argument limit must be an unsigned integer".to_owned()),
    }
}

fn localized_name_lower(entry: &DesktopEntry, locale: &str) -> String {
    desktop::localized(&entry.name, locale)
        .unwrap_or("")
        .to_lowercase()
}

fn app_value(
    entry: &DesktopEntry,
    locale: &str,
    usage_count: u64,
    pinned: bool,
    score: Option<u64>,
) -> Value {
    let name = desktop::localized(&entry.name, locale).unwrap_or("");
    let generic_name = desktop::localized(&entry.generic_name, locale).unwrap_or("");
    let comment = desktop::localized(&entry.comment, locale).unwrap_or("");
    let icon = if entry.icon.is_empty() {
        "application-x-executable"
    } else {
        entry.icon.as_str()
    };
    let keywords = desktop::localized_keywords(&entry.keywords, locale).unwrap_or(&[]);
    let keywords_value =
        Value::Array(keywords.iter().map(|keyword| Value::from(keyword.as_str())).collect());
    let categories_value =
        Value::Array(entry.categories.iter().map(|cat| Value::from(cat.as_str())).collect());
    let command_value = Value::Array(
        desktop::parse_exec_command(&entry.exec)
            .into_iter()
            .map(Value::from)
            .collect(),
    );
    let mut fields: Vec<(&str, Value)> = vec![
        ("key", Value::from(entry.id.as_str())),
        ("id", Value::from(entry.id.as_str())),
        ("name", Value::from(name)),
        ("genericName", Value::from(generic_name)),
        ("comment", Value::from(comment)),
        ("icon", Value::from(icon)),
        ("exec", Value::from(entry.exec.as_str())),
        ("command", command_value),
        ("terminal", Value::Bool(entry.terminal)),
        ("runInTerminal", Value::Bool(entry.terminal)),
        ("category", Value::from(entry.dde_category)),
        ("categories", categories_value),
        ("keywords", keywords_value),
        ("usageCount", Value::Unsigned(usage_count)),
        (
            "desktopFile",
            Value::from(entry.desktop_file.to_string_lossy().into_owned()),
        ),
        ("pinned", Value::Bool(pinned)),
    ];
    if let Some(score) = score {
        fields.push(("scope", Value::from("apps")));
        fields.push(("score", Value::Unsigned(score)));
    }
    Value::object(fields)
}

fn settings_value(score: u64, row: &SettingsRow) -> Value {
    let item = &row.item;
    Value::object([
        ("scope", Value::from("settings")),
        ("labelKey", Value::from(item.label_key.as_str())),
        ("descriptionKey", optional_text_value(item.description_key.as_deref())),
        ("widget", Value::from(item.widget.as_str())),
        ("tab", Value::Unsigned(item.tab)),
        ("tabLabel", Value::from(item.tab_label.as_str())),
        (
            "subTab",
            item.sub_tab
                .map_or(Value::Null, |value| Value::Unsigned(value)),
        ),
        ("subTabLabel", optional_text_value(item.sub_tab_label.as_deref())),
        (
            "visibleWhen",
            Value::Array(
                item.visible_when
                    .iter()
                    .map(|condition| Value::from(condition.as_str()))
                    .collect(),
            ),
        ),
        ("label", Value::from(row.label.as_str())),
        ("description", Value::from(row.description.as_str())),
        ("tabName", Value::from(row.tab_name.as_str())),
        ("subTabName", Value::from(row.sub_tab_name.as_str())),
        ("score", Value::Unsigned(score)),
    ])
}

fn emoji_value(score: u64, item: &EmojiItem, usage_count: u64, last_used: u64) -> Value {
    Value::object([
        ("scope", Value::from("emoji")),
        ("emoji", Value::from(item.emoji.as_str())),
        ("name", Value::from(item.name.as_str())),
        (
            "keywords",
            Value::Array(
                item.keywords
                    .iter()
                    .map(|keyword| Value::from(keyword.as_str()))
                    .collect(),
            ),
        ),
        ("category", Value::from(item.category.as_str())),
        ("usageCount", Value::Unsigned(usage_count)),
        ("lastUsed", Value::Unsigned(last_used)),
        ("score", Value::Unsigned(score)),
    ])
}

fn optional_text_value(value: Option<&str>) -> Value {
    match value {
        Some(text) => Value::from(text),
        None => Value::Null,
    }
}

fn default_applications_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local").join("share"))
        });
    if let Some(data_home) = data_home {
        dirs.push(data_home.join("applications"));
    }
    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    for part in data_dirs.split(':') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let path = PathBuf::from(part).join("applications");
        if !dirs.iter().any(|existing| existing == &path) {
            dirs.push(path);
        }
    }
    dirs
}

fn default_assets_dir() -> PathBuf {
    let manifest_assets =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Assets");
    if manifest_assets.is_dir() {
        return manifest_assets;
    }
    PathBuf::from("/usr/share/nosdshell/Assets")
}

fn default_cache_dir() -> PathBuf {
    if let Some(explicit) = env::var_os("NOSD_CACHE_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(explicit);
    }
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })
        .unwrap_or_else(env::temp_dir);
    base.join("nosdshell")
}

fn default_user_emoji_path() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("NOSD_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(explicit).join("emoji.json"));
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(base.join("nosdshell").join("emoji.json"))
}

fn env_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return desktop::normalize_locale(trimmed);
            }
        }
    }
    "en_US".to_owned()
}

fn env_desktops() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .map(|value| {
            value
                .split(':')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

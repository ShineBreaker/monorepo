//! i18n 翻译域：移植 `Commons/I18n.qml` 的语言检测、回退链、查找与
//! 占位符/复数插值，并提供内存缓存、`i18n.state` 与 `i18n.*` RPC。
//!
//! 回退链与 QML 的 `onLoadFailed` 一致：
//! `exact` → `strip_script`（去掉 4 字母 script 子标签，如 `fr-Latn-FR → fr-FR`）
//! → `2-letter`（前两位语言码）→ `en`。主语言不是 `en` 时额外加载 `en.json`
//! 作为缺失键的回退字典。

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use nosd_protocol::{Call, Reply, Value as ProtocolValue};
use serde_json::{Map, Value};

use crate::hub::Hub;
use crate::rpc::{error_reply, ok_reply};

use super::{json_to_protocol, protocol_to_json};

/// 翻译状态主题。
pub const TOPIC_I18N_STATE: &str = "i18n.state";

/// 与 `Commons/I18n.qml` 的 `availableLanguages` 完全一致的静态语言列表。
pub const AVAILABLE_LANGUAGES: &[&str] = &[
    "en", "en-GB", "cs", "de", "es", "fr", "hu", "it", "ja", "ko-KR", "ku", "nl", "nn-HN",
    "nn-NO", "pl", "pt", "ru", "sv", "tr", "uk-UA", "vi", "zh-CN", "zh-TW",
];

/// 与 QML `availableLanguages` 对齐的可用语言列表。
pub fn available_languages() -> &'static [&'static str] {
    AVAILABLE_LANGUAGES
}

/// 默认翻译目录：`NOSD_TRANSLATIONS_DIR` > `NOSD_ASSETS_DIR/Translations`
/// > `NOSD_SHELL_DIR/Assets/Translations` > 当前工作目录下的 `Assets/Translations`。
///
/// `NOSD_ASSETS_DIR` 是 `nosd.scm` wrapper 与 `shell.qml` 启动 daemon 时传入的
/// Assets 目录；`NOSD_SHELL_DIR` 兼容只设置 shell 根目录的调用方。
pub fn default_translations_dir() -> PathBuf {
    if let Some(dir) = env::var_os("NOSD_TRANSLATIONS_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(assets_dir) = env::var_os("NOSD_ASSETS_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(assets_dir).join("Translations");
    }
    if let Some(shell_dir) = env::var_os("NOSD_SHELL_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(shell_dir)
            .join("Assets")
            .join("Translations");
    }
    PathBuf::from("Assets").join("Translations")
}

/// 去掉 BCP 47 标签中的 4 字母 script 子标签（如 `fr-Latn-FR → fr-FR`）。
pub fn strip_script(tag: &str) -> String {
    let parts: Vec<&str> = tag
        .split('-')
        .filter(|part| {
            !(part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
        })
        .collect();
    parts.join("-")
}

fn short_code(tag: &str) -> String {
    tag.chars().take(2).collect()
}

/// 与 QML `determineFastLanguage` 相同的匹配顺序：
/// 用户语言 → 系统 uiLanguages（exact → strip_script → 2 字母码）→ `en`。
/// 返回 `(langCode, fullLocaleCode)`。
pub fn determine_fast_language(
    user_lang: Option<&str>,
    ui_languages: &[String],
) -> (String, String) {
    if let Some(lang) = user_lang {
        if !lang.is_empty() && AVAILABLE_LANGUAGES.contains(&lang) {
            return (lang.to_owned(), lang.to_owned());
        }
    }
    for full_lang in ui_languages {
        if AVAILABLE_LANGUAGES.contains(&full_lang.as_str()) {
            return (full_lang.clone(), full_lang.clone());
        }
        let stripped = strip_script(full_lang);
        if stripped != *full_lang && AVAILABLE_LANGUAGES.contains(&stripped.as_str()) {
            return (stripped, full_lang.clone());
        }
        let short = short_code(full_lang);
        if AVAILABLE_LANGUAGES.contains(&short.as_str()) {
            return (short, full_lang.clone());
        }
    }
    ("en".to_owned(), "en".to_owned())
}

fn locale_to_bcp47(value: &str) -> Option<String> {
    let raw = value.trim();
    if raw.is_empty() || raw == "C" || raw == "POSIX" {
        return None;
    }
    let without_modifier = raw.split('@').next().unwrap_or(raw);
    let without_encoding = without_modifier
        .split('.')
        .next()
        .unwrap_or(without_modifier);
    if without_encoding.is_empty() {
        return None;
    }
    Some(without_encoding.replace('_', "-"))
}

/// 把宿主 locale 环境变量（`LC_ALL` > `LC_MESSAGES` > `LANG`）转成
/// `Qt.locale().uiLanguages` 风格的候选列表。
pub fn host_ui_languages() -> Vec<String> {
    let raw = env::var("LC_ALL")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            env::var("LC_MESSAGES")
                .ok()
                .filter(|value| !value.is_empty())
        })
        .or_else(|| env::var("LANG").ok().filter(|value| !value.is_empty()));
    match raw.as_deref().and_then(locale_to_bcp47) {
        Some(locale) => vec![locale],
        None => vec!["en-US".to_owned()],
    }
}

struct I18nState {
    loaded: bool,
    lang_code: String,
    full_locale_code: String,
    translations: Value,
    fallback_translations: Value,
    cache: HashMap<String, Value>,
}

/// i18n 服务：可脱离 Hub 单独使用，也可 attach 到 Hub 暴露 RPC。
pub struct I18nStore {
    dir: PathBuf,
    state: Mutex<I18nState>,
    hub: Option<Weak<Hub>>,
    rev: AtomicU64,
}

impl I18nStore {
    /// 按系统 locale 初始化（尚未加载文件）。
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::new_with_language(dir, None, None)
    }

    fn new_with_language(
        dir: impl Into<PathBuf>,
        lang_code: Option<&str>,
        full_locale: Option<&str>,
    ) -> Self {
        let (code, full) = determine_fast_language(lang_code, &host_ui_languages());
        Self {
            dir: dir.into(),
            state: Mutex::new(I18nState {
                loaded: false,
                lang_code: code,
                full_locale_code: full_locale
                    .map(str::to_owned)
                    .unwrap_or(full),
                translations: Value::Object(Map::new()),
                fallback_translations: Value::Object(Map::new()),
                cache: HashMap::new(),
            }),
            hub: None,
            rev: AtomicU64::new(0),
        }
    }

    /// 创建并接入 Hub：检测语言、加载翻译、发布 `i18n.state`、注册 RPC。
    pub fn attach(hub: &Arc<Hub>, translations_dir: impl Into<PathBuf>) -> Arc<Self> {
        Self::attach_with_user_language(hub, translations_dir, None)
    }

    /// 带用户语言偏好（settings 的 `general.language`）接入 Hub。
    pub fn attach_with_user_language(
        hub: &Arc<Hub>,
        translations_dir: impl Into<PathBuf>,
        user_language: Option<&str>,
    ) -> Arc<Self> {
        let (code, full) = determine_fast_language(user_language, &host_ui_languages());
        let store = Arc::new(Self {
            dir: translations_dir.into(),
            state: Mutex::new(I18nState {
                loaded: false,
                lang_code: code,
                full_locale_code: full,
                translations: Value::Object(Map::new()),
                fallback_translations: Value::Object(Map::new()),
                cache: HashMap::new(),
            }),
            hub: Some(Arc::downgrade(hub)),
            rev: AtomicU64::new(0),
        });
        let _ = store.load();
        store.register_rpcs(hub);
        store
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn lock_state(&self) -> MutexGuard<'_, I18nState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// 加载当前语言的翻译包（优先命中缓存）。
    pub fn load(&self) -> Result<(), String> {
        let result = {
            let mut state = self.lock_state();
            load_state_locked(&self.dir, &mut state, false)
        };
        self.publish_state();
        result
    }

    /// 切换语言：必须在 [`AVAILABLE_LANGUAGES`] 中；与 QML `setLanguage` 一致。
    pub fn set_language(&self, new_lang_code: &str, full_locale: Option<&str>) -> Result<(), String> {
        if !AVAILABLE_LANGUAGES.contains(&new_lang_code) {
            return Err(format!("language \"{new_lang_code}\" is not available"));
        }
        {
            let state = self.lock_state();
            if state.loaded && state.lang_code == new_lang_code {
                return Ok(());
            }
        }
        let result = {
            let mut state = self.lock_state();
            state.lang_code = new_lang_code.to_owned();
            state.full_locale_code = full_locale.unwrap_or(new_lang_code).to_owned();
            state.fallback_translations = Value::Object(Map::new());
            load_state_locked(&self.dir, &mut state, false)
        };
        self.publish_state();
        result
    }

    /// 清空缓存并重新从磁盘加载当前语言与英文回退字典。
    pub fn reload(&self) -> Result<(), String> {
        let result = {
            let mut state = self.lock_state();
            load_state_locked(&self.dir, &mut state, true)
        };
        self.publish_state();
        result
    }

    /// 对照 QML `I18n.hasTranslation(key)`：只在当前语言包中查找字符串值。
    pub fn has_translation(&self, key: &str) -> bool {
        let state = self.lock_state();
        if !state.loaded {
            return false;
        }
        matches!(
            lookup_dot(&state.translations, key),
            Some(Value::String(_))
        )
    }

    /// 对照 QML `I18n.tr(key, interpolations)`。
    pub fn tr(&self, key: &str, interpolations: Option<&Map<String, Value>>) -> String {
        let state = self.lock_state();
        if !state.loaded {
            return key.to_owned();
        }
        let mut found = lookup_dot(&state.translations, key);
        if found.is_none() {
            if state.lang_code != "en" {
                found = lookup_dot(&state.fallback_translations, key);
                if found.is_none() {
                    return format!("!!{key}!!");
                }
            } else {
                return format!("!!{key}!!");
            }
        }
        let Some(Value::String(template)) = found else {
            return key.to_owned();
        };
        match interpolations {
            Some(map) if !map.is_empty() => interpolate(template, map),
            _ => template.clone(),
        }
    }

    /// 对照 QML `I18n.trp(key, count, interpolations)`：`count == 1` 用 `key`，
    /// 否则用 `{key}-plural`，并把 `count` 合入插值表（用户提供的同名插值优先）。
    pub fn trp(
        &self,
        key: &str,
        count: f64,
        interpolations: Option<&Map<String, Value>>,
    ) -> String {
        let mut merged = Map::new();
        merged.insert("count".to_owned(), number_from_f64(count));
        if let Some(extra) = interpolations {
            for (name, value) in extra {
                merged.insert(name.clone(), value.clone());
            }
        }
        let real_key = if count == 1.0 {
            key.to_owned()
        } else {
            format!("{key}-plural")
        };
        self.tr(&real_key, Some(&merged))
    }

    fn state_protocol(&self) -> ProtocolValue {
        let state = self.lock_state();
        state_snapshot(&state)
    }

    fn publish_state(&self) {
        let snapshot = self.state_protocol();
        let rev = self.rev.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(hub) = self.hub.as_ref().and_then(Weak::upgrade) {
            hub.publish_snapshot(TOPIC_I18N_STATE, rev, snapshot);
        }
    }

    fn register_rpcs(self: &Arc<Self>, hub: &Hub) {
        let store = Arc::clone(self);
        hub.register_rpc("i18n.set_language", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let language = match args.get("language") {
                    Some(Value::String(text)) => text.clone(),
                    Some(_) => return Err("i18n.set_language: language must be a string".to_owned()),
                    None => return Err("i18n.set_language: missing argument: language".to_owned()),
                };
                let full_locale = match args.get("fullLocale") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(text)) => Some(text.clone()),
                    Some(_) => {
                        return Err("i18n.set_language: fullLocale must be a string".to_owned())
                    }
                };
                store.set_language(&language, full_locale.as_deref())?;
                Ok(store.state_protocol())
            })();
            rpc_result(call, result)
        });

        let store = Arc::clone(self);
        hub.register_rpc("i18n.reload", move |call, _ctx| match store.reload() {
            Ok(()) => ok_reply(call, store.state_protocol()),
            Err(err) => error_reply(call, err),
        });

        let store = Arc::clone(self);
        hub.register_rpc("i18n.translate", move |call, _ctx| {
            let result = (|| -> Result<ProtocolValue, String> {
                let args = args_json(call)?;
                let key = match args.get("key") {
                    Some(Value::String(text)) => text.clone(),
                    Some(_) => return Err("i18n.translate: key must be a string".to_owned()),
                    None => return Err("i18n.translate: missing argument: key".to_owned()),
                };
                let interpolations = match args.get("interpolations") {
                    None | Some(Value::Null) => None,
                    Some(Value::Object(map)) => Some(map.clone()),
                    Some(_) => {
                        return Err("i18n.translate: interpolations must be an object".to_owned())
                    }
                };
                let text = match args.get("count") {
                    None | Some(Value::Null) => store.tr(&key, interpolations.as_ref()),
                    Some(Value::Number(number)) => {
                        let count = number
                            .as_f64()
                            .ok_or_else(|| "i18n.translate: invalid count".to_owned())?;
                        store.trp(&key, count, interpolations.as_ref())
                    }
                    Some(_) => return Err("i18n.translate: count must be a number".to_owned()),
                };
                let mut payload = Map::new();
                payload.insert("key".to_owned(), Value::String(key));
                payload.insert("text".to_owned(), Value::String(text));
                Ok(json_to_protocol(&Value::Object(payload)))
            })();
            rpc_result(call, result)
        });
    }
}

fn candidate_codes(code: &str) -> Vec<String> {
    let mut codes = Vec::new();
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !codes.contains(&candidate) {
            codes.push(candidate);
        }
    };
    push(code.to_owned());
    push(strip_script(code));
    push(short_code(code));
    push("en".to_owned());
    codes
}

fn read_translation_object(
    dir: &Path,
    code: &str,
    cache: &mut HashMap<String, Value>,
    force_reload: bool,
) -> Result<Value, String> {
    if !force_reload {
        if let Some(cached) = cache.get(code) {
            return Ok(cached.clone());
        }
    }
    let path = dir.join(format!("{code}.json"));
    let text = fs::read_to_string(&path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|err| format!("failed to parse {}: {err}", path.display()))?;
    if !value.is_object() {
        return Err(format!("{} root must be a JSON object", path.display()));
    }
    cache.insert(code.to_owned(), value.clone());
    Ok(value)
}

fn load_state_locked(
    dir: &Path,
    state: &mut I18nState,
    force_reload: bool,
) -> Result<(), String> {
    if force_reload {
        state.cache.clear();
    }
    let original_code = state.lang_code.clone();
    let candidates = candidate_codes(&original_code);
    let mut matched: Option<(String, Value)> = None;
    let mut last_error: Option<String> = None;

    for candidate in &candidates {
        match read_translation_object(dir, candidate, &mut state.cache, force_reload) {
            Ok(value) => {
                matched = Some((candidate.clone(), value));
                break;
            }
            Err(err) => {
                last_error = Some(err);
            }
        }
    }

    let Some((matched_code, translations)) = matched else {
        state.loaded = true;
        state.lang_code = "en".to_owned();
        state.full_locale_code = "en".to_owned();
        state.translations = Value::Object(Map::new());
        state.fallback_translations = Value::Object(Map::new());
        return Err(last_error.unwrap_or_else(|| {
            format!("no translation file found for {original_code} in {}", dir.display())
        }));
    };

    state.loaded = true;
    state.lang_code = matched_code.clone();
    if matched_code == "en" && original_code != "en" {
        state.full_locale_code = "en".to_owned();
    }
    state.translations = translations;

    let mut fallback_error = None;
    if matched_code != "en" {
        match read_translation_object(dir, "en", &mut state.cache, force_reload) {
            Ok(fallback) => state.fallback_translations = fallback,
            Err(err) => {
                state.fallback_translations = Value::Object(Map::new());
                fallback_error = Some(err);
            }
        }
    } else {
        state.fallback_translations = Value::Object(Map::new());
    }

    match fallback_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn state_snapshot(state: &I18nState) -> ProtocolValue {
    let available = ProtocolValue::Array(
        AVAILABLE_LANGUAGES
            .iter()
            .map(|code| ProtocolValue::Text((*code).to_owned()))
            .collect(),
    );
    ProtocolValue::object([
        ("loaded", ProtocolValue::Bool(state.loaded)),
        ("langCode", ProtocolValue::Text(state.lang_code.clone())),
        (
            "fullLocaleCode",
            ProtocolValue::Text(state.full_locale_code.clone()),
        ),
        ("availableLanguages", available),
        ("translations", json_to_protocol(&state.translations)),
        (
            "fallbackTranslations",
            json_to_protocol(&state.fallback_translations),
        ),
    ])
}

fn lookup_dot<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    let mut current = root;
    for part in key.split('.') {
        current = current.as_object()?.get(part)?;
    }
    Some(current)
}

fn interpolate(template: &str, interpolations: &Map<String, Value>) -> String {
    let mut result = template.to_owned();
    for (placeholder, value) in interpolations {
        let token = format!("{{{placeholder}}}");
        if result.contains(&token) {
            result = result.replace(&token, &js_string(value));
        }
    }
    result
}

/// 模拟 JS 字符串拼接 / `String(value)` 的常用路径。
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(true) => "true".to_owned(),
        Value::Bool(false) => "false".to_owned(),
        Value::Number(number) => {
            if let Some(unsigned) = number.as_u64() {
                unsigned.to_string()
            } else if let Some(signed) = number.as_i64() {
                signed.to_string()
            } else if let Some(float) = number.as_f64() {
                if float.is_finite() && float.fract() == 0.0 && float.abs() < 1e21 {
                    format!("{float:.0}")
                } else {
                    format!("{float}")
                }
            } else {
                number.to_string()
            }
        }
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

fn number_from_f64(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        return Value::Number((value as i64).into());
    }
    match serde_json::Number::from_f64(value) {
        Some(number) => Value::Number(number),
        None => Value::Null,
    }
}

fn args_json(call: &Call) -> Result<Value, String> {
    match &call.args {
        ProtocolValue::Map(_) => protocol_to_json(&call.args),
        _ => Err("args must be a map".to_owned()),
    }
}

fn rpc_result(call: &Call, result: Result<ProtocolValue, String>) -> Reply {
    match result {
        Ok(value) => ok_reply(call, value),
        Err(err) => error_reply(call, err),
    }
}

//! dsh-pet 配置链：JSONC 解析、内置默认 + 用户主配置 + pet pack 合并、校验与 `pets[]` 拍平。
//!
//! `read_all_config` 在 `include_packs=true` 时扫描 `${user_root}/pet/<前缀>-config.json(c)`
//! 并合并为独立条目（`assetRoot=前缀`、`extra=true`）；`include_packs=false` 只读内置默认与
//! 用户主配置（`${user_root}/main-config.jsonc`，回落 `main-config.json`）。

use super::physics::PhysicsParams;
use crate::i18n::{active, LocalizedMessage};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// 宠物 id 最大长度（JS UTF-16 码元数）。
pub const MAX_PET_ID_LENGTH: usize = 64;
/// 内置玩法动画槽位数。
const ACTIVITY_SLOTS: usize = 5;
/// 字体字号合法区间。
pub const FONT_SIZE_MIN: f64 = 4.0;
/// 字体字号上限。
pub const FONT_SIZE_MAX: f64 = 200.0;
/// 字体预设 id 白名单。
pub const FONT_FAMILY_PRESETS: [&str; 7] = [
    "candy", "yahei", "youyuan", "kaiti", "simsun", "comic", "system",
];
/// `packBase` 继承用户层的 22 个全局默认字段（`animations` 刻意不在其中）。
pub const GLOBAL_DEFAULT_KEYS: [&str; 22] = [
    "physics",
    "animationWeights",
    "font",
    "confineToScreen",
    "voiceEnabled",
    "voiceName",
    "voiceVolume",
    "voiceWhisperEnabled",
    "voiceTodoEnabled",
    "voiceNotifyEnabled",
    "speechProvider",
    "balanceProvider",
    "whisperImageEnabled",
    "chatImageEnabled",
    "chatAnimationEnabled",
    "chatImageLimit",
    "notePanelScale",
    "chatMemoryRounds",
    "memory",
    "whisperModel",
    "chatModel",
    "eventsRefreshSec",
];

/// 朝向。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Facing {
    Left,
    Right,
}

impl Facing {
    /// 翻转朝向。
    pub fn flipped(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// 动画权重。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weights {
    pub idle: f64,
    pub turn: f64,
    pub move_anim: f64,
}

/// 事件档位槽位：单个动画名或候选数组。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EventSlot {
    One(String),
    Many(Vec<String>),
}

/// 随机动作分类。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Category {
    pub id: String,
    pub weight: f64,
    pub no_mirror: bool,
    pub actions: Vec<String>,
}

/// 移动动作：动作名 + 可选覆盖参数。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoveSpec {
    pub name: String,
    pub params: BTreeMap<String, f64>,
}

/// 移动池。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovesConfig {
    pub default: BTreeMap<String, f64>,
    pub actions: Vec<MoveSpec>,
}

/// 一套睡觉动作段（候选数组）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SleepSet {
    pub start: Vec<String>,
    pub loop_names: Vec<String>,
    pub end: Vec<String>,
}

/// `animations` 段。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Animations {
    pub idle: Vec<String>,
    pub turn: Vec<String>,
    pub drag: Vec<String>,
    pub clicks: Vec<String>,
    pub impacts: Vec<String>,
    pub moves: MovesConfig,
    pub categories: Vec<Category>,
    pub events: BTreeMap<String, Vec<EventSlot>>,
    pub sleep: Option<Vec<SleepSet>>,
    pub baifan: Option<Vec<String>>,
}

/// 字体配置（整段替换，缺子键即整段非法）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontConfig {
    pub family: String,
    pub size: f64,
    pub follow_pet: bool,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: "candy".to_owned(),
            size: 21.0,
            follow_pet: true,
        }
    }
}

/// 显示位置。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    Web,
    Desktop,
    Both,
    None,
}

impl Display {
    /// 解析白名单字符串。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "web" => Some(Self::Web),
            "desktop" => Some(Self::Desktop),
            "both" => Some(Self::Both),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    /// 是否参与浏览器端渲染。
    pub fn is_web_visible(self) -> bool {
        matches!(self, Self::Web | Self::Both)
    }

    /// 原生按桌面端语义过滤：只有 `desktop|both` 可见。
    pub fn is_desktop_visible(self) -> bool {
        matches!(self, Self::Desktop | Self::Both)
    }
}

/// 位置角落。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// 解析白名单字符串。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "top-left" => Some(Self::TopLeft),
            "top-right" => Some(Self::TopRight),
            "bottom-left" => Some(Self::BottomLeft),
            "bottom-right" => Some(Self::BottomRight),
            _ => None,
        }
    }
}

/// 实例位置配置。
#[derive(Clone, Debug, PartialEq)]
pub struct PositionSpec {
    pub corner: Corner,
    pub margin_x: f64,
    pub margin_y: f64,
}

impl Default for PositionSpec {
    fn default() -> Self {
        Self {
            corner: Corner::TopRight,
            margin_x: 24.0,
            margin_y: 100.0,
        }
    }
}

/// 单个条目（main / 未来的 pet pack）的条目级配置。
#[derive(Clone, Debug, PartialEq)]
pub struct EntryConfig {
    pub animations: Animations,
    pub animation_weights: Weights,
    pub events_refresh_sec: BTreeMap<String, f64>,
    /// 生效后的物理参数（缺键消费语义在 [`PhysicsParams::from_value`] 定型）。
    pub physics: PhysicsParams,
    pub font: FontConfig,
    pub menu: Option<Vec<String>>,
    pub confine_to_screen: bool,
    pub work_status_texts: Vec<Vec<String>>,
    pub sleep_start_texts: Vec<String>,
    pub sleep_end_texts: Vec<String>,
    pub sleep_refuse_texts: Vec<String>,
    pub click_sound_enabled: bool,
    pub name_tooltip_enabled: bool,
    pub automation_silent: bool,
    pub whisper_prompt: Option<String>,
    /// 合并后的实例白名单对象（`mergePets` 的输出），供 [`flatten_pets`] 拍平。
    pub pets: Vec<Value>,
}

/// 拍平后的单个桌宠实例配置。
#[derive(Clone, Debug, PartialEq)]
pub struct PetInstanceConfig {
    pub id: String,
    pub name: String,
    pub size: f64,
    pub size_percent: Option<f64>,
    pub balance_enabled: bool,
    pub whisper_enabled: bool,
    pub work_status_enabled: bool,
    pub fixed_enabled: bool,
    pub display: Display,
    pub position: PositionSpec,
    pub whisper_prompt: Option<String>,
    pub asset_root: String,
    pub extra: bool,
    pub entry: Arc<EntryConfig>,
}

/// 合并后的全部条目（保序：main 在前，pet pack 按文件名排序由 M9.5 补齐）。
#[derive(Clone, Debug, PartialEq)]
pub struct MergedConfig {
    pub entries: Vec<(String, EntryConfig)>,
}

/// pet pack 配置文件描述（M9.5 扫描后使用）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PetFileEntry {
    pub prefix: String,
    pub path: PathBuf,
}

/// 配置读取的两个根目录。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PetRoots {
    pub package_root: PathBuf,
    pub user_root: PathBuf,
}

/// `user_root` = 非空 `DSH_PET_DATA_DIR`，否则 `${dsh.home}/dsh-pet`。
pub fn user_root(dsh_home: &Path, dsh_pet_data_dir: Option<&str>) -> PathBuf {
    if let Some(dir) = dsh_pet_data_dir.filter(|value| !value.trim().is_empty()) {
        return PathBuf::from(dir);
    }
    dsh_home.join("dsh-pet")
}

/// 用户主配置文件：优先 `main-config.jsonc`，仅当 `.jsonc` 不存在时回落旧名 `.json`。
pub fn effective_user_file(roots: &PetRoots) -> Option<PathBuf> {
    let jsonc = roots.user_root.join("main-config.jsonc");
    if jsonc.exists() {
        return Some(jsonc);
    }
    let legacy = roots.user_root.join("main-config.json");
    if legacy.exists() {
        return Some(legacy);
    }
    None
}

/// 去掉 JSONC 的 `//` 行注释、`/* */` 块注释和尾逗号；字符串里的内容原样保留。
///
/// 上游 dsh-pet 只剥注释、不支持尾逗号；本函数保留 M9.1 已测试的「剥尾逗号」超集行为。
/// 未闭合块注释与非法 JSON 由调用方判定为解析失败。
pub fn strip_jsonc(input: &str) -> Result<String, LocalizedMessage> {
    let bytes = input.as_bytes();
    let mut stripped = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            stripped.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
        } else if byte == b'"' {
            in_string = true;
            stripped.push(byte);
            index += 1;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            // 行注释换一个空格，换行原样保留（与上游 stripJsonc 同口径）。
            stripped.push(b' ');
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                index += 1;
            }
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            let start = index;
            index += 2;
            let mut closed = false;
            while index + 1 < bytes.len() {
                if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                    index += 2;
                    closed = true;
                    break;
                }
                index += 1;
            }
            if !closed {
                return Err(
                    LocalizedMessage::new("pb.config.unterminated_block_comment")
                        .text("start", start.to_string()),
                );
            }
            // 块注释保留 \r\n，其余字符换成空格，避免相邻 token 被粘在一起。
            for &comment_byte in &bytes[start..index] {
                if comment_byte == b'\r' || comment_byte == b'\n' {
                    stripped.push(comment_byte);
                } else {
                    stripped.push(b' ');
                }
            }
        } else {
            stripped.push(byte);
            index += 1;
        }
    }
    let text = String::from_utf8(stripped).expect("JSONC stripping keeps valid UTF-8");
    Ok(remove_trailing_commas(&text))
}

/// 删除对象/数组闭合符前的尾逗号；只处理字符串之外的位置。
fn remove_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            output.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            output.push(byte);
            index += 1;
            continue;
        }
        if byte == b',' {
            let mut lookahead = index + 1;
            while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                lookahead += 1;
            }
            if matches!(bytes.get(lookahead), Some(b'}' | b']')) {
                index += 1;
                continue;
            }
        }
        output.push(byte);
        index += 1;
    }
    String::from_utf8(output).expect("trailing comma removal keeps valid UTF-8")
}

/// 解析 JSONC 文本为一个 JSON 值。
fn parse_jsonc_text(contents: &str) -> Result<Value, String> {
    let cleaned = strip_jsonc(contents).map_err(|reason| reason.render(active()))?;
    serde_json::from_str(&cleaned).map_err(|error| format!("invalid JSONC: {error}"))
}

/// 读取并解析 JSONC 文件；文件不存在、不是对象或解析失败都返回 `None`。
fn read_jsonc_file(path: &Path) -> Option<Value> {
    let contents = fs::read_to_string(path).ok()?;
    let value = parse_jsonc_text(&contents).ok()?;
    value.is_object().then_some(value)
}

/// 进程内按 key 去重的告警集合（与上游 `warnOnce` 同语义，重启重置）。
static WARNED_KEYS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
#[cfg(test)]
static WARN_MESSAGES: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();

/// 进程内按 key 去重的告警（与上游 `warnOnce` 同语义，重启重置）；返回本次是否发出。
fn warn_once(key: &str, message: &str) -> bool {
    let set = WARNED_KEYS.get_or_init(|| Mutex::new(HashSet::new()));
    let inserted = set
        .lock()
        .map(|mut guard| guard.insert(key.to_owned()))
        .unwrap_or(true);
    if inserted {
        log::warn!("pet: {message}");
        #[cfg(test)]
        {
            let messages = WARN_MESSAGES.get_or_init(|| Mutex::new(Vec::new()));
            if let Ok(mut guard) = messages.lock() {
                guard.push((key.to_owned(), message.to_owned()));
            }
        }
    }
    inserted
}

#[cfg(test)]
pub(crate) fn clear_warn_once() {
    if let Some(set) = WARNED_KEYS.get() {
        if let Ok(mut guard) = set.lock() {
            guard.clear();
        }
    }
    if let Some(messages) = WARN_MESSAGES.get() {
        if let Ok(mut guard) = messages.lock() {
            guard.clear();
        }
    }
}

#[cfg(test)]
fn warn_messages_with_prefix(prefix: &str) -> Vec<String> {
    WARN_MESSAGES
        .get()
        .and_then(|messages| {
            messages.lock().ok().map(|guard| {
                guard
                    .iter()
                    .filter(|(key, _)| key.starts_with(prefix))
                    .map(|(_, message)| message.clone())
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// JS `Number()` 风格的数值转换（配置里大量字段用它做「字符串数字 / 布尔」强转）。
pub(crate) fn js_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64().filter(|number| number.is_finite()),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Null => Some(0.0),
        Value::String(text) => parse_js_number_string(text),
        Value::Array(items) => match items.len() {
            0 => Some(0.0),
            1 => js_number(items.first()),
            _ => None,
        },
        Value::Object(_) => None,
    }
}

fn parse_js_number_string(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("inf") || lower.contains("nan") {
        return None;
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        return u64::from_str_radix(hex, 16)
            .ok()
            .map(|value| value as f64)
            .filter(|value| value.is_finite());
    }
    if let Some(hex) = trimmed
        .strip_prefix("-0x")
        .or_else(|| trimmed.strip_prefix("-0X"))
    {
        return u64::from_str_radix(hex, 16)
            .ok()
            .map(|value| -(value as f64))
            .filter(|value| value.is_finite());
    }
    trimmed
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// dsh-pet 的 pet id 规则：非空、UTF-16 长度 ≤64、不含 `/ \ :` 与控制字符、不是 `.`/`..`。
pub fn is_valid_pet_id(id: &str) -> bool {
    if id == "." || id == ".." {
        return false;
    }
    if id.is_empty() || utf16_len(id) > MAX_PET_ID_LENGTH {
        return false;
    }
    !id.chars()
        .any(|ch| matches!(ch, '/' | '\\' | ':' | '\u{0}'..='\u{1f}'))
}

fn string_pool_valid(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    !items.is_empty()
        && items
            .iter()
            .all(|item| item.as_str().is_some_and(|text| !text.is_empty()))
}

fn anim_name_pool_valid(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    items
        .iter()
        .all(|item| item.as_str().is_some_and(|text| !text.is_empty()))
}

fn sleep_valid(value: &Value) -> bool {
    let Some(sets) = value.as_array() else {
        return false;
    };
    if sets.is_empty() {
        return false;
    }
    for set in sets {
        let Some(entry) = set.as_object() else {
            return false;
        };
        for phase in ["start", "loop", "end"] {
            if !entry.get(phase).is_some_and(string_pool_valid) {
                return false;
            }
        }
    }
    true
}

/// `animations` 段完整性校验（对应 `validate.ts:animationsValid`）。
pub fn validate_animations(value: &Value) -> bool {
    let Some(anims) = value.as_object() else {
        return false;
    };
    for key in ["idle", "turn", "drag", "clicks"] {
        if !anims.get(key).is_some_and(Value::is_array) {
            return false;
        }
    }
    let Some(moves) = anims.get("moves").and_then(Value::as_object) else {
        return false;
    };
    if !moves.get("default").is_some_and(Value::is_object)
        || !moves.get("actions").is_some_and(Value::is_array)
    {
        return false;
    }
    if !anims.get("categories").is_some_and(Value::is_array) {
        return false;
    }
    let Some(events) = anims.get("events").and_then(Value::as_object) else {
        return false;
    };
    for pool in events.values() {
        let Some(slots) = pool.as_array() else {
            return false;
        };
        if slots.is_empty() {
            return false;
        }
        for slot in slots {
            if let Some(name) = slot.as_str() {
                if name.is_empty() {
                    return false;
                }
            } else if let Some(names) = slot.as_array() {
                if names.is_empty()
                    || !names
                        .iter()
                        .all(|name| name.as_str().is_some_and(|name| !name.is_empty()))
                {
                    return false;
                }
            } else {
                return false;
            }
        }
    }
    if !events.get("balance").is_some_and(Value::is_array) {
        return false;
    }
    if let Some(baifan) = anims.get("baifan") {
        let valid = baifan.as_array().is_some_and(|items| {
            items.len() == ACTIVITY_SLOTS
                && items
                    .iter()
                    .all(|item| item.as_str().is_some_and(|name| !name.is_empty()))
        });
        if !valid {
            return false;
        }
    }
    if let Some(impacts) = anims.get("impacts") {
        if !anim_name_pool_valid(impacts) {
            return false;
        }
    }
    if let Some(sleep) = anims.get("sleep") {
        if !sleep_valid(sleep) {
            return false;
        }
    }
    true
}

/// `animationWeights` 校验：idle/turn/move 三项 Number 转换后有限且 ≥0（不验和）。
pub fn validate_weights(value: &Value) -> bool {
    let Some(weights) = value.as_object() else {
        return false;
    };
    for key in ["idle", "turn", "move"] {
        match js_number(weights.get(key)) {
            Some(number) if number >= 0.0 => {}
            _ => return false,
        }
    }
    true
}

/// `physics` 校验（§0.2 第 6 条只影响消费语义，M9.2 只按 validate.ts 校验形状）。
pub fn validate_physics(value: &Value) -> bool {
    let Some(physics) = value.as_object() else {
        return false;
    };
    let gravity = js_number(physics.get("gravity"));
    let restitution = js_number(physics.get("restitution"));
    let friction = js_number(physics.get("groundFriction"));
    let throw_power = js_number(physics.get("throwPower"));
    let Some(gravity) = gravity else { return false };
    let Some(restitution) = restitution else {
        return false;
    };
    let Some(friction) = friction else {
        return false;
    };
    let Some(throw_power) = throw_power else {
        return false;
    };
    if gravity < 0.0 || !(0.0..=1.0).contains(&restitution) || friction < 0.0 || throw_power <= 0.0
    {
        return false;
    }
    if !matches!(physics.get("ceilingBounce"), Some(Value::Bool(_)))
        || !matches!(physics.get("petCollision"), Some(Value::Bool(_)))
    {
        return false;
    }
    for key in [
        "hapticEnabled",
        "tiltGravity",
        "shakeThrow",
        "dragSpring",
        "impactAnimEnabled",
        "flightTilt",
    ] {
        match physics.get(key) {
            None => {}
            Some(Value::Bool(_)) => {}
            Some(_) => return false,
        }
    }
    true
}

/// `font` 整段校验（family 白名单 / size 4..=200 / followPet 布尔）。
pub fn validate_font(value: &Value) -> bool {
    let Some(font) = value.as_object() else {
        return false;
    };
    let Some(family) = font.get("family").and_then(Value::as_str) else {
        return false;
    };
    if !FONT_FAMILY_PRESETS.contains(&family) {
        return false;
    }
    let Some(size) = js_number(font.get("size")) else {
        return false;
    };
    if !(FONT_SIZE_MIN..=FONT_SIZE_MAX).contains(&size) {
        return false;
    }
    matches!(font.get("followPet"), Some(Value::Bool(_)))
}

fn memory_valid(value: &Value) -> bool {
    let Some(memory) = value.as_object() else {
        return false;
    };
    let Some(provider) = memory.get("provider").and_then(Value::as_str) else {
        return false;
    };
    if provider.trim().is_empty() {
        return false;
    }
    let Some(conf) = memory.get("powercontext").and_then(Value::as_object) else {
        return false;
    };
    let Some(endpoint) = conf.get("endpoint").and_then(Value::as_str) else {
        return false;
    };
    if !http_url_valid(endpoint) {
        return false;
    }
    conf.get("token").is_some_and(Value::is_string)
        && matches!(conf.get("optimizeQuery"), Some(Value::Bool(_)))
}

fn http_url_valid(value: &str) -> bool {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        return false;
    };
    !rest.is_empty() && !rest.chars().any(char::is_whitespace)
}

fn model_selection_valid(value: &Value) -> bool {
    let Some(model) = value.as_object() else {
        return false;
    };
    let Some(provider) = model.get("provider").and_then(Value::as_str) else {
        return false;
    };
    let Some(name) = model.get("model").and_then(Value::as_str) else {
        return false;
    };
    (provider.trim().is_empty()) == (name.trim().is_empty())
}

fn work_status_texts_valid(value: &Value) -> bool {
    let Some(groups) = value.as_array() else {
        return false;
    };
    if groups.is_empty() {
        return false;
    }
    groups.iter().all(string_pool_valid)
}

fn menu_valid(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    items
        .iter()
        .all(|item| item.as_str().is_some_and(|text| !text.trim().is_empty()))
}

fn events_refresh_sec_valid(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    map.values()
        .all(|item| js_number(Some(item)).is_some_and(|number| number > 0.0))
}

fn voice_id_valid(value: &str) -> bool {
    let Some((provider, voice)) = value.split_once('/') else {
        return false;
    };
    if provider.is_empty() || voice.is_empty() || voice.contains('/') {
        return false;
    }
    let mut chars = provider.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
        return false;
    }
    !voice.chars().any(char::is_whitespace)
}

fn reveal_scheme_valid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes[1..].iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'+' | b'.' | b'-')
    })
}

/// 顶层字段合法性（对应 `validate.ts:topFieldValid`；未知键直接 true）。
pub fn top_field_valid(key: &str, value: &Value) -> bool {
    match key {
        "whisperPrompt" => value.as_str().is_some_and(|text| !text.is_empty()),
        "chatMemoryRounds" | "chatImageLimit" => {
            js_number(Some(value)).is_some_and(|number| number >= 0.0)
        }
        "notePanelScale" => js_number(Some(value)).is_some_and(|number| number > 0.0),
        "notificationsEnabled"
        | "notifyWhenFocused"
        | "clickSoundEnabled"
        | "nameTooltipEnabled"
        | "automationSilent"
        | "whisperImageEnabled"
        | "voiceEnabled"
        | "voiceWhisperEnabled"
        | "voiceTodoEnabled"
        | "voiceNotifyEnabled"
        | "chatImageEnabled"
        | "chatAnimationEnabled"
        | "confineToScreen"
        | "trayEnabled" => value.is_boolean(),
        "voiceName" => value.as_str().is_some_and(voice_id_valid),
        "voiceVolume" => value
            .as_f64()
            .is_some_and(|number| (0.0..=1.0).contains(&number)),
        "speechProvider" => value.as_str().is_some_and(|text| !text.trim().is_empty()),
        "balanceProvider" => value
            .as_str()
            .is_some_and(|text| text.trim() == text && utf16_len(text) <= 64),
        "memory" => memory_valid(value),
        "environmentCity" => value
            .as_str()
            .is_some_and(|text| utf16_len(text.trim()) <= 32),
        "revealScheme" => value.as_str().is_some_and(reveal_scheme_valid),
        "animations" => validate_animations(value),
        "menu" => menu_valid(value),
        "animationWeights" => validate_weights(value),
        "eventsRefreshSec" => events_refresh_sec_valid(value),
        "physics" => validate_physics(value),
        "font" => validate_font(value),
        "whisperModel" | "chatModel" => model_selection_valid(value),
        "workStatusTexts" => work_status_texts_valid(value),
        "sleepRefuseTexts" | "sleepStartTexts" | "sleepEndTexts" => string_pool_valid(value),
        _ => true,
    }
}

fn pet_number(
    own: Option<&Value>,
    default: Option<&Value>,
    min: f64,
    label: &str,
    field: &str,
    id: &str,
) -> f64 {
    if let Some(value) = own.filter(|value| !value.is_null()) {
        if let Some(number) = js_number(Some(value)) {
            if number.is_finite() && number >= min {
                return number;
            }
        }
        warn_once(
            &format!("{label}:{field}:{id}"),
            &format!("宠物「{id}」的 {field} 非法，已取默认值"),
        );
    }
    js_number(default).unwrap_or(0.0)
}

fn pet_size_percent_field(
    own: Option<&Value>,
    default: Option<&Value>,
    label: &str,
    id: &str,
) -> Option<f64> {
    let value = match own.filter(|value| !value.is_null()) {
        Some(value) => Some(value),
        None => default.filter(|value| !value.is_null()),
    }?;
    if let Value::Number(number) = value {
        if let Some(number) = number
            .as_f64()
            .filter(|number| number.is_finite() && *number >= 1.0)
        {
            return Some(number);
        }
    }
    warn_once(
        &format!("{label}:sizePercent:{id}"),
        &format!("宠物「{id}」的 sizePercent 非法，已忽略"),
    );
    None
}

fn pet_bool(
    own: Option<&Value>,
    default: Option<&Value>,
    label: &str,
    field: &str,
    id: &str,
) -> bool {
    if let Some(Value::Bool(flag)) = own {
        return *flag;
    }
    if own.is_some_and(|value| !value.is_null()) {
        warn_once(
            &format!("{label}:{field}:{id}"),
            &format!("宠物「{id}」的 {field} 非法，已取默认值"),
        );
    }
    js_truthy(default)
}

fn pet_enum(
    own: Option<&Value>,
    allowed: &[&str],
    default: Option<&Value>,
    label: &str,
    field: &str,
    id: &str,
) -> String {
    if let Some(value) = own.and_then(Value::as_str) {
        if allowed.contains(&value) {
            return value.to_owned();
        }
    }
    if own.is_some_and(|value| !value.is_null()) {
        warn_once(
            &format!("{label}:{field}:{id}"),
            &format!("宠物「{id}」的 {field} 非法，已取默认值"),
        );
    }
    default
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default()
}

fn pet_persona_field(own: Option<&Value>, label: &str, id: &str) -> Option<String> {
    match own {
        Some(Value::String(text)) => {
            if text.trim().is_empty() {
                None
            } else {
                Some(text.clone())
            }
        }
        Some(value) if !value.is_null() => {
            warn_once(
                &format!("{label}:whisperPrompt:{id}"),
                &format!("宠物「{id}」的 whisperPrompt 非法，已忽略（回落所属条目人设）"),
            );
            None
        }
        _ => None,
    }
}

fn number_value(number: f64) -> Value {
    serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
}

fn merge_pet(
    base: &Map<String, Value>,
    raw: &Value,
    label: &str,
    seen_ids: &mut HashSet<String>,
) -> Option<Value> {
    let empty = Map::new();
    let pet = raw.as_object().unwrap_or(&empty);
    let id = pet
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !is_valid_pet_id(id) || seen_ids.contains(id) {
        let shown = if id.is_empty() { "(空)" } else { id };
        warn_once(
            &format!("{label}:id:{shown}"),
            &format!("「{label}」的宠物 id「{shown}」非法、重复或已存在，已跳过该实例"),
        );
        return None;
    }
    seen_ids.insert(id.to_owned());
    let raw_name = pet
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let name = if raw_name.is_empty() { id } else { raw_name };
    if raw_name.is_empty() {
        warn_once(
            &format!("{label}:name:{id}"),
            &format!("宠物「{id}」缺少 name，已按 id 处理"),
        );
    }
    let base_pos = base
        .get("position")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let own_pos = pet
        .get("position")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_owned(), Value::String(id.to_owned()));
    out.insert("name".to_owned(), Value::String(name.to_owned()));
    out.insert(
        "size".to_owned(),
        number_value(pet_number(
            pet.get("size"),
            base.get("size"),
            1.0,
            label,
            "size",
            id,
        )),
    );
    if let Some(percent) =
        pet_size_percent_field(pet.get("sizePercent"), base.get("sizePercent"), label, id)
    {
        out.insert("sizePercent".to_owned(), number_value(percent));
    }
    for field in [
        "balanceEnabled",
        "whisperEnabled",
        "workStatusEnabled",
        "fixedEnabled",
    ] {
        out.insert(
            field.to_owned(),
            Value::Bool(pet_bool(pet.get(field), base.get(field), label, field, id)),
        );
    }
    out.insert(
        "display".to_owned(),
        Value::String(pet_enum(
            pet.get("display"),
            &["web", "desktop", "both", "none"],
            base.get("display"),
            label,
            "display",
            id,
        )),
    );
    let mut position = Map::new();
    position.insert(
        "corner".to_owned(),
        Value::String(pet_enum(
            own_pos.get("corner"),
            &["top-left", "top-right", "bottom-left", "bottom-right"],
            base_pos.get("corner"),
            label,
            "position.corner",
            id,
        )),
    );
    position.insert(
        "marginX".to_owned(),
        number_value(pet_number(
            own_pos.get("marginX"),
            base_pos.get("marginX"),
            f64::NEG_INFINITY,
            label,
            "position.marginX",
            id,
        )),
    );
    position.insert(
        "marginY".to_owned(),
        number_value(pet_number(
            own_pos.get("marginY"),
            base_pos.get("marginY"),
            f64::NEG_INFINITY,
            label,
            "position.marginY",
            id,
        )),
    );
    out.insert("position".to_owned(), Value::Object(position));
    if let Some(prompt) = pet_persona_field(pet.get("whisperPrompt"), label, id) {
        out.insert("whisperPrompt".to_owned(), Value::String(prompt));
    }
    Some(Value::Object(out))
}

fn merge_pets(
    base_pets: &[Value],
    raw: Option<&Value>,
    label: &str,
    seen_ids: &mut HashSet<String>,
    fallback_to_base: bool,
) -> Vec<Value> {
    let base_pet = base_pets
        .first()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let Some(items) = raw.and_then(Value::as_array) else {
        if fallback_to_base {
            warn_once(
                &format!("{label}:pets"),
                &format!("「{label}」的 pets 缺失或为空，已取默认宠物列表"),
            );
            return base_pets.to_vec();
        }
        warn_once(
            &format!("{label}:pets"),
            &format!("「{label}」的 pets 缺失或为空，已跳过该文件宠物条目"),
        );
        return Vec::new();
    };
    if items.is_empty() {
        if fallback_to_base {
            warn_once(
                &format!("{label}:pets"),
                &format!("「{label}」的 pets 缺失或为空，已取默认宠物列表"),
            );
            return base_pets.to_vec();
        }
        warn_once(
            &format!("{label}:pets"),
            &format!("「{label}」的 pets 缺失或为空，已跳过该文件宠物条目"),
        );
        return Vec::new();
    }
    let mut out = Vec::new();
    for item in items {
        if let Some(pet) = merge_pet(&base_pet, item, label, seen_ids) {
            out.push(pet);
        }
    }
    if out.is_empty() {
        if fallback_to_base {
            warn_once(
                &format!("{label}:pets"),
                &format!("「{label}」的 pets 全部被跳过（id 非法/重复/冲突），已取默认宠物列表"),
            );
            return base_pets.to_vec();
        }
        warn_once(
            &format!("{label}:pets"),
            &format!("「{label}」的 pets 全部被跳过（id 非法/重复/冲突），已跳过该文件宠物条目"),
        );
    }
    out
}

/// 文件宠物条目的合并基座：内置默认 + 白名单字段改用用户层的合法值。
pub fn pack_base(base: &Value, main_overlay: Option<&Value>) -> Value {
    let Some(overlay) = main_overlay.and_then(Value::as_object) else {
        return base.clone();
    };
    let Some(base_map) = base.as_object() else {
        return base.clone();
    };
    let mut out: Option<Map<String, Value>> = None;
    for key in GLOBAL_DEFAULT_KEYS {
        let Some(own) = overlay.get(key).filter(|value| top_field_valid(key, value)) else {
            continue;
        };
        let map = out.get_or_insert_with(|| base_map.clone());
        map.insert(key.to_owned(), own.clone());
    }
    out.map_or_else(|| base.clone(), Value::Object)
}

/// 一个覆盖文件（或无覆盖）→ 完整条目：顶层逐字段合并、pets 逐实例合并。
pub fn merge_entry(
    base: &Value,
    overlay: Option<&Value>,
    label: &str,
    base_pets: &[Value],
    seen_ids: &mut HashSet<String>,
) -> Result<Value, String> {
    merge_entry_with_fallback(base, overlay, label, base_pets, seen_ids, true)
}

/// 与 [`merge_entry`] 相同；`fallback_to_base_pets=false` 用于 pet pack 条目：
/// `pets` 缺失/为空/全部被跳过时返回空列表并告警，由调用方跳过整个条目（不克隆 `id="main"`）。
fn merge_entry_with_fallback(
    base: &Value,
    overlay: Option<&Value>,
    label: &str,
    base_pets: &[Value],
    seen_ids: &mut HashSet<String>,
    fallback_to_base_pets: bool,
) -> Result<Value, String> {
    let Some(base_map) = base.as_object() else {
        return Err("base configuration must be an object".to_owned());
    };
    let overlay_map = overlay.and_then(Value::as_object);
    let mut out = Map::new();
    for (key, base_value) in base_map {
        if key == "pets" {
            out.insert(
                "pets".to_owned(),
                Value::Array(merge_pets(
                    base_pets,
                    overlay_map.and_then(|overlay| overlay.get("pets")),
                    label,
                    seen_ids,
                    fallback_to_base_pets,
                )),
            );
            continue;
        }
        let own = overlay_map.and_then(|overlay| overlay.get(key));
        let Some(own) = own else {
            out.insert(key.clone(), base_value.clone());
            continue;
        };
        if !top_field_valid(key, own) {
            warn_once(
                &format!("{label}:{key}"),
                &format!("「{label}」的 {key} 非法，已取默认值"),
            );
            out.insert(key.clone(), base_value.clone());
            continue;
        }
        out.insert(key.clone(), own.clone());
    }
    Ok(Value::Object(out))
}

fn string_array_lenient(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_event_slot(value: &Value) -> Option<EventSlot> {
    match value {
        Value::String(text) if !text.is_empty() => Some(EventSlot::One(text.clone())),
        Value::Array(items) if !items.is_empty() => {
            let mut names = Vec::with_capacity(items.len());
            for item in items {
                let name = item.as_str().filter(|name| !name.is_empty())?;
                names.push(name.to_owned());
            }
            Some(EventSlot::Many(names))
        }
        _ => None,
    }
}

fn number_map(value: Option<&Value>) -> BTreeMap<String, f64> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), js_number(Some(value))?)))
                .collect()
        })
        .unwrap_or_default()
}

fn animations_from_value(value: Option<&Value>) -> Option<Animations> {
    let anims = value?.as_object()?;
    let moves_map = anims.get("moves")?.as_object()?;
    let moves = MovesConfig {
        default: number_map(moves_map.get("default")),
        actions: moves_map
            .get("actions")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let map = item.as_object()?;
                        let name = map.get("name")?.as_str()?.to_owned();
                        let params = number_map(map.get("params"));
                        Some(MoveSpec { name, params })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let categories = anims
        .get("categories")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let map = item.as_object()?;
                    let id = map.get("id")?.as_str()?.to_owned();
                    let weight = js_number(map.get("weight")).unwrap_or(0.0);
                    let no_mirror = matches!(map.get("noMirror"), Some(Value::Bool(true)));
                    let actions = string_array_lenient(map.get("actions"));
                    Some(Category {
                        id,
                        weight,
                        no_mirror,
                        actions,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let events = anims
        .get("events")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, pool)| {
                    let slots = pool.as_array()?;
                    let parsed: Vec<EventSlot> =
                        slots.iter().filter_map(parse_event_slot).collect();
                    (!parsed.is_empty()).then_some((key.clone(), parsed))
                })
                .collect()
        })
        .unwrap_or_default();
    let sleep = anims.get("sleep").and_then(Value::as_array).map(|sets| {
        sets.iter()
            .filter_map(|set| {
                let map = set.as_object()?;
                Some(SleepSet {
                    start: string_array_lenient(map.get("start")),
                    loop_names: string_array_lenient(map.get("loop")),
                    end: string_array_lenient(map.get("end")),
                })
            })
            .collect()
    });
    let baifan = anims.get("baifan").and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    Some(Animations {
        idle: string_array_lenient(anims.get("idle")),
        turn: string_array_lenient(anims.get("turn")),
        drag: string_array_lenient(anims.get("drag")),
        clicks: string_array_lenient(anims.get("clicks")),
        impacts: string_array_lenient(anims.get("impacts")),
        moves,
        categories,
        events,
        sleep,
        baifan,
    })
}

fn weights_from_value(value: Option<&Value>) -> Weights {
    let map = value.and_then(Value::as_object);
    let get = |key: &str| {
        map.and_then(|map| map.get(key))
            .and_then(|value| js_number(Some(value)))
            .unwrap_or(0.0)
    };
    Weights {
        idle: get("idle"),
        turn: get("turn"),
        move_anim: get("move"),
    }
}

fn font_from_value(value: Option<&Value>) -> Option<FontConfig> {
    let value = value?;
    if !validate_font(value) {
        return None;
    }
    let map = value.as_object()?;
    Some(FontConfig {
        family: map.get("family")?.as_str()?.to_owned(),
        size: js_number(map.get("size"))?,
        follow_pet: map.get("followPet")?.as_bool()?,
    })
}

fn events_refresh_from_value(value: Option<&Value>) -> BTreeMap<String, f64> {
    number_map(value)
}

fn work_status_texts_from_value(value: Option<&Value>) -> Vec<Vec<String>> {
    value
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .map(|group| string_array_lenient(Some(group)))
                .collect()
        })
        .unwrap_or_default()
}

fn entry_config_from_value(value: &Value) -> Result<EntryConfig, String> {
    let Some(map) = value.as_object() else {
        return Err("configuration entry must be an object".to_owned());
    };
    let animations = animations_from_value(map.get("animations"))
        .ok_or_else(|| "missing or invalid animations section".to_owned())?;
    let menu = match map.get("menu") {
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        ),
        Some(Value::Null) | None => None,
        Some(_) => None,
    };
    let whisper_prompt = match map.get("whisperPrompt") {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    let pets = map
        .get("pets")
        .and_then(Value::as_array)
        .map(|items| items.to_vec())
        .unwrap_or_default();
    Ok(EntryConfig {
        animations,
        animation_weights: weights_from_value(map.get("animationWeights")),
        events_refresh_sec: events_refresh_from_value(map.get("eventsRefreshSec")),
        physics: match map.get("physics") {
            Some(value) => PhysicsParams::from_value(value).unwrap_or_else(|| {
                warn_once("physics:fallback", "physics 段非法，已回退内置默认物理参数");
                PhysicsParams::default()
            }),
            None => PhysicsParams::default(),
        },
        font: font_from_value(map.get("font")).unwrap_or_default(),
        menu,
        confine_to_screen: map
            .get("confineToScreen")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        work_status_texts: work_status_texts_from_value(map.get("workStatusTexts")),
        sleep_start_texts: string_array_lenient(map.get("sleepStartTexts")),
        sleep_end_texts: string_array_lenient(map.get("sleepEndTexts")),
        sleep_refuse_texts: string_array_lenient(map.get("sleepRefuseTexts")),
        click_sound_enabled: map
            .get("clickSoundEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        name_tooltip_enabled: map
            .get("nameTooltipEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        automation_silent: map
            .get("automationSilent")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        whisper_prompt,
        pets,
    })
}

fn read_default_value(roots: &PetRoots) -> Result<Value, String> {
    let path = roots.package_root.join("config.jsonc");
    let contents = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let value =
        parse_jsonc_text(&contents).map_err(|reason| format!("{}: {reason}", path.display()))?;
    if !value.is_object() {
        return Err(format!("{}: top level must be an object", path.display()));
    }
    Ok(value)
}

/// 只读内置默认配置（不叠加用户层、不做归一）。
pub fn read_default_config(roots: &PetRoots) -> Result<MergedConfig, String> {
    let base = read_default_value(roots)?;
    let entry = entry_config_from_value(&base)?;
    Ok(MergedConfig {
        entries: vec![("main".to_owned(), entry)],
    })
}

/// 唯一读取入口：内置默认 + 用户主配置（+ `include_packs` 为真时扫描并合并 pet pack）。
pub fn read_all_config(roots: &PetRoots, include_packs: bool) -> Result<MergedConfig, String> {
    let base = read_default_value(roots)?;
    let base_pets = base
        .get("pets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let main_overlay = match effective_user_file(roots) {
        Some(user_file) => {
            let parsed = read_jsonc_file(&user_file);
            if parsed.is_none() {
                warn_once(
                    &format!("file:{}", user_file.display()),
                    &format!(
                        "用户主配置解析失败，已按无用户配置处理：{}",
                        user_file.display()
                    ),
                );
            }
            parsed
        }
        None => None,
    };
    let mut seen_ids = HashSet::new();
    let merged_main = merge_entry(
        &base,
        main_overlay.as_ref(),
        "main-config.jsonc",
        &base_pets,
        &mut seen_ids,
    )?;
    let main_entry = entry_config_from_value(&merged_main)?;
    let mut entries = vec![("main".to_owned(), main_entry)];

    if include_packs {
        let pet_dir = roots.user_root.join("pet");
        let file_pet_base = pack_base(&base, main_overlay.as_ref());
        for file in scan_pet_files(&pet_dir) {
            let parsed = match read_jsonc_file(&file.path) {
                Some(value) => value,
                None => {
                    warn_once(
                        &format!("file:{}", file.path.display()),
                        &format!("文件宠物配置解析失败，已跳过：{}", file.path.display()),
                    );
                    continue;
                }
            };
            let label = format!("{}-config.json", file.prefix);
            let merged = merge_entry_with_fallback(
                &file_pet_base,
                Some(&parsed),
                &label,
                &base_pets,
                &mut seen_ids,
                false,
            )?;
            let has_pets = merged
                .get("pets")
                .and_then(Value::as_array)
                .is_some_and(|pets| !pets.is_empty());
            if !has_pets {
                continue;
            }
            match entry_config_from_value(&merged) {
                Ok(entry) => entries.push((file.prefix, entry)),
                Err(reason) => {
                    warn_once(
                        &format!("file:{}", file.path.display()),
                        &format!(
                            "文件宠物配置无法生效，已跳过 {}：{reason}",
                            file.path.display()
                        ),
                    );
                }
            }
        }
    }
    Ok(MergedConfig { entries })
}

fn pet_instance_from_value(
    entry_name: &str,
    value: &Value,
    entry: Arc<EntryConfig>,
) -> Option<PetInstanceConfig> {
    let map = value.as_object()?;
    let id = map.get("id")?.as_str()?.to_owned();
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(&id)
        .to_owned();
    let size = map.get("size").and_then(Value::as_f64).unwrap_or(0.0);
    let size_percent = map
        .get("sizePercent")
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite() && *number >= 1.0);
    let bool_field = |key: &str| map.get(key).and_then(Value::as_bool).unwrap_or(false);
    let display = map
        .get("display")
        .and_then(Value::as_str)
        .and_then(Display::parse)
        .unwrap_or(Display::Both);
    let position_value = map.get("position").and_then(Value::as_object);
    let corner = position_value
        .and_then(|position| position.get("corner"))
        .and_then(Value::as_str)
        .and_then(Corner::parse)
        .unwrap_or_default();
    let margin = |key: &str| {
        position_value
            .and_then(|position| position.get(key))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    let whisper_prompt = map
        .get("whisperPrompt")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    Some(PetInstanceConfig {
        id,
        name,
        size,
        size_percent,
        balance_enabled: bool_field("balanceEnabled"),
        whisper_enabled: bool_field("whisperEnabled"),
        work_status_enabled: bool_field("workStatusEnabled"),
        fixed_enabled: bool_field("fixedEnabled"),
        display,
        position: PositionSpec {
            corner,
            margin_x: margin("marginX"),
            margin_y: margin("marginY"),
        },
        whisper_prompt,
        asset_root: entry_name.to_owned(),
        extra: entry_name != "main",
        entry,
    })
}

/// 把合并后的条目拍平成桌宠实例列表（保序：条目顺序内实例顺序）。
pub fn flatten_pets(merged: &MergedConfig) -> Vec<PetInstanceConfig> {
    let mut out = Vec::new();
    for (entry_name, entry) in &merged.entries {
        let shared = Arc::new(entry.clone());
        for pet in &entry.pets {
            if let Some(config) = pet_instance_from_value(entry_name, pet, Arc::clone(&shared)) {
                out.push(config);
            }
        }
    }
    out
}

/// 按 JS 字符串默认 `sort()` 的 UTF-16 码元顺序比较文件名。
fn utf16_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// 扫描 `pet/` 下 `<前缀>-config.(json|jsonc)` 普通文件（符号链接忽略）。
///
/// 按文件名 UTF-16 顺序处理；同一前缀的 `.json` 与 `.jsonc` 同时存在时后出现的覆盖前者；
/// 目录不存在或不可读时静默返回空列表。前缀必须是合法 pet id（防路径逃逸）。
pub fn scan_pet_files(pet_dir: &Path) -> Vec<PetFileEntry> {
    let Ok(read_dir) = fs::read_dir(pet_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, String, PathBuf)> = Vec::new();
    for entry in read_dir.filter_map(Result::ok) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let prefix = if let Some(prefix) = name.strip_suffix("-config.jsonc") {
            prefix.to_owned()
        } else if let Some(prefix) = name.strip_suffix("-config.json") {
            prefix.to_owned()
        } else {
            continue;
        };
        if prefix.is_empty() {
            continue;
        }
        if !is_valid_pet_id(&prefix) {
            warn_once(
                &format!("file:{}", entry.path().display()),
                &format!("文件宠物配置前缀非法，已跳过：{name}"),
            );
            continue;
        }
        files.push((name, prefix, entry.path()));
    }
    files.sort_by(|a, b| utf16_order(&a.0, &b.0));

    let mut out: Vec<PetFileEntry> = Vec::new();
    for (_name, prefix, path) in files {
        if let Some(existing) = out.iter_mut().find(|entry| entry.prefix == prefix) {
            existing.path = path;
        } else {
            out.push(PetFileEntry { prefix, path });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("dsh-glance-pet-config-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temporary directory");
        dir
    }

    /// 最小可用的内置默认配置（字段齐全，便于合并/校验测试）。
    fn default_config() -> Value {
        serde_json::from_str(
            r#"{
                "whisperPrompt": "默认人设",
                "sleepRefuseTexts": ["拒绝"],
                "sleepStartTexts": ["开始睡"],
                "sleepEndTexts": ["醒来"],
                "chatMemoryRounds": 10,
                "memory": {
                    "provider": "local",
                    "powercontext": {
                        "endpoint": "http://127.0.0.1:9000",
                        "token": "t",
                        "optimizeQuery": false
                    }
                },
                "whisperModel": {"provider": "", "model": ""},
                "chatModel": {"provider": "", "model": ""},
                "whisperImageEnabled": true,
                "chatImageEnabled": true,
                "chatAnimationEnabled": true,
                "chatImageLimit": 20,
                "notePanelScale": 1,
                "memes": {"a": "描述"},
                "notificationsEnabled": true,
                "notifyWhenFocused": false,
                "clickSoundEnabled": true,
                "nameTooltipEnabled": true,
                "automationSilent": false,
                "confineToScreen": false,
                "trayEnabled": true,
                "environmentCity": "",
                "revealScheme": "dsh",
                "voiceEnabled": false,
                "voiceName": "edge/zh-CN-XiaoyiNeural",
                "voiceVolume": 1,
                "voiceWhisperEnabled": false,
                "voiceTodoEnabled": false,
                "voiceNotifyEnabled": false,
                "speechProvider": "dsh",
                "balanceProvider": "",
                "workStatusTexts": [["想"], ["做"], ["看"], ["等"], ["成"], ["错"]],
                "physics": {
                    "gravity": 1400,
                    "restitution": 0.78,
                    "groundFriction": 2.5,
                    "ceilingBounce": true,
                    "throwPower": 1.0,
                    "petCollision": true,
                    "hapticEnabled": true,
                    "impactAnimEnabled": true,
                    "tiltGravity": true,
                    "shakeThrow": true,
                    "dragSpring": true,
                    "flightTilt": true
                },
                "font": {"family": "candy", "size": 21, "followPet": true},
                "pets": [{
                    "name": "默认宠物",
                    "id": "main",
                    "size": 462,
                    "balanceEnabled": true,
                    "whisperEnabled": true,
                    "workStatusEnabled": true,
                    "fixedEnabled": false,
                    "display": "both",
                    "position": {"corner": "top-right", "marginX": 24, "marginY": 100}
                }],
                "menu": [],
                "animations": {
                    "idle": ["待机呼吸休闲"],
                    "turn": ["东张西望"],
                    "drag": ["被拖拽"],
                    "clicks": ["点击1", "点击2"],
                    "impacts": ["撞击1"],
                    "moves": {
                        "default": {"minDist": 60, "maxDist": 240, "margin": 20, "leadSec": 2, "tailSec": 2},
                        "actions": [{"name": "走路"}]
                    },
                    "categories": [
                        {"id": "小动作", "weight": 20, "actions": ["动作1"]},
                        {"id": "文字", "weight": 10, "noMirror": true, "actions": ["文字1"]}
                    ],
                    "events": {
                        "balance": ["余额1"],
                        "whisper": ["碎碎念1"],
                        "workStatus": [["工作A", "工作B"], "工作C", "工作D", "工作E", "工作F", "工作G"]
                    },
                    "sleep": [{"start": ["睡开始"], "loop": ["睡循环"], "end": ["睡起来"]}],
                    "baifan": ["一", "二", "三", "四", "五"]
                },
                "eventsRefreshSec": {"balance": 1800, "whisper": 300, "sleepTalk": 60},
                "animationWeights": {"idle": 10, "turn": 5, "move": 5}
            }"#,
        )
        .expect("fixture JSON parses")
    }

    fn write_package_config(dir: &Path, value: &Value) {
        fs::create_dir_all(dir).expect("create package dir");
        fs::write(
            dir.join("config.jsonc"),
            serde_json::to_string_pretty(value).expect("serialize fixture"),
        )
        .expect("write config.jsonc");
    }

    fn roots_with_package() -> (PathBuf, PetRoots) {
        let base = temp_dir();
        let package = base.join("package");
        write_package_config(&package, &default_config());
        let roots = PetRoots {
            package_root: package,
            user_root: base.join("user"),
        };
        (base, roots)
    }

    fn merged_value(overlay: Option<Value>) -> Value {
        let base = default_config();
        let base_pets = base["pets"].as_array().unwrap().clone();
        let mut seen = HashSet::new();
        merge_entry(
            &base,
            overlay.as_ref(),
            "main-config.jsonc",
            &base_pets,
            &mut seen,
        )
        .expect("merge_entry succeeds")
    }

    #[test]
    fn jsonc_strips_comments_without_touching_strings_and_rejects_broken_input() {
        let source = "{\n  // 行注释\n  \"url\": \"http://example.test/a//b\",\n  \"escaped\": \"quote \\\" /* still a string */ // also\",\n  /* 块注释\n     跨行 */\n  \"animations\": {\n    \"idle\": [\"待机呼吸休闲\", \"第二段\",],\n  },\n}\n";
        let value = parse_jsonc_text(source).expect("cleaned JSONC parses");
        assert_eq!(value["url"], "http://example.test/a//b");
        assert_eq!(value["escaped"], "quote \" /* still a string */ // also");
        assert_eq!(
            value["animations"]["idle"],
            json!(["待机呼吸休闲", "第二段"])
        );
        // CRLF / CR / 文件尾行注释
        assert_eq!(
            parse_jsonc_text("// a\r\n{\"a\": 1} // tail").unwrap()["a"],
            1
        );
        assert_eq!(parse_jsonc_text("// a\r{\"a\": 2}").unwrap()["a"], 2);
        assert_eq!(parse_jsonc_text("{\"a\": 3} // eof").unwrap()["a"], 3);
        // 未闭合块注释报错
        assert!(parse_jsonc_text("{ \"a\": 1 /* never closed").is_err());
        // 非法 JSON 报错；块注释替换成空格，不会把相邻 token 粘成新数字
        assert!(parse_jsonc_text("{ not json").is_err());
        assert!(parse_jsonc_text("1/*x*/2").is_err());
        // 尾逗号是本仓库保留的超集行为（上游不支持）
        assert!(parse_jsonc_text("{\"a\": [1,],}").is_ok());
    }

    #[test]
    fn strip_jsonc_error_renders_bilingually_and_parse_jsonc_text_keeps_zh_diagnostic() {
        use crate::i18n::Locale;

        let source = "{ \"a\": 1 /* never closed";
        let start = source.find("/*").unwrap();
        let err = strip_jsonc(source).expect_err("unterminated block comment");
        assert_eq!(
            err.render(Locale::ZhCn),
            format!("JSONC 块注释未闭合（起始字节 {start}）")
        );
        assert_eq!(
            err.render(Locale::En),
            format!("unterminated JSONC block comment at byte {start}")
        );
        assert_eq!(
            parse_jsonc_text(source).expect_err("parse fails"),
            format!("JSONC 块注释未闭合（起始字节 {start}）")
        );
        assert!(parse_jsonc_text("{ not json")
            .expect_err("invalid JSON fails")
            .starts_with("invalid JSONC: "));
    }

    #[test]
    fn user_root_prefers_non_empty_data_dir_and_effective_user_file_falls_back() {
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), None),
            PathBuf::from("/home/x/.dsh/dsh-pet")
        );
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), Some("")),
            PathBuf::from("/home/x/.dsh/dsh-pet")
        );
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), Some("/tmp/data")),
            PathBuf::from("/tmp/data")
        );

        let base = temp_dir();
        let roots = PetRoots {
            package_root: base.join("pkg"),
            user_root: base.join("user"),
        };
        assert_eq!(effective_user_file(&roots), None);
        fs::create_dir_all(&roots.user_root).unwrap();
        fs::write(roots.user_root.join("main-config.json"), "{}").unwrap();
        assert_eq!(
            effective_user_file(&roots),
            Some(roots.user_root.join("main-config.json"))
        );
        fs::write(roots.user_root.join("main-config.jsonc"), "{}").unwrap();
        assert_eq!(
            effective_user_file(&roots),
            Some(roots.user_root.join("main-config.jsonc"))
        );
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pet_id_rules_match_upstream() {
        assert!(is_valid_pet_id("main"));
        assert!(is_valid_pet_id("蓝毛小女仆"));
        assert!(is_valid_pet_id(&"a".repeat(64)));
        assert!(is_valid_pet_id("a.b"));
        assert!(is_valid_pet_id("a\u{7f}"));
        let emoji_boundary = "😀".repeat(32); // 64 UTF-16 码元
        assert!(is_valid_pet_id(&emoji_boundary));
        for invalid in [
            "",
            &"a".repeat(65),
            ".",
            "..",
            "a/b",
            "a\\b",
            "a:b",
            "a\0b",
            "a\nb",
            &"😀".repeat(33),
        ] {
            assert!(!is_valid_pet_id(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn top_level_merge_takes_base_for_missing_and_invalid_and_drops_unknown() {
        let merged = merged_value(Some(json!({
            "whisperPrompt": "   ",
            "chatMemoryRounds": "bad",
            "memes": {"任意": 1},
            "unknownTop": 42,
            "font": {"family": "comic", "size": 30, "followPet": false},
            "eventsRefreshSec": {"whisper": "120", "unknown": true, "flag": true}
        })));
        // 顶层 whisperPrompt 只要求非空字符串，不 trim
        assert_eq!(merged["whisperPrompt"], "   ");
        assert_eq!(merged["chatMemoryRounds"], 10);
        assert_eq!(merged["memes"], json!({"任意": 1}));
        assert!(merged.get("unknownTop").is_none());
        assert_eq!(merged["font"]["family"], "comic");
        // eventsRefreshSec 保留原始类型（字符串数字 / 布尔 true）
        assert_eq!(merged["eventsRefreshSec"]["whisper"], "120");
        assert_eq!(merged["eventsRefreshSec"]["flag"], true);
        assert_eq!(merged["eventsRefreshSec"]["unknown"], true);
    }

    #[test]
    fn animations_validation_matches_the_ts_shape_rules() {
        let base = default_config();
        let mut anims = base["animations"].clone();
        assert!(validate_animations(&anims));
        // idle/turn/drag/clicks 只要求数组，不校验元素类型
        anims["idle"] = json!([1, true]);
        assert!(validate_animations(&anims));
        anims["idle"] = json!("not array");
        assert!(!validate_animations(&anims));

        let mut a = base["animations"].clone();
        a["moves"] = json!({"default": null, "actions": []});
        assert!(!validate_animations(&a));
        a["moves"] = json!({"default": {}, "actions": []});
        assert!(validate_animations(&a));
        a["categories"] = json!({});
        assert!(!validate_animations(&a));
        a["categories"] = json!([]);
        a["events"] = json!({"balance": []});
        assert!(!validate_animations(&a));
        a["events"] = json!({"balance": [""]});
        assert!(!validate_animations(&a));
        a["events"] = json!({"balance": [[""]], "x": ["ok"]});
        assert!(!validate_animations(&a));
        a["events"] = json!({"balance": [["ok"]], "x": []});
        assert!(!validate_animations(&a));
        a["events"] = json!({"balance": ["ok"], "x": 5});
        assert!(!validate_animations(&a));
        a["events"] = json!({"balance": ["ok"], "other": ["a"]});
        assert!(validate_animations(&a));
        a["events"] = json!({"only": ["ok"]});
        assert!(!validate_animations(&a));

        let mut b = base["animations"].clone();
        b["baifan"] = json!(["1", "2", "3", "4"]);
        assert!(!validate_animations(&b));
        b["baifan"] = json!(["1", "2", "3", "4", ""]);
        assert!(!validate_animations(&b));
        b["baifan"] = json!(["1", "2", "3", "4", "5"]);
        assert!(validate_animations(&b));

        let mut c = base["animations"].clone();
        c["impacts"] = json!([""]);
        assert!(!validate_animations(&c));
        c["impacts"] = json!([]);
        assert!(validate_animations(&c));

        let mut d = base["animations"].clone();
        d["sleep"] = json!([]);
        assert!(!validate_animations(&d));
        d["sleep"] = json!([{"start": ["s"], "loop": ["l"]}]);
        assert!(!validate_animations(&d));
        d["sleep"] = json!([{"start": ["s"], "loop": ["l"], "end": [""]}]);
        assert!(!validate_animations(&d));
        d["sleep"] = json!([{"start": ["s"], "loop": ["l"], "end": ["e"]}]);
        assert!(validate_animations(&d));
    }

    #[test]
    fn weights_physics_font_and_other_segment_validators() {
        assert!(validate_weights(&json!({"idle": 10, "turn": 5, "move": 5})));
        assert!(validate_weights(
            &json!({"idle": "10", "turn": true, "move": 0})
        ));
        assert!(!validate_weights(
            &json!({"idle": -1, "turn": 5, "move": 5})
        ));
        assert!(!validate_weights(&json!({"idle": 10, "turn": 5})));
        assert!(validate_weights(
            &json!({"idle": 50, "turn": 50, "move": 50})
        ));

        let ok_physics = default_config()["physics"].clone();
        assert!(validate_physics(&ok_physics));
        let mut p = ok_physics.clone();
        p.as_object_mut().unwrap().remove("hapticEnabled");
        assert!(validate_physics(&p));
        p["dragSpring"] = json!("yes");
        assert!(!validate_physics(&p));
        p["dragSpring"] = json!(null);
        assert!(!validate_physics(&p));
        p["dragSpring"] = json!(true);
        p["gravity"] = json!(-1);
        assert!(!validate_physics(&p));
        p["gravity"] = json!(0);
        p["restitution"] = json!(1.1);
        assert!(!validate_physics(&p));
        p["restitution"] = json!(1);
        p["groundFriction"] = json!(0);
        p["throwPower"] = json!(0);
        assert!(!validate_physics(&p));
        p["throwPower"] = json!("1.5");
        assert!(validate_physics(&p));

        assert!(validate_font(
            &json!({"family": "candy", "size": 21, "followPet": true})
        ));
        assert!(validate_font(
            &json!({"family": "system", "size": "21", "followPet": false})
        ));
        assert!(!validate_font(
            &json!({"family": "nope", "size": 21, "followPet": true})
        ));
        assert!(!validate_font(
            &json!({"family": "candy", "size": 3, "followPet": true})
        ));
        assert!(!validate_font(
            &json!({"family": "candy", "size": 201, "followPet": true})
        ));
        assert!(!validate_font(&json!({"family": "candy", "size": 21})));

        assert!(events_refresh_sec_valid(&json!({})));
        assert!(events_refresh_sec_valid(&json!({"a": "10", "b": true})));
        assert!(!events_refresh_sec_valid(&json!({"a": 0})));
        assert!(!events_refresh_sec_valid(&json!({"a": "bad"})));
        assert!(!events_refresh_sec_valid(&json!([])));

        assert!(menu_valid(&json!([])));
        assert!(menu_valid(&json!(["chat", "anim"])));
        assert!(!menu_valid(&json!([""])));
        assert!(!menu_valid(&json!(["  "])));
        assert!(!menu_valid(&json!([1])));

        assert!(work_status_texts_valid(&json!([["a"], ["b", "c"]])));
        assert!(!work_status_texts_valid(&json!([])));
        assert!(!work_status_texts_valid(&json!([[]])));
        assert!(!work_status_texts_valid(&json!([[""]])));
        assert!(work_status_texts_valid(&json!([
            ["a"],
            ["b"],
            ["c"],
            ["d"],
            ["e"],
            ["f"],
            ["g"]
        ])));

        assert!(string_pool_valid(&json!(["a"])));
        assert!(!string_pool_valid(&json!([])));
        assert!(!string_pool_valid(&json!([""])));
        assert!(!string_pool_valid(&json!("a")));

        assert!(top_field_valid(
            "whisperModel",
            &json!({"provider": "", "model": ""})
        ));
        assert!(top_field_valid(
            "whisperModel",
            &json!({"provider": "p", "model": "m"})
        ));
        assert!(!top_field_valid(
            "whisperModel",
            &json!({"provider": "p", "model": ""})
        ));
        assert!(top_field_valid(
            "voiceName",
            &json!("edge/zh-CN-XiaoyiNeural")
        ));
        assert!(!top_field_valid("voiceName", &json!("zh-CN-XiaoyiNeural")));
        assert!(!top_field_valid("voiceName", &json!("Edge/voice")));
        assert!(top_field_valid("voiceVolume", &json!(1)));
        assert!(!top_field_valid("voiceVolume", &json!("0.5")));
        assert!(top_field_valid("balanceProvider", &json!("")));
        assert!(top_field_valid("balanceProvider", &json!("a-b")));
        assert!(!top_field_valid("balanceProvider", &json!(" a")));
        assert!(top_field_valid("environmentCity", &json!("北京")));
        assert!(!top_field_valid("environmentCity", &json!("a".repeat(33))));
        assert!(top_field_valid("revealScheme", &json!("dsh")));
        assert!(!top_field_valid("revealScheme", &json!("Dsh")));
        assert!(top_field_valid("memes", &json!(123)));
        assert!(top_field_valid("someFutureKey", &json!(null)));
    }

    #[test]
    fn pets_merge_rules_cover_size_coercion_size_percent_and_persona() {
        let overlay = json!({
            "pets": [
                {
                    "id": " a ",
                    "name": " ",
                    "size": "420",
                    "sizePercent": 40,
                    "balanceEnabled": true,
                    "whisperEnabled": false,
                    "workStatusEnabled": "bad",
                    "fixedEnabled": true,
                    "display": "desktop",
                    "position": {"corner": "bottom-left", "marginX": "12", "marginY": -3},
                    "whisperPrompt": " 人设 ",
                    "extraUnknown": 1
                },
                {
                    "id": "b",
                    "name": "乙",
                    "size": "",
                    "sizePercent": 0,
                    "display": "nope",
                    "position": {"corner": "nope", "marginX": true, "marginY": ""}
                },
                {
                    "id": "c",
                    "name": "丙",
                    "size": true,
                    "sizePercent": "40",
                    "whisperPrompt": "   "
                },
                {"id": "a", "name": "重复"},
                {"id": "../bad", "name": "坏"}
            ]
        });
        let merged = merged_value(Some(overlay));
        let pets = merged["pets"].as_array().unwrap();
        assert_eq!(pets.len(), 3, "重复/非法 id 被跳过");
        let a = &pets[0];
        assert_eq!(a["id"], "a");
        assert_eq!(a["name"], "a", "空白 name 按 id");
        assert_eq!(a["size"], 420.0);
        assert_eq!(a["sizePercent"], 40.0);
        assert_eq!(a["workStatusEnabled"], true, "非法布尔回退 base");
        assert_eq!(a["display"], "desktop");
        assert_eq!(a["position"]["corner"], "bottom-left");
        assert_eq!(a["position"]["marginX"], 12.0);
        assert_eq!(a["position"]["marginY"], -3.0);
        assert_eq!(a["whisperPrompt"], " 人设 ");
        assert!(a.get("extraUnknown").is_none());

        let b = &pets[1];
        assert_eq!(b["size"], 462.0, "\"\" 转 0 小于 min 1 被拒绝并回退 base");
        assert!(
            b.get("sizePercent").is_none(),
            "显式非法不回落 base（base 无值）"
        );
        assert_eq!(b["position"]["corner"], "top-right");
        assert_eq!(b["position"]["marginX"], 1.0, "true 转 1");
        assert_eq!(
            b["position"]["marginY"], 0.0,
            "\"\" 转 0（min=-Infinity 通过）"
        );
        assert_eq!(b["display"], "both", "非法 display 回退 base");
        assert!(b.get("whisperPrompt").is_none());

        let c = &pets[2];
        assert_eq!(c["size"], 1.0, "true 转 1 通过 size >= 1");
        assert!(
            c.get("sizePercent").is_none(),
            "字符串数字对 sizePercent 非法"
        );
        assert!(c.get("whisperPrompt").is_none(), "空白人设省略");
    }

    #[test]
    fn size_percent_explicit_invalid_does_not_fall_back_to_base_value() {
        let base = default_config();
        let mut base_with_percent = base.clone();
        base_with_percent["pets"][0]["sizePercent"] = json!(40);
        let base_pets = base_with_percent["pets"].as_array().unwrap().clone();
        let mut seen = HashSet::new();
        let merged = merge_entry(
            &base_with_percent,
            Some(&json!({"pets": [{"id": "x", "sizePercent": 0}]})),
            "main-config.jsonc",
            &base_pets,
            &mut seen,
        )
        .unwrap();
        assert!(merged["pets"][0].get("sizePercent").is_none());
        let mut seen = HashSet::new();
        let merged = merge_entry(
            &base_with_percent,
            Some(&json!({"pets": [{"id": "x"}]})),
            "main-config.jsonc",
            &base_pets,
            &mut seen,
        )
        .unwrap();
        assert_eq!(merged["pets"][0]["sizePercent"], 40.0);
    }

    #[test]
    fn pack_base_inherits_only_whitelisted_valid_fields() {
        let base = default_config();
        let overlay = json!({
            "physics": {"gravity": 1400, "restitution": 0.5, "groundFriction": 1, "ceilingBounce": false, "throwPower": 2, "petCollision": false},
            "animationWeights": {"idle": 20, "turn": 0, "move": 0},
            "font": {"family": "system", "size": 30, "followPet": false},
            "confineToScreen": "bad",
            "eventsRefreshSec": {"whisper": 99},
            "animations": {"idle": ["自定义"]},
            "unknown": 1
        });
        let packed = pack_base(&base, Some(&overlay));
        assert_eq!(packed["animationWeights"]["idle"], 20.0);
        assert_eq!(packed["physics"]["restitution"], 0.5);
        assert_eq!(packed["font"]["family"], "system");
        assert_eq!(packed["eventsRefreshSec"], json!({"whisper": 99}));
        assert_eq!(packed["confineToScreen"], false, "非法用户值直接跳过");
        assert_eq!(
            packed["animations"]["idle"], base["animations"]["idle"],
            "animations 不继承用户层"
        );
        assert!(packed.get("unknown").is_none());

        assert_eq!(pack_base(&base, None), base);
        assert_eq!(pack_base(&base, Some(&json!({}))), base);
    }

    #[test]
    fn pets_missing_empty_or_all_skipped_fall_back_to_base_pets() {
        for overlay in [
            json!({}),
            json!({"pets": []}),
            json!({"pets": [{"id": "../bad"}]}),
        ] {
            let merged = merged_value(Some(overlay));
            let pets = merged["pets"].as_array().unwrap();
            assert_eq!(pets.len(), 1);
            assert_eq!(pets[0]["id"], "main");
        }
    }

    #[test]
    fn read_all_config_reads_package_and_user_jsonc_and_skips_packs() {
        let (base, roots) = roots_with_package();
        fs::create_dir_all(&roots.user_root).unwrap();
        fs::write(
            roots.user_root.join("main-config.jsonc"),
            r#"{
                // 用户覆盖
                "animationWeights": {"idle": 0, "turn": 0, "move": 0},
                "pets": [
                    {"id": "alpha", "name": "甲", "size": 300, "display": "desktop", "position": {"corner": "top-left", "marginX": 10, "marginY": 20}},
                    {"id": "beta", "name": "乙", "size": 220, "display": "both", "position": {"corner": "bottom-right", "marginX": 30, "marginY": 40},},
                ],
            }"#,
        )
        .unwrap();
        // pet/ 下的 pack 配置在 M9.2 不扫描
        let pet_dir = roots.user_root.join("pet");
        fs::create_dir_all(&pet_dir).unwrap();
        fs::write(
            pet_dir.join("demo-config.jsonc"),
            r#"{"pets": [{"id": "packy", "name": "包", "size": 200}]}"#,
        )
        .unwrap();

        let merged = read_all_config(&roots, false).expect("read config");
        assert_eq!(merged.entries.len(), 1);
        assert_eq!(merged.entries[0].0, "main");
        assert_eq!(merged.entries[0].1.animation_weights.idle, 0.0);
        let flattened = flatten_pets(&merged);
        assert_eq!(flattened.len(), 2);
        assert_eq!(flattened[0].id, "alpha");
        assert_eq!(flattened[0].asset_root, "main");
        assert!(!flattened[0].extra);
        assert_eq!(flattened[0].display, Display::Desktop);
        assert_eq!(flattened[0].position.corner, Corner::TopLeft);
        assert_eq!(flattened[0].size, 300.0);
        assert_eq!(flattened[1].id, "beta");
        assert_eq!(flattened[1].entry.animations.clicks, vec!["点击1", "点击2"]);

        // 默认配置读取不叠加用户层
        let defaults = read_default_config(&roots).expect("default config");
        let default_pets = flatten_pets(&defaults);
        assert_eq!(default_pets.len(), 1);
        assert_eq!(default_pets[0].id, "main");
        assert_eq!(defaults.entries[0].1.animation_weights.idle, 10.0);
        assert_eq!(defaults.entries[0].1.events_refresh_sec["balance"], 1800.0);
        assert_eq!(defaults.entries[0].1.font.family, "candy");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn legacy_json_fallback_and_parse_failure_do_not_fall_back_to_legacy() {
        let (base, roots) = roots_with_package();
        fs::create_dir_all(&roots.user_root).unwrap();
        fs::write(
            roots.user_root.join("main-config.json"),
            r#"{"pets": [{"id": "legacy", "name": "旧", "size": 300}]}"#,
        )
        .unwrap();
        let merged = read_all_config(&roots, false).unwrap();
        assert_eq!(flatten_pets(&merged)[0].id, "legacy");

        // .jsonc 存在但解析失败：不回落 .json，按无用户层处理
        fs::write(roots.user_root.join("main-config.jsonc"), "{ broken jsonc").unwrap();
        let merged = read_all_config(&roots, false).unwrap();
        let pets = flatten_pets(&merged);
        assert_eq!(pets.len(), 1);
        assert_eq!(pets[0].id, "main");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn merge_warnings_are_emitted_once_and_clear_resets_the_dedupe_set() {
        clear_warn_once();
        let label = "warn-once-test.jsonc";
        let base = default_config();
        let base_pets = base["pets"].as_array().unwrap().clone();
        let overlay = json!({
            "chatMemoryRounds": "bad",
            "font": {"family": "nope", "size": 21, "followPet": true},
            "pets": [
                {"id": "../bad", "name": "坏"},
                {"id": "ok", "name": " "}
            ]
        });
        let mut seen = HashSet::new();
        merge_entry(&base, Some(&overlay), label, &base_pets, &mut seen)
            .expect("merge succeeds with fallbacks");
        let prefix = format!("{label}:");
        let first = warn_messages_with_prefix(&prefix);
        let count = first.len();
        assert!(
            count >= 4,
            "expected warnings for invalid fields/name/id: {first:?}"
        );
        assert!(
            first
                .iter()
                .any(|message| message.contains("chatMemoryRounds")),
            "{first:?}"
        );
        assert!(
            first.iter().any(|message| message.contains("font")),
            "{first:?}"
        );
        assert!(
            first.iter().any(|message| message.contains("../bad")),
            "{first:?}"
        );
        assert!(
            first.iter().any(|message| message.contains("缺少 name")),
            "{first:?}"
        );

        // 同一组错误再次合并：warnOnce 不再重复发出
        let mut seen = HashSet::new();
        merge_entry(&base, Some(&overlay), label, &base_pets, &mut seen).expect("second merge");
        assert_eq!(
            warn_messages_with_prefix(&prefix).len(),
            count,
            "warnOnce must deduplicate"
        );

        // clear_warn_once 清的是同一份集合：再合并会重新发一次
        clear_warn_once();
        assert!(warn_messages_with_prefix(&prefix).is_empty());
        let mut seen = HashSet::new();
        merge_entry(&base, Some(&overlay), label, &base_pets, &mut seen).expect("third merge");
        assert_eq!(
            warn_messages_with_prefix(&prefix).len(),
            count,
            "cleared warnings fire again"
        );
        clear_warn_once();
    }

    #[test]
    fn effective_physics_consumes_missing_optional_keys_per_consumer_semantics() {
        let mut base = default_config();
        base["physics"] = json!({
            "gravity": 1400, "restitution": 0.78, "groundFriction": 2.5,
            "ceilingBounce": true, "throwPower": 1.0, "petCollision": true
        });
        let entry = entry_config_from_value(&base).expect("entry with minimal physics");
        assert!(entry.physics.drag_spring);
        assert!(entry.physics.impact_anim_enabled);
        assert!(entry.physics.flight_tilt);
        assert!(entry.physics.haptic_enabled);
        assert!(!entry.physics.tilt_gravity);
        assert!(!entry.physics.shake_throw);

        base["physics"] = json!({
            "gravity": 1400, "restitution": 0.78, "groundFriction": 2.5,
            "ceilingBounce": true, "throwPower": 1.0, "petCollision": true,
            "dragSpring": false, "impactAnimEnabled": false, "flightTilt": false,
            "hapticEnabled": false, "tiltGravity": true, "shakeThrow": true
        });
        let entry = entry_config_from_value(&base).expect("entry with explicit booleans");
        assert!(!entry.physics.drag_spring);
        assert!(!entry.physics.impact_anim_enabled);
        assert!(!entry.physics.flight_tilt);
        assert!(!entry.physics.haptic_enabled);
        assert!(entry.physics.tilt_gravity);
        assert!(entry.physics.shake_throw);

        // 整段非法回退内置默认。
        base["physics"] = json!({"gravity": -5});
        let entry = entry_config_from_value(&base).expect("entry with invalid physics");
        assert_eq!(entry.physics, PhysicsParams::default());
    }

    #[test]
    fn flatten_keeps_entry_order_and_flattens_the_full_entry_field_list() {
        let mut entry_a = entry_config_from_value(&default_config()).unwrap();
        entry_a.animation_weights = Weights {
            idle: 11.0,
            turn: 2.0,
            move_anim: 3.0,
        };
        entry_a.events_refresh_sec = BTreeMap::from([("whisper".to_owned(), 42.0)]);
        entry_a.physics = PhysicsParams {
            gravity: 600.0,
            ..PhysicsParams::default()
        };
        entry_a.font = FontConfig {
            family: "system".to_owned(),
            size: 30.0,
            follow_pet: false,
        };
        entry_a.menu = Some(vec!["chat".to_owned(), "anim".to_owned()]);
        entry_a.confine_to_screen = true;
        entry_a.work_status_texts = vec![vec!["想".to_owned(), "做".to_owned()]];
        entry_a.sleep_start_texts = vec!["开始睡".to_owned()];
        entry_a.sleep_end_texts = vec!["醒来".to_owned()];
        entry_a.sleep_refuse_texts = vec!["拒绝".to_owned()];
        entry_a.click_sound_enabled = false;
        entry_a.name_tooltip_enabled = false;
        entry_a.automation_silent = true;
        entry_a.whisper_prompt = Some("条目人设".to_owned());
        entry_a.pets = vec![json!({
            "id": "main", "name": "默认", "size": 420, "sizePercent": 40,
            "balanceEnabled": false, "whisperEnabled": false, "workStatusEnabled": false,
            "fixedEnabled": false, "display": "both",
            "position": {"corner": "top-right", "marginX": 24, "marginY": 100}
        })];

        let mut entry_b = entry_a.clone();
        entry_b.pets = vec![json!({
            "id": "pack-pet", "name": "包", "size": 300,
            "balanceEnabled": true, "whisperEnabled": true, "workStatusEnabled": true,
            "fixedEnabled": true, "display": "desktop",
            "position": {"corner": "bottom-right", "marginX": 1, "marginY": 2},
            "whisperPrompt": "实例人设"
        })];
        let merged = MergedConfig {
            entries: vec![
                ("alpha".to_owned(), entry_a.clone()),
                ("beta".to_owned(), entry_b),
            ],
        };
        let flattened = flatten_pets(&merged);
        assert_eq!(flattened.len(), 2);

        let first = &flattened[0];
        assert_eq!(first.id, "main");
        assert_eq!(first.name, "默认");
        assert_eq!(first.size, 420.0);
        assert_eq!(first.size_percent, Some(40.0));
        assert!(!first.balance_enabled);
        assert!(!first.whisper_enabled);
        assert!(!first.work_status_enabled);
        assert!(!first.fixed_enabled);
        assert_eq!(first.display, Display::Both);
        assert_eq!(first.position.corner, Corner::TopRight);
        assert_eq!(first.position.margin_x, 24.0);
        assert_eq!(first.position.margin_y, 100.0);
        assert_eq!(first.whisper_prompt, None, "实例人设不拍平，留由条目回落");
        assert_eq!(first.asset_root, "alpha");
        assert!(first.extra);
        // 条目级字段完整挂到实例上
        assert_eq!(*first.entry, entry_a);
        assert_eq!(first.entry.animation_weights.idle, 11.0);
        assert_eq!(first.entry.events_refresh_sec["whisper"], 42.0);
        assert_eq!(first.entry.physics.gravity, 600.0);
        assert_eq!(first.entry.font.family, "system");
        assert_eq!(
            first.entry.menu.as_deref(),
            Some(["chat".to_owned(), "anim".to_owned()].as_slice())
        );
        assert!(first.entry.confine_to_screen);
        assert_eq!(first.entry.work_status_texts, vec![vec!["想", "做"]]);
        assert_eq!(first.entry.sleep_start_texts, vec!["开始睡"]);
        assert_eq!(first.entry.sleep_end_texts, vec!["醒来"]);
        assert_eq!(first.entry.sleep_refuse_texts, vec!["拒绝"]);
        assert_eq!(first.entry.whisper_prompt.as_deref(), Some("条目人设"));
        // main-only 字段留在条目上，不进实例顶层字段
        assert!(!first.entry.click_sound_enabled);
        assert!(!first.entry.name_tooltip_enabled);
        assert!(first.entry.automation_silent);

        let second = &flattened[1];
        assert_eq!(second.asset_root, "beta");
        assert!(second.extra);
        assert!(second.fixed_enabled);
        assert_eq!(second.display, Display::Desktop);
        assert_eq!(second.position.corner, Corner::BottomRight);
        assert_eq!(second.whisper_prompt.as_deref(), Some("实例人设"));
    }

    #[test]
    fn display_filter_keeps_only_desktop_visible_entries() {
        assert!(Display::Desktop.is_desktop_visible());
        assert!(Display::Both.is_desktop_visible());
        assert!(!Display::Web.is_desktop_visible());
        assert!(!Display::None.is_desktop_visible());
        assert!(Display::Web.is_web_visible());
        assert!(Display::Both.is_web_visible());
        assert!(!Display::Desktop.is_web_visible());
        assert!(!Display::None.is_web_visible());
        assert_eq!(Display::parse("both"), Some(Display::Both));
        assert_eq!(Display::parse("unknown"), None);
    }

    #[test]
    fn scan_pet_files_filters_sorts_and_overwrites_same_prefix() {
        let base = temp_dir();
        let pet_dir = base.join("pet");
        fs::create_dir_all(&pet_dir).unwrap();
        fs::write(pet_dir.join("b-config.json"), "{}").unwrap();
        fs::write(pet_dir.join("b-config.jsonc"), "{}").unwrap();
        fs::write(pet_dir.join("a-config.json"), "{}").unwrap();
        fs::write(pet_dir.join("中文-config.jsonc"), "{}").unwrap();
        fs::write(pet_dir.join("notes.txt"), "{}").unwrap();
        fs::write(pet_dir.join("a-config.txt"), "{}").unwrap();
        fs::create_dir_all(pet_dir.join("dir-config.json")).unwrap();
        fs::write(pet_dir.join("..-config.json"), "{}").unwrap();
        fs::write(pet_dir.join("bad:name-config.json"), "{}").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            pet_dir.join("a-config.json"),
            pet_dir.join("linked-config.json"),
        )
        .unwrap();

        let files = scan_pet_files(&pet_dir);
        let prefixes: Vec<&str> = files.iter().map(|file| file.prefix.as_str()).collect();
        assert_eq!(prefixes, ["a", "b", "中文"]);
        assert_eq!(files[0].path, pet_dir.join("a-config.json"));
        assert_eq!(
            files[1].path,
            pet_dir.join("b-config.jsonc"),
            "同名前缀按文件名排序，后出现的 .jsonc 覆盖 .json"
        );
        assert_eq!(files[2].path, pet_dir.join("中文-config.jsonc"));
        assert!(scan_pet_files(&base.join("missing")).is_empty());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn read_all_config_scans_packs_with_isolation_and_main_fallback_rules() {
        let (base, roots) = roots_with_package();
        let user = &roots.user_root;
        fs::create_dir_all(user).unwrap();
        fs::write(
            user.join("main-config.jsonc"),
            r#"{
                "animationWeights": {"idle": 21, "turn": 1, "move": 1},
                "pets": [
                    {"id": "common", "name": "主", "size": 300, "display": "desktop"},
                ],
            }"#,
        )
        .unwrap();
        let pet_dir = user.join("pet");
        fs::create_dir_all(&pet_dir).unwrap();
        fs::write(
            pet_dir.join("alpha-config.jsonc"),
            r#"{
                // 包 A
                "font": {"family": "system", "size": 30, "followPet": false},
                "pets": [
                    {"id": "common", "name": "重复"},
                    {"id": "alpha-pet", "name": "甲宠", "size": 220, "display": "both", "position": {"corner": "bottom-left", "marginX": 1, "marginY": 2}},
                ],
            }"#,
        )
        .unwrap();
        // 全部 id 与 main 重复：整条跳过，不克隆 id="main"
        fs::write(
            pet_dir.join("beta-config.json"),
            r#"{"pets": [{"id": "common", "name": "重复"}]}"#,
        )
        .unwrap();
        // pets 缺失 / 空 / 全非法：整条跳过
        fs::write(pet_dir.join("gamma-config.json"), r#"{"menu": ["anim"]}"#).unwrap();
        fs::write(pet_dir.join("delta-config.json"), r#"{"pets": []}"#).unwrap();
        fs::write(
            pet_dir.join("epsilon-config.json"),
            r#"{"pets": [{"id": "../bad"}]}"#,
        )
        .unwrap();
        fs::write(pet_dir.join("broken-config.jsonc"), "{ not jsonc").unwrap();
        fs::write(
            pet_dir.join("..-config.json"),
            r#"{"pets": [{"id": "escape", "name": "逃"}]}"#,
        )
        .unwrap();

        let only_main = read_all_config(&roots, false).unwrap();
        assert_eq!(only_main.entries.len(), 1);
        assert_eq!(only_main.entries[0].0, "main");
        let only_flat = flatten_pets(&only_main);
        assert_eq!(only_flat.len(), 1);
        assert_eq!(only_flat[0].id, "common");

        let merged = read_all_config(&roots, true).unwrap();
        let names: Vec<&str> = merged
            .entries
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["main", "alpha"]);
        let alpha = &merged.entries[1].1;
        assert_eq!(
            alpha.animation_weights.idle, 21.0,
            "packBase 继承用户白名单字段"
        );
        assert_eq!(alpha.font.family, "system");
        assert_eq!(alpha.pets.len(), 1);
        assert_eq!(alpha.pets[0]["id"], "alpha-pet");
        assert_eq!(
            alpha.animations.idle,
            vec!["待机呼吸休闲".to_owned()],
            "pack 不继承用户层 animations"
        );
        let flattened = flatten_pets(&merged);
        assert_eq!(flattened.len(), 2);
        assert_eq!(flattened[0].id, "common");
        assert_eq!(flattened[0].asset_root, "main");
        assert!(!flattened[0].extra);
        assert_eq!(flattened[1].id, "alpha-pet");
        assert_eq!(flattened[1].asset_root, "alpha");
        assert!(flattened[1].extra);
        assert_eq!(flattened[1].size, 220.0);
        assert_eq!(flattened[1].position.corner, Corner::BottomLeft);

        // 用户主配置缺失时仍回退内置 basePets；pack 继续合并。
        fs::remove_file(user.join("main-config.jsonc")).unwrap();
        let defaults = read_all_config(&roots, true).unwrap();
        let default_names: Vec<&str> = defaults
            .entries
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(default_names, ["main", "alpha"]);
        let default_flat = flatten_pets(&defaults);
        assert!(default_flat
            .iter()
            .any(|pet| pet.id == "main" && pet.asset_root == "main"));
        assert!(default_flat
            .iter()
            .any(|pet| pet.id == "alpha-pet" && pet.asset_root == "alpha"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pack_parse_failure_is_skipped_and_warns_once() {
        let (base, roots) = roots_with_package();
        let pet_dir = roots.user_root.join("pet");
        fs::create_dir_all(&pet_dir).unwrap();
        let broken = pet_dir.join("broken-warn-config.jsonc");
        fs::write(&broken, "{ broken").unwrap();
        let prefix = format!("file:{}", broken.display());
        let first = read_all_config(&roots, true).unwrap();
        assert_eq!(first.entries.len(), 1);
        let count = warn_messages_with_prefix(&prefix).len();
        assert_eq!(count, 1, "parse failure warns once");
        let _ = read_all_config(&roots, true).unwrap();
        assert_eq!(
            warn_messages_with_prefix(&prefix).len(),
            count,
            "warnOnce 去重"
        );
        fs::remove_dir_all(&base).unwrap();
    }
}

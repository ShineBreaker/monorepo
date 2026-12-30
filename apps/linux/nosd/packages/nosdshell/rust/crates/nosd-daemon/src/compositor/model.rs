//! 合成器域规范化模型与增量列表 diff 引擎。
//!
//! 所有后端最终都归一为 [`WorkspaceRow`] / [`WindowRow`] / [`CompositorState`]，
//! 由 [`diff_rows`] 计算最小 `ListOp` 序列：只对真实变化的字段发 `Patch`，
//! 位置变化发 `Move`，新增/删除发 `Upsert`/`Remove`，绝不无条件 `Reset`。

use std::collections::{BTreeMap, HashMap, HashSet};

use nosd_protocol::{ListOp, Value};

pub const TOPIC_STATE: &str = "compositor.state";
pub const TOPIC_WORKSPACES: &str = "compositor.workspaces";
pub const TOPIC_WINDOWS: &str = "compositor.windows";

/// 行主键：数值型 id 用数字发射，字符串 id（或异常负数）用文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    Number(u64),
    Text(String),
}

impl RowId {
    pub fn key(&self) -> String {
        match self {
            Self::Number(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Number(value) => Value::from(*value),
            Self::Text(value) => Value::Text(value.clone()),
        }
    }
}

pub trait RowModel: Clone {
    fn row_key(&self) -> String;
    fn to_row_value(&self) -> Value;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub id: RowId,
    pub idx: u64,
    pub name: String,
    pub output: String,
    pub is_focused: bool,
    pub is_active: bool,
    pub is_urgent: bool,
    pub is_occupied: bool,
    pub active_window_id: String,
}

impl RowModel for WorkspaceRow {
    fn row_key(&self) -> String {
        self.id.key()
    }

    fn to_row_value(&self) -> Value {
        Value::object([
            ("key", Value::Text(self.row_key())),
            ("id", self.id.to_value()),
            ("idx", Value::from(self.idx)),
            ("name", Value::Text(self.name.clone())),
            ("output", Value::Text(self.output.clone())),
            ("isFocused", Value::Bool(self.is_focused)),
            ("isActive", Value::Bool(self.is_active)),
            ("isUrgent", Value::Bool(self.is_urgent)),
            ("isOccupied", Value::Bool(self.is_occupied)),
            (
                "activeWindowId",
                Value::Text(self.active_window_id.clone()),
            ),
        ])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRow {
    pub id: RowId,
    pub title: String,
    pub app_id: String,
    pub workspace_id: String,
    pub output: String,
    pub is_focused: bool,
    pub is_floating: bool,
    pub is_fullscreen: bool,
    pub is_urgent: bool,
    pub pid: i64,
}

impl RowModel for WindowRow {
    fn row_key(&self) -> String {
        self.id.key()
    }

    fn to_row_value(&self) -> Value {
        Value::object([
            ("key", Value::Text(self.row_key())),
            ("id", self.id.to_value()),
            ("title", Value::Text(self.title.clone())),
            ("appId", Value::Text(self.app_id.clone())),
            ("workspaceId", Value::Text(self.workspace_id.clone())),
            ("output", Value::Text(self.output.clone())),
            ("isFocused", Value::Bool(self.is_focused)),
            ("isFloating", Value::Bool(self.is_floating)),
            ("isFullscreen", Value::Bool(self.is_fullscreen)),
            ("isUrgent", Value::Bool(self.is_urgent)),
            ("pid", Value::from(self.pid)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutputInfo {
    pub name: String,
    pub scale: f64,
    pub width: u64,
    pub height: u64,
    pub x: i64,
    pub y: i64,
    pub refresh: f64,
    pub transform: String,
    pub logical_width: u64,
    pub logical_height: u64,
}

impl OutputInfo {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("name", Value::Text(self.name.clone())),
            ("scale", Value::from(self.scale)),
            ("width", Value::from(self.width)),
            ("height", Value::from(self.height)),
            ("x", Value::from(self.x)),
            ("y", Value::from(self.y)),
            ("refresh", Value::from(self.refresh)),
            ("transform", Value::Text(self.transform.clone())),
            ("logicalWidth", Value::from(self.logical_width)),
            ("logicalHeight", Value::from(self.logical_height)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompositorState {
    pub backend: String,
    pub is_niri: bool,
    pub is_sway: bool,
    pub overview_active: bool,
    pub has_focused_window: bool,
    pub focused_window_id: String,
    pub focused_window_index: i64,
    pub focused_window_title: String,
    pub focused_window_app_id: String,
    pub focused_workspace_id: String,
    pub focused_output: String,
    pub keyboard_layout: String,
    pub keyboard_layouts: Vec<String>,
    pub keyboard_layout_index: u64,
    pub fullscreen_outputs: Vec<String>,
    pub display_scales: BTreeMap<String, OutputInfo>,
    pub blur_supported: bool,
}

impl Default for CompositorState {
    fn default() -> Self {
        Self {
            backend: "none".to_owned(),
            is_niri: false,
            is_sway: false,
            overview_active: false,
            has_focused_window: false,
            focused_window_id: String::new(),
            focused_window_index: -1,
            focused_window_title: String::new(),
            focused_window_app_id: String::new(),
            focused_workspace_id: String::new(),
            focused_output: String::new(),
            keyboard_layout: String::new(),
            keyboard_layouts: Vec::new(),
            keyboard_layout_index: 0,
            fullscreen_outputs: Vec::new(),
            display_scales: BTreeMap::new(),
            blur_supported: true,
        }
    }
}

impl CompositorState {
    pub fn for_backend(backend: &str) -> Self {
        let mut state = Self::default();
        state.backend = backend.to_owned();
        state.is_niri = backend == "niri";
        state.is_sway = backend == "sway";
        state
    }

    pub fn to_value(&self) -> Value {
        let scales = self
            .display_scales
            .iter()
            .map(|(name, info)| (Value::Text(name.clone()), info.to_value()))
            .collect();
        Value::object([
            ("backend", Value::Text(self.backend.clone())),
            ("isNiri", Value::Bool(self.is_niri)),
            ("isSway", Value::Bool(self.is_sway)),
            ("overviewActive", Value::Bool(self.overview_active)),
            ("hasFocusedWindow", Value::Bool(self.has_focused_window)),
            (
                "focusedWindowId",
                Value::Text(self.focused_window_id.clone()),
            ),
            (
                "focusedWindowIndex",
                Value::from(self.focused_window_index),
            ),
            (
                "focusedWindowTitle",
                Value::Text(self.focused_window_title.clone()),
            ),
            (
                "focusedWindowAppId",
                Value::Text(self.focused_window_app_id.clone()),
            ),
            (
                "focusedWorkspaceId",
                Value::Text(self.focused_workspace_id.clone()),
            ),
            ("focusedOutput", Value::Text(self.focused_output.clone())),
            (
                "keyboardLayout",
                Value::Text(self.keyboard_layout.clone()),
            ),
            (
                "keyboardLayouts",
                Value::Array(
                    self.keyboard_layouts
                        .iter()
                        .map(|name| Value::Text(name.clone()))
                        .collect(),
                ),
            ),
            (
                "keyboardLayoutIndex",
                Value::from(self.keyboard_layout_index),
            ),
            (
                "fullscreenOutputs",
                Value::Array(
                    self.fullscreen_outputs
                        .iter()
                        .map(|name| Value::Text(name.clone()))
                        .collect(),
                ),
            ),
            ("displayScales", Value::Map(scales)),
            ("blurSupported", Value::Bool(self.blur_supported)),
        ])
    }

    /// 只返回与 `previous` 不同的标量字段；无变化时为 None。
    pub fn changed_fields(&self, previous: &Self) -> Option<Value> {
        value_field_diff(&previous.to_value(), &self.to_value(), &[])
    }
}

/// 比较两个对象 Value，返回 `next` 中新增或变化（且不在 `skip` 内）的字段。
pub fn value_field_diff(previous: &Value, next: &Value, skip: &[&str]) -> Option<Value> {
    let (Value::Map(old_entries), Value::Map(new_entries)) = (previous, next) else {
        return if previous == next {
            None
        } else {
            Some(next.clone())
        };
    };
    let mut changed = Vec::new();
    for (key_value, value) in new_entries {
        let Value::Text(key) = key_value else {
            continue;
        };
        if skip.iter().any(|skipped| *skipped == key.as_str()) {
            continue;
        }
        let old_value = old_entries
            .iter()
            .find(|(candidate, _)| matches!(candidate, Value::Text(text) if text == key))
            .map(|(_, value)| value);
        if old_value != Some(value) {
            changed.push((key_value.clone(), value.clone()));
        }
    }
    if changed.is_empty() {
        None
    } else {
        Some(Value::Map(changed))
    }
}

/// 根据旧行与新行计算最小增量列表操作序列。
///
/// 顺序固定为：Remove（旧行顺序）→ Upsert/Patch（新行顺序）→ Move（使顺序对齐）。
/// 不产生 `ListOp::Reset`。
pub fn diff_rows<T: RowModel>(previous: &[T], next: &[T]) -> Vec<ListOp> {
    let old_by_key: HashMap<String, &T> = previous
        .iter()
        .map(|row| (row.row_key(), row))
        .collect();
    let next_keys: HashSet<String> = next.iter().map(|row| row.row_key()).collect();

    let mut ops = Vec::new();

    for row in previous {
        let key = row.row_key();
        if !next_keys.contains(&key) {
            ops.push(ListOp::Remove { key });
        }
    }

    for row in next {
        let key = row.row_key();
        match old_by_key.get(&key) {
            None => ops.push(ListOp::Upsert {
                key,
                index: None,
                row: row.to_row_value(),
            }),
            Some(old_row) => {
                let old_value = old_row.to_row_value();
                let new_value = row.to_row_value();
                if let Some(fields) = value_field_diff(&old_value, &new_value, &["key"]) {
                    ops.push(ListOp::Patch { key, fields });
                }
            }
        }
    }

    // 当前顺序 = 旧行中仍存在者保持原顺序，再追加新行（按新行顺序）。
    let mut current: Vec<String> = previous
        .iter()
        .map(|row| row.row_key())
        .filter(|key| next_keys.contains(key))
        .collect();
    for row in next {
        let key = row.row_key();
        if !old_by_key.contains_key(&key) {
            current.push(key);
        }
    }

    for (index, target_key) in next.iter().map(|row| row.row_key()).enumerate() {
        if current.get(index).map(String::as_str) == Some(target_key.as_str()) {
            continue;
        }
        let Some(position) = current.iter().position(|key| key == &target_key) else {
            continue;
        };
        if position == index {
            continue;
        }
        ops.push(ListOp::Move {
            key: target_key.clone(),
            index: index as u64,
        });
        let key = current.remove(position);
        current.insert(index, key);
    }

    ops
}

pub(crate) fn normalize_name(value: Option<&Value>) -> String {
    match value {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

pub(crate) fn text_field(value: &Value, key: &str) -> String {
    normalize_name(value.get(key))
}

pub(crate) fn bool_field(value: &Value, key: &str) -> bool {
    value.as_bool(key).unwrap_or(false)
}

pub(crate) fn u64_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(value_to_u64)
}

pub(crate) fn i64_field(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(value_to_i64)
}

pub(crate) fn value_to_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Unsigned(number) => Some(*number),
        Value::Negative(_) => None,
        Value::Float(number) if *number >= 0.0 && number.fract() == 0.0 => {
            if *number <= u64::MAX as f64 {
                Some(*number as u64)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Unsigned(number) => i64::try_from(*number).ok(),
        Value::Negative(number) => {
            if *number <= (i64::MAX as u64) {
                Some(-1i64 - (*number as i64))
            } else {
                None
            }
        }
        Value::Float(number) if number.fract() == 0.0 => {
            if *number >= i64::MIN as f64 && *number <= i64::MAX as f64 {
                Some(*number as i64)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn value_to_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Unsigned(number) => Some(*number as f64),
        Value::Negative(number) => Some(-1.0 - (*number as f64)),
        Value::Float(number) => Some(*number),
        _ => None,
    }
}

pub(crate) fn f64_field(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(value_to_f64)
}

pub(crate) fn string_array_field(value: &Value, key: &str) -> Vec<String> {
    value
        .as_array(key)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn normalize_refresh(raw: f64) -> f64 {
    if raw >= 1000.0 {
        raw / 1000.0
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(id: u64, name: &str, idx: u64) -> WorkspaceRow {
        WorkspaceRow {
            id: RowId::Number(id),
            idx,
            name: name.to_owned(),
            output: "eDP-1".to_owned(),
            is_focused: idx == 1,
            is_active: idx == 1,
            is_urgent: false,
            is_occupied: false,
            active_window_id: String::new(),
        }
    }

    #[test]
    fn diff_adds_patches_moves_and_never_resets() {
        let a = ws(1, "one", 1);
        let b = ws(2, "two", 2);
        let ops = diff_rows::<WorkspaceRow>(&[], &[a.clone(), b.clone()]);
        assert!(matches!(&ops[0], ListOp::Upsert { key, .. } if key == "1"));
        assert!(!ops.iter().any(|op| matches!(op, ListOp::Reset { .. })));

        let mut b_focused = b.clone();
        b_focused.is_focused = true;
        let ops = diff_rows(&[a.clone(), b.clone()], &[a.clone(), b_focused.clone()]);
        assert_eq!(ops.len(), 1);
        match &ops[0] {
            ListOp::Patch { key, fields } => {
                assert_eq!(key, "2");
                assert_eq!(fields.get("isFocused"), Some(&Value::Bool(true)));
                assert_eq!(fields.get("isActive"), None);
                assert_eq!(fields.get("key"), None);
            }
            other => panic!("unexpected op: {other:?}"),
        }

        let ops = diff_rows(&[a.clone(), b.clone()], &[b.clone(), a.clone()]);
        assert!(!ops.is_empty());
        assert!(matches!(ops[0], ListOp::Move { ref key, index: 0 } if key == "2"));
    }
}

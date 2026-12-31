//! Sway/i3-ipc 协议：二进制帧编解码、GET_* 解析、事件状态机与双连接客户端。

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use nosd_protocol::Value;

use super::model::{
    bool_field, f64_field, i64_field, normalize_name, normalize_refresh, string_array_field,
    text_field, u64_field, value_to_i64, value_to_u64, CompositorState, OutputInfo, RowId,
    RowModel, WindowRow, WorkspaceRow,
};

pub const I3_IPC_MAGIC: &[u8; 6] = b"i3-ipc";
pub const I3_HEADER_LEN: usize = 14;
pub const MAX_IPC_PAYLOAD: usize = 16 * 1024 * 1024;

pub const IPC_RUN_COMMAND: u32 = 0;
pub const IPC_GET_WORKSPACES: u32 = 1;
pub const IPC_SUBSCRIBE: u32 = 2;
pub const IPC_GET_OUTPUTS: u32 = 3;
pub const IPC_GET_TREE: u32 = 4;
pub const IPC_GET_INPUTS: u32 = 100;

pub const IPC_EVENT_WORKSPACE: u32 = 0x8000_0000;
pub const IPC_EVENT_OUTPUT: u32 = 0x8000_0001;
pub const IPC_EVENT_WINDOW: u32 = 0x8000_0003;
/// Sway 的 input 事件类型（sway/ipc-server.h 定义）。
pub const IPC_EVENT_INPUT: u32 = 0x8000_0015;
const IPC_EVENT_INPUT_LEGACY: u32 = 0x8000_0009;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpcFrame {
    pub kind: u32,
    pub payload: Vec<u8>,
}

fn parse_header(bytes: &[u8]) -> Result<(u32, usize), String> {
    if bytes.len() < I3_HEADER_LEN {
        return Err(format!(
            "i3-ipc frame too short: {} bytes",
            bytes.len()
        ));
    }
    if &bytes[..6] != I3_IPC_MAGIC {
        return Err("invalid i3-ipc magic".to_owned());
    }
    let length = u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]) as usize;
    if length > MAX_IPC_PAYLOAD {
        return Err(format!("i3-ipc payload too large: {length} bytes"));
    }
    let kind = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);
    Ok((kind, length))
}

pub fn encode_ipc_frame(kind: u32, payload: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > MAX_IPC_PAYLOAD {
        return Err(format!(
            "i3-ipc payload too large: {} bytes",
            payload.len()
        ));
    }
    let mut out = Vec::with_capacity(I3_HEADER_LEN + payload.len());
    out.extend_from_slice(I3_IPC_MAGIC);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

pub fn decode_ipc_frame(bytes: &[u8]) -> Result<IpcFrame, String> {
    let (kind, length) = parse_header(bytes)?;
    let total = I3_HEADER_LEN
        .checked_add(length)
        .ok_or_else(|| "i3-ipc length overflow".to_owned())?;
    if bytes.len() < total {
        return Err(format!(
            "truncated i3-ipc frame: need {total} bytes, got {}",
            bytes.len()
        ));
    }
    if bytes.len() > total {
        return Err(format!(
            "trailing bytes after i3-ipc frame: {} extra",
            bytes.len() - total
        ));
    }
    Ok(IpcFrame {
        kind,
        payload: bytes[I3_HEADER_LEN..total].to_vec(),
    })
}

pub fn encode_json_frame(kind: u32, value: &Value) -> Result<Vec<u8>, String> {
    let text = crate::json::to_string(value);
    encode_ipc_frame(kind, text.as_bytes())
}

pub fn decode_json_frame(bytes: &[u8]) -> Result<(u32, Value), String> {
    let frame = decode_ipc_frame(bytes)?;
    let text = String::from_utf8(frame.payload)
        .map_err(|err| format!("i3-ipc payload is not UTF-8: {err}"))?;
    let value = crate::json::parse(&text)?;
    Ok((frame.kind, value))
}

pub fn event_name(kind: u32) -> Option<&'static str> {
    match kind {
        IPC_EVENT_WORKSPACE => Some("workspace"),
        IPC_EVENT_OUTPUT => Some("output"),
        IPC_EVENT_WINDOW => Some("window"),
        IPC_EVENT_INPUT | IPC_EVENT_INPUT_LEGACY => Some("input"),
        _ => None,
    }
}

pub fn event_type(name: &str) -> Option<u32> {
    match name {
        "workspace" => Some(IPC_EVENT_WORKSPACE),
        "output" => Some(IPC_EVENT_OUTPUT),
        "window" => Some(IPC_EVENT_WINDOW),
        "input" => Some(IPC_EVENT_INPUT),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct SwayWorkspace {
    id: u64,
    num: u64,
    name: String,
    output: String,
    visible: bool,
    focused: bool,
    urgent: bool,
}

#[derive(Clone, Debug)]
struct SwayWindow {
    id: u64,
    title: String,
    app_id: String,
    workspace_id: String,
    output: String,
    is_focused: bool,
    is_floating: bool,
    is_fullscreen: bool,
    is_urgent: bool,
    pid: i64,
}

#[derive(Clone, Debug, Default)]
struct NodeMeta {
    workspace_id: String,
    output: String,
    floating: bool,
}

fn parse_workspace(value: &Value) -> Option<SwayWorkspace> {
    let id = u64_field(value, "id")?;
    if id < 1 {
        return None;
    }
    let num = u64_field(value, "num")?;
    let name = normalize_name(value.get("name"));
    if name == "__i3_scratch" || name.starts_with("__i3") {
        return None;
    }
    let visible = value
        .as_bool("visible")
        .or_else(|| value.as_bool("active"))
        .unwrap_or(false);
    Some(SwayWorkspace {
        id,
        num,
        name,
        output: text_field(value, "output"),
        visible,
        focused: bool_field(value, "focused"),
        urgent: bool_field(value, "urgent"),
    })
}

fn parse_output(value: &Value) -> Option<OutputInfo> {
    if !matches!(value, Value::Map(_)) {
        return None;
    }
    let name = text_field(value, "name");
    if name.is_empty() {
        return None;
    }
    let scale = f64_field(value, "scale").unwrap_or(1.0);
    let rect = value.get("rect");
    let x = rect.and_then(|rect| i64_field(rect, "x")).unwrap_or(0);
    let y = rect.and_then(|rect| i64_field(rect, "y")).unwrap_or(0);
    let rect_width = rect.and_then(|rect| u64_field(rect, "width")).unwrap_or(0);
    let rect_height = rect.and_then(|rect| u64_field(rect, "height")).unwrap_or(0);

    let mode = match value.get("current_mode") {
        Some(mode) if matches!(mode, Value::Map(_)) => Some(mode),
        Some(Value::Unsigned(index)) => value
            .as_array("modes")
            .and_then(|modes| modes.get(*index as usize)),
        _ => None,
    };
    let width = mode
        .and_then(|mode| u64_field(mode, "width"))
        .unwrap_or(rect_width);
    let height = mode
        .and_then(|mode| u64_field(mode, "height"))
        .unwrap_or(rect_height);
    let refresh = mode
        .and_then(|mode| f64_field(mode, "refresh"))
        .map(normalize_refresh)
        .unwrap_or(0.0);
    let mut transform = text_field(value, "transform");
    if transform.is_empty() {
        transform = "Normal".to_owned();
    }
    let logical_width = if rect_width > 0 {
        rect_width
    } else if scale > 0.0 {
        (width as f64 / scale).round() as u64
    } else {
        width
    };
    let logical_height = if rect_height > 0 {
        rect_height
    } else if scale > 0.0 {
        (height as f64 / scale).round() as u64
    } else {
        height
    };
    Some(OutputInfo {
        name,
        scale,
        width,
        height,
        x,
        y,
        refresh,
        transform,
        logical_width,
        logical_height,
    })
}

fn is_floating_node(node: &Value) -> bool {
    if node.as_str("type") == Some("floating_con") {
        return true;
    }
    match node.get("floating") {
        Some(Value::Bool(true)) => true,
        Some(Value::Text(text)) => text == "on" || text.ends_with("_on"),
        _ => false,
    }
}

fn extract_app_id(node: &Value) -> String {
    let app_id = text_field(node, "app_id");
    if !app_id.is_empty() {
        return app_id;
    }
    if let Some(properties) = node.get("window_properties") {
        let class = text_field(properties, "class");
        if !class.is_empty() {
            return class;
        }
        let instance = text_field(properties, "instance");
        if !instance.is_empty() {
            return instance;
        }
        let title = text_field(properties, "title");
        if !title.is_empty() {
            return title;
        }
    }
    String::new()
}

fn is_window_node(node: &Value) -> bool {
    let node_type = node.as_str("type").unwrap_or_default();
    if node_type != "con" && node_type != "floating_con" {
        return false;
    }
    if !text_field(node, "app_id").is_empty() {
        return true;
    }
    if let Some(Value::Map(entries)) = node.get("window_properties") {
        if !entries.is_empty() {
            return true;
        }
    }
    matches!(
        node.get("window"),
        Some(Value::Unsigned(_)) | Some(Value::Negative(_))
    )
}

fn key_from_value(value: &Value) -> Option<String> {
    match value {
        Value::Unsigned(number) => Some(number.to_string()),
        Value::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn container_workspace_id(container: &Value) -> Option<String> {
    if let Some(value) = container.get("workspace_id") {
        return key_from_value(value);
    }
    if let Some(value) = container.get("workspace") {
        if let Some(key) = key_from_value(value) {
            return Some(key);
        }
        if let Some(id) = u64_field(value, "id") {
            return Some(id.to_string());
        }
    }
    None
}

#[derive(Clone, Debug, Default)]
struct TreeContext {
    workspace_id: String,
    workspace_num: Option<u64>,
    output: String,
    floating: bool,
    fullscreen: bool,
    scratchpad: bool,
}

fn walk_tree(
    node: &Value,
    context: &TreeContext,
    windows: &mut BTreeMap<u64, SwayWindow>,
    meta: &mut BTreeMap<u64, NodeMeta>,
) {
    let mut local = context.clone();
    let node_type = node.as_str("type").unwrap_or_default();

    if node_type == "output" {
        let name = text_field(node, "name");
        if name == "__i3" {
            local.scratchpad = true;
        } else if !name.is_empty() {
            local.output = name;
            local.scratchpad = false;
        }
        local.workspace_id.clear();
        local.workspace_num = None;
        local.floating = false;
        local.fullscreen = false;
    } else if node_type == "workspace" {
        let name = normalize_name(node.get("name"));
        let num = i64_field(node, "num");
        if name == "__i3_scratch" || name.starts_with("__i3") || matches!(num, Some(value) if value < 0) {
            local.scratchpad = true;
        } else {
            local.scratchpad = false;
            local.workspace_num = num.and_then(|value| u64::try_from(value).ok());
            local.workspace_id = key_from_value(node.get("id").unwrap_or(&Value::Null))
                .or_else(|| local.workspace_num.map(|num| num.to_string()))
                .unwrap_or_default();
            let output = text_field(node, "output");
            if !output.is_empty() {
                local.output = output;
            }
        }
        local.floating = false;
        local.fullscreen = false;
    } else if node_type == "floating_con" {
        local.floating = true;
    }

    // Sway reports fullscreen_mode=1 on workspace containers themselves; only
    // real window/container nodes may mark descendants fullscreen.
    if matches!(node_type, "con" | "floating_con") {
        if let Some(mode) = u64_field(node, "fullscreen_mode") {
            if mode != 0 {
                local.fullscreen = true;
            }
        }
    }

    if is_window_node(node) {
        let scratchpad_state = text_field(node, "scratchpad_state");
        let scratchpad_hidden = !scratchpad_state.is_empty() && scratchpad_state != "none";
        if !local.scratchpad
            && !scratchpad_hidden
            && local.workspace_num.is_some()
            && !local.workspace_id.is_empty()
        {
            if let Some(id) = u64_field(node, "id") {
                let is_fullscreen = local.fullscreen;
                let floating = local.floating || is_floating_node(node);
                let window = SwayWindow {
                    id,
                    title: normalize_name(node.get("name")),
                    app_id: extract_app_id(node),
                    workspace_id: local.workspace_id.clone(),
                    output: local.output.clone(),
                    is_focused: bool_field(node, "focused"),
                    is_floating: floating,
                    is_fullscreen,
                    is_urgent: bool_field(node, "urgent"),
                    pid: i64_field(node, "pid").unwrap_or(-1),
                };
                meta.insert(
                    id,
                    NodeMeta {
                        workspace_id: local.workspace_id.clone(),
                        output: local.output.clone(),
                        floating,
                    },
                );
                windows.insert(id, window);
            }
        }
    }

    if let Some(nodes) = node.as_array("nodes") {
        for child in nodes {
            walk_tree(child, &local, windows, meta);
        }
    }
    if let Some(nodes) = node.as_array("floating_nodes") {
        let mut floating_context = local.clone();
        floating_context.floating = true;
        for child in nodes {
            walk_tree(child, &floating_context, windows, meta);
        }
    }
}

fn sanitize_title(title: &str) -> String {
    title.chars().filter(|ch| *ch != '\r' && *ch != '\n').collect()
}

/// Sway/i3-ipc 纯状态机。
#[derive(Clone, Debug)]
pub struct SwayMachine {
    workspaces: BTreeMap<u64, SwayWorkspace>,
    workspace_order: Vec<u64>,
    windows: BTreeMap<u64, SwayWindow>,
    node_meta: BTreeMap<u64, NodeMeta>,
    outputs: BTreeMap<String, OutputInfo>,
    keyboard_layouts: Vec<String>,
    keyboard_layout_index: u64,
    keyboard_layout: String,
    outputs_refresh_needed: bool,
    workspace_rows: Vec<WorkspaceRow>,
    window_rows: Vec<WindowRow>,
    state: CompositorState,
}

impl Default for SwayMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl SwayMachine {
    pub fn new() -> Self {
        let mut machine = Self {
            workspaces: BTreeMap::new(),
            workspace_order: Vec::new(),
            windows: BTreeMap::new(),
            node_meta: BTreeMap::new(),
            outputs: BTreeMap::new(),
            keyboard_layouts: Vec::new(),
            keyboard_layout_index: 0,
            keyboard_layout: String::new(),
            outputs_refresh_needed: false,
            workspace_rows: Vec::new(),
            window_rows: Vec::new(),
            state: CompositorState::for_backend("sway"),
        };
        machine.rebuild();
        machine
    }

    pub fn state(&self) -> &CompositorState {
        &self.state
    }

    pub fn workspaces(&self) -> &[WorkspaceRow] {
        &self.workspace_rows
    }

    pub fn windows(&self) -> &[WindowRow] {
        &self.window_rows
    }

    pub fn take_outputs_refresh(&mut self) -> bool {
        std::mem::take(&mut self.outputs_refresh_needed)
    }

    pub fn apply_workspaces(&mut self, value: &Value) {
        let Value::Array(items) = value else {
            return;
        };
        self.workspaces.clear();
        self.workspace_order.clear();
        for item in items {
            if let Some(workspace) = parse_workspace(item) {
                if !self.workspace_order.contains(&workspace.id) {
                    self.workspace_order.push(workspace.id);
                }
                self.workspaces.insert(workspace.id, workspace);
            }
        }
        self.rebuild();
    }

    pub fn apply_outputs(&mut self, value: &Value) {
        let Value::Array(items) = value else {
            return;
        };
        self.outputs.clear();
        for item in items {
            if let Some(output) = parse_output(item) {
                self.outputs.insert(output.name.clone(), output);
            }
        }
        self.rebuild();
    }

    pub fn apply_inputs(&mut self, value: &Value) {
        let Value::Array(items) = value else {
            return;
        };
        for input in items {
            if input.as_str("type") != Some("keyboard") {
                continue;
            }
            let mut names = string_array_field(input, "xkb_layout_names");
            let active_name = text_field(input, "xkb_active_layout_name");
            if names.is_empty() && !active_name.is_empty() {
                names.push(active_name.clone());
            }
            let index = u64_field(input, "xkb_active_layout_index")
                .or_else(|| {
                    names
                        .iter()
                        .position(|name| name == &active_name)
                        .map(|index| index as u64)
                })
                .unwrap_or(0);
            let layout = if !active_name.is_empty() {
                active_name
            } else {
                names.get(index as usize).cloned().unwrap_or_default()
            };
            self.keyboard_layouts = names;
            self.keyboard_layout_index = index;
            self.keyboard_layout = layout;
            break;
        }
        self.rebuild();
    }

    pub fn apply_tree(&mut self, value: &Value) {
        let mut windows = BTreeMap::new();
        let mut meta = BTreeMap::new();
        let context = TreeContext::default();
        walk_tree(value, &context, &mut windows, &mut meta);
        self.windows = windows;
        self.node_meta = meta;
        self.rebuild();
    }

    pub fn apply_event_type(&mut self, kind: u32, payload: &Value) {
        if let Some(name) = event_name(kind) {
            self.apply_event(name, payload);
        }
    }

    pub fn apply_event(&mut self, kind: &str, payload: &Value) {
        match kind {
            "workspace" => self.apply_workspace_event(payload),
            "window" => self.apply_window_event(payload),
            "output" => self.apply_output_event(payload),
            "input" => self.apply_input_event(payload),
            _ => return,
        }
        self.rebuild();
    }

    fn upsert_workspace_value(&mut self, value: &Value, force_focus: bool) -> Option<u64> {
        let mut workspace = parse_workspace(value)?;
        if force_focus {
            workspace.focused = true;
            workspace.visible = true;
        }
        let id = workspace.id;
        if !self.workspace_order.contains(&id) {
            self.workspace_order.push(id);
        }
        self.workspaces.insert(id, workspace);
        Some(id)
    }

    fn remove_workspace(&mut self, id: u64) {
        self.workspaces.remove(&id);
        self.workspace_order.retain(|existing| *existing != id);
    }

    fn apply_workspace_event(&mut self, payload: &Value) {
        let change = payload.as_str("change").unwrap_or_default();
        let current = payload.get("current").filter(|value| matches!(value, Value::Map(_)));
        let old = payload.get("old").filter(|value| matches!(value, Value::Map(_)));

        if change == "empty" {
            if let Some(id) = current.and_then(|value| u64_field(value, "id")) {
                self.remove_workspace(id);
            }
            if let Some(id) = old.and_then(|value| u64_field(value, "id")) {
                self.remove_workspace(id);
            }
            return;
        }

        if let Some(old_value) = old {
            if let Some(old_id) = u64_field(old_value, "id") {
                let current_id = current.and_then(|value| u64_field(value, "id"));
                if current_id != Some(old_id) {
                    let _ = self.upsert_workspace_value(old_value, false);
                }
            }
        }

        let focus = change == "focus";
        let mut current_id = None;
        if let Some(current_value) = current {
            current_id = self.upsert_workspace_value(current_value, focus);
        }
        if focus {
            if let Some(focused_id) = current_id {
                for (id, workspace) in self.workspaces.iter_mut() {
                    if *id != focused_id {
                        workspace.focused = false;
                    }
                }
            }
        }
    }

    fn apply_window_event(&mut self, payload: &Value) {
        let change = payload.as_str("change").unwrap_or_default();
        let Some(container) = payload.get("container").filter(|value| matches!(value, Value::Map(_))) else {
            return;
        };
        let Some(id) = u64_field(container, "id") else {
            return;
        };
        if change == "close" {
            self.windows.remove(&id);
            self.node_meta.remove(&id);
            return;
        }

        let existing = self.windows.get(&id).cloned();
        let meta = self.node_meta.get(&id).cloned().unwrap_or_default();

        let title = match container.get("name") {
            Some(Value::Text(text)) => text.clone(),
            Some(Value::Null) => String::new(),
            _ => existing.as_ref().map(|window| window.title.clone()).unwrap_or_default(),
        };
        let mut app_id = extract_app_id(container);
        if app_id.is_empty() {
            app_id = existing
                .as_ref()
                .map(|window| window.app_id.clone())
                .unwrap_or_default();
        }
        let pid = i64_field(container, "pid")
            .or_else(|| existing.as_ref().map(|window| window.pid))
            .unwrap_or(-1);
        let workspace_id = container_workspace_id(container)
            .or_else(|| {
                if meta.workspace_id.is_empty() {
                    None
                } else {
                    Some(meta.workspace_id.clone())
                }
            })
            .or_else(|| existing.as_ref().map(|window| window.workspace_id.clone()))
            .unwrap_or_default();
        let mut output = if meta.output.is_empty() {
            existing
                .as_ref()
                .map(|window| window.output.clone())
                .unwrap_or_default()
        } else {
            meta.output.clone()
        };
        if output.is_empty() {
            output = text_field(container, "output");
        }
        if output.is_empty() {
            if let Ok(workspace_key) = workspace_id.parse::<u64>() {
                if let Some(workspace) = self.workspaces.get(&workspace_key) {
                    output = workspace.output.clone();
                }
            }
        }

        let is_focused = match container.get("focused") {
            Some(Value::Bool(value)) => *value,
            _ if change == "focus" => true,
            _ => existing.as_ref().map(|window| window.is_focused).unwrap_or(false),
        };
        let mut floating = meta.floating
            || existing
                .as_ref()
                .map(|window| window.is_floating)
                .unwrap_or(false);
        if is_floating_node(container) {
            floating = true;
        }
        if let Some(Value::Text(value)) = container.get("floating") {
            if value == "off" || value.ends_with("_off") {
                floating = false;
            } else if value == "on" || value.ends_with("_on") {
                floating = true;
            }
        }
        let is_fullscreen = match container.get("fullscreen_mode").and_then(value_to_i64) {
            Some(mode) => mode != 0,
            None => existing
                .as_ref()
                .map(|window| window.is_fullscreen)
                .unwrap_or(false),
        };
        let is_urgent = container
            .as_bool("urgent")
            .or_else(|| existing.as_ref().map(|window| window.is_urgent))
            .unwrap_or(false);

        if change == "focus" && is_focused {
            for (other_id, window) in self.windows.iter_mut() {
                if *other_id != id {
                    window.is_focused = false;
                }
            }
        }

        self.node_meta.insert(
            id,
            NodeMeta {
                workspace_id: workspace_id.clone(),
                output: output.clone(),
                floating,
            },
        );
        self.windows.insert(
            id,
            SwayWindow {
                id,
                title,
                app_id,
                workspace_id,
                output,
                is_focused,
                is_floating: floating,
                is_fullscreen,
                is_urgent,
                pid,
            },
        );
    }

    fn apply_output_event(&mut self, payload: &Value) {
        let candidate = payload
            .get("current")
            .filter(|value| matches!(value, Value::Map(_)))
            .or_else(|| payload.get("output").filter(|value| matches!(value, Value::Map(_))))
            .or_else(|| {
                if payload.get("name").is_some() {
                    Some(payload)
                } else {
                    None
                }
            });
        if let Some(output) = candidate.and_then(parse_output) {
            self.outputs.insert(output.name.clone(), output);
        } else {
            self.outputs_refresh_needed = true;
        }
    }

    fn apply_input_event(&mut self, payload: &Value) {
        let change = payload.as_str("change").unwrap_or_default();
        let input = payload.get("input").unwrap_or(payload);
        if let Some(kind) = input.as_str("type") {
            if kind != "keyboard" {
                return;
            }
        }
        let has_layout_fields = input.get("xkb_active_layout_name").is_some()
            || input.get("xkb_layout_names").is_some()
            || input.get("xkb_active_layout_index").is_some();
        if change != "xkb_layout" && !has_layout_fields {
            return;
        }
        let names = string_array_field(input, "xkb_layout_names");
        if !names.is_empty() {
            self.keyboard_layouts = names;
        }
        let active_name = text_field(input, "xkb_active_layout_name");
        let active_index = u64_field(input, "xkb_active_layout_index");
        if !active_name.is_empty() {
            self.keyboard_layout = active_name.clone();
            if let Some(index) = active_index {
                self.keyboard_layout_index = index;
            } else if let Some(index) = self
                .keyboard_layouts
                .iter()
                .position(|name| name == &active_name)
            {
                self.keyboard_layout_index = index as u64;
            }
            if self.keyboard_layouts.is_empty() {
                self.keyboard_layouts.push(active_name);
            }
        } else if let Some(index) = active_index {
            self.keyboard_layout_index = index;
            if let Some(name) = self.keyboard_layouts.get(index as usize).cloned() {
                self.keyboard_layout = name;
            }
        }
    }

    fn rebuild(&mut self) {
        let outputs = self.outputs.clone();

        let mut window_rows: Vec<WindowRow> = self
            .windows
            .values()
            .map(|window| WindowRow {
                id: RowId::Number(window.id),
                title: window.title.clone(),
                app_id: window.app_id.clone(),
                workspace_id: window.workspace_id.clone(),
                output: window.output.clone(),
                is_focused: window.is_focused,
                is_floating: window.is_floating,
                is_fullscreen: window.is_fullscreen,
                is_urgent: window.is_urgent,
                pid: window.pid,
            })
            .collect();
        window_rows.sort_by(|a, b| {
            let a_ws = a
                .workspace_id
                .parse::<u64>()
                .ok()
                .and_then(|id| self.workspaces.get(&id))
                .map(|workspace| workspace.num)
                .unwrap_or(u64::MAX);
            let b_ws = b
                .workspace_id
                .parse::<u64>()
                .ok()
                .and_then(|id| self.workspaces.get(&id))
                .map(|workspace| workspace.num)
                .unwrap_or(u64::MAX);
            a_ws.cmp(&b_ws).then_with(|| a.row_key().cmp(&b.row_key()))
        });

        let focused_window = window_rows
            .iter()
            .position(|window| window.is_focused)
            .map(|index| (index as i64, &window_rows[index]));
        let focused_window_index = focused_window.map(|(index, _)| index).unwrap_or(-1);

        let mut workspace_rows: Vec<WorkspaceRow> = Vec::with_capacity(self.workspace_order.len());
        for id in &self.workspace_order {
            let Some(workspace) = self.workspaces.get(id) else {
                continue;
            };
            let key = workspace.id.to_string();
            let active_window_id = window_rows
                .iter()
                .find(|window| window.is_focused && window.workspace_id == key)
                .map(|window| window.id.key())
                .unwrap_or_default();
            workspace_rows.push(WorkspaceRow {
                id: RowId::Number(workspace.id),
                idx: workspace.num,
                name: workspace.name.clone(),
                output: workspace.output.clone(),
                is_focused: workspace.focused,
                is_active: workspace.visible,
                is_urgent: workspace.urgent,
                is_occupied: true,
                active_window_id,
            });
        }

        let focused_workspace = workspace_rows.iter().find(|workspace| workspace.is_focused);
        let focused_workspace_id = focused_workspace
            .map(|workspace| workspace.id.key())
            .unwrap_or_else(|| {
                focused_window
                    .map(|(_, window)| window.workspace_id.clone())
                    .unwrap_or_default()
            });
        let focused_output = focused_workspace
            .map(|workspace| workspace.output.clone())
            .filter(|output| !output.is_empty())
            .or_else(|| {
                focused_window
                    .map(|(_, window)| window.output.clone())
                    .filter(|output| !output.is_empty())
            })
            .unwrap_or_default();

        let mut fullscreen_outputs: BTreeSet<String> = BTreeSet::new();
        for window in &window_rows {
            if window.is_fullscreen && !window.output.is_empty() {
                fullscreen_outputs.insert(window.output.clone());
            }
        }

        let keyboard_layout = if self.keyboard_layout.is_empty() {
            self.keyboard_layouts
                .get(self.keyboard_layout_index as usize)
                .cloned()
                .unwrap_or_default()
        } else {
            self.keyboard_layout.clone()
        };

        self.state = CompositorState {
            backend: "sway".to_owned(),
            is_niri: false,
            is_sway: true,
            overview_active: false,
            has_focused_window: focused_window.is_some(),
            focused_window_id: focused_window
                .map(|(_, window)| window.id.key())
                .unwrap_or_default(),
            focused_window_index,
            focused_window_title: focused_window
                .map(|(_, window)| sanitize_title(&window.title))
                .unwrap_or_default(),
            focused_window_app_id: focused_window
                .map(|(_, window)| window.app_id.clone())
                .unwrap_or_default(),
            focused_workspace_id,
            focused_output,
            keyboard_layout,
            keyboard_layouts: self.keyboard_layouts.clone(),
            keyboard_layout_index: self.keyboard_layout_index,
            fullscreen_outputs: fullscreen_outputs.into_iter().collect(),
            display_scales: outputs,
            blur_supported: true,
        };
        self.workspace_rows = workspace_rows;
        self.window_rows = window_rows;
    }
}

/// 短查询/命令共用一条持久命令连接；断线时重连并重试一次。
pub struct SwayClient {
    path: PathBuf,
    command: Mutex<Option<UnixStream>>,
}

impl SwayClient {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            command: Mutex::new(None),
        }
    }

    fn try_request_once(
        &self,
        guard: &mut Option<UnixStream>,
        kind: u32,
        payload: &[u8],
    ) -> Result<Vec<u8>, String> {
        if guard.is_none() {
            let stream = UnixStream::connect(&self.path)
                .map_err(|err| format!("connect {}: {err}", self.path.display()))?;
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(|err| err.to_string())?;
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .map_err(|err| err.to_string())?;
            *guard = Some(stream);
        }
        let stream = guard.as_mut().expect("command stream");
        let frame = encode_ipc_frame(kind, payload)?;
        stream
            .write_all(&frame)
            .map_err(|err| format!("write i3-ipc frame: {err}"))?;
        stream
            .flush()
            .map_err(|err| format!("flush i3-ipc frame: {err}"))?;
        read_frame_payload(stream)
    }

    pub fn request(&self, kind: u32, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut guard = self.command.lock().expect("sway client lock poisoned");
        let mut last_error = String::new();
        for _ in 0..2 {
            match self.try_request_once(&mut guard, kind, payload) {
                Ok(payload) => return Ok(payload),
                Err(err) => {
                    *guard = None;
                    last_error = err;
                }
            }
        }
        Err(last_error)
    }

    pub fn query_value(&self, kind: u32) -> Result<Value, String> {
        let payload = self.request(kind, b"")?;
        let text = String::from_utf8(payload)
            .map_err(|err| format!("i3-ipc reply is not UTF-8: {err}"))?;
        crate::json::parse(&text)
    }

    pub fn run_command(&self, command: &str) -> Result<(), String> {
        let payload = self.request(IPC_RUN_COMMAND, command.as_bytes())?;
        let text = String::from_utf8_lossy(&payload);
        let reply = crate::json::parse(text.trim())
            .map_err(|err| format!("invalid RUN_COMMAND reply: {err}"))?;
        match reply {
            Value::Array(items) => {
                for item in items {
                    if item.as_bool("success") == Some(false) {
                        let error = text_field(&item, "error");
                        return Err(if error.is_empty() {
                            format!("sway command failed: {command}")
                        } else {
                            format!("sway command failed: {error}")
                        });
                    }
                }
                Ok(())
            }
            _ => Err(format!("invalid RUN_COMMAND reply: {text}")),
        }
    }
}

pub fn read_frame_payload(stream: &mut UnixStream) -> Result<Vec<u8>, String> {
    let mut header = [0u8; I3_HEADER_LEN];
    stream
        .read_exact(&mut header)
        .map_err(|err| format!("read i3-ipc header: {err}"))?;
    let (kind, length) = parse_header(&header)?;
    let _ = kind;
    let mut payload = vec![0u8; length];
    stream
        .read_exact(&mut payload)
        .map_err(|err| format!("read i3-ipc payload: {err}"))?;
    Ok(payload)
}

/// SUBSCRIBE 已完成的持久事件连接（带流式半帧缓冲）。
///
/// fd 设成非阻塞，由调用方（`compositor` 工作线程）用 `poll(2)` 等待可读；
/// 半帧留在 `buffer` 里等后续字节，不随 `WouldBlock` 丢失。
pub struct SwayEventStream {
    stream: UnixStream,
    buffer: Vec<u8>,
    eof: bool,
}

impl AsFd for SwayEventStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

pub enum SwayEventOutcome {
    /// 至少一个完整事件；缓冲里可能还有剩余数据，调用方应继续读。
    Events(Vec<(u32, Value)>),
    /// 当前没有可读数据（含半帧未凑齐）。
    Pending,
    /// 对端关闭且缓冲已取尽。
    Eof,
    Error(String),
}

impl SwayEventStream {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            buffer: Vec::new(),
            eof: false,
        })
    }

    /// 读取当前已到达的完整事件：一次调用把能读到的字节都收进缓冲，直到出现完整
    /// 帧、读到 `WouldBlock` 或对端关闭。
    pub fn read_available(&mut self) -> SwayEventOutcome {
        loop {
            match self.take_events() {
                Ok(events) if !events.is_empty() => return SwayEventOutcome::Events(events),
                Ok(_) => {}
                Err(err) => return SwayEventOutcome::Error(err),
            }
            if self.eof {
                return SwayEventOutcome::Eof;
            }
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => self.eof = true,
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    return SwayEventOutcome::Pending;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return SwayEventOutcome::Error(err.to_string()),
            }
        }
    }

    fn take_events(&mut self) -> Result<Vec<(u32, Value)>, String> {
        let mut events = Vec::new();
        while self.buffer.len() >= I3_HEADER_LEN {
            let (kind, length) = parse_header(&self.buffer[..I3_HEADER_LEN])?;
            let total = I3_HEADER_LEN + length;
            if self.buffer.len() < total {
                break;
            }
            let payload = self.buffer[I3_HEADER_LEN..total].to_vec();
            self.buffer.drain(..total);
            let text = String::from_utf8(payload)
                .map_err(|err| format!("i3-ipc event payload is not UTF-8: {err}"))?;
            let value = crate::json::parse(&text)?;
            events.push((kind, value));
        }
        Ok(events)
    }
}

pub fn connect_event_stream(
    socket_path: &Path,
    events: &[&str],
) -> Result<SwayEventStream, String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("connect {}: {err}", socket_path.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let payload = Value::Array(
        events
            .iter()
            .map(|event| Value::Text((*event).to_owned()))
            .collect(),
    );
    let text = crate::json::to_string(&payload);
    let frame = encode_ipc_frame(IPC_SUBSCRIBE, text.as_bytes())?;
    stream
        .write_all(&frame)
        .map_err(|err| format!("write SUBSCRIBE: {err}"))?;
    stream.flush().map_err(|err| err.to_string())?;
    let reply_payload = read_frame_payload(&mut stream)?;
    let reply_text = String::from_utf8_lossy(&reply_payload);
    let reply = crate::json::parse(reply_text.trim())
        .map_err(|err| format!("invalid SUBSCRIBE reply: {err}"))?;
    if reply.as_bool("success") != Some(true) {
        return Err(format!(
            "sway refused SUBSCRIBE: {}",
            text_field(&reply, "error")
        ));
    }
    SwayEventStream::new(stream).map_err(|err| err.to_string())
}

fn quote_shell_arg(arg: &str) -> String {
    if !arg.is_empty()
        && arg.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/' | ':' | '@' | '%' | '+' | '=' | ',')
        })
    {
        return arg.to_owned();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

fn quote_sway_string(text: &str) -> String {
    if !text.is_empty() && !text.chars().any(char::is_whitespace) && !text.contains('"') {
        return text.to_owned();
    }
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn parse_u64_arg(value: &Value, key: &str) -> Result<u64, String> {
    match value {
        Value::Text(text) => text
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("argument {key} must be an unsigned integer or numeric string")),
        other => value_to_u64(other)
            .ok_or_else(|| format!("argument {key} must be an unsigned integer")),
    }
}

pub fn switch_workspace_command(
    idx: Option<u64>,
    name: Option<&str>,
    output: Option<&str>,
) -> Result<String, String> {
    let mut command = if let Some(idx) = idx {
        format!("workspace number {idx}")
    } else if let Some(name) = name {
        if name.is_empty() {
            return Err("workspace name must not be empty".to_owned());
        }
        format!("workspace {}", quote_sway_string(name))
    } else {
        return Err("switch_workspace requires id, idx, or name".to_owned());
    };
    if let Some(output) = output {
        if !output.is_empty() {
            command.push_str(&format!(" output {}", quote_sway_string(output)));
        }
    }
    Ok(command)
}

pub fn focus_window_command(args: &Value) -> Result<String, String> {
    let id = parse_u64_arg(
        args.get("id")
            .ok_or_else(|| "missing argument: id".to_owned())?,
        "id",
    )?;
    Ok(format!("[con_id={id}] focus"))
}

pub fn close_window_command(args: &Value) -> Result<String, String> {
    let id = parse_u64_arg(
        args.get("id")
            .ok_or_else(|| "missing argument: id".to_owned())?,
        "id",
    )?;
    Ok(format!("[con_id={id}] kill"))
}

pub fn switch_keyboard_layout_command(args: &Value) -> Result<String, String> {
    if let Some(index) = args.get("index").filter(|value| !matches!(value, Value::Null)) {
        let index = parse_u64_arg(index, "index")?;
        return Ok(format!("input type:keyboard xkb_switch_layout {index}"));
    }
    match args.get("next") {
        Some(Value::Bool(false)) => Err("switch_keyboard_layout requires index or next=true".to_owned()),
        Some(Value::Null) | Some(Value::Bool(true)) | None => {
            Ok("input type:keyboard xkb_switch_layout next".to_owned())
        }
        Some(_) => Err("argument next must be a boolean".to_owned()),
    }
}

pub fn logout_command() -> &'static str {
    "exit"
}

pub fn spawn_command(args: &Value) -> Result<String, String> {
    let Some(Value::Array(items)) = args.get("command") else {
        return Err("argument command must be an array of strings".to_owned());
    };
    if items.is_empty() {
        return Err("argument command must not be empty".to_owned());
    }
    let mut parts = Vec::with_capacity(items.len() + 1);
    parts.push("exec".to_owned());
    for item in items {
        let Value::Text(text) = item else {
            return Err("argument command items must be strings".to_owned());
        };
        parts.push(quote_shell_arg(text));
    }
    Ok(parts.join(" "))
}

pub fn action_command(args: &Value) -> Result<String, String> {
    let Some(Value::Text(action)) = args.get("action") else {
        return Err("missing argument: action (string command)".to_owned());
    };
    let action = action.trim();
    if action.is_empty() {
        return Err("argument action must not be empty".to_owned());
    }
    let mut command = action.to_owned();
    if let Some(extra) = args.get("args") {
        match extra {
            Value::Null => {}
            Value::Text(text) => {
                command.push(' ');
                command.push_str(text);
            }
            Value::Array(items) => {
                for item in items {
                    let Value::Text(text) = item else {
                        return Err("argument args array items must be strings".to_owned());
                    };
                    command.push(' ');
                    command.push_str(text);
                }
            }
            _ => {
                return Err("argument args must be a string or array of strings for sway".to_owned());
            }
        }
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_limits() {
        let frame = encode_ipc_frame(IPC_GET_TREE, b"{}").expect("encode");
        assert_eq!(&frame[..6], b"i3-ipc");
        assert_eq!(decode_ipc_frame(&frame).expect("decode").kind, IPC_GET_TREE);
        let too_big = encode_ipc_frame(IPC_GET_TREE, &vec![b'x'; MAX_IPC_PAYLOAD + 1]);
        assert!(too_big.is_err());
        let mut header = [0u8; I3_HEADER_LEN];
        header[..6].copy_from_slice(I3_IPC_MAGIC);
        header[6..10].copy_from_slice(&((MAX_IPC_PAYLOAD as u32) + 1).to_le_bytes());
        assert!(parse_header(&header).is_err());
        assert!(decode_ipc_frame(b"bogus").is_err());
    }

    fn events(outcome: SwayEventOutcome) -> Vec<(u32, Value)> {
        match outcome {
            SwayEventOutcome::Events(events) => events,
            SwayEventOutcome::Pending => panic!("expected events, got Pending"),
            SwayEventOutcome::Eof => panic!("expected events, got Eof"),
            SwayEventOutcome::Error(err) => panic!("expected events, got error: {err}"),
        }
    }

    fn is_pending(outcome: &SwayEventOutcome) -> bool {
        matches!(outcome, SwayEventOutcome::Pending)
    }

    #[test]
    fn event_stream_keeps_half_frames_and_drains_buffered_frames() {
        let (mut writer, local) = UnixStream::pair().expect("socketpair");
        let mut stream = SwayEventStream::new(local).expect("stream");

        assert!(is_pending(&stream.read_available()));

        let first = encode_json_frame(IPC_EVENT_WINDOW, &crate::json::parse(r#"{"change":"new"}"#).unwrap())
            .expect("encode first");
        let second = encode_json_frame(IPC_EVENT_WORKSPACE, &crate::json::parse(r#"{"change":"focus"}"#).unwrap())
            .expect("encode second");

        // 半帧先到：留在缓冲里等后续字节，不能被当成错误或丢掉。
        writer
            .write_all(&first[..I3_HEADER_LEN + 3])
            .expect("write half frame");
        assert!(is_pending(&stream.read_available()));

        // 剩余的半帧 + 完整的一帧同批到达：两帧都要取到。
        let mut rest = first[I3_HEADER_LEN + 3..].to_vec();
        rest.extend_from_slice(&second);
        writer.write_all(&rest).expect("write rest");
        let mut drained = Vec::new();
        loop {
            let outcome = stream.read_available();
            if is_pending(&outcome) {
                break;
            }
            drained.extend(events(outcome));
        }
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].0, IPC_EVENT_WINDOW);
        assert_eq!(drained[0].1.as_str("change"), Some("new"));
        assert_eq!(drained[1].0, IPC_EVENT_WORKSPACE);
        assert_eq!(drained[1].1.as_str("change"), Some("focus"));

        // 对端关闭后已到达的帧仍然交出来，之后才是 Eof。
        let third = encode_json_frame(IPC_EVENT_INPUT, &crate::json::parse(r#"{"change":"xkb_layout"}"#).unwrap())
            .expect("encode third");
        writer.write_all(&third).expect("write third");
        drop(writer);
        let last = events(stream.read_available());
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].0, IPC_EVENT_INPUT);
        assert!(matches!(stream.read_available(), SwayEventOutcome::Eof));
    }
}

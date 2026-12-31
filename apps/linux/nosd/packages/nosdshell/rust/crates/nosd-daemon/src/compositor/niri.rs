//! Niri IPC 协议：纯状态机、JSON 事件解析与 socket 客户端。

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use nosd_protocol::Value;

use super::model::{
    bool_field, f64_field, i64_field, normalize_name, normalize_refresh, string_array_field,
    text_field, u64_field, value_to_f64, value_to_u64, CompositorState, OutputInfo, RowId,
    RowModel, WindowRow, WorkspaceRow,
};

const FLOATING_SORT_POSITION: f64 = 9_007_199_254_740_991.0;

#[derive(Clone, Debug)]
struct RawWorkspace {
    id: u64,
    idx: u64,
    name: String,
    output: String,
    is_urgent: bool,
    is_active: bool,
    is_focused: bool,
    active_window_id: Option<u64>,
}

#[derive(Clone, Debug)]
struct RawWindow {
    id: u64,
    title: String,
    app_id: String,
    pid: i64,
    workspace_id: Option<u64>,
    is_focused: bool,
    is_floating: bool,
    is_fullscreen: bool,
    is_urgent: bool,
    position_x: f64,
    position_y: f64,
}

fn parse_workspace(value: &Value) -> Option<RawWorkspace> {
    let id = u64_field(value, "id")?;
    let idx = u64_field(value, "idx").unwrap_or(0);
    Some(RawWorkspace {
        id,
        idx,
        name: normalize_name(value.get("name")),
        output: text_field(value, "output"),
        is_urgent: bool_field(value, "is_urgent"),
        is_active: bool_field(value, "is_active"),
        is_focused: bool_field(value, "is_focused"),
        active_window_id: u64_field(value, "active_window_id"),
    })
}

fn parse_position(value: &Value) -> (f64, f64) {
    let Some(items) = value.as_array("pos_in_scrolling_layout") else {
        return (0.0, 0.0);
    };
    let x = items.first().and_then(value_to_f64).unwrap_or(0.0);
    let y = items.get(1).and_then(value_to_f64).unwrap_or(0.0);
    (x, y)
}

fn parse_window(value: &Value) -> Option<RawWindow> {
    let id = u64_field(value, "id")?;
    let layout = value.get("layout");
    let (position_x, position_y) = layout.map(parse_position).unwrap_or((0.0, 0.0));
    let is_fullscreen = value
        .as_bool("is_fullscreen")
        .or_else(|| value.as_bool("fullscreen"))
        .unwrap_or(false);
    Some(RawWindow {
        id,
        title: normalize_name(value.get("title")),
        app_id: normalize_name(value.get("app_id")),
        pid: i64_field(value, "pid").unwrap_or(-1),
        workspace_id: u64_field(value, "workspace_id"),
        is_focused: bool_field(value, "is_focused"),
        is_floating: bool_field(value, "is_floating"),
        is_fullscreen,
        is_urgent: bool_field(value, "is_urgent"),
        position_x,
        position_y,
    })
}

fn parse_output(key_fallback: Option<&str>, value: &Value) -> Option<OutputInfo> {
    if !matches!(value, Value::Map(_)) {
        return None;
    }
    let mut name = text_field(value, "name");
    if name.is_empty() {
        name = key_fallback.unwrap_or_default().to_owned();
    }
    if name.is_empty() {
        return None;
    }

    let logical = value.get("logical").filter(|item| matches!(item, Value::Map(_)));
    let field_i64 = |key: &str| {
        logical
            .and_then(|logical| i64_field(logical, key))
            .or_else(|| i64_field(value, key))
            .unwrap_or(0)
    };
    let field_u64 = |key: &str| {
        logical
            .and_then(|logical| u64_field(logical, key))
            .or_else(|| u64_field(value, key))
            .unwrap_or(0)
    };
    let scale = logical
        .and_then(|logical| f64_field(logical, "scale"))
        .or_else(|| f64_field(value, "scale"))
        .unwrap_or(1.0);
    let mut transform = logical.map(|logical| text_field(logical, "transform")).unwrap_or_default();
    if transform.is_empty() {
        transform = text_field(value, "transform");
    }
    if transform.is_empty() {
        transform = "Normal".to_owned();
    }

    let mut logical_width = field_u64("width");
    let mut logical_height = field_u64("height");
    if logical_width == 0 && logical_height == 0 {
        if let Some(rect_width) = u64_field(value, "width") {
            logical_width = rect_width;
        }
        if let Some(rect_height) = u64_field(value, "height") {
            logical_height = rect_height;
        }
    }

    let modes = value.as_array("modes");
    let mode = u64_field(value, "current_mode").and_then(|index| {
        modes.and_then(|modes| modes.get(index as usize))
    });
    let mut width = logical_width;
    let mut height = logical_height;
    let mut refresh = 0.0;
    if let Some(mode) = mode {
        if let Some(mode_width) = u64_field(mode, "width") {
            width = mode_width;
        }
        if let Some(mode_height) = u64_field(mode, "height") {
            height = mode_height;
        }
        let raw_refresh = f64_field(mode, "refresh_rate")
            .or_else(|| f64_field(mode, "refresh"))
            .unwrap_or(0.0);
        refresh = normalize_refresh(raw_refresh);
        if width == 0 {
            width = logical_width;
        }
        if height == 0 {
            height = logical_height;
        }
    }

    Some(OutputInfo {
        name,
        scale,
        width,
        height,
        x: field_i64("x"),
        y: field_i64("y"),
        refresh,
        transform,
        logical_width,
        logical_height,
    })
}

fn workspace_sort_key(x: i64, y: i64, idx: u64) -> i128 {
    (i128::from(x) * 100_000 + i128::from(y)) * 1000 + i128::from(idx)
}

fn sanitize_title(title: &str) -> String {
    title.chars().filter(|ch| *ch != '\r' && *ch != '\n').collect()
}

/// Niri EventStream 的纯状态机，不触碰 socket I/O。
#[derive(Clone, Debug)]
pub struct NiriMachine {
    workspaces: BTreeMap<u64, RawWorkspace>,
    windows: BTreeMap<u64, RawWindow>,
    outputs: BTreeMap<String, OutputInfo>,
    keyboard_layouts: Vec<String>,
    keyboard_layout_index: u64,
    keyboard_layout: String,
    overview_active: bool,
    outputs_refresh_needed: bool,
    workspace_rows: Vec<WorkspaceRow>,
    window_rows: Vec<WindowRow>,
    state: CompositorState,
}

impl Default for NiriMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl NiriMachine {
    pub fn new() -> Self {
        let mut machine = Self {
            workspaces: BTreeMap::new(),
            windows: BTreeMap::new(),
            outputs: BTreeMap::new(),
            keyboard_layouts: Vec::new(),
            keyboard_layout_index: 0,
            keyboard_layout: String::new(),
            overview_active: false,
            outputs_refresh_needed: false,
            workspace_rows: Vec::new(),
            window_rows: Vec::new(),
            state: CompositorState::for_backend("niri"),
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

    pub fn apply_event_json(&mut self, line: &str) -> Result<(), String> {
        let value = crate::json::parse(line)?;
        self.apply_event(&value);
        Ok(())
    }

    pub fn apply_event(&mut self, event: &Value) {
        let Value::Map(entries) = event else {
            return;
        };
        for (key, payload) in entries {
            let Value::Text(name) = key else {
                continue;
            };
            self.apply_one_event(name.as_str(), payload);
        }
        self.rebuild();
    }

    fn apply_one_event(&mut self, name: &str, payload: &Value) {
        match name {
            "WorkspacesChanged" => {
                let Some(list) = payload
                    .get("workspaces")
                    .and_then(|value| match value {
                        Value::Array(items) => Some(items.as_slice()),
                        _ => None,
                    })
                    .or(match payload {
                        Value::Array(items) => Some(items.as_slice()),
                        _ => None,
                    })
                else {
                    return;
                };
                let mut next = BTreeMap::new();
                for item in list {
                    if let Some(workspace) = parse_workspace(item) {
                        next.insert(workspace.id, workspace);
                    }
                }
                self.workspaces = next;
            }
            "WindowsChanged" => {
                let Some(list) = payload
                    .get("windows")
                    .and_then(|value| match value {
                        Value::Array(items) => Some(items.as_slice()),
                        _ => None,
                    })
                    .or(match payload {
                        Value::Array(items) => Some(items.as_slice()),
                        _ => None,
                    })
                else {
                    return;
                };
                let mut next = BTreeMap::new();
                for item in list {
                    if let Some(window) = parse_window(item) {
                        next.insert(window.id, window);
                    }
                }
                self.windows = next;
            }
            "WorkspaceActivated" => {
                let Some(id) = u64_field(payload, "id") else {
                    return;
                };
                let focused = bool_field(payload, "focused");
                let Some(output) = self.workspaces.get(&id).map(|ws| ws.output.clone()) else {
                    return;
                };
                for workspace in self.workspaces.values_mut() {
                    if workspace.id != id && workspace.output == output {
                        workspace.is_active = false;
                    }
                }
                if let Some(workspace) = self.workspaces.get_mut(&id) {
                    workspace.is_active = true;
                }
                if focused {
                    for workspace in self.workspaces.values_mut() {
                        workspace.is_focused = false;
                    }
                    if let Some(workspace) = self.workspaces.get_mut(&id) {
                        workspace.is_focused = true;
                    }
                }
            }
            "WorkspaceActiveWindowChanged" => {
                let Some(workspace_id) = u64_field(payload, "workspace_id") else {
                    return;
                };
                if let Some(workspace) = self.workspaces.get_mut(&workspace_id) {
                    workspace.active_window_id = u64_field(payload, "active_window_id");
                }
            }
            "WorkspaceUrgencyChanged" => {
                let Some(id) = u64_field(payload, "id") else {
                    return;
                };
                if let Some(workspace) = self.workspaces.get_mut(&id) {
                    workspace.is_urgent = bool_field(payload, "urgent");
                }
            }
            "WindowOpenedOrChanged" => {
                if let Some(window) = payload.get("window").and_then(parse_window) {
                    self.windows.insert(window.id, window);
                }
            }
            "WindowClosed" => {
                if let Some(id) = u64_field(payload, "id") {
                    self.windows.remove(&id);
                }
            }
            "WindowFocusChanged" => {
                let focused_id = u64_field(payload, "id");
                for window in self.windows.values_mut() {
                    window.is_focused = Some(window.id) == focused_id;
                }
            }
            "WindowUrgencyChanged" => {
                let Some(id) = u64_field(payload, "id") else {
                    return;
                };
                if let Some(window) = self.windows.get_mut(&id) {
                    window.is_urgent = bool_field(payload, "urgent");
                }
            }
            "WindowLayoutsChanged" => {
                let Some(changes) = payload.as_array("changes") else {
                    return;
                };
                for change in changes {
                    let (window_id, layout) = match change {
                        Value::Array(items) => (
                            items.first().and_then(value_to_u64),
                            items.get(1),
                        ),
                        Value::Map(_) => (
                            u64_field(change, "id").or_else(|| u64_field(change, "window_id")),
                            change.get("layout"),
                        ),
                        _ => (None, None),
                    };
                    let (Some(window_id), Some(layout)) = (window_id, layout) else {
                        continue;
                    };
                    let (x, y) = parse_position(layout);
                    if let Some(window) = self.windows.get_mut(&window_id) {
                        window.position_x = x;
                        window.position_y = y;
                    }
                }
            }
            "KeyboardLayoutsChanged" => {
                let kbd = payload.get("keyboard_layouts").unwrap_or(payload);
                let names = string_array_field(kbd, "names");
                let index = u64_field(kbd, "current_idx").unwrap_or(0);
                self.keyboard_layouts = names;
                self.keyboard_layout_index = index;
                self.keyboard_layout = self
                    .keyboard_layouts
                    .get(index as usize)
                    .cloned()
                    .unwrap_or_default();
            }
            "KeyboardLayoutSwitched" => {
                let index = u64_field(payload, "idx").unwrap_or(0);
                self.keyboard_layout_index = index;
                if let Some(layout) = self.keyboard_layouts.get(index as usize).cloned() {
                    self.keyboard_layout = layout;
                }
            }
            "OverviewOpenedOrClosed" => {
                self.overview_active = bool_field(payload, "is_open");
            }
            "OutputsChanged" => {
                let outputs = payload.get("outputs").unwrap_or(payload);
                self.replace_outputs(outputs);
            }
            "OutputConnected" | "OutputRemoved" => {
                self.outputs_refresh_needed = true;
            }
            "ConfigLoaded"
            | "WindowFocusTimestampChanged"
            | "ScreenshotCaptured"
            | "CastsChanged"
            | "CastStartedOrChanged"
            | "CastStopped" => {}
            _ => {}
        }
    }

    fn replace_outputs(&mut self, outputs: &Value) {
        let mut next = BTreeMap::new();
        match outputs {
            Value::Map(entries) => {
                for (key, output) in entries {
                    let Value::Text(key_name) = key else {
                        continue;
                    };
                    if let Some(info) = parse_output(Some(key_name.as_str()), output) {
                        next.insert(info.name.clone(), info);
                    }
                }
            }
            Value::Array(items) => {
                for output in items {
                    if let Some(info) = parse_output(None, output) {
                        next.insert(info.name.clone(), info);
                    }
                }
            }
            _ => {}
        }
        self.outputs = next;
    }

    pub fn apply_outputs(&mut self, outputs: &Value) {
        self.replace_outputs(outputs);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let outputs = self.outputs.clone();
        let windows = &self.windows;

        let mut workspace_rows: Vec<WorkspaceRow> = self
            .workspaces
            .values()
            .map(|workspace| {
                let has_window = windows
                    .values()
                    .any(|window| window.workspace_id == Some(workspace.id));
                WorkspaceRow {
                    id: RowId::Number(workspace.id),
                    idx: workspace.idx,
                    name: workspace.name.clone(),
                    output: workspace.output.clone(),
                    is_focused: workspace.is_focused,
                    is_active: workspace.is_active,
                    is_urgent: workspace.is_urgent,
                    is_occupied: workspace.active_window_id.is_some() || has_window,
                    active_window_id: workspace
                        .active_window_id
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                }
            })
            .collect();
        workspace_rows.sort_by(|a, b| {
            let a_output = outputs.get(&a.output);
            let b_output = outputs.get(&b.output);
            let a_key = workspace_sort_key(
                a_output.map(|output| output.x).unwrap_or(0),
                a_output.map(|output| output.y).unwrap_or(0),
                a.idx,
            );
            let b_key = workspace_sort_key(
                b_output.map(|output| output.x).unwrap_or(0),
                b_output.map(|output| output.y).unwrap_or(0),
                b.idx,
            );
            a_key
                .cmp(&b_key)
                .then_with(|| a.row_key().cmp(&b.row_key()))
        });

        let mut window_rows: Vec<WindowRow> = windows
            .values()
            .map(|window| {
                let workspace = window
                    .workspace_id
                    .and_then(|id| self.workspaces.get(&id));
                WindowRow {
                    id: RowId::Number(window.id),
                    title: window.title.clone(),
                    app_id: window.app_id.clone(),
                    workspace_id: window
                        .workspace_id
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                    output: workspace
                        .map(|workspace| workspace.output.clone())
                        .unwrap_or_default(),
                    is_focused: window.is_focused,
                    is_floating: window.is_floating,
                    is_fullscreen: window.is_fullscreen,
                    is_urgent: window.is_urgent,
                    pid: window.pid,
                }
            })
            .collect();
        window_rows.sort_by(|a, b| {
            let a_window = a.id.key().parse::<u64>().ok().and_then(|id| windows.get(&id));
            let b_window = b.id.key().parse::<u64>().ok().and_then(|id| windows.get(&id));
            let a_ws = a_window
                .and_then(|window| window.workspace_id)
                .and_then(|id| self.workspaces.get(&id));
            let b_ws = b_window
                .and_then(|window| window.workspace_id)
                .and_then(|id| self.workspaces.get(&id));
            let a_output = a
                .workspace_id
                .parse::<u64>()
                .ok()
                .and_then(|id| self.workspaces.get(&id))
                .and_then(|workspace| outputs.get(&workspace.output));
            let b_output = b
                .workspace_id
                .parse::<u64>()
                .ok()
                .and_then(|id| self.workspaces.get(&id))
                .and_then(|workspace| outputs.get(&workspace.output));
            let a_output_x = a_output.map(|output| output.x as f64).unwrap_or(0.0);
            let b_output_x = b_output.map(|output| output.x as f64).unwrap_or(0.0);
            let a_output_y = a_output.map(|output| output.y as f64).unwrap_or(0.0);
            let b_output_y = b_output.map(|output| output.y as f64).unwrap_or(0.0);
            let a_ws_idx = a_ws.map(|workspace| workspace.idx).unwrap_or(0);
            let b_ws_idx = b_ws.map(|workspace| workspace.idx).unwrap_or(0);
            let a_x = a_window
                .map(|window| {
                    if window.is_floating {
                        FLOATING_SORT_POSITION
                    } else {
                        window.position_x
                    }
                })
                .unwrap_or(0.0);
            let b_x = b_window
                .map(|window| {
                    if window.is_floating {
                        FLOATING_SORT_POSITION
                    } else {
                        window.position_x
                    }
                })
                .unwrap_or(0.0);
            let a_y = a_window
                .map(|window| {
                    if window.is_floating {
                        FLOATING_SORT_POSITION
                    } else {
                        window.position_y
                    }
                })
                .unwrap_or(0.0);
            let b_y = b_window
                .map(|window| {
                    if window.is_floating {
                        FLOATING_SORT_POSITION
                    } else {
                        window.position_y
                    }
                })
                .unwrap_or(0.0);

            a_output_x
                .total_cmp(&b_output_x)
                .then_with(|| a_output_y.total_cmp(&b_output_y))
                .then_with(|| a_ws_idx.cmp(&b_ws_idx))
                .then_with(|| a_x.total_cmp(&b_x))
                .then_with(|| a_y.total_cmp(&b_y))
                .then_with(|| a.row_key().cmp(&b.row_key()))
        });

        let fullscreen_outputs: Vec<String> = window_rows
            .iter()
            .filter(|window| window.is_fullscreen && !window.output.is_empty())
            .map(|window| window.output.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let focused_window_index = window_rows
            .iter()
            .position(|window| window.is_focused)
            .map(|index| index as i64)
            .unwrap_or(-1);
        let focused_window = if focused_window_index >= 0 {
            Some(&window_rows[focused_window_index as usize])
        } else {
            None
        };
        let focused_workspace = workspace_rows.iter().find(|workspace| workspace.is_focused);
        let focused_workspace_id = focused_workspace
            .map(|workspace| workspace.id.key())
            .unwrap_or_default();
        let focused_output = focused_workspace
            .map(|workspace| workspace.output.clone())
            .filter(|output| !output.is_empty())
            .or_else(|| {
                focused_window
                    .map(|window| window.output.clone())
                    .filter(|output| !output.is_empty())
            })
            .unwrap_or_default();

        let keyboard_layout = if self.keyboard_layout.is_empty() {
            self.keyboard_layouts
                .get(self.keyboard_layout_index as usize)
                .cloned()
                .unwrap_or_default()
        } else {
            self.keyboard_layout.clone()
        };

        self.state = CompositorState {
            backend: "niri".to_owned(),
            is_niri: true,
            is_sway: false,
            overview_active: self.overview_active,
            has_focused_window: focused_window.is_some(),
            focused_window_id: focused_window
                .map(|window| window.id.key())
                .unwrap_or_default(),
            focused_window_index,
            focused_window_title: focused_window
                .map(|window| sanitize_title(&window.title))
                .unwrap_or_default(),
            focused_window_app_id: focused_window
                .map(|window| window.app_id.clone())
                .unwrap_or_default(),
            focused_workspace_id,
            focused_output,
            keyboard_layout,
            keyboard_layouts: self.keyboard_layouts.clone(),
            keyboard_layout_index: self.keyboard_layout_index,
            fullscreen_outputs,
            display_scales: outputs,
            blur_supported: true,
        };
        self.workspace_rows = workspace_rows;
        self.window_rows = window_rows;
    }
}

/// Niri 事件流读取器：非阻塞读，保留半行缓冲。
///
/// fd 设成非阻塞，由调用方（`compositor` 工作线程）用 `poll(2)` 等待可读，
/// 不设读超时；半行留在 `buffer` 里等后续字节，不会随 `WouldBlock` 丢失。
pub struct NiriLineStream {
    stream: UnixStream,
    buffer: Vec<u8>,
    eof: bool,
}

impl AsFd for NiriLineStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

pub enum NiriReadOutcome {
    /// 至少一行；缓冲里可能还有剩余数据，调用方应继续读。
    Lines(Vec<String>),
    /// 当前没有可读数据（含半行未凑齐）。
    Pending,
    /// 对端关闭且缓冲已取尽。
    Eof,
    Error(io::Error),
}

impl NiriLineStream {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            buffer: Vec::new(),
            eof: false,
        })
    }

    /// 读取当前已到达的完整行：一次调用把能读到的字节都收进缓冲，直到出现完整
    /// 行、读到 `WouldBlock` 或对端关闭。
    pub fn read_available(&mut self) -> NiriReadOutcome {
        loop {
            let lines = self.take_lines();
            if !lines.is_empty() {
                return NiriReadOutcome::Lines(lines);
            }
            if self.eof {
                return NiriReadOutcome::Eof;
            }
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => self.eof = true,
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    return NiriReadOutcome::Pending;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return NiriReadOutcome::Error(err),
            }
        }
    }

    fn take_lines(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut raw: Vec<u8> = self.buffer.drain(..=position).collect();
            raw.pop();
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            if raw.is_empty() {
                continue;
            }
            let line = String::from_utf8_lossy(&raw).into_owned();
            if !line.trim().is_empty() {
                lines.push(line);
            }
        }
        if self.eof && !self.buffer.is_empty() {
            let raw = std::mem::take(&mut self.buffer);
            let line = String::from_utf8_lossy(&raw).trim().to_owned();
            if !line.is_empty() {
                lines.push(line);
            }
        }
        lines
    }
}

pub fn connect_event_stream(socket_path: &Path) -> Result<NiriLineStream, String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("connect {}: {err}", socket_path.display()))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .write_all(b"\"EventStream\"\n")
        .map_err(|err| format!("write EventStream: {err}"))?;
    stream.flush().map_err(|err| err.to_string())?;
    NiriLineStream::new(stream).map_err(|err| err.to_string())
}

/// 短连接查询 Outputs 响应。
pub fn query_outputs(socket_path: &Path) -> Result<Value, String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("connect {}: {err}", socket_path.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .write_all(b"\"Outputs\"\n")
        .map_err(|err| format!("write Outputs: {err}"))?;
    stream.flush().map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = reader
        .read_line(&mut line)
        .map_err(|err| format!("read Outputs: {err}"))?;
    if read == 0 {
        return Err("niri Outputs returned no data".to_owned());
    }
    crate::json::parse(line.trim())
}

/// 短连接发送原生 Action 请求。
pub fn send_action(socket_path: &Path, request: &Value) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("connect {}: {err}", socket_path.display()))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let text = format!("{}\n", crate::json::to_string(request));
    stream
        .write_all(text.as_bytes())
        .map_err(|err| format!("write action: {err}"))?;
    stream.flush().map_err(|err| err.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0) => Ok(()),
        Ok(_) => {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return Ok(());
            }
            match crate::json::parse(trimmed) {
                Ok(reply) => {
                    if let Some(err) = reply.get("Err") {
                        let message = match err {
                            Value::Text(text) => text.clone(),
                            other => crate::json::to_string(other),
                        };
                        Err(format!("niri action failed: {message}"))
                    } else {
                        Ok(())
                    }
                }
                Err(_) => Ok(()),
            }
        }
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::UnexpectedEof
            ) =>
        {
            Ok(())
        }
        Err(err) => Err(format!("read action reply: {err}")),
    }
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

fn required_arg<'a>(args: &'a Value, key: &str) -> Result<&'a Value, String> {
    args.get(key)
        .ok_or_else(|| format!("missing argument: {key}"))
}

fn action_object(action: Value) -> Value {
    Value::object([("Action", action)])
}

fn id_reference(id: u64) -> Value {
    Value::object([("Id", Value::from(id))])
}

fn index_reference(idx: u64) -> Result<Value, String> {
    let index = u8::try_from(idx).map_err(|_| "workspace index out of range".to_owned())?;
    Ok(Value::object([("Index", Value::from(u64::from(index)))]))
}

pub fn switch_workspace_action(args: &Value) -> Result<Value, String> {
    let reference = if let Some(id) = args.get("id").filter(|value| !matches!(value, Value::Null)) {
        id_reference(parse_u64_arg(id, "id")?)
    } else if let Some(Value::Text(name)) = args
        .get("name")
        .filter(|value| !matches!(value, Value::Null))
    {
        if name.is_empty() {
            return Err("argument name must not be empty".to_owned());
        }
        Value::object([("Name", Value::Text(name.clone()))])
    } else if let Some(idx) = args.get("idx").filter(|value| !matches!(value, Value::Null)) {
        index_reference(parse_u64_arg(idx, "idx")?)?
    } else {
        return Err("switch_workspace requires id, idx, or name".to_owned());
    };
    let action = Value::object([
        ("FocusWorkspace", Value::object([("reference", reference)])),
    ]);
    Ok(action_object(action))
}

pub fn focus_window_action(args: &Value) -> Result<Value, String> {
    let id = parse_u64_arg(required_arg(args, "id")?, "id")?;
    Ok(action_object(Value::object([(
        "FocusWindow",
        Value::object([("id", Value::from(id))]),
    )])))
}

pub fn close_window_action(args: &Value) -> Result<Value, String> {
    let id = parse_u64_arg(required_arg(args, "id")?, "id")?;
    Ok(action_object(Value::object([(
        "CloseWindow",
        Value::object([("id", Value::from(id))]),
    )])))
}

pub fn toggle_overview_action() -> Value {
    action_object(Value::object([("ToggleOverview", Value::Map(Vec::new()))]))
}

pub fn switch_keyboard_layout_action(args: &Value) -> Result<Value, String> {
    let layout = if let Some(index) = args.get("index").filter(|value| !matches!(value, Value::Null)) {
        let index = parse_u64_arg(index, "index")?;
        let index = u8::try_from(index).map_err(|_| "keyboard layout index out of range".to_owned())?;
        Value::object([("Index", Value::from(u64::from(index)))])
    } else {
        match args.get("next") {
            Some(Value::Bool(false)) => {
                return Err("switch_keyboard_layout requires index or next=true".to_owned());
            }
            Some(Value::Null) | Some(Value::Bool(true)) | None => Value::Text("Next".to_owned()),
            Some(_) => return Err("argument next must be a boolean".to_owned()),
        }
    };
    Ok(action_object(Value::object([(
        "SwitchLayout",
        Value::object([("layout", layout)]),
    )])))
}

pub fn logout_action() -> Value {
    action_object(Value::object([(
        "Quit",
        Value::object([("skip_confirmation", Value::Bool(true))]),
    )]))
}

pub fn spawn_action(args: &Value) -> Result<Value, String> {
    let Some(Value::Array(items)) = args.get("command") else {
        return Err("argument command must be an array of strings".to_owned());
    };
    if items.is_empty() {
        return Err("argument command must not be empty".to_owned());
    }
    let mut command = Vec::with_capacity(items.len());
    for item in items {
        let Value::Text(text) = item else {
            return Err("argument command items must be strings".to_owned());
        };
        command.push(Value::Text(text.clone()));
    }
    Ok(action_object(Value::object([(
        "Spawn",
        Value::object([("command", Value::Array(command))]),
    )])))
}

fn to_action_variant(name: &str) -> String {
    let mut out = String::new();
    for part in name.split(['-', '_']) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.extend(chars);
        }
    }
    if out.is_empty() {
        name.to_owned()
    } else {
        out
    }
}

/// 把 `compositor.action` 的 `{ action, args? }` 解释为原生 Niri Action 请求。
pub fn action_request(args: &Value) -> Result<Value, String> {
    let action = required_arg(args, "action")?;
    let payload = match action {
        Value::Text(text) => {
            let trimmed = text.trim();
            if trimmed.starts_with('{') {
                let parsed = crate::json::parse(trimmed)?;
                if parsed.get("Action").is_some() {
                    return Ok(parsed);
                }
                return Ok(action_object(parsed));
            }
            let variant = to_action_variant(trimmed);
            let inner = match args.get("args") {
                None | Some(Value::Null) => Value::Map(Vec::new()),
                Some(value) => value.clone(),
            };
            action_object(Value::object([(variant, inner)]))
        }
        other => {
            if other.get("Action").is_some() {
                return Ok(other.clone());
            }
            action_object(other.clone())
        }
    };
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_requests_match_niri_wire_shapes() {
        let args = crate::json::parse(r#"{"idx":2}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&switch_workspace_action(&args).expect("switch")),
            r#"{"Action":{"FocusWorkspace":{"reference":{"Index":2}}}}"#
        );
        let args = crate::json::parse(r#"{"name":"web"}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&switch_workspace_action(&args).expect("switch")),
            r#"{"Action":{"FocusWorkspace":{"reference":{"Name":"web"}}}}"#
        );
        let args = crate::json::parse(r#"{"id":"5"}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&switch_workspace_action(&args).expect("switch")),
            r#"{"Action":{"FocusWorkspace":{"reference":{"Id":5}}}}"#
        );
        assert_eq!(
            crate::json::to_string(&toggle_overview_action()),
            r#"{"Action":{"ToggleOverview":{}}}"#
        );
        let args = crate::json::parse(r#"{"next":true}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&switch_keyboard_layout_action(&args).expect("layout")),
            r#"{"Action":{"SwitchLayout":{"layout":"Next"}}}"#
        );
        let args = crate::json::parse(r#"{"index":1}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&switch_keyboard_layout_action(&args).expect("layout")),
            r#"{"Action":{"SwitchLayout":{"layout":{"Index":1}}}}"#
        );
        assert_eq!(
            crate::json::to_string(&logout_action()),
            r#"{"Action":{"Quit":{"skip_confirmation":true}}}"#
        );
        let args = crate::json::parse(r#"{"command":["foot","-e","sh"]}"#).expect("json");
        assert_eq!(
            crate::json::to_string(&spawn_action(&args).expect("spawn")),
            r#"{"Action":{"Spawn":{"command":["foot","-e","sh"]}}}"#
        );
    }

    fn lines(outcome: NiriReadOutcome) -> Vec<String> {
        match outcome {
            NiriReadOutcome::Lines(lines) => lines,
            NiriReadOutcome::Pending => panic!("expected lines, got Pending"),
            NiriReadOutcome::Eof => panic!("expected lines, got Eof"),
            NiriReadOutcome::Error(err) => panic!("expected lines, got error: {err}"),
        }
    }

    fn is_pending(outcome: &NiriReadOutcome) -> bool {
        matches!(outcome, NiriReadOutcome::Pending)
    }

    #[test]
    fn line_stream_keeps_half_frames_and_drains_buffered_lines() {
        let (mut writer, local) = UnixStream::pair().expect("socketpair");
        let mut stream = NiriLineStream::new(local).expect("stream");

        // 没有任何数据时立即返回 Pending（不等超时）。
        assert!(is_pending(&stream.read_available()));

        // 半行先到：不能丢，也不能提前当成一行交出去。
        writer.write_all(br#"{"OverviewOpenedOr"#).expect("write half");
        assert!(is_pending(&stream.read_available()));

        // 同一批字节里到达剩余的半行 + 另外两行：三行都要取到。
        writer
            .write_all(b"Closed\":{\"is_open\":true}}\n{\"a\":1}\n{\"b\":2}\n")
            .expect("write rest");
        let mut drained = Vec::new();
        loop {
            let outcome = stream.read_available();
            if is_pending(&outcome) {
                break;
            }
            drained.extend(lines(outcome));
        }
        assert_eq!(
            drained,
            vec![
                r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#.to_owned(),
                r#"{"a":1}"#.to_owned(),
                r#"{"b":2}"#.to_owned(),
            ]
        );

        // 对端关闭前到达的整行仍要交出来，之后才是 Eof。
        writer.write_all(b"{\"c\":3}\n").expect("write tail");
        drop(writer);
        assert_eq!(lines(stream.read_available()), vec![r#"{"c":3}"#.to_owned()]);
        assert!(matches!(stream.read_available(), NiriReadOutcome::Eof));
    }
}

//! 大爆炸（Big Bang）按需弹窗：零 `jieba-rs`、零堆词典常驻内存。
//!
//! - 实时读取普通剪贴板最新条目（Wayland 下走原生 `ext/zwlr-data-control`，绕开无焦点陈旧缓存；
//!   普通剪贴板为图片等非文本时不拿陈旧主选区顶替，仅当完全为空时才回退主选区）；
//! - 基于自定义 `WrapBox` + `WrapLayout`（`HeightForWidth`）实现紧凑自然宽流式词块与弱化标点窄块；
//! - 默认以未选中状态清爽铺开，支持单击、按住左键滑动连续多选/反选（含回拉还原与边缘自动滚屏）、
//!   `Shift+单击` 区间选、预览微调、一键复制、快捷 AI 动作与唯一主按钮「问 Agent」。

use crate::clipboard::{
    read_gdk_clipboard, read_wayland_live, ClipboardRead, LiveClipboardOutcome,
};
use crate::displays;
use crate::icons::{self, Icon};
use crate::tokenizer::{
    join_selected_tokens, segment_sentence_tokens, segment_word_tokens, TokenKind, WordToken,
};
use crate::wrap_layout::{WrapBox, WrapMode};
use bot_glance_core::i18n;
use bot_glance_shared::pet::geometry::displays as gd;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, EventControllerKey, EventSequenceState, GestureDrag,
    Label, Orientation, PickFlags, PolicyType, PropagationPhase, ScrolledWindow, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::time::Duration;

const NAMESPACE: &str = "bot-glance-bigbang";
const SIZE: (i32, i32) = displays::window_size(540, 410);
const TOKEN_COL_GAP: i32 = 4;
const TOKEN_ROW_GAP: i32 = 6;

/// 划选靠近滚动视口上下边缘时触发自动滚动的感应带高度（逻辑像素）与单帧基准步长。
const AUTO_SCROLL_EDGE: f64 = 28.0;
const AUTO_SCROLL_BASE_STEP: f64 = 8.0;
const AUTO_SCROLL_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SegmentMode {
    Words,
    Sentences,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EmptyReason {
    Empty,
    NonText,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum BigBangContent {
    Text(String),
    Empty(EmptyReason),
}

impl From<ClipboardRead> for BigBangContent {
    fn from(read: ClipboardRead) -> Self {
        match read {
            ClipboardRead::Text(text) => Self::Text(text),
            ClipboardRead::NonText => Self::Empty(EmptyReason::NonText),
            ClipboardRead::Empty => Self::Empty(EmptyReason::Empty),
        }
    }
}

/// 拼装选中词块（兼容索引集合入口）。
pub fn join_tokens(tokens: &[String], selected: &BTreeSet<usize>, source: &str) -> String {
    let wrapped: Vec<WordToken> = tokens.iter().cloned().map(WordToken::word).collect();
    let flags: Vec<bool> = (0..tokens.len()).map(|i| selected.contains(&i)).collect();
    join_selected_tokens(&wrapped, &flags, source)
}

/// Shift+单击或划选：把 `[from, to]` 闭区间统一设为 `selected`，支持反向区间与越界钳制。
pub fn toggle_range(selection: &mut [bool], from: usize, to: usize, selected: bool) {
    if selection.is_empty() {
        return;
    }
    let (low, high) = if from <= to { (from, to) } else { (to, from) };
    let last = selection.len() - 1;
    if low > last {
        return;
    }
    let high = high.min(last);
    for slot in &mut selection[low..=high] {
        *slot = selected;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TokenRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl TokenRect {
    fn right(self) -> f64 {
        self.x + self.width
    }

    fn bottom(self) -> f64 {
        self.y + self.height
    }

    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    fn vertical_distance(self, y: f64) -> f64 {
        if y < self.y {
            self.y - y
        } else if y > self.bottom() {
            y - self.bottom()
        } else {
            0.0
        }
    }

    fn horizontal_distance(self, x: f64) -> f64 {
        if x < self.x {
            self.x - x
        } else if x > self.right() {
            x - self.right()
        } else {
            0.0
        }
    }
}

/// 精确命中：仅当指针直接落在某个词块矩形内才返回索引，避免空白或滚动条误触发划选。
fn hit_test_direct(rects: &[TokenRect], x: f64, y: f64) -> Option<usize> {
    rects.iter().position(|rect| rect.contains(x, y))
}

/// 划选命中：支持短行右侧、词块缝隙、行间距与顶底越界平滑贴附。
fn hit_test_sweep(rects: &[TokenRect], x: f64, y: f64) -> Option<usize> {
    if rects.is_empty() {
        return None;
    }
    if let Some(hit) = hit_test_direct(rects, x, y) {
        return Some(hit);
    }
    let first_top = rects
        .iter()
        .map(|rect| rect.y)
        .fold(f64::INFINITY, f64::min);
    let last_bottom = rects
        .iter()
        .map(|rect| rect.bottom())
        .fold(f64::NEG_INFINITY, f64::max);
    if y < first_top {
        return Some(0);
    }
    if y > last_bottom {
        return Some(rects.len() - 1);
    }

    let min_vdist = rects
        .iter()
        .map(|rect| rect.vertical_distance(y))
        .fold(f64::INFINITY, f64::min);
    let row_indices: Vec<usize> = rects
        .iter()
        .enumerate()
        .filter(|(_, rect)| rect.vertical_distance(y) <= min_vdist + 1.0)
        .map(|(index, _)| index)
        .collect();
    if row_indices.is_empty() {
        return None;
    }

    let first_in_row = row_indices[0];
    let last_in_row = row_indices[row_indices.len() - 1];
    if x <= rects[first_in_row].x {
        return Some(first_in_row);
    }
    if x >= rects[last_in_row].right() {
        return Some(last_in_row);
    }
    row_indices.into_iter().min_by(|&a, &b| {
        let ra = rects[a];
        let rb = rects[b];
        let da = ra.horizontal_distance(x);
        let db = rb.horizontal_distance(x);
        da.total_cmp(&db).then_with(|| {
            let ca = (x - (ra.x + ra.width * 0.5)).abs();
            let cb = (x - (rb.x + rb.width * 0.5)).abs();
            ca.total_cmp(&cb)
        })
    })
}

/// 一次按住划选会话的不可变快照：往回拉动时越过的新词块会干净还原为拖动前状态。
#[derive(Clone, Debug)]
struct DragSelection {
    base_selected: Vec<bool>,
    anchor: usize,
    target_value: bool,
    current_end: usize,
    start_scroller_x: f64,
    start_scroller_y: f64,
    last_scroller_x: f64,
    last_scroller_y: f64,
}

impl DragSelection {
    fn begin(
        selected: &[bool],
        anchor: usize,
        initial_end: usize,
        target_value: bool,
        sx: f64,
        sy: f64,
    ) -> Self {
        Self {
            base_selected: selected.to_vec(),
            anchor,
            target_value,
            current_end: initial_end,
            start_scroller_x: sx,
            start_scroller_y: sy,
            last_scroller_x: sx,
            last_scroller_y: sy,
        }
    }

    fn compute_selection(&self, end: usize) -> Vec<bool> {
        let mut next = self.base_selected.clone();
        toggle_range(&mut next, self.anchor, end, self.target_value);
        next
    }
}

fn auto_scroll_delta(pointer_y: f64, viewport_height: f64) -> f64 {
    if viewport_height <= AUTO_SCROLL_EDGE * 2.0 {
        return 0.0;
    }
    if pointer_y < AUTO_SCROLL_EDGE {
        let depth = ((AUTO_SCROLL_EDGE - pointer_y) / AUTO_SCROLL_EDGE).clamp(0.15, 2.5);
        -(depth * AUTO_SCROLL_BASE_STEP)
    } else if pointer_y > viewport_height - AUTO_SCROLL_EDGE {
        let depth = ((pointer_y - (viewport_height - AUTO_SCROLL_EDGE)) / AUTO_SCROLL_EDGE)
            .clamp(0.15, 2.5);
        depth * AUTO_SCROLL_BASE_STEP
    } else {
        0.0
    }
}

struct SessionState {
    mode: SegmentMode,
    source_text: String,
    empty_reason: EmptyReason,
    tokens: Vec<WordToken>,
    selected: Vec<bool>,
    last_clicked: Option<usize>,
}

struct BigBangSession {
    window: Window,
    scroller: ScrolledWindow,
    tokens_box: WrapBox,
    words_btn: Button,
    sents_btn: Button,
    preview: Entry,
    feedback: Label,
    select_all_btn: Button,
    clear_btn: Button,
    copy_btn: Button,
    ask_btn: Button,
    ai_buttons: Vec<Button>,
    buttons: RefCell<Vec<Button>>,
    state: RefCell<SessionState>,
    drag: RefCell<Option<DragSelection>>,
    auto_scroll: RefCell<Option<glib::SourceId>>,
    syncing_preview: Cell<bool>,
    host: Weak<BigBangHost>,
    on_send_to_prompt: Rc<dyn Fn(String)>,
}

impl BigBangSession {
    fn load_content(self: &Rc<Self>, content: BigBangContent) {
        self.cancel_drag();
        {
            let mut st = self.state.borrow_mut();
            match content {
                BigBangContent::Text(text) => {
                    let trimmed = text.trim().to_owned();
                    st.empty_reason = EmptyReason::Empty;
                    st.source_text = trimmed;
                }
                BigBangContent::Empty(reason) => {
                    st.source_text.clear();
                    st.empty_reason = reason;
                }
            }
            st.mode = SegmentMode::Words;
            st.last_clicked = None;
        }
        self.sync_mode_buttons();
        self.rebuild_tokens();
        self.feedback.set_label("");
    }

    fn sync_mode_buttons(&self) {
        match self.state.borrow().mode {
            SegmentMode::Words => {
                self.words_btn.add_css_class("is-active");
                self.sents_btn.remove_css_class("is-active");
            }
            SegmentMode::Sentences => {
                self.sents_btn.add_css_class("is-active");
                self.words_btn.remove_css_class("is-active");
            }
        }
    }

    fn set_mode(self: &Rc<Self>, mode: SegmentMode) {
        self.cancel_drag();
        {
            let mut st = self.state.borrow_mut();
            if st.mode == mode {
                return;
            }
            st.mode = mode;
            st.last_clicked = None;
        }
        self.sync_mode_buttons();
        self.rebuild_tokens();
    }

    fn rebuild_tokens(self: &Rc<Self>) {
        self.tokens_box.clear();
        self.buttons.borrow_mut().clear();

        let (mode, next_tokens, empty_reason) = {
            let mut st = self.state.borrow_mut();
            let next_tokens = if st.source_text.is_empty() {
                Vec::new()
            } else {
                match st.mode {
                    SegmentMode::Words => segment_word_tokens(&st.source_text),
                    SegmentMode::Sentences => segment_sentence_tokens(&st.source_text),
                }
            };
            st.selected = vec![false; next_tokens.len()];
            st.tokens = next_tokens.clone();
            (st.mode, next_tokens, st.empty_reason)
        };

        self.tokens_box.set_mode(match mode {
            SegmentMode::Words => WrapMode::NaturalFlow,
            SegmentMode::Sentences => WrapMode::FillRows,
        });

        if next_tokens.is_empty() {
            let msg = match empty_reason {
                EmptyReason::NonText => i18n::t("wt.bigbang.clipboard_non_text"),
                EmptyReason::Empty => i18n::t("wt.bigbang.empty"),
            };
            let empty = Label::new(Some(&msg));
            empty.add_css_class("bg-muted");
            empty.set_margin_top(28);
            empty.set_margin_bottom(28);
            empty.set_halign(Align::Center);
            self.tokens_box.set_mode(WrapMode::FillRows);
            self.tokens_box.append(&empty);
            self.sync_preview();
            return;
        }

        for (idx, tok) in next_tokens.iter().enumerate() {
            let label = Label::new(Some(&tok.text));
            let btn = Button::new();
            btn.add_css_class("bg-token");
            if tok.kind == TokenKind::Punct {
                btn.add_css_class("is-punct");
            }
            if mode == SegmentMode::Sentences {
                btn.add_css_class("is-sentence");
                label.set_wrap(true);
                label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                label.set_xalign(0.0);
                btn.set_hexpand(true);
                btn.set_halign(Align::Fill);
            } else {
                label.set_max_width_chars(38);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                btn.set_hexpand(false);
                btn.set_halign(Align::Start);
                if tok.text.chars().count() > 24 {
                    btn.set_tooltip_text(Some(&tok.text));
                }
            }
            btn.set_child(Some(&label));

            // 鼠标左键点选与划选由 ScrolledWindow Capture 阶段 GestureDrag 统一处理；
            // clicked 信号保留给键盘（Space/Enter）与辅助功能。
            let weak = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                if let Some(session) = weak.upgrade() {
                    session.click_token(idx, false);
                }
            });

            self.buttons.borrow_mut().push(btn.clone());
            self.tokens_box.append(&btn);
        }

        self.sync_token_classes();
        self.sync_preview();
    }

    fn sync_token_classes(&self) {
        let selected = self.state.borrow().selected.clone();
        for (idx, btn) in self.buttons.borrow().iter().enumerate() {
            if selected.get(idx).copied().unwrap_or(false) {
                btn.add_css_class("is-selected");
            } else {
                btn.remove_css_class("is-selected");
            }
        }
    }

    fn sync_preview(&self) {
        let (text, has_tokens, any_selected) = {
            let st = self.state.borrow();
            let any_sel = st.selected.iter().any(|&s| s);
            let text = if any_sel {
                join_selected_tokens(&st.tokens, &st.selected, &st.source_text)
            } else {
                st.source_text.clone()
            };
            (text, !st.tokens.is_empty(), any_sel)
        };
        self.syncing_preview.set(true);
        self.preview.set_text(&text);
        self.syncing_preview.set(false);
        self.sync_action_sensitivity(&text, has_tokens, any_selected);
    }

    fn sync_action_sensitivity(&self, text: &str, has_tokens: bool, any_selected: bool) {
        let has_text = !text.trim().is_empty();
        self.copy_btn.set_sensitive(has_text);
        self.ask_btn.set_sensitive(has_text);
        for btn in &self.ai_buttons {
            btn.set_sensitive(has_text);
        }
        self.select_all_btn.set_sensitive(has_tokens);
        self.clear_btn.set_sensitive(any_selected);
    }

    fn click_token(&self, idx: usize, shift: bool) {
        {
            let mut st = self.state.borrow_mut();
            if idx >= st.selected.len() {
                return;
            }
            let next_val = !st.selected[idx];
            if shift {
                if let Some(anchor) = st.last_clicked {
                    toggle_range(&mut st.selected, anchor, idx, next_val);
                } else {
                    st.selected[idx] = next_val;
                }
            } else {
                st.selected[idx] = next_val;
            }
            st.last_clicked = Some(idx);
        }
        self.sync_token_classes();
        self.sync_preview();
    }

    fn select_all(&self) {
        self.cancel_drag();
        {
            let mut st = self.state.borrow_mut();
            st.selected.fill(true);
            st.last_clicked = None;
        }
        self.sync_token_classes();
        self.sync_preview();
    }

    fn clear_selection(&self) {
        self.cancel_drag();
        {
            let mut st = self.state.borrow_mut();
            st.selected.fill(false);
            st.last_clicked = None;
        }
        self.sync_token_classes();
        self.sync_preview();
    }

    fn copy_preview(&self) {
        let text = self.preview.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        if let Some(display) = gdk::Display::default() {
            display.clipboard().set_text(&text);
            self.feedback.set_label(&i18n::t("wt.bigbang.copied"));
        }
    }

    fn send_preview(&self, action_label: Option<&str>) {
        let text = self.preview.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let payload = match action_label {
            Some(label) => i18n::t_args(
                "wt.bigbang.action_prompt",
                &[("action", label), ("text", &text)],
            ),
            None => text,
        };
        if let Some(host) = self.host.upgrade() {
            host.close();
        }
        (self.on_send_to_prompt)(payload);
    }

    fn token_rects(&self) -> Vec<TokenRect> {
        self.buttons
            .borrow()
            .iter()
            .map(|button| {
                button
                    .compute_bounds(&self.tokens_box)
                    .map(|rect| TokenRect {
                        x: f64::from(rect.x()),
                        y: f64::from(rect.y()),
                        width: f64::from(rect.width()),
                        height: f64::from(rect.height()),
                    })
                    .unwrap_or(TokenRect {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    })
            })
            .collect()
    }

    fn scroller_point_to_tokens(&self, sx: f64, sy: f64) -> Option<(f64, f64)> {
        let point = self.scroller.compute_point(
            &self.tokens_box,
            &gtk4::graphene::Point::new(sx as f32, sy as f32),
        )?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    fn pointer_hits_tokens_tree(&self, sx: f64, sy: f64) -> bool {
        let Some(picked) = self.scroller.pick(sx, sy, PickFlags::DEFAULT) else {
            return false;
        };
        picked == *self.tokens_box.upcast_ref::<gtk4::Widget>()
            || picked.is_ancestor(&self.tokens_box)
    }

    fn begin_drag(self: &Rc<Self>, sx: f64, sy: f64, shift: bool) -> bool {
        if !self.pointer_hits_tokens_tree(sx, sy) {
            return false;
        }
        let Some((tx, ty)) = self.scroller_point_to_tokens(sx, sy) else {
            return false;
        };
        let rects = self.token_rects();
        let Some(hit) = hit_test_direct(&rects, tx, ty) else {
            return false;
        };
        let (drag_session, next_selected) = {
            let st = self.state.borrow();
            if hit >= st.selected.len() {
                return false;
            }
            let target_value = !st.selected[hit];
            let anchor = if shift {
                st.last_clicked.unwrap_or(hit)
            } else {
                hit
            };
            let session = DragSelection::begin(&st.selected, anchor, hit, target_value, sx, sy);
            let next_selected = session.compute_selection(hit);
            (session, next_selected)
        };
        self.state.borrow_mut().selected = next_selected;
        *self.drag.borrow_mut() = Some(drag_session);
        self.ensure_auto_scroll_timer();
        self.sync_token_classes();
        self.sync_preview();
        true
    }

    fn update_drag_offset(&self, offset_x: f64, offset_y: f64) {
        let coords = {
            let mut drag = self.drag.borrow_mut();
            let Some(session) = drag.as_mut() else {
                return;
            };
            session.last_scroller_x = session.start_scroller_x + offset_x;
            session.last_scroller_y = session.start_scroller_y + offset_y;
            (session.last_scroller_x, session.last_scroller_y)
        };
        self.update_drag_at(coords.0, coords.1);
    }

    fn update_drag_at(&self, sx: f64, sy: f64) {
        if self.drag.borrow().is_none() {
            return;
        }
        let Some((tx, ty)) = self.scroller_point_to_tokens(sx, sy) else {
            return;
        };
        let rects = self.token_rects();
        let Some(end) = hit_test_sweep(&rects, tx, ty) else {
            return;
        };
        let next_selected = {
            let mut drag = self.drag.borrow_mut();
            let Some(session) = drag.as_mut() else {
                return;
            };
            if session.current_end == end {
                return;
            }
            session.current_end = end;
            session.compute_selection(end)
        };
        self.state.borrow_mut().selected = next_selected;
        self.sync_token_classes();
        self.sync_preview();
    }

    fn ensure_auto_scroll_timer(self: &Rc<Self>) {
        if self.auto_scroll.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(AUTO_SCROLL_INTERVAL, move || {
            let Some(session) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let pos = session
                .drag
                .borrow()
                .as_ref()
                .map(|drag| (drag.last_scroller_x, drag.last_scroller_y));
            let Some((sx, sy)) = pos else {
                *session.auto_scroll.borrow_mut() = None;
                return glib::ControlFlow::Break;
            };
            let viewport_height = f64::from(session.scroller.height());
            let delta = auto_scroll_delta(sy, viewport_height);
            if delta.abs() > f64::EPSILON {
                let vadj = session.scroller.vadjustment();
                let max_val = (vadj.upper() - vadj.page_size()).max(vadj.lower());
                let next = (vadj.value() + delta).clamp(vadj.lower(), max_val);
                if (next - vadj.value()).abs() > 0.01 {
                    vadj.set_value(next);
                }
                session.update_drag_at(sx, sy);
            }
            glib::ControlFlow::Continue
        });
        *self.auto_scroll.borrow_mut() = Some(id);
    }

    fn stop_auto_scroll_timer(&self) {
        if let Some(id) = self.auto_scroll.borrow_mut().take() {
            id.remove();
        }
    }

    fn finish_drag(&self) {
        self.stop_auto_scroll_timer();
        if let Some(session) = self.drag.borrow_mut().take() {
            self.state.borrow_mut().last_clicked = Some(session.current_end);
        }
    }

    fn cancel_drag(&self) {
        self.stop_auto_scroll_timer();
        *self.drag.borrow_mut() = None;
    }
}

pub struct BigBangHost {
    pub(crate) placement: Rc<displays::Placement>,
    app: gtk4::Application,
    active_session: RefCell<Option<Rc<BigBangSession>>>,
    open_generation: Cell<u64>,
    on_send_to_prompt: Rc<dyn Fn(String)>,
    on_activity_changed: Rc<dyn Fn()>,
}

impl BigBangHost {
    pub fn new(
        app: &gtk4::Application,
        on_send_to_prompt: Rc<dyn Fn(String)>,
        on_activity_changed: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            placement: Rc::default(),
            app: app.clone(),
            active_session: RefCell::new(None),
            open_generation: Cell::new(0),
            on_send_to_prompt,
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.active_session.borrow().is_some()
    }

    fn close_active_window(&self) {
        // destroy 和活跃状态回调都会同步重入，先释放借用。
        let session = self.active_session.take();
        if let Some(session) = session {
            session.cancel_drag();
            session.window.destroy();
            (self.on_activity_changed)();
        }
    }

    pub fn close(&self) {
        self.open_generation
            .set(self.open_generation.get().wrapping_add(1));
        self.close_active_window();
    }

    /// 打开大爆炸弹窗；`initial_text` 为 `None` 时实时读取普通剪贴板最新条目。
    pub fn open(self: &Rc<Self>, anchor: (i32, i32, i32, i32), initial_text: Option<String>) {
        if let Some(text) = initial_text {
            self.open_with_text(anchor, text);
            return;
        }
        let gen = self.open_generation.get().wrapping_add(1);
        self.open_generation.set(gen);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            match read_wayland_live().await {
                LiveClipboardOutcome::Ready(read) => {
                    if let Some(host) = weak.upgrade() {
                        if host.open_generation.get() == gen {
                            host.open_with_content(anchor, BigBangContent::from(read));
                        }
                    }
                }
                LiveClipboardOutcome::Unsupported => {
                    let Some(host) = weak.upgrade() else {
                        return;
                    };
                    if host.open_generation.get() != gen {
                        return;
                    }
                    let Some(display) = gdk::Display::default() else {
                        host.open_with_content(anchor, BigBangContent::Empty(EmptyReason::Empty));
                        return;
                    };
                    if !display.backend().is_wayland() {
                        let read = read_gdk_clipboard(&display).await;
                        if host.open_generation.get() == gen {
                            host.open_with_content(anchor, BigBangContent::from(read));
                        }
                        return;
                    }
                    // 无 data-control 协议的 Wayland 合成器（如 GNOME）需先呈现并获取焦点，
                    // 再从 GDK 读取合成器最新推送的 wl_data_device.selection。
                    let session =
                        host.open_with_content(anchor, BigBangContent::Empty(EmptyReason::Empty));
                    host.schedule_focused_gdk_read(session, display, gen);
                }
            }
        });
    }

    fn schedule_focused_gdk_read(
        self: &Rc<Self>,
        session: Rc<BigBangSession>,
        display: gdk::Display,
        gen: u64,
    ) {
        let loaded = Rc::new(Cell::new(false));
        let trigger: Rc<dyn Fn()> = Rc::new({
            let weak_host = Rc::downgrade(self);
            let weak_session = Rc::downgrade(&session);
            let loaded = Rc::clone(&loaded);
            move || {
                if loaded.replace(true) {
                    return;
                }
                let weak_host = weak_host.clone();
                let weak_session = weak_session.clone();
                let display = display.clone();
                glib::spawn_future_local(async move {
                    let read = read_gdk_clipboard(&display).await;
                    if let (Some(host), Some(session)) =
                        (weak_host.upgrade(), weak_session.upgrade())
                    {
                        if host.open_generation.get() == gen {
                            session.load_content(BigBangContent::from(read));
                        }
                    }
                });
            }
        });

        if session.window.is_active() {
            trigger();
            return;
        }
        session.window.connect_notify_local(Some("is-active"), {
            let trigger = Rc::clone(&trigger);
            move |win, _| {
                if win.is_active() {
                    trigger();
                }
            }
        });
        glib::timeout_add_local_once(Duration::from_millis(250), move || {
            trigger();
        });
    }

    pub fn open_with_text(self: &Rc<Self>, anchor: (i32, i32, i32, i32), raw_text: String) {
        self.open_generation
            .set(self.open_generation.get().wrapping_add(1));
        let content = if raw_text.trim().is_empty() {
            BigBangContent::Empty(EmptyReason::Empty)
        } else {
            BigBangContent::Text(raw_text)
        };
        self.open_with_content(anchor, content);
    }

    fn open_with_content(
        self: &Rc<Self>,
        anchor: (i32, i32, i32, i32),
        content: BigBangContent,
    ) -> Rc<BigBangSession> {
        self.close_active_window();

        let window = Window::builder()
            .application(&self.app)
            .title(i18n::t("wt.bigbang.title"))
            .decorated(false)
            .resizable(false)
            .default_width(SIZE.0)
            .default_height(SIZE.1)
            .build();
        self.placement
            .attach(&window, NAMESPACE, anchor, SIZE, gd::PopupStyle::BelowFirst);

        let card = GtkBox::new(Orientation::Vertical, 10);
        displays::style_card(&card);

        // 顶栏：标题 + 词/句切换分段控件 + 关闭按钮
        let top = GtkBox::new(Orientation::Horizontal, 8);
        let title_box = GtkBox::new(Orientation::Horizontal, 6);
        title_box.set_hexpand(true);
        title_box.append(&icons::widget(Icon::BigBang, 15));
        let title = Label::new(Some(&i18n::t("wt.bigbang.title")));
        title.add_css_class("bg-heading");
        title_box.append(&title);
        top.append(&title_box);

        let seg = GtkBox::new(Orientation::Horizontal, 2);
        seg.add_css_class("bg-segmented");
        let words_btn = Button::with_label(&i18n::t("wt.bigbang.mode_words"));
        words_btn.add_css_class("is-active");
        let sents_btn = Button::with_label(&i18n::t("wt.bigbang.mode_sentences"));
        seg.append(&words_btn);
        seg.append(&sents_btn);
        top.append(&seg);

        let close_btn = icons::icon_button(
            Icon::Close,
            14,
            &i18n::t("wt.toast.close_tooltip"),
            "bg-btn-ghost",
        );
        close_btn.add_css_class("bg-btn-icon");
        let weak_close = Rc::downgrade(self);
        close_btn.connect_clicked(move |_| {
            if let Some(h) = weak_close.upgrade() {
                h.close();
            }
        });
        top.append(&close_btn);
        card.append(&top);

        // 中部自适应流式词块区
        let tokens_box = WrapBox::new(TOKEN_COL_GAP, TOKEN_ROW_GAP);
        tokens_box.set_hexpand(true);
        tokens_box.set_halign(Align::Fill);
        tokens_box.set_valign(Align::Start);
        tokens_box.add_css_class("bg-token-flow");

        let scroller = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .min_content_height(188)
            .build();
        scroller.add_css_class("bg-token-scroll");
        scroller.set_child(Some(&tokens_box));
        card.append(&scroller);

        // 预览与微调输入框
        let preview = Entry::new();
        preview.add_css_class("bg-entry");
        preview.set_placeholder_text(Some(&i18n::t("wt.bigbang.preview_placeholder")));
        card.append(&preview);

        // 快捷 AI 动作行（翻译 / 解释 / 总结 / 润色）
        let ai_row = GtkBox::new(Orientation::Horizontal, 6);
        let feedback = Label::new(None);
        feedback.add_css_class("bg-secondary");
        feedback.set_hexpand(true);
        feedback.set_halign(Align::End);

        let mut ai_specs = Vec::with_capacity(4);
        let mut ai_buttons = Vec::with_capacity(4);
        for (icon, label) in [
            (Icon::Translate, i18n::t("wt.bigbang.action_translate")),
            (Icon::Explain, i18n::t("wt.bigbang.action_explain")),
            (Icon::Summarize, i18n::t("wt.bigbang.action_summarize")),
            (Icon::Polish, i18n::t("wt.bigbang.action_polish")),
        ] {
            let btn = icons::pill_button(icon, &label, "bg-chip");
            ai_row.append(&btn);
            ai_buttons.push(btn.clone());
            ai_specs.push((btn, label));
        }
        ai_row.append(&feedback);
        card.append(&ai_row);

        // 底部动作栏：次按钮（全选 / 清空 / 复制） + 唯一主按钮（问 Agent）
        let footer = GtkBox::new(Orientation::Horizontal, 8);
        let select_all_btn = Button::with_label(&i18n::t("wt.bigbang.select_all"));
        select_all_btn.add_css_class("bg-btn-ghost");
        let clear_btn = Button::with_label(&i18n::t("wt.bigbang.clear"));
        clear_btn.add_css_class("bg-btn-ghost");
        let copy_btn =
            icons::pill_button(Icon::Copy, &i18n::t("wt.bigbang.copy"), "bg-btn-secondary");
        let ask_btn = icons::pill_button(
            Icon::AskAgent,
            &i18n::t("wt.bigbang.ask_agent"),
            "bg-btn-primary",
        );

        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        footer.append(&select_all_btn);
        footer.append(&clear_btn);
        footer.append(&spacer);
        footer.append(&copy_btn);
        footer.append(&ask_btn);
        card.append(&footer);

        let session = Rc::new(BigBangSession {
            window: window.clone(),
            scroller: scroller.clone(),
            tokens_box,
            words_btn: words_btn.clone(),
            sents_btn: sents_btn.clone(),
            preview: preview.clone(),
            feedback,
            select_all_btn: select_all_btn.clone(),
            clear_btn: clear_btn.clone(),
            copy_btn: copy_btn.clone(),
            ask_btn: ask_btn.clone(),
            ai_buttons,
            buttons: RefCell::new(Vec::new()),
            state: RefCell::new(SessionState {
                mode: SegmentMode::Words,
                source_text: String::new(),
                empty_reason: EmptyReason::Empty,
                tokens: Vec::new(),
                selected: Vec::new(),
                last_clicked: None,
            }),
            drag: RefCell::new(None),
            auto_scroll: RefCell::new(None),
            syncing_preview: Cell::new(false),
            host: Rc::downgrade(self),
            on_send_to_prompt: Rc::clone(&self.on_send_to_prompt),
        });

        words_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.set_mode(SegmentMode::Words);
                }
            }
        });
        sents_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.set_mode(SegmentMode::Sentences);
                }
            }
        });
        select_all_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.select_all();
                }
            }
        });
        clear_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.clear_selection();
                }
            }
        });
        copy_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.copy_preview();
                }
            }
        });
        ask_btn.connect_clicked({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.send_preview(None);
                }
            }
        });
        preview.connect_activate({
            let weak = Rc::downgrade(&session);
            move |_| {
                if let Some(s) = weak.upgrade() {
                    s.send_preview(None);
                }
            }
        });
        for (btn, label) in ai_specs {
            let weak = Rc::downgrade(&session);
            btn.connect_clicked(move |_| {
                if let Some(s) = weak.upgrade() {
                    s.send_preview(Some(&label));
                }
            });
        }
        preview.connect_changed({
            let weak = Rc::downgrade(&session);
            move |e| {
                if let Some(s) = weak.upgrade() {
                    if s.syncing_preview.get() {
                        return;
                    }
                    let st = s.state.borrow();
                    let has_tokens = !st.tokens.is_empty();
                    let any_selected = st.selected.iter().any(|&v| v);
                    drop(st);
                    s.sync_action_sensitivity(e.text().as_str(), has_tokens, any_selected);
                }
            }
        });

        // 鼠标左键点选 + 按住滑动连续多选/反选 + 边缘自动滚屏
        let drag = GestureDrag::new();
        drag.set_button(1);
        drag.set_propagation_phase(PropagationPhase::Capture);
        drag.connect_drag_begin({
            let weak = Rc::downgrade(&session);
            move |gesture, start_x, start_y| {
                let Some(s) = weak.upgrade() else {
                    return;
                };
                let shift = gesture
                    .current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK);
                if s.begin_drag(start_x, start_y, shift) {
                    gesture.set_state(EventSequenceState::Claimed);
                } else {
                    gesture.set_state(EventSequenceState::Denied);
                }
            }
        });
        drag.connect_drag_update({
            let weak = Rc::downgrade(&session);
            move |_, offset_x, offset_y| {
                if let Some(s) = weak.upgrade() {
                    s.update_drag_offset(offset_x, offset_y);
                }
            }
        });
        drag.connect_drag_end({
            let weak = Rc::downgrade(&session);
            move |_, offset_x, offset_y| {
                if let Some(s) = weak.upgrade() {
                    s.update_drag_offset(offset_x, offset_y);
                    s.finish_drag();
                }
            }
        });
        drag.connect_cancel({
            let weak = Rc::downgrade(&session);
            move |_, _| {
                if let Some(s) = weak.upgrade() {
                    s.finish_drag();
                }
            }
        });
        scroller.add_controller(drag);

        // 全局快捷键：Esc 关闭 / Ctrl+A 全选词块 / Ctrl+C 复制
        let key = EventControllerKey::new();
        key.set_propagation_phase(PropagationPhase::Capture);
        key.connect_key_pressed({
            let weak_host = Rc::downgrade(self);
            let weak_session = Rc::downgrade(&session);
            move |_, keyval, _, mods| {
                let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
                match keyval {
                    gdk::Key::Escape => {
                        if let Some(h) = weak_host.upgrade() {
                            h.close();
                        }
                        glib::Propagation::Stop
                    }
                    gdk::Key::a | gdk::Key::A if ctrl => {
                        let Some(s) = weak_session.upgrade() else {
                            return glib::Propagation::Proceed;
                        };
                        if s.preview.has_focus() {
                            return glib::Propagation::Proceed;
                        }
                        s.select_all();
                        glib::Propagation::Stop
                    }
                    gdk::Key::c | gdk::Key::C if ctrl => {
                        let Some(s) = weak_session.upgrade() else {
                            return glib::Propagation::Proceed;
                        };
                        if s.preview.has_focus() && s.preview.selection_bounds().is_some() {
                            return glib::Propagation::Proceed;
                        }
                        s.copy_preview();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            }
        });
        window.add_controller(key);

        session.load_content(content);
        window.set_child(Some(&card));
        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |win| {
            if let Some(host) = weak_close.upgrade() {
                let matches = host
                    .active_session
                    .borrow()
                    .as_ref()
                    .is_some_and(|s| s.window == *win);
                if matches {
                    host.close();
                }
            }
            glib::Propagation::Stop
        });

        self.active_session.replace(Some(Rc::clone(&session)));
        window.present();
        // 避免打开瞬间顶栏「分词」分段按钮默认带出绿色焦点环；键盘 Tab 导航时仍自动显示 :focus-visible。
        GtkWindowExt::set_focus(&window, None::<&gtk4::Widget>);
        window.set_focus_visible(false);
        (self.on_activity_changed)();
        session
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_all_roundtrips_punctuation_and_line_breaks() {
        let source = "今天下午三点开会，测试桌面助手。\n  Wayland 123";
        let tokens = segment_word_tokens(source);
        let all_on = vec![true; tokens.len()];
        assert_eq!(join_selected_tokens(&tokens, &all_on, source), source);

        let mut subset = vec![false; tokens.len()];
        subset[1] = true;
        subset[2] = true;
        assert_eq!(join_selected_tokens(&tokens, &subset, source), "下午三点");
        assert_eq!(
            join_selected_tokens(&tokens, &vec![false; tokens.len()], source),
            ""
        );
    }

    #[test]
    fn toggle_range_selects_both_directions_and_clamps() {
        let mut selection = [false; 5];
        toggle_range(&mut selection, 1, 3, true);
        assert_eq!(selection, [false, true, true, true, false]);
        toggle_range(&mut selection, 4, 2, false);
        assert_eq!(selection, [false, true, false, false, false]);
        toggle_range(&mut selection, 3, 99, true);
        assert_eq!(selection, [false, true, false, true, true]);
        toggle_range(&mut [], 0, 1, true);
    }

    fn sample_two_row_rects() -> Vec<TokenRect> {
        vec![
            TokenRect {
                x: 0.0,
                y: 0.0,
                width: 60.0,
                height: 32.0,
            },
            TokenRect {
                x: 64.0,
                y: 0.0,
                width: 24.0,
                height: 32.0,
            },
            TokenRect {
                x: 92.0,
                y: 0.0,
                width: 70.0,
                height: 32.0,
            },
            TokenRect {
                x: 0.0,
                y: 38.0,
                width: 80.0,
                height: 32.0,
            },
            TokenRect {
                x: 84.0,
                y: 38.0,
                width: 64.0,
                height: 32.0,
            },
        ]
    }

    #[test]
    fn hit_test_direct_and_sweep_handle_gaps_and_margins() {
        let rects = sample_two_row_rects();
        assert_eq!(hit_test_direct(&rects, 10.0, 10.0), Some(0));
        assert_eq!(hit_test_direct(&rects, 62.0, 10.0), None);
        assert_eq!(hit_test_direct(&rects, 250.0, 50.0), None);

        assert_eq!(hit_test_sweep(&rects, 300.0, 12.0), Some(2));
        assert_eq!(hit_test_sweep(&rects, 300.0, 50.0), Some(4));
        assert_eq!(hit_test_sweep(&rects, -10.0, 50.0), Some(3));
        assert_eq!(hit_test_sweep(&rects, 40.0, -15.0), Some(0));
        assert_eq!(hit_test_sweep(&rects, 40.0, 180.0), Some(4));
    }

    #[test]
    fn drag_selection_sweeps_backtracks_and_deselects() {
        let initial = [true, false, false, false, true];
        let drag = DragSelection::begin(&initial, 1, 1, true, 0.0, 0.0);
        assert_eq!(drag.compute_selection(3), [true, true, true, true, true]);
        assert_eq!(drag.compute_selection(2), [true, true, true, false, true]);
        assert_eq!(drag.compute_selection(0), [true, true, false, false, true]);

        let all_on = [true, true, true, true, false];
        let deselect = DragSelection::begin(&all_on, 3, 3, false, 0.0, 0.0);
        assert_eq!(
            deselect.compute_selection(1),
            [true, false, false, false, false]
        );
        assert_eq!(
            deselect.compute_selection(2),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn auto_scroll_delta_triggers_only_near_top_and_bottom_edges() {
        assert_eq!(auto_scroll_delta(90.0, 188.0), 0.0);
        assert!(auto_scroll_delta(10.0, 188.0) < 0.0);
        assert!(auto_scroll_delta(178.0, 188.0) > 0.0);
        assert_eq!(auto_scroll_delta(10.0, 40.0), 0.0);
    }
}

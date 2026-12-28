//! 快捷提示词输入面板：左键短按或拖入文件时展开，Enter 发送，Shift+Enter 换行，Esc 收起。

use super::big_bang::{self, BigBangHost, ClipboardContent};
use super::drag;
use super::Actions;
#[cfg(test)]
use crate::backend_runtime::PromptOpenTarget;
use crate::backend_runtime::{resolve_prompt_open_target, PromptTarget, PromptTargetState};
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::backend::BackendId;
use gtk4::prelude::*;
use gtk4::{
    Align, Box, Button, EventControllerKey, Label, Orientation, PolicyType, PropagationPhase,
    ScrolledWindow, TextView, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

/// 合成器里认出面板这个 layer 的名字。
const NAMESPACE: &str = "bot-glance-prompt";

/// 面板窗口的逻辑尺寸；定位计算与窗口默认尺寸共用。
pub(super) const SIZE: (i32, i32) = (416, 232);

/// 面板与徽章之间留的空隙。
const GAP: i32 = 8;

/// 路径标签太宽时用省略号截住，面板宽度不被它撑开。
const CHIP_CHARS: i32 = 28;

/// 进程内记住的最近发送记录条数。
const HISTORY_LIMIT: usize = 20;

/// 面板输入区按下的键该做什么。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum KeyAction {
    Submit,
    Newline,
    Dismiss,
    HistoryPrev,
    HistoryNext,
    Ignore,
}

#[cfg(test)]
fn key_action(key: gtk4::gdk::Key, state: gtk4::gdk::ModifierType) -> KeyAction {
    key_action_for(key, state, false)
}

/// 组合输入（IME preedit）激活时一律返回 `Ignore`，把回车、上下选词与 Esc 交给输入法消费。
fn key_action_for(
    key: gtk4::gdk::Key,
    state: gtk4::gdk::ModifierType,
    composing: bool,
) -> KeyAction {
    if composing {
        return KeyAction::Ignore;
    }
    match key {
        gtk4::gdk::Key::Escape => KeyAction::Dismiss,
        gtk4::gdk::Key::Up => KeyAction::HistoryPrev,
        gtk4::gdk::Key::Down => KeyAction::HistoryNext,
        gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter => {
            if state.contains(gtk4::gdk::ModifierType::SHIFT_MASK) {
                KeyAction::Newline
            } else {
                KeyAction::Submit
            }
        }
        _ => KeyAction::Ignore,
    }
}

/// 相对任意锚点矩形 `(x, y, w, h)` 算面板左上角：优先放在锚点下方，放不下就翻到上方；
/// 水平居中并钳制在屏幕内。
pub(super) fn place_rect(
    anchor: (i32, i32, i32, i32),
    screen: (i32, i32),
    panel: (i32, i32),
) -> (i32, i32) {
    let max_x = (screen.0 - panel.0).max(0);
    let x = (anchor.0 + anchor.2 / 2 - panel.0 / 2).clamp(0, max_x);
    let below = anchor.1 + anchor.3 + GAP;
    let above = anchor.1 - GAP - panel.1;
    let y = if below + panel.1 <= screen.1 {
        below
    } else if above >= 0 {
        above
    } else {
        below
    };
    let max_y = (screen.1 - panel.1).max(0);
    (x, y.clamp(0, max_y))
}

/// 相对悬浮徽章算面板左上角（徽章是正方形锚点）。
#[cfg(test)]
pub(super) fn place(
    badge: (i32, i32),
    badge_size: i32,
    screen: (i32, i32),
    panel: (i32, i32),
) -> (i32, i32) {
    place_rect((badge.0, badge.1, badge_size, badge_size), screen, panel)
}

/// 主显示器逻辑尺寸；面板定位在无合成器额外信息时用。
pub(super) fn display_screen_size() -> (i32, i32) {
    gtk4::gdk::Display::default()
        .and_then(|display| {
            display
                .monitors()
                .item(0)
                .and_downcast::<gtk4::gdk::Monitor>()
        })
        .map(|monitor| monitor.geometry())
        .map_or((0, 0), |geometry| (geometry.width(), geometry.height()))
}

/// 共享快捷输入面板宿主：徽章与桌宠共用同一套面板生命周期、定位与大爆炸接线。
pub(crate) struct PromptHost {
    application: gtk4::Application,
    actions: Actions,
    panel: RefCell<Option<Rc<PromptPanel>>>,
    big_bang: RefCell<Option<Rc<BigBangHost>>>,
    anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
}

impl PromptHost {
    pub(crate) fn new(
        application: &gtk4::Application,
        actions: Actions,
        anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
    ) -> Rc<Self> {
        Rc::new(Self {
            application: application.clone(),
            actions,
            panel: RefCell::new(None),
            big_bang: RefCell::new(None),
            anchor,
        })
    }

    fn panel(self: &Rc<Self>) -> Rc<PromptPanel> {
        if let Some(panel) = self.panel.borrow().as_ref() {
            return Rc::clone(panel);
        }
        let weak = Rc::downgrade(self);
        let open_big_bang: Rc<dyn Fn(Option<String>)> = Rc::new(move |text| {
            if let Some(host) = weak.upgrade() {
                match text {
                    Some(text) => host.open_big_bang(text),
                    None => host.open_big_bang_from_selection(),
                }
            }
        });
        let panel = PromptPanel::new(&self.application, self.actions.clone(), open_big_bang);
        *self.panel.borrow_mut() = Some(Rc::clone(&panel));
        panel
    }

    fn big_bang_host(self: &Rc<Self>) -> Rc<BigBangHost> {
        if let Some(host) = self.big_bang.borrow().as_ref() {
            return Rc::clone(host);
        }
        let weak = Rc::downgrade(self);
        let ask_agent: Rc<dyn Fn(String)> = Rc::new(move |text| {
            if let Some(host) = weak.upgrade() {
                host.show_with_text(&text);
            }
        });
        let host = BigBangHost::new(
            &self.application,
            self.actions.clone(),
            Rc::clone(&self.anchor),
            ask_agent,
        );
        *self.big_bang.borrow_mut() = Some(Rc::clone(&host));
        host
    }

    fn show_prompt(&self, panel: &PromptPanel) {
        let at = place_rect((self.anchor)(), display_screen_size(), SIZE);
        panel.show_at(at);
    }

    /// 展开/收起快捷输入面板（左键短按、`--toggle-prompt` 与菜单入口共用）。
    pub(crate) fn toggle(self: &Rc<Self>) {
        let panel = self.panel();
        if panel.is_visible() {
            panel.hide();
        } else {
            self.show_prompt(&panel);
        }
    }

    /// 拖入文件或从路径入口打开面板并附上文件路径。
    pub(crate) fn show_with_paths(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let panel = self.panel();
        panel.add_paths(paths);
        self.show_prompt(&panel);
    }

    /// 带入一段文本展开面板（拖入短文本、从大爆炸「问 Agent」回填共用）。
    pub(crate) fn show_with_text(self: &Rc<Self>, text: &str) {
        let panel = self.panel();
        panel.set_text(text);
        self.show_prompt(&panel);
    }

    /// 带着指定文本打开大爆炸弹窗。
    pub(crate) fn open_big_bang(self: &Rc<Self>, text: String) {
        let host = self.big_bang_host();
        host.open_with(&text);
    }

    /// 读取当前选区/剪贴板文本并打开大爆炸弹窗。
    pub(crate) fn open_big_bang_from_selection(self: &Rc<Self>) {
        let host = self.big_bang_host();
        host.open_from_selection();
    }

    /// 连接桥回执：快捷提示词已发出并建好会话。面板清空输入并收起。
    pub(crate) fn on_prompt_submitted(&self) {
        if let Some(panel) = self.panel.borrow().as_ref() {
            let panel = Rc::clone(panel);
            panel.succeeded();
        }
    }

    /// 连接桥回执：快捷提示词没发出去。保留输入并显示原因；面板收起时重新展开。
    pub(crate) fn on_prompt_failed(&self, reason: &str) {
        let Some(panel) = self.panel.borrow().as_ref().cloned() else {
            return;
        };
        panel.failed(reason);
        if !panel.is_visible() {
            self.show_prompt(&panel);
        }
    }

    #[cfg(test)]
    pub(super) fn panel_for_test(&self) -> Option<Rc<PromptPanel>> {
        self.panel.borrow().clone()
    }

    #[cfg(test)]
    pub(crate) fn paths_for_test(&self) -> Vec<PathBuf> {
        self.panel
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |panel| panel.paths.borrow().clone())
    }
}

/// 把新路径并进已有列表，重复的不要。
pub(super) fn add_unique_paths(
    existing: &mut Vec<PathBuf>,
    incoming: impl IntoIterator<Item = PathBuf>,
) {
    for path in incoming {
        if !existing.contains(&path) {
            existing.push(path);
        }
    }
}

/// 从列表里拿掉一条路径；没找到时原样不动。
pub(super) fn remove_one_path(existing: &mut Vec<PathBuf>, path: &Path) -> bool {
    if let Some(at) = existing.iter().position(|kept| kept == path) {
        existing.remove(at);
        true
    } else {
        false
    }
}

/// 上下文 One Step 动作胶囊。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StepAction {
    AnalyzeImage,
    ExtractText,
    Summarize,
    SummarizePoints,
    CodeReview,
    ExplainDetail,
    Translate,
    Explain,
    Polish,
}

impl StepAction {
    fn action_label(self) -> String {
        match self {
            Self::AnalyzeImage => i18n::t("wt.prompt.step_analyze_image"),
            Self::ExtractText => i18n::t("wt.prompt.step_extract_text"),
            Self::Summarize => i18n::t("wt.prompt.step_summarize"),
            Self::SummarizePoints => i18n::t("wt.prompt.step_summarize_points"),
            Self::CodeReview => i18n::t("wt.prompt.step_code_review"),
            Self::ExplainDetail => i18n::t("wt.prompt.step_explain_detail"),
            Self::Translate => i18n::t("wt.prompt.step_translate"),
            Self::Explain => i18n::t("wt.prompt.step_explain"),
            Self::Polish => i18n::t("wt.prompt.step_polish"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::AnalyzeImage => Icon::Image,
            Self::ExtractText => Icon::ExtractText,
            Self::Summarize | Self::SummarizePoints => Icon::Summarize,
            Self::CodeReview => Icon::Code,
            Self::Explain | Self::ExplainDetail => Icon::Explain,
            Self::Translate => Icon::Translate,
            Self::Polish => Icon::Polish,
        }
    }
}

const IMAGE_ACTIONS: [StepAction; 3] = [
    StepAction::AnalyzeImage,
    StepAction::ExtractText,
    StepAction::Summarize,
];
const FILE_ACTIONS: [StepAction; 4] = [
    StepAction::SummarizePoints,
    StepAction::CodeReview,
    StepAction::ExplainDetail,
    StepAction::Translate,
];
const TEXT_ACTIONS: [StepAction; 4] = [
    StepAction::Summarize,
    StepAction::Translate,
    StepAction::Explain,
    StepAction::Polish,
];

fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
}

/// 按当前附件决定 One Step 动作胶囊：图片、其他文件、纯文本各一组。
fn actions_for(paths: &[PathBuf]) -> &'static [StepAction] {
    if paths.iter().any(|path| is_image_path(path)) {
        &IMAGE_ACTIONS
    } else if !paths.is_empty() {
        &FILE_ACTIONS
    } else {
        &TEXT_ACTIONS
    }
}

/// 组合 One Step 直发指令：有草稿时发送「指令：\n文本」，没有草稿只发指令。
fn compose_step_prompt(action_label: &str, draft: &str) -> String {
    let draft = draft.trim();
    if draft.is_empty() {
        action_label.to_owned()
    } else {
        i18n::t_args(
            "wt.prompt.action_with_text",
            &[("action", action_label), ("text", draft)],
        )
    }
}

/// 展开的快捷提示词面板。它只弱引用自己，回调不会把面板攥住；悬浮窗持有它的强引用。
pub(super) struct PromptPanel {
    window: Window,
    weak: Weak<PromptPanel>,
    text_view: TextView,
    buffer: gtk4::TextBuffer,
    path_strip: ScrolledWindow,
    paths_box: Box,
    route_pill: Button,
    route_icon_box: Box,
    route_label: Label,
    route_chevron_box: Box,
    target_drawer_revealer: gtk4::Revealer,
    target_picker: Box,
    target_footer: Box,
    target_open: Cell<bool>,
    target_refreshing: Cell<bool>,
    target_state: RefCell<PromptTargetState>,
    send: Button,
    /// 「新建对话」图标按钮；绑定 DS-Bot 时整颗隐藏。
    new_chat: Button,
    /// 「打开对应窗口」按钮；选中 Alma 或可用 DSH 主窗口时显示。
    open_main: Button,
    /// 发送中/发送失败的提示；空字符串时隐藏。
    status: Label,
    /// 上下文 One Step 动作胶囊条。
    one_step_box: Box,
    /// 打开大爆炸：`Some` 带入当前草稿，`None` 读取剪贴板/选区。
    open_big_bang: Rc<dyn Fn(Option<String>)>,
    /// 已经发出、还在等连接桥回答：这期间不重复提交，也不清空输入。
    pending: Cell<bool>,
    /// 中文/日文等输入法处于 preedit 组词态：为真时放行 Enter/Up/Down/Esc 给 GtkIMContext。
    composing: Cell<bool>,
    /// 面板开关代际号：关闭或重新打开后递增，取消此前未落地的异步选区直发回调。
    open_gen: Cell<u64>,
    paths: RefCell<Vec<PathBuf>>,
    /// 本面板经剪贴板创建的 0600 临时 PNG，在移除附件或销毁时清理。
    temp_images: RefCell<Vec<PathBuf>>,
    history: RefCell<Vec<String>>,
    history_index: Cell<Option<usize>>,
    syncing: Cell<bool>,
    actions: Actions,
}

impl PromptPanel {
    pub(super) fn new(
        application: &gtk4::Application,
        actions: Actions,
        open_big_bang: Rc<dyn Fn(Option<String>)>,
    ) -> Rc<Self> {
        crate::style::install_shared();
        let window = Window::new();
        window.set_title(Some(&i18n::t("wt.prompt.window_title")));
        window.set_default_size(SIZE.0, SIZE.1);
        window.set_decorated(false);
        window.set_resizable(false);
        // 窗口层透明，内容卡片采用统一实心高对比表面令牌（src/style.rs）。不施加毛玻璃。
        window.add_css_class("dsh-prompt-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        let card = Box::new(Orientation::Vertical, 10);
        card.add_css_class("dsh-prompt-card");

        let paths_box = Box::new(Orientation::Horizontal, 6);
        let path_strip = ScrolledWindow::new();
        path_strip.add_css_class("dsh-prompt-paths");
        path_strip.set_policy(PolicyType::Automatic, PolicyType::Never);
        path_strip.set_propagate_natural_height(true);
        path_strip.set_propagate_natural_width(false);
        path_strip.set_hexpand(true);
        path_strip.set_child(Some(&paths_box));
        path_strip.set_visible(false);

        let route_pill = Button::new();
        route_pill.add_css_class("dsh-route-pill");
        route_pill.set_valign(Align::Center);
        route_pill.set_tooltip_text(Some(&i18n::t("wt.prompt.target_pick_tooltip")));
        route_pill.update_property(&[gtk4::accessible::Property::Label(&i18n::t(
            "wt.prompt.target_pick_tooltip",
        ))]);
        let route_content = Box::new(Orientation::Horizontal, 5);
        route_content.set_valign(Align::Center);
        let route_icon_box = Box::new(Orientation::Horizontal, 0);
        route_icon_box.set_valign(Align::Center);
        route_icon_box.append(&icons::widget(Icon::Session, 13));
        let route_label = Label::new(Some(&i18n::t("wt.prompt.route_dsh_session")));
        let route_chevron_box = Box::new(Orientation::Horizontal, 0);
        route_chevron_box.set_valign(Align::Center);
        route_chevron_box.append(&icons::widget(Icon::ChevronDown, 10));
        route_content.append(&route_icon_box);
        route_content.append(&route_label);
        route_content.append(&route_chevron_box);
        route_pill.set_child(Some(&route_content));

        // 面板内悬浮 Bot 切换下拉菜单（GtkOverlay + GtkRevealer）：
        // 避免 Wayland layer-shell 下 GtkPopover 抢走 is-active 焦点导致整张面板瞬间收起。
        // 列表区限高可滚、底部「管理后端与插件…」固定常显，避免多 Bot 时裁掉操作项。
        let target_picker = Box::new(Orientation::Vertical, 2);
        let target_scroller = ScrolledWindow::new();
        target_scroller.set_policy(PolicyType::Never, PolicyType::Automatic);
        target_scroller.set_propagate_natural_height(true);
        target_scroller.set_max_content_height(122);
        target_scroller.set_child(Some(&target_picker));

        let target_footer = Box::new(Orientation::Vertical, 0);
        let footer_divider = Box::new(Orientation::Horizontal, 0);
        footer_divider.add_css_class("dsh-target-divider");
        target_footer.append(&footer_divider);
        let manage_row = Box::new(Orientation::Horizontal, 8);
        manage_row.set_valign(Align::Center);
        manage_row.append(&icons::widget(Icon::Settings, 13));
        let manage_label = Label::new(Some(&i18n::t("wt.prompt.target_manage_backends")));
        manage_label.set_xalign(0.0);
        manage_label.set_hexpand(true);
        manage_row.append(&manage_label);
        let manage_backends = Button::new();
        manage_backends.add_css_class("dsh-target-footer");
        manage_backends.set_halign(Align::Fill);
        manage_backends.set_child(Some(&manage_row));
        target_footer.append(&manage_backends);

        let target_menu = Box::new(Orientation::Vertical, 0);
        target_menu.add_css_class("dsh-target-menu");
        target_menu.set_size_request(252, -1);
        target_menu.append(&target_scroller);
        target_menu.append(&target_footer);

        let target_drawer_revealer = gtk4::Revealer::new();
        target_drawer_revealer.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
        target_drawer_revealer.set_transition_duration(140);
        target_drawer_revealer.set_reveal_child(false);
        target_drawer_revealer.set_visible(false);
        target_drawer_revealer.set_halign(Align::Start);
        target_drawer_revealer.set_valign(Align::Start);
        target_drawer_revealer.set_child(Some(&target_menu));
        target_drawer_revealer.connect_child_revealed_notify(|revealer| {
            if !revealer.is_child_revealed() && !revealer.reveals_child() {
                revealer.set_visible(false);
            }
        });

        let big_bang = icons::icon_button(
            Icon::BigBang,
            16,
            &i18n::t("wt.prompt.big_bang"),
            "dsh-btn-icon",
        );
        big_bang.set_valign(Align::Center);

        let close = icons::icon_button(
            Icon::Close,
            15,
            &i18n::t("wt.prompt.close_tooltip"),
            "dsh-btn-icon",
        );
        close.set_valign(Align::Center);

        let text_view = TextView::new();
        text_view.add_css_class("dsh-prompt-input");
        text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        text_view.set_accepts_tab(false);
        let buffer = text_view.buffer();
        let text_scroller = ScrolledWindow::new();
        text_scroller.add_css_class("dsh-prompt-text");
        text_scroller.set_policy(PolicyType::Never, PolicyType::Automatic);
        text_scroller.set_min_content_height(72);
        text_scroller.set_vexpand(true);
        text_scroller.set_child(Some(&text_view));

        let one_step_box = Box::new(Orientation::Horizontal, 6);
        one_step_box.set_halign(Align::Start);
        one_step_box.set_valign(Align::Center);

        let status = Label::new(None);
        status.add_css_class("dsh-prompt-status");
        status.set_xalign(0.0);
        status.set_wrap(true);
        status.set_visible(false);

        let clipboard = icons::icon_button(
            Icon::Clipboard,
            16,
            &i18n::t("wt.prompt.read_clipboard"),
            "dsh-btn-icon",
        );
        clipboard.set_halign(Align::Start);
        let new_chat = icons::icon_button(
            Icon::NewChat,
            16,
            &i18n::t("wt.prompt.new_chat"),
            "dsh-btn-icon",
        );
        new_chat.set_halign(Align::Start);
        // 绑定 DS-Bot 时会话全由它管理，不再提供「新建对话」。
        new_chat.set_visible(!(actions.ds_bot_bound)());
        let open = icons::icon_button(
            Icon::OpenWindow,
            16,
            &i18n::t("wt.prompt.open_in_main"),
            "dsh-btn-icon",
        );
        open.set_halign(Align::Start);
        open.set_visible(false);
        let send = icons::icon_button(
            Icon::Send,
            16,
            &i18n::t("wt.prompt.send"),
            "dsh-btn-primary",
        );
        send.add_css_class("dsh-btn-circle");
        send.set_halign(Align::End);
        send.set_sensitive(false);
        let actions_row = Box::new(Orientation::Horizontal, 4);
        let actions_spacer = Box::new(Orientation::Horizontal, 0);
        actions_spacer.set_hexpand(true);
        actions_row.append(&clipboard);
        actions_row.append(&new_chat);
        actions_row.append(&open);
        actions_row.append(&actions_spacer);
        actions_row.append(&send);

        let header = Box::new(Orientation::Horizontal, 4);
        header.append(&route_pill);
        let spacer = Box::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        header.append(&spacer);
        header.append(&big_bang);
        header.append(&close);

        let body = Box::new(Orientation::Vertical, 10);
        body.set_vexpand(true);
        // 附件路径条独占一整行，避免在头排里被压扁。
        body.append(&path_strip);
        body.append(&text_scroller);
        body.append(&one_step_box);
        body.append(&status);
        body.append(&actions_row);

        let body_overlay = gtk4::Overlay::new();
        body_overlay.set_vexpand(true);
        body_overlay.set_child(Some(&body));
        body_overlay.add_overlay(&target_drawer_revealer);

        card.append(&header);
        card.append(&body_overlay);
        window.set_child(Some(&card));
        application.add_window(&window);

        Rc::new_cyclic(|weak: &Weak<PromptPanel>| {
            {
                let weak = weak.clone();
                text_view.connect_preedit_changed(move |_, preedit| {
                    if let Some(panel) = weak.upgrade() {
                        panel.composing.set(!preedit.is_empty());
                    }
                });
            }
            {
                let weak = weak.clone();
                buffer.connect_changed(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        if !panel.syncing.get() {
                            panel.history_index.set(None);
                        }
                        panel.refresh_send();
                    }
                });
            }
            // 输入框按键保持 Capture 阶段，防止非组词 Enter 先被 GtkTextView 吞成换行；
            // 同时结合 preedit_changed 组合态标志与 Submit 分支单次 im_context_filter_keypress，
            // 确保各类中文 IME（含 preedit 恒空的输入法）选词回车绝不提前发送。
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                let weak = weak.clone();
                keys.connect_key_pressed(move |controller, key, _, state| {
                    let Some(panel) = weak.upgrade() else {
                        return glib::Propagation::Proceed;
                    };
                    match key_action_for(key, state, panel.composing.get()) {
                        KeyAction::Submit => {
                            if let Some(event) = controller.current_event() {
                                if panel.text_view.im_context_filter_keypress(&event) {
                                    return glib::Propagation::Stop;
                                }
                            }
                            panel.submit();
                            glib::Propagation::Stop
                        }
                        KeyAction::HistoryPrev => {
                            if panel.history_step(true) {
                                glib::Propagation::Stop
                            } else {
                                glib::Propagation::Proceed
                            }
                        }
                        KeyAction::HistoryNext => {
                            if panel.history_step(false) {
                                glib::Propagation::Stop
                            } else {
                                glib::Propagation::Proceed
                            }
                        }
                        _ => glib::Propagation::Proceed,
                    }
                });
                text_view.add_controller(keys);
            }
            // 窗口上的按键：非 IME 组词态下，优先用 Esc 收起展开中的 Bot 下拉菜单，再按一次 Esc 收起面板。
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                let weak = weak.clone();
                keys.connect_key_pressed(move |_, key, _, state| {
                    let Some(panel) = weak.upgrade() else {
                        return glib::Propagation::Proceed;
                    };
                    if key_action_for(key, state, panel.composing.get()) == KeyAction::Dismiss {
                        if panel.target_open.get() {
                            panel.close_target_picker();
                            panel.focus_input();
                        } else {
                            panel.hide();
                        }
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                });
                window.add_controller(keys);
            }
            {
                let weak = weak.clone();
                let click_body = gtk4::GestureClick::new();
                click_body.set_propagation_phase(PropagationPhase::Capture);
                click_body.connect_pressed(move |_, _, _, _| {
                    if let Some(panel) = weak.upgrade() {
                        if panel.target_open.get() {
                            panel.close_target_picker();
                        }
                    }
                });
                body.add_controller(click_body);
            }
            {
                let weak = weak.clone();
                let open_settings = Rc::clone(&actions.open_settings_backends);
                manage_backends.connect_clicked(move |_| {
                    open_settings();
                    if let Some(panel) = weak.upgrade() {
                        panel.hide();
                    }
                });
            }
            {
                let weak = weak.clone();
                route_pill.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.toggle_target_picker();
                    }
                });
            }
            {
                let weak = weak.clone();
                send.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.submit();
                    }
                });
            }
            {
                let weak = weak.clone();
                let new_chat_fn = Rc::clone(&actions.new_chat);
                // 手动新建：清除当前绑定会话，下一条快捷输入走新会话。
                new_chat.connect_clicked(move |_| {
                    new_chat_fn();
                    if let Some(panel) = weak.upgrade() {
                        panel.set_status(&i18n::t("wt.prompt.new_chat_done"), false);
                        panel.refresh_send();
                    }
                });
            }
            {
                let weak = weak.clone();
                open.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.open_selected_target();
                        panel.hide();
                    }
                });
            }
            {
                let weak = weak.clone();
                close.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.hide();
                    }
                });
            }
            {
                let weak = weak.clone();
                big_bang.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.open_big_bang_from_editor();
                    }
                });
            }
            {
                let weak = weak.clone();
                clipboard.connect_clicked(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.read_clipboard_into_editor();
                    }
                });
            }
            {
                drag::install_smart_drop(
                    &card,
                    {
                        let weak = weak.clone();
                        move |paths| {
                            if let Some(panel) = weak.upgrade() {
                                panel.add_paths(paths);
                                panel.focus_input();
                            }
                        }
                    },
                    {
                        let weak = weak.clone();
                        move |text| {
                            if let Some(panel) = weak.upgrade() {
                                panel.insert_text(&text);
                                panel.focus_input();
                            }
                        }
                    },
                );
            }
            // 映射完成后补一次焦点：合成器按 OnDemand 给出键盘时输入框直接可打。
            {
                let weak = weak.clone();
                window.connect_map(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.focus_input();
                    }
                });
            }
            // 点击面板外部会夺走键盘焦点：失焦即收起（与 Esc / 关闭按钮同一出口）。
            {
                let weak = weak.clone();
                window.connect_notify_local(Some("is-active"), move |window, _| {
                    if window.is_active() {
                        return;
                    }
                    if let Some(panel) = weak.upgrade() {
                        if panel.is_visible() {
                            panel.hide();
                        }
                    }
                });
            }
            Self {
                window,
                weak: weak.clone(),
                text_view,
                buffer,
                path_strip,
                paths_box,
                route_pill,
                route_icon_box,
                route_label,
                route_chevron_box,
                target_drawer_revealer,
                target_picker,
                target_footer,
                target_open: Cell::new(false),
                target_refreshing: Cell::new(false),
                target_state: RefCell::new(PromptTargetState::default()),
                send,
                new_chat,
                open_main: open,
                status,
                one_step_box,
                open_big_bang,
                pending: Cell::new(false),
                composing: Cell::new(false),
                open_gen: Cell::new(0),
                paths: RefCell::new(Vec::new()),
                temp_images: RefCell::new(Vec::new()),
                history: RefCell::new(Vec::new()),
                history_index: Cell::new(None),
                syncing: Cell::new(false),
                actions,
            }
        })
    }

    pub(super) fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// 展开到相对于悬浮徽章算好的位置，并把键盘焦点放到输入框。
    pub(super) fn show_at(&self, at: (i32, i32)) {
        self.open_gen.set(self.open_gen.get().wrapping_add(1));
        self.composing.set(false);
        self.close_target_picker();
        // 每次展开都按当前配置刷新：设置页热重载后无需重建面板，按钮状态立刻跟着变。
        self.refresh_route_chip();
        let bound = (self.actions.ds_bot_bound)();
        let hint = i18n::t("wt.prompt.new_chat_done");
        if bound && self.status.label().as_str() == hint.as_str() {
            self.set_status("", false);
        }
        if !self.target_state.borrow().is_empty() && self.target_state.borrow().bots.is_empty() {
            self.trigger_target_refresh();
        }
        self.history_index.set(None);
        self.refresh_one_step_actions();
        self.window.set_margin(Edge::Left, at.0);
        self.window.set_margin(Edge::Top, at.1);
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.window.present();
        self.focus_input();
    }

    /// 收起：复位输入法状态、取消未落地异步动作并恢复不抢键盘的模式。
    pub(super) fn hide(&self) {
        self.close_target_picker();
        self.open_gen.set(self.open_gen.get().wrapping_add(1));
        self.text_view.reset_im_context();
        self.composing.set(false);
        self.window.set_visible(false);
        self.window.set_keyboard_mode(KeyboardMode::None);
    }

    fn focus_input(&self) {
        gtk4::prelude::GtkWindowExt::set_focus(&self.window, Some(&self.text_view));
        self.text_view.grab_focus();
    }

    /// 拖入或粘贴来的路径都进同一个列表；重复的忽略。
    pub(super) fn add_paths(&self, incoming: Vec<PathBuf>) {
        {
            let mut paths = self.paths.borrow_mut();
            add_unique_paths(&mut paths, incoming);
        }
        self.rebuild_paths();
        self.refresh_send();
    }

    fn remove_path(&self, path: &Path) {
        {
            let mut paths = self.paths.borrow_mut();
            remove_one_path(&mut paths, path);
        }
        let mut temp_images = self.temp_images.borrow_mut();
        if let Some(pos) = temp_images.iter().position(|kept| kept == path) {
            let temp = temp_images.remove(pos);
            if let Err(error) = std::fs::remove_file(&temp) {
                log::debug!("cleanup temp clipboard image {}: {error}", temp.display());
            }
        }
        drop(temp_images);
        self.rebuild_paths();
        self.refresh_send();
    }

    fn rebuild_paths(&self) {
        while let Some(child) = self.paths_box.first_child() {
            self.paths_box.remove(&child);
        }
        let paths = self.paths.borrow().clone();
        for path in &paths {
            let display = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string());
            let chip_accessible =
                i18n::t_args("wt.prompt.path_chip", &[("path", display.as_str())]);
            let chip_content = Box::new(Orientation::Horizontal, 5);
            chip_content.set_valign(Align::Center);
            let kind_icon = if is_image_path(path) {
                Icon::Image
            } else {
                Icon::File
            };
            chip_content.append(&icons::widget(kind_icon, 13));
            let label = Label::new(Some(&display));
            label.set_max_width_chars(CHIP_CHARS);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            chip_content.append(&label);
            chip_content.append(&icons::widget(Icon::Close, 10));
            let chip = Button::new();
            chip.add_css_class("dsh-chip");
            chip.set_child(Some(&chip_content));
            chip.set_tooltip_text(Some(&path.display().to_string()));
            chip.update_property(&[gtk4::accessible::Property::Label(&chip_accessible)]);
            let clicked_path = path.clone();
            let weak = self.weak.clone();
            chip.connect_clicked(move |_| {
                if let Some(panel) = weak.upgrade() {
                    panel.remove_path(&clicked_path);
                }
            });
            self.paths_box.append(&chip);
        }
        self.path_strip.set_visible(!paths.is_empty());
        self.refresh_one_step_actions();
    }

    /// 重建上下文 One Step 动作胶囊条（图片 / 其他文件 / 纯文本）：保留清晰动作文字并配矢量图标。
    fn refresh_one_step_actions(&self) {
        while let Some(child) = self.one_step_box.first_child() {
            self.one_step_box.remove(&child);
        }
        let actions = actions_for(&self.paths.borrow());
        for action in actions.iter().copied() {
            let label = action.action_label();
            let button = icons::pill_button(action.icon(), &label, "dsh-chip-action");
            button.set_tooltip_text(Some(&label));
            let weak = self.weak.clone();
            button.connect_clicked(move |_| {
                if let Some(panel) = weak.upgrade() {
                    panel.run_step(action);
                }
            });
            self.one_step_box.append(&button);
        }
    }

    fn text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
    }

    fn set_text(&self, text: &str) {
        self.syncing.set(true);
        self.buffer.set_text(text);
        self.syncing.set(false);
        self.refresh_send();
    }

    fn insert_text(&self, text: &str) {
        self.syncing.set(true);
        let mut end = self.buffer.end_iter();
        self.buffer.insert(&mut end, text);
        self.syncing.set(false);
        self.history_index.set(None);
        self.refresh_send();
    }

    fn refresh_send(&self) {
        let enabled = !self.pending.get()
            && (!self.text().trim().is_empty() || !self.paths.borrow().is_empty());
        self.send.set_sensitive(enabled);
    }

    fn set_status(&self, text: &str, error: bool) {
        self.status.set_label(text);
        self.status.set_visible(!text.is_empty());
        if error {
            self.status.add_css_class("dsh-prompt-error");
        } else {
            self.status.remove_css_class("dsh-prompt-error");
        }
    }

    fn remember(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut history = self.history.borrow_mut();
        if history.last().map(String::as_str) != Some(trimmed) {
            history.push(trimmed.to_owned());
        }
        if history.len() > HISTORY_LIMIT {
            let excess = history.len() - HISTORY_LIMIT;
            history.drain(0..excess);
        }
        drop(history);
        self.history_index.set(None);
    }

    /// ↑/↓ 翻找历史；返回是否消费了这次按键。
    fn history_step(&self, older: bool) -> bool {
        let (index, text) = {
            let history = self.history.borrow();
            if history.is_empty() {
                return false;
            }
            let current = self.history_index.get();
            if current.is_none() && !self.text().trim().is_empty() {
                return false;
            }
            if older {
                let next = match current {
                    None => Some(0),
                    Some(index) if index + 1 < history.len() => Some(index + 1),
                    Some(index) => Some(index),
                };
                let position = next.unwrap_or(0);
                (next, history[history.len() - 1 - position].clone())
            } else {
                match current {
                    None => return false,
                    Some(0) => (None, String::new()),
                    Some(index) => {
                        let next = index - 1;
                        (Some(next), history[history.len() - 1 - next].clone())
                    }
                }
            }
        };
        self.set_text(&text);
        self.history_index.set(index);
        true
    }

    /// 提交：输入先留在面板里，等连接桥回执；成功由 [`Self::succeeded`] 清空并收起，
    /// 失败由 [`Self::failed`] 显示原因、保留输入。连接桥没有启动（命令通道还没建好）时同步报错。
    pub(super) fn submit(&self) {
        if self.pending.get() {
            return;
        }
        let text = self.text();
        let paths = self.paths.borrow().clone();
        if text.trim().is_empty() && paths.is_empty() {
            return;
        }
        let _ = self.submit_message(text, paths);
    }

    fn submit_message(&self, text: String, paths: Vec<PathBuf>) -> bool {
        if self.pending.get() || (text.trim().is_empty() && paths.is_empty()) {
            return false;
        }
        self.pending.set(true);
        self.refresh_send();
        self.set_status(&i18n::t("wt.prompt.sending"), false);
        let target = (self.actions.prompt_target_state)().selected;
        match (self.actions.submit_targeted_prompt)(text.clone(), paths, target) {
            Ok(()) => {
                self.remember(&text);
                true
            }
            Err(reason) => {
                self.failed(&reason);
                false
            }
        }
    }

    fn set_route_chevron(&self, open: bool) {
        while let Some(child) = self.route_chevron_box.first_child() {
            self.route_chevron_box.remove(&child);
        }
        let icon = if open {
            Icon::ChevronUp
        } else {
            Icon::ChevronDown
        };
        self.route_chevron_box.append(&icons::widget(icon, 10));
    }

    fn toggle_target_picker(&self) {
        if self.target_open.get() {
            self.close_target_picker();
            self.focus_input();
        } else {
            self.open_target_picker();
        }
    }

    fn open_target_picker(&self) {
        self.refresh_route_chip();
        self.refresh_target_picker();
        self.target_open.set(true);
        self.set_route_chevron(true);
        self.target_drawer_revealer.set_visible(true);
        self.target_drawer_revealer.set_reveal_child(true);
        if !self.target_state.borrow().is_empty() {
            self.trigger_target_refresh();
        }
    }

    fn close_target_picker(&self) {
        self.target_open.set(false);
        self.set_route_chevron(false);
        self.target_drawer_revealer.set_reveal_child(false);
        if !self.target_drawer_revealer.is_child_revealed() {
            self.target_drawer_revealer.set_visible(false);
        }
    }

    fn trigger_target_refresh(&self) {
        if self.target_refreshing.replace(true) {
            return;
        }
        let weak = self.weak.clone();
        let on_done: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(panel) = weak.upgrade() {
                panel.target_refreshing.set(false);
                panel.refresh_route_chip();
                if panel.target_open.get() {
                    panel.refresh_target_picker();
                }
            }
        });
        (self.actions.refresh_prompt_targets)(on_done);
    }

    /// 刷新芯片显示：空态提示、当前目标文案、图标、`is-bot` 语义类与「新建对话」显隐。
    fn refresh_route_chip(&self) {
        let state = (self.actions.prompt_target_state)();
        let bound = (self.actions.ds_bot_bound)();
        let is_bot = bound || state.is_bot_selected();
        let show_new_chat = if state.is_empty() {
            !bound
        } else {
            !bound && state.is_workspace_selected()
        };
        self.new_chat.set_visible(show_new_chat);
        while let Some(child) = self.route_icon_box.first_child() {
            self.route_icon_box.remove(&child);
        }
        let (label, tooltip, icon) = if state.is_empty() {
            (
                i18n::t("wt.prompt.target_empty_short"),
                i18n::t("wt.prompt.target_empty"),
                Icon::Bot,
            )
        } else {
            (
                state.selected_label(),
                i18n::t("wt.prompt.target_pick_tooltip"),
                if is_bot { Icon::Bot } else { Icon::Session },
            )
        };
        self.route_icon_box.append(&icons::widget(icon, 13));
        self.route_label.set_label(&label);
        self.route_pill.set_tooltip_text(Some(&tooltip));
        if is_bot {
            self.route_pill.add_css_class("is-bot");
        } else {
            self.route_pill.remove_css_class("is-bot");
        }
        *self.target_state.borrow_mut() = state;
        self.refresh_open_button();
    }

    /// 刷新「打开对应窗口」按钮的显隐与提示：按当前目标后端的 launcher 可用性判断。
    fn refresh_open_button(&self) {
        let state = (self.actions.prompt_target_state)();
        let target = resolve_prompt_open_target(&state, &*self.actions.backend_window_available);
        let tooltip = match target.as_ref().map(|target| target.backend) {
            Some(BackendId::Alma) => i18n::t("wt.prompt.open_in_alma"),
            Some(BackendId::Dsh) => i18n::t("wt.prompt.open_in_dsh"),
            None => i18n::t("wt.prompt.open_in_main"),
            Some(BackendId::Other(_)) => i18n::t("wt.prompt.open_in_main"),
        };
        self.open_main.set_visible(target.is_some());
        self.open_main.set_tooltip_text(Some(&tooltip));
        self.open_main
            .update_property(&[gtk4::accessible::Property::Label(&tooltip)]);
    }

    /// 点击「打开对应窗口」：按当前目标交给后端 launcher，而不假设窗口协议。
    fn open_selected_target(&self) {
        let state = (self.actions.prompt_target_state)();
        if let Some(target) =
            resolve_prompt_open_target(&state, &*self.actions.backend_window_available)
        {
            (self.actions.open_backend_window)(target);
        }
    }

    /// 重建点击芯片展开的悬浮 Bot 切换列表：空态给原因与直达入口，否则列出自动与全部 Bot。
    fn refresh_target_picker(&self) {
        let state = (self.actions.prompt_target_state)();
        *self.target_state.borrow_mut() = state.clone();
        while let Some(child) = self.target_picker.first_child() {
            self.target_picker.remove(&child);
        }
        if state.is_empty() {
            self.target_footer.set_visible(false);
            let empty_box = Box::new(Orientation::Vertical, 8);
            empty_box.add_css_class("dsh-target-empty");
            let message = Label::new(Some(&i18n::t("wt.prompt.target_empty")));
            message.add_css_class("dsh-popup-muted");
            message.set_xalign(0.0);
            message.set_wrap(true);
            message.set_max_width_chars(28);
            empty_box.append(&message);
            let open = Button::with_label(&i18n::t("wt.prompt.target_open_settings"));
            open.add_css_class("dsh-btn-primary");
            open.set_halign(Align::Start);
            let weak = self.weak.clone();
            let actions = self.actions.clone();
            open.connect_clicked(move |_| {
                (actions.open_settings_backends)();
                if let Some(panel) = weak.upgrade() {
                    panel.hide();
                }
            });
            empty_box.append(&open);
            self.target_picker.append(&empty_box);
            return;
        }
        let options = state.options();
        for (index, option) in options.into_iter().enumerate() {
            if index == 1 {
                let divider = Box::new(Orientation::Horizontal, 0);
                divider.add_css_class("dsh-target-divider");
                self.target_picker.append(&divider);
            }
            let selected = option.target == state.selected;
            let (icon, primary, badge) = match &option.target {
                PromptTarget::Auto => {
                    let hint = state.last_active.as_ref().map(|target| {
                        crate::backend_runtime::prompt_target_label(target, &state.bots)
                    });
                    (Icon::Sparkle, option.label.clone(), hint)
                }
                PromptTarget::Bot { backend, bot_id } => {
                    let is_ws = state.is_workspace_target(*backend, bot_id);
                    let name = state
                        .bots
                        .iter()
                        .find(|bot| {
                            bot.backend == *backend
                                && (bot.bot_id == *bot_id || bot.slug == *bot_id)
                        })
                        .map(|bot| bot.name.trim())
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| bot_id.clone());
                    (
                        if is_ws { Icon::Session } else { Icon::Bot },
                        name,
                        Some(crate::backend_runtime::backend_display_name(backend).to_owned()),
                    )
                }
            };
            let row = Box::new(Orientation::Horizontal, 8);
            row.set_valign(Align::Center);
            row.append(&icons::widget(icon, 14));
            let title = Label::new(Some(&primary));
            title.set_xalign(0.0);
            title.set_hexpand(true);
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row.append(&title);
            if let Some(tag) = badge {
                let badge_label = Label::new(Some(&tag));
                badge_label.add_css_class("dsh-target-badge");
                badge_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                badge_label.set_max_width_chars(14);
                row.append(&badge_label);
            }
            if selected {
                let check = icons::widget(Icon::Check, 13);
                check.add_css_class("dsh-target-check");
                row.append(&check);
            }
            let button = Button::new();
            button.add_css_class("dsh-target-row");
            if selected {
                button.add_css_class("is-selected");
            }
            button.set_halign(Align::Fill);
            button.set_child(Some(&row));
            let weak = self.weak.clone();
            let actions = self.actions.clone();
            let target = option.target.clone();
            button.connect_clicked(move |_| {
                (actions.select_prompt_target)(target.clone());
                if let Some(panel) = weak.upgrade() {
                    panel.close_target_picker();
                    panel.refresh_route_chip();
                    panel.focus_input();
                }
            });
            self.target_picker.append(&button);
        }
        if state.bots.is_empty() {
            let note = Label::new(Some(&if self.target_refreshing.get() {
                i18n::t("wt.settings.loading_bots")
            } else {
                i18n::t("wt.prompt.target_no_bots")
            }));
            note.add_css_class("dsh-popup-muted");
            note.add_css_class("dsh-target-note");
            note.set_xalign(0.0);
            note.set_wrap(true);
            self.target_picker.append(&note);
        }
        self.target_footer.set_visible(true);
    }

    /// 点击 One Step 动作胶囊：有草稿或附件时立刻组合清晰指令直发；
    /// 两者都为空时自动抓取当前选区/剪贴板内容直发，若面板已关闭或代际变化则放弃发送。
    fn run_step(&self, action: StepAction) {
        if self.pending.get() {
            return;
        }
        let label = action.action_label();
        let draft = self.text();
        let paths = self.paths.borrow().clone();
        if draft.trim().is_empty() && paths.is_empty() {
            let weak = self.weak.clone();
            let gen = self.open_gen.get();
            big_bang::read_selection(move |selected| {
                let Some(panel) = weak.upgrade() else {
                    return;
                };
                if !panel.is_visible() || panel.open_gen.get() != gen || panel.pending.get() {
                    return;
                }
                if selected.trim().is_empty() {
                    panel.set_status(&i18n::t("wt.bigbang.empty"), false);
                    panel.focus_input();
                    return;
                }
                let prompt = compose_step_prompt(&label, &selected);
                let _ = panel.submit_message(prompt, Vec::new());
            });
            return;
        }
        let prompt = compose_step_prompt(&label, &draft);
        let _ = self.submit_message(prompt, paths);
    }

    /// 头部大爆炸按钮：有草稿就带草稿过去，否则由宿主读取选区/剪贴板。
    fn open_big_bang_from_editor(&self) {
        let draft = self.text();
        let source = if draft.trim().is_empty() {
            None
        } else {
            Some(draft)
        };
        (self.open_big_bang)(source);
        self.hide();
    }

    /// 读系统剪贴板：优先图片落 0600 临时 PNG 附入路径条，其次文件列表，其次文本插入输入框。
    fn read_clipboard_into_editor(&self) {
        let weak = self.weak.clone();
        big_bang::read_clipboard(move |content| {
            let Some(panel) = weak.upgrade() else {
                return;
            };
            match content {
                Some(ClipboardContent::Image(path)) => {
                    panel.temp_images.borrow_mut().push(path.clone());
                    panel.add_paths(vec![path]);
                    panel.focus_input();
                }
                Some(ClipboardContent::Files(paths)) => {
                    panel.add_paths(paths);
                    panel.focus_input();
                }
                Some(ClipboardContent::Text(text)) => {
                    panel.insert_text(&text);
                    panel.focus_input();
                }
                None => panel.set_status(&i18n::t("wt.prompt.clipboard_empty"), false),
            }
        });
    }

    /// 连接桥回执提交成功：清空输入并收起面板。
    pub(super) fn succeeded(&self) {
        self.pending.set(false);
        self.syncing.set(true);
        self.buffer.set_text("");
        self.syncing.set(false);
        self.paths.borrow_mut().clear();
        self.rebuild_paths();
        self.history_index.set(None);
        self.set_status("", false);
        self.refresh_send();
        self.hide();
    }

    /// 连接桥回执提交失败：保留文字与路径，显示原因，重新可编辑/可发送。
    pub(super) fn failed(&self, reason: &str) {
        self.pending.set(false);
        self.set_status(reason, true);
        self.refresh_send();
    }

    /// 真机验收：直接放一段草稿进输入框。
    #[cfg(test)]
    pub(super) fn set_draft(&self, text: &str) {
        self.set_text(text);
    }

    #[cfg(test)]
    pub(super) fn draft(&self) -> String {
        self.text()
    }

    #[cfg(test)]
    pub(super) fn status_text(&self) -> String {
        self.status.label().to_string()
    }
}

impl Drop for PromptPanel {
    fn drop(&mut self) {
        for temp in self.temp_images.borrow_mut().drain(..) {
            if let Err(error) = std::fs::remove_file(&temp) {
                log::debug!("cleanup temp clipboard image {}: {error}", temp.display());
            }
        }
        // GTK 的顶层窗口表会攥住没销毁的窗口。
        self.window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        actions_for, add_unique_paths, compose_step_prompt, key_action, key_action_for, place,
        remove_one_path, KeyAction, PromptOpenTarget, PromptPanel, StepAction, SIZE,
    };
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    /// 绑定 DS-Bot 时会话由它管理：快捷面板不显示「新建对话」，解绑后回来，热切换立即生效。
    #[test]
    fn the_new_chat_button_hides_while_ds_bot_is_bound() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.PromptTest.Bound")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let bound = Rc::new(Cell::new(true));
            let actions = super::Actions {
                open_main: Rc::new(|| {}),
                reconnect: Rc::new(|| {}),
                submit_prompt: Rc::new(|_, _| Ok(())),
                new_chat: Rc::new(|| {}),
                ds_bot_bound: {
                    let bound = Rc::clone(&bound);
                    Rc::new(move || bound.get())
                },
                ..super::Actions::stub()
            };
            let panel = PromptPanel::new(&app, actions, Rc::new(|_| {}));
            assert!(!panel.new_chat.get_visible(), "bound hides new chat");
            panel.show_at((10, 10));
            assert!(!panel.new_chat.get_visible());
            assert!(panel.route_pill.has_css_class("is-bot"));
            bound.set(false);
            panel.show_at((10, 10));
            assert!(panel.new_chat.get_visible(), "unbound shows new chat");
            assert!(!panel.route_pill.has_css_class("is-bot"));
            bound.set(true);
            panel.show_at((10, 10));
            assert!(!panel.new_chat.get_visible(), "re-bound hides it again");
        });
    }

    /// 「打开对应窗口」跟随选中目标：Alma 直达其主窗口/私聊线程，DSH 要求主窗口可用。
    #[test]
    fn open_button_follows_selected_backend_and_opens_matching_window() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application(
                "org.botglance.App.PromptTest.OpenTargetGuard",
            ) else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            use crate::backend_runtime::{PromptTarget, PromptTargetState};
            use bot_glance_core::backend::{BackendId, BotProfile, BotRunState};
            let dsh_available = Rc::new(Cell::new(true));
            let bots = vec![
                BotProfile {
                    backend: BackendId::Alma,
                    bot_id: "alma".to_owned(),
                    name: "Alma".to_owned(),
                    slug: "alma".to_owned(),
                    avatar: None,
                    color: None,
                    state: BotRunState::Idle,
                    dm_thread_id: Some("thread-alma".to_owned()),
                    status: None,
                },
                BotProfile {
                    backend: BackendId::Dsh,
                    bot_id: "ruishu".to_owned(),
                    name: "瑞树".to_owned(),
                    slug: "ruishu".to_owned(),
                    avatar: None,
                    color: None,
                    state: BotRunState::Idle,
                    dm_thread_id: Some("sess-ruishu".to_owned()),
                    status: None,
                },
            ];
            let state = Rc::new(std::cell::RefCell::new(PromptTargetState {
                enabled_backends: vec![BackendId::Alma, BackendId::Dsh],
                bots,
                selected: PromptTarget::Bot {
                    backend: BackendId::Alma,
                    bot_id: "alma".to_owned(),
                },
                last_active: None,
                workspace_backends: vec![BackendId::Dsh],
                workspace_targets: vec![(BackendId::Dsh, "workspace".to_owned())],
            }));
            let opened_dsh = Rc::new(Cell::new(0u32));
            let opened_targets: Rc<std::cell::RefCell<Vec<PromptOpenTarget>>> =
                Rc::new(std::cell::RefCell::new(Vec::new()));
            let actions = super::Actions {
                dsh_main_available: {
                    let available = Rc::clone(&dsh_available);
                    Rc::new(move || available.get())
                },
                backend_window_available: {
                    let available = Rc::clone(&dsh_available);
                    Rc::new(move |backend| backend == BackendId::Alma || available.get())
                },
                prompt_target_state: {
                    let state = Rc::clone(&state);
                    Rc::new(move || state.borrow().clone())
                },
                open_main: {
                    let opened = Rc::clone(&opened_dsh);
                    Rc::new(move || opened.set(opened.get() + 1))
                },
                open_backend_window: {
                    let opened = Rc::clone(&opened_targets);
                    Rc::new(move |target| opened.borrow_mut().push(target))
                },
                ..super::Actions::stub()
            };
            let panel = PromptPanel::new(&app, actions, Rc::new(|_| {}));

            // 选中 Alma：即使 DSH 主窗口不可用，打开按钮仍可见并直达 Alma 线程。
            dsh_available.set(false);
            panel.show_at((10, 10));
            assert!(panel.open_main.get_visible());
            assert_eq!(
                panel.open_main.tooltip_text().as_deref(),
                Some(crate::i18n::t("wt.prompt.open_in_alma").as_str())
            );
            panel.open_main.emit_clicked();
            assert_eq!(opened_dsh.get(), 0);
            assert_eq!(
                opened_targets.borrow().as_slice(),
                [PromptOpenTarget::bot(
                    BackendId::Alma,
                    "alma",
                    Some("thread-alma".to_owned())
                )]
            );

            // 切换到 DSH Bot：按钮随 DSH 主窗口可用性显隐，点击走 DSH。
            state.borrow_mut().selected = PromptTarget::Bot {
                backend: BackendId::Dsh,
                bot_id: "ruishu".to_owned(),
            };
            panel.show_at((10, 10));
            assert!(!panel.open_main.get_visible());
            dsh_available.set(true);
            panel.show_at((10, 10));
            assert!(panel.open_main.get_visible());
            assert_eq!(
                panel.open_main.tooltip_text().as_deref(),
                Some(crate::i18n::t("wt.prompt.open_in_dsh").as_str())
            );
            panel.open_main.emit_clicked();
            assert_eq!(opened_dsh.get(), 0);
            assert_eq!(
                opened_targets.borrow()[1],
                PromptOpenTarget::bot(BackendId::Dsh, "ruishu", Some("sess-ruishu".to_owned()))
            );

            // 自动模式跟随最近活跃的 Alma Bot，不回退成 DSH。
            state.borrow_mut().selected = PromptTarget::Auto;
            state.borrow_mut().last_active = Some(PromptTarget::Bot {
                backend: BackendId::Alma,
                bot_id: "alma".to_owned(),
            });
            dsh_available.set(false);
            panel.show_at((10, 10));
            assert!(panel.open_main.get_visible());
            panel.open_main.emit_clicked();
            assert_eq!(
                opened_targets.borrow()[2],
                PromptOpenTarget::bot(BackendId::Alma, "alma", Some("thread-alma".to_owned()))
            );
        });
    }

    /// 点击目标芯片可在面板内展开悬浮 Bot 切换下拉菜单，点选后立即切换目标并更新「新建对话」显隐。
    #[test]
    fn clicking_route_pill_opens_dropdown_and_switches_bot_target() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.PromptTest.BotDropdown")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            use crate::backend_runtime::{PromptTarget, PromptTargetState};
            use bot_glance_core::backend::{BackendId, BotProfile, BotRunState};
            let selected = Rc::new(std::cell::RefCell::new(PromptTarget::Bot {
                backend: BackendId::Dsh,
                bot_id: "ruishu".to_owned(),
            }));
            let bots = vec![
                BotProfile {
                    backend: BackendId::Alma,
                    bot_id: "alma-main".to_owned(),
                    name: "Alma 助手".to_owned(),
                    slug: "alma".to_owned(),
                    avatar: None,
                    color: None,
                    state: BotRunState::Idle,
                    dm_thread_id: None,
                    status: None,
                },
                BotProfile {
                    backend: BackendId::Dsh,
                    bot_id: "ruishu".to_owned(),
                    name: "瑞树".to_owned(),
                    slug: "ruishu".to_owned(),
                    avatar: None,
                    color: None,
                    state: BotRunState::Idle,
                    dm_thread_id: None,
                    status: None,
                },
                BotProfile {
                    backend: BackendId::Dsh,
                    bot_id: "workspace".to_owned(),
                    name: "工作区".to_owned(),
                    slug: "workspace".to_owned(),
                    avatar: None,
                    color: None,
                    state: BotRunState::Idle,
                    dm_thread_id: None,
                    status: None,
                },
            ];
            let actions = super::Actions {
                prompt_target_state: {
                    let selected = Rc::clone(&selected);
                    let bots = bots.clone();
                    Rc::new(move || PromptTargetState {
                        enabled_backends: vec![BackendId::Alma, BackendId::Dsh],
                        bots: bots.clone(),
                        selected: selected.borrow().clone(),
                        last_active: None,
                        workspace_backends: vec![BackendId::Dsh],
                        workspace_targets: vec![(BackendId::Dsh, "workspace".to_owned())],
                    })
                },
                select_prompt_target: {
                    let selected = Rc::clone(&selected);
                    Rc::new(move |next| *selected.borrow_mut() = next)
                },
                ..super::Actions::stub()
            };
            let panel = PromptPanel::new(&app, actions, Rc::new(|_| {}));
            panel.show_at((10, 10));
            assert!(!panel.target_open.get());
            assert!(!panel.new_chat.get_visible(), "DS-Bot hides new chat");
            assert!(panel.route_pill.has_css_class("is-bot"));

            panel.route_pill.emit_clicked();
            assert!(panel.target_open.get(), "clicking pill opens dropdown");
            assert!(panel.target_drawer_revealer.reveals_child());

            // 列表中应包含 Auto + 3 个目标行（带分隔线与底部管理入口）。
            let mut buttons = Vec::new();
            let mut child = panel.target_picker.first_child();
            while let Some(widget) = child {
                let next = widget.next_sibling();
                if let Ok(button) = widget.downcast::<gtk4::Button>() {
                    buttons.push(button);
                }
                child = next;
            }
            // Auto + Alma + 瑞树 + 工作区 = 4 个目标按钮；底部管理入口固定在 target_footer。
            assert_eq!(buttons.len(), 4);
            assert!(panel.target_footer.get_visible());
            // 点选第 2 个按钮（Alma 助手）
            buttons[1].emit_clicked();
            assert_eq!(
                *selected.borrow(),
                PromptTarget::Bot {
                    backend: BackendId::Alma,
                    bot_id: "alma-main".to_owned(),
                }
            );
            assert!(!panel.target_open.get(), "picking target closes dropdown");
            assert!(!panel.new_chat.get_visible(), "Alma bot hides new chat");
            assert!(panel.route_pill.has_css_class("is-bot"));

            // 再点芯片切换到 DSH 工作区，验证「新建对话」出现。
            panel.route_pill.emit_clicked();
            let mut buttons = Vec::new();
            let mut child = panel.target_picker.first_child();
            while let Some(widget) = child {
                let next = widget.next_sibling();
                if let Ok(button) = widget.downcast::<gtk4::Button>() {
                    buttons.push(button);
                }
                child = next;
            }
            buttons[3].emit_clicked();
            assert!(panel.new_chat.get_visible(), "DSH workspace shows new chat");
            assert!(!panel.route_pill.has_css_class("is-bot"));
        });
    }

    #[test]
    fn enter_submits_shift_enter_breaks_the_line_and_escape_dismisses() {
        assert_eq!(
            key_action(gtk4::gdk::Key::Return, gtk4::gdk::ModifierType::empty()),
            KeyAction::Submit
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::KP_Enter, gtk4::gdk::ModifierType::empty()),
            KeyAction::Submit
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::Return, gtk4::gdk::ModifierType::SHIFT_MASK),
            KeyAction::Newline
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::Escape, gtk4::gdk::ModifierType::empty()),
            KeyAction::Dismiss
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::Up, gtk4::gdk::ModifierType::empty()),
            KeyAction::HistoryPrev
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::Down, gtk4::gdk::ModifierType::empty()),
            KeyAction::HistoryNext
        );
        assert_eq!(
            key_action(gtk4::gdk::Key::Tab, gtk4::gdk::ModifierType::empty()),
            KeyAction::Ignore
        );
    }

    #[test]
    fn composing_defers_return_arrows_and_escape_to_ime() {
        for key in [
            gtk4::gdk::Key::Return,
            gtk4::gdk::Key::KP_Enter,
            gtk4::gdk::Key::Up,
            gtk4::gdk::Key::Down,
            gtk4::gdk::Key::Escape,
        ] {
            assert_eq!(
                key_action_for(key, gtk4::gdk::ModifierType::empty(), true),
                KeyAction::Ignore,
                "IME preedit active must not intercept {key:?}"
            );
        }
        assert_eq!(
            key_action_for(
                gtk4::gdk::Key::Return,
                gtk4::gdk::ModifierType::empty(),
                false
            ),
            KeyAction::Submit
        );
    }

    /// 面板优先在徽章下方；底下放不下就翻到上方，左右不越出屏幕。
    #[test]
    fn the_panel_opens_below_the_badge_and_flips_above_when_there_is_no_room() {
        let panel = SIZE;
        assert_eq!(place((500, 300), 52, (1000, 800), panel), (318, 360));
        assert_eq!(place((500, 700), 52, (1000, 800), panel), (318, 460));
        // 水平居中会被屏幕边缘钳住。
        assert_eq!(place((10, 300), 52, (1000, 800), panel), (0, 360));
        assert_eq!(place((900, 300), 52, (1000, 800), panel), (584, 360));
        // 屏幕比面板还小：钳到左上角，不出现负数。
        assert_eq!(place((0, 0), 52, (100, 100), panel), (0, 0));
    }

    #[test]
    fn dropped_paths_are_deduplicated_and_removable() {
        let mut paths = vec![PathBuf::from("/tmp/a")];
        add_unique_paths(
            &mut paths,
            [PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")],
        );
        assert_eq!(paths, [PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]);
        assert!(remove_one_path(&mut paths, Path::new("/tmp/a")));
        assert_eq!(paths, [PathBuf::from("/tmp/b")]);
        assert!(!remove_one_path(&mut paths, Path::new("/tmp/missing")));
        assert_eq!(paths, [PathBuf::from("/tmp/b")]);
    }

    #[test]
    fn one_step_actions_follow_the_attachment_kind() {
        let image = vec![PathBuf::from("/tmp/shot.PNG")];
        assert_eq!(
            actions_for(&image),
            &[
                StepAction::AnalyzeImage,
                StepAction::ExtractText,
                StepAction::Summarize
            ]
        );
        let file = vec![PathBuf::from("/tmp/main.rs")];
        assert_eq!(
            actions_for(&file),
            &[
                StepAction::SummarizePoints,
                StepAction::CodeReview,
                StepAction::ExplainDetail,
                StepAction::Translate
            ]
        );
        assert_eq!(
            actions_for(&[]),
            &[
                StepAction::Summarize,
                StepAction::Translate,
                StepAction::Explain,
                StepAction::Polish
            ]
        );
        // 图片与普通文件混在一起时按图片动作。
        let mixed = vec![
            PathBuf::from("/tmp/main.rs"),
            PathBuf::from("/tmp/shot.gif"),
        ];
        assert_eq!(actions_for(&mixed), actions_for(&image));
    }

    #[test]
    fn one_step_prompt_pairs_the_action_with_the_draft() {
        let prompt = compose_step_prompt("总结", "  这两天的改动  ");
        assert!(prompt.contains("总结"));
        assert!(prompt.ends_with("这两天的改动"));
        let command_only = compose_step_prompt("总结", "   ");
        assert_eq!(command_only, "总结");
    }

    #[test]
    fn the_panel_uses_the_shared_popup_stylesheet() {
        let sheet = crate::style::shared_css();
        for needle in [
            "window.dsh-prompt-window",
            ".dsh-prompt-card",
            ".dsh-prompt-card.drag-over",
            ".dsh-btn-primary:disabled",
            ".dsh-prompt-close",
            ".dsh-prompt-input",
            ".dsh-chip-action",
            ".dsh-route-pill",
            "prefers-color-scheme: dark",
        ] {
            assert!(sheet.contains(needle), "missing shared CSS rule: {needle}");
        }
    }
}

//! 快捷提示词输入面板：左键短按或拖入文件时展开，Enter 发送，Shift+Enter 换行，Esc 收起。

use super::drag;
use super::Actions;
use crate::i18n;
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
const NAMESPACE: &str = "dsh-glance-prompt";

/// 面板窗口的逻辑尺寸；定位计算与窗口默认尺寸共用。
pub(super) const SIZE: (i32, i32) = (360, 176);

/// 面板与徽章之间留的空隙。
const GAP: i32 = 8;

/// 路径标签太宽时用省略号截住，面板宽度不被它撑开。
const CHIP_CHARS: i32 = 20;

/// 面板输入区按下的键该做什么。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum KeyAction {
    Submit,
    Newline,
    Dismiss,
    Ignore,
}

fn key_action(key: gtk4::gdk::Key, state: gtk4::gdk::ModifierType) -> KeyAction {
    match key {
        gtk4::gdk::Key::Escape => KeyAction::Dismiss,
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

/// 共享快捷输入面板宿主：徽章与桌宠共用同一套面板生命周期与定位逻辑。
pub(crate) struct PromptHost {
    application: gtk4::Application,
    actions: Actions,
    panel: RefCell<Option<Rc<PromptPanel>>>,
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
            anchor,
        })
    }

    fn panel(&self) -> Rc<PromptPanel> {
        if let Some(panel) = self.panel.borrow().as_ref() {
            return Rc::clone(panel);
        }
        let panel = PromptPanel::new(&self.application, self.actions.clone());
        *self.panel.borrow_mut() = Some(Rc::clone(&panel));
        panel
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

/// 展开的快捷提示词面板。它只弱引用自己，回调不会把面板攥住；悬浮窗持有它的强引用。
pub(super) struct PromptPanel {
    window: Window,
    weak: Weak<PromptPanel>,
    text_view: TextView,
    buffer: gtk4::TextBuffer,
    path_strip: ScrolledWindow,
    paths_box: Box,
    send: Button,
    /// 「新建对话」按钮；绑定 DS-Bot 时整颗隐藏。
    new_chat: Button,
    /// 发送中/发送失败的提示；空字符串时隐藏。
    status: Label,
    /// 已经发出、还在等连接桥回答：这期间不重复提交，也不清空输入。
    pending: Cell<bool>,
    paths: RefCell<Vec<PathBuf>>,
    actions: Actions,
    provider: gtk4::CssProvider,
}

impl PromptPanel {
    pub(super) fn new(application: &gtk4::Application, actions: Actions) -> Rc<Self> {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(style());
        crate::style::install(&provider, "prompt panel style");
        let window = Window::new();
        window.set_title(Some(&i18n::t("wt.prompt.window_title")));
        window.set_default_size(SIZE.0, SIZE.1);
        window.set_decorated(false);
        window.set_resizable(false);
        // 窗口层透明，内容卡片自己半透明：样式表靠这个类找到窗口。不施加毛玻璃。
        window.add_css_class("dsh-prompt-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        let card = Box::new(Orientation::Vertical, 8);
        card.add_css_class("dsh-prompt-card");

        let paths_box = Box::new(Orientation::Horizontal, 4);
        let path_strip = ScrolledWindow::new();
        path_strip.add_css_class("dsh-prompt-paths");
        path_strip.set_policy(PolicyType::Automatic, PolicyType::Never);
        path_strip.set_propagate_natural_height(true);
        path_strip.set_propagate_natural_width(false);
        path_strip.set_child(Some(&paths_box));
        path_strip.set_visible(false);

        let close = Button::with_label("×");
        close.add_css_class("dsh-prompt-close");
        close.set_valign(Align::Center);
        close.set_tooltip_text(Some(&i18n::t("wt.prompt.close_tooltip")));

        let text_view = TextView::new();
        text_view.add_css_class("dsh-prompt-input");
        text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        text_view.set_accepts_tab(false);
        let buffer = text_view.buffer();
        let text_scroller = ScrolledWindow::new();
        text_scroller.add_css_class("dsh-prompt-text");
        text_scroller.set_policy(PolicyType::Never, PolicyType::Automatic);
        text_scroller.set_min_content_height(64);
        text_scroller.set_vexpand(true);
        text_scroller.set_child(Some(&text_view));

        let status = Label::new(None);
        status.add_css_class("dsh-prompt-status");
        status.set_xalign(0.0);
        status.set_wrap(true);
        status.set_visible(false);

        let open = Button::with_label(&i18n::t("wt.prompt.open_in_main"));
        open.add_css_class("dsh-prompt-open");
        open.set_halign(Align::Start);
        let new_chat = Button::with_label(&i18n::t("wt.prompt.new_chat"));
        new_chat.add_css_class("dsh-prompt-new-chat");
        new_chat.set_halign(Align::Start);
        new_chat.set_hexpand(true);
        // 绑定 DS-Bot 时会话全由它管理，不再提供「新建对话」。
        new_chat.set_visible(!(actions.ds_bot_bound)());
        let send = Button::with_label(&i18n::t("wt.prompt.send"));
        send.add_css_class("dsh-prompt-send");
        send.set_halign(Align::End);
        send.set_sensitive(false);
        let actions_row = Box::new(Orientation::Horizontal, 8);
        actions_row.append(&open);
        actions_row.append(&new_chat);
        actions_row.append(&send);

        let header = Box::new(Orientation::Horizontal, 8);
        let spacer = Box::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        header.append(&path_strip);
        header.append(&spacer);
        header.append(&close);
        card.append(&header);
        card.append(&text_scroller);
        card.append(&status);
        card.append(&actions_row);
        window.set_child(Some(&card));
        application.add_window(&window);

        Rc::new_cyclic(|weak: &Weak<PromptPanel>| {
            {
                let weak = weak.clone();
                buffer.connect_changed(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.refresh_send();
                    }
                });
            }
            // 输入框上的按键：Enter 发送；Shift+Enter 留给输入框插入换行。
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                let weak = weak.clone();
                keys.connect_key_pressed(move |_, key, _, state| match key_action(key, state) {
                    KeyAction::Submit => {
                        if let Some(panel) = weak.upgrade() {
                            panel.submit();
                        }
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                });
                text_view.add_controller(keys);
            }
            // 窗口上的按键：焦点落在哪个控件上都认 Esc。
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                let weak = weak.clone();
                keys.connect_key_pressed(move |_, key, _, state| {
                    if key_action(key, state) == KeyAction::Dismiss {
                        if let Some(panel) = weak.upgrade() {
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
                let open_main = Rc::clone(&actions.open_main);
                let weak = weak.clone();
                open.connect_clicked(move |_| {
                    open_main();
                    if let Some(panel) = weak.upgrade() {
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
                drag::install_file_drop(&card, move |paths| {
                    if let Some(panel) = weak.upgrade() {
                        panel.add_paths(paths);
                        panel.focus_input();
                    }
                });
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
                send,
                new_chat,
                status,
                pending: Cell::new(false),
                paths: RefCell::new(Vec::new()),
                actions,
                provider,
            }
        })
    }

    pub(super) fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// 展开到相对于悬浮徽章算好的位置，并把键盘焦点放到输入框。
    pub(super) fn show_at(&self, at: (i32, i32)) {
        // 每次展开都按当前配置刷新：设置页热重载后无需重建面板，按钮状态立刻跟着变。
        let bound = (self.actions.ds_bot_bound)();
        self.new_chat.set_visible(!bound);
        let hint = i18n::t("wt.prompt.new_chat_done");
        if bound && self.status.label().as_str() == hint.as_str() {
            self.set_status("", false);
        }
        self.window.set_margin(Edge::Left, at.0);
        self.window.set_margin(Edge::Top, at.1);
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.window.present();
        self.focus_input();
    }

    /// 收起：取消映射并恢复不抢键盘的模式。
    pub(super) fn hide(&self) {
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
        self.rebuild_paths();
        self.refresh_send();
    }

    fn rebuild_paths(&self) {
        while let Some(child) = self.paths_box.first_child() {
            self.paths_box.remove(&child);
        }
        let paths = self.paths.borrow().clone();
        for path in &paths {
            let display = path.display().to_string();
            let chip_text = i18n::t_args("wt.prompt.path_chip", &[("path", display.as_str())]);
            let label = Label::new(Some(&chip_text));
            label.set_max_width_chars(CHIP_CHARS);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let chip = Button::new();
            chip.add_css_class("dsh-prompt-chip");
            chip.set_child(Some(&label));
            chip.set_tooltip_text(Some(&path.display().to_string()));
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
    }

    fn text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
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
        self.pending.set(true);
        self.send.set_sensitive(false);
        self.set_status(&i18n::t("wt.prompt.sending"), false);
        if let Err(reason) = (self.actions.submit_prompt)(text, paths) {
            self.failed(&reason);
        }
    }

    /// 连接桥回执提交成功：清空输入并收起面板。
    pub(super) fn succeeded(&self) {
        self.pending.set(false);
        self.buffer.set_text("");
        self.paths.borrow_mut().clear();
        self.rebuild_paths();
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
        self.buffer.set_text(text);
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
        // GTK 的顶层窗口表会攥住没销毁的窗口。
        self.window.destroy();
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// 面板样式：窗口层透明，卡片半透明、不模糊，跟随系统亮/暗主题。
pub(super) fn style() -> &'static str {
    "window.dsh-prompt-window { background-color: transparent; }
    .dsh-prompt-card {
        background-color: alpha(#ffffff, 0.92); color: #1f2329;
        border: 2px solid alpha(#000000, 0.08); border-radius: 14px; padding: 10px;
    }
    .dsh-prompt-card.drag-over { border-color: #0ea5e9; }
    .dsh-prompt-chip {
        min-height: 22px; padding: 0 8px; border-radius: 999px;
        border: 1px solid alpha(#000000, 0.12); background-color: alpha(#000000, 0.05);
        box-shadow: none; color: #1f2329; font-size: 12px;
    }
    .dsh-prompt-text { border: none; background-color: transparent; }
    .dsh-prompt-input { background-color: transparent; color: #1f2329; font-size: 14px; }
    .dsh-prompt-send {
        background-color: #0ea5e9; color: #ffffff; border: none; border-radius: 8px;
        padding: 4px 14px; font-weight: 700; box-shadow: none;
    }
    .dsh-prompt-send:disabled {
        background-color: alpha(#0ea5e9, 0.35); color: alpha(#ffffff, 0.7);
    }
    .dsh-prompt-open {
        background-color: transparent; border: 1px solid alpha(#000000, 0.15);
        border-radius: 8px; padding: 4px 10px; color: #1f2329; box-shadow: none;
    }
    .dsh-prompt-close {
        min-width: 20px; min-height: 20px; padding: 0 4px;
        border: none; background-color: transparent; box-shadow: none;
        color: #1f2329; font-weight: 700; font-size: 16px;
    }
    .dsh-prompt-status { font-size: 12px; color: alpha(#1f2329, 0.72); }
    .dsh-prompt-status.dsh-prompt-error { color: #dc2626; }
    @media (prefers-color-scheme: dark) {
        .dsh-prompt-card {
            background-color: alpha(#1c1c24, 0.88); color: #ececf1;
            border-color: alpha(#ffffff, 0.10);
        }
        .dsh-prompt-card.drag-over { border-color: #38bdf8; }
        .dsh-prompt-chip {
            border-color: alpha(#ffffff, 0.16); background-color: alpha(#ffffff, 0.08);
            color: #ececf1;
        }
        .dsh-prompt-input { color: #ececf1; }
        .dsh-prompt-close { color: #ececf1; }
        .dsh-prompt-open { border-color: alpha(#ffffff, 0.2); color: #ececf1; }
        .dsh-prompt-status { color: alpha(#ececf1, 0.72); }
        .dsh-prompt-status.dsh-prompt-error { color: #f87171; }
    }"
}

#[cfg(test)]
mod tests {
    use super::{
        add_unique_paths, key_action, place, remove_one_path, style, Actions, KeyAction,
        PromptPanel, SIZE,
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
                crate::test_ui::registered_application("org.dsh.Glance.PromptTest.Bound")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let bound = Rc::new(Cell::new(true));
            let actions = Actions {
                open_main: Rc::new(|| {}),
                reconnect: Rc::new(|| {}),
                submit_prompt: Rc::new(|_, _| Ok(())),
                new_chat: Rc::new(|| {}),
                ds_bot_bound: {
                    let bound = Rc::clone(&bound);
                    Rc::new(move || bound.get())
                },
                open_session: Rc::new(|_| {}),
            };
            let panel = PromptPanel::new(&app, actions);
            assert!(!panel.new_chat.get_visible(), "bound hides new chat");
            panel.show_at((10, 10));
            assert!(!panel.new_chat.get_visible());
            bound.set(false);
            panel.show_at((10, 10));
            assert!(panel.new_chat.get_visible(), "unbound shows new chat");
            bound.set(true);
            panel.show_at((10, 10));
            assert!(!panel.new_chat.get_visible(), "re-bound hides it again");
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
            key_action(gtk4::gdk::Key::Tab, gtk4::gdk::ModifierType::empty()),
            KeyAction::Ignore
        );
    }

    /// 面板优先在徽章下方；底下放不下就翻到上方，左右不越出屏幕。
    #[test]
    fn the_panel_opens_below_the_badge_and_flips_above_when_there_is_no_room() {
        let panel = SIZE;
        assert_eq!(place((500, 300), 52, (1000, 800), panel), (346, 360));
        assert_eq!(place((500, 700), 52, (1000, 800), panel), (346, 516));
        // 水平居中会被屏幕边缘钳住。
        assert_eq!(place((10, 300), 52, (1000, 800), panel), (0, 360));
        assert_eq!(place((900, 300), 52, (1000, 800), panel), (640, 360));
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
    fn the_panel_style_is_transparent_themed_and_highlights_drop_targets() {
        let sheet = style();
        assert!(sheet.contains("window.dsh-prompt-window"));
        assert!(sheet.contains(".dsh-prompt-card.drag-over"));
        assert!(sheet.contains(".dsh-prompt-send:disabled"));
        assert!(sheet.contains(".dsh-prompt-close"));
        assert!(sheet.contains("prefers-color-scheme: dark"));
    }
}

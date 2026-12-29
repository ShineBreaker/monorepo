//! 快捷提示词输入面板（Quick Prompt + 按需浮现的 One Step 快捷动作）：
//! - 清晰输入占位符（输入即隐藏）；
//! - 顶部目标胶囊（自动 · 最近活跃 / 指定 Bot）+ 建设性空态直达设置；
//! - 有内容或附件时才按需展开 One Step 动作行（`docs/DESIGN.md` §3 渐进披露）；
//! - IME 组合输入安全（选词按回车绝不误发送），Enter 发送、Shift+Enter 换行、Esc 关闭。

use crate::displays;
use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::backend::BackendId;
use bot_glance_core::i18n;
use bot_glance_shared::ipc::{
    BackendCommandDto, PromptTargetDto, PromptTargetStateDto, UiRequestKind,
};
use bot_glance_shared::pet::geometry::displays as gd;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, EventControllerKey, Label, Orientation, Overlay, PolicyType,
    Popover, PropagationPhase, ScrolledWindow, Separator, TextView, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

const NAMESPACE: &str = "bot-glance-prompt";
const SIZE: (i32, i32) = (440, 238);
const GAP: i32 = 8;

pub struct PromptHost {
    app: gtk4::Application,
    client: UiClient,
    active_window: RefCell<Option<Rc<PromptPanel>>>,
    temp_images: RefCell<Vec<TempImage>>,
    history: RefCell<Vec<String>>,
    on_open_big_bang: Rc<dyn Fn(Option<String>)>,
    on_open_settings: Rc<dyn Fn(&str)>,
    on_activity_changed: Rc<dyn Fn()>,
}

impl PromptHost {
    pub fn new(
        app: &gtk4::Application,
        client: UiClient,
        on_open_big_bang: Rc<dyn Fn(Option<String>)>,
        on_open_settings: Rc<dyn Fn(&str)>,
        on_activity_changed: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        let host = Rc::new(Self {
            app: app.clone(),
            client,
            active_window: RefCell::new(None),
            temp_images: RefCell::new(Vec::new()),
            history: RefCell::new(Vec::new()),
            on_open_big_bang,
            on_open_settings,
            on_activity_changed,
        });
        // IPC 主循环可能持有宿主直到进程退出，不能只依赖宿主析构清理临时图。
        let weak = Rc::downgrade(&host);
        app.connect_shutdown(move |_| {
            if let Some(host) = weak.upgrade() {
                host.temp_images.borrow_mut().clear();
            }
        });
        host
    }

    // 收起但仍等回执的面板也占用 UI 生命周期，不能让空闲计时器提前退出。
    pub fn is_open(&self) -> bool {
        self.active_window.borrow().is_some()
    }

    fn panel(&self) -> Option<Rc<PromptPanel>> {
        self.active_window.borrow().clone()
    }

    pub fn close(&self) {
        let Some(panel) = self.panel() else { return };
        if panel.pending() {
            panel.window.set_visible(false);
            return;
        }
        // destroy 和活动通知都会同步重入 is_open，先结束可变借用。
        self.active_window.borrow_mut().take();
        panel.target_popover.set_child(None::<&gtk4::Widget>);
        panel.target_popover.unparent();
        panel.window.destroy();
        (self.on_activity_changed)();
    }

    pub fn on_submitted(&self) {
        if let Some(panel) = self.panel() {
            if panel.sending.take().is_some() {
                self.close();
            }
        }
    }

    pub fn on_failed(&self, reason: &str) {
        let Some(panel) = self.panel() else { return };
        let Some(draft) = panel.sending.take() else {
            return;
        };
        if panel.text() != draft {
            panel.input.buffer().set_text(&draft);
        }
        panel.refresh();
        panel.status.set_label(reason);
        panel.status.add_css_class("bg-status-err");
        panel.status.set_visible(true);
        panel.present();
    }

    pub fn toggle_or_open(
        self: &Rc<Self>,
        anchor: (i32, i32, i32, i32),
        initial_text: Option<String>,
        initial_paths: Vec<PathBuf>,
        force_open: bool,
    ) {
        if self.panel().is_some_and(|p| p.window.is_visible())
            && !force_open
            && initial_text.is_none()
            && initial_paths.is_empty()
        {
            self.close();
            return;
        }
        self.open(anchor, initial_text, initial_paths);
    }

    pub fn open(
        self: &Rc<Self>,
        anchor: (i32, i32, i32, i32),
        initial_text: Option<String>,
        initial_paths: Vec<PathBuf>,
    ) {
        if let Some(panel) = self.panel() {
            if !panel.pending() {
                if let Some(text) = initial_text {
                    panel.input.buffer().set_text(&text);
                }
                panel.add_paths(initial_paths);
            }
            panel.present();
            return;
        }

        // 后台刷新一次最新 Bot 列表，保证目标菜单反映实时状态
        self.client.fire(UiRequestKind::BackendCommand {
            command: BackendCommandDto::ListAllBots,
        });

        let window = Window::builder()
            .application(&self.app)
            .title(i18n::t("wt.prompt.window_title"))
            .decorated(false)
            .resizable(false)
            .default_width(SIZE.0)
            .build();
        window.add_css_class("bg-transparent-layer");
        if crate::displays::layer_shell_supported() {
            window.init_layer_shell();
            window.set_namespace(Some(NAMESPACE));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::OnDemand);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
            let pos = displays::popup_target_global(anchor, SIZE, gd::PopupStyle::BelowFirst, GAP);
            displays::place_window_at_global(&window, pos);
        }

        let card = GtkBox::new(Orientation::Vertical, 10);
        card.add_css_class("bg-popup-card");
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(6);
        card.set_margin_end(6);

        // 1. 顶栏：目标选择胶囊 + 新建对话（按需）+ 打开后端窗口 + 关闭
        let top = GtkBox::new(Orientation::Horizontal, 6);
        let target_btn = Button::new();
        target_btn.add_css_class("bg-route-pill");
        let target_inner = GtkBox::new(Orientation::Horizontal, 5);
        target_inner.append(&icons::widget(Icon::Bot, 13));
        let target_lbl = Label::new(Some(&target_label(&self.client.state().prompt_target)));
        target_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        target_lbl.set_max_width_chars(24);
        target_inner.append(&target_lbl);
        target_inner.append(&icons::widget(Icon::ChevronDown, 12));
        target_btn.set_child(Some(&target_inner));
        target_btn.set_tooltip_text(Some(&i18n::t("wt.prompt.target_pick_tooltip")));

        let target_popover = Popover::new();
        target_popover.add_css_class("bg-popover");
        target_popover.set_parent(&target_btn);
        target_btn.connect_clicked({
            let pop = target_popover.clone();
            let client = self.client.clone();
            let target_lbl = target_lbl.clone();
            let on_settings = Rc::clone(&self.on_open_settings);
            let weak_self = Rc::downgrade(self);
            move |_| {
                populate_target_popover(&pop, &client, &target_lbl, &on_settings, &weak_self);
                pop.popup();
            }
        });
        top.append(&target_btn);

        let top_spacer = GtkBox::new(Orientation::Horizontal, 0);
        top_spacer.set_hexpand(true);
        top.append(&top_spacer);

        let new_chat_btn = icons::icon_button(
            Icon::NewChat,
            14,
            &i18n::t("wt.prompt.new_chat"),
            "bg-btn-ghost",
        );
        new_chat_btn.add_css_class("bg-btn-icon");
        let open_win_btn = icons::icon_button(
            Icon::OpenWindow,
            14,
            &i18n::t("wt.prompt.open_in_main"),
            "bg-btn-ghost",
        );
        open_win_btn.add_css_class("bg-btn-icon");
        let close_btn = icons::icon_button(
            Icon::Close,
            14,
            &i18n::t("wt.prompt.close_tooltip"),
            "bg-btn-ghost",
        );
        close_btn.add_css_class("bg-btn-icon");

        let status_lbl = Label::new(None);
        status_lbl.add_css_class("bg-secondary");
        status_lbl.set_halign(Align::Start);
        status_lbl.set_wrap(true);
        status_lbl.set_visible(false);

        new_chat_btn.connect_clicked({
            let client = self.client.clone();
            let status_lbl = status_lbl.clone();
            move |_| {
                client.fire(UiRequestKind::NewChat);
                status_lbl.remove_css_class("bg-status-err");
                status_lbl.set_label(&i18n::t("wt.prompt.new_chat_done"));
                status_lbl.set_visible(true);
            }
        });
        open_win_btn.connect_clicked({
            let client = self.client.clone();
            let weak_self = Rc::downgrade(self);
            move |_| {
                let st = client.state();
                let target_backend = match &st.prompt_target.selected {
                    PromptTargetDto::Bot { backend, .. } => Some(*backend),
                    PromptTargetDto::Auto => {
                        st.prompt_target.window_available_backends.first().copied()
                    }
                };
                if let Some(backend) = target_backend {
                    client.fire(UiRequestKind::OpenBackendWindow {
                        backend,
                        bot_id: None,
                        conversation_id: None,
                    });
                } else {
                    client.fire(UiRequestKind::OpenDshMain);
                }
                if let Some(h) = weak_self.upgrade() {
                    h.close();
                }
            }
        });
        close_btn.connect_clicked({
            let weak_self = Rc::downgrade(self);
            move |_| {
                if let Some(h) = weak_self.upgrade() {
                    h.close();
                }
            }
        });

        // 仅在启用了工作区后端且非 DS-Bot 时显示新建对话
        let init_state = self.client.state();
        new_chat_btn.set_visible(
            !init_state.prompt_target.workspace_backends.is_empty() && !init_state.ds_bot_bound,
        );
        top.append(&new_chat_btn);
        top.append(&open_win_btn);
        top.append(&close_btn);
        card.append(&top);

        // 2. 输入框 + 透明占位符（零视觉噪声）
        let text_view = TextView::new();
        text_view.add_css_class("bg-prompt-input");
        text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        text_view.set_accepts_tab(false);
        if let Some(text) = initial_text {
            text_view.buffer().set_text(&text);
        }

        let placeholder = Label::new(Some(&i18n::t("wt.prompt.placeholder")));
        placeholder.add_css_class("bg-muted");
        placeholder.set_halign(Align::Start);
        placeholder.set_valign(Align::Start);
        placeholder.set_margin_top(2);
        placeholder.set_margin_start(2);
        placeholder.set_can_target(false);

        let overlay = Overlay::new();
        overlay.set_child(Some(&text_view));
        overlay.add_overlay(&placeholder);

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .min_content_height(78)
            .max_content_height(150)
            .build();
        scroll.add_css_class("bg-prompt-scroll");
        scroll.set_child(Some(&overlay));
        card.append(&scroll);

        // 3. 附件文件胶囊行（仅在有文件时可见）
        let chips_row = GtkBox::new(Orientation::Horizontal, 6);
        chips_row.set_visible(false);
        card.append(&chips_row);

        // 4. 情境浮现 One Step 快捷动作行（空输入框时隐藏，减少视觉干扰）
        let one_step_row = GtkBox::new(Orientation::Horizontal, 6);
        one_step_row.set_visible(false);
        card.append(&one_step_row);

        // 5. 状态/错误提示行
        card.append(&status_lbl);

        // 6. 底栏：大爆炸 + 粘贴剪贴板 + 唯一主按钮「发送」
        let bottom = GtkBox::new(Orientation::Horizontal, 6);
        let bigbang_btn = icons::pill_button(
            Icon::BigBang,
            &i18n::t("wt.prompt.big_bang"),
            "bg-btn-ghost",
        );
        let clip_btn = icons::icon_button(
            Icon::Clipboard,
            14,
            &i18n::t("wt.prompt.read_clipboard"),
            "bg-btn-ghost",
        );
        clip_btn.add_css_class("bg-btn-icon");

        let bot_spacer = GtkBox::new(Orientation::Horizontal, 0);
        bot_spacer.set_hexpand(true);

        let send_btn = icons::pill_button(Icon::Send, &i18n::t("wt.prompt.send"), "bg-btn-primary");

        bottom.append(&bigbang_btn);
        bottom.append(&clip_btn);
        bottom.append(&bot_spacer);
        bottom.append(&send_btn);
        card.append(&bottom);

        let panel = Rc::new(PromptPanel {
            host: Rc::downgrade(self),
            window: window.clone(),
            input: text_view.clone(),
            send: send_btn.clone(),
            status: status_lbl,
            target_lbl,
            target_popover,
            placeholder,
            chips: chips_row,
            actions: one_step_row,
            controls: vec![
                target_btn,
                new_chat_btn,
                bigbang_btn.clone(),
                clip_btn.clone(),
            ],
            paths: RefCell::default(),
            sending: RefCell::default(),
            history_index: Cell::new(None),
        });
        window.connect_close_request({
            let host = Rc::downgrade(self);
            move |_| {
                if let Some(host) = host.upgrade() {
                    host.close();
                }
                glib::Propagation::Stop
            }
        });
        text_view.buffer().connect_changed({
            let weak = Rc::downgrade(&panel);
            move |_| {
                if let Some(panel) = weak.upgrade() {
                    panel.history_index.set(None);
                    panel.refresh();
                }
            }
        });
        send_btn.connect_clicked({
            let weak = Rc::downgrade(&panel);
            move |_| {
                if let Some(panel) = weak.upgrade() {
                    panel.submit(None);
                }
            }
        });
        bigbang_btn.connect_clicked({
            let weak = Rc::downgrade(&panel);
            move |_| {
                let Some(panel) = weak.upgrade() else { return };
                let Some(host) = panel.host.upgrade() else {
                    return;
                };
                let text = panel.text().trim().to_owned();
                host.close();
                (host.on_open_big_bang)((!text.is_empty()).then_some(text));
            }
        });
        clip_btn.connect_clicked({
            let weak = Rc::downgrade(&panel);
            move |_| PromptPanel::paste(&weak)
        });
        text_view.connect_paste_clipboard({
            let weak = Rc::downgrade(&panel);
            move |view| {
                view.stop_signal_emission_by_name("paste-clipboard");
                PromptPanel::paste(&weak);
            }
        });
        let drop_files = gtk4::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop_files.connect_drop({
            let weak = Rc::downgrade(&panel);
            move |_, value, _, _| {
                let (Some(panel), Ok(files)) = (weak.upgrade(), value.get::<gdk::FileList>())
                else {
                    return false;
                };
                panel.add_paths(local_paths(&files))
            }
        });
        card.add_controller(drop_files);

        // IME 组合输入保护：在 preedit 阶段按回车/Esc 绝不误提交
        let composing = Rc::new(Cell::new(false));
        text_view.connect_preedit_changed({
            let c = Rc::clone(&composing);
            move |_, preedit| c.set(!preedit.is_empty())
        });

        let key = EventControllerKey::new();
        key.set_propagation_phase(PropagationPhase::Capture);
        let weak_key = Rc::downgrade(self);
        let weak_panel = Rc::downgrade(&panel);
        key.connect_key_pressed(move |_, keyval, _, mods| {
            if composing.get() {
                return glib::Propagation::Proceed;
            }
            match keyval {
                gdk::Key::Escape => {
                    if let Some(h) = weak_key.upgrade() {
                        h.close();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter
                    if !mods.contains(gdk::ModifierType::SHIFT_MASK) =>
                {
                    if let Some(panel) = weak_panel.upgrade() {
                        panel.submit(None);
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Up | gdk::Key::Down
                    if mods.is_empty()
                        && weak_panel
                            .upgrade()
                            .is_some_and(|panel| panel.history_step(keyval == gdk::Key::Up)) =>
                {
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        text_view.add_controller(key);

        panel.add_paths(initial_paths);
        window.set_child(Some(&card));
        *self.active_window.borrow_mut() = Some(panel.clone());
        panel.present();
        (self.on_activity_changed)();
    }

    pub fn on_state_updated(&self, state: &bot_glance_shared::ipc::UiStateSnapshot) {
        if let Some(panel) = self.panel() {
            panel
                .target_lbl
                .set_label(&target_label(&state.prompt_target));
        }
    }
}

struct PromptPanel {
    host: std::rc::Weak<PromptHost>,
    window: Window,
    input: TextView,
    send: Button,
    status: Label,
    target_lbl: Label,
    target_popover: Popover,
    placeholder: Label,
    chips: GtkBox,
    actions: GtkBox,
    controls: Vec<Button>,
    paths: RefCell<Vec<PathBuf>>,
    // 保留原稿，而非 One Step 拼接后的指令。发送期间附件只读。
    sending: RefCell<Option<String>>,
    history_index: Cell<Option<usize>>,
}

impl PromptPanel {
    fn present(&self) {
        self.window.present();
        self.input.grab_focus();
    }

    fn text(&self) -> String {
        let buf = self.input.buffer();
        buf.text(&buf.start_iter(), &buf.end_iter(), false)
            .to_string()
    }

    fn pending(&self) -> bool {
        self.sending.borrow().is_some()
    }

    fn refresh(&self) {
        let text = self.text();
        let ready = !self.pending();
        let has_content = !text.trim().is_empty() || !self.paths.borrow().is_empty();
        self.placeholder.set_visible(text.is_empty());
        self.send.set_sensitive(ready && has_content);
        self.input.set_editable(ready);
        self.chips.set_sensitive(ready);
        self.actions.set_sensitive(ready);
        self.actions.set_visible(has_content);
        for control in &self.controls {
            control.set_sensitive(ready);
        }
    }

    fn submit(&self, action: Option<&str>) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        if self.pending() {
            return;
        }
        let draft = self.text();
        let paths = self.paths.borrow().clone();
        let text = draft.trim();
        if text.is_empty() && paths.is_empty() {
            return;
        }
        let text = match action {
            Some(label) if text.is_empty() => label.to_owned(),
            Some(label) => i18n::t_args(
                "wt.prompt.action_with_text",
                &[("action", label), ("text", text)],
            ),
            None => text.to_owned(),
        };
        self.sending.replace(Some(draft));
        if !text.is_empty() {
            let mut history = host.history.borrow_mut();
            if history.last() != Some(&text) {
                history.push(text.clone());
                if history.len() > 20 {
                    history.remove(0);
                }
            }
        }
        self.refresh();
        self.status.remove_css_class("bg-status-err");
        self.status.set_label(&i18n::t("wt.prompt.sending"));
        self.status.set_visible(true);
        let weak = self.host.clone();
        host.client.request(
            UiRequestKind::SubmitPrompt {
                text,
                paths,
                target: None,
            },
            move |response| {
                // 请求被接受不等于发送成功，最终结果由守护进程推送。
                if !response.ok {
                    if let Some(host) = weak.upgrade() {
                        host.on_failed(
                            &response
                                .error
                                .unwrap_or_else(|| i18n::t("wt.prompt.interrupted")),
                        );
                    }
                }
            },
        );
    }

    fn history_step(&self, older: bool) -> bool {
        let Some(host) = self.host.upgrade() else {
            return false;
        };
        let history = host.history.borrow();
        let current = self.history_index.get();
        if self.pending() || history.is_empty() || (current.is_none() && !self.text().is_empty()) {
            return false;
        }
        let next = match (current, older) {
            (None, false) => return false,
            (None, true) => Some(history.len() - 1),
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) => (i + 1 < history.len()).then_some(i + 1),
        };
        self.input
            .buffer()
            .set_text(next.map_or("", |i| history[i].as_str()));
        self.history_index.set(next);
        true
    }

    fn add_paths(self: &Rc<Self>, paths: Vec<PathBuf>) -> bool {
        if self.pending() {
            return false;
        }
        let mut current = self.paths.borrow_mut();
        for path in paths {
            if !current.contains(&path) {
                current.push(path);
            }
        }
        drop(current);
        self.rebuild_paths();
        true
    }

    fn rebuild_paths(self: &Rc<Self>) {
        while let Some(child) = self.chips.first_child() {
            self.chips.remove(&child);
        }
        let paths = self.paths.borrow();
        self.chips.set_visible(!paths.is_empty());
        for path in paths.iter().cloned() {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let chip = Button::with_label(&i18n::t_args("wt.prompt.path_chip", &[("path", &name)]));
            chip.add_css_class("bg-chip");
            let weak = Rc::downgrade(self);
            chip.connect_clicked(move |_| {
                let Some(panel) = weak.upgrade() else { return };
                if panel.pending() {
                    return;
                }
                panel.paths.borrow_mut().retain(|p| p != &path);
                if let Some(host) = panel.host.upgrade() {
                    host.temp_images
                        .borrow_mut()
                        .retain(|image| image.0 != path);
                }
                panel.rebuild_paths();
            });
            self.chips.append(&chip);
        }
        while let Some(child) = self.actions.first_child() {
            self.actions.remove(&child);
        }
        let actions = if paths.iter().any(|path| is_image(path)) {
            vec![
                (i18n::t("wt.prompt.step_analyze_image"), Icon::Image),
                (i18n::t("wt.prompt.step_extract_text"), Icon::ExtractText),
                (i18n::t("wt.prompt.step_summarize"), Icon::Summarize),
            ]
        } else if paths.is_empty() {
            vec![
                (i18n::t("wt.prompt.step_summarize"), Icon::Summarize),
                (i18n::t("wt.prompt.step_translate"), Icon::Translate),
                (i18n::t("wt.prompt.step_explain"), Icon::Explain),
                (i18n::t("wt.prompt.step_polish"), Icon::Polish),
            ]
        } else {
            vec![
                (i18n::t("wt.prompt.step_summarize_points"), Icon::Summarize),
                (i18n::t("wt.prompt.step_code_review"), Icon::Code),
                (i18n::t("wt.prompt.step_explain_detail"), Icon::Explain),
            ]
        };
        for (label, icon) in actions {
            let btn = icons::pill_button(icon, &label, "bg-chip");
            let weak = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                if let Some(panel) = weak.upgrade() {
                    panel.submit(Some(&label));
                }
            });
            self.actions.append(&btn);
        }
        self.refresh();
    }

    fn paste(weak: &std::rc::Weak<Self>) {
        let Some(panel) = weak.upgrade().filter(|p| !p.pending()) else {
            return;
        };
        let clipboard = panel.input.clipboard();
        let weak = weak.clone();
        glib::MainContext::default().spawn_local(async move {
            let content = read_clipboard(&clipboard).await;
            let Some(panel) = weak
                .upgrade()
                .filter(|p| !p.pending() && p.window.is_visible())
            else {
                return;
            };
            match content {
                Some(ClipboardContent::Image(image)) => {
                    if let Some(host) = panel.host.upgrade() {
                        panel.add_paths(vec![image.0.clone()]);
                        host.temp_images.borrow_mut().push(image);
                    }
                }
                Some(ClipboardContent::Files(paths)) => {
                    panel.add_paths(paths);
                }
                Some(ClipboardContent::Text(text)) => {
                    let buf = panel.input.buffer();
                    buf.begin_user_action();
                    buf.delete_selection(true, true);
                    buf.insert_at_cursor(&text);
                    buf.end_user_action();
                }
                None => {
                    panel
                        .status
                        .set_label(&i18n::t("wt.prompt.clipboard_empty"));
                    panel.status.set_visible(true);
                }
            }
            panel.input.grab_focus();
        });
    }
}

fn is_image(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
}

struct TempImage(PathBuf);

impl Drop for TempImage {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_file(&self.0) {
            log::debug!("cleanup clipboard image: {err}");
        }
    }
}

enum ClipboardContent {
    Image(TempImage),
    Files(Vec<PathBuf>),
    Text(String),
}

fn local_paths(files: &gdk::FileList) -> Vec<PathBuf> {
    files.files().iter().filter_map(gio::File::path).collect()
}

fn pasted_path(line: &str) -> Option<PathBuf> {
    if let Ok(url) = url::Url::parse(line) {
        return url.to_file_path().ok();
    }
    let raw = PathBuf::from(line);
    if !raw.is_absolute() {
        return None;
    }
    if raw.exists() {
        return Some(raw);
    }
    let decoded = url::Url::parse(&format!("file://{line}"))
        .ok()?
        .to_file_path()
        .ok()?;
    decoded.exists().then_some(decoded)
}

fn clipboard_text(text: String) -> Option<ClipboardContent> {
    if text.trim().is_empty() {
        return None;
    }
    // 混合了正文的剪贴板不能只取路径，避免丢掉其他行。
    let paths: Option<Vec<_>> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(pasted_path)
        .collect();
    match paths {
        Some(paths) if !paths.is_empty() => Some(ClipboardContent::Files(paths)),
        _ => Some(ClipboardContent::Text(text)),
    }
}

fn save_image(texture: &gdk::Texture) -> Result<TempImage, Box<dyn std::error::Error>> {
    use std::io::Write;
    let (fd, path) = glib::file_open_tmp(Some("bot-glance-clipboard-XXXXXX.png"))?;
    let image = TempImage(path);
    std::fs::File::from(fd).write_all(&texture.save_to_png_bytes())?;
    Ok(image)
}

async fn read_clipboard(clipboard: &gdk::Clipboard) -> Option<ClipboardContent> {
    if let Ok(Some(texture)) = clipboard.read_texture_future().await {
        match save_image(&texture) {
            Ok(image) => return Some(ClipboardContent::Image(image)),
            Err(err) => log::warn!("save clipboard image: {err}"),
        }
    }
    if let Ok(value) = clipboard
        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
        .await
    {
        if let Ok(files) = value.get::<gdk::FileList>() {
            let paths = local_paths(&files);
            if !paths.is_empty() {
                return Some(ClipboardContent::Files(paths));
            }
        }
    }
    clipboard_text(clipboard.read_text_future().await.ok()??.to_string())
}

fn target_label(state: &PromptTargetStateDto) -> String {
    if state.enabled_backends.is_empty() {
        return i18n::t("wt.prompt.target_empty_short");
    }
    match &state.selected {
        PromptTargetDto::Auto => i18n::t("wt.prompt.target_auto"),
        PromptTargetDto::Bot { backend, bot_id } => {
            let name = state
                .bots
                .iter()
                .find(|b| b.backend == *backend && (b.bot_id == *bot_id || b.slug == *bot_id))
                .map(|b| b.name.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(bot_id.as_str());
            let b_name = match backend {
                BackendId::Alma => "Alma",
                BackendId::Dsh => "DSH",
                BackendId::Other(o) => o.as_str(),
            };
            i18n::t_args(
                "wt.prompt.target_bot",
                &[("backend", b_name), ("bot", name)],
            )
        }
    }
}

fn populate_target_popover(
    pop: &Popover,
    client: &UiClient,
    target_lbl: &Label,
    on_settings: &Rc<dyn Fn(&str)>,
    weak_host: &std::rc::Weak<PromptHost>,
) {
    let box_ = GtkBox::new(Orientation::Vertical, 3);
    box_.set_size_request(240, -1);
    let snap = client.state();
    let pt = &snap.prompt_target;

    if pt.enabled_backends.is_empty() {
        let empty = Label::new(Some(&i18n::t("wt.prompt.target_empty")));
        empty.add_css_class("bg-secondary");
        empty.set_margin_top(6);
        empty.set_margin_bottom(6);
        box_.append(&empty);
        let open_btn = Button::with_label(&i18n::t("wt.prompt.target_open_settings"));
        open_btn.add_css_class("bg-btn-primary");
        let on_s = Rc::clone(on_settings);
        let p = pop.clone();
        let w = weak_host.clone();
        open_btn.connect_clicked(move |_| {
            p.popdown();
            if let Some(h) = w.upgrade() {
                h.close();
            }
            on_s("backends");
        });
        box_.append(&open_btn);
        pop.set_child(Some(&box_));
        return;
    }

    let add_option = |label: String, target: PromptTargetDto, selected: bool| {
        let btn = Button::new();
        btn.add_css_class("bg-btn-ghost");
        btn.add_css_class("bg-menu-row");
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let l = Label::new(Some(&label));
        l.set_halign(Align::Start);
        l.set_hexpand(true);
        if selected {
            l.add_css_class("bg-heading");
        }
        row.append(&l);
        if selected {
            row.append(&icons::widget(Icon::Check, 13));
        }
        btn.set_child(Some(&row));
        let c = client.clone();
        let tl = target_lbl.clone();
        let p = pop.clone();
        btn.connect_clicked(move |_| {
            tl.set_label(&label);
            c.fire(UiRequestKind::SelectPromptTarget {
                target: target.clone(),
            });
            p.popdown();
        });
        box_.append(&btn);
    };

    add_option(
        i18n::t("wt.prompt.target_auto"),
        PromptTargetDto::Auto,
        matches!(pt.selected, PromptTargetDto::Auto),
    );
    for bot in &pt.bots {
        let b_name = match &bot.backend {
            BackendId::Alma => "Alma",
            BackendId::Dsh => "DSH",
            BackendId::Other(o) => o.as_str(),
        };
        let label = i18n::t_args(
            "wt.prompt.target_bot",
            &[("backend", b_name), ("bot", &bot.name)],
        );
        let t = PromptTargetDto::Bot {
            backend: bot.backend,
            bot_id: bot.bot_id.clone(),
        };
        add_option(label, t.clone(), pt.selected == t);
    }

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    box_.append(&sep);

    let manage = Button::with_label(&i18n::t("wt.prompt.target_manage_backends"));
    manage.add_css_class("bg-btn-ghost");
    manage.add_css_class("bg-menu-row");
    let on_s = Rc::clone(on_settings);
    let p = pop.clone();
    let w = weak_host.clone();
    manage.connect_clicked(move |_| {
        p.popdown();
        if let Some(h) = w.upgrade() {
            h.close();
        }
        on_s("backends");
    });
    box_.append(&manage);

    pop.set_child(Some(&box_));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_converts_local_paths_without_eating_mixed_text() {
        let paths = clipboard_text("# uri-list\r\nfile:///tmp/a%20b\r\n/tmp".into());
        assert!(
            matches!(paths, Some(ClipboardContent::Files(p)) if p == [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp")])
        );
        for text in ["see this\n/tmp", "https://example.org", "relative.txt"] {
            assert!(
                matches!(clipboard_text(text.into()), Some(ClipboardContent::Text(t)) if t == text)
            );
        }
        assert!(clipboard_text(" \n".into()).is_none());
    }

    #[test]
    #[ignore = "需要隔离的 Xvfb、HOME 和 D-Bus"]
    fn isolated_prompt_lifecycle() {
        assert_eq!(
            std::env::var_os("BOT_GLANCE_UI_TEST_HOME").unwrap(),
            std::env::var_os("HOME").unwrap()
        );
        gtk4::init().unwrap();
        let app = gtk4::Application::builder()
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gio::Cancellable>).unwrap();
        let weak = Rc::new(RefCell::new(std::rc::Weak::<PromptHost>::new()));
        let host = PromptHost::new(
            &app,
            UiClient::standalone(),
            Rc::new(|_| {}),
            Rc::new(|_| {}),
            Rc::new({
                let weak = weak.clone();
                move || {
                    weak.borrow().upgrade().unwrap().is_open();
                }
            }),
        );
        *weak.borrow_mut() = Rc::downgrade(&host);
        host.open(
            (0, 0, 32, 32),
            Some("draft".into()),
            vec!["/tmp/file".into()],
        );
        let panel = host.panel().unwrap();
        let send = panel.send.clone();
        let view = panel.input.clone();
        let key = view
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|controller| controller.downcast::<EventControllerKey>().ok())
            .find(|key| key.propagation_phase() == PropagationPhase::Capture)
            .unwrap();
        let enter = |mods: gdk::ModifierType| {
            key.emit_by_name::<bool>("key-pressed", &[&gdk::Key::Return, &0u32, &mods])
        };
        assert!(!enter(gdk::ModifierType::SHIFT_MASK));
        assert!(!panel.pending());
        assert!(enter(gdk::ModifierType::empty()));
        assert!(!view.is_editable());
        view.buffer().set_text("changed");
        assert!(!send.is_sensitive());
        assert!(enter(gdk::ModifierType::empty()));
        panel.submit(Some("action"));
        assert_eq!(*host.history.borrow(), ["draft"]);
        host.close();
        assert!(!panel.window.is_visible());
        assert!(host.is_open());
        host.on_failed("retry");
        assert!(panel.window.is_visible());
        assert!(view.is_editable());
        assert_eq!(panel.text(), "draft");
        assert_eq!(*panel.paths.borrow(), [PathBuf::from("/tmp/file")]);
        assert_eq!(panel.status.text(), "retry");
        assert!(send.is_sensitive());
        send.emit_clicked();
        host.on_submitted();
        assert!(!host.is_open());
        host.open((0, 0, 32, 32), None, vec![]);
        let next = host.panel().unwrap();
        assert!(next.text().is_empty());
        assert!(next.paths.borrow().is_empty());
        assert!(next.history_step(true));
        assert_eq!(next.text(), "draft");
        assert!(next.history_step(false));
        assert!(next.text().is_empty());

        let clipboard = next.input.clipboard();
        let paste = |ready: &dyn Fn() -> bool| {
            next.input.emit_paste_clipboard();
            glib::MainContext::default().block_on(async {
                for _ in 0..100 {
                    if ready() {
                        return;
                    }
                    glib::timeout_future(std::time::Duration::from_millis(10)).await;
                }
                panic!("clipboard did not reach the prompt");
            });
        };
        next.input.buffer().set_text("abc");
        clipboard.set_text("def");
        paste(&|| next.text() == "abcdef");
        let file = gio::File::for_path("/tmp/file");
        clipboard.set(&gdk::FileList::from_array(&[file.clone(), file]));
        paste(&|| next.paths.borrow().len() == 1);
        assert_eq!(*next.paths.borrow(), [PathBuf::from("/tmp/file")]);
        clipboard.set_texture(&gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_static(&[255; 4]),
            4,
        ));
        paste(&|| next.paths.borrow().len() == 2);
        let image = next.paths.borrow()[1].clone();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            image.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(std::fs::read(&image).unwrap().starts_with(b"\x89PNG"));
        for _ in 0..2 {
            next.chips
                .first_child()
                .unwrap()
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
        }
        assert!(!image.exists());
        assert!(next.paths.borrow().is_empty());
        next.input.buffer().set_text("");
        assert!(!next.send.is_sensitive());
        host.close();
    }
}

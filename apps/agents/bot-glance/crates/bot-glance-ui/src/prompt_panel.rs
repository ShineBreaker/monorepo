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
    active_window: RefCell<Option<Window>>,
    status_label: RefCell<Option<Label>>,
    send_button: RefCell<Option<Button>>,
    input_view: RefCell<Option<TextView>>,
    target_btn_label: RefCell<Option<Label>>,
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
        Rc::new(Self {
            app: app.clone(),
            client,
            active_window: RefCell::new(None),
            status_label: RefCell::new(None),
            send_button: RefCell::new(None),
            input_view: RefCell::new(None),
            target_btn_label: RefCell::new(None),
            history: RefCell::new(Vec::new()),
            on_open_big_bang,
            on_open_settings,
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.active_window.borrow().is_some()
    }

    pub fn close(&self) {
        self.status_label.borrow_mut().take();
        self.send_button.borrow_mut().take();
        self.input_view.borrow_mut().take();
        self.target_btn_label.borrow_mut().take();
        if let Some(win) = self.active_window.borrow_mut().take() {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    pub fn on_submitted(&self) {
        self.close();
    }

    pub fn on_failed(&self, reason: &str) {
        if let Some(lbl) = self.status_label.borrow().as_ref() {
            lbl.set_label(reason);
            lbl.add_css_class("bg-status-err");
            lbl.set_visible(true);
        }
        if let Some(btn) = self.send_button.borrow().as_ref() {
            btn.set_sensitive(true);
        }
    }

    pub fn toggle_or_open(
        self: &Rc<Self>,
        anchor: (i32, i32, i32, i32),
        initial_text: Option<String>,
        initial_paths: Vec<PathBuf>,
        force_open: bool,
    ) {
        if self.is_open() && !force_open && initial_text.is_none() && initial_paths.is_empty() {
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
        self.close();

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
        *self.target_btn_label.borrow_mut() = Some(target_lbl.clone());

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
        *self.status_label.borrow_mut() = Some(status_lbl.clone());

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
        *self.input_view.borrow_mut() = Some(text_view.clone());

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
        let paths: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(initial_paths));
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
        *self.send_button.borrow_mut() = Some(send_btn.clone());

        bottom.append(&bigbang_btn);
        bottom.append(&clip_btn);
        bottom.append(&bot_spacer);
        bottom.append(&send_btn);
        card.append(&bottom);

        // 同步占位符、发送按钮与按需 One Step 快捷动作
        let do_submit = Rc::new({
            let text_view = text_view.clone();
            let paths = Rc::clone(&paths);
            let client = self.client.clone();
            let send_btn = send_btn.clone();
            let status_lbl = status_lbl.clone();
            let weak_self = Rc::downgrade(self);
            move |override_text: Option<String>| {
                let buf = text_view.buffer();
                let raw = override_text.unwrap_or_else(|| {
                    buf.text(&buf.start_iter(), &buf.end_iter(), false)
                        .to_string()
                });
                let text = raw.trim().to_owned();
                let attached = paths.borrow().clone();
                if text.is_empty() && attached.is_empty() {
                    return;
                }
                if let Some(h) = weak_self.upgrade() {
                    if !text.is_empty() {
                        let mut hist = h.history.borrow_mut();
                        if hist.last() != Some(&text) {
                            hist.push(text.clone());
                            if hist.len() > 20 {
                                hist.remove(0);
                            }
                        }
                    }
                }
                send_btn.set_sensitive(false);
                status_lbl.remove_css_class("bg-status-err");
                status_lbl.set_label(&i18n::t("wt.prompt.sending"));
                status_lbl.set_visible(true);
                client.fire(UiRequestKind::SubmitPrompt {
                    text,
                    paths: attached,
                    target: None,
                });
            }
        });

        let refresh_contextual = Rc::new({
            let text_view = text_view.clone();
            let placeholder = placeholder.clone();
            let paths = Rc::clone(&paths);
            let chips_row = chips_row.clone();
            let one_step_row = one_step_row.clone();
            let send_btn = send_btn.clone();
            let do_submit = Rc::clone(&do_submit);
            move || {
                let buf = text_view.buffer();
                let content = buf
                    .text(&buf.start_iter(), &buf.end_iter(), false)
                    .to_string();
                let has_text = !content.trim().is_empty();
                let current_paths = paths.borrow().clone();
                let has_paths = !current_paths.is_empty();
                placeholder.set_visible(content.is_empty());
                send_btn.set_sensitive(has_text || has_paths);

                while let Some(c) = chips_row.first_child() {
                    chips_row.remove(&c);
                }
                chips_row.set_visible(has_paths);
                for (idx, p) in current_paths.iter().enumerate() {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| p.display().to_string());
                    let chip = Button::with_label(&i18n::t_args(
                        "wt.prompt.path_chip",
                        &[("path", &name)],
                    ));
                    chip.add_css_class("bg-chip");
                    let paths_rm = Rc::clone(&paths);
                    let chips_parent = chips_row.clone();
                    chip.connect_clicked(move |b| {
                        let mut list = paths_rm.borrow_mut();
                        if idx < list.len() {
                            list.remove(idx);
                        }
                        chips_parent.remove(b);
                        chips_parent.set_visible(!list.is_empty());
                    });
                    chips_row.append(&chip);
                }

                // 渐进披露 One Step 快捷动作：有内容时才展示，不污染空输入面板
                while let Some(c) = one_step_row.first_child() {
                    one_step_row.remove(&c);
                }
                if has_paths || has_text {
                    let actions: Vec<(String, Icon)> = if has_paths {
                        vec![
                            (i18n::t("wt.prompt.step_summarize_points"), Icon::Summarize),
                            (i18n::t("wt.prompt.step_code_review"), Icon::Code),
                            (i18n::t("wt.prompt.step_explain_detail"), Icon::Explain),
                        ]
                    } else {
                        vec![
                            (i18n::t("wt.prompt.step_summarize"), Icon::Summarize),
                            (i18n::t("wt.prompt.step_translate"), Icon::Translate),
                            (i18n::t("wt.prompt.step_explain"), Icon::Explain),
                            (i18n::t("wt.prompt.step_polish"), Icon::Polish),
                        ]
                    };
                    for (action_label, icon) in actions {
                        let btn = icons::pill_button(icon, &action_label, "bg-chip");
                        let submit = Rc::clone(&do_submit);
                        let tv = text_view.clone();
                        btn.connect_clicked(move |_| {
                            let b = tv.buffer();
                            let t = b
                                .text(&b.start_iter(), &b.end_iter(), false)
                                .trim()
                                .to_owned();
                            let prompt = if t.is_empty() {
                                action_label.clone()
                            } else {
                                i18n::t_args(
                                    "wt.prompt.action_with_text",
                                    &[("action", &action_label), ("text", &t)],
                                )
                            };
                            submit(Some(prompt));
                        });
                        one_step_row.append(&btn);
                    }
                    one_step_row.set_visible(true);
                } else {
                    one_step_row.set_visible(false);
                }
            }
        });

        text_view.buffer().connect_changed({
            let r = Rc::clone(&refresh_contextual);
            move |_| r()
        });

        send_btn.connect_clicked({
            let submit = Rc::clone(&do_submit);
            move |_| submit(None)
        });

        bigbang_btn.connect_clicked({
            let text_view = text_view.clone();
            let on_bb = Rc::clone(&self.on_open_big_bang);
            let weak_self = Rc::downgrade(self);
            move |_| {
                let buf = text_view.buffer();
                let text = buf
                    .text(&buf.start_iter(), &buf.end_iter(), false)
                    .trim()
                    .to_owned();
                if let Some(h) = weak_self.upgrade() {
                    h.close();
                }
                on_bb((!text.is_empty()).then_some(text));
            }
        });

        clip_btn.connect_clicked({
            let text_view = text_view.clone();
            let status_lbl = status_lbl.clone();
            move |_| {
                let tv = text_view.clone();
                let sl = status_lbl.clone();
                crate::big_bang::read_selection_or_clipboard(move |text| {
                    if text.is_empty() {
                        sl.set_label(&i18n::t("wt.prompt.clipboard_empty"));
                        sl.set_visible(true);
                    } else {
                        tv.buffer().set_text(&text);
                    }
                });
            }
        });

        // IME 组合输入保护：在 preedit 阶段按回车/Esc 绝不误提交
        let composing = Rc::new(Cell::new(false));
        text_view.connect_preedit_changed({
            let c = Rc::clone(&composing);
            move |_, preedit| c.set(!preedit.is_empty())
        });

        let key = EventControllerKey::new();
        key.set_propagation_phase(PropagationPhase::Capture);
        let weak_key = Rc::downgrade(self);
        let submit_key = Rc::clone(&do_submit);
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
                    submit_key(None);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        text_view.add_controller(key);

        refresh_contextual();
        window.set_child(Some(&card));
        window.present();
        text_view.grab_focus();
        *self.active_window.borrow_mut() = Some(window);
        (self.on_activity_changed)();
    }

    pub fn on_state_updated(&self, state: &bot_glance_shared::ipc::UiStateSnapshot) {
        if let Some(lbl) = self.target_btn_label.borrow().as_ref() {
            lbl.set_label(&target_label(&state.prompt_target));
        }
    }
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

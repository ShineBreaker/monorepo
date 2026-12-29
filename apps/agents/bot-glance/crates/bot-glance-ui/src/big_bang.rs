//! 大爆炸（Big Bang）按需弹窗：零 `jieba-rs`、零堆词典常驻内存。
//!
//! 使用内置静态二分表 [`crate::tokenizer`] 完成中英混排/URL/路径分块，支持词/句切换、
//! 点击多选、预览微调、一键复制、翻译/解释/总结/润色与唯一主按钮「发给智能体」。

use crate::displays;
use crate::icons::{self, Icon};
use crate::tokenizer::{segment_sentences, segment_words};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SegmentMode {
    Words,
    Sentences,
}
use bot_glance_core::i18n;
use bot_glance_shared::pet::geometry::displays as gd;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, EventControllerKey, FlowBox, Label, Orientation,
    PolicyType, ScrolledWindow, SelectionMode, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

const NAMESPACE: &str = "bot-glance-bigbang";
const SIZE: (i32, i32) = (512, 396);
const GAP: i32 = 8;

/// 拼装选中词块：英文/数字相邻补空格，中文直接拼接。
pub fn join_tokens(tokens: &[String], selected: &BTreeSet<usize>, source: &str) -> String {
    // 全选不经分词结果反推原文，避免吃掉标点、代码缩进和换行。
    if !tokens.is_empty() && selected.len() == tokens.len() {
        return source.to_owned();
    }
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if !selected.contains(&idx) {
            continue;
        }
        if !out.is_empty() {
            let prev_ascii = out
                .chars()
                .last()
                .is_some_and(|c| c.is_ascii_alphanumeric());
            let next_ascii = tok
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
            if prev_ascii && next_ascii {
                out.push(' ');
            }
        }
        out.push_str(tok);
    }
    out
}

pub struct BigBangHost {
    app: gtk4::Application,
    active_window: RefCell<Option<Window>>,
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
            app: app.clone(),
            active_window: RefCell::new(None),
            on_send_to_prompt,
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.active_window.borrow().is_some()
    }

    pub fn close(&self) {
        // destroy 和活跃状态回调都会同步重入，先释放借用。
        let window = self.active_window.take();
        if let Some(win) = window {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    /// 打开大爆炸弹窗；`initial_text` 为 `None` 时自动从主选区/剪贴板异步读取。
    pub fn open(self: &Rc<Self>, anchor: (i32, i32, i32, i32), initial_text: Option<String>) {
        if let Some(text) = initial_text {
            self.open_with_text(anchor, text);
            return;
        }
        let weak = Rc::downgrade(self);
        read_selection_or_clipboard(move |text| {
            if let Some(host) = weak.upgrade() {
                host.open_with_text(anchor, text);
            }
        });
    }

    pub fn open_with_text(self: &Rc<Self>, anchor: (i32, i32, i32, i32), raw_text: String) {
        self.close();

        let window = Window::builder()
            .application(&self.app)
            .title(i18n::t("wt.bigbang.title"))
            .decorated(false)
            .resizable(false)
            .default_width(SIZE.0)
            .default_height(SIZE.1)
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

        // 中部词块区
        let flow = FlowBox::new();
        flow.set_selection_mode(SelectionMode::None);
        flow.set_column_spacing(6);
        flow.set_row_spacing(6);
        flow.set_valign(Align::Start);

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .min_content_height(152)
            .build();
        scroll.set_child(Some(&flow));
        card.append(&scroll);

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

        // 底部动作栏：次按钮（全选 / 清空 / 复制） + 唯一主按钮（发给智能体）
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

        let source_text = Rc::new(RefCell::new(raw_text));
        let mode = Rc::new(Cell::new(SegmentMode::Words));
        let tokens: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let selected: Rc<RefCell<BTreeSet<usize>>> = Rc::new(RefCell::new(BTreeSet::new()));
        let chip_buttons: Rc<RefCell<Vec<Button>>> = Rc::new(RefCell::new(Vec::new()));

        let sync_preview = Rc::new({
            let source = Rc::clone(&source_text);
            let tokens = Rc::clone(&tokens);
            let selected = Rc::clone(&selected);
            let preview = preview.clone();
            let copy_btn = copy_btn.clone();
            let ask_btn = ask_btn.clone();
            move || {
                let text = join_tokens(&tokens.borrow(), &selected.borrow(), &source.borrow());
                preview.set_text(&text);
                let has = !text.trim().is_empty();
                copy_btn.set_sensitive(has);
                ask_btn.set_sensitive(has);
            }
        });

        let rebuild_chips = Rc::new({
            let flow = flow.clone();
            let source_text = Rc::clone(&source_text);
            let mode = Rc::clone(&mode);
            let tokens = Rc::clone(&tokens);
            let selected = Rc::clone(&selected);
            let chip_buttons = Rc::clone(&chip_buttons);
            let sync_preview = Rc::clone(&sync_preview);
            move || {
                while let Some(child) = flow.first_child() {
                    flow.remove(&child);
                }
                chip_buttons.borrow_mut().clear();
                selected.borrow_mut().clear();
                let src = source_text.borrow();
                let next_tokens = match mode.get() {
                    SegmentMode::Words => segment_words(&src),
                    SegmentMode::Sentences => segment_sentences(&src),
                };
                *tokens.borrow_mut() = next_tokens;
                let next_tokens = tokens.borrow();
                if next_tokens.is_empty() {
                    let empty = Label::new(Some(&i18n::t("wt.bigbang.empty")));
                    empty.add_css_class("bg-muted");
                    empty.set_margin_top(24);
                    flow.insert(&empty, -1);
                    sync_preview();
                    return;
                }
                for (idx, tok) in next_tokens.iter().enumerate() {
                    let btn = Button::with_label(tok);
                    btn.add_css_class("bg-chip");
                    btn.add_css_class("is-selected");
                    selected.borrow_mut().insert(idx);
                    let sel = Rc::clone(&selected);
                    let sp = Rc::clone(&sync_preview);
                    btn.connect_clicked(move |b| {
                        let mut set = sel.borrow_mut();
                        if set.contains(&idx) {
                            set.remove(&idx);
                            b.remove_css_class("is-selected");
                        } else {
                            set.insert(idx);
                            b.add_css_class("is-selected");
                        }
                        drop(set);
                        sp();
                    });
                    chip_buttons.borrow_mut().push(btn.clone());
                    flow.insert(&btn, -1);
                }
                sync_preview();
            }
        });

        // 词 / 句模式切换
        words_btn.connect_clicked({
            let mode = Rc::clone(&mode);
            let words_btn = words_btn.clone();
            let sents_btn = sents_btn.clone();
            let rebuild = Rc::clone(&rebuild_chips);
            move |_| {
                mode.set(SegmentMode::Words);
                words_btn.add_css_class("is-active");
                sents_btn.remove_css_class("is-active");
                rebuild();
            }
        });
        sents_btn.connect_clicked({
            let mode = Rc::clone(&mode);
            let words_btn = words_btn.clone();
            let sents_btn = sents_btn.clone();
            let rebuild = Rc::clone(&rebuild_chips);
            move |_| {
                mode.set(SegmentMode::Sentences);
                sents_btn.add_css_class("is-active");
                words_btn.remove_css_class("is-active");
                rebuild();
            }
        });

        // 全选 / 清空
        select_all_btn.connect_clicked({
            let chip_buttons = Rc::clone(&chip_buttons);
            let selected = Rc::clone(&selected);
            let sync_preview = Rc::clone(&sync_preview);
            move |_| {
                let mut set = selected.borrow_mut();
                for (i, b) in chip_buttons.borrow().iter().enumerate() {
                    set.insert(i);
                    b.add_css_class("is-selected");
                }
                drop(set);
                sync_preview();
            }
        });
        clear_btn.connect_clicked({
            let chip_buttons = Rc::clone(&chip_buttons);
            let selected = Rc::clone(&selected);
            let sync_preview = Rc::clone(&sync_preview);
            move |_| {
                selected.borrow_mut().clear();
                for b in chip_buttons.borrow().iter() {
                    b.remove_css_class("is-selected");
                }
                sync_preview();
            }
        });

        // 复制
        copy_btn.connect_clicked({
            let preview = preview.clone();
            let feedback = feedback.clone();
            move |_| {
                let text = preview.text().to_string();
                if let Some(display) = gdk::Display::default() {
                    display.clipboard().set_text(&text);
                    feedback.set_label(&i18n::t("wt.bigbang.copied"));
                }
            }
        });

        // 快捷 AI 动作按钮
        for (icon, label) in [
            (Icon::Translate, i18n::t("wt.bigbang.action_translate")),
            (Icon::Explain, i18n::t("wt.bigbang.action_explain")),
            (Icon::Summarize, i18n::t("wt.bigbang.action_summarize")),
            (Icon::Polish, i18n::t("wt.bigbang.action_polish")),
        ] {
            let btn = icons::pill_button(icon, &label, "bg-chip");
            let preview = preview.clone();
            let on_send = Rc::clone(&self.on_send_to_prompt);
            let weak_self = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                let text = preview.text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                let prompt = i18n::t_args(
                    "wt.bigbang.action_prompt",
                    &[("action", &label), ("text", &text)],
                );
                if let Some(h) = weak_self.upgrade() {
                    h.close();
                }
                on_send(prompt);
            });
            ai_row.append(&btn);
        }
        ai_row.append(&feedback);
        card.append(&ai_row);
        card.append(&footer);

        // 主按钮：发给智能体
        ask_btn.connect_clicked({
            let preview = preview.clone();
            let on_send = Rc::clone(&self.on_send_to_prompt);
            let weak_self = Rc::downgrade(self);
            move |_| {
                let text = preview.text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                if let Some(h) = weak_self.upgrade() {
                    h.close();
                }
                on_send(text);
            }
        });

        // 允许手动编辑预览框后直接启用按钮
        preview.connect_changed({
            let copy_btn = copy_btn.clone();
            let ask_btn = ask_btn.clone();
            move |e| {
                let has = !e.text().trim().is_empty();
                copy_btn.set_sensitive(has);
                ask_btn.set_sensitive(has);
            }
        });

        let key = EventControllerKey::new();
        let weak_esc = Rc::downgrade(self);
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gdk::Key::Escape {
                if let Some(h) = weak_esc.upgrade() {
                    h.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        rebuild_chips();
        window.set_child(Some(&card));
        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |win| {
            if let Some(host) = weak_close.upgrade() {
                if host.active_window.borrow().as_ref() == Some(win) {
                    host.close();
                }
            }
            glib::Propagation::Stop
        });
        self.active_window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();
    }
}

/// 无键盘焦点的 Wayland 面板可能收不到选区通知，沿用旧版 wl-paste 回退。
/// stdout 必须与进程退出并行读取，否则长文本会填满管道。
async fn wayland_clipboard() -> String {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return String::new();
    }
    for args in [
        &["wl-paste", "--primary", "--no-newline", "--type", "text"][..],
        &["wl-paste", "--no-newline", "--type", "text"][..],
    ] {
        let argv = args.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>();
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(child) = gio::Subprocess::newv(&argv, flags) else {
            break;
        };
        let result = glib::future_with_timeout(
            std::time::Duration::from_millis(750),
            child.communicate_utf8_future(None),
        )
        .await;
        match result {
            Ok(Ok((Some(text), _))) if child.is_successful() && !text.trim().is_empty() => {
                return text.trim().to_owned();
            }
            Err(_) => child.force_exit(),
            _ => {}
        }
    }
    String::new()
}

/// 优先主选区，其次普通剪贴板；只在两者均无文本时调用外部工具。
pub fn read_selection_or_clipboard(on_ready: impl FnOnce(String) + 'static) {
    let Some(display) = gdk::Display::default() else {
        on_ready(String::new());
        return;
    };
    let cb = Rc::new(RefCell::new(Some(on_ready)));
    let primary = display.primary_clipboard();
    let clipboard = display.clipboard();
    primary.read_text_async(None::<&gio::Cancellable>, move |res| {
        if let Ok(Some(text)) = res {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                if let Some(f) = cb.borrow_mut().take() {
                    f(trimmed.to_owned());
                }
                return;
            }
        }
        clipboard.read_text_async(None::<&gio::Cancellable>, move |res| {
            let text = res
                .ok()
                .flatten()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default();
            if let Some(f) = cb.take() {
                if text.is_empty() {
                    glib::spawn_future_local(async move {
                        f(wayland_clipboard().await);
                    });
                } else {
                    f(text);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_all_roundtrips_punctuation_and_line_breaks() {
        let source = "今天下午三点开会，测试桌面助手。\n  Wayland 123";
        let tokens = segment_words(source);
        assert_eq!(
            join_tokens(&tokens, &(0..tokens.len()).collect(), source),
            source
        );
        assert_eq!(
            join_tokens(&tokens, &BTreeSet::from([1, 2]), source),
            "下午三点"
        );
        assert_eq!(join_tokens(&tokens, &BTreeSet::new(), source), "");
    }
}

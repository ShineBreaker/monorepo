//! 主窗口的状态页：连接中与重试中的柔和提示，以及 5 次重试都失败后的错误页。

use crate::i18n::{self, Locale, LocalizedMessage};
use gtk4::prelude::*;
use gtk4::{Align, Box, Button, Label, Orientation, Spinner};

/// 竖排居中的提示：转圈或标题、说明、必要时一个「立即重试」；直接放在整页遮罩上。
pub struct StatusPage {
    pub widget: Box,
    pub(super) spinner: Spinner,
    pub(super) heading: Label,
    pub(super) detail: Label,
    pub(super) retry: Button,
}

impl StatusPage {
    /// `on_retry` 在用户点击「立即重试」时调用。
    pub fn new(on_retry: impl Fn() + 'static) -> Self {
        let spinner = Spinner::new();
        spinner.set_spinning(true);
        spinner.set_halign(Align::Center);
        let heading = Label::new(None);
        heading.add_css_class("title-2");
        heading.set_halign(Align::Center);
        let detail = Label::new(None);
        detail.set_wrap(true);
        detail.set_max_width_chars(48);
        detail.set_justify(gtk4::Justification::Center);
        detail.set_halign(Align::Center);
        let retry = Button::with_label(&i18n::t("mw.error.retry"));
        retry.add_css_class("suggested-action");
        retry.add_css_class("pill");
        retry.set_halign(Align::Center);
        retry.connect_clicked(move |_| on_retry());

        let widget = Box::new(Orientation::Vertical, 12);
        widget.set_halign(Align::Center);
        widget.set_valign(Align::Center);
        widget.append(&spinner);
        widget.append(&heading);
        widget.append(&detail);
        widget.append(&retry);
        let page = Self {
            widget,
            spinner,
            heading,
            detail,
            retry,
        };
        page.show_connecting(0);
        page
    }

    /// 第 `attempt` 次重试前的等待中；0 表示初次尝试。此间绝不显示错误。
    pub fn show_connecting(&self, attempt: usize) {
        self.spinner.set_visible(true);
        self.retry.set_visible(false);
        self.detail.set_visible(false);
        self.heading.set_label(&connecting_text(attempt));
    }

    /// 出错了：说明是哪一类、为什么，并给出「立即重试」。
    pub fn show_failed(&self, heading: &str, message: &LocalizedMessage) {
        self.spinner.set_visible(false);
        self.retry.set_visible(true);
        self.detail.set_visible(true);
        self.heading.set_label(heading);
        self.detail.set_label(&message.render(i18n::active()));
    }
}

/// 按指定语言生成「连接中」文案：attempt 为 0 是初次尝试，1..=5 是第 k/5 次重试。
pub fn connecting_text_in(locale: Locale, attempt: usize) -> String {
    if attempt == 0 {
        i18n::t_in(locale, "mw.connect.connecting")
    } else {
        let attempt = attempt.to_string();
        let max = crate::retry::MAX_RETRIES.to_string();
        i18n::t_args_in(
            locale,
            "mw.connect.retrying",
            &[("attempt", attempt.as_str()), ("max", max.as_str())],
        )
    }
}

/// 「连接中」文案（当前生效语言）。
pub fn connecting_text(attempt: usize) -> String {
    connecting_text_in(i18n::active(), attempt)
}

/// 重试期间盖在 WebUI 顶部的细条，不遮挡内容。
pub struct StatusBar {
    pub widget: Label,
}

impl StatusBar {
    pub fn new() -> Self {
        let widget = Label::new(None);
        widget.add_css_class("dsh-status-bar");
        widget.set_halign(Align::Center);
        widget.set_valign(Align::Start);
        widget.set_visible(false);
        Self { widget }
    }

    pub fn show_connecting(&self, attempt: usize) {
        self.widget.set_label(&connecting_text(attempt));
        self.widget.set_visible(true);
    }

    pub fn hide(&self) {
        self.widget.set_visible(false);
    }
}

#[cfg(test)]
mod tests {
    use super::{connecting_text, connecting_text_in, StatusBar, StatusPage};
    use crate::i18n::{self, Locale, LocalizedMessage};
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn the_caption_counts_retries_out_of_five() {
        assert_eq!(connecting_text_in(Locale::ZhCn, 0), "正在连接 dsh web…");
        assert_eq!(connecting_text_in(Locale::En, 0), "Connecting to dsh web…");
        assert_eq!(
            connecting_text_in(Locale::ZhCn, 1),
            "正在连接 dsh web · 第 1/5 次重试"
        );
        assert_eq!(
            connecting_text_in(Locale::En, 1),
            "Connecting to dsh web · retry 1/5"
        );
        assert_eq!(
            connecting_text_in(Locale::ZhCn, 5),
            "正在连接 dsh web · 第 5/5 次重试"
        );
        assert_eq!(
            connecting_text_in(Locale::En, 5),
            "Connecting to dsh web · retry 5/5"
        );
        assert_eq!(connecting_text(0), connecting_text_in(Locale::ZhCn, 0));
    }

    /// 重试期间只有转圈和计数，错误与按钮要到最后一次重试失败才出现。
    #[test]
    fn the_error_and_the_retry_button_only_appear_after_the_last_retry() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            // 计数要共享：Cell 是按值复制的，闭包必须拿着同一份。
            let clicks = Rc::new(Cell::new(0));
            let clicked = Rc::clone(&clicks);
            let page = StatusPage::new(move || clicked.set(clicked.get() + 1));
            assert!(
                !page.widget.has_css_class("dsh-status-card"),
                "the status prompt sits directly on the page scrim"
            );

            for attempt in 0..=crate::retry::MAX_RETRIES {
                page.show_connecting(attempt);
                assert!(page.spinner.get_visible(), "still connecting");
                assert!(
                    !page.retry.get_visible(),
                    "no retry button while connecting"
                );
                assert!(!page.detail.get_visible(), "no error text while connecting");
                assert_eq!(page.heading.label().as_str(), connecting_text(attempt));
            }

            page.show_failed(
                &i18n::t("mw.error.bridge_failed"),
                &LocalizedMessage::new("mw.auth.not_found").text("path", "/x/launch-url"),
            );
            assert!(!page.spinner.get_visible());
            assert!(page.retry.get_visible());
            assert_eq!(
                page.retry.label().as_deref(),
                Some(i18n::t("mw.error.retry").as_str())
            );
            assert_eq!(
                page.heading.label().as_str(),
                i18n::t_in(Locale::ZhCn, "mw.error.bridge_failed")
            );
            assert_eq!(
                i18n::t_in(Locale::En, "mw.error.bridge_failed"),
                "Cannot connect to dsh web"
            );
            assert!(
                page.detail.label().contains("launch-url"),
                "the user must see what went wrong"
            );
            // 连上了却起不来页面是另一回事，标题不能再说「无法连接」。
            page.show_failed(
                &i18n::t("mw.error.page_failed"),
                &LocalizedMessage::new("mw.webview.dynamic")
                    .text("error", "cannot resolve the host"),
            );
            assert_eq!(
                page.heading.label().as_str(),
                i18n::t_in(Locale::ZhCn, "mw.error.page_failed")
            );
            assert_eq!(
                i18n::t_in(Locale::En, "mw.error.page_failed"),
                "Cannot open the DSH page"
            );
            page.retry.emit_clicked();
            assert_eq!(clicks.get(), 1);
        });
    }

    #[test]
    fn the_status_bar_is_hidden_until_a_connection_is_being_retried() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let bar = StatusBar::new();
            assert!(!bar.widget.get_visible());
            bar.show_connecting(3);
            assert!(bar.widget.get_visible());
            assert_eq!(bar.widget.label().as_str(), connecting_text(3));
            bar.hide();
            assert!(!bar.widget.get_visible());
        });
    }
}

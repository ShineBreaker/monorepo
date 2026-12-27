//! 页 3「助手与交互」：长按拖动阈值、完成提醒停留时长，以及仅在 DSH 启用时渐进披露的
//! DSH 原生会话默认项（即时原子写入并热生效；Bot 切换已统一收归「后端与插件」与 Quick Prompt）。

use super::model::save_error_line;
use super::{
    connect_entry_save, heading_label, muted_label, page_shell, row_divider, section_card,
    setting_row,
};
use crate::i18n;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct AssistantPage {
    root: gtk4::Box,
    dsh_prompt_card: gtk4::Box,
    updating: Rc<Cell<bool>>,
    cwd_entry: gtk4::Entry,
    auto_session: gtk4::SpinButton,
    long_press: gtk4::SpinButton,
    done_toast: gtk4::SpinButton,
    feedback: gtk4::Label,
}

impl AssistantPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        {
            let config = crate::current_config();
            let (root, content) = page_shell(
                &i18n::t("wt.settings.assistant_title"),
                &i18n::t("wt.settings.assistant_description"),
            );

            // 一、通用交互与提醒（左标签/说明 + 右对齐控件）。
            let interaction_card = section_card();
            interaction_card.append(&heading_label(&i18n::t(
                "wt.settings.assistant_interaction_title",
            )));
            let long_press = gtk4::SpinButton::with_range(120.0, 1500.0, 10.0);
            long_press.set_value(config.widget.long_press_ms as f64);
            long_press.set_numeric(true);
            long_press.set_width_chars(5);
            long_press.set_size_request(132, -1);
            interaction_card.append(&setting_row(
                &i18n::t("wt.settings.assistant_long_press_label"),
                Some(&i18n::t("wt.settings.assistant_long_press_note")),
                &long_press,
            ));

            interaction_card.append(&row_divider());
            let done_toast = gtk4::SpinButton::with_range(0.0, 60.0, 1.0);
            done_toast.set_value(config.widget.done_toast_secs as f64);
            done_toast.set_numeric(true);
            done_toast.set_width_chars(5);
            done_toast.set_size_request(132, -1);
            interaction_card.append(&setting_row(
                &i18n::t("wt.settings.assistant_done_toast_label"),
                Some(&i18n::t("wt.settings.assistant_toast_note")),
                &done_toast,
            ));
            content.append(&interaction_card);

            // 二、DSH 原生会话默认项（仅在 DSH 启用时渐进披露）。
            let dsh_prompt_card = section_card();
            dsh_prompt_card.append(&heading_label(&i18n::t(
                "wt.settings.assistant_dsh_section_title",
            )));

            let cwd_entry = gtk4::Entry::new();
            cwd_entry.add_css_class("dsh-settings-entry");
            cwd_entry.set_size_request(260, -1);
            cwd_entry.set_placeholder_text(Some(&i18n::t("wt.settings.assistant_cwd_placeholder")));
            cwd_entry.set_text(&config.pet.default_cwd);
            dsh_prompt_card.append(&setting_row(
                &i18n::t("wt.settings.assistant_cwd_label"),
                Some(&i18n::t("wt.settings.assistant_cwd_note")),
                &cwd_entry,
            ));

            dsh_prompt_card.append(&row_divider());
            let auto_session = gtk4::SpinButton::with_range(60.0, 86400.0, 60.0);
            auto_session.set_value(config.pet.auto_new_session_secs as f64);
            auto_session.set_numeric(true);
            auto_session.set_width_chars(5);
            auto_session.set_size_request(132, -1);
            dsh_prompt_card.append(&setting_row(
                &i18n::t("wt.settings.assistant_auto_session_label"),
                Some(&i18n::t("wt.settings.assistant_auto_session_note")),
                &auto_session,
            ));
            content.append(&dsh_prompt_card);

            let feedback = muted_label("");
            feedback.set_visible(false);
            content.append(&feedback);

            let page = Rc::new(Self {
                root: root.clone(),
                dsh_prompt_card,
                updating,
                cwd_entry,
                auto_session,
                long_press,
                done_toast,
                feedback,
            });
            page.install_interactions();
            page.refresh();
            page
        }
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    fn install_interactions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        {
            let page = weak.clone();
            let entry = self.cwd_entry.clone();
            let save = move || {
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = entry.text().trim().to_owned();
                if crate::current_config().pet.default_cwd == value {
                    return;
                }
                match crate::update_config(|config| config.pet.default_cwd = value.clone()) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        entry.set_text(&crate::current_config().pet.default_cwd);
                        page.show_error(
                            &i18n::t("wt.settings.assistant_dsh_section_title"),
                            &detail,
                        );
                    }
                }
            };
            connect_entry_save(&self.cwd_entry, save.clone());
            let focus = gtk4::EventControllerFocus::new();
            focus.connect_leave(move |_| save());
            self.cwd_entry.add_controller(focus);
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.auto_session.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = spin.value().round().clamp(1.0, 86400.0) as u64;
                match crate::update_config(|config| {
                    config.pet.auto_new_session_secs = value;
                }) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        let persistent = crate::current_config();
                        page.revert_spin(spin, persistent.pet.auto_new_session_secs as f64);
                        page.show_error(
                            &i18n::t("wt.settings.assistant_dsh_section_title"),
                            &detail,
                        );
                    }
                }
            });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.long_press.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = spin.value().round().clamp(50.0, 2000.0) as u64;
                match crate::update_config(|config| config.widget.long_press_ms = value) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        let persistent = crate::current_config();
                        page.revert_spin(spin, persistent.widget.long_press_ms as f64);
                        page.show_error(
                            &i18n::t("wt.settings.assistant_interaction_title"),
                            &detail,
                        );
                    }
                }
            });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.done_toast.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = spin.value().round().clamp(0.0, 60.0) as u64;
                match crate::update_config(|config| config.widget.done_toast_secs = value) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        let persistent = crate::current_config();
                        page.revert_spin(spin, persistent.widget.done_toast_secs as f64);
                        page.show_error(
                            &i18n::t("wt.settings.assistant_interaction_title"),
                            &detail,
                        );
                    }
                }
            });
        }
    }

    /// 页面显示时按当前配置刷新控件值。
    pub fn refresh(self: &Rc<Self>) {
        let config = crate::current_config();
        self.updating.set(true);
        if self.cwd_entry.text() != config.pet.default_cwd {
            self.cwd_entry.set_text(&config.pet.default_cwd);
        }
        self.auto_session
            .set_value(config.pet.auto_new_session_secs as f64);
        self.long_press
            .set_value(config.widget.long_press_ms as f64);
        self.done_toast
            .set_value(config.widget.done_toast_secs as f64);
        self.updating.set(false);
        self.dsh_prompt_card
            .set_visible(config.backends.dsh.enabled);
        self.feedback.set_visible(false);
    }

    fn revert_spin(&self, spin: &gtk4::SpinButton, value: f64) {
        self.updating.set(true);
        spin.set_value(value);
        self.updating.set(false);
    }

    fn show_saved(&self) {
        self.feedback.remove_css_class("dsh-settings-error");
        self.feedback.add_css_class("dsh-settings-muted");
        self.feedback.set_label(&i18n::t("wt.settings.saved"));
        self.feedback.set_visible(true);
    }

    fn show_error(&self, section: &str, detail: &str) {
        self.feedback.remove_css_class("dsh-settings-muted");
        self.feedback.add_css_class("dsh-settings-error");
        self.feedback.set_label(&save_error_line(section, detail));
        self.feedback.set_visible(true);
    }
}

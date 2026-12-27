//! 页 3「助手与交互」：Quick Prompt 默认工作目录、自动新会话间隔、长按拖动阈值、
//! 完成 Toast 停留时长与 DS-Bot 绑定等助手交互默认项（即时原子写入配置）。

use super::model::save_error_line;
use super::{
    connect_entry_save, heading_label, inline_label, muted_label, page_shell, section_card,
};
use crate::i18n;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct AssistantPage {
    root: gtk4::Box,
    prompt_card: gtk4::Box,
    ds_bot_card: gtk4::Box,
    updating: Rc<Cell<bool>>,
    cwd_entry: gtk4::Entry,
    auto_session: gtk4::SpinButton,
    long_press: gtk4::SpinButton,
    done_toast: gtk4::SpinButton,
    ds_bot_switch: gtk4::Switch,
    ds_bot_id_entry: gtk4::Entry,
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

            // Quick Prompt 会话默认项。
            let prompt_card = section_card();
            prompt_card.append(&heading_label(&i18n::t(
                "wt.settings.assistant_prompt_title",
            )));

            let cwd_label = inline_label(&i18n::t("wt.settings.assistant_cwd_label"));
            let cwd_entry = gtk4::Entry::new();
            cwd_entry.add_css_class("dsh-settings-entry");
            cwd_entry.set_placeholder_text(Some(&i18n::t("wt.settings.assistant_cwd_placeholder")));
            cwd_entry.set_text(&config.pet.default_cwd);
            prompt_card.append(&cwd_label);
            prompt_card.append(&cwd_entry);
            prompt_card.append(&muted_label(&i18n::t("wt.settings.assistant_cwd_note")));

            let session_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            session_row.append(&inline_label(&i18n::t(
                "wt.settings.assistant_auto_session_label",
            )));
            let auto_session = gtk4::SpinButton::with_range(60.0, 86400.0, 60.0);
            auto_session.set_value(config.pet.auto_new_session_secs as f64);
            auto_session.set_numeric(true);
            session_row.append(&auto_session);
            prompt_card.append(&session_row);
            prompt_card.append(&muted_label(&i18n::t(
                "wt.settings.assistant_auto_session_note",
            )));
            content.append(&prompt_card);

            // 交互与提醒。
            let interaction_card = section_card();
            interaction_card.append(&heading_label(&i18n::t(
                "wt.settings.assistant_interaction_title",
            )));
            let press_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            press_row.append(&inline_label(&i18n::t(
                "wt.settings.assistant_long_press_label",
            )));
            let long_press = gtk4::SpinButton::with_range(120.0, 1500.0, 10.0);
            long_press.set_value(config.widget.long_press_ms as f64);
            long_press.set_numeric(true);
            press_row.append(&long_press);
            interaction_card.append(&press_row);

            let toast_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            toast_row.append(&inline_label(&i18n::t(
                "wt.settings.assistant_done_toast_label",
            )));
            let done_toast = gtk4::SpinButton::with_range(0.0, 60.0, 1.0);
            done_toast.set_value(config.widget.done_toast_secs as f64);
            done_toast.set_numeric(true);
            toast_row.append(&done_toast);
            interaction_card.append(&toast_row);
            interaction_card.append(&muted_label(&i18n::t("wt.settings.assistant_toast_note")));
            content.append(&interaction_card);

            // DS-Bot 绑定（气泡/交互默认项）。
            let ds_bot_card = section_card();
            ds_bot_card.append(&heading_label(&i18n::t(
                "wt.settings.assistant_ds_bot_title",
            )));
            let ds_bot_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            ds_bot_row.add_css_class("dsh-settings-switch-row");
            let ds_bot_text = inline_label(&i18n::t("wt.settings.assistant_ds_bot_switch"));
            ds_bot_text.set_hexpand(true);
            let ds_bot_switch = gtk4::Switch::new();
            ds_bot_switch.add_css_class("dsh-settings-switch");
            ds_bot_switch.set_active(config.pet.ds_bot_enabled);
            ds_bot_row.append(&ds_bot_text);
            ds_bot_row.append(&ds_bot_switch);
            ds_bot_card.append(&ds_bot_row);

            let id_label = inline_label(&i18n::t("wt.settings.assistant_ds_bot_id_label"));
            let ds_bot_id_entry = gtk4::Entry::new();
            ds_bot_id_entry.add_css_class("dsh-settings-entry");
            ds_bot_id_entry.set_placeholder_text(Some(&i18n::t(
                "wt.settings.assistant_ds_bot_id_placeholder",
            )));
            ds_bot_id_entry.set_text(&config.pet.ds_bot_id);
            ds_bot_card.append(&id_label);
            ds_bot_card.append(&ds_bot_id_entry);
            ds_bot_card.append(&muted_label(&i18n::t("wt.settings.assistant_ds_bot_note")));
            content.append(&ds_bot_card);

            let feedback = muted_label(&i18n::t("wt.settings.assistant_hot_save_note"));
            content.append(&feedback);

            let page = Rc::new(Self {
                root: root.clone(),
                prompt_card,
                ds_bot_card,
                updating,
                cwd_entry,
                auto_session,
                long_press,
                done_toast,
                ds_bot_switch,
                ds_bot_id_entry,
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
        // 默认工作目录：失焦或回车保存，改动即时进入 DSH 桥路由。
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
                        page.show_error(&i18n::t("wt.settings.assistant_prompt_title"), &detail);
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
                        page.show_error(&i18n::t("wt.settings.assistant_prompt_title"), &detail);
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
                let value = spin.value().round().clamp(0.0, u64::MAX as f64) as u64;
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
                let value = spin.value().round().clamp(0.0, 3600.0) as u64;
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
        {
            let page = weak.clone();
            self.ds_bot_switch.connect_active_notify(move |switch| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                if page.updating.get() {
                    return;
                }
                let active = switch.is_active();
                match crate::update_config(|config| config.pet.ds_bot_enabled = active) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        page.revert_switch(switch, crate::current_config().pet.ds_bot_enabled);
                        page.show_error(&i18n::t("wt.settings.assistant_ds_bot_title"), &detail);
                    }
                }
            });
        }
        {
            let page = weak.clone();
            let entry = self.ds_bot_id_entry.clone();
            let save = move || {
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = entry.text().trim().to_owned();
                if crate::current_config().pet.ds_bot_id == value {
                    return;
                }
                match crate::update_config(|config| config.pet.ds_bot_id = value.clone()) {
                    Ok(_) => page.show_saved(),
                    Err(detail) => {
                        entry.set_text(&crate::current_config().pet.ds_bot_id);
                        page.show_error(&i18n::t("wt.settings.assistant_ds_bot_title"), &detail);
                    }
                }
            };
            connect_entry_save(&self.ds_bot_id_entry, save.clone());
            let focus = gtk4::EventControllerFocus::new();
            focus.connect_leave(move |_| save());
            self.ds_bot_id_entry.add_controller(focus);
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
        self.ds_bot_switch.set_active(config.pet.ds_bot_enabled);
        if self.ds_bot_id_entry.text() != config.pet.ds_bot_id {
            self.ds_bot_id_entry.set_text(&config.pet.ds_bot_id);
        }
        self.updating.set(false);
        // 仅 DSH 启用时展示 DSH / DS-Bot 专属配置，纯 Alma 用户不看到绑定表单。
        let dsh_enabled = config.backends.dsh.enabled;
        self.prompt_card.set_visible(dsh_enabled);
        self.ds_bot_card.set_visible(dsh_enabled);
        self.feedback.remove_css_class("dsh-settings-error");
        self.feedback.add_css_class("dsh-settings-muted");
        self.feedback
            .set_label(&i18n::t("wt.settings.assistant_hot_save_note"));
    }

    fn revert_spin(&self, spin: &gtk4::SpinButton, value: f64) {
        self.updating.set(true);
        spin.set_value(value);
        self.updating.set(false);
    }

    fn revert_switch(&self, switch: &gtk4::Switch, active: bool) {
        self.updating.set(true);
        switch.set_active(active);
        self.updating.set(false);
    }

    fn show_saved(&self) {
        self.feedback.remove_css_class("dsh-settings-error");
        self.feedback.add_css_class("dsh-settings-muted");
        self.feedback.set_label(&i18n::t("wt.settings.saved"));
    }

    fn show_error(&self, section: &str, detail: &str) {
        self.feedback.remove_css_class("dsh-settings-muted");
        self.feedback.add_css_class("dsh-settings-error");
        self.feedback.set_label(&save_error_line(section, detail));
    }
}

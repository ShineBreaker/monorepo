//! 页 5「助手与交互」：交互速览、长按拖动阈值、完成提醒停留时长，以及仅在 DSH 启用时渐进
//! 披露的 DSH 原生会话默认项（即时原子写入并热生效；Bot 切换已统一收归「后端与插件」与 Quick Prompt）。

use super::model::save_error_line;
use super::{
    body_label, connect_entry_save, icon_tile, muted_label, page_shell, row_divider, section_card,
    section_header, setting_row, settings_entry, settings_spin_button,
};
use crate::i18n;
use crate::icons::Icon;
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
    overview_press: gtk4::Label,
    overview_toast: gtk4::Label,
    feedback: gtk4::Label,
}

impl AssistantPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        {
            let config = crate::current_config();
            let (root, content) = page_shell(
                Icon::Sliders,
                &i18n::t("wt.settings.assistant_title"),
                &i18n::t("wt.settings.assistant_description"),
            );

            // 一、交互速览：两块大图标图示卡，只讲清两个关键交互，不重复放输入控件。
            let overview_card = section_card();
            overview_card.append(&section_header(
                Icon::Sparkle,
                &i18n::t("wt.settings.assistant_overview_title"),
                None,
            ));
            let overview_tiles = gtk4::Box::new(gtk4::Orientation::Horizontal, 18);
            overview_tiles.set_halign(gtk4::Align::Fill);
            let (press_tile, overview_press) = overview_tile(Icon::Mouse);
            let (toast_tile, overview_toast) = overview_tile(Icon::Bell);
            overview_tiles.append(&press_tile);
            overview_tiles.append(&toast_tile);
            overview_card.append(&overview_tiles);
            content.append(&overview_card);

            // 二、通用交互与提醒（左图标/标签/说明 + 右对齐控件）。
            let interaction_card = section_card();
            interaction_card.append(&section_header(
                Icon::Companion,
                &i18n::t("wt.settings.assistant_interaction_title"),
                None,
            ));
            let long_press = settings_spin_button(120.0, 1500.0, 10.0);
            long_press.set_value(config.widget.long_press_ms as f64);
            interaction_card.append(&setting_row(
                Icon::Mouse,
                &i18n::t("wt.settings.assistant_long_press_label"),
                Some(&i18n::t("wt.settings.assistant_long_press_note")),
                &long_press,
            ));

            interaction_card.append(&row_divider());
            let done_toast = settings_spin_button(0.0, 60.0, 1.0);
            done_toast.set_value(config.widget.done_toast_secs as f64);
            interaction_card.append(&setting_row(
                Icon::Bell,
                &i18n::t("wt.settings.assistant_done_toast_label"),
                Some(&i18n::t("wt.settings.assistant_toast_note")),
                &done_toast,
            ));
            content.append(&interaction_card);

            // 三、DSH 原生会话默认项（仅在 DSH 启用时渐进披露）。
            let dsh_prompt_card = section_card();
            dsh_prompt_card.append(&section_header(
                Icon::Session,
                &i18n::t("wt.settings.assistant_dsh_section_title"),
                None,
            ));

            let cwd_entry = settings_entry();
            cwd_entry.set_placeholder_text(Some(&i18n::t("wt.settings.assistant_cwd_placeholder")));
            cwd_entry.set_text(&config.pet.default_cwd);
            dsh_prompt_card.append(&setting_row(
                Icon::Folder,
                &i18n::t("wt.settings.assistant_cwd_label"),
                Some(&i18n::t("wt.settings.assistant_cwd_note")),
                &cwd_entry,
            ));

            dsh_prompt_card.append(&row_divider());
            let auto_session = settings_spin_button(60.0, 86400.0, 60.0);
            auto_session.set_value(config.pet.auto_new_session_secs as f64);
            dsh_prompt_card.append(&setting_row(
                Icon::Clock,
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
                overview_press,
                overview_toast,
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
        self.sync_overview(&config);
        self.feedback.set_visible(false);
    }

    /// 交互速览跟随当前配置实时改写两句图示文案。
    fn sync_overview(&self, config: &crate::config::Config) {
        self.overview_press.set_label(&i18n::t_args(
            "wt.settings.assistant_overview_press",
            &[("ms", &config.widget.long_press_ms.to_string())],
        ));
        self.overview_toast.set_label(&i18n::t_args(
            "wt.settings.assistant_overview_toast",
            &[("secs", &config.widget.done_toast_secs.to_string())],
        ));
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
        self.sync_overview(&crate::current_config());
    }

    fn show_error(&self, section: &str, detail: &str) {
        self.feedback.remove_css_class("dsh-settings-muted");
        self.feedback.add_css_class("dsh-settings-error");
        self.feedback.set_label(&save_error_line(section, detail));
        self.feedback.set_visible(true);
    }
}

/// 交互速览里的单块图示：大图标底座 + 一句当前生效的交互说明。
fn overview_tile(icon: Icon) -> (gtk4::Box, gtk4::Label) {
    let tile = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    tile.set_hexpand(true);
    tile.set_valign(gtk4::Align::Start);
    tile.append(&icon_tile(icon, 22, 44, "dsh-settings-row-icon"));
    let caption = body_label("");
    tile.append(&caption);
    (tile, caption)
}

#[cfg(test)]
mod tests {
    use super::AssistantPage;
    use crate::i18n;
    use gtk4::prelude::*;

    /// 控件与速览文案都读回当前配置，两处数字不打架；DSH 卡片按启用状态渐进披露。
    #[test]
    fn assistant_page_shows_overview_and_reads_back_settings() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = AssistantPage::new();
            let config = crate::current_config();
            assert_eq!(page.long_press.value() as u64, config.widget.long_press_ms);
            assert_eq!(
                page.done_toast.value() as u64,
                config.widget.done_toast_secs
            );
            assert_eq!(
                page.auto_session.value() as u64,
                config.pet.auto_new_session_secs
            );
            assert_eq!(
                page.overview_press.label(),
                i18n::t_args(
                    "wt.settings.assistant_overview_press",
                    &[("ms", &config.widget.long_press_ms.to_string())],
                )
            );
            assert_eq!(
                page.overview_toast.label(),
                i18n::t_args(
                    "wt.settings.assistant_overview_toast",
                    &[("secs", &config.widget.done_toast_secs.to_string())],
                )
            );
            assert_eq!(
                page.dsh_prompt_card.is_visible(),
                config.backends.dsh.enabled
            );
        });
    }
}

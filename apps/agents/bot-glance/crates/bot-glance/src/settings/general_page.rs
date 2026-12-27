//! 页 4「通用」：界面语言分段选择、DSH 主窗口偏好（仅启用 DSH 且启用 `dsh-webview` 时显示）、
//! 配置与日志目录操作，以及带实时汇总反馈的后端重探测。

use super::model::{error_line, save_error_line, status_badge};
use super::{
    body_label, heading_label, muted_label, open_with_default_app, page_shell, row_divider,
    secondary_button, section_card, setting_row,
};
use crate::backend_runtime::{backend_display_name, RuntimeCommand, RuntimeOutcome};
use crate::i18n;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct GeneralPage {
    root: gtk4::Box,
    updating: Rc<Cell<bool>>,
    language_auto: gtk4::Button,
    language_zh: gtk4::Button,
    language_en: gtk4::Button,
    dsh_section: gtk4::Box,
    open_on_startup: gtk4::Switch,
    idle_destroy_enabled: gtk4::Switch,
    idle_destroy_secs: gtk4::SpinButton,
    config_path_label: gtk4::Label,
    logs_path_label: gtk4::Label,
    open_config_button: gtk4::Button,
    open_logs_button: gtk4::Button,
    redetect_button: gtk4::Button,
    feedback: gtk4::Label,
}

impl GeneralPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        {
            let config = crate::current_config();
            let (root, content) = page_shell(
                &i18n::t("wt.settings.general_title"),
                &i18n::t("wt.settings.general_description"),
            );

            // 一、界面语言。
            let language_card = section_card();
            let language_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            language_segmented.add_css_class("dsh-segmented");
            let language_auto = gtk4::Button::with_label(&i18n::t("wt.settings.language_auto"));
            let language_zh = gtk4::Button::with_label(&i18n::t("wt.settings.language_zh"));
            let language_en = gtk4::Button::with_label(&i18n::t("wt.settings.language_en"));
            language_segmented.append(&language_auto);
            language_segmented.append(&language_zh);
            language_segmented.append(&language_en);
            language_card.append(&setting_row(
                &i18n::t("wt.settings.language_title"),
                Some(&i18n::t("wt.settings.language_restart_note")),
                &language_segmented,
            ));
            content.append(&language_card);

            // 二、DSH 主窗口偏好（仅 dsh-webview 且 DSH 后端启用时显示）。
            let dsh_section = section_card();
            dsh_section.append(&heading_label(&i18n::t("wt.settings.dsh_window_title")));
            let open_on_startup = gtk4::Switch::new();
            open_on_startup.add_css_class("dsh-settings-switch");
            open_on_startup.set_active(config.main_window.open_on_startup);
            dsh_section.append(&setting_row(
                &i18n::t("wt.settings.dsh_open_on_startup"),
                None,
                &open_on_startup,
            ));

            dsh_section.append(&row_divider());
            let idle_destroy_enabled = gtk4::Switch::new();
            idle_destroy_enabled.add_css_class("dsh-settings-switch");
            idle_destroy_enabled.set_active(config.main_window.idle_destroy_enabled);
            dsh_section.append(&setting_row(
                &i18n::t("wt.settings.dsh_idle_destroy"),
                None,
                &idle_destroy_enabled,
            ));

            dsh_section.append(&row_divider());
            let idle_destroy_secs = gtk4::SpinButton::with_range(60.0, 86400.0, 60.0);
            idle_destroy_secs.set_value(config.main_window.idle_destroy_secs as f64);
            idle_destroy_secs.set_numeric(true);
            idle_destroy_secs.set_width_chars(5);
            idle_destroy_secs.set_size_request(132, -1);
            dsh_section.append(&setting_row(
                &i18n::t("wt.settings.dsh_idle_secs"),
                None,
                &idle_destroy_secs,
            ));
            content.append(&dsh_section);

            // 三、配置与日志目录 + 诊断动作。
            let info_card = section_card();
            info_card.append(&heading_label(&i18n::t("wt.settings.paths_title")));

            let open_config_button = secondary_button(&i18n::t("wt.settings.open_config_dir"));
            let config_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
            config_row.set_valign(gtk4::Align::Center);
            let config_info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            config_info.set_hexpand(true);
            config_info.append(&body_label(&i18n::t("wt.settings.config_path_label")));
            let config_path_label = muted_label(&config_path_text());
            config_path_label.add_css_class("dsh-settings-path");
            config_info.append(&config_path_label);
            config_row.append(&config_info);
            config_row.append(&open_config_button);
            info_card.append(&config_row);

            info_card.append(&row_divider());
            let open_logs_button = secondary_button(&i18n::t("wt.settings.open_logs"));
            let logs_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
            logs_row.set_valign(gtk4::Align::Center);
            let logs_info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            logs_info.set_hexpand(true);
            logs_info.append(&body_label(&i18n::t("wt.settings.logs_path_label")));
            let logs_path_label = muted_label(&logs_path_text());
            logs_path_label.add_css_class("dsh-settings-path");
            logs_info.append(&logs_path_label);
            logs_row.append(&logs_info);
            logs_row.append(&open_logs_button);
            info_card.append(&logs_row);

            info_card.append(&row_divider());
            let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            actions.set_valign(gtk4::Align::Center);
            let redetect_button = secondary_button(&i18n::t("wt.settings.redetect_backends"));
            let feedback = muted_label("");
            feedback.set_hexpand(true);
            feedback.set_visible(false);
            actions.append(&redetect_button);
            actions.append(&feedback);
            info_card.append(&actions);
            content.append(&info_card);

            let page = Rc::new(Self {
                root: root.clone(),
                updating,
                language_auto,
                language_zh,
                language_en,
                dsh_section,
                open_on_startup,
                idle_destroy_enabled,
                idle_destroy_secs,
                config_path_label,
                logs_path_label,
                open_config_button,
                open_logs_button,
                redetect_button,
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
        for (button, value) in [
            (&self.language_auto, "auto"),
            (&self.language_zh, "zh-CN"),
            (&self.language_en, "en"),
        ] {
            let page = weak.clone();
            let value = value.to_owned();
            button.connect_clicked(move |_| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                match crate::update_config(|config| config.ui.language = value.clone()) {
                    Ok(_) => {
                        page.refresh_language_controls();
                        page.set_feedback(&i18n::t("wt.settings.language_restart_note"), false);
                    }
                    Err(detail) => {
                        let section = i18n::t("wt.settings.language_title");
                        page.set_feedback(&save_error_line(&section, &detail), true);
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.open_on_startup.connect_active_notify(move |switch| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                if page.updating.get() {
                    return;
                }
                let active = switch.is_active();
                match crate::update_config(|config| config.main_window.open_on_startup = active) {
                    Ok(_) => page.set_feedback(&i18n::t("wt.settings.saved"), false),
                    Err(detail) => {
                        page.updating.set(true);
                        switch.set_active(crate::current_config().main_window.open_on_startup);
                        page.updating.set(false);
                        let section = i18n::t("wt.settings.dsh_window_title");
                        page.set_feedback(&save_error_line(&section, &detail), true);
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.idle_destroy_enabled
                .connect_active_notify(move |switch| {
                    let Some(page) = page.upgrade() else {
                        return;
                    };
                    if page.updating.get() {
                        return;
                    }
                    let active = switch.is_active();
                    match crate::update_config(|config| {
                        config.main_window.idle_destroy_enabled = active;
                    }) {
                        Ok(_) => page.set_feedback(&i18n::t("wt.settings.saved"), false),
                        Err(detail) => {
                            page.updating.set(true);
                            switch.set_active(
                                crate::current_config().main_window.idle_destroy_enabled,
                            );
                            page.updating.set(false);
                            let section = i18n::t("wt.settings.dsh_window_title");
                            page.set_feedback(&save_error_line(&section, &detail), true);
                        }
                    }
                });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.idle_destroy_secs.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                let Some(page) = page.upgrade() else {
                    return;
                };
                let value = spin.value().round().clamp(1.0, 86400.0) as u64;
                match crate::update_config(|config| config.main_window.idle_destroy_secs = value) {
                    Ok(_) => page.set_feedback(&i18n::t("wt.settings.saved"), false),
                    Err(detail) => {
                        updating.set(true);
                        spin.set_value(
                            crate::current_config().main_window.idle_destroy_secs as f64,
                        );
                        updating.set(false);
                        let section = i18n::t("wt.settings.dsh_window_title");
                        page.set_feedback(&save_error_line(&section, &detail), true);
                    }
                }
            });
        }
        self.open_config_button.connect_clicked(move |_| {
            if let Ok(path) = crate::config::config_path() {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                    open_with_default_app(dir);
                }
            }
        });
        self.open_logs_button.connect_clicked(move |_| {
            if let Some(dir) = crate::logging::state_dir() {
                let _ = std::fs::create_dir_all(&dir);
                open_with_default_app(&dir);
            }
        });
        {
            let weak_page = weak.clone();
            self.redetect_button.connect_clicked(move |_| {
                let Some(page) = weak_page.upgrade() else {
                    return;
                };
                let Some(runtime) = crate::runtime() else {
                    page.set_feedback(&i18n::t("wt.settings.runtime_unavailable"), true);
                    return;
                };
                page.set_feedback(&i18n::t("wt.settings.detecting"), false);
                let weak = Rc::downgrade(&page);
                let callback: Rc<dyn Fn(RuntimeOutcome)> = Rc::new(move |outcome| {
                    let Some(page) = weak.upgrade() else {
                        return;
                    };
                    if let Some(error) = &outcome.error {
                        page.set_feedback(&error_line(error), true);
                        return;
                    }
                    let summary = outcome
                        .snapshot
                        .statuses
                        .iter()
                        .map(|status| {
                            let (_, badge) = status_badge(&status.detection, status.enabled);
                            format!("{} {badge}", backend_display_name(status.id))
                        })
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if summary.is_empty() {
                        page.set_feedback(&i18n::t("wt.settings.redetect_done"), false);
                    } else {
                        page.set_feedback(
                            &i18n::t_args("wt.settings.redetect_summary", &[("summary", &summary)]),
                            false,
                        );
                    }
                });
                runtime.dispatch(RuntimeCommand::DetectAll, callback);
            });
        }
    }

    fn refresh_language_controls(&self) {
        let config = crate::current_config();
        let language = config.ui.language.as_str();
        for (button, value) in [
            (&self.language_auto, "auto"),
            (&self.language_zh, "zh-CN"),
            (&self.language_en, "en"),
        ] {
            if language == value {
                button.add_css_class("is-active");
            } else {
                button.remove_css_class("is-active");
            }
        }
    }

    /// 页面显示时按当前配置刷新。
    pub fn refresh(self: &Rc<Self>) {
        let config = crate::current_config();
        self.refresh_language_controls();
        let dsh_window_visible = cfg!(feature = "dsh-webview") && config.backends.dsh.enabled;
        self.dsh_section.set_visible(dsh_window_visible);
        self.updating.set(true);
        self.open_on_startup
            .set_active(config.main_window.open_on_startup);
        self.idle_destroy_enabled
            .set_active(config.main_window.idle_destroy_enabled);
        self.idle_destroy_secs
            .set_value(config.main_window.idle_destroy_secs as f64);
        self.updating.set(false);
        let config_text = config_path_text();
        if self.config_path_label.label() != config_text {
            self.config_path_label.set_label(&config_text);
        }
        let logs_text = logs_path_text();
        if self.logs_path_label.label() != logs_text {
            self.logs_path_label.set_label(&logs_text);
        }
        self.feedback.set_visible(false);
    }

    fn set_feedback(&self, text: &str, error: bool) {
        if error {
            self.feedback.remove_css_class("dsh-settings-muted");
            self.feedback.add_css_class("dsh-settings-error");
        } else {
            self.feedback.remove_css_class("dsh-settings-error");
            self.feedback.add_css_class("dsh-settings-muted");
        }
        self.feedback.set_label(text);
        self.feedback.set_visible(!text.is_empty());
    }
}

fn config_path_text() -> String {
    crate::config::config_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| i18n::t("wt.settings.path_unavailable"))
}

fn logs_path_text() -> String {
    crate::logging::state_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| i18n::t("wt.settings.path_unavailable"))
}

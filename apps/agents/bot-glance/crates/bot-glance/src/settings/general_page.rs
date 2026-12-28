//! 页 6「通用与关于」：界面语言三选一、DSH 前端选择与启动行为（DSH 启用时显示）、
//! 配置与日志目录卡、关于卡，以及带实时汇总反馈的后端重探测。

use super::model::{error_line, save_error_line, status_badge};
use super::{
    body_label, heading_label, icon_tile, muted_label, open_with_default_app, page_shell,
    row_divider, section_card, section_header, setting_row, settings_switch, texture_preview,
};
use crate::backend_runtime::{RuntimeCommand, RuntimeOutcome};
use crate::i18n;
use crate::icons::{self, Icon};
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
    frontend_dropdown: gtk4::DropDown,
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
                Icon::Settings,
                &i18n::t("wt.settings.general_title"),
                &i18n::t("wt.settings.general_description"),
            );

            // 一、界面语言：三选一。
            let language_card = section_card();
            language_card.append(&section_header(
                Icon::Translate,
                &i18n::t("wt.settings.language_title"),
                Some(&i18n::t("wt.settings.language_restart_note")),
            ));
            let language_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            language_segmented.add_css_class("dsh-segmented");
            language_segmented.set_halign(gtk4::Align::Start);
            let language_auto = gtk4::Button::with_label(&i18n::t("wt.settings.language_auto"));
            let language_zh = gtk4::Button::with_label(&i18n::t("wt.settings.language_zh"));
            let language_en = gtk4::Button::with_label(&i18n::t("wt.settings.language_en"));
            language_segmented.append(&language_auto);
            language_segmented.append(&language_zh);
            language_segmented.append(&language_en);
            language_card.append(&language_segmented);
            content.append(&language_card);

            // 二、DSH 前端选择与启动行为（DSH 后端启用时显示）。
            let dsh_section = section_card();
            dsh_section.append(&section_header(
                Icon::OpenWindow,
                &i18n::t("wt.settings.dsh_frontend_title"),
                None,
            ));
            let frontend_dropdown = gtk4::DropDown::from_strings(crate::dsh_frontend::SUPPORTED);
            frontend_dropdown.set_valign(gtk4::Align::Center);
            frontend_dropdown.update_property(&[gtk4::accessible::Property::Label(&i18n::t(
                "wt.settings.dsh_frontend_label",
            ))]);
            dsh_section.append(&setting_row(
                Icon::Layers,
                &i18n::t("wt.settings.dsh_frontend_label"),
                Some(&i18n::t("wt.settings.dsh_frontend_help")),
                &frontend_dropdown,
            ));
            dsh_section.append(&row_divider());
            let open_on_startup = settings_switch();
            open_on_startup.set_active(config.dsh.open_on_startup);
            dsh_section.append(&setting_row(
                Icon::Refresh,
                &i18n::t("wt.settings.dsh_open_on_startup"),
                None,
                &open_on_startup,
            ));
            content.append(&dsh_section);

            // 三、配置与日志目录：行图标 + 可读路径 + 带图标打开按钮。
            let paths_card = section_card();
            paths_card.append(&section_header(
                Icon::Folder,
                &i18n::t("wt.settings.paths_title"),
                None,
            ));
            let open_config_button = icons::pill_button(
                Icon::Folder,
                &i18n::t("wt.settings.open_config_dir"),
                "dsh-btn-secondary",
            );
            let config_path_label = muted_label(&config_path_text());
            config_path_label.add_css_class("dsh-settings-path");
            paths_card.append(&path_row(
                Icon::File,
                &i18n::t("wt.settings.config_path_label"),
                &config_path_label,
                &open_config_button,
            ));
            paths_card.append(&row_divider());
            let open_logs_button = icons::pill_button(
                Icon::Folder,
                &i18n::t("wt.settings.open_logs"),
                "dsh-btn-secondary",
            );
            let logs_path_label = muted_label(&logs_path_text());
            logs_path_label.add_css_class("dsh-settings-path");
            paths_card.append(&path_row(
                Icon::File,
                &i18n::t("wt.settings.logs_path_label"),
                &logs_path_label,
                &open_logs_button,
            ));
            content.append(&paths_card);

            // 四、诊断：带图标的重探测按钮 + 实时汇总反馈。
            let diagnose_card = section_card();
            diagnose_card.append(&section_header(
                Icon::Wrench,
                &i18n::t("wt.settings.diagnose_title"),
                Some(&i18n::t("wt.settings.diagnose_note")),
            ));
            let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            actions.set_valign(gtk4::Align::Center);
            let redetect_button = icons::pill_button(
                Icon::Refresh,
                &i18n::t("wt.settings.redetect_backends"),
                "dsh-btn-secondary",
            );
            let feedback = muted_label("");
            feedback.set_hexpand(true);
            feedback.set_visible(false);
            actions.append(&redetect_button);
            actions.append(&feedback);
            diagnose_card.append(&actions);
            content.append(&diagnose_card);

            // 五、关于：应用图标 + 项目名 + 版本。
            let about_card = section_card();
            about_card.append(&section_header(
                Icon::Info,
                &i18n::t("wt.settings.about_title"),
                None,
            ));
            about_card.append(&about_row());
            content.append(&about_card);

            let page = Rc::new(Self {
                root: root.clone(),
                updating,
                language_auto,
                language_zh,
                language_en,
                dsh_section,
                open_on_startup,
                frontend_dropdown,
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
                match crate::update_config(|config| config.dsh.open_on_startup = active) {
                    Ok(_) => page.set_feedback(&i18n::t("wt.settings.saved"), false),
                    Err(detail) => {
                        page.updating.set(true);
                        switch.set_active(crate::current_config().dsh.open_on_startup);
                        page.updating.set(false);
                        let section = i18n::t("wt.settings.dsh_frontend_title");
                        page.set_feedback(&save_error_line(&section, &detail), true);
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.frontend_dropdown
                .connect_selected_notify(move |dropdown| {
                    let Some(page) = page.upgrade() else {
                        return;
                    };
                    if page.updating.get() {
                        return;
                    }
                    let Some(choice) = crate::dsh_frontend::SUPPORTED
                        .get(dropdown.selected() as usize)
                        .copied()
                    else {
                        return;
                    };
                    let choice = choice.to_owned();
                    match crate::update_config(|config| config.dsh.frontend = choice.clone()) {
                        Ok(_) => page.set_feedback(&i18n::t("wt.settings.saved"), false),
                        Err(detail) => {
                            let current = crate::current_config().dsh.frontend.clone();
                            let index = crate::dsh_frontend::SUPPORTED
                                .iter()
                                .position(|item| *item == current)
                                .unwrap_or(0) as u32;
                            page.updating.set(true);
                            dropdown.set_selected(index);
                            page.updating.set(false);
                            let section = i18n::t("wt.settings.dsh_frontend_title");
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
                            format!("{} {badge}", crate::backend_display_name(&status.id))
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
        self.dsh_section.set_visible(config.backends.dsh.enabled);
        self.updating.set(true);
        self.open_on_startup.set_active(config.dsh.open_on_startup);
        let frontend_index = crate::dsh_frontend::SUPPORTED
            .iter()
            .position(|item| *item == config.dsh.frontend.trim())
            .unwrap_or(0) as u32;
        self.frontend_dropdown.set_selected(frontend_index);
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

/// 目录卡里的一行：行图标 + 标题 + 可读路径（需随刷新改写，故由调用方持有标签）+ 打开按钮。
fn path_row(icon: Icon, title: &str, path: &gtk4::Label, action: &gtk4::Button) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    row.add_css_class("dsh-settings-switch-row");
    row.set_valign(gtk4::Align::Center);
    row.append(&icon_tile(icon, 18, 34, "dsh-settings-row-icon"));
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    text.append(&body_label(title));
    text.append(path);
    row.append(&text);
    action.set_valign(gtk4::Align::Center);
    row.append(action);
    row
}

/// 关于卡主体：应用图标 + 项目名 + 版本与一句话定位。
fn about_row() -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    row.add_css_class("dsh-settings-switch-row");
    row.set_valign(gtk4::Align::Center);
    row.append(&app_icon());
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    text.append(&heading_label(&i18n::t("wt.settings.nav_brand")));
    let version = i18n::t_args(
        "wt.settings.brand_version",
        &[("version", env!("CARGO_PKG_VERSION"))],
    );
    text.append(&muted_label(&format!(
        "{version} · {}",
        i18n::t("wt.settings.about_tagline")
    )));
    row.append(&text);
    row
}

/// 关于卡的应用图标：按 56px 等比绘制内嵌 PNG，解码失败时退回通用机器人图标。
fn app_icon() -> gtk4::Widget {
    let bytes = glib::Bytes::from_static(super::APP_ICON_PNG);
    gtk4::gdk::Texture::from_bytes(&bytes)
        .ok()
        .and_then(|texture| texture_preview(&texture, 56))
        .unwrap_or_else(|| icon_tile(Icon::Bot, 28, 56, "dsh-settings-page-icon").upcast())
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

#[cfg(test)]
mod tests {
    use super::GeneralPage;
    use gtk4::prelude::*;

    /// 语言三选一、DSH 前端偏好与目录卡都读回当前配置，路径标签不留空。
    #[test]
    fn general_page_reads_back_language_dsh_and_paths() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = GeneralPage::new();
            let config = crate::current_config();
            let language = config.ui.language.as_str();
            assert_eq!(
                page.language_auto.has_css_class("is-active"),
                language == "auto"
            );
            assert_eq!(
                page.language_zh.has_css_class("is-active"),
                language == "zh-CN"
            );
            assert_eq!(
                page.language_en.has_css_class("is-active"),
                language == "en"
            );
            assert_eq!(page.open_on_startup.is_active(), config.dsh.open_on_startup);
            assert_eq!(page.dsh_section.is_visible(), config.backends.dsh.enabled);
            let frontend_index = crate::dsh_frontend::SUPPORTED
                .iter()
                .position(|item| *item == config.dsh.frontend.trim())
                .unwrap_or(0) as u32;
            assert_eq!(page.frontend_dropdown.selected(), frontend_index);
            assert!(!page.config_path_label.label().is_empty());
            assert!(!page.logs_path_label.label().is_empty());
        });
    }
}

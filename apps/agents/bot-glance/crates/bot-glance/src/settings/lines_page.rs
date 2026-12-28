//! 页 5「台词包」：当前台词状态、外部 JSON 台词文件的选取与校验、可写场景/变量参考与示例。
//! 校验只走 `lines::validate_file`，不安装词库、不调用 `lines::render`，避免污染随机选句状态。

use super::pet_page::dynamic_row;
use super::{flow_box, muted_label, page_shell, secondary_button, section_card, section_header};
use crate::i18n;
use crate::icons::Icon;
use gtk4::prelude::*;
use std::rc::Rc;

pub struct LinesPage {
    root: gtk4::Box,
    lines_path_label: gtk4::Label,
    lines_choose_button: gtk4::Button,
    lines_clear_button: gtk4::Button,
    lines_status: gtk4::Label,
}

impl LinesPage {
    pub fn new() -> Rc<Self> {
        let (root, content) = page_shell(
            Icon::Quote,
            &i18n::t("wt.settings.lines_title"),
            &i18n::t("wt.settings.lines_page_description"),
        );

        // 一、当前台词包：内置还是外部文件，以及两个动作按钮。
        let status_card = section_card();
        status_card.append(&section_header(
            Icon::Quote,
            &i18n::t("wt.settings.lines_status_title"),
            Some(&i18n::t("wt.settings.lines_note")),
        ));
        let lines_path_label = muted_label("");
        lines_path_label.add_css_class("dsh-settings-path");
        let lines_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        lines_actions.set_valign(gtk4::Align::Center);
        let lines_choose_button = secondary_button(&i18n::t("wt.settings.lines_choose"));
        let lines_clear_button = secondary_button(&i18n::t("wt.settings.lines_builtin"));
        lines_actions.append(&lines_choose_button);
        lines_actions.append(&lines_clear_button);
        status_card.append(&dynamic_row(
            Icon::File,
            &i18n::t("wt.settings.lines_current_title"),
            &lines_path_label,
            &lines_actions,
        ));
        let lines_status = muted_label("");
        lines_status.set_visible(false);
        status_card.append(&lines_status);
        content.append(&status_card);

        // 二、示例：静态示例气泡 + 等宽代码块，给写台词包的人一个可抄的起点。
        let sample_card = section_card();
        sample_card.append(&section_header(
            Icon::Quote,
            &i18n::t("wt.settings.lines_sample_title"),
            Some(&i18n::t("wt.settings.lines_sample_note")),
        ));
        let sample = gtk4::Label::new(Some(&i18n::t("wt.settings.lines_sample_text")));
        sample.add_css_class("dsh-lines-sample");
        sample.set_xalign(0.0);
        sample.set_wrap(true);
        sample_card.append(&sample);
        let sample_code = gtk4::Label::new(Some(&i18n::t("wt.settings.lines_sample_code")));
        sample_code.add_css_class("dsh-lines-code");
        sample_code.set_xalign(0.0);
        sample_code.set_wrap(true);
        sample_card.append(&sample_code);
        content.append(&sample_card);

        // 三、可用场景与模板变量：一行小 chips，值直接来自语言目录。
        let reference_card = section_card();
        reference_card.append(&section_header(
            Icon::Info,
            &i18n::t("wt.settings.lines_reference_title"),
            None,
        ));
        reference_card.append(&muted_label(&i18n::t("wt.settings.lines_scenes_label")));
        let scenes_flow = flow_box();
        scenes_flow.set_max_children_per_line(8);
        for scene in tokens(&i18n::t("wt.settings.lines_scenes")) {
            scenes_flow.insert(&token_chip(&scene), -1);
        }
        reference_card.append(&scenes_flow);
        reference_card.append(&muted_label(&i18n::t("wt.settings.lines_vars_label")));
        let vars_flow = flow_box();
        vars_flow.set_max_children_per_line(8);
        for variable in tokens(&i18n::t("wt.settings.lines_vars")) {
            vars_flow.insert(&token_chip(&variable), -1);
        }
        reference_card.append(&vars_flow);
        reference_card.append(&muted_label(&i18n::t("wt.settings.lines_guide")));
        content.append(&reference_card);

        let page = Rc::new(Self {
            root: root.clone(),
            lines_path_label,
            lines_choose_button,
            lines_clear_button,
            lines_status,
        });
        page.install_interactions();
        page.refresh();
        page
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    fn install_interactions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        {
            let page = weak.clone();
            self.lines_choose_button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.choose_lines_file();
                }
            });
        }
        {
            let page = weak.clone();
            self.lines_clear_button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.clear_lines_file();
                }
            });
        }
    }

    /// 页面显示或配置变更后的刷新。
    pub fn refresh(self: &Rc<Self>) {
        let config = crate::current_config();
        self.refresh_lines_controls(&config);
    }

    fn refresh_lines_controls(&self, config: &crate::config::Config) {
        let path = &config.pet.lines_file;
        if path.is_empty() {
            self.lines_path_label
                .set_label(&i18n::t("wt.settings.lines_builtin_active"));
            self.lines_clear_button.set_sensitive(false);
        } else {
            self.lines_path_label.set_label(&i18n::t_args(
                "wt.settings.lines_current",
                &[("path", path)],
            ));
            self.lines_clear_button.set_sensitive(true);
        }
    }

    /// 原生文件选择器挑台词 JSON；校验失败保留旧设置并就地报错。
    fn choose_lines_file(self: &Rc<Self>) {
        let dialog = gtk4::FileDialog::builder()
            .title(i18n::t("wt.settings.lines_choose"))
            .modal(true)
            .build();
        let filter = gtk4::FileFilter::new();
        filter.set_name(Some(&i18n::t("wt.settings.lines_filter")));
        filter.add_suffix("json");
        let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&filter));
        let parent = self.root.root().and_downcast::<gtk4::Window>();
        let weak = Rc::downgrade(self);
        dialog.open(
            parent.as_ref(),
            None::<&gtk4::gio::Cancellable>,
            move |result| {
                let Some(page) = weak.upgrade() else {
                    return;
                };
                // 用户取消选择时 result 为 Err：不提示、不改动已保存的台词文件。
                let Ok(file) = result else { return };
                match file.path() {
                    Some(path) => page.apply_lines_file(path),
                    None => page.show_lines_status(&i18n::t("wt.settings.lines_unreadable"), true),
                }
            },
        );
    }

    fn apply_lines_file(self: &Rc<Self>, path: std::path::PathBuf) {
        let path_text = path.to_string_lossy().into_owned();
        if let Err(reason) = crate::pet::lines::validate_file(path_text.as_str()) {
            let text = i18n::t_args("wt.settings.lines_invalid", &[("reason", reason.as_str())]);
            self.show_lines_status(&text, true);
            // 校验失败不写入，界面仍显示原来那一份设置。
            self.refresh_lines_controls(&crate::current_config());
            return;
        }
        if crate::current_config().pet.lines_file == path_text {
            return;
        }
        let result = crate::update_config(|config| config.pet.lines_file = path_text.clone());
        self.refresh_lines_controls(&crate::current_config());
        match result {
            Ok(_) => self.show_lines_status(&i18n::t("wt.settings.lines_enabled"), false),
            Err(detail) => self.show_lines_status(&detail, true),
        }
    }

    fn clear_lines_file(self: &Rc<Self>) {
        if crate::current_config().pet.lines_file.is_empty() {
            return;
        }
        let result = crate::update_config(|config| config.pet.lines_file = String::new());
        self.refresh_lines_controls(&crate::current_config());
        match result {
            Ok(_) => self.show_lines_status(&i18n::t("wt.settings.lines_reset"), false),
            Err(detail) => self.show_lines_status(&detail, true),
        }
    }

    fn show_lines_status(&self, text: &str, is_error: bool) {
        self.lines_status.remove_css_class("dsh-settings-muted");
        self.lines_status.remove_css_class("dsh-settings-error");
        if is_error {
            self.lines_status.add_css_class("dsh-settings-error");
        } else {
            self.lines_status.add_css_class("dsh-settings-muted");
        }
        self.lines_status.set_label(text);
        self.lines_status.set_visible(!text.is_empty());
    }
}

/// 把语言目录里的空格分隔清单（已翻译的文本）拆成一个个词。
fn tokens(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// 只读的等宽参考 chip：不可点选，仅用于陈列场景名与模板变量。
fn token_chip(label: &str) -> gtk4::Label {
    let chip = gtk4::Label::new(Some(label));
    chip.add_css_class("dsh-chip-token");
    chip.set_valign(gtk4::Align::Center);
    chip
}

#[cfg(test)]
mod tests {
    use gtk4::prelude::*;

    #[test]
    fn lines_page_reads_back_the_saved_file() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = super::LinesPage::new();
            let config = crate::current_config();
            assert_eq!(
                page.lines_clear_button.is_sensitive(),
                !config.pet.lines_file.is_empty()
            );
            let shown = page.lines_path_label.label().to_string();
            if config.pet.lines_file.is_empty() {
                assert_eq!(shown, crate::i18n::t("wt.settings.lines_builtin_active"));
            } else {
                assert!(shown.contains(&config.pet.lines_file));
            }
        });
    }

    /// 场景与变量清单来自语言目录：拆出来的词必须是可用的场景名与变量形态。
    #[test]
    fn scene_and_variable_chips_come_from_the_catalogue() {
        let scenes = super::tokens(&crate::i18n::t("wt.settings.lines_scenes"));
        assert_eq!(scenes.len(), 11);
        assert!(scenes.iter().all(|scene| scene.contains('.')));
        let variables = super::tokens(&crate::i18n::t("wt.settings.lines_vars"));
        assert_eq!(variables.len(), 5);
        assert!(variables
            .iter()
            .all(|variable| variable.starts_with('{') && variable.ends_with('}')));
    }
}

//! 页 2「宠物与形象」：桌面助手形态（实时热切换：桌面宠物 / 极简徽章 / 隐藏）、
//! 已安装桌宠形象与图层位置、极简徽章外观，以及内置 Rust 桌宠素材下载与进度展示。

use super::model::save_error_line;
use super::{
    body_label, choice_card, connect_entry_save, flow_box, heading_label, icon_tile, muted_label,
    open_with_default_app, page_shell, row_divider, secondary_button, section_card, setting_row,
    settings_entry, settings_spin_button, settings_switch, settings_value_label, texture_preview,
};
use crate::config::CompanionMode;
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::pet::PetRoots;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct PetPage {
    root: gtk4::Box,
    content: gtk4::Box,
    form_card: gtk4::Box,
    pet_details_card: gtk4::Box,
    widget_card: gtk4::Box,
    assets_card: gtk4::Box,
    updating: Rc<Cell<bool>>,
    form_choices: Vec<(CompanionMode, gtk4::Button, gtk4::CenterBox)>,
    form_status: gtk4::Label,
    pets_flow: gtk4::FlowBox,
    pets_missing: gtk4::Box,
    pet_layer_overlay: gtk4::Button,
    pet_layer_top: gtk4::Button,
    balance_switch: gtk4::Switch,
    balance_url: gtk4::Entry,
    pet_positions_label: gtk4::Label,
    reset_pet_positions: gtk4::Button,
    widget_size: gtk4::SpinButton,
    widget_size_preview: gtk4::Box,
    widget_opacity: gtk4::Scale,
    widget_opacity_swatch: gtk4::Box,
    widget_opacity_value: gtk4::Label,
    widget_icon: gtk4::Entry,
    reset_widget_position: gtk4::Button,
    assets_status: gtk4::Label,
    assets_path: gtk4::Label,
    assets_button: gtk4::Button,
    assets_spinner: gtk4::Spinner,
    assets_progress: gtk4::Label,
    assets_error_box: gtk4::Box,
    assets_error_label: gtk4::Label,
    downloading: Rc<Cell<bool>>,
    preview_cache: RefCell<Option<(std::path::PathBuf, gtk4::gdk::Texture)>>,
}

#[derive(Clone, Default)]
struct AssetStatus {
    installed: bool,
    root: Option<std::path::PathBuf>,
    idle_count: usize,
}

enum DownloadEvent {
    Progress(usize, usize),
    Finished(Result<usize, i18n::LocalizedMessage>),
}

impl PetPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        let downloading = Rc::new(Cell::new(false));
        {
            let config = crate::current_config();
            let (root, content) = page_shell(
                &i18n::t("wt.settings.pet_title"),
                &i18n::t("wt.settings.pet_description"),
            );

            // 一、桌面助手形态：三张带图示的可选卡片 + 实时热切换。
            let form_card = section_card();
            form_card.append(&heading_label(&i18n::t("wt.settings.form_title")));
            form_card.append(&muted_label(&i18n::t("wt.settings.form_live_note")));
            let form_grid = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            form_grid.set_homogeneous(true);
            let mut form_choices = Vec::new();
            for (mode, icon, title_text, desc_text) in [
                (
                    CompanionMode::Pet,
                    Icon::Companion,
                    i18n::t("wt.settings.form_pet"),
                    i18n::t("wt.settings.form_pet_desc"),
                ),
                (
                    CompanionMode::Badge,
                    Icon::Badge,
                    i18n::t("wt.settings.form_badge"),
                    i18n::t("wt.settings.form_badge_desc"),
                ),
                (
                    CompanionMode::Hidden,
                    Icon::EyeOff,
                    i18n::t("wt.settings.form_hidden"),
                    i18n::t("wt.settings.form_hidden_desc"),
                ),
            ] {
                let content = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                content.set_valign(gtk4::Align::Start);
                content.append(&icon_tile(icon, 24, 44, "dsh-choice-icon"));
                let title_label = gtk4::Label::new(Some(&title_text));
                title_label.add_css_class("dsh-choice-title");
                title_label.set_xalign(0.0);
                content.append(&title_label);
                let desc_label = gtk4::Label::new(Some(&desc_text));
                desc_label.add_css_class("dsh-choice-desc");
                desc_label.set_xalign(0.0);
                desc_label.set_wrap(true);
                desc_label.set_max_width_chars(24);
                content.append(&desc_label);
                let (button, badge) = choice_card(&content, &title_text);
                button.set_hexpand(true);
                form_grid.append(&button);
                form_choices.push((mode, button, badge));
            }
            form_card.append(&form_grid);
            let form_status = muted_label("");
            form_status.set_visible(false);
            form_card.append(&form_status);

            // 二、桌宠形象、图层与位置（宠物模式可见）。
            let pet_details_card = section_card();
            pet_details_card.append(&heading_label(&i18n::t("wt.settings.pets_title")));
            let pets_flow = flow_box();
            pets_flow.set_max_children_per_line(4);
            let pets_missing = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            pets_missing.add_css_class("dsh-empty-state");
            pets_missing.set_valign(gtk4::Align::Center);
            pets_missing.append(&icon_tile(Icon::Companion, 22, 40, "dsh-choice-icon"));
            pets_missing.append(&muted_label(&i18n::t("wt.settings.pets_missing")));
            pets_missing.set_visible(false);
            pet_details_card.append(&pets_flow);
            pet_details_card.append(&pets_missing);

            pet_details_card.append(&row_divider());
            let layer_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            layer_segmented.add_css_class("dsh-segmented");
            let pet_layer_overlay = gtk4::Button::with_label(&i18n::t("wt.settings.layer_overlay"));
            let pet_layer_top = gtk4::Button::with_label(&i18n::t("wt.settings.layer_top"));
            layer_segmented.append(&pet_layer_overlay);
            layer_segmented.append(&pet_layer_top);
            pet_details_card.append(&setting_row(
                &i18n::t("wt.settings.pet_layer_title"),
                None,
                &layer_segmented,
            ));

            pet_details_card.append(&row_divider());
            let balance_switch = settings_switch();
            balance_switch.set_active(config.pet.balance_enabled);
            pet_details_card.append(&setting_row(
                &i18n::t("wt.settings.balance_enabled"),
                Some(&i18n::t("wt.settings.balance_enabled_note")),
                &balance_switch,
            ));

            pet_details_card.append(&row_divider());
            let balance_url = settings_entry();
            balance_url.set_hexpand(true);
            balance_url.set_width_chars(28);
            balance_url.set_max_width_chars(32);
            balance_url.set_text(&config.pet.magpie_url);
            balance_url
                .set_placeholder_text(Some(&i18n::t("wt.settings.balance_magpie_url_placeholder")));
            pet_details_card.append(&setting_row(
                &i18n::t("wt.settings.balance_magpie_url"),
                Some(&i18n::t("wt.settings.balance_magpie_url_note")),
                &balance_url,
            ));

            pet_details_card.append(&row_divider());
            let positions_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            positions_row.add_css_class("dsh-settings-switch-row");
            positions_row.set_valign(gtk4::Align::Center);
            let pet_positions_label = muted_label("");
            pet_positions_label.set_hexpand(true);
            let reset_pet_positions = secondary_button(&i18n::t("wt.settings.reset_pet_positions"));
            positions_row.append(&pet_positions_label);
            positions_row.append(&reset_pet_positions);
            pet_details_card.append(&positions_row);

            // 三、极简徽章外观（徽章模式可见）。
            let widget_card = section_card();
            widget_card.append(&heading_label(&i18n::t("wt.settings.widget_title")));
            let widget_size = settings_spin_button(32.0, 128.0, 2.0);
            widget_size.set_value(f64::from(config.widget.size));
            let widget_size_preview = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            widget_size_preview.add_css_class("dsh-size-preview");
            widget_size_preview.set_halign(gtk4::Align::Center);
            widget_size_preview.set_valign(gtk4::Align::Center);
            widget_size_preview.set_size_request(20, 20);
            let size_stage = preview_stage(&widget_size_preview);
            let size_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            size_controls.set_valign(gtk4::Align::Center);
            size_controls.append(&size_stage);
            size_controls.append(&widget_size);
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.widget_size"),
                Some(&i18n::t("wt.settings.widget_size_note")),
                &size_controls,
            ));

            widget_card.append(&row_divider());
            let widget_opacity =
                gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.4, 1.0, 0.02);
            widget_opacity.set_value(config.widget.opacity);
            widget_opacity.add_css_class("dsh-settings-scale");
            widget_opacity.set_hexpand(false);
            widget_opacity.set_size_request(160, -1);
            widget_opacity.set_draw_value(false);
            let widget_opacity_swatch = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            widget_opacity_swatch.add_css_class("dsh-opacity-swatch");
            widget_opacity_swatch.set_halign(gtk4::Align::Center);
            widget_opacity_swatch.set_valign(gtk4::Align::Center);
            widget_opacity_swatch.set_size_request(28, 28);
            widget_opacity_swatch.set_opacity(config.widget.opacity);
            let opacity_stage = preview_stage(&widget_opacity_swatch);
            let opacity_percent = opacity_percent_text(config.widget.opacity);
            let widget_opacity_value = settings_value_label(&i18n::t_args(
                "wt.settings.widget_opacity_value",
                &[("percent", &opacity_percent)],
            ));
            let opacity_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            opacity_controls.set_valign(gtk4::Align::Center);
            opacity_controls.append(&opacity_stage);
            opacity_controls.append(&widget_opacity);
            opacity_controls.append(&widget_opacity_value);
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.widget_opacity"),
                None,
                &opacity_controls,
            ));

            widget_card.append(&row_divider());
            let widget_icon = settings_entry();
            widget_icon.set_text(&config.widget.icon_path);
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.widget_icon"),
                None,
                &widget_icon,
            ));

            widget_card.append(&row_divider());
            let reset_widget_position =
                secondary_button(&i18n::t("wt.settings.reset_widget_position"));
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.reset_widget_position"),
                Some(&i18n::t("wt.settings.widget_restart_note")),
                &reset_widget_position,
            ));

            // 四、桌宠素材管理（缺素材时主 CTA 置顶，已安装时降级为紧凑次按钮）。
            let assets_card = section_card();
            let assets_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            assets_top.set_valign(gtk4::Align::Center);
            let assets_info = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            assets_info.set_hexpand(true);
            assets_info.append(&heading_label(&i18n::t("wt.settings.assets_title")));
            let assets_status = body_label("");
            let assets_path = muted_label("");
            assets_path.add_css_class("dsh-settings-path");
            assets_info.append(&assets_status);
            assets_info.append(&assets_path);

            let assets_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            assets_controls.set_valign(gtk4::Align::Center);
            let assets_spinner = gtk4::Spinner::new();
            assets_spinner.set_visible(false);
            assets_spinner.set_size_request(16, 16);
            let assets_button =
                gtk4::Button::with_label(&i18n::t("wt.settings.pet_assets_download"));
            assets_button.add_css_class("dsh-btn-primary");
            assets_button.set_size_request(132, -1);
            assets_controls.append(&assets_spinner);
            assets_controls.append(&assets_button);
            assets_top.append(&assets_info);
            assets_top.append(&assets_controls);
            assets_card.append(&assets_top);

            let assets_progress = muted_label("");
            assets_progress.set_visible(false);
            assets_card.append(&assets_progress);

            let assets_error_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            assets_error_box.add_css_class("dsh-settings-error-box");
            assets_error_box.set_visible(false);
            let assets_error_label = gtk4::Label::new(None);
            assets_error_label.add_css_class("dsh-settings-error");
            assets_error_label.set_xalign(0.0);
            assets_error_label.set_wrap(true);
            let err_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let view_logs = secondary_button(&i18n::t("wt.settings.view_logs"));
            view_logs.set_halign(gtk4::Align::Start);
            view_logs.connect_clicked(move |_| open_log_dir());
            err_actions.append(&view_logs);
            assets_error_box.append(&assets_error_label);
            assets_error_box.append(&err_actions);
            assets_card.append(&assets_error_box);

            content.append(&form_card);
            content.append(&assets_card);
            content.append(&pet_details_card);
            content.append(&widget_card);

            let page = Rc::new(Self {
                root: root.clone(),
                content,
                form_card,
                pet_details_card,
                widget_card,
                assets_card,
                updating,
                form_choices,
                form_status,
                pets_flow,
                pets_missing,
                pet_layer_overlay,
                pet_layer_top,
                balance_switch,
                balance_url,
                pet_positions_label,
                reset_pet_positions,
                widget_size,
                widget_size_preview,
                widget_opacity,
                widget_opacity_swatch,
                widget_opacity_value,
                widget_icon,
                reset_widget_position,
                assets_status,
                assets_path,
                assets_button,
                assets_spinner,
                assets_progress,
                assets_error_box,
                assets_error_label,
                downloading,
                preview_cache: RefCell::new(None),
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
        for (mode, button, _) in &self.form_choices {
            let page = weak.clone();
            let mode = *mode;
            button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| config.pet.set_companion_mode(mode)) {
                        Ok(_) => page_x.refresh(),
                        Err(detail) => {
                            page_x.refresh();
                            page_x.show_form_status_error(&detail);
                        }
                    }
                }
            });
        }
        for (button, layer) in [
            (&self.pet_layer_overlay, "overlay"),
            (&self.pet_layer_top, "top"),
        ] {
            let page = weak.clone();
            let layer = layer.to_owned();
            button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| config.pet.layer = layer.clone()) {
                        Ok(_) => page_x.refresh_layer_controls(),
                        Err(detail) => {
                            page_x.refresh_layer_controls();
                            page_x.show_form_status_error(&detail);
                        }
                    }
                }
            });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.balance_switch.connect_active_notify(move |switch| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let active = switch.is_active();
                if let Err(detail) =
                    crate::update_config(|config| config.pet.balance_enabled = active)
                {
                    updating.set(true);
                    switch.set_active(crate::current_config().pet.balance_enabled);
                    updating.set(false);
                    page_x.show_form_status_error(&detail);
                }
            });
        }
        {
            let page = weak.clone();
            let entry = self.balance_url.clone();
            let save = move || {
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let trimmed = entry.text().trim().to_owned();
                let normalized = if trimmed.is_empty() {
                    String::new()
                } else {
                    match super::model::validate_loopback_http_base_url(&trimmed) {
                        Ok(url) => url,
                        Err(message) => {
                            page_x.show_form_status_error(&message);
                            return;
                        }
                    }
                };
                if crate::current_config().pet.magpie_url == normalized {
                    return;
                }
                if let Err(detail) =
                    crate::update_config(|config| config.pet.magpie_url = normalized.clone())
                {
                    entry.set_text(&crate::current_config().pet.magpie_url);
                    page_x.show_form_status_error(&detail);
                }
            };
            connect_entry_save(&self.balance_url, save.clone());
            let focus = gtk4::EventControllerFocus::new();
            focus.connect_leave(move |_| save());
            self.balance_url.add_controller(focus);
        }
        {
            let page = weak.clone();
            self.reset_pet_positions.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.clear_pet_positions();
                }
            });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.widget_size.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let value = spin.value().round() as i32;
                page_x.update_size_preview(value);
                if let Err(detail) = crate::update_config(|config| config.widget.size = value) {
                    let persistent = crate::current_config().widget.size;
                    updating.set(true);
                    spin.set_value(f64::from(persistent));
                    updating.set(false);
                    page_x.update_size_preview(persistent);
                    page_x.show_form_status_error(&detail);
                }
            });
        }
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.widget_opacity.connect_value_changed(move |scale| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let value = scale.value();
                page_x.update_opacity_preview(value);
                if let Err(detail) = crate::update_config(|config| config.widget.opacity = value) {
                    let persistent = crate::current_config().widget.opacity;
                    updating.set(true);
                    scale.set_value(persistent);
                    updating.set(false);
                    page_x.update_opacity_preview(persistent);
                    page_x.show_form_status_error(&detail);
                }
            });
        }
        {
            let page = weak.clone();
            let entry = self.widget_icon.clone();
            let save = move || {
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let value = entry.text().trim().to_owned();
                if crate::current_config().widget.icon_path == value {
                    return;
                }
                if let Err(detail) =
                    crate::update_config(|config| config.widget.icon_path = value.clone())
                {
                    entry.set_text(&crate::current_config().widget.icon_path);
                    page_x.show_form_status_error(&detail);
                }
            };
            connect_entry_save(&self.widget_icon, save.clone());
            let focus = gtk4::EventControllerFocus::new();
            focus.connect_leave(move |_| save());
            self.widget_icon.add_controller(focus);
        }
        {
            let page = weak.clone();
            self.reset_widget_position.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| {
                        config.widget.pos_x = -1;
                        config.widget.pos_y = -1;
                    }) {
                        Ok(_) => page_x
                            .set_form_status(&i18n::t("wt.settings.widget_position_reset_hint")),
                        Err(detail) => page_x.show_form_status_error(&detail),
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.assets_button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.start_pet_assets_download();
                }
            });
        }
    }

    /// 页面显示或配置变更后的整体刷新。
    pub fn refresh(self: &Rc<Self>) {
        let config = crate::current_config();
        let assets = inspect_assets();
        self.refresh_form_controls(&config);
        self.refresh_visibility(&config, &assets);
        self.refresh_layer_controls();
        self.refresh_positions_label();
        self.refresh_widget_controls(&config);
        self.refresh_balance_controls(&config);
        self.refresh_pets(&config);
        self.refresh_assets_status(&assets);
    }

    fn refresh_visibility(&self, config: &crate::config::Config, assets: &AssetStatus) {
        let mode = config.pet.resolved_mode();
        self.pet_details_card
            .set_visible(mode == CompanionMode::Pet);
        self.widget_card.set_visible(mode == CompanionMode::Badge);
        self.assets_card.set_visible(mode != CompanionMode::Hidden);
        // 已有素材时让「已安装桌宠形象」排在前面；尚未下载素材时让「桌宠素材下载」置顶首屏。
        if assets.installed {
            self.content
                .reorder_child_after(&self.pet_details_card, Some(&self.form_card));
            self.content
                .reorder_child_after(&self.assets_card, Some(&self.pet_details_card));
        } else {
            self.content
                .reorder_child_after(&self.assets_card, Some(&self.form_card));
            self.content
                .reorder_child_after(&self.pet_details_card, Some(&self.assets_card));
        }
    }

    fn refresh_form_controls(&self, config: &crate::config::Config) {
        let mode = config.pet.resolved_mode();
        for (candidate, button, badge) in &self.form_choices {
            let selected = mode == *candidate;
            if selected {
                button.add_css_class("is-selected");
            } else {
                button.remove_css_class("is-selected");
            }
            badge.set_visible(selected);
        }
        self.form_status.set_visible(false);
    }

    fn set_form_status(&self, text: &str) {
        self.form_status.remove_css_class("dsh-settings-error");
        self.form_status.add_css_class("dsh-settings-muted");
        self.form_status.set_label(text);
        self.form_status.set_visible(!text.is_empty());
    }

    fn show_form_status_error(&self, detail: &str) {
        self.form_status.remove_css_class("dsh-settings-muted");
        self.form_status.add_css_class("dsh-settings-error");
        let section = i18n::t("wt.settings.pet_title");
        self.form_status
            .set_label(&save_error_line(&section, detail));
        self.form_status.set_visible(true);
    }

    fn refresh_layer_controls(&self) {
        let config = crate::current_config();
        if config.pet.layer == "top" {
            self.pet_layer_top.add_css_class("is-active");
            self.pet_layer_overlay.remove_css_class("is-active");
        } else {
            self.pet_layer_overlay.add_css_class("is-active");
            self.pet_layer_top.remove_css_class("is-active");
        }
    }

    fn refresh_positions_label(&self) {
        let config = crate::current_config();
        let count = config.pet.positions.len();
        if count == 0 {
            self.pet_positions_label
                .set_label(&i18n::t("wt.settings.pet_positions_none"));
            self.reset_pet_positions.set_sensitive(false);
        } else {
            self.pet_positions_label.set_label(&i18n::t_args(
                "wt.settings.pet_positions_count",
                &[("count", &count.to_string())],
            ));
            self.reset_pet_positions.set_sensitive(true);
        }
    }

    fn clear_pet_positions(self: &Rc<Self>) {
        let Ok(path) = crate::config::config_path() else {
            self.show_form_status_error(&i18n::t("wt.settings.path_unavailable"));
            return;
        };
        let config = crate::current_config();
        let ids: Vec<String> = config.pet.positions.keys().cloned().collect();
        for id in ids {
            if let Err(error) = crate::config::clear_pet_position(&path, &id) {
                self.refresh_positions_label();
                self.show_form_status_error(&error.to_string());
                return;
            }
        }
        match crate::reload_configuration_checked() {
            Ok(_) => {
                self.refresh_positions_label();
                self.set_form_status(&i18n::t("wt.settings.saved"));
            }
            Err(detail) => {
                self.refresh_positions_label();
                self.show_form_status_error(&detail);
            }
        }
    }

    fn refresh_widget_controls(&self, config: &crate::config::Config) {
        self.updating.set(true);
        self.widget_size.set_value(f64::from(config.widget.size));
        self.widget_opacity.set_value(config.widget.opacity);
        self.update_size_preview(config.widget.size);
        self.update_opacity_preview(config.widget.opacity);
        if self.widget_icon.text() != config.widget.icon_path {
            self.widget_icon.set_text(&config.widget.icon_path);
        }
        self.updating.set(false);
    }

    fn refresh_balance_controls(&self, config: &crate::config::Config) {
        self.updating.set(true);
        self.balance_switch.set_active(config.pet.balance_enabled);
        if self.balance_url.text() != config.pet.magpie_url {
            self.balance_url.set_text(&config.pet.magpie_url);
        }
        self.updating.set(false);
    }

    fn update_size_preview(&self, size: i32) {
        let clamped = size.clamp(32, 128);
        let diameter = (12.0 + f64::from(clamped - 32) / 96.0 * 28.0).round() as i32;
        self.widget_size_preview
            .set_size_request(diameter, diameter);
    }

    fn update_opacity_preview(&self, opacity: f64) {
        let clamped = opacity.clamp(0.0, 1.0);
        self.widget_opacity_swatch.set_opacity(clamped);
        let percent = opacity_percent_text(clamped);
        self.widget_opacity_value.set_label(&i18n::t_args(
            "wt.settings.widget_opacity_value",
            &[("percent", &percent)],
        ));
    }

    fn preview_texture(&self, root: &std::path::Path) -> Option<gtk4::gdk::Texture> {
        let candidate = ["logo.png", "main-character.png"]
            .iter()
            .map(|name| root.join(name))
            .find(|path| path.is_file())?;
        if let Some((path, texture)) = self.preview_cache.borrow().as_ref() {
            if path == &candidate {
                return Some(texture.clone());
            }
        }
        let texture = gtk4::gdk::Texture::from_filename(&candidate).ok()?;
        *self.preview_cache.borrow_mut() = Some((candidate, texture.clone()));
        Some(texture)
    }

    fn refresh_pets(self: &Rc<Self>, config: &crate::config::Config) {
        while let Some(child) = self.pets_flow.first_child() {
            self.pets_flow.remove(&child);
        }
        let Some((pets, assets_root)) = installed_pets(config) else {
            self.pets_flow.set_visible(false);
            self.pets_missing.set_visible(true);
            return;
        };
        self.pets_missing.set_visible(false);
        self.pets_flow.set_visible(true);
        let selected = config.pet.selected.trim().to_owned();
        let preview = self.preview_texture(&assets_root);
        let add_button = |label: &str,
                          value: String,
                          preview: Option<gtk4::gdk::Texture>,
                          placeholder: Icon|
         -> gtk4::Button {
            let content = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            content.set_valign(gtk4::Align::Start);
            let thumb = gtk4::CenterBox::new();
            thumb.add_css_class("dsh-pet-thumb");
            thumb.set_size_request(64, 64);
            if let Some(texture) = preview
                .as_ref()
                .and_then(|texture| texture_preview(texture, 56))
            {
                thumb.set_center_widget(Some(&texture));
            } else {
                thumb.set_center_widget(Some(&icons::widget(placeholder, 28)));
            }
            content.append(&thumb);
            let label_widget = gtk4::Label::new(Some(label));
            label_widget.add_css_class("dsh-pet-card-title");
            label_widget.set_xalign(0.5);
            label_widget.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            label_widget.set_max_width_chars(10);
            content.append(&label_widget);
            let (button, badge) = choice_card(&content, label);
            button.add_css_class("dsh-pet-card");
            button.set_size_request(112, -1);
            if selected == value {
                button.add_css_class("is-selected");
                badge.set_visible(true);
            }
            let page = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                match crate::update_config(|config| config.pet.selected = value.clone()) {
                    Ok(_) => {
                        let config = crate::current_config();
                        page.refresh_pets(&config);
                    }
                    Err(detail) => {
                        let config = crate::current_config();
                        page.refresh_pets(&config);
                        page.show_form_status_error(&detail);
                    }
                }
            });
            button
        };
        self.pets_flow.insert(
            &add_button(
                &i18n::t("wt.settings.pets_all"),
                String::new(),
                None,
                Icon::Sparkle,
            ),
            -1,
        );
        for pet in pets {
            let label = if pet.name.trim().is_empty() {
                pet.id.clone()
            } else {
                pet.name.clone()
            };
            self.pets_flow.insert(
                &add_button(&label, pet.id.clone(), preview.clone(), Icon::Companion),
                -1,
            );
        }
    }

    fn refresh_assets_status(&self, status: &AssetStatus) {
        let version = crate::pet::download::DSH_PET_VERSION;
        if status.installed {
            self.assets_status.set_label(&i18n::t_args(
                "wt.settings.assets_installed_short",
                &[
                    ("version", version),
                    ("count", &status.idle_count.to_string()),
                ],
            ));
            self.assets_button.remove_css_class("dsh-btn-primary");
            self.assets_button.add_css_class("dsh-btn-secondary");
        } else {
            self.assets_status.set_label(&i18n::t_args(
                "wt.settings.assets_missing_short",
                &[("version", version)],
            ));
            self.assets_button.remove_css_class("dsh-btn-secondary");
            self.assets_button.add_css_class("dsh-btn-primary");
        }
        if let Some(root) = &status.root {
            self.assets_path.set_label(&root.display().to_string());
            self.assets_path.set_visible(true);
        } else {
            self.assets_path
                .set_label(&i18n::t("wt.settings.assets_root_unavailable"));
            self.assets_path.set_visible(true);
        }
        if !self.downloading.get() {
            let label = if status.installed {
                i18n::t("wt.settings.pet_assets_update")
            } else {
                i18n::t("wt.settings.pet_assets_download")
            };
            self.assets_button.set_label(&label);
        }
    }

    fn start_pet_assets_download(self: &Rc<Self>) {
        if self.downloading.replace(true) {
            return;
        }
        let Some(target) = crate::pet::assets::managed_root() else {
            self.downloading.set(false);
            self.show_assets_error(&i18n::t("wt.settings.assets_root_unavailable"));
            return;
        };
        self.assets_button.set_sensitive(false);
        self.assets_button
            .set_label(&i18n::t("wt.settings.pet_assets_downloading"));
        self.assets_spinner.set_visible(true);
        self.assets_spinner.start();
        self.assets_progress.set_label("");
        self.assets_progress.set_visible(false);
        self.assets_error_box.set_visible(false);

        let (sender, receiver) = async_channel::unbounded::<DownloadEvent>();
        let spawned = std::thread::Builder::new()
            .name("pet-assets-download".to_owned())
            .spawn(move || {
                let progress_tx = sender.clone();
                let result = crate::pet::download::download_blocking(&target, |done, total| {
                    let _ = progress_tx.try_send(DownloadEvent::Progress(done, total));
                });
                let _ = sender.send_blocking(DownloadEvent::Finished(result));
            });
        if let Err(error) = spawned {
            self.downloading.set(false);
            self.assets_spinner.stop();
            self.assets_spinner.set_visible(false);
            self.assets_button.set_sensitive(true);
            self.show_assets_error(&i18n::t_args(
                "wt.settings.pet_assets_failed",
                &[("reason", &error.to_string())],
            ));
            return;
        }
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let mut finished = false;
            while let Ok(event) = receiver.recv().await {
                let Some(page) = weak.upgrade() else {
                    return;
                };
                match event {
                    DownloadEvent::Progress(done, total) => {
                        page.assets_progress.remove_css_class("dsh-settings-error");
                        page.assets_progress
                            .remove_css_class("dsh-settings-success");
                        page.assets_progress.set_label(&i18n::t_args(
                            "wt.settings.pet_assets_progress",
                            &[("done", &done.to_string()), ("total", &total.to_string())],
                        ));
                        page.assets_progress.set_visible(true);
                    }
                    DownloadEvent::Finished(result) => {
                        finished = true;
                        page.finish_assets_download(Ok(result));
                        break;
                    }
                }
            }
            if !finished {
                if let Some(page) = weak.upgrade() {
                    page.finish_assets_download(Err(()));
                }
            }
        });
    }

    fn finish_assets_download(
        self: &Rc<Self>,
        result: Result<Result<usize, i18n::LocalizedMessage>, ()>,
    ) {
        self.downloading.set(false);
        self.assets_spinner.stop();
        self.assets_spinner.set_visible(false);
        self.assets_button.set_sensitive(true);
        self.refresh();
        match result {
            Ok(Ok(count)) => {
                self.assets_progress.set_label(&i18n::t_args(
                    "wt.settings.pet_assets_downloaded",
                    &[("count", &count.to_string())],
                ));
                self.assets_progress.remove_css_class("dsh-settings-error");
                self.assets_progress.add_css_class("dsh-settings-success");
                self.assets_progress.set_visible(true);
                crate::promote_to_native_pet_if_available();
            }
            Ok(Err(reason)) => {
                let detail = reason.render(i18n::active());
                self.show_assets_error(&i18n::t_args(
                    "wt.settings.pet_assets_failed",
                    &[("reason", &detail)],
                ));
            }
            Err(()) => {
                let text = i18n::t_args(
                    "wt.settings.pet_assets_failed",
                    &[("reason", &i18n::t("wt.settings.pet_assets_worker_lost"))],
                );
                self.show_assets_error(&text);
            }
        }
    }

    fn show_assets_error(&self, text: &str) {
        self.assets_progress.set_label("");
        self.assets_progress.set_visible(false);
        self.assets_error_label.set_label(text);
        self.assets_error_box.set_visible(true);
    }
}

fn opacity_percent_text(opacity: f64) -> String {
    ((opacity.clamp(0.0, 1.0) * 100.0).round() as i64).to_string()
}

fn preview_stage(child: &impl IsA<gtk4::Widget>) -> gtk4::CenterBox {
    let stage = gtk4::CenterBox::new();
    stage.add_css_class("dsh-preview-stage");
    stage.set_size_request(64, 48);
    stage.set_center_widget(Some(child));
    stage
}

fn installed_pets(
    config: &crate::config::Config,
) -> Option<(
    Vec<crate::pet::config::PetInstanceConfig>,
    std::path::PathBuf,
)> {
    let managed = crate::pet::assets::managed_root();
    let assets = crate::pet::assets::locate_with_managed(
        &config.dsh.home,
        &config.pet.assets_dir,
        managed.as_deref(),
    )?;
    let root = assets.root;
    let managed_selected = managed
        .as_deref()
        .is_some_and(|managed| managed == root.as_path());
    let user_root = if managed_selected {
        root.clone()
    } else {
        bot_glance_core::pet::user_root(
            &config.dsh.home,
            std::env::var("DSH_PET_DATA_DIR").ok().as_deref(),
        )
    };
    let roots = PetRoots {
        package_root: root.clone(),
        user_root,
    };
    let merged = crate::pet::config::read_all_config(&roots, true).ok()?;
    Some((crate::pet::config::flatten_pets(&merged), root))
}

fn inspect_assets() -> AssetStatus {
    let Some(root) = crate::pet::assets::managed_root() else {
        return AssetStatus::default();
    };
    match crate::pet::assets::load_assets(&root) {
        Ok(assets) => AssetStatus {
            installed: true,
            root: Some(root),
            idle_count: assets.idle.len(),
        },
        Err(_) => AssetStatus {
            installed: false,
            root: Some(root),
            idle_count: 0,
        },
    }
}

fn open_log_dir() {
    let Some(dir) = crate::logging::state_dir() else {
        log::warn!("log directory is unavailable");
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    open_with_default_app(&dir);
}

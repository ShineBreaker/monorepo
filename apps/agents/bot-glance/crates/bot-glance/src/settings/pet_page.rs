//! 页 2「宠物与形象」：桌面助手形态（实时热切换：桌面宠物 / 极简徽章 / 隐藏）、
//! 已安装桌宠形象与图层位置、额度来源与提醒（显示目标、提醒范围、低额档位、耗尽/回满开关）、
//! 外部台词 JSON 的选取与校验、极简徽章外观，以及内置 Rust 桌宠素材下载与进度展示。

use super::model::save_error_line;
use super::{
    body_label, choice_card, connect_entry_save, flow_box, heading_label, icon_tile, muted_label,
    open_with_default_app, page_shell, row_divider, secondary_button, section_card,
    selectable_chip, setting_row, settings_entry, settings_spin_button, settings_switch,
    settings_value_label, texture_preview,
};
use crate::config::CompanionMode;
use crate::i18n;
use crate::icons::{self, Icon};
use crate::pet::quota;
use bot_glance_core::pet::PetRoots;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct PetPage {
    root: gtk4::Box,
    content: gtk4::Box,
    form_card: gtk4::Box,
    pet_details_card: gtk4::Box,
    quota_card: gtk4::Box,
    lines_card: gtk4::Box,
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
    quota_source_magpie: gtk4::Button,
    quota_source_usagebar: gtk4::Button,
    quota_refresh_button: gtk4::Button,
    quota_spinner: gtk4::Spinner,
    quota_status: gtk4::Label,
    quota_display_flow: gtk4::FlowBox,
    quota_watch_mode: gtk4::FlowBox,
    quota_watch_flow: gtk4::FlowBox,
    quota_threshold_spin: gtk4::SpinButton,
    quota_threshold_add: gtk4::Button,
    quota_threshold_flow: gtk4::FlowBox,
    quota_threshold_status: gtk4::Label,
    quota_any_empty_switch: gtk4::Switch,
    quota_all_empty_switch: gtk4::Switch,
    quota_full_switch: gtk4::Switch,
    quota_rows: RefCell<Option<Rc<Vec<quota::Reading>>>>,
    quota_fetching: Rc<Cell<bool>>,
    lines_path_label: gtk4::Label,
    lines_choose_button: gtk4::Button,
    lines_clear_button: gtk4::Button,
    lines_status: gtk4::Label,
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
                Icon::Companion,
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
                Icon::Layers,
                &i18n::t("wt.settings.pet_layer_title"),
                None,
                &layer_segmented,
            ));

            pet_details_card.append(&row_divider());
            let balance_switch = settings_switch();
            balance_switch.set_active(config.pet.balance_enabled);
            pet_details_card.append(&setting_row(
                Icon::Gauge,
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
                Icon::Plug,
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

            // 三、额度与提醒：来源、按需发现的套餐/窗口、显示目标、提醒范围、低额档位与三个开关。
            let quota_card = section_card();
            quota_card.append(&heading_label(&i18n::t("wt.settings.quota_title")));

            let source_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            source_segmented.add_css_class("dsh-segmented");
            let quota_source_magpie =
                gtk4::Button::with_label(&i18n::t("common.quota_source_magpie"));
            let quota_source_usagebar =
                gtk4::Button::with_label(&i18n::t("common.quota_source_usagebar"));
            source_segmented.append(&quota_source_magpie);
            source_segmented.append(&quota_source_usagebar);
            quota_card.append(&setting_row(
                Icon::Gauge,
                &i18n::t("wt.settings.quota_source"),
                Some(&i18n::t("wt.settings.quota_source_note")),
                &source_segmented,
            ));

            quota_card.append(&row_divider());
            let quota_spinner = gtk4::Spinner::new();
            quota_spinner.set_visible(false);
            quota_spinner.set_size_request(16, 16);
            let quota_refresh_button = icons::pill_button(
                Icon::Refresh,
                &i18n::t("wt.settings.quota_refresh"),
                "dsh-btn-secondary",
            );
            quota_refresh_button.update_property(&[gtk4::accessible::Property::Label(&i18n::t(
                "wt.settings.quota_refresh",
            ))]);
            let refresh_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            refresh_controls.set_valign(gtk4::Align::Center);
            refresh_controls.append(&quota_spinner);
            refresh_controls.append(&quota_refresh_button);
            quota_card.append(&setting_row(
                Icon::Refresh,
                &i18n::t("wt.settings.quota_discover"),
                Some(&i18n::t("wt.settings.quota_discover_note")),
                &refresh_controls,
            ));
            let quota_status = muted_label("");
            quota_status.set_visible(false);
            quota_card.append(&quota_status);

            quota_card.append(&row_divider());
            let display_block = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            display_block.append(&body_label(&i18n::t("wt.settings.quota_display")));
            display_block.append(&muted_label(&i18n::t("wt.settings.quota_display_note")));
            let quota_display_flow = flow_box();
            display_block.append(&quota_display_flow);
            quota_card.append(&display_block);

            let watch_block = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            watch_block.append(&row_divider());
            watch_block.append(&body_label(&i18n::t("wt.settings.quota_watch")));
            watch_block.append(&muted_label(&i18n::t("wt.settings.quota_watch_note")));
            let quota_watch_mode = flow_box();
            watch_block.append(&quota_watch_mode);
            let quota_watch_flow = flow_box();
            watch_block.append(&quota_watch_flow);
            quota_card.append(&watch_block);

            let threshold_block = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            threshold_block.append(&row_divider());
            threshold_block.append(&body_label(&i18n::t("wt.settings.quota_thresholds")));
            threshold_block.append(&muted_label(&i18n::t("wt.settings.quota_thresholds_note")));
            let threshold_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            threshold_controls.set_valign(gtk4::Align::Center);
            let quota_threshold_spin = settings_spin_button(1.0, 99.0, 1.0);
            quota_threshold_spin.set_value(20.0);
            let quota_threshold_add = secondary_button(&i18n::t("wt.settings.quota_threshold_add"));
            threshold_controls.append(&quota_threshold_spin);
            threshold_controls.append(&quota_threshold_add);
            threshold_block.append(&threshold_controls);
            let quota_threshold_flow = flow_box();
            threshold_block.append(&quota_threshold_flow);
            let quota_threshold_status = muted_label("");
            threshold_block.append(&quota_threshold_status);
            quota_card.append(&threshold_block);

            quota_card.append(&row_divider());
            let quota_any_empty_switch = settings_switch();
            quota_card.append(&setting_row(
                Icon::Warning,
                &i18n::t("wt.settings.quota_any_empty"),
                Some(&i18n::t("wt.settings.quota_any_empty_note")),
                &quota_any_empty_switch,
            ));
            quota_card.append(&row_divider());
            let quota_all_empty_switch = settings_switch();
            quota_card.append(&setting_row(
                Icon::Warning,
                &i18n::t("wt.settings.quota_all_empty"),
                Some(&i18n::t("wt.settings.quota_all_empty_note")),
                &quota_all_empty_switch,
            ));
            quota_card.append(&row_divider());
            let quota_full_switch = settings_switch();
            quota_card.append(&setting_row(
                Icon::Sparkle,
                &i18n::t("wt.settings.quota_full"),
                Some(&i18n::t("wt.settings.quota_full_note")),
                &quota_full_switch,
            ));
            quota_card.append(&muted_label(&i18n::t("wt.settings.quota_first_note")));

            // 四、台词包：只用系统文件选择器挑 JSON，校验失败保留旧设置。
            let lines_card = section_card();
            lines_card.append(&heading_label(&i18n::t("wt.settings.lines_title")));
            lines_card.append(&muted_label(&i18n::t("wt.settings.lines_note")));
            let lines_path_label = muted_label("");
            lines_path_label.add_css_class("dsh-settings-path");
            lines_card.append(&lines_path_label);
            let lines_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let lines_choose_button = secondary_button(&i18n::t("wt.settings.lines_choose"));
            let lines_clear_button = secondary_button(&i18n::t("wt.settings.lines_builtin"));
            lines_actions.append(&lines_choose_button);
            lines_actions.append(&lines_clear_button);
            lines_card.append(&lines_actions);
            let lines_status = muted_label("");
            lines_status.set_visible(false);
            lines_card.append(&lines_status);

            // 五、极简徽章外观（徽章模式可见）。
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
                Icon::Companion,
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
                Icon::Palette,
                &i18n::t("wt.settings.widget_opacity"),
                None,
                &opacity_controls,
            ));

            widget_card.append(&row_divider());
            let widget_icon = settings_entry();
            widget_icon.set_text(&config.widget.icon_path);
            widget_card.append(&setting_row(
                Icon::Info,
                &i18n::t("wt.settings.widget_icon"),
                None,
                &widget_icon,
            ));

            widget_card.append(&row_divider());
            let reset_widget_position =
                secondary_button(&i18n::t("wt.settings.reset_widget_position"));
            widget_card.append(&setting_row(
                Icon::Info,
                &i18n::t("wt.settings.reset_widget_position"),
                Some(&i18n::t("wt.settings.widget_restart_note")),
                &reset_widget_position,
            ));

            // 六、桌宠素材管理（缺素材时主 CTA 置顶，已安装时降级为紧凑次按钮）。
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
            content.append(&quota_card);
            content.append(&lines_card);
            content.append(&widget_card);

            let page = Rc::new(Self {
                root: root.clone(),
                content,
                form_card,
                pet_details_card,
                quota_card,
                lines_card,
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
                quota_source_magpie,
                quota_source_usagebar,
                quota_refresh_button,
                quota_spinner,
                quota_status,
                quota_display_flow,
                quota_watch_mode,
                quota_watch_flow,
                quota_threshold_spin,
                quota_threshold_add,
                quota_threshold_flow,
                quota_threshold_status,
                quota_any_empty_switch,
                quota_all_empty_switch,
                quota_full_switch,
                quota_rows: RefCell::new(None),
                quota_fetching: Rc::new(Cell::new(false)),
                lines_path_label,
                lines_choose_button,
                lines_clear_button,
                lines_status,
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
        for (button, source) in [
            (&self.quota_source_magpie, "magpie"),
            (&self.quota_source_usagebar, "usagebar"),
        ] {
            let page = weak.clone();
            let source = source.to_owned();
            button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.select_quota_source(&source);
                }
            });
        }
        {
            let page = weak.clone();
            self.quota_refresh_button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.start_quota_discovery();
                }
            });
        }
        {
            let page = weak.clone();
            let spin = self.quota_threshold_spin.clone();
            self.quota_threshold_add.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.add_threshold(spin.value().round() as u8);
                }
            });
        }
        for (switch, field) in [
            (&self.quota_any_empty_switch, AlertField::AnyEmpty),
            (&self.quota_all_empty_switch, AlertField::AllEmpty),
            (&self.quota_full_switch, AlertField::Full),
        ] {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            switch.connect_active_notify(move |switch| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let active = switch.is_active();
                let result =
                    crate::update_config(|config| field.set(&mut config.pet.quota, active));
                page_x.refresh_quota_controls(&crate::current_config());
                if let Err(detail) = result {
                    page_x.show_form_status_error(&detail);
                }
            });
        }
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
        self.refresh_quota_controls(&config);
        self.refresh_pets(&config);
        self.refresh_assets_status(&assets);
    }

    fn refresh_visibility(&self, config: &crate::config::Config, assets: &AssetStatus) {
        let mode = config.pet.resolved_mode();
        let pet_mode = mode == CompanionMode::Pet;
        self.pet_details_card.set_visible(pet_mode);
        // 额度与台词只服务于桌宠气泡，徽章与隐藏形态下不显示。
        self.quota_card.set_visible(pet_mode);
        self.lines_card.set_visible(pet_mode);
        self.widget_card.set_visible(mode == CompanionMode::Badge);
        self.assets_card.set_visible(mode != CompanionMode::Hidden);
        // 已有素材时让「已安装桌宠形象」排在前面；尚未下载素材时让「桌宠素材下载」置顶首屏。
        if assets.installed {
            self.content
                .reorder_child_after(&self.pet_details_card, Some(&self.form_card));
            self.content
                .reorder_child_after(&self.quota_card, Some(&self.pet_details_card));
            self.content
                .reorder_child_after(&self.lines_card, Some(&self.quota_card));
            self.content
                .reorder_child_after(&self.assets_card, Some(&self.lines_card));
        } else {
            self.content
                .reorder_child_after(&self.assets_card, Some(&self.form_card));
            self.content
                .reorder_child_after(&self.pet_details_card, Some(&self.assets_card));
            self.content
                .reorder_child_after(&self.quota_card, Some(&self.pet_details_card));
            self.content
                .reorder_child_after(&self.lines_card, Some(&self.quota_card));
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

    /// 额度设置的整块刷新：来源、三个提醒开关，再按当前配置重建各选项列表。
    fn refresh_quota_controls(self: &Rc<Self>, config: &crate::config::Config) {
        self.updating.set(true);
        let quota = &config.pet.quota;
        if quota.source == "usagebar" {
            self.quota_source_usagebar.add_css_class("is-active");
            self.quota_source_magpie.remove_css_class("is-active");
        } else {
            self.quota_source_magpie.add_css_class("is-active");
            self.quota_source_usagebar.remove_css_class("is-active");
        }
        self.quota_any_empty_switch.set_active(quota.any_empty);
        self.quota_all_empty_switch.set_active(quota.all_empty);
        self.quota_full_switch.set_active(quota.full);
        self.updating.set(false);
        self.refresh_display_choices(config);
        self.refresh_watch_choices(config);
        self.refresh_threshold_choices(config);
        self.refresh_lines_controls(config);
    }

    /// 发现结果 → `(稳定标识, 可读标签)`；已保存但当前未发现的键追加在后面，断开时不丢已选目标。
    fn quota_choices(&self, quota: &crate::config::QuotaSettings) -> Vec<(String, String)> {
        let rows = self.quota_rows.borrow().clone();
        let mut choices = match rows {
            Some(rows) => quota::options(&rows),
            None => Vec::new(),
        };
        for key in quota.watch.iter().chain(std::iter::once(&quota.display)) {
            if key.is_empty() || key == FOLLOW_DISPLAY_KEY {
                continue;
            }
            if !choices.iter().any(|(id, _)| id == key) {
                choices.push((key.clone(), key.clone()));
            }
        }
        choices
    }

    fn refresh_display_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let quota = &config.pet.quota;
        let choices = self.quota_choices(quota);
        clear_flow(&self.quota_display_flow);
        {
            let page = Rc::downgrade(self);
            let button = selectable_chip(
                &i18n::t("wt.settings.quota_display_lowest"),
                quota.display.is_empty(),
            );
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_display(String::new());
                }
            });
            self.quota_display_flow.insert(&button, -1);
        }
        for (key, label) in choices {
            let page = Rc::downgrade(self);
            let button = selectable_chip(&label, quota.display == key);
            let click_key = key.clone();
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_display(click_key.clone());
                }
            });
            self.quota_display_flow.insert(&button, -1);
        }
    }

    fn refresh_watch_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let quota = &config.pet.quota;
        let mode = watch_mode(&quota.watch);
        let choices = self.quota_choices(quota);
        clear_flow(&self.quota_watch_mode);
        for (candidate, label) in [
            (WatchMode::All, i18n::t("wt.settings.quota_watch_all")),
            (
                WatchMode::FollowDisplay,
                i18n::t("wt.settings.quota_watch_follow"),
            ),
        ] {
            let page = Rc::downgrade(self);
            let button = selectable_chip(&label, mode == candidate);
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_watch(candidate.watch_keys());
                }
            });
            self.quota_watch_mode.insert(&button, -1);
        }
        clear_flow(&self.quota_watch_flow);
        for (key, label) in choices {
            let page = Rc::downgrade(self);
            let selected = mode == WatchMode::Custom && quota.watch.iter().any(|item| item == &key);
            let button = selectable_chip(&label, selected);
            let click_key = key.clone();
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.toggle_watch_key(&click_key);
                }
            });
            self.quota_watch_flow.insert(&button, -1);
        }
    }

    fn refresh_threshold_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let thresholds = &config.pet.quota.thresholds;
        clear_flow(&self.quota_threshold_flow);
        for &value in normalize_thresholds(thresholds.iter().copied()).iter() {
            let page = Rc::downgrade(self);
            let percent = value.to_string();
            let label = i18n::t_args("wt.settings.quota_threshold_chip", &[("percent", &percent)]);
            let button = removable_chip(
                &label,
                &i18n::t_args(
                    "wt.settings.quota_threshold_remove",
                    &[("percent", &percent)],
                ),
            );
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.remove_threshold(value);
                }
            });
            self.quota_threshold_flow.insert(&button, -1);
        }
        if thresholds.is_empty() {
            self.quota_threshold_status
                .set_label(&i18n::t("wt.settings.quota_threshold_off"));
            self.quota_threshold_status.set_visible(true);
        } else {
            self.quota_threshold_status.set_label("");
            self.quota_threshold_status.set_visible(false);
        }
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

    fn select_quota_source(self: &Rc<Self>, source: &str) {
        if crate::current_config().pet.quota.source == source {
            return;
        }
        let source = source.to_owned();
        // 主动换源时不沿用另一种来源的标识；同一来源暂时离线则保留原选择。
        let result = crate::update_config(|config| {
            let quota = &mut config.pet.quota;
            quota.source.clone_from(&source);
            quota.display.clear();
            if quota.watch != [FOLLOW_DISPLAY_KEY] {
                quota.watch.clear();
            }
        });
        *self.quota_rows.borrow_mut() = None;
        self.refresh_quota_controls(&crate::current_config());
        match result {
            Ok(_) => self.show_quota_status(&i18n::t("wt.settings.quota_need_refresh"), false),
            Err(detail) => self.show_form_status_error(&detail),
        }
    }

    fn select_display(self: &Rc<Self>, key: String) {
        if crate::current_config().pet.quota.display == key {
            return;
        }
        let result = crate::update_config(|config| config.pet.quota.display = key.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn select_watch(self: &Rc<Self>, watch: Vec<String>) {
        if crate::current_config().pet.quota.watch == watch {
            return;
        }
        let result = crate::update_config(|config| config.pet.quota.watch = watch.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn toggle_watch_key(self: &Rc<Self>, key: &str) {
        let watch = crate::current_config().pet.quota.watch.clone();
        self.select_watch(with_watch_key_toggled(&watch, key));
    }

    fn add_threshold(self: &Rc<Self>, value: u8) {
        let mut thresholds = crate::current_config().pet.quota.thresholds.clone();
        if thresholds.contains(&value) {
            return;
        }
        thresholds.push(value);
        let thresholds = normalize_thresholds(thresholds.into_iter());
        let result =
            crate::update_config(|config| config.pet.quota.thresholds = thresholds.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn remove_threshold(self: &Rc<Self>, value: u8) {
        let thresholds: Vec<u8> = crate::current_config()
            .pet
            .quota
            .thresholds
            .iter()
            .copied()
            .filter(|item| *item != value)
            .collect();
        let thresholds = normalize_thresholds(thresholds.into_iter());
        let result =
            crate::update_config(|config| config.pet.quota.thresholds = thresholds.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn show_quota_status(&self, text: &str, is_error: bool) {
        self.quota_status.remove_css_class("dsh-settings-muted");
        self.quota_status.remove_css_class("dsh-settings-error");
        if is_error {
            self.quota_status.add_css_class("dsh-settings-error");
        } else {
            self.quota_status.add_css_class("dsh-settings-muted");
        }
        self.quota_status.set_label(text);
        self.quota_status.set_visible(!text.is_empty());
    }

    /// 按需后台发现套餐与窗口：结果只在主线程落地，失败时保留上一次列表与已选目标。
    fn start_quota_discovery(self: &Rc<Self>) {
        if self.quota_fetching.replace(true) {
            return;
        }
        let config = crate::current_config();
        let source = config.pet.quota.source.clone();
        let magpie_url = crate::pet::balance::resolved_magpie_url(&config.pet.magpie_url);
        self.quota_refresh_button.set_sensitive(false);
        self.quota_source_magpie.set_sensitive(false);
        self.quota_source_usagebar.set_sensitive(false);
        self.balance_url.set_sensitive(false);
        self.quota_spinner.set_visible(true);
        self.quota_spinner.start();
        self.show_quota_status(&i18n::t("wt.settings.quota_refreshing"), false);

        let (sender, receiver) = async_channel::bounded::<Option<Vec<quota::Reading>>>(1);
        let spawned = std::thread::Builder::new()
            .name("quota-discover".to_owned())
            .spawn(move || {
                let rows = quota::fetch(source.as_str(), magpie_url.as_str());
                let _ = sender.send_blocking(rows);
            });
        if let Err(error) = spawned {
            log::warn!("cannot spawn quota discovery: {error}");
            self.finish_quota_discovery(Err(()));
            return;
        }
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let outcome = match receiver.recv().await {
                Ok(rows) => Ok(rows),
                Err(_) => Err(()),
            };
            if let Some(page) = weak.upgrade() {
                page.finish_quota_discovery(outcome);
            }
        });
    }

    fn finish_quota_discovery(self: &Rc<Self>, outcome: Result<Option<Vec<quota::Reading>>, ()>) {
        self.quota_fetching.set(false);
        self.quota_spinner.stop();
        self.quota_spinner.set_visible(false);
        self.quota_refresh_button.set_sensitive(true);
        self.quota_source_magpie.set_sensitive(true);
        self.quota_source_usagebar.set_sensitive(true);
        self.balance_url.set_sensitive(true);
        match outcome {
            Ok(Some(rows)) if !rows.is_empty() => {
                let plans = rows
                    .iter()
                    .map(|row| row.plan_id.as_str())
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                let windows = rows.len();
                *self.quota_rows.borrow_mut() = Some(Rc::new(rows));
                let text = i18n::t_args(
                    "wt.settings.quota_found",
                    &[
                        ("plans", &plans.to_string()),
                        ("windows", &windows.to_string()),
                    ],
                );
                self.show_quota_status(&text, false);
            }
            Ok(_) => {
                self.show_quota_status(&i18n::t("wt.settings.quota_failed"), true);
            }
            Err(()) => {
                let text = i18n::t_args(
                    "wt.settings.quota_failed_reason",
                    &[("reason", &i18n::t("wt.settings.quota_worker_lost"))],
                );
                self.show_quota_status(&text, true);
            }
        }
        self.refresh_quota_controls(&crate::current_config());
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

/// 配置里「跟随显示目标」使用的唯一哨兵值，必须单独出现。
const FOLLOW_DISPLAY_KEY: &str = "@display";

/// 提醒范围的三种取值形态：全部、跟随显示、自定义多选。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchMode {
    All,
    FollowDisplay,
    Custom,
}

impl WatchMode {
    fn watch_keys(self) -> Vec<String> {
        match self {
            Self::All | Self::Custom => Vec::new(),
            Self::FollowDisplay => vec![FOLLOW_DISPLAY_KEY.to_owned()],
        }
    }
}

/// 由已保存的提醒范围反推模式：空为全部，单个 `@display` 为跟随显示，其余为自定义多选。
fn watch_mode(watch: &[String]) -> WatchMode {
    if watch.is_empty() {
        WatchMode::All
    } else if watch.len() == 1 && watch[0] == FOLLOW_DISPLAY_KEY {
        WatchMode::FollowDisplay
    } else {
        WatchMode::Custom
    }
}

/// 自定义多选里切换一个目标；取消到空即回到「全部」，与配置「空 = 全部」的语义保持一致。
fn with_watch_key_toggled(watch: &[String], key: &str) -> Vec<String> {
    let mut next: Vec<String> = watch
        .iter()
        .filter(|item| item.as_str() != FOLLOW_DISPLAY_KEY)
        .cloned()
        .collect();
    match next.iter().position(|item| item == key) {
        Some(position) => {
            next.remove(position);
        }
        None => next.push(key.to_owned()),
    }
    next
}

/// 低额档位去重并按从高到低排列，界面上始终从最宽松的一档读起。
fn normalize_thresholds(values: impl Iterator<Item = u8>) -> Vec<u8> {
    let mut next: Vec<u8> = values.collect();
    next.sort_unstable_by(|left, right| right.cmp(left));
    next.dedup();
    next
}

fn clear_flow(flow: &gtk4::FlowBox) {
    while let Some(child) = flow.first_child() {
        flow.remove(&child);
    }
}

/// 可移除的胶囊：文字 + 叉号，点一下即移除该项（用于低额档位）。
fn removable_chip(label: &str, accessible: &str) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.set_valign(gtk4::Align::Center);
    content.append(&gtk4::Label::new(Some(label)));
    content.append(&icons::widget(Icon::Close, 11));
    let button = gtk4::Button::new();
    button.add_css_class("dsh-chip-token");
    button.set_child(Some(&content));
    button.update_property(&[gtk4::accessible::Property::Label(accessible)]);
    button
}

/// 三个可独立开关的提醒触发条件。
#[derive(Clone, Copy)]
enum AlertField {
    AnyEmpty,
    AllEmpty,
    Full,
}

impl AlertField {
    fn set(self, quota: &mut crate::config::QuotaSettings, active: bool) {
        match self {
            Self::AnyEmpty => quota.any_empty = active,
            Self::AllEmpty => quota.all_empty = active,
            Self::Full => quota.full = active,
        }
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

#[cfg(test)]
mod tests {
    use super::{normalize_thresholds, watch_mode, with_watch_key_toggled, WatchMode};
    use gtk4::prelude::*;

    fn flow_len(flow: &gtk4::FlowBox) -> usize {
        let mut count = 0;
        let mut child = flow.first_child();
        while let Some(current) = child {
            count += 1;
            child = current.next_sibling();
        }
        count
    }

    #[test]
    fn watch_mode_derives_all_follow_and_custom_from_saved_keys() {
        assert_eq!(watch_mode(&[]), WatchMode::All);
        assert_eq!(
            watch_mode(&["@display".to_owned()]),
            WatchMode::FollowDisplay
        );
        assert_eq!(
            watch_mode(&["a".to_owned(), "b".to_owned()]),
            WatchMode::Custom
        );
        assert!(WatchMode::All.watch_keys().is_empty());
        assert_eq!(
            WatchMode::FollowDisplay.watch_keys(),
            vec!["@display".to_owned()]
        );
    }

    #[test]
    fn toggling_watch_keys_adds_removes_and_leaves_follow_display() {
        let one = with_watch_key_toggled(&[], "a");
        assert_eq!(one, vec!["a".to_owned()]);
        let two = with_watch_key_toggled(&one, "b");
        assert_eq!(two, vec!["a".to_owned(), "b".to_owned()]);
        let back = with_watch_key_toggled(&two, "a");
        assert_eq!(back, vec!["b".to_owned()]);
        // 从「跟随显示」点选具体目标即转入自定义，且不再保留 @display。
        let from_follow = with_watch_key_toggled(&["@display".to_owned()], "a");
        assert_eq!(from_follow, vec!["a".to_owned()]);
        // 取消最后一个目标后回到「全部」，与配置里「空 = 全部」一致。
        assert!(with_watch_key_toggled(&back, "b").is_empty());
    }

    /// 设置回读：页面按当前配置点亮来源、开关、阈值与台词按钮，不依赖任何手填标识。
    #[test]
    fn quota_and_lines_controls_read_back_the_saved_settings() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = super::PetPage::new();
            let config = crate::current_config();
            assert_eq!(
                page.quota_source_magpie.has_css_class("is-active"),
                config.pet.quota.source == "magpie"
            );
            assert_eq!(
                page.quota_source_usagebar.has_css_class("is-active"),
                config.pet.quota.source == "usagebar"
            );
            assert_eq!(
                page.quota_any_empty_switch.is_active(),
                config.pet.quota.any_empty
            );
            assert_eq!(
                page.quota_all_empty_switch.is_active(),
                config.pet.quota.all_empty
            );
            assert_eq!(page.quota_full_switch.is_active(), config.pet.quota.full);
            assert_eq!(
                flow_len(&page.quota_threshold_flow),
                config.pet.quota.thresholds.len()
            );
            // 显示目标至少给出「最低剩余」这一项，不需要用户输入任何标识。
            assert!(flow_len(&page.quota_display_flow) >= 1);
            // 提醒范围固定给出「全部」与「跟随显示」两种模式。
            assert_eq!(flow_len(&page.quota_watch_mode), 2);
            assert_eq!(
                page.lines_clear_button.is_sensitive(),
                !config.pet.lines_file.is_empty()
            );
        });
    }

    #[test]
    fn thresholds_are_deduped_from_the_loosest_to_the_tightest() {
        assert_eq!(normalize_thresholds([5u8, 20].into_iter()), vec![20, 5]);
        assert_eq!(
            normalize_thresholds([5u8, 5, 99, 1, 20].into_iter()),
            vec![99, 20, 5, 1]
        );
        assert!(normalize_thresholds(std::iter::empty()).is_empty());
    }
}

//! 页 2「宠物与形象」：桌面助手形态（实时热切换：桌面宠物 / 极简徽章 / 隐藏）、
//! 已安装桌宠形象与图层位置、极简徽章外观，以及内置 Rust 桌宠素材下载与进度展示。

use super::model::save_error_line;
use super::{
    body_label, connect_entry_save, flow_box, heading_label, muted_label, open_with_default_app,
    page_shell, row_divider, secondary_button, section_card, selectable_chip, setting_row,
};
use crate::config::CompanionMode;
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::pet::PetRoots;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct PetPage {
    root: gtk4::Box,
    content: gtk4::Box,
    form_card: gtk4::Box,
    pet_details_card: gtk4::Box,
    widget_card: gtk4::Box,
    assets_card: gtk4::Box,
    updating: Rc<Cell<bool>>,
    form_pet: gtk4::Button,
    form_badge: gtk4::Button,
    form_hidden: gtk4::Button,
    form_status: gtk4::Label,
    pets_flow: gtk4::FlowBox,
    pets_missing: gtk4::Box,
    pet_layer_overlay: gtk4::Button,
    pet_layer_top: gtk4::Button,
    pet_positions_label: gtk4::Label,
    reset_pet_positions: gtk4::Button,
    widget_size: gtk4::SpinButton,
    widget_opacity: gtk4::Scale,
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

            // 一、桌面助手形态（三态实时热切换，零冗余状态复读）。
            let form_card = section_card();
            let form_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            form_segmented.add_css_class("dsh-segmented");
            let form_pet = gtk4::Button::with_label(&i18n::t("wt.settings.form_pet"));
            let form_badge = gtk4::Button::with_label(&i18n::t("wt.settings.form_badge"));
            let form_hidden = gtk4::Button::with_label(&i18n::t("wt.settings.form_hidden"));
            form_segmented.append(&form_pet);
            form_segmented.append(&form_badge);
            form_segmented.append(&form_hidden);
            form_card.append(&setting_row(
                &i18n::t("wt.settings.form_title"),
                Some(&i18n::t("wt.settings.form_live_note")),
                &form_segmented,
            ));
            let form_status = muted_label("");
            form_status.set_visible(false);
            form_card.append(&form_status);

            // 二、桌宠形象、图层与位置（宠物模式可见）。
            let pet_details_card = section_card();
            pet_details_card.append(&heading_label(&i18n::t("wt.settings.pets_title")));
            let pets_flow = flow_box();
            let pets_missing = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            pets_missing.set_valign(gtk4::Align::Center);
            pets_missing.append(&icons::widget(Icon::Bot, 14));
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
            let widget_size = gtk4::SpinButton::with_range(32.0, 128.0, 2.0);
            widget_size.set_value(f64::from(config.widget.size));
            widget_size.set_numeric(true);
            widget_size.set_width_chars(5);
            widget_size.set_size_request(132, -1);
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.widget_size"),
                None,
                &widget_size,
            ));

            widget_card.append(&row_divider());
            let widget_opacity =
                gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.4, 1.0, 0.02);
            widget_opacity.set_value(config.widget.opacity);
            widget_opacity.set_size_request(200, -1);
            widget_opacity.set_draw_value(true);
            widget_opacity.set_digits(2);
            widget_card.append(&setting_row(
                &i18n::t("wt.settings.widget_opacity"),
                None,
                &widget_opacity,
            ));

            widget_card.append(&row_divider());
            let widget_icon = gtk4::Entry::new();
            widget_icon.add_css_class("dsh-settings-entry");
            widget_icon.set_size_request(260, -1);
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
            let assets_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
            assets_top.set_valign(gtk4::Align::Center);
            let assets_info = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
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

            let assets_error_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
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
                form_pet,
                form_badge,
                form_hidden,
                form_status,
                pets_flow,
                pets_missing,
                pet_layer_overlay,
                pet_layer_top,
                pet_positions_label,
                reset_pet_positions,
                widget_size,
                widget_opacity,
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
        for (button, mode) in [
            (&self.form_pet, CompanionMode::Pet),
            (&self.form_badge, CompanionMode::Badge),
            (&self.form_hidden, CompanionMode::Hidden),
        ] {
            let page = weak.clone();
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
                if let Err(detail) = crate::update_config(|config| config.widget.size = value) {
                    updating.set(true);
                    spin.set_value(f64::from(crate::current_config().widget.size));
                    updating.set(false);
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
                if let Err(detail) = crate::update_config(|config| config.widget.opacity = value) {
                    updating.set(true);
                    scale.set_value(crate::current_config().widget.opacity);
                    updating.set(false);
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
        for (button, candidate) in [
            (&self.form_pet, CompanionMode::Pet),
            (&self.form_badge, CompanionMode::Badge),
            (&self.form_hidden, CompanionMode::Hidden),
        ] {
            if mode == candidate {
                button.add_css_class("is-active");
            } else {
                button.remove_css_class("is-active");
            }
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
        if self.widget_icon.text() != config.widget.icon_path {
            self.widget_icon.set_text(&config.widget.icon_path);
        }
        self.updating.set(false);
    }

    fn refresh_pets(self: &Rc<Self>, config: &crate::config::Config) {
        while let Some(child) = self.pets_flow.first_child() {
            self.pets_flow.remove(&child);
        }
        let Some(pets) = installed_pets(config) else {
            self.pets_flow.set_visible(false);
            self.pets_missing.set_visible(true);
            return;
        };
        self.pets_missing.set_visible(false);
        self.pets_flow.set_visible(true);
        let selected = config.pet.selected.trim().to_owned();
        let add_button = |label: &str, value: String| -> gtk4::Button {
            let button = selectable_chip(label, selected == value);
            let page = Rc::downgrade(self);
            button.clone().connect_clicked(move |_| {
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
            &add_button(&i18n::t("wt.settings.pets_all"), String::new()),
            -1,
        );
        for pet in pets {
            let label = if pet.name.trim().is_empty() {
                pet.id.clone()
            } else {
                pet.name.clone()
            };
            self.pets_flow
                .insert(&add_button(&label, pet.id.clone()), -1);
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

fn installed_pets(
    config: &crate::config::Config,
) -> Option<Vec<crate::pet::config::PetInstanceConfig>> {
    let managed = crate::pet::assets::managed_root();
    let assets = crate::pet::assets::locate_with_managed(
        &config.dsh.home,
        &config.pet.assets_dir,
        managed.as_deref(),
    )?;
    let managed_selected = managed.as_deref().is_some_and(|root| root == assets.root);
    let user_root = if managed_selected {
        assets.root.clone()
    } else {
        bot_glance_core::pet::user_root(
            &config.dsh.home,
            std::env::var("DSH_PET_DATA_DIR").ok().as_deref(),
        )
    };
    let roots = PetRoots {
        package_root: assets.root,
        user_root,
    };
    let merged = crate::pet::config::read_all_config(&roots, true).ok()?;
    Some(crate::pet::config::flatten_pets(&merged))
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

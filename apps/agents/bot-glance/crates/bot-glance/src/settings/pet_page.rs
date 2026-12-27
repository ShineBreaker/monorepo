//! 页 2「宠物与形象」：桌面助手形态、已安装桌宠形象选择、桌宠图层与位置、
//! 徽章尺寸/透明度/图标，以及脱离 DSH 向导的桌宠素材下载/更新管理。

use super::model::save_error_line;
use super::{
    body_label, connect_entry_save, heading_label, inline_label, muted_label,
    open_with_default_app, page_shell, secondary_button, section_card,
};
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::pet::PetRoots;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct PetPage {
    root: gtk4::Box,
    pets_card: gtk4::Box,
    layer_card: gtk4::Box,
    widget_card: gtk4::Box,
    updating: Rc<Cell<bool>>,
    form_pet: gtk4::Button,
    form_badge: gtk4::Button,
    form_status: gtk4::Label,
    pets_box: gtk4::Box,
    pet_layer_overlay: gtk4::Button,
    pet_layer_top: gtk4::Button,
    pet_positions_label: gtk4::Label,
    reset_pet_positions: gtk4::Button,
    widget_size: gtk4::SpinButton,
    widget_opacity: gtk4::Scale,
    widget_icon: gtk4::Entry,
    reset_widget_position: gtk4::Button,
    assets_status: gtk4::Label,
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

            // 一、桌面助手形态。
            let form_card = section_card();
            form_card.append(&heading_label(&i18n::t("wt.settings.form_title")));
            let form_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            form_segmented.add_css_class("dsh-segmented");
            form_segmented.set_halign(gtk4::Align::Start);
            let form_pet = gtk4::Button::with_label(&i18n::t("wt.settings.form_pet"));
            let form_badge = gtk4::Button::with_label(&i18n::t("wt.settings.form_badge"));
            form_segmented.append(&form_pet);
            form_segmented.append(&form_badge);
            form_card.append(&form_segmented);
            let form_status = muted_label("");
            form_card.append(&form_status);
            form_card.append(&muted_label(&i18n::t("wt.settings.form_restart_note")));
            content.append(&form_card);

            // 二、已安装桌宠形象。
            let pets_card = section_card();
            pets_card.append(&heading_label(&i18n::t("wt.settings.pets_title")));
            let pets_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            pets_box.set_hexpand(true);
            pets_card.append(&pets_box);
            let pets_note = muted_label(&i18n::t("wt.settings.pets_restart_note"));
            pets_card.append(&pets_note);

            // 三、桌宠图层与位置。
            let layer_card = section_card();
            layer_card.append(&heading_label(&i18n::t("wt.settings.pet_layer_title")));
            let layer_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            layer_segmented.add_css_class("dsh-segmented");
            layer_segmented.set_halign(gtk4::Align::Start);
            let pet_layer_overlay = gtk4::Button::with_label(&i18n::t("wt.settings.layer_overlay"));
            let pet_layer_top = gtk4::Button::with_label(&i18n::t("wt.settings.layer_top"));
            layer_segmented.append(&pet_layer_overlay);
            layer_segmented.append(&pet_layer_top);
            layer_card.append(&layer_segmented);
            layer_card.append(&muted_label(&i18n::t("wt.settings.pet_layer_note")));
            let positions_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            let pet_positions_label = muted_label("");
            pet_positions_label.set_hexpand(true);
            let reset_pet_positions = secondary_button(&i18n::t("wt.settings.reset_pet_positions"));
            positions_row.append(&pet_positions_label);
            positions_row.append(&reset_pet_positions);
            layer_card.append(&positions_row);

            // 四、徽章形体（极简徽章模式与备用形态）。
            let widget_card = section_card();
            widget_card.append(&heading_label(&i18n::t("wt.settings.widget_title")));
            let size_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            size_row.append(&inline_label(&i18n::t("wt.settings.widget_size")));
            let widget_size = gtk4::SpinButton::with_range(32.0, 128.0, 2.0);
            widget_size.set_value(f64::from(config.widget.size));
            widget_size.set_numeric(true);
            size_row.append(&widget_size);
            widget_card.append(&size_row);

            let opacity_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            opacity_row.append(&inline_label(&i18n::t("wt.settings.widget_opacity")));
            let widget_opacity =
                gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.4, 1.0, 0.02);
            widget_opacity.set_value(config.widget.opacity);
            widget_opacity.set_hexpand(true);
            widget_opacity.set_draw_value(true);
            widget_opacity.set_digits(2);
            opacity_row.append(&widget_opacity);
            widget_card.append(&opacity_row);

            let icon_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            icon_row.append(&inline_label(&i18n::t("wt.settings.widget_icon")));
            let widget_icon = gtk4::Entry::new();
            widget_icon.add_css_class("dsh-settings-entry");
            widget_icon.set_hexpand(true);
            widget_icon.set_text(&config.widget.icon_path);
            icon_row.append(&widget_icon);
            widget_card.append(&icon_row);

            let widget_layer_note = muted_label(&i18n::t("wt.settings.widget_restart_note"));
            widget_card.append(&widget_layer_note);
            let reset_widget_position =
                secondary_button(&i18n::t("wt.settings.reset_widget_position"));
            reset_widget_position.set_halign(gtk4::Align::Start);
            widget_card.append(&reset_widget_position);

            // 五、桌宠素材管理（独立于 DSH 插件，直接调用 Rust 下载器）。
            let assets_card = section_card();
            assets_card.append(&heading_label(&i18n::t("wt.settings.assets_title")));
            let assets_status = body_label("");
            let assets_version = muted_label(&i18n::t_args(
                "wt.settings.assets_version",
                &[("version", crate::pet::download::DSH_PET_VERSION)],
            ));
            assets_card.append(&assets_status);
            assets_card.append(&assets_version);
            let assets_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let assets_button =
                gtk4::Button::with_label(&i18n::t("wt.settings.pet_assets_download"));
            assets_button.add_css_class("dsh-btn-primary");
            assets_button.set_size_request(144, -1);
            let assets_spinner = gtk4::Spinner::new();
            assets_spinner.set_visible(false);
            assets_spinner.set_size_request(16, 16);
            let assets_progress = muted_label("");
            assets_row.append(&assets_button);
            assets_row.append(&assets_spinner);
            assets_row.append(&assets_progress);
            assets_card.append(&assets_row);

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
            // 素材管理紧跟形态卡片，默认 680px 窗口首屏直接可见；其余卡片按模式渐进披露。
            content.append(&assets_card);
            content.append(&pets_card);
            content.append(&layer_card);
            content.append(&widget_card);

            let page = Rc::new(Self {
                root: root.clone(),
                pets_card,
                layer_card,
                widget_card,
                updating,
                form_pet,
                form_badge,
                form_status,
                pets_box,
                pet_layer_overlay,
                pet_layer_top,
                pet_positions_label,
                reset_pet_positions,
                widget_size,
                widget_opacity,
                widget_icon,
                reset_widget_position,
                assets_status,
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
        {
            let page = weak.clone();
            self.form_pet.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| config.pet.enabled = true) {
                        Ok(_) => page_x.refresh(),
                        Err(detail) => {
                            // 先回滚控件视觉状态，再展示错误横幅，避免被 refresh 覆盖。
                            page_x.refresh();
                            page_x.show_form_status_error(&detail);
                        }
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.form_badge.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| config.pet.enabled = false) {
                        Ok(_) => page_x.refresh(),
                        Err(detail) => {
                            page_x.refresh();
                            page_x.show_form_status_error(&detail);
                        }
                    }
                }
            });
        }
        {
            let page = weak.clone();
            self.pet_layer_overlay.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| {
                        config.pet.layer = "overlay".to_owned();
                    }) {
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
            self.pet_layer_top.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    match crate::update_config(|config| {
                        config.pet.layer = "top".to_owned();
                    }) {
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
        self.refresh_form_controls(&config);
        self.refresh_visibility(&config);
        self.refresh_layer_controls();
        self.refresh_positions_label();
        self.refresh_widget_controls(&config);
        self.refresh_pets(&config);
        self.refresh_assets_status();
    }

    /// 按桌面助手形态渐进披露：宠物模式隐藏极简徽章卡片，徽章模式隐藏桌宠专属卡片。
    fn refresh_visibility(&self, config: &crate::config::Config) {
        let pet_mode = config.pet.enabled;
        self.pets_card.set_visible(pet_mode);
        self.layer_card.set_visible(pet_mode);
        self.widget_card.set_visible(!pet_mode);
    }

    fn refresh_form_controls(&self, config: &crate::config::Config) {
        if config.pet.enabled {
            self.form_pet.add_css_class("is-active");
            self.form_badge.remove_css_class("is-active");
        } else {
            self.form_pet.remove_css_class("is-active");
            self.form_badge.add_css_class("is-active");
        }
        let status = if config.pet.enabled {
            i18n::t("wt.settings.form_pet_summary")
        } else {
            i18n::t("wt.settings.form_badge_summary")
        };
        self.form_status.remove_css_class("dsh-settings-error");
        self.form_status.add_css_class("dsh-settings-muted");
        self.form_status.set_label(&status);
    }

    fn set_form_status(&self, text: &str) {
        self.form_status.remove_css_class("dsh-settings-error");
        self.form_status.add_css_class("dsh-settings-muted");
        self.form_status.set_label(text);
    }

    fn show_form_status_error(&self, detail: &str) {
        self.form_status.remove_css_class("dsh-settings-muted");
        self.form_status.add_css_class("dsh-settings-error");
        let section = i18n::t("wt.settings.pet_title");
        self.form_status
            .set_label(&save_error_line(&section, detail));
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
        while let Some(child) = self.pets_box.first_child() {
            self.pets_box.remove(&child);
        }
        let Some(pets) = installed_pets(config) else {
            let status = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            status.append(&icons::widget(Icon::Bot, 14));
            status.append(&muted_label(&i18n::t("wt.settings.pets_missing")));
            self.pets_box.append(&status);
            return;
        };
        let selected = config.pet.selected.trim().to_owned();
        let add_button = |label: &str, value: String| -> gtk4::Button {
            let button = gtk4::Button::with_label(label);
            button.add_css_class("dsh-chip-token");
            if selected == value {
                button.add_css_class("is-selected");
            }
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
                        // 先回滚选中高亮，再展示错误横幅。
                        let config = crate::current_config();
                        page.refresh_pets(&config);
                        page.show_form_status_error(&detail);
                    }
                }
            });
            button
        };
        self.pets_box
            .append(&add_button(&i18n::t("wt.settings.pets_all"), String::new()));
        for pet in pets {
            let label = if pet.name.trim().is_empty() {
                pet.id.clone()
            } else {
                pet.name.clone()
            };
            self.pets_box.append(&add_button(&label, pet.id.clone()));
        }
    }

    fn refresh_assets_status(self: &Rc<Self>) {
        let status = inspect_assets();
        let text = match (&status.root, status.installed) {
            (Some(root), true) => i18n::t_args(
                "wt.settings.assets_installed",
                &[
                    ("path", &root.display().to_string()),
                    ("count", &status.idle_count.to_string()),
                ],
            ),
            (Some(root), false) => i18n::t_args(
                "wt.settings.assets_missing",
                &[("path", &root.display().to_string())],
            ),
            (None, _) => i18n::t("wt.settings.assets_root_unavailable"),
        };
        self.assets_status.set_label(&text);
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
        self.assets_error_box.set_visible(false);

        let (sender, receiver) = async_channel::bounded(1);
        let spawned = std::thread::Builder::new()
            .name("pet-assets-download".to_owned())
            .spawn(move || {
                let result = crate::pet::download::download_blocking(&target, |done, total| {
                    let _ = (done, total);
                });
                let _ = sender.send_blocking(result);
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
            let result = receiver.recv().await;
            let Some(page) = weak.upgrade() else {
                return;
            };
            page.finish_assets_download(result);
        });
    }

    fn finish_assets_download(
        self: &Rc<Self>,
        result: Result<Result<usize, i18n::LocalizedMessage>, async_channel::RecvError>,
    ) {
        self.downloading.set(false);
        self.assets_spinner.stop();
        self.assets_spinner.set_visible(false);
        self.assets_button.set_sensitive(true);
        self.refresh_assets_status();
        match result {
            Ok(Ok(count)) => {
                self.assets_progress.set_label(&i18n::t_args(
                    "wt.settings.pet_assets_downloaded",
                    &[("count", &count.to_string())],
                ));
                self.assets_progress.remove_css_class("dsh-settings-error");
                self.assets_progress.add_css_class("dsh-settings-success");
                crate::promote_to_native_pet_if_available();
            }
            Ok(Err(reason)) => {
                let detail = reason.render(i18n::active());
                self.show_assets_error(&i18n::t_args(
                    "wt.settings.pet_assets_failed",
                    &[("reason", &detail)],
                ));
            }
            Err(_) => {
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

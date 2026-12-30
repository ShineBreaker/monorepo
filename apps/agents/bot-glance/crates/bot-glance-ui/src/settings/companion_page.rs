//! 设置页 2：「桌宠与交互」—— 形态分段切换、桌宠形象/图层/素材/台词包、徽章外观、交互与 DSH 默认项。
//!
//! 严格按 `docs/DESIGN.md` 渐进披露：
//! - 顶部紧凑三段切换器（桌面宠物 | 极简徽章 | 隐藏），告别 3 张 128px 图标瓷砖；
//! - 选桌宠只显桌宠项，选徽章只显徽章项（带原生文件选择器）；
//! - 路径输入框全宽展开，台词包支持一键「导出模板 JSON」产出合法 JSON；
//! - 自动新会话改用直觉预设（10 分钟 / 30 分钟 / 1 小时 / 4 小时）+ 自定义秒数。

use super::SettingsEditor;
use super::{page_header, save_config_update, section_card, setting_row, wrap_scroll};
use crate::download;
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_core::pet_assets as assets;
use bot_glance_shared::config::CompanionMode;
use bot_glance_shared::ipc::UiRequestKind;
use bot_glance_shared::pet::{catalog, lines, DSH_PET_VERSION};
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, FileDialog, FileFilter, Label, Orientation, ProgressBar,
    Scale, ScrolledWindow, Separator, SpinButton, Switch, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const LINES_TEMPLATE_JSON: &str = r#"{
  "version": 1,
  "lines": {
    "work.thinking": ["让我想想怎么处理…"],
    "work.working": ["正在推进这一步，稍等一下~"],
    "work.waiting": ["这里等你确认一下~"],
    "work.success": ["搞定啦！"],
    "balance.low": ["{plan} 额度只剩 {remaining} 了，注意节奏哦"],
    "balance.empty": ["{plan} 的 {window} 额度已用完"]
  }
}
"#;

fn pet_group(entry: &catalog::Entry) -> usize {
    match entry.source {
        catalog::Source::Video(..) => 0,
        catalog::Source::Sprite(_) => 1,
        catalog::Source::Portrait(_) => 2,
    }
}

/// 下拉行左侧的小缩略图：图片型宠物解码首帧，视频型降级为通用图标。
fn entry_thumbnail(entry: &catalog::Entry, px: i32) -> gtk4::Widget {
    let Ok(image) = entry.preview() else {
        let icon = icons::widget(Icon::Companion, px - 4);
        icon.set_valign(Align::Center);
        return icon.upcast();
    };
    let bytes = glib::Bytes::from_owned(image.premul_bgra);
    let texture = gdk::MemoryTexture::new(
        image.width as i32,
        image.height as i32,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        image.width as usize * 4,
    );
    let image = gtk4::Image::from_paintable(Some(&texture));
    image.set_pixel_size(px);
    image.set_valign(Align::Center);
    image.upcast()
}

pub(super) fn build(client: &SettingsEditor, window: &Window) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_companion")));

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-err");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_wrap(true);
    feedback.set_visible(false);
    page.append(&feedback);

    let cfg = client.config();
    let initial_mode = cfg.pet.resolved_mode();

    // 1. 形态分段切换器（桌面宠物 | 极简徽章 | 隐藏）
    let mode_card = section_card(&i18n::t("wt.settings.form_title"));
    let seg = GtkBox::new(Orientation::Horizontal, 2);
    seg.add_css_class("bg-segmented");
    seg.set_homogeneous(true);
    let pet_btn = Button::with_label(&i18n::t("wt.settings.form_pet"));
    let badge_btn = Button::with_label(&i18n::t("wt.settings.form_badge"));
    let hidden_btn = Button::with_label(&i18n::t("wt.settings.form_hidden"));
    seg.append(&pet_btn);
    seg.append(&badge_btn);
    seg.append(&hidden_btn);
    mode_card.append(&seg);
    page.append(&mode_card);

    // 2. 桌宠专属区（按模式显隐）
    let pet_section = build_pet_section(&cfg, client, window, &feedback);
    page.append(&pet_section);

    // 3. 徽章专属区（按模式显隐）
    let badge_section = build_badge_section(&cfg, client, window, &feedback);
    page.append(&badge_section);

    // 4. 交互与 DSH 会话默认值（合并原「助手与交互」页，去除无用交互速览填充卡片）
    let interaction_section = build_interaction_section(&cfg, client, window, &feedback);
    page.append(&interaction_section);

    let sync_mode_ui = Rc::new({
        let pet_btn = pet_btn.clone();
        let badge_btn = badge_btn.clone();
        let hidden_btn = hidden_btn.clone();
        let pet_section = pet_section.clone();
        let badge_section = badge_section.clone();
        move |mode: CompanionMode| {
            for (btn, target) in [
                (&pet_btn, CompanionMode::Pet),
                (&badge_btn, CompanionMode::Badge),
                (&hidden_btn, CompanionMode::Hidden),
            ] {
                if mode == target {
                    btn.add_css_class("is-active");
                } else {
                    btn.remove_css_class("is-active");
                }
            }
            pet_section.set_visible(mode == CompanionMode::Pet);
            badge_section.set_visible(mode == CompanionMode::Badge);
        }
    });
    sync_mode_ui(initial_mode);

    for (btn, mode) in [
        (pet_btn, CompanionMode::Pet),
        (badge_btn, CompanionMode::Badge),
        (hidden_btn, CompanionMode::Hidden),
    ] {
        let client = client.clone();
        let sync = Rc::clone(&sync_mode_ui);
        let fb = feedback.clone();
        btn.connect_clicked(move |_| {
            match save_config_update(&client, |c| {
                c.pet.mode = mode.as_str().to_owned();
                c.pet.enabled = mode != CompanionMode::Hidden;
            }) {
                Ok(_) => {
                    fb.set_visible(false);
                    sync(mode);
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        });
    }

    wrap_scroll(&page)
}

fn build_pet_section(
    cfg: &bot_glance_shared::config::Config,
    client: &SettingsEditor,
    window: &Window,
    feedback: &Label,
) -> GtkBox {
    let wrap = GtkBox::new(Orientation::Vertical, 16);

    // 卡片 A：形象、图层与素材
    let appearance = section_card(&i18n::t("wt.settings.pet_title"));

    // 统一宠物库：永远单选，格式由共享 catalog 负责发现与去重。
    let catalog_entries = bot_glance_shared::pet::catalog::discover(cfg);
    let actions = GtkBox::new(Orientation::Horizontal, 8);
    let import = Button::with_label(&i18n::t("wt.pet.import_codex"));
    import.add_css_class("bg-btn-secondary");
    let import_folder = Button::with_label(&i18n::t("wt.pet.import_folder"));
    import_folder.add_css_class("bg-btn-secondary");

    let gallery = Button::with_label(&i18n::t("wt.petdex.title"));
    gallery.add_css_class("bg-btn-secondary");
    let editor = Button::with_label(&i18n::t("wt.pet.new_portrait"));
    editor.add_css_class("bg-btn-primary");
    actions.append(&import);
    actions.append(&import_folder);
    actions.append(&gallery);
    actions.append(&editor);
    appearance.append(&actions);
    let selected_id = if cfg.pet.selected.trim().is_empty() {
        catalog_entries
            .first()
            .map(|entry| entry.id.as_str())
            .unwrap_or("")
            .to_owned()
    } else {
        cfg.pet.selected.trim().to_owned()
    };
    if selected_id.starts_with("codex:") {
        let size = SpinButton::with_range(64.0, 480.0, 8.0);
        size.set_value(cfg.pet.codex.size as f64);
        let crisp = Switch::new();
        crisp.set_active(cfg.pet.codex.pixel_crisp);
        let patrol = Switch::new();
        patrol.set_active(cfg.pet.codex.patrol);
        let throw_switch = Switch::new();
        throw_switch.set_active(cfg.pet.codex.physics_throw);
        let client_size = client.clone();
        size.connect_value_changed(move |spin| {
            let value = spin.value_as_int().clamp(64, 480) as u32;
            let _ = save_config_update(&client_size, |c| c.pet.codex.size = value);
        });
        let client_crisp = client.clone();
        crisp.connect_state_set(move |_, active| {
            let _ = save_config_update(&client_crisp, |c| c.pet.codex.pixel_crisp = active);
            glib::Propagation::Proceed
        });
        let client_patrol = client.clone();
        patrol.connect_state_set(move |_, active| {
            let _ = save_config_update(&client_patrol, |c| c.pet.codex.patrol = active);
            glib::Propagation::Proceed
        });
        let client_throw = client.clone();
        throw_switch.connect_state_set(move |_, active| {
            let _ = save_config_update(&client_throw, |c| c.pet.codex.physics_throw = active);
            glib::Propagation::Proceed
        });
        appearance.append(&setting_row(&i18n::t("wt.pet.codex_size"), &size));
        appearance.append(&setting_row(&i18n::t("wt.pet.codex_crisp"), &crisp));
        appearance.append(&setting_row(&i18n::t("wt.pet.codex_patrol"), &patrol));
        appearance.append(&setting_row(&i18n::t("wt.pet.codex_throw"), &throw_switch));
    } else if selected_id.starts_with("portrait:") {
        let edit = Button::with_label(&i18n::t("wt.pet.edit_portrait"));
        edit.add_css_class("bg-btn-secondary");
        let client_edit = client.clone();
        let win_edit = window.clone();
        let id = selected_id.clone();
        edit.connect_clicked(move |_| {
            super::portrait_editor::open(&client_edit, &win_edit, Some(id.clone()))
        });
        appearance.append(&edit);
    }
    let client_import = client.clone();
    let win_import = window.clone();
    let fb_import = feedback.clone();
    import.connect_clicked(move |_| {
        let filter = FileFilter::new();
        filter.add_suffix("png");
        filter.add_suffix("webp");
        let filters = gio::ListStore::new::<FileFilter>();
        filters.append(&filter);
        let dialog = FileDialog::builder()
            .title(i18n::t("wt.pet.import_title"))
            .filters(&filters)
            .build();
        let client = client_import.clone();
        let fb = fb_import.clone();
        dialog.open(
            Some(&win_import),
            None::<&gio::Cancellable>,
            move |result| {
                if let Ok(file) = result {
                    if let Some(path) = file.path() {
                        match bot_glance_shared::pet::codex::import(&path) {
                            Ok(id) => {
                                fb.set_visible(false);
                                let _ = save_config_update(&client, |c| c.pet.selected = id);
                                client.ipc.fire(UiRequestKind::PromotePet);
                                if let Some(host) = client.host.upgrade() {
                                    host.refresh_companion();
                                }
                            }
                            Err(error) => {
                                fb.set_label(&i18n::t_args(
                                    "wt.pet.import_failed",
                                    &[("error", &error.to_string())],
                                ));
                                fb.set_visible(true);
                            }
                        }
                    }
                }
            },
        );
    });
    let client_folder = client.clone();
    let win_folder = window.clone();
    let fb_folder = feedback.clone();
    import_folder.connect_clicked(move |_| {
        let dialog = FileDialog::builder()
            .title(i18n::t("wt.pet.import_folder_title"))
            .build();
        let client = client_folder.clone();
        let fb = fb_folder.clone();
        dialog.select_folder(
            Some(&win_folder),
            None::<&gio::Cancellable>,
            move |result| {
                if let Ok(file) = result {
                    if let Some(path) = file.path() {
                        match bot_glance_shared::pet::codex::import(&path) {
                            Ok(id) => {
                                let id_save = id.clone();
                                let _ = save_config_update(&client, |c| c.pet.selected = id_save);
                                client.ipc.fire(UiRequestKind::PromotePet);
                                fb.set_visible(false);
                                if let Some(host) = client.host.upgrade() {
                                    host.refresh_companion();
                                }
                            }
                            Err(error) => {
                                fb.set_label(&i18n::t_args(
                                    "wt.pet.import_failed",
                                    &[("error", &error.to_string())],
                                ));
                                fb.set_visible(true)
                            }
                        }
                    }
                }
            },
        );
    });

    let client_gallery = client.clone();
    let win_gallery = window.clone();
    gallery.connect_clicked(move |_| super::codex_gallery::open(&client_gallery, &win_gallery));
    let client_editor = client.clone();
    let win_editor = window.clone();
    editor
        .connect_clicked(move |_| super::portrait_editor::open(&client_editor, &win_editor, None));

    let delete_button = Button::with_label(&i18n::t("wt.pet.delete"));
    delete_button.add_css_class("bg-btn-ghost");
    delete_button.set_visible(false);
    let active_entry = catalog_entries
        .iter()
        .find(|entry| !cfg.pet.selected.trim().is_empty() && entry.id == cfg.pet.selected.trim())
        .or_else(|| catalog_entries.first())
        .cloned();
    let current_id = Rc::new(RefCell::new(
        active_entry
            .as_ref()
            .map(|entry| entry.id.clone())
            .unwrap_or_default(),
    ));
    delete_button.set_visible(active_entry.as_ref().is_some_and(|entry| entry.managed));
    let dropdown = if let Some(active_entry) = active_entry.as_ref() {
        let trigger = GtkBox::new(Orientation::Horizontal, 6);
        trigger.append(&entry_thumbnail(active_entry, 20));
        let trigger_name = Label::new(Some(&active_entry.name));
        trigger_name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        trigger_name.set_single_line_mode(true);
        trigger.append(&trigger_name);
        trigger.append(&icons::widget(Icon::ChevronDown, 14));
        let popover = gtk4::Popover::new();
        popover.add_css_class("bg-popover");
        let list = GtkBox::new(Orientation::Vertical, 6);
        for (group_index, group_title) in [
            i18n::t("wt.pet.group.dsh_pet"),
            i18n::t("wt.pet.group.codex"),
            i18n::t("wt.pet.group.portrait"),
        ]
        .into_iter()
        .enumerate()
        {
            let rows = GtkBox::new(Orientation::Vertical, 2);
            for entry in catalog_entries
                .iter()
                .filter(|entry| pet_group(entry) == group_index)
            {
                let row_button = Button::new();
                row_button.add_css_class("bg-btn-ghost");
                row_button.add_css_class("bg-menu-row");
                let row = GtkBox::new(Orientation::Horizontal, 8);
                row.append(&entry_thumbnail(entry, 20));
                let name = Label::new(Some(&entry.name));
                name.set_xalign(0.0);
                name.set_hexpand(true);
                name.set_single_line_mode(true);
                name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                row.append(&name);
                if entry.id == *current_id.borrow() {
                    row.append(&icons::widget(Icon::Check, 14));
                }
                row_button.set_child(Some(&row));
                let chosen = entry.id.clone();
                let client = client.clone();
                let fb = feedback.clone();
                let popover = popover.clone();
                row_button.connect_clicked(move |_| {
                    match save_config_update(&client, |c| c.pet.selected = chosen.clone()) {
                        Ok(_) => {
                            fb.set_visible(false);
                            popover.popdown();
                            if let Some(host) = client.host.upgrade() {
                                host.refresh_companion();
                            }
                        }
                        Err(error) => {
                            fb.set_label(&error);
                            fb.set_visible(true);
                        }
                    }
                });
                rows.append(&row_button);
            }
            if rows.first_child().is_none() {
                continue;
            }
            let expander = gtk4::Expander::new(Some(&group_title));
            expander.set_expanded(true);
            expander.set_child(Some(&rows));
            list.append(&expander);
        }
        popover.set_child(Some(&list));
        let picker = Button::new();
        picker.add_css_class("bg-pet-picker");
        picker.set_child(Some(&trigger));
        popover.set_parent(&picker);
        let popover_click = popover.clone();
        picker.connect_clicked(move |_| popover_click.popup());
        appearance.append(&setting_row(&i18n::t("wt.pet.current"), &picker));
        Some(picker)
    } else {
        None
    };

    if dropdown.is_some() {
        let entries = catalog_entries.clone();
        let client = client.clone();
        let fb = feedback.clone();
        let win = window.clone();
        let weak_host = client.host.clone();
        let current_id_delete = current_id.clone();
        delete_button.connect_clicked(move |_| {
            let Some(entry) = entries
                .iter()
                .find(|entry| entry.id == *current_id_delete.borrow())
                .cloned()
            else {
                return;
            };
            if !entry.managed {
                return;
            }
            let dialog = gtk4::AlertDialog::builder()
                .message(i18n::t_args(
                    "wt.pet.delete_confirm",
                    &[("name", &entry.name)],
                ))
                .buttons([i18n::t("wt.pet.cancel"), i18n::t("wt.pet.delete")])
                .cancel_button(0)
                .default_button(0)
                .build();
            let client = client.clone();
            let fb = fb.clone();
            let host = weak_host.clone();
            dialog.choose(Some(&win), None::<&gio::Cancellable>, move |answer| {
                if matches!(answer, Ok(1)) {
                    match entry.delete() {
                        Ok(()) => {
                            let _ = save_config_update(&client, |c| c.pet.selected.clear());
                            if let Some(host) = host.upgrade() {
                                host.refresh_companion();
                            }
                        }
                        Err(error) => {
                            fb.set_label(&error.to_string());
                            fb.set_visible(true);
                        }
                    }
                }
            });
        });
        appearance.append(&delete_button);
    }

    let layer_seg = GtkBox::new(Orientation::Horizontal, 2);
    layer_seg.add_css_class("bg-segmented");
    let overlay_btn = Button::with_label(&i18n::t("wt.settings.layer_overlay_human"));
    let top_btn = Button::with_label(&i18n::t("wt.settings.layer_top_human"));
    if cfg.pet.layer.eq_ignore_ascii_case("top") {
        top_btn.add_css_class("is-active");
    } else {
        overlay_btn.add_css_class("is-active");
    }
    overlay_btn.connect_clicked({
        let client = client.clone();
        let ob = overlay_btn.clone();
        let tb = top_btn.clone();
        let fb = feedback.clone();
        move |_| {
            if let Err(msg) = save_config_update(&client, |c| c.pet.layer = "overlay".to_owned()) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                ob.add_css_class("is-active");
                tb.remove_css_class("is-active");
                fb.set_visible(false);
            }
        }
    });
    top_btn.connect_clicked({
        let client = client.clone();
        let ob = overlay_btn.clone();
        let tb = top_btn.clone();
        let fb = feedback.clone();
        move |_| {
            if let Err(msg) = save_config_update(&client, |c| c.pet.layer = "top".to_owned()) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                tb.add_css_class("is-active");
                ob.remove_css_class("is-active");
                fb.set_visible(false);
            }
        }
    });
    layer_seg.append(&overlay_btn);
    layer_seg.append(&top_btn);
    appearance.append(&setting_row(
        &i18n::t("wt.settings.pet_layer_title"),
        &layer_seg,
    ));

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    appearance.append(&sep);

    // 桌宠素材下载与更新
    let managed = assets::managed_root();
    let installed_count = managed
        .as_deref()
        .and_then(|root| assets::load_assets(root).ok())
        .map(|info| info.idle.len())
        .unwrap_or(0);
    let assets_status = Label::new(Some(&if installed_count > 0 {
        i18n::t_args(
            "wt.settings.assets_installed_short",
            &[
                ("version", DSH_PET_VERSION),
                ("count", &installed_count.to_string()),
            ],
        )
    } else {
        i18n::t_args(
            "wt.settings.assets_missing_short",
            &[("version", DSH_PET_VERSION)],
        )
    }));
    assets_status.add_css_class("bg-secondary");
    assets_status.set_halign(Align::Start);

    let dl_btn = Button::with_label(&if installed_count > 0 {
        i18n::t("wt.settings.pet_assets_update")
    } else {
        i18n::t("wt.settings.pet_assets_download")
    });
    dl_btn.add_css_class(if installed_count > 0 {
        "bg-btn-secondary"
    } else {
        "bg-btn-primary"
    });

    let progress_bar = ProgressBar::new();
    progress_bar.set_visible(false);

    let assets_row = GtkBox::new(Orientation::Horizontal, 12);
    let assets_left = GtkBox::new(Orientation::Vertical, 2);
    assets_left.set_hexpand(true);
    let assets_title = Label::new(Some(&i18n::t("wt.settings.assets_title")));
    assets_title.add_css_class("bg-body");
    assets_title.set_halign(Align::Start);
    assets_left.append(&assets_title);
    assets_left.append(&assets_status);
    assets_row.append(&assets_left);
    dl_btn.set_valign(Align::Center);
    assets_row.append(&dl_btn);
    appearance.append(&assets_row);
    appearance.append(&progress_bar);

    if let Some(host) = client.host.upgrade() {
        host.download
            .bind(&dl_btn, &progress_bar, &assets_status, feedback);
    }
    dl_btn.connect_clicked({
        let weak = client.host.clone();
        move |_| {
            let Some(host) = weak.upgrade() else { return };
            let Some(target) = assets::managed_root() else {
                host.show_error(Some(i18n::t("wt.settings.assets_root_unavailable")));
                return;
            };
            start_download(host, move |progress| {
                download::download_blocking(&target, progress)
            });
        }
    });

    wrap.append(&appearance);

    // 卡片 B：台词包（支持浏览 + 一键导出合法模板 JSON）
    let lines_card = section_card(&i18n::t("wt.settings.lines_title"));
    let lines_row = GtkBox::new(Orientation::Horizontal, 8);
    let lines_entry = Entry::new();
    lines_entry.add_css_class("bg-entry");
    lines_entry.set_hexpand(true);
    lines_entry.set_text(&cfg.pet.lines_file);
    lines_entry.set_placeholder_text(Some(&i18n::t("wt.settings.lines_builtin_active")));

    let lines_status = Label::new(None);
    lines_status.add_css_class("bg-secondary");
    lines_status.set_halign(Align::Start);
    lines_status.set_wrap(true);
    lines_status.set_visible(false);

    let browse_lines = Button::with_label(&i18n::t("wt.settings.browse"));
    browse_lines.add_css_class("bg-btn-secondary");
    let export_tmpl = Button::with_label(&i18n::t("wt.settings.export_lines_template"));
    export_tmpl.add_css_class("bg-btn-ghost");
    let clear_lines = Button::with_label(&i18n::t("wt.settings.lines_builtin"));
    clear_lines.add_css_class("bg-btn-ghost");

    let apply_lines_path = Rc::new({
        let client = client.clone();
        let entry = lines_entry.clone();
        let status = lines_status.clone();
        let fb = feedback.clone();
        move |path_str: String| {
            let trimmed = path_str.trim().to_owned();
            if !trimmed.is_empty() {
                if let Err(reason) = lines::validate_file(&trimmed) {
                    fb.set_label(&i18n::t_args(
                        "wt.settings.lines_invalid",
                        &[("reason", &reason)],
                    ));
                    fb.set_visible(true);
                    return;
                }
            }
            match save_config_update(&client, |c| c.pet.lines_file = trimmed.clone()) {
                Ok(_) => {
                    entry.set_text(&trimmed);
                    fb.set_visible(false);
                    status.set_label(&if trimmed.is_empty() {
                        i18n::t("wt.settings.lines_reset")
                    } else {
                        i18n::t("wt.settings.lines_enabled")
                    });
                    status.set_visible(true);
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        }
    });

    browse_lines.connect_clicked({
        let win = window.clone();
        let apply = Rc::clone(&apply_lines_path);
        move |_| {
            let filter = FileFilter::new();
            filter.set_name(Some(&i18n::t("wt.settings.lines_filter")));
            filter.add_pattern("*.json");
            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.lines_choose"))
                .filters(&filters)
                .build();
            let apply_done = Rc::clone(&apply);
            dialog.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        apply_done(path.display().to_string());
                    }
                }
            });
        }
    });

    export_tmpl.connect_clicked({
        let win = window.clone();
        let status = lines_status.clone();
        let fb = feedback.clone();
        move |_| {
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.export_lines_template"))
                .initial_name("bot-glance-lines.json")
                .build();
            let st = status.clone();
            let f = fb.clone();
            dialog.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        match std::fs::write(&path, LINES_TEMPLATE_JSON) {
                            Ok(()) => {
                                f.set_visible(false);
                                st.set_label(&i18n::t_args(
                                    "wt.settings.lines_template_exported",
                                    &[("path", &path.display().to_string())],
                                ));
                                st.set_visible(true);
                            }
                            Err(e) => {
                                f.set_label(&e.to_string());
                                f.set_visible(true);
                            }
                        }
                    }
                }
            });
        }
    });

    clear_lines.connect_clicked({
        let apply = Rc::clone(&apply_lines_path);
        move |_| apply(String::new())
    });

    lines_entry.connect_activate({
        let apply = Rc::clone(&apply_lines_path);
        move |e| apply(e.text().to_string())
    });

    lines_row.append(&lines_entry);
    lines_row.append(&browse_lines);
    lines_card.append(&lines_row);

    let lines_actions = GtkBox::new(Orientation::Horizontal, 8);
    lines_actions.append(&export_tmpl);
    lines_actions.append(&clear_lines);
    lines_card.append(&lines_actions);
    lines_card.append(&lines_status);
    wrap.append(&lines_card);

    wrap
}

fn build_badge_section(
    cfg: &bot_glance_shared::config::Config,
    client: &SettingsEditor,
    window: &Window,
    feedback: &Label,
) -> GtkBox {
    let card = section_card(&i18n::t("wt.settings.widget_title"));

    // 尺寸 SpinButton
    let size_spin = SpinButton::with_range(36.0, 96.0, 4.0);
    size_spin.set_value(f64::from(cfg.widget.size));
    size_spin.connect_value_changed({
        let client = client.clone();
        let fb = feedback.clone();
        move |sp| {
            let val = sp.value_as_int();
            if let Err(msg) = save_config_update(&client, |c| c.widget.size = val) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                fb.set_visible(false);
            }
        }
    });
    card.append(&setting_row(
        &i18n::t("wt.settings.widget_size"),
        &size_spin,
    ));

    // 不透明度 Scale
    let opacity_box = GtkBox::new(Orientation::Horizontal, 8);
    let opacity_scale = Scale::with_range(Orientation::Horizontal, 0.2, 1.0, 0.05);
    opacity_scale.set_size_request(160, -1);
    opacity_scale.set_draw_value(false);
    opacity_scale.set_value(cfg.widget.opacity);
    let opacity_lbl = Label::new(Some(&i18n::t_args(
        "wt.settings.widget_opacity_value",
        &[("percent", &(cfg.widget.opacity * 100.0).round().to_string())],
    )));
    opacity_lbl.add_css_class("bg-mono");
    opacity_scale.connect_value_changed({
        let client = client.clone();
        let lbl = opacity_lbl.clone();
        let fb = feedback.clone();
        move |sc| {
            let v = (sc.value() * 20.0).round() / 20.0;
            lbl.set_label(&i18n::t_args(
                "wt.settings.widget_opacity_value",
                &[("percent", &(v * 100.0).round().to_string())],
            ));
            if let Err(msg) = save_config_update(&client, |c| c.widget.opacity = v) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    opacity_box.append(&opacity_scale);
    opacity_box.append(&opacity_lbl);
    card.append(&setting_row(
        &i18n::t("wt.settings.widget_opacity"),
        &opacity_box,
    ));

    // 自定义图标（全宽输入框 + 原生文件选择器）
    let icon_lbl = Label::new(Some(&i18n::t("wt.settings.widget_icon")));
    icon_lbl.add_css_class("bg-body");
    icon_lbl.set_halign(Align::Start);
    card.append(&icon_lbl);

    let icon_row = GtkBox::new(Orientation::Horizontal, 8);
    let icon_entry = Entry::new();
    icon_entry.add_css_class("bg-entry");
    icon_entry.set_hexpand(true);
    icon_entry.set_text(&cfg.widget.icon_path);
    icon_entry.set_placeholder_text(Some("~/.config/bot-glance/icon.png"));
    let browse_icon = Button::with_label(&i18n::t("wt.settings.browse"));
    browse_icon.add_css_class("bg-btn-secondary");
    browse_icon.connect_clicked({
        let win = window.clone();
        let entry = icon_entry.clone();
        let client = client.clone();
        let fb = feedback.clone();
        move |_| {
            let filter = FileFilter::new();
            for ext in ["png", "svg"] {
                filter.add_suffix(ext);
            }
            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);
            let dialog = FileDialog::builder().filters(&filters).build();
            let e = entry.clone();
            let c = client.clone();
            let f = fb.clone();
            dialog.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        let s = p.display().to_string();
                        e.set_text(&s);
                        if let Err(msg) = save_config_update(&c, |cfg| cfg.widget.icon_path = s) {
                            f.set_label(&msg);
                            f.set_visible(true);
                        }
                    }
                }
            });
        }
    });
    icon_entry.connect_activate({
        let client = client.clone();
        let fb = feedback.clone();
        move |e| {
            let s = e.text().trim().to_owned();
            if let Err(msg) = save_config_update(&client, |c| c.widget.icon_path = s) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    icon_row.append(&icon_entry);
    icon_row.append(&browse_icon);
    card.append(&icon_row);

    let reset_btn = Button::with_label(&i18n::t("wt.settings.reset_widget_position"));
    reset_btn.add_css_class("bg-btn-ghost");
    reset_btn.set_halign(Align::Start);
    reset_btn.connect_clicked({
        let client = client.clone();
        move |_| client.ipc.fire(UiRequestKind::ResetBadgePosition)
    });
    card.append(&reset_btn);

    card
}

fn build_interaction_section(
    cfg: &bot_glance_shared::config::Config,
    client: &SettingsEditor,
    window: &Window,
    feedback: &Label,
) -> GtkBox {
    let card = section_card(&i18n::t("wt.settings.assistant_interaction_title"));

    let long_press = SpinButton::with_range(50.0, 2000.0, 50.0);
    long_press.set_value(cfg.widget.long_press_ms as f64);
    long_press.connect_value_changed({
        let client = client.clone();
        let fb = feedback.clone();
        move |sp| {
            let ms = sp.value_as_int().max(0) as u64;
            if let Err(msg) = save_config_update(&client, |c| c.widget.long_press_ms = ms) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    card.append(&setting_row(
        &i18n::t("wt.settings.assistant_long_press_label"),
        &long_press,
    ));

    let done_toast = SpinButton::with_range(0.0, 60.0, 1.0);
    done_toast.set_value(cfg.widget.done_toast_secs as f64);
    done_toast.set_tooltip_text(Some(&i18n::t("wt.settings.assistant_toast_note")));
    done_toast.connect_value_changed({
        let client = client.clone();
        let fb = feedback.clone();
        move |sp| {
            let secs = sp.value_as_int().max(0) as u64;
            if let Err(msg) = save_config_update(&client, |c| c.widget.done_toast_secs = secs) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    card.append(&setting_row(
        &i18n::t("wt.settings.assistant_done_toast_label"),
        &done_toast,
    ));

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    card.append(&sep);

    // 默认工作目录（宽输入框 + 原生文件夹选择器）
    let cwd_lbl = Label::new(Some(&i18n::t("wt.settings.assistant_cwd_label")));
    cwd_lbl.add_css_class("bg-body");
    cwd_lbl.set_halign(Align::Start);
    card.append(&cwd_lbl);

    let cwd_row = GtkBox::new(Orientation::Horizontal, 8);
    let cwd_entry = Entry::new();
    cwd_entry.add_css_class("bg-entry");
    cwd_entry.set_hexpand(true);
    cwd_entry.set_text(&cfg.pet.default_cwd);
    cwd_entry.set_placeholder_text(Some(&i18n::t("wt.settings.assistant_cwd_placeholder")));
    cwd_entry.connect_activate({
        let client = client.clone();
        let fb = feedback.clone();
        move |e| {
            let val = e.text().trim().to_owned();
            if let Err(msg) = save_config_update(&client, |c| c.pet.default_cwd = val) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                fb.set_visible(false);
            }
        }
    });
    let folder_btn = Button::with_label(&i18n::t("wt.settings.choose_folder"));
    folder_btn.add_css_class("bg-btn-secondary");
    folder_btn.connect_clicked({
        let win = window.clone();
        let entry = cwd_entry.clone();
        let client = client.clone();
        let fb = feedback.clone();
        move |_| {
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.assistant_cwd_label"))
                .build();
            let e = entry.clone();
            let c = client.clone();
            let f = fb.clone();
            dialog.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        let s = p.display().to_string();
                        e.set_text(&s);
                        if let Err(msg) = save_config_update(&c, |cfg| cfg.pet.default_cwd = s) {
                            f.set_label(&msg);
                            f.set_visible(true);
                        }
                    }
                }
            });
        }
    });
    cwd_row.append(&cwd_entry);
    cwd_row.append(&folder_btn);
    card.append(&cwd_row);

    // 自动新会话：直观分钟/小时预设（告别让用户算 1800 秒）
    let presets: [(u64, String); 4] = [
        (
            600,
            i18n::t_args("wt.settings.minutes_suffix", &[("mins", "10")]),
        ),
        (
            1800,
            i18n::t_args("wt.settings.minutes_suffix", &[("mins", "30")]),
        ),
        (
            3600,
            i18n::t_args("wt.settings.hours_suffix", &[("hours", "1")]),
        ),
        (
            14400,
            i18n::t_args("wt.settings.hours_suffix", &[("hours", "4")]),
        ),
    ];
    let preset_seg = GtkBox::new(Orientation::Horizontal, 2);
    preset_seg.add_css_class("bg-segmented");
    let preset_btns: Rc<RefCell<Vec<(u64, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    let syncing = Rc::new(Cell::new(false));
    let custom = SpinButton::with_range(1.0, 86400.0, 1.0);
    custom.set_value(cfg.pet.auto_new_session_secs as f64);
    for (secs, label) in presets {
        let b = Button::with_label(&label);
        if cfg.pet.auto_new_session_secs == secs {
            b.add_css_class("is-active");
        }
        let client = client.clone();
        let all = Rc::clone(&preset_btns);
        let fb = feedback.clone();
        let sync = Rc::clone(&syncing);
        let custom = custom.clone();
        b.connect_clicked(move |_| {
            if sync.get() {
                return;
            }
            if let Err(msg) = save_config_update(&client, |c| c.pet.auto_new_session_secs = secs) {
                fb.set_label(&msg);
                fb.set_visible(true);
                return;
            }
            fb.set_visible(false);
            sync.set(true);
            custom.set_value(secs as f64);
            sync.set(false);
            for (s, btn) in all.borrow().iter() {
                if *s == secs {
                    btn.add_css_class("is-active");
                } else {
                    btn.remove_css_class("is-active");
                }
            }
        });
        preset_btns.borrow_mut().push((secs, b.clone()));
        preset_seg.append(&b);
    }
    card.append(&setting_row(
        &i18n::t("wt.settings.assistant_auto_session_label"),
        &preset_seg,
    ));

    custom.connect_value_changed({
        let client = client.clone();
        move |spin| {
            if syncing.get() {
                return;
            }
            let secs = spin.value_as_int() as u64;
            if save_config_update(&client, |c| c.pet.auto_new_session_secs = secs).is_ok() {
                for (s, btn) in preset_btns.borrow().iter() {
                    if *s == secs {
                        btn.add_css_class("is-active");
                    } else {
                        btn.remove_css_class("is-active");
                    }
                }
            }
        }
    });
    card.append(&setting_row(
        &i18n::t("wt.settings.custom_session_seconds"),
        &custom,
    ));

    // DS-Bot 绑定开关（开启后才展开 Bot ID 输入框）
    let ds_bot_switch = Switch::new();
    ds_bot_switch.add_css_class("bg-switch");
    ds_bot_switch.set_active(cfg.pet.ds_bot_enabled);

    let ds_bot_id_row = GtkBox::new(Orientation::Horizontal, 8);
    let ds_bot_id_entry = Entry::new();
    ds_bot_id_entry.add_css_class("bg-entry");
    ds_bot_id_entry.set_hexpand(true);
    ds_bot_id_entry.set_text(&cfg.pet.ds_bot_id);
    ds_bot_id_entry.set_placeholder_text(Some(&i18n::t(
        "wt.settings.assistant_ds_bot_id_placeholder",
    )));
    ds_bot_id_entry.connect_activate({
        let client = client.clone();
        let fb = feedback.clone();
        move |e| {
            let v = e.text().trim().to_owned();
            if let Err(msg) = save_config_update(&client, |c| c.pet.ds_bot_id = v) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    ds_bot_id_row.append(&ds_bot_id_entry);
    ds_bot_id_row.set_visible(cfg.pet.ds_bot_enabled);

    ds_bot_switch.connect_state_set({
        let client = client.clone();
        let id_row = ds_bot_id_row.clone();
        let fb = feedback.clone();
        move |_, active| {
            match save_config_update(&client, |c| c.pet.ds_bot_enabled = active) {
                Ok(_) => {
                    id_row.set_visible(active);
                    fb.set_visible(false);
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
            glib::Propagation::Proceed
        }
    });
    card.append(&setting_row(
        &i18n::t("wt.settings.assistant_ds_bot_switch"),
        &ds_bot_switch,
    ));
    card.append(&ds_bot_id_row);

    card
}

// 下载属于设置宿主而非某次创建的窗口；重开或换语言时只更换显示控件。
#[derive(Default)]
pub(super) struct DownloadState {
    pub(super) running: Cell<bool>,
    progress: Cell<(usize, usize)>,
    view: RefCell<Option<DownloadView>>,
}

struct DownloadView {
    button: Button,
    progress: ProgressBar,
    status: Label,
    feedback: Label,
}

impl DownloadState {
    fn bind(&self, button: &Button, progress: &ProgressBar, status: &Label, feedback: &Label) {
        self.view.replace(Some(DownloadView {
            button: button.clone(),
            progress: progress.clone(),
            status: status.clone(),
            feedback: feedback.clone(),
        }));
        if self.running.get() {
            self.update(self.progress.get());
        }
    }

    fn update(&self, (done, total): (usize, usize)) {
        self.progress.set((done, total));
        if let Some(view) = self.view.borrow().as_ref() {
            view.button.set_sensitive(false);
            view.button
                .set_label(&i18n::t("wt.settings.pet_assets_downloading"));
            view.progress.set_visible(true);
            view.progress
                .set_fraction(done as f64 / total.max(1) as f64);
            if total > 0 {
                view.status.set_label(&i18n::t_args(
                    "wt.settings.pet_assets_progress",
                    &[("done", &done.to_string()), ("total", &total.to_string())],
                ));
            }
        }
    }
}

// 线程创建失败、通道提前断开与下载失败都必须经过同一个收尾路径。
pub(super) fn start_download(
    host: Rc<super::SettingsHost>,
    worker: impl FnOnce(Box<dyn Fn(usize, usize) + Send + Sync>) -> Result<usize, i18n::LocalizedMessage>
        + Send
        + 'static,
) {
    if host.download.running.replace(true) {
        return;
    }
    let hold = host.app.hold();
    host.download.update((0, 0));
    (host.on_activity_changed)();
    let (tx, rx) = async_channel::unbounded();
    let task = std::thread::Builder::new()
        .name("pet-assets-dl".into())
        .spawn(move || {
            let progress = tx.clone();
            let result = worker(Box::new(move |done, total| {
                let _ = progress.send_blocking(Ok((done, total)));
            }));
            let _ = tx.send_blocking(Err(result));
        });
    glib::MainContext::default().spawn_local(async move {
        let _hold = hold;
        let result = loop {
            match rx.recv().await {
                Ok(Ok(progress)) => host.download.update(progress),
                Ok(Err(result)) => break result.map_err(|e| e.render(i18n::active())),
                Err(_) => break Err(i18n::t("wt.settings.download_interrupted")),
            }
        };
        if let Err(error) = task {
            eprintln!("pet-assets-dl: {error}");
        }
        host.download.running.set(false);
        if result.is_ok() {
            host.client.fire(UiRequestKind::PromotePet);
        }
        if let Some(view) = host.download.view.borrow().as_ref() {
            view.progress.set_visible(false);
            view.button.set_sensitive(true);
            view.feedback.set_visible(result.is_err());
            match result {
                Ok(count) => {
                    view.button
                        .set_label(&i18n::t("wt.settings.pet_assets_update"));
                    view.status.set_label(&i18n::t_args(
                        "wt.settings.pet_assets_downloaded",
                        &[("count", &count.to_string())],
                    ));
                }
                Err(reason) => {
                    view.button
                        .set_label(&i18n::t("wt.settings.pet_assets_download"));
                    view.status.set_label("");
                    view.feedback.set_label(&i18n::t_args(
                        "wt.settings.pet_assets_failed",
                        &[("reason", &reason)],
                    ));
                }
            }
        }
        (host.on_activity_changed)();
    });
}

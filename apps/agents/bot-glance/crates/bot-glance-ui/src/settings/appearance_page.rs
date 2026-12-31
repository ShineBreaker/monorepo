//! 设置页 2：「外观」—— 可视化形态缩略卡、图形化宠物卡片画廊、所选宠物检查区与实时徽章舞台。
//!
//! 严格遵循 `docs/DESIGN.md`：
//! - 图形服务于真实信息与直接操控：真实缩略图（含 dsh-pet 角色预览与像素锐利缩放）、实时徽章预览；
//! - 先选宠物再调参：画廊居上、所选宠专属参数与操作紧随其后；
//! - 选项卡片本身只呈现名称，来源类型收敛到分组标题；
//! - 全控件无边框实心色阶，滑块与开关统一风格。

use super::widgets::{image_preview_area, paint_decoded_fit, slider_row};
use super::{
    page_header, png_image, save_config_update, section_card, wrap_scroll, SettingsEditor,
    APP_ICON_PNG,
};
use crate::download;
use crate::icons::{self, Icon};
use crate::style;
use bot_glance_core::i18n;
use bot_glance_core::pet_assets as assets;
use bot_glance_shared::config::{CompanionMode, Config};
use bot_glance_shared::ipc::UiRequestKind;
use bot_glance_shared::pet::image::{decode_image_path, DecodedImage};
use bot_glance_shared::pet::portrait::{Portrait, STATES};
use bot_glance_shared::pet::{catalog, DSH_PET_VERSION};
use gtk4::cairo::Context;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DrawingArea, FileDialog, FileFilter, FlowBox, Label, Orientation,
    Overlay, Popover, ProgressBar, ScrolledWindow, SelectionMode, Separator, Switch, Window,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

fn pet_group(entry: &catalog::Entry) -> usize {
    match entry.source {
        catalog::Source::Video(..) => 0,
        catalog::Source::Sprite(_) => 1,
        catalog::Source::Portrait(_) => 2,
    }
}

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

/// 构造形态卡片内的小型桌面示意图（宠物态嵌真实当前宠缩略图，徽章态嵌实时圆点，隐藏态显托盘角标）。
fn mode_graphic(
    mode: CompanionMode,
    active_preview: Option<(Rc<DecodedImage>, bool)>,
    badge_opacity: f64,
) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(148);
    area.set_content_height(56);
    area.set_halign(Align::Center);
    area.set_can_target(false);
    area.set_draw_func(move |_, cr, w, h| {
        let p = style::cairo_palette();
        let w = f64::from(w);
        let h = f64::from(h);

        // 迷你桌面画布
        rounded_rect(cr, 1.0, 1.0, w - 2.0, h - 2.0, 8.0);
        cr.set_source_rgb(p.canvas.0, p.canvas.1, p.canvas.2);
        let _ = cr.fill();

        // 柔和的迷你应用窗口轮廓（纯色阶，不描边）
        rounded_rect(cr, 10.0, 9.0, w * 0.52, h - 24.0, 5.0);
        cr.set_source_rgb(p.surface.0, p.surface.1, p.surface.2);
        let _ = cr.fill();

        // 底部极细任务栏/托盘条
        let bar_h = 8.0;
        rounded_rect(cr, 6.0, h - bar_h - 4.0, w - 12.0, bar_h, 4.0);
        cr.set_source_rgb(p.track.0, p.track.1, p.track.2);
        let _ = cr.fill();

        match mode {
            CompanionMode::Pet => {
                // 迷你气泡
                rounded_rect(cr, w - 58.0, 8.0, 44.0, 13.0, 6.0);
                cr.set_source_rgb(p.surface.0, p.surface.1, p.surface.2);
                let _ = cr.fill();
                cr.set_source_rgba(p.ink_muted.0, p.ink_muted.1, p.ink_muted.2, 0.55);
                cr.set_line_width(1.6);
                cr.set_line_cap(gtk4::cairo::LineCap::Round);
                cr.move_to(w - 50.0, 14.5);
                cr.line_to(w - 22.0, 14.5);
                let _ = cr.stroke();

                if let Some((img, crisp)) = active_preview.as_ref() {
                    paint_decoded_fit(cr, img, w - 44.0, 17.0, 30.0, 29.0, *crisp);
                } else {
                    // 无本地素材时的紧凑伴侣剪影
                    let cx = w - 28.0;
                    let cy = 33.0;
                    rounded_rect(cr, cx - 12.0, cy - 10.0, 24.0, 20.0, 7.0);
                    cr.set_source_rgb(p.accent.0, p.accent.1, p.accent.2);
                    let _ = cr.fill();
                    cr.set_source_rgb(p.surface.0, p.surface.1, p.surface.2);
                    cr.arc(cx - 4.2, cy - 1.0, 1.8, 0.0, 2.0 * PI);
                    let _ = cr.fill();
                    cr.arc(cx + 4.2, cy - 1.0, 1.8, 0.0, 2.0 * PI);
                    let _ = cr.fill();
                }
            }
            CompanionMode::Badge => {
                let cx = w - 24.0;
                let cy = h - 26.0;
                let r = 11.0;
                let alpha = badge_opacity.clamp(0.35, 1.0);
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_source_rgba(p.ink.0, p.ink.1, p.ink.2, 0.16 * alpha);
                let _ = cr.fill();
                cr.arc(cx, cy, r - 1.0, 0.0, 2.0 * PI);
                cr.set_source_rgba(p.accent.0, p.accent.1, p.accent.2, 0.9 * alpha);
                cr.set_line_width(2.0);
                let _ = cr.stroke();
                cr.arc(cx, cy, 3.4, 0.0, 2.0 * PI);
                cr.set_source_rgba(p.accent.0, p.accent.1, p.accent.2, alpha);
                let _ = cr.fill();
            }
            CompanionMode::Hidden => {
                // 仅托盘区亮一枚小圆点，桌面区域完全留白
                cr.arc(w - 14.0, h - bar_h * 0.5 - 4.0, 2.5, 0.0, 2.0 * PI);
                cr.set_source_rgb(p.accent.0, p.accent.1, p.accent.2);
                let _ = cr.fill();
            }
        }
    });
    area
}

pub(super) fn build(
    client: &SettingsEditor,
    window: &Window,
    on_language_changed: Rc<dyn Fn()>,
) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_pet")));

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-err");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_wrap(true);
    feedback.set_visible(false);
    page.append(&feedback);

    let cfg = client.config();
    let initial_mode = cfg.pet.resolved_mode();
    let catalog_entries = catalog::discover(&cfg);
    let active_entry = catalog_entries
        .iter()
        .find(|entry| !cfg.pet.selected.trim().is_empty() && entry.id == cfg.pet.selected.trim())
        .or_else(|| catalog_entries.first())
        .cloned();
    let active_preview = active_entry.as_ref().and_then(|entry| {
        entry.preview().ok().map(|img| {
            (
                Rc::new(img),
                matches!(entry.source, catalog::Source::Sprite(_)),
            )
        })
    });

    // 1. 可视化形态缩略卡（桌面宠物 / 极简徽章 / 隐藏）
    let mode_card = section_card(&i18n::t("wt.settings.form_title"));
    let mode_row = GtkBox::new(Orientation::Horizontal, 10);
    mode_row.set_homogeneous(true);

    let make_mode_btn = |mode: CompanionMode, title: String| -> Button {
        let btn = Button::new();
        btn.add_css_class("bg-mode-card");
        btn.set_hexpand(true);
        let inner = GtkBox::new(Orientation::Vertical, 8);
        inner.set_halign(Align::Center);
        inner.append(&mode_graphic(
            mode,
            if mode == CompanionMode::Pet {
                active_preview.clone()
            } else {
                None
            },
            cfg.widget.opacity,
        ));
        let lbl = Label::new(Some(&title));
        lbl.set_halign(Align::Center);
        inner.append(&lbl);
        btn.set_child(Some(&inner));
        btn
    };

    let pet_btn = make_mode_btn(CompanionMode::Pet, i18n::t("wt.settings.form_pet"));
    let badge_btn = make_mode_btn(CompanionMode::Badge, i18n::t("wt.settings.form_badge"));
    let hidden_btn = make_mode_btn(CompanionMode::Hidden, i18n::t("wt.settings.form_hidden"));
    mode_row.append(&pet_btn);
    mode_row.append(&badge_btn);
    mode_row.append(&hidden_btn);
    mode_card.append(&mode_row);
    page.append(&mode_card);

    // 2. 桌宠画廊与专属参数（宠物形态时显现）
    let pet_section = build_pet_section(
        &cfg,
        &catalog_entries,
        active_entry.as_ref(),
        client,
        window,
        &feedback,
    );
    page.append(&pet_section);

    // 3. 极简徽章实时预览舞台（徽章形态时显现）
    let badge_section = build_badge_section(&cfg, client, window, &feedback);
    page.append(&badge_section);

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
            match save_config_update(&client, |c| c.pet.set_companion_mode(mode)) {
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

    // 4. 界面语言：跟随系统或手动覆盖
    let lang_card = section_card("");
    let lang_seg = GtkBox::new(Orientation::Horizontal, 2);
    lang_seg.add_css_class("bg-segmented");
    for (tag, label) in [
        ("auto", i18n::t("wt.settings.language_auto")),
        ("zh-CN", i18n::t("wt.settings.language_zh")),
        ("en", i18n::t("wt.settings.language_en")),
    ] {
        let btn = Button::with_label(&label);
        if cfg.ui.language.eq_ignore_ascii_case(tag) {
            btn.add_css_class("is-active");
        }
        let client = client.clone();
        let on_lang = Rc::clone(&on_language_changed);
        btn.connect_clicked(move |_| {
            if save_config_update(&client, |c| c.ui.language = tag.to_owned()).is_ok() {
                crate::refresh_locale();
                on_lang();
            }
        });
        lang_seg.append(&btn);
    }
    lang_card.append(&super::setting_row(
        &i18n::t("wt.settings.language_title"),
        &lang_seg,
    ));
    page.append(&lang_card);

    wrap_scroll(&page)
}

fn build_pet_section(
    cfg: &Config,
    catalog_entries: &[catalog::Entry],
    active_entry: Option<&catalog::Entry>,
    client: &SettingsEditor,
    window: &Window,
    feedback: &Label,
) -> GtkBox {
    let card = section_card("");
    card.set_spacing(12);

    // 卡片顶栏：标题 + 右侧精简来源入口（Petdex 社区 / 新建立绘 / 本地导入菜单）
    let header = GtkBox::new(Orientation::Horizontal, 8);
    header.set_valign(Align::Center);
    let title = Label::new(Some(&i18n::t("wt.settings.pet_title")));
    title.add_css_class("bg-heading");
    title.set_hexpand(true);
    title.set_halign(Align::Start);
    header.append(&title);

    let gallery_btn =
        icons::pill_button(Icon::Store, &i18n::t("wt.petdex.title"), "bg-btn-secondary");
    let portrait_btn = icons::pill_button(
        Icon::Plus,
        &i18n::t("wt.pet.new_portrait"),
        "bg-btn-secondary",
    );
    let import_btn = icons::pill_button(
        Icon::Upload,
        &i18n::t("wt.pet.import_local"),
        "bg-btn-secondary",
    );

    // 本地导入弹出菜单（合并精灵表图片与宠物文件夹，消除内部格式术语并列）
    let import_popover = Popover::new();
    import_popover.add_css_class("bg-popover");
    let import_menu = GtkBox::new(Orientation::Vertical, 4);
    let import_sheet_btn = Button::new();
    import_sheet_btn.add_css_class("bg-btn-ghost");
    import_sheet_btn.add_css_class("bg-menu-row");
    let sheet_row = GtkBox::new(Orientation::Horizontal, 8);
    sheet_row.append(&icons::widget(Icon::Image, 14));
    sheet_row.append(&Label::new(Some(&i18n::t("wt.pet.import_sheet_file"))));
    import_sheet_btn.set_child(Some(&sheet_row));

    let import_folder_btn = Button::new();
    import_folder_btn.add_css_class("bg-btn-ghost");
    import_folder_btn.add_css_class("bg-menu-row");
    let folder_row = GtkBox::new(Orientation::Horizontal, 8);
    folder_row.append(&icons::widget(Icon::Folder, 14));
    folder_row.append(&Label::new(Some(&i18n::t("wt.pet.import_folder"))));
    import_folder_btn.set_child(Some(&folder_row));

    import_menu.append(&import_sheet_btn);
    import_menu.append(&import_folder_btn);
    import_popover.set_child(Some(&import_menu));
    import_popover.set_parent(&import_btn);
    import_btn.connect_clicked({
        let pop = import_popover.clone();
        move |_| pop.popup()
    });

    import_sheet_btn.connect_clicked({
        let client = client.clone();
        let win = window.clone();
        let fb = feedback.clone();
        let pop = import_popover.clone();
        move |_| {
            pop.popdown();
            let filter = FileFilter::new();
            filter.add_suffix("png");
            filter.add_suffix("webp");
            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.pet.import_title"))
                .filters(&filters)
                .build();
            let client = client.clone();
            let fb = fb.clone();
            dialog.open(Some(&win), None::<&gio::Cancellable>, move |result| {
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
            });
        }
    });

    import_folder_btn.connect_clicked({
        let client = client.clone();
        let win = window.clone();
        let fb = feedback.clone();
        let pop = import_popover.clone();
        move |_| {
            pop.popdown();
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.pet.import_folder_title"))
                .build();
            let client = client.clone();
            let fb = fb.clone();
            dialog.select_folder(Some(&win), None::<&gio::Cancellable>, move |result| {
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
            });
        }
    });

    gallery_btn.connect_clicked({
        let client = client.clone();
        let win = window.clone();
        move |_| super::codex_gallery::open(&client, &win)
    });
    portrait_btn.connect_clicked({
        let client = client.clone();
        let win = window.clone();
        move |_| super::portrait_editor::open(&client, &win, None)
    });

    header.append(&gallery_btn);
    header.append(&portrait_btn);
    header.append(&import_btn);
    card.append(&header);

    // 图形化宠物画廊（按来源分组标题聚类；单个卡片内只显示缩略图与名称）
    let active_id = active_entry.map(|e| e.id.as_str()).unwrap_or("");
    let group_defs = [
        (0usize, i18n::t("wt.pet.group.video")),
        (1usize, i18n::t("wt.pet.group.sprite")),
        (2usize, i18n::t("wt.pet.group.portrait_visual")),
    ];
    let non_empty_groups = group_defs
        .iter()
        .filter(|(idx, _)| catalog_entries.iter().any(|e| pet_group(e) == *idx))
        .count();

    for (group_index, group_title) in group_defs {
        let items: Vec<&catalog::Entry> = catalog_entries
            .iter()
            .filter(|entry| pet_group(entry) == group_index)
            .collect();
        if items.is_empty() {
            continue;
        }
        if non_empty_groups >= 2 {
            let group_lbl = Label::new(Some(&group_title));
            group_lbl.add_css_class("bg-secondary");
            group_lbl.set_halign(Align::Start);
            card.append(&group_lbl);
        }

        let flow = FlowBox::new();
        flow.set_selection_mode(SelectionMode::None);
        flow.set_homogeneous(true);
        flow.set_min_children_per_line(3);
        flow.set_max_children_per_line(5);
        flow.set_column_spacing(10);
        flow.set_row_spacing(10);

        for entry in items {
            let is_selected = entry.id == active_id;
            let tile = Button::new();
            tile.add_css_class("bg-pet-tile");
            if is_selected {
                tile.add_css_class("is-selected");
            }
            tile.set_size_request(106, 98);

            let overlay = Overlay::new();
            let body = GtkBox::new(Orientation::Vertical, 5);
            body.set_halign(Align::Center);
            body.set_valign(Align::Center);

            let crisp = matches!(entry.source, catalog::Source::Sprite(_));
            if let Ok(decoded) = entry.preview() {
                body.append(&image_preview_area(decoded, 58, 58, crisp));
            } else {
                let fallback = GtkBox::new(Orientation::Horizontal, 0);
                fallback.set_size_request(58, 58);
                fallback.set_halign(Align::Center);
                fallback.set_valign(Align::Center);
                fallback.append(&icons::widget(Icon::Companion, 30));
                body.append(&fallback);
            }

            let name = Label::new(Some(&entry.name));
            name.set_single_line_mode(true);
            name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            name.set_max_width_chars(12);
            name.set_halign(Align::Center);
            body.append(&name);
            overlay.set_child(Some(&body));

            if is_selected {
                let check = GtkBox::new(Orientation::Horizontal, 0);
                check.add_css_class("bg-pet-check");
                check.set_halign(Align::End);
                check.set_valign(Align::Start);
                check.append(&icons::widget(Icon::Check, 11));
                overlay.add_overlay(&check);
            }

            tile.set_child(Some(&overlay));
            let chosen = entry.id.clone();
            let client = client.clone();
            let fb = feedback.clone();
            tile.connect_clicked(move |_| {
                match save_config_update(&client, |c| c.pet.selected = chosen.clone()) {
                    Ok(_) => {
                        fb.set_visible(false);
                        client.ipc.fire(UiRequestKind::PromotePet);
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
            flow.insert(&tile, -1);
        }
        card.append(&flow);
    }

    // dsh-pet 素材检测与下载状态绑定（未安装时以获取卡形式展示，已安装时挂在选中项或底部轻量更新条）
    let managed = assets::managed_root();
    let installed_count = managed
        .as_deref()
        .and_then(|root| assets::load_assets(root).ok())
        .map(|info| info.idle.len())
        .unwrap_or(0);

    let progress_bar = ProgressBar::new();
    progress_bar.set_visible(false);
    let assets_status = Label::new(Some(&if installed_count > 0 {
        i18n::t_args("wt.pet.version_tag", &[("version", DSH_PET_VERSION)])
    } else {
        i18n::t_args(
            "wt.settings.assets_missing_short",
            &[("version", DSH_PET_VERSION)],
        )
    }));
    assets_status.add_css_class("bg-secondary");
    assets_status.set_halign(Align::Start);

    let dl_btn = icons::pill_button(
        Icon::Download,
        &if installed_count > 0 {
            i18n::t("wt.settings.pet_assets_update")
        } else {
            i18n::t("wt.settings.pet_assets_download")
        },
        if installed_count > 0 {
            "bg-btn-secondary"
        } else {
            "bg-btn-primary"
        },
    );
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
    if let Some(host) = client.host.upgrade() {
        host.download
            .bind(&dl_btn, &progress_bar, &assets_status, feedback);
    }

    if installed_count == 0 {
        let missing_box = GtkBox::new(Orientation::Vertical, 8);
        missing_box.add_css_class("bg-card-subtle");
        let row = GtkBox::new(Orientation::Horizontal, 12);
        row.set_valign(Align::Center);
        let left = GtkBox::new(Orientation::Vertical, 2);
        left.set_hexpand(true);
        let title = Label::new(Some(&i18n::t("wt.settings.assets_title")));
        title.add_css_class("bg-body");
        title.set_halign(Align::Start);
        left.append(&title);
        left.append(&assets_status);
        row.append(&left);
        row.append(&dl_btn);
        missing_box.append(&row);
        missing_box.append(&progress_bar);
        card.append(&missing_box);
    }

    // 所选宠物专属检查区（紧跟画廊下方：先选宠，再看/调该宠专属参数）
    if let Some(entry) = active_entry {
        let inspector = GtkBox::new(Orientation::Vertical, 10);
        inspector.add_css_class("bg-card-subtle");

        let top = GtkBox::new(Orientation::Horizontal, 10);
        top.set_valign(Align::Center);
        let crisp = matches!(entry.source, catalog::Source::Sprite(_));
        if let Ok(decoded) = entry.preview() {
            top.append(&image_preview_area(decoded, 28, 28, crisp));
        } else {
            top.append(&icons::widget(Icon::Companion, 22));
        }

        let meta_col = GtkBox::new(Orientation::Vertical, 1);
        meta_col.set_hexpand(true);
        let active_name = Label::new(Some(&entry.name));
        active_name.add_css_class("bg-heading");
        active_name.set_halign(Align::Start);
        meta_col.append(&active_name);
        match &entry.source {
            catalog::Source::Video(..) if installed_count > 0 => {
                meta_col.append(&assets_status);
            }
            catalog::Source::Portrait(dir) => {
                let configured = Portrait::open(dir).map(|p| p.states.len()).unwrap_or(0);
                let count_lbl = Label::new(Some(&i18n::t_args(
                    "wt.pet.states_configured",
                    &[
                        ("done", &configured.to_string()),
                        ("total", &STATES.len().to_string()),
                    ],
                )));
                count_lbl.add_css_class("bg-secondary");
                count_lbl.set_halign(Align::Start);
                meta_col.append(&count_lbl);
            }
            _ => {}
        }
        top.append(&meta_col);

        // 右侧上下文动作
        match &entry.source {
            catalog::Source::Video(..) if installed_count > 0 => {
                top.append(&dl_btn);
            }
            catalog::Source::Portrait(_) => {
                let edit_btn = icons::pill_button(
                    Icon::Edit,
                    &i18n::t("wt.pet.edit_portrait"),
                    "bg-btn-secondary",
                );
                let client_edit = client.clone();
                let win_edit = window.clone();
                let id = entry.id.clone();
                edit_btn.connect_clicked(move |_| {
                    super::portrait_editor::open(&client_edit, &win_edit, Some(id.clone()))
                });
                top.append(&edit_btn);
            }
            _ => {}
        }

        if entry.managed {
            let del_btn =
                icons::pill_button(Icon::Trash, &i18n::t("wt.pet.delete"), "bg-btn-danger");
            let entry_del = entry.clone();
            let client_del = client.clone();
            let fb_del = feedback.clone();
            let win_del = window.clone();
            del_btn.connect_clicked(move |_| {
                let dialog = gtk4::AlertDialog::builder()
                    .message(i18n::t_args(
                        "wt.pet.delete_confirm",
                        &[("name", &entry_del.name)],
                    ))
                    .buttons([i18n::t("wt.pet.cancel"), i18n::t("wt.pet.delete")])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let entry_do = entry_del.clone();
                let client = client_del.clone();
                let fb = fb_del.clone();
                dialog.choose(Some(&win_del), None::<&gio::Cancellable>, move |answer| {
                    if matches!(answer, Ok(1)) {
                        match entry_do.delete() {
                            Ok(()) => {
                                let _ = save_config_update(&client, |c| c.pet.selected.clear());
                                if let Some(host) = client.host.upgrade() {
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
            top.append(&del_btn);
        }

        inspector.append(&top);

        // 格式专属参数区
        match &entry.source {
            catalog::Source::Sprite(_) => {
                let sep = Separator::new(Orientation::Horizontal);
                sep.add_css_class("bg-divider");
                inspector.append(&sep);

                let (size_row, _, _) = slider_row(
                    &i18n::t("wt.pet.codex_size"),
                    64.0,
                    480.0,
                    8.0,
                    f64::from(cfg.pet.codex.size),
                    |v| {
                        i18n::t_args(
                            "wt.pet.px_value",
                            &[("px", &(v.round() as u32).to_string())],
                        )
                    },
                    None,
                    {
                        let client = client.clone();
                        move |v| {
                            let px = (v.round() as u32).clamp(64, 480);
                            save_config_update(&client, |c| c.pet.codex.size = px).map(|_| ())
                        }
                    },
                    feedback,
                );
                inspector.append(&size_row);

                for (label, initial, mutate) in [
                    (
                        i18n::t("wt.pet.codex_crisp"),
                        cfg.pet.codex.pixel_crisp,
                        (|c: &mut Config, v: bool| c.pet.codex.pixel_crisp = v)
                            as fn(&mut Config, bool),
                    ),
                    (
                        i18n::t("wt.pet.codex_patrol"),
                        cfg.pet.codex.patrol,
                        |c, v| c.pet.codex.patrol = v,
                    ),
                    (
                        i18n::t("wt.pet.codex_throw"),
                        cfg.pet.codex.physics_throw,
                        |c, v| c.pet.codex.physics_throw = v,
                    ),
                ] {
                    let sw = Switch::new();
                    sw.add_css_class("bg-switch");
                    sw.set_active(initial);
                    let client = client.clone();
                    let fb = feedback.clone();
                    sw.connect_state_set(move |_, active| {
                        if let Err(msg) = save_config_update(&client, |c| mutate(c, active)) {
                            fb.set_label(&msg);
                            fb.set_visible(true);
                        }
                        glib::Propagation::Proceed
                    });
                    inspector.append(&super::setting_row(&label, &sw));
                }
            }
            catalog::Source::Video(..) if installed_count > 0 => {
                inspector.append(&progress_bar);
            }
            _ => {}
        }

        card.append(&inspector);
    }

    // 窗口层级（全屏之上 | 普通置顶）
    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    card.append(&sep);

    let layer_row = GtkBox::new(Orientation::Horizontal, 12);
    layer_row.add_css_class("bg-row");
    layer_row.set_valign(Align::Center);
    let layer_left = GtkBox::new(Orientation::Horizontal, 8);
    layer_left.set_hexpand(true);
    layer_left.set_valign(Align::Center);
    layer_left.append(&icons::widget(Icon::Layers, 15));
    let layer_lbl = Label::new(Some(&i18n::t("wt.settings.pet_layer_title")));
    layer_lbl.add_css_class("bg-body");
    layer_left.append(&layer_lbl);
    layer_row.append(&layer_left);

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
    layer_row.append(&layer_seg);
    card.append(&layer_row);

    card
}

fn load_badge_preview_icon(path_str: &str) -> Option<DecodedImage> {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map(|h| h.join(rest))
            .unwrap_or_else(|| std::path::PathBuf::from(trimmed))
    } else {
        std::path::PathBuf::from(trimmed)
    };
    if let Ok(decoded) = decode_image_path(&expanded) {
        return Some(decoded);
    }
    // SVG 等格式回退到 GdkPixbuf 栅格化预览
    let pix = gtk4::gdk_pixbuf::Pixbuf::from_file_at_scale(&expanded, 128, 128, true).ok()?;
    let png = pix.save_to_bufferv("png", &[]).ok()?;
    bot_glance_shared::pet::image::decode_image_bytes(&png).ok()
}

fn build_badge_section(
    cfg: &Config,
    client: &SettingsEditor,
    window: &Window,
    feedback: &Label,
) -> GtkBox {
    let card = section_card(&i18n::t("wt.settings.widget_title"));

    let live_size = Rc::new(Cell::new(cfg.widget.size.clamp(36, 96)));
    let live_opacity = Rc::new(Cell::new(cfg.widget.opacity.clamp(0.2, 1.0)));
    let live_icon: Rc<RefCell<Option<DecodedImage>>> =
        Rc::new(RefCell::new(load_badge_preview_icon(&cfg.widget.icon_path)));

    // 实时徽章预览舞台
    let stage_wrap = GtkBox::new(Orientation::Vertical, 6);
    stage_wrap.add_css_class("bg-stage-canvas");

    let stage = DrawingArea::new();
    stage.set_content_height(116);
    stage.set_hexpand(true);
    stage.set_draw_func({
        let live_size = Rc::clone(&live_size);
        let live_opacity = Rc::clone(&live_opacity);
        let live_icon = Rc::clone(&live_icon);
        move |_, cr, w, h| {
            let p = style::cairo_palette();
            let w = f64::from(w);
            let h = f64::from(h);

            // 柔和桌面背景
            rounded_rect(cr, 0.0, 0.0, w, h, 8.0);
            cr.set_source_rgb(p.canvas.0, p.canvas.1, p.canvas.2);
            let _ = cr.fill();

            // 装饰性迷你桌面窗口与底栏，衬托真实徽章大小与透明度
            rounded_rect(cr, 14.0, 12.0, w * 0.56, h - 32.0, 6.0);
            cr.set_source_rgb(p.surface.0, p.surface.1, p.surface.2);
            let _ = cr.fill();
            rounded_rect(cr, 10.0, h - 14.0, w - 20.0, 8.0, 4.0);
            cr.set_source_rgb(p.track.0, p.track.1, p.track.2);
            let _ = cr.fill();

            // 真实比例徽章（与 wayland/badge.rs::draw_badge 视觉对齐）
            let size = f64::from(live_size.get()).clamp(36.0, 96.0);
            let opacity = live_opacity.get().clamp(0.2, 1.0);
            let r = (size * 0.5 - 2.0).max(12.0);
            let cx = (w - r - 28.0).max(w * 0.65);
            let cy = (h - 14.0) * 0.5;

            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            cr.set_source_rgba(p.ink.0, p.ink.1, p.ink.2, 0.14 * opacity);
            let _ = cr.fill();

            if let Some(img) = live_icon.borrow().as_ref() {
                let _ = cr.save();
                cr.arc(cx, cy, r - 2.5, 0.0, 2.0 * PI);
                cr.clip();
                let side = r * 1.44;
                paint_decoded_fit(cr, img, cx - side * 0.5, cy - side * 0.5, side, side, false);
                let _ = cr.restore();
            } else {
                let dot_r = (r * 0.30).clamp(4.0, 10.0);
                cr.arc(cx, cy, dot_r, 0.0, 2.0 * PI);
                cr.set_source_rgba(p.accent.0, p.accent.1, p.accent.2, opacity);
                let _ = cr.fill();
            }

            cr.arc(cx, cy, r - 1.0, 0.0, 2.0 * PI);
            cr.set_source_rgba(p.accent.0, p.accent.1, p.accent.2, 0.92 * opacity);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
    });
    stage_wrap.append(&stage);

    let caption = Label::new(Some(&i18n::t_args(
        "wt.settings.widget_preview_caption",
        &[
            ("size", &live_size.get().to_string()),
            ("opacity", &(live_opacity.get() * 100.0).round().to_string()),
        ],
    )));
    caption.add_css_class("bg-mono");
    caption.add_css_class("bg-secondary");
    caption.set_halign(Align::End);
    stage_wrap.append(&caption);
    card.append(&stage_wrap);

    let update_caption = Rc::new({
        let live_size = Rc::clone(&live_size);
        let live_opacity = Rc::clone(&live_opacity);
        let caption = caption.clone();
        let stage = stage.clone();
        move || {
            caption.set_label(&i18n::t_args(
                "wt.settings.widget_preview_caption",
                &[
                    ("size", &live_size.get().to_string()),
                    ("opacity", &(live_opacity.get() * 100.0).round().to_string()),
                ],
            ));
            stage.queue_draw();
        }
    });

    // 尺寸滑块
    let (size_row, _, _) = slider_row(
        &i18n::t("wt.settings.widget_size"),
        36.0,
        96.0,
        4.0,
        f64::from(cfg.widget.size),
        |v| {
            i18n::t_args(
                "wt.pet.px_value",
                &[("px", &(v.round() as i32).to_string())],
            )
        },
        Some(Rc::new({
            let live_size = Rc::clone(&live_size);
            let refresh = Rc::clone(&update_caption);
            move |v| {
                live_size.set(v.round() as i32);
                refresh();
            }
        })),
        {
            let client = client.clone();
            move |v| {
                let val = (v.round() as i32).clamp(36, 96);
                save_config_update(&client, |c| c.widget.size = val).map(|_| ())
            }
        },
        feedback,
    );
    card.append(&size_row);

    // 不透明度滑块
    let (opacity_row, _, _) = slider_row(
        &i18n::t("wt.settings.widget_opacity"),
        0.2,
        1.0,
        0.05,
        cfg.widget.opacity,
        |v| {
            i18n::t_args(
                "wt.settings.widget_opacity_value",
                &[("percent", &(v * 100.0).round().to_string())],
            )
        },
        Some(Rc::new({
            let live_opacity = Rc::clone(&live_opacity);
            let refresh = Rc::clone(&update_caption);
            move |v| {
                live_opacity.set(v);
                refresh();
            }
        })),
        {
            let client = client.clone();
            move |v| {
                let snapped = (v * 20.0).round() / 20.0;
                save_config_update(&client, |c| c.widget.opacity = snapped).map(|_| ())
            }
        },
        feedback,
    );
    card.append(&opacity_row);

    // 自定义图标（可视化缩略块 + 选择/恢复默认，消灭空荡荡的路径框）
    let icon_controls = GtkBox::new(Orientation::Horizontal, 8);
    icon_controls.set_valign(Align::Center);
    let swatch = GtkBox::new(Orientation::Horizontal, 0);
    swatch.add_css_class("bg-card-subtle");
    swatch.set_size_request(34, 34);
    swatch.set_halign(Align::Center);
    swatch.set_valign(Align::Center);
    let render_swatch = Rc::new({
        let swatch = swatch.clone();
        move |img: Option<&DecodedImage>| {
            while let Some(child) = swatch.first_child() {
                swatch.remove(&child);
            }
            if let Some(decoded) = img {
                swatch.append(&image_preview_area(decoded.clone(), 22, 22, false));
            } else {
                swatch.append(&png_image(APP_ICON_PNG, 22));
            }
        }
    });
    render_swatch(live_icon.borrow().as_ref());

    let choose_icon = icons::pill_button(
        Icon::Image,
        &i18n::t("wt.settings.widget_icon_choose"),
        "bg-btn-secondary",
    );
    let reset_icon = icons::pill_button(
        Icon::RotateCcw,
        &i18n::t("wt.settings.widget_icon_reset"),
        "bg-btn-ghost",
    );
    reset_icon.set_visible(!cfg.widget.icon_path.trim().is_empty());

    let apply_icon_path = Rc::new({
        let client = client.clone();
        let fb = feedback.clone();
        let live_icon = Rc::clone(&live_icon);
        let render_swatch = Rc::clone(&render_swatch);
        let reset_icon = reset_icon.clone();
        let stage = stage.clone();
        move |path: String| {
            let trimmed = path.trim().to_owned();
            match save_config_update(&client, |c| c.widget.icon_path = trimmed.clone()) {
                Ok(_) => {
                    let decoded = load_badge_preview_icon(&trimmed);
                    render_swatch(decoded.as_ref());
                    live_icon.replace(decoded);
                    reset_icon.set_visible(!trimmed.is_empty());
                    stage.queue_draw();
                    fb.set_visible(false);
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        }
    });

    choose_icon.connect_clicked({
        let win = window.clone();
        let apply = Rc::clone(&apply_icon_path);
        move |_| {
            let filter = FileFilter::new();
            for ext in ["png", "svg", "webp"] {
                filter.add_suffix(ext);
            }
            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.widget_icon"))
                .filters(&filters)
                .build();
            let apply = Rc::clone(&apply);
            dialog.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        apply(p.display().to_string());
                    }
                }
            });
        }
    });

    reset_icon.connect_clicked({
        let apply = Rc::clone(&apply_icon_path);
        move |_| apply(String::new())
    });

    icon_controls.append(&swatch);
    icon_controls.append(&choose_icon);
    icon_controls.append(&reset_icon);
    card.append(&super::setting_row(
        &i18n::t("wt.settings.widget_icon"),
        &icon_controls,
    ));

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
            host.refresh_companion();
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

//! 立绘编辑器内嵌子视图：透明棋盘格实时舞台、11 个直接可点/可拖图形状态槽、滑块调参与未保存拦截。

use super::widgets::{paint_decoded_fit, subview_header};
use super::{save_config_update, SettingsEditor};
use crate::icons::{self, Icon};
use crate::style;
use bot_glance_core::i18n;
use bot_glance_shared::pet::image::{decode_image_path, DecodedImage};
use bot_glance_shared::pet::portrait::{self, Portrait, STATES};
use gtk4::cairo::Context;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, DrawingArea, DropTarget, Entry, Expander, FileDialog, FileFilter,
    FlowBox, GestureClick, Label, Orientation, Overlay, PolicyType, Scale, ScrolledWindow,
    SelectionMode, Switch, Window,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

fn localized_state(index: usize) -> String {
    match index {
        1 => i18n::t("wt.portrait.state.thinking"),
        2 => i18n::t("wt.portrait.state.working"),
        3 => i18n::t("wt.portrait.state.waiting"),
        4 => i18n::t("wt.portrait.state.success"),
        5 => i18n::t("wt.portrait.state.error"),
        6 => i18n::t("wt.portrait.state.result"),
        7 => i18n::t("wt.portrait.state.click"),
        8 => i18n::t("wt.portrait.state.drag"),
        9 => i18n::t("wt.portrait.state.sleep"),
        10 => i18n::t("wt.portrait.state.whisper"),
        _ => i18n::t("wt.portrait.state.idle"),
    }
}

fn state_index(key: &str) -> usize {
    STATES.iter().position(|s| *s == key).unwrap_or(0)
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

/// 绘制柔和透明棋盘格底纹（服务透明 PNG/WebP 立绘的边界辨识）。
fn paint_checkerboard(cr: &Context, w: f64, h: f64, tile: f64) {
    let p = style::cairo_palette();
    let _ = cr.save();
    rounded_rect(cr, 0.0, 0.0, w, h, 10.0);
    cr.clip();
    cr.set_source_rgb(p.checker_a.0, p.checker_a.1, p.checker_a.2);
    let _ = cr.paint();
    cr.set_source_rgb(p.checker_b.0, p.checker_b.1, p.checker_b.2);
    let cols = (w / tile).ceil() as i32;
    let rows = (h / tile).ceil() as i32;
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 1 {
                cr.rectangle(f64::from(c) * tile, f64::from(r) * tile, tile, tile);
                let _ = cr.fill();
            }
        }
    }
    let _ = cr.restore();
}

/// 局部滑块控件（仅更新立绘草稿并标脏，不在拖动时立即写盘）。
fn draft_slider_row(
    title: &str,
    min: f64,
    max: f64,
    step: f64,
    initial: f64,
    format_val: impl Fn(f64) -> String + 'static,
    on_change: impl Fn(f64) + 'static,
) -> GtkBox {
    let controls = GtkBox::new(Orientation::Horizontal, 8);
    controls.set_valign(Align::Center);
    let scale = Scale::with_range(Orientation::Horizontal, min, max, step);
    scale.set_size_request(112, -1);
    scale.set_draw_value(false);
    scale.set_value(initial.clamp(min, max));

    let value_lbl = Label::new(Some(&format_val(initial.clamp(min, max))));
    value_lbl.add_css_class("bg-mono");
    value_lbl.set_width_chars(7);
    value_lbl.set_xalign(1.0);

    scale.connect_value_changed({
        let value_lbl = value_lbl.clone();
        move |sc| {
            let snapped = if step > 0.0 {
                ((sc.value() - min) / step).round() * step + min
            } else {
                sc.value()
            }
            .clamp(min, max);
            value_lbl.set_label(&format_val(snapped));
            on_change(snapped);
        }
    });

    controls.append(&scale);
    controls.append(&value_lbl);
    super::setting_row(title, &controls)
}

#[derive(Clone)]
struct SlotView {
    key: String,
    card: GtkBox,
    thumb_canvas: DrawingArea,
    thumb_img: Rc<RefCell<Option<DecodedImage>>>,
    empty_hint: GtkBox,
    tools_bar: GtkBox,
}

pub(super) fn open(editor: &SettingsEditor, parent: &Window, portrait_id: Option<String>) {
    let Some(host) = editor.host.upgrade() else {
        return;
    };

    let root_dir = portrait_id.as_deref().and_then(|id| {
        let slug = id.strip_prefix("portrait:")?;
        bot_glance_shared::pet::paths::portraits_managed_root_with_env(
            &bot_glance_shared::pet::paths::env,
        )
        .map(|root| root.join(slug))
    });
    let initial = root_dir
        .as_deref()
        .and_then(|root| Portrait::open(root).ok())
        .unwrap_or_default();
    let model = Rc::new(RefCell::new(initial));
    let dirty = Rc::new(Cell::new(false));

    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // 顶栏：← 返回外观 + 标题 + 从文件夹匹配 + 唯一主按钮「保存立绘」
    let weak_back = Rc::downgrade(&host);
    let (header_bar, trailing) = subview_header(
        &i18n::t("wt.settings.back_to_appearance"),
        &i18n::t("wt.portrait.title"),
        move || {
            if let Some(h) = weak_back.upgrade() {
                let h_pop = Rc::clone(&h);
                h.guard_leave(move || h_pop.pop_subview());
            }
        },
    );
    let match_button = icons::pill_button(
        Icon::Folder,
        &i18n::t("wt.portrait.match"),
        "bg-btn-secondary",
    );
    let save_button =
        icons::pill_button(Icon::Check, &i18n::t("wt.portrait.save"), "bg-btn-primary");
    trailing.append(&match_button);
    trailing.append(&save_button);
    root.append(&header_bar);

    let body = GtkBox::new(Orientation::Vertical, 12);
    body.add_css_class("bg-settings-content");
    body.set_margin_top(0);
    body.set_vexpand(true);

    // 角色名称 + 轻量草稿状态行
    let name_row = GtkBox::new(Orientation::Horizontal, 10);
    name_row.set_valign(Align::Center);
    let name_entry = Entry::new();
    name_entry.add_css_class("bg-entry");
    name_entry.set_hexpand(true);
    name_entry.set_placeholder_text(Some(&i18n::t("wt.portrait.name")));
    name_entry.set_text(&model.borrow().name);
    name_entry.connect_changed({
        let dirty = Rc::clone(&dirty);
        move |_| dirty.set(true)
    });
    let status = Label::new(None);
    status.add_css_class("bg-secondary");
    status.set_halign(Align::End);
    status.set_visible(false);
    name_row.append(&name_entry);
    name_row.append(&status);
    body.append(&name_row);

    // 主体双栏：左实时舞台 + 右状态槽与行为
    let content = GtkBox::new(Orientation::Horizontal, 14);
    content.set_vexpand(true);

    let stage_card = GtkBox::new(Orientation::Vertical, 10);
    stage_card.add_css_class("bg-card");
    stage_card.set_width_request(264);
    stage_card.set_hexpand(false);

    let bubble_preview = Label::new(Some(&localized_state(0)));
    bubble_preview.add_css_class("bg-bubble-preview");
    bubble_preview.set_halign(Align::Center);
    stage_card.append(&bubble_preview);

    let stage_image: Rc<RefCell<Option<DecodedImage>>> =
        Rc::new(RefCell::new(model.borrow().image("idle").ok()));

    let stage_canvas = DrawingArea::new();
    stage_canvas.set_content_width(232);
    stage_canvas.set_content_height(236);
    stage_canvas.set_vexpand(true);
    stage_canvas.set_draw_func({
        let stage_image = Rc::clone(&stage_image);
        move |_, cr, w, h| {
            let wf = f64::from(w);
            let hf = f64::from(h);
            paint_checkerboard(cr, wf, hf, 12.0);
            if let Some(img) = stage_image.borrow().as_ref() {
                paint_decoded_fit(cr, img, 8.0, 8.0, wf - 16.0, hf - 16.0, false);
            }
        }
    });
    stage_card.append(&stage_canvas);

    // 高度与过渡滑块
    stage_card.append(&draft_slider_row(
        &i18n::t("wt.portrait.size"),
        120.0,
        640.0,
        10.0,
        f64::from(model.borrow().size),
        |v| {
            i18n::t_args(
                "wt.pet.px_value",
                &[("px", &(v.round() as u32).to_string())],
            )
        },
        {
            let md = Rc::clone(&model);
            let d = Rc::clone(&dirty);
            move |v| {
                md.borrow_mut().size = (v.round() as u32).clamp(120, 640);
                d.set(true);
            }
        },
    ));
    stage_card.append(&draft_slider_row(
        &i18n::t("wt.portrait.fade"),
        0.0,
        250.0,
        25.0,
        model.borrow().fade_ms as f64,
        |v| {
            let ms = v.round() as u64;
            if ms == 0 {
                i18n::t("wt.settings.off_short")
            } else {
                i18n::t_args("wt.pet.ms_value", &[("ms", &ms.to_string())])
            }
        },
        {
            let md = Rc::clone(&model);
            let d = Rc::clone(&dirty);
            move |v| {
                md.borrow_mut().fade_ms = (v.round() as u64).clamp(0, 250);
                d.set(true);
            }
        },
    ));
    content.append(&stage_card);

    // 右侧状态槽画廊 + 扩展行为折叠区
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .build();
    let right_col = GtkBox::new(Orientation::Vertical, 12);

    let main_flow = FlowBox::new();
    main_flow.set_selection_mode(SelectionMode::None);
    main_flow.set_homogeneous(true);
    main_flow.set_min_children_per_line(2);
    main_flow.set_max_children_per_line(3);
    main_flow.set_column_spacing(10);
    main_flow.set_row_spacing(10);

    let extra_flow = FlowBox::new();
    extra_flow.set_selection_mode(SelectionMode::None);
    extra_flow.set_homogeneous(true);
    extra_flow.set_min_children_per_line(2);
    extra_flow.set_max_children_per_line(3);
    extra_flow.set_column_spacing(10);
    extra_flow.set_row_spacing(10);

    let slots: Rc<RefCell<Vec<SlotView>>> = Rc::new(RefCell::new(Vec::new()));

    let set_active_preview = Rc::new({
        let slots = Rc::clone(&slots);
        let model = Rc::clone(&model);
        let stage_image = Rc::clone(&stage_image);
        let stage_canvas = stage_canvas.clone();
        let bubble_preview = bubble_preview.clone();
        move |key: &str| {
            bubble_preview.set_label(&localized_state(state_index(key)));
            let next_img = model.borrow().image(key).ok();
            stage_image.replace(next_img);
            stage_canvas.queue_draw();
            for slot in slots.borrow().iter() {
                if slot.key == key {
                    slot.card.add_css_class("is-previewing");
                } else {
                    slot.card.remove_css_class("is-previewing");
                }
            }
        }
    });

    for (index, key) in STATES.iter().enumerate() {
        let key_str = (*key).to_owned();
        let card = GtkBox::new(Orientation::Vertical, 6);
        card.add_css_class("bg-portrait-slot");
        if index == 0 {
            card.add_css_class("is-previewing");
        }
        card.set_size_request(132, 126);

        let initial_img = if model.borrow().states.contains_key(*key) {
            model.borrow().image(key).ok()
        } else {
            None
        };
        let has_img = initial_img.is_some();
        let thumb_img = Rc::new(RefCell::new(initial_img));

        let overlay = Overlay::new();
        let inner = GtkBox::new(Orientation::Vertical, 4);
        inner.set_halign(Align::Fill);
        inner.set_valign(Align::Fill);

        let title = Label::new(Some(&localized_state(index)));
        title.add_css_class("bg-body");
        title.set_halign(Align::Start);
        title.set_single_line_mode(true);
        inner.append(&title);

        let thumb_canvas = DrawingArea::new();
        thumb_canvas.set_content_width(96);
        thumb_canvas.set_content_height(82);
        thumb_canvas.set_hexpand(true);
        thumb_canvas.set_vexpand(true);
        thumb_canvas.set_draw_func({
            let thumb_img = Rc::clone(&thumb_img);
            move |_, cr, w, h| {
                if let Some(img) = thumb_img.borrow().as_ref() {
                    paint_decoded_fit(
                        cr,
                        img,
                        2.0,
                        2.0,
                        f64::from(w) - 4.0,
                        f64::from(h) - 4.0,
                        false,
                    );
                }
            }
        });
        inner.append(&thumb_canvas);
        overlay.set_child(Some(&inner));

        // 空槽中央 `+` 提示（视觉自解释：点一下选图或直接拖图片进来）
        let empty_hint = GtkBox::new(Orientation::Vertical, 0);
        empty_hint.set_halign(Align::Center);
        empty_hint.set_valign(Align::Center);
        empty_hint.set_margin_top(18);
        empty_hint.set_can_target(false);
        empty_hint.append(&icons::widget(Icon::Plus, 20));
        empty_hint.set_visible(!has_img);
        overlay.add_overlay(&empty_hint);

        // 已配图槽位右上角紧凑图标按钮（更换 / 清除），淘汰 22 个占版面文字按钮
        let tools_bar = GtkBox::new(Orientation::Horizontal, 2);
        tools_bar.set_halign(Align::End);
        tools_bar.set_valign(Align::Start);
        let replace_btn = icons::icon_button(
            Icon::Image,
            12,
            &i18n::t("wt.portrait.replace_tooltip"),
            "bg-btn-ghost",
        );
        replace_btn.set_size_request(24, 24);
        let clear_btn = icons::icon_button(
            Icon::Close,
            12,
            &i18n::t("wt.portrait.clear_tooltip"),
            "bg-btn-ghost",
        );
        clear_btn.set_size_request(24, 24);
        tools_bar.append(&replace_btn);
        tools_bar.append(&clear_btn);
        tools_bar.set_visible(has_img);
        overlay.add_overlay(&tools_bar);

        card.append(&overlay);

        let slot = SlotView {
            key: key_str.clone(),
            card: card.clone(),
            thumb_canvas: thumb_canvas.clone(),
            thumb_img: Rc::clone(&thumb_img),
            empty_hint: empty_hint.clone(),
            tools_bar: tools_bar.clone(),
        };
        slots.borrow_mut().push(slot.clone());

        let open_picker = Rc::new({
            let key = key_str.clone();
            let model = Rc::clone(&model);
            let parent = parent.clone();
            let status = status.clone();
            let dirty = Rc::clone(&dirty);
            let slot = slot.clone();
            let set_preview = Rc::clone(&set_active_preview);
            move || {
                let filter = FileFilter::new();
                for ext in ["png", "webp", "jpg", "jpeg"] {
                    filter.add_suffix(ext);
                }
                let filters = gio::ListStore::new::<FileFilter>();
                filters.append(&filter);
                let dialog = FileDialog::builder()
                    .title(i18n::t("wt.portrait.choose_image"))
                    .filters(&filters)
                    .build();
                let key = key.clone();
                let model = Rc::clone(&model);
                let status = status.clone();
                let dirty = Rc::clone(&dirty);
                let slot = slot.clone();
                let set_preview = Rc::clone(&set_preview);
                dialog.open(Some(&parent), None::<&gio::Cancellable>, move |result| {
                    if let Ok(file) = result {
                        if let Some(path) = file.path() {
                            let Ok(image) = decode_image_path(&path) else {
                                status.set_label(&i18n::t("wt.portrait.image_invalid"));
                                return;
                            };
                            model.borrow_mut().states.insert(key.clone(), path);
                            dirty.set(true);
                            slot.thumb_img.replace(Some(image));
                            slot.empty_hint.set_visible(false);
                            slot.tools_bar.set_visible(true);
                            slot.thumb_canvas.queue_draw();
                            set_preview(&key);
                            status.set_label(&i18n::t("wt.portrait.draft"));
                        }
                    }
                });
            }
        });

        replace_btn.connect_clicked({
            let open_picker = Rc::clone(&open_picker);
            move |_| open_picker()
        });

        clear_btn.connect_clicked({
            let key = key_str.clone();
            let model = Rc::clone(&model);
            let dirty = Rc::clone(&dirty);
            let slot = slot.clone();
            let set_preview = Rc::clone(&set_active_preview);
            move |_| {
                model.borrow_mut().states.remove(&key);
                dirty.set(true);
                slot.thumb_img.replace(None);
                slot.empty_hint.set_visible(true);
                slot.tools_bar.set_visible(false);
                slot.thumb_canvas.queue_draw();
                set_preview("idle");
            }
        });

        // 单击槽位：空槽直接打开选图，已配图槽切到左侧舞台预览
        let click = GestureClick::new();
        click.connect_released({
            let key = key_str.clone();
            let thumb_img = Rc::clone(&thumb_img);
            let open_picker = Rc::clone(&open_picker);
            let set_preview = Rc::clone(&set_active_preview);
            move |_, _, _, _| {
                if thumb_img.borrow().is_some() {
                    set_preview(&key);
                } else {
                    open_picker();
                }
            }
        });
        inner.add_controller(click);

        // 拖放图片到槽位
        let target = DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        target.connect_enter({
            let card = card.clone();
            move |_, _, _| {
                card.add_css_class("drag-over");
                gdk::DragAction::COPY
            }
        });
        target.connect_leave({
            let card = card.clone();
            move |_| card.remove_css_class("drag-over")
        });
        target.connect_drop({
            let key = key_str.clone();
            let model = Rc::clone(&model);
            let status = status.clone();
            let dirty = Rc::clone(&dirty);
            let slot = slot.clone();
            let set_preview = Rc::clone(&set_active_preview);
            move |_, value, _, _| {
                slot.card.remove_css_class("drag-over");
                let Ok(file) = value.get::<gio::File>() else {
                    return false;
                };
                let Some(path) = file.path() else {
                    return false;
                };
                let valid = path.extension().and_then(|s| s.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "png" | "webp" | "jpg" | "jpeg"
                    )
                });
                if !valid {
                    return false;
                }
                let Ok(image) = decode_image_path(&path) else {
                    status.set_label(&i18n::t("wt.portrait.image_invalid"));
                    return false;
                };
                model.borrow_mut().states.insert(key.clone(), path);
                dirty.set(true);
                slot.thumb_img.replace(Some(image));
                slot.empty_hint.set_visible(false);
                slot.tools_bar.set_visible(true);
                slot.thumb_canvas.queue_draw();
                set_preview(&key);
                status.set_label(&i18n::t("wt.portrait.draft"));
                true
            }
        });
        card.add_controller(target);

        if index < 6 {
            main_flow.insert(&card, -1);
        } else {
            extra_flow.insert(&card, -1);
        }
    }

    // 扩展状态与行为折叠区
    let more_panel = GtkBox::new(Orientation::Vertical, 12);
    more_panel.set_margin_top(8);
    more_panel.append(&extra_flow);

    let behavior_card = GtkBox::new(Orientation::Vertical, 6);
    behavior_card.add_css_class("bg-card");

    for (label, initial, setter) in [
        (
            i18n::t("wt.portrait.fixed"),
            model.borrow().fixed,
            (|p: &mut Portrait, v: bool| p.fixed = v) as fn(&mut Portrait, bool),
        ),
        (
            i18n::t("wt.portrait.physics"),
            model.borrow().physics_throw,
            |p, v| p.physics_throw = v,
        ),
        (
            i18n::t("wt.portrait.breathing"),
            model.borrow().breathing,
            |p, v| p.breathing = v,
        ),
        (
            i18n::t("wt.portrait.flip"),
            model.borrow().allow_flip,
            |p, v| p.allow_flip = v,
        ),
    ] {
        let sw = Switch::new();
        sw.add_css_class("bg-switch");
        sw.set_active(initial);
        let md = Rc::clone(&model);
        let d = Rc::clone(&dirty);
        sw.connect_state_set(move |_, active| {
            setter(&mut md.borrow_mut(), active);
            d.set(true);
            glib::Propagation::Proceed
        });
        behavior_card.append(&super::setting_row(&label, &sw));
    }

    behavior_card.append(&draft_slider_row(
        &i18n::t("wt.portrait.click_hold"),
        0.1,
        10.0,
        0.1,
        model.borrow().click_hold_ms as f64 / 1000.0,
        |v| i18n::t_args("wt.pet.secs_decimal", &[("secs", &format!("{v:.1}"))]),
        {
            let md = Rc::clone(&model);
            let d = Rc::clone(&dirty);
            move |v| {
                md.borrow_mut().click_hold_ms = (v * 1000.0).round().clamp(100.0, 10000.0) as u64;
                d.set(true);
            }
        },
    ));
    more_panel.append(&behavior_card);

    let extra = Expander::new(Some(&i18n::t("wt.portrait.more")));
    extra.set_child(Some(&more_panel));

    right_col.append(&main_flow);
    right_col.append(&extra);
    scroll.set_child(Some(&right_col));
    content.append(&scroll);
    body.append(&content);
    root.append(&body);

    // 从文件夹批量匹配
    match_button.connect_clicked({
        let parent = parent.clone();
        let model = Rc::clone(&model);
        let status = status.clone();
        let dirty = Rc::clone(&dirty);
        let slots = Rc::clone(&slots);
        let set_preview = Rc::clone(&set_active_preview);
        move |_| {
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.portrait.choose_folder"))
                .build();
            let model = Rc::clone(&model);
            let status = status.clone();
            let dirty = Rc::clone(&dirty);
            let slots = Rc::clone(&slots);
            let set_preview = Rc::clone(&set_preview);
            dialog.select_folder(Some(&parent), None::<&gio::Cancellable>, move |result| {
                if let Ok(file) = result {
                    if let Some(dir) = file.path() {
                        match portrait::match_folder(&dir) {
                            Ok(matches) => {
                                if !matches.is_empty() {
                                    dirty.set(true);
                                }
                                for (key, path) in matches {
                                    if let Some(slot) =
                                        slots.borrow().iter().find(|s| s.key == key).cloned()
                                    {
                                        if let Ok(image) = decode_image_path(&path) {
                                            model.borrow_mut().states.insert(key, path);
                                            slot.thumb_img.replace(Some(image));
                                            slot.empty_hint.set_visible(false);
                                            slot.tools_bar.set_visible(true);
                                            slot.thumb_canvas.queue_draw();
                                        }
                                    }
                                }
                                set_preview("idle");
                                status.set_label(&i18n::t("wt.portrait.matched"));
                                status.set_visible(true);
                            }
                            Err(error) => {
                                status.set_label(&i18n::t_args(
                                    "wt.portrait.match_failed",
                                    &[("error", &error.to_string())],
                                ));
                                status.set_visible(true);
                            }
                        }
                    }
                }
            });
        }
    });

    // 保存立绘（同时暴露给 Ctrl+S 快捷键）
    let active_id = Rc::new(RefCell::new(portrait_id));
    let do_save: Rc<dyn Fn()> = Rc::new({
        let model = Rc::clone(&model);
        let name_entry = name_entry.clone();
        let status = status.clone();
        let editor = editor.clone();
        let dirty = Rc::clone(&dirty);
        let active_id = Rc::clone(&active_id);
        move || {
            let mut draft = model.borrow().clone();
            draft.name = name_entry.text().trim().to_owned();
            match draft.save(active_id.borrow().as_deref()) {
                Ok(id) => {
                    *active_id.borrow_mut() = Some(id.clone());
                    if let Err(error) =
                        save_config_update(&editor, |config| config.pet.selected = id.clone())
                    {
                        status.set_label(&error);
                        status.set_visible(true);
                        return;
                    }
                    dirty.set(false);
                    status.set_label(&i18n::t("wt.portrait.saved"));
                    status.set_visible(true);
                    editor
                        .ipc
                        .fire(bot_glance_shared::ipc::UiRequestKind::PromotePet);
                    if let Some(host) = editor.host.upgrade() {
                        host.refresh_companion();
                    }
                }
                Err(error) => {
                    status.set_label(&i18n::t_args(
                        "wt.portrait.save_failed",
                        &[("error", &error.to_string())],
                    ));
                    status.set_visible(true);
                }
            }
        }
    });

    save_button.connect_clicked({
        let do_save = Rc::clone(&do_save);
        move |_| do_save()
    });

    host.open_subview(&root, Some(dirty), Some(do_save));
}

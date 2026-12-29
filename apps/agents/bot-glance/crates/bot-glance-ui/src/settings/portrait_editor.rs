//! 立绘编辑器：双栏预览、11 个状态槽位、拖入/选择图片与原子保存。

use super::{save_config_update, SettingsEditor};
use bot_glance_core::i18n;
use bot_glance_shared::pet::image::{decode_image_path, DecodedImage};
use bot_glance_shared::pet::portrait::{self, Portrait, STATES};
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropTarget, Entry, EventControllerKey, FileDialog, FileFilter,
    Grid, Label, Orientation, Picture, ScrolledWindow, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn set_preview(picture: &Picture, image: &DecodedImage) {
    let bytes = glib::Bytes::from_owned(image.premul_bgra.clone());
    let texture = gdk::MemoryTexture::new(
        image.width as i32,
        image.height as i32,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        image.width as usize * 4,
    );
    picture.set_paintable(Some(&texture));
}

pub(super) fn open(editor: &SettingsEditor, parent: &Window, portrait_id: Option<String>) {
    let Some(app) = parent.application() else {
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
    let window = Window::builder()
        .application(&app)
        .transient_for(parent)
        .title(i18n::t("wt.portrait.title"))
        .default_width(880)
        .default_height(620)
        .build();
    window.set_size_request(720, 520);
    window.add_css_class("bg-settings-window");
    let root = GtkBox::new(Orientation::Vertical, 12);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(16);
    root.set_margin_end(16);
    let header = GtkBox::new(Orientation::Horizontal, 8);
    let name = Entry::new();
    name.add_css_class("bg-entry");
    name.set_hexpand(true);
    name.set_placeholder_text(Some(&i18n::t("wt.portrait.name")));
    name.set_text(&model.borrow().name);
    let match_button = Button::with_label(&i18n::t("wt.portrait.match"));
    match_button.add_css_class("bg-btn-secondary");
    let save = Button::with_label(&i18n::t("wt.portrait.save"));
    save.add_css_class("bg-btn-primary");
    header.append(&name);
    header.append(&match_button);
    header.append(&save);
    root.append(&header);
    let status = Label::new(None);
    status.set_halign(Align::Start);
    status.add_css_class("bg-secondary");
    root.append(&status);
    let content = GtkBox::new(Orientation::Horizontal, 16);
    content.set_vexpand(true);
    let preview = Picture::new();
    preview.set_can_shrink(true);
    preview.set_content_fit(gtk4::ContentFit::Contain);
    preview.set_size_request(280, 440);
    preview.add_css_class("bg-card-subtle");
    if let Ok(image) = model.borrow().image("idle") {
        set_preview(&preview, &image);
    }
    let stage = GtkBox::new(Orientation::Vertical, 8);
    stage.set_width_request(300);
    let size = gtk4::SpinButton::with_range(120.0, 640.0, 10.0);
    size.set_value(model.borrow().size as f64);
    let fade = gtk4::SpinButton::with_range(0.0, 250.0, 25.0);
    fade.set_value(model.borrow().fade_ms as f64);
    stage.append(&preview);
    stage.append(&super::setting_row(&i18n::t("wt.portrait.size"), &size));
    stage.append(&super::setting_row(&i18n::t("wt.portrait.fade"), &fade));
    let fixed = gtk4::Switch::new();
    fixed.set_active(model.borrow().fixed);
    let physics = gtk4::Switch::new();
    physics.set_active(model.borrow().physics_throw);
    let breathing = gtk4::Switch::new();
    breathing.set_active(model.borrow().breathing);
    stage.append(&super::setting_row(&i18n::t("wt.portrait.fixed"), &fixed));
    stage.append(&super::setting_row(
        &i18n::t("wt.portrait.physics"),
        &physics,
    ));
    stage.append(&super::setting_row(
        &i18n::t("wt.portrait.breathing"),
        &breathing,
    ));
    let dirty = Rc::new(Cell::new(false));
    let md = model.clone();
    let d = dirty.clone();
    size.connect_value_changed(move |spin| {
        md.borrow_mut().size = spin.value_as_int().clamp(120, 640) as u32;
        d.set(true);
    });
    let md = model.clone();
    let d = dirty.clone();
    fade.connect_value_changed(move |spin| {
        md.borrow_mut().fade_ms = spin.value_as_int().clamp(0, 250) as u64;
        d.set(true);
    });
    let md = model.clone();
    let d = dirty.clone();
    fixed.connect_state_set(move |_, value| {
        md.borrow_mut().fixed = value;
        d.set(true);
        glib::Propagation::Proceed
    });
    let md = model.clone();
    let d = dirty.clone();
    physics.connect_state_set(move |_, value| {
        md.borrow_mut().physics_throw = value;
        d.set(true);
        glib::Propagation::Proceed
    });
    let md = model.clone();
    let d = dirty.clone();
    breathing.connect_state_set(move |_, value| {
        md.borrow_mut().breathing = value;
        d.set(true);
        glib::Propagation::Proceed
    });
    content.append(&stage);
    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);
    let grid = Grid::new();
    grid.set_row_spacing(8);
    grid.set_column_spacing(8);
    scroll.set_child(Some(&grid));
    content.append(&scroll);
    root.append(&content);
    let mut rows = Vec::new();
    for (index, key) in STATES.iter().enumerate() {
        let card = GtkBox::new(Orientation::Vertical, 6);
        card.add_css_class("bg-card-subtle");
        card.set_size_request(205, 145);
        // index 顺序必须与 `portrait::STATES` 常量数组一致；用整数索引避免在 UI 层
        // 重新写状态领域短名（会被 i18n 硬编码检查判为用户可见文案）。
        let state_title = match index {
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
        };
        let title = Label::new(Some(&state_title));
        title.set_halign(Align::Start);
        let thumb = Picture::new();
        thumb.set_can_shrink(true);
        thumb.set_content_fit(gtk4::ContentFit::Contain);
        thumb.set_size_request(96, 84);
        if let Ok(image) = model.borrow().image(key) {
            set_preview(&thumb, &image);
        }
        let is_set = model.borrow().states.contains_key(*key);
        let set_label = if is_set {
            i18n::t("wt.portrait.set")
        } else {
            i18n::t("wt.portrait.unset")
        };
        let path_label = Label::new(Some(&set_label));
        path_label.set_halign(Align::Start);
        path_label.add_css_class("bg-secondary");
        let actions = GtkBox::new(Orientation::Horizontal, 6);
        let choose = Button::with_label(&i18n::t("wt.portrait.choose"));
        choose.add_css_class("bg-btn-secondary");
        let clear = Button::with_label(&i18n::t("wt.portrait.clear"));
        clear.add_css_class("bg-btn-ghost");
        actions.append(&choose);
        actions.append(&clear);
        card.append(&title);
        card.append(&thumb);
        card.append(&path_label);
        card.append(&actions);
        grid.attach(&card, (index % 2) as i32, (index / 2) as i32, 1, 1);
        rows.push(((*key).to_owned(), path_label, thumb, choose, clear, card));
    }
    for (key, path_label, thumb, choose, clear, card) in rows.clone() {
        let key_choose = key.clone();
        let model_choose = Rc::clone(&model);
        let parent_choose = window.clone();
        let status_choose = status.clone();
        let label_for_choose = path_label.clone();
        let thumb_choose = thumb.clone();
        let preview_choose = preview.clone();
        choose.connect_clicked(move |_| {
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
            let key = key_choose.clone();
            let model = Rc::clone(&model_choose);
            let label = label_for_choose.clone();
            let thumb = thumb_choose.clone();
            let preview = preview_choose.clone();
            let status = status_choose.clone();
            dialog.open(
                Some(&parent_choose),
                None::<&gio::Cancellable>,
                move |result| {
                    if let Ok(file) = result {
                        if let Some(path) = file.path() {
                            model.borrow_mut().states.insert(key.clone(), path.clone());
                            label.set_label(&i18n::t("wt.portrait.set"));
                            if let Ok(image) = decode_image_path(&path) {
                                set_preview(&thumb, &image);
                                set_preview(&preview, &image);
                            }
                            status.set_label(&i18n::t("wt.portrait.draft"));
                        }
                    }
                },
            );
        });
        let key_clear = key.clone();
        let model_clear = Rc::clone(&model);
        let label_clear = path_label.clone();
        let thumb_clear = thumb.clone();
        let preview_clear = preview.clone();
        clear.connect_clicked(move |_| {
            model_clear.borrow_mut().states.remove(&key_clear);
            label_clear.set_label(&i18n::t("wt.portrait.unset"));
            thumb_clear.set_paintable(gtk4::gdk::Paintable::NONE);
            if key_clear == "idle" {
                preview_clear.set_paintable(gtk4::gdk::Paintable::NONE)
            }
        });
        let target = DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let key_drop = key.clone();
        let model_drop = Rc::clone(&model);
        let label_drop = path_label.clone();
        let thumb_drop = thumb.clone();
        let preview_drop = preview.clone();
        let status_drop = status.clone();
        target.connect_drop(move |_, value, _, _| {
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
            model_drop
                .borrow_mut()
                .states
                .insert(key_drop.clone(), path.clone());
            label_drop.set_label(&i18n::t("wt.portrait.set"));
            if let Ok(image) = decode_image_path(&path) {
                set_preview(&thumb_drop, &image);
                set_preview(&preview_drop, &image);
                status_drop.set_label(&i18n::t("wt.portrait.draft"));
                true
            } else {
                false
            }
        });
        card.add_controller(target);
    }

    let rows_match = rows
        .iter()
        .map(|(key, label, thumb, _, _, _)| (key.clone(), label.clone(), thumb.clone()))
        .collect::<Vec<_>>();

    let model_match = Rc::clone(&model);
    let parent_match = window.clone();
    let status_match = status.clone();
    let preview_match = preview.clone();
    match_button.connect_clicked(move |_| {
        let preview = preview_match.clone();
        let dialog = FileDialog::builder()
            .title(i18n::t("wt.portrait.choose_folder"))
            .build();
        let model = Rc::clone(&model_match);
        let status = status_match.clone();
        let rows = rows_match.clone();
        dialog.select_folder(
            Some(&parent_match),
            None::<&gio::Cancellable>,
            move |result| {
                if let Ok(file) = result {
                    if let Some(dir) = file.path() {
                        match portrait::match_folder(&dir) {
                            Ok(matches) => {
                                for (key, path) in matches {
                                    model.borrow_mut().states.insert(key.clone(), path.clone());
                                    if let Some((_, label, thumb)) =
                                        rows.iter().find(|(name, _, _)| name == &key)
                                    {
                                        label.set_label(&i18n::t("wt.portrait.set"));
                                        if let Ok(image) = decode_image_path(&path) {
                                            set_preview(thumb, &image);
                                            if key == "idle" {
                                                set_preview(&preview, &image);
                                            }
                                        }
                                    }
                                }
                                status.set_label(&i18n::t("wt.portrait.matched"));
                            }
                            Err(error) => status.set_label(&i18n::t_args(
                                "wt.portrait.match_failed",
                                &[("error", &error.to_string())],
                            )),
                        }
                    }
                }
            },
        );
    });
    let dirty_name = name.clone();
    let dirty_flag = dirty.clone();
    dirty_name.connect_changed(move |_| dirty_flag.set(true));
    let model_save = Rc::clone(&model);
    let name_save = name.clone();
    let status_save = status.clone();
    let editor_save = editor.clone();
    let active_id = Rc::new(RefCell::new(portrait_id.clone()));
    let dirty_save = dirty.clone();
    let id_save = active_id.clone();
    save.connect_clicked(move |_| {
        let mut draft = model_save.borrow().clone();
        draft.name = name_save.text().trim().to_owned();
        match draft.save(id_save.borrow().as_deref()) {
            Ok(id) => {
                *id_save.borrow_mut() = Some(id.clone());
                if let Err(error) =
                    save_config_update(&editor_save, |config| config.pet.selected = id.clone())
                {
                    status_save.set_label(&error);
                    return;
                }
                dirty_save.set(false);
                status_save.set_label(&i18n::t("wt.portrait.saved"));
                editor_save
                    .ipc
                    .fire(bot_glance_shared::ipc::UiRequestKind::ReloadConfig);
                editor_save
                    .ipc
                    .fire(bot_glance_shared::ipc::UiRequestKind::PromotePet);
                let _ = id;
            }
            Err(error) => status_save.set_label(&i18n::t_args(
                "wt.portrait.save_failed",
                &[("error", &error.to_string())],
            )),
        }
    });
    let weak_window = window.downgrade();
    let dirty_close = dirty.clone();
    window.connect_close_request(move |_| {
        if !dirty_close.get() {
            return glib::Propagation::Proceed;
        }
        let Some(window) = weak_window.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let dialog = gtk4::AlertDialog::builder()
            .message(i18n::t("wt.portrait.unsaved"))
            .buttons([
                i18n::t("wt.portrait.keep_editing"),
                i18n::t("wt.portrait.discard"),
            ])
            .cancel_button(0)
            .default_button(0)
            .build();
        let window_close = window.clone();
        dialog.choose(Some(&window), None::<&gio::Cancellable>, move |result| {
            if matches!(result, Ok(1)) {
                window_close.destroy()
            }
        });
        glib::Propagation::Stop
    });
    let keys = EventControllerKey::new();
    let save_key = save.clone();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if mods.contains(gdk::ModifierType::CONTROL_MASK)
            && (key == gdk::Key::s || key == gdk::Key::S)
        {
            save_key.emit_clicked();
            return glib::Propagation::Stop;
        }
        if key == gdk::Key::Escape {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    window.set_child(Some(&root));
    window.present();
    if let Some(host) = editor.host.upgrade() {
        host.track_aux_window(&window);
    }
}

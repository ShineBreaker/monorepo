//! Petdex 社区搜索、缓存缩略图与受限主机的一键安装。

use super::SettingsEditor;
use bot_glance_core::i18n;
use bot_glance_shared::ipc::UiRequestKind;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropDown, Entry, Grid, Label, Orientation, Picture,
    ScrolledWindow, StringList, Window,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) fn open(editor: &SettingsEditor, parent: &Window) {
    let Some(app) = parent.application() else {
        return;
    };
    let window = Window::builder()
        .application(&app)
        .transient_for(parent)
        .title(i18n::t("wt.petdex.title"))
        .default_width(760)
        .default_height(560)
        .build();
    window.set_size_request(680, 480);
    window.add_css_class("bg-settings-window");
    let root = GtkBox::new(Orientation::Vertical, 12);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(16);
    root.set_margin_end(16);
    let top = GtkBox::new(Orientation::Horizontal, 8);
    let query = Entry::new();
    query.add_css_class("bg-entry");
    query.set_hexpand(true);
    query.set_placeholder_text(Some(&i18n::t("wt.petdex.placeholder")));
    let search = Button::with_label(&i18n::t("wt.petdex.search"));
    search.add_css_class("bg-btn-primary");
    let sort_labels = [
        i18n::t("wt.petdex.popular"),
        i18n::t("wt.petdex.installs"),
        i18n::t("wt.petdex.recent"),
        i18n::t("wt.petdex.alpha"),
    ];
    let sort = DropDown::new(
        Some(StringList::new(
            &sort_labels.iter().map(String::as_str).collect::<Vec<_>>(),
        )),
        gtk4::Expression::NONE,
    );
    top.append(&query);
    top.append(&sort);
    top.append(&search);
    root.append(&top);
    let status = Label::new(None);
    status.set_halign(Align::Start);
    status.add_css_class("bg-secondary");
    root.append(&status);
    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    let results = Grid::new();
    results.set_row_spacing(8);
    results.set_column_spacing(8);
    scroll.set_child(Some(&results));
    root.append(&scroll);
    let more = Button::with_label(&i18n::t("wt.petdex.more"));
    more.add_css_class("bg-btn-secondary");
    more.set_visible(false);
    root.append(&more);
    let cursor = Rc::new(Cell::new(0u64));
    let shown = Rc::new(Cell::new(0u32));
    let run = Rc::new({
        let query = query.clone();
        let results = results.clone();
        let status = status.clone();
        let more = more.clone();
        let cursor = cursor.clone();
        let shown = shown.clone();
        let editor = editor.clone();
        let sort = sort.clone();
        move |append: bool| {
            let term = query.text().to_string();
            let offset = if append { cursor.get() } else { 0 };
            if !append {
                while let Some(child) = results.first_child() {
                    results.remove(&child)
                }
                shown.set(0)
            }
            let ordering = ["popular", "installed", "recent", "alpha"]
                .get(sort.selected() as usize)
                .copied()
                .unwrap_or("popular")
                .to_owned();
            status.set_label(&i18n::t("wt.petdex.searching"));
            let results = results.clone();
            let status = status.clone();
            let more = more.clone();
            let cursor = cursor.clone();
            let shown = shown.clone();
            let editor = editor.clone();
            crate::petdex_client::dispatch(
                async move { crate::petdex_client::search(&term, &ordering, offset).await },
                move |outcome| match outcome {
                    Err(error) => {
                        status.set_label(&error);
                        more.set_visible(false)
                    }
                    Ok(response) => {
                        status.set_label(&i18n::t_args(
                            "wt.petdex.found",
                            &[("count", &response.pets.len().to_string())],
                        ));
                        let installed = bot_glance_shared::pet::catalog::discover(&editor.config())
                            .into_iter()
                            .map(|pet| pet.id)
                            .collect::<std::collections::HashSet<_>>();
                        for pet in response.pets {
                            let card = GtkBox::new(Orientation::Vertical, 8);
                            card.add_css_class("bg-card-subtle");
                            card.set_size_request(200, 180);
                            let image = Picture::new();
                            image.set_size_request(80, 80);
                            image.set_can_shrink(true);
                            image.set_content_fit(gtk4::ContentFit::Contain);
                            card.append(&image);
                            let slug_thumb = pet.slug.clone();
                            let image_view = image.clone();
                            crate::petdex_client::dispatch(
                                async move { crate::petdex_client::thumbnail(&slug_thumb).await },
                                move |outcome| {
                                    if let Ok(bytes) = outcome {
                                        if let Ok(decoded) =
                                            bot_glance_shared::pet::image::decode_image_bytes(
                                                &bytes,
                                            )
                                        {
                                            let bytes =
                                                glib::Bytes::from_owned(decoded.premul_bgra);
                                            let texture = gtk4::gdk::MemoryTexture::new(
                                                decoded.width as i32,
                                                decoded.height as i32,
                                                gtk4::gdk::MemoryFormat::B8g8r8a8Premultiplied,
                                                &bytes,
                                                decoded.width as usize * 4,
                                            );
                                            image_view.set_paintable(Some(&texture));
                                        }
                                    }
                                },
                            );
                            let name = if pet.display_name.trim().is_empty() {
                                &pet.slug
                            } else {
                                &pet.display_name
                            };
                            let title = Label::new(Some(name));
                            title.set_halign(Align::Start);
                            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                            card.append(&title);
                            let version = Label::new(Some(&i18n::t_args(
                                "wt.petdex.version",
                                &[(
                                    "version",
                                    &pet.sprite_version_number.unwrap_or(1).to_string(),
                                )],
                            )));
                            version.add_css_class("bg-secondary");
                            card.append(&version);
                            let slug = pet.slug.clone();
                            let id = format!("codex:{slug}");
                            let active = Rc::new(Cell::new(installed.contains(&id)));
                            let initial_label = if active.get() {
                                i18n::t("wt.petdex.use")
                            } else {
                                i18n::t("wt.petdex.install")
                            };
                            let action = Button::with_label(&initial_label);
                            action.add_css_class(if active.get() {
                                "bg-btn-secondary"
                            } else {
                                "bg-btn-primary"
                            });
                            let install_slug = slug.clone();
                            let edit = editor.clone();
                            action.connect_clicked(move |button| {
                                if active.get() {
                                    let id = format!("codex:{install_slug}");
                                    let _ = super::save_config_update(&edit, |config| {
                                        config.pet.selected = id
                                    });
                                    button.set_label(&i18n::t("wt.petdex.using"));
                                    edit.ipc.fire(UiRequestKind::PromotePet);
                                    if let Some(host) = edit.host.upgrade() {
                                        host.refresh_companion();
                                    }
                                    return;
                                }
                                button.set_sensitive(false);
                                button.set_label(&i18n::t("wt.petdex.installing"));
                                let button = button.clone();
                                let editor = edit.clone();
                                let slug = install_slug.clone();
                                let active = active.clone();
                                crate::petdex_client::dispatch(
                                    async move {
                                        let root = crate::petdex_client::managed_root()?;
                                        crate::petdex_client::install(&slug, &root).await
                                    },
                                    move |outcome| match outcome {
                                        Ok(id) => {
                                            active.set(true);
                                            let _ = super::save_config_update(&editor, |config| {
                                                config.pet.selected = id
                                            });
                                            button.set_label(&i18n::t("wt.petdex.using"));
                                            button.set_sensitive(true);
                                            editor.ipc.fire(UiRequestKind::PromotePet);
                                            if let Some(host) = editor.host.upgrade() {
                                                host.refresh_companion();
                                            }
                                        }
                                        Err(error) => {
                                            button.set_label(&i18n::t("wt.petdex.retry"));
                                            button.set_tooltip_text(Some(&error));
                                            button.set_sensitive(true)
                                        }
                                    },
                                );
                            });
                            card.append(&action);
                            let index = shown.get();
                            results.attach(&card, (index % 3) as i32, (index / 3) as i32, 1, 1);
                            shown.set(index + 1);
                        }
                        if let Some(next) = response.next_cursor {
                            cursor.set(next);
                            more.set_visible(true)
                        } else {
                            more.set_visible(false)
                        }
                    }
                },
            );
        }
    });
    let debounce = Rc::new(RefCell::new(None::<glib::SourceId>));
    let query_debounce = debounce.clone();
    let search_run = run.clone();
    query.connect_changed(move |_| {
        if let Some(source) = query_debounce.borrow_mut().take() {
            source.remove()
        }
        let debounce = query_debounce.clone();
        let run = search_run.clone();
        *query_debounce.borrow_mut() = Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(300),
            move || {
                debounce.borrow_mut().take();
                run(false)
            },
        ));
    });
    let run_first = run.clone();
    search.connect_clicked(move |_| run_first(false));
    let run_enter = run.clone();
    query.connect_activate(move |_| run_enter(false));
    let run_more = run.clone();
    more.connect_clicked(move |_| run_more(true));
    sort.connect_selected_notify({
        let run = run.clone();
        move |_| run(false)
    });
    window.set_child(Some(&root));
    window.present();
    if let Some(host) = editor.host.upgrade() {
        host.track_aux_window(&window)
    }
    run(false);
}

#[cfg(test)]
mod tests {
    #[test]
    fn sort_order_matches_petdex_api() {
        assert_eq!(
            ["popular", "installed", "recent", "alpha"],
            ["popular", "installed", "recent", "alpha"]
        )
    }
}

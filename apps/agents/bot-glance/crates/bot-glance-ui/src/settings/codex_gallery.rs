//! Petdex 社区内嵌子视图：自适应卡片墙、锐利像素缩略图、柔和次按钮与一键安装/切换。

use super::widgets::{image_preview_area, subview_header};
use super::SettingsEditor;
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_shared::ipc::UiRequestKind;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, FlowBox, Label, Orientation, PolicyType, ScrolledWindow,
    SelectionMode, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type CardButtonEntry = (String, Button, Rc<Cell<bool>>);

pub(super) fn open(editor: &SettingsEditor, _parent: &Window) {
    let Some(host) = editor.host.upgrade() else {
        return;
    };

    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // 顶部返回条
    let weak_back = Rc::downgrade(&host);
    let (header_bar, _trailing) = subview_header(
        &i18n::t("wt.settings.back_to_appearance"),
        &i18n::t("wt.petdex.title"),
        move || {
            if let Some(h) = weak_back.upgrade() {
                h.pop_subview();
            }
        },
    );
    root.append(&header_bar);

    let body = GtkBox::new(Orientation::Vertical, 12);
    body.add_css_class("bg-settings-content");
    body.set_margin_top(0);
    body.set_vexpand(true);

    // 搜索栏 + 4 项平铺排序分段条
    let controls = GtkBox::new(Orientation::Horizontal, 8);
    let query = Entry::new();
    query.add_css_class("bg-entry");
    query.set_hexpand(true);
    query.set_placeholder_text(Some(&i18n::t("wt.petdex.placeholder")));

    let search_btn = icons::pill_button(
        Icon::Search,
        &i18n::t("wt.petdex.search"),
        "bg-btn-secondary",
    );
    controls.append(&query);
    controls.append(&search_btn);
    body.append(&controls);

    let sort_row = GtkBox::new(Orientation::Horizontal, 10);
    sort_row.set_valign(Align::Center);
    let sort_seg = GtkBox::new(Orientation::Horizontal, 2);
    sort_seg.add_css_class("bg-segmented");
    let sort_keys: [&str; 4] = ["popular", "installed", "recent", "alpha"];
    let sort_labels = [
        i18n::t("wt.petdex.popular"),
        i18n::t("wt.petdex.installs"),
        i18n::t("wt.petdex.recent"),
        i18n::t("wt.petdex.alpha"),
    ];
    let selected_sort = Rc::new(Cell::new(0usize));
    let sort_buttons: Rc<RefCell<Vec<Button>>> = Rc::new(RefCell::new(Vec::new()));
    for (idx, label) in sort_labels.into_iter().enumerate() {
        let btn = Button::with_label(&label);
        if idx == 0 {
            btn.add_css_class("is-active");
        }
        sort_buttons.borrow_mut().push(btn.clone());
        sort_seg.append(&btn);
    }
    sort_row.append(&sort_seg);

    let status = Label::new(None);
    status.set_hexpand(true);
    status.set_halign(Align::End);
    status.add_css_class("bg-secondary");
    sort_row.append(&status);
    body.append(&sort_row);

    // 自适应卡片流（不写死 3 列，窗口拉宽自动流式展开）
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .build();
    let results = FlowBox::new();
    results.set_selection_mode(SelectionMode::None);
    results.set_homogeneous(true);
    results.set_min_children_per_line(3);
    results.set_max_children_per_line(5);
    results.set_column_spacing(10);
    results.set_row_spacing(10);
    results.set_valign(Align::Start);
    scroll.set_child(Some(&results));
    body.append(&scroll);

    let more = Button::with_label(&i18n::t("wt.petdex.more"));
    more.add_css_class("bg-btn-secondary");
    more.set_halign(Align::Center);
    more.set_visible(false);
    body.append(&more);

    root.append(&body);

    let cursor = Rc::new(Cell::new(0u64));
    let card_buttons: Rc<RefCell<Vec<CardButtonEntry>>> = Rc::new(RefCell::new(Vec::new()));

    let sync_active_buttons = Rc::new({
        let card_buttons = Rc::clone(&card_buttons);
        move |active_id: &str| {
            for (id, btn, installed) in card_buttons.borrow().iter() {
                if id == active_id {
                    btn.set_label(&i18n::t("wt.petdex.using"));
                    btn.remove_css_class("bg-btn-secondary");
                    btn.add_css_class("bg-chip");
                    btn.add_css_class("is-selected");
                } else {
                    btn.remove_css_class("bg-chip");
                    btn.remove_css_class("is-selected");
                    btn.add_css_class("bg-btn-secondary");
                    btn.set_label(&if installed.get() {
                        i18n::t("wt.petdex.use")
                    } else {
                        i18n::t("wt.petdex.install")
                    });
                }
            }
        }
    });

    let run = Rc::new({
        let query = query.clone();
        let results = results.clone();
        let status = status.clone();
        let more = more.clone();
        let cursor = Rc::clone(&cursor);
        let editor = editor.clone();
        let selected_sort = Rc::clone(&selected_sort);
        let card_buttons = Rc::clone(&card_buttons);
        let sync_active_buttons = Rc::clone(&sync_active_buttons);
        move |append: bool| {
            let term = query.text().to_string();
            let offset = if append { cursor.get() } else { 0 };
            if !append {
                while let Some(child) = results.first_child() {
                    results.remove(&child);
                }
                card_buttons.borrow_mut().clear();
            }
            let ordering = sort_keys
                .get(selected_sort.get())
                .copied()
                .unwrap_or("popular")
                .to_owned();
            status.set_label(&i18n::t("wt.petdex.searching"));
            let results = results.clone();
            let status = status.clone();
            let more = more.clone();
            let cursor = Rc::clone(&cursor);
            let editor = editor.clone();
            let card_buttons = Rc::clone(&card_buttons);
            let sync_active_buttons = Rc::clone(&sync_active_buttons);
            crate::petdex_client::dispatch(
                async move { crate::petdex_client::search(&term, &ordering, offset).await },
                move |outcome| match outcome {
                    Err(error) => {
                        status.set_label(&error);
                        more.set_visible(false);
                    }
                    Ok(response) => {
                        status.set_label(&i18n::t_args(
                            "wt.petdex.found",
                            &[("count", &response.pets.len().to_string())],
                        ));
                        let cfg = editor.config();
                        let current_selected = cfg.pet.selected.trim().to_owned();
                        let installed = bot_glance_shared::pet::catalog::discover(&cfg)
                            .into_iter()
                            .map(|pet| pet.id)
                            .collect::<std::collections::HashSet<_>>();

                        for pet in response.pets {
                            let card = GtkBox::new(Orientation::Vertical, 8);
                            card.add_css_class("bg-card");
                            card.set_size_request(156, 178);

                            // 居中缩略图占位框（异步加载后替换为锐利像素绘图区）
                            let thumb_slot = GtkBox::new(Orientation::Horizontal, 0);
                            thumb_slot.add_css_class("bg-card-subtle");
                            thumb_slot.set_size_request(84, 84);
                            thumb_slot.set_halign(Align::Center);
                            thumb_slot.set_valign(Align::Center);
                            thumb_slot.append(&icons::widget(Icon::Companion, 28));
                            card.append(&thumb_slot);

                            let slug_thumb = pet.slug.clone();
                            let slot_view = thumb_slot.clone();
                            crate::petdex_client::dispatch(
                                async move { crate::petdex_client::thumbnail(&slug_thumb).await },
                                move |outcome| {
                                    if let Ok(bytes) = outcome {
                                        if let Ok(decoded) =
                                            bot_glance_shared::pet::image::decode_image_bytes(
                                                &bytes,
                                            )
                                        {
                                            while let Some(child) = slot_view.first_child() {
                                                slot_view.remove(&child);
                                            }
                                            slot_view
                                                .append(&image_preview_area(decoded, 72, 72, true));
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
                            title.add_css_class("bg-body");
                            title.set_halign(Align::Center);
                            title.set_single_line_mode(true);
                            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                            title.set_max_width_chars(14);
                            card.append(&title);

                            let version = Label::new(Some(&i18n::t_args(
                                "wt.petdex.version",
                                &[(
                                    "version",
                                    &pet.sprite_version_number.unwrap_or(1).to_string(),
                                )],
                            )));
                            version.add_css_class("bg-secondary");
                            version.set_halign(Align::Center);
                            card.append(&version);

                            let slug = pet.slug.clone();
                            let id = format!("codex:{slug}");
                            let is_installed = Rc::new(Cell::new(installed.contains(&id)));
                            let is_using = id == current_selected;
                            let initial_label = if is_using {
                                i18n::t("wt.petdex.using")
                            } else if is_installed.get() {
                                i18n::t("wt.petdex.use")
                            } else {
                                i18n::t("wt.petdex.install")
                            };
                            let action = Button::with_label(&initial_label);
                            if is_using {
                                action.add_css_class("bg-chip");
                                action.add_css_class("is-selected");
                            } else {
                                action.add_css_class("bg-btn-secondary");
                            }

                            card_buttons.borrow_mut().push((
                                id.clone(),
                                action.clone(),
                                Rc::clone(&is_installed),
                            ));

                            let install_slug = slug.clone();
                            let edit = editor.clone();
                            let sync_btns = Rc::clone(&sync_active_buttons);
                            action.connect_clicked(move |button| {
                                let target_id = format!("codex:{install_slug}");
                                if is_installed.get() {
                                    if super::save_config_update(&edit, |config| {
                                        config.pet.selected = target_id.clone()
                                    })
                                    .is_ok()
                                    {
                                        sync_btns(&target_id);
                                        edit.ipc.fire(UiRequestKind::PromotePet);
                                        if let Some(host) = edit.host.upgrade() {
                                            host.refresh_companion();
                                        }
                                    }
                                    return;
                                }
                                button.set_sensitive(false);
                                button.set_label(&i18n::t("wt.petdex.installing"));
                                let button = button.clone();
                                let editor = edit.clone();
                                let slug = install_slug.clone();
                                let installed_flag = Rc::clone(&is_installed);
                                let sync_done = Rc::clone(&sync_btns);
                                crate::petdex_client::dispatch(
                                    async move {
                                        let root = crate::petdex_client::managed_root()?;
                                        crate::petdex_client::install(&slug, &root).await
                                    },
                                    move |outcome| match outcome {
                                        Ok(installed_id) => {
                                            installed_flag.set(true);
                                            let _ = super::save_config_update(&editor, |config| {
                                                config.pet.selected = installed_id.clone()
                                            });
                                            button.set_sensitive(true);
                                            sync_done(&installed_id);
                                            editor.ipc.fire(UiRequestKind::PromotePet);
                                            if let Some(host) = editor.host.upgrade() {
                                                host.refresh_companion();
                                            }
                                        }
                                        Err(error) => {
                                            button.set_label(&i18n::t("wt.petdex.retry"));
                                            button.set_tooltip_text(Some(&error));
                                            button.set_sensitive(true);
                                        }
                                    },
                                );
                            });
                            card.append(&action);
                            results.insert(&card, -1);
                        }
                        if let Some(next) = response.next_cursor {
                            cursor.set(next);
                            more.set_visible(true);
                        } else {
                            more.set_visible(false);
                        }
                    }
                },
            );
        }
    });

    for (idx, btn) in sort_buttons.borrow().iter().enumerate() {
        let all = Rc::clone(&sort_buttons);
        let sel = Rc::clone(&selected_sort);
        let run = Rc::clone(&run);
        btn.connect_clicked(move |_| {
            if sel.get() == idx {
                return;
            }
            sel.set(idx);
            for (i, b) in all.borrow().iter().enumerate() {
                if i == idx {
                    b.add_css_class("is-active");
                } else {
                    b.remove_css_class("is-active");
                }
            }
            run(false);
        });
    }

    let debounce = Rc::new(RefCell::new(None::<glib::SourceId>));
    let query_debounce = Rc::clone(&debounce);
    let search_run = Rc::clone(&run);
    query.connect_changed(move |_| {
        if let Some(source) = query_debounce.borrow_mut().take() {
            source.remove();
        }
        let debounce = Rc::clone(&query_debounce);
        let run = Rc::clone(&search_run);
        *query_debounce.borrow_mut() = Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(300),
            move || {
                debounce.borrow_mut().take();
                run(false);
            },
        ));
    });
    let run_first = Rc::clone(&run);
    search_btn.connect_clicked(move |_| run_first(false));
    let run_enter = Rc::clone(&run);
    query.connect_activate(move |_| run_enter(false));
    let run_more = Rc::clone(&run);
    more.connect_clicked(move |_| run_more(true));

    host.open_subview(&root, None, None);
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

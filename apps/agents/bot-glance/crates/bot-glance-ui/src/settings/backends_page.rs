//! 设置页 1：「连接」—— Alma / DSH 后端启停、随包插件同步与唯一的默认发送目标。
//!
//! 消除旧版两处重复的「默认 Bot」选择与杂乱芯片墙：每个后端只留清晰状态胶囊、开关与必要操作，
//! 页面底部收敛为唯一的「默认发送目标」选择框。

use super::SettingsEditor;
use super::{
    page_header, png_image, save_config_update, section_card, wrap_scroll, ALMA_ICON_PNG,
    DSH_ICON_PNG,
};
use crate::icons::{self, Icon};
use bot_glance_core::backend::{BackendDetection, BackendId, PluginState};
use bot_glance_core::i18n;
use bot_glance_shared::ipc::{BackendCommandDto, BackendStatusDto, UiRequestKind, UiStateSnapshot};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropDown, Entry, Expander, Label, Orientation, ScrolledWindow,
    Separator, StringList, Switch,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct BackendCardHandles {
    id: BackendId,
    title: String,
    status_pill: Label,
    plugin_label: Label,
    switch: Switch,
    resync_btn: Button,
    open_btn: Button,
    uninstall_btn: Button,
    syncing: Cell<bool>,
}

pub(super) fn build(client: &SettingsEditor) -> (ScrolledWindow, super::StateRefreshFn) {
    let page = GtkBox::new(Orientation::Vertical, 16);

    // 顶部标题 + 右侧轻量刷新按钮（非主色，避免分散焦点）
    let header_row = GtkBox::new(Orientation::Horizontal, 12);
    header_row.set_valign(Align::Center);
    let head = page_header(&i18n::t("wt.settings.nav_connection"));
    head.set_hexpand(true);
    header_row.append(&head);

    let refresh_btn = icons::pill_button(
        Icon::Refresh,
        &i18n::t("wt.settings.refresh_all"),
        "bg-btn-secondary",
    );
    refresh_btn.set_valign(Align::Center);
    refresh_btn.set_tooltip_text(Some(&i18n::t("wt.settings.refresh_all_tooltip")));
    header_row.append(&refresh_btn);
    page.append(&header_row);

    // 顶部统一反馈条（仅出错时显现）
    let error_banner = Label::new(None);
    error_banner.add_css_class("bg-banner-err");
    error_banner.set_halign(Align::Fill);
    error_banner.set_xalign(0.0);
    error_banner.set_wrap(true);
    error_banner.set_visible(false);
    page.append(&error_banner);

    let list = GtkBox::new(Orientation::Vertical, 16);
    page.append(&list);
    let cards = RefCell::new(Vec::<Rc<BackendCardHandles>>::new());

    // 唯一的「默认发送目标」卡片（合并旧版分散在各后端与底部的重复选择）
    let target_card = section_card(&i18n::t("wt.settings.default_target_title"));
    let target_options: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let target_syncing = Rc::new(Cell::new(false));
    let target_model = StringList::new(&[&i18n::t("wt.settings.target_follow_recent")]);
    let target_dropdown = DropDown::new(Some(target_model.clone()), gtk4::Expression::NONE);
    target_dropdown.set_hexpand(true);
    target_card.append(&target_dropdown);

    target_dropdown.connect_selected_notify({
        let client = client.clone();
        let opts = Rc::clone(&target_options);
        let syncing = Rc::clone(&target_syncing);
        let err = error_banner.clone();
        move |dd| {
            if syncing.get() {
                return;
            }
            let idx = dd.selected() as usize;
            let choice = opts.borrow().get(idx).cloned();
            let res = save_config_update(&client, |cfg| {
                if let Some((backend, bot_id)) = choice {
                    cfg.backends.default_backend = backend;
                    cfg.backends.default_bot_id = bot_id;
                } else {
                    cfg.backends.default_backend.clear();
                    cfg.backends.default_bot_id.clear();
                }
            });
            if let Err(msg) = res {
                err.set_label(&msg);
                err.set_visible(true);
            } else {
                err.set_visible(false);
            }
        }
    });
    page.append(&target_card);

    // 刷新按钮动作
    refresh_btn.connect_clicked({
        let client = client.clone();
        let btn = refresh_btn.clone();
        let err = error_banner.clone();
        move |_| {
            btn.set_sensitive(false);
            err.set_visible(false);
            let btn_done = btn.clone();
            let err_done = err.clone();
            client.ipc.request(
                UiRequestKind::BackendCommand {
                    command: BackendCommandDto::DetectAll,
                },
                move |res| {
                    btn_done.set_sensitive(true);
                    if let Some(msg) = res.error {
                        err_done.set_label(&msg);
                        err_done.set_visible(true);
                    }
                },
            );
        }
    });

    // 状态同步闭包（响应守护进程推送）
    let apply_state: Rc<dyn Fn(&UiStateSnapshot)> = Rc::new({
        let client = client.clone();
        let error_banner = error_banner.clone();
        let target_model = target_model.clone();
        let target_dropdown = target_dropdown.clone();
        let target_options = Rc::clone(&target_options);
        let target_syncing = Rc::clone(&target_syncing);
        move |snap: &UiStateSnapshot| {
            // 仅注册表成员或名称改变时重建，普通推送不得清空正在编辑的连接信息。
            let rows = backend_rows(snap, &client);
            let changed = !cards
                .borrow()
                .iter()
                .map(|card| (card.id, card.title.as_str()))
                .eq(rows.iter().map(|(id, title, _)| (*id, title.as_str())));
            if changed {
                while let Some(child) = list.first_child() {
                    list.remove(&child);
                }
                let mut next = Vec::new();
                for (id, title, enabled) in rows {
                    let (widget, handles) =
                        build_backend_card(id, &title, enabled, &client, &error_banner);
                    list.append(&widget);
                    next.push(handles);
                }
                cards.replace(next);
            }
            for card in cards.borrow().iter() {
                if let Some(status) = snap.backend_snapshot.status(card.id) {
                    apply_card_status(card, status);
                }
            }
            // 更新唯一的默认目标下拉框
            target_syncing.set(true);
            let cfg = client.config();
            let mut entries: Vec<(String, String, String)> = vec![(
                String::new(),
                String::new(),
                i18n::t("wt.settings.target_follow_recent"),
            )];
            for status in &snap.backend_snapshot.statuses {
                if !status.enabled {
                    continue;
                }
                for bot in &status.bots {
                    let label = i18n::t_args(
                        "wt.prompt.target_bot",
                        &[("backend", &status.display_name), ("bot", &bot.name)],
                    );
                    entries.push((status.id.as_str().to_owned(), bot.bot_id.clone(), label));
                }
            }
            let n = target_model.n_items();
            let labels: Vec<&str> = entries.iter().map(|(_, _, l)| l.as_str()).collect();
            target_model.splice(0, n, &labels);
            let selected_idx = entries
                .iter()
                .position(|(b, id, _)| {
                    *b == cfg.backends.default_backend && *id == cfg.backends.default_bot_id
                })
                .unwrap_or(0);
            *target_options.borrow_mut() = entries.into_iter().map(|(b, id, _)| (b, id)).collect();
            target_dropdown.set_selected(selected_idx as u32);
            target_syncing.set(false);
        }
    });

    // 初次挂载时先用缓存快照填充，并主动触发一次探测
    apply_state(&client.ipc.state());
    client.ipc.fire(UiRequestKind::BackendCommand {
        command: BackendCommandDto::DetectAll,
    });

    (wrap_scroll(&page), apply_state)
}

fn backend_rows(snap: &UiStateSnapshot, client: &SettingsEditor) -> Vec<(BackendId, String, bool)> {
    if !client.ipc.is_connected() && snap.backend_snapshot.statuses.is_empty() {
        let cfg = client.config();
        return vec![
            (
                BackendId::Alma,
                bot_glance_alma_adapter::AlmaBackend::DISPLAY_NAME.into(),
                cfg.backends.alma.enabled,
            ),
            (
                BackendId::Dsh,
                bot_glance_dsh_adapter::DshBackend::DISPLAY_NAME.into(),
                cfg.backends.dsh.enabled,
            ),
        ];
    }
    snap.backend_snapshot
        .statuses
        .iter()
        .map(|s| (s.id, s.display_name.clone(), s.enabled))
        .collect()
}

fn build_backend_card(
    id: BackendId,
    title: &str,
    initial_enabled: bool,
    client: &SettingsEditor,
    error_banner: &Label,
) -> (GtkBox, Rc<BackendCardHandles>) {
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("bg-card");

    let top = GtkBox::new(Orientation::Horizontal, 12);
    top.set_valign(Align::Center);
    match id {
        BackendId::Alma => top.append(&png_image(ALMA_ICON_PNG, 26)),
        BackendId::Dsh => top.append(&png_image(DSH_ICON_PNG, 26)),
        BackendId::Other(_) => top.append(&icons::widget(Icon::Plug, 26)),
    }

    let title_row = GtkBox::new(Orientation::Horizontal, 8);
    title_row.set_hexpand(true);
    title_row.set_valign(Align::Center);
    let name_lbl = Label::new(Some(title));
    name_lbl.add_css_class("bg-heading");
    title_row.append(&name_lbl);

    let status_pill = Label::new(Some(&i18n::t("wt.settings.backend_probing")));
    status_pill.add_css_class("bg-status-pill");
    status_pill.add_css_class("bg-status-muted");
    title_row.append(&status_pill);
    top.append(&title_row);

    let switch = Switch::new();
    switch.add_css_class("bg-switch");
    switch.set_active(initial_enabled);
    switch.set_valign(Align::Center);
    top.append(&switch);
    card.append(&top);

    let actions_row = GtkBox::new(Orientation::Horizontal, 8);
    let plugin_label = Label::new(Some(&i18n::t("wt.settings.plugin_not_installed")));
    plugin_label.add_css_class("bg-muted");
    plugin_label.set_hexpand(true);
    plugin_label.set_halign(Align::Start);
    actions_row.append(&plugin_label);

    let open_label = match id {
        BackendId::Dsh => i18n::t("wt.settings.open_dsh_main"),
        BackendId::Alma => i18n::t("wt.prompt.open_in_alma"),
        BackendId::Other(_) => i18n::t("wt.prompt.open_in_main"),
    };
    let open_btn = Button::with_label(&open_label);
    open_btn.add_css_class("bg-btn-ghost");
    open_btn.connect_clicked({
        let client = client.clone();
        move |_| {
            client.ipc.fire(UiRequestKind::OpenBackendWindow {
                backend: id,
                bot_id: None,
                conversation_id: None,
            });
        }
    });
    actions_row.append(&open_btn);
    let reconnect = Button::with_label(&i18n::t("wt.settings.reconnect_backend"));
    reconnect.add_css_class("bg-btn-ghost");
    reconnect.connect_clicked({
        let ipc = client.ipc.clone();
        let banner = error_banner.clone();
        move |_| {
            let banner = banner.clone();
            ipc.request(
                UiRequestKind::BackendCommand {
                    command: BackendCommandDto::ReconnectBackend { id },
                },
                move |response| {
                    if let Some(error) = response.error {
                        banner.set_label(&error);
                    }
                    banner.set_visible(!response.ok);
                },
            );
        }
    });
    actions_row.append(&reconnect);

    let resync_btn = Button::with_label(&i18n::t("wt.settings.resync_plugin"));
    resync_btn.add_css_class("bg-btn-secondary");
    actions_row.append(&resync_btn);

    let uninstall_btn = Button::with_label(&i18n::t("wt.settings.uninstall_plugin"));
    uninstall_btn.add_css_class("bg-btn-danger");
    uninstall_btn.set_visible(false);
    actions_row.append(&uninstall_btn);
    card.append(&actions_row);

    // 按需折叠的连接配置（仅在需要手动改端口/目录/粘贴启动行时展开）
    let cfg = client.config();
    let advanced = Expander::new(Some(&i18n::t("wt.settings.advanced_connection")));
    let adv_box = GtkBox::new(Orientation::Vertical, 10);
    adv_box.set_margin_top(8);

    match id {
        BackendId::Alma => {
            let url_lbl = Label::new(Some(&i18n::t("wt.settings.alma_url_label")));
            url_lbl.add_css_class("bg-secondary");
            url_lbl.set_halign(Align::Start);
            adv_box.append(&url_lbl);

            let row = GtkBox::new(Orientation::Horizontal, 8);
            let entry = Entry::new();
            entry.add_css_class("bg-entry");
            entry.set_hexpand(true);
            entry.set_text(&cfg.backends.alma.url);
            entry.set_placeholder_text(Some(&i18n::t("wt.settings.alma_url_placeholder")));
            let save_btn = Button::with_label(&i18n::t("wt.settings.reconnect_backend"));
            save_btn.add_css_class("bg-btn-secondary");
            save_btn.connect_clicked({
                let entry = entry.clone();
                let client = client.clone();
                let err = error_banner.clone();
                move |_| {
                    let val = entry.text().trim().to_owned();
                    match save_config_update(&client, |c| c.backends.alma.url = val) {
                        Ok(_) => {
                            err.set_visible(false);
                            client.ipc.fire(UiRequestKind::BackendCommand {
                                command: BackendCommandDto::ReconnectBackend {
                                    id: BackendId::Alma,
                                },
                            });
                        }
                        Err(msg) => {
                            err.set_label(&msg);
                            err.set_visible(true);
                        }
                    }
                }
            });
            row.append(&entry);
            row.append(&save_btn);
            adv_box.append(&row);
        }
        BackendId::Dsh => {
            let home_lbl = Label::new(Some(&i18n::t("wt.settings.dsh_home_label")));
            home_lbl.add_css_class("bg-secondary");
            home_lbl.set_halign(Align::Start);
            adv_box.append(&home_lbl);

            let home_row = GtkBox::new(Orientation::Horizontal, 8);
            let home_entry = Entry::new();
            home_entry.add_css_class("bg-entry");
            home_entry.set_hexpand(true);
            home_entry.set_text(&cfg.dsh.home.display().to_string());
            home_entry.set_placeholder_text(Some(&i18n::t("wt.settings.dsh_home_placeholder")));
            let home_save = Button::with_label(&i18n::t("wt.settings.reconnect_backend"));
            home_save.add_css_class("bg-btn-secondary");
            home_save.connect_clicked({
                let entry = home_entry.clone();
                let client = client.clone();
                let err = error_banner.clone();
                move |_| {
                    let val = entry.text().trim().to_owned();
                    if val.is_empty() {
                        err.set_label(&i18n::t("wt.settings.dsh_home_invalid"));
                        err.set_visible(true);
                        return;
                    }
                    match save_config_update(&client, |c| {
                        c.dsh.home = std::path::PathBuf::from(val)
                    }) {
                        Ok(_) => {
                            err.set_visible(false);
                            client.ipc.fire(UiRequestKind::BackendCommand {
                                command: BackendCommandDto::ReconnectBackend { id: BackendId::Dsh },
                            });
                        }
                        Err(msg) => {
                            err.set_label(&msg);
                            err.set_visible(true);
                        }
                    }
                }
            });
            home_row.append(&home_entry);
            home_row.append(&home_save);
            adv_box.append(&home_row);

            let sep = Separator::new(Orientation::Horizontal);
            sep.add_css_class("bg-divider");
            adv_box.append(&sep);

            let launch_lbl = Label::new(Some(&i18n::t("wt.settings.launch_url_label")));
            launch_lbl.add_css_class("bg-secondary");
            launch_lbl.set_halign(Align::Start);
            adv_box.append(&launch_lbl);

            let launch_row = GtkBox::new(Orientation::Horizontal, 8);
            let launch_entry = Entry::new();
            launch_entry.add_css_class("bg-entry");
            launch_entry.set_hexpand(true);
            launch_entry.set_placeholder_text(Some(&i18n::t("wt.settings.launch_url_placeholder")));
            let launch_save = Button::with_label(&i18n::t("wt.settings.launch_url_save"));
            launch_save.add_css_class("bg-btn-secondary");
            launch_save.connect_clicked({
                let entry = launch_entry.clone();
                let client = client.clone();
                let err = error_banner.clone();
                move |_| {
                    let text = entry.text().trim().to_owned();
                    if text.is_empty() {
                        return;
                    }
                    let err_done = err.clone();
                    let entry_done = entry.clone();
                    client
                        .ipc
                        .request(UiRequestKind::SaveLaunchUrl { text }, move |res| {
                            if res.ok {
                                entry_done.set_text("");
                                err_done.set_visible(false);
                            } else if let Some(msg) = res.error {
                                err_done.set_label(&i18n::t_args(
                                    "wt.settings.launch_url_failed",
                                    &[("reason", &msg)],
                                ));
                                err_done.set_visible(true);
                            }
                        });
                }
            });
            launch_row.append(&launch_entry);
            launch_row.append(&launch_save);
            adv_box.append(&launch_row);
        }
        BackendId::Other(_) => {}
    }
    advanced.set_child(Some(&adv_box));
    if adv_box.first_child().is_some() {
        card.append(&advanced);
    }

    let handles = Rc::new(BackendCardHandles {
        id,
        title: title.into(),
        status_pill,
        plugin_label,
        switch: switch.clone(),
        resync_btn: resync_btn.clone(),
        open_btn,
        uninstall_btn: uninstall_btn.clone(),
        syncing: Cell::new(false),
    });

    // 开关点击：启用或停用后端
    switch.connect_state_set({
        let h = Rc::downgrade(&handles);
        let client = client.clone();
        let err = error_banner.clone();
        move |sw, desired| {
            let Some(h) = h.upgrade() else {
                return glib::Propagation::Stop;
            };
            if h.syncing.get() {
                return glib::Propagation::Proceed;
            }
            sw.set_sensitive(false);
            err.set_visible(false);
            let cmd = if desired {
                BackendCommandDto::Enable { id }
            } else {
                BackendCommandDto::Disable { id }
            };
            let h_done = Rc::clone(&h);
            let err_done = err.clone();
            client
                .ipc
                .request(UiRequestKind::BackendCommand { command: cmd }, move |res| {
                    h_done.switch.set_sensitive(true);
                    if !res.ok && res.state.is_none() {
                        h_done.syncing.set(true);
                        h_done.switch.set_active(h_done.switch.state());
                        h_done.syncing.set(false);
                    }
                    if let Some(msg) = res.error {
                        err_done.set_label(&msg);
                        err_done.set_visible(true);
                    }
                    if let Some(snap) = res.state {
                        if let Some(st) = snap.backend_snapshot.status(id) {
                            apply_card_status(&h_done, st);
                        }
                    }
                });
            glib::Propagation::Stop
        }
    });

    resync_btn.connect_clicked({
        let h = Rc::downgrade(&handles);
        let client = client.clone();
        let err = error_banner.clone();
        move |btn| {
            btn.set_sensitive(false);
            err.set_visible(false);
            let btn_done = btn.clone();
            let err_done = err.clone();
            let Some(h_done) = h.upgrade() else { return };
            client.ipc.request(
                UiRequestKind::BackendCommand {
                    command: BackendCommandDto::ResyncPlugin { id },
                },
                move |res| {
                    btn_done.set_sensitive(true);
                    if let Some(msg) = res.error {
                        err_done.set_label(&msg);
                        err_done.set_visible(true);
                    }
                    if let Some(snap) = res.state {
                        if let Some(st) = snap.backend_snapshot.status(id) {
                            apply_card_status(&h_done, st);
                        }
                    }
                },
            );
        }
    });

    uninstall_btn.connect_clicked({
        let h = Rc::downgrade(&handles);
        let client = client.clone();
        let err = error_banner.clone();
        move |btn| {
            btn.set_sensitive(false);
            err.set_visible(false);
            let btn_done = btn.clone();
            let err_done = err.clone();
            let Some(h_done) = h.upgrade() else { return };
            client.ipc.request(
                UiRequestKind::BackendCommand {
                    command: BackendCommandDto::UninstallPlugin { id },
                },
                move |res| {
                    btn_done.set_sensitive(true);
                    if let Some(msg) = res.error {
                        err_done.set_label(&msg);
                        err_done.set_visible(true);
                    }
                    if let Some(snap) = res.state {
                        if let Some(st) = snap.backend_snapshot.status(id) {
                            apply_card_status(&h_done, st);
                        }
                    }
                },
            );
        }
    });

    (card, handles)
}

fn apply_card_status(card: &BackendCardHandles, status: &BackendStatusDto) {
    card.syncing.set(true);
    card.switch.set_active(status.enabled);
    card.switch.set_state(status.enabled);
    card.syncing.set(false);

    for cls in [
        "bg-status-ok",
        "bg-status-warn",
        "bg-status-err",
        "bg-status-muted",
    ] {
        card.status_pill.remove_css_class(cls);
    }
    let (pill_text, pill_cls) = match &status.detection {
        BackendDetection::Ready { bots_count } if status.enabled => (
            i18n::t_args(
                "wt.settings.backend_connected",
                &[("bots_count", &bots_count.to_string())],
            ),
            "bg-status-ok",
        ),
        BackendDetection::Ready { .. } => (i18n::t("wt.settings.status_ready"), "bg-status-muted"),
        BackendDetection::NeedsAuth => (i18n::t("wt.settings.status_needs_auth"), "bg-status-warn"),
        BackendDetection::Stopped => (
            i18n::t("wt.settings.status_stopped"),
            if status.enabled {
                "bg-status-err"
            } else {
                "bg-status-muted"
            },
        ),
        BackendDetection::NotInstalled => {
            (i18n::t("wt.settings.status_missing"), "bg-status-muted")
        }
    };
    card.status_pill.set_label(&pill_text);
    card.status_pill.add_css_class(pill_cls);

    let plugin_text = match status.plugin_state {
        PluginState::NotInstalled => i18n::t("wt.settings.plugin_not_installed"),
        PluginState::InstalledDisabled => i18n::t("wt.settings.plugin_disabled"),
        PluginState::Active => i18n::t("wt.settings.plugin_active"),
        PluginState::Outdated => i18n::t("wt.settings.plugin_outdated"),
    };
    card.plugin_label.set_label(&plugin_text);
    card.resync_btn.set_label(&match status.plugin_state {
        PluginState::NotInstalled => i18n::t("wt.settings.install_plugin"),
        PluginState::Outdated => i18n::t("wt.settings.update_plugin"),
        _ => i18n::t("wt.settings.resync_plugin"),
    });
    card.uninstall_btn
        .set_visible(status.plugin_state != PluginState::NotInstalled);
    card.open_btn.set_visible(status.enabled);
}

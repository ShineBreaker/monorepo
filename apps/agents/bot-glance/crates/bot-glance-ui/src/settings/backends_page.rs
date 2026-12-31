//! 设置页 1：「连接」—— Alma / DSH 后端启停、在线 Bot 胶囊、DSH 会话默认项与默认发送目标。
//!
//! 严格按 `docs/DESIGN.md` 渐进披露与关注点分离：
//! - 停用的后端卡片自动收起，仅留品牌图标、名称、探测态与开关；
//! - 启用后展示在线 Bot 胶囊、带图标操作按钮与插件状态；DSH 会话默认项（默认目录 / 自动新会话 / DS-Bot 绑定）收口在 DSH 卡片内；
//! - 所有输入框支持回车与失焦自动保存，破坏性「卸载插件」收进高级折叠区并带确认弹窗；
//! - 底部「快捷输入默认目标」提供「跟随最近活跃 | 固定默认 Bot」分段与按后端分组的带图标 Bot 选择器。

use super::widgets::{bind_blur_save_entry, status_pill, update_status_pill, StatusKind};
use super::{
    page_header, png_image, save_config_update, section_card, setting_row, wrap_scroll,
    SettingsEditor, ALMA_ICON_PNG, DSH_ICON_PNG,
};
use crate::icons::{self, Icon};
use bot_glance_backend_api::BotProfile;
use bot_glance_core::backend::{BackendDetection, BackendId, PluginState};
use bot_glance_core::i18n;
use bot_glance_shared::dsh_frontend;
use bot_glance_shared::ipc::{BackendCommandDto, BackendStatusDto, UiRequestKind, UiStateSnapshot};
use gtk4::prelude::*;
use gtk4::{
    AlertDialog, Align, Box as GtkBox, Button, Entry, Expander, FileDialog, FlowBox, Label,
    Orientation, Popover, ScrolledWindow, SelectionMode, Separator, SpinButton, Switch, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type BotOption = (BackendId, String, String, String);
type PresetButtonList = Rc<RefCell<Vec<(Option<u64>, Button)>>>;

struct BackendCardHandles {
    id: BackendId,
    title: String,
    status_box: GtkBox,
    status_dot: GtkBox,
    status_label: Label,
    enabled_body: GtkBox,
    bots_flow: FlowBox,
    plugin_label: Label,
    switch: Switch,
    resync_btn: Button,
    uninstall_row: GtkBox,
    ds_bot: Option<Rc<DsBotPicker>>,
    syncing: Cell<bool>,
}

/// DS-Bot 绑定的图形化 Bot 选择器：列表来自后端实时 Bot 列表（与快捷输入目标同源）。
struct DsBotPicker {
    trigger: Button,
    popover: Popover,
    list: GtkBox,
    error_label: Label,
    client: SettingsEditor,
    page_error: Label,
    bots: RefCell<Vec<BotProfile>>,
}

impl DsBotPicker {
    fn refresh(self: &Rc<Self>, bots: &[BotProfile], bots_error: Option<&str>) {
        *self.bots.borrow_mut() = bots.to_vec();
        self.error_label.set_visible(bots_error.is_some());
        if let Some(error) = bots_error {
            self.error_label.set_label(error);
        }
        self.render();
    }

    fn render(self: &Rc<Self>) {
        let bound = self.client.config().pet.ds_bot_id.trim().to_owned();
        let bots = self.bots.borrow();
        let ds_bots: Vec<&BotProfile> = bots
            .iter()
            .filter(|bot| bot.backend == BackendId::Dsh && bot.bot_id != "workspace")
            .collect();

        // 触发按钮：当前绑定 Bot 名称（列表不可用时兜底显示已保存的 ID）
        let current_name = ds_bots
            .iter()
            .find(|bot| bot.bot_id == bound)
            .map(|bot| bot.name.clone())
            .or_else(|| (!bound.is_empty()).then(|| bound.clone()));
        let trigger_row = GtkBox::new(Orientation::Horizontal, 6);
        trigger_row.set_valign(Align::Center);
        trigger_row.append(&icons::widget(Icon::Bot, 14));
        let trigger_lbl =
            Label::new(Some(&current_name.clone().unwrap_or_else(|| {
                i18n::t("wt.settings.assistant_ds_bot_id_placeholder")
            })));
        trigger_lbl.set_hexpand(true);
        trigger_lbl.set_halign(Align::Start);
        trigger_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        if current_name.is_none() {
            trigger_lbl.add_css_class("bg-secondary");
        }
        trigger_row.append(&trigger_lbl);
        trigger_row.append(&icons::widget(Icon::ChevronDown, 13));
        self.trigger.set_child(Some(&trigger_row));

        // 列表：不绑定（原生会话）+ 各 DS-Bot 的 Bot 名称
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.list.append(&self.list_item(
            &i18n::t("wt.settings.assistant_ds_bot_none"),
            None,
            bound.is_empty(),
        ));
        for bot in ds_bots {
            self.list
                .append(&self.list_item(&bot.name, Some(&bot.bot_id), bot.bot_id == bound));
        }
    }

    fn list_item(self: &Rc<Self>, text: &str, chosen: Option<&str>, selected: bool) -> Button {
        let btn = Button::new();
        btn.add_css_class("bg-btn-ghost");
        btn.add_css_class("bg-menu-row");
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let lbl = Label::new(Some(text));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        lbl.set_single_line_mode(true);
        lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.append(&lbl);
        if selected {
            row.append(&icons::widget(Icon::Check, 14));
        }
        btn.set_child(Some(&row));
        let weak = Rc::downgrade(self);
        let value = chosen.map(str::to_owned);
        btn.connect_clicked(move |_| {
            let Some(picker) = weak.upgrade() else {
                return;
            };
            let bound = value.clone().unwrap_or_default();
            match save_config_update(&picker.client, |c| c.pet.ds_bot_id = bound.clone()) {
                Ok(_) => {
                    picker.page_error.set_visible(false);
                    picker.popover.popdown();
                    picker.render();
                }
                Err(msg) => {
                    picker.page_error.set_label(&msg);
                    picker.page_error.set_visible(true);
                }
            }
        });
        btn
    }
}

fn backend_icon_widget(id: BackendId, px: i32) -> gtk4::Widget {
    match id {
        BackendId::Alma => png_image(ALMA_ICON_PNG, px).upcast(),
        BackendId::Dsh => png_image(DSH_ICON_PNG, px).upcast(),
        BackendId::Other(_) => icons::widget(Icon::Plug, px).upcast(),
    }
}

fn save_dsh_plugin_profile(client: &SettingsEditor, value: &str) -> Result<String, String> {
    let value = value.trim();
    if !bot_glance_dsh_adapter::valid_plugin_profile(value) {
        return Err(i18n::t("wt.settings.dsh_plugin_profile_invalid"));
    }
    let profile = value.to_owned();
    save_config_update(client, |c| c.dsh.plugin_profile = profile.clone())?;
    client.ipc.fire(UiRequestKind::BackendCommand {
        command: BackendCommandDto::ReconnectBackend { id: BackendId::Dsh },
    });
    Ok(profile)
}

pub(super) fn build(
    client: &SettingsEditor,
    window: &Window,
) -> (ScrolledWindow, super::StateRefreshFn) {
    let page = GtkBox::new(Orientation::Vertical, 16);

    // 顶部标题 + 右侧轻量刷新按钮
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

    // 底部：快捷输入默认目标（跟随最近活跃 | 固定默认 Bot + 分组带图标选择器）
    let target_card = section_card(&i18n::t("wt.settings.default_target_title"));
    let target_seg = GtkBox::new(Orientation::Horizontal, 2);
    target_seg.add_css_class("bg-segmented");
    target_seg.set_homogeneous(true);
    let auto_btn = Button::with_label(&i18n::t("wt.settings.target_follow_recent"));
    let fixed_btn = Button::with_label(&i18n::t("wt.settings.target_fixed_bot"));
    target_seg.append(&auto_btn);
    target_seg.append(&fixed_btn);
    target_card.append(&target_seg);

    let fixed_row = GtkBox::new(Orientation::Horizontal, 12);
    fixed_row.add_css_class("bg-row");
    fixed_row.set_valign(Align::Center);
    let fixed_lbl = Label::new(Some(&i18n::t("wt.settings.target_fixed_pick_label")));
    fixed_lbl.add_css_class("bg-body");
    fixed_lbl.set_hexpand(true);
    fixed_lbl.set_halign(Align::Start);
    fixed_row.append(&fixed_lbl);

    let bot_picker_btn = Button::new();
    bot_picker_btn.add_css_class("bg-pet-picker");
    let bot_picker_trigger = GtkBox::new(Orientation::Horizontal, 8);
    bot_picker_trigger.set_valign(Align::Center);
    bot_picker_btn.set_child(Some(&bot_picker_trigger));

    let bot_popover = Popover::new();
    bot_popover.add_css_class("bg-popover");
    let bot_popover_list = GtkBox::new(Orientation::Vertical, 6);
    bot_popover.set_child(Some(&bot_popover_list));
    bot_popover.set_parent(&bot_picker_btn);
    bot_picker_btn.connect_clicked({
        let pop = bot_popover.clone();
        move |_| pop.popup()
    });
    fixed_row.append(&bot_picker_btn);
    target_card.append(&fixed_row);

    let available_bots: Rc<RefCell<Vec<BotOption>>> = Rc::new(RefCell::new(Vec::new()));
    let fixed_mode = Rc::new(Cell::new(
        !client.config().backends.default_backend.is_empty(),
    ));

    let refresh_target_ui = Rc::new({
        let client = client.clone();
        let auto_btn = auto_btn.clone();
        let fixed_btn = fixed_btn.clone();
        let fixed_row = fixed_row.clone();
        let trigger = bot_picker_trigger.clone();
        let list_box = bot_popover_list.clone();
        let popover = bot_popover.clone();
        let bots_ref = Rc::clone(&available_bots);
        let fixed_mode = Rc::clone(&fixed_mode);
        let err = error_banner.clone();
        move || {
            let cfg = client.config();
            let is_fixed = fixed_mode.get() || !cfg.backends.default_backend.is_empty();
            if is_fixed {
                fixed_btn.add_css_class("is-active");
                auto_btn.remove_css_class("is-active");
            } else {
                auto_btn.add_css_class("is-active");
                fixed_btn.remove_css_class("is-active");
            }
            fixed_row.set_visible(is_fixed);

            let bots = bots_ref.borrow();
            let current = bots.iter().find(|(id, _, bot_id, _)| {
                id.as_str() == cfg.backends.default_backend
                    && *bot_id == cfg.backends.default_bot_id
            });

            while let Some(child) = trigger.first_child() {
                trigger.remove(&child);
            }
            if let Some((backend_id, _, _, bot_name)) = current {
                trigger.append(&backend_icon_widget(*backend_id, 18));
                let lbl = Label::new(Some(bot_name));
                lbl.set_single_line_mode(true);
                lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                trigger.append(&lbl);
            } else {
                let lbl = Label::new(Some(&if bots.is_empty() {
                    i18n::t("wt.settings.no_bots")
                } else {
                    i18n::t("wt.settings.target_select_bot")
                }));
                lbl.add_css_class("bg-secondary");
                trigger.append(&lbl);
            }
            trigger.append(&icons::widget(Icon::ChevronDown, 13));

            while let Some(child) = list_box.first_child() {
                list_box.remove(&child);
            }
            if bots.is_empty() {
                let empty = Label::new(Some(&i18n::t("wt.settings.no_bots")));
                empty.add_css_class("bg-secondary");
                empty.set_margin_top(6);
                empty.set_margin_bottom(6);
                empty.set_margin_start(8);
                empty.set_margin_end(8);
                list_box.append(&empty);
                return;
            }

            // 按后端分组：组头显示后端图标与名称，组内每项只显示 Bot 名称
            let mut seen_backends: Vec<(BackendId, String)> = Vec::new();
            for (bid, bname, _, _) in bots.iter() {
                if !seen_backends.iter().any(|(id, _)| id == bid) {
                    seen_backends.push((*bid, bname.clone()));
                }
            }
            for (bid, bname) in seen_backends {
                let group_head = GtkBox::new(Orientation::Horizontal, 6);
                group_head.set_margin_start(6);
                group_head.set_margin_top(4);
                group_head.append(&backend_icon_widget(bid, 15));
                let head_lbl = Label::new(Some(&bname));
                head_lbl.add_css_class("bg-secondary");
                head_lbl.set_halign(Align::Start);
                group_head.append(&head_lbl);
                list_box.append(&group_head);

                for (item_bid, _, bot_id, bot_name) in bots.iter().filter(|(id, ..)| *id == bid) {
                    let row_btn = Button::new();
                    row_btn.add_css_class("bg-btn-ghost");
                    row_btn.add_css_class("bg-menu-row");
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    let name_lbl = Label::new(Some(bot_name));
                    name_lbl.set_xalign(0.0);
                    name_lbl.set_hexpand(true);
                    name_lbl.set_single_line_mode(true);
                    name_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    row.append(&name_lbl);
                    let selected = item_bid.as_str() == cfg.backends.default_backend
                        && *bot_id == cfg.backends.default_bot_id;
                    if selected {
                        row.append(&icons::widget(Icon::Check, 14));
                    }
                    row_btn.set_child(Some(&row));

                    let chosen_backend = item_bid.as_str().to_owned();
                    let chosen_bot = bot_id.clone();
                    let client = client.clone();
                    let err = err.clone();
                    let pop = popover.clone();
                    let fixed_flag = Rc::clone(&fixed_mode);
                    let trigger_ref = trigger.clone();
                    let chosen_id = *item_bid;
                    let chosen_name = bot_name.clone();
                    row_btn.connect_clicked(move |_| {
                        match save_config_update(&client, |c| {
                            c.backends.default_backend = chosen_backend.clone();
                            c.backends.default_bot_id = chosen_bot.clone();
                        }) {
                            Ok(_) => {
                                fixed_flag.set(true);
                                err.set_visible(false);
                                pop.popdown();
                                while let Some(ch) = trigger_ref.first_child() {
                                    trigger_ref.remove(&ch);
                                }
                                trigger_ref.append(&backend_icon_widget(chosen_id, 18));
                                let lbl = Label::new(Some(&chosen_name));
                                lbl.set_single_line_mode(true);
                                trigger_ref.append(&lbl);
                                trigger_ref.append(&icons::widget(Icon::ChevronDown, 13));
                            }
                            Err(msg) => {
                                err.set_label(&msg);
                                err.set_visible(true);
                            }
                        }
                    });
                    list_box.append(&row_btn);
                }
            }
        }
    });

    auto_btn.connect_clicked({
        let client = client.clone();
        let fixed_mode = Rc::clone(&fixed_mode);
        let refresh = Rc::clone(&refresh_target_ui);
        let err = error_banner.clone();
        move |_| match save_config_update(&client, |cfg| {
            cfg.backends.default_backend.clear();
            cfg.backends.default_bot_id.clear();
        }) {
            Ok(_) => {
                fixed_mode.set(false);
                err.set_visible(false);
                refresh();
            }
            Err(msg) => {
                err.set_label(&msg);
                err.set_visible(true);
            }
        }
    });

    fixed_btn.connect_clicked({
        let client = client.clone();
        let fixed_mode = Rc::clone(&fixed_mode);
        let bots_ref = Rc::clone(&available_bots);
        let refresh = Rc::clone(&refresh_target_ui);
        let err = error_banner.clone();
        move |_| {
            fixed_mode.set(true);
            // 若当前尚未指定固定 Bot 且列表有可用 Bot，自动预选第一项减少多余一步
            if client.config().backends.default_backend.is_empty() {
                if let Some((bid, _, bot_id, _)) = bots_ref.borrow().first().cloned() {
                    let _ = save_config_update(&client, |cfg| {
                        cfg.backends.default_backend = bid.as_str().to_owned();
                        cfg.backends.default_bot_id = bot_id;
                    });
                }
            }
            err.set_visible(false);
            refresh();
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

    // 状态同步闭包
    let apply_state: Rc<dyn Fn(&UiStateSnapshot)> = Rc::new({
        let client = client.clone();
        let window = window.clone();
        let error_banner = error_banner.clone();
        let available_bots = Rc::clone(&available_bots);
        let refresh_target = Rc::clone(&refresh_target_ui);
        move |snap: &UiStateSnapshot| {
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
                        build_backend_card(id, &title, enabled, &client, &window, &error_banner);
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
            let mut bots = Vec::new();
            for status in &snap.backend_snapshot.statuses {
                if !status.enabled {
                    continue;
                }
                for bot in &status.bots {
                    bots.push((
                        status.id,
                        status.display_name.clone(),
                        bot.bot_id.clone(),
                        bot.name.clone(),
                    ));
                }
            }
            available_bots.replace(bots);
            refresh_target();
        }
    });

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
    window: &Window,
    error_banner: &Label,
) -> (GtkBox, Rc<BackendCardHandles>) {
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("bg-card");

    // 顶行：图标 + 名称 + 带实心状态点的状态胶囊 + 开关
    let top = GtkBox::new(Orientation::Horizontal, 12);
    top.set_valign(Align::Center);
    top.append(&backend_icon_widget(id, 28));

    let title_row = GtkBox::new(Orientation::Horizontal, 8);
    title_row.set_hexpand(true);
    title_row.set_valign(Align::Center);
    let name_lbl = Label::new(Some(title));
    name_lbl.add_css_class("bg-heading");
    title_row.append(&name_lbl);

    let (status_box, status_dot, status_label) =
        status_pill(&i18n::t("wt.settings.backend_probing"), StatusKind::Muted);
    title_row.append(&status_box);
    top.append(&title_row);

    let switch = Switch::new();
    switch.add_css_class("bg-switch");
    switch.set_active(initial_enabled);
    switch.set_valign(Align::Center);
    top.append(&switch);
    card.append(&top);

    // 启用后才展开的运行体（停用时整块隐藏，保持界面极简）
    let enabled_body = GtkBox::new(Orientation::Vertical, 10);
    enabled_body.set_visible(initial_enabled);

    // 在线 Bot 胶囊流
    let bots_flow = FlowBox::new();
    bots_flow.set_selection_mode(SelectionMode::None);
    bots_flow.set_column_spacing(6);
    bots_flow.set_row_spacing(6);
    bots_flow.set_visible(false);
    enabled_body.append(&bots_flow);

    // 插件状态与图标化操作行
    let actions_row = GtkBox::new(Orientation::Horizontal, 8);
    actions_row.set_valign(Align::Center);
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
    let open_btn = icons::pill_button(Icon::OpenWindow, &open_label, "bg-btn-secondary");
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

    let reconnect = icons::pill_button(
        Icon::Refresh,
        &i18n::t("wt.settings.reconnect_backend"),
        "bg-btn-secondary",
    );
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
    enabled_body.append(&actions_row);

    // DSH 专属会话默认项（已拍板归入连接页 DSH 卡片，停用时自动收起）
    let mut ds_bot: Option<Rc<DsBotPicker>> = None;
    if id == BackendId::Dsh {
        let cfg = client.config();
        let sep = Separator::new(Orientation::Horizontal);
        sep.add_css_class("bg-divider");
        enabled_body.append(&sep);

        let dsh_box = GtkBox::new(Orientation::Vertical, 10);

        // DSH 前端偏好：唤起官方桌面版或 dsh-glance（支持直达会话）
        let fe_title = Label::new(Some(&i18n::t("wt.settings.dsh_frontend_title")));
        fe_title.add_css_class("bg-body");
        fe_title.set_halign(Align::Start);
        dsh_box.append(&fe_title);

        let fe_row = GtkBox::new(Orientation::Horizontal, 10);
        fe_row.set_homogeneous(true);
        let make_fe_card = |id: &'static str, title: String, cap: String| -> (Button, GtkBox) {
            let btn = Button::new();
            btn.add_css_class("bg-option-card");
            btn.set_hexpand(true);
            let top = GtkBox::new(Orientation::Horizontal, 8);
            top.set_valign(Align::Center);
            let txt_col = GtkBox::new(Orientation::Vertical, 2);
            txt_col.set_hexpand(true);
            let t = Label::new(Some(&title));
            t.add_css_class("bg-heading");
            t.set_halign(Align::Start);
            let sub = Label::new(Some(&cap));
            sub.add_css_class("bg-secondary");
            sub.set_halign(Align::Start);
            txt_col.append(&t);
            txt_col.append(&sub);
            top.append(&txt_col);
            let check = GtkBox::new(Orientation::Horizontal, 0);
            check.add_css_class("bg-pet-check");
            check.set_valign(Align::Center);
            check.append(&icons::widget(Icon::Check, 11));
            check.set_visible(cfg.dsh.frontend == id);
            top.append(&check);
            btn.set_child(Some(&top));
            if cfg.dsh.frontend == id {
                btn.add_css_class("is-active");
            }
            (btn, check)
        };
        let (desktop_btn, desktop_check) = make_fe_card(
            dsh_frontend::DESKTOP,
            i18n::t("wt.settings.dsh_frontend_desktop_short"),
            i18n::t("wt.settings.dsh_frontend_desktop_cap"),
        );
        let (glance_btn, glance_check) = make_fe_card(
            dsh_frontend::GLANCE,
            i18n::t("wt.settings.dsh_frontend_glance"),
            i18n::t("wt.settings.dsh_frontend_glance_cap"),
        );
        for (id, btn, check, other_btn, other_check) in [
            (
                dsh_frontend::DESKTOP,
                desktop_btn.clone(),
                desktop_check.clone(),
                glance_btn.clone(),
                glance_check.clone(),
            ),
            (
                dsh_frontend::GLANCE,
                glance_btn.clone(),
                glance_check.clone(),
                desktop_btn.clone(),
                desktop_check.clone(),
            ),
        ] {
            let client = client.clone();
            btn.connect_clicked(move |b| {
                if save_config_update(&client, |c| c.dsh.frontend = id.to_owned()).is_ok() {
                    b.add_css_class("is-active");
                    check.set_visible(true);
                    other_btn.remove_css_class("is-active");
                    other_check.set_visible(false);
                }
            });
        }
        fe_row.append(&desktop_btn);
        fe_row.append(&glance_btn);
        dsh_box.append(&fe_row);

        let startup_sw = Switch::new();
        startup_sw.add_css_class("bg-switch");
        startup_sw.set_active(cfg.dsh.open_on_startup);
        startup_sw.connect_state_set({
            let client = client.clone();
            move |_, active| {
                if save_config_update(&client, |c| c.dsh.open_on_startup = active).is_err() {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        dsh_box.append(&setting_row(
            &i18n::t("wt.settings.dsh_open_on_startup"),
            &startup_sw,
        ));

        let sep = Separator::new(Orientation::Horizontal);
        sep.add_css_class("bg-divider");
        dsh_box.append(&sep);

        let dsh_title = Label::new(Some(&i18n::t("wt.settings.assistant_dsh_section_title")));
        dsh_title.add_css_class("bg-secondary");
        dsh_title.set_halign(Align::Start);
        dsh_box.append(&dsh_title);

        // 默认工作目录（失焦自动保存 + 文件夹选择器）
        let cwd_row = GtkBox::new(Orientation::Horizontal, 8);
        let cwd_entry = Entry::new();
        cwd_entry.add_css_class("bg-entry");
        cwd_entry.set_hexpand(true);
        cwd_entry.set_text(&cfg.pet.default_cwd);
        cwd_entry.set_placeholder_text(Some(&i18n::t("wt.settings.assistant_cwd_placeholder")));
        bind_blur_save_entry(&cwd_entry, error_banner, {
            let client = client.clone();
            move |val| {
                save_config_update(&client, |c| c.pet.default_cwd = val.clone())?;
                Ok(val)
            }
        });
        let folder_btn = icons::pill_button(
            Icon::Folder,
            &i18n::t("wt.settings.choose_folder"),
            "bg-btn-secondary",
        );
        folder_btn.connect_clicked({
            let win = window.clone();
            let entry = cwd_entry.clone();
            let client = client.clone();
            let fb = error_banner.clone();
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
                            if let Err(msg) = save_config_update(&c, |cfg| cfg.pet.default_cwd = s)
                            {
                                f.set_label(&msg);
                                f.set_visible(true);
                            } else {
                                f.set_visible(false);
                            }
                        }
                    }
                });
            }
        });
        cwd_row.append(&cwd_entry);
        cwd_row.append(&folder_btn);
        let cwd_lbl = Label::new(Some(&i18n::t("wt.settings.assistant_cwd_label")));
        cwd_lbl.add_css_class("bg-body");
        cwd_lbl.set_halign(Align::Start);
        dsh_box.append(&cwd_lbl);
        dsh_box.append(&cwd_row);

        // 自动新会话：5 段（10 分钟 | 30 分钟 | 1 小时 | 4 小时 | 自定义），仅自定义态露出秒数输入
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
        let is_preset = presets
            .iter()
            .any(|(s, _)| *s == cfg.pet.auto_new_session_secs);
        let preset_seg = GtkBox::new(Orientation::Horizontal, 2);
        preset_seg.add_css_class("bg-segmented");
        let preset_btns: PresetButtonList = Rc::new(RefCell::new(Vec::new()));
        let syncing_secs = Rc::new(Cell::new(false));

        let custom_spin = SpinButton::with_range(1.0, 86400.0, 60.0);
        custom_spin.set_value(cfg.pet.auto_new_session_secs as f64);
        let custom_row = setting_row(&i18n::t("wt.settings.custom_session_seconds"), &custom_spin);
        custom_row.set_visible(!is_preset);

        for (secs, label) in presets {
            let b = Button::with_label(&label);
            if cfg.pet.auto_new_session_secs == secs {
                b.add_css_class("is-active");
            }
            let client = client.clone();
            let all = Rc::clone(&preset_btns);
            let fb = error_banner.clone();
            let sync = Rc::clone(&syncing_secs);
            let spin = custom_spin.clone();
            let crow = custom_row.clone();
            b.connect_clicked(move |_| {
                if sync.get() {
                    return;
                }
                if let Err(msg) =
                    save_config_update(&client, |c| c.pet.auto_new_session_secs = secs)
                {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                    return;
                }
                fb.set_visible(false);
                sync.set(true);
                spin.set_value(secs as f64);
                sync.set(false);
                crow.set_visible(false);
                for (opt, btn) in all.borrow().iter() {
                    if *opt == Some(secs) {
                        btn.add_css_class("is-active");
                    } else {
                        btn.remove_css_class("is-active");
                    }
                }
            });
            preset_btns.borrow_mut().push((Some(secs), b.clone()));
            preset_seg.append(&b);
        }

        let custom_btn = Button::with_label(&i18n::t("wt.settings.custom_short"));
        if !is_preset {
            custom_btn.add_css_class("is-active");
        }
        custom_btn.connect_clicked({
            let all = Rc::clone(&preset_btns);
            let crow = custom_row.clone();
            move |_| {
                crow.set_visible(true);
                for (opt, btn) in all.borrow().iter() {
                    if opt.is_none() {
                        btn.add_css_class("is-active");
                    } else {
                        btn.remove_css_class("is-active");
                    }
                }
            }
        });
        preset_btns.borrow_mut().push((None, custom_btn.clone()));
        preset_seg.append(&custom_btn);

        dsh_box.append(&setting_row(
            &i18n::t("wt.settings.assistant_auto_session_label"),
            &preset_seg,
        ));
        custom_spin.connect_value_changed({
            let client = client.clone();
            let sync = Rc::clone(&syncing_secs);
            let fb = error_banner.clone();
            move |spin| {
                if sync.get() {
                    return;
                }
                let secs = spin.value_as_int().clamp(1, 86400) as u64;
                if let Err(msg) =
                    save_config_update(&client, |c| c.pet.auto_new_session_secs = secs)
                {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                } else {
                    fb.set_visible(false);
                }
            }
        });
        dsh_box.append(&custom_row);

        // DS-Bot 绑定（开启后才展开图形化 Bot 选择，列表与在线 Bot 胶囊同源）
        let ds_bot_switch = Switch::new();
        ds_bot_switch.add_css_class("bg-switch");
        ds_bot_switch.set_active(cfg.pet.ds_bot_enabled);

        let ds_bot_row = GtkBox::new(Orientation::Horizontal, 8);
        let ds_bot_trigger = Button::new();
        ds_bot_trigger.add_css_class("bg-btn-secondary");
        ds_bot_trigger.set_hexpand(true);
        let ds_bot_popover = Popover::new();
        ds_bot_popover.add_css_class("bg-popover");
        ds_bot_popover.set_parent(&ds_bot_trigger);
        let ds_bot_list = GtkBox::new(Orientation::Vertical, 2);
        ds_bot_popover.set_child(Some(&ds_bot_list));
        ds_bot_trigger.connect_clicked({
            let pop = ds_bot_popover.clone();
            move |_| {
                pop.popup();
            }
        });
        let ds_bot_refresh = icons::icon_button(
            Icon::Refresh,
            14,
            &i18n::t("wt.settings.assistant_ds_bot_refresh"),
            "bg-btn-ghost",
        );
        ds_bot_refresh.add_css_class("bg-btn-icon");
        ds_bot_refresh.connect_clicked({
            let client = client.clone();
            let fb = error_banner.clone();
            move |_| {
                let fb = fb.clone();
                client.ipc.request(
                    UiRequestKind::BackendCommand {
                        command: BackendCommandDto::ListAllBots,
                    },
                    move |res| {
                        if let Some(msg) = res.error {
                            fb.set_label(&msg);
                            fb.set_visible(true);
                        } else {
                            fb.set_visible(false);
                        }
                    },
                );
            }
        });
        ds_bot_row.append(&ds_bot_trigger);
        ds_bot_row.append(&ds_bot_refresh);
        ds_bot_row.set_visible(cfg.pet.ds_bot_enabled);

        let ds_bot_error = Label::new(None);
        ds_bot_error.add_css_class("bg-banner-err");
        ds_bot_error.set_halign(Align::Fill);
        ds_bot_error.set_xalign(0.0);
        ds_bot_error.set_wrap(true);
        ds_bot_error.set_visible(false);

        let ds_bot_picker = Rc::new(DsBotPicker {
            trigger: ds_bot_trigger,
            popover: ds_bot_popover,
            list: ds_bot_list,
            error_label: ds_bot_error.clone(),
            client: client.clone(),
            page_error: error_banner.clone(),
            bots: RefCell::new(Vec::new()),
        });
        ds_bot_picker.refresh(&[], None);
        ds_bot = Some(Rc::clone(&ds_bot_picker));

        let ds_bot_id_label = Label::new(Some(&i18n::t("wt.settings.assistant_ds_bot_id_label")));
        ds_bot_id_label.add_css_class("bg-secondary");
        ds_bot_id_label.set_halign(Align::Start);
        ds_bot_id_label.set_visible(cfg.pet.ds_bot_enabled);

        let ds_bot_note = Label::new(Some(&i18n::t("wt.settings.assistant_ds_bot_note")));
        ds_bot_note.add_css_class("bg-secondary");
        ds_bot_note.set_halign(Align::Start);
        ds_bot_note.set_wrap(true);
        ds_bot_note.set_xalign(0.0);
        ds_bot_note.set_visible(cfg.pet.ds_bot_enabled);

        ds_bot_switch.connect_state_set({
            let client = client.clone();
            let id_row = ds_bot_row.clone();
            let error_row = ds_bot_error.clone();
            let id_label = ds_bot_id_label.clone();
            let note = ds_bot_note.clone();
            let fb = error_banner.clone();
            move |_, active| {
                match save_config_update(&client, |c| c.pet.ds_bot_enabled = active) {
                    Ok(_) => {
                        id_row.set_visible(active);
                        error_row.set_visible(active && !error_row.text().is_empty());
                        id_label.set_visible(active);
                        note.set_visible(active);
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
        dsh_box.append(&setting_row(
            &i18n::t("wt.settings.assistant_ds_bot_switch"),
            &ds_bot_switch,
        ));
        dsh_box.append(&ds_bot_id_label);
        dsh_box.append(&ds_bot_row);
        dsh_box.append(&ds_bot_error);
        dsh_box.append(&ds_bot_note);

        enabled_body.append(&dsh_box);
    }

    card.append(&enabled_body);

    // 折叠的高级区（连接地址/目录、启动链接、低频破坏性的卸载插件）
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
            bind_blur_save_entry(&entry, error_banner, {
                let client = client.clone();
                move |val| {
                    save_config_update(&client, |c| c.backends.alma.url = val.clone())?;
                    client.ipc.fire(UiRequestKind::BackendCommand {
                        command: BackendCommandDto::ReconnectBackend {
                            id: BackendId::Alma,
                        },
                    });
                    Ok(val)
                }
            });
            let save_btn = Button::with_label(&i18n::t("wt.settings.launch_url_save"));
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
            bind_blur_save_entry(&home_entry, error_banner, {
                let client = client.clone();
                move |val| {
                    if val.is_empty() {
                        return Err(i18n::t("wt.settings.dsh_home_invalid"));
                    }
                    save_config_update(&client, |c| c.dsh.home = std::path::PathBuf::from(&val))?;
                    client.ipc.fire(UiRequestKind::BackendCommand {
                        command: BackendCommandDto::ReconnectBackend { id: BackendId::Dsh },
                    });
                    Ok(val)
                }
            });
            let home_save = Button::with_label(&i18n::t("wt.settings.launch_url_save"));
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

            let profile_lbl = Label::new(Some(&i18n::t("wt.settings.dsh_plugin_profile_label")));
            profile_lbl.add_css_class("bg-secondary");
            profile_lbl.set_halign(Align::Start);
            adv_box.append(&profile_lbl);

            let profile_row = GtkBox::new(Orientation::Horizontal, 8);
            let profile_entry = Entry::new();
            profile_entry.add_css_class("bg-entry");
            profile_entry.set_hexpand(true);
            profile_entry.set_text(&cfg.dsh.plugin_profile);
            profile_entry
                .set_placeholder_text(Some(&i18n::t("wt.settings.dsh_plugin_profile_placeholder")));
            bind_blur_save_entry(&profile_entry, error_banner, {
                let client = client.clone();
                move |val| save_dsh_plugin_profile(&client, &val)
            });
            let profile_save = Button::with_label(&i18n::t("wt.settings.dsh_plugin_profile_save"));
            profile_save.add_css_class("bg-btn-secondary");
            profile_save.connect_clicked({
                let entry = profile_entry.clone();
                let client = client.clone();
                let err = error_banner.clone();
                move |_| match save_dsh_plugin_profile(&client, &entry.text()) {
                    Ok(profile) => {
                        if entry.text().as_str() != profile {
                            entry.set_text(&profile);
                        }
                        err.set_visible(false);
                    }
                    Err(msg) => {
                        err.set_label(&msg);
                        err.set_visible(true);
                    }
                }
            });
            profile_row.append(&profile_entry);
            profile_row.append(&profile_save);
            adv_box.append(&profile_row);

            let profile_help = Label::new(Some(&i18n::t("wt.settings.dsh_plugin_profile_help")));
            profile_help.add_css_class("bg-secondary");
            profile_help.set_wrap(true);
            profile_help.set_xalign(0.0);
            adv_box.append(&profile_help);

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

            let sep = Separator::new(Orientation::Horizontal);
            sep.add_css_class("bg-divider");
            adv_box.append(&sep);

            let endpoint_lbl = Label::new(Some(&i18n::t("wt.settings.ds_bot_endpoint_label")));
            endpoint_lbl.add_css_class("bg-secondary");
            endpoint_lbl.set_halign(Align::Start);
            adv_box.append(&endpoint_lbl);

            let endpoint_row = GtkBox::new(Orientation::Horizontal, 8);
            let endpoint_entry = Entry::new();
            endpoint_entry.add_css_class("bg-entry");
            endpoint_entry.set_hexpand(true);
            endpoint_entry.set_text(&cfg.pet.ds_bot_endpoint);
            endpoint_entry
                .set_placeholder_text(Some(&i18n::t("wt.settings.ds_bot_endpoint_placeholder")));
            bind_blur_save_entry(&endpoint_entry, error_banner, {
                let client = client.clone();
                move |val| {
                    let val = val.trim().to_owned();
                    save_config_update(&client, |c| c.pet.ds_bot_endpoint = val.clone())?;
                    Ok(val)
                }
            });
            endpoint_row.append(&endpoint_entry);
            adv_box.append(&endpoint_row);

            let token_lbl = Label::new(Some(&i18n::t("wt.settings.ds_bot_token_label")));
            token_lbl.add_css_class("bg-secondary");
            token_lbl.set_halign(Align::Start);
            adv_box.append(&token_lbl);

            let token_row = GtkBox::new(Orientation::Horizontal, 8);
            let token_entry = Entry::new();
            token_entry.add_css_class("bg-entry");
            token_entry.set_hexpand(true);
            token_entry.set_visibility(false);
            token_entry.set_input_purpose(gtk4::InputPurpose::Password);
            token_entry.set_text(&cfg.pet.ds_bot_token);
            token_entry
                .set_placeholder_text(Some(&i18n::t("wt.settings.ds_bot_token_placeholder")));
            bind_blur_save_entry(&token_entry, error_banner, {
                let client = client.clone();
                move |val| {
                    let val = val.trim().to_owned();
                    save_config_update(&client, |c| c.pet.ds_bot_token = val.clone())?;
                    Ok(val)
                }
            });
            token_row.append(&token_entry);
            adv_box.append(&token_row);
        }
        BackendId::Other(_) => {}
    }

    // 破坏性「卸载插件」收入高级折叠区底部，并走二次确认弹窗
    let uninstall_row = GtkBox::new(Orientation::Horizontal, 8);
    uninstall_row.set_visible(false);
    let uninstall_btn = icons::pill_button(
        Icon::Trash,
        &i18n::t("wt.settings.uninstall_plugin"),
        "bg-btn-danger",
    );
    uninstall_row.append(&uninstall_btn);
    adv_box.append(&uninstall_row);

    advanced.set_child(Some(&adv_box));
    card.append(&advanced);

    let handles = Rc::new(BackendCardHandles {
        id,
        title: title.into(),
        status_box,
        status_dot,
        status_label,
        enabled_body,
        bots_flow,
        plugin_label,
        switch: switch.clone(),
        resync_btn: resync_btn.clone(),
        uninstall_row,
        ds_bot,
        syncing: Cell::new(false),
    });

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
        let win = window.clone();
        let backend_name = title.to_owned();
        move |btn| {
            let dialog = AlertDialog::builder()
                .message(i18n::t_args(
                    "wt.settings.uninstall_confirm_title",
                    &[("backend", &backend_name)],
                ))
                .detail(i18n::t("wt.settings.uninstall_confirm_detail"))
                .buttons([
                    i18n::t("wt.settings.cancel"),
                    i18n::t("wt.settings.uninstall_action"),
                ])
                .cancel_button(0)
                .default_button(0)
                .build();
            let btn_do = btn.clone();
            let h_weak = h.clone();
            let client = client.clone();
            let err = err.clone();
            dialog.choose(Some(&win), None::<&gio::Cancellable>, move |answer| {
                if !matches!(answer, Ok(1)) {
                    return;
                }
                let Some(h_done) = h_weak.upgrade() else {
                    return;
                };
                btn_do.set_sensitive(false);
                err.set_visible(false);
                let btn_done = btn_do.clone();
                let err_done = err.clone();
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
            });
        }
    });

    (card, handles)
}

fn apply_card_status(card: &BackendCardHandles, status: &BackendStatusDto) {
    card.syncing.set(true);
    card.switch.set_active(status.enabled);
    card.switch.set_state(status.enabled);
    card.syncing.set(false);
    card.enabled_body.set_visible(status.enabled);

    let (pill_text, pill_kind) = match &status.detection {
        BackendDetection::Ready { bots_count } if status.enabled => (
            i18n::t_args(
                "wt.settings.backend_connected",
                &[("bots_count", &bots_count.to_string())],
            ),
            StatusKind::Ok,
        ),
        BackendDetection::Ready { .. } => (i18n::t("wt.settings.status_ready"), StatusKind::Muted),
        BackendDetection::NeedsAuth => (i18n::t("wt.settings.status_needs_auth"), StatusKind::Warn),
        BackendDetection::Stopped => (
            i18n::t("wt.settings.status_stopped"),
            if status.enabled {
                StatusKind::Err
            } else {
                StatusKind::Muted
            },
        ),
        BackendDetection::NotInstalled => {
            (i18n::t("wt.settings.status_missing"), StatusKind::Muted)
        }
    };
    update_status_pill(
        &card.status_box,
        &card.status_dot,
        &card.status_label,
        &pill_text,
        pill_kind,
    );

    // 刷新在线 Bot 胶囊
    while let Some(child) = card.bots_flow.first_child() {
        card.bots_flow.remove(&child);
    }
    for bot in &status.bots {
        let chip = GtkBox::new(Orientation::Horizontal, 5);
        chip.add_css_class("bg-bot-pill");
        chip.append(&icons::widget(Icon::Bot, 13));
        let lbl = Label::new(Some(&bot.name));
        lbl.set_single_line_mode(true);
        chip.append(&lbl);
        card.bots_flow.insert(&chip, -1);
    }
    card.bots_flow
        .set_visible(status.enabled && !status.bots.is_empty());

    if let Some(picker) = &card.ds_bot {
        picker.refresh(&status.bots, status.bots_error.as_deref());
    }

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
    card.uninstall_row
        .set_visible(status.plugin_state != PluginState::NotInstalled);
}

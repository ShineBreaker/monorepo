//! 设置页 3：「额度提醒」—— 精简为 2 张卡片，自动预加载守护进程实时读数，并按来源动态隐藏 Magpie 地址。

use super::SettingsEditor;
use super::{page_header, save_config_update, section_card, setting_row, wrap_scroll};
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_shared::ipc::UiStateSnapshot;
use bot_glance_shared::pet::balance;
use bot_glance_shared::pet::quota::{self, Reading, SOURCE_MAGPIE, SOURCE_USAGEBAR, WATCH_DISPLAY};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropDown, Entry, Label, Orientation, ProgressBar, ScrolledWindow,
    Separator, StringList, Switch,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// 只有显式清空才关闭提醒；任一无效字段均拒绝整次编辑。
fn parse_thresholds(input: &str) -> Option<Vec<u8>> {
    if input.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut values = Vec::new();
    for group in input.split([',', '，']) {
        if group.trim().is_empty() {
            return None;
        }
        for field in group.split_whitespace() {
            let value = field.parse::<u8>().ok().filter(|v| (1..=99).contains(v))?;
            values.push(value);
        }
    }
    values.sort_unstable_by(|a, b| b.cmp(a));
    values.dedup();
    Some(values)
}

pub(super) fn build(client: &SettingsEditor) -> (ScrolledWindow, super::StateRefreshFn) {
    let page = GtkBox::new(Orientation::Vertical, 16);

    let header_row = GtkBox::new(Orientation::Horizontal, 12);
    header_row.set_valign(Align::Center);
    let head = page_header(&i18n::t("wt.settings.nav_quota_short"));
    head.set_hexpand(true);
    header_row.append(&head);

    let discover_btn = icons::pill_button(
        Icon::Refresh,
        &i18n::t("wt.settings.quota_refresh"),
        "bg-btn-secondary",
    );
    discover_btn.set_valign(Align::Center);
    header_row.append(&discover_btn);
    page.append(&header_row);

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-err");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_wrap(true);
    feedback.set_visible(false);
    page.append(&feedback);

    let cfg = client.config();

    // 卡片 1：来源、实时概览与显示目标
    let source_card = section_card(&i18n::t("wt.settings.quota_source_card_title"));

    // 紧凑实时剩余概览行（从守护进程直接预加载，不等手动点击）
    let reading_box = GtkBox::new(Orientation::Vertical, 6);
    reading_box.add_css_class("bg-card-subtle");
    let reading_top = GtkBox::new(Orientation::Horizontal, 8);
    let reading_name = Label::new(Some(&i18n::t("wt.settings.quota_hero_empty")));
    reading_name.add_css_class("bg-secondary");
    reading_name.set_hexpand(true);
    reading_name.set_halign(Align::Start);
    reading_name.set_wrap(true);
    let reading_pct = Label::new(None);
    reading_pct.add_css_class("bg-heading");
    reading_pct.add_css_class("bg-mono");
    reading_top.append(&reading_name);
    reading_top.append(&reading_pct);
    let reading_bar = ProgressBar::new();
    reading_bar.set_visible(false);
    reading_box.append(&reading_top);
    reading_box.append(&reading_bar);
    source_card.append(&reading_box);

    // 数据来源分段切换（Magpie | AI UsageBar）
    let source_seg = GtkBox::new(Orientation::Horizontal, 2);
    source_seg.add_css_class("bg-segmented");
    let magpie_btn = Button::with_label(&i18n::t("common.quota_source_magpie"));
    let usagebar_btn = Button::with_label(&i18n::t("common.quota_source_usagebar"));
    source_seg.append(&magpie_btn);
    source_seg.append(&usagebar_btn);
    source_card.append(&setting_row(
        &i18n::t("wt.settings.quota_source"),
        &source_seg,
    ));

    // Magpie 地址行：仅在选择 Magpie 时可见，选 AI UsageBar 时彻底隐藏
    let magpie_box = GtkBox::new(Orientation::Vertical, 4);
    let magpie_lbl = Label::new(Some(&i18n::t("wt.settings.balance_magpie_url")));
    magpie_lbl.add_css_class("bg-body");
    magpie_lbl.set_halign(Align::Start);
    let magpie_entry = Entry::new();
    magpie_entry.add_css_class("bg-entry");
    magpie_entry.set_hexpand(true);
    magpie_entry.set_text(&cfg.pet.magpie_url);
    magpie_entry.set_placeholder_text(Some(&i18n::t("wt.settings.balance_magpie_url_placeholder")));
    magpie_entry.connect_activate({
        let client = client.clone();
        let fb = feedback.clone();
        move |e| {
            let val = e.text().trim().to_owned();
            if !val.is_empty() && !balance::is_valid_magpie_base_url(&val) {
                fb.set_label(&i18n::t("wt.settings.url_invalid"));
                fb.set_visible(true);
                return;
            }
            match save_config_update(&client, |c| c.pet.magpie_url = val) {
                Ok(_) => fb.set_visible(false),
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        }
    });
    magpie_box.append(&magpie_lbl);
    magpie_box.append(&magpie_entry);
    source_card.append(&magpie_box);

    let sync_source_ui = Rc::new({
        let magpie_btn = magpie_btn.clone();
        let usagebar_btn = usagebar_btn.clone();
        let magpie_box = magpie_box.clone();
        move |src: &str| {
            let is_usagebar = src == SOURCE_USAGEBAR;
            if is_usagebar {
                usagebar_btn.add_css_class("is-active");
                magpie_btn.remove_css_class("is-active");
            } else {
                magpie_btn.add_css_class("is-active");
                usagebar_btn.remove_css_class("is-active");
            }
            magpie_box.set_visible(!is_usagebar);
        }
    });
    sync_source_ui(&cfg.pet.quota.source);

    // 桌宠气泡显示余额开关
    let show_switch = Switch::new();
    show_switch.add_css_class("bg-switch");
    show_switch.set_active(cfg.pet.balance_enabled);
    show_switch.connect_state_set({
        let client = client.clone();
        let fb = feedback.clone();
        move |_, active| {
            if let Err(msg) = save_config_update(&client, |c| c.pet.balance_enabled = active) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                fb.set_visible(false);
            }
            glib::Propagation::Proceed
        }
    });
    source_card.append(&setting_row(
        &i18n::t("wt.settings.balance_enabled"),
        &show_switch,
    ));

    // 显示目标下拉框
    let display_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec![String::new()]));
    let display_syncing = Rc::new(Cell::new(false));
    let display_model = StringList::new(&[&i18n::t("wt.settings.quota_display_lowest")]);
    let display_dd = DropDown::new(Some(display_model.clone()), gtk4::Expression::NONE);
    display_dd.connect_selected_notify({
        let client = client.clone();
        let ids = Rc::clone(&display_ids);
        let syncing = Rc::clone(&display_syncing);
        let fb = feedback.clone();
        move |dd| {
            if syncing.get() {
                return;
            }
            let chosen = ids
                .borrow()
                .get(dd.selected() as usize)
                .cloned()
                .unwrap_or_default();
            if let Err(msg) = save_config_update(&client, |c| c.pet.quota.display = chosen) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    source_card.append(&setting_row(
        &i18n::t("wt.settings.quota_display"),
        &display_dd,
    ));
    page.append(&source_card);

    // 卡片 2：提醒规则（关注范围 + 低额阈值 + 3 个开关）
    let rules_card = section_card(&i18n::t("wt.settings.quota_timing_title"));

    let watch_seg = GtkBox::new(Orientation::Horizontal, 2);
    watch_seg.add_css_class("bg-segmented");
    let watch_all_btn = Button::with_label(&i18n::t("wt.settings.quota_watch_all"));
    let watch_follow_btn = Button::with_label(&i18n::t("wt.settings.quota_watch_follow"));
    let is_follow = cfg.pet.quota.watch.len() == 1 && cfg.pet.quota.watch[0] == WATCH_DISPLAY;
    if is_follow {
        watch_follow_btn.add_css_class("is-active");
    } else if cfg.pet.quota.watch.is_empty() {
        watch_all_btn.add_css_class("is-active");
    }
    let watch_options = GtkBox::new(Orientation::Vertical, 4);
    watch_options.set_tooltip_text(Some(&i18n::t("wt.settings.quota_watch_note")));
    let clear_checks = Rc::new({
        let options = watch_options.clone();
        move || {
            let mut child = options.first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                if let Some(check) = widget.downcast_ref::<gtk4::CheckButton>() {
                    check.set_active(false);
                }
            }
        }
    });
    watch_all_btn.connect_clicked({
        let clear = clear_checks.clone();
        let client = client.clone();
        let a = watch_all_btn.clone();
        let f = watch_follow_btn.clone();
        let fb = feedback.clone();
        move |_| {
            if let Err(msg) = save_config_update(&client, |c| c.pet.quota.watch.clear()) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                clear();
                a.add_css_class("is-active");
                f.remove_css_class("is-active");
            }
        }
    });
    watch_follow_btn.connect_clicked({
        let clear = clear_checks;
        let client = client.clone();
        let a = watch_all_btn.clone();
        let f = watch_follow_btn.clone();
        let fb = feedback.clone();
        move |_| {
            if let Err(msg) = save_config_update(&client, |c| {
                c.pet.quota.watch = vec![WATCH_DISPLAY.to_owned()]
            }) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                clear();
                f.add_css_class("is-active");
                a.remove_css_class("is-active");
            }
        }
    });
    watch_seg.append(&watch_all_btn);
    watch_seg.append(&watch_follow_btn);
    rules_card.append(&setting_row(
        &i18n::t("wt.settings.quota_watch"),
        &watch_seg,
    ));

    rules_card.append(&watch_options);

    // 低额百分比阈值输入（逗号分隔，如 20, 5；清空即关闭）
    let thresh_entry = Entry::new();
    thresh_entry.add_css_class("bg-entry");
    thresh_entry.set_width_chars(14);
    let initial_thresh: String = cfg
        .pet
        .quota
        .thresholds
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    thresh_entry.set_text(&initial_thresh);
    thresh_entry.set_placeholder_text(Some("20, 5"));
    thresh_entry.connect_activate({
        let client = client.clone();
        let fb = feedback.clone();
        move |e| {
            let Some(parsed) = parse_thresholds(&e.text()) else {
                fb.set_label(&i18n::t("wt.settings.threshold_invalid"));
                fb.set_visible(true);
                e.select_region(0, -1);
                return;
            };
            if let Err(msg) = save_config_update(&client, |c| c.pet.quota.thresholds = parsed) {
                fb.set_label(&msg);
                fb.set_visible(true);
            } else {
                fb.set_visible(false);
            }
        }
    });
    rules_card.append(&setting_row(
        &i18n::t("wt.settings.quota_thresholds"),
        &thresh_entry,
    ));

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    rules_card.append(&sep);

    for (title, initial, setter) in [
        (
            i18n::t("wt.settings.quota_any_empty"),
            cfg.pet.quota.any_empty,
            (|c: &mut bot_glance_shared::config::Config, v: bool| c.pet.quota.any_empty = v)
                as fn(&mut bot_glance_shared::config::Config, bool),
        ),
        (
            i18n::t("wt.settings.quota_all_empty"),
            cfg.pet.quota.all_empty,
            |c, v| c.pet.quota.all_empty = v,
        ),
        (
            i18n::t("wt.settings.quota_full"),
            cfg.pet.quota.full,
            |c, v| c.pet.quota.full = v,
        ),
    ] {
        let sw = Switch::new();
        sw.add_css_class("bg-switch");
        sw.set_active(initial);
        let client = client.clone();
        let fb = feedback.clone();
        sw.connect_state_set(move |_, active| {
            if let Err(msg) = save_config_update(&client, |c| setter(c, active)) {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
            glib::Propagation::Proceed
        });
        rules_card.append(&setting_row(&title, &sw));
    }
    page.append(&rules_card);

    // 读数渲染闭包（同时响应守护进程预加载与手动「发现套餐」）
    let apply_readings = Rc::new({
        let client = client.clone();
        let reading_name = reading_name.clone();
        let reading_pct = reading_pct.clone();
        let reading_bar = reading_bar.clone();
        let display_model = display_model.clone();
        let display_dd = display_dd.clone();
        let display_ids = Rc::clone(&display_ids);
        let display_syncing = Rc::clone(&display_syncing);
        move |rows: &[Reading]| {
            let current_cfg = client.config();
            if let Some(picked) = quota::select(rows, &current_cfg.pet.quota.display) {
                let label = if picked.window.is_empty() {
                    picked.plan.clone()
                } else {
                    format!("{} · {}", picked.plan, picked.window)
                };
                reading_name.set_label(&label);
                reading_pct.set_label(&i18n::t_args(
                    "wt.settings.quota_hero_percent",
                    &[("percent", &format!("{:.0}", picked.remaining))],
                ));
                reading_bar.set_fraction((picked.remaining / 100.0).clamp(0.0, 1.0));
                reading_bar.set_visible(true);
            } else {
                reading_name.set_label(&i18n::t("wt.settings.quota_hero_empty"));
                reading_pct.set_label("");
                reading_bar.set_visible(false);
            }

            display_syncing.set(true);
            let mut ids = vec![String::new()];
            let mut labels = vec![i18n::t("wt.settings.quota_display_lowest")];
            while let Some(child) = watch_options.first_child() {
                watch_options.remove(&child);
            }
            let mut options = quota::options(rows);
            let saved = &current_cfg.pet.quota;
            // 暂时离线的目标仍可取消，不把原有多选误标为“全部”。
            for id in saved.watch.iter().chain(std::iter::once(&saved.display)) {
                if !id.is_empty()
                    && id != WATCH_DISPLAY
                    && !options.iter().any(|(key, _)| key == id)
                {
                    options.push((id.clone(), id.clone()));
                }
            }
            for (id, label) in options {
                let check = gtk4::CheckButton::with_label(&label);
                check.set_active(saved.watch.contains(&id));
                check.connect_toggled({
                    let client = client.clone();
                    let key = id.clone();
                    let all = watch_all_btn.downgrade();
                    let follow = watch_follow_btn.downgrade();
                    move |button| {
                        let active = button.is_active();
                        if client.config().pet.quota.watch.contains(&key) == active {
                            return;
                        }
                        if let Ok(updated) = save_config_update(&client, |c| {
                            let keys = &mut c.pet.quota.watch;
                            keys.retain(|k| k != WATCH_DISPLAY && k != &key);
                            if active {
                                keys.push(key.clone());
                            }
                        }) {
                            if let Some(btn) = all.upgrade() {
                                if updated.pet.quota.watch.is_empty() {
                                    btn.add_css_class("is-active");
                                } else {
                                    btn.remove_css_class("is-active");
                                }
                            }
                            if let Some(btn) = follow.upgrade() {
                                btn.remove_css_class("is-active");
                            }
                        }
                    }
                });
                watch_options.append(&check);
                ids.push(id);
                labels.push(label);
            }
            let n = display_model.n_items();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            display_model.splice(0, n, &refs);
            let sel = ids
                .iter()
                .position(|id| id == &current_cfg.pet.quota.display)
                .unwrap_or(0);
            *display_ids.borrow_mut() = ids;
            display_dd.set_selected(sel as u32);
            display_syncing.set(false);
        }
    });

    // 后台异步拉取一次读数（供手动刷新与来源切换后立即更新）
    let fetch_now = Rc::new({
        let client = client.clone();
        let discover_btn = discover_btn.clone();
        let apply = Rc::clone(&apply_readings);
        let fb = feedback.clone();
        move |silent_on_fail: bool| {
            let current = client.config();
            let src = current.pet.quota.source.clone();
            let url = balance::resolved_magpie_url(&current.pet.magpie_url);
            discover_btn.set_sensitive(false);
            let (tx, rx) = async_channel::bounded::<Option<Vec<Reading>>>(1);
            let _ = std::thread::Builder::new()
                .name("quota-discover".to_owned())
                .stack_size(256 * 1024)
                .spawn(move || {
                    let _ = tx.send_blocking(quota::fetch(&src, &url));
                });
            let btn_done = discover_btn.clone();
            let apply_done = Rc::clone(&apply);
            let fb_done = fb.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Ok(res) = rx.recv().await {
                    btn_done.set_sensitive(true);
                    match res {
                        Some(rows) => {
                            fb_done.set_visible(false);
                            apply_done(&rows);
                        }
                        None if !silent_on_fail => {
                            fb_done.set_label(&i18n::t("wt.settings.quota_failed"));
                            fb_done.set_visible(true);
                        }
                        None => {}
                    }
                } else {
                    btn_done.set_sensitive(true);
                }
            });
        }
    });

    for (btn, src) in [(magpie_btn, SOURCE_MAGPIE), (usagebar_btn, SOURCE_USAGEBAR)] {
        let client = client.clone();
        let sync = Rc::clone(&sync_source_ui);
        let fetch = Rc::clone(&fetch_now);
        let fb = feedback.clone();
        btn.connect_clicked(move |_| {
            match save_config_update(&client, |c| c.pet.quota.source = src.to_owned()) {
                Ok(_) => {
                    fb.set_visible(false);
                    sync(src);
                    fetch(true);
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        });
    }

    discover_btn.connect_clicked({
        let fetch = Rc::clone(&fetch_now);
        move |_| fetch(false)
    });

    // 初始值来自缓存，随后由 GetState 回包或推送刷新；离线预览不访问真实服务。
    apply_readings(&client.ipc.state().quota_readings);

    let on_state: Rc<dyn Fn(&UiStateSnapshot)> = Rc::new({
        let apply = Rc::clone(&apply_readings);
        move |snap: &UiStateSnapshot| {
            if !snap.quota_readings.is_empty() {
                apply(&snap.quota_readings);
            }
        }
    });

    (wrap_scroll(&page), on_state)
}

#[cfg(test)]
mod tests {
    use super::parse_thresholds;

    #[test]
    fn thresholds_reject_whole_invalid_edit() {
        for value in [
            "oops", "0", "100", "256", "20,err,5", "5，0", "1,,3", ",", "20,",
        ] {
            assert_eq!(parse_thresholds(value), None, "{value}");
        }
        assert_eq!(parse_thresholds("  "), Some(vec![]));
        assert_eq!(parse_thresholds("1， 20 99,20"), Some(vec![99, 20, 1]));
    }
}

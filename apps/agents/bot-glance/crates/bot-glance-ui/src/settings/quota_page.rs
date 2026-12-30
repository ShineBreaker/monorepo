//! 设置页 4：「额度提醒」—— 自定义 Cairo 实时额度仪表盘、交互式阈值胶囊、直点切换显示目标与三态提醒范围。

use super::widgets::bind_blur_save_entry;
use super::{
    page_header, save_config_update, section_card, setting_row, wrap_scroll, SettingsEditor,
};
use crate::icons::{self, Icon};
use crate::style::{self, CairoPalette, Rgb};
use bot_glance_core::i18n;
use bot_glance_shared::config::CompanionMode;
use bot_glance_shared::ipc::UiStateSnapshot;
use bot_glance_shared::pet::balance;
use bot_glance_shared::pet::quota::{self, Reading, SOURCE_MAGPIE, SOURCE_USAGEBAR, WATCH_DISPLAY};
use gtk4::cairo::Context;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DrawingArea, Entry, FlowBox, Label, Orientation, Popover,
    ScrolledWindow, SelectionMode, Separator, SpinButton, Switch,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

const THRESHOLD_PRESETS: [u8; 5] = [50, 30, 20, 10, 5];

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

fn bar_semantic_color(remaining: f64, thresholds: &[u8], p: &CairoPalette) -> Rgb {
    let lowest = thresholds.iter().copied().min().unwrap_or(5);
    let highest = thresholds.iter().copied().max().unwrap_or(20);
    if remaining <= f64::from(lowest) {
        p.error
    } else if remaining <= f64::from(highest) {
        p.warning
    } else {
        p.accent
    }
}

/// 合并并规范化阈值列表（1..=99，降序去重）。
pub(crate) fn insert_threshold(list: &[u8], value: u8) -> Option<Vec<u8>> {
    if !(1..=99).contains(&value) {
        return None;
    }
    let mut next = list.to_vec();
    if !next.contains(&value) {
        next.push(value);
    }
    next.sort_unstable_by(|a, b| b.cmp(a));
    next.dedup();
    Some(next)
}

pub(crate) fn remove_threshold(list: &[u8], value: u8) -> Vec<u8> {
    list.iter().copied().filter(|&v| v != value).collect()
}

fn mini_quota_bar(remaining: f64, thresholds: Vec<u8>) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(76);
    area.set_content_height(10);
    area.set_valign(Align::Center);
    area.set_can_target(false);
    area.set_draw_func(move |_, cr, w, h| {
        let p = style::cairo_palette();
        let w = f64::from(w);
        let h = f64::from(h);
        let bar_h = 6.0;
        let y = (h - bar_h) * 0.5;
        rounded_rect(cr, 0.0, y, w, bar_h, bar_h * 0.5);
        cr.set_source_rgb(p.track.0, p.track.1, p.track.2);
        let _ = cr.fill();

        let frac = (remaining / 100.0).clamp(0.0, 1.0);
        let fill_w = (w * frac).max(if frac > 0.0 { bar_h } else { 0.0 });
        if fill_w > 0.0 {
            let color = bar_semantic_color(remaining, &thresholds, &p);
            rounded_rect(cr, 0.0, y, fill_w, bar_h, bar_h * 0.5);
            cr.set_source_rgb(color.0, color.1, color.2);
            let _ = cr.fill();
        }
    });
    area
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum WatchScope {
    All,
    FollowDisplay,
    Custom,
}

fn resolve_watch_scope(watch: &[String]) -> WatchScope {
    if watch.is_empty() {
        WatchScope::All
    } else if watch.len() == 1 && watch[0] == WATCH_DISPLAY {
        WatchScope::FollowDisplay
    } else {
        WatchScope::Custom
    }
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

    // 非宠物形态时给出轻量内联提示
    if cfg.pet.resolved_mode() != CompanionMode::Pet {
        let notice = GtkBox::new(Orientation::Horizontal, 8);
        notice.add_css_class("bg-card-subtle");
        notice.set_valign(Align::Center);
        notice.append(&icons::widget(Icon::Info, 15));
        let txt = Label::new(Some(&i18n::t("wt.settings.quota_mode_note")));
        txt.add_css_class("bg-secondary");
        txt.set_wrap(true);
        txt.set_xalign(0.0);
        txt.set_hexpand(true);
        notice.append(&txt);
        page.append(&notice);
    }

    // 共享运行时读数与阈值状态，驱动 Cairo 刻度条与多套餐列表实时联动
    let latest_readings: Rc<RefCell<Vec<Reading>>> = Rc::new(RefCell::new(Vec::new()));
    let active_remaining: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    let active_thresholds: Rc<RefCell<Vec<u8>>> =
        Rc::new(RefCell::new(cfg.pet.quota.thresholds.clone()));

    // 卡片 1：实时额度仪表盘、数据来源与显示目标
    let source_card = section_card(&i18n::t("wt.settings.quota_source_card_title"));

    let hero_box = GtkBox::new(Orientation::Vertical, 8);
    hero_box.add_css_class("bg-stage-canvas");

    let hero_top = GtkBox::new(Orientation::Horizontal, 10);
    hero_top.set_valign(Align::Center);
    let reading_name = Label::new(Some(&i18n::t("wt.settings.quota_hero_empty")));
    reading_name.add_css_class("bg-heading");
    reading_name.set_hexpand(true);
    reading_name.set_halign(Align::Start);
    reading_name.set_single_line_mode(true);
    reading_name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let reading_pct = Label::new(None);
    reading_pct.add_css_class("bg-title");
    reading_pct.add_css_class("bg-mono");
    hero_top.append(&reading_name);
    hero_top.append(&reading_pct);
    hero_box.append(&hero_top);

    // 自定义 Cairo 仪表条 + 低额阈值竖向刻度与小标
    let meter = DrawingArea::new();
    meter.set_content_height(38);
    meter.set_hexpand(true);
    meter.set_draw_func({
        let active_remaining = Rc::clone(&active_remaining);
        let active_thresholds = Rc::clone(&active_thresholds);
        move |_area, cr, w, _h| {
            let p = style::cairo_palette();
            let w = f64::from(w);
            let pad = 2.0;
            let bar_w = (w - pad * 2.0).max(1.0);
            let bar_y = 6.0;
            let bar_h = 12.0;
            let thresholds = active_thresholds.borrow();

            // 轨道底色
            rounded_rect(cr, pad, bar_y, bar_w, bar_h, bar_h * 0.5);
            cr.set_source_rgb(p.track.0, p.track.1, p.track.2);
            let _ = cr.fill();

            // 语义色剩余填充
            if let Some(rem) = *active_remaining.borrow() {
                let frac = (rem / 100.0).clamp(0.0, 1.0);
                let fill_w = (bar_w * frac).max(if frac > 0.0 { bar_h } else { 0.0 });
                if fill_w > 0.0 {
                    let color = bar_semantic_color(rem, &thresholds, &p);
                    rounded_rect(cr, pad, bar_y, fill_w, bar_h, bar_h * 0.5);
                    cr.set_source_rgb(color.0, color.1, color.2);
                    let _ = cr.fill();
                }
            }

            // 绘制阈值竖向刻度线与百分比小标
            cr.select_font_face(
                "sans-serif",
                gtk4::cairo::FontSlant::Normal,
                gtk4::cairo::FontWeight::Normal,
            );
            cr.set_font_size(11.5);
            let mut last_label_right = -100.0_f64;
            let mut sorted: Vec<u8> = thresholds.iter().copied().collect();
            sorted.sort_unstable();
            for thresh in sorted {
                let x = pad + bar_w * (f64::from(thresh) / 100.0);
                let is_lowest = thresholds.iter().copied().min() == Some(thresh);
                let tick_color = if is_lowest { p.error } else { p.warning };

                cr.set_source_rgb(tick_color.0, tick_color.1, tick_color.2);
                cr.set_line_width(2.0);
                cr.move_to(x, bar_y - 3.0);
                cr.line_to(x, bar_y + bar_h + 3.0);
                let _ = cr.stroke();

                let text = i18n::t_args(
                    "wt.settings.quota_hero_percent",
                    &[("percent", &thresh.to_string())],
                );
                let tw = cr.text_extents(&text).map(|e| e.width()).unwrap_or(24.0);
                let lx = (x - tw * 0.5).clamp(pad, (w - pad - tw).max(pad));
                if lx > last_label_right + 4.0 {
                    cr.set_source_rgb(p.ink_secondary.0, p.ink_secondary.1, p.ink_secondary.2);
                    cr.move_to(lx, bar_y + bar_h + 15.0);
                    let _ = cr.show_text(&text);
                    last_label_right = lx + tw;
                }
            }
        }
    });
    hero_box.append(&meter);

    // 多套餐迷你进度条列表（点击直接切换显示目标，告别盲选下拉框）
    let plans_list = GtkBox::new(Orientation::Vertical, 6);
    plans_list.set_visible(false);
    hero_box.append(&plans_list);
    source_card.append(&hero_box);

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

    // Magpie 地址行：仅选 Magpie 时显示，回车或失焦自动校验并保存
    let magpie_box = GtkBox::new(Orientation::Vertical, 4);
    let magpie_lbl = Label::new(Some(&i18n::t("wt.settings.balance_magpie_url")));
    magpie_lbl.add_css_class("bg-body");
    magpie_lbl.set_halign(Align::Start);
    let magpie_entry = Entry::new();
    magpie_entry.add_css_class("bg-entry");
    magpie_entry.set_hexpand(true);
    magpie_entry.set_text(&cfg.pet.magpie_url);
    magpie_entry.set_placeholder_text(Some(&i18n::t("wt.settings.balance_magpie_url_placeholder")));
    bind_blur_save_entry(&magpie_entry, &feedback, {
        let client = client.clone();
        move |val| {
            if !val.is_empty() && !balance::is_valid_magpie_base_url(&val) {
                return Err(i18n::t("wt.settings.url_invalid"));
            }
            save_config_update(&client, |c| c.pet.magpie_url = val.clone())?;
            Ok(val)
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

    // 气泡显示额度开关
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
    page.append(&source_card);

    // 卡片 2：提醒规则（交互式阈值胶囊 + 三态提醒范围 + 3 个事件开关）
    let rules_card = section_card(&i18n::t("wt.settings.quota_timing_title"));

    // 交互式阈值胶囊区
    let thresh_head = GtkBox::new(Orientation::Horizontal, 8);
    thresh_head.set_valign(Align::Center);
    let thresh_lbl = Label::new(Some(&i18n::t("wt.settings.quota_thresholds")));
    thresh_lbl.add_css_class("bg-body");
    thresh_lbl.set_hexpand(true);
    thresh_lbl.set_halign(Align::Start);
    thresh_head.append(&thresh_lbl);

    let add_thresh_btn = icons::pill_button(
        Icon::Plus,
        &i18n::t("wt.settings.quota_threshold_add"),
        "bg-btn-secondary",
    );
    thresh_head.append(&add_thresh_btn);
    rules_card.append(&thresh_head);

    let thresh_flow = FlowBox::new();
    thresh_flow.set_selection_mode(SelectionMode::None);
    thresh_flow.set_column_spacing(6);
    thresh_flow.set_row_spacing(6);
    rules_card.append(&thresh_flow);

    // 稍后与读数渲染绑定，先建一个引用占位，阈值变化时同步重绘仪表条与迷你条
    let refresh_readings_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));

    let rebuild_threshold_chips: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let client = client.clone();
        let thresh_flow = thresh_flow.clone();
        let active_thresholds = Rc::clone(&active_thresholds);
        let meter = meter.clone();
        let fb = feedback.clone();
        let self_slot = Rc::clone(&rebuild_threshold_chips);
        let refresh_readings = Rc::clone(&refresh_readings_slot);
        let func: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(child) = thresh_flow.first_child() {
                thresh_flow.remove(&child);
            }
            let current = active_thresholds.borrow().clone();
            if current.is_empty() {
                let off = Label::new(Some(&i18n::t("wt.settings.quota_threshold_off")));
                off.add_css_class("bg-secondary");
                off.set_halign(Align::Start);
                thresh_flow.insert(&off, -1);
                return;
            }
            for pct in current {
                let chip = GtkBox::new(Orientation::Horizontal, 4);
                chip.add_css_class("bg-threshold-chip");
                chip.set_valign(Align::Center);
                let lbl = Label::new(Some(&i18n::t_args(
                    "wt.settings.quota_threshold_chip",
                    &[("percent", &pct.to_string())],
                )));
                lbl.add_css_class("bg-mono");
                let rm = icons::icon_button(
                    Icon::Close,
                    11,
                    &i18n::t_args(
                        "wt.settings.quota_threshold_remove",
                        &[("percent", &pct.to_string())],
                    ),
                    "bg-btn-ghost",
                );
                rm.connect_clicked({
                    let client = client.clone();
                    let active_thresholds = Rc::clone(&active_thresholds);
                    let meter = meter.clone();
                    let fb = fb.clone();
                    let self_slot = Rc::clone(&self_slot);
                    let refresh_readings = Rc::clone(&refresh_readings);
                    move |_| {
                        let next = remove_threshold(&active_thresholds.borrow(), pct);
                        match save_config_update(&client, |c| c.pet.quota.thresholds = next.clone())
                        {
                            Ok(_) => {
                                active_thresholds.replace(next);
                                fb.set_visible(false);
                                meter.queue_draw();
                                if let Some(rebuild) = self_slot.borrow().clone() {
                                    rebuild();
                                }
                                if let Some(redraw) = refresh_readings.borrow().clone() {
                                    redraw();
                                }
                            }
                            Err(msg) => {
                                fb.set_label(&msg);
                                fb.set_visible(true);
                            }
                        }
                    }
                });
                chip.append(&lbl);
                chip.append(&rm);
                thresh_flow.insert(&chip, -1);
            }
        });
        *rebuild_threshold_chips.borrow_mut() = Some(Rc::clone(&func));
        func();
    }

    // 「+ 添加一档」轻量浮层（常用档位快捷点选 + 自定义 1..99 数值）
    let add_popover = Popover::new();
    add_popover.add_css_class("bg-popover");
    let pop_box = GtkBox::new(Orientation::Vertical, 10);
    pop_box.set_margin_top(4);
    pop_box.set_margin_bottom(4);
    pop_box.set_margin_start(4);
    pop_box.set_margin_end(4);

    let commit_add_threshold = Rc::new({
        let client = client.clone();
        let active_thresholds = Rc::clone(&active_thresholds);
        let meter = meter.clone();
        let fb = feedback.clone();
        let rebuild_chips = Rc::clone(&rebuild_threshold_chips);
        let refresh_readings = Rc::clone(&refresh_readings_slot);
        let pop = add_popover.clone();
        move |val: u8| {
            let Some(next) = insert_threshold(&active_thresholds.borrow(), val) else {
                fb.set_label(&i18n::t("wt.settings.threshold_invalid"));
                fb.set_visible(true);
                return;
            };
            match save_config_update(&client, |c| c.pet.quota.thresholds = next.clone()) {
                Ok(_) => {
                    active_thresholds.replace(next);
                    fb.set_visible(false);
                    pop.popdown();
                    meter.queue_draw();
                    if let Some(rebuild) = rebuild_chips.borrow().clone() {
                        rebuild();
                    }
                    if let Some(redraw) = refresh_readings.borrow().clone() {
                        redraw();
                    }
                }
                Err(msg) => {
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        }
    });

    let presets_row = GtkBox::new(Orientation::Horizontal, 6);
    for preset in THRESHOLD_PRESETS {
        let btn = Button::with_label(&i18n::t_args(
            "wt.settings.quota_hero_percent",
            &[("percent", &preset.to_string())],
        ));
        btn.add_css_class("bg-toggle-chip");
        let add_fn = Rc::clone(&commit_add_threshold);
        btn.connect_clicked(move |_| add_fn(preset));
        presets_row.append(&btn);
    }
    pop_box.append(&presets_row);

    let custom_thresh_row = GtkBox::new(Orientation::Horizontal, 8);
    let thresh_spin = SpinButton::with_range(1.0, 99.0, 1.0);
    thresh_spin.set_value(15.0);
    thresh_spin.set_hexpand(true);
    let confirm_add = Button::with_label(&i18n::t("wt.settings.quota_threshold_confirm"));
    confirm_add.add_css_class("bg-btn-primary");
    confirm_add.connect_clicked({
        let spin = thresh_spin.clone();
        let add_fn = Rc::clone(&commit_add_threshold);
        move |_| add_fn(spin.value_as_int().clamp(1, 99) as u8)
    });
    custom_thresh_row.append(&thresh_spin);
    custom_thresh_row.append(&confirm_add);
    pop_box.append(&custom_thresh_row);
    add_popover.set_child(Some(&pop_box));
    add_popover.set_parent(&add_thresh_btn);
    add_thresh_btn.connect_clicked({
        let pop = add_popover.clone();
        move |_| pop.popup()
    });

    let sep1 = Separator::new(Orientation::Horizontal);
    sep1.add_css_class("bg-divider");
    rules_card.append(&sep1);

    // 三态提醒范围：全部 | 仅显示目标 | 自选（仅自选时露出无边框胶囊多选）
    let scope_state = Rc::new(Cell::new(resolve_watch_scope(&cfg.pet.quota.watch)));
    let watch_seg = GtkBox::new(Orientation::Horizontal, 2);
    watch_seg.add_css_class("bg-segmented");
    let watch_all_btn = Button::with_label(&i18n::t("wt.settings.quota_watch_all"));
    let watch_follow_btn = Button::with_label(&i18n::t("wt.settings.quota_watch_follow"));
    let watch_custom_btn = Button::with_label(&i18n::t("wt.settings.quota_watch_custom"));
    watch_seg.append(&watch_all_btn);
    watch_seg.append(&watch_follow_btn);
    watch_seg.append(&watch_custom_btn);
    rules_card.append(&setting_row(
        &i18n::t("wt.settings.quota_watch"),
        &watch_seg,
    ));

    let watch_chips_wrap = GtkBox::new(Orientation::Vertical, 6);
    let watch_flow = FlowBox::new();
    watch_flow.set_selection_mode(SelectionMode::None);
    watch_flow.set_column_spacing(6);
    watch_flow.set_row_spacing(6);
    let watch_empty_lbl = Label::new(Some(&i18n::t("wt.settings.quota_watch_empty")));
    watch_empty_lbl.add_css_class("bg-secondary");
    watch_empty_lbl.set_halign(Align::Start);
    watch_empty_lbl.set_visible(false);
    watch_chips_wrap.append(&watch_flow);
    watch_chips_wrap.append(&watch_empty_lbl);
    rules_card.append(&watch_chips_wrap);

    let sync_scope_ui = Rc::new({
        let all = watch_all_btn.clone();
        let follow = watch_follow_btn.clone();
        let custom = watch_custom_btn.clone();
        let wrap = watch_chips_wrap.clone();
        move |scope: WatchScope| {
            for (btn, target) in [
                (&all, WatchScope::All),
                (&follow, WatchScope::FollowDisplay),
                (&custom, WatchScope::Custom),
            ] {
                if scope == target {
                    btn.add_css_class("is-active");
                } else {
                    btn.remove_css_class("is-active");
                }
            }
            wrap.set_visible(scope == WatchScope::Custom);
        }
    });
    sync_scope_ui(scope_state.get());

    watch_all_btn.connect_clicked({
        let client = client.clone();
        let scope_state = Rc::clone(&scope_state);
        let sync = Rc::clone(&sync_scope_ui);
        let fb = feedback.clone();
        move |_| match save_config_update(&client, |c| c.pet.quota.watch.clear()) {
            Ok(_) => {
                scope_state.set(WatchScope::All);
                sync(WatchScope::All);
                fb.set_visible(false);
            }
            Err(msg) => {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    watch_follow_btn.connect_clicked({
        let client = client.clone();
        let scope_state = Rc::clone(&scope_state);
        let sync = Rc::clone(&sync_scope_ui);
        let fb = feedback.clone();
        move |_| match save_config_update(&client, |c| {
            c.pet.quota.watch = vec![WATCH_DISPLAY.to_owned()]
        }) {
            Ok(_) => {
                scope_state.set(WatchScope::FollowDisplay);
                sync(WatchScope::FollowDisplay);
                fb.set_visible(false);
            }
            Err(msg) => {
                fb.set_label(&msg);
                fb.set_visible(true);
            }
        }
    });
    watch_custom_btn.connect_clicked({
        let scope_state = Rc::clone(&scope_state);
        let sync = Rc::clone(&sync_scope_ui);
        move |_| {
            scope_state.set(WatchScope::Custom);
            sync(WatchScope::Custom);
        }
    });

    let sep2 = Separator::new(Orientation::Horizontal);
    sep2.add_css_class("bg-divider");
    rules_card.append(&sep2);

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

    // 读数渲染闭包：更新顶部仪表、直点显示目标行与自选无边框胶囊
    let render_readings: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let client = client.clone();
        let latest_readings = Rc::clone(&latest_readings);
        let active_remaining = Rc::clone(&active_remaining);
        let active_thresholds = Rc::clone(&active_thresholds);
        let reading_name = reading_name.clone();
        let reading_pct = reading_pct.clone();
        let meter = meter.clone();
        let plans_list = plans_list.clone();
        let watch_flow = watch_flow.clone();
        let watch_empty_lbl = watch_empty_lbl.clone();
        let scope_state = Rc::clone(&scope_state);
        let sync_scope = Rc::clone(&sync_scope_ui);
        let fb = feedback.clone();
        let self_slot = Rc::clone(&render_readings);

        let func: Rc<dyn Fn()> = Rc::new(move || {
            let rows = latest_readings.borrow().clone();
            let current_cfg = client.config();
            let thresholds = active_thresholds.borrow().clone();

            if let Some(picked) = quota::select(&rows, &current_cfg.pet.quota.display) {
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
                active_remaining.replace(Some(picked.remaining));
            } else {
                reading_name.set_label(&i18n::t("wt.settings.quota_hero_empty"));
                reading_pct.set_label("");
                active_remaining.replace(None);
            }
            meter.queue_draw();

            // 构建可直点的显示目标迷你条列表
            while let Some(child) = plans_list.first_child() {
                plans_list.remove(&child);
            }
            if !rows.is_empty() || !current_cfg.pet.quota.display.is_empty() {
                // 第一行：最低剩余（自动）
                let lowest_row = Button::new();
                lowest_row.add_css_class("bg-quota-row");
                let is_lowest = current_cfg.pet.quota.display.is_empty();
                if is_lowest {
                    lowest_row.add_css_class("is-active");
                }
                let inner = GtkBox::new(Orientation::Horizontal, 8);
                inner.set_valign(Align::Center);
                let lbl = Label::new(Some(&i18n::t("wt.settings.quota_display_lowest")));
                lbl.add_css_class("bg-body");
                lbl.set_hexpand(true);
                lbl.set_halign(Align::Start);
                inner.append(&lbl);
                if is_lowest {
                    inner.append(&icons::widget(Icon::Check, 14));
                }
                lowest_row.set_child(Some(&inner));
                lowest_row.connect_clicked({
                    let client = client.clone();
                    let fb = fb.clone();
                    let self_slot = Rc::clone(&self_slot);
                    move |_| match save_config_update(&client, |c| c.pet.quota.display.clear()) {
                        Ok(_) => {
                            fb.set_visible(false);
                            if let Some(redraw) = self_slot.borrow().clone() {
                                redraw();
                            }
                        }
                        Err(msg) => {
                            fb.set_label(&msg);
                            fb.set_visible(true);
                        }
                    }
                });
                plans_list.append(&lowest_row);

                for row in &rows {
                    let key = row.key();
                    let is_active = current_cfg.pet.quota.display == key
                        || current_cfg.pet.quota.display == row.plan_id;
                    let btn = Button::new();
                    btn.add_css_class("bg-quota-row");
                    if is_active {
                        btn.add_css_class("is-active");
                    }
                    let line = GtkBox::new(Orientation::Horizontal, 10);
                    line.set_valign(Align::Center);
                    let title_text = if row.window.is_empty() {
                        row.plan.clone()
                    } else {
                        format!("{} · {}", row.plan, row.window)
                    };
                    let title = Label::new(Some(&title_text));
                    title.add_css_class("bg-body");
                    title.set_hexpand(true);
                    title.set_halign(Align::Start);
                    title.set_single_line_mode(true);
                    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    line.append(&title);
                    line.append(&mini_quota_bar(row.remaining, thresholds.clone()));
                    let pct = Label::new(Some(&i18n::t_args(
                        "wt.settings.quota_hero_percent",
                        &[("percent", &format!("{:.0}", row.remaining))],
                    )));
                    pct.add_css_class("bg-mono");
                    pct.set_width_chars(4);
                    pct.set_xalign(1.0);
                    line.append(&pct);
                    if is_active {
                        line.append(&icons::widget(Icon::Check, 13));
                    }
                    btn.set_child(Some(&line));
                    btn.connect_clicked({
                        let client = client.clone();
                        let fb = fb.clone();
                        let self_slot = Rc::clone(&self_slot);
                        move |_| match save_config_update(&client, |c| {
                            c.pet.quota.display = key.clone()
                        }) {
                            Ok(_) => {
                                fb.set_visible(false);
                                if let Some(redraw) = self_slot.borrow().clone() {
                                    redraw();
                                }
                            }
                            Err(msg) => {
                                fb.set_label(&msg);
                                fb.set_visible(true);
                            }
                        }
                    });
                    plans_list.append(&btn);
                }
                plans_list.set_visible(true);
            } else {
                plans_list.set_visible(false);
            }

            // 重建自选提醒的无边框胶囊列表（替代原生蓝框 CheckButton）
            while let Some(child) = watch_flow.first_child() {
                watch_flow.remove(&child);
            }
            let mut options = quota::options(&rows);
            let saved = &current_cfg.pet.quota;
            for id in saved.watch.iter().chain(std::iter::once(&saved.display)) {
                if !id.is_empty()
                    && id != WATCH_DISPLAY
                    && !options.iter().any(|(key, _)| key == id)
                {
                    options.push((id.clone(), id.clone()));
                }
            }
            watch_empty_lbl.set_visible(options.is_empty());
            for (id, label) in options {
                let checked = saved.watch.contains(&id);
                let chip = Button::new();
                chip.add_css_class("bg-toggle-chip");
                if checked {
                    chip.add_css_class("is-active");
                }
                let inner = GtkBox::new(Orientation::Horizontal, 5);
                if checked {
                    inner.append(&icons::widget(Icon::Check, 12));
                }
                inner.append(&Label::new(Some(&label)));
                chip.set_child(Some(&inner));
                chip.connect_clicked({
                    let client = client.clone();
                    let key = id.clone();
                    let scope_state = Rc::clone(&scope_state);
                    let sync_scope = Rc::clone(&sync_scope);
                    let fb = fb.clone();
                    let self_slot = Rc::clone(&self_slot);
                    move |_| {
                        let currently_on = client.config().pet.quota.watch.contains(&key);
                        match save_config_update(&client, |c| {
                            let keys = &mut c.pet.quota.watch;
                            keys.retain(|k| k != WATCH_DISPLAY && k != &key);
                            if !currently_on {
                                keys.push(key.clone());
                            }
                        }) {
                            Ok(updated) => {
                                fb.set_visible(false);
                                let next_scope = if updated.pet.quota.watch.is_empty() {
                                    WatchScope::All
                                } else {
                                    WatchScope::Custom
                                };
                                scope_state.set(next_scope);
                                sync_scope(next_scope);
                                if let Some(redraw) = self_slot.borrow().clone() {
                                    redraw();
                                }
                            }
                            Err(msg) => {
                                fb.set_label(&msg);
                                fb.set_visible(true);
                            }
                        }
                    }
                });
                watch_flow.insert(&chip, -1);
            }
        });

        *render_readings.borrow_mut() = Some(Rc::clone(&func));
        *refresh_readings_slot.borrow_mut() = Some(Rc::clone(&func));
    }

    let apply_readings = Rc::new({
        let latest_readings = Rc::clone(&latest_readings);
        let render = Rc::clone(&render_readings);
        move |rows: &[Reading]| {
            latest_readings.replace(rows.to_vec());
            if let Some(redraw) = render.borrow().clone() {
                redraw();
            }
        }
    });

    // 后台异步拉取一次读数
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
    use super::{insert_threshold, remove_threshold};

    #[test]
    fn threshold_chips_validate_dedup_and_sort_descending() {
        assert_eq!(insert_threshold(&[20, 5], 0), None);
        assert_eq!(insert_threshold(&[20, 5], 100), None);
        assert_eq!(insert_threshold(&[20, 5], 15), Some(vec![20, 15, 5]));
        assert_eq!(insert_threshold(&[20, 5], 20), Some(vec![20, 5]));
        assert_eq!(remove_threshold(&[20, 15, 5], 15), vec![20, 5]);
        assert_eq!(remove_threshold(&[5], 5), Vec::<u8>::new());
    }
}

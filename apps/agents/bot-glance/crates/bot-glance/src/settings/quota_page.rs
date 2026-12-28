//! 页 3「额度与提醒」：额度概览（进度条 + 阈值刻度）、来源与套餐发现、显示目标、
//! 提醒范围、低额阈值，以及耗尽/回满三个提醒开关。

use super::model::save_error_line;
use super::pet_page::clear_flow;
use super::{
    body_label, connect_entry_save, flow_box, icon_tile, muted_label, page_shell, row_divider,
    secondary_button, section_card, section_header, selectable_chip, setting_row, settings_entry,
    settings_spin_button, settings_switch,
};
use crate::config::QuotaSettings;
use crate::i18n;
use crate::icons::{self, Icon};
use crate::pet::quota;
use gtk4::cairo::Context;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

/// 概览进度条高度（逻辑像素）：与 `.dsh-quota-track` 的胶囊圆角一致。
const BAR_HEIGHT: i32 = 14;
/// 阈值刻度线宽。
const TICK_WIDTH: f64 = 2.0;

pub struct QuotaPage {
    root: gtk4::Box,
    updating: Rc<Cell<bool>>,
    mode_note: gtk4::Label,
    hero_body: gtk4::Box,
    hero_empty: gtk4::Box,
    hero_value: gtk4::Label,
    hero_target: gtk4::Label,
    hero_legend: gtk4::Label,
    hero_percent: Rc<Cell<f64>>,
    hero_marks: Rc<RefCell<Vec<u8>>>,
    hero_fill: gtk4::DrawingArea,
    hero_ticks: gtk4::DrawingArea,
    balance_switch: gtk4::Switch,
    balance_url: gtk4::Entry,
    quota_source_magpie: gtk4::Button,
    quota_source_usagebar: gtk4::Button,
    quota_refresh_button: gtk4::Button,
    quota_spinner: gtk4::Spinner,
    quota_status: gtk4::Label,
    quota_display_flow: gtk4::FlowBox,
    quota_watch_mode: gtk4::FlowBox,
    quota_watch_flow: gtk4::FlowBox,
    quota_threshold_spin: gtk4::SpinButton,
    quota_threshold_add: gtk4::Button,
    quota_threshold_flow: gtk4::FlowBox,
    quota_threshold_status: gtk4::Label,
    quota_any_empty_switch: gtk4::Switch,
    quota_all_empty_switch: gtk4::Switch,
    quota_full_switch: gtk4::Switch,
    quota_rows: RefCell<Option<Rc<Vec<quota::Reading>>>>,
    quota_fetching: Rc<Cell<bool>>,
}

impl QuotaPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        let quota_fetching = Rc::new(Cell::new(false));
        {
            let config = crate::current_config();
            let (root, content) = page_shell(
                Icon::Gauge,
                &i18n::t("wt.settings.quota_title"),
                &i18n::t("wt.settings.quota_page_description"),
            );

            // 形态不是桌宠时，额度气泡不会出现；规则照常保存，用一句话说明。
            let mode_note = muted_label(&i18n::t("wt.settings.quota_mode_note"));
            mode_note.set_visible(false);
            content.append(&mode_note);

            // 一、额度概览：当前显示目标的剩余百分比 + 进度条 + 阈值刻度。
            let hero_card = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            hero_card.add_css_class("dsh-quota-hero");
            hero_card.append(&section_header(
                Icon::Gauge,
                &i18n::t("wt.settings.quota_hero_title"),
                Some(&i18n::t("wt.settings.quota_hero_subtitle")),
            ));

            let hero_body = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            let hero_head = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            hero_head.set_valign(gtk4::Align::End);
            let hero_value = gtk4::Label::new(None);
            hero_value.add_css_class("dsh-settings-stat");
            hero_value.set_xalign(0.0);
            hero_head.append(&hero_value);
            let hero_target = body_label("");
            hero_target.set_hexpand(true);
            hero_target.set_valign(gtk4::Align::End);
            hero_head.append(&hero_target);
            hero_body.append(&hero_head);

            let hero_percent = Rc::new(Cell::new(0.0_f64));
            let hero_marks = Rc::new(RefCell::new(Vec::new()));
            let (bar, hero_fill, hero_ticks) =
                quota_bar(Rc::clone(&hero_percent), Rc::clone(&hero_marks));
            hero_body.append(&bar);

            let hero_legend = muted_label("");
            hero_body.append(&hero_legend);
            hero_card.append(&hero_body);

            let hero_empty = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            hero_empty.add_css_class("dsh-empty-state");
            hero_empty.set_valign(gtk4::Align::Center);
            hero_empty.append(&icon_tile(Icon::Gauge, 22, 40, "dsh-choice-icon"));
            hero_empty.append(&muted_label(&i18n::t("wt.settings.quota_hero_empty")));
            hero_empty.set_visible(false);
            hero_card.append(&hero_empty);
            content.append(&hero_card);

            // 二、来源与余额：余额开关、Magpie 地址、来源切换与按需发现。
            let source_card = section_card();
            source_card.append(&section_header(
                Icon::Plug,
                &i18n::t("wt.settings.quota_source_card_title"),
                None,
            ));
            let balance_switch = settings_switch();
            balance_switch.set_active(config.pet.balance_enabled);
            source_card.append(&setting_row(
                Icon::Sparkle,
                &i18n::t("wt.settings.balance_enabled"),
                Some(&i18n::t("wt.settings.balance_enabled_note")),
                &balance_switch,
            ));

            source_card.append(&row_divider());
            let balance_url = settings_entry();
            balance_url.set_hexpand(true);
            balance_url.set_width_chars(28);
            balance_url.set_max_width_chars(32);
            balance_url.set_text(&config.pet.magpie_url);
            balance_url
                .set_placeholder_text(Some(&i18n::t("wt.settings.balance_magpie_url_placeholder")));
            source_card.append(&setting_row(
                Icon::Plug,
                &i18n::t("wt.settings.balance_magpie_url"),
                Some(&i18n::t("wt.settings.balance_magpie_url_note")),
                &balance_url,
            ));

            source_card.append(&row_divider());
            let source_segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            source_segmented.add_css_class("dsh-segmented");
            let quota_source_magpie =
                gtk4::Button::with_label(&i18n::t("common.quota_source_magpie"));
            let quota_source_usagebar =
                gtk4::Button::with_label(&i18n::t("common.quota_source_usagebar"));
            source_segmented.append(&quota_source_magpie);
            source_segmented.append(&quota_source_usagebar);
            source_card.append(&setting_row(
                Icon::Gauge,
                &i18n::t("wt.settings.quota_source"),
                Some(&i18n::t("wt.settings.quota_source_note")),
                &source_segmented,
            ));

            source_card.append(&row_divider());
            let quota_spinner = gtk4::Spinner::new();
            quota_spinner.set_visible(false);
            quota_spinner.set_size_request(16, 16);
            let quota_refresh_button = icons::pill_button(
                Icon::Refresh,
                &i18n::t("wt.settings.quota_refresh"),
                "dsh-btn-secondary",
            );
            quota_refresh_button.update_property(&[gtk4::accessible::Property::Label(&i18n::t(
                "wt.settings.quota_refresh",
            ))]);
            let refresh_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            refresh_controls.set_valign(gtk4::Align::Center);
            refresh_controls.append(&quota_spinner);
            refresh_controls.append(&quota_refresh_button);
            source_card.append(&setting_row(
                Icon::Refresh,
                &i18n::t("wt.settings.quota_discover"),
                Some(&i18n::t("wt.settings.quota_discover_note")),
                &refresh_controls,
            ));
            let quota_status = muted_label("");
            quota_status.set_visible(false);
            source_card.append(&quota_status);
            content.append(&source_card);

            // 三、显示目标：桌宠气泡只显示其中一项。
            let display_card = section_card();
            display_card.append(&section_header(
                Icon::Target,
                &i18n::t("wt.settings.quota_display"),
                Some(&i18n::t("wt.settings.quota_display_note")),
            ));
            let quota_display_flow = flow_box();
            display_card.append(&quota_display_flow);
            content.append(&display_card);

            // 四、提醒范围：全部 / 跟随显示 / 自定义多选。
            let watch_card = section_card();
            watch_card.append(&section_header(
                Icon::Bell,
                &i18n::t("wt.settings.quota_watch"),
                Some(&i18n::t("wt.settings.quota_watch_note")),
            ));
            let quota_watch_mode = flow_box();
            watch_card.append(&quota_watch_mode);
            let quota_watch_flow = flow_box();
            watch_card.append(&quota_watch_flow);
            content.append(&watch_card);

            // 五、低额阈值：Spin + 添加 + 可移除 chips。
            let threshold_card = section_card();
            threshold_card.append(&section_header(
                Icon::Warning,
                &i18n::t("wt.settings.quota_thresholds"),
                Some(&i18n::t("wt.settings.quota_thresholds_note")),
            ));
            let threshold_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            threshold_controls.set_valign(gtk4::Align::Center);
            let quota_threshold_spin = settings_spin_button(1.0, 99.0, 1.0);
            quota_threshold_spin.set_value(20.0);
            let quota_threshold_add = secondary_button(&i18n::t("wt.settings.quota_threshold_add"));
            threshold_controls.append(&quota_threshold_spin);
            threshold_controls.append(&quota_threshold_add);
            threshold_card.append(&threshold_controls);
            let quota_threshold_flow = flow_box();
            threshold_card.append(&quota_threshold_flow);
            let quota_threshold_status = muted_label("");
            threshold_card.append(&quota_threshold_status);
            content.append(&threshold_card);

            // 六、提醒时机：任一套餐耗尽 / 全部套餐耗尽 / 回到满额。
            let timing_card = section_card();
            timing_card.append(&section_header(
                Icon::Bell,
                &i18n::t("wt.settings.quota_timing_title"),
                None,
            ));
            let quota_any_empty_switch = settings_switch();
            timing_card.append(&setting_row(
                Icon::Warning,
                &i18n::t("wt.settings.quota_any_empty"),
                Some(&i18n::t("wt.settings.quota_any_empty_note")),
                &quota_any_empty_switch,
            ));
            timing_card.append(&row_divider());
            let quota_all_empty_switch = settings_switch();
            timing_card.append(&setting_row(
                Icon::Warning,
                &i18n::t("wt.settings.quota_all_empty"),
                Some(&i18n::t("wt.settings.quota_all_empty_note")),
                &quota_all_empty_switch,
            ));
            timing_card.append(&row_divider());
            let quota_full_switch = settings_switch();
            timing_card.append(&setting_row(
                Icon::Sparkle,
                &i18n::t("wt.settings.quota_full"),
                Some(&i18n::t("wt.settings.quota_full_note")),
                &quota_full_switch,
            ));
            timing_card.append(&row_divider());
            timing_card.append(&muted_label(&i18n::t("wt.settings.quota_first_note")));
            content.append(&timing_card);

            let page = Rc::new(Self {
                root: root.clone(),
                updating,
                mode_note,
                hero_body,
                hero_empty,
                hero_value,
                hero_target,
                hero_legend,
                hero_percent,
                hero_marks,
                hero_fill,
                hero_ticks,
                balance_switch,
                balance_url,
                quota_source_magpie,
                quota_source_usagebar,
                quota_refresh_button,
                quota_spinner,
                quota_status,
                quota_display_flow,
                quota_watch_mode,
                quota_watch_flow,
                quota_threshold_spin,
                quota_threshold_add,
                quota_threshold_flow,
                quota_threshold_status,
                quota_any_empty_switch,
                quota_all_empty_switch,
                quota_full_switch,
                quota_rows: RefCell::new(None),
                quota_fetching,
            });
            page.install_interactions();
            page.refresh();
            page
        }
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    fn install_interactions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            self.balance_switch.connect_active_notify(move |switch| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let active = switch.is_active();
                if let Err(detail) =
                    crate::update_config(|config| config.pet.balance_enabled = active)
                {
                    updating.set(true);
                    switch.set_active(crate::current_config().pet.balance_enabled);
                    updating.set(false);
                    page_x.show_form_status_error(&detail);
                }
            });
        }
        {
            let page = weak.clone();
            let entry = self.balance_url.clone();
            let save = move || {
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let trimmed = entry.text().trim().to_owned();
                let normalized = if trimmed.is_empty() {
                    String::new()
                } else {
                    match super::model::validate_loopback_http_base_url(&trimmed) {
                        Ok(url) => url,
                        Err(message) => {
                            page_x.show_form_status_error(&message);
                            return;
                        }
                    }
                };
                if crate::current_config().pet.magpie_url == normalized {
                    return;
                }
                if let Err(detail) =
                    crate::update_config(|config| config.pet.magpie_url = normalized.clone())
                {
                    entry.set_text(&crate::current_config().pet.magpie_url);
                    page_x.show_form_status_error(&detail);
                }
            };
            connect_entry_save(&self.balance_url, save.clone());
            let focus = gtk4::EventControllerFocus::new();
            focus.connect_leave(move |_| save());
            self.balance_url.add_controller(focus);
        }
        for (button, source) in [
            (&self.quota_source_magpie, "magpie"),
            (&self.quota_source_usagebar, "usagebar"),
        ] {
            let page = weak.clone();
            let source = source.to_owned();
            button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.select_quota_source(&source);
                }
            });
        }
        {
            let page = weak.clone();
            self.quota_refresh_button.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.start_quota_discovery();
                }
            });
        }
        {
            let page = weak.clone();
            let spin = self.quota_threshold_spin.clone();
            self.quota_threshold_add.connect_clicked(move |_| {
                if let Some(page_x) = page.upgrade() {
                    page_x.add_threshold(spin.value().round() as u8);
                }
            });
        }
        for (switch, field) in [
            (&self.quota_any_empty_switch, AlertField::AnyEmpty),
            (&self.quota_all_empty_switch, AlertField::AllEmpty),
            (&self.quota_full_switch, AlertField::Full),
        ] {
            let page = weak.clone();
            let updating = Rc::clone(&self.updating);
            switch.connect_active_notify(move |switch| {
                if updating.get() {
                    return;
                }
                let Some(page_x) = page.upgrade() else {
                    return;
                };
                let active = switch.is_active();
                let result =
                    crate::update_config(|config| field.set(&mut config.pet.quota, active));
                page_x.refresh_quota_controls(&crate::current_config());
                if let Err(detail) = result {
                    page_x.show_form_status_error(&detail);
                }
            });
        }
    }

    /// 页面显示或配置变更后的整体刷新。
    pub fn refresh(self: &Rc<Self>) {
        let config = crate::current_config();
        let pet_mode = config.pet.resolved_mode() == crate::config::CompanionMode::Pet;
        self.mode_note.set_visible(!pet_mode);
        self.refresh_balance_controls(&config);
        self.refresh_quota_controls(&config);
    }

    fn refresh_balance_controls(&self, config: &crate::config::Config) {
        self.updating.set(true);
        self.balance_switch.set_active(config.pet.balance_enabled);
        if self.balance_url.text() != config.pet.magpie_url {
            self.balance_url.set_text(&config.pet.magpie_url);
        }
        self.updating.set(false);
    }

    /// 额度设置的整块刷新：来源、三个提醒开关、概览，再按当前配置重建各选项列表。
    fn refresh_quota_controls(self: &Rc<Self>, config: &crate::config::Config) {
        self.updating.set(true);
        let quota = &config.pet.quota;
        if quota.source == "usagebar" {
            self.quota_source_usagebar.add_css_class("is-active");
            self.quota_source_magpie.remove_css_class("is-active");
        } else {
            self.quota_source_magpie.add_css_class("is-active");
            self.quota_source_usagebar.remove_css_class("is-active");
        }
        self.quota_any_empty_switch.set_active(quota.any_empty);
        self.quota_all_empty_switch.set_active(quota.all_empty);
        self.quota_full_switch.set_active(quota.full);
        self.updating.set(false);
        self.refresh_hero(config);
        self.refresh_display_choices(config);
        self.refresh_watch_choices(config);
        self.refresh_threshold_choices(config);
    }

    /// 概览卡：按当前显示目标（空 = 全局最低）取一条读数，画进度条与阈值刻度。
    fn refresh_hero(&self, config: &crate::config::Config) {
        let thresholds = normalize_thresholds(config.pet.quota.thresholds.iter().copied());
        *self.hero_marks.borrow_mut() = thresholds.clone();
        let rows = self.quota_rows.borrow().clone();
        let reading = rows
            .as_ref()
            .and_then(|rows| quota::select(rows, &config.pet.quota.display))
            .cloned();
        match reading {
            Some(reading) => {
                let remaining = reading.remaining.clamp(0.0, 100.0);
                self.hero_fill.remove_css_class("is-warning");
                self.hero_fill.remove_css_class("is-empty");
                if remaining <= 0.0 {
                    self.hero_fill.add_css_class("is-empty");
                } else if thresholds
                    .iter()
                    .any(|threshold| remaining <= f64::from(*threshold))
                {
                    self.hero_fill.add_css_class("is-warning");
                }
                self.hero_percent.set(remaining);
                let percent = (remaining.round() as i64).to_string();
                self.hero_value.set_label(&i18n::t_args(
                    "wt.settings.quota_hero_percent",
                    &[("percent", &percent)],
                ));
                self.hero_target.set_label(&hero_target_text(&reading));
                self.hero_body.set_visible(true);
                self.hero_empty.set_visible(false);
            }
            None => {
                self.hero_fill.remove_css_class("is-warning");
                self.hero_fill.remove_css_class("is-empty");
                self.hero_percent.set(0.0);
                self.hero_body.set_visible(false);
                self.hero_empty.set_visible(true);
            }
        }
        if thresholds.is_empty() {
            self.hero_legend
                .set_label(&i18n::t("wt.settings.quota_hero_marks_off"));
        } else {
            let marks = thresholds
                .iter()
                .map(|value| {
                    let percent = value.to_string();
                    i18n::t_args("wt.settings.quota_threshold_chip", &[("percent", &percent)])
                })
                .collect::<Vec<_>>()
                .join(" · ");
            self.hero_legend.set_label(&i18n::t_args(
                "wt.settings.quota_hero_marks",
                &[("marks", &marks)],
            ));
        }
        self.hero_fill.queue_draw();
        self.hero_ticks.queue_draw();
    }

    /// 发现结果 → `(稳定标识, 可读标签)`；已保存但当前未发现的键追加在后面，断开时不丢已选目标。
    fn quota_choices(&self, quota: &QuotaSettings) -> Vec<(String, String)> {
        let rows = self.quota_rows.borrow().clone();
        let mut choices = match rows {
            Some(rows) => quota::options(&rows),
            None => Vec::new(),
        };
        for key in quota.watch.iter().chain(std::iter::once(&quota.display)) {
            if key.is_empty() || key == FOLLOW_DISPLAY_KEY {
                continue;
            }
            if !choices.iter().any(|(id, _)| id == key) {
                choices.push((key.clone(), key.clone()));
            }
        }
        choices
    }

    fn refresh_display_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let quota = &config.pet.quota;
        let choices = self.quota_choices(quota);
        clear_flow(&self.quota_display_flow);
        {
            let page = Rc::downgrade(self);
            let button = selectable_chip(
                &i18n::t("wt.settings.quota_display_lowest"),
                quota.display.is_empty(),
            );
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_display(String::new());
                }
            });
            self.quota_display_flow.insert(&button, -1);
        }
        for (key, label) in choices {
            let page = Rc::downgrade(self);
            let button = selectable_chip(&label, quota.display == key);
            let click_key = key.clone();
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_display(click_key.clone());
                }
            });
            self.quota_display_flow.insert(&button, -1);
        }
    }

    fn refresh_watch_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let quota = &config.pet.quota;
        let mode = watch_mode(&quota.watch);
        let choices = self.quota_choices(quota);
        clear_flow(&self.quota_watch_mode);
        for (candidate, label) in [
            (WatchMode::All, i18n::t("wt.settings.quota_watch_all")),
            (
                WatchMode::FollowDisplay,
                i18n::t("wt.settings.quota_watch_follow"),
            ),
        ] {
            let page = Rc::downgrade(self);
            let button = selectable_chip(&label, mode == candidate);
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_watch(candidate.watch_keys());
                }
            });
            self.quota_watch_mode.insert(&button, -1);
        }
        clear_flow(&self.quota_watch_flow);
        for (key, label) in choices {
            let page = Rc::downgrade(self);
            let selected = mode == WatchMode::Custom && quota.watch.iter().any(|item| item == &key);
            let button = selectable_chip(&label, selected);
            let click_key = key.clone();
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.toggle_watch_key(&click_key);
                }
            });
            self.quota_watch_flow.insert(&button, -1);
        }
    }

    fn refresh_threshold_choices(self: &Rc<Self>, config: &crate::config::Config) {
        let thresholds = &config.pet.quota.thresholds;
        clear_flow(&self.quota_threshold_flow);
        for &value in normalize_thresholds(thresholds.iter().copied()).iter() {
            let page = Rc::downgrade(self);
            let percent = value.to_string();
            let label = i18n::t_args("wt.settings.quota_threshold_chip", &[("percent", &percent)]);
            let button = removable_chip(
                &label,
                &i18n::t_args(
                    "wt.settings.quota_threshold_remove",
                    &[("percent", &percent)],
                ),
            );
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.remove_threshold(value);
                }
            });
            self.quota_threshold_flow.insert(&button, -1);
        }
        if thresholds.is_empty() {
            self.quota_threshold_status
                .set_label(&i18n::t("wt.settings.quota_threshold_off"));
            self.quota_threshold_status.set_visible(true);
        } else {
            self.quota_threshold_status.set_label("");
            self.quota_threshold_status.set_visible(false);
        }
    }

    fn select_quota_source(self: &Rc<Self>, source: &str) {
        if crate::current_config().pet.quota.source == source {
            return;
        }
        let source = source.to_owned();
        // 主动换源时不沿用另一种来源的标识；同一来源暂时离线则保留原选择。
        let result = crate::update_config(|config| {
            let quota = &mut config.pet.quota;
            quota.source.clone_from(&source);
            quota.display.clear();
            if quota.watch != [FOLLOW_DISPLAY_KEY] {
                quota.watch.clear();
            }
        });
        *self.quota_rows.borrow_mut() = None;
        self.refresh_quota_controls(&crate::current_config());
        match result {
            Ok(_) => self.show_quota_status(&i18n::t("wt.settings.quota_need_refresh"), false),
            Err(detail) => self.show_form_status_error(&detail),
        }
    }

    fn select_display(self: &Rc<Self>, key: String) {
        if crate::current_config().pet.quota.display == key {
            return;
        }
        let result = crate::update_config(|config| config.pet.quota.display = key.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn select_watch(self: &Rc<Self>, watch: Vec<String>) {
        if crate::current_config().pet.quota.watch == watch {
            return;
        }
        let result = crate::update_config(|config| config.pet.quota.watch = watch.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn toggle_watch_key(self: &Rc<Self>, key: &str) {
        let watch = crate::current_config().pet.quota.watch.clone();
        self.select_watch(with_watch_key_toggled(&watch, key));
    }

    fn add_threshold(self: &Rc<Self>, value: u8) {
        let mut thresholds = crate::current_config().pet.quota.thresholds.clone();
        if thresholds.contains(&value) {
            return;
        }
        thresholds.push(value);
        let thresholds = normalize_thresholds(thresholds.into_iter());
        let result =
            crate::update_config(|config| config.pet.quota.thresholds = thresholds.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn remove_threshold(self: &Rc<Self>, value: u8) {
        let thresholds: Vec<u8> = crate::current_config()
            .pet
            .quota
            .thresholds
            .iter()
            .copied()
            .filter(|item| *item != value)
            .collect();
        let thresholds = normalize_thresholds(thresholds.into_iter());
        let result =
            crate::update_config(|config| config.pet.quota.thresholds = thresholds.clone());
        self.refresh_quota_controls(&crate::current_config());
        if let Err(detail) = result {
            self.show_form_status_error(&detail);
        }
    }

    fn show_form_status_error(&self, detail: &str) {
        let section = i18n::t("wt.settings.quota_title");
        self.show_quota_status(&save_error_line(&section, detail), true);
    }

    fn show_quota_status(&self, text: &str, is_error: bool) {
        self.quota_status.remove_css_class("dsh-settings-muted");
        self.quota_status.remove_css_class("dsh-settings-error");
        if is_error {
            self.quota_status.add_css_class("dsh-settings-error");
        } else {
            self.quota_status.add_css_class("dsh-settings-muted");
        }
        self.quota_status.set_label(text);
        self.quota_status.set_visible(!text.is_empty());
    }

    /// 按需后台发现套餐与窗口：结果只在主线程落地，失败时保留上一次列表与已选目标。
    fn start_quota_discovery(self: &Rc<Self>) {
        if self.quota_fetching.replace(true) {
            return;
        }
        let config = crate::current_config();
        let source = config.pet.quota.source.clone();
        let magpie_url = crate::pet::balance::resolved_magpie_url(&config.pet.magpie_url);
        self.quota_refresh_button.set_sensitive(false);
        self.quota_source_magpie.set_sensitive(false);
        self.quota_source_usagebar.set_sensitive(false);
        self.balance_url.set_sensitive(false);
        self.quota_spinner.set_visible(true);
        self.quota_spinner.start();
        self.show_quota_status(&i18n::t("wt.settings.quota_refreshing"), false);

        let (sender, receiver) = async_channel::bounded::<Option<Vec<quota::Reading>>>(1);
        let spawned = std::thread::Builder::new()
            .name("quota-discover".to_owned())
            .spawn(move || {
                let rows = quota::fetch(source.as_str(), magpie_url.as_str());
                let _ = sender.send_blocking(rows);
            });
        if let Err(error) = spawned {
            log::warn!("cannot spawn quota discovery: {error}");
            self.finish_quota_discovery(Err(()));
            return;
        }
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let outcome = match receiver.recv().await {
                Ok(rows) => Ok(rows),
                Err(_) => Err(()),
            };
            if let Some(page) = weak.upgrade() {
                page.finish_quota_discovery(outcome);
            }
        });
    }

    fn finish_quota_discovery(self: &Rc<Self>, outcome: Result<Option<Vec<quota::Reading>>, ()>) {
        self.quota_fetching.set(false);
        self.quota_spinner.stop();
        self.quota_spinner.set_visible(false);
        self.quota_refresh_button.set_sensitive(true);
        self.quota_source_magpie.set_sensitive(true);
        self.quota_source_usagebar.set_sensitive(true);
        self.balance_url.set_sensitive(true);
        match outcome {
            Ok(Some(rows)) if !rows.is_empty() => {
                let plans = rows
                    .iter()
                    .map(|row| row.plan_id.as_str())
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                let windows = rows.len();
                *self.quota_rows.borrow_mut() = Some(Rc::new(rows));
                let text = i18n::t_args(
                    "wt.settings.quota_found",
                    &[
                        ("plans", &plans.to_string()),
                        ("windows", &windows.to_string()),
                    ],
                );
                self.show_quota_status(&text, false);
            }
            Ok(_) => {
                self.show_quota_status(&i18n::t("wt.settings.quota_failed"), true);
            }
            Err(()) => {
                let text = i18n::t_args(
                    "wt.settings.quota_failed_reason",
                    &[("reason", &i18n::t("wt.settings.quota_worker_lost"))],
                );
                self.show_quota_status(&text, true);
            }
        }
        self.refresh_quota_controls(&crate::current_config());
    }
}

/// 进度条：底层 `.dsh-quota-track` 铺轨道，填充与刻度各用一块 DrawingArea 按当前文字色绘制。
fn quota_bar(
    percent: Rc<Cell<f64>>,
    marks: Rc<RefCell<Vec<u8>>>,
) -> (gtk4::Overlay, gtk4::DrawingArea, gtk4::DrawingArea) {
    let bar = gtk4::Overlay::new();
    bar.set_valign(gtk4::Align::Center);
    let track = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    track.add_css_class("dsh-quota-track");
    track.set_size_request(-1, BAR_HEIGHT);
    bar.set_child(Some(&track));

    let fill = gtk4::DrawingArea::new();
    fill.add_css_class("dsh-quota-fill");
    fill.set_hexpand(true);
    fill.set_content_height(BAR_HEIGHT);
    fill.set_can_target(false);
    fill.set_draw_func(move |area, cr, width, height| {
        let ratio = percent.get().clamp(0.0, 100.0) / 100.0;
        if ratio <= 0.0 {
            return;
        }
        apply_text_color(area, cr);
        let width = f64::from(width);
        let height = f64::from(height);
        let radius = height * 0.5;
        // 剩余极低时也保留一个可见的圆角端点。
        let filled = (width * ratio).max(radius * 2.0).min(width);
        bar_path(cr, filled, height, radius);
        let _ = cr.fill();
    });

    let ticks = gtk4::DrawingArea::new();
    ticks.add_css_class("dsh-quota-marks");
    ticks.set_hexpand(true);
    ticks.set_content_height(BAR_HEIGHT);
    ticks.set_can_target(false);
    ticks.set_draw_func(move |area, cr, width, height| {
        let values = marks.borrow();
        if values.is_empty() {
            return;
        }
        apply_text_color(area, cr);
        cr.set_line_width(TICK_WIDTH);
        let width = f64::from(width);
        let height = f64::from(height);
        for &value in values.iter() {
            // 阈值排在剩余百分比线上：填充边缘越过刻度即代表向下穿越。
            let x = width * f64::from(value.clamp(1, 99)) / 100.0;
            cr.move_to(x, 0.0);
            cr.line_to(x, height);
            let _ = cr.stroke();
        }
    });

    bar.add_overlay(&fill);
    bar.add_overlay(&ticks);
    (bar, fill, ticks)
}

/// 取控件当前 CSS `color`（主题令牌 `accent` / `ink_secondary`）作为绘制色。
fn apply_text_color(area: &gtk4::DrawingArea, cr: &Context) {
    let color = area.color();
    cr.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        f64::from(color.alpha()),
    );
}

/// 圆角胶囊路径：左右两端各一个半圆，宽度不足时自动收成圆点。
fn bar_path(cr: &Context, width: f64, height: f64, radius: f64) {
    let r = radius.min(width * 0.5).min(height * 0.5);
    cr.new_sub_path();
    cr.arc(width - r, r, r, -FRAC_PI_2, 0.0);
    cr.arc(width - r, height - r, r, 0.0, FRAC_PI_2);
    cr.arc(r, height - r, r, FRAC_PI_2, PI);
    cr.arc(r, r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// 概览主标签：`来源 · 套餐 · 窗口`，空字段直接跳过，不留多余分隔符。
fn hero_target_text(reading: &quota::Reading) -> String {
    [
        reading.source.as_str(),
        reading.plan.as_str(),
        reading.window.as_str(),
    ]
    .iter()
    .map(|part| part.trim())
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// 配置里「跟随显示目标」使用的唯一哨兵值，必须单独出现。
const FOLLOW_DISPLAY_KEY: &str = "@display";

/// 提醒范围的三种取值形态：全部、跟随显示、自定义多选。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchMode {
    All,
    FollowDisplay,
    Custom,
}

impl WatchMode {
    fn watch_keys(self) -> Vec<String> {
        match self {
            Self::All | Self::Custom => Vec::new(),
            Self::FollowDisplay => vec![FOLLOW_DISPLAY_KEY.to_owned()],
        }
    }
}

/// 由已保存的提醒范围反推模式：空为全部，单个 `@display` 为跟随显示，其余为自定义多选。
fn watch_mode(watch: &[String]) -> WatchMode {
    if watch.is_empty() {
        WatchMode::All
    } else if watch.len() == 1 && watch[0] == FOLLOW_DISPLAY_KEY {
        WatchMode::FollowDisplay
    } else {
        WatchMode::Custom
    }
}

/// 自定义多选里切换一个目标；取消到空即回到「全部」，与配置「空 = 全部」的语义保持一致。
fn with_watch_key_toggled(watch: &[String], key: &str) -> Vec<String> {
    let mut next: Vec<String> = watch
        .iter()
        .filter(|item| item.as_str() != FOLLOW_DISPLAY_KEY)
        .cloned()
        .collect();
    match next.iter().position(|item| item == key) {
        Some(position) => {
            next.remove(position);
        }
        None => next.push(key.to_owned()),
    }
    next
}

/// 低额档位去重并按从高到低排列，界面上始终从最宽松的一档读起。
fn normalize_thresholds(values: impl Iterator<Item = u8>) -> Vec<u8> {
    let mut next: Vec<u8> = values.collect();
    next.sort_unstable_by(|left, right| right.cmp(left));
    next.dedup();
    next
}

/// 可移除的胶囊：文字 + 叉号，点一下即移除该项（用于低额档位）。
fn removable_chip(label: &str, accessible: &str) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.set_valign(gtk4::Align::Center);
    content.append(&gtk4::Label::new(Some(label)));
    content.append(&icons::widget(Icon::Close, 11));
    let button = gtk4::Button::new();
    button.add_css_class("dsh-chip-token");
    button.set_child(Some(&content));
    button.update_property(&[gtk4::accessible::Property::Label(accessible)]);
    button
}

/// 三个可独立开关的提醒触发条件。
#[derive(Clone, Copy)]
enum AlertField {
    AnyEmpty,
    AllEmpty,
    Full,
}

impl AlertField {
    fn set(self, quota: &mut QuotaSettings, active: bool) {
        match self {
            Self::AnyEmpty => quota.any_empty = active,
            Self::AllEmpty => quota.all_empty = active,
            Self::Full => quota.full = active,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_thresholds, watch_mode, with_watch_key_toggled, WatchMode};
    use crate::pet::quota;
    use gtk4::prelude::*;

    fn flow_len(flow: &gtk4::FlowBox) -> usize {
        let mut count = 0;
        let mut child = flow.first_child();
        while let Some(current) = child {
            count += 1;
            child = current.next_sibling();
        }
        count
    }

    fn reading(plan_id: &str, window_id: &str, remaining: f64) -> quota::Reading {
        quota::Reading {
            plan_id: plan_id.to_owned(),
            window_id: window_id.to_owned(),
            plan: plan_id.to_owned(),
            window: window_id.to_owned(),
            remaining,
            source: "magpie".to_owned(),
            resets_at: String::new(),
            stale: false,
        }
    }

    #[test]
    fn watch_mode_derives_all_follow_and_custom_from_saved_keys() {
        assert_eq!(watch_mode(&[]), WatchMode::All);
        assert_eq!(
            watch_mode(&["@display".to_owned()]),
            WatchMode::FollowDisplay
        );
        assert_eq!(
            watch_mode(&["a".to_owned(), "b".to_owned()]),
            WatchMode::Custom
        );
        assert!(WatchMode::All.watch_keys().is_empty());
        assert_eq!(
            WatchMode::FollowDisplay.watch_keys(),
            vec!["@display".to_owned()]
        );
    }

    #[test]
    fn toggling_watch_keys_adds_removes_and_leaves_follow_display() {
        let one = with_watch_key_toggled(&[], "a");
        assert_eq!(one, vec!["a".to_owned()]);
        let two = with_watch_key_toggled(&one, "b");
        assert_eq!(two, vec!["a".to_owned(), "b".to_owned()]);
        let back = with_watch_key_toggled(&two, "a");
        assert_eq!(back, vec!["b".to_owned()]);
        // 从「跟随显示」点选具体目标即转入自定义，且不再保留 @display。
        let from_follow = with_watch_key_toggled(&["@display".to_owned()], "a");
        assert_eq!(from_follow, vec!["a".to_owned()]);
        // 取消最后一个目标后回到「全部」，与配置里「空 = 全部」一致。
        assert!(with_watch_key_toggled(&back, "b").is_empty());
    }

    #[test]
    fn thresholds_are_deduped_from_the_loosest_to_the_tightest() {
        assert_eq!(normalize_thresholds([5u8, 20].into_iter()), vec![20, 5]);
        assert_eq!(
            normalize_thresholds([5u8, 5, 99, 1, 20].into_iter()),
            vec![99, 20, 5, 1]
        );
        assert!(normalize_thresholds(std::iter::empty()).is_empty());
    }

    #[test]
    fn quota_hero_fill_signals_low_and_empty_readings() {
        use std::rc::Rc;

        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = super::QuotaPage::new();
            let config = crate::current_config();
            *page.quota_rows.borrow_mut() = Some(Rc::new(vec![reading("demo", "weekly", 9.0)]));
            page.refresh_hero(&config);
            assert!(page.hero_fill.has_css_class("is-warning"));
            assert!(!page.hero_fill.has_css_class("is-empty"));

            *page.quota_rows.borrow_mut() = Some(Rc::new(vec![reading("demo", "weekly", 0.0)]));
            page.refresh_hero(&config);
            assert!(page.hero_fill.has_css_class("is-empty"));
            assert!(!page.hero_fill.has_css_class("is-warning"));
        });
    }

    /// 设置回读：页面按当前配置点亮来源、开关、阈值，不依赖任何手填标识。
    #[test]
    fn quota_controls_read_back_the_saved_settings() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = super::QuotaPage::new();
            let config = crate::current_config();
            assert_eq!(
                page.quota_source_magpie.has_css_class("is-active"),
                config.pet.quota.source == "magpie"
            );
            assert_eq!(
                page.quota_source_usagebar.has_css_class("is-active"),
                config.pet.quota.source == "usagebar"
            );
            assert_eq!(
                page.quota_any_empty_switch.is_active(),
                config.pet.quota.any_empty
            );
            assert_eq!(
                page.quota_all_empty_switch.is_active(),
                config.pet.quota.all_empty
            );
            assert_eq!(page.quota_full_switch.is_active(), config.pet.quota.full);
            assert_eq!(
                flow_len(&page.quota_threshold_flow),
                config.pet.quota.thresholds.len()
            );
            // 显示目标至少给出「最低剩余」这一项，不需要用户输入任何标识。
            assert!(flow_len(&page.quota_display_flow) >= 1);
            // 提醒范围固定给出「全部」与「跟随显示」两种模式。
            assert_eq!(flow_len(&page.quota_watch_mode), 2);
            // 还没有发现结果时概览给出占位提示，不显示进度条。
            assert!(page.hero_empty.is_visible());
            assert!(!page.hero_body.is_visible());
        });
    }

    /// 概览卡：发现结果落地后按显示目标给出百分比，并把阈值交给刻度绘制。
    #[test]
    fn hero_shows_the_selected_reading_and_its_thresholds() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = super::QuotaPage::new();
            let rows = vec![reading("alpha", "week", 62.0), reading("beta", "5h", 12.0)];
            *page.quota_rows.borrow_mut() = Some(std::rc::Rc::new(rows));
            let config = crate::current_config();
            page.refresh_quota_controls(&config);
            let rows = page.quota_rows.borrow().clone().expect("rows are cached");
            match quota::select(&rows, &config.pet.quota.display) {
                Some(reading) => {
                    assert!(page.hero_body.is_visible());
                    assert!(!page.hero_empty.is_visible());
                    assert_eq!(page.hero_percent.get(), reading.remaining);
                }
                None => {
                    // 配置里存着当前读数没有的目标时，概览退回占位提示而不是乱猜一条。
                    assert!(page.hero_empty.is_visible());
                    assert!(!page.hero_body.is_visible());
                }
            }
            assert_eq!(
                *page.hero_marks.borrow(),
                super::normalize_thresholds(config.pet.quota.thresholds.iter().copied())
            );
        });
    }
}

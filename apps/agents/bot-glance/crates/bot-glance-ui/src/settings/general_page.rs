//! 设置页 4：「通用」—— 即时生效语言切换、启动行为、路径目录、诊断信息复制与关于。
//!
//! 去掉了只有唯一选项 `dsh-glance` 的无意义下拉框；切换语言立即刷新界面无需重启。

use super::{
    load_current_config, page_header, save_config_update, section_card, setting_row, wrap_scroll,
};
use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::i18n;
use bot_glance_shared::config;
use bot_glance_shared::logging;
use bot_glance_shared::pet::menu;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, Separator, Switch};
use std::rc::Rc;

pub fn build(client: &UiClient, on_language_changed: Rc<dyn Fn()>) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(
        &i18n::t("wt.settings.nav_general_short"),
        &i18n::t("wt.settings.general_description"),
    ));

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-ok");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_visible(false);
    page.append(&feedback);

    let cfg = load_current_config();

    // 卡片 1：语言与启动偏好
    let prefs_card = section_card(&i18n::t("wt.settings.language_title"), None);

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
                let config_path = config::config_path().unwrap_or_default();
                let env_lookup = |k: &str| std::env::var(k).ok();
                i18n::set_active(i18n::resolve_process_locale(&env_lookup, &config_path));
                on_lang();
            }
        });
        lang_seg.append(&btn);
    }
    prefs_card.append(&setting_row(
        &i18n::t("wt.settings.language_title"),
        Some(&i18n::t("wt.settings.language_live_note")),
        &lang_seg,
    ));

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    prefs_card.append(&sep);

    // 启动时打开 DSH 前端（不再展示只有 1 个选项的废下拉框）
    let startup_sw = Switch::new();
    startup_sw.add_css_class("bg-switch");
    startup_sw.set_active(cfg.dsh.open_on_startup);
    startup_sw.connect_state_set({
        let client = client.clone();
        move |_, active| {
            let _ = save_config_update(&client, |c| c.dsh.open_on_startup = active);
            glib::Propagation::Proceed
        }
    });
    prefs_card.append(&setting_row(
        &i18n::t("wt.settings.dsh_open_on_startup"),
        None,
        &startup_sw,
    ));
    page.append(&prefs_card);

    // 卡片 2：路径、诊断与关于
    let about_card = section_card(&i18n::t("wt.settings.about_title"), None);

    let cfg_path_str = config::config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| i18n::t("wt.settings.path_unavailable"));
    let log_dir_str = logging::state_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| i18n::t("wt.settings.path_unavailable"));

    let cfg_lbl = Label::new(Some(&cfg_path_str));
    cfg_lbl.add_css_class("bg-mono");
    cfg_lbl.add_css_class("bg-secondary");
    cfg_lbl.set_selectable(true);
    cfg_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    about_card.append(&setting_row(
        &i18n::t("wt.settings.config_path_label"),
        None,
        &cfg_lbl,
    ));

    let log_lbl = Label::new(Some(&log_dir_str));
    log_lbl.add_css_class("bg-mono");
    log_lbl.add_css_class("bg-secondary");
    log_lbl.set_selectable(true);
    log_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    about_card.append(&setting_row(
        &i18n::t("wt.settings.logs_path_label"),
        None,
        &log_lbl,
    ));

    let sep2 = Separator::new(Orientation::Horizontal);
    sep2.add_css_class("bg-divider");
    about_card.append(&sep2);

    let tagline = i18n::t("wt.settings.about_tagline");
    let about_line = Label::new(Some(&i18n::t_args(
        "wt.settings.about_version_line",
        &[
            ("version", env!("CARGO_PKG_VERSION")),
            ("tagline", &tagline),
        ],
    )));
    about_line.add_css_class("bg-body");
    about_line.set_halign(Align::Start);
    about_card.append(&about_line);

    let attr_line = Label::new(Some(&menu::about_text()));
    attr_line.add_css_class("bg-secondary");
    attr_line.set_halign(Align::Start);
    attr_line.set_wrap(true);
    attr_line.set_xalign(0.0);
    about_card.append(&attr_line);

    let actions = GtkBox::new(Orientation::Horizontal, 8);
    actions.set_margin_top(4);
    let copy_diag = icons::pill_button(
        Icon::Copy,
        &i18n::t("wt.settings.copy_diagnostics"),
        "bg-btn-secondary",
    );
    copy_diag.connect_clicked({
        let client = client.clone();
        let fb = feedback.clone();
        let cfg_path_str = cfg_path_str.clone();
        let log_dir_str = log_dir_str.clone();
        move |_| {
            let st = client.state();
            let report = format!(
                "BOT Glance v{}\nconfig: {}\nlogs: {}\n{}",
                env!("CARGO_PKG_VERSION"),
                cfg_path_str,
                log_dir_str,
                st.status_summary
            );
            if let Some(display) = gdk::Display::default() {
                display.clipboard().set_text(&report);
                fb.set_label(&i18n::t("wt.settings.diagnostics_copied"));
                fb.set_visible(true);
            }
        }
    });
    actions.append(&copy_diag);
    about_card.append(&actions);

    page.append(&about_card);

    wrap_scroll(&page)
}

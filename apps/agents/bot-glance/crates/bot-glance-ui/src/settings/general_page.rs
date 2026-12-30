//! 设置页 4：「通用」—— 即时生效语言切换、DSH 前端与启动行为、路径目录、诊断信息复制与关于。

use super::SettingsEditor;
use super::{page_header, save_config_update, section_card, setting_row, wrap_scroll};
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_shared::config;
use bot_glance_shared::dsh_frontend;
use bot_glance_shared::logging;
use bot_glance_shared::pet::menu;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, Separator, Switch};
use std::rc::Rc;

pub(super) fn build(client: &SettingsEditor, on_language_changed: Rc<dyn Fn()>) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_general_short")));

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-ok");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_visible(false);
    page.append(&feedback);

    let cfg = client.config();

    // 卡片 1：语言与启动偏好（去掉与首行重名的卡片标题）
    let prefs_card = section_card("");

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
                crate::refresh_locale();
                on_lang();
            }
        });
        lang_seg.append(&btn);
    }
    prefs_card.append(&setting_row(
        &i18n::t("wt.settings.language_title"),
        &lang_seg,
    ));

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    prefs_card.append(&sep);

    let frontend_seg = GtkBox::new(Orientation::Horizontal, 2);
    frontend_seg.add_css_class("bg-segmented");
    let desktop = gtk4::ToggleButton::with_label(&i18n::t("wt.settings.dsh_frontend_desktop"));
    let glance = gtk4::ToggleButton::with_label(&i18n::t("wt.settings.dsh_frontend_glance"));
    glance.set_group(Some(&desktop));
    for (id, button) in [
        (dsh_frontend::DESKTOP, desktop),
        (dsh_frontend::GLANCE, glance),
    ] {
        if cfg.dsh.frontend == id {
            button.set_active(true);
            button.add_css_class("is-active");
        }
        let client = client.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                button.remove_css_class("is-active");
            } else if save_config_update(&client, |c| c.dsh.frontend = id.to_owned()).is_ok() {
                button.add_css_class("is-active");
            }
        });
        frontend_seg.append(&button);
    }
    prefs_card.append(&setting_row(
        &i18n::t("wt.settings.dsh_frontend_title"),
        &frontend_seg,
    ));
    let help = Label::new(Some(&i18n::t("wt.settings.dsh_frontend_help")));
    help.add_css_class("bg-secondary");
    help.set_wrap(true);
    help.set_xalign(0.0);
    prefs_card.append(&help);

    // 启动时打开 DSH 前端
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
    prefs_card.append(&setting_row(
        &i18n::t("wt.settings.dsh_open_on_startup"),
        &startup_sw,
    ));
    page.append(&prefs_card);

    // 卡片 2：路径、诊断与关于
    let about_card = section_card(&i18n::t("wt.settings.about_title"));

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
        &cfg_lbl,
    ));

    let log_lbl = Label::new(Some(&log_dir_str));
    log_lbl.add_css_class("bg-mono");
    log_lbl.add_css_class("bg-secondary");
    log_lbl.set_selectable(true);
    log_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    about_card.append(&setting_row(
        &i18n::t("wt.settings.logs_path_label"),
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
            let st = client.ipc.state();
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

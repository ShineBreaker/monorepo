//! 设置页 5：「通用」—— 实时语言切换、均衡双选 DSH 前端卡片、一键打开/复制配置与日志目录及关于。

use super::widgets::open_in_file_manager;
use super::{
    page_header, save_config_update, section_card, setting_row, wrap_scroll, SettingsEditor,
};
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_shared::config;
use bot_glance_shared::dsh_frontend;
use bot_glance_shared::logging;
use bot_glance_shared::pet::menu;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, Separator, Switch};
use std::path::PathBuf;
use std::rc::Rc;

fn path_row(title: &str, path: Option<PathBuf>, open_tooltip: &str, feedback: &Label) -> GtkBox {
    let right = GtkBox::new(Orientation::Horizontal, 6);
    right.set_valign(Align::Center);
    let display = path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| i18n::t("wt.settings.path_unavailable"));
    let lbl = Label::new(Some(&display));
    lbl.add_css_class("bg-mono");
    lbl.add_css_class("bg-secondary");
    lbl.set_selectable(true);
    lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    lbl.set_max_width_chars(34);
    right.append(&lbl);

    if let Some(target_path) = path {
        let open_btn = icons::icon_button(Icon::Folder, 14, open_tooltip, "bg-btn-ghost");
        open_btn.add_css_class("bg-btn-icon");
        let p_open = target_path.clone();
        open_btn.connect_clicked(move |_| open_in_file_manager(&p_open));

        let copy_btn =
            icons::icon_button(Icon::Copy, 14, &i18n::t("wt.bigbang.copy"), "bg-btn-ghost");
        copy_btn.add_css_class("bg-btn-icon");
        let fb = feedback.clone();
        copy_btn.connect_clicked(move |_| {
            if let Some(dpy) = gdk::Display::default() {
                dpy.clipboard().set_text(&display);
                fb.set_label(&i18n::t("wt.settings.path_copied"));
                fb.set_visible(true);
            }
        });
        right.append(&open_btn);
        right.append(&copy_btn);
    }

    setting_row(title, &right)
}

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

    // 卡片 1：语言与 DSH 前端偏好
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

    // DSH 前端：均衡双选卡片（替代不对称大按钮与长段说明文字）
    let fe_title = Label::new(Some(&i18n::t("wt.settings.dsh_frontend_title")));
    fe_title.add_css_class("bg-body");
    fe_title.set_halign(Align::Start);
    prefs_card.append(&fe_title);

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
    prefs_card.append(&fe_row);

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

    let cfg_path = config::config_path().ok();
    let log_dir = logging::state_dir();
    let cfg_path_str = cfg_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| i18n::t("wt.settings.path_unavailable"));
    let log_dir_str = log_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| i18n::t("wt.settings.path_unavailable"));

    about_card.append(&path_row(
        &i18n::t("wt.settings.config_path_label"),
        cfg_path,
        &i18n::t("wt.settings.open_config_dir"),
        &feedback,
    ));
    about_card.append(&path_row(
        &i18n::t("wt.settings.logs_path_label"),
        log_dir,
        &i18n::t("wt.settings.open_logs"),
        &feedback,
    ));

    let sep2 = Separator::new(Orientation::Horizontal);
    sep2.add_css_class("bg-divider");
    about_card.append(&sep2);

    let about_footer = GtkBox::new(Orientation::Horizontal, 12);
    about_footer.set_valign(Align::Center);
    let about_txt = GtkBox::new(Orientation::Vertical, 4);
    about_txt.set_hexpand(true);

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
    about_txt.append(&about_line);

    let attr_line = Label::new(Some(&menu::about_text()));
    attr_line.add_css_class("bg-secondary");
    attr_line.set_halign(Align::Start);
    attr_line.set_wrap(true);
    attr_line.set_xalign(0.0);
    about_txt.append(&attr_line);
    about_footer.append(&about_txt);

    let copy_diag = icons::pill_button(
        Icon::Copy,
        &i18n::t("wt.settings.copy_diagnostics"),
        "bg-btn-secondary",
    );
    copy_diag.set_valign(Align::Center);
    copy_diag.connect_clicked({
        let client = client.clone();
        let fb = feedback.clone();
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
    about_footer.append(&copy_diag);
    about_card.append(&about_footer);

    page.append(&about_card);

    wrap_scroll(&page)
}

//! 设置页 5：「关于」—— 品牌与版本、推荐项目、配置/日志路径与诊断。

use super::widgets::open_in_file_manager;
use super::{page_header, png_image, section_card, setting_row, wrap_scroll, SettingsEditor};
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_shared::config;
use bot_glance_shared::logging;
use bot_glance_shared::pet::menu;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, Separator};
use std::path::PathBuf;

const REPO_URL: &str = "https://github.com/ShineBreaker/monorepo";
const DSH_GLANCE_URL: &str =
    "https://github.com/ShineBreaker/monorepo/tree/main/apps/agents/dsh-glance";
const DSH_PET_URL: &str = "https://github.com/PC2005-cloud/dsh-pet";
const DSH_URL: &str = "https://github.com/deepseek-ai";

fn open_uri(uri: &str) {
    let _ = gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>);
}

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

fn recommended_item(name: &str, description: &str, url: &'static str, featured: bool) -> Button {
    let btn = Button::new();
    btn.add_css_class("bg-option-card");
    btn.set_hexpand(true);

    let row = GtkBox::new(Orientation::Horizontal, 12);
    row.set_valign(Align::Center);

    let txt = GtkBox::new(Orientation::Vertical, 2);
    txt.set_hexpand(true);
    let title_row = GtkBox::new(Orientation::Horizontal, 8);
    title_row.set_valign(Align::Center);
    let title = Label::new(Some(name));
    title.add_css_class("bg-heading");
    title.set_halign(Align::Start);
    title_row.append(&title);
    if featured {
        let badge = Label::new(Some(&i18n::t("wt.settings.about_featured")));
        badge.add_css_class("bg-featured-chip");
        title_row.append(&badge);
    }
    txt.append(&title_row);
    let desc = Label::new(Some(description));
    desc.add_css_class("bg-secondary");
    desc.set_halign(Align::Start);
    desc.set_wrap(true);
    desc.set_xalign(0.0);
    txt.append(&desc);
    row.append(&txt);
    row.append(&icons::widget(Icon::ChevronRight, 14));

    btn.set_child(Some(&row));
    btn.connect_clicked(move |_| open_uri(url));
    btn
}

pub(super) fn build(client: &SettingsEditor) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_about")));

    let feedback = Label::new(None);
    feedback.add_css_class("bg-banner-ok");
    feedback.set_halign(Align::Fill);
    feedback.set_xalign(0.0);
    feedback.set_visible(false);
    page.append(&feedback);

    // 卡片 1：品牌与版本
    let hero = section_card("");
    let hero_box = GtkBox::new(Orientation::Vertical, 6);
    hero_box.set_halign(Align::Center);
    hero_box.set_margin_top(6);
    hero_box.set_margin_bottom(6);

    let icon_badge = GtkBox::new(Orientation::Vertical, 0);
    icon_badge.add_css_class("bg-about-icon");
    icon_badge.set_halign(Align::Center);
    icon_badge.append(&png_image(super::APP_ICON_PNG, 56));
    hero_box.append(&icon_badge);

    let app_name = Label::new(Some(&i18n::t("wt.settings.nav_brand")));
    app_name.add_css_class("bg-title");
    app_name.set_halign(Align::Center);
    hero_box.append(&app_name);

    let version = Label::new(Some(&i18n::t_args(
        "wt.settings.brand_version",
        &[("version", env!("CARGO_PKG_VERSION"))],
    )));
    version.add_css_class("bg-secondary");
    version.set_halign(Align::Center);
    hero_box.append(&version);

    let tagline = Label::new(Some(&i18n::t("wt.settings.about_tagline")));
    tagline.add_css_class("bg-secondary");
    tagline.set_halign(Align::Center);
    hero_box.append(&tagline);

    let description = Label::new(Some(&i18n::t("wt.settings.general_description")));
    description.add_css_class("bg-body");
    description.set_halign(Align::Center);
    description.set_justify(gtk4::Justification::Center);
    description.set_wrap(true);
    description.set_max_width_chars(52);
    hero_box.append(&description);
    hero.append(&hero_box);
    page.append(&hero);

    // 卡片 2：推荐项目
    let rec_card = section_card(&i18n::t("wt.settings.about_recommended_title"));
    rec_card.append(&recommended_item(
        "dsh-glance",
        &i18n::t("wt.settings.about_rec_glance_desc"),
        DSH_GLANCE_URL,
        true,
    ));
    rec_card.append(&recommended_item(
        "DeepSeek Harness",
        &i18n::t("wt.settings.about_rec_dsh_desc"),
        DSH_URL,
        false,
    ));
    rec_card.append(&recommended_item(
        "dsh-pet",
        &i18n::t("wt.settings.about_rec_pet_desc"),
        DSH_PET_URL,
        false,
    ));
    page.append(&rec_card);

    // 卡片 3：路径与诊断
    let about_card = section_card(&i18n::t("wt.settings.about_paths_title"));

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
    let attr_line = Label::new(Some(&menu::about_text()));
    attr_line.add_css_class("bg-secondary");
    attr_line.set_hexpand(true);
    attr_line.set_halign(Align::Start);
    attr_line.set_wrap(true);
    attr_line.set_xalign(0.0);
    about_footer.append(&attr_line);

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

    // 打开仓库入口（hero 下方一行幽灵按钮，保持单一主焦点）
    let repo_row = GtkBox::new(Orientation::Horizontal, 8);
    repo_row.set_halign(Align::Center);
    let repo_btn = icons::pill_button(
        Icon::OpenWindow,
        &i18n::t("wt.settings.about_open_repo"),
        "bg-btn-ghost",
    );
    repo_btn.connect_clicked(|_| open_uri(REPO_URL));
    repo_row.append(&repo_btn);
    page.append(&repo_row);

    wrap_scroll(&page)
}

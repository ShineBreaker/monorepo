//! 设置页 3：「交互与台词」—— 桌面伴侣交互手感（滑块调参 + 位置重置）与可点击试看的台词包气泡。

use super::widgets::{image_preview_area, slider_row};
use super::{
    page_header, save_config_update, section_card, setting_row, wrap_scroll, SettingsEditor,
};
use crate::icons::{self, Icon};
use bot_glance_core::i18n;
use bot_glance_core::status::WorkState;
use bot_glance_shared::config::Config;
use bot_glance_shared::ipc::UiRequestKind;
use bot_glance_shared::pet::{catalog, lines};
use bot_glance_shared::work_phrases;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, FileDialog, FileFilter, Label, Orientation, ScrolledWindow,
    Separator, Window,
};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

const LINES_TEMPLATE_JSON: &str = r#"{
  "version": 1,
  "lines": {
    "work.thinking": ["让我想想怎么处理…"],
    "work.working": ["正在推进这一步，稍等一下~"],
    "work.waiting": ["这里等你确认一下~"],
    "work.success": ["搞定啦！"],
    "balance.low": ["{plan} 额度只剩 {remaining} 了，注意节奏哦"],
    "balance.empty": ["{plan} 的 {window} 额度已用完"]
  }
}
"#;

/// 读取用于试看气泡的台词候选：配置了有效外置台词 JSON 时优先抽取其中的句子，否则取内置多语言台词池。
fn sample_preview_lines(lines_file: &str) -> Vec<String> {
    let mut out = Vec::new();
    let trimmed = lines_file.trim();
    if !trimmed.is_empty() {
        let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|h| h.join(rest))
                .unwrap_or_else(|| std::path::PathBuf::from(trimmed))
        } else {
            std::path::PathBuf::from(trimmed)
        };
        if let Ok(raw) = std::fs::read_to_string(expanded) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(obj) = val.get("lines").and_then(serde_json::Value::as_object) {
                    for entry in obj.values() {
                        match entry {
                            serde_json::Value::String(s) if !s.trim().is_empty() => {
                                out.push(s.trim().to_owned());
                            }
                            serde_json::Value::Array(arr) => {
                                for item in arr {
                                    if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty())
                                    {
                                        out.push(s.trim().to_owned());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() {
        for state in [
            WorkState::Thinking,
            WorkState::Working,
            WorkState::Waiting,
            WorkState::Success,
        ] {
            for line in work_phrases::humanized_work_phrases(state) {
                if !out.iter().any(|existing| existing == &line) {
                    out.push(line);
                }
            }
        }
    }
    if out.is_empty() {
        out.push(i18n::t("wt.settings.lines_sample_text"));
    }
    out
}

fn active_pet_avatar(cfg: &Config) -> gtk4::Widget {
    let entries = catalog::discover(cfg);
    let active = entries
        .iter()
        .find(|e| !cfg.pet.selected.trim().is_empty() && e.id == cfg.pet.selected.trim())
        .or_else(|| entries.first());
    if let Some(entry) = active {
        if let Ok(img) = entry.preview() {
            let crisp = matches!(entry.source, catalog::Source::Sprite(_));
            return image_preview_area(img, 36, 36, crisp).upcast();
        }
    }
    let fallback = GtkBox::new(Orientation::Horizontal, 0);
    fallback.set_size_request(36, 36);
    fallback.set_halign(Align::Center);
    fallback.set_valign(Align::Center);
    fallback.append(&icons::widget(Icon::Companion, 22));
    fallback.upcast()
}

pub(super) fn build(client: &SettingsEditor, window: &Window) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_interaction")));

    let feedback_err = Label::new(None);
    feedback_err.add_css_class("bg-banner-err");
    feedback_err.set_halign(Align::Fill);
    feedback_err.set_xalign(0.0);
    feedback_err.set_wrap(true);
    feedback_err.set_visible(false);
    page.append(&feedback_err);

    let feedback_ok = Label::new(None);
    feedback_ok.add_css_class("bg-banner-ok");
    feedback_ok.set_halign(Align::Fill);
    feedback_ok.set_xalign(0.0);
    feedback_ok.set_wrap(true);
    feedback_ok.set_visible(false);
    page.append(&feedback_ok);

    let cfg = client.config();

    // 卡片 1：桌面交互（长按拖动滑块 + 完成提醒滑块 + 位置复位）
    let interaction_card = section_card(&i18n::t("wt.settings.assistant_interaction_title"));

    let (long_press_row, _, _) = slider_row(
        &i18n::t("wt.settings.assistant_long_press_label"),
        50.0,
        2000.0,
        50.0,
        cfg.widget.long_press_ms as f64,
        |v| {
            i18n::t_args(
                "wt.pet.ms_value",
                &[("ms", &(v.round() as u64).to_string())],
            )
        },
        None,
        {
            let client = client.clone();
            move |v| {
                let ms = (v.round() as u64).clamp(50, 2000);
                save_config_update(&client, |c| c.widget.long_press_ms = ms).map(|_| ())
            }
        },
        &feedback_err,
    );
    interaction_card.append(&long_press_row);

    let (done_toast_row, _, _) = slider_row(
        &i18n::t("wt.settings.assistant_done_toast_label"),
        0.0,
        60.0,
        1.0,
        cfg.widget.done_toast_secs as f64,
        |v| {
            let secs = v.round() as u64;
            if secs == 0 {
                i18n::t("wt.settings.off_short")
            } else {
                i18n::t_args("wt.pet.secs_value", &[("secs", &secs.to_string())])
            }
        },
        None,
        {
            let client = client.clone();
            move |v| {
                let secs = (v.round() as u64).clamp(0, 60);
                save_config_update(&client, |c| c.widget.done_toast_secs = secs).map(|_| ())
            }
        },
        &feedback_err,
    );
    interaction_card.append(&done_toast_row);

    let sep = Separator::new(Orientation::Horizontal);
    sep.add_css_class("bg-divider");
    interaction_card.append(&sep);

    let reset_btn = icons::pill_button(
        Icon::RotateCcw,
        &i18n::t("wt.tray.menu_reset_position"),
        "bg-btn-secondary",
    );
    reset_btn.connect_clicked({
        let client = client.clone();
        let ok = feedback_ok.clone();
        let err = feedback_err.clone();
        move |_| {
            let ok_done = ok.clone();
            let err_done = err.clone();
            client
                .ipc
                .request(UiRequestKind::ResetBadgePosition, move |res| {
                    if res.ok {
                        err_done.set_visible(false);
                        ok_done.set_label(&i18n::t("wt.settings.position_reset_done"));
                        ok_done.set_visible(true);
                    } else if let Some(msg) = res.error {
                        ok_done.set_visible(false);
                        err_done.set_label(&msg);
                        err_done.set_visible(true);
                    }
                });
        }
    });
    interaction_card.append(&setting_row(
        &i18n::t("wt.settings.pet_positions_title"),
        &reset_btn,
    ));
    page.append(&interaction_card);

    // 卡片 2：台词包（迷你气泡实时试看 + 一键导入/导出/恢复内置）
    let lines_card = section_card(&i18n::t("wt.settings.lines_title"));

    let samples = Rc::new(RefCell::new(sample_preview_lines(&cfg.pet.lines_file)));
    let sample_cursor = Rc::new(Cell::new(0usize));

    let stage = GtkBox::new(Orientation::Horizontal, 12);
    stage.add_css_class("bg-stage-canvas");
    stage.set_valign(Align::Center);
    stage.append(&active_pet_avatar(&cfg));

    let bubble_label = Label::new(samples.borrow().first().map(String::as_str));
    bubble_label.set_wrap(true);
    bubble_label.set_xalign(0.0);
    let bubble_btn = Button::new();
    bubble_btn.add_css_class("bg-bubble-preview");
    bubble_btn.set_hexpand(true);
    bubble_btn.set_tooltip_text(Some(&i18n::t("wt.settings.lines_preview_tooltip")));
    bubble_btn.set_child(Some(&bubble_label));
    bubble_btn.connect_clicked({
        let samples = Rc::clone(&samples);
        let cursor = Rc::clone(&sample_cursor);
        let bubble_label = bubble_label.clone();
        move |_| {
            let pool = samples.borrow();
            if pool.is_empty() {
                return;
            }
            let next = (cursor.get() + 1) % pool.len();
            cursor.set(next);
            bubble_label.set_label(&pool[next]);
        }
    });
    stage.append(&bubble_btn);
    lines_card.append(&stage);

    // 当前来源状态 + 精简动作按钮
    let source_label = Label::new(None);
    source_label.add_css_class("bg-secondary");
    source_label.set_hexpand(true);
    source_label.set_halign(Align::Start);
    source_label.set_single_line_mode(true);
    source_label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);

    let import_btn = icons::pill_button(
        Icon::Folder,
        &i18n::t("wt.settings.lines_import_json"),
        "bg-btn-secondary",
    );
    let export_btn = icons::pill_button(
        Icon::Download,
        &i18n::t("wt.settings.export_lines_template"),
        "bg-btn-ghost",
    );
    let clear_btn = icons::pill_button(
        Icon::RotateCcw,
        &i18n::t("wt.settings.lines_builtin"),
        "bg-btn-ghost",
    );

    let sync_source_ui = Rc::new({
        let source_label = source_label.clone();
        let clear_btn = clear_btn.clone();
        let samples = Rc::clone(&samples);
        let cursor = Rc::clone(&sample_cursor);
        let bubble_label = bubble_label.clone();
        move |path_str: &str| {
            let trimmed = path_str.trim();
            if trimmed.is_empty() {
                source_label.set_label(&i18n::t("wt.settings.lines_builtin_active"));
                source_label.set_tooltip_text(None);
                clear_btn.set_visible(false);
            } else {
                let display_name = Path::new(trimmed)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(trimmed);
                source_label.set_label(&i18n::t_args(
                    "wt.settings.lines_current",
                    &[("path", display_name)],
                ));
                source_label.set_tooltip_text(Some(trimmed));
                clear_btn.set_visible(true);
            }
            let next_pool = sample_preview_lines(trimmed);
            bubble_label.set_label(next_pool.first().map(String::as_str).unwrap_or_default());
            samples.replace(next_pool);
            cursor.set(0);
        }
    });
    sync_source_ui(&cfg.pet.lines_file);

    let apply_lines_path = Rc::new({
        let client = client.clone();
        let sync = Rc::clone(&sync_source_ui);
        let ok = feedback_ok.clone();
        let err = feedback_err.clone();
        move |path_str: String| {
            let trimmed = path_str.trim().to_owned();
            if !trimmed.is_empty() {
                if let Err(reason) = lines::validate_file(&trimmed) {
                    ok.set_visible(false);
                    err.set_label(&i18n::t_args(
                        "wt.settings.lines_invalid",
                        &[("reason", &reason)],
                    ));
                    err.set_visible(true);
                    return;
                }
            }
            match save_config_update(&client, |c| c.pet.lines_file = trimmed.clone()) {
                Ok(_) => {
                    sync(&trimmed);
                    err.set_visible(false);
                    ok.set_label(&if trimmed.is_empty() {
                        i18n::t("wt.settings.lines_reset")
                    } else {
                        i18n::t("wt.settings.lines_enabled")
                    });
                    ok.set_visible(true);
                }
                Err(msg) => {
                    ok.set_visible(false);
                    err.set_label(&msg);
                    err.set_visible(true);
                }
            }
        }
    });

    import_btn.connect_clicked({
        let win = window.clone();
        let apply = Rc::clone(&apply_lines_path);
        move |_| {
            let filter = FileFilter::new();
            filter.set_name(Some(&i18n::t("wt.settings.lines_filter")));
            filter.add_pattern("*.json");
            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.lines_choose"))
                .filters(&filters)
                .build();
            let apply_done = Rc::clone(&apply);
            dialog.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        apply_done(path.display().to_string());
                    }
                }
            });
        }
    });

    export_btn.connect_clicked({
        let win = window.clone();
        let ok = feedback_ok.clone();
        let err = feedback_err.clone();
        move |_| {
            let dialog = FileDialog::builder()
                .title(i18n::t("wt.settings.export_lines_template"))
                .initial_name("bot-glance-lines.json")
                .build();
            let ok = ok.clone();
            let err = err.clone();
            dialog.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        match std::fs::write(&path, LINES_TEMPLATE_JSON) {
                            Ok(()) => {
                                err.set_visible(false);
                                ok.set_label(&i18n::t_args(
                                    "wt.settings.lines_template_exported",
                                    &[("path", &path.display().to_string())],
                                ));
                                ok.set_visible(true);
                            }
                            Err(e) => {
                                ok.set_visible(false);
                                err.set_label(&e.to_string());
                                err.set_visible(true);
                            }
                        }
                    }
                }
            });
        }
    });

    clear_btn.connect_clicked({
        let apply = Rc::clone(&apply_lines_path);
        move |_| apply(String::new())
    });

    let actions_row = GtkBox::new(Orientation::Horizontal, 8);
    actions_row.set_valign(Align::Center);
    actions_row.append(&source_label);
    actions_row.append(&import_btn);
    actions_row.append(&export_btn);
    actions_row.append(&clear_btn);
    lines_card.append(&actions_row);

    page.append(&lines_card);
    wrap_scroll(&page)
}

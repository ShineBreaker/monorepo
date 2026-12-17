//! 初次打开的欢迎向导，以及凭据缺失时单独出现的连接页。
//!
//! 向导分五步：欢迎 → 安装插件 → 连接 DSH → 桌面用法 → 完成。插件清单的每一步操作
//! 都调用 [`crate::onboarding`] 里的领域逻辑；GTK 只在主线程上负责呈现与收集输入。

use crate::auth::{self, AuthError};
use crate::i18n::{self, Locale, LocalizedMessage};
use crate::main_window::BridgeSnapshot;
use crate::onboarding::{self, Environment, InstallOutcome, PluginId};
use gtk4::prelude::*;
use gtk4::{Align, Box, Button, Entry, Label, Orientation, Revealer, Spinner, Stack, Switch};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

const STEP_PAGE_NAMES: [&str; 5] = ["welcome", "plugins", "connect", "operations", "done"];
const STEP_COUNT: usize = STEP_PAGE_NAMES.len();
const FINAL_STEP: usize = STEP_COUNT - 1;

fn step_title_in(locale: Locale, step: usize) -> String {
    match step.min(FINAL_STEP) {
        0 => i18n::t_in(locale, "mw.setup.steps.welcome"),
        1 => i18n::t_in(locale, "mw.setup.steps.plugins"),
        2 => i18n::t_in(locale, "mw.setup.steps.connect"),
        3 => i18n::t_in(locale, "mw.setup.steps.operations"),
        _ => i18n::t_in(locale, "mw.setup.steps.done"),
    }
}

fn title(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.add_css_class("title-2");
    label.set_halign(Align::Start);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class("dsh-onboard-title");
    label
}

fn body(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_halign(Align::Start);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_max_width_chars(52);
    label
}

fn muted(text: &str) -> Label {
    let label = body(text);
    label.add_css_class("dim-label");
    label
}

fn card() -> Box {
    let card = Box::new(Orientation::Vertical, 14);
    card.add_css_class("dsh-status-card");
    card.add_css_class("dsh-onboard-card");
    card
}

fn page_wrapper(card: &Box) -> Box {
    // 外层铺满整页、带与 DSH WebUI 相同的遮罩；内层只负责居中卡片。
    let wrapper = Box::new(Orientation::Vertical, 0);
    wrapper.add_css_class("dsh-page-scrim");
    wrapper.set_halign(Align::Fill);
    wrapper.set_valign(Align::Fill);
    wrapper.set_hexpand(true);
    wrapper.set_vexpand(true);
    let center = Box::new(Orientation::Vertical, 0);
    center.set_halign(Align::Center);
    center.set_valign(Align::Center);
    center.set_hexpand(true);
    center.set_vexpand(true);
    center.set_margin_top(24);
    center.set_margin_bottom(24);
    center.set_margin_start(24);
    center.set_margin_end(24);
    center.append(card);
    wrapper.append(&center);
    wrapper
}

/// 把 `auth::AuthError` 翻成用户能照着做的说明；原始错误只写日志。
pub(crate) fn describe_auth_error(error: &AuthError) -> LocalizedMessage {
    match error {
        AuthError::InvalidContent | AuthError::InvalidUrl => {
            LocalizedMessage::new("mw.auth.setup.invalid_content")
        }
        AuthError::InvalidSession | AuthError::InvalidCookie => {
            LocalizedMessage::new("mw.auth.setup.invalid_session")
        }
        AuthError::UnsafePermissions(_) | AuthError::WrongOwner(_) => {
            LocalizedMessage::new("mw.auth.setup.unsafe_permissions")
        }
        _ => LocalizedMessage::new("mw.auth.setup.save_failed"),
    }
}

// ---------------------------------------------------------------------------
// 连接面板：向导第 3 步和单独的连接页共用
// ---------------------------------------------------------------------------

struct ConnectionPanel {
    widget: Box,
    spinner: Spinner,
    status: Label,
    plugin_hint: Label,
    revealer: Revealer,
    entry: Entry,
    error: Label,
    dsh_home: PathBuf,
    on_retry: Rc<dyn Fn()>,
}

impl ConnectionPanel {
    fn new(dsh_home: PathBuf, on_retry: Rc<dyn Fn()>) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let spinner = Spinner::new();
            spinner.set_visible(false);
            let status = body(&i18n::t("mw.connect.connecting"));
            status.add_css_class("dsh-onboard-status");
            let status_row = Box::new(Orientation::Horizontal, 8);
            status_row.append(&spinner);
            status_row.append(&status);

            let plugin_hint = muted("");
            plugin_hint.set_hexpand(true);
            let recheck = Button::with_label(&i18n::t("mw.connect.recheck"));
            let recheck_row = Box::new(Orientation::Horizontal, 8);
            recheck_row.append(&plugin_hint);
            recheck_row.append(&recheck);

            let manual_toggle = Button::with_label(&i18n::t("mw.connect.manual_toggle"));
            manual_toggle.add_css_class("flat");
            manual_toggle.add_css_class("dsh-link-button");
            let revealer = Revealer::new();
            revealer.set_reveal_child(false);
            revealer.set_transition_type(gtk4::RevealerTransitionType::SlideDown);

            let manual_hint = muted(&i18n::t("mw.connect.manual_hint"));
            let entry = Entry::new();
            entry.set_placeholder_text(Some(&i18n::t("mw.connect.manual_placeholder")));
            entry.set_width_chars(40);
            let save = Button::with_label(&i18n::t("mw.connect.save_and_connect"));
            save.add_css_class("suggested-action");
            save.add_css_class("pill");
            let error = muted("");
            error.add_css_class("dsh-onboard-error");
            error.set_visible(false);
            let manual = Box::new(Orientation::Vertical, 8);
            manual.append(&manual_hint);
            manual.append(&entry);
            manual.append(&save);
            manual.append(&error);
            revealer.set_child(Some(&manual));

            let widget = Box::new(Orientation::Vertical, 10);
            widget.append(&status_row);
            widget.append(&recheck_row);
            widget.append(&manual_toggle);
            widget.append(&revealer);

            let weak_activate = Weak::clone(weak);
            entry.connect_activate(move |_| {
                if let Some(panel) = weak_activate.upgrade() {
                    panel.save_manual();
                }
            });

            let panel = Self {
                widget,
                spinner,
                status,
                plugin_hint,
                revealer,
                entry,
                error,
                dsh_home,
                on_retry,
            };

            let weak_recheck = Weak::clone(weak);
            recheck.connect_clicked(move |_| {
                if let Some(panel) = weak_recheck.upgrade() {
                    panel.refresh_plugin();
                    panel.set_waiting();
                    (panel.on_retry)();
                }
            });
            let weak_toggle = Weak::clone(weak);
            manual_toggle.connect_clicked(move |_| {
                if let Some(panel) = weak_toggle.upgrade() {
                    let reveal = !panel.revealer.reveals_child();
                    panel.revealer.set_reveal_child(reveal);
                    if reveal {
                        panel.entry.grab_focus();
                    }
                }
            });
            let weak_save = Weak::clone(weak);
            save.connect_clicked(move |_| {
                if let Some(panel) = weak_save.upgrade() {
                    panel.save_manual();
                }
            });
            panel.refresh_plugin();
            panel
        })
    }

    fn refresh_plugin(&self) {
        let environment = Environment::probe(&self.dsh_home);
        let text = if environment.status(PluginId::Glance).installed {
            i18n::t("mw.connect.plugin_installed_hint")
        } else {
            i18n::t("mw.connect.plugin_missing_hint")
        };
        self.plugin_hint.set_label(&text);
        self.plugin_hint.set_visible(true);
    }

    fn show_error(&self, message: &str) {
        self.error.set_label(message);
        self.error.set_visible(true);
    }

    fn set_waiting(&self) {
        self.status.set_label(&i18n::t("mw.connect.rechecking"));
        self.spinner.set_visible(true);
        self.spinner.start();
    }

    fn save_manual(&self) {
        let text = self.entry.text().to_string();
        if text.trim().is_empty() {
            self.show_error(&i18n::t("mw.connect.manual_empty"));
            return;
        }
        match auth::save_launch_url(&text) {
            Ok(_) => {
                self.error.set_visible(false);
                self.set_waiting();
                (self.on_retry)();
            }
            Err(error) => {
                log::info!("manual launch line rejected: {error}");
                self.show_error(&describe_auth_error(&error).render(i18n::active()));
            }
        }
    }

    fn on_shown(&self) {
        self.refresh_plugin();
        self.error.set_visible(false);
    }

    fn on_bridge_status(&self, status: &BridgeSnapshot) {
        match status {
            BridgeSnapshot::Connected => {
                self.spinner.stop();
                self.spinner.set_visible(false);
                self.status.set_label(&i18n::t("mw.connect.connected"));
            }
            BridgeSnapshot::Connecting { attempt } => {
                self.spinner.set_visible(true);
                self.spinner.start();
                self.status
                    .set_label(&super::error_page::connecting_text(*attempt));
            }
            BridgeSnapshot::NeedsSetup(_) => {
                self.spinner.stop();
                self.spinner.set_visible(false);
                self.status.set_label(&i18n::t("mw.connect.needs_setup"));
            }
            BridgeSnapshot::Failed(reason) => {
                self.spinner.stop();
                self.spinner.set_visible(false);
                let reason = reason.render(i18n::active());
                self.status.set_label(&i18n::t_args(
                    "mw.connect.failed_detail",
                    &[("reason", reason.as_str())],
                ));
            }
        }
    }
}

/// 已经完成过向导、但当前缺少凭据时显示的独立连接页。
pub struct ConnectionPage {
    pub widget: Box,
    panel: Rc<ConnectionPanel>,
}

impl ConnectionPage {
    pub fn new(dsh_home: PathBuf, on_retry: Rc<dyn Fn()>) -> Rc<Self> {
        let panel = ConnectionPanel::new(dsh_home, on_retry);
        let card = card();
        card.append(&title(&i18n::t("mw.connect.page_title")));
        card.append(&muted(&i18n::t("mw.connect.page_description")));
        card.append(&panel.widget);
        let widget = page_wrapper(&card);
        Rc::new(Self { widget, panel })
    }

    pub fn on_shown(&self, status: &BridgeSnapshot) {
        self.panel.on_shown();
        self.panel.on_bridge_status(status);
    }

    pub fn on_bridge_status(&self, status: &BridgeSnapshot) {
        self.panel.on_bridge_status(status);
    }
}

// ---------------------------------------------------------------------------
// 插件清单步骤
// ---------------------------------------------------------------------------

enum InstallEvent {
    Started(PluginId),
    Progress {
        id: PluginId,
        label: String,
    },
    Finished {
        id: PluginId,
        outcome: InstallOutcome,
    },
    AllDone,
}

enum InstallJob {
    Plugin { argument: String },
    PetAssets,
}

enum RepairEvent {
    Started(String),
    Finished {
        name: String,
        outcome: InstallOutcome,
    },
    AllDone,
}

struct PluginRow {
    id: PluginId,
    switch: Switch,
    status: Label,
}

#[derive(Clone, Default)]
struct InstallReport {
    installed: Vec<PluginId>,
    failed: Vec<(PluginId, LocalizedMessage)>,
}

struct PluginStep {
    widget: Box,
    rows: Vec<PluginRow>,
    note: Label,
    install: Button,
    repair: Button,
    recheck: Button,
    spinner: Spinner,
    summary: Label,
    dsh_home: PathBuf,
    environment: RefCell<Environment>,
    installing: Cell<bool>,
    report: RefCell<InstallReport>,
    repair_failed: RefCell<Vec<(String, LocalizedMessage)>>,
    weak: Weak<Self>,
}

impl PluginStep {
    fn new(dsh_home: PathBuf) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let widget = Box::new(Orientation::Vertical, 12);
            widget.append(&title(&i18n::t("mw.setup.plugin_title")));
            widget.append(&muted(&i18n::t("mw.setup.plugin_description")));

            let mut rows = Vec::new();
            for id in PluginId::ALL {
                let row = Box::new(Orientation::Vertical, 4);
                let header = Box::new(Orientation::Horizontal, 10);
                let name = Label::new(Some(&id.title().render(i18n::active())));
                name.add_css_class("dsh-plugin-name");
                name.set_halign(Align::Start);
                name.set_hexpand(true);
                let status = Label::new(Some(&i18n::t("mw.setup.detecting")));
                status.add_css_class("dim-label");
                let switch = Switch::new();
                switch.set_active(true);
                switch.set_valign(Align::Center);
                let weak_toggle = Weak::clone(weak);
                switch.connect_notify_local(Some("active"), move |_, _| {
                    if let Some(step) = weak_toggle.upgrade() {
                        step.update_action_state();
                    }
                });
                header.append(&name);
                header.append(&status);
                header.append(&switch);
                let description = muted(&id.description().render(i18n::active()));
                row.append(&header);
                row.append(&description);
                widget.append(&row);
                rows.push(PluginRow { id, switch, status });
            }

            let note = muted("");
            widget.append(&note);

            let spinner = Spinner::new();
            spinner.set_visible(false);
            let install = Button::with_label(&i18n::t("mw.setup.start_install"));
            install.add_css_class("suggested-action");
            install.add_css_class("pill");
            let repair = Button::with_label(&i18n::t("mw.setup.repair_broken"));
            repair.add_css_class("suggested-action");
            repair.add_css_class("pill");
            repair.set_visible(false);
            let recheck = Button::with_label(&i18n::t("mw.setup.recheck"));
            let buttons = Box::new(Orientation::Horizontal, 8);
            buttons.append(&install);
            buttons.append(&spinner);
            buttons.append(&repair);
            buttons.append(&recheck);
            widget.append(&buttons);

            let summary = muted("");
            summary.set_visible(false);
            widget.append(&summary);

            let environment = RefCell::new(Environment::probe(&dsh_home));
            let step = Self {
                widget,
                rows,
                note,
                install,
                repair,
                recheck,
                spinner,
                summary,
                dsh_home,
                environment,
                installing: Cell::new(false),
                report: RefCell::new(InstallReport::default()),
                repair_failed: RefCell::new(Vec::new()),
                weak: Weak::clone(weak),
            };

            let weak_install = Weak::clone(weak);
            step.install.connect_clicked(move |_| {
                if let Some(step) = weak_install.upgrade() {
                    step.start_install();
                }
            });
            let weak_repair = Weak::clone(weak);
            step.repair.connect_clicked(move |_| {
                if let Some(step) = weak_repair.upgrade() {
                    step.start_repair();
                }
            });
            let weak_recheck = Weak::clone(weak);
            step.recheck.connect_clicked(move |_| {
                if let Some(step) = weak_recheck.upgrade() {
                    step.summary.set_visible(false);
                    step.refresh();
                }
            });

            step.refresh();
            step
        })
    }

    fn refresh(&self) {
        if self.installing.get() {
            return;
        }
        let environment = Environment::probe(&self.dsh_home);
        for row in &self.rows {
            let status = environment.status(row.id);
            if status.installed {
                row.switch.set_active(true);
                row.switch.set_sensitive(false);
                let label = if row.id == PluginId::Pet {
                    i18n::t("mw.setup.status_downloaded")
                } else {
                    i18n::t("mw.setup.status_installed")
                };
                row.status.set_label(&label);
            } else if !environment.can_install(row.id) {
                row.switch.set_sensitive(false);
                let label = if row.id == PluginId::Pet {
                    i18n::t("mw.setup.status_assets_dir_missing")
                } else if environment.dsh_binary.is_some() {
                    i18n::t("mw.setup.status_plugin_dir_missing")
                } else {
                    i18n::t("mw.setup.status_not_installed")
                };
                row.status.set_label(&label);
            } else {
                row.switch.set_sensitive(true);
                let label = if row.id == PluginId::Pet {
                    i18n::t("mw.setup.status_not_downloaded")
                } else {
                    i18n::t("mw.setup.status_not_installed")
                };
                row.status.set_label(&label);
            }
        }
        let broken = !environment.broken_bundles.is_empty();
        let note = if broken {
            let separator = i18n::t("mw.setup.list_separator");
            let names = environment.broken_bundles.join(&separator);
            i18n::t_args("mw.setup.broken_bundles_note", &[("names", names.as_str())])
        } else if environment.dsh_binary.is_none() {
            i18n::t("mw.setup.no_dsh_note")
        } else if !environment.profile_exists {
            i18n::t("mw.setup.no_profile_note")
        } else {
            String::new()
        };
        self.note.set_label(&note);
        self.note.set_visible(!note.is_empty());
        self.install.set_visible(!broken);
        self.repair.set_visible(broken);
        *self.environment.borrow_mut() = environment;
        self.update_action_state();
    }

    fn update_action_state(&self) {
        let installing = self.installing.get();
        let environment = self.environment.borrow();
        let any_selected = self.rows.iter().any(|row| {
            !environment.status(row.id).installed
                && row.switch.is_active()
                && environment.can_install(row.id)
        });
        let blocked = !environment.broken_bundles.is_empty();
        let installable = any_selected && !blocked;
        self.install.set_sensitive(!installing && installable);
        self.repair
            .set_sensitive(!installing && blocked && environment.dsh_binary.is_some());
        self.recheck.set_sensitive(!installing);
        for row in &self.rows {
            let locked = installing || environment.status(row.id).installed;
            row.switch.set_sensitive(!locked);
        }
    }

    fn start_install(&self) {
        if self.installing.replace(true) {
            return;
        }
        let environment = Environment::probe(&self.dsh_home);
        *self.environment.borrow_mut() = environment.clone();
        *self.report.borrow_mut() = InstallReport::default();
        let dsh = environment.dsh_binary.clone();
        let pet_target = environment.pet_assets_target();
        let mut plan = Vec::new();
        for row in &self.rows {
            if environment.status(row.id).installed
                || !row.switch.is_active()
                || !environment.can_install(row.id)
            {
                continue;
            }
            match row.id {
                PluginId::Glance => match environment.install_argument(row.id) {
                    Ok(argument) => plan.push(InstallJob::Plugin { argument }),
                    Err(message) => {
                        self.installing.set(false);
                        self.show_summary(&message.render(i18n::active()));
                        self.update_action_state();
                        return;
                    }
                },
                PluginId::Pet => plan.push(InstallJob::PetAssets),
            }
        }
        if plan.is_empty() {
            self.installing.set(false);
            self.update_action_state();
            return;
        }
        self.spinner.set_visible(true);
        self.spinner.start();
        self.summary
            .set_label(&i18n::t("mw.setup.installing_selected"));
        self.summary.set_visible(true);
        self.update_action_state();

        let dsh_home = self.dsh_home.clone();
        let (sender, receiver) = async_channel::unbounded::<InstallEvent>();
        std::thread::Builder::new()
            .name("dsh-glance-setup-install".to_owned())
            .spawn(move || {
                for job in plan {
                    match job {
                        InstallJob::Plugin { argument } => {
                            let _ = sender.send_blocking(InstallEvent::Started(PluginId::Glance));
                            let outcome = match dsh.as_ref() {
                                Some(dsh) => onboarding::install_plugin(dsh, &dsh_home, &argument),
                                None => InstallOutcome {
                                    ok: false,
                                    detail: Some(LocalizedMessage::new(
                                        "mw.setup.install_failed_no_dsh",
                                    )),
                                },
                            };
                            let _ = sender.send_blocking(InstallEvent::Finished {
                                id: PluginId::Glance,
                                outcome,
                            });
                        }
                        InstallJob::PetAssets => {
                            let _ = sender.send_blocking(InstallEvent::Started(PluginId::Pet));
                            let outcome = match pet_target.as_ref() {
                                Some(target) => match crate::pet::download::download_blocking(
                                    target,
                                    |done, total| {
                                        let done = done.to_string();
                                        let total = total.to_string();
                                        let _ = sender.send_blocking(InstallEvent::Progress {
                                            id: PluginId::Pet,
                                            label: i18n::t_args(
                                                "mw.setup.progress_fraction",
                                                &[
                                                    ("done", done.as_str()),
                                                    ("total", total.as_str()),
                                                ],
                                            ),
                                        });
                                    },
                                ) {
                                    Ok(files) => InstallOutcome {
                                        ok: true,
                                        detail: Some(
                                            LocalizedMessage::new("mw.setup.detail.file_count")
                                                .text("files", files.to_string()),
                                        ),
                                    },
                                    Err(detail) => InstallOutcome {
                                        ok: false,
                                        detail: Some(
                                            LocalizedMessage::new("mw.setup.download_failed")
                                                .message("detail", detail),
                                        ),
                                    },
                                },
                                None => InstallOutcome {
                                    ok: false,
                                    detail: Some(
                                        LocalizedMessage::new("mw.setup.download_failed").message(
                                            "detail",
                                            LocalizedMessage::new(
                                                "mw.setup.pet_assets_dir_missing",
                                            ),
                                        ),
                                    ),
                                },
                            };
                            let _ = sender.send_blocking(InstallEvent::Finished {
                                id: PluginId::Pet,
                                outcome,
                            });
                        }
                    }
                }
                let _ = sender.send_blocking(InstallEvent::AllDone);
            })
            .expect("spawn the setup installer thread");
        let weak = Weak::clone(&self.weak);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = receiver.recv().await {
                let Some(step) = weak.upgrade() else {
                    break;
                };
                match event {
                    InstallEvent::Started(id) => step.on_install_started(id),
                    InstallEvent::Progress { id, label } => {
                        step.on_install_progress(id, &label);
                    }
                    InstallEvent::Finished { id, outcome } => {
                        step.on_install_finished(id, outcome);
                    }
                    InstallEvent::AllDone => {
                        step.on_install_done();
                        break;
                    }
                }
            }
        });
    }

    fn start_repair(&self) {
        if self.installing.replace(true) {
            return;
        }
        let environment = Environment::probe(&self.dsh_home);
        *self.environment.borrow_mut() = environment.clone();
        self.repair_failed.borrow_mut().clear();
        let Some(dsh) = environment.dsh_binary.clone() else {
            self.installing.set(false);
            self.show_summary(&i18n::t("mw.setup.repair_no_dsh"));
            self.update_action_state();
            return;
        };
        let names = environment.broken_bundles.clone();
        if names.is_empty() {
            self.installing.set(false);
            self.update_action_state();
            return;
        }
        self.spinner.set_visible(true);
        self.spinner.start();
        self.show_summary(&i18n::t("mw.setup.repairing"));
        self.update_action_state();
        let dsh_home = self.dsh_home.clone();
        let (sender, receiver) = async_channel::unbounded::<RepairEvent>();
        std::thread::Builder::new()
            .name("dsh-glance-plugin-repair".to_owned())
            .spawn(move || {
                for name in names {
                    let _ = sender.send_blocking(RepairEvent::Started(name.clone()));
                    let outcome = onboarding::remove_plugin(&dsh, &dsh_home, &name);
                    let _ = sender.send_blocking(RepairEvent::Finished { name, outcome });
                }
                let _ = sender.send_blocking(RepairEvent::AllDone);
            })
            .expect("spawn the plugin repair thread");
        let weak = Weak::clone(&self.weak);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = receiver.recv().await {
                let Some(step) = weak.upgrade() else {
                    break;
                };
                match event {
                    RepairEvent::Started(name) => {
                        step.summary.set_label(&i18n::t_args(
                            "mw.setup.repairing_item",
                            &[("name", name.as_str())],
                        ));
                    }
                    RepairEvent::Finished { name, outcome } => {
                        if outcome.ok {
                            log::info!("broken plugin removed: {name}");
                        } else {
                            let detail = outcome.detail.unwrap_or_else(|| {
                                LocalizedMessage::new("mw.setup.action_failed_generic")
                            });
                            log::warn!(
                                "broken plugin removal failed: {name}: {}",
                                detail.render(i18n::active())
                            );
                            step.repair_failed.borrow_mut().push((name, detail));
                        }
                    }
                    RepairEvent::AllDone => {
                        step.on_repair_done();
                        break;
                    }
                }
            }
        });
    }

    fn on_repair_done(&self) {
        self.installing.set(false);
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.refresh();
        let failed = self.repair_failed.borrow().clone();
        if failed.is_empty() {
            self.show_summary(&i18n::t("mw.setup.repaired"));
        } else {
            let separator = i18n::t("mw.setup.detail_separator");
            let details: Vec<String> = failed
                .iter()
                .map(|(name, detail)| {
                    let detail = detail.render(i18n::active());
                    i18n::t_args(
                        "mw.setup.repair_failed_item",
                        &[("name", name.as_str()), ("detail", detail.as_str())],
                    )
                })
                .collect();
            let joined = details.join(&separator);
            self.show_summary(&i18n::t_args(
                "mw.setup.repair_failed_summary",
                &[("details", joined.as_str())],
            ));
        }
        self.update_action_state();
    }

    fn on_install_started(&self, id: PluginId) {
        for row in &self.rows {
            if row.id == id {
                let label = if id == PluginId::Pet {
                    i18n::t("mw.setup.downloading_status")
                } else {
                    i18n::t("mw.setup.installing_status")
                };
                row.status.set_label(&label);
            }
        }
        let name = id.title().render(i18n::active());
        let summary = if id == PluginId::Pet {
            i18n::t_args("mw.setup.downloading_item", &[("name", name.as_str())])
        } else {
            i18n::t_args("mw.setup.installing_item", &[("name", name.as_str())])
        };
        self.summary.set_label(&summary);
    }

    fn on_install_progress(&self, id: PluginId, label: &str) {
        if id != PluginId::Pet {
            return;
        }
        let name = id.title().render(i18n::active());
        self.summary.set_label(&i18n::t_args(
            "mw.setup.downloading_item_progress",
            &[("name", name.as_str()), ("label", label)],
        ));
    }

    fn on_install_finished(&self, id: PluginId, outcome: InstallOutcome) {
        let InstallOutcome { ok, detail } = outcome;
        for row in &self.rows {
            if row.id == id {
                let label = match (id, ok) {
                    (PluginId::Pet, true) => i18n::t("mw.setup.status_downloaded"),
                    (PluginId::Pet, false) => i18n::t("mw.setup.status_download_failed"),
                    (PluginId::Glance, true) => i18n::t("mw.setup.status_installed"),
                    (PluginId::Glance, false) => i18n::t("mw.setup.status_install_failed"),
                };
                row.status.set_label(&label);
            }
        }
        if ok {
            self.report.borrow_mut().installed.push(id);
            match id {
                PluginId::Glance => log::info!("plugin installed: {}", id.package()),
                PluginId::Pet => log::info!("pet assets downloaded"),
            }
        } else {
            let detail =
                detail.unwrap_or_else(|| LocalizedMessage::new("mw.setup.action_failed_generic"));
            log::warn!(
                "setup item failed: {}: {}",
                id.package(),
                detail.render(i18n::active())
            );
            self.report.borrow_mut().failed.push((id, detail));
        }
    }

    fn on_install_done(&self) {
        self.installing.set(false);
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.refresh();
        let report = self.report.borrow().clone();
        if !report.failed.is_empty() {
            let separator = i18n::t("mw.setup.detail_separator");
            let failures: Vec<String> = report
                .failed
                .iter()
                .map(|(id, detail)| {
                    let name = id.title().render(i18n::active());
                    let detail = detail.render(i18n::active());
                    i18n::t_args(
                        "mw.setup.item_failed",
                        &[("name", name.as_str()), ("detail", detail.as_str())],
                    )
                })
                .collect();
            let joined = failures.join(&separator);
            self.show_summary(&i18n::t_args(
                "mw.setup.install_failed_summary",
                &[("failures", joined.as_str())],
            ));
        } else if !report.installed.is_empty() {
            let mut parts = Vec::new();
            if report.installed.contains(&PluginId::Glance) {
                parts.push(i18n::t("mw.setup.installed_summary"));
            }
            if report.installed.contains(&PluginId::Pet) {
                parts.push(i18n::t("mw.setup.downloaded_summary"));
                let _ = crate::promote_to_native_pet_if_available();
            }
            self.show_summary(&parts.join(" "));
        } else {
            self.summary.set_visible(false);
        }
        self.update_action_state();
    }

    fn show_summary(&self, message: &str) {
        self.summary.set_label(message);
        self.summary.set_visible(true);
    }

    fn on_shown(&self) {
        self.refresh();
    }
}

// ---------------------------------------------------------------------------
// 欢迎向导
// ---------------------------------------------------------------------------

/// 五步欢迎向导。状态页的卡片风格沿用 `dsh-status-card`。
pub struct OnboardingPage {
    pub widget: Box,
    steps: Stack,
    step_label: Label,
    back: Button,
    next: Button,
    step: Cell<usize>,
    bridge: RefCell<BridgeSnapshot>,
    plugin_step: Rc<PluginStep>,
    connection: Rc<ConnectionPanel>,
    done_detail: Label,
    on_finish: Rc<dyn Fn()>,
}

impl OnboardingPage {
    /// `on_retry` 重新发起连接（手动保存启动行和「重新检测」都用它）；`on_finish` 在最后一步
    /// 点击完成按钮时调用，由主窗口记录状态并决定接下来显示 WebUI 还是连接页。
    pub fn new(dsh_home: PathBuf, on_retry: Rc<dyn Fn()>, on_finish: Rc<dyn Fn()>) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let step_label = Label::new(None);
            step_label.add_css_class("dim-label");
            step_label.set_halign(Align::Start);

            let plugin_step = PluginStep::new(dsh_home.clone());
            let connection = ConnectionPanel::new(dsh_home, on_retry);

            let steps = Stack::new();
            steps.set_transition_type(gtk4::StackTransitionType::Crossfade);
            steps.set_transition_duration(120);

            // 第 1 步：欢迎。
            let welcome = Box::new(Orientation::Vertical, 12);
            welcome.append(&title(&i18n::t("mw.setup.welcome_title")));
            welcome.append(&body(&i18n::t("mw.setup.welcome_body_1")));
            welcome.append(&body(&i18n::t("mw.setup.welcome_body_2")));
            steps.add_named(&welcome, Some(STEP_PAGE_NAMES[0]));

            // 第 2 步：插件清单。
            steps.add_named(&plugin_step.widget, Some(STEP_PAGE_NAMES[1]));

            // 第 3 步：连接 DSH。
            let connect = Box::new(Orientation::Vertical, 12);
            connect.append(&title(&i18n::t("mw.connect.page_title")));
            connect.append(&muted(&i18n::t("mw.connect.step_description")));
            connect.append(&connection.widget);
            steps.add_named(&connect, Some(STEP_PAGE_NAMES[2]));

            // 第 4 步：操作说明。
            let operations = Box::new(Orientation::Vertical, 10);
            operations.append(&title(&i18n::t("mw.setup.operations_title")));
            operations.append(&section(&i18n::t("mw.setup.operations_companion_title")));
            operations.append(&body(&i18n::t("mw.setup.operations_companion_body")));
            operations.append(&section(&i18n::t("mw.setup.operations_tray_title")));
            operations.append(&body(&i18n::t("mw.setup.operations_tray_body")));
            operations.append(&section(&i18n::t("mw.setup.operations_settings_title")));
            operations.append(&body(&i18n::t("mw.setup.operations_settings_body")));
            steps.add_named(&operations, Some(STEP_PAGE_NAMES[3]));

            // 第 5 步：完成。
            let done = Box::new(Orientation::Vertical, 12);
            done.append(&title(&i18n::t("mw.setup.done_title")));
            let done_detail = body("");
            done_detail.set_max_width_chars(52);
            done.append(&done_detail);
            steps.add_named(&done, Some(STEP_PAGE_NAMES[4]));

            let back = Button::with_label(&i18n::t("mw.setup.back"));
            back.add_css_class("flat");
            let next = Button::with_label(&i18n::t("mw.setup.next"));
            next.add_css_class("suggested-action");
            next.add_css_class("pill");
            let navigation = Box::new(Orientation::Horizontal, 8);
            navigation.set_halign(Align::End);
            navigation.append(&back);
            navigation.append(&next);

            let card = card();
            card.append(&step_label);
            card.append(&steps);
            card.append(&navigation);
            let widget = page_wrapper(&card);

            let page = Self {
                widget,
                steps,
                step_label,
                back,
                next,
                step: Cell::new(0),
                bridge: RefCell::new(BridgeSnapshot::Connecting { attempt: 0 }),
                plugin_step,
                connection,
                done_detail,
                on_finish,
            };

            let weak_back = Weak::clone(weak);
            page.back.connect_clicked(move |_| {
                if let Some(page) = weak_back.upgrade() {
                    let current = page.step.get();
                    if current > 0 {
                        page.enter_step(current - 1);
                    }
                }
            });
            let weak_next = Weak::clone(weak);
            page.next.connect_clicked(move |_| {
                if let Some(page) = weak_next.upgrade() {
                    page.next_step();
                }
            });

            page.enter_step(0);
            page
        })
    }

    fn next_step(&self) {
        let current = self.step.get();
        if current >= FINAL_STEP {
            (self.on_finish)();
            return;
        }
        self.enter_step(current + 1);
    }

    fn enter_step(&self, step: usize) {
        self.step.set(step);
        self.steps
            .set_visible_child_name(STEP_PAGE_NAMES[step.min(FINAL_STEP)]);
        let step_number = (step + 1).to_string();
        let step_count = STEP_COUNT.to_string();
        let step_name = step_title_in(i18n::active(), step);
        self.step_label.set_label(&i18n::t_args(
            "mw.setup.step_progress",
            &[
                ("step", step_number.as_str()),
                ("total", step_count.as_str()),
                ("name", step_name.as_str()),
            ],
        ));
        self.back.set_visible(step > 0);
        if step == 1 {
            self.plugin_step.on_shown();
        } else if step == 2 {
            self.connection.on_shown();
            self.connection.on_bridge_status(&self.bridge.borrow());
        } else if step == FINAL_STEP {
            self.refresh_done();
        }
        self.refresh_next();
    }

    fn refresh_next(&self) {
        let step = self.step.get();
        let label =
            if step == FINAL_STEP && matches!(&*self.bridge.borrow(), BridgeSnapshot::Connected) {
                i18n::t("mw.setup.enter_dsh")
            } else if step == FINAL_STEP {
                i18n::t("mw.setup.finish")
            } else {
                i18n::t("mw.setup.next")
            };
        self.next.set_label(&label);
    }

    fn refresh_done(&self) {
        let text = match &*self.bridge.borrow() {
            BridgeSnapshot::Connected => i18n::t("mw.setup.done_connected"),
            _ => i18n::t("mw.setup.done_not_connected"),
        };
        self.done_detail.set_label(&text);
    }

    /// 重新显示向导时刷新当前步骤的动态内容（插件探测与连接状态）。
    pub fn on_shown(&self) {
        self.enter_step(self.step.get());
    }

    pub fn on_bridge_status(&self, status: &BridgeSnapshot) {
        *self.bridge.borrow_mut() = status.clone();
        self.connection.on_bridge_status(status);
        if self.step.get() == FINAL_STEP {
            self.refresh_done();
        }
        self.refresh_next();
    }
}

fn section(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_halign(Align::Start);
    label.add_css_class("dsh-plugin-name");
    label
}

#[cfg(test)]
mod tests {
    use super::{describe_auth_error, step_title_in, OnboardingPage, FINAL_STEP, STEP_COUNT};
    use crate::auth::AuthError;
    use crate::i18n::{self, Locale};
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn auth_errors_are_explained_in_chinese_with_an_action() {
        let invalid = describe_auth_error(&AuthError::InvalidUrl);
        assert_eq!(invalid.key, "mw.auth.setup.invalid_content");
        let invalid_zh = invalid.render(Locale::ZhCn);
        assert!(invalid_zh.contains("启动行"), "{invalid_zh}");
        assert!(
            invalid.render(Locale::En).contains("startup line"),
            "{}",
            invalid.render(Locale::En)
        );
        let missing = describe_auth_error(&AuthError::Io {
            path: std::path::PathBuf::from("/tmp/launch-url"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        });
        assert_eq!(missing.key, "mw.auth.setup.save_failed");
        let missing_zh = missing.render(Locale::ZhCn);
        assert!(missing_zh.contains("无法保存启动行"), "{missing_zh}");
        assert!(
            missing.render(Locale::En).contains("Could not save"),
            "{}",
            missing.render(Locale::En)
        );
    }

    #[test]
    fn wizard_steps_are_localized_in_both_languages() {
        let zh = i18n::t_args_in(
            Locale::ZhCn,
            "mw.setup.step_progress",
            &[
                ("step", "1"),
                ("total", "5"),
                ("name", step_title_in(Locale::ZhCn, 0).as_str()),
            ],
        );
        assert_eq!(zh, "第 1 / 5 步 · 欢迎");
        let en = i18n::t_args_in(
            Locale::En,
            "mw.setup.step_progress",
            &[
                ("step", "1"),
                ("total", "5"),
                ("name", step_title_in(Locale::En, 0).as_str()),
            ],
        );
        assert_eq!(en, "Step 1 / 5 · Welcome");
        assert_eq!(step_title_in(Locale::En, FINAL_STEP), "Finish");
        assert_eq!(i18n::t_in(Locale::En, "mw.setup.finish"), "Finish");
        assert_eq!(i18n::t_in(Locale::En, "mw.setup.enter_dsh"), "Open DSH");
    }

    /// 五步向导按顺序前进，只有最后一步的按钮会调用完成回调。
    #[test]
    fn the_wizard_advances_through_all_five_steps_before_finishing() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let finishes = Rc::new(Cell::new(0));
            let finished = Rc::clone(&finishes);
            let page = OnboardingPage::new(
                std::path::PathBuf::from("/nonexistent-dsh-home"),
                Rc::new(|| {}),
                Rc::new(move || finished.set(finished.get() + 1)),
            );
            assert_eq!(page.step.get(), 0);
            let progress = i18n::t_args_in(
                Locale::ZhCn,
                "mw.setup.step_progress",
                &[
                    ("step", "1"),
                    ("total", "5"),
                    ("name", step_title_in(Locale::ZhCn, 0).as_str()),
                ],
            );
            assert_eq!(page.step_label.label().as_str(), progress);
            for expected in 1..=FINAL_STEP {
                page.next_step();
                assert_eq!(page.step.get(), expected);
            }
            assert_eq!(
                page.next.label().as_deref(),
                Some(i18n::t_in(Locale::ZhCn, "mw.setup.finish").as_str())
            );
            page.next_step();
            assert_eq!(finishes.get(), 1, "the last step finishes the wizard");
            assert_eq!(STEP_COUNT, 5);
        });
    }
}

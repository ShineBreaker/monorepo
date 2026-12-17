//! 初次打开的欢迎向导，以及凭据缺失时单独出现的连接页。
//!
//! 向导分五步：欢迎 → 安装插件 → 连接 DSH → 桌面用法 → 完成。插件清单的每一步操作
//! 都调用 [`crate::onboarding`] 里的领域逻辑；GTK 只在主线程上负责呈现与收集输入。

use crate::auth::{self, AuthError};
use crate::main_window::BridgeSnapshot;
use crate::onboarding::{self, Environment, InstallOutcome, PluginId};
use gtk4::prelude::*;
use gtk4::{Align, Box, Button, Entry, Label, Orientation, Revealer, Spinner, Stack, Switch};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

const STEPS: [&str; 5] = ["欢迎", "安装插件", "连接 DSH", "操作说明", "完成"];
const STEP_PAGE_NAMES: [&str; 5] = ["welcome", "plugins", "connect", "operations", "done"];
const FINAL_STEP: usize = STEPS.len() - 1;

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

/// 把 `auth::AuthError` 翻成用户能照着做的中文说明；原始英文错误只写日志。
pub(crate) fn describe_auth_error(error: &AuthError) -> &'static str {
    match error {
        AuthError::InvalidContent | AuthError::InvalidUrl => {
            "内容不是有效的 dsh web 启动行：请粘贴以「dsh web:」开头的整行，或带 token 的网址。"
        }
        AuthError::InvalidSession | AuthError::InvalidCookie => {
            "登录会话无效：请重新粘贴最新的 dsh web 启动行。"
        }
        AuthError::UnsafePermissions(_) | AuthError::WrongOwner(_) => {
            "凭据文件的权限不安全：重新保存启动行会修正它。"
        }
        _ => "无法保存启动行，请检查 ~/.config/dsh-glance 是否可写。",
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
            let status = body("正在连接 dsh web…");
            status.add_css_class("dsh-onboard-status");
            let status_row = Box::new(Orientation::Horizontal, 8);
            status_row.append(&spinner);
            status_row.append(&status);

            let plugin_hint = muted("");
            plugin_hint.set_hexpand(true);
            let recheck = Button::with_label("重新检测");
            let recheck_row = Box::new(Orientation::Horizontal, 8);
            recheck_row.append(&plugin_hint);
            recheck_row.append(&recheck);

            let manual_toggle = Button::with_label("无法安装插件？试试其他方法");
            manual_toggle.add_css_class("flat");
            manual_toggle.add_css_class("dsh-link-button");
            let revealer = Revealer::new();
            revealer.set_reveal_child(false);
            revealer.set_transition_type(gtk4::RevealerTransitionType::SlideDown);

            let manual_hint = muted(
                "粘贴 dsh web 的启动行（整行「dsh web: http://…/?token=…」或带 token 的网址）：",
            );
            let entry = Entry::new();
            entry.set_placeholder_text(Some("dsh web: http://127.0.0.1:3080/?token=…"));
            entry.set_width_chars(40);
            let save = Button::with_label("保存并连接");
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
            "已检测到 dsh-glance 设置插件。重启 dsh web 后，它会自动把最新启动行同步过来。"
        } else {
            "还没检测到 dsh-glance 设置插件：安装并重启 dsh web 后会自动同步启动行，也可以手动粘贴。"
        };
        self.plugin_hint.set_label(text);
        self.plugin_hint.set_visible(true);
    }

    fn show_error(&self, message: &str) {
        self.error.set_label(message);
        self.error.set_visible(true);
    }

    fn set_waiting(&self) {
        self.status.set_label("正在重新检测并尝试连接 dsh web…");
        self.spinner.set_visible(true);
        self.spinner.start();
    }

    fn save_manual(&self) {
        let text = self.entry.text().to_string();
        if text.trim().is_empty() {
            self.show_error("请先粘贴 dsh web 的启动行。");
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
                self.show_error(describe_auth_error(&error));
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
                self.status.set_label("已连接 dsh web");
            }
            BridgeSnapshot::Connecting { attempt } => {
                self.spinner.set_visible(true);
                self.spinner.start();
                let text = if *attempt == 0 {
                    "正在连接 dsh web…".to_owned()
                } else {
                    format!(
                        "正在连接 dsh web · 第 {attempt}/{} 次重试",
                        crate::retry::MAX_RETRIES
                    )
                };
                self.status.set_label(&text);
            }
            BridgeSnapshot::NeedsSetup(_) => {
                self.spinner.stop();
                self.spinner.set_visible(false);
                self.status
                    .set_label("尚未连接：还没有可用的 DSH 登录凭据或会话。");
            }
            BridgeSnapshot::Failed(reason) => {
                self.spinner.stop();
                self.spinner.set_visible(false);
                self.status.set_label(&format!("连接失败：{reason}"));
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
        card.append(&title("连接 DSH"));
        card.append(&muted(
            "dsh-glance 需要从 DSH 拿到启动行或已有会话才能连接。先让插件自动同步，或者手动粘贴一次启动行。",
        ));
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
    failed: Vec<(PluginId, String)>,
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
    repair_failed: RefCell<Vec<(String, String)>>,
    weak: Weak<Self>,
}

impl PluginStep {
    fn new(dsh_home: PathBuf) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let widget = Box::new(Orientation::Vertical, 12);
            widget.append(&title("安装插件与素材"));
            widget.append(&muted(
                "设置插件装进 DSH 的 web profile，用来在 DSH 设置页管理 dsh-glance 并自动同步启动行；桌宠素材直接从 npm 下载，不安装 dsh-pet 插件。现在不装/不下载，之后也可以补。",
            ));

            let mut rows = Vec::new();
            for id in PluginId::ALL {
                let row = Box::new(Orientation::Vertical, 4);
                let header = Box::new(Orientation::Horizontal, 10);
                let name = Label::new(Some(id.title()));
                name.add_css_class("dsh-plugin-name");
                name.set_halign(Align::Start);
                name.set_hexpand(true);
                let status = Label::new(Some("检测中…"));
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
                let description = muted(id.description());
                row.append(&header);
                row.append(&description);
                widget.append(&row);
                rows.push(PluginRow { id, switch, status });
            }

            let note = muted("");
            widget.append(&note);

            let spinner = Spinner::new();
            spinner.set_visible(false);
            let install = Button::with_label("开始安装与下载");
            install.add_css_class("suggested-action");
            install.add_css_class("pill");
            let repair = Button::with_label("清理损坏插件");
            repair.add_css_class("suggested-action");
            repair.add_css_class("pill");
            repair.set_visible(false);
            let recheck = Button::with_label("重新检测");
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
            let installed_label = if row.id == PluginId::Pet {
                "已下载"
            } else {
                "已安装"
            };
            if status.installed {
                row.switch.set_active(true);
                row.switch.set_sensitive(false);
                row.status.set_label(installed_label);
            } else if !environment.can_install(row.id) {
                row.switch.set_sensitive(false);
                row.status.set_label(if row.id == PluginId::Pet {
                    "无法定位素材目录"
                } else if environment.dsh_binary.is_some() {
                    "找不到本地插件目录"
                } else {
                    "未安装"
                });
            } else {
                row.switch.set_sensitive(true);
                row.status.set_label(if row.id == PluginId::Pet {
                    "未下载"
                } else {
                    "未安装"
                });
            }
        }
        let broken = !environment.broken_bundles.is_empty();
        let note = if broken {
            format!(
                "检测到已有插件 {} 的安装链接已损坏，DSH 无法添加新插件。点击「清理损坏插件」移除它们后即可继续安装。",
                environment.broken_bundles.join("、")
            )
        } else if environment.dsh_binary.is_none() {
            "没有找到 dsh 命令：无法自动安装设置插件；仍可下载桌宠素材，或跳到下一步手动粘贴启动行。".to_owned()
        } else if !environment.profile_exists {
            "还没找到 DSH 的 web profile；首次安装会由 dsh 自动创建。".to_owned()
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
                        self.show_summary(&message);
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
        self.summary.set_label("正在安装/下载所选内容…");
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
                                    detail: "安装失败：没有找到 dsh 命令".to_owned(),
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
                                        let _ = sender.send_blocking(InstallEvent::Progress {
                                            id: PluginId::Pet,
                                            label: format!("{done}/{total}"),
                                        });
                                    },
                                ) {
                                    Ok(files) => InstallOutcome {
                                        ok: true,
                                        detail: format!("{files} 个文件"),
                                    },
                                    Err(detail) => InstallOutcome {
                                        ok: false,
                                        detail: format!("下载失败：{detail}"),
                                    },
                                },
                                None => InstallOutcome {
                                    ok: false,
                                    detail: "下载失败：无法定位桌宠素材目录".to_owned(),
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
            self.show_summary(
                "没有找到 dsh 命令，无法自动清理损坏插件。可以跳到下一步手动粘贴启动行。",
            );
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
        self.show_summary("正在清理损坏插件…");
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
                        step.summary
                            .set_label(&format!("正在清理损坏插件「{name}」…"));
                    }
                    RepairEvent::Finished { name, outcome } => {
                        if outcome.ok {
                            log::info!("broken plugin removed: {name}");
                        } else {
                            log::warn!("broken plugin removal failed: {name}: {}", outcome.detail);
                            step.repair_failed.borrow_mut().push((name, outcome.detail));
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
            self.show_summary("已清理损坏插件。现在可以继续安装所选插件。");
        } else {
            let details: Vec<String> = failed
                .iter()
                .map(|(name, detail)| format!("「{name}」{detail}"))
                .collect();
            self.show_summary(&format!(
                "{}。可以修复后点「重新检测」，或下一步手动粘贴启动行。",
                details.join("；")
            ));
        }
        self.update_action_state();
    }

    fn on_install_started(&self, id: PluginId) {
        for row in &self.rows {
            if row.id == id {
                row.status.set_label(if id == PluginId::Pet {
                    "下载中…"
                } else {
                    "安装中…"
                });
            }
        }
        self.summary.set_label(&if id == PluginId::Pet {
            format!("正在下载「{}」…", id.title())
        } else {
            format!("正在安装「{}」…", id.title())
        });
    }

    fn on_install_progress(&self, id: PluginId, label: &str) {
        if id != PluginId::Pet {
            return;
        }
        self.summary
            .set_label(&format!("正在下载「{}」… {label}", id.title()));
    }

    fn on_install_finished(&self, id: PluginId, outcome: InstallOutcome) {
        for row in &self.rows {
            if row.id == id {
                row.status.set_label(match (id, outcome.ok) {
                    (PluginId::Pet, true) => "已下载",
                    (PluginId::Pet, false) => "下载失败",
                    (PluginId::Glance, true) => "已安装",
                    (PluginId::Glance, false) => "安装失败",
                });
            }
        }
        if outcome.ok {
            self.report.borrow_mut().installed.push(id);
            match id {
                PluginId::Glance => log::info!("plugin installed: {}", id.package()),
                PluginId::Pet => log::info!("pet assets downloaded"),
            }
        } else {
            log::warn!("setup item failed: {}: {}", id.package(), outcome.detail);
            self.report
                .borrow_mut()
                .failed
                .push((id, outcome.detail.clone()));
        }
    }

    fn on_install_done(&self) {
        self.installing.set(false);
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.refresh();
        let report = self.report.borrow().clone();
        if !report.failed.is_empty() {
            let failures: Vec<String> = report
                .failed
                .iter()
                .map(|(id, detail)| format!("「{}」{detail}", id.title()))
                .collect();
            self.show_summary(&format!(
                "{}。可以重新检测后重试，或下一步手动粘贴启动行。",
                failures.join("；")
            ));
        } else if !report.installed.is_empty() {
            let mut parts = Vec::new();
            if report.installed.contains(&PluginId::Glance) {
                parts.push("设置插件已安装，请重启 dsh web 让它生效并自动同步启动行。");
            }
            if report.installed.contains(&PluginId::Pet) {
                parts.push("桌宠素材已下载，原生桌宠已就绪。");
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
            welcome.append(&title("欢迎使用 dsh-glance"));
            welcome.append(&body(
                "dsh-glance 是 DeepSeek Harness（dsh web）的原生桌面伴侣：常驻的悬浮徽章或桌宠，加上一个按需打开的 WebView 主窗口。",
            ));
            welcome.append(&body(
                "接下来先安装需要的 DSH 插件，再连接 dsh web，最后认识一下桌面上的操作。",
            ));
            steps.add_named(&welcome, Some(STEP_PAGE_NAMES[0]));

            // 第 2 步：插件清单。
            steps.add_named(&plugin_step.widget, Some(STEP_PAGE_NAMES[1]));

            // 第 3 步：连接 DSH。
            let connect = Box::new(Orientation::Vertical, 12);
            connect.append(&title("连接 DSH"));
            connect.append(&muted(
                "插件装好后重启 dsh web，它会自动把启动行同步过来。如果暂时不方便安装插件，也可以在这里手动粘贴启动行。",
            ));
            connect.append(&connection.widget);
            steps.add_named(&connect, Some(STEP_PAGE_NAMES[2]));

            // 第 4 步：操作说明。
            let operations = Box::new(Orientation::Vertical, 10);
            operations.append(&title("桌面上的用法"));
            operations.append(&section("悬浮徽章 / 桌宠"));
            operations.append(&body(
                "· 左键短按：打开快捷输入面板；长按并拖动：移动位置\n· 右键：菜单（打开主窗口、快捷输入、立即重连、退出；桌宠另有重载配置）\n· 会话等回答、出错或完成时，会在悬浮窗旁弹出提醒条",
            ));
            operations.append(&section("托盘与主窗口"));
            operations.append(&body(
                "· 托盘菜单：打开主窗口、快捷输入、立即重连、退出\n· 关闭主窗口只是隐藏，进程继续常驻；空闲后自动释放 WebView 内存\n· Ctrl+W 隐藏主窗口，F5 / Ctrl+R 重新加载，Ctrl +/-/0 缩放",
            ));
            operations.append(&section("设置"));
            operations.append(&body(
                "· 装好 dsh-glance 设置插件后，在 DSH 的「设置 → 桌面伴侣」里调整参数\n· 桌宠素材也在同页的「桌宠」分组里一键下载，无需安装 dsh-pet 插件\n· 也可以直接编辑 ~/.config/dsh-glance/config.toml，保存后立即生效（启动项除外）",
            ));
            steps.add_named(&operations, Some(STEP_PAGE_NAMES[3]));

            // 第 5 步：完成。
            let done = Box::new(Orientation::Vertical, 12);
            done.append(&title("准备就绪"));
            let done_detail = body("");
            done_detail.set_max_width_chars(52);
            done.append(&done_detail);
            steps.add_named(&done, Some(STEP_PAGE_NAMES[4]));

            let back = Button::with_label("上一步");
            back.add_css_class("flat");
            let next = Button::with_label("下一步");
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
        self.step_label.set_label(&format!(
            "第 {} / {} 步 · {}",
            step + 1,
            STEPS.len(),
            STEPS[step.min(FINAL_STEP)]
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
                "进入 DSH"
            } else if step == FINAL_STEP {
                "完成"
            } else {
                "下一步"
            };
        self.next.set_label(label);
    }

    fn refresh_done(&self) {
        let text = match &*self.bridge.borrow() {
            BridgeSnapshot::Connected => {
                "已连接 dsh web，桌面伴侣已就绪。点击「进入 DSH」打开主窗口。"
            }
            _ => {
                "向导已完成。如果还没连上 dsh web，重启 dsh web，或点击完成后在连接页手动粘贴启动行即可。"
            }
        };
        self.done_detail.set_label(text);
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
    use super::{describe_auth_error, OnboardingPage, FINAL_STEP, STEPS};
    use crate::auth::AuthError;
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn auth_errors_are_explained_in_chinese_with_an_action() {
        let invalid = describe_auth_error(&AuthError::InvalidUrl);
        assert!(invalid.contains("启动行"), "{invalid}");
        let missing = describe_auth_error(&AuthError::Io {
            path: std::path::PathBuf::from("/tmp/launch-url"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        });
        assert!(missing.contains("无法保存启动行"), "{missing}");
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
            assert!(page.step_label.label().starts_with("第 1 / 5 步"));
            for expected in 1..=FINAL_STEP {
                page.next_step();
                assert_eq!(page.step.get(), expected);
            }
            assert_eq!(page.next.label().as_deref(), Some("完成"));
            page.next_step();
            assert_eq!(finishes.get(), 1, "the last step finishes the wizard");
            assert_eq!(STEPS.len(), 5);
        });
    }
}

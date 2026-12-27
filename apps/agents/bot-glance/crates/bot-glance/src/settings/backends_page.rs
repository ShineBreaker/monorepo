//! 页 1「后端与插件」：Alma 与 DSH / DS-Bot 的一键开关（自动安装/更新插件并校验连通）、
//! 默认 Bot 选择、端点高级覆盖、插件修复/卸载与快捷输入默认目标。

use super::model::{
    detection_summary, error_line, plugin_state_label, save_error_line, DefaultTargetMode,
    DetectTicket, RowCommandTracker,
};
use super::{
    connect_entry_save, heading_label, muted_label, open_with_default_app, page_shell,
    secondary_button, section_card,
};
use crate::backend_runtime::{
    backend_display_name, initial_prompt_target, prompt_target_label, BackendSnapshot,
    BackendStatusSnapshot, PromptTarget, RuntimeCommand, RuntimeOutcome,
};
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::backend::{BackendDetection, BackendId, BotProfile};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub struct BackendsPage {
    root: gtk4::Box,
    rows: Vec<Rc<BackendRow>>,
    target_auto: gtk4::Button,
    target_fixed: gtk4::Button,
    target_summary: gtk4::Label,
    page_error_box: gtk4::Box,
    page_error_label: gtk4::Label,
    page_retry: RefCell<Option<RuntimeCommand>>,
    last_snapshot: RefCell<BackendSnapshot>,
}

struct BackendRow {
    id: BackendId,
    card: gtk4::Box,
    summary: gtk4::Label,
    base_summary: RefCell<String>,
    spinner: gtk4::Spinner,
    switch: gtk4::Switch,
    error_box: gtk4::Box,
    error_label: gtk4::Label,
    retry_button: gtk4::Button,
    retry_command: Rc<RefCell<Option<RuntimeCommand>>>,
    default_bot_retry: Rc<RefCell<Option<String>>>,
    revealer: gtk4::Revealer,
    status_text: gtk4::Label,
    plugin_text: gtk4::Label,
    bots_box: gtk4::Box,
    resync_button: gtk4::Button,
    open_main_button: Option<gtk4::Button>,
    updating: Rc<Cell<bool>>,
    tracker: RefCell<RowCommandTracker>,
    probing: Cell<bool>,
}

impl BackendsPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        Rc::new_cyclic(|weak: &Weak<BackendsPage>| {
            let config = crate::current_config();
            let (root, content) = page_shell(
                &i18n::t("wt.settings.backends_title"),
                &i18n::t("wt.settings.backends_description"),
            );

            // 页面级错误条（ReloadConfig / DetectAll 等无单一后端归属的失败）。
            let page_error_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            page_error_box.add_css_class("dsh-settings-error-box");
            page_error_box.set_visible(false);
            let page_error_label = gtk4::Label::new(None);
            page_error_label.add_css_class("dsh-settings-error");
            page_error_label.set_xalign(0.0);
            page_error_label.set_wrap(true);
            let page_error_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let page_retry_button = secondary_button(&i18n::t("wt.settings.retry"));
            let page_logs_button = secondary_button(&i18n::t("wt.settings.view_logs"));
            page_error_actions.append(&page_retry_button);
            page_error_actions.append(&page_logs_button);
            page_error_box.append(&page_error_label);
            page_error_box.append(&page_error_actions);
            content.append(&page_error_box);

            let rows = vec![
                build_row(weak.clone(), BackendId::Alma, &config, Rc::clone(&updating)),
                build_row(weak.clone(), BackendId::Dsh, &config, Rc::clone(&updating)),
            ];
            for row in &rows {
                content.append(&row.card);
            }

            // 底部：快捷输入默认目标分段选择。
            let target_card = section_card();
            target_card.append(&heading_label(&i18n::t("wt.settings.default_target_title")));
            target_card.append(&muted_label(&i18n::t("wt.settings.default_target_help")));
            let segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            segmented.add_css_class("dsh-segmented");
            segmented.set_halign(gtk4::Align::Start);
            let target_auto =
                gtk4::Button::with_label(&i18n::t("wt.settings.target_follow_recent"));
            let target_fixed = gtk4::Button::with_label(&i18n::t("wt.settings.target_fixed_bot"));
            segmented.append(&target_auto);
            segmented.append(&target_fixed);
            let target_summary = muted_label("");
            target_summary.set_visible(false);
            target_card.append(&segmented);
            target_card.append(&target_summary);
            content.append(&target_card);

            let page = Self {
                root: root.clone(),
                rows,
                target_auto,
                target_fixed,
                target_summary,
                page_error_box,
                page_error_label,
                page_retry: RefCell::new(None),
                last_snapshot: RefCell::new(BackendSnapshot::default()),
            };

            {
                let weak = weak.clone();
                page.target_auto.connect_clicked(move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.set_target_mode(DefaultTargetMode::FollowRecent);
                    }
                });
            }
            {
                let weak = weak.clone();
                page.target_fixed.connect_clicked(move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.set_target_mode(DefaultTargetMode::FixedBot);
                    }
                });
            }
            {
                let weak = weak.clone();
                let page_error_box = page.page_error_box.clone();
                page_retry_button.connect_clicked(move |_| {
                    if let Some(page) = weak.upgrade() {
                        let command = page.page_retry.borrow().clone();
                        if let Some(command) = command {
                            page.dispatch_command(command);
                        }
                        page_error_box.set_visible(false);
                    }
                });
            }
            page_logs_button.connect_clicked(move |_| open_log_dir());
            page.refresh_target_section(&config);
            page
        })
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    fn row(&self, id: BackendId) -> Option<&Rc<BackendRow>> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// 页面显示 / 手动刷新：不锁定单行开关，记录当前代际后发起全局探测。
    pub fn refresh(self: &Rc<Self>) {
        for row in &self.rows {
            row.hide_error();
        }
        self.dispatch_command(RuntimeCommand::DetectAll);
    }

    fn dispatch_command(self: &Rc<Self>, command: RuntimeCommand) {
        let Some(runtime) = crate::runtime() else {
            self.show_page_error(&i18n::t("wt.settings.runtime_unavailable"), None);
            return;
        };
        let loading = match &command {
            RuntimeCommand::EnableBackend(_) => i18n::t("wt.settings.enabling"),
            RuntimeCommand::DisableBackend(_) => i18n::t("wt.settings.disabling"),
            RuntimeCommand::ResyncPlugin(_) => i18n::t("wt.settings.resyncing"),
            RuntimeCommand::UninstallPlugin(_) => i18n::t("wt.settings.uninstalling"),
            RuntimeCommand::DetectAll => i18n::t("wt.settings.detecting"),
            RuntimeCommand::ListAllBots => i18n::t("wt.settings.loading_bots"),
            RuntimeCommand::ReloadConfig => i18n::t("wt.settings.reloading"),
        };
        let mut row_generation = None;
        let mut detect_tickets = Vec::new();
        match backend_of_command(&command) {
            Some(id) => {
                if let Some(row) = self.row(id) {
                    row.hide_error();
                    let generation = row.tracker.borrow_mut().begin_command();
                    row_generation = Some((id, generation));
                    row.set_loading(true, &loading);
                    *row.retry_command.borrow_mut() = Some(command.clone());
                    *row.default_bot_retry.borrow_mut() = None;
                }
            }
            None => {
                for row in &self.rows {
                    detect_tickets.push((row.id, row.tracker.borrow().begin_global_detect()));
                    row.set_probing(true, &loading);
                }
            }
        }
        let weak = Rc::downgrade(self);
        let command_for_callback = command.clone();
        let callback: Rc<dyn Fn(RuntimeOutcome)> = Rc::new(move |outcome| {
            if let Some(page) = weak.upgrade() {
                page.finish_command(
                    &command_for_callback,
                    outcome,
                    row_generation,
                    detect_tickets.clone(),
                );
            }
        });
        runtime.dispatch(command, callback);
    }

    fn finish_command(
        self: &Rc<Self>,
        command: &RuntimeCommand,
        outcome: RuntimeOutcome,
        row_generation: Option<(BackendId, u64)>,
        detect_tickets: Vec<(BackendId, DetectTicket)>,
    ) {
        let config = crate::current_config();
        match row_generation {
            Some((id, generation)) => {
                let Some(row) = self.row(id) else {
                    return;
                };
                if !row.tracker.borrow_mut().finish_command(generation) {
                    return;
                }
                row.set_loading(false, "");
                row.probing.set(false);
                if let Some(status) = outcome.snapshot.status(id) {
                    self.record_status(status);
                    row.apply(self, status, &config);
                }
                if let Some(error) = outcome.error {
                    *row.retry_command.borrow_mut() = Some(command.clone());
                    row.show_error(&error_line(&error));
                } else {
                    row.hide_error();
                    self.page_error_box.set_visible(false);
                }
            }
            None => {
                for row in &self.rows {
                    let ticket = detect_tickets
                        .iter()
                        .find(|(row_id, _)| *row_id == row.id)
                        .map(|(_, ticket)| *ticket);
                    row.set_probing(false, "");
                    let accepted = ticket
                        .is_some_and(|ticket| row.tracker.borrow().accepts_global_detect(ticket));
                    if accepted {
                        if let Some(status) = outcome.snapshot.status(row.id) {
                            self.record_status(status);
                            row.apply(self, status, &config);
                        }
                    }
                }
                if let Some(error) = outcome.error {
                    self.show_page_error(&error_line(&error), Some(command.clone()));
                } else {
                    self.page_error_box.set_visible(false);
                    let target = backend_of_command(command);
                    for row in &self.rows {
                        if target.is_none() || target == Some(row.id) {
                            row.hide_error();
                        }
                    }
                }
            }
        }
        self.refresh_target_section(&config);
    }

    fn record_status(&self, status: &BackendStatusSnapshot) {
        let mut snapshot = self.last_snapshot.borrow_mut();
        if let Some(existing) = snapshot
            .statuses
            .iter_mut()
            .find(|entry| entry.id == status.id)
        {
            *existing = status.clone();
        } else {
            snapshot.statuses.push(status.clone());
        }
    }

    fn refresh_default_bot_pickers(self: &Rc<Self>) {
        let config = crate::current_config();
        let snapshot = self.last_snapshot.borrow().clone();
        for row in &self.rows {
            if let Some(status) = snapshot.status(row.id) {
                row.refresh_bot_picker(self, status, &config);
            }
        }
    }

    fn show_page_error(&self, text: &str, retry: Option<RuntimeCommand>) {
        self.page_error_label.set_label(text);
        self.page_error_box.set_visible(true);
        *self.page_retry.borrow_mut() = retry;
    }

    fn select_default_bot(self: &Rc<Self>, backend: BackendId, bot_id: String) {
        if let Some(row) = self.row(backend) {
            row.hide_error();
        }
        match crate::update_config(|config| {
            config.backends.default_backend = backend.as_str().to_owned();
            config.backends.default_bot_id = bot_id.clone();
        }) {
            Ok(_) => {
                if let Some(runtime) = crate::runtime() {
                    runtime.select_prompt_target(PromptTarget::Bot { backend, bot_id });
                }
                self.refresh_default_bot_pickers();
                let config = crate::current_config();
                self.refresh_target_section(&config);
            }
            Err(detail) => {
                let text = save_error_line(&i18n::t("wt.settings.default_bot_label"), &detail);
                if let Some(row) = self.row(backend) {
                    *row.retry_command.borrow_mut() = None;
                    *row.default_bot_retry.borrow_mut() = Some(bot_id);
                    row.show_error(&text);
                }
            }
        }
    }

    /// 分段选择「跟随最近活跃 Bot / 固定默认 Bot」。
    fn set_target_mode(self: &Rc<Self>, mode: DefaultTargetMode) {
        let config = crate::current_config();
        match mode {
            DefaultTargetMode::FollowRecent => {
                match crate::update_config(|config| {
                    config.backends.default_backend.clear();
                    config.backends.default_bot_id.clear();
                }) {
                    Ok(_) => {
                        if let Some(runtime) = crate::runtime() {
                            runtime.select_prompt_target(PromptTarget::Auto);
                        }
                        self.page_error_box.set_visible(false);
                    }
                    Err(detail) => {
                        self.show_page_error(
                            &save_error_line(&i18n::t("wt.settings.default_target_title"), &detail),
                            None,
                        );
                    }
                }
            }
            DefaultTargetMode::FixedBot => {
                // 已有固定目标就保持；否则从已连接后端的第一个 Bot 里选一个。
                if matches!(initial_prompt_target(&config), PromptTarget::Bot { .. }) {
                    return;
                }
                let snapshot = self.last_snapshot.borrow().clone();
                let candidate = snapshot.statuses.iter().find_map(|status| {
                    (status.enabled).then(|| {
                        status
                            .bots
                            .first()
                            .map(|bot| (status.id, bot.bot_id.clone()))
                    })?
                });
                match candidate {
                    Some((backend, bot_id)) => self.select_default_bot(backend, bot_id),
                    None => {
                        self.target_summary
                            .set_label(&i18n::t("wt.settings.target_pick_bot_first"));
                        self.target_summary.set_visible(true);
                        return;
                    }
                }
            }
        }
        let config = crate::current_config();
        self.refresh_target_section(&config);
    }

    fn refresh_target_section(&self, config: &crate::config::Config) {
        let mode = DefaultTargetMode::from_config_values(
            &config.backends.default_backend,
            &config.backends.default_bot_id,
        );
        if mode == DefaultTargetMode::FollowRecent {
            self.target_auto.add_css_class("is-active");
            self.target_fixed.remove_css_class("is-active");
        } else {
            self.target_auto.remove_css_class("is-active");
            self.target_fixed.add_css_class("is-active");
        }
        let all_bots: Vec<BotProfile> = self
            .last_snapshot
            .borrow()
            .statuses
            .iter()
            .flat_map(|status| status.bots.iter().cloned())
            .collect();
        let target = initial_prompt_target(config);
        let text = match &target {
            // 跟随最近活跃：分段按钮本身已表达当前模式，不再重复展示同一行文案。
            PromptTarget::Auto if mode == DefaultTargetMode::FollowRecent => None,
            PromptTarget::Auto => Some(i18n::t("wt.settings.target_pick_bot_first")),
            PromptTarget::Bot { .. } => Some(prompt_target_label(&target, &all_bots)),
        };
        match text {
            Some(text) => {
                self.target_summary.set_label(&text);
                self.target_summary.set_visible(true);
            }
            None => {
                self.target_summary.set_label("");
                self.target_summary.set_visible(false);
            }
        }
    }
}

impl BackendRow {
    fn apply(
        self: &Rc<Self>,
        page: &Rc<BackendsPage>,
        status: &BackendStatusSnapshot,
        config: &crate::config::Config,
    ) {
        row_apply_widgets(self, page, status, config);
    }

    fn set_loading(&self, loading: bool, text: &str) {
        self.spinner.set_visible(loading);
        if loading {
            self.spinner.start();
            self.summary.set_label(text);
        } else {
            self.spinner.stop();
            if !self.probing.get() {
                let base = self.base_summary.borrow();
                self.summary
                    .set_label(if base.is_empty() { "" } else { &base });
            }
        }
        self.switch.set_sensitive(!loading);
        self.resync_button.set_sensitive(!loading);
        if let Some(button) = &self.open_main_button {
            button.set_sensitive(!loading);
        }
    }

    /// 全局探测的忙碌状态：不锁单行开关，也不覆盖正在进行的单行命令显示。
    fn set_probing(&self, probing: bool, text: &str) {
        self.probing.set(probing);
        let command_loading = self.tracker.borrow().is_loading();
        if probing {
            if !command_loading {
                self.spinner.set_visible(true);
                self.spinner.start();
                self.summary.set_label(text);
            }
        } else if !command_loading {
            self.spinner.stop();
            self.spinner.set_visible(false);
            let base = self.base_summary.borrow();
            self.summary
                .set_label(if base.is_empty() { "" } else { &base });
        }
    }

    fn hide_error(&self) {
        self.error_box.set_visible(false);
    }

    fn show_error(&self, text: &str) {
        self.error_label.set_label(text);
        self.error_box.set_visible(true);
        let has_retry =
            self.retry_command.borrow().is_some() || self.default_bot_retry.borrow().is_some();
        self.retry_button.set_visible(has_retry);
    }

    fn refresh_bot_picker(
        self: &Rc<Self>,
        page: &Rc<BackendsPage>,
        status: &BackendStatusSnapshot,
        config: &crate::config::Config,
    ) {
        while let Some(child) = self.bots_box.first_child() {
            self.bots_box.remove(&child);
        }
        if !status.enabled || !matches!(status.detection, BackendDetection::Ready { .. }) {
            return;
        }
        if status.bots.is_empty() {
            let label = muted_label(&i18n::t("wt.settings.no_bots"));
            self.bots_box.append(&label);
            return;
        }
        let selected = config.backends.default_backend.trim() == self.id.as_str()
            && !config.backends.default_bot_id.trim().is_empty();
        if status.bots.len() <= 5 {
            for bot in &status.bots {
                let label = if bot.name.trim().is_empty() {
                    bot.bot_id.clone()
                } else {
                    bot.name.clone()
                };
                let button = gtk4::Button::with_label(&label);
                button.add_css_class("dsh-chip-token");
                if selected && config.backends.default_bot_id.trim() == bot.bot_id {
                    button.add_css_class("is-selected");
                }
                button.update_property(&[gtk4::accessible::Property::Label(&label)]);
                let page = Rc::downgrade(page);
                let backend = self.id;
                let bot_id = bot.bot_id.clone();
                button.connect_clicked(move |_| {
                    if let Some(page) = page.upgrade() {
                        page.select_default_bot(backend, bot_id.clone());
                    }
                });
                self.bots_box.append(&button);
            }
            return;
        }
        // 超过 5 个平铺按钮改为下拉，避免把行撑宽。
        let names: Vec<&str> = status
            .bots
            .iter()
            .map(|bot| {
                if bot.name.trim().is_empty() {
                    bot.bot_id.as_str()
                } else {
                    bot.name.as_str()
                }
            })
            .collect();
        let dropdown = gtk4::DropDown::from_strings(&names);
        let active = status
            .bots
            .iter()
            .position(|bot| selected && config.backends.default_bot_id.trim() == bot.bot_id)
            .unwrap_or(0);
        dropdown.set_selected(active as u32);
        let page = Rc::downgrade(page);
        let backend = self.id;
        let bot_ids: Vec<String> = status.bots.iter().map(|bot| bot.bot_id.clone()).collect();
        dropdown.connect_selected_notify(move |dropdown| {
            let Some(bot_id) = bot_ids.get(dropdown.selected() as usize).cloned() else {
                return;
            };
            if let Some(page) = page.upgrade() {
                page.select_default_bot(backend, bot_id);
            }
        });
        self.bots_box.append(&dropdown);
    }
}

fn row_apply_widgets(
    row: &Rc<BackendRow>,
    page: &Rc<BackendsPage>,
    status: &BackendStatusSnapshot,
    config: &crate::config::Config,
) {
    row.updating.set(true);
    row.switch.set_active(status.enabled);
    row.updating.set(false);
    row.spinner.set_visible(false);
    row.spinner.stop();
    row.switch.set_sensitive(true);
    row.resync_button.set_sensitive(true);
    let summary = detection_summary(&status.detection, status.enabled);
    *row.base_summary.borrow_mut() = summary.clone();
    row.probing.set(false);
    row.summary.set_label(&summary);
    row.revealer.set_reveal_child(status.enabled);
    row.status_text.set_label(&summary);
    row.plugin_text
        .set_label(&plugin_state_label(status.plugin_state));
    if let Some(button) = &row.open_main_button {
        button.set_visible(row.id == BackendId::Dsh && status.enabled);
        button.set_sensitive(status.enabled);
    }
    row.refresh_bot_picker(page, status, config);
}

fn build_row(
    page: Weak<BackendsPage>,
    id: BackendId,
    config: &crate::config::Config,
    updating: Rc<Cell<bool>>,
) -> Rc<BackendRow> {
    let card = section_card();
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    top.add_css_class("dsh-settings-row");
    top.add_css_class("dsh-settings-switch-row");
    top.set_valign(gtk4::Align::Center);

    let name_text = backend_display_name(id);
    let name = gtk4::Label::new(Some(name_text));
    name.add_css_class("dsh-settings-heading");
    name.set_xalign(0.0);

    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    spinner.set_size_request(16, 16);
    spinner.add_css_class("dsh-settings-spinner");

    let summary = gtk4::Label::new(Some(&i18n::t("wt.settings.backend_probing")));
    summary.add_css_class("dsh-settings-muted");
    summary.set_xalign(0.0);
    summary.set_hexpand(true);
    summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    summary.set_width_chars(30);
    summary.set_max_width_chars(44);

    let switch = gtk4::Switch::new();
    switch.add_css_class("dsh-settings-switch");
    switch.set_valign(gtk4::Align::Center);
    switch.set_active(backend_enabled(config, id));
    switch.update_property(&[gtk4::accessible::Property::Label(name_text)]);

    top.append(&name);
    top.append(&spinner);
    top.append(&summary);
    top.append(&switch);
    card.append(&top);

    // 失败三要素原位报错：什么失败 + 具体原因（error_label）+ 下一步（重试 / 查看日志）。
    let error_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    error_box.add_css_class("dsh-settings-error-box");
    error_box.set_visible(false);
    let error_label = gtk4::Label::new(None);
    error_label.add_css_class("dsh-settings-error");
    error_label.set_xalign(0.0);
    error_label.set_wrap(true);
    error_label.set_hexpand(true);
    let error_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let retry_button = secondary_button(&i18n::t("wt.settings.retry"));
    let logs_button = secondary_button(&i18n::t("wt.settings.view_logs"));
    error_actions.append(&retry_button);
    error_actions.append(&logs_button);
    error_box.append(&error_label);
    error_box.append(&error_actions);
    card.append(&error_box);

    // 开启后平滑展开的详情区。
    let revealer = gtk4::Revealer::new();
    revealer.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    revealer.set_transition_duration(180);
    revealer.set_reveal_child(backend_enabled(config, id));
    let details = gtk4::Box::new(gtk4::Orientation::Vertical, 10);

    let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    status_row.add_css_class("dsh-settings-status-row");
    let status_icon = icons::widget(Icon::Bot, 14);
    status_icon.set_valign(gtk4::Align::Center);
    let status_text = gtk4::Label::new(None);
    status_text.add_css_class("dsh-settings-body");
    status_text.set_xalign(0.0);
    status_text.set_wrap(true);
    status_row.append(&status_icon);
    status_row.append(&status_text);
    details.append(&status_row);

    let plugin_text = muted_label("");
    details.append(&plugin_text);

    details.append(&muted_label(&i18n::t("wt.settings.default_bot_label")));
    let bots_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    bots_box.add_css_class("dsh-settings-actions");
    details.append(&bots_box);

    let buttons_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let resync_button = secondary_button(&i18n::t("wt.settings.resync_plugin"));
    buttons_row.append(&resync_button);
    let open_main_button = if id == BackendId::Dsh && cfg!(feature = "dsh-webview") {
        let button = secondary_button(&i18n::t("wt.settings.open_dsh_main"));
        button.set_visible(false);
        buttons_row.append(&button);
        Some(button)
    } else {
        None
    };
    details.append(&buttons_row);

    // 单层「高级」折叠区。
    let advanced = gtk4::Expander::new(Some(&i18n::t("wt.settings.advanced")));
    let advanced_body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    match id {
        BackendId::Alma => {
            let label = muted_label(&i18n::t("wt.settings.alma_url_label"));
            let entry = gtk4::Entry::new();
            entry.add_css_class("dsh-settings-entry");
            entry.set_text(&config.backends.alma.url);
            entry.set_placeholder_text(Some(&i18n::t("wt.settings.alma_url_placeholder")));
            let error = gtk4::Label::new(None);
            error.add_css_class("dsh-settings-error");
            error.set_xalign(0.0);
            error.set_wrap(true);
            error.set_visible(false);
            advanced_body.append(&label);
            advanced_body.append(&entry);
            advanced_body.append(&error);
            wire_alma_url_entry(page.clone(), &entry, &error);
        }
        BackendId::Dsh => {
            let home_label = muted_label(&i18n::t("wt.settings.dsh_home_label"));
            let home_entry = gtk4::Entry::new();
            home_entry.add_css_class("dsh-settings-entry");
            home_entry.set_text(&config.dsh.home.display().to_string());
            home_entry.set_placeholder_text(Some(&i18n::t("wt.settings.dsh_home_placeholder")));
            let home_error = gtk4::Label::new(None);
            home_error.add_css_class("dsh-settings-error");
            home_error.set_xalign(0.0);
            home_error.set_wrap(true);
            home_error.set_visible(false);
            advanced_body.append(&home_label);
            advanced_body.append(&home_entry);
            advanced_body.append(&home_error);
            wire_dsh_home_entry(page.clone(), &home_entry, &home_error);

            let launch_label = muted_label(&i18n::t("wt.settings.launch_url_label"));
            let launch_entry = gtk4::Entry::new();
            launch_entry.add_css_class("dsh-settings-entry");
            launch_entry.set_placeholder_text(Some(&i18n::t("wt.settings.launch_url_placeholder")));
            let save_launch = secondary_button(&i18n::t("wt.settings.launch_url_save"));
            let launch_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            launch_row.append(&launch_entry);
            launch_row.append(&save_launch);
            let launch_err = gtk4::Label::new(None);
            launch_err.add_css_class("dsh-settings-error");
            launch_err.set_xalign(0.0);
            launch_err.set_wrap(true);
            launch_err.set_visible(false);
            advanced_body.append(&launch_label);
            advanced_body.append(&launch_row);
            advanced_body.append(&launch_err);
            {
                let entry = launch_entry.clone();
                let err = launch_err.clone();
                save_launch.connect_clicked(move |_| {
                    let text = entry.text();
                    match crate::auth::save_launch_url(&text) {
                        Ok(_) => {
                            entry.set_text("");
                            err.set_visible(false);
                            if let Some(runtime) = crate::runtime() {
                                runtime.reconnect_dsh();
                            }
                        }
                        Err(error) => {
                            err.set_label(&i18n::t_args(
                                "wt.settings.launch_url_failed",
                                &[("reason", &error.to_string())],
                            ));
                            err.set_visible(true);
                        }
                    }
                });
            }
            connect_entry_save(&launch_entry, {
                let button = save_launch.clone();
                move || button.emit_clicked()
            });
        }
    }
    let uninstall_button = secondary_button(&i18n::t("wt.settings.uninstall_plugin"));
    uninstall_button.add_css_class("dsh-settings-danger");
    advanced_body.append(&uninstall_button);
    advanced.set_child(Some(&advanced_body));
    details.append(&advanced);
    revealer.set_child(Some(&details));
    card.append(&revealer);

    let retry_command: Rc<RefCell<Option<RuntimeCommand>>> = Rc::new(RefCell::new(None));
    let default_bot_retry: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    {
        let page = page.clone();
        let updating = Rc::clone(&updating);
        switch.connect_active_notify(move |switch| {
            if updating.get() {
                return;
            }
            let Some(page) = page.upgrade() else {
                return;
            };
            let active = switch.is_active();
            let command = if active {
                RuntimeCommand::EnableBackend(id)
            } else {
                RuntimeCommand::DisableBackend(id)
            };
            page.dispatch_command(command.clone());
        });
    }
    {
        let page = page.clone();
        let retry_command = Rc::clone(&retry_command);
        let default_bot_retry = Rc::clone(&default_bot_retry);
        retry_button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                let command = retry_command.borrow().clone();
                if let Some(command) = command {
                    page.dispatch_command(command);
                } else if let Some(bot_id) = default_bot_retry.borrow().clone() {
                    page.select_default_bot(id, bot_id);
                }
            }
        });
    }
    logs_button.connect_clicked(move |_| open_log_dir());
    {
        let page = page.clone();
        resync_button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                page.dispatch_command(RuntimeCommand::ResyncPlugin(id));
            }
        });
    }
    if let Some(button) = &open_main_button {
        button.connect_clicked(move |_| crate::open_dsh_main_window());
    }
    {
        let page = page.clone();
        uninstall_button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                let parent = page.root.root().and_downcast::<gtk4::Window>();
                page.confirm_uninstall(id, parent);
            }
        });
    }

    Rc::new(BackendRow {
        id,
        card,
        summary,
        base_summary: RefCell::new(String::new()),
        spinner,
        switch,
        error_box,
        error_label,
        retry_button,
        retry_command,
        default_bot_retry,
        revealer,
        status_text,
        plugin_text,
        bots_box,
        resync_button,
        open_main_button,
        updating,
        tracker: RefCell::new(RowCommandTracker::default()),
        probing: Cell::new(false),
    })
}

impl BackendsPage {
    fn confirm_uninstall(self: &Rc<Self>, id: BackendId, parent: Option<gtk4::Window>) {
        let title_text = i18n::t_args(
            "wt.settings.uninstall_confirm_title",
            &[("backend", backend_display_name(id))],
        );
        let dialog = gtk4::Window::new();
        dialog.set_title(Some(&title_text));
        dialog.set_modal(true);
        dialog.set_resizable(false);
        dialog.set_default_size(380, -1);
        dialog.add_css_class("dsh-settings-window");
        if let Some(parent) = parent.as_ref() {
            dialog.set_transient_for(Some(parent));
        }
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        root.add_css_class("dsh-settings-dialog");
        root.append(&heading_label(&title_text));
        root.append(&super::body_label(&i18n::t(
            "wt.settings.uninstall_confirm_detail",
        )));
        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        actions.set_halign(gtk4::Align::End);
        let cancel = secondary_button(&i18n::t("wt.settings.cancel"));
        let confirm = secondary_button(&i18n::t("wt.settings.uninstall_action"));
        confirm.add_css_class("dsh-settings-danger");
        actions.append(&cancel);
        actions.append(&confirm);
        root.append(&actions);
        dialog.set_child(Some(&root));
        // 默认焦点与 Enter 都落在「取消」；Esc 也取消，避免误触高危操作。
        dialog.set_default_widget(Some(&cancel));
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(move |controller, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                if let Some(dialog) = controller
                    .widget()
                    .and_then(|widget| widget.downcast::<gtk4::Window>().ok())
                {
                    dialog.destroy();
                }
                gtk4::glib::Propagation::Stop
            } else {
                gtk4::glib::Propagation::Proceed
            }
        });
        dialog.add_controller(keys);
        cancel.connect_clicked(move |button| {
            if let Some(dialog) = button.root().and_downcast::<gtk4::Window>() {
                dialog.destroy();
            }
        });
        {
            let weak = Rc::downgrade(self);
            confirm.connect_clicked(move |button| {
                if let Some(dialog) = button.root().and_downcast::<gtk4::Window>() {
                    dialog.destroy();
                }
                if let Some(page) = weak.upgrade() {
                    page.dispatch_command(RuntimeCommand::UninstallPlugin(id));
                }
            });
        }
        dialog.present();
        cancel.grab_focus();
    }
}

fn wire_alma_url_entry(page: Weak<BackendsPage>, entry: &gtk4::Entry, error: &gtk4::Label) {
    {
        let error = error.clone();
        entry.connect_changed(move |_| error.set_visible(false));
    }
    let save = {
        let page = page.clone();
        let entry = entry.clone();
        let error = error.clone();
        move || {
            let text = entry.text();
            match super::model::validate_loopback_url(&text) {
                Err(message) => {
                    error.set_label(&message);
                    error.set_visible(true);
                }
                Ok(normalized) => {
                    error.set_visible(false);
                    let config = crate::current_config();
                    if config.backends.alma.url.trim().trim_end_matches('/')
                        == normalized.trim_end_matches('/')
                    {
                        return;
                    }
                    match crate::update_config(|config| {
                        config.backends.alma.url = normalized.clone();
                    }) {
                        Ok(_) => {
                            if let Some(page) = page.upgrade() {
                                page.dispatch_command(RuntimeCommand::ReloadConfig);
                            }
                        }
                        Err(detail) => {
                            error.set_label(&save_error_line(
                                &i18n::t("wt.settings.alma_url_label"),
                                &detail,
                            ));
                            error.set_visible(true);
                        }
                    }
                }
            }
        }
    };
    connect_entry_save(entry, save.clone());
    let focus = gtk4::EventControllerFocus::new();
    focus.connect_leave(move |_| save());
    entry.add_controller(focus);
}

fn wire_dsh_home_entry(page: Weak<BackendsPage>, entry: &gtk4::Entry, error: &gtk4::Label) {
    {
        let error = error.clone();
        entry.connect_changed(move |_| error.set_visible(false));
    }
    let save = {
        let page = page.clone();
        let entry = entry.clone();
        let error = error.clone();
        move || {
            let text = entry.text();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                error.set_label(&i18n::t("wt.settings.dsh_home_invalid"));
                error.set_visible(true);
                return;
            }
            let config = crate::current_config();
            if config.dsh.home.display().to_string() == trimmed {
                return;
            }
            match crate::update_config(|config| {
                config.dsh.home = std::path::PathBuf::from(trimmed);
            }) {
                Ok(_) => {
                    error.set_visible(false);
                    if let Some(page) = page.upgrade() {
                        page.dispatch_command(RuntimeCommand::ReloadConfig);
                    }
                }
                Err(detail) => {
                    error.set_label(&save_error_line(
                        &i18n::t("wt.settings.dsh_home_label"),
                        &detail,
                    ));
                    error.set_visible(true);
                }
            }
        }
    };
    connect_entry_save(entry, save.clone());
    let focus = gtk4::EventControllerFocus::new();
    focus.connect_leave(move |_| save());
    entry.add_controller(focus);
}

fn backend_enabled(config: &crate::config::Config, id: BackendId) -> bool {
    match id {
        BackendId::Dsh => config.backends.dsh.enabled,
        BackendId::Alma => config.backends.alma.enabled,
    }
}

fn backend_of_command(command: &RuntimeCommand) -> Option<BackendId> {
    match command {
        RuntimeCommand::EnableBackend(id)
        | RuntimeCommand::DisableBackend(id)
        | RuntimeCommand::ResyncPlugin(id)
        | RuntimeCommand::UninstallPlugin(id) => Some(*id),
        RuntimeCommand::DetectAll | RuntimeCommand::ListAllBots | RuntimeCommand::ReloadConfig => {
            None
        }
    }
}

fn open_log_dir() {
    let Some(dir) = crate::logging::state_dir() else {
        log::warn!("log directory is unavailable");
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    open_with_default_app(&dir);
}

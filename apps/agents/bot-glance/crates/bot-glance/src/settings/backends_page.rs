//! 页 1「后端与插件」：Alma 与 DSH / DS-Bot 的一键开关（自动安装/更新插件并校验连通）、
//! 卡片内状态胶囊、可用 Bot 流式选择、始终可达的连接与高级设置，以及统一快捷输入默认目标。

use super::model::{
    detection_summary, error_line, plugin_action_label, plugin_state_label, save_error_line,
    status_badge, DefaultTargetMode, DetectTicket, RowCommandTracker, StatusBadgeKind,
};
use super::{
    body_label, connect_entry_save, field_label, flow_box, heading_label, icon_tile, muted_label,
    open_with_default_app, page_shell_with_action, row_divider, secondary_button, section_card,
    section_header, selectable_chip, settings_entry, settings_switch, texture_preview,
};
use crate::backend_runtime::{
    initial_prompt_target, prompt_target_label, BackendSnapshot, BackendStatusSnapshot,
    PromptTarget, RuntimeCommand, RuntimeOutcome,
};
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::backend::{BackendDetection, BackendId, BotProfile, PluginState};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub struct BackendsPage {
    root: gtk4::Box,
    rows: Vec<Rc<BackendRow>>,
    target_card: gtk4::Box,
    target_auto: gtk4::Button,
    target_fixed: gtk4::Button,
    target_fixed_box: gtk4::Box,
    target_fixed_flow: gtk4::FlowBox,
    target_summary: gtk4::Label,
    page_error_box: gtk4::Box,
    page_error_label: gtk4::Label,
    page_retry: RefCell<Option<RuntimeCommand>>,
    last_snapshot: RefCell<BackendSnapshot>,
    refresh_button: gtk4::Button,
    global_inflight: Cell<u32>,
}

struct BackendRow {
    id: BackendId,
    card: gtk4::Box,
    status_pill: gtk4::Label,
    last_badge: RefCell<(StatusBadgeKind, String)>,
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
    plugin_text: gtk4::Label,
    bots_flow: gtk4::FlowBox,
    bots_empty: gtk4::Label,
    reconnect_button: gtk4::Button,
    resync_button: gtk4::Button,
    open_main_button: Option<gtk4::Button>,
    advanced: gtk4::Expander,
    uninstall_button: gtk4::Button,
    updating: Rc<Cell<bool>>,
    tracker: RefCell<RowCommandTracker>,
    probing: Cell<bool>,
}

impl BackendsPage {
    pub fn new() -> Rc<Self> {
        let updating = Rc::new(Cell::new(false));
        let initial_config = crate::current_config();
        let mut backend_ids = vec![BackendId::Alma, BackendId::Dsh];
        if let Some(runtime) = crate::runtime() {
            for id in runtime.manager().backends() {
                if !backend_ids.contains(&id) {
                    backend_ids.push(id);
                }
            }
        }
        let page = Rc::new_cyclic(|weak: &Weak<BackendsPage>| {
            let config = &initial_config;
            let refresh_label = i18n::t("wt.settings.refresh_all");
            let refresh_button =
                icons::pill_button(Icon::Refresh, &refresh_label, "dsh-btn-secondary");
            refresh_button.set_tooltip_text(Some(&i18n::t("wt.settings.refresh_all_tooltip")));
            refresh_button.update_property(&[gtk4::accessible::Property::Label(&refresh_label)]);
            let (root, content) = page_shell_with_action(
                Icon::Plug,
                &i18n::t("wt.settings.backends_title"),
                &i18n::t("wt.settings.backends_description"),
                &refresh_button,
            );

            // 页面级错误条（DetectAll 等无单一后端归属的失败）。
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

            let rows: Vec<_> = backend_ids
                .iter()
                .map(|id| build_row(weak.clone(), *id, config, Rc::clone(&updating)))
                .collect();
            for row in &rows {
                content.append(&row.card);
            }

            // 底部：快捷输入默认目标（至少启用 1 个后端时呈现，固定模式直接平铺全部已连通 Bot）。
            let target_card = section_card();
            target_card.append(&section_header(
                Icon::Target,
                &i18n::t("wt.settings.default_target_title"),
                Some(&i18n::t("wt.settings.default_target_help")),
            ));
            let segmented = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            segmented.add_css_class("dsh-segmented");
            segmented.set_halign(gtk4::Align::Start);
            let target_auto =
                gtk4::Button::with_label(&i18n::t("wt.settings.target_follow_recent"));
            let target_fixed = gtk4::Button::with_label(&i18n::t("wt.settings.target_fixed_bot"));
            segmented.append(&target_auto);
            segmented.append(&target_fixed);
            target_card.append(&segmented);

            let target_fixed_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            target_fixed_box.set_visible(false);
            target_fixed_box.append(&row_divider());
            target_fixed_box.append(&muted_label(&i18n::t(
                "wt.settings.target_fixed_pick_label",
            )));
            let target_fixed_flow = flow_box();
            target_fixed_box.append(&target_fixed_flow);
            target_card.append(&target_fixed_box);

            let target_summary = muted_label("");
            target_summary.set_visible(false);
            target_card.append(&target_summary);
            content.append(&target_card);

            let page = Self {
                root: root.clone(),
                rows,
                target_card,
                target_auto,
                target_fixed,
                target_fixed_box,
                target_fixed_flow,
                target_summary,
                page_error_box,
                page_error_label,
                page_retry: RefCell::new(None),
                last_snapshot: RefCell::new(BackendSnapshot::default()),
                refresh_button,
                global_inflight: Cell::new(0),
            };

            {
                let weak = weak.clone();
                page.refresh_button.connect_clicked(move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.manual_refresh_all();
                    }
                });
            }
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
            page
        });
        page.refresh_target_section(&initial_config);
        page
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    fn row(&self, id: BackendId) -> Option<&Rc<BackendRow>> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// 页面显示：不锁定单行开关，记录当前代际后发起全局探测。
    pub fn refresh(self: &Rc<Self>) {
        for row in &self.rows {
            row.hide_error();
        }
        self.dispatch_command(RuntimeCommand::DetectAll);
    }

    /// 手动刷新全部：重新探测所有后端并重新拉取已启用后端的 Bot 列表。
    fn manual_refresh_all(self: &Rc<Self>) {
        for row in &self.rows {
            row.hide_error();
        }
        self.page_error_box.set_visible(false);
        self.dispatch_command(RuntimeCommand::ListAllBots);
    }

    fn reconnect_backend(self: &Rc<Self>, id: BackendId) {
        let Some(runtime) = crate::runtime() else {
            self.show_page_error(&i18n::t("wt.settings.runtime_unavailable"), None);
            return;
        };
        runtime.reconnect_backend(id);
        self.dispatch_command(RuntimeCommand::RefreshBackend(id));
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
            RuntimeCommand::RefreshBackend(_) => i18n::t("wt.settings.refreshing_bots"),
        };
        let busy = match &command {
            RuntimeCommand::EnableBackend(_) => i18n::t("wt.settings.status_connecting"),
            _ => i18n::t("wt.settings.status_busy"),
        };
        let mut row_generation = None;
        let mut detect_tickets = Vec::new();
        match backend_of_command(&command) {
            Some(id) => {
                if let Some(row) = self.row(id) {
                    row.hide_error();
                    let generation = row.tracker.borrow_mut().begin_command();
                    row_generation = Some((id, generation));
                    row.set_loading(true, &loading, &busy);
                    *row.retry_command.borrow_mut() = Some(command.clone());
                    *row.default_bot_retry.borrow_mut() = None;
                }
            }
            None => {
                self.global_inflight
                    .set(self.global_inflight.get().saturating_add(1));
                self.refresh_button.set_sensitive(false);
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
                row.set_loading(false, "", "");
                row.probing.set(false);
                if let Some(status) = outcome.snapshot.status(id) {
                    self.record_status(status);
                    row.apply(self, status, &config);
                }
                if let Some(error) = outcome.error {
                    *row.retry_command.borrow_mut() = Some(command.clone());
                    row.show_error(&error_line(&error));
                    // 缺凭据或端口不通时自动展开「连接与高级设置」，让用户当场粘贴凭据或改端口。
                    if matches!(error.stage, "connect" | "detect") {
                        row.advanced.set_expanded(true);
                    }
                } else {
                    row.hide_error();
                    self.page_error_box.set_visible(false);
                }
            }
            None => {
                let remaining = self.global_inflight.get().saturating_sub(1);
                self.global_inflight.set(remaining);
                self.refresh_button.set_sensitive(remaining == 0);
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
            // 选择 DSH 下的具体 DS-Bot 时同步更新桥接默认绑定；选原生工作区则解绑。
            if backend == BackendId::Dsh {
                if bot_id == bot_glance_dsh_adapter::WORKSPACE_BOT_ID {
                    config.pet.ds_bot_enabled = false;
                    config.pet.ds_bot_id.clear();
                } else {
                    config.pet.ds_bot_enabled = true;
                    config.pet.ds_bot_id = bot_id.clone();
                }
            }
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
                if matches!(initial_prompt_target(&config), PromptTarget::Bot { .. }) {
                    return;
                }
                let candidate = self.all_enabled_bots().into_iter().next();
                match candidate {
                    Some(bot) => self.select_default_bot(bot.backend, bot.bot_id),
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
        self.refresh_default_bot_pickers();
        self.refresh_target_section(&config);
    }

    fn all_enabled_bots(&self) -> Vec<BotProfile> {
        let mut bots: Vec<BotProfile> = self
            .last_snapshot
            .borrow()
            .statuses
            .iter()
            .filter(|status| status.enabled)
            .flat_map(|status| status.bots.iter().cloned())
            .collect();
        let manager = crate::runtime().map(|runtime| runtime.manager());
        bots.sort_by_key(|bot| {
            (
                bot.backend.as_str().to_owned(),
                u8::from(
                    manager.as_ref().is_some_and(|manager| {
                        manager.is_workspace_target(bot.backend, &bot.bot_id)
                    }),
                ),
                bot.name.to_lowercase(),
            )
        });
        bots
    }

    fn refresh_target_section(self: &Rc<Self>, config: &crate::config::Config) {
        let any_enabled = !config.backends.enabled_ids().is_empty();
        self.target_card.set_visible(any_enabled);
        if !any_enabled {
            return;
        }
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
        let bots = self.all_enabled_bots();
        while let Some(child) = self.target_fixed_flow.first_child() {
            self.target_fixed_flow.remove(&child);
        }
        let target = initial_prompt_target(config);
        if mode == DefaultTargetMode::FixedBot && !bots.is_empty() {
            for bot in &bots {
                let candidate = PromptTarget::Bot {
                    backend: bot.backend,
                    bot_id: bot.bot_id.clone(),
                };
                let label = prompt_target_label(&candidate, &bots);
                let is_selected = candidate == target;
                let button = selectable_chip(&label, is_selected);
                let page = Rc::downgrade(self);
                let backend = bot.backend;
                let bot_id = bot.bot_id.clone();
                button.connect_clicked(move |_| {
                    if let Some(page) = page.upgrade() {
                        page.select_default_bot(backend, bot_id.clone());
                    }
                });
                self.target_fixed_flow.insert(&button, -1);
            }
            self.target_fixed_box.set_visible(true);
            self.target_summary.set_visible(false);
        } else {
            self.target_fixed_box.set_visible(false);
            let show_hint = mode == DefaultTargetMode::FixedBot && bots.is_empty();
            if show_hint {
                self.target_summary
                    .set_label(&i18n::t("wt.settings.target_pick_bot_first"));
                self.target_summary.set_visible(true);
            } else {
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

    fn set_loading(&self, loading: bool, text: &str, busy_text: &str) {
        self.spinner.set_visible(loading);
        if loading {
            self.spinner.start();
            self.summary.set_label(text);
            self.set_busy_pill(busy_text);
        } else {
            self.spinner.stop();
            if !self.probing.get() {
                let base = self.base_summary.borrow();
                self.summary
                    .set_label(if base.is_empty() { "" } else { &base });
            }
            self.restore_status_pill();
        }
        self.switch.set_sensitive(!loading);
        self.resync_button.set_sensitive(!loading);
        self.reconnect_button.set_sensitive(!loading);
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

    fn render_status_pill(&self, kind: StatusBadgeKind, text: &str) {
        for class in ["is-connected", "is-ready", "is-warning", "is-busy"] {
            self.status_pill.remove_css_class(class);
        }
        if let Some(class) = kind.css_class() {
            self.status_pill.add_css_class(class);
        }
        self.status_pill.set_label(text);
        self.status_pill.set_visible(!text.is_empty());
    }

    fn set_status_pill(&self, kind: StatusBadgeKind, text: &str) {
        *self.last_badge.borrow_mut() = (kind, text.to_owned());
        self.render_status_pill(kind, text);
    }

    fn set_busy_pill(&self, text: &str) {
        self.render_status_pill(StatusBadgeKind::Busy, text);
    }

    fn restore_status_pill(&self) {
        let (kind, text) = self.last_badge.borrow().clone();
        self.render_status_pill(kind, &text);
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
        while let Some(child) = self.bots_flow.first_child() {
            self.bots_flow.remove(&child);
        }
        if !status.enabled || !matches!(status.detection, BackendDetection::Ready { .. }) {
            self.bots_flow.set_visible(false);
            self.bots_empty.set_visible(false);
            return;
        }
        if status.bots.is_empty() {
            self.bots_flow.set_visible(false);
            self.bots_empty.set_visible(true);
            return;
        }
        self.bots_empty.set_visible(false);
        self.bots_flow.set_visible(true);
        let selected_here = config.backends.default_backend.trim() == self.id.as_str()
            && !config.backends.default_bot_id.trim().is_empty();
        for bot in &status.bots {
            let label = if bot.name.trim().is_empty() {
                bot.bot_id.clone()
            } else {
                bot.name.clone()
            };
            let is_selected = selected_here && config.backends.default_bot_id.trim() == bot.bot_id;
            let button = selectable_chip(&label, is_selected);
            let page = Rc::downgrade(page);
            let backend = self.id;
            let bot_id = bot.bot_id.clone();
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.select_default_bot(backend, bot_id.clone());
                }
            });
            self.bots_flow.insert(&button, -1);
        }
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
    row.reconnect_button.set_sensitive(true);

    let (badge_kind, badge_text) = status_badge(&status.detection, status.enabled);
    row.set_status_pill(badge_kind, &badge_text);

    let summary = if !status.enabled && matches!(status.detection, BackendDetection::Ready { .. }) {
        format!(
            "{} · {}",
            detection_summary(&status.detection, false),
            i18n::t("wt.settings.backends_off_hint")
        )
    } else {
        detection_summary(&status.detection, status.enabled)
    };
    *row.base_summary.borrow_mut() = summary.clone();
    row.probing.set(false);
    row.summary.set_label(&summary);

    row.revealer.set_reveal_child(status.enabled);
    row.plugin_text
        .set_label(&plugin_state_label(status.plugin_state));
    row.resync_button
        .set_label(&plugin_action_label(status.plugin_state));
    row.uninstall_button
        .set_visible(status.plugin_state != PluginState::NotInstalled);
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

    // 顶部状态卡：大号后端标识 + 名称与状态胶囊 + 一句话用途与实时摘要 + 开关。
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    top.add_css_class("dsh-settings-switch-row");
    top.set_valign(gtk4::Align::Center);

    top.append(&backend_mark(id));

    let info = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    info.set_hexpand(true);
    info.set_valign(gtk4::Align::Center);

    let title_line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    title_line.set_valign(gtk4::Align::Center);
    let name_text = crate::backend_display_name(&id);
    let name = gtk4::Label::new(Some(&name_text));
    name.add_css_class("dsh-settings-heading");
    name.set_xalign(0.0);
    let status_pill = gtk4::Label::new(None);
    status_pill.add_css_class("dsh-status-pill");
    status_pill.set_valign(gtk4::Align::Center);
    status_pill.set_visible(false);
    title_line.append(&name);
    title_line.append(&status_pill);

    let summary = gtk4::Label::new(Some(&i18n::t("wt.settings.backend_probing")));
    summary.add_css_class("dsh-settings-body");
    summary.set_xalign(0.0);
    summary.set_wrap(true);

    info.append(&title_line);
    let purpose = backend_purpose(id);
    if !purpose.is_empty() {
        info.append(&muted_label(&purpose));
    }
    info.append(&summary);

    let right_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    right_controls.set_valign(gtk4::Align::Center);
    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    spinner.set_size_request(16, 16);
    spinner.add_css_class("dsh-settings-spinner");

    let switch = settings_switch();
    switch.set_valign(gtk4::Align::Center);
    switch.set_active(backend_enabled(config, id));
    switch.update_property(&[gtk4::accessible::Property::Label(&name_text)]);

    right_controls.append(&spinner);
    right_controls.append(&switch);

    top.append(&info);
    top.append(&right_controls);
    card.append(&top);

    // 失败三要素原位报错：什么失败 + 具体原因 + 下一步（重试 / 查看日志）。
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

    // 开启后平滑展开的可用 Bot 与插件操作区（绝不重复顶部状态摘要）。
    let revealer = gtk4::Revealer::new();
    revealer.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    revealer.set_transition_duration(180);
    revealer.set_reveal_child(backend_enabled(config, id));
    let details = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    details.append(&row_divider());

    details.append(&field_label(&i18n::t("wt.settings.available_bots_label")));
    let bots_flow = flow_box();
    let bots_empty = muted_label(&i18n::t("wt.settings.no_bots"));
    bots_empty.set_visible(false);
    details.append(&bots_flow);
    details.append(&bots_empty);

    details.append(&row_divider());
    let plugin_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    plugin_row.add_css_class("dsh-settings-switch-row");
    plugin_row.set_valign(gtk4::Align::Center);
    plugin_row.append(&icon_tile(Icon::Layers, 18, 34, "dsh-settings-row-icon"));
    let plugin_text = body_label("");
    plugin_text.set_hexpand(true);
    let reconnect_button = secondary_button(&i18n::t("wt.settings.reconnect_backend"));
    reconnect_button.set_tooltip_text(Some(&i18n::t_args(
        "wt.settings.reconnect_backend_tooltip",
        &[("backend", &crate::backend_display_name(&id))],
    )));
    let resync_button = secondary_button(&i18n::t("wt.settings.resync_plugin"));
    plugin_row.append(&plugin_text);
    plugin_row.append(&reconnect_button);
    plugin_row.append(&resync_button);
    let open_main_button = if id == BackendId::Dsh {
        let button = secondary_button(&i18n::t("wt.settings.open_dsh_main"));
        button.set_visible(false);
        plugin_row.append(&button);
        Some(button)
    } else {
        None
    };
    details.append(&plugin_row);
    revealer.set_child(Some(&details));
    card.append(&revealer);

    // 始终可达的「连接与高级设置」折叠区：关闭状态下也能改 Alma 自定义端口或粘贴 DSH launch-url，彻底避免死锁。
    let advanced = gtk4::Expander::new(None);
    advanced.add_css_class("dsh-settings-expander");
    let advanced_label = gtk4::Label::new(Some(&i18n::t("wt.settings.advanced_connection")));
    advanced_label.add_css_class("dsh-settings-expander-label");
    advanced_label.set_xalign(0.0);
    advanced.set_label_widget(Some(&advanced_label));
    let advanced_body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    advanced_body.set_margin_top(8);
    match id {
        BackendId::Alma => {
            let entry = settings_entry();
            entry.set_hexpand(true);
            entry.set_text(&config.backends.alma.url);
            entry.set_placeholder_text(Some(&i18n::t("wt.settings.alma_url_placeholder")));
            let error = field_error();
            advanced_body.append(&field_group(
                &field_label(&i18n::t("wt.settings.alma_url_label")),
                &entry,
                &error,
            ));
            wire_alma_url_entry(page.clone(), &entry, &error);
        }
        BackendId::Dsh => {
            let home_entry = settings_entry();
            home_entry.set_hexpand(true);
            home_entry.set_text(&config.dsh.home.display().to_string());
            home_entry.set_placeholder_text(Some(&i18n::t("wt.settings.dsh_home_placeholder")));
            let home_error = field_error();
            advanced_body.append(&field_group(
                &field_label(&i18n::t("wt.settings.dsh_home_label")),
                &home_entry,
                &home_error,
            ));
            wire_dsh_home_entry(page.clone(), &home_entry, &home_error);

            let launch_entry = settings_entry();
            launch_entry.set_hexpand(true);
            launch_entry.set_placeholder_text(Some(&i18n::t("wt.settings.launch_url_placeholder")));
            let save_launch = secondary_button(&i18n::t("wt.settings.launch_url_save"));
            let launch_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            launch_row.append(&launch_entry);
            launch_row.append(&save_launch);
            let launch_err = field_error();
            advanced_body.append(&field_group(
                &field_label(&i18n::t("wt.settings.launch_url_label")),
                &launch_row,
                &launch_err,
            ));
            {
                let page = page.clone();
                let entry = launch_entry.clone();
                let err = launch_err.clone();
                save_launch.connect_clicked(move |_| {
                    let text = entry.text();
                    match crate::auth::save_launch_url(&text) {
                        Ok(_) => {
                            entry.set_text("");
                            err.set_visible(false);
                            if let Some(page) = page.upgrade() {
                                if crate::current_config().backends.dsh.enabled {
                                    if let Some(runtime) = crate::runtime() {
                                        runtime.reconnect_dsh();
                                    }
                                    page.dispatch_command(RuntimeCommand::DetectAll);
                                } else {
                                    // 粘贴完凭据直接顺手完成启用与连接，减少一次来回点开关。
                                    page.dispatch_command(RuntimeCommand::EnableBackend(
                                        BackendId::Dsh,
                                    ));
                                }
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

            // DS-Bot 高级连接覆盖（自动发现失败时使用；令牌掩码显示，绝不明文暴露）。
            let endpoint_entry = settings_entry();
            endpoint_entry.set_hexpand(true);
            endpoint_entry.set_text(&config.pet.ds_bot_endpoint);
            endpoint_entry
                .set_placeholder_text(Some(&i18n::t("wt.settings.ds_bot_endpoint_placeholder")));
            let endpoint_err = field_error();
            advanced_body.append(&field_group(
                &field_label(&i18n::t("wt.settings.ds_bot_endpoint_label")),
                &endpoint_entry,
                &endpoint_err,
            ));
            wire_ds_bot_endpoint_entry(page.clone(), &endpoint_entry, &endpoint_err);

            let token_entry = settings_entry();
            token_entry.set_hexpand(true);
            token_entry.set_visibility(false);
            token_entry.set_text(&config.pet.ds_bot_token);
            token_entry
                .set_placeholder_text(Some(&i18n::t("wt.settings.ds_bot_token_placeholder")));
            let token_err = field_error();
            advanced_body.append(&field_group(
                &field_label(&i18n::t("wt.settings.ds_bot_token_label")),
                &token_entry,
                &token_err,
            ));
            wire_ds_bot_token_entry(page.clone(), &token_entry, &token_err);
        }
        BackendId::Other(_) => {}
    }
    let uninstall_button = secondary_button(&i18n::t("wt.settings.uninstall_plugin"));
    uninstall_button.add_css_class("dsh-settings-danger");
    uninstall_button.set_halign(gtk4::Align::Start);
    uninstall_button.set_visible(false);
    advanced_body.append(&uninstall_button);
    advanced.set_child(Some(&advanced_body));
    card.append(&advanced);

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
            page.dispatch_command(command);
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
        reconnect_button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                page.reconnect_backend(id);
            }
        });
    }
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
        status_pill,
        last_badge: RefCell::new((StatusBadgeKind::Muted, String::new())),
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
        plugin_text,
        bots_flow,
        bots_empty,
        reconnect_button,
        resync_button,
        open_main_button,
        advanced,
        uninstall_button,
        updating,
        tracker: RefCell::new(RowCommandTracker::default()),
        probing: Cell::new(false),
    })
}

impl BackendsPage {
    fn confirm_uninstall(self: &Rc<Self>, id: BackendId, parent: Option<gtk4::Window>) {
        let title_text = i18n::t_args(
            "wt.settings.uninstall_confirm_title",
            &[("backend", &crate::backend_display_name(&id))],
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
        root.append(&body_label(&i18n::t(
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
                                page.dispatch_command(RuntimeCommand::DetectAll);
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
                        page.dispatch_command(RuntimeCommand::DetectAll);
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

fn wire_ds_bot_endpoint_entry(page: Weak<BackendsPage>, entry: &gtk4::Entry, error: &gtk4::Label) {
    {
        let error = error.clone();
        entry.connect_changed(move |_| error.set_visible(false));
    }
    let save = {
        let page = page.clone();
        let entry = entry.clone();
        let error = error.clone();
        move || {
            let trimmed = entry.text().trim().to_owned();
            let normalized = if trimmed.is_empty() {
                String::new()
            } else {
                match super::model::validate_loopback_http_base_url(&trimmed) {
                    Ok(url) => url,
                    Err(message) => {
                        error.set_label(&message);
                        error.set_visible(true);
                        return;
                    }
                }
            };
            error.set_visible(false);
            if crate::current_config().pet.ds_bot_endpoint == normalized {
                return;
            }
            match crate::update_config(|config| config.pet.ds_bot_endpoint = normalized.clone()) {
                Ok(_) => {
                    if let Some(page) = page.upgrade() {
                        page.dispatch_command(RuntimeCommand::DetectAll);
                    }
                }
                Err(detail) => {
                    error.set_label(&save_error_line(
                        &i18n::t("wt.settings.ds_bot_endpoint_label"),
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

fn wire_ds_bot_token_entry(page: Weak<BackendsPage>, entry: &gtk4::Entry, error: &gtk4::Label) {
    {
        let error = error.clone();
        entry.connect_changed(move |_| error.set_visible(false));
    }
    let save = {
        let page = page.clone();
        let entry = entry.clone();
        let error = error.clone();
        move || {
            let trimmed = entry.text().trim().to_owned();
            if crate::current_config().pet.ds_bot_token == trimmed {
                return;
            }
            match crate::update_config(|config| config.pet.ds_bot_token = trimmed.clone()) {
                Ok(_) => {
                    error.set_visible(false);
                    if let Some(page) = page.upgrade() {
                        page.dispatch_command(RuntimeCommand::DetectAll);
                    }
                }
                Err(detail) => {
                    error.set_label(&save_error_line(
                        &i18n::t("wt.settings.ds_bot_token_label"),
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

const BACKEND_ALMA_PNG: &[u8] = include_bytes!("../../../../assets/backend-alma.png");
const BACKEND_DSH_PNG: &[u8] = include_bytes!("../../../../assets/backend-dsh.png");
/// 状态卡里后端标识的边长：足够大，一眼分清 Alma 与 DSH。
const BACKEND_MARK_SIZE: i32 = 50;

/// 后端一句话用途：帮助第一次见到的用户区分两个后端，改由页面文案统一维护。
fn backend_purpose(id: BackendId) -> String {
    match id {
        BackendId::Alma => i18n::t("wt.settings.backend_alma_desc"),
        BackendId::Dsh => i18n::t("wt.settings.backend_dsh_desc"),
        BackendId::Other(_) => String::new(),
    }
}

/// 后端品牌标记直接使用对应项目自己的官方图标；解码失败或未知后端退回通用 Bot 图标。
fn backend_mark(id: BackendId) -> gtk4::Widget {
    let png = match id {
        BackendId::Alma => Some(BACKEND_ALMA_PNG),
        BackendId::Dsh => Some(BACKEND_DSH_PNG),
        BackendId::Other(_) => None,
    };
    if let Some(mark) = png
        .and_then(|png| gtk4::gdk::Texture::from_bytes(&glib::Bytes::from_static(png)).ok())
        .and_then(|texture| texture_preview(&texture, BACKEND_MARK_SIZE))
    {
        return mark;
    }
    icon_tile(Icon::Bot, 26, BACKEND_MARK_SIZE, "dsh-backend-mark").upcast()
}

fn field_error() -> gtk4::Label {
    let error = gtk4::Label::new(None);
    error.add_css_class("dsh-settings-error");
    error.set_xalign(0.0);
    error.set_wrap(true);
    error.set_visible(false);
    error
}

fn field_group(
    label: &gtk4::Label,
    control: &impl IsA<gtk4::Widget>,
    error: &gtk4::Label,
) -> gtk4::Box {
    let group = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    group.append(label);
    group.append(control);
    group.append(error);
    group
}

fn backend_enabled(config: &crate::config::Config, id: BackendId) -> bool {
    config.backends.enabled_ids().contains(&id)
}

fn backend_of_command(command: &RuntimeCommand) -> Option<BackendId> {
    match command {
        RuntimeCommand::EnableBackend(id)
        | RuntimeCommand::DisableBackend(id)
        | RuntimeCommand::ResyncPlugin(id)
        | RuntimeCommand::UninstallPlugin(id)
        | RuntimeCommand::RefreshBackend(id) => Some(*id),
        RuntimeCommand::DetectAll | RuntimeCommand::ListAllBots => None,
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

#[cfg(test)]
mod tests {
    use super::{backend_purpose, BackendsPage};
    use bot_glance_core::backend::BackendId;
    use gtk4::prelude::*;

    /// 每张状态卡都是带标识与状态胶囊的实体卡，开关读回当前配置，两个内置后端都有用途说明。
    #[test]
    fn backend_cards_build_status_marks_and_switches() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let page = BackendsPage::new();
            let config = crate::current_config();
            assert!(page.rows.len() >= 2);
            for row in &page.rows {
                assert_eq!(
                    row.switch.is_active(),
                    config.backends.enabled_ids().contains(&row.id)
                );
                assert!(row.card.has_css_class("dsh-settings-section"));
                assert!(row.status_pill.has_css_class("dsh-status-pill"));
                assert!(row.summary.has_css_class("dsh-settings-body"));
            }
            assert!(!backend_purpose(BackendId::Alma).is_empty());
            assert!(!backend_purpose(BackendId::Dsh).is_empty());
            let extra = BackendId::parse("extra").expect("kebab-case backend name is valid");
            assert!(backend_purpose(extra).is_empty());
        });
    }
}

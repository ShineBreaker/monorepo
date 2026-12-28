//! 原生设置中心的纯状态辅助：页面标识、loopback URL 校验、探测摘要与失败三要素文案。

use crate::backend_runtime::{BackendOpError, BackendOpKind};
use crate::i18n;
use bot_glance_core::backend::{BackendDetection, PluginState};

/// 左侧导航的分组：连接 / 桌宠 / 助手 / 系统。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsGroup {
    Connection,
    Companion,
    Assistant,
    System,
}

impl SettingsGroup {
    pub fn title(self) -> String {
        match self {
            Self::Connection => i18n::t("wt.settings.group_connection"),
            Self::Companion => i18n::t("wt.settings.group_companion"),
            Self::Assistant => i18n::t("wt.settings.group_assistant"),
            Self::System => i18n::t("wt.settings.group_system"),
        }
    }
}

/// 设置中心左侧导航的六个专注页面。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsPage {
    Backends,
    Pet,
    Quota,
    Lines,
    Assistant,
    General,
}

impl SettingsPage {
    pub const ALL: [Self; 6] = [
        Self::Backends,
        Self::Pet,
        Self::Quota,
        Self::Lines,
        Self::Assistant,
        Self::General,
    ];

    /// `gtk4::Stack` 页面名（稳定 ASCII，避免本地化影响切换）。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Backends => "backends",
            Self::Pet => "pet",
            Self::Quota => "quota",
            Self::Lines => "lines",
            Self::Assistant => "assistant",
            Self::General => "general",
        }
    }

    pub const fn group(self) -> SettingsGroup {
        match self {
            Self::Backends => SettingsGroup::Connection,
            Self::Pet | Self::Quota | Self::Lines => SettingsGroup::Companion,
            Self::Assistant => SettingsGroup::Assistant,
            Self::General => SettingsGroup::System,
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Backends => i18n::t("wt.settings.nav_backends"),
            Self::Pet => i18n::t("wt.settings.nav_pet"),
            Self::Quota => i18n::t("wt.settings.nav_quota"),
            Self::Lines => i18n::t("wt.settings.nav_lines"),
            Self::Assistant => i18n::t("wt.settings.nav_assistant"),
            Self::General => i18n::t("wt.settings.nav_general"),
        }
    }
}

/// 校验并规范化 `[backends.alma].url`：仅允许 loopback `http://`，自动补齐尾斜杠。
pub fn validate_loopback_url(value: &str) -> Result<String, String> {
    bot_glance_alma_adapter::normalize_config_url(value)
        .map_err(|_| i18n::t("wt.settings.url_invalid"))
}

/// 校验 DS-Bot 连接字段共用的 loopback HTTP 基址，不耦合到某个后端 schema。
pub fn validate_loopback_http_base_url(value: &str) -> Result<String, String> {
    bot_glance_backend_api::normalize_loopback_http_base_url(value)
        .map_err(|_| i18n::t("wt.settings.url_invalid"))
}

/// 后端卡片顶部的紧凑状态胶囊样式等级。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusBadgeKind {
    Connected,
    Busy,
    Ready,
    Warning,
    Muted,
}

impl StatusBadgeKind {
    pub const fn css_class(self) -> Option<&'static str> {
        match self {
            Self::Connected => Some("is-connected"),
            Self::Busy => Some("is-busy"),
            Self::Ready => Some("is-ready"),
            Self::Warning => Some("is-warning"),
            Self::Muted => None,
        }
    }
}

/// 后端卡片右上/名称旁的状态胶囊文案与语义级别（不单靠颜色，文字直说状态）。
pub fn status_badge(detection: &BackendDetection, enabled: bool) -> (StatusBadgeKind, String) {
    match (enabled, detection) {
        (true, BackendDetection::Ready { .. }) => (
            StatusBadgeKind::Connected,
            i18n::t("wt.settings.status_connected"),
        ),
        (false, BackendDetection::Ready { .. }) => {
            (StatusBadgeKind::Ready, i18n::t("wt.settings.status_ready"))
        }
        (_, BackendDetection::NeedsAuth) => (
            StatusBadgeKind::Warning,
            i18n::t("wt.settings.status_needs_auth"),
        ),
        (_, BackendDetection::Stopped) => (
            StatusBadgeKind::Muted,
            i18n::t("wt.settings.status_stopped"),
        ),
        (_, BackendDetection::NotInstalled) => (
            StatusBadgeKind::Muted,
            i18n::t("wt.settings.status_missing"),
        ),
    }
}

/// 探测摘要：关闭时同样给出本机实时探测结果。
pub fn detection_summary(detection: &BackendDetection, enabled: bool) -> String {
    match (enabled, detection) {
        (true, BackendDetection::Ready { bots_count }) => i18n::t_args(
            "wt.settings.backend_connected",
            &[("bots_count", &bots_count.to_string())],
        ),
        (true, BackendDetection::Stopped) => i18n::t("wt.settings.backend_stopped"),
        (true, BackendDetection::NeedsAuth) => i18n::t("wt.settings.backend_needs_auth"),
        (true, BackendDetection::NotInstalled) => i18n::t("wt.settings.backend_not_installed"),
        (false, BackendDetection::Ready { bots_count }) => i18n::t_args(
            "wt.settings.backend_detected_ready",
            &[("bots_count", &bots_count.to_string())],
        ),
        (false, BackendDetection::Stopped) => i18n::t("wt.settings.backend_detected_stopped"),
        (false, BackendDetection::NeedsAuth) => i18n::t("wt.settings.backend_detected_needs_auth"),
        (false, BackendDetection::NotInstalled) => i18n::t("wt.settings.backend_detected_missing"),
    }
}

/// 插件状态一句话标签（不单靠颜色）。
pub fn plugin_state_label(state: PluginState) -> String {
    match state {
        PluginState::NotInstalled => i18n::t("wt.settings.plugin_not_installed"),
        PluginState::InstalledDisabled => i18n::t("wt.settings.plugin_disabled"),
        PluginState::Active => i18n::t("wt.settings.plugin_active"),
        PluginState::Outdated => i18n::t("wt.settings.plugin_outdated"),
    }
}

/// 插件操作按钮文案：未安装/过期分别是安装与更新，其余是重新同步。
pub fn plugin_action_label(state: PluginState) -> String {
    match state {
        PluginState::NotInstalled => i18n::t("wt.settings.install_plugin"),
        PluginState::Outdated => i18n::t("wt.settings.update_plugin"),
        PluginState::InstalledDisabled | PluginState::Active => {
            i18n::t("wt.settings.resync_plugin")
        }
    }
}

/// 失败操作用户可读名称（「失败什么」）。
pub fn operation_label(operation: &BackendOpKind) -> String {
    match operation {
        BackendOpKind::Enable(id) => i18n::t_args(
            "wt.settings.op_enable",
            &[("backend", &crate::backend_display_name(id))],
        ),
        BackendOpKind::Disable(id) => i18n::t_args(
            "wt.settings.op_disable",
            &[("backend", &crate::backend_display_name(id))],
        ),
        BackendOpKind::ResyncPlugin(id) => i18n::t_args(
            "wt.settings.op_resync",
            &[("backend", &crate::backend_display_name(id))],
        ),
        BackendOpKind::UninstallPlugin(id) => i18n::t_args(
            "wt.settings.op_uninstall",
            &[("backend", &crate::backend_display_name(id))],
        ),
        BackendOpKind::DetectAll => i18n::t("wt.settings.op_detect"),
        BackendOpKind::ListAllBots => i18n::t("wt.settings.op_list_bots"),
        BackendOpKind::RefreshBackend(id) => i18n::t_args(
            "wt.settings.op_refresh_backend",
            &[("backend", &crate::backend_display_name(id))],
        ),
    }
}

/// 失败阶段用户可读名称。
pub fn stage_label(stage: &str) -> String {
    match stage {
        "detect" => i18n::t("wt.settings.stage_detect"),
        "plugin" => i18n::t("wt.settings.stage_plugin"),
        "connect" => i18n::t("wt.settings.stage_connect"),
        "config" => i18n::t("wt.settings.stage_config"),
        _ => i18n::t("wt.settings.stage_other"),
    }
}

/// 无法定位的失败阶段。
pub fn error_line(error: &BackendOpError) -> String {
    i18n::t_args(
        "wt.settings.error_line",
        &[
            ("action", &operation_label(&error.operation)),
            ("stage", &stage_label(error.stage)),
            ("detail", &error.detail),
        ],
    )
}

/// 设置里「快捷输入默认目标」分段的状态：自动或固定某个 Bot。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefaultTargetMode {
    FollowRecent,
    FixedBot,
}

impl DefaultTargetMode {
    /// 按配置解析：`default_backend` 或 `default_bot_id` 有值即为固定默认。
    pub fn from_config_values(default_backend: &str, default_bot_id: &str) -> Self {
        if default_backend.trim().is_empty() && default_bot_id.trim().is_empty() {
            Self::FollowRecent
        } else {
            Self::FixedBot
        }
    }
}

/// 表单保存失败的三要素文案：什么操作失败 + 阶段 + 具体原因。
pub fn save_error_line(section: &str, detail: &str) -> String {
    let action = i18n::t_args("wt.settings.save_action", &[("section", section)]);
    i18n::t_args(
        "wt.settings.error_line",
        &[
            ("action", &action),
            ("stage", &i18n::t("wt.settings.stage_config")),
            ("detail", detail),
        ],
    )
}

/// 一次全局探测发起时，对某一行后端代际与装载状态的快照。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DetectTicket {
    generation: u64,
    loading: bool,
}

/// 单行后端的命令代际与装载状态机：隔离全局探测与单行启停的异步竞态。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RowCommandTracker {
    generation: u64,
    loading: bool,
}

impl RowCommandTracker {
    /// 开始一次单行命令（Enable/Disable/Resync/Uninstall）：递增代际并锁定该行。
    pub fn begin_command(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// 单行命令完成：仅代际仍然最新时解锁并返回 true；过期回调不得解锁。
    pub fn finish_command(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.loading = false;
        true
    }

    /// 全局探测（DetectAll 等）发起时的行状态快照。
    pub fn begin_global_detect(&self) -> DetectTicket {
        DetectTicket {
            generation: self.generation,
            loading: self.loading,
        }
    }

    /// 全局探测结果是否可应用到本行：行当前不在单行命令中，且代际未落后。
    pub fn accepts_global_detect(&self, ticket: DetectTicket) -> bool {
        !self.loading && !ticket.loading && ticket.generation == self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bot_glance_core::backend::BackendId;

    #[test]
    fn settings_pages_have_stable_names_and_titles() {
        assert_eq!(SettingsPage::ALL.len(), 6);
        assert_eq!(
            SettingsPage::ALL.map(SettingsPage::name),
            ["backends", "pet", "quota", "lines", "assistant", "general"]
        );
        assert_eq!(
            SettingsPage::Backends.title(),
            i18n::t("wt.settings.nav_backends")
        );
        assert_eq!(SettingsPage::Pet.title(), i18n::t("wt.settings.nav_pet"));
        assert_eq!(
            SettingsPage::Quota.title(),
            i18n::t("wt.settings.nav_quota")
        );
        assert_eq!(
            SettingsPage::Lines.title(),
            i18n::t("wt.settings.nav_lines")
        );
        assert_eq!(
            SettingsPage::Assistant.title(),
            i18n::t("wt.settings.nav_assistant")
        );
        assert_eq!(
            SettingsPage::General.title(),
            i18n::t("wt.settings.nav_general")
        );
        assert_eq!(SettingsPage::Pet.group(), SettingsGroup::Companion);
        assert_eq!(SettingsPage::Quota.group(), SettingsGroup::Companion);
        assert_eq!(SettingsPage::Lines.group(), SettingsGroup::Companion);
    }

    #[test]
    fn loopback_url_validation_accepts_only_local_http_and_adds_trailing_slash() {
        assert_eq!(
            validate_loopback_url("http://127.0.0.1:23001").unwrap(),
            "http://127.0.0.1:23001/"
        );
        assert_eq!(
            validate_loopback_url(" http://localhost:24001/ ").unwrap(),
            "http://localhost:24001/"
        );
        assert_eq!(
            validate_loopback_url("http://[::1]:23001").unwrap(),
            "http://[::1]:23001/"
        );
        assert_eq!(
            validate_loopback_http_base_url("http://localhost:17830").unwrap(),
            "http://localhost:17830/"
        );
        for bad in [
            "",
            "not a url",
            "https://127.0.0.1:23001/",
            "http://example.com:23001/",
            "http://user@127.0.0.1:23001/",
            "http://127.0.0.1:23001/?x=1",
            "http://127.0.0.1:23001/#frag",
        ] {
            assert!(
                validate_loopback_url(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn detection_summary_reports_probe_results_for_enabled_and_disabled_states() {
        let ready = BackendDetection::Ready { bots_count: 3 };
        assert_eq!(
            detection_summary(&ready, true),
            i18n::t_args("wt.settings.backend_connected", &[("bots_count", "3")])
        );
        assert_eq!(
            detection_summary(&ready, false),
            i18n::t_args("wt.settings.backend_detected_ready", &[("bots_count", "3")])
        );
        assert_eq!(
            detection_summary(&BackendDetection::Stopped, true),
            i18n::t("wt.settings.backend_stopped")
        );
        assert_eq!(
            detection_summary(&BackendDetection::NeedsAuth, false),
            i18n::t("wt.settings.backend_detected_needs_auth")
        );
        assert_eq!(
            detection_summary(&BackendDetection::NotInstalled, false),
            i18n::t("wt.settings.backend_detected_missing")
        );
        assert_eq!(status_badge(&ready, true).0, StatusBadgeKind::Connected);
        assert_eq!(status_badge(&ready, false).0, StatusBadgeKind::Ready);
        assert_eq!(
            status_badge(&BackendDetection::NeedsAuth, false).0,
            StatusBadgeKind::Warning
        );
        assert_eq!(
            status_badge(&BackendDetection::NotInstalled, false).0,
            StatusBadgeKind::Muted
        );
    }

    #[test]
    fn plugin_state_and_operation_error_have_complete_user_text() {
        for state in [
            PluginState::NotInstalled,
            PluginState::InstalledDisabled,
            PluginState::Active,
            PluginState::Outdated,
        ] {
            assert!(!plugin_state_label(state).is_empty());
            assert!(!plugin_action_label(state).is_empty());
        }
        let error = BackendOpError {
            operation: BackendOpKind::Enable(BackendId::Alma),
            stage: "plugin",
            detail: "boom".to_owned(),
        };
        let line = error_line(&error);
        assert!(line.contains("Alma"), "{line}");
        assert!(line.contains("boom"), "{line}");
        assert!(!operation_label(&BackendOpKind::DetectAll).is_empty());
        assert!(!operation_label(&BackendOpKind::RefreshBackend(BackendId::Alma)).is_empty());
        assert!(!stage_label("unknown").is_empty());
    }

    #[test]
    fn default_target_mode_uses_both_config_values() {
        assert_eq!(
            DefaultTargetMode::from_config_values("", ""),
            DefaultTargetMode::FollowRecent
        );
        assert_eq!(
            DefaultTargetMode::from_config_values("alma", "helper"),
            DefaultTargetMode::FixedBot
        );
        assert_eq!(
            DefaultTargetMode::from_config_values("", "helper"),
            DefaultTargetMode::FixedBot
        );
    }

    #[test]
    fn stale_detect_all_does_not_overwrite_completed_enable() {
        let mut tracker = RowCommandTracker::default();
        // 1. 打开页面发起 DetectAll：快照代际 0、非 loading。
        let stale_detect = tracker.begin_global_detect();
        // 2. 用户打开开关发起 Enable：代际递增到 1 并锁定；完成后解锁。
        let enable_generation = tracker.begin_command();
        assert_eq!(enable_generation, 1);
        assert!(tracker.finish_command(enable_generation));
        // 3. 旧 DetectAll 晚到：代际落后，不得把已启用状态盖回旧快照。
        assert!(!tracker.accepts_global_detect(stale_detect));
        // 4. 同代际且非 loading 的新 DetectAll 结果仍可应用。
        let fresh = tracker.begin_global_detect();
        assert!(tracker.accepts_global_detect(fresh));
        // 5. 单行命令进行中拒绝任何探测结果，且过期回调不能提前解锁。
        let generation = tracker.begin_command();
        assert!(!tracker.accepts_global_detect(fresh));
        assert!(!tracker.finish_command(enable_generation));
        assert!(tracker.finish_command(generation));
        assert!(tracker.accepts_global_detect(tracker.begin_global_detect()));
    }

    #[test]
    fn save_error_line_contains_action_stage_and_detail() {
        let line = save_error_line("测试区", "磁盘只读");
        assert!(line.contains("测试区"), "{line}");
        assert!(line.contains("保存配置"), "{line}");
        assert!(line.contains("磁盘只读"), "{line}");
    }
}

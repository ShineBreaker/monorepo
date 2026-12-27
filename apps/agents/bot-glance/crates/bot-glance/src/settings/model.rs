//! 原生设置中心的纯状态辅助：页面标识、loopback URL 校验、探测摘要与失败三要素文案。

use crate::backend_runtime::{backend_display_name, BackendOpError, BackendOpKind};
use crate::i18n;
use bot_glance_core::backend::{BackendDetection, BackendId, PluginState};

/// 设置中心左侧固定导航的四页。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsPage {
    Backends,
    Pet,
    Assistant,
    General,
}

impl SettingsPage {
    pub const ALL: [Self; 4] = [Self::Backends, Self::Pet, Self::Assistant, Self::General];

    /// `gtk4::Stack` 页面名（稳定 ASCII，避免本地化影响切换）。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Backends => "backends",
            Self::Pet => "pet",
            Self::Assistant => "assistant",
            Self::General => "general",
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Backends => i18n::t("wt.settings.nav_backends"),
            Self::Pet => i18n::t("wt.settings.nav_pet"),
            Self::Assistant => i18n::t("wt.settings.nav_assistant"),
            Self::General => i18n::t("wt.settings.nav_general"),
        }
    }
}

/// 校验并规范化 `[backends.alma].url`：仅允许 loopback `http://`，自动补齐尾斜杠。
/// 规则与 core 的配置校验一致，失焦时在此先报错，避免把非法值传给保存。
pub fn validate_loopback_url(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let invalid = || i18n::t("wt.settings.url_invalid");
    let mut url = url::Url::parse(trimmed).map_err(|_| invalid())?;
    let loopback = url
        .host_str()
        .is_some_and(|host| host == "127.0.0.1" || host == "localhost" || host == "[::1]");
    if url.scheme() != "http"
        || !loopback
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(invalid());
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut().map_err(|_| invalid())?.push("");
    }
    Ok(url.to_string())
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

fn backend_arg(id: BackendId) -> &'static str {
    backend_display_name(id)
}

/// 失败操作用户可读名称（「失败什么」）。
pub fn operation_label(operation: &BackendOpKind) -> String {
    match operation {
        BackendOpKind::Enable(id) => {
            i18n::t_args("wt.settings.op_enable", &[("backend", backend_arg(*id))])
        }
        BackendOpKind::Disable(id) => {
            i18n::t_args("wt.settings.op_disable", &[("backend", backend_arg(*id))])
        }
        BackendOpKind::ResyncPlugin(id) => {
            i18n::t_args("wt.settings.op_resync", &[("backend", backend_arg(*id))])
        }
        BackendOpKind::UninstallPlugin(id) => {
            i18n::t_args("wt.settings.op_uninstall", &[("backend", backend_arg(*id))])
        }
        BackendOpKind::DetectAll => i18n::t("wt.settings.op_detect"),
        BackendOpKind::ListAllBots => i18n::t("wt.settings.op_list_bots"),
        BackendOpKind::ReloadConfig => i18n::t("wt.settings.op_reload"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_pages_have_stable_names_and_titles() {
        assert_eq!(SettingsPage::ALL.len(), 4);
        assert_eq!(
            SettingsPage::ALL.map(SettingsPage::name),
            ["backends", "pet", "assistant", "general"]
        );
        assert_eq!(
            SettingsPage::Backends.title(),
            i18n::t("wt.settings.nav_backends")
        );
        assert_eq!(SettingsPage::Pet.title(), i18n::t("wt.settings.nav_pet"));
        assert_eq!(
            SettingsPage::Assistant.title(),
            i18n::t("wt.settings.nav_assistant")
        );
        assert_eq!(
            SettingsPage::General.title(),
            i18n::t("wt.settings.nav_general")
        );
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
}

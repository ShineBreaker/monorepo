//! 双进程 Unix Domain Socket NDJSON 协议：
//! - CLI 客户端（`--open-settings` / `--toggle-prompt` / `--big-bang` / `--status` / `--quit` 等）→ 常驻守护进程 `bot-glance`
//! - 常驻守护进程 `bot-glance` ↔ 按需 GTK4 前端 `bot-glance-ui`
//!
//! 套接字路径按 `XDG_RUNTIME_DIR`（回退 `/tmp`）与配置目录哈希隔离，保证隔离测试实例绝不撞上宿主常驻进程。

use bot_glance_backend_api::{
    BackendCapabilities, BackendDetection, BackendId, BotProfile, PluginState,
};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// 解析当前配置域对应的控制套接字路径（权限 `0700` 目录 + `0600` socket）。
pub fn control_socket_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("BOT_GLANCE_CONTROL_SOCKET") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // SAFETY: libc::geteuid 仅读取当前进程有效 UID，无内存安全前提。
            let uid = unsafe { libc::geteuid() };
            std::env::temp_dir().join(format!("bot-glance-runtime-{uid}"))
        });
    let config_key = crate::config::config_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "default".to_owned());
    let mut hasher = DefaultHasher::new();
    config_key.hash(&mut hasher);
    let tag = format!("{:016x}", hasher.finish());
    runtime_dir
        .join("bot-glance")
        .join(format!("control-{tag}.sock"))
}

/// 后端单行状态快照（直接复用 `bot-glance-backend-api` 的可序列化领域类型）。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackendStatusDto {
    pub id: BackendId,
    pub display_name: String,
    pub enabled: bool,
    pub detection: BackendDetection,
    pub plugin_state: PluginState,
    pub capabilities: BackendCapabilities,
    pub bots: Vec<BotProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bots_error: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackendSnapshotDto {
    pub statuses: Vec<BackendStatusDto>,
}

impl BackendSnapshotDto {
    pub fn status(&self, id: BackendId) -> Option<&BackendStatusDto> {
        self.statuses.iter().find(|s| s.id == id)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptTargetDto {
    #[default]
    Auto,
    Bot {
        backend: BackendId,
        bot_id: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct PromptTargetStateDto {
    pub enabled_backends: Vec<BackendId>,
    pub bots: Vec<BotProfile>,
    pub selected: PromptTargetDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_active: Option<PromptTargetDto>,
    pub workspace_backends: Vec<BackendId>,
    pub workspace_targets: Vec<(BackendId, String)>,
    pub window_available_backends: Vec<BackendId>,
}

pub type QuotaReadingDto = crate::pet::quota::Reading;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiStateSnapshot {
    pub backend_snapshot: BackendSnapshotDto,
    pub prompt_target: PromptTargetStateDto,
    pub quota_readings: Vec<QuotaReadingDto>,
    pub dsh_main_available: bool,
    pub ds_bot_bound: bool,
    pub status_summary: String,
    /// 当前是否正在展示桌宠或徽章，用于设置页反馈与位置重置按钮可用性。
    pub companion_mode: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BackendCommandDto {
    Enable { id: BackendId },
    Disable { id: BackendId },
    ResyncPlugin { id: BackendId },
    UninstallPlugin { id: BackendId },
    DetectAll,
    ListAllBots,
    RefreshBackend { id: BackendId },
    ReconnectBackend { id: BackendId },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackendOpErrorDto {
    pub action: String,
    pub stage: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastKindDto {
    NeedsInput,
    Error,
    Done,
    Info,
}

/// 宠物右键菜单项树（供按需 UI 进程渲染）。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MenuItemDto {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub separator: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<MenuItemDto>,
}

/// 客户端（CLI 或 `bot-glance-ui`）发给守护进程的 NDJSON 帧。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// CLI 一次性指令。
    Cli { commands: Vec<CliCommand> },
    /// UI 进程握手登记，从此该连接转入双向长连接模式。
    RegisterUi,
    /// UI 发起的请求（带关联 `id`，守护进程返回 `ServerMessage::Response`）。
    UiRequest { id: u64, request: UiRequestKind },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum CliCommand {
    OpenMain,
    OpenSettings { page: Option<String> },
    OpenSession { session_id: String },
    TogglePrompt,
    BigBang,
    Status,
    Eval { script: String },
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiRequestKind {
    GetState,
    BackendCommand {
        command: BackendCommandDto,
    },
    SubmitPrompt {
        text: String,
        paths: Vec<PathBuf>,
        target: Option<PromptTargetDto>,
    },
    SelectPromptTarget {
        target: PromptTargetDto,
    },
    NewChat,
    OpenDshMain,
    OpenBackendWindow {
        backend: BackendId,
        bot_id: Option<String>,
        conversation_id: Option<String>,
    },
    OpenSession {
        session_id: String,
    },
    SaveLaunchUrl {
        text: String,
    },
    ReloadConfig,
    PromotePet,
    Reconnect,
    ResetBadgePosition,
    PetMenuAction {
        pet_id: String,
        action: String,
    },
    PickMeme {
        pet_id: String,
        name: String,
    },
    Quit,
}

/// 桌面伴侣的全局逻辑坐标。输出原点和连接器用于两进程间的多屏换算。
pub type AnchorRect = (i32, i32, i32, i32);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupAnchor {
    pub id: String,
    pub output: String,
    pub area: AnchorRect,
    pub body: AnchorRect,
    pub toast: AnchorRect,
}

/// 守护进程发给客户端（CLI 或 `bot-glance-ui`）的 NDJSON 帧。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// CLI 一次性回答。
    CliReply { ok: bool, output: String },
    /// 对 `UiRequest` 的关联回答。
    Response {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        op_error: Option<BackendOpErrorDto>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<UiStateSnapshot>,
    },
    /// 守护进程主动推送给 `bot-glance-ui` 的界面展示/事件指令。
    Push { event: DaemonPush },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum DaemonPush {
    PopupAnchors {
        anchors: Vec<PopupAnchor>,
    },
    ShowSettings {
        page: String,
    },
    TogglePrompt {
        #[serde(default)]
        pet_id: Option<String>,
        anchor: (i32, i32, i32, i32),
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        paths: Vec<PathBuf>,
        /// true = 强制展开并填充内容；false = 开关切换。
        #[serde(default)]
        force_open: bool,
    },
    OpenBigBang {
        #[serde(default)]
        pet_id: Option<String>,
        anchor: (i32, i32, i32, i32),
        #[serde(default)]
        text: Option<String>,
    },
    DismissToast {
        backend: BackendId,
        /// 空值用于后端重连或停用，只清除该后端。
        target: Option<String>,
    },
    ShowToast {
        anchor: (i32, i32, i32, i32),
        title: String,
        status: String,
        kind: ToastKindDto,
        #[serde(default)]
        badge: Option<String>,
        #[serde(default)]
        backend: Option<BackendId>,
        #[serde(default)]
        bot_id: Option<String>,
        #[serde(default)]
        conversation_id: Option<String>,
        #[serde(default)]
        session_id: Option<String>,
        #[serde(default)]
        duration_secs: u64,
    },
    ShowContextMenu {
        anchor: (i32, i32),
        pet_id: String,
        items: Vec<MenuItemDto>,
    },
    ShowMemePicker {
        anchor: (i32, i32),
        pet_id: String,
        memes: Vec<(String, String, PathBuf)>,
    },
    ShowAbout {
        #[serde(default)]
        pet_id: Option<String>,
        anchor: (i32, i32),
        title: String,
        lines: Vec<String>,
    },
    PromptSubmitted,
    PromptFailed {
        reason: String,
    },
    StateUpdated {
        state: UiStateSnapshot,
    },
    Shutdown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_messages_roundtrip_as_single_line_ndjson() {
        let msg = ServerMessage::Push {
            event: DaemonPush::ShowToast {
                anchor: (100, 200, 52, 52),
                title: "任务完成".to_owned(),
                status: "已完成".to_owned(),
                kind: ToastKindDto::Done,
                badge: Some("Alma".to_owned()),
                backend: Some(BackendId::Alma),
                bot_id: Some("b1".to_owned()),
                conversation_id: None,
                session_id: None,
                duration_secs: 6,
            },
        };
        let line = serde_json::to_string(&msg).expect("serialize");
        assert!(!line.contains('\n'));
        let decoded: ServerMessage = serde_json::from_str(&line).expect("deserialize");
        assert_eq!(decoded, msg);
    }
}

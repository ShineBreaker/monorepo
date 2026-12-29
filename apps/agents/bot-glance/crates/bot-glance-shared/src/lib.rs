//! 驻留守护进程 `bot-glance` 与按需 GTK4 前端 `bot-glance-ui` 共享的纯 Rust 应用层：
//! 配置、日志、调试开关、DSH 前端解析、双进程 Unix Socket IPC 协议、工作态短句与桌宠纯领域模型。
//!
//! 绝不依赖 GTK4、Wayland、GStreamer、libvpx 或任何重型图形/网络库。

pub use bot_glance_core::{i18n, security, ui_state};
pub use bot_glance_dsh_adapter::{auth, ds_bot, dsh_client, dsh_link, retry, session_tracker};

pub mod config;
pub mod debug;
pub mod dsh_frontend;
pub mod ipc;
pub mod logging;
pub mod pet;
pub mod window_types;
pub mod work_phrases;

//! 可配置的 DSH 前端启动器：所有交互统一生成 `dsh://` 深链并交给选定的前端。
//!
//! 目前只适配 `dsh-glance`：`dsh://open` 兼容上游，`dsh://session/<id>` 由 dsh-glance
//! 的 DSH 插件扩展。前端选择保存在 `[dsh].frontend`，以后可以在这里扩展更多实现。

use crate::i18n;
use std::process::{Command, Stdio};

/// 当前支持的 DSH 前端 id 列表。
pub const SUPPORTED: &[&str] = &["dsh-glance"];

pub fn supports(frontend: &str) -> bool {
    SUPPORTED.contains(&frontend.trim())
}

fn command_for(frontend: &str) -> Option<std::ffi::OsString> {
    match frontend.trim() {
        "dsh-glance" => {
            Some(std::env::var_os("DSH_GLANCE_BIN").unwrap_or_else(|| "dsh-glance".into()))
        }
        _ => None,
    }
}

/// 用配置的 DSH 前端打开一个 `dsh://` URI；失败时返回本地化错误文本。
pub fn launch(frontend: &str, uri: &str) -> Result<(), String> {
    let Some(program) = command_for(frontend) else {
        return Err(i18n::t_args(
            "core.dsh_frontend.unsupported",
            &[("frontend", frontend)],
        ));
    };
    let mut child = Command::new(&program)
        .arg(uri)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            i18n::t_args(
                "core.dsh_frontend.open_failed",
                &[("frontend", frontend), ("reason", &error.to_string())],
            )
        })?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open_uri(frontend: &str) -> Result<(), String> {
    launch(frontend, &bot_glance_dsh_adapter::dsh_link::open_uri())
}

pub fn open_session(frontend: &str, session_id: &str) -> Result<(), String> {
    launch(
        frontend,
        &bot_glance_dsh_adapter::dsh_link::session_uri(session_id),
    )
}

#[cfg(test)]
mod tests {
    use super::{command_for, supports};

    #[test]
    fn only_dsh_glance_is_supported_for_now() {
        assert!(supports("dsh-glance"));
        assert!(!supports("deepseek-harness-desktop"));
        assert!(command_for("dsh-glance").is_some());
        assert!(command_for("other").is_none());
    }
}

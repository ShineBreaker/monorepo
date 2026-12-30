//! DSH 前端启动器：官方桌面版只支持打开主窗口，dsh-glance 另支持会话深链。

use crate::{dsh_link, i18n};
pub use bot_glance_dsh_adapter::DESKTOP_FRONTEND as DESKTOP;
use std::ffi::OsString;
use std::process::{Command, Stdio};

pub const GLANCE: &str = "dsh-glance";
pub const SUPPORTED: &[&str] = &[DESKTOP, GLANCE];

pub fn supports(frontend: &str) -> bool {
    SUPPORTED.contains(&frontend)
}

fn command_for(
    frontend: &str,
    session_id: Option<&str>,
    env_value: impl FnOnce(&str) -> Option<OsString>,
) -> Option<Command> {
    let (binary, key, uri) = match frontend {
        DESKTOP => {
            if session_id.is_some() {
                log::warn!("DeepSeek Harness Desktop does not support session links; opening only the main window");
            }
            (
                "deepseek-harness",
                "DEEPSEEK_HARNESS_BIN",
                dsh_link::open_uri(),
            )
        }
        GLANCE => (
            GLANCE,
            "DSH_GLANCE_BIN",
            session_id.map_or_else(dsh_link::open_uri, dsh_link::session_uri),
        ),
        _ => return None,
    };
    let mut command = Command::new(env_value(key).unwrap_or_else(|| binary.into()));
    command
        .arg(uri)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(command)
}

/// 按前端能力打开主窗口或会话；失败时返回本地化错误文本。
pub fn launch(frontend: &str, session_id: Option<&str>) -> Result<(), String> {
    let Some(mut command) = command_for(frontend, session_id, |key| std::env::var_os(key)) else {
        return Err(i18n::t_args(
            "core.dsh_frontend.unsupported",
            &[("frontend", frontend)],
        ));
    };
    let mut child = command.spawn().map_err(|error| {
        i18n::t_args(
            "core.dsh_frontend.open_failed",
            &[("frontend", frontend), ("reason", &error.to_string())],
        )
    })?;
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            log::warn!("cannot wait for DSH frontend: {error}");
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn desktop_only_opens_the_main_window() {
        for session in [None, Some("private/session?x=1")] {
            let command = command_for("deepseek-harness-desktop", session, |_| None).unwrap();
            assert_eq!(command.get_program(), OsStr::new("deepseek-harness"));
            assert!(command.get_args().eq([OsStr::new("dsh://open")]));
        }
    }

    #[test]
    fn glance_opens_the_main_window_or_an_encoded_session() {
        for (session, uri) in [
            (None, "dsh://open"),
            (Some("a/b ?#"), "dsh://session/a%2Fb%20%3F%23"),
        ] {
            let command = command_for("dsh-glance", session, |_| None).unwrap();
            assert_eq!(command.get_program(), OsStr::new("dsh-glance"));
            assert!(command.get_args().eq([OsStr::new(uri)]));
        }
    }

    #[test]
    fn overrides_replace_only_the_selected_executable() {
        for (frontend, key, uri) in [
            (DESKTOP, "DEEPSEEK_HARNESS_BIN", "dsh://open"),
            (GLANCE, "DSH_GLANCE_BIN", "dsh://session/abc"),
        ] {
            assert!(supports(frontend));
            let command = command_for(frontend, Some("abc"), |name| {
                assert_eq!(name, key);
                Some("/custom path/desktop".into())
            })
            .unwrap();
            assert_eq!(command.get_program(), OsStr::new("/custom path/desktop"));
            assert!(command.get_args().eq([OsStr::new(uri)]));
        }
    }

    #[test]
    fn unknown_frontends_are_not_commands() {
        for frontend in ["deepseek-harness", "other", "dsh-glance --flag"] {
            assert!(!supports(frontend));
            assert!(command_for(frontend, None, |_| None).is_none());
        }
    }
}

//! 从 `tools/nosd-helpers` 迁入的同步辅助子命令（不含 bluetooth）。
//!
//! `try_run_helper_subcommand` 接受不含程序名的完整参数列表，首项为子命令；
//! 未识别的子命令返回 `None`，由调用方继续自己的 CLI 分发。

pub mod apply;
pub mod gtk_refresh;
pub mod kde_apply;
pub mod portal;
pub mod vinput;
pub mod vscode_themes;
pub mod wl_probe;

use std::process::ExitCode;

/// 分派 nosd-helpers 兼容子命令。未知子命令返回 `None`。
pub fn try_run_helper_subcommand(args: &[String]) -> Option<ExitCode> {
    let sub = args.first()?.as_str();
    let rest = &args[1..];
    let code = match sub {
        "vscode-themes" => vscode_themes::run(rest),
        "kde-apply" | "kde-apply-scheme" => kde_apply::run(rest),
        "gtk-refresh" => gtk_refresh::run(rest),
        "khal-events" => crate::calendar::khal::run(rest),
        "eds-check" => crate::calendar::eds::run_check(rest),
        "eds-calendars" => crate::calendar::eds::run_calendars(rest),
        "eds-events" => crate::calendar::eds::run_events(rest),
        "eds" => match rest.first().map(String::as_str) {
            Some("check") => crate::calendar::eds::run_check(&rest[1..]),
            Some("calendars") => crate::calendar::eds::run_calendars(&rest[1..]),
            Some("events") => crate::calendar::eds::run_events(&rest[1..]),
            _ => {
                eprintln!("Usage: nosd-helpers eds <check|calendars|events> [ARGS...]");
                return Some(ExitCode::from(2));
            }
        },
        "apply" => apply::run(rest),
        "wl-probe" => wl_probe::run(rest),
        "vinput" => vinput::run(rest),
        "portal" => portal::run(rest),
        _ => return None,
    };
    Some(ExitCode::from(code as u8))
}

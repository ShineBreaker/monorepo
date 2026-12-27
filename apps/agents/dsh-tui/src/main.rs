//! `dsh-tui` 可执行入口：解析 CLI 选项、初始化界面语言并进入终端界面。

mod auth;
mod config;
mod ds_bot;
mod dsh_client;
mod i18n;
mod retry;
mod tui;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let config_path = config::config_path().ok();
    let env_lookup = |key: &str| std::env::var(key).ok();
    let locale_path = config_path.as_deref().unwrap_or_else(|| Path::new(""));
    i18n::set_active(i18n::resolve_process_locale(&env_lookup, locale_path));

    if arguments.len() == 1 {
        match arguments[0].to_str() {
            Some("-h") | Some("--help") => {
                println!("{}", i18n::t("tui.cli.help"));
                return ExitCode::SUCCESS;
            }
            Some("-V") | Some("--version") => {
                println!("dsh-tui {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    if arguments
        .iter()
        .any(|argument| argument.to_string_lossy().starts_with('-'))
    {
        eprintln!("{}", i18n::t("tui.cli.usage"));
        return ExitCode::from(2);
    }
    ExitCode::from(tui::run(arguments, config_path, &env_lookup))
}

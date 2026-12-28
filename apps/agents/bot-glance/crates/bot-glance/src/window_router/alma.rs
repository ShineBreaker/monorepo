use super::{BackendWindowLauncher, BackendWindowTarget};
use crate::i18n;
use bot_glance_core::backend::{BackendId, BotProfile};
use gtk4::prelude::*;
use std::time::Duration;

pub struct AlmaWindowLauncher;

impl BackendWindowLauncher for AlmaWindowLauncher {
    fn backend(&self) -> BackendId {
        BackendId::Alma
    }

    fn is_available(&self) -> bool {
        true
    }

    fn event_conversation(&self, event_id: &str, profile: Option<&BotProfile>) -> Option<String> {
        match profile {
            _ if event_id == "alma" => None,
            Some(bot) => bot.dm_thread_id.clone(),
            None => Some(event_id.to_owned()),
        }
    }

    fn open(&self, target: &BackendWindowTarget) -> Result<(), String> {
        open_alma_window(target.conversation_id.as_deref())
    }
}

/// 构造 Alma 桌面深度链接：有线程 id 时直达该会话，否则只唤起并前置 Alma 主窗口。
fn alma_deep_link(thread_id: Option<&str>) -> String {
    match thread_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => format!("alma://thread/{}", percent_encode_uri_segment(id)),
        None => "alma://thread".to_owned(),
    }
}

/// RFC 3986 非保留字符以外的字节做百分号编码，供 URI 单个 path segment 使用。
fn percent_encode_uri_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 用通用 XDG 激活流程启动 Alma 深链：通过当前 GDK 显示器的 `GAppLaunchContext`
/// 申请 xdg-activation token（Wayland 下自动带上最近一次用户输入的 serial），并注入
/// `XDG_ACTIVATION_TOKEN` / `DESKTOP_STARTUP_ID` 后再交给 GIO 拉起注册的 scheme handler。
/// Alma 的 URL handler desktop entry 没有声明 `StartupNotify=true`，所以不能依赖
/// `launch_default_for_uri` 自动申请 token，改为显式调用 `startup_notify_id`。
fn launch_alma_uri(uri: &str) -> Result<(), String> {
    let display = gtk4::gdk::Display::default().ok_or_else(|| i18n::t("core.alma.no_display"))?;
    let context = display.app_launch_context();
    let app = gtk4::gio::AppInfo::default_for_uri_scheme("alma")
        .ok_or_else(|| i18n::t("core.alma.no_handler"))?;
    if let Some(token) = context.startup_notify_id(Some(&app), &[]) {
        context.setenv("XDG_ACTIVATION_TOKEN", token.as_str());
        context.setenv("DESKTOP_STARTUP_ID", token.as_str());
    }
    app.launch_uris(&[uri], Some(&context))
        .map_err(|error| error.to_string())
}

/// 经 XDG scheme handler 唤起并前置 Alma 桌面窗口（`alma.desktop` 注册了 `x-scheme-handler/alma`）。
/// `alma://thread/<id>` 在 Alma 内部走 `menusDeliverLink`：先前置主窗口再切到对应会话。
fn open_alma_window(thread_id: Option<&str>) -> Result<(), String> {
    let uri = alma_deep_link(thread_id);
    let result: Result<(), String> =
        launch_alma_uri(&uri).or_else(|gio_error| -> Result<(), String> {
            log::debug!("GIO launch for {uri} failed ({gio_error}); falling back to xdg-open");
            let mut child = std::process::Command::new("xdg-open")
                .arg(&uri)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|error| error.to_string())?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        });
    result.map_err(|error| i18n::t_args("core.alma.open_failed", &[("reason", &error)]))?;
    // 启动请求发出后，用标准 foreign-toplevel 管理协议再显式激活 Alma 主窗口：
    // xdg-activation token 在 Alma 的异步单实例回调里会被 GDK 清掉，而该协议由合成器直接
    // 执行窗口激活（niri / sway / Hyprland 等 wlroots 系合成器均实现），不依赖特定 CLI。
    std::thread::spawn(|| {
        for _ in 0..20 {
            match crate::alma_focus::activate_alma_window() {
                Ok(true) => return,
                Ok(false) => std::thread::sleep(Duration::from_millis(150)),
                Err(error) => {
                    log::debug!("foreign-toplevel activation unavailable: {error}");
                    return;
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alma_deep_link_encodes_thread_ids_and_targets_the_home_window_without_one() {
        assert_eq!(
            alma_deep_link(Some("thread-123")),
            "alma://thread/thread-123"
        );
        assert_eq!(
            alma_deep_link(Some(" thread/a b?c ")),
            "alma://thread/thread%2Fa%20b%3Fc"
        );
        assert_eq!(alma_deep_link(Some("  ")), "alma://thread");
        assert_eq!(alma_deep_link(None), "alma://thread");
    }
}

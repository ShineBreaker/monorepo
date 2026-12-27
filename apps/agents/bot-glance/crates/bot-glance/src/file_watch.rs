//! 配置目录的文件变化监视。
//!
//! `config.toml` 变化触发重载，`launch-url` / `session` 变化只让已经放弃的连接桥重连。
//! 两种文件都由设置插件原子替换，所以监视目录而不是文件本身。
//! 连接桥停在缺凭据的等待状态时，凭据出现也要重新发起连接。

use crate::{auth, config, pet};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const COALESCE_MS: u64 = 200;

thread_local! {
    /// 监视器要一直活着才继续收到变化通知。
    static MONITOR: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
    /// 桌宠素材目录的监视器。
    static PET_MONITOR: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
}

/// 一条文件监视事件是否碰到了 `watched`：直接写入时它在 `file`，移入/移出目录时也在 `file`；
/// 同目录内的原子替换在目录监视器里是一条 RENAMED，`file` 是临时文件，`other_file` 才是目标文件。
fn touches_path(watched: &Path, file: Option<&Path>, other_file: Option<&Path>) -> bool {
    [file, other_file]
        .into_iter()
        .flatten()
        .any(|path| path == watched)
}

/// 凭据文件（launch-url / session）出现或更新时，只有连接桥已经放弃（5 次重试都失败）
/// 或停在缺凭据的等待状态才需要立即重连；正在重试期间它会自己重新读取凭据，已连接时也不必打断。
fn should_retry_after_credentials(status: Option<&crate::window_types::BridgeSnapshot>) -> bool {
    matches!(
        status,
        Some(
            crate::window_types::BridgeSnapshot::Failed(_)
                | crate::window_types::BridgeSnapshot::NeedsSetup(_)
        )
    )
}

/// 监视配置目录，按 200ms 合并事件后分流给配置重载和连接桥重连。
pub fn install(on_config_changed: Rc<dyn Fn()>, on_credentials_changed: Rc<dyn Fn()>) {
    let Ok(path) = config::config_path() else {
        return;
    };
    let Some(directory) = path.parent() else {
        return;
    };
    let frontend_dir = auth::frontend_config_dir().ok();
    let credential_paths: Vec<_> = [
        auth::launch_url_path().ok(),
        auth::session_path().ok(),
        frontend_dir.as_ref().map(|dir| dir.join("launch-url")),
        frontend_dir.as_ref().map(|dir| dir.join("session")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let monitor = match gio::File::for_path(directory)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    {
        Ok(monitor) => monitor,
        Err(error) => {
            log::warn!("cannot watch the configuration directory: {error}");
            return;
        }
    };
    let scheduled = Rc::new(Cell::new(false));
    let pending = Rc::new(Cell::new((false, false)));
    let watched = path.clone();
    monitor.connect_changed(move |_, file, other_file, _| {
        let file = file.path();
        let other_file = other_file.and_then(|other| other.path());
        let config_event = touches_path(&watched, file.as_deref(), other_file.as_deref());
        let credentials_event = credential_paths
            .iter()
            .any(|credential| touches_path(credential, file.as_deref(), other_file.as_deref()));
        if !config_event && !credentials_event {
            return;
        }
        let (config_pending, credentials_pending) = pending.get();
        pending.set((
            config_pending || config_event,
            credentials_pending || credentials_event,
        ));
        if scheduled.replace(true) {
            return;
        }
        let scheduled = Rc::clone(&scheduled);
        let pending = Rc::clone(&pending);
        let on_config_changed = Rc::clone(&on_config_changed);
        let on_credentials_changed = Rc::clone(&on_credentials_changed);
        glib::timeout_add_local_once(Duration::from_millis(COALESCE_MS), move || {
            scheduled.set(false);
            let (config_event, credentials_event) = pending.replace((false, false));
            if config_event {
                on_config_changed();
            }
            if credentials_event {
                on_credentials_changed();
            }
        });
    });
    MONITOR.with(|slot| *slot.borrow_mut() = Some(monitor));
}

/// 监视 bot-glance 管理的桌宠素材目录；插件把下载好的素材原子 rename 进来时通知应用。
/// 目录不存在时先创建父目录（仅空目录），保证监视器能挂上。
pub fn watch_pet_assets(on_changed: Rc<dyn Fn()>) {
    let Some(assets_dir) = pet::assets::managed_root() else {
        return;
    };
    let Some(parent) = assets_dir.parent() else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(parent) {
        log::warn!(
            "cannot create pet asset directory {}: {error}",
            parent.display()
        );
        return;
    }
    let monitor = match gio::File::for_path(parent)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    {
        Ok(monitor) => monitor,
        Err(error) => {
            log::warn!("cannot watch the pet asset directory: {error}");
            return;
        }
    };
    let watched = assets_dir;
    let scheduled = Rc::new(Cell::new(false));
    monitor.connect_changed(move |_, file, other_file, _| {
        let file = file.path();
        let other_file = other_file.and_then(|other| other.path());
        if !touches_path(&watched, file.as_deref(), other_file.as_deref()) {
            return;
        }
        if scheduled.replace(true) {
            return;
        }
        let scheduled = Rc::clone(&scheduled);
        let on_changed = Rc::clone(&on_changed);
        glib::timeout_add_local_once(Duration::from_millis(COALESCE_MS), move || {
            scheduled.set(false);
            on_changed();
        });
    });
    PET_MONITOR.with(|slot| *slot.borrow_mut() = Some(monitor));
}

/// 凭据文件变化且桥已经停在失败状态时，从头再连一次。
pub fn retry_bridge_after_credentials(
    status: Option<&crate::window_types::BridgeSnapshot>,
    reconnect: &dyn Fn(),
) {
    if should_retry_after_credentials(status) {
        log::info!("credentials changed; retrying the DSH connection");
        reconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::{retry_bridge_after_credentials, touches_path};
    use crate::i18n::LocalizedMessage;
    use crate::window_types::BridgeSnapshot;
    use std::path::Path;

    /// 直接写入与原子替换都要触发重载：同目录 rename 在目录监视器里是 RENAMED，
    /// `file` 是临时文件、`other_file` 才是目标文件。
    #[test]
    fn config_events_are_matched_for_both_direct_writes_and_atomic_replacement() {
        let watched = Path::new("/config/bot-glance/config.toml");
        let temporary = Path::new("/config/bot-glance/.config.toml.123.456.tmp");

        assert!(touches_path(watched, Some(watched), None));
        assert!(touches_path(watched, Some(watched), Some(temporary)));
        assert!(touches_path(watched, Some(temporary), Some(watched)));
        assert!(!touches_path(watched, Some(temporary), None));
        assert!(!touches_path(watched, None, None));
    }

    /// 只有桥已经停在失败状态，凭据文件变化才需要重新发起连接；重试中它会自己重读，已连接不必打断。
    #[test]
    fn credential_updates_only_restart_the_bridge_after_it_gave_up() {
        let attempted = std::cell::Cell::new(0);
        let retry = || attempted.set(attempted.get() + 1);

        retry_bridge_after_credentials(
            Some(&BridgeSnapshot::Failed(LocalizedMessage::new(
                "wt.toast.status_error",
            ))),
            &retry,
        );
        assert_eq!(attempted.get(), 1);
        retry_bridge_after_credentials(
            Some(&BridgeSnapshot::NeedsSetup(LocalizedMessage::new(
                "wt.toast.status_needs_input",
            ))),
            &retry,
        );
        assert_eq!(attempted.get(), 2);
        retry_bridge_after_credentials(None, &retry);
        retry_bridge_after_credentials(Some(&BridgeSnapshot::Connecting { attempt: 1 }), &retry);
        retry_bridge_after_credentials(Some(&BridgeSnapshot::Connected), &retry);
        assert_eq!(attempted.get(), 2);
    }
}

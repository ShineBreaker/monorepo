//! 基于 Linux `inotify` + Tokio `AsyncFd` 的轻量文件变化监视器（零 GLib 线程池）。
//!
//! 监视配置目录（`config.toml`、`launch-url`、`session`）与桌宠素材父目录；按 200ms 合并事件。

use bot_glance_shared::{auth, config, pet, window_types::BridgeSnapshot};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc;

const COALESCE_MS: u64 = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WatchEvent {
    ConfigChanged,
    CredentialsChanged,
    PetAssetsChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WatchKind {
    ConfigDir,
    FrontendDir,
    PetAssetsParent,
}

/// 凭据文件出现或更新时，只有连接桥已放弃或停在缺凭据等待态才需要立即重连。
pub fn should_retry_after_credentials(status: Option<&BridgeSnapshot>) -> bool {
    matches!(
        status,
        Some(BridgeSnapshot::Failed(_) | BridgeSnapshot::NeedsSetup(_))
    )
}

/// 凭据文件变化且桥已停在失败态时重连。
pub fn retry_bridge_after_credentials(status: Option<&BridgeSnapshot>, reconnect: &dyn Fn()) {
    if should_retry_after_credentials(status) {
        log::info!("credentials changed; retrying the DSH connection");
        reconnect();
    }
}

/// 启动非阻塞 `inotify` 异步监视任务，变化事件经 `tx` 送回守护进程主循环。
pub fn spawn_watcher(tx: mpsc::UnboundedSender<WatchEvent>) {
    // SAFETY: `inotify_init1` 仅按位标志创建内核 fd，无指针参数。
    let raw_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if raw_fd < 0 {
        log::warn!(
            "file_watch: inotify_init1 failed: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    // SAFETY: `raw_fd >= 0` 是刚创建的合法文件描述符。
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let mut watches: HashMap<i32, WatchKind> = HashMap::new();
    let mask = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_ATTRIB;

    let mut add = |dir: &Path, kind: WatchKind| {
        let _ = std::fs::create_dir_all(dir);
        let Ok(cpath) = CString::new(dir.as_os_str().as_encoded_bytes()) else {
            return;
        };
        // SAFETY: `fd` 是有效 inotify fd，`cpath` 是以 NUL 结尾的合法 C 字符串。
        let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), cpath.as_ptr(), mask) };
        if wd >= 0 {
            watches.insert(wd, kind);
        } else {
            log::debug!(
                "file_watch: cannot watch {}: {}",
                dir.display(),
                std::io::Error::last_os_error()
            );
        }
    };

    let config_file_name = config::config_path()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_os_string()));
    if let Ok(cfg) = config::config_path() {
        if let Some(dir) = cfg.parent() {
            add(dir, WatchKind::ConfigDir);
        }
    }
    if let Ok(front_dir) = auth::frontend_config_dir() {
        if config::config_path()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .as_deref()
            != Some(front_dir.as_path())
        {
            add(&front_dir, WatchKind::FrontendDir);
        }
    }
    let pet_dir_name: Option<PathBuf> = pet::assets::managed_root();
    if let Some(root) = &pet_dir_name {
        if let Some(parent) = root.parent() {
            add(parent, WatchKind::PetAssetsParent);
        }
    }

    if watches.is_empty() {
        return;
    }

    #[allow(
        deprecated,
        reason = "OwnedFd from inotify_init1 owns the kernel fd exclusively for AsyncFd lifetime"
    )]
    let Ok(async_fd) = AsyncFd::new(fd) else {
        log::warn!("file_watch: cannot register inotify fd with tokio");
        return;
    };

    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        let mut pending_cfg = false;
        let mut pending_cred = false;
        let mut pending_pet = false;
        let mut flush_deadline: Option<tokio::time::Instant> = None;

        loop {
            let sleep_fut = async {
                match flush_deadline {
                    Some(dl) => tokio::time::sleep_until(dl).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = sleep_fut => {
                    flush_deadline = None;
                    if pending_cfg {
                        pending_cfg = false;
                        let _ = tx.send(WatchEvent::ConfigChanged);
                    }
                    if pending_cred {
                        pending_cred = false;
                        let _ = tx.send(WatchEvent::CredentialsChanged);
                    }
                    if pending_pet {
                        pending_pet = false;
                        let _ = tx.send(WatchEvent::PetAssetsChanged);
                    }
                }
                ready = async_fd.readable() => {
                    let Ok(mut guard) = ready else {
                        break;
                    };
                    loop {
                        // SAFETY: `async_fd` 持有有效 inotify fd，`buf` 是栈上可写数组。
                        let n = unsafe {
                            libc::read(
                                async_fd.as_raw_fd(),
                                buf.as_mut_ptr().cast(),
                                buf.len(),
                            )
                        };
                        if n <= 0 {
                            let err = std::io::Error::last_os_error();
                            if err.kind() == std::io::ErrorKind::WouldBlock {
                                guard.clear_ready();
                                break;
                            }
                            return;
                        }
                        let mut offset = 0usize;
                        let total = n as usize;
                        let header_size = std::mem::size_of::<libc::inotify_event>();
                        while offset + header_size <= total {
                            // SAFETY: 内核按 `inotify_event` 布局写入 `buf`，`read_unaligned` 避免对齐风险。
                            let ev = unsafe {
                                std::ptr::read_unaligned(
                                    buf.as_ptr().add(offset).cast::<libc::inotify_event>(),
                                )
                            };
                            let name_start = offset + header_size;
                            let name_end = (name_start + ev.len as usize).min(total);
                            let name = if ev.len > 0 && name_end > name_start {
                                CStr::from_bytes_until_nul(&buf[name_start..name_end])
                                    .ok()
                                    .and_then(|c| c.to_str().ok())
                            } else {
                                None
                            };
                            if let (Some(kind), Some(name)) = (watches.get(&ev.wd), name) {
                                match kind {
                                    WatchKind::ConfigDir => {
                                        if config_file_name.as_deref().and_then(|n| n.to_str()) == Some(name) {
                                            pending_cfg = true;
                                        } else if matches!(name, "launch-url" | "session") {
                                            pending_cred = true;
                                        }
                                    }
                                    WatchKind::FrontendDir => {
                                        if matches!(name, "launch-url" | "session") {
                                            pending_cred = true;
                                        }
                                    }
                                    WatchKind::PetAssetsParent => {
                                        if pet_dir_name
                                            .as_ref()
                                            .and_then(|p| p.file_name())
                                            .and_then(|n| n.to_str())
                                            == Some(name)
                                        {
                                            pending_pet = true;
                                        }
                                    }
                                }
                                if pending_cfg || pending_cred || pending_pet {
                                    flush_deadline = Some(
                                        tokio::time::Instant::now()
                                            + Duration::from_millis(COALESCE_MS),
                                    );
                                }
                            }
                            offset = name_end;
                        }
                    }
                }
            }
        }
    });
}

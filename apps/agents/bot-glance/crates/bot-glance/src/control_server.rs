//! 守护进程控制套接字（`control.sock`）：
//! 1. CLI 快捷转发（`--status`、`--open-settings`、`--toggle-prompt`、`--big-bang`、`--quit` 等，
//!    直达驻留守护进程，不为状态查询初始化 GTK）；
//! 2. 守护进程 ↔ 按需 GTK4 前端（`bot-glance-ui`）双向长连接与按需拉起管理。

use bot_glance_core::i18n;
use bot_glance_shared::ipc::{
    control_socket_path, CliCommand, ClientMessage, DaemonPush, ServerMessage, UiRequestKind,
};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

/// 尝试以 CLI 客户端身份连接已在运行的守护进程并发送指令。
/// 返回 `Ok(Some((ok, output)))` 表示已由现有实例处理；`Ok(None)` 表示当前没有运行中的实例。
pub fn try_send_cli(commands: &[CliCommand]) -> Result<Option<(bool, String)>, String> {
    let path = control_socket_path();
    let mut stream = match StdUnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(e) if instance_absent(&e) => return Ok(None),
        Err(e) => return Err(format!("无法连接守护进程：{e}")),
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let msg = ClientMessage::Cli {
        commands: commands.to_vec(),
    };
    let mut line = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("无法发送 CLI 指令：{e}"))?;
    let mut reader = BufReader::new(stream);
    let mut reply_line = String::new();
    reader
        .read_line(&mut reply_line)
        .map_err(|e| format!("无法读取守护进程应答：{e}"))?;
    parse_cli_reply(&reply_line).map(Some)
}

fn instance_absent(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    )
}

fn parse_cli_reply(reply_line: &str) -> Result<(bool, String), String> {
    let reply: ServerMessage = serde_json::from_str(reply_line.trim())
        .map_err(|e| i18n::t_args("core.cli.bad_reply", &[("error", &e.to_string())]))?;
    match reply {
        ServerMessage::CliReply { ok, output } => Ok((ok, output)),
        _ => Err(i18n::t("core.cli.unexpected")),
    }
}

/// 守护进程主循环收到的控制事件。
pub enum ControlEvent {
    Cli {
        commands: Vec<CliCommand>,
        reply: oneshot::Sender<(bool, String)>,
        flushed: oneshot::Receiver<()>,
    },
    UiConnected {
        tx: mpsc::UnboundedSender<ServerMessage>,
    },
    UiDisconnected {
        tx: mpsc::UnboundedSender<ServerMessage>,
    },
    UiRequest {
        id: u64,
        request: UiRequestKind,
        reply: mpsc::UnboundedSender<ServerMessage>,
    },
}

/// 绑定并监听控制套接字（`0700` 目录 + `0600` socket）；自动清理失效的陈旧套接字。
pub fn bind_control_listener() -> Result<(UnixListener, PathBuf), String> {
    let path = control_socket_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建控制目录 {}：{e}", parent.display()))?;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    if path.exists() {
        // 如果还能连上，说明已有实例存活，绝不能删掉它的套接字。
        match StdUnixStream::connect(&path) {
            Ok(_) => return Err(format!("已有 bot-glance 实例在运行：{}", path.display())),
            Err(e) if instance_absent(&e) => {
                std::fs::remove_file(&path).map_err(|e| format!("无法清理旧控制套接字：{e}"))?;
            }
            Err(e) => return Err(format!("无法检查控制套接字：{e}")),
        }
    }
    let listener = UnixListener::bind(&path)
        .map_err(|e| format!("无法绑定控制套接字 {}：{e}", path.display()))?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok((listener, path))
}

/// 在当前 Tokio 运行时上接收控制连接。
pub fn spawn_accept_loop(listener: UnixListener, events: mpsc::UnboundedSender<ControlEvent>) {
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let events = events.clone();
            tokio::spawn(handle_connection(stream, events));
        }
    });
}

async fn handle_connection(stream: UnixStream, events: mpsc::UnboundedSender<ControlEvent>) {
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = TokioBufReader::new(read_half).lines();
    let Ok(Some(first_line)) = lines.next_line().await else {
        return;
    };
    let Ok(first_msg) = serde_json::from_str::<ClientMessage>(first_line.trim()) else {
        return;
    };

    match first_msg {
        ClientMessage::Cli { commands } => {
            let (tx, rx) = oneshot::channel();
            let (written, flushed) = oneshot::channel();
            if events
                .send(ControlEvent::Cli {
                    commands,
                    reply: tx,
                    flushed,
                })
                .is_err()
            {
                return;
            }
            if let Ok((ok, output)) = rx.await {
                let reply = ServerMessage::CliReply { ok, output };
                if let Ok(mut text) = serde_json::to_string(&reply) {
                    text.push('\n');
                    if write_half.write_all(text.as_bytes()).await.is_ok() {
                        let _ = written.send(());
                    }
                }
            }
        }
        ClientMessage::RegisterUi => {
            let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ServerMessage>();
            let writer_task = tokio::spawn(async move {
                while let Some(msg) = out_rx.recv().await {
                    let Ok(mut text) = serde_json::to_string(&msg) else {
                        continue;
                    };
                    text.push('\n');
                    if write_half.write_all(text.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
            let _ = events.send(ControlEvent::UiConnected { tx: out_tx.clone() });
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match serde_json::from_str::<ClientMessage>(trimmed) {
                    Ok(ClientMessage::UiRequest { id, request }) => {
                        let _ = events.send(ControlEvent::UiRequest {
                            id,
                            request,
                            reply: out_tx.clone(),
                        });
                    }
                    Ok(_) => {}
                    Err(error) => {
                        log::debug!("control: ignored invalid UI frame: {error}");
                    }
                }
            }
            writer_task.abort();
            let _ = events.send(ControlEvent::UiDisconnected { tx: out_tx });
        }
        ClientMessage::UiRequest { .. } => {}
    }
}

const MAX_PENDING: usize = 64;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
type CliSender = oneshot::Sender<(bool, String)>;

/// 主循环顺带回收前端，不为每次开窗额外创建等待线程。
#[derive(Default)]
pub struct UiBridge {
    active_tx: Option<mpsc::UnboundedSender<ServerMessage>>,
    children: Vec<Child>,
    starting: Option<(u32, Instant)>,
    pending_pushes: Vec<DaemonPush>,
    waiting_cli: Vec<(CliSender, String)>,
}

impl UiBridge {
    pub fn on_connected(&mut self, tx: mpsc::UnboundedSender<ServerMessage>) {
        self.starting = None;
        let delivered = self
            .pending_pushes
            .drain(..)
            .all(|event| tx.send(ServerMessage::Push { event }).is_ok());
        if !delivered {
            self.fail_launch(&i18n::t("core.cli.disconnected"));
            return;
        }
        self.active_tx = Some(tx);
        for (reply, output) in self.waiting_cli.drain(..) {
            let _ = reply.send((true, output));
        }
    }

    pub fn on_disconnected(&mut self, tx: &mpsc::UnboundedSender<ServerMessage>) {
        if self
            .active_tx
            .as_ref()
            .is_some_and(|current| current.same_channel(tx))
        {
            self.active_tx = None;
        }
    }

    pub fn is_connected(&self) -> bool {
        self.active_tx.as_ref().is_some_and(|tx| !tx.is_closed())
    }

    pub fn push_if_connected(&self, event: DaemonPush) {
        if let Some(tx) = &self.active_tx {
            if tx.send(ServerMessage::Push { event }).is_err() {
                log::debug!("ui: state update skipped after disconnect");
            }
        }
    }

    /// 后端重连和会话恢复都不应该单独唤起 UI；启动中的旧提醒也必须撤销。
    pub fn dismiss_toast(
        &mut self,
        backend: bot_glance_core::backend::BackendId,
        target: Option<&str>,
    ) {
        self.pending_pushes.retain(|event| !matches!(event,
            DaemonPush::ShowToast {backend: Some(b), session_id, bot_id, ..}
                if *b == backend && target.is_none_or(|id| session_id.as_deref().or(bot_id.as_deref()) == Some(id))
        ));
        if self.is_connected() {
            self.push_if_connected(DaemonPush::DismissToast {
                backend,
                target: target.map(str::to_owned),
            });
        }
    }

    fn fail_launch(&mut self, reason: &str) {
        log::error!("ui: {reason}");
        self.starting = None;
        self.pending_pushes.clear();
        for (reply, _) in self.waiting_cli.drain(..) {
            let _ = reply.send((false, reason.to_owned()));
        }
    }

    pub fn check_children(&mut self) {
        let mut failure = None;
        self.children.retain_mut(|child| {
            let deadline = self
                .starting
                .filter(|(pid, _)| *pid == child.id())
                .map(|(_, deadline)| deadline);
            match child.try_wait() {
                Ok(Some(status)) => {
                    if deadline.is_some() {
                        failure = Some(i18n::t_args(
                            "core.cli.failed",
                            &[("status", &status.to_string())],
                        ));
                    } else if !status.success() {
                        log::warn!("ui: frontend exited abnormally: {status}");
                    }
                    false
                }
                Ok(None) => {
                    if deadline.is_some_and(|end| Instant::now() >= end) {
                        if let Err(err) = child.kill() {
                            log::warn!("ui: cannot stop unresponsive frontend: {err}");
                        }
                        failure = Some(i18n::t("core.cli.timeout"));
                    }
                    true
                }
                Err(err) => {
                    log::warn!("ui: cannot inspect child: {err}");
                    if deadline.is_some() {
                        failure = Some(i18n::t_args(
                            "core.cli.child",
                            &[("error", &err.to_string())],
                        ));
                    }
                    false
                }
            }
        });
        if let Some(reason) = failure {
            self.fail_launch(&reason);
        }
    }

    pub fn pending_count(&self) -> usize {
        self.pending_pushes.len()
    }

    pub fn reply_after_registration(&mut self, reply: CliSender, output: String) {
        self.waiting_cli.push((reply, output));
    }

    pub fn push_or_launch(&mut self, event: DaemonPush, socket_path: &Path) -> bool {
        if let Some(tx) = &self.active_tx {
            if tx
                .send(ServerMessage::Push {
                    event: event.clone(),
                })
                .is_ok()
            {
                return true;
            }
            self.active_tx = None;
        }
        if self.pending_pushes.len() >= MAX_PENDING {
            log::warn!("ui: launch queue full");
            return false;
        }
        if self.starting.is_none() {
            match spawn_ui_process(socket_path) {
                Ok(child) => {
                    self.starting = Some((child.id(), Instant::now() + HANDSHAKE_TIMEOUT));
                    self.children.push(child);
                }
                Err(err) => {
                    self.fail_launch(&err);
                    return false;
                }
            }
        }
        self.pending_pushes.push(event);
        true
    }

    pub fn shutdown_ui(&mut self) {
        if let Some(tx) = self.active_tx.take() {
            let _ = tx.send(ServerMessage::Push {
                event: DaemonPush::Shutdown,
            });
        }
        if let Some((pid, _)) = self.starting {
            if let Some(child) = self.children.iter_mut().find(|c| c.id() == pid) {
                if let Err(error) = child.kill() {
                    log::warn!("ui: cannot stop starting child: {error}");
                }
            }
            self.fail_launch(&i18n::t("core.cli.stopping"));
        }
    }
}

/// 通过软件渲染避免为每个窗口初始化 GL/Vulkan 渲染器。
fn spawn_ui_process(socket_path: &Path) -> Result<Child, String> {
    let exe = resolve_ui_binary();
    Command::new(&exe)
        .arg("--control-socket")
        .arg(socket_path)
        .env("GDK_DISABLE", "gl,vulkan")
        .env("GSK_RENDERER", "cairo")
        .env("MALLOC_ARENA_MAX", "2")
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| {
            i18n::t_args(
                "core.cli.launch",
                &[
                    ("path", &exe.display().to_string()),
                    ("error", &e.to_string()),
                ],
            )
        })
}

pub(crate) fn resolve_ui_binary() -> PathBuf {
    if let Ok(explicit) = std::env::var("BOT_GLANCE_UI_BIN") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            // Guix wrap-program 会把真实二进制改名为 `.bot-glance-real` 并保留外层包装 `bot-glance-ui`。
            for candidate in ["bot-glance-ui", ".bot-glance-ui-real"] {
                let path = dir.join(candidate);
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    PathBuf::from("bot-glance-ui")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_requires_an_explicit_reply() {
        assert!(parse_cli_reply("").is_err());
        let push = serde_json::to_string(&ServerMessage::Push {
            event: DaemonPush::Shutdown,
        })
        .unwrap();
        assert!(parse_cli_reply(&push).is_err());
        let reply = serde_json::to_string(&ServerMessage::CliReply {
            ok: false,
            output: "failed".into(),
        })
        .unwrap();
        assert_eq!(parse_cli_reply(&reply).unwrap(), (false, "failed".into()));
    }

    #[test]
    fn stale_disconnect_does_not_detach_new_frontend() {
        let mut bridge = UiBridge::default();
        let (old, _previous) = mpsc::unbounded_channel();
        bridge.on_connected(old.clone());
        let (new, mut current) = mpsc::unbounded_channel();
        bridge.on_connected(new);
        bridge.on_disconnected(&old);
        bridge.push_if_connected(DaemonPush::Shutdown);
        assert!(matches!(
            current.try_recv(),
            Ok(ServerMessage::Push {
                event: DaemonPush::Shutdown
            })
        ));
    }

    #[test]
    fn failed_registration_fails_pending_cli_and_permits_retry() {
        let mut bridge = UiBridge::default();
        let mut child = Command::new("false").spawn().unwrap();
        assert!(!child.wait().unwrap().success());
        bridge.starting = Some((child.id(), Instant::now() + HANDSHAKE_TIMEOUT));
        bridge.children.push(child);
        bridge.pending_pushes.push(DaemonPush::ShowSettings {
            page: "general".into(),
        });
        let (tx, mut rx) = oneshot::channel();
        bridge.reply_after_registration(tx, String::new());
        bridge.check_children();
        assert!(!rx.try_recv().unwrap().0);
        assert!(bridge.starting.is_none() && bridge.children.is_empty());
        assert_eq!(bridge.pending_count(), 0);
        let (new, mut current) = mpsc::unbounded_channel();
        bridge.on_connected(new);
        assert!(current.try_recv().is_err());
        assert!(bridge.push_or_launch(DaemonPush::Shutdown, Path::new("unused")));
        assert!(current.try_recv().is_ok());
    }

    #[test]
    fn registration_timeout_reaps_child_and_releases_waiters() {
        let mut bridge = UiBridge::default();
        let child = Command::new("sleep").arg("10").spawn().unwrap();
        bridge.starting = Some((child.id(), Instant::now()));
        bridge.children.push(child);
        let (tx, mut rx) = oneshot::channel();
        bridge.reply_after_registration(tx, String::new());
        bridge.check_children();
        assert!(!rx.try_recv().unwrap().0);
        assert!(bridge.starting.is_none());
        assert!(!bridge.children[0].wait().unwrap().success());
        bridge.check_children();
        assert!(bridge.children.is_empty());
    }
}

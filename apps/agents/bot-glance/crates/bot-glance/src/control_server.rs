//! 守护进程控制套接字（`control.sock`）：
//! 1. CLI 快捷转发（`--status`、`--open-settings`、`--toggle-prompt`、`--big-bang`、`--quit` 等，
//!    <2ms 直达驻留守护进程，零 GTK 启动成本）；
//! 2. 守护进程 ↔ 按需 GTK4 前端（`bot-glance-ui`）双向长连接与按需拉起管理。

use bot_glance_shared::ipc::{
    control_socket_path, CliCommand, ClientMessage, DaemonPush, ServerMessage, UiRequestKind,
};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

/// 尝试以 CLI 客户端身份连接已在运行的守护进程并发送指令。
/// 返回 `Ok(Some((ok, output)))` 表示已由现有实例处理；`Ok(None)` 表示当前没有运行中的实例。
pub fn try_send_cli(commands: &[CliCommand]) -> Result<Option<(bool, String)>, String> {
    let path = control_socket_path();
    let Ok(mut stream) = StdUnixStream::connect(&path) else {
        return Ok(None);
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
    if reply_line.trim().is_empty() {
        return Ok(Some((true, String::new())));
    }
    let reply: ServerMessage = serde_json::from_str(reply_line.trim())
        .map_err(|e| format!("无法解析守护进程应答：{e}"))?;
    match reply {
        ServerMessage::CliReply { ok, output } => Ok(Some((ok, output))),
        _ => Ok(Some((true, String::new()))),
    }
}

/// 守护进程主循环收到的控制事件。
pub enum ControlEvent {
    Cli {
        commands: Vec<CliCommand>,
        reply: oneshot::Sender<(bool, String)>,
    },
    UiConnected {
        tx: mpsc::UnboundedSender<ServerMessage>,
    },
    UiDisconnected,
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
        if StdUnixStream::connect(&path).is_ok() {
            return Err(format!("已有 bot-glance 实例在运行：{}", path.display()));
        }
        let _ = std::fs::remove_file(&path);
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
            if events
                .send(ControlEvent::Cli {
                    commands,
                    reply: tx,
                })
                .is_err()
            {
                return;
            }
            if let Ok((ok, output)) = rx.await {
                let reply = ServerMessage::CliReply { ok, output };
                if let Ok(mut text) = serde_json::to_string(&reply) {
                    text.push('\n');
                    let _ = write_half.write_all(text.as_bytes()).await;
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
            let _ = events.send(ControlEvent::UiDisconnected);
        }
        ClientMessage::UiRequest { .. } => {}
    }
}

/// 守护进程侧管理按需 UI 子进程的连接与缓冲队列。
#[derive(Default)]
pub struct UiBridge {
    active_tx: Option<mpsc::UnboundedSender<ServerMessage>>,
    pending_pushes: Vec<DaemonPush>,
    spawning: bool,
}

impl UiBridge {
    pub fn on_connected(&mut self, tx: mpsc::UnboundedSender<ServerMessage>) {
        self.spawning = false;
        for event in self.pending_pushes.drain(..) {
            let _ = tx.send(ServerMessage::Push { event });
        }
        self.active_tx = Some(tx);
    }

    pub fn on_disconnected(&mut self) {
        self.active_tx = None;
        self.spawning = false;
    }

    pub fn is_connected(&self) -> bool {
        self.active_tx.is_some()
    }

    /// 推送仅在 UI 已打开时才需要的状态更新（不会为此拉起 UI 子进程）。
    pub fn push_if_connected(&self, event: DaemonPush) {
        if let Some(tx) = &self.active_tx {
            let _ = tx.send(ServerMessage::Push { event });
        }
    }

    /// 推送需要向用户展示的界面指令：若 UI 尚未运行，则立即按需拉起 `bot-glance-ui` 并排队等待握手。
    pub fn push_or_launch(&mut self, event: DaemonPush, socket_path: &Path) {
        if let Some(tx) = &self.active_tx {
            if tx
                .send(ServerMessage::Push {
                    event: event.clone(),
                })
                .is_ok()
            {
                return;
            }
            self.active_tx = None;
        }
        self.pending_pushes.push(event);
        if !self.spawning {
            if spawn_ui_process(socket_path) {
                self.spawning = true;
            } else {
                self.pending_pushes.clear();
            }
        }
    }

    pub fn shutdown_ui(&mut self) {
        if let Some(tx) = self.active_tx.take() {
            let _ = tx.send(ServerMessage::Push {
                event: DaemonPush::Shutdown,
            });
        }
        self.pending_pushes.clear();
        self.spawning = false;
    }
}

/// 查找并拉起同目录下的 `bot-glance-ui`（回退 PATH），强制开启轻量化渲染环境（零 GL/Vulkan/LLVM，低 arena）。
fn spawn_ui_process(socket_path: &Path) -> bool {
    let exe = resolve_ui_binary();
    let mut cmd = Command::new(&exe);
    cmd.arg("--control-socket")
        .arg(socket_path)
        .env("GDK_DISABLE", "gl,vulkan")
        .env("GSK_RENDERER", "cairo")
        .env("MALLOC_ARENA_MAX", "2")
        .stdin(Stdio::null());
    match cmd.spawn() {
        Ok(child) => {
            log::info!(
                "ui: launched on-demand frontend {} (pid={})",
                exe.display(),
                child.id()
            );
            // 后台回收子进程防止僵尸进程（按需前端关窗 5s 后自行退出）。
            std::thread::Builder::new()
                .name("ui-reaper".to_owned())
                .stack_size(128 * 1024)
                .spawn(move || {
                    let mut child = child;
                    let _ = child.wait();
                })
                .ok();
            true
        }
        Err(error) => {
            log::error!(
                "ui: cannot launch on-demand frontend {}: {error}",
                exe.display()
            );
            false
        }
    }
}

fn resolve_ui_binary() -> PathBuf {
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

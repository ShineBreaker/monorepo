//! 单 UDS 多客户端服务器：握手、读写线程、慢消费者断开与 socket 生命周期。

use std::env;
use std::fs;
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use crate::hub::{Hub, SharedHub};

/// 默认单客户端出站队列容量（帧）。
pub const DEFAULT_OUTBOUND_CAPACITY: usize = 256;

/// 服务器配置。
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    pub allow_debug_rpc: bool,
    pub outbound_capacity: usize,
}

impl ServerConfig {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            allow_debug_rpc: false,
            outbound_capacity: DEFAULT_OUTBOUND_CAPACITY,
        }
    }

    pub fn with_debug_rpc(mut self, allow: bool) -> Self {
        self.allow_debug_rpc = allow;
        self
    }

    pub fn with_outbound_capacity(mut self, capacity: usize) -> Self {
        self.outbound_capacity = capacity;
        self
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self::new(default_socket_path())
    }
}

/// 默认 socket 路径：`$XDG_RUNTIME_DIR/nosdshell/daemon.sock`。
pub fn default_socket_path() -> PathBuf {
    if let Some(runtime_dir) = env::var_os("XDG_RUNTIME_DIR") {
        if !runtime_dir.is_empty() {
            return PathBuf::from(runtime_dir)
                .join("nosdshell")
                .join("daemon.sock");
        }
    }
    env::temp_dir().join("nosdshell").join("daemon.sock")
}

/// 解析 socket 路径：显式 `--socket` > `NOSD_DAEMON_SOCKET` > 默认路径。
pub fn resolve_socket_path(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    if let Some(path) = env::var_os("NOSD_DAEMON_SOCKET") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    default_socket_path()
}

/// 环境变量 `NOSD_DAEMON_DEBUG_RPC=1` 是否开启 debug RPC。
pub fn env_debug_rpc_enabled() -> bool {
    match env::var("NOSD_DAEMON_DEBUG_RPC") {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

/// 绑定后的 UDS 服务器。
pub struct Server {
    listener: UnixListener,
    hub: SharedHub,
    config: ServerConfig,
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
}

/// 服务器控制句柄：用于查询 socket 路径并优雅停止 accept 循环。
#[derive(Clone, Debug)]
pub struct ServerHandle {
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl ServerHandle {
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// 设置停止标志并自连一次 socket 唤醒 accept 循环。
    pub fn shutdown(&self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        // 自连只用于唤醒 accept；连接对象立即丢弃。
        let _ = UnixStream::connect(&self.socket_path);
    }
}

impl Server {
    /// 绑定 UDS socket：创建 0700 父目录、清理 stale socket、设置 0600 权限。
    pub fn bind(config: ServerConfig, hub: impl Into<SharedHub>) -> io::Result<Self> {
        let hub = hub.into();
        let socket_path = config.socket_path.clone();
        if socket_path.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket path is empty",
            ));
        }
        ensure_parent_dir(&socket_path)?;
        remove_stale_socket(&socket_path)?;
        let listener = UnixListener::bind(&socket_path).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("failed to bind {}: {err}", socket_path.display()),
            )
        })?;
        if let Err(err) = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600)) {
            drop(listener);
            let _ = fs::remove_file(&socket_path);
            return Err(io::Error::new(
                err.kind(),
                format!(
                    "failed to set permissions on {}: {err}",
                    socket_path.display()
                ),
            ));
        }
        if config.allow_debug_rpc {
            hub.enable_debug_rpc();
        }
        Ok(Self {
            listener,
            hub,
            config,
            socket_path,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn handle(&self) -> ServerHandle {
        ServerHandle {
            socket_path: self.socket_path.clone(),
            stop: self.stop.clone(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// 阻塞运行 accept 循环，直到 `ServerHandle::shutdown` 被调用。
    pub fn run(self) -> io::Result<()> {
        let mut last_error = None;
        let mut clients: Vec<thread::JoinHandle<()>> = Vec::new();
        loop {
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            match self.listener.accept() {
                Ok((stream, _addr)) => {
                    if self.stop.load(Ordering::SeqCst) {
                        let _ = stream.shutdown(Shutdown::Both);
                        break;
                    }
                    clients.retain(|handle| !handle.is_finished());
                    let client_hub = self.hub.clone();
                    let capacity = self.config.outbound_capacity;
                    match thread::Builder::new()
                        .name("nosd-client".to_owned())
                        .spawn(move || {
                            handle_connection(client_hub, stream, capacity);
                        }) {
                        Ok(handle) => clients.push(handle),
                        Err(_) => {
                            // 线程创建失败时闭包已被丢弃，连接随之关闭。
                        }
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    last_error = Some(err);
                    break;
                }
            }
        }
        let _ = self.hub.remove_all_clients();
        for handle in clients {
            let _ = handle.join();
        }
        let cleanup = match fs::remove_file(&self.socket_path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(io::Error::new(
                err.kind(),
                format!("failed to remove socket {}: {err}", self.socket_path.display()),
            )),
        };
        match (last_error, cleanup) {
            (Some(err), _) => Err(err),
            (None, Err(err)) => Err(err),
            (None, Ok(())) => Ok(()),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn ensure_parent_dir(socket_path: &Path) -> io::Result<()> {
    let Some(parent) = socket_path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() || parent.exists() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut current = parent;
    loop {
        if current.as_os_str().is_empty() || current.exists() {
            break;
        }
        missing.push(current.to_path_buf());
        match current.parent() {
            Some(next) if !next.as_os_str().is_empty() => current = next,
            _ => break,
        }
    }
    for dir in missing.iter().rev() {
        match fs::create_dir(dir) {
            Ok(()) => {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|err| {
                    io::Error::new(
                        err.kind(),
                        format!(
                            "failed to set permissions on directory {}: {err}",
                            dir.display()
                        ),
                    )
                })?;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(io::Error::new(
                    err.kind(),
                    format!("failed to create socket directory {}: {err}", dir.display()),
                ));
            }
        }
    }
    Ok(())
}

fn remove_stale_socket(socket_path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(socket_path) {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    }
    match UnixStream::connect(socket_path) {
        Ok(stream) => {
            let _ = stream.shutdown(Shutdown::Both);
            Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!(
                    "another nosd-daemon is already listening on {}",
                    socket_path.display()
                ),
            ))
        }
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            match fs::remove_file(socket_path) {
                Ok(()) => Ok(()),
                Err(remove_err) if remove_err.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(remove_err) => Err(io::Error::new(
                    remove_err.kind(),
                    format!(
                        "failed to remove stale socket {}: {remove_err}",
                        socket_path.display()
                    ),
                )),
            }
        }
        Err(err) => Err(io::Error::new(
            err.kind(),
            format!(
                "failed to probe existing socket {}: {err}",
                socket_path.display()
            ),
        )),
    }
}

fn handle_connection(hub: SharedHub, stream: UnixStream, capacity: usize) {
    let read_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let kick_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let write_stream = stream;
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(capacity);
    let kick = move || {
        let _ = kick_stream.shutdown(Shutdown::Both);
    };
    let client_id = hub.add_client_with_kick(tx, kick);
    let writer = thread::Builder::new()
        .name(format!("nosd-write-{client_id}"))
        .spawn(move || writer_loop(write_stream, rx));
    match writer {
        Ok(join) => {
            let mut reader = read_stream;
            read_loop(&hub, client_id, &mut reader);
            hub.remove_client(client_id);
            let _ = reader.shutdown(Shutdown::Both);
            let _ = join.join();
        }
        Err(_) => {
            hub.remove_client(client_id);
        }
    }
}

fn read_loop(hub: &Hub, client_id: u64, stream: &mut UnixStream) {
    loop {
        match nosd_protocol::read_message(stream) {
            Ok(message) => {
                if hub.handle(client_id, message).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

fn writer_loop(mut stream: UnixStream, rx: Receiver<Vec<u8>>) {
    while let Ok(frame) = rx.recv() {
        if stream.write_all(&frame).is_err() {
            break;
        }
        if stream.flush().is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}


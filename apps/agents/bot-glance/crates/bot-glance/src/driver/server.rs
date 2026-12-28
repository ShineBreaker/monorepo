//! 驱动服务的 Unix Socket 传输层：单实例 0600 socket + 有界 NDJSON 帧。
//!
//! 每个连接一条读循环（解析 → 分发 → 回响应）与一条写循环（响应与事件共用一条有界队列，
//! 保证同一连接上的帧顺序）。所有 GTK 动作经 [`crate::driver::host::DriverHost`] 交给应用层，
//! 状态锁只在真正的状态读写期间持有，绝不在等待宿主时持有。

use crate::driver::host::{DriverEffect, DriverHost};
use crate::driver::protocol::{
    hello_event, lock_revoked_event, menu_click_event, parse_line, response_error, response_ok,
    state_event, ErrorCode, IncomingError, ProtocolError, Request, MAX_FRAME_BYTES,
};
use crate::driver::state::{DriverState, Revoked, WorkSnapshot};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;

/// 锁过期检查周期。锁有 TTL，最短 100ms；250ms 的检查粒度足够且开销可忽略。
const EXPIRY_TICK: Duration = Duration::from_millis(250);
/// 单连接待发帧队列上限（响应背压，事件满则丢弃）。
const OUTBOX_CAPACITY: usize = 64;
/// 一次 `read` 的块大小。
const READ_CHUNK: usize = 1024;

/// 服务端共享核心：协议状态 + 桌面宿主 + socket 路径。
pub struct DriverCore {
    state: Mutex<DriverState>,
    host: Arc<dyn DriverHost>,
    socket_path: PathBuf,
}

impl DriverCore {
    pub fn new(host: Arc<dyn DriverHost>, socket_path: PathBuf) -> Self {
        Self {
            state: Mutex::new(DriverState::default()),
            host,
            socket_path,
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, DriverState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// 当前 `state` 快照（协议状态 + 桌面事实）。等待桌面事实时不持状态锁。
    pub fn snapshot(&self) -> Value {
        let facts = self.host.facts();
        let now = Instant::now();
        self.lock_state().snapshot(&facts, now)
    }

    /// 当前注册的第三方菜单项（owner, label）；原生右键菜单每次弹出时读取。
    pub fn menu_entries(&self) -> Vec<(String, String)> {
        self.lock_state().menu_entries()
    }

    /// 用户接管桌宠（拖拽、动作菜单）：立即撤销占用锁并广播 `lock_revoked`。
    /// 返回是否确实撤销了一把锁。
    pub fn revoke_lock_by_user(&self) -> bool {
        let revoked = self.lock_state().revoke_by_user();
        match revoked {
            Some(revoked) => {
                self.announce_revoked(&revoked);
                true
            }
            None => false,
        }
    }

    /// 原生菜单里第三方条目被点击：把 `menu_click` 发给注册它的连接。
    pub fn click_menu(&self, owner: &str, label: &str) -> bool {
        let found = self.lock_state().clicked_menu_item(owner, label);
        let Some((client, item)) = found else {
            return false;
        };
        let frame = menu_click_event(&item, owner);
        self.lock_state().send_event(client, &frame)
    }

    fn announce_revoked(&self, revoked: &Revoked) {
        let frame = lock_revoked_event(
            &revoked.owner,
            revoked.label.as_deref(),
            revoked.cause.as_str(),
        );
        let state = {
            let guard = self.lock_state();
            guard.broadcast(&frame);
            drop(guard);
            self.snapshot()
        };
        self.lock_state().broadcast(&state_event(&state));
    }

    fn broadcast_state(&self) {
        let snapshot = self.snapshot();
        self.lock_state().broadcast(&state_event(&snapshot));
    }

    fn expire_lock(&self, now: Instant) {
        let revoked = self.lock_state().expire_lock(now);
        if let Some(revoked) = revoked {
            self.announce_revoked(&revoked);
        }
    }

    /// 处理一条已解析的请求，返回响应里的 `result`。
    fn dispatch(
        &self,
        client: u64,
        request: Request,
        now: Instant,
    ) -> Result<Value, ProtocolError> {
        self.expire_lock(now);
        // 占用锁闸门：需要锁的操作在别人持锁时一律拒绝；带 `lock` 的请求顺带取得（续期）锁。
        if request.requires_lock() {
            match request.lock_label() {
                Some(label) => {
                    let held = self.lock_state().acquire_lock(
                        client,
                        Some(label.to_owned()),
                        None,
                        now,
                    )?;
                    let remaining = held.remaining_ms(now);
                    log::debug!("driver: lock held by {} for {remaining}ms", held.owner());
                }
                None => {
                    let blocked = self.lock_state().lock_blocks(client, now);
                    if blocked {
                        let owner = self
                            .lock_state()
                            .lock()
                            .map(|held| held.owner())
                            .unwrap_or_else(|| "another client".to_owned());
                        return Err(ProtocolError::new(
                            ErrorCode::Locked,
                            format!("lock is held by {owner}"),
                        ));
                    }
                }
            }
        }

        match request {
            Request::Say(say) => {
                let outcome = self.host.apply(&DriverEffect::Say {
                    text: say.text,
                    image: say.image,
                    duration_ms: say.duration_ms,
                    anim: say.anim,
                })?;
                let result = serde_json::json!({
                    "delivered": true,
                    "pet": outcome.pet,
                    "image": outcome.image,
                });
                self.broadcast_state();
                Ok(result)
            }
            Request::Notify(notify) => {
                self.host.apply(&DriverEffect::Notify {
                    title: notify.title,
                    text: notify.text,
                    level: notify.level,
                })?;
                Ok(serde_json::json!({ "shown": true }))
            }
            Request::Express { reaction } => {
                let outcome = self.host.apply(&DriverEffect::Express {
                    reaction: reaction.clone(),
                })?;
                self.broadcast_state();
                Ok(serde_json::json!({
                    "delivered": true,
                    "reaction": reaction,
                    "pet": outcome.pet,
                    "sleeping": outcome.sleeping,
                }))
            }
            Request::Anim { name, once, .. } => {
                let outcome = self.host.apply(&DriverEffect::PlayAnim {
                    name: name.clone(),
                    once,
                })?;
                self.broadcast_state();
                Ok(serde_json::json!({
                    "delivered": true,
                    "name": outcome.animation.unwrap_or(name),
                    "once": once,
                    "pet": outcome.pet,
                }))
            }
            Request::Sleep { .. } => {
                let outcome = self.host.apply(&DriverEffect::Sleep)?;
                self.broadcast_state();
                Ok(serde_json::json!({
                    "sleeping": outcome.sleeping.unwrap_or(true),
                    "pet": outcome.pet,
                }))
            }
            Request::Wake => {
                let outcome = self.host.apply(&DriverEffect::Wake)?;
                self.broadcast_state();
                Ok(serde_json::json!({
                    "sleeping": outcome.sleeping.unwrap_or(false),
                    "pet": outcome.pet,
                }))
            }
            Request::Position { x, y } => {
                let outcome = self.host.apply(&DriverEffect::SetPosition { x, y })?;
                let (x, y) = outcome.position.unwrap_or((x, y));
                self.broadcast_state();
                Ok(serde_json::json!({ "x": x, "y": y, "pet": outcome.pet }))
            }
            Request::Throw { vx, vy } => {
                let outcome = self.host.apply(&DriverEffect::Throw { vx, vy })?;
                self.broadcast_state();
                Ok(serde_json::json!({ "vx": vx, "vy": vy, "pet": outcome.pet }))
            }
            Request::WorkStatus(work) => {
                let cleared = work.state.is_none();
                let snapshot = WorkSnapshot {
                    state: work.state.clone(),
                    task: work.task.clone(),
                    title: work.title.clone(),
                    backend: work.backend.clone(),
                    bot_id: work.bot_id.clone(),
                    conversation_id: work.conversation_id.clone(),
                };
                let state_name = work.state.clone();
                self.host.apply(&DriverEffect::WorkStatus(work))?;
                self.lock_state().set_work((!cleared).then_some(snapshot));
                self.broadcast_state();
                Ok(serde_json::json!({
                    "state": state_name,
                    "cleared": cleared,
                }))
            }
            Request::Menu(menu) => {
                let count =
                    self.lock_state()
                        .register_menu(client, &menu.owner, menu.items.clone())?;
                self.broadcast_state();
                Ok(serde_json::json!({ "owner": menu.owner, "items": count }))
            }
            Request::Lock { label, ttl_ms } => {
                let held = self.lock_state().acquire_lock(client, label, ttl_ms, now)?;
                self.broadcast_state();
                Ok(serde_json::json!({
                    "owner": held.owner(),
                    "label": held.label,
                    "ttl_ms": held.ttl.as_millis() as u64,
                    "expires_in_ms": held.remaining_ms(now),
                }))
            }
            Request::LockRelease => {
                let released = self.lock_state().release_lock(client, now)?.is_some();
                self.broadcast_state();
                Ok(serde_json::json!({ "released": released }))
            }
            Request::State => {
                let snapshot = self.snapshot();
                Ok(snapshot)
            }
        }
    }
}

/// 绑定驱动 socket：清理残留文件、限制 0600。
pub fn bind_socket(path: &Path) -> Result<UnixListener, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create socket directory: {error}"))?;
        }
    }
    use std::os::unix::fs::FileTypeExt;
    if let Ok(meta) = path.symlink_metadata() {
        // 仅回收明确拒绝连接的旧套接字；其他路径和正在监听的实例不能动。
        if !meta.file_type().is_socket()
            || !matches!(
                std::os::unix::net::UnixStream::connect(path),
                Err(ref error) if error.kind() == std::io::ErrorKind::ConnectionRefused
            )
        {
            return Err(format!("driver socket path is in use: {}", path.display()));
        }
        std::fs::remove_file(path)
            .map_err(|error| format!("cannot remove stale socket: {error}"))?;
    }
    let listener =
        UnixListener::bind(path).map_err(|error| format!("cannot bind driver socket: {error}"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("cannot restrict driver socket permissions: {error}"))?;
    }
    Ok(listener)
}

/// 驱动服务：拥有服务线程、socket 与关停开关。
pub struct DriverService {
    core: Arc<DriverCore>,
    shutdown: watch::Sender<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
    socket_path: PathBuf,
}

impl std::fmt::Debug for DriverService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DriverService")
            .field("socket_path", &self.socket_path)
            .finish()
    }
}

impl DriverService {
    /// 在独立线程上启动服务；返回时 socket 已经绑定并可用。
    pub fn start(host: Arc<dyn DriverHost>, socket_path: PathBuf) -> Result<Self, String> {
        let core = Arc::new(DriverCore::new(host, socket_path.clone()));
        let (shutdown, shutdown_rx) = watch::channel(false);
        let (ready, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let thread_core = Arc::clone(&core);
        let thread_path = socket_path.clone();
        let thread = std::thread::Builder::new()
            .name("bot-glance-driver".to_owned())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready.send(Err(format!("driver runtime unavailable: {error}")));
                        return;
                    }
                };
                runtime.block_on(async move {
                    match bind_socket(&thread_path) {
                        Ok(listener) => {
                            let _ = ready.send(Ok(()));
                            serve(thread_core, listener, shutdown_rx).await;
                            let _ = std::fs::remove_file(&thread_path);
                        }
                        Err(reason) => {
                            let _ = ready.send(Err(reason));
                        }
                    }
                });
            })
            .map_err(|error| format!("cannot spawn driver thread: {error}"))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                core,
                shutdown,
                thread: Some(thread),
                socket_path,
            }),
            Ok(Err(reason)) => {
                let _ = thread.join();
                Err(reason)
            }
            Err(_) => Err("driver thread exited before binding the socket".to_owned()),
        }
    }

    pub fn core(&self) -> Arc<DriverCore> {
        Arc::clone(&self.core)
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// 停服并等待线程退出；socket 文件随之删除。可重复调用。
    pub fn shutdown(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for DriverService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn serve(core: Arc<DriverCore>, listener: UnixListener, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(EXPIRY_TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => core.expire_lock(Instant::now()),
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let core = Arc::clone(&core);
                tokio::spawn(async move {
                    handle_connection(core, stream).await;
                });
            }
        }
    }
}

async fn handle_connection(core: Arc<DriverCore>, stream: UnixStream) {
    let (mut read, mut write) = stream.into_split();
    let (outbox, inbox) = async_channel::bounded::<Value>(OUTBOX_CAPACITY);
    let client = {
        let client = core.lock_state().connect(Some(outbox.clone()), None);
        match client {
            Ok(client) => client,
            Err(error) => {
                let frame = response_error(None, &error);
                let _ = write_frame(&mut write, &frame).await;
                return;
            }
        }
    };
    let writer = tokio::spawn(async move {
        while let Ok(frame) = inbox.recv().await {
            if write_frame(&mut write, &frame).await.is_err() {
                break;
            }
        }
    });

    // 握手：先报协议与上限，再补一份当前快照，客户端不必先发请求。
    let _ = outbox
        .send(hello_event(&core.socket_path().to_string_lossy()))
        .await;
    let snapshot = core.snapshot();
    let _ = outbox.send(state_event(&snapshot)).await;

    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; READ_CHUNK];
    'read: loop {
        let read_size = match read.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(size) => size,
        };
        buffer.extend_from_slice(&chunk[..read_size]);
        loop {
            let Some(position) = buffer.iter().position(|byte| *byte == b'\n') else {
                if buffer.len() > MAX_FRAME_BYTES {
                    let error = ProtocolError::new(
                        ErrorCode::FrameTooLarge,
                        format!("frame exceeds {MAX_FRAME_BYTES} bytes"),
                    );
                    let _ = outbox.send(response_error(None, &error)).await;
                    break 'read;
                }
                continue 'read;
            };
            let line: Vec<u8> = buffer.drain(..=position).collect();
            if line.len() > MAX_FRAME_BYTES {
                let error = ProtocolError::new(
                    ErrorCode::FrameTooLarge,
                    format!("frame exceeds {MAX_FRAME_BYTES} bytes"),
                );
                let _ = outbox.send(response_error(None, &error)).await;
                break 'read;
            }
            let text = match String::from_utf8(line) {
                Ok(text) => text,
                Err(_) => {
                    let error = ProtocolError::new(ErrorCode::InvalidRequest, "frame is not UTF-8");
                    let _ = outbox.send(response_error(None, &error)).await;
                    continue;
                }
            };
            let frame = match parse_line(&text) {
                Ok(parsed) => {
                    let now = Instant::now();
                    match core.dispatch(client, parsed.request, now) {
                        Ok(result) => response_ok(parsed.id.as_deref(), result),
                        Err(error) => response_error(parsed.id.as_deref(), &error),
                    }
                }
                Err(IncomingError { id, error }) => response_error(id.as_deref(), &error),
            };
            if outbox.send(frame).await.is_err() {
                break 'read;
            }
        }
    }

    // 断开：撤销该连接持有的锁与菜单，并通知其余客户端。
    let revoked = core.lock_state().disconnect(client);
    if let Some(revoked) = revoked {
        core.announce_revoked(&revoked);
    } else {
        core.broadcast_state();
    }
    outbox.close();
    let _ = writer.await;
}

async fn write_frame(
    write: &mut tokio::net::unix::OwnedWriteHalf,
    frame: &Value,
) -> std::io::Result<()> {
    let mut line = frame.to_string();
    line.push('\n');
    write.write_all(line.as_bytes()).await?;
    write.flush().await
}

//! 按需 GTK4 前端与常驻守护进程 `bot-glance` 之间的 NDJSON Unix Socket 客户端。

use bot_glance_shared::ipc::{
    ClientMessage, DaemonPush, ServerMessage, UiRequestKind, UiStateSnapshot,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub struct ResponsePayload {
    pub ok: bool,
    pub error: Option<String>,
    pub op_error: Option<bot_glance_shared::ipc::BackendOpErrorDto>,
    pub state: Option<UiStateSnapshot>,
}

impl ResponsePayload {
    fn failed(error: String) -> Self {
        Self {
            ok: false,
            error: Some(error),
            op_error: None,
            state: None,
        }
    }
}

type ResponseCallback = Box<dyn FnOnce(ResponsePayload)>;
type StateListener = Rc<dyn Fn(&UiStateSnapshot)>;

struct Inner {
    writer: Option<Arc<Mutex<UnixStream>>>,
    next_id: Cell<u64>,
    pending: RefCell<HashMap<u64, ResponseCallback>>,
    state: RefCell<UiStateSnapshot>,
    state_listeners: RefCell<Vec<StateListener>>,
}

/// GTK 主线程持有的守护进程 IPC 客户端（无守护进程时可降级为离线预览模式）。
#[derive(Clone)]
pub struct UiClient {
    inner: Rc<Inner>,
}

impl UiClient {
    /// 离线独立模式（仅用于虚拟桌面截图与单测，不连接守护进程）。
    pub fn standalone() -> Self {
        Self {
            inner: Rc::new(Inner {
                writer: None,
                next_id: Cell::new(1),
                pending: RefCell::new(HashMap::new()),
                state: RefCell::new(UiStateSnapshot::default()),
                state_listeners: RefCell::new(Vec::new()),
            }),
        }
    }

    /// 连接到守护进程的 `control.sock`，完成 `RegisterUi` 握手并启动后台读线程。
    pub fn connect(
        socket_path: &Path,
        on_push: impl Fn(DaemonPush) + 'static,
        on_disconnect: impl Fn() + 'static,
    ) -> Result<Self, String> {
        let mut stream = UnixStream::connect(socket_path)
            .map_err(|e| format!("无法连接守护进程控制套接字 {}：{e}", socket_path.display()))?;
        let mut hello =
            serde_json::to_string(&ClientMessage::RegisterUi).map_err(|e| e.to_string())?;
        hello.push('\n');
        stream
            .write_all(hello.as_bytes())
            .map_err(|e| format!("无法发送 UI 握手：{e}"))?;
        let reader_stream = stream
            .try_clone()
            .map_err(|e| format!("无法复制套接字：{e}"))?;
        let writer = Arc::new(Mutex::new(stream));

        let client = Self {
            inner: Rc::new(Inner {
                writer: Some(writer),
                next_id: Cell::new(1),
                pending: RefCell::new(HashMap::new()),
                state: RefCell::new(UiStateSnapshot::default()),
                state_listeners: RefCell::new(Vec::new()),
            }),
        };

        let weak = Rc::downgrade(&client.inner);
        let on_push = Rc::new(on_push);
        let on_disconnect = Rc::new(on_disconnect);

        let (tx, rx) = async_channel::unbounded::<Option<ServerMessage>>();
        glib::MainContext::default().spawn_local(async move {
            while let Ok(item) = rx.recv().await {
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                match item {
                    None => {
                        for (_, cb) in inner.pending.take() {
                            cb(ResponsePayload::failed(bot_glance_core::i18n::t(
                                "wt.prompt.interrupted",
                            )));
                        }
                        on_disconnect();
                        break;
                    }
                    Some(ServerMessage::Push { event }) => {
                        if let DaemonPush::StateUpdated { state } = &event {
                            *inner.state.borrow_mut() = state.clone();
                            let listeners = inner.state_listeners.borrow().clone();
                            for f in listeners.iter() {
                                f(state);
                            }
                        }
                        on_push(event);
                    }
                    Some(ServerMessage::Response {
                        id,
                        ok,
                        error,
                        op_error,
                        state,
                    }) => {
                        if let Some(snap) = &state {
                            *inner.state.borrow_mut() = snap.clone();
                            let listeners = inner.state_listeners.borrow().clone();
                            for f in listeners.iter() {
                                f(snap);
                            }
                        }
                        let callback = inner.pending.borrow_mut().remove(&id);
                        if let Some(cb) = callback {
                            cb(ResponsePayload {
                                ok,
                                error,
                                op_error,
                                state,
                            });
                        }
                    }
                    Some(ServerMessage::CliReply { .. }) => {}
                }
            }
        });

        std::thread::Builder::new()
            .name("ui-ipc-reader".to_owned())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut reader = BufReader::new(reader_stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => {
                            let _ = tx.send_blocking(None);
                            break;
                        }
                        Ok(_) => {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Ok(msg) = serde_json::from_str::<ServerMessage>(trimmed) {
                                if tx.send_blocking(Some(msg)).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(client)
    }

    pub fn is_connected(&self) -> bool {
        self.inner.writer.is_some()
    }

    pub fn state(&self) -> UiStateSnapshot {
        self.inner.state.borrow().clone()
    }

    pub fn on_state_updated(&self, listener: impl Fn(&UiStateSnapshot) + 'static) {
        self.inner
            .state_listeners
            .borrow_mut()
            .push(Rc::new(listener));
    }

    pub fn fire(&self, request: UiRequestKind) {
        self.request(request, |_| {});
    }

    pub fn request(&self, request: UiRequestKind, cb: impl FnOnce(ResponsePayload) + 'static) {
        let Some(writer) = &self.inner.writer else {
            cb(ResponsePayload {
                ok: true,
                error: None,
                op_error: None,
                state: Some(self.state()),
            });
            return;
        };
        let id = self.inner.next_id.get();
        self.inner.next_id.set(id.wrapping_add(1).max(1));

        let frame = ClientMessage::UiRequest { id, request };
        let mut line = match serde_json::to_string(&frame) {
            Ok(value) => value,
            Err(error) => return cb(ResponsePayload::failed(error.to_string())),
        };
        line.push('\n');
        let write_res = writer
            .lock()
            .map_err(|_| "IPC lock poisoned".to_owned())
            .and_then(|mut s| s.write_all(line.as_bytes()).map_err(|e| e.to_string()));
        if let Err(err) = write_res {
            cb(ResponsePayload::failed(err));
        } else {
            self.inner.pending.borrow_mut().insert(id, Box::new(cb));
        }
    }
}

//! 进程内共享的 tokio 运行时与 D-Bus 连接缓存。
//!
//! Phase 2.1 只使用 System bus；Session bus 的入口一并留好，供后续系统域
//! 复用同一条连接，避免每个模块各自建运行时与连接。

use std::future::Future;
use std::sync::{Arc, OnceLock};

use zbus::blocking::Connection;

/// nosd-daemon 唯一的 tokio 多线程运行时（2 个 worker 线程）。
pub struct Runtime {
    tokio: tokio::runtime::Runtime,
    system: OnceLock<Option<Connection>>,
    session: OnceLock<Option<Connection>>,
}

impl Runtime {
    pub fn new() -> Result<Arc<Self>, std::io::Error> {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("nosd-runtime")
            .enable_time()
            .build()?;
        Ok(Arc::new(Self {
            tokio,
            system: OnceLock::new(),
            session: OnceLock::new(),
        }))
    }

    pub fn handle(&self) -> tokio::runtime::Handle {
        self.tokio.handle().clone()
    }

    pub fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tokio.spawn(future)
    }

    pub fn spawn_blocking<F, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.tokio.spawn_blocking(f)
    }

    /// 缓存的 System bus 连接；无系统总线时缓存 None，后续不再重试。
    pub fn system_connection(&self) -> Option<Connection> {
        self.system
            .get_or_init(|| Connection::system().ok())
            .clone()
    }

    /// 缓存的 Session bus 连接（预留给后续阶段复用）。
    pub fn session_connection(&self) -> Option<Connection> {
        self.session
            .get_or_init(|| Connection::session().ok())
            .clone()
    }
}

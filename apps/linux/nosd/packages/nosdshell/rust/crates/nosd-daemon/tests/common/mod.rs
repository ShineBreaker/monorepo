#![allow(dead_code)]

use std::env;
use std::fs;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nosd_daemon::hub::{Hub, TopicEvent};
use nosd_daemon::server::{Server, ServerConfig, ServerHandle};
use nosd_protocol::{
    decode_message, read_message, write_message, Call, Hello, Message, Reply, Topics, Value,
    Welcome, PROTOCOL_VERSION,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> Self {
        // Exclusive create_dir: never reuse or delete a directory another test
        // process may still own (a remove-then-create pair is a TOCTOU race).
        loop {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = env::temp_dir().join(format!(
                "nosd-daemon-test-{tag}-{}-{}-{nanos}",
                std::process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create temp dir {}: {err}", path.display()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct RunningServer {
    socket: PathBuf,
    pub hub: Arc<Hub>,
    pub handle: ServerHandle,
    join: Option<JoinHandle<io::Result<()>>>,
    _dir: Option<TempDir>,
}

impl RunningServer {
    pub fn start(hub: Arc<Hub>, allow_debug_rpc: bool, outbound_capacity: usize) -> Self {
        let dir = TempDir::new("srv");
        let socket = dir
            .path()
            .join("runtime")
            .join("nosdshell")
            .join("daemon.sock");
        Self::start_at(socket, hub, allow_debug_rpc, outbound_capacity, Some(dir))
    }

    pub fn start_at(
        socket: PathBuf,
        hub: Arc<Hub>,
        allow_debug_rpc: bool,
        outbound_capacity: usize,
        dir: Option<TempDir>,
    ) -> Self {
        let config = ServerConfig::new(&socket)
            .with_debug_rpc(allow_debug_rpc)
            .with_outbound_capacity(outbound_capacity);
        let server = Server::bind(config, hub.clone()).expect("bind server");
        let handle = server.handle();
        let join = thread::Builder::new()
            .name("nosd-test-server".to_owned())
            .spawn(move || server.run())
            .expect("spawn server thread");
        Self {
            socket,
            hub,
            handle,
            join: Some(join),
            _dir: dir,
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.handle.shutdown();
        if let Some(join) = self.join.take() {
            match join.join() {
                Ok(result) => result,
                Err(_) => Err(io::Error::other(
                    "server thread panicked",
                )),
            }
        } else {
            Ok(())
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub struct TestClient {
    pub stream: UnixStream,
    next_id: u64,
}

impl TestClient {
    pub fn connect(path: &Path) -> Self {
        let stream = UnixStream::connect(path).expect("connect test client");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set read timeout");
        Self {
            stream,
            next_id: 1,
        }
    }

    pub fn hello(proto: u64) -> Message {
        Message::Hello(Hello {
            proto,
            client: "test-client".to_owned(),
            pid: u64::from(std::process::id()),
        })
    }

    pub fn send(&mut self, message: &Message) {
        write_message(&mut self.stream, message).expect("write message");
    }

    pub fn try_read(&mut self) -> nosd_protocol::Result<Message> {
        read_message(&mut self.stream)
    }

    pub fn read(&mut self) -> Message {
        self.try_read().expect("read message")
    }

    pub fn send_hello(&mut self, proto: u64) {
        self.send(&Self::hello(proto));
    }

    pub fn handshake(&mut self) -> Welcome {
        self.send_hello(PROTOCOL_VERSION);
        match self.read() {
            Message::Welcome(welcome) => {
                assert_eq!(welcome.proto, PROTOCOL_VERSION);
                welcome
            }
            other => panic!("expected welcome, got {other:?}"),
        }
    }

    pub fn sub(&mut self, topics: &[&str]) {
        self.send(&Message::Sub(Topics {
            topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
        }));
    }

    pub fn unsub(&mut self, topics: &[&str]) {
        self.send(&Message::Unsub(Topics {
            topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
        }));
    }

    pub fn call_reply(&mut self, method: &str, args: Value) -> Reply {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&Message::Call(Call {
            id,
            method: method.to_owned(),
            args,
        }));
        match self.read() {
            Message::Reply(reply) => {
                assert_eq!(reply.id, id, "reply id mismatch");
                reply
            }
            other => panic!("expected reply id {id}, got {other:?}"),
        }
    }

    pub fn call_ok(&mut self, method: &str, args: Value) -> Value {
        let reply = self.call_reply(method, args);
        assert!(reply.ok, "call {method} failed: {:?}", reply.error);
        reply.result.expect("reply result")
    }

    pub fn expect_closed(&mut self) {
        match self.try_read() {
            Ok(message) => panic!("expected connection close, got {message:?}"),
            Err(nosd_protocol::ProtocolError::Io(err))
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                panic!("connection still open (read timed out)");
            }
            Err(_) => {}
        }
    }
}

pub fn empty_args() -> Value {
    Value::Map(Vec::new())
}

pub fn welcomed_direct_client(hub: &Hub, capacity: usize) -> (u64, Receiver<Vec<u8>>) {
    let (tx, rx): (SyncSender<Vec<u8>>, Receiver<Vec<u8>>) =
        std::sync::mpsc::sync_channel(capacity);
    let id = hub.add_client(tx);
    hub.handle(id, TestClient::hello(PROTOCOL_VERSION))
        .expect("hello");
    match recv_sink_message(&rx) {
        Message::Welcome(welcome) => assert_eq!(welcome.proto, PROTOCOL_VERSION),
        other => panic!("expected welcome, got {other:?}"),
    }
    (id, rx)
}

pub fn recv_sink_message(rx: &Receiver<Vec<u8>>) -> Message {
    let frame = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("frame in sink");
    decode_message(&frame).expect("decode sink frame")
}

pub fn recv_lifecycle(rx: &Receiver<TopicEvent>) -> TopicEvent {
    rx.recv_timeout(Duration::from_secs(2))
        .expect("lifecycle event")
}

pub fn expect_no_lifecycle(rx: &Receiver<TopicEvent>) {
    match rx.recv_timeout(Duration::from_millis(80)) {
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => panic!("lifecycle channel disconnected"),
        Ok(event) => panic!("unexpected lifecycle event: {event:?}"),
    }
}

pub fn wait_until(mut predicate: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if predicate() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub struct DaemonProcess {
    child: Child,
}

impl DaemonProcess {
    pub fn spawn(socket: &Path, extra_args: &[&str], envs: &[(&str, &str)]) -> Self {
        let work_dir = socket
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Assets");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nosd-daemon"));
        command
            .arg("daemon")
            .arg("--socket")
            .arg(socket)
            .args(extra_args)
            .env_remove("NOSD_DAEMON_SOCKET")
            .env_remove("NOSD_DAEMON_DEBUG_RPC")
            // 测试隔离：不连宿主真实合成器。
            .env_remove("NIRI_SOCKET")
            // 剪贴板域隔离：不连宿主真实 Wayland 合成器。
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("SWAYSOCK")
            // 搜索域隔离：测试不扫描宿主 applications、不写宿主缓存。
            .env("XDG_DATA_DIRS", work_dir.join("xdg-data"))
            .env("XDG_DATA_HOME", work_dir.join("xdg-home"))
            .env("NOSD_ASSETS_DIR", &assets)
            // 配置/i18n 隔离：设置文件与翻译目录都留在临时目录内，不触碰宿主。
            .env(
                "NOSD_SETTINGS_FILE",
                work_dir.join("config").join("nosdshell").join("settings.json"),
            )
            .env("NOSD_TRANSLATIONS_DIR", assets.join("Translations"))
            // 频谱/日历/天气/字体/通知域隔离：不连宿主 Pulse，不读写宿主缓存与配置。
            .env_remove("PULSE_SERVER")
            .env_remove("PULSE_RUNTIME_PATH")
            .env("XDG_RUNTIME_DIR", work_dir.join("runtime"))
            .env("XDG_CACHE_HOME", work_dir.join("cache"))
            .env("XDG_CONFIG_HOME", work_dir.join("config"))
            .env("NOSD_CACHE_DIR", work_dir.join("cache"))
            .env("NOSD_WEATHER_FILE", work_dir.join("cache").join("nosdshell").join("location.json"))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in envs {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("spawn nosd-daemon");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if UnixStream::connect(socket).is_ok() {
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("daemon exited early: {status}");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("daemon socket not ready: {}", socket.display());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Self { child }
    }
}

impl Drop for DaemonProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn run_cli(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nosd-daemon"));
    command
        .args(args)
        .env_remove("NOSD_DAEMON_SOCKET")
        .env_remove("NOSD_DAEMON_DEBUG_RPC");
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run nosd-daemon cli")
}

pub fn parse_stdout_json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "cli failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    nosd_daemon::json::parse(stdout.trim())
        .unwrap_or_else(|err| panic!("invalid json stdout '{stdout}': {err}"))
}

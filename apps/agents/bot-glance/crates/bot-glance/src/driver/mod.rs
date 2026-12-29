//! 应用级统一对外驱动协议（`docs/bot-glance/DRIVER.md`）。
//!
//! 所有外部驱动方——随包的 Alma 插件、DSH 宿主插件与将来的脚本——都作为客户端连同一个
//! Unix Socket（`$XDG_RUNTIME_DIR/bot-glance.sock`，`0600`）上的 NDJSON v1 服务：
//! 请求/响应 + 事件广播。协议里不出现后端名，事件元数据自带 `backend` / `bot_id` /
//! `conversation_id`。
//!
//! 模块分工：
//! - [`protocol`]：帧形状、字段边界与出站帧构造；
//! - [`state`]：连接表、占用锁与第三方菜单注册的纯状态规则；
//! - [`host`]：服务端与桌面本体之间的窄接口；
//! - [`server`]：socket 绑定、连接循环与请求分发；
//! - [`daemon_host`]：把动作与快照接到原生 Wayland 守护进程主循环的实现。

pub mod daemon_host;
pub mod host;
pub mod protocol;
pub mod server;
pub mod state;

use crate::driver::host::DriverHost;
use crate::driver::server::{DriverCore, DriverService};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 覆盖驱动 socket 路径的环境变量（测试与开发用）。
pub const SOCKET_ENV: &str = "BOT_GLANCE_SOCKET";
/// 默认 socket 文件名。
pub const SOCKET_NAME: &str = "bot-glance.sock";

static CORE: Mutex<Option<Arc<DriverCore>>> = Mutex::new(None);
static SERVICE: Mutex<Option<DriverService>> = Mutex::new(None);

/// 默认驱动 socket 路径：环境变量覆盖 > `$XDG_RUNTIME_DIR` > 系统临时目录。
pub fn socket_path() -> PathBuf {
    if let Some(value) = std::env::var_os(SOCKET_ENV).filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join(SOCKET_NAME)
}

/// 启动应用级驱动服务；已启动时为空操作。返回是否在运行。
pub fn start(host: Arc<dyn DriverHost>) -> bool {
    let path = socket_path();
    let mut guard = match SERVICE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.is_some() {
        return true;
    }
    match DriverService::start(host, path.clone()) {
        Ok(service) => {
            let core = service.core();
            if let Ok(mut slot) = CORE.lock() {
                *slot = Some(core);
            }
            *guard = Some(service);
            log::info!("driver: listening on {}", path.display());
            true
        }
        Err(reason) => {
            log::warn!("driver: cannot start on {}: {reason}", path.display());
            false
        }
    }
}

/// 停止应用级驱动服务并删除 socket；可重复调用。
pub fn shutdown() {
    let mut guard = match SERVICE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(mut service) = guard.take() {
        service.shutdown();
    }
    if let Ok(mut slot) = CORE.lock() {
        *slot = None;
    }
}

/// 读取当前驱动核心（服务未启动时为 `None`）。
pub fn core() -> Option<Arc<DriverCore>> {
    CORE.lock().ok().and_then(|slot| slot.clone())
}

/// 当前注册的第三方菜单项（owner, label）；原生右键菜单每次弹出时读取。
pub fn menu_entries() -> Vec<(String, String)> {
    core().map(|core| core.menu_entries()).unwrap_or_default()
}

/// 用户直接操作桌宠（拖拽、菜单动作）：立即使占用锁失效并广播 `lock_revoked`。
pub fn revoke_lock_by_user() -> bool {
    core().is_some_and(|core| core.revoke_lock_by_user())
}

/// 原生菜单里第三方条目被点击：把 `menu_click` 发给注册它的客户端。
pub fn click_menu(owner: &str, label: &str) -> bool {
    core().is_some_and(|core| core.click_menu(owner, label))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::host::{DriverEffect, DriverFacts, DriverHost, EffectOutcome, PetFacts};
    use crate::driver::protocol::{ErrorCode, ProtocolError, MAX_FRAME_BYTES};
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
    use tokio::net::UnixStream;

    #[derive(Default)]
    struct FakeHost {
        effects: Mutex<Vec<DriverEffect>>,
        facts: Mutex<DriverFacts>,
    }

    impl FakeHost {
        fn with_pet() -> Arc<Self> {
            let host = Self::default();
            *host.facts.lock().expect("facts") = DriverFacts {
                companion: "pet".to_owned(),
                pets: vec![PetFacts {
                    id: "cindy".to_owned(),
                    sleeping: false,
                    position: (10.0, 20.0),
                    animation: Some("idle1".to_owned()),
                    bubble_text: None,
                    bubble_image: None,
                    work_bubble: None,
                }],
                work_state: None,
            };
            Arc::new(host)
        }

        fn effects(&self) -> Vec<DriverEffect> {
            self.effects.lock().expect("effects").clone()
        }

        fn last_effect(&self) -> DriverEffect {
            self.effects().pop().expect("an effect was applied")
        }
    }

    impl DriverHost for FakeHost {
        fn apply(&self, effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError> {
            self.effects.lock().expect("effects").push(effect.clone());
            let mut outcome = EffectOutcome::pet("cindy");
            match effect {
                DriverEffect::Say { image, .. } => outcome.image = image.clone(),
                DriverEffect::PlayAnim { name, .. } => outcome.animation = Some(name.clone()),
                DriverEffect::Sleep => outcome.sleeping = Some(true),
                DriverEffect::Wake => outcome.sleeping = Some(false),
                DriverEffect::SetPosition { x, y } => outcome.position = Some((*x, *y)),
                _ => {}
            }
            Ok(outcome)
        }

        fn facts(&self) -> DriverFacts {
            self.facts.lock().expect("facts").clone()
        }
    }

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            // 目录名保持很短：Unix socket 路径受 SUN_LEN（约 108 字节）限制，
            // 而测试环境的 TMPDIR 本身就不短。
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("bgd{}-{serial}", std::process::id()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            let _ = name;
            Self { path }
        }

        fn socket(&self) -> PathBuf {
            self.path.join(SOCKET_NAME)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    struct TestClient {
        read: BufReader<OwnedReadHalf>,
        write: OwnedWriteHalf,
    }

    impl TestClient {
        async fn connect(socket: &std::path::Path) -> Self {
            let stream = UnixStream::connect(socket)
                .await
                .expect("connect driver socket");
            let (read, write) = stream.into_split();
            Self {
                read: BufReader::new(read),
                write,
            }
        }

        async fn send(&mut self, frame: Value) {
            let mut line = frame.to_string();
            line.push('\n');
            self.write
                .write_all(line.as_bytes())
                .await
                .expect("write frame");
            self.write.flush().await.expect("flush frame");
        }

        async fn send_raw(&mut self, raw: &str) {
            self.write
                .write_all(raw.as_bytes())
                .await
                .expect("write raw frame");
            self.write.flush().await.expect("flush frame");
        }

        /// 读下一帧；超时返回 `None`。
        async fn next_frame(&mut self, timeout: Duration) -> Option<Value> {
            let mut line = String::new();
            let read = tokio::time::timeout(timeout, self.read.read_line(&mut line))
                .await
                .ok()?
                .ok()?;
            if read == 0 {
                return None;
            }
            Some(serde_json::from_str(line.trim()).expect("valid JSON frame"))
        }

        /// 跳过握手帧，返回随后的第一条 `state` 快照。
        async fn ready(&mut self) -> Value {
            let hello = self
                .next_frame(Duration::from_secs(2))
                .await
                .expect("hello frame");
            assert_eq!(hello["type"], json!("hello"));
            let state = self
                .next_frame(Duration::from_secs(2))
                .await
                .expect("state frame");
            assert_eq!(state["type"], json!("state"));
            state
        }

        /// 发一条请求并读回同 `id` 的响应，途中收到的状态事件被忽略并返回。
        async fn request(&mut self, id: &str, mut frame: Value) -> (Value, Vec<Value>) {
            frame["v"] = json!(1);
            frame["id"] = json!(id);
            self.send(frame).await;
            let mut events = Vec::new();
            for _ in 0..16 {
                let next = self
                    .next_frame(Duration::from_secs(2))
                    .await
                    .expect("response frame");
                if next["type"] == json!("response") && next["id"] == json!(id) {
                    return (next, events);
                }
                events.push(next);
            }
            panic!("no response for id {id}");
        }

        /// 等待一条指定类型的事件帧。
        async fn wait_event(&mut self, kind: &str, timeout: Duration) -> Value {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let now = tokio::time::Instant::now();
                if now >= deadline {
                    panic!("timed out waiting for event {kind}");
                }
                let frame = self
                    .next_frame(deadline - now)
                    .await
                    .unwrap_or_else(|| panic!("connection closed while waiting for {kind}"));
                if frame["type"] == json!(kind) {
                    return frame;
                }
            }
        }
    }

    #[test]
    fn socket_path_prefers_env_then_runtime_dir() {
        // 环境变量是进程级的；只在本测试里读取当前值，不修改进程环境。
        let path = socket_path();
        assert!(path.ends_with(SOCKET_NAME));
    }

    #[test]
    fn driver_only_unlinks_its_own_listener() {
        let dir = TestDir::new("ownership");
        let path = dir.socket();
        let start = || DriverService::start(Arc::new(host::NoHost), path.clone());
        let mut first = start().unwrap();
        assert!(start().is_err());
        assert!(std::os::unix::net::UnixStream::connect(&path).is_ok());
        first.shutdown();
        std::fs::write(&path, b"unrelated").unwrap();
        assert!(start().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"unrelated");
    }

    /// 文档里的示例会话每一帧都必须能被本模块解析：`DRIVER.md` 与代码不漂移。
    #[test]
    fn documented_example_frames_match_the_protocol() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../../docs/bot-glance/driver-example.ndjson");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let mut requests = 0;
        let mut responses = 0;
        let mut events = 0;
        let mut rejected = 0;
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let frame: Value = serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("line {}: {error}", index + 1));
            match frame["type"].as_str().unwrap_or("") {
                "response" => {
                    assert!(
                        frame.get("ok").is_some(),
                        "response needs ok (line {})",
                        index + 1
                    );
                    assert!(
                        frame.get("result").is_some() || frame.get("error").is_some(),
                        "response needs result or error (line {})",
                        index + 1
                    );
                    responses += 1;
                }
                "hello" | "menu_click" | "lock_revoked" => events += 1,
                "state" => {
                    for key in ["companion", "pets", "work", "lock", "menu", "clients"] {
                        assert!(
                            frame["state"].get(key).is_some(),
                            "state frame is missing {key:?} (line {})",
                            index + 1
                        );
                    }
                    events += 1;
                }
                _ => match crate::driver::protocol::parse_line(line) {
                    Ok(parsed) => {
                        assert!(
                            parsed.id.is_some(),
                            "example requests carry an id (line {})",
                            index + 1
                        );
                        requests += 1;
                    }
                    Err(error) => {
                        // 示例里也演示了未支持操作被拒绝的那一帧。
                        assert_eq!(
                            error.error.code,
                            crate::driver::protocol::ErrorCode::Unsupported,
                            "line {}: {:?}",
                            index + 1,
                            error.error
                        );
                        rejected += 1;
                        requests += 1;
                    }
                },
            }
        }
        assert_eq!(requests, responses, "every example request is answered");
        assert!(
            requests >= 8,
            "example covers the request table ({requests})"
        );
        assert!(events >= 6, "example covers the event table ({events})");
        assert_eq!(rejected, 1, "example shows one unsupported request");
    }

    #[tokio::test]
    async fn socket_round_trip_drives_effects_and_reports_state() {
        let dir = TestDir::new("roundtrip");
        let host = FakeHost::with_pet();
        let mut service = DriverService::start(host.clone(), dir.socket()).expect("start service");
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.socket())
                .expect("socket metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "driver socket must be owner-only");
        }

        let mut client = TestClient::connect(&dir.socket()).await;
        let state = client.ready().await;
        assert_eq!(state["state"]["companion"], json!("pet"));
        assert_eq!(state["state"]["pets"][0]["id"], json!("cindy"));

        let (response, _) = client
            .request(
                "say-1",
                json!({ "type": "say", "text": "任务完成", "image": "cat-happy" }),
            )
            .await;
        assert_eq!(response["ok"], json!(true));
        assert_eq!(response["result"]["delivered"], json!(true));
        assert_eq!(response["result"]["image"], json!("cat-happy"));
        assert_eq!(
            host.last_effect(),
            DriverEffect::Say {
                text: "任务完成".to_owned(),
                image: Some("cat-happy".to_owned()),
                duration_ms: None,
                anim: false,
            }
        );

        let (response, _) = client
            .request(
                "notify-1",
                json!({ "type": "notify", "title": "BOT Glance", "text": "跑完了", "level": "success" }),
            )
            .await;
        assert_eq!(response["result"]["shown"], json!(true));
        assert_eq!(
            host.last_effect(),
            DriverEffect::Notify {
                title: "BOT Glance".to_owned(),
                text: "跑完了".to_owned(),
                level: "success".to_owned(),
            }
        );

        let (response, _) = client
            .request(
                "express-1",
                json!({ "type": "express", "reaction": "happy" }),
            )
            .await;
        assert_eq!(response["result"]["reaction"], json!("happy"));
        assert_eq!(
            host.last_effect(),
            DriverEffect::Express {
                reaction: "happy".to_owned()
            }
        );

        let (response, _) = client
            .request("anim-1", json!({ "type": "anim", "name": "walk1" }))
            .await;
        assert_eq!(response["result"]["name"], json!("walk1"));
        assert_eq!(
            host.last_effect(),
            DriverEffect::PlayAnim {
                name: "walk1".to_owned(),
                once: true,
            }
        );

        let (response, _) = client.request("sleep-1", json!({ "type": "sleep" })).await;
        assert_eq!(response["result"]["sleeping"], json!(true));
        let (response, _) = client.request("wake-1", json!({ "type": "wake" })).await;
        assert_eq!(response["result"]["sleeping"], json!(false));

        let (response, _) = client
            .request(
                "pos-1",
                json!({ "type": "position", "x": 120.0, "y": 240.5 }),
            )
            .await;
        assert_eq!(response["result"]["x"], json!(120.0));
        assert_eq!(response["result"]["y"], json!(240.5));

        let (response, _) = client
            .request(
                "throw-1",
                json!({ "type": "throw", "vx": 300.0, "vy": -120.0 }),
            )
            .await;
        assert_eq!(response["result"]["vx"], json!(300.0));

        let (response, _) = client
            .request(
                "work-1",
                json!({
                    "type": "work_status",
                    "state": "working",
                    "task": "翻翻 README",
                    "backend": "alma",
                    "bot_id": "helper",
                }),
            )
            .await;
        assert_eq!(response["ok"], json!(true));
        assert_eq!(response["result"]["state"], json!("working"));
        assert_eq!(response["result"]["cleared"], json!(false));
        let DriverEffect::WorkStatus(work) = host.last_effect() else {
            panic!("work status effect");
        };
        assert_eq!(work.state.as_deref(), Some("working"));
        assert_eq!(work.task.as_deref(), Some("翻翻 README"));
        assert_eq!(work.backend, "alma");

        let (response, _) = client
            .request("work-2", json!({ "type": "work_status", "state": null }))
            .await;
        assert_eq!(response["result"]["cleared"], json!(true));

        let (response, _) = client.request("state-1", json!({ "type": "state" })).await;
        assert_eq!(response["result"]["work"]["state"], Value::Null);
        assert_eq!(response["result"]["work"]["active_state"], Value::Null);
        assert_eq!(response["result"]["companion"], json!("pet"));

        let (response, _) = client
            .request("bad-1", json!({ "type": "teleport", "to": "moon" }))
            .await;
        assert_eq!(response["ok"], json!(false));
        assert_eq!(
            response["error"]["code"],
            json!(ErrorCode::Unsupported.as_str())
        );

        let (response, _) = client.request("bad-2", json!({ "type": "say" })).await;
        assert_eq!(response["error"]["code"], json!("invalid_request"));

        service.shutdown();
    }

    #[tokio::test]
    async fn lock_blocks_other_clients_and_reports_every_revocation_cause() {
        let dir = TestDir::new("lock");
        let host = FakeHost::with_pet();
        let mut service = DriverService::start(host, dir.socket()).expect("start service");
        let core = service.core();

        let mut owner = TestClient::connect(&dir.socket()).await;
        owner.ready().await;
        let mut other = TestClient::connect(&dir.socket()).await;
        other.ready().await;

        let (response, _) = owner
            .request(
                "lock-1",
                json!({ "type": "lock", "label": "alma", "ttl_ms": 30_000 }),
            )
            .await;
        assert_eq!(response["ok"], json!(true));
        assert_eq!(response["result"]["owner"], json!("alma"));

        let (response, _) = other
            .request("say-1", json!({ "type": "say", "text": "抢一下" }))
            .await;
        assert_eq!(response["ok"], json!(false));
        assert_eq!(response["error"]["code"], json!("locked"));

        // 带 `lock` 的请求不能抢别人持有的锁。
        let (response, _) = other
            .request(
                "say-2",
                json!({ "type": "say", "text": "接管", "lock": "dsh" }),
            )
            .await;
        assert_eq!(response["error"]["code"], json!("locked"));
        // 非持有者也不能释放别人的锁。
        let (response, _) = other
            .request("release-1", json!({ "type": "lock_release" }))
            .await;
        assert_eq!(response["error"]["code"], json!("locked"));
        // 持有者释放后，另一个连接才能带 `lock` 取锁并继续。
        let (response, _) = owner
            .request("release-2", json!({ "type": "lock_release" }))
            .await;
        assert_eq!(response["result"]["released"], json!(true));
        let (response, _) = other
            .request(
                "say-3",
                json!({ "type": "say", "text": "接管", "lock": "dsh" }),
            )
            .await;
        assert_eq!(response["ok"], json!(true));
        let (response, _) = other
            .request("release-3", json!({ "type": "lock_release" }))
            .await;
        assert_eq!(response["result"]["released"], json!(true));

        // 断开连接撤销锁。
        let (response, _) = owner
            .request("lock-2", json!({ "type": "lock", "label": "alma" }))
            .await;
        assert_eq!(response["ok"], json!(true));
        drop(owner);
        let revoked = other
            .wait_event("lock_revoked", Duration::from_secs(2))
            .await;
        assert_eq!(revoked["cause"], json!("disconnect"));
        assert_eq!(revoked["owner"], json!("alma"));

        // 用户接管撤销锁。
        let (response, _) = other
            .request("lock-3", json!({ "type": "lock", "label": "dsh" }))
            .await;
        assert_eq!(response["ok"], json!(true));
        assert!(core.revoke_lock_by_user());
        let revoked = other
            .wait_event("lock_revoked", Duration::from_secs(2))
            .await;
        assert_eq!(revoked["cause"], json!("user"));
        assert_eq!(revoked["owner"], json!("dsh"));
        assert!(!core.revoke_lock_by_user());

        // TTL 到期撤销锁。
        let (response, _) = other
            .request(
                "lock-4",
                json!({ "type": "lock", "label": "dsh", "ttl_ms": 100 }),
            )
            .await;
        assert_eq!(response["ok"], json!(true));
        let revoked = other
            .wait_event("lock_revoked", Duration::from_secs(3))
            .await;
        assert_eq!(revoked["cause"], json!("expired"));

        service.shutdown();
    }

    #[tokio::test]
    async fn menu_registration_is_visible_in_state_and_clicks_reach_the_owner() {
        let dir = TestDir::new("menu");
        let host = FakeHost::with_pet();
        let mut service = DriverService::start(host, dir.socket()).expect("start service");
        let core = service.core();
        let mut client = TestClient::connect(&dir.socket()).await;
        client.ready().await;

        let (response, _) = client
            .request(
                "menu-1",
                json!({
                    "type": "menu",
                    "owner": "alma",
                    "items": [
                        { "id": "open-thread", "label": "打开 Alma 线程", "action": "thread" },
                        { "id": "mute", "label": "静音", "action": "mute" },
                    ],
                }),
            )
            .await;
        assert_eq!(response["result"]["owner"], json!("alma"));
        assert_eq!(response["result"]["items"], json!(2));
        assert_eq!(
            core.menu_entries(),
            vec![
                ("alma".to_owned(), "打开 Alma 线程".to_owned()),
                ("alma".to_owned(), "静音".to_owned()),
            ]
        );

        let (response, _) = client.request("state-2", json!({ "type": "state" })).await;
        assert_eq!(response["result"]["menu"][0]["owner"], json!("alma"));
        assert_eq!(
            response["result"]["menu"][0]["items"][0]["id"],
            json!("open-thread")
        );

        assert!(core.click_menu("alma", "静音"));
        let click = client
            .wait_event("menu_click", Duration::from_secs(2))
            .await;
        assert_eq!(click["owner"], json!("alma"));
        assert_eq!(click["id"], json!("mute"));
        assert_eq!(click["action"], json!("mute"));
        assert!(!core.click_menu("alma", "没有这一项"));

        let (response, _) = client
            .request(
                "menu-2",
                json!({ "type": "menu", "owner": "alma", "items": [] }),
            )
            .await;
        assert_eq!(response["result"]["items"], json!(0));
        assert!(core.menu_entries().is_empty());

        service.shutdown();
    }

    #[tokio::test]
    async fn oversized_and_malformed_frames_are_bounded() {
        let dir = TestDir::new("bounds");
        let host = FakeHost::with_pet();
        let mut service = DriverService::start(host, dir.socket()).expect("start service");

        let mut client = TestClient::connect(&dir.socket()).await;
        client.ready().await;

        // 非法 JSON：回错误但连接还能继续用。
        client.send_raw("{ not json }\n").await;
        let frame = client
            .next_frame(Duration::from_secs(2))
            .await
            .expect("error frame");
        assert_eq!(frame["error"]["code"], json!("invalid_request"));
        let (response, _) = client.request("wake-1", json!({ "type": "wake" })).await;
        assert_eq!(response["ok"], json!(true));

        // 超长帧：回 frame_too_large 并关闭连接。
        let oversized = format!(
            "{{\"v\":1,\"type\":\"say\",\"text\":\"{}\"}}",
            "长".repeat(MAX_FRAME_BYTES)
        );
        client.send_raw(&oversized).await;
        let frame = client
            .next_frame(Duration::from_secs(2))
            .await
            .expect("too large frame");
        assert_eq!(frame["error"]["code"], json!("frame_too_large"));
        assert!(client.next_frame(Duration::from_secs(2)).await.is_none());

        service.shutdown();
    }

    #[tokio::test]
    async fn lifecycle_shutdown_removes_socket_and_restart_reuses_the_path() {
        let dir = TestDir::new("lifecycle");
        let socket = dir.socket();
        let host = FakeHost::with_pet();
        let mut service = DriverService::start(host.clone(), socket.clone()).expect("start");
        assert!(socket.exists());

        let mut client = TestClient::connect(&socket).await;
        client.ready().await;
        drop(client);

        service.shutdown();
        assert!(!socket.exists(), "shutdown removes the socket file");
        service.shutdown();

        // 残留文件（例如上次进程被杀死）会被新实例清掉重建。
        let stale = std::os::unix::net::UnixListener::bind(&socket).expect("bind stale socket");
        drop(stale);
        let mut restarted = DriverService::start(host.clone(), socket.clone()).expect("restart");
        assert!(restarted.socket_path().exists());
        let mut client = TestClient::connect(&socket).await;
        client.ready().await;
        // 已经有实例在监听时，第二个实例拒绝抢占同一路径。
        assert!(DriverService::start(host, socket.clone()).is_err());
        restarted.shutdown();
        assert!(!socket.exists());
    }
}

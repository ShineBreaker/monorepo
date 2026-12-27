//! 多后端统一管理器：注册表、探测、插件启停、Bot 汇总与统一事件流。

use super::{
    BackendCapabilities, BackendDetection, BackendError, BackendId, BackendPort, BotEvent,
    BotEventStream, BotProfile, PluginState,
};
use crate::config::Config;
use std::sync::{Arc, Mutex};

/// 解析出的目标 Bot（用于原生设置中心与桌宠的默认路由）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetBot {
    pub backend: BackendId,
    pub bot: BotProfile,
}

/// 统一管理由应用组装并注册的后端适配器。
#[derive(Clone)]
pub struct BackendManager {
    backends: Vec<Arc<dyn BackendPort>>,
    last_active: Arc<Mutex<Option<BackendId>>>,
}

impl BackendManager {
    /// 以应用提供的顺序注册适配器；重复标识会在入口处拒绝。
    pub fn new(backends: Vec<Arc<dyn BackendPort>>) -> Result<Self, BackendError> {
        let mut registered = Vec::with_capacity(backends.len());
        for backend in &backends {
            let id = backend.id();
            if registered.contains(&id) {
                return Err(BackendError::InvalidInput(crate::i18n::t_args(
                    "core.backend.duplicate_registration",
                    &[("backend", id.as_str())],
                )));
            }
            registered.push(id);
        }
        Ok(Self {
            backends,
            last_active: Arc::new(Mutex::new(None)),
        })
    }

    /// 按应用注册顺序返回后端标识。
    pub fn backends(&self) -> Vec<BackendId> {
        self.backends.iter().map(|backend| backend.id()).collect()
    }

    /// 后端展示名，由适配器声明。
    pub fn display_name(&self, id: &BackendId) -> Result<&str, BackendError> {
        Ok(self.backend(id)?.display_name())
    }

    fn backend(&self, id: &BackendId) -> Result<&dyn BackendPort, BackendError> {
        self.backends
            .iter()
            .find(|backend| backend.id() == *id)
            .map(Arc::as_ref)
            .ok_or_else(|| {
                BackendError::InvalidInput(crate::i18n::t_args(
                    "core.backend.not_registered",
                    &[("backend", id.as_str())],
                ))
            })
    }

    /// 记录最近活跃的后端（供 `default_backend` 为空时自动选择）。
    pub fn mark_active(&self, id: BackendId) {
        if let Ok(mut last) = self.last_active.lock() {
            *last = Some(id);
        }
    }

    /// 探测单个后端。
    pub fn detect(&self, id: BackendId) -> BackendDetection {
        self.backend(&id)
            .map(BackendPort::detect)
            .unwrap_or(BackendDetection::NotInstalled)
    }

    /// Whether the registered adapter owns this identifier as a workspace target.
    pub fn is_workspace_target(&self, id: BackendId, bot_id: &str) -> bool {
        self.backend(&id)
            .is_ok_and(|backend| backend.is_workspace_target(bot_id))
    }

    /// 关闭单个适配器持有的事件流与后台监听；之后可通过 subscribe 重新启动。
    pub fn shutdown_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.shutdown();
        Ok(())
    }

    /// 关闭所有注册适配器的运行时资源。
    pub fn shutdown_all(&self) {
        for backend in &self.backends {
            backend.shutdown();
        }
    }

    /// Whether setup can proceed when authentication is still missing.
    pub fn can_enable_without_auth(&self, id: BackendId) -> bool {
        self.backend(&id)
            .is_ok_and(BackendPort::can_enable_without_auth)
    }

    /// 探测全部后端。
    pub fn detect_all(&self) -> Vec<(BackendId, BackendDetection)> {
        self.backends()
            .into_iter()
            .map(|id| {
                let detection = self.detect(id);
                (id, detection)
            })
            .collect()
    }

    /// 后端能力集合。
    pub fn capabilities(&self, id: BackendId) -> BackendCapabilities {
        self.backend(&id)
            .map(BackendPort::capabilities)
            .unwrap_or_default()
    }

    /// 后端插件状态。
    pub fn plugin_state(&self, id: BackendId) -> PluginState {
        self.backend(&id)
            .map(BackendPort::plugin_state)
            .unwrap_or(PluginState::NotInstalled)
    }

    /// 一键启用后端插件。
    pub async fn enable_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.enable_backend().await?;
        self.mark_active(id);
        Ok(())
    }

    /// 停用后端插件。
    pub async fn disable_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.disable_backend().await
    }

    /// 卸载后端插件。
    pub async fn uninstall_plugin(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.uninstall_plugin().await
    }

    /// 列出单个后端的 Bot。
    pub async fn list_bots(&self, id: BackendId) -> Result<Vec<BotProfile>, BackendError> {
        let bots = self.backend(&id)?.list_bots().await?;
        self.mark_active(id);
        Ok(bots)
    }

    /// Send a prompt through the registered adapter.
    pub async fn send_message(
        &self,
        id: BackendId,
        target_bot: &str,
        text: &str,
        attachments: &[super::Attachment],
    ) -> Result<(), BackendError> {
        self.backend(&id)?
            .send_message(target_bot, text, attachments)
            .await
    }

    /// 汇总所有已就绪后端的 Bot；未就绪（未安装/未启动）的后端跳过，已就绪后端的请求失败会原样上报。
    pub async fn list_all_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
        let mut all = Vec::new();
        for id in self.backends() {
            if !matches!(self.detect(id), BackendDetection::Ready { .. }) {
                continue;
            }
            all.extend(self.list_bots(id).await?);
        }
        Ok(all)
    }

    /// 按配置解析目标后端与目标 Bot：
    /// - `default_backend` 非空时严格使用指定后端；为空时选最近活跃的已就绪后端，否则按已启用/默认顺序自动挑选；
    /// - `default_bot_id` 非空时按 id 或 slug 精确匹配，否则选该后端列表里的第一个 Bot。
    pub async fn resolve_target_bot(&self, config: &Config) -> Result<TargetBot, BackendError> {
        let explicit = config.backends.default_backend.trim();
        let backend = if explicit.is_empty() {
            self.pick_auto_backend(config)?
        } else {
            BackendId::parse(explicit).ok_or_else(|| {
                BackendError::InvalidInput(format!("unknown backend {explicit:?}"))
            })?
        };
        self.backend(&backend)?;
        match self.detect(backend) {
            BackendDetection::Ready { .. } => {}
            BackendDetection::NotInstalled => return Err(BackendError::NotInstalled),
            BackendDetection::Stopped | BackendDetection::NeedsAuth => {
                return Err(BackendError::NotReady);
            }
        }
        let bots = self.list_bots(backend).await?;
        let wanted = config.backends.default_bot_id.trim();
        if !wanted.is_empty() {
            let bot = bots
                .into_iter()
                .find(|bot| bot.bot_id == wanted || bot.slug == wanted)
                .ok_or_else(|| {
                    BackendError::InvalidInput(format!(
                        "default bot {wanted:?} was not found on backend {backend}"
                    ))
                })?;
            return Ok(TargetBot { backend, bot });
        }
        bots.into_iter()
            .next()
            .map(|bot| TargetBot { backend, bot })
            .ok_or_else(|| {
                BackendError::Unavailable(format!("backend {backend} has no available bots"))
            })
    }

    /// 统一事件汇总流：把每个后端的 `BotEvent` 合并到单条流上。
    pub async fn subscribe_all(&self) -> Result<BotEventStream, BackendError> {
        let (sender, receiver) = async_channel::unbounded::<BotEvent>();
        for backend in &self.backends {
            let stream = backend.subscribe().await?;
            let sender = sender.clone();
            tokio::spawn(async move {
                while let Ok(event) = stream.recv().await {
                    if sender.send(event).await.is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        Ok(receiver)
    }

    fn pick_auto_backend(&self, config: &Config) -> Result<BackendId, BackendError> {
        let ready: Vec<BackendId> = self
            .detect_all()
            .into_iter()
            .filter_map(|(id, detection)| {
                matches!(detection, BackendDetection::Ready { .. }).then_some(id)
            })
            .collect();
        if ready.is_empty() {
            return Err(BackendError::NotReady);
        }
        if let Ok(last) = self.last_active.lock() {
            if let Some(last) = last.as_ref() {
                if ready.contains(last) {
                    return Ok(*last);
                }
            }
        }
        let enabled = config.backends.enabled_ids();
        let configured_ready: Vec<&BackendId> =
            enabled.iter().filter(|id| ready.contains(id)).collect();
        if let [only] = configured_ready.as_slice() {
            return Ok(**only);
        }
        Ok(ready[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::alma::{AlmaBackend, AlmaOptions};
    use crate::backend::dsh::{DshBackend, DshOptions};
    use crate::backend::{BackendPort, BackendRegistration};
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bot-glance-manager-{label}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn disabled_dsh() -> Arc<DshBackend> {
        Arc::new(
            DshBackend::with_options(DshOptions {
                home: temp_dir("dsh-home"),
                url: "http://127.0.0.1:3080/".to_string(),
                launch_url_path: temp_dir("dsh-config").join("launch-url"),
                session_path: temp_dir("dsh-session").join("session"),
                ds_bot: None,
                dsh_binary: None,
                installed: Some(false),
            })
            .expect("build dsh backend"),
        )
    }

    fn alma_backend(url: String, installed: bool, socket: PathBuf) -> Arc<AlmaBackend> {
        Arc::new(
            AlmaBackend::with_options(AlmaOptions {
                url,
                port: None,
                pid_dir: None,
                plugin_dir: None,
                socket_path: socket,
                installed: Some(installed),
            })
            .expect("build alma backend"),
        )
    }

    fn registered_manager(alma: Arc<AlmaBackend>, dsh: Arc<DshBackend>) -> BackendManager {
        let backends: Vec<Arc<dyn BackendPort>> = vec![
            Arc::new(BackendRegistration::new(dsh)),
            Arc::new(BackendRegistration::new(alma)),
        ];
        BackendManager::new(backends).expect("register test backends")
    }

    #[test]
    fn registry_rejects_duplicate_backend_ids() {
        let backends: Vec<Arc<dyn BackendPort>> = vec![
            Arc::new(BackendRegistration::new(disabled_dsh())),
            Arc::new(BackendRegistration::new(disabled_dsh())),
        ];
        assert!(matches!(
            BackendManager::new(backends),
            Err(BackendError::InvalidInput(_))
        ));
    }

    #[test]
    fn setup_without_auth_is_declared_by_the_adapter() {
        let alma = alma_backend(
            "http://127.0.0.1:23001/".to_owned(),
            false,
            temp_dir("auth-capability").join("alma.sock"),
        );
        let manager = registered_manager(alma, disabled_dsh());
        assert!(manager.can_enable_without_auth(BackendId::Dsh));
        assert!(!manager.can_enable_without_auth(BackendId::Alma));
    }

    struct MockHttp {
        url: String,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockHttp {
        fn start(bots: Value) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock http");
            listener.set_nonblocking(true).expect("nonblocking");
            let address = listener.local_addr().expect("mock address");
            let stop = Arc::new(AtomicBool::new(false));
            let thread_stop = stop.clone();
            let thread_bots = bots.clone();
            let handle = std::thread::spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let mut buffer = [0u8; 2048];
                            let Ok(read) = stream.read(&mut buffer) else {
                                continue;
                            };
                            if read == 0 {
                                continue;
                            }
                            let request = String::from_utf8_lossy(&buffer[..read]);
                            let target = request
                                .lines()
                                .next()
                                .and_then(|line| line.split_whitespace().nth(1))
                                .unwrap_or("/");
                            let path = target.split('?').next().unwrap_or(target);
                            let body = match path {
                                "/api/health" => json!({"status": "ok"}),
                                "/api/bots" => thread_bots.clone(),
                                "/api/plugins/bot-glance" => {
                                    json!({"enabled": true, "status": "enabled", "version": "0.1.0"})
                                }
                                _ => json!({"ok": true}),
                            };
                            let text = body.to_string();
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                                text.len()
                            );
                            let _ = stream.write_all(response.as_bytes());
                            let _ = stream.flush();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                url: format!("http://{address}/"),
                stop,
                handle: Some(handle),
            }
        }
    }

    impl Drop for MockHttp {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn bots_payload() -> Value {
        json!({
            "bots": [
                {"id": "alma", "slug": "alma", "name": "Alma", "dmThreadId": "t-alma", "enabled": true},
                {"id": "helper", "slug": "helper", "name": "Helper", "dmThreadId": "t-helper", "enabled": true}
            ]
        })
    }

    #[tokio::test]
    async fn detect_all_and_plugin_state_dispatch_to_both_backends() {
        let mock = MockHttp::start(bots_payload());
        let alma = alma_backend(mock.url.clone(), true, temp_dir("sock").join("a.sock"));
        let dsh = disabled_dsh();
        let manager = registered_manager(alma.clone(), dsh);

        let detections = manager.detect_all();
        assert_eq!(detections.len(), 2);
        assert!(detections.iter().any(|(id, detection)| {
            *id == BackendId::Alma && *detection == BackendDetection::Ready { bots_count: 2 }
        }));
        assert!(detections
            .iter()
            .any(|(id, d)| *id == BackendId::Dsh && *d == BackendDetection::NotInstalled));
        assert_eq!(manager.plugin_state(BackendId::Dsh), PluginState::Active);
        assert_eq!(manager.plugin_state(BackendId::Alma), PluginState::Active);
        assert!(manager.capabilities(BackendId::Alma).pet_control_tool);
        assert!(manager.capabilities(BackendId::Dsh).workspace_mode);
        assert_eq!(manager.backends(), [BackendId::Dsh, BackendId::Alma]);
        // 未安装的 Alma 启用返回 NotInstalled。
        let missing = registered_manager(
            alma_backend(mock.url.clone(), false, temp_dir("sock").join("b.sock")),
            disabled_dsh(),
        );
        assert!(matches!(
            missing.enable_backend(BackendId::Alma).await,
            Err(BackendError::NotInstalled)
        ));
        // DSH 未安装插件且无 dsh 二进制时卸载是幂等的。
        assert!(manager.uninstall_plugin(BackendId::Dsh).await.is_ok());
    }

    #[tokio::test]
    async fn list_all_bots_and_resolve_target_bot_follow_config() {
        let mock = MockHttp::start(bots_payload());
        let manager = registered_manager(
            alma_backend(mock.url.clone(), true, temp_dir("sock").join("a.sock")),
            disabled_dsh(),
        );

        let all = manager.list_all_bots().await.expect("list all bots");
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|bot| bot.backend == BackendId::Alma));

        let mut config = Config::default();
        config.backends.default_backend = "alma".to_string();
        config.backends.default_bot_id = "helper".to_string();
        let target = manager
            .resolve_target_bot(&config)
            .await
            .expect("resolve explicit backend/bot");
        assert_eq!(target.backend, BackendId::Alma);
        assert_eq!(target.bot.bot_id, "helper");

        // default_bot_id 留空 → 取该后端第一个 Bot。
        config.backends.default_bot_id.clear();
        let target = manager
            .resolve_target_bot(&config)
            .await
            .expect("resolve first bot");
        assert_eq!(target.bot.bot_id, "alma");

        // 不存在的 default_bot_id → InvalidInput。
        config.backends.default_bot_id = "missing".to_string();
        assert!(matches!(
            manager.resolve_target_bot(&config).await,
            Err(BackendError::InvalidInput(_))
        ));

        // 未知 backend → InvalidInput。
        config.backends.default_backend = "minimax".to_string();
        config.backends.default_bot_id.clear();
        assert!(matches!(
            manager.resolve_target_bot(&config).await,
            Err(BackendError::InvalidInput(_))
        ));

        // default_backend 为空 → 自动选择唯一 Ready 的 Alma。
        config.backends.default_backend.clear();
        let target = manager
            .resolve_target_bot(&config)
            .await
            .expect("auto pick alma");
        assert_eq!(target.backend, BackendId::Alma);

        // default_backend 显式指向未安装的 DSH → NotInstalled。
        config.backends.default_backend = "dsh".to_string();
        assert!(matches!(
            manager.resolve_target_bot(&config).await,
            Err(BackendError::NotInstalled)
        ));

        // 最近活跃记录优先于 enabled 启发。
        let mock2 = MockHttp::start(bots_payload());
        let dual = registered_manager(
            alma_backend(mock2.url.clone(), true, temp_dir("sock").join("c.sock")),
            disabled_dsh(),
        );
        dual.mark_active(BackendId::Alma);
        let mut config = Config::default();
        config.backends.dsh.enabled = true;
        config.backends.alma.enabled = true;
        let target = dual
            .resolve_target_bot(&config)
            .await
            .expect("last active wins");
        assert_eq!(target.backend, BackendId::Alma);
    }

    #[tokio::test]
    async fn subscribe_all_forwards_events_from_ready_backends() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let address = listener.local_addr().expect("ws address");
        let server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            let frame = json!({"type":"thread_generating","data":{"id":"t1","isGenerating":true}});
            let _ = ws
                .send(tokio_tungstenite::tungstenite::Message::Text(
                    frame.to_string().into(),
                ))
                .await;
            while ws.next().await.is_some() {}
        });
        let manager = registered_manager(
            alma_backend(
                format!("http://{address}/"),
                true,
                temp_dir("sock").join("events.sock"),
            ),
            disabled_dsh(),
        );
        let stream = manager.subscribe_all().await.expect("subscribe all");
        let event = tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("event timeout")
            .expect("event");
        assert_eq!(
            event,
            BotEvent::StatusChanged {
                backend: BackendId::Alma,
                bot_id: "t1".to_string(),
                state: crate::backend::BotRunState::Working,
                summary: "generating".to_string(),
            }
        );
        server.abort();
    }

    #[tokio::test]
    async fn subscribe_all_forwards_dsh_bridge_events() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let address = listener.local_addr().expect("ws address");
        let server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            while ws.next().await.is_some() {}
        });
        let dsh = Arc::new(
            DshBackend::with_options(DshOptions {
                home: temp_dir("dsh-home"),
                url: "http://127.0.0.1:3080/".to_string(),
                launch_url_path: temp_dir("dsh-config").join("launch-url"),
                session_path: temp_dir("dsh-session").join("session"),
                ds_bot: None,
                dsh_binary: None,
                installed: Some(true),
            })
            .expect("build dsh backend"),
        );
        let manager = registered_manager(
            alma_backend(
                format!("http://{address}/"),
                true,
                temp_dir("sock").join("events-dsh.sock"),
            ),
            dsh.clone(),
        );
        let stream = manager.subscribe_all().await.expect("subscribe all");
        dsh.publish_bridge_event(&crate::dsh_client::BridgeEvent::Session(
            crate::dsh_client::SessionEvent::Working {
                session_id: "session-live".to_string(),
                title: None,
            },
        ));
        let event = tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("event timeout")
            .expect("event");
        assert_eq!(
            event,
            BotEvent::StatusChanged {
                backend: BackendId::Dsh,
                bot_id: "session-live".to_string(),
                state: crate::backend::BotRunState::Working,
                summary: "working".to_string(),
            }
        );
        server.abort();
    }
}

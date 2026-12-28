//! 多后端统一管理器：注册表、探测、插件启停、Bot 汇总与统一事件流。

use super::{
    BackendCapabilities, BackendDetection, BackendError, BackendId, BackendPort, BotEvent,
    BotEventStream, BotProfile, PluginState,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetBot {
    pub backend: BackendId,
    pub bot: BotProfile,
}

#[derive(Clone)]
pub struct BackendManager {
    backends: Vec<Arc<dyn BackendPort>>,
    last_active: Arc<Mutex<Option<BackendId>>>,
}

impl BackendManager {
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

    pub fn backends(&self) -> Vec<BackendId> {
        self.backends.iter().map(|backend| backend.id()).collect()
    }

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

    pub fn mark_active(&self, id: BackendId) {
        if let Ok(mut last) = self.last_active.lock() {
            *last = Some(id);
        }
    }

    pub fn detect(&self, id: BackendId) -> BackendDetection {
        self.backend(&id)
            .map(BackendPort::detect)
            .unwrap_or(BackendDetection::NotInstalled)
    }

    /// 按已注册适配器声明的 schema 校验并归一化配置节。
    pub fn validate_backend_config(
        &self,
        id: BackendId,
        values: &toml::Table,
    ) -> Result<toml::Table, BackendError> {
        self.backend(&id)?.config_schema().validate(values)
    }

    pub fn is_workspace_target(&self, id: BackendId, bot_id: &str) -> bool {
        self.backend(&id)
            .is_ok_and(|backend| backend.is_workspace_target(bot_id))
    }

    pub fn shutdown_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.shutdown();
        Ok(())
    }

    pub fn shutdown_all(&self) {
        for backend in &self.backends {
            backend.shutdown();
        }
    }

    pub fn can_enable_without_auth(&self, id: BackendId) -> bool {
        self.backend(&id)
            .is_ok_and(BackendPort::can_enable_without_auth)
    }

    pub fn detect_all(&self) -> Vec<(BackendId, BackendDetection)> {
        self.backends()
            .into_iter()
            .map(|id| (id, self.detect(id)))
            .collect()
    }

    pub fn capabilities(&self, id: BackendId) -> BackendCapabilities {
        self.backend(&id)
            .map(BackendPort::capabilities)
            .unwrap_or_default()
    }

    pub fn plugin_state(&self, id: BackendId) -> PluginState {
        self.backend(&id)
            .map(BackendPort::plugin_state)
            .unwrap_or(PluginState::NotInstalled)
    }

    pub async fn enable_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.enable_backend().await?;
        self.mark_active(id);
        Ok(())
    }

    pub async fn disable_backend(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.disable_backend().await
    }

    pub async fn uninstall_plugin(&self, id: BackendId) -> Result<(), BackendError> {
        self.backend(&id)?.uninstall_plugin().await
    }

    pub async fn list_bots(&self, id: BackendId) -> Result<Vec<BotProfile>, BackendError> {
        let bots = self.backend(&id)?.list_bots().await?;
        self.mark_active(id);
        Ok(bots)
    }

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

    pub async fn subscribe(&self, id: BackendId) -> Result<super::BotEventStream, BackendError> {
        self.backend(&id)?.subscribe().await
    }

    pub async fn list_all_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
        let mut all = Vec::new();
        for id in self.backends() {
            if matches!(self.detect(id), BackendDetection::Ready { .. }) {
                all.extend(self.list_bots(id).await?);
            }
        }
        Ok(all)
    }

    pub async fn resolve_target_bot(
        &self,
        enabled: &[BackendId],
        preferred: Option<BackendId>,
        default_bot_id: &str,
    ) -> Result<TargetBot, BackendError> {
        let backend = if let Some(id) = preferred.filter(|id| enabled.contains(id)) {
            match self.backend(&id)?.detect() {
                BackendDetection::Ready { .. } => id,
                BackendDetection::NotInstalled => return Err(BackendError::NotInstalled),
                BackendDetection::Stopped | BackendDetection::NeedsAuth => {
                    return Err(BackendError::NotReady)
                }
            }
        } else {
            let last = self.last_active.lock().ok().and_then(|last| *last);
            last.into_iter()
                .chain(self.backends().into_iter().filter(|id| Some(*id) != last))
                .find(|id| {
                    enabled.contains(id)
                        && matches!(self.detect(*id), BackendDetection::Ready { .. })
                })
                .ok_or(BackendError::NotReady)?
        };
        let bots = self.list_bots(backend).await?;
        let wanted = if preferred.is_some_and(|id| id != backend) {
            ""
        } else {
            default_bot_id.trim()
        };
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{
        ActionResponse, Attachment, BackendAdapter, BackendRegistration, BotClient, BotRunState,
        HistoryPage, PluginInstaller,
    };
    use std::sync::Mutex;

    struct MockBackend {
        id: BackendId,
        detection: BackendDetection,
        bots: Vec<BotProfile>,
        plugin: Mutex<PluginState>,
        event_senders: Mutex<Vec<async_channel::Sender<BotEvent>>>,
    }

    impl MockBackend {
        fn new(id: BackendId, detection: BackendDetection, names: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                id,
                detection,
                bots: names
                    .iter()
                    .map(|name| BotProfile {
                        backend: id,
                        bot_id: (*name).into(),
                        name: (*name).into(),
                        slug: (*name).into(),
                        avatar: None,
                        color: None,
                        state: BotRunState::Idle,
                        dm_thread_id: None,
                        status: None,
                    })
                    .collect(),
                plugin: Mutex::new(PluginState::InstalledDisabled),
                event_senders: Mutex::new(Vec::new()),
            })
        }
    }

    impl BackendAdapter for MockBackend {
        fn id(&self) -> BackendId {
            self.id
        }
        fn display_name(&self) -> &str {
            self.id.as_str()
        }
        fn capabilities(&self) -> BackendCapabilities {
            BackendCapabilities {
                multi_bot: true,
                streaming: true,
                ..BackendCapabilities::default()
            }
        }
        fn detect(&self) -> BackendDetection {
            self.detection.clone()
        }
        fn can_enable_without_auth(&self) -> bool {
            self.id == BackendId::Dsh
        }
        fn shutdown(&self) {
            if let Ok(mut senders) = self.event_senders.lock() {
                senders.clear();
            }
        }
    }

    impl PluginInstaller for MockBackend {
        fn plugin_state(&self) -> PluginState {
            *self.plugin.lock().unwrap()
        }
        async fn enable_backend(&self) -> Result<(), BackendError> {
            *self.plugin.lock().unwrap() = PluginState::Active;
            Ok(())
        }
        async fn disable_backend(&self) -> Result<(), BackendError> {
            *self.plugin.lock().unwrap() = PluginState::InstalledDisabled;
            Ok(())
        }
        async fn uninstall_plugin(&self) -> Result<(), BackendError> {
            *self.plugin.lock().unwrap() = PluginState::NotInstalled;
            Ok(())
        }
    }

    impl BotClient for MockBackend {
        async fn list_bots(&self) -> Result<Vec<BotProfile>, BackendError> {
            Ok(self.bots.clone())
        }
        async fn send_message(
            &self,
            target: &str,
            text: &str,
            attachments: &[Attachment],
        ) -> Result<(), BackendError> {
            if target.is_empty() || (text.is_empty() && attachments.is_empty()) {
                return Err(BackendError::InvalidInput(
                    "missing message target or payload".into(),
                ));
            }
            Ok(())
        }
        async fn fetch_history(
            &self,
            _target: &str,
            _cursor: Option<&str>,
        ) -> Result<HistoryPage, BackendError> {
            Ok(HistoryPage {
                messages: Vec::new(),
                next_cursor: None,
            })
        }
        async fn respond_action(
            &self,
            _id: &str,
            _answer: ActionResponse,
        ) -> Result<(), BackendError> {
            Ok(())
        }
        async fn cancel_run(&self, _run: &str) -> Result<(), BackendError> {
            Ok(())
        }
        async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
            let (sender, receiver) = async_channel::unbounded();
            let _ = sender
                .send(BotEvent::StatusChanged {
                    backend: self.id,
                    bot_id: self.bots[0].bot_id.clone(),
                    state: BotRunState::Working,
                    summary: "working".into(),
                })
                .await;
            self.event_senders.lock().unwrap().push(sender);
            Ok(receiver)
        }
    }

    fn manager(backends: Vec<Arc<MockBackend>>) -> BackendManager {
        let registered = backends
            .into_iter()
            .map(|backend| Arc::new(BackendRegistration::new(backend)) as Arc<dyn BackendPort>)
            .collect();
        BackendManager::new(registered).expect("unique mock backends")
    }

    #[test]
    fn registry_rejects_duplicate_ids_and_exposes_adapter_metadata() {
        let adapter = MockBackend::new(BackendId::Dsh, BackendDetection::Stopped, &["workspace"]);
        let registered: Arc<dyn BackendPort> = Arc::new(BackendRegistration::new(adapter.clone()));
        assert!(matches!(
            BackendManager::new(vec![registered.clone(), registered]),
            Err(BackendError::InvalidInput(_))
        ));
        let manager = manager(vec![adapter]);
        assert_eq!(manager.backends(), [BackendId::Dsh]);
        assert_eq!(manager.display_name(&BackendId::Dsh), Ok("dsh"));
        assert!(manager.can_enable_without_auth(BackendId::Dsh));
    }

    #[tokio::test]
    async fn manager_routes_lifecycle_and_bot_requests_only_through_ports() {
        let dsh = MockBackend::new(
            BackendId::Dsh,
            BackendDetection::NotInstalled,
            &["workspace"],
        );
        let alma = MockBackend::new(
            BackendId::Alma,
            BackendDetection::Ready { bots_count: 1 },
            &["helper"],
        );
        let manager = manager(vec![dsh, alma]);
        assert_eq!(manager.detect_all().len(), 2);
        assert_eq!(
            manager.plugin_state(BackendId::Alma),
            PluginState::InstalledDisabled
        );
        manager.enable_backend(BackendId::Alma).await.unwrap();
        assert_eq!(manager.plugin_state(BackendId::Alma), PluginState::Active);
        let bots = manager.list_all_bots().await.unwrap();
        assert_eq!(bots.len(), 1);
        assert_eq!(bots[0].backend, BackendId::Alma);
    }

    #[tokio::test]
    async fn target_resolution_honors_explicit_bot_and_auto_selection() {
        let dsh = MockBackend::new(
            BackendId::Dsh,
            BackendDetection::NotInstalled,
            &["workspace"],
        );
        let alma = MockBackend::new(
            BackendId::Alma,
            BackendDetection::Ready { bots_count: 2 },
            &["alma", "helper"],
        );
        let manager = manager(vec![dsh, alma]);
        let enabled = [BackendId::Dsh, BackendId::Alma];
        assert_eq!(
            manager
                .resolve_target_bot(&enabled, Some(BackendId::Alma), "helper")
                .await
                .unwrap()
                .bot
                .bot_id,
            "helper"
        );
        assert_eq!(
            manager
                .resolve_target_bot(&enabled, None, "")
                .await
                .unwrap()
                .bot
                .bot_id,
            "alma"
        );
        assert!(matches!(
            manager
                .resolve_target_bot(&enabled, Some(BackendId::Dsh), "")
                .await,
            Err(BackendError::NotInstalled)
        ));
    }

    #[tokio::test]
    async fn auto_selection_skips_disabled_recent_and_default_targets() {
        let first = BackendId::parse("first").unwrap();
        let second = BackendId::parse("second").unwrap();
        let manager = manager(vec![
            MockBackend::new(first, BackendDetection::Ready { bots_count: 1 }, &["one"]),
            MockBackend::new(second, BackendDetection::Ready { bots_count: 1 }, &["two"]),
        ]);
        manager.mark_active(first);
        let target = manager
            .resolve_target_bot(&[second], Some(first), "one")
            .await
            .unwrap();
        assert_eq!(target.backend, second);
        assert_eq!(target.bot.bot_id, "two");
        assert_eq!(
            manager.resolve_target_bot(&[], None, "").await,
            Err(BackendError::NotReady)
        );
    }

    #[tokio::test]
    async fn subscribe_all_forwards_events_and_shutdown_closes_stream() {
        let alma = MockBackend::new(
            BackendId::Alma,
            BackendDetection::Ready { bots_count: 1 },
            &["helper"],
        );
        let manager = manager(vec![alma]);
        let stream = manager.subscribe_all().await.unwrap();
        assert!(matches!(
            stream.recv().await,
            Ok(BotEvent::StatusChanged {
                backend: BackendId::Alma,
                ..
            })
        ));
        manager.shutdown_all();
        assert!(stream.recv().await.is_err());
    }

    #[tokio::test]
    async fn subscribe_routes_by_registered_backend_id() {
        let backend = MockBackend::new(
            BackendId::Alma,
            BackendDetection::Ready { bots_count: 1 },
            &["helper"],
        );
        let manager = manager(vec![backend]);
        let stream = manager.subscribe(BackendId::Alma).await.unwrap();
        assert!(matches!(
            stream.recv().await,
            Ok(BotEvent::StatusChanged {
                backend: BackendId::Alma,
                ..
            })
        ));
        manager.shutdown_backend(BackendId::Alma).unwrap();
        assert!(stream.recv().await.is_err());
    }
}

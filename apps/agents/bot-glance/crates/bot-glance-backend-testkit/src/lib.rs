use bot_glance_backend_api::{
    ActionResponse, Attachment, BackendAdapter, BackendCapabilities, BackendDetection,
    BackendError, BackendId, BackendPort, BotClient, BotEvent, BotEventStream, BotProfile,
    BotRunState, HistoryPage, PluginInstaller, PluginState,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub async fn assert_backend_conformance(backend: Arc<dyn BackendPort>, expected: BackendId) {
    assert_eq!(backend.id(), expected);
    assert_eq!(BackendId::parse(expected.as_str()), Some(expected));
    let schema = backend.config_schema();
    assert!(schema.fields.iter().all(|field| field.key != "enabled"));
    let required = schema
        .fields
        .iter()
        .any(|field| field.required && field.default.is_none());
    let defaults = schema.validate(&toml::Table::new());
    if required {
        assert!(matches!(defaults, Err(BackendError::InvalidInput(_))));
    } else {
        let values = defaults.expect("schema defaults");
        assert_eq!(schema.validate(&values).unwrap(), values);
        assert!(schema
            .fields
            .iter()
            .all(|field| field.default.is_none() || values.contains_key(&field.key)));
    }
    assert!(!backend.display_name().trim().is_empty());

    let bots = backend.list_bots().await.expect("list bots");
    assert!(!bots.is_empty(), "the fixture must expose a Bot profile");
    assert!(bots.iter().all(|bot| bot.backend == expected));

    assert!(matches!(
        backend.send_message("", "", &[]).await,
        Err(BackendError::InvalidInput(_))
    ));

    let capabilities = backend.capabilities();
    assert_eq!(
        bots.iter()
            .any(|bot| backend.is_workspace_target(&bot.bot_id)),
        capabilities.workspace_mode
    );
    if !capabilities.approvals {
        assert!(matches!(
            backend
                .respond_action("action", ActionResponse::Approve)
                .await,
            Err(BackendError::Unavailable(_))
        ));
    }
    if !capabilities.questions {
        assert!(matches!(
            backend
                .respond_action("action", ActionResponse::Text("answer".to_string()))
                .await,
            Err(BackendError::Unavailable(_))
        ));
    }

    let stream: BotEventStream = backend.subscribe().await.expect("subscribe");
    backend.shutdown();
    backend.shutdown();
    assert!(tokio::time::timeout(Duration::from_secs(1), stream.recv())
        .await
        .expect("shutdown should close the event stream")
        .is_err());
    let restarted = backend
        .subscribe()
        .await
        .expect("resubscribe after shutdown");
    backend.shutdown();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), restarted.recv())
            .await
            .expect("shutdown after restart")
            .is_err()
    );
}

pub struct MockBackend {
    id: BackendId,
    detection: BackendDetection,
    bots: Vec<BotProfile>,
    plugin: Mutex<PluginState>,
    pub sent: Mutex<Vec<(String, String)>>,
    event_senders: Mutex<Vec<async_channel::Sender<BotEvent>>>,
}

impl MockBackend {
    pub fn publish_working(&self) -> bool {
        let event = BotEvent::StatusChanged {
            backend: self.id,
            bot_id: self.bots[0].bot_id.clone(),
            state: BotRunState::Working,
            summary: "working".into(),
            title: None,
            task: None,
            progress: None,
        };
        let mut senders = self.event_senders.lock().unwrap();
        senders.retain(|sender| sender.try_send(event.clone()).is_ok());
        !senders.is_empty()
    }

    pub fn new(id: BackendId, detection: BackendDetection, names: &[&str]) -> Arc<Self> {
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
            sent: Mutex::default(),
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
            workspace_mode: self.bots.iter().any(|bot| bot.bot_id == "workspace"),
            ..BackendCapabilities::default()
        }
    }
    fn detect(&self) -> BackendDetection {
        self.detection.clone()
    }
    fn can_enable_without_auth(&self) -> bool {
        self.capabilities().workspace_mode
    }
    fn is_workspace_target(&self, bot_id: &str) -> bool {
        self.capabilities().workspace_mode && bot_id == "workspace"
    }
    fn shutdown(&self) {
        self.event_senders.lock().unwrap().clear();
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
            return Err(BackendError::InvalidInput("invalid_message".into()));
        }
        self.sent
            .lock()
            .unwrap()
            .push((target.to_owned(), text.to_owned()));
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
    async fn respond_action(&self, _id: &str, _answer: ActionResponse) -> Result<(), BackendError> {
        Err(BackendError::Unavailable("actions_disabled".into()))
    }
    async fn cancel_run(&self, _run: &str) -> Result<(), BackendError> {
        Ok(())
    }
    async fn subscribe(&self) -> Result<BotEventStream, BackendError> {
        let (sender, receiver) = async_channel::unbounded();
        self.event_senders.lock().unwrap().push(sender);
        Ok(receiver)
    }
}

pub mod http;
pub mod manager;

pub use bot_glance_backend_api::{
    normalize_loopback_http_base_url, ActionResponse, Attachment, BackendAdapter,
    BackendCapabilities, BackendConfigConstraint, BackendConfigField, BackendConfigSchema,
    BackendConfigValueType, BackendDetection, BackendError, BackendFuture, BackendId, BackendName,
    BackendPort, BackendRegistration, BotClient, BotEvent, BotEventStream, BotProfile, BotRunState,
    HistoryMessage, HistoryPage, MessageRole, PendingAction, PetAction, PluginInstaller,
    PluginState, StreamKind,
};

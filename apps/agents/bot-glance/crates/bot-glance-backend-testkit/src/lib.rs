use bot_glance_backend_api::{
    ActionResponse, BackendError, BackendId, BackendPort, BotEventStream,
};
use std::sync::Arc;
use std::time::Duration;

pub async fn assert_backend_conformance(backend: Arc<dyn BackendPort>, expected: BackendId) {
    assert_eq!(backend.id(), expected);
    assert!(!backend.display_name().trim().is_empty());

    let bots = backend.list_bots().await.expect("list bots");
    assert!(!bots.is_empty(), "the fixture must expose a Bot profile");
    assert!(bots.iter().all(|bot| bot.backend == expected));

    assert!(matches!(
        backend.send_message("", "", &[]).await,
        Err(BackendError::InvalidInput(_))
    ));

    let capabilities = backend.capabilities();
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
}

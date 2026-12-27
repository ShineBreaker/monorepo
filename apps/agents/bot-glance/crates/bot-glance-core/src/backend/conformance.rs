use super::manager::BackendManager;
use super::{ActionResponse, BackendError, BackendId, BackendPort};
use std::sync::Arc;
use std::time::Duration;

pub(crate) async fn assert_backend_conformance(backend: Arc<dyn BackendPort>, expected: BackendId) {
    assert_eq!(backend.id(), expected);
    assert!(!backend.display_name().trim().is_empty());

    let manager =
        BackendManager::new(vec![Arc::clone(&backend)]).expect("a unique adapter should register");
    assert_eq!(manager.backends(), vec![expected]);
    assert_eq!(
        manager.display_name(&expected).unwrap(),
        backend.display_name()
    );
    assert!(matches!(
        BackendManager::new(vec![Arc::clone(&backend), Arc::clone(&backend)]),
        Err(BackendError::InvalidInput(_))
    ));

    let bots = manager.list_bots(expected).await.expect("list bots");
    assert!(!bots.is_empty(), "the fixture must expose a Bot profile");
    assert!(bots.iter().all(|bot| bot.backend == expected));

    assert!(matches!(
        manager.send_message(expected, "", "", &[]).await,
        Err(BackendError::InvalidInput(_))
    ));

    let capabilities = manager.capabilities(expected);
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

    let stream = backend.subscribe().await.expect("subscribe");
    manager
        .shutdown_backend(expected)
        .expect("registered backend should shut down");
    manager.shutdown_all();
    assert!(tokio::time::timeout(Duration::from_secs(1), stream.recv())
        .await
        .expect("shutdown should close the event stream")
        .is_err());
    drop(manager);
    drop(backend);
}

//! 桌面目标路由契约；后端专属窗口协议由独立 launcher 实现。

pub(super) mod alma;
pub(super) mod dsh;

use bot_glance_core::backend::{BackendId, BotProfile};
use bot_glance_core::i18n;
use std::sync::Arc;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackendWindowTarget {
    pub backend: BackendId,
    pub bot_id: Option<String>,
    pub conversation_id: Option<String>,
}

impl BackendWindowTarget {
    pub fn main(backend: BackendId) -> Self {
        Self {
            backend,
            bot_id: None,
            conversation_id: None,
        }
    }

    pub fn bot(
        backend: BackendId,
        bot_id: impl Into<String>,
        conversation_id: Option<String>,
    ) -> Self {
        Self {
            backend,
            bot_id: Some(bot_id.into()),
            conversation_id,
        }
    }

    pub fn conversation(backend: BackendId, conversation_id: impl Into<String>) -> Self {
        Self {
            backend,
            bot_id: None,
            conversation_id: Some(conversation_id.into()),
        }
    }
}

pub trait BackendWindowLauncher: Send + Sync {
    fn backend(&self) -> BackendId;
    fn is_available(&self) -> bool;
    fn event_conversation(&self, _event_id: &str, profile: Option<&BotProfile>) -> Option<String> {
        profile.and_then(|bot| bot.dm_thread_id.clone())
    }
    fn open(&self, target: &BackendWindowTarget) -> Result<(), String>;
}

#[derive(Clone, Default)]
pub struct BackendWindowRouter {
    launchers: Vec<Arc<dyn BackendWindowLauncher>>,
}

impl BackendWindowRouter {
    pub fn register(&mut self, launcher: Arc<dyn BackendWindowLauncher>) -> Result<(), String> {
        if self.launcher(launcher.backend()).is_some() {
            return Err(format!(
                "a window launcher is already registered for {}",
                launcher.backend()
            ));
        }
        self.launchers.push(launcher);
        Ok(())
    }

    fn launcher(&self, backend: BackendId) -> Option<&dyn BackendWindowLauncher> {
        self.launchers
            .iter()
            .find(|launcher| launcher.backend() == backend)
            .map(Arc::as_ref)
    }

    pub fn event_conversation(
        &self,
        backend: BackendId,
        event_id: &str,
        profile: Option<&BotProfile>,
    ) -> Option<String> {
        let event_id = event_id.trim();
        if event_id.is_empty() {
            return None;
        }
        self.launcher(backend)?
            .event_conversation(event_id, profile)
            .filter(|id| !id.trim().is_empty())
    }

    pub fn is_available(&self, backend: BackendId) -> bool {
        self.launcher(backend)
            .is_some_and(BackendWindowLauncher::is_available)
    }

    pub fn open(&self, target: &BackendWindowTarget) -> Result<(), String> {
        let launcher = self
            .launcher(target.backend)
            .filter(|launcher| launcher.is_available())
            .ok_or_else(|| {
                i18n::t_args(
                    "core.backend_window.unavailable",
                    &[("backend", target.backend.as_str())],
                )
            })?;
        launcher.open(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MockLauncher {
        id: BackendId,
        available: bool,
        opened: Arc<Mutex<Vec<BackendWindowTarget>>>,
    }

    impl BackendWindowLauncher for MockLauncher {
        fn backend(&self) -> BackendId {
            self.id
        }
        fn is_available(&self) -> bool {
            self.available
        }
        fn open(&self, target: &BackendWindowTarget) -> Result<(), String> {
            self.opened.lock().unwrap().push(target.clone());
            Ok(())
        }
    }

    #[test]
    fn missing_and_disabled_launchers_never_open_a_different_backend() {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let mut router = BackendWindowRouter::default();
        for (name, available) in [("active", true), ("disabled", false)] {
            router
                .register(Arc::new(MockLauncher {
                    id: BackendId::parse(name).unwrap(),
                    available,
                    opened: opened.clone(),
                }))
                .unwrap();
        }
        for name in ["missing", "disabled"] {
            let id = BackendId::parse(name).unwrap();
            assert!(!router.is_available(id));
            assert!(router.open(&BackendWindowTarget::main(id)).is_err());
        }
        assert!(opened.lock().unwrap().is_empty());
    }

    #[test]
    fn router_dispatches_generic_targets_and_rejects_ambiguous_registration() {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let launcher: Arc<dyn BackendWindowLauncher> = Arc::new(MockLauncher {
            id: BackendId::parse("test").unwrap(),
            available: true,
            opened: opened.clone(),
        });
        let mut router = BackendWindowRouter::default();
        router.register(launcher.clone()).unwrap();
        assert!(router.is_available(launcher.backend()));
        let target =
            BackendWindowTarget::bot(launcher.backend(), "bot-1", Some("conversation-1".into()));
        router.open(&target).unwrap();
        assert_eq!(opened.lock().unwrap().as_slice(), &[target]);
        assert!(router.register(launcher).is_err());
    }
}

use super::{BackendWindowLauncher, BackendWindowTarget};
use bot_glance_core::backend::BackendId;
use bot_glance_shared::dsh_frontend;

pub struct DshWindowLauncher {
    pub frontend: String,
    pub enabled: bool,
}

impl BackendWindowLauncher for DshWindowLauncher {
    fn backend(&self) -> BackendId {
        BackendId::Dsh
    }

    fn is_available(&self) -> bool {
        self.enabled && dsh_frontend::supports(&self.frontend)
    }

    fn open(&self, target: &BackendWindowTarget) -> Result<(), String> {
        let session_id = target
            .conversation_id
            .as_deref()
            .filter(|id| !id.trim().is_empty());
        dsh_frontend::launch(&self.frontend, session_id)
    }
}

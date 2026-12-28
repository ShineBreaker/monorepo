use super::{BackendWindowLauncher, BackendWindowTarget};
use bot_glance_core::backend::BackendId;

pub struct AlmaWindowLauncher;

impl BackendWindowLauncher for AlmaWindowLauncher {
    fn backend(&self) -> BackendId {
        BackendId::Alma
    }

    fn is_available(&self) -> bool {
        true
    }

    fn open(&self, target: &BackendWindowTarget) -> Result<(), String> {
        crate::open_alma_window(target.conversation_id.as_deref())
    }
}

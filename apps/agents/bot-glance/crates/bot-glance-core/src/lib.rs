//! bot-glance 的零 GUI 核心库：配置/凭据、DSH/DS-Bot 客户端、i18n、引导逻辑与多后端契约。

pub mod auth;
pub mod backend;
pub mod config;
pub mod ds_bot;
pub mod dsh_client;
pub mod dsh_link;
pub mod i18n;
pub mod onboarding;
pub mod pet;
pub mod pet_assets;
pub mod retry;
pub mod session_tracker;
pub mod status;

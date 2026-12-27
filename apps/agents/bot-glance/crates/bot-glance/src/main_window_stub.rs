//! 关闭 `dsh-webview` feature 时的主窗口占位：不编译 WebKit6，程序仍以桌宠/徽章/托盘运行。

pub use crate::window_types::{BridgeSnapshot, PageError};

use crate::config::{Config, MainWindowConfig};
use crate::i18n::LocalizedMessage;
use std::rc::Rc;

pub struct MainWindow;

impl MainWindow {
    pub fn new(
        _application: &gtk4::Application,
        _config: &Config,
        _on_retry: impl Fn() + 'static,
    ) -> Rc<Self> {
        Rc::new(Self)
    }

    pub fn apply_config(&self, _config: &MainWindowConfig) {}

    pub fn show(&self) {
        log::info!("main window disabled: built without the dsh-webview feature");
    }

    pub fn require_onboarding(&self) {}

    pub fn open_session(&self, _session_id: &str) {
        log::info!("open_session requires the dsh-webview feature");
    }

    pub fn has_webview(&self) -> bool {
        false
    }

    pub fn is_visible(&self) -> bool {
        false
    }

    pub fn reload_after_plugin_update(&self) {}

    pub fn evaluate(&self, _script: &str) -> Result<String, PageError> {
        Err(PageError::Localized(LocalizedMessage::new(
            "mw.webview.no_webview",
        )))
    }

    pub fn describe(&self) -> String {
        "main window: disabled (dsh-webview feature off)".to_string()
    }

    pub fn on_bridge_status(&self, _status: &BridgeSnapshot) {}
}

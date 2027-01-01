//! DSH 连接状态的轻量类型；dsh-glance 只负责展示与登录交换，不承载 dsh-glance 的事件桥。

use crate::auth;
use crate::i18n::{self, Localizable, LocalizedMessage};
use std::fmt;

#[derive(Debug)]
pub enum ConnectError {
    Credentials(auth::AuthError),
    Unauthorized,
    Forbidden,
    Unreachable,
    Disconnected,
    Diagnostic(String),
}

impl Localizable for ConnectError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::Credentials(error) => error.localize(),
            Self::Unauthorized => LocalizedMessage::new("mw.connect.unauthorized"),
            Self::Forbidden => LocalizedMessage::new("mw.connect.forbidden"),
            Self::Unreachable => LocalizedMessage::new("mw.connect.unreachable"),
            Self::Disconnected => LocalizedMessage::new("mw.connect.disconnected"),
            Self::Diagnostic(detail) => {
                LocalizedMessage::new("mw.webview.dynamic").text("error", detail.clone())
            }
        }
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.localize().render(i18n::Locale::En))
    }
}

impl std::error::Error for ConnectError {}

impl From<auth::AuthError> for ConnectError {
    fn from(error: auth::AuthError) -> Self {
        Self::Credentials(error)
    }
}

/// 连接桥对外报告的状态。
#[derive(Debug)]
pub enum BridgeStatus {
    Connecting {
        attempt: usize,
    },
    /// 本次探测实际命中的地址，可能来自启动行而非配置文件。
    Connected(url::Url),
    NeedsSetup(ConnectError),
    Failed(ConnectError),
}

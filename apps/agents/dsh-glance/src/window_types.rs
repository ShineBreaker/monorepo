//! 主窗口类型：连接桥快照与 WebView 操作错误。
//!
//! 放在 `main_window` 之外，使关闭 `dsh-webview` feature 时桥状态与错误类型仍然可用。

use crate::dsh_client::BridgeStatus;
use crate::i18n::{self, Locale, Localizable, LocalizedMessage};
use gtk4::glib;

/// 连接桥某一时刻的状态，可以保存下来在主窗口创建后补送。
#[derive(Clone, PartialEq)]
pub enum BridgeSnapshot {
    /// 第 `attempt` 次重试前的等待中；0 表示初次尝试。
    Connecting {
        attempt: usize,
    },
    Connected,
    /// 缺少可用的凭据或会话：需要安装插件、重启 dsh web 或手动提供启动行。
    NeedsSetup(LocalizedMessage),
    /// 5 次重试都失败后的原因，原样展示给用户。
    Failed(LocalizedMessage),
}

impl std::fmt::Debug for BridgeSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connecting { attempt } => {
                write!(formatter, "Connecting {{ attempt: {attempt} }}")
            }
            Self::Connected => formatter.write_str("Connected"),
            Self::NeedsSetup(message) => {
                write!(
                    formatter,
                    "NeedsSetup({:?})",
                    message.render(i18n::active())
                )
            }
            Self::Failed(message) => {
                write!(formatter, "Failed({:?})", message.render(i18n::active()))
            }
        }
    }
}

impl From<&BridgeStatus> for BridgeSnapshot {
    fn from(status: &BridgeStatus) -> Self {
        match status {
            BridgeStatus::Connecting { attempt } => Self::Connecting { attempt: *attempt },
            BridgeStatus::Connected(_) => Self::Connected,
            BridgeStatus::NeedsSetup(error) => Self::NeedsSetup(error.localize()),
            BridgeStatus::Failed(error) => Self::Failed(error.localize()),
        }
    }
}

/// WebView 操作失败：可本地化的原因，或直接来自 WebKit/GLib 的错误。
#[derive(Debug)]
pub enum PageError {
    Localized(LocalizedMessage),
    Glib(glib::Error),
}

impl Localizable for PageError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::Localized(message) => message.clone(),
            Self::Glib(error) => {
                LocalizedMessage::new("mw.webview.dynamic").text("error", error.to_string())
            }
        }
    }
}

impl PageError {
    /// 按 `locale` 渲染展示文本。
    pub fn render(&self, locale: Locale) -> String {
        self.localize().render(locale)
    }
}

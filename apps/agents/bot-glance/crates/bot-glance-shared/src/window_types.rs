//! 连接桥快照类型。
//!
//! 供 bot-glance 守护进程的桥状态展示与文件监视使用。

use crate::dsh_client::BridgeStatus;
use crate::i18n::{self, Localizable, LocalizedMessage};

/// 连接桥某一时刻的状态。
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
            BridgeStatus::Connected => Self::Connected,
            BridgeStatus::NeedsSetup(error) => Self::NeedsSetup(error.localize()),
            BridgeStatus::Failed(error) => Self::Failed(error.localize()),
        }
    }
}

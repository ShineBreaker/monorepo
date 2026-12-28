//! 驱动服务与桌面本体之间的窄接口。
//!
//! 服务端跑在独立线程的 Tokio 运行时里，所有真的碰 GTK 的动作都经 [`DriverHost`] 交回
//! 应用层执行（见 `driver/gtk.rs`）；服务端测试用假宿主记录效果，不需要显示服务器。

use crate::driver::protocol::{ProtocolError, WorkStatusRequest};

/// 一只桌宠此刻的可见事实。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PetFacts {
    pub id: String,
    pub sleeping: bool,
    /// 角色本体左上角在屏幕上的位置（逻辑像素）。
    pub position: (f64, f64),
    pub animation: Option<String>,
    /// 当前说话气泡（whisper）。
    pub bubble_text: Option<String>,
    pub bubble_image: Option<String>,
    /// 当前工作气泡文字（正在轮换/被外部写入的工作台词）。
    pub work_bubble: Option<String>,
}

/// 桌面本体此刻的事实，用于 `state` 快照。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriverFacts {
    /// `pet` / `badge` / `none`。
    pub companion: String,
    pub pets: Vec<PetFacts>,
    /// 桌宠此刻真实的工作档位（`None` 表示没在干活）。
    pub work_state: Option<String>,
}

/// 需要落到 GTK 的动作。
#[derive(Clone, Debug, PartialEq)]
pub enum DriverEffect {
    Say {
        text: String,
        image: Option<String>,
        duration_ms: Option<u64>,
        anim: bool,
    },
    Notify {
        title: String,
        text: String,
        level: String,
    },
    Express {
        reaction: String,
    },
    PlayAnim {
        name: String,
        once: bool,
    },
    Sleep,
    Wake,
    SetPosition {
        x: f64,
        y: f64,
    },
    Throw {
        vx: f64,
        vy: f64,
    },
    WorkStatus(WorkStatusRequest),
}

/// 动作执行后的回执，服务端据此组装响应。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectOutcome {
    /// 实际被驱动的桌宠 id。
    pub pet: Option<String>,
    /// 气泡里实际带上的表情包名。
    pub image: Option<String>,
    /// 动作后的睡眠状态。
    pub sleeping: Option<bool>,
    /// 落地后的实际坐标（已按屏幕范围钳制）。
    pub position: Option<(f64, f64)>,
    /// 实际播放的动画名。
    pub animation: Option<String>,
}

impl EffectOutcome {
    pub fn pet(id: impl Into<String>) -> Self {
        Self {
            pet: Some(id.into()),
            ..Self::default()
        }
    }
}

/// 应用层提供的桌面侧宿主。
pub trait DriverHost: Send + Sync {
    /// 在主线程上执行一个动作；无桌宠时返回 [`crate::driver::protocol::ErrorCode::NoPet`]。
    fn apply(&self, effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError>;

    /// 读取当前的桌面事实（睡眠、位置、气泡、动画）。
    fn facts(&self) -> DriverFacts;
}

/// 没有桌面时的宿主：所有动作都报“没有可驱动的桌宠”，事实为空。
#[derive(Debug, Default)]
pub struct NoHost;

impl DriverHost for NoHost {
    fn apply(&self, _effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError> {
        Err(ProtocolError::new(
            crate::driver::protocol::ErrorCode::NoPet,
            "no desktop companion is running",
        ))
    }

    fn facts(&self) -> DriverFacts {
        DriverFacts {
            companion: "none".to_owned(),
            pets: Vec::new(),
            work_state: None,
        }
    }
}

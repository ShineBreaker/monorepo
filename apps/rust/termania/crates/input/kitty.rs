//! Kitty 键盘协议后端（计划 §3.8 kitty.rs，M3 实现）。
//! 依赖 crossterm KeyboardEnhancementFlags（REVIEW P1-4：同步 read()，不用 event-stream）。

use std::io;

use super::{InputBackend, KeyEdge};

/// 推送增强 flag 并探测是否生效；失败返回 Err（上层降级普通模式）。
pub fn probe_and_enable() -> io::Result<()> {
    todo!("M3: PushKeyboardEnhancementFlags + CPR 往返探测")
}

pub struct KittyBackend;

impl InputBackend for KittyBackend {
    fn next_event(&mut self) -> io::Result<(std::time::Instant, u8, KeyEdge)> {
        todo!("M3: crossterm::event::read + Press/Release/Repeat 处理")
    }

    fn name(&self) -> &'static str {
        "kitty"
    }
}

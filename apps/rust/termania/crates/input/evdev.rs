//! evdev 低延迟输入后端（计划 §3.8 evdev.rs，M5 实现，feature-gated）。
//! EVIOCGRAB 独占 + 内核时间戳；注意 CLOCK_REALTIME → Instant 换算（REVIEW P1-3）。

#![cfg(feature = "evdev")]

use std::io;

use super::{InputBackend, KeyEdge};

/// 枚举 /dev/input/event* 并按键位匹配键盘；失败返回带 udev 指引的错误。
pub fn open_keyboard() -> io::Result<EvdevBackend> {
    todo!("M5: 枚举 + EVIOCGRAB")
}

pub struct EvdevBackend;

impl InputBackend for EvdevBackend {
    fn next_event(&mut self) -> io::Result<(std::time::Instant, u8, KeyEdge)> {
        todo!("M5: 内核时间戳 → Instant")
    }

    fn name(&self) -> &'static str {
        "evdev"
    }
}

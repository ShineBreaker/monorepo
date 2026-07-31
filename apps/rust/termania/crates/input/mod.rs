//! 输入（计划 §2.3 / §3.8）：`InputEvent` 是判定管线唯一输入（autoplay/回放/真人共用）。

pub mod evdev;
pub mod kitty;

use std::time::Instant;

/// 按键边沿。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEdge {
    Down,
    Up,
}

/// 输入事件：已换算为歌曲时间（尚未加 audio_offset；offset 在 Judge 侧加，便于回放）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputEvent {
    pub song_time_ms: f64,
    pub lane: u8,
    pub kind: KeyEdge,
}

impl InputEvent {
    pub fn new(song_time_ms: f64, lane: u8, kind: KeyEdge) -> Self {
        Self {
            song_time_ms,
            lane,
            kind,
        }
    }
}

/// 输入后端抽象：输入线程循环 + 墙钟戳。
pub trait InputBackend {
    /// 阻塞读取下一个原始事件（含墙钟戳）。
    fn next_event(&mut self) -> std::io::Result<(Instant, u8, KeyEdge)>;
    /// 后端名（日志/诊断用）。
    fn name(&self) -> &'static str;
}

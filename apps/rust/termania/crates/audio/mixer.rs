//! 32-voice 混音池（计划 §3.7 mixer.rs）：回调内 copy + 加法 + 饱和。
//! voice 槽只由音频回调线程读写；游戏线程只发 `Trigger`（REVIEW P1-8）。

use std::sync::Arc;

/// 单个 voice 槽：预分配样本引用 + 播放位置。
#[derive(Debug, Clone)]
pub struct Voice {
    pub buf: Arc<[f32]>,
    pub pos: usize,
    pub active: bool,
}

/// 混音器：预分配 32 voice；回调线程独占。
#[derive(Debug)]
pub struct Mixer {
    voices: Vec<Voice>,
}

impl Mixer {
    pub fn new() -> Self {
        Self { voices: Vec::new() }
    }

    /// 混音一帧块：`out` 为交错立体声目标缓冲（长度 = frames * 2）。
    pub fn mix(&mut self, _out: &mut [f32], _frames: usize) {
        todo!("M4: voice 加法混音 + 饱和")
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

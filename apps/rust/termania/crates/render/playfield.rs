//! 游玩区 Widget（计划 §3.9 playfield.rs，M2 实现）：
//! 半块字符（`▀`）垂直分辨率 ×2；每轨固定 3 字符宽；ScrollMap 定位。

/// 判定线到顶的滚动行程常量 K（计划 §3.2 第 2 条，M2 目视校准后写入）。
pub const SCROLL_K: f64 = 1.0; // TODO(M2): 与 osu 客户端对照校准

#[derive(Debug)]
pub struct Playfield;

impl Playfield {
    pub fn new() -> Self {
        Self
    }
}

impl Default for Playfield {
    fn default() -> Self {
        Self::new()
    }
}

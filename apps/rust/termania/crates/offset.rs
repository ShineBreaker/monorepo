//! 判定/视觉偏移配置（音画同步语义的统一 owner，见 AGENTS.md §4.5）。
//!
//! - `audio_ms`：玩家个人判定微调（calibrate 校准值 / 游戏内 `-`/`=` 实时调整）。
//! - `visual_offset_ms`：音画同步——同时作用于 note 视觉位置与判定窗口
//!   （按视觉打谱时二者抵消，命中精度由 audio 控制）。
//! - 判定总偏移 `judge_offset()` 由两者合成，下沉到 `Judge` 内部闭合
//!   （`handle_event`/`miss_scan` 不再逐次传参）。

/// 偏移配置：唯一数据源在主循环，Judge 通过 `set_judge_offset` 接收合成值。
#[derive(Debug, Clone, Copy)]
pub struct Offset {
    audio_ms: f64,
    visual_offset_ms: f64,
}

impl Offset {
    pub fn new(audio_ms: f64, visual_offset_ms: f64) -> Self {
        Self {
            audio_ms,
            visual_offset_ms,
        }
    }

    /// 判定总偏移（喂给 Judge 的合成值）。
    pub fn judge_offset(&self) -> f64 {
        self.audio_ms + self.visual_offset_ms
    }

    /// 音画同步偏移（渲染侧：`visual_pos = song_pos + visual_offset_ms`）。
    pub fn visual_offset_ms(&self) -> f64 {
        self.visual_offset_ms
    }

    /// 玩家判定微调值（HUD 显示）。
    pub fn audio_ms(&self) -> f64 {
        self.audio_ms
    }

    /// 游戏内实时微调 audio 部分（clamp ±200ms，负值合法）。
    /// 返回是否发生变化（无变化时调用方无需同步 Judge）。
    pub fn adjust_audio(&mut self, delta: f64) -> bool {
        let new = (self.audio_ms + delta).clamp(-200.0, 200.0);
        if (new - self.audio_ms).abs() > 0.001 {
            self.audio_ms = new;
            true
        } else {
            false
        }
    }
}

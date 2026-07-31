//! 铺面数据模型（计划 §3.1）。

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Chart {
    pub meta: ChartMeta,
    /// 列数（CircleSize 四舍五入，1..=9，常用 4/7）
    pub key_count: u8,
    pub od: f32,
    pub hp: f32,
    /// 基础 SV（SliderMultiplier，缺省 1.4），滚动计算必需
    pub slider_multiplier: f64,
    /// 按 time asc；同 time 按 lane
    pub notes: Vec<Note>,
    pub timing: Vec<TimingPoint>,
    /// 相对 .osu 目录解析后的音频绝对路径
    pub audio_path: PathBuf,
    /// 铺面目录（hitsound 查找根）
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct ChartMeta {
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub version: String,
    pub audio_filename: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoteKind {
    Tap,
    Hold { end_time: f64 },
}

#[derive(Debug, Clone)]
pub struct Note {
    /// 0..key_count
    pub lane: u8,
    /// ms
    pub time: f64,
    pub kind: NoteKind,
    /// 最小 hitsound 引用（样本集合 + 自定义文件名，可空）
    pub hitsound: HitSoundRef,
}

/// 最小可用 hitsound 引用（计划 0.3 Non-Goals：不做完整继承链）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HitSoundRef {
    /// 显式自定义样本文件名（`hitSample` 字段，可空）
    pub custom_sample: Option<String>,
    /// 采样集编号（normalSet/additionSet 的最小表示）
    pub sample_set: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct TimingPoint {
    /// ms
    pub time: f64,
    /// 红线 >0；绿线 <0
    pub beat_length: f64,
    /// true=红线(BPM)，false=绿线(SV)
    pub uninherited: bool,
    pub meter: u8,
}

impl TimingPoint {
    /// 红线：BPM = 60000 / beatLength；绿线：sv_mult = -100 / beatLength
    pub fn bpm(&self) -> f64 {
        debug_assert!(self.uninherited);
        60000.0 / self.beat_length
    }
    pub fn sv_mult(&self) -> f64 {
        debug_assert!(!self.uninherited);
        -100.0 / self.beat_length
    }
}

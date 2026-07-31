//! 判定（计划 §3.3–3.5）：窗口、ACC、简化 ScoreV2、血条。
//! 架构铁律：autoplay/回放/真人只产生 `InputEvent`，禁止直接调用 Judge 内部方法。

pub mod score;
pub mod windows;

use std::collections::VecDeque;

use crate::chart::model::Note;

use self::windows::{Judgement, JudgementWindows};

/// 音符判定状态机：Pending（等头判）→ Holding（LN 等尾）。
#[derive(Debug)]
pub enum NoteState {
    Pending {
        note: Note,
    },
    Holding {
        note: Note,
        head_judgement: Judgement,
    },
}

/// 判定引擎：每列按时间排序的活动队列。
#[derive(Debug)]
pub struct Judge {
    lanes: Vec<VecDeque<NoteState>>,
    windows: JudgementWindows,
    score: score::ScoreState,
}

impl Judge {
    /// 按 key_count 建列；OD 决定窗口（可被配置覆盖）。
    pub fn new(key_count: u8, od: f32, windows_override: Option<windows::WindowsOverride>) -> Self {
        let _ = (key_count, od, windows_override);
        todo!("M3: 判定引擎初始化")
    }

    /// 喂入一首铺面（加载期调用；按 time asc）。
    pub fn load_chart(&mut self, _notes: &[Note]) {
        todo!("M3: 装载音符队列")
    }

    /// 处理一个输入事件（offset 已在调用方加好：`event.song_time_ms + audio_offset`）。
    pub fn handle_event(&mut self, _event: crate::input::InputEvent, _audio_offset_ms: f64) {
        todo!("M3: Down 找最早候选 / Up 尾判 / 空击")
    }

    /// 超时扫描：`now > note.time + W_miss` 未命中 → Miss 并出队。
    pub fn miss_scan(&mut self, _now_ms: f64) {
        todo!("M3: 超时 Miss")
    }

    pub fn score(&self) -> &score::ScoreState {
        &self.score
    }
}

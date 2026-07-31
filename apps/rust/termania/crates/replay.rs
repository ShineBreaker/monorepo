//! 回放（计划 §2.3 replay.rs，M3 接口就位 / M6 落盘 .tmr）。
//! 录制/回放 `InputEvent` 流；文件存「原始 song_time」，offset 在 Judge 侧加（§9 第 4 条）。

use std::path::PathBuf;

use anyhow::Result;

use crate::input::InputEvent;

/// 录制器（M3 接口）：收集进入判定管线的全部事件（真人 + autoplay）。
/// M6 序列化为 `.tmr`（bincode/jsonlines）供回放调试。
#[derive(Debug, Default)]
pub struct Recorder {
    events: Vec<InputEvent>,
}

impl Recorder {
    pub fn new() -> Self {
        Self { events: Vec::new() }
    }

    /// 记录一个进入 Judge 的事件（在合并排序之后调用，保证时序与判定一致）。
    pub fn record(&mut self, ev: InputEvent) {
        self.events.push(ev);
    }

    /// 已记录事件数（诊断用）。
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// M6：落盘 .tmr（JSON lines，便于 diff 调试）。
    pub fn save(&self, _path: &std::path::Path) -> Result<()> {
        todo!("M6: .tmr 序列化落盘")
    }
}

/// 回放 .tmr 文件（M6 实现）。
pub fn run(file: PathBuf) -> Result<()> {
    let _ = file;
    todo!("M6: .tmr 回放（bincode/jsonlines 反序列化 → 同一判定管线）")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_collects_events() {
        let mut r = Recorder::new();
        assert!(r.is_empty());
        r.record(InputEvent::new(1000.0, 0, crate::input::KeyEdge::Down));
        r.record(InputEvent::new(1001.0, 0, crate::input::KeyEdge::Up));
        assert_eq!(r.len(), 2);
    }
}

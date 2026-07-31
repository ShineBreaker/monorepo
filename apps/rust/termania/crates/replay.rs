//! 回放（计划 §2.3 replay.rs，M3 接口就位 / M6 落盘 .tmr）。
//! 录制/回放 `InputEvent` 流；文件存「原始 song_time」，offset 在 Judge 侧加（§9 第 4 条）。

use std::path::PathBuf;

use anyhow::Result;

/// 回放 .tmr 文件（M6 实现）。
pub fn run(file: PathBuf) -> Result<()> {
    let _ = file;
    todo!("M6: .tmr 回放（bincode/jsonlines 反序列化 → 同一判定管线）")
}

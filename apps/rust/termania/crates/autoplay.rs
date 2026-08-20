//! autoplay（计划 §3.6）：铺面 → `InputEvent` 流。
//!
//! 架构（REVIEW P0-1）：autoplay 事件由主线程到点生成，与 ringbuf drain 出的
//! 真人事件**合并排序后进同一 Judge 管线**——不物理上共用 SPSC ringbuf
//! （ringbuf 0.4 为单生产者），但字节级共用同一 `InputEvent` 结构与判定路径。
//!
//! ```text
//! Tap  → Down@note.time , Up@note.time + 1ms
//! Hold → Down@note.time , Up@end_time
//! ```

use crate::chart::model::{Chart, NoteKind};
use crate::input::{InputEvent, KeyEdge};

/// 生成全部 autoplay 事件（已按时间稳定排序；同 time 按 lane）。
pub fn plan_events(chart: &Chart) -> Vec<InputEvent> {
    let mut events = Vec::with_capacity(chart.notes.len() * 2);
    for note in &chart.notes {
        match note.kind {
            NoteKind::Tap => {
                events.push(InputEvent::new(note.time, note.lane, KeyEdge::Down));
                events.push(InputEvent::new(note.time + 1.0, note.lane, KeyEdge::Up));
            }
            NoteKind::Hold { end_time } => {
                events.push(InputEvent::new(note.time, note.lane, KeyEdge::Down));
                events.push(InputEvent::new(end_time, note.lane, KeyEdge::Up));
            }
        }
    }
    // 稳定排序：同 song_time 按 lane 升序，保证确定性（计划 §3.4 第 4 条）
    events.sort_by(|a, b| {
        a.song_time_ms
            .partial_cmp(&b.song_time_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.lane.cmp(&b.lane))
    });
    events
}

/// 到点注入：主线程每帧调用，返回 `song_pos + judge_offset >= event.time` 的到期事件。
/// `judge_offset_ms` 为判定总偏移（audio + visual 合成），注入条件等价于
/// 「判定偏移目标为 0」：注入的 event 时间戳在主循环再预减同一偏移，
/// Judge 内部加回后恰为音符时刻（一减一加对称，改动须成对）。
pub fn due<'a>(
    events: &'a [InputEvent],
    cursor: &mut usize,
    song_pos_ms: f64,
    judge_offset_ms: f64,
) -> &'a [InputEvent] {
    let start = *cursor;
    while *cursor < events.len() && song_pos_ms + judge_offset_ms >= events[*cursor].song_time_ms {
        *cursor += 1;
    }
    &events[start..*cursor]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::model::{ChartMeta, HitSoundRef, Note, TimingPoint};
    use std::path::PathBuf;

    fn mini_chart() -> Chart {
        Chart {
            meta: ChartMeta::default(),
            key_count: 4,
            od: 8.0,
            hp: 5.0,
            slider_multiplier: 1.4,
            notes: vec![
                Note {
                    lane: 0,
                    time: 1000.0,
                    kind: NoteKind::Tap,
                    hitsound: HitSoundRef::default(),
                },
                Note {
                    lane: 2,
                    time: 2000.0,
                    kind: NoteKind::Hold { end_time: 2500.0 },
                    hitsound: HitSoundRef::default(),
                },
            ],
            timing: vec![TimingPoint {
                time: 0.0,
                beat_length: 500.0,
                uninherited: true,
            }],
            audio_path: PathBuf::new(),
            dir: PathBuf::new(),
        }
    }

    #[test]
    fn tap_down_up_plan() {
        let chart = mini_chart();
        let ev = plan_events(&chart);
        assert_eq!(ev.len(), 4);
        // 排序后：t=1000 lane0 Down / t=1001 lane0 Up / t=2000 lane2 Down / t=2500 lane2 Up
        assert_eq!(ev[0], InputEvent::new(1000.0, 0, KeyEdge::Down));
        assert_eq!(ev[1], InputEvent::new(1001.0, 0, KeyEdge::Up));
        assert_eq!(ev[2], InputEvent::new(2000.0, 2, KeyEdge::Down));
        assert_eq!(ev[3], InputEvent::new(2500.0, 2, KeyEdge::Up));
    }

    #[test]
    fn due_injection_window() {
        let chart = mini_chart();
        let ev = plan_events(&chart);
        let mut cursor = 0;
        // song_pos=999.9 无到期
        assert!(due(&ev, &mut cursor, 999.9, 0.0).is_empty());
        // song_pos=1000.0 → 第一个 Down 到期
        let d = due(&ev, &mut cursor, 1000.0, 0.0);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0], InputEvent::new(1000.0, 0, KeyEdge::Down));
        // audio_offset=-1：等价于 event 时间延后 1ms（判定时 song_pos+offset=event.time）
        let d2 = due(&ev, &mut cursor, 2500.0, 0.0);
        assert_eq!(d2.len(), 3); // Up@1001 + Down@2000 + Up@2500（2500 恰到期）
        assert_eq!(d2[2], InputEvent::new(2500.0, 2, KeyEdge::Up));
    }
}

//! 判定（计划 §3.3–3.5）：窗口、ACC、简化 ScoreV2、血条。
//! 架构铁律：autoplay/回放/真人只产生 `InputEvent`，禁止直接调用 Judge 内部方法。

pub mod score;
pub mod windows;

use std::collections::VecDeque;

use crate::chart::model::Note;
use crate::input::{InputEvent, KeyEdge};

use self::windows::{Judgement, JudgementWindows, WindowsOverride};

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

/// 一次判定事件（供 HUD 判定字与 hitsound 触发）。
#[derive(Debug, Clone, PartialEq)]
pub enum JudgeEvent {
    /// 命中音符（Tap 头判或 LN 尾判）
    Hit {
        judgement: Judgement,
        lane: u8,
        /// LN 尾判 = true
        is_tail: bool,
        /// true = LN 音符（头判 is_tail=false / 尾判 is_tail=true）；false = Tap
        is_hold: bool,
        /// 音符的 hitsound 引用（主循环用它查样本表触发声音）
        hitsound: crate::chart::model::HitSoundRef,
    },
    /// 超时 Miss（音符未命中被扫掉）
    MissNote {
        lane: u8,
        is_tail: bool,
    },
    /// 空击（无候选音符；不破连击、不扣血）
    GhostTap {
        lane: u8,
    },
}

/// 判定引擎：每列按时间排序的活动队列。
#[derive(Debug)]
pub struct Judge {
    lanes: Vec<VecDeque<NoteState>>,
    windows: JudgementWindows,
    score: score::ScoreState,
    /// LN 尾判宽限（ms）：松键时间提前该值内仍按原窗口判定（计划 §3.4 差异记录）
    ln_release_leniency_ms: f64,
    /// 已判 Miss 的音符（lane, note.time）——渲染端将其整体变灰（用户需求）
    missed: std::collections::HashSet<(u8, u64)>,
}

impl Judge {
    /// 按 key_count 建列；OD 决定窗口（可被配置覆盖）。
    pub fn new(
        key_count: u8,
        od: f32,
        windows_override: Option<WindowsOverride>,
        ln_release_leniency_ms: f64,
    ) -> Self {
        let base = JudgementWindows::from_od(od);
        let windows = windows_override.map(|o| o.apply(base)).unwrap_or(base);
        Self {
            lanes: (0..key_count).map(|_| VecDeque::new()).collect(),
            windows,
            score: score::ScoreState::new(),
            ln_release_leniency_ms,
            missed: std::collections::HashSet::new(),
        }
    }

    /// 已判 Miss 的音符（lane, note.time）：渲染端整体变灰（头/尾 miss 均计入）。
    pub fn missed(&self) -> &std::collections::HashSet<(u8, u64)> {
        &self.missed
    }

    /// 喂入一首铺面（加载期调用；按 time asc）。
    pub fn load_chart(&mut self, notes: &[Note]) {
        for lane_q in self.lanes.iter_mut() {
            lane_q.clear();
        }
        for note in notes {
            self.lanes[note.lane as usize].push_back(NoteState::Pending {
                note: note.clone(),
            });
        }
    }

    /// 处理一个输入事件（offset 已在调用方加好：`event.song_time_ms + audio_offset`）。
    pub fn handle_event(
        &mut self,
        event: InputEvent,
        audio_offset_ms: f64,
    ) -> Option<JudgeEvent> {
        let lane = event.lane as usize;
        if lane >= self.lanes.len() {
            return None;
        }
        let judge_time = event.song_time_ms + audio_offset_ms;
        match event.kind {
            KeyEdge::Down => {
                // 找队首 Pending：窗内有值则判（osu!mania 行为：只认队首，先到先判）
                let Some(state) = self.lanes[lane].front_mut() else {
                    return Some(JudgeEvent::GhostTap { lane: event.lane });
                };
                let NoteState::Pending { note } = state else {
                    return Some(JudgeEvent::GhostTap { lane: event.lane });
                };
                let offset = judge_time - note.time;
                let Some(j) = self.windows.judge_offset(offset) else {
                    // 未进窗：空击，不吞音符（计划 §3.3）
                    return Some(JudgeEvent::GhostTap { lane: event.lane });
                };
                match note.kind {
                    crate::chart::model::NoteKind::Tap => {
                        let hitsound = note.hitsound.clone();
                        self.lanes[lane].pop_front();
                        self.score.record(j, false);
                        self.score.record_dev(offset); // 校准：按键相对音符的实际偏差
                        Some(JudgeEvent::Hit {
                            judgement: j,
                            lane: event.lane,
                            is_tail: false,
                            is_hold: false,
                            hitsound,
                        })
                    }
                    crate::chart::model::NoteKind::Hold { .. } => {
                        // 头判：转入 Holding（ACC 记一次头判）
                        let head_judgement = j;
                        let hitsound = note.hitsound.clone();
                        self.score.record(j, false);
                        self.score.record_dev(offset); // 校准：头判偏差
                        let state = self.lanes[lane].front_mut().unwrap();
                        let note = match state {
                            NoteState::Pending { note } => note.clone(),
                            _ => unreachable!(),
                        };
                        *state = NoteState::Holding {
                            note,
                            head_judgement,
                        };
                        Some(JudgeEvent::Hit {
                            judgement: j,
                            lane: event.lane,
                            is_tail: false,
                            is_hold: true,
                            hitsound,
                        })
                    }
                }
            }
            KeyEdge::Up => {
                // 该列有 Holding → 尾判（窗口同 Tap + ln_release_leniency；v1.0 从简）
                let Some(state) = self.lanes[lane].front_mut() else {
                    return None; // 无 LN 在按：忽略（不吞任何东西）
                };
                let NoteState::Holding { note, .. } = state else {
                    return None;
                };
                let end_time = match note.kind {
                    crate::chart::model::NoteKind::Hold { end_time } => end_time,
                    _ => unreachable!(),
                };
                let offset = judge_time - end_time + self.ln_release_leniency_ms;
                let judgement = self.windows.judge_offset(offset);
                let (j, is_miss) = match judgement {
                    Some(j) => (j, false),
                    // 提前/延后超过 50 窗 → 尾判 Miss（计划 §3.4 第 1 条）
                    None => (Judgement::Miss, true),
                };
                if is_miss {
                    self.missed.insert((event.lane, note.time as u64));
                }
                let hitsound = note.hitsound.clone();
                self.lanes[lane].pop_front();
                self.score.record(j, is_miss);
                // 校准：尾判真实偏差（不含 leniency 宽限）
                if !is_miss {
                    self.score.record_dev(judge_time - end_time);
                }
                Some(JudgeEvent::Hit {
                    judgement: j,
                    lane: event.lane,
                    is_tail: true,
                    is_hold: true,
                    hitsound,
                })
            }
        }
    }

    /// 当前处于 Holding 的 lane（主循环每帧轮询检测按住状态用）。
    pub fn holding_lanes(&self) -> Vec<u8> {
        self.lanes
            .iter()
            .enumerate()
            .filter(|(_, q)| matches!(q.front(), Some(NoteState::Holding { .. })))
            .map(|(i, _)| i as u8)
            .collect()
    }

    /// 固定间隔轮询的 Hold 结束判定：
    ///
    /// - `held=true` 且 `now < end_time` → 仍在按住未到尾：不结束（返回 None）
    /// - `held=true` 且 `now ≥ end_time` → 按住到尾：尾判 MAX（自动）
    /// - `held=false` → 提前松开（检测到没按住）：尾判 Miss（记入 missed 变灰）
    ///
    /// 音符出队，**整个 hold 判定终止**——不允许松开后再按上（后续 Down
    /// 只能命中下一个音符或空击）。
    pub fn finish_hold(&mut self, lane: u8, now_ms: f64, held: bool) -> Option<JudgeEvent> {
        let lane = lane as usize;
        if lane >= self.lanes.len() {
            return None;
        }
        let state = self.lanes[lane].front_mut()?;
        let NoteState::Holding { note, .. } = state else {
            return None;
        };
        let end_time = match note.kind {
            crate::chart::model::NoteKind::Hold { end_time } => end_time,
            _ => unreachable!(),
        };
        if held && now_ms < end_time {
            return None; // 按住中且未到尾：继续
        }
        let hitsound = note.hitsound.clone();
        let note_time = note.time;
        let dev = now_ms - end_time;
        self.lanes[lane].pop_front();
        if held {
            self.score.record(Judgement::Max, false);
            self.score.record_dev(dev);
            Some(JudgeEvent::Hit {
                judgement: Judgement::Max,
                lane: lane as u8,
                is_tail: true,
                is_hold: true,
                hitsound,
            })
        } else {
            self.score.record(Judgement::Miss, true);
            self.missed.insert((lane as u8, note_time as u64));
            Some(JudgeEvent::Hit {
                judgement: Judgement::Miss,
                lane: lane as u8,
                is_tail: true,
                is_hold: true,
                hitsound,
            })
        }
    }

    /// 超时扫描：`now > note.time + W_miss` 未命中 → Miss 并出队（计划 §3.4 第 2 条）。
    pub fn miss_scan(&mut self, now_ms: f64) -> Vec<JudgeEvent> {
        let mut events = Vec::new();
        for (lane_idx, q) in self.lanes.iter_mut().enumerate() {
            while let Some(state) = q.front() {
                let (note_time, due_at, is_tail) = match state {
                    NoteState::Pending { note } => (note.time, note.time + self.windows.miss, false),
                    NoteState::Holding { note, .. } => {
                        let end = match note.kind {
                            crate::chart::model::NoteKind::Hold { end_time } => end_time,
                            _ => unreachable!(),
                        };
                        (note.time, end + self.windows.miss, true)
                    }
                };
                if now_ms > due_at {
                    q.pop_front();
                    self.score.record(Judgement::Miss, true);
                    self.missed.insert((lane_idx as u8, note_time as u64));
                    events.push(JudgeEvent::MissNote {
                        lane: lane_idx as u8,
                        is_tail,
                    });
                } else {
                    break;
                }
            }
        }
        events
    }

    pub fn score(&self) -> &score::ScoreState {
        &self.score
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::model::{HitSoundRef, NoteKind};
    use crate::input::InputEvent;

    fn note(lane: u8, time: f64) -> Note {
        Note {
            lane,
            time,
            kind: NoteKind::Tap,
            hitsound: HitSoundRef::default(),
        }
    }

    fn hold(lane: u8, time: f64, end_time: f64) -> Note {
        Note {
            lane,
            time,
            kind: NoteKind::Hold { end_time },
            hitsound: HitSoundRef::default(),
        }
    }

    fn judge() -> Judge {
        Judge::new(4, 8.0, None, 0.0)
    }

    #[test]
    fn tap_max_on_time() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        let ev = j
            .handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert_eq!(
            ev,
            JudgeEvent::Hit {
                judgement: Judgement::Max,
                lane: 0,
                is_tail: false,
                is_hold: false,
                hitsound: HitSoundRef::default(),
            }
        );
        assert_eq!(j.score().n_max, 1);
        assert!(j.score().is_ss());
    }

    #[test]
    fn tap_window_edges_half_ms() {
        // 窗口边缘 ±0.5ms 判定归属正确（M3 验收）
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // +16.0ms（MAX 窗 16.5 内）
        let ev = j
            .handle_event(InputEvent::new(1016.0, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert_eq!(
            ev,
            JudgeEvent::Hit {
                judgement: Judgement::Max,
                lane: 0,
                is_tail: false,
                is_hold: false,
                hitsound: HitSoundRef::default(),
            }
        );
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // +16.5ms 边界 → 仍 MAX
        let ev = j
            .handle_event(InputEvent::new(1016.5, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }));
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // +16.5001ms → 300（边界外一层）
        let ev = j
            .handle_event(InputEvent::new(1016.5001, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Perfect300, .. }));
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // -16.5ms → MAX
        let ev = j
            .handle_event(InputEvent::new(983.5, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }));
    }

    #[test]
    fn ghost_tap_does_not_break_combo() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // 提前 500ms 空击：不破连击、不扣血、音符保留
        let ev = j
            .handle_event(InputEvent::new(500.0, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::GhostTap { .. }));
        assert_eq!(j.score().combo, 0);
        assert_eq!(j.score().hp, 1.0);
        assert_eq!(j.score().total_judgements(), 0);
        // 音符还在：正确时机仍可判
        let ev = j
            .handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }));
    }

    #[test]
    fn miss_scan_timeout() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // OD=8: W_miss=164 → 严格大于 1164.0 才 Miss（与 is_miss 语义一致）
        assert!(j.miss_scan(1164.0).is_empty());
        let evs = j.miss_scan(1164.0001);
        assert_eq!(evs.len(), 1);
        assert!(matches!(evs[0], JudgeEvent::MissNote { lane: 0, is_tail: false }));
        assert_eq!(j.score().n_miss, 1);
        assert_eq!(j.score().combo, 0);
        // 未到期的音符不 Miss
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        assert!(j.miss_scan(1163.999).is_empty());
    }

    #[test]
    fn hold_head_and_tail_both_counted() {
        let mut j = judge();
        j.load_chart(&[hold(1, 1000.0, 2000.0)]);
        // 头判 MAX
        j.handle_event(InputEvent::new(1000.0, 1, KeyEdge::Down), 0.0);
        assert_eq!(j.score().n_max, 1);
        // 尾判 MAX
        let ev = j
            .handle_event(InputEvent::new(2000.0, 1, KeyEdge::Up), 0.0)
            .unwrap();
        assert_eq!(
            ev,
            JudgeEvent::Hit {
                judgement: Judgement::Max,
                lane: 1,
                is_tail: true,
                is_hold: true,
                hitsound: HitSoundRef::default(),
            }
        );
        assert_eq!(j.score().n_max, 2); // LN = 2 次判定（计划 §9 第 2 条）
        assert!(j.score().is_ss());
        assert_eq!(j.score().combo, 2);
    }

    #[test]
    fn hold_release_early_misses() {
        let mut j = judge();
        j.load_chart(&[hold(1, 1000.0, 2000.0)]);
        j.handle_event(InputEvent::new(1000.0, 1, KeyEdge::Down), 0.0);
        // 提前 400ms 松键：offset=-400 超出 50 窗（127）→ 尾判 Miss（计划 §3.4）
        let ev = j
            .handle_event(InputEvent::new(1600.0, 1, KeyEdge::Up), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Miss, is_tail: true, .. }));
        assert_eq!(j.score().n_miss, 1);
        assert_eq!(j.score().combo, 0); // 尾 Miss 断连击
    }

    #[test]
    fn hold_release_within_window_ok() {
        let mut j = judge();
        j.load_chart(&[hold(1, 1000.0, 2000.0)]);
        j.handle_event(InputEvent::new(1000.0, 1, KeyEdge::Down), 0.0);
        // 提前 100ms：offset=-100 → 100 判定（50 窗 127 内）
        let ev = j
            .handle_event(InputEvent::new(1900.0, 1, KeyEdge::Up), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Ok100, is_tail: true, .. }));
    }

    #[test]
    fn hold_tail_timeout_misses() {
        let mut j = judge();
        j.load_chart(&[hold(1, 1000.0, 2000.0)]);
        j.handle_event(InputEvent::new(1000.0, 1, KeyEdge::Down), 0.0);
        // end_time + W_miss = 2164 后未松键 → 尾 Miss（严格大于）
        assert!(j.miss_scan(2164.0).is_empty());
        let evs = j.miss_scan(2164.0001);
        assert_eq!(evs.len(), 1);
        assert!(matches!(evs[0], JudgeEvent::MissNote { is_tail: true, .. }));
        assert_eq!(j.score().n_miss, 1);
    }

    #[test]
    fn up_without_hold_ignored() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        let ev = j.handle_event(InputEvent::new(500.0, 0, KeyEdge::Up), 0.0);
        assert!(ev.is_none());
        assert_eq!(j.score().total_judgements(), 0);
    }

    #[test]
    fn multiple_notes_same_lane_ordered() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0), note(0, 1500.0)]);
        // 第二个音符时机按下但第一个还没判 → 空击（只认队首，先到先判）
        let ev = j
            .handle_event(InputEvent::new(1500.0, 0, KeyEdge::Down), 0.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::GhostTap { .. }));
        // 正确顺序判第一个
        j.handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0);
        assert_eq!(j.score().n_max, 1);
        j.handle_event(InputEvent::new(1500.0, 0, KeyEdge::Down), 0.0);
        assert_eq!(j.score().n_max, 2);
    }

    #[test]
    fn finish_hold_after_end_time_auto_max() {
        // 按住到尾：每帧轮询 finish_hold 在 now ≥ end_time 时尾判 MAX
        let mut j = judge();
        j.load_chart(&[hold(0, 1000.0, 2000.0)]);
        j.handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0);
        assert_eq!(j.holding_lanes(), vec![0], "头判后应处于 Holding");
        // 按住且未到尾：不结束
        assert!(j.finish_hold(0, 1500.0, true).is_none());
        // 按住到尾：自动 MAX
        let ev = j.finish_hold(0, 2000.0, true).unwrap();
        assert!(
            matches!(
                ev,
                JudgeEvent::Hit {
                    judgement: Judgement::Max,
                    is_tail: true,
                    ..
                }
            ),
            "按住到尾应自动 MAX: {ev:?}"
        );
        assert_eq!(j.score().n_max, 2); // 头 + 尾
        assert!(j.holding_lanes().is_empty(), "出队后不再 Holding");
    }

    #[test]
    fn finish_hold_early_release_misses_and_terminates() {
        // 提前松开（轮询检测到未按住）→ 尾判 Miss + 记入 missed（变灰）
        let mut j = judge();
        j.load_chart(&[hold(0, 1000.0, 2000.0)]);
        j.handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0);
        let ev = j.finish_hold(0, 1200.0, false).unwrap();
        assert!(
            matches!(
                ev,
                JudgeEvent::Hit {
                    judgement: Judgement::Miss,
                    is_tail: true,
                    ..
                }
            ),
            "提前松开应尾判 Miss: {ev:?}"
        );
        assert!(j.missed().contains(&(0, 1000u64)), "miss 应记入变灰集合");
        // 整个 hold 终止：松开后再按上不能继续（Down 变空击/下一个音符）
        let ev2 = j.handle_event(InputEvent::new(1300.0, 0, KeyEdge::Down), 0.0);
        assert!(
            matches!(ev2, Some(JudgeEvent::GhostTap { .. })),
            "hold 终止后不允许再按上: {ev2:?}"
        );
        assert!(j.holding_lanes().is_empty());
    }

    #[test]
    fn holding_lanes_reports_active_holds() {
        let mut j = judge();
        j.load_chart(&[hold(0, 1000.0, 2000.0), note(1, 1000.0)]);
        assert!(j.holding_lanes().is_empty());
        j.handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0);
        assert_eq!(j.holding_lanes(), vec![0]);
    }

    #[test]
    fn missed_notes_tracked_for_gray_render() {
        // 超时 miss 与尾判 miss 都记入 missed（渲染端整体变灰）
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0), hold(1, 1000.0, 2000.0)]);
        j.miss_scan(2000.0); // Tap 头超时 + LN 头超时
        assert!(j.missed().contains(&(0, 1000u64)), "Tap miss 应记录");
        assert!(j.missed().contains(&(1, 1000u64)), "LN 头 miss 应记录");
        // 尾判 miss（松开超窗）
        let mut j2 = judge();
        j2.load_chart(&[hold(0, 1000.0, 2000.0)]);
        j2.handle_event(InputEvent::new(1000.0, 0, KeyEdge::Down), 0.0);
        j2.handle_event(InputEvent::new(1500.0, 0, KeyEdge::Up), 0.0); // 提前 500ms 松
        assert!(j2.missed().contains(&(0, 1000u64)), "尾判 miss 应记录");
    }

    #[test]
    fn audio_offset_applied_at_judge_side() {
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        // audio_offset=+50：事件 song_time 950 + 50 = 1000 → MAX（偏移在 Judge 侧加）
        let ev = j
            .handle_event(InputEvent::new(950.0, 0, KeyEdge::Down), 50.0)
            .unwrap();
        assert!(matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }));
    }

    #[test]
    fn visual_offset_syncs_judgement_with_audio_calibration() {
        // 玩家按视觉打谱：note 视觉提前 `visual` 到线 → 按键 song_time =
        // note.time - visual + reaction。判定总偏移 = audio + visual（音画同步），
        // judge_time = song_time + audio + visual = note.time + reaction + audio。
        // calibrate 建议 audio = -reaction → judge_time = note.time → MAX。
        let visual = 28.0;
        let reaction = 67.0;
        let audio = -reaction; // calibrate 建议值
        let judge_offset = audio + visual;

        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        let song_time = 1000.0 - visual + reaction;
        let ev = j
            .handle_event(InputEvent::new(song_time, 0, KeyEdge::Down), judge_offset)
            .unwrap();
        assert!(
            matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }),
            "校准值 + visual 同步判定时按视觉打应 MAX（judge_time={song_time}+{judge_offset}={})",
            song_time + judge_offset
        );

        // 对照：visual 不同步判定（旧行为 judge_offset = audio）→ 偏差 -visual → 非 MAX
        let mut j = judge();
        j.load_chart(&[note(0, 1000.0)]);
        let ev = j
            .handle_event(InputEvent::new(song_time, 0, KeyEdge::Down), audio)
            .unwrap();
        assert!(
            !matches!(ev, JudgeEvent::Hit { judgement: Judgement::Max, .. }),
            "visual 不同步判定时按视觉打应偏离 MAX"
        );
    }

    #[test]
    fn autoplay_full_chart_ss() {
        // 回归铺面（M3 核心验收）：autoplay 事件流 → 全 MAX
        let mut j = judge();
        let notes = vec![
            note(0, 1000.0),
            hold(1, 2000.0, 2500.0),
            note(2, 3000.0),
            note(3, 3000.0), // 同刻双押（lane 升序）
            note(1, 4000.0),
            hold(2, 5000.0, 6000.0),
            note(0, 7000.0),
        ];
        j.load_chart(&notes);
        let events = crate::autoplay::plan_events(&crate::chart::model::Chart {
            meta: Default::default(),
            key_count: 4,
            od: 8.0,
            hp: 5.0,
            slider_multiplier: 1.4,
            notes: notes.clone(),
            timing: vec![],
            audio_path: Default::default(),
            dir: Default::default(),
        });
        // 模拟主循环：到点注入 + miss_scan
        let mut cursor = 0;
        let mut time = 0.0f64;
        while cursor < events.len() {
            time += 1.0;
            for ev in crate::autoplay::due(&events, &mut cursor, time, 0.0) {
                j.handle_event(*ev, 0.0);
            }
            j.miss_scan(time);
        }
        assert!(j.score().is_ss(), "autoplay 应全 MAX: {:#?}", j.score());
        assert_eq!(j.score().n_max, 9); // 7 Tap + 2 LN×2
        assert_eq!(j.score().combo, 9);
    }
}

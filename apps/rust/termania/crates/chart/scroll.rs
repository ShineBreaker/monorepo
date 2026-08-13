//! 滚动位置积分表（计划 §3.2）：时间 → 累积滚动位置，段内线性，O(log n) 二分插值。
//!
//! 速度模型：`rate = slider_multiplier * sv_mult * (bpm / 60000) * scroll_speed * K`，
//! K 为 M2 用无 SV 铺面与 osu 客户端对照校准的常量（render::playfield::SCROLL_K）。

use crate::chart::model::TimingPoint;
use crate::render::playfield::SCROLL_K;

/// 分段线性累积表
#[derive(Debug, Clone, Default)]
pub struct ScrollMap {
    /// (time_ms, cumulative_pos)，按 time 升序；段内线性
    points: Vec<(f64, f64)>,
}

impl ScrollMap {
    /// 由 timing points + slider_multiplier + scroll_speed 构建积分表。
    ///
    /// 算法（计划 §3.2）：
    /// 1. timing 按 time 排序，向前填充「当前 BPM 段」与「当前 SV 倍率」：
    ///    红线（uninherited）→ bpm = 60000/beat_length，SV 保持；
    ///    绿线 → sv_mult = -100/beat_length，BPM 保持。
    /// 2. 每段速率 `rate_i = slider_multiplier * sv_mult * (bpm/60000) * scroll_speed * K`。
    /// 3. `pos_{i+1} = pos_i + rate_i * (t_{i+1} - t_i)`；末段延伸到谱面结束（notes 最大时间）。
    pub fn build(
        timing: &[TimingPoint],
        slider_multiplier: f64,
        scroll_speed: f64,
        chart_end_ms: f64,
    ) -> Self {
        let mut sorted: Vec<TimingPoint> = timing.to_vec();
        sorted.sort_by(|a, b| {
            a.time
                .partial_cmp(&b.time)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // 无 timing 点：退化为默认 BPM=120、SV=1
        if sorted.is_empty() {
            return Self {
                points: vec![(0.0, 0.0)],
            };
        }

        // 事件点：timing 变更处 + 谱面结束处
        let mut events: Vec<(f64, f64)> = Vec::new(); // (time, rate)
        let mut current_bpm = 120.0;
        let mut current_sv = 1.0;

        for tp in &sorted {
            if tp.uninherited {
                current_bpm = 60000.0 / tp.beat_length;
            } else {
                current_sv = -100.0 / tp.beat_length;
            }
            let rate = rate(slider_multiplier, current_sv, current_bpm, scroll_speed);
            events.push((tp.time, rate));
        }

        // 起始段：第一个 timing 点之前（若有音符更早，用首段速率外推）
        let mut points = vec![(events[0].0, 0.0)];
        let mut pos = 0.0;
        for w in events.windows(2) {
            let (t0, r0) = w[0];
            let (t1, _r1) = w[1];
            pos += r0 * (t1 - t0);
            points.push((t1, pos));
        }
        // 末段延伸到谱面结束
        let (t_last, r_last) = *events.last().unwrap();
        if chart_end_ms > t_last {
            pos += r_last * (chart_end_ms - t_last);
            points.push((chart_end_ms, pos));
        }
        Self { points }
    }

    /// O(log n) 二分 + 线性插值。t 早于首点：按首段速率**反向外推**
    /// （首红线之前 song_pos/note 的滚动位置线性延伸——开头 note 从屏幕
    /// 顶部自然滚下；此前返回恒定 0 导致首红线前的 note 贴判定线不动）。
    pub fn pos_at(&self, time_ms: f64) -> f64 {
        let pts = &self.points;
        if pts.is_empty() {
            return 0.0;
        }
        if time_ms <= pts[0].0 {
            let (t0, p0) = pts[0];
            let slope = if pts.len() > 1 && pts[1].0 > t0 {
                (pts[1].1 - p0) / (pts[1].0 - t0)
            } else {
                0.0
            };
            return p0 + slope * (time_ms - t0);
        }
        // 二分找最后一个 t <= time_ms 的段起点
        let mut lo = 0usize;
        let mut hi = pts.len() - 1;
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if pts[mid].0 <= time_ms {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let (t0, p0) = pts[lo];
        if lo + 1 < pts.len() {
            let (t1, p1) = pts[lo + 1];
            if t1 > t0 {
                return p0 + (p1 - p0) * (time_ms - t0) / (t1 - t0);
            }
        }
        // 末段之后：保持末段斜率外推（或平铺）
        let slope = if lo > 0 && pts[lo].0 > pts[lo - 1].0 {
            (p0 - pts[lo - 1].1) / (t0 - pts[lo - 1].0)
        } else {
            0.0
        };
        p0 + slope * (time_ms - t0)
    }
}

fn rate(slider_multiplier: f64, sv_mult: f64, bpm: f64, scroll_speed: f64) -> f64 {
    slider_multiplier * sv_mult * (bpm / 60000.0) * scroll_speed * SCROLL_K
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tp(time: f64, beat_length: f64, uninherited: bool) -> TimingPoint {
        TimingPoint {
            time,
            beat_length,
            uninherited,
            meter: 4,
        }
    }

    fn near(a: f64, b: f64, eps: f64) {
        assert!((a - b).abs() < eps, "{a} != {b} (±{eps})");
    }

    #[test]
    fn single_bpm_linear() {
        // 120 BPM：rate = 1.4 * 1.0 * (120/60000) * 20 * SCROLL_K
        let k = SCROLL_K;
        let map = ScrollMap::build(&[tp(0.0, 500.0, true)], 1.4, 20.0, 10_000.0);
        near(map.pos_at(0.0), 0.0, 1e-9);
        near(map.pos_at(5_000.0), 0.056 * k * 5_000.0, 1e-6);
        near(map.pos_at(10_000.0), 0.056 * k * 10_000.0, 1e-6);
    }

    #[test]
    fn monotonic_with_slider_multiplier() {
        // SliderMultiplier 越大，同一时刻 pos 越大（正 SV 下单调）
        let a = ScrollMap::build(&[tp(0.0, 500.0, true)], 1.4, 20.0, 5_000.0);
        let b = ScrollMap::build(&[tp(0.0, 500.0, true)], 2.0, 20.0, 5_000.0);
        for t in [100.0, 1000.0, 4900.0] {
            assert!(b.pos_at(t) > a.pos_at(t), "t={t}");
        }
    }

    #[test]
    fn multi_redline_changes_slope() {
        // 红线 120BPM(500) → 240BPM(250)：斜率翻倍
        let k = SCROLL_K;
        let map = ScrollMap::build(
            &[tp(0.0, 500.0, true), tp(1000.0, 250.0, true)],
            1.4,
            20.0,
            2000.0,
        );
        let p1 = map.pos_at(1000.0);
        near(p1, 0.056 * k * 1000.0, 1e-6);
        let p2 = map.pos_at(1500.0);
        near(p2, p1 + 0.112 * k * 500.0, 1e-6); // 240BPM → rate 0.112
    }

    #[test]
    fn greenline_sv_mutation() {
        // 绿线 sv=2.0（beat_length=-50）：rate 翻倍
        let k = SCROLL_K;
        let map = ScrollMap::build(
            &[tp(0.0, 500.0, true), tp(1000.0, -50.0, false)],
            1.4,
            20.0,
            2000.0,
        );
        near(
            map.pos_at(1500.0),
            0.056 * k * 1000.0 + 0.112 * k * 500.0,
            1e-6,
        );
    }

    #[test]
    fn negative_sv_reverses() {
        // 绿线 sv=-1（beat_length=+100）：音符反向滚动
        let map = ScrollMap::build(
            &[tp(0.0, 500.0, true), tp(1000.0, 100.0, false)],
            1.4,
            20.0,
            2000.0,
        );
        let p1 = map.pos_at(1000.0);
        let p2 = map.pos_at(1500.0);
        assert!(p2 < p1, "负 SV 应反向（{p1} → {p2}）");
    }

    #[test]
    fn continuous_at_segment_boundary() {
        let map = ScrollMap::build(
            &[tp(0.0, 500.0, true), tp(1000.0, -50.0, false)],
            1.4,
            20.0,
            2000.0,
        );
        // 分段边界两侧连续（左极限 = 右极限）
        let left = map.pos_at(1000.0 - 1e-9);
        let right = map.pos_at(1000.0 + 1e-9);
        near(left, right, 1e-6);
    }

    #[test]
    fn before_first_point_extrapolates_backwards() {
        // 首红线 1000ms 处；t < 1000 按首段速率反向外推（开头 note 从顶部滚下）
        let k = SCROLL_K;
        let map = ScrollMap::build(&[tp(1000.0, 500.0, true)], 1.4, 20.0, 2000.0);
        near(map.pos_at(0.0), 0.056 * k * (0.0 - 1000.0), 1e-6);
        near(map.pos_at(1000.0), 0.0, 1e-9);
    }

    #[test]
    fn first_note_before_redline_flows_from_top() {
        // 用户场景：第一个红线与第一个 note 同刻（1321ms）。
        // song_pos=0 时 note 的滚动差值应 ≈ 整段提前量（从顶部滚下），
        // 而非 0（贴判定线）。
        let k = SCROLL_K;
        let map = ScrollMap::build(&[tp(1321.0, 326.98, true)], 1.4, 60.0, 5000.0);
        // 首段速率 = 1.4 * 1.0 * (60000/326.98/60000) * 60 * K = 1.4*(183.5/60000)*60*K
        let rate0 = 1.4 * (60_000.0 / 326.98 / 60_000.0) * 60.0 * k;
        let note_pos = map.pos_at(1321.0); // 红线处 = 0
        let song_pos_0 = map.pos_at(0.0); // 0ms → 反向外推为负
        let diff = note_pos - song_pos_0;
        near(diff, rate0 * 1321.0, 1e-6);
        assert!(
            diff > 0.0 && song_pos_0 < 0.0,
            "song_pos 首红线前应为负外推: {song_pos_0}"
        );
        // 屏幕 16 行 = 32px；diff 应远超屏幕（note 从顶部之上滚入）
        assert!(diff > 32.0, "提前量应大于屏幕高度，实际 {diff}px");
    }
}

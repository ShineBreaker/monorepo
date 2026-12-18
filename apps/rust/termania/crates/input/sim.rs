//! 墙钟模拟时钟（SimClock）：`SongClock` 的第二实现，无声卡降级 / 音频抢占
//! 降级时替代 AudioClock（保留进度续跑）。事件墙钟与歌曲时间 1:1 同基准。

use std::sync::Mutex;
use std::time::Instant;

use super::SongClock;

/// 墙钟模拟时钟：`base_ms`（已累计进度）+ `resume_at`（最近恢复时刻）。
pub struct SimClock {
    state: Mutex<SimState>,
}

struct SimState {
    base_ms: f64,
    resume_at: Instant,
    paused: bool,
}

impl SimClock {
    pub fn new() -> Self {
        Self::from_ms(0.0)
    }

    /// 从已有歌曲进度续跑（音频时钟冻结降级用：保留当前 song_pos）。
    pub fn from_ms(base_ms: f64) -> Self {
        Self {
            state: Mutex::new(SimState {
                base_ms,
                resume_at: Instant::now(),
                paused: false,
            }),
        }
    }
}

impl SongClock for SimClock {
    fn song_pos_ms(&self) -> f64 {
        let st = crate::util::lock_recover(&self.state);
        if st.paused {
            st.base_ms
        } else {
            st.base_ms + st.resume_at.elapsed().as_secs_f64() * 1000.0
        }
    }

    /// 墙钟模拟：事件墙钟 = 歌曲时间（1:1，同一基准）。
    fn wall_to_song_ms(&self, wall: Instant) -> f64 {
        let st = crate::util::lock_recover(&self.state);
        if st.paused {
            return st.base_ms; // 暂停期间输入换算冻结（主线程也会丢弃事件，双保险）
        }
        st.base_ms + wall.duration_since(st.resume_at).as_secs_f64() * 1000.0
    }

    // 暂停冻结必须走 trait（main_loop 经 Arc<dyn SongClock> 动态分发）：
    // 曾误放 inherent 方法导致降级墙钟模式下 Esc 暂停失效（song_pos 继续走）。
    fn pause(&self) {
        let mut st = crate::util::lock_recover(&self.state);
        if !st.paused {
            st.base_ms += st.resume_at.elapsed().as_secs_f64() * 1000.0;
            st.paused = true;
        }
    }

    fn resume(&self) {
        let mut st = crate::util::lock_recover(&self.state);
        if st.paused {
            st.resume_at = Instant::now();
            st.paused = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn sim_clock_tracks_wall() {
        let c = SimClock::new();
        std::thread::sleep(Duration::from_millis(50));
        let pos = c.song_pos_ms();
        assert!(
            (49.0..500.0).contains(&pos),
            "50ms 后 song_pos 应 ≈50，实际 {pos}"
        );
        // wall→song 1:1
        let wall = Instant::now();
        let song = c.wall_to_song_ms(wall);
        assert!((song - c.song_pos_ms()).abs() < 5.0);
    }

    #[test]
    fn sim_clock_pause_freezes_via_dyn_song_clock() {
        // 回归：暂停曾误放 inherent 方法，经 Arc<dyn SongClock> 动态分发走 trait
        // 默认空实现 → 音频降级墙钟模式下 Esc 暂停失效（song_pos 继续走）。
        let c: Arc<dyn SongClock> = Arc::new(SimClock::new());
        std::thread::sleep(Duration::from_millis(30));
        c.pause();
        let frozen = c.song_pos_ms();
        std::thread::sleep(Duration::from_millis(50));
        let after = c.song_pos_ms();
        assert!(
            (after - frozen).abs() < 2.0,
            "暂停期间 song_pos 应冻结：{frozen} -> {after}"
        );
        c.resume();
        std::thread::sleep(Duration::from_millis(30));
        assert!(c.song_pos_ms() > after + 20.0, "恢复后 song_pos 应继续推进");
    }
}

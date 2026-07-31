//! 歌曲时钟（计划 §2.2）：`played_samples` 为唯一权威，音频回调线程唯一写者。
//!
//! 并发约定（REVIEW P1-7）：
//! - 写者（音频回调）：发布快照时先移旧快照再写新快照，均 Release 顺序；
//! - 读者（主/输入线程）：Acquire 顺序读，读到发布中间态（a 比 b 新）时交换；
//! - 快照对 `(wall_ns, samples)` 每 ~5ms 发布一次，输入线程用相邻两点线性插值
//!   把墙钟戳换算为歌曲 ms。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::input::SongClock;

/// 墙钟基准：`Instant` 内部纳秒相对某 epoch，用相对偏移存储。
#[derive(Debug)]
pub struct AudioClock {
    sample_rate: u32,
    played_samples: AtomicU64,
    /// 快照 a（旧）/ b（新）：(wall_ns 相对 `wall_epoch`, samples)
    snapshot_a_wall: AtomicU64,
    snapshot_a_samples: AtomicU64,
    snapshot_b_wall: AtomicU64,
    snapshot_b_samples: AtomicU64,
    /// 发布快照的墙钟基准（构造时取 `Instant::now()`）
    wall_epoch: Instant,
    /// 上次发布快照的墙钟（内部节流用）
    last_publish: AtomicU64,
}

const SNAPSHOT_INTERVAL_NS: u64 = 5_000_000; // 5ms

impl AudioClock {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            played_samples: AtomicU64::new(0),
            snapshot_a_wall: AtomicU64::new(0),
            snapshot_a_samples: AtomicU64::new(0),
            snapshot_b_wall: AtomicU64::new(0),
            snapshot_b_samples: AtomicU64::new(0),
            wall_epoch: Instant::now(),
            last_publish: AtomicU64::new(0),
        }
    }

    /// 音频回调唯一写者：推进播放帧数，并按 ~5ms 节流发布映射快照。
    pub fn add_frames(&self, frames: u32) {
        let samples = self.played_samples.load(Ordering::Relaxed) + frames as u64;
        let wall_ns = self.ns_since_epoch(Instant::now());
        self.played_samples.store(samples, Ordering::Release);
        if wall_ns.saturating_sub(self.last_publish.load(Ordering::Relaxed)) >= SNAPSHOT_INTERVAL_NS
        {
            self.publish(wall_ns, samples);
        }
    }

    /// 主线程只读：当前歌曲位置（ms）。
    pub fn song_pos_ms(&self) -> f64 {
        let samples = self.played_samples.load(Ordering::Acquire);
        samples as f64 / self.sample_rate as f64 * 1000.0
    }

    /// 暂停/恢复后调用：重刷映射快照，避免插值跳变（计划 §2.2）。
    pub fn refresh_snapshot(&self) {
        let wall_ns = self.ns_since_epoch(Instant::now());
        let samples = self.played_samples.load(Ordering::Relaxed);
        self.publish(wall_ns, samples);
        self.last_publish.store(wall_ns, Ordering::Relaxed);
    }

    /// 输入线程：墙钟戳 → 歌曲时间（ms）。相邻快照线性插值；
    /// 事件晚于最新快照按快照斜率外推；早于最旧快照退回 `song_pos_ms()`。
    pub fn wall_to_song_ms(&self, wall: Instant) -> f64 {
        let wall_ns = self.ns_since_epoch(wall);
        let b_w = self.snapshot_b_wall.load(Ordering::Acquire);
        let b_s = self.snapshot_b_samples.load(Ordering::Acquire);
        let a_w = self.snapshot_a_wall.load(Ordering::Acquire);
        let a_s = self.snapshot_a_samples.load(Ordering::Acquire);
        // 发布中间态：a 比 b 新 → 取 a 作为最新快照
        let (b_w, b_s) = if a_w > b_w { (a_w, a_s) } else { (b_w, b_s) };
        let rate_per_ns = if b_w > a_w {
            (b_s - a_s) as f64 / (b_w - a_w) as f64
        } else {
            self.sample_rate as f64 / 1e9
        };
        let samples = if wall_ns >= b_w {
            b_s as f64 + (wall_ns - b_w) as f64 * rate_per_ns
        } else if wall_ns >= a_w {
            a_s as f64 + (wall_ns - a_w) as f64 * rate_per_ns
        } else {
            // 早于最旧快照：回退到当前位置（暂停期间等场景）
            return self.song_pos_ms();
        };
        samples / self.sample_rate as f64 * 1000.0
    }

    /// 发布快照：b → a，然后写新 b（Release 顺序，先 samples 后 wall 不适用——
    /// 两对各自原子，读端靠 a/b 墙钟比较自愈，见 REVIEW P1-7）。
    fn publish(&self, wall_ns: u64, samples: u64) {
        self.snapshot_a_wall.store(
            self.snapshot_b_wall.load(Ordering::Relaxed),
            Ordering::Release,
        );
        self.snapshot_a_samples.store(
            self.snapshot_b_samples.load(Ordering::Relaxed),
            Ordering::Release,
        );
        self.snapshot_b_wall.store(wall_ns, Ordering::Release);
        self.snapshot_b_samples.store(samples, Ordering::Release);
    }

    fn ns_since_epoch(&self, now: Instant) -> u64 {
        now.duration_since(self.wall_epoch).as_nanos() as u64
    }
}

impl SongClock for AudioClock {
    fn song_pos_ms(&self) -> f64 {
        AudioClock::song_pos_ms(self)
    }

    fn wall_to_song_ms(&self, wall: Instant) -> f64 {
        AudioClock::wall_to_song_ms(self, wall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn song_pos_tracks_frames() {
        let c = AudioClock::new(48_000);
        c.add_frames(48_000);
        assert!((c.song_pos_ms() - 1000.0).abs() < 1e-9);
        c.add_frames(48_000);
        assert!((c.song_pos_ms() - 2000.0).abs() < 1e-9);
    }

    #[test]
    fn wall_to_song_interpolates_between_snapshots() {
        let c = AudioClock::new(48_000);
        let t0 = Instant::now();
        // 快照 a: (0ns, 0 samples)；快照 b: (1e9ns, 48000 samples)
        c.publish(0, 0);
        c.publish(1_000_000_000, 48_000);
        // t0+500ms 的事件 → 插值 ≈ 500ms
        let song = c.wall_to_song_ms(t0 + Duration::from_millis(500));
        assert!(
            (song - 500.0).abs() < 1.0,
            "500ms 处应插值到 ~500ms，实际 {song}"
        );
    }

    #[test]
    fn wall_to_song_extrapolates_after_latest() {
        let c = AudioClock::new(48_000);
        let t0 = Instant::now();
        c.publish(0, 0);
        c.publish(1_000_000_000, 48_000);
        // t0+2s 的事件 → 按快照斜率（=播放速率）外推 ≈ 2000ms
        let song = c.wall_to_song_ms(t0 + Duration::from_secs(2));
        assert!(
            (song - 2000.0).abs() < 1.0,
            "2s 处应外推到 ~2000ms，实际 {song}"
        );
    }

    #[test]
    fn refresh_snapshot_resets_epoch() {
        let c = AudioClock::new(48_000);
        c.add_frames(48_000);
        std::thread::sleep(Duration::from_millis(10));
        c.refresh_snapshot();
        // 刷新后立即换算：事件墙钟 ≈ 刷新时刻 → 歌曲时间 ≈ 当前 song_pos（1000ms）
        let song = c.wall_to_song_ms(Instant::now());
        assert!((song - 1000.0).abs() < 5.0, "实际 {song}");
    }
}

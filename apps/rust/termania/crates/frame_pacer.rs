//! 帧节奏器（FramePacer）：绝对时间帧 pacing（整数纳秒累加，避免浮点漂移，
//! 计划 §9 第 14 条）+ 自适应降/升帧状态机 + fps 窗口统计。
//!
//! 自适应规则（每窗口评估一次）：
//! - work 持续超帧周期 60% → 减半（终端/输出跟不上，降低输出压力，下限 30fps）；
//! - work 持续宽裕（<40%）且未达 config 目标 → 连续 3 窗口达标后升一档
//!   （逐步回升，避免一次瞬时抖动永久锁死低帧——旧实现「只降不升」已修复）。
//!
//! 音频回调抢占检测不在本层（副作用是停音频换墙钟，由 main_loop 用
//! `WindowStats` 判定）。

use std::time::{Duration, Instant};

/// 窗口统计快照（供日志与 main_loop 的音频抢占检测）。
pub struct WindowStats {
    pub fps: f64,
    pub work_ms: f64,
    pub period_ms: f64,
    pub target_fps: u32,
}

/// 窗口决策（target_fps 已在 Pacer 内部更新并重置相位）。
#[derive(Debug, PartialEq)]
pub enum PaceDecision {
    None,
    /// 降帧（work 超帧周期 60%）
    Downscale(u32),
    /// 升帧（连续 3 窗口宽裕）
    Upscale(u32),
}

pub struct FramePacer {
    config_target_fps: u32,
    target_fps: u32,
    frame_period_ns: u64,
    next_ns: u64,
    fps_headroom_streak: u32,
    fps_log_last: Instant,
    fps_log_frames: u64,
    fps_log_work_ms: f64,
    last_frame_ns: u64,
    /// 本帧间隔（上次唤醒 → 本次唤醒，F3 直方图采样）
    last_interval_ms: f32,
    /// 统计窗口（生产 5s；测试注入 0 使每帧即窗口，状态机可精确驱动）
    window: Duration,
    frame_epoch: Instant,
}

impl FramePacer {
    pub fn new(config_target_fps: u32) -> Self {
        Self::with_window(config_target_fps, Duration::from_secs(5))
    }

    /// 测试入口：注入统计窗口长度。
    pub fn with_window(config_target_fps: u32, window: Duration) -> Self {
        let target_fps = config_target_fps.max(1);
        let frame_epoch = Instant::now();
        let next_ns = frame_epoch.elapsed().as_nanos() as u64;
        Self {
            config_target_fps,
            target_fps,
            frame_period_ns: 1_000_000_000u64 / target_fps as u64,
            next_ns,
            fps_headroom_streak: 0,
            fps_log_last: Instant::now(),
            fps_log_frames: 0,
            fps_log_work_ms: 0.0,
            last_frame_ns: next_ns,
            last_interval_ms: 0.0,
            window,
            frame_epoch,
        }
    }

    /// 当前目标帧率（测试断言用；生产日志经 `WindowStats` 读取）。
    #[cfg(test)]
    pub fn target_fps(&self) -> u32 {
        self.target_fps
    }

    /// 本帧间隔（F3 直方图采样；应在 `record_frame` 后读）。
    pub fn interval_ms(&self) -> f32 {
        self.last_interval_ms
    }

    /// 等待到下一帧：绝对时间纳秒累加 + clock_nanosleep（EINTR 重试）。
    pub fn wait_next_frame(&mut self) {
        self.next_ns += self.frame_period_ns;
        sleep_until_ns(self.next_ns, self.frame_epoch);
    }

    /// 帧结束记账：记录帧间隔与 work 耗时；统计窗口到时返回快照与升降决策。
    /// 决策（含 target/period/相位重置）已在内部生效。
    #[must_use]
    pub fn record_frame(&mut self, work_ms: f64) -> Option<(WindowStats, PaceDecision)> {
        let frame_now = self.frame_epoch.elapsed().as_nanos() as u64;
        self.last_interval_ms = (frame_now - self.last_frame_ns) as f32 / 1e6;
        self.last_frame_ns = frame_now;

        self.fps_log_frames += 1;
        self.fps_log_work_ms += work_ms;
        if self.fps_log_last.elapsed() < self.window {
            return None;
        }
        // 窗口边界：fps 分母下限 1ns（测试 window=0 时仍可计算）
        let dt = self.fps_log_last.elapsed().max(Duration::from_nanos(1));
        let fps = self.fps_log_frames as f64 / dt.as_secs_f64();
        let work = self.fps_log_work_ms / self.fps_log_frames as f64;
        let period_ms = self.frame_period_ns as f64 / 1e6;

        let decision = if work > period_ms * 0.6 && self.target_fps > 30 {
            self.target_fps /= 2;
            self.reapply_period();
            self.fps_headroom_streak = 0;
            tracing::warn!(
                work_ms = format!("{work:.2}"),
                target_fps = self.target_fps,
                "帧处理耗时超帧周期 60%，自适应降帧"
            );
            PaceDecision::Downscale(self.target_fps)
        } else if work < period_ms * 0.4
            && self.target_fps < self.config_target_fps
            && fps >= self.target_fps as f64 * 0.85
        {
            self.fps_headroom_streak += 1;
            let mut decision = PaceDecision::None;
            if self.fps_headroom_streak >= 3 {
                // 连续 3 个窗口宽裕 → 升一档（逐步回升防震荡）
                let next = (self.target_fps * 2).min(self.config_target_fps);
                if next != self.target_fps {
                    self.target_fps = next;
                    self.reapply_period();
                    tracing::info!(target_fps = next, "帧处理宽裕，自适应回升帧率");
                    decision = PaceDecision::Upscale(self.target_fps);
                }
                self.fps_headroom_streak = 0;
            }
            decision
        } else {
            self.fps_headroom_streak = 0;
            PaceDecision::None
        };

        self.fps_log_last = Instant::now();
        self.fps_log_frames = 0;
        self.fps_log_work_ms = 0.0;
        Some((
            WindowStats {
                fps,
                work_ms: work,
                period_ms,
                target_fps: self.target_fps,
            },
            decision,
        ))
    }

    /// target_fps 变化后重设帧周期并重置相位（下一帧从现在起算整周期）。
    fn reapply_period(&mut self) {
        self.frame_period_ns = 1_000_000_000u64 / self.target_fps as u64;
        self.next_ns = self.frame_epoch.elapsed().as_nanos() as u64;
    }
}

/// 绝对纳秒睡眠（CLOCK_MONOTONIC clock_nanosleep；EINTR 重试；非 Linux 用 spin_sleep）。
fn sleep_until_ns(target_ns: u64, frame_epoch: Instant) {
    #[cfg(target_os = "linux")]
    {
        let now_epoch = frame_epoch.elapsed().as_nanos() as u64;
        let target = target_ns.max(now_epoch);
        // 相对 frame_epoch → CLOCK_MONOTONIC 绝对（boot 起算）
        let mut now_mono = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe {
            libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now_mono);
        }
        let now_mono_ns = now_mono.tv_sec as u64 * 1_000_000_000 + now_mono.tv_nsec as u64;
        let target_mono_ns = now_mono_ns + target.saturating_sub(now_epoch);
        let ts = libc::timespec {
            tv_sec: (target_mono_ns / 1_000_000_000) as i64,
            tv_nsec: (target_mono_ns % 1_000_000_000) as i64,
        };
        // EINTR 时重试（信号打断）
        unsafe {
            let mut ret = libc::clock_nanosleep(
                libc::CLOCK_MONOTONIC,
                libc::TIMER_ABSTIME,
                &ts,
                std::ptr::null_mut(),
            );
            while ret == libc::EINTR {
                ret = libc::clock_nanosleep(
                    libc::CLOCK_MONOTONIC,
                    libc::TIMER_ABSTIME,
                    &ts,
                    std::ptr::null_mut(),
                );
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let now = frame_epoch.elapsed().as_nanos() as u64;
        if target_ns > now {
            spin_sleep::SpinSleeper::default().sleep(Duration::from_nanos(target_ns - now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 帧 pacing 精度（计划 §0.4 / M2 验收）：600 帧 @60fps（10s），
    /// 整数纳秒累加 + clock_nanosleep TIMER_ABSTIME 的 p99 抖动应 < 2ms。
    #[test]
    fn frame_pacing_p99_jitter_below_2ms() {
        let epoch = Instant::now();
        let period = 1_000_000_000u64 / 60;
        let mut next = epoch.elapsed().as_nanos() as u64;
        let mut intervals = Vec::with_capacity(600);
        let mut last = next;
        for _ in 0..600 {
            next += period;
            sleep_until_ns(next, epoch);
            let now = epoch.elapsed().as_nanos() as u64;
            intervals.push((now - last) as f32 / 1e6);
            last = now;
        }
        let mut sorted = intervals.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p50 = sorted[299];
        let p99 = sorted[593];
        let jitter = p99 - p50;
        assert!(
            jitter < 2.0,
            "p99-p50 抖动应 < 2ms，实际 p50={p50:.2}ms p99={p99:.2}ms jitter={jitter:.2}ms"
        );
    }

    /// window=0：每帧 record 都触发窗口评估，状态机可精确驱动。
    /// 注意 window=0 时 dt=1ns → fps 数值巨大（升帧的 fps 条件恒真），
    /// 测试聚焦 work 阈值与 streak 状态机。
    #[test]
    fn downscale_on_slow_work_halves_fps() {
        let mut p = FramePacer::with_window(120, Duration::ZERO);
        p.frame_period_ns = 1_000_000_000 / 120; // period ≈ 8.33ms
                                                 // work=6ms > 8.33*0.6=5ms → 降帧 120→60
        let (w, d) = p.record_frame(6.0).unwrap();
        assert_eq!(d, PaceDecision::Downscale(60));
        assert_eq!(p.target_fps(), 60);
        assert_eq!(w.target_fps, 60);
        // 60fps 下 period≈16.7ms，work=6 < 10 → 不再降
        let (_, d2) = p.record_frame(6.0).unwrap();
        assert_eq!(d2, PaceDecision::None);
        // work=11ms > 10 → 60→30；30 是下限，再慢也不降
        let (_, d3) = p.record_frame(11.0).unwrap();
        assert_eq!(d3, PaceDecision::Downscale(30));
        let (_, d4) = p.record_frame(28.0).unwrap();
        assert_eq!(d4, PaceDecision::None, "30fps 为降帧下限");
    }

    #[test]
    fn upscale_needs_three_windows_then_doubles() {
        let mut p = FramePacer::with_window(120, Duration::ZERO);
        p.frame_period_ns = 1_000_000_000 / 60; // 模拟已降至 60（period≈16.7ms）
        p.target_fps = 60;
        // work=5ms < 16.7*0.4=6.7 且 fps 巨大（window=0）→ 宽裕累计
        let (_, d1) = p.record_frame(5.0).unwrap();
        assert_eq!(d1, PaceDecision::None, "第 1 窗口宽裕不升");
        let _ = p.record_frame(5.0).unwrap();
        let (w3, d3) = p.record_frame(5.0).unwrap();
        assert_eq!(
            d3,
            PaceDecision::Upscale(120),
            "第 3 窗口升一档到 config 目标"
        );
        assert_eq!(w3.target_fps, 120);
        assert_eq!(p.target_fps(), 120);
    }

    #[test]
    fn upscale_streak_resets_on_mixed_work() {
        let mut p = FramePacer::with_window(120, Duration::ZERO);
        p.frame_period_ns = 1_000_000_000 / 60;
        p.target_fps = 60;
        let _ = p.record_frame(5.0).unwrap(); // streak=1
        let _ = p.record_frame(5.0).unwrap(); // streak=2
                                              // 中间窗口 work=10ms（6.7 < 10 < 10）既不降也不升 → streak 清零
        let _ = p.record_frame(10.0).unwrap();
        let (_, d) = p.record_frame(5.0).unwrap();
        assert_eq!(d, PaceDecision::None, "streak 被中间窗口打断后从 0 重计");
    }
}

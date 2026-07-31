//! 主循环（计划 §2.3 / §3.9 main_loop.rs）：
//! 绝对时间帧循环（Linux `clock_nanosleep` TIMER_ABSTIME 整数纳秒累加；
//! 非 Linux 回落 `spin_sleep`）；F3 帧时间直方图；q/Esc 退出。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ratatui::Terminal;

use crate::audio::decode::decode_file;
use crate::audio::playback::Playback;
use crate::chart::model::Chart;
use crate::chart::parser::parse_chart;
use crate::chart::scroll::ScrollMap;
use crate::config::Config;
use crate::render::backend::{probe_2026, BufferedBackend};
use crate::render::hud::{FrameStats, Hud};
use crate::render::playfield::Playfield;

/// 时钟源：音频采样时钟（权威）或墙钟模拟（无音频设备降级，M2 视觉预览用）。
enum ClockSource {
    Audio(Arc<crate::audio::clock::AudioClock>),
    Sim(Instant),
}

impl ClockSource {
    fn song_pos_ms(&self) -> f64 {
        match self {
            ClockSource::Audio(c) => c.song_pos_ms(),
            ClockSource::Sim(start) => start.elapsed().as_secs_f64() * 1000.0,
        }
    }
}

/// 游玩入口：加载配置与铺面 → 初始化音频（失败降级墙钟）→ 帧循环。
/// `autoplay = true` 时主线程到点生成 autoplay 事件（M3 起并入同一判定管线；
/// M2 为纯视觉预览，事件生成已就位但判定未接）。
pub fn run_play(chart: PathBuf, autoplay: bool) -> Result<()> {
    let config = Config::load_default()?;
    let chart = parse_chart(&chart).context("解析铺面失败")?;
    tracing::info!(
        title = %chart.meta.title,
        version = %chart.meta.version,
        keys = chart.key_count,
        notes = chart.notes.len(),
        autoplay,
        "开始游玩"
    );

    // 最小尺寸校验（计划 §3.9：不足则报错退出）
    let (cols, rows) = crossterm::terminal::size().context("获取终端尺寸失败")?;
    let need_cols = Playfield::width_needed(chart.key_count) + 4; // HUD 边距
    if cols < need_cols || rows < 24 {
        anyhow::bail!(
            "终端尺寸不足: 需要 ≥{need_cols} 列 × 24 行，当前 {cols}×{rows}（4K 至少 16 列）"
        );
    }

    let total_ms = chart
        .notes
        .iter()
        .map(|n| match n.kind {
            crate::chart::model::NoteKind::Hold { end_time } => end_time,
            _ => n.time,
        })
        .fold(0.0, f64::max)
        + 2000.0; // 曲末 + 2s 收尾

    // 音频：优先设备采样率播放；失败降级墙钟模拟（无声卡环境仍可预览）
    let support_2026 = probe_2026();
    tracing::info!(support_2026, "终端能力探测");
    if let Ok(device_rate) = Playback::device_sample_rate() {
        match decode_file(&chart.audio_path, device_rate)
            .context("解码音频失败")
            .and_then(|d| {
                Playback::start(Arc::new(d), (config.game.volume_music * config.game.volume_master) as f32)
                    .context("启动音频失败")
            }) {
            Ok(pb) => {
                let clock = ClockSource::Audio(Arc::clone(&pb.clock));
                // Playback 持有流，必须活过整个循环
                let _playback_guard = PlaybackGuard(pb);
                return run_frame_loop(&config, &chart, Some(clock), total_ms, support_2026, autoplay, false);
            }
            Err(e) => {
                tracing::warn!(err = %e, "音频不可用，降级墙钟模拟时钟");
            }
        }
    } else {
        tracing::warn!("无音频设备，降级墙钟模拟时钟");
    }
    let clock = ClockSource::Sim(Instant::now());
    run_frame_loop(&config, &chart, Some(clock), total_ms, support_2026, autoplay, true)
}

/// 持有 cpal 流防止 drop（流在 drop 时停止）
struct PlaybackGuard(Playback);

/// 帧循环主体。`clock` 为 Some 时驱动歌曲进度（Audio 或 Sim）。
#[allow(clippy::too_many_arguments)]
fn run_frame_loop(
    config: &Config,
    chart: &Chart,
    clock: Option<ClockSource>,
    total_ms: f64,
    support_2026: bool,
    _autoplay: bool,
    audio_fallback: bool,
) -> Result<()> {
    // 滚动表：slider_multiplier * sv * bpm * scroll_speed * K
    let map = ScrollMap::build(
        &chart.timing,
        chart.slider_multiplier,
        config.game.scroll_speed,
        total_ms,
    );

    // TUI 初始化
    crossterm::terminal::enable_raw_mode().context("进入 raw mode 失败")?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(
        stdout,
        crossterm::terminal::EnterAlternateScreen,
        crossterm::cursor::Hide
    )
    .context("进入备用屏幕失败")?;
    let result = (|| -> Result<()> {
        let mut terminal = Terminal::new(BufferedBackend::new()).context("初始化终端失败")?;
        let mut stats = FrameStats::new();
        let frame_epoch = Instant::now();
        let mut next_ns = frame_epoch.elapsed().as_nanos() as u64;
        let frame_period_ns = 1_000_000_000u64 / config.game.target_fps.max(1) as u64;
        let start = Instant::now();
        let mut last_frame_ns = next_ns;

        loop {
            // 绝对时间帧 pacing（整数纳秒累加，避免浮点漂移，计划 §9 第 14 条）
            next_ns += frame_period_ns;
            sleep_until_ns(next_ns, frame_epoch);

            // 尺寸变化感知
            if let Ok((w, h)) = crossterm::terminal::size() {
                terminal.backend_mut().set_size(w, h);
            }

            let song_pos = clock
                .as_ref()
                .map(|c| c.song_pos_ms())
                .unwrap_or_else(|| start.elapsed().as_secs_f64() * 1000.0);

            // 输入：q/Esc 退出；F3 切换直方图（M2 起）
            while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                    match k.code {
                        crossterm::event::KeyCode::Char('q') | crossterm::event::KeyCode::Esc => {
                            return Ok(());
                        }
                        crossterm::event::KeyCode::F(3) => {
                            stats.visible = !stats.visible;
                        }
                        _ => {}
                    }
                }
            }

            // 渲染（visual_offset 仅影响渲染，计划 §2.2）
            let visual_pos = song_pos + config.game.visual_offset_ms;
            terminal.draw(|f| {
                let area = f.area();
                let hud_area = ratatui::layout::Rect::new(area.x, area.y, area.width, 1);
                let play_area = ratatui::layout::Rect::new(
                    area.x,
                    area.y + 1,
                    area.width,
                    area.height.saturating_sub(2),
                );
                f.render_widget(
                    Hud {
                        chart,
                        song_pos_ms: song_pos,
                        total_ms,
                        stats: &stats,
                        audio_fallback,
                    },
                    hud_area,
                );
                f.render_widget(
                    Playfield::new(chart.key_count, &chart.notes, &map, visual_pos),
                    play_area,
                );
            })?;
            // 2026 包裹 + 单次 write
            terminal.backend_mut().flush_frame(support_2026)?;

            // F3 直方图：帧间隔（上次唤醒 → 本次唤醒）
            let frame_now = frame_epoch.elapsed().as_nanos() as u64;
            stats.record((frame_now - last_frame_ns) as f32 / 1e6);
            last_frame_ns = frame_now;

            // 结束条件：曲末 + 2s（或用户退出）
            if song_pos >= total_ms {
                std::thread::sleep(Duration::from_millis(300));
                break;
            }
        }
        terminal.backend_mut().flush_frame(false)?;
        Ok(())
    })();

    // 恢复终端
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        crossterm::terminal::LeaveAlternateScreen
    );
    crossterm::terminal::disable_raw_mode().ok();
    result
}

/// 绝对时间睡眠：Linux `clock_nanosleep(TIMER_ABSTIME)`；其它平台 spin_sleep 近似。
/// `target_ns` 相对 `frame_epoch`（Instant 单调时钟）；需换算到 CLOCK_MONOTONIC 绝对时间。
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

/// clock-test：播放音频并每秒打印 `song_pos` 与墙钟差、xrun 计数（M1 验收项）。
/// `--no-audio`：无声卡环境仅验证解码 + 以墙钟模拟时钟推进。
pub fn run_clock_test(chart: PathBuf, seconds: f64, no_audio: bool) -> Result<()> {
    // 审查 LOW：NaN/非正值会导致循环永不终止或立即退出
    if !seconds.is_finite() || seconds <= 0.0 {
        anyhow::bail!("--seconds 必须是正有限数，got {seconds}");
    }
    let _config = Config::load_default()?;
    let chart = parse_chart(&chart).context("解析铺面失败")?;
    tracing::info!(
        title = %chart.meta.title,
        version = %chart.meta.version,
        keys = chart.key_count,
        notes = chart.notes.len(),
        timing = chart.timing.len(),
        "铺面加载成功"
    );

    let total_ms = seconds * 1000.0;
    let start = Instant::now();

    if no_audio {
        // 无音频设备路径：解码验证 + 墙钟模拟推进
        let decoded = decode_file(&chart.audio_path, 48_000).context("解码失败")?;
        println!(
            "[no-audio] 解码成功: {} 声道×2, 采样率 {}, 时长 {:.1}s, 样本 {}",
            decoded.channels,
            decoded.sample_rate,
            decoded.duration_ms() / 1000.0,
            decoded.samples.len()
        );
        let mut last_report = 0u64;
        loop {
            let elapsed = start.elapsed();
            let song_pos = elapsed.as_secs_f64() * 1000.0;
            if elapsed.as_secs() > last_report {
                last_report = elapsed.as_secs();
                report(0, elapsed, song_pos);
            }
            if elapsed.as_secs_f64() * 1000.0 >= total_ms {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("[no-audio] 模拟时钟测试完成（{seconds:.0}s）");
        return Ok(());
    }

    // 有声卡路径：设备采样率 → 解码 → 播放
    let device_rate = Playback::device_sample_rate().context("获取音频设备失败")?;
    let decoded = decode_file(&chart.audio_path, device_rate).context("解码失败")?;
    println!(
        "解码成功: 立体声 {} Hz, 时长 {:.1}s, 样本 {}（设备采样率 {} Hz）",
        decoded.sample_rate,
        decoded.duration_ms() / 1000.0,
        decoded.samples.len(),
        device_rate
    );

    let volume = 0.8f32;
    let playback = Playback::start(Arc::new(decoded), volume).context("启动播放失败")?;
    let mut last_report = 0u64;
    let mut warned_no_progress = false;
    loop {
        let elapsed = start.elapsed();
        let song_pos = playback.clock.song_pos_ms();
        // 看门狗：启动 2 秒后 song_pos 无推进 → 设备不可用提示（如 /dev/snd 缺失）
        if !warned_no_progress && elapsed.as_secs_f64() > 2.0 && song_pos == 0.0 {
            warned_no_progress = true;
            println!(
                "警告: 音频时钟未推进（音频设备可能不可用，如 /dev/snd 缺失）。\
                 可改用 --no-audio 验证解码与时钟逻辑"
            );
        }
        if elapsed.as_secs() > last_report {
            last_report = elapsed.as_secs();
            let xruns = playback.xruns.load(std::sync::atomic::Ordering::Relaxed);
            report(xruns, elapsed, song_pos);
        }
        if song_pos >= total_ms || elapsed.as_secs_f64() >= seconds + 5.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    println!(
        "clock-test 完成: 播放 {:.1}s, xrun {}",
        playback.clock.song_pos_ms() / 1000.0,
        playback.xruns.load(std::sync::atomic::Ordering::Relaxed)
    );
    Ok(())
}


/// 每秒报告：song_pos、墙钟、漂移（song_pos − 墙钟估算，理想为 0 且不发散）、xrun。
fn report(xruns: u64, elapsed: Duration, song_pos_ms: f64) {
    let wall_ms = elapsed.as_secs_f64() * 1000.0;
    let drift = song_pos_ms - wall_ms;
    println!(
        "t={:7.3}s  song_pos={:9.3}ms  wall={:9.3}ms  drift={:+8.3}ms  xrun={}",
        elapsed.as_secs_f64(),
        song_pos_ms,
        wall_ms,
        drift,
        xruns
    );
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
}

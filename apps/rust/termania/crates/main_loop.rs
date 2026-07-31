//! 主循环（计划 §2.3 / §3.9 main_loop.rs，M2/M3 实现）：
//! 绝对时间帧循环（clock_nanosleep TIMER_ABSTIME，非 Linux 回落 spin_sleep）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::audio::decode::decode_file;
use crate::audio::playback::Playback;
use crate::chart::parser::parse_chart;
use crate::config::Config;

/// 游玩入口：加载配置与铺面 → 初始化音频/输入/渲染 → 帧循环。
/// `autoplay = true` 时主线程生成 autoplay 事件（REVIEW P0-1 合并排序进同一管线）。
pub fn run_play(chart: PathBuf, autoplay: bool) -> Result<()> {
    let _config = Config::load_default()?;
    let _ = (chart, autoplay);
    todo!("M2/M3: 帧循环骨架（pacing/输入/判定/渲染）")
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

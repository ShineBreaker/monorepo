//! term-mania：终端 osu!mania 固定轨道铺面游玩器（Linux-first）。
//!
//! 入口：clap 子命令分发 + tracing 文件日志初始化。
//! 详见仓库根 PLAN.md（里程碑 M0–M6）与 REVIEW.md（实施前审查结论）。

mod audio;
mod autoplay;
mod calibrate;
mod chart;
mod clock_test;
mod config;
mod frame_pacer;
mod input;
mod judge;
mod main_loop;
mod menu;
mod offset;
mod render;
mod replay;
mod util;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

/// 终端 osu!mania 固定轨道铺面游玩器
#[derive(Parser)]
#[command(name = "term-mania", version, about, long_about = None)]
struct Cli {
    /// Ghostty 等终端 2026+增量光标异常时强制每帧清屏重绘（计划 §3.9 / M6）
    #[arg(long, global = true)]
    full_redraw: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 游玩指定铺面（真人输入）
    Play {
        /// 铺面文件路径（.osu）
        chart: PathBuf,
        /// 输入后端覆盖：auto | kitty | evdev（默认用 config.toml [input] backend）
        #[arg(long)]
        input_backend: Option<String>,
    },
    /// 播放并自动游玩（autoplay 合成输入，走同一判定管线）
    Autoplay {
        /// 铺面文件路径（.osu）
        chart: PathBuf,
    },
    /// 音频时钟校准测试：打印 song_pos 与墙钟差、xrun 计数
    ClockTest {
        /// 铺面文件路径（.osu），取其音频
        chart: PathBuf,
        /// 测试时长（秒）
        #[arg(long, default_value_t = 30.0)]
        seconds: f64,
        /// 无声卡环境：仅验证解码，以墙钟模拟时钟推进
        #[arg(long)]
        no_audio: bool,
    },
    /// 回放 .tmr 输入录制文件
    Replay {
        /// 回放文件路径（.tmr）
        file: PathBuf,
    },
    /// 选曲菜单：扫描目录下的铺面并游玩（不做音频预览，计划 §8 第 4 条）
    Menu {
        /// 扫描目录（默认当前目录）
        dir: Option<PathBuf>,
    },
    /// offset 校准：跟拍按键统计偏差 → 建议 audio_offset → 一键写入 config.toml
    ///（也可在游玩中用 `-`/`=` 微调，看 HUD 的 dev 均值；offset 负值合法）
    Calibrate {
        /// 节拍 BPM（默认 120）
        #[arg(long, default_value_t = 120.0)]
        bpm: f64,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    init_logging()?;
    match cli.command {
        Command::Play {
            chart,
            input_backend,
        } => main_loop::run_play(chart, false, input_backend, cli.full_redraw),
        Command::Autoplay { chart } => main_loop::run_play(chart, true, None, cli.full_redraw),
        Command::ClockTest {
            chart,
            seconds,
            no_audio,
        } => clock_test::run_clock_test(chart, seconds, no_audio),
        Command::Replay { file } => replay::run(file),
        Command::Menu { dir } => {
            menu::run_menu(dir.unwrap_or_else(|| PathBuf::from(".")), cli.full_redraw)
        }
        Command::Calibrate { bpm } => calibrate::run_calibrate(bpm, cli.full_redraw),
    }
}

/// tracing 文件日志：依次尝试 `$XDG_STATE_HOME/term-mania` → 当前目录 `term-mania/`
/// → `/tmp/term-mania`；全部不可写则降级 stderr（日志不得阻断游玩，计划 §1 日志选型）。
fn init_logging() -> Result<()> {
    let candidates = [
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .map(|p| p.join("term-mania")),
        Some(PathBuf::from("term-mania")),
        Some(PathBuf::from("/tmp/term-mania")),
    ];
    for dir in candidates.into_iter().flatten() {
        if std::fs::create_dir_all(&dir).is_err() {
            tracing::warn!(path = %dir.display(), "日志目录不可写，尝试下一候选");
            continue;
        }
        // create_dir_all 对「已存在的只读目录」也返回 Ok——需实际写探针文件验证
        //（否则 rolling::daily 初始化时建文件失败会 panic，日志不得阻断游玩）
        let probe = dir.join(".tm-write-probe");
        if std::fs::write(&probe, b"").is_err() {
            tracing::warn!(path = %dir.display(), "日志目录只读，尝试下一候选");
            continue;
        }
        let _ = std::fs::remove_file(&probe);
        let file = tracing_appender::rolling::daily(&dir, "term-mania.log");
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_writer(file)
            .with_ansi(false)
            .init();
        tracing::info!(path = %dir.display(), "logging initialized");
        return Ok(());
    }
    // 全部失败：stderr 降级（TUI 未接管 stderr 前可用）
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_ansi(false)
        .init();
    tracing::warn!("日志文件不可写，降级到 stderr");
    Ok(())
}

//! 主循环（计划 §2.3 / §3.9 main_loop.rs）：
//! 绝对时间帧循环（Linux `clock_nanosleep` TIMER_ABSTIME 整数纳秒累加；
//! 非 Linux 回落 `spin_sleep`）；F3 帧时间直方图；q/Esc 退出。
//!
//! M3 起：输入线程（Kitty/evdev）经 SPSC ringbuf 供给真人事件；autoplay 事件
//! 由主线程到点生成；两者 `drain + 合并` 按 song_time 稳定排序后进**同一 Judge 管线**
//! （REVIEW P0-1：主线程只消费 ringbuf、不生产）。

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ratatui::Terminal;
use ratatui::backend::Backend as _;

use crate::audio::decode::decode_file;
use crate::audio::playback::Playback;
use crate::chart::model::{Chart, NoteKind};
use crate::chart::parser::parse_chart;
use crate::chart::scroll::ScrollMap;
use crate::config::Config;
use crate::input::{self, ControlEvent, InputThread, SongClock};
use crate::judge::{Judge, JudgeEvent};
use crate::render::backend::{probe_2026, BufferedBackend};
use crate::render::hud::{FrameStats, Hud, JudgementBubble, SIDE_PANEL_W};
use crate::render::playfield::Playfield;
use crate::replay::Recorder;

use ringbuf::traits::*;

/// 时钟源：音频采样时钟（权威）或墙钟模拟（无声卡降级）。
/// 两者都实现 `SongClock`，输入线程换算统一。
struct SimClock {
    /// 暂停状态：`base_ms`（已累计进度）+ `resume_at`（最近恢复时刻）
    state: Mutex<SimState>,
}

struct SimState {
    base_ms: f64,
    resume_at: Instant,
    paused: bool,
}

impl SimClock {
    fn new() -> Self {
        Self::from_ms(0.0)
    }

    /// 从已有歌曲进度续跑（音频时钟冻结降级用：保留当前 song_pos）。
    fn from_ms(base_ms: f64) -> Self {
        Self {
            state: Mutex::new(SimState {
                base_ms,
                resume_at: Instant::now(),
                paused: false,
            }),
        }
    }

    fn pause(&self) {
        let mut st = self.state.lock().unwrap();
        if !st.paused {
            st.base_ms += st.resume_at.elapsed().as_secs_f64() * 1000.0;
            st.paused = true;
        }
    }

    fn resume(&self) {
        let mut st = self.state.lock().unwrap();
        if st.paused {
            st.resume_at = Instant::now();
            st.paused = false;
        }
    }
}

impl SongClock for SimClock {
    fn song_pos_ms(&self) -> f64 {
        let st = self.state.lock().unwrap();
        if st.paused {
            st.base_ms
        } else {
            st.base_ms + st.resume_at.elapsed().as_secs_f64() * 1000.0
        }
    }

    /// 墙钟模拟：事件墙钟 = 歌曲时间（1:1，同一基准）。
    fn wall_to_song_ms(&self, wall: Instant) -> f64 {
        let st = self.state.lock().unwrap();
        if st.paused {
            return st.base_ms; // 暂停期间输入换算冻结（主线程也会丢弃事件，双保险）
        }
        st.base_ms + wall.duration_since(st.resume_at).as_secs_f64() * 1000.0
    }
}

/// 游玩入口：加载配置与铺面 → 初始化音频（失败降级墙钟）→ 帧循环。
/// `autoplay = true` 时主线程到点生成 autoplay 事件并入同一判定管线。
pub fn run_play(chart_path: PathBuf, autoplay: bool, input_backend_override: Option<String>, full_redraw: bool) -> Result<()> {
    let mut config = Config::load_default()?;
    if let Some(b) = input_backend_override {
        config.input.backend = b;
    }
    let chart = parse_chart(&chart_path).context("解析铺面失败")?;
    tracing::info!(
        title = %chart.meta.title,
        version = %chart.meta.version,
        keys = chart.key_count,
        notes = chart.notes.len(),
        autoplay,
        "开始游玩"
    );

    // 最小尺寸校验（计划 §3.9：不足则报错退出；三列布局需要左右面板 + 轨道）
    let (cols, rows) = crossterm::terminal::size().context("获取终端尺寸失败")?;
    let need_cols = SIDE_PANEL_W * 2 + Playfield::width_needed(chart.key_count);
    if cols < need_cols || rows < 24 {
        anyhow::bail!(
            "终端尺寸不足: 需要 ≥{need_cols} 列 × 24 行，当前 {cols}×{rows}（4K 至少 {} 列，7K 至少 {} 列）",
            SIDE_PANEL_W * 2 + Playfield::width_needed(4),
            SIDE_PANEL_W * 2 + Playfield::width_needed(7),
        );
    }

    let total_ms = chart
        .notes
        .iter()
        .map(|n| match n.kind {
            NoteKind::Hold { end_time } => end_time,
            _ => n.time,
        })
        .fold(0.0, f64::max)
        + 2000.0; // 曲末 + 2s 收尾

    // 音频：优先设备采样率播放（含 hitsound 混音）；失败降级墙钟模拟
    let support_2026 = probe_2026();
    tracing::info!(support_2026, "终端能力探测");
    if let Ok(device_rate) = Playback::device_sample_rate() {
        // hitsound 样本加载（重采样到设备采样率）
        let bank = match crate::audio::hitsound::load_bank(
            &chart.dir,
            &chart.meta.audio_filename,
            device_rate,
        ) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(err = %e, "hitsound 加载失败，静默");
                crate::audio::hitsound::HitsoundBank::empty()
            }
        };
        tracing::info!(samples = bank.len(), "hitsound 样本数");
        let (trigger_tx, trigger_rx) = ringbuf::HeapRb::new(64).split();
        let mut mixer = crate::audio::mixer::Mixer::new(trigger_rx);
        mixer.set_bank(Arc::new(bank.samples().to_vec()));
        let mixer = Arc::new(Mutex::new(mixer));
        match decode_file(&chart.audio_path, device_rate)
            .context("解码音频失败")
            .and_then(|d| {
                Playback::start_with_mixer(
                    Arc::new(d),
                    (config.game.volume_music * config.game.volume_master) as f32,
                    Arc::clone(&mixer),
                )
                .context("启动音频失败")
            }) {
            Ok(pb) => {
                let clock: Arc<dyn SongClock> = Arc::clone(&pb.clock) as Arc<dyn SongClock>;
                // Playback 持有流，必须活过整个循环
                let guard = PlaybackGuard(pb);
                return run_frame_loop(
                    &config,
                    &chart,
                    clock,
                    total_ms,
                    support_2026,
                    autoplay,
                    false,
                    Some(&guard.0),
                    Some(mixer),
                    Some(Arc::new(bank)),
                    Some(trigger_tx),
                    chart_path.as_path(),
                    full_redraw,
                );
            }
            Err(e) => {
                tracing::warn!(err = %e, "音频不可用，降级墙钟模拟时钟");
            }
        }
    } else {
        tracing::warn!("无音频设备，降级墙钟模拟时钟");
    }
    let clock: Arc<dyn SongClock> = Arc::new(SimClock::new());
    run_frame_loop(
        &config,
        &chart,
        clock,
        total_ms,
        support_2026,
        autoplay,
        true,
        None,
        None,
        None,
        None,
        chart_path.as_path(),
        full_redraw,
    )
}

/// 持有 cpal 流防止 drop（流在 drop 时停止）
struct PlaybackGuard(Playback);

/// 帧循环主体。`clock` 驱动歌曲进度（Audio 或 Sim）；
/// 音频时钟冻结（无声卡/虚拟设备回调不触发）时自动降级墙钟模拟并续跑（体验兜底）。
/// `playback`：音频会话（暂停用）；`mixer`：hitsound 混音器；`bank`：样本表；
/// `trigger_tx`：游戏线程 → 音频回调的触发 SPSC；`chart_path`：铺面路径（.tmr 头部）。
#[allow(clippy::too_many_arguments)]
fn run_frame_loop(
    config: &Config,
    chart: &Chart,
    clock: Arc<dyn SongClock>,
    total_ms: f64,
    support_2026: bool,
    autoplay: bool,
    mut audio_fallback: bool,
    playback: Option<&Playback>,
    mixer: Option<Arc<Mutex<crate::audio::mixer::Mixer>>>,
    bank: Option<Arc<crate::audio::hitsound::HitsoundBank>>,
    mut trigger_tx: Option<ringbuf::HeapProd<crate::audio::hitsound::Trigger>>,
    chart_path: &Path,
    full_redraw: bool,
) -> Result<()> {
    let mut clock = clock;
    // 音频时钟健康检查：cpal 在无声卡/虚拟设备环境可能回调不触发（song_pos 冻结）。
    // 冻结 >2s 且未到曲末 → 降级墙钟模拟（保留进度续跑），保证可玩。
    let mut audio_stalled = false;
    let mut last_pos_change: Option<(f64, Instant)> = None;
    // 滚动表：slider_multiplier * sv * bpm * scroll_speed * K
    let map = ScrollMap::build(
        &chart.timing,
        chart.slider_multiplier,
        config.game.scroll_speed,
        total_ms,
    );

    // 判定引擎（audio_offset 在 Judge 侧加，计划 §9 第 4 条）
    let windows_override = config.windows.map(|w| crate::judge::windows::WindowsOverride {
        max: w.max,
        n300: w.n300,
        n200: w.n200,
        n100: w.n100,
        n50: w.n50,
        miss: w.miss,
    });
    let mut judge = Judge::new(
        chart.key_count,
        chart.od,
        windows_override,
        config.game.ln_release_leniency_ms,
    );
    judge.load_chart(&chart.notes);

    // 控制通道（q/Esc/F3；真人模式由输入线程供给，autoplay 模式主循环直读）
    let controls: Arc<Mutex<std::collections::VecDeque<ControlEvent>>> =
        Arc::new(Mutex::new(std::collections::VecDeque::new()));

    // 输入线程（真人模式）：evdev/Kitty 后端 → SPSC ringbuf
    let mut input_thread: Option<InputThread> = None;
    let mut kitty_ok = false;
    if !autoplay {
        let lanes = key_lanes(&config.keys, chart.key_count);
        let key_map: Vec<(crossterm::event::KeyCode, u8)> = lanes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| input::parse_key(s).map(|c| (c, i as u8)))
            .collect();
        if key_map.len() != chart.key_count as usize {
            anyhow::bail!(
                "键位配置不完整: {}/{} 个 lane 有键（config.toml [keys]）",
                key_map.len(),
                chart.key_count
            );
        }
        // 后端选择：config.input.backend = auto | kitty | evdev（计划 §3.8 / M5）
        let mut backend: Option<Box<dyn input::InputBackend + Send>> = None;
        #[cfg(feature = "evdev")]
        {
            let want_evdev = match config.input.backend.as_str() {
                "evdev" => true,
                "kitty" => false,
                _ => true, // auto：尝试 evdev，失败回落 Kitty
            };
            if want_evdev {
                match crate::input::evdev::open_keyboard(&key_map) {
                    Ok(b) => {
                        tracing::info!("使用 evdev 输入后端");
                        backend = Some(Box::new(b));
                    }
                    Err(e) => {
                        // 权限失败指引 + 回落 Kitty（计划 §3.8）
                        tracing::warn!(err = %e, "evdev 打开失败，回落 Kitty");
                    }
                }
            }
        }
        #[cfg(not(feature = "evdev"))]
        if config.input.backend.as_str() == "evdev" {
            tracing::warn!("未以 --features evdev 构建，evdev 后端不可用，使用 Kitty");
        }
        if backend.is_none() {
            kitty_ok = crate::input::kitty::probe_and_enable();
            backend = Some(Box::new(crate::input::kitty::KittyBackend::new(
                key_map,
                Arc::clone(&controls),
            )));
        }
        input_thread =
            Some(InputThread::start(backend.unwrap(), Arc::clone(&clock), Arc::clone(&controls)));
    }

    // autoplay 事件流（M3 起进同一判定管线）
    let auto_events = autoplay.then(|| crate::autoplay::plan_events(chart));
    let mut auto_cursor = 0usize;

    // 回放录制（M3 接口；M6 落盘 .tmr）
    let mut recorder = Recorder::new();
    recorder.set_chart(chart_path.to_path_buf());

    // hitsound 音量
    let hitsound_volume = (config.game.volume_hitsound * config.game.volume_master) as f32;
    let hitsound_volume = if audio_fallback { 0.0 } else { hitsound_volume };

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
        let mut last_frame_ns = next_ns;
        // 判定字队列（HUD 显示最近 3 个，0.8s 衰减）
        let mut recent_judgements: std::collections::VecDeque<(JudgeEvent, f64)> =
            std::collections::VecDeque::new();
        let audio_offset = config.game.audio_offset_ms;
        // 暂停状态（计划 §2.2：停音频 + 冻结映射 + 丢弃输入）
        let mut paused = false;
        // 结算原因（loop 表达式携带）：(rank, is_fail)
        let result_rank: Option<(String, bool)> = loop {
            // 绝对时间帧 pacing（整数纳秒累加，避免浮点漂移，计划 §9 第 14 条）
            next_ns += frame_period_ns;
            sleep_until_ns(next_ns, frame_epoch);

            // 尺寸变化感知
            if let Ok((w, h)) = crossterm::terminal::size() {
                terminal.backend_mut().set_size(w, h);
            }

            let song_pos = clock.song_pos_ms();

            // 控制事件：q 退出；Esc 暂停/恢复；F3 切换直方图
            let mut ctl = Vec::new();
            if let Some(it) = &mut input_thread {
                it.poll_controls(&mut ctl);
            } else {
                // autoplay 模式：无输入线程竞争，主循环直读 crossterm
                while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                    if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                        match k.code {
                            crossterm::event::KeyCode::Char('q') => ctl.push(ControlEvent::Quit),
                            crossterm::event::KeyCode::Esc => ctl.push(ControlEvent::Pause),
                            crossterm::event::KeyCode::F(3) => {
                                ctl.push(ControlEvent::ToggleStats)
                            }
                            _ => {}
                        }
                    }
                }
            }
            let mut quit = false;
            for c in ctl {
                match c {
                    ControlEvent::Quit => quit = true,
                    ControlEvent::ToggleStats => stats.visible = !stats.visible,
                    ControlEvent::Pause => {
                        paused = !paused;
                        if paused {
                            clock.pause();
                            if let Some(pb) = playback {
                                let _ = pb.pause();
                            }
                            tracing::info!("暂停");
                        } else {
                            clock.resume();
                            if let Some(pb) = playback {
                                let _ = pb.resume();
                            }
                            tracing::info!("恢复");
                        }
                    }
                }
            }
            if quit {
                break None;
            }

            if !paused {
                // 音频时钟健康检查（仅音频路径 + 未降级）：song_pos 推进速率异常
                // （冻结或 <40% 墙钟——无声卡/虚拟设备回调不触发或节奏畸形的兜底）
                // → 降级墙钟模拟（保留进度续跑），保证可玩。每 5s 采样一次。
                if !audio_fallback && !audio_stalled {
                    match last_pos_change {
                        Some((lp, t)) => {
                            let elapsed = t.elapsed().as_secs_f64();
                            if elapsed >= 5.0 {
                                let delta = song_pos - lp;
                                // 阈值 0.85：推进 <85% 墙钟即视为时钟异常（真实音频时钟偏差 <15%）
                                if delta < elapsed * 1000.0 * 0.85 && song_pos < total_ms {
                                    tracing::warn!(
                                        song_pos,
                                        delta_ms = delta,
                                        "音频时钟推进异常（设备回调未触发/节奏畸形），降级墙钟模拟时钟"
                                    );
                                    clock = Arc::new(SimClock::from_ms(song_pos));
                                    audio_stalled = true;
                                    audio_fallback = true;
                                }
                                last_pos_change = Some((song_pos, Instant::now()));
                            }
                        }
                        None => {
                            last_pos_change = Some((song_pos, Instant::now()));
                        }
                    }
                }
                // 事件合并：真人 drain + autoplay 到点注入 → 稳定排序（§3.4 第 1 条）
                let mut events: Vec<input::InputEvent> = Vec::new();
                if let Some(it) = &mut input_thread {
                    it.drain(&mut events);
                    let overflows = it.overflows.load(Ordering::Relaxed);
                    if overflows > 0 {
                        tracing::warn!(overflows, "输入 ringbuf 溢出");
                    }
                }
                if let Some(ae) = &auto_events {
                    events
                        .extend(crate::autoplay::due(ae, &mut auto_cursor, song_pos, audio_offset));
                }
                events.sort_by(|a, b| {
                    a.song_time_ms
                        .partial_cmp(&b.song_time_ms)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.lane.cmp(&b.lane))
                });

                // 同一 Judge 管线（架构铁律）
                for ev in &events {
                    recorder.record(*ev);
                    if let Some(je) = judge.handle_event(*ev, audio_offset) {
                        fire_hitsound(&je, &bank, &mut trigger_tx, hitsound_volume);
                        recent_judgements.push_back((je, song_pos));
                    }
                }
                for je in judge.miss_scan(song_pos + audio_offset) {
                    recent_judgements.push_back((je, song_pos));
                }
                while recent_judgements
                    .front()
                    .is_some_and(|(_, t)| song_pos - t > 800.0)
                {
                    recent_judgements.pop_front();
                }

                // Fail 检查（计划 §3.5：hp == 0 → Fail；autoplay 回归可关）
                if config.game.fail_enabled && judge.score().hp <= 0.0 {
                    break Some((rank(judge.score(), true), true));
                }
            }

            // 渲染（visual_offset 仅影响渲染，计划 §2.2；暂停时冻结画面）
            if full_redraw {
                terminal.backend_mut().clear()?; // Ghostty 2026+增量异常兜底（§3.9）
            }
            let visual_pos = song_pos + config.game.visual_offset_ms;
            terminal.draw(|f| {
                let area = f.area();
                // 三列布局（text_art 草图）：左状态列 + 中列轨道 + 右状态列
                let center = ratatui::layout::Rect::new(
                    area.x + SIDE_PANEL_W,
                    area.y,
                    area.width.saturating_sub(SIDE_PANEL_W * 2),
                    area.height,
                );
                f.render_widget(
                    Hud {
                        chart,
                        song_pos_ms: song_pos,
                        total_ms,
                        stats: &stats,
                        audio_fallback,
                        kitty_ok,
                        score: judge.score(),
                        recent_judgements: &recent_judgements,
                        paused,
                        hitsound_delay_ms: mixer
                            .as_ref()
                            .map(|m| {
                                m.lock()
                                    .unwrap()
                                    .last_trigger_delay_ns
                                    .load(Ordering::Relaxed) as f64
                                    / 1e6
                            })
                            .unwrap_or(0.0),
                    },
                    area,
                );
                f.render_widget(
                    Playfield::new(chart.key_count, &chart.notes, &map, visual_pos),
                    center,
                );
                // 判定字气泡：判定线上方轨道中央
                f.render_widget(
                    JudgementBubble {
                        recent_judgements: &recent_judgements,
                    },
                    center,
                );
                // 暂停覆盖（计划 §2.2：HUD 明示）
                if paused {
                    let mid = (area.width / 2).saturating_sub(3);
                    let mid_y = area.y + area.height / 2;
                    let text = "⏸ PAUSED (Esc 继续)";
                    for (i, ch) in text.chars().enumerate() {
                        let x = mid + i as u16;
                        if x < area.width {
                            f.buffer_mut()[(x, mid_y)].set_symbol(&ch.to_string());
                        }
                    }
                }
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
                break Some((rank(judge.score(), false), false));
            }
        };

        // 录制落盘（.tmr）：replays/<artist> - <title> - <version>-<ts>.tmr
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let fname = format!(
            "replays/{} - {} - {}-{ts}.tmr",
            sanitize_filename(&chart.meta.artist),
            sanitize_filename(&chart.meta.title),
            sanitize_filename(&chart.meta.version)
        );
        if !recorder.is_empty() {
            recorder.save(Path::new(&fname))?;
        }

        // 结算屏（M4）：判定计数 / ACC / 分数 / 评级；q/Esc/任意键退出
        if let Some((r, is_fail)) = result_rank {
            let s = judge.score();
            loop {
                // 控制事件（退出结算屏）
                let mut ctl = Vec::new();
                if let Some(it) = &mut input_thread {
                    it.poll_controls(&mut ctl);
                } else {
                    while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                        if let crossterm::event::Event::Key(_) = crossterm::event::read()? {
                            ctl.push(ControlEvent::Quit);
                        }
                    }
                }
                if !ctl.is_empty() {
                    break;
                }
                terminal.draw(|f| {
                    let area = f.area();
                    let lines = [
                        format!(
                            "{} {}",
                            if is_fail { "FAILED" } else { "CLEAR" },
                            r
                        ),
                        format!("ACC {:.2}%   分数 {}", s.acc() * 100.0, s.score_v2()),
                        format!(
                            "MAX {}   300 {}   200 {}   100 {}   50 {}   MISS {}",
                            s.n_max, s.n_300, s.n_200, s.n_100, s.n_50, s.n_miss
                        ),
                        format!("combo {}/{}   （q 或任意键退出）", s.combo, s.max_combo),
                    ];
                    for (i, line) in lines.iter().enumerate() {
                        let y = area.y + area.height / 2 - 2 + i as u16;
                        if y >= area.bottom() {
                            break;
                        }
                        for (j, ch) in line.chars().enumerate() {
                            let x = (area.width / 2).saturating_sub(line.chars().count() as u16 / 2)
                                + j as u16;
                            if x < area.width {
                                f.buffer_mut()[(x, y)].set_symbol(&ch.to_string());
                            }
                        }
                    }
                })?;
                terminal.backend_mut().flush_frame(support_2026)?;
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        terminal.backend_mut().flush_frame(false)?;
        // 结算摘要（stdout，终端恢复后可见）
        let s = judge.score();
        println!(
            "结算: ACC {:.2}%  分数 {}  MAX {}  300 {}  200 {}  100 {}  50 {}  MISS {}  combo {}/{}",
            s.acc() * 100.0,
            s.score_v2(),
            s.n_max,
            s.n_300,
            s.n_200,
            s.n_100,
            s.n_50,
            s.n_miss,
            s.combo,
            s.max_combo,
        );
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

/// 命中事件 → hitsound 触发（样本存在则播，否则静默；计划 0.3 Non-Goals）。
fn fire_hitsound(
    je: &JudgeEvent,
    bank: &Option<Arc<crate::audio::hitsound::HitsoundBank>>,
    trigger_tx: &mut Option<ringbuf::HeapProd<crate::audio::hitsound::Trigger>>,
    volume: f32,
) {
    let (Some(bank), Some(tx)) = (bank, trigger_tx) else {
        return;
    };
    let JudgeEvent::Hit { hitsound, .. } = je else {
        return;
    };
    let Some(sample_id) = bank.id_for(hitsound) else {
        return; // 无样本：静默
    };
    let wall_ns = mono_now_ns();
    let _ = tx.try_push(crate::audio::hitsound::Trigger {
        sample_id,
        volume,
        wall_ns,
    });
}

/// 单调时钟纳秒（触发延迟统计基准）。
fn mono_now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// 评级（简化）：SS/S/A/B/C/D；Fail 恒为 F。
fn rank(s: &crate::judge::score::ScoreState, is_fail: bool) -> String {
    if is_fail {
        return "F".into();
    }
    let acc = s.acc();
    if acc >= 1.0 && s.n_miss == 0 {
        "SS".into()
    } else if acc >= 0.95 {
        "S".into()
    } else if acc >= 0.90 {
        "A".into()
    } else if acc >= 0.80 {
        "B".into()
    } else if acc >= 0.70 {
        "C".into()
    } else {
        "D".into()
    }
}

/// 文件名安全化（.tmr 落盘用）：替换路径分隔符与非法字符。
fn sanitize_filename(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// 按键配置：4K/7K 取对应表；其它列数用 4K 表截断/循环补足。
fn key_lanes(keys: &crate::config::KeysConfig, key_count: u8) -> Vec<String> {
    let base = if key_count <= 4 {
        &keys.k4.lanes
    } else {
        &keys.k7.lanes
    };
    let mut out = base[..base.len().min(key_count as usize)].to_vec();
    // 列数超出配置：循环补足
    let mut i = 0;
    while out.len() < key_count as usize {
        out.push(base[i % base.len()].clone());
        i += 1;
    }
    out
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
            let xruns = playback.xruns.load(Ordering::Relaxed);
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
        playback.xruns.load(Ordering::Relaxed)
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

/// 菜单条目元信息（解析失败为 None，仍可列出）。
type ChartMetaBrief = (Option<String>, Option<String>, Option<String>, Option<u8>);

/// 选曲菜单（计划 M6 / §8 第 4 条）：扫描目录递归 *.osu，列表显示元信息，
/// ↑/↓ 选择、Enter 游玩、q 退出；不做音频预览。
pub fn run_menu(dir: PathBuf, full_redraw: bool) -> Result<()> {
    let mut charts: Vec<(PathBuf, String)> = Vec::new();
    collect_osu(&dir, &mut charts)?;
    if charts.is_empty() {
        anyhow::bail!("目录 {} 下未找到 .osu 铺面", dir.display());
    }
    // 解析元信息（失败标记，不阻塞列出）
    let metas: Vec<ChartMetaBrief> = charts
        .iter()
        .map(|(p, _)| match parse_chart(p) {
            Ok(c) => (
                Some(c.meta.artist),
                Some(c.meta.title),
                Some(c.meta.version),
                Some(c.key_count),
            ),
            Err(_) => (None, None, None, None),
        })
        .collect();

    // TUI 列表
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
        let support_2026 = probe_2026();
        let mut selected = 0usize;
        loop {
            // 尺寸感知
            if let Ok((w, h)) = crossterm::terminal::size() {
                terminal.backend_mut().set_size(w, h);
            }
            terminal.draw(|f| {
                let area = f.area();
                let title = format!(
                    "选曲（{} 张）   ↑/↓ 选择  Enter 游玩  q 退出",
                    charts.len()
                );
                for (i, ch) in title.chars().enumerate() {
                    let x = i as u16;
                    if x < area.width {
                        f.buffer_mut()[(x, area.y)].set_symbol(&ch.to_string());
                    }
                }
                // 可见窗口：从 selected 附近开始
                let win_h = (area.height as usize).saturating_sub(2);
                let start = selected.saturating_sub(win_h / 2);
                for row in 0..win_h {
                    let idx = start + row;
                    if idx >= charts.len() {
                        break;
                    }
                    let (artist, title, version, keys) = &metas[idx];
                    let line = match (artist, title, version, keys) {
                        (Some(a), Some(t), Some(v), Some(k)) => format!("{a} - {t} [{v}]  {k}K"),
                        _ => format!("（无法解析）{}", charts[idx].1),
                    };
                    let y = area.y + 1 + row as u16;
                    if y >= area.bottom() {
                        break;
                    }
                    let prefix = if idx == selected { "▶ " } else { "  " };
                    let text = format!("{prefix}{line}");
                    for (j, ch) in text.chars().enumerate() {
                        let x = j as u16;
                        if x < area.width {
                            f.buffer_mut()[(x, y)].set_symbol(&ch.to_string());
                        }
                    }
                }
            })?;
            terminal.backend_mut().flush_frame(support_2026)?;

            // 按键：↑/↓/Enter/q（菜单无输入线程，主循环直读）
            let mut action: Option<usize> = None; // Some(idx) = 游玩
            let mut quit = false;
            while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                    match k.code {
                        crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Char('k') => {
                            selected = selected.saturating_sub(1);
                        }
                        crossterm::event::KeyCode::Down | crossterm::event::KeyCode::Char('j') => {
                            selected = (selected + 1).min(charts.len() - 1);
                        }
                        crossterm::event::KeyCode::Enter => action = Some(selected),
                        crossterm::event::KeyCode::Char('q')
                        | crossterm::event::KeyCode::Esc => quit = true,
                        _ => {}
                    }
                }
            }
            if quit {
                break;
            }
            if let Some(idx) = action {
                let path = charts[idx].0.clone();
                // 退出菜单 TUI，进入游玩
                let _ = crossterm::execute!(
                    std::io::stdout(),
                    crossterm::cursor::Show,
                    crossterm::terminal::LeaveAlternateScreen
                );
                crossterm::terminal::disable_raw_mode().ok();
                return run_play(path, false, None, full_redraw);
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        Ok(())
    })();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        crossterm::terminal::LeaveAlternateScreen
    );
    crossterm::terminal::disable_raw_mode().ok();
    result
}

/// 递归收集目录下 .osu 文件（相对路径展示名）。
fn collect_osu(dir: &Path, out: &mut Vec<(PathBuf, String)>) -> Result<()> {
    let entries = std::fs::read_dir(dir)
        .with_context(|| format!("读取目录失败: {}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_osu(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("osu"))
        {
            let display = path
                .strip_prefix(".")
                .unwrap_or(&path)
                .display()
                .to_string();
            out.push((path, display));
        }
    }
    Ok(())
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

    #[test]
    fn key_lanes_4k_and_7k() {
        let keys = Config::default().keys;
        assert_eq!(key_lanes(&keys, 4), vec!["d", "f", "j", "k"]);
        assert_eq!(key_lanes(&keys, 7).len(), 7);
        assert_eq!(key_lanes(&keys, 7)[3], "space");
        // 8K 超出配置：循环补足
        assert_eq!(key_lanes(&keys, 8).len(), 8);
        assert_eq!(key_lanes(&keys, 8)[7], "s");
    }

    #[test]
    fn sim_clock_tracks_wall() {
        let c = SimClock::new();
        std::thread::sleep(Duration::from_millis(50));
        let pos = c.song_pos_ms();
        assert!((49.0..500.0).contains(&pos), "50ms 后 song_pos 应 ≈50，实际 {pos}");
        // wall→song 1:1
        let wall = Instant::now();
        let song = c.wall_to_song_ms(wall);
        assert!((song - c.song_pos_ms()).abs() < 5.0);
    }
}

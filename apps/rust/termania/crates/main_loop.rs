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
use ratatui::backend::Backend as _;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Terminal;

use crate::audio::decode::decode_file;
use crate::audio::playback::Playback;
use crate::chart::model::{Chart, NoteKind};
use crate::chart::parser::parse_chart;
use crate::chart::scroll::ScrollMap;
use crate::config::Config;
use crate::input::{self, ControlEvent, InputThread, SongClock};
use crate::judge::{Judge, JudgeEvent};
use crate::render::backend::{probe_2026, BufferedBackend};
use crate::render::hud::{Bg, FrameStats, Hud, JudgementBubble, COMBO_TOP_H, SIDE_PANEL_W};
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

/// 单次尝试的音频资源。重试时整体重建 → 音乐从 0 重播、且旧流随 guard drop 停止（杜绝双流）。
struct AudioAttempt {
    clock: Arc<dyn SongClock>,
    playback: Playback,
    bank: Arc<crate::audio::hitsound::HitsoundBank>,
    trigger_tx: ringbuf::HeapProd<crate::audio::hitsound::Trigger>,
    /// 最近 hitsound 触发延迟（ns）：独立原子句柄，渲染读取不锁 mixer
    delay_ns: Arc<std::sync::atomic::AtomicU64>,
}

/// 尝试构建音频会话；任一步失败返回 None（调用方降级墙钟模拟）。
fn try_build_audio(chart: &Chart, config: &Config) -> Option<AudioAttempt> {
    let device_rate = match Playback::device_sample_rate() {
        Ok(r) => r,
        Err(_) => {
            tracing::warn!("无音频设备，降级墙钟模拟时钟");
            return None;
        }
    };
    let bank = match crate::audio::hitsound::load_bank(
        &chart.dir,
        &chart.meta.audio_filename,
        device_rate,
    ) {
        Ok(b) => Arc::new(b),
        Err(e) => {
            tracing::warn!(err = %e, "hitsound 加载失败，静默");
            Arc::new(crate::audio::hitsound::HitsoundBank::empty())
        }
    };
    tracing::info!(samples = bank.len(), "hitsound 样本数");
    let (trigger_tx, trigger_rx) = ringbuf::HeapRb::new(64).split();
    let mut mixer = crate::audio::mixer::Mixer::new(trigger_rx);
    mixer.set_bank(Arc::new(bank.samples().to_vec()));
    let mixer = Arc::new(Mutex::new(mixer));
    let delay_ns = mixer.lock().unwrap().delay_handle(); // 渲染读延迟不锁 mixer（消除每帧锁竞争）
    let decoded = match decode_file(&chart.audio_path, device_rate) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(err = %e, "解码音频失败，降级墙钟模拟时钟");
            return None;
        }
    };
    let playback = match Playback::start_with_mixer(
        Arc::new(decoded),
        (config.game.volume_music * config.game.volume_master) as f32,
        Arc::clone(&mixer),
    ) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(err = %e, "启动音频失败，降级墙钟模拟时钟");
            return None;
        }
    };
    let clock: Arc<dyn SongClock> = Arc::clone(&playback.clock) as Arc<dyn SongClock>;
    Some(AudioAttempt {
        clock,
        playback,
        bank,
        trigger_tx,
        delay_ns,
    })
}

/// 帧循环返回：Done=正常结束/退出（结算屏已处理）；Retry=请求重开本谱。
#[derive(PartialEq, Eq)]
pub enum RunResult {
    Done,
    Retry,
}

/// 帧主循环的退出原因（run_frame_loop 内部）。
enum FrameExit {
    /// q / 3：退出（不弹结算）
    Quit,
    /// 曲终或 hp 归零：弹结算（rank, is_fail）
    End(String, bool),
    /// r / 2（暂停菜单）：重开本谱
    Retry,
}

/// 游玩入口：加载配置与铺面 → 初始化音频（失败降级墙钟）→ 帧循环。
/// `autoplay = true` 时主线程到点生成 autoplay 事件并入同一判定管线。
///
/// 外层 `loop` 支撑「重试」：每次尝试重建音频/时钟；Retry 时 guard 在迭代末 drop
/// （旧音频流停止）后 `continue`，从 0 重播，绝不会双流叠加。
pub fn run_play(
    chart_path: PathBuf,
    autoplay: bool,
    input_backend_override: Option<String>,
    full_redraw: bool,
) -> Result<()> {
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

    let support_2026 = probe_2026();
    tracing::info!(support_2026, "终端能力探测");

    // 重试循环：每次尝试重建音频会话（重试从 0 重播，无双流）
    loop {
        let res = if let Some(att) = try_build_audio(&chart, &config) {
            let clock = att.clock; // playback.clock 的 Arc 克隆，guard 接管 playback 后仍有效
            let guard = PlaybackGuard(att.playback);
            run_frame_loop(
                &config,
                &chart,
                clock,
                total_ms,
                support_2026,
                autoplay,
                false,
                Some(&guard.0),
                Some(att.bank),
                Some(att.trigger_tx),
                Some(att.delay_ns),
                chart_path.as_path(),
                full_redraw,
            )?
            // guard 在此 drop → 旧音频流停止
        } else {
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
            )?
        };
        if res == RunResult::Retry {
            tracing::info!("重试本谱");
            continue;
        }
        return Ok(());
    }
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
    bank: Option<Arc<crate::audio::hitsound::HitsoundBank>>,
    mut trigger_tx: Option<ringbuf::HeapProd<crate::audio::hitsound::Trigger>>,
    delay_ns: Option<Arc<std::sync::atomic::AtomicU64>>,
    chart_path: &Path,
    full_redraw: bool,
) -> Result<RunResult> {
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

    // 轨道颜色（config [colors] lanes；非法项回落默认色）
    let lane_colors: Vec<Color> = config
        .colors
        .lanes
        .iter()
        .filter_map(|s| crate::config::parse_color(s))
        .collect();
    let lane_colors = if lane_colors.is_empty() {
        crate::render::playfield::default_lane_colors().to_vec()
    } else {
        lane_colors
    };
    // 各轨道按下时间戳（receptor 按压反馈：按下瞬间变暗约 100ms 后自动恢复；
    // Up 提前恢复）。Hold 尾判不再依赖「每帧轮询按住态」：release 可信走
    // handle_event(Up) 窗内尾判，不可信走 miss_scan 超时兜底（见判定层）。
    let mut held_at = vec![None; chart.key_count as usize];

    // 判定引擎（audio_offset 在 Judge 侧加，计划 §9 第 4 条）
    let windows_override = config
        .windows
        .map(|w| crate::judge::windows::WindowsOverride {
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
                match crate::input::evdev::open_keyboard(&key_map, Arc::clone(&controls)) {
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
        input_thread = Some(InputThread::start(
            backend.unwrap(),
            Arc::clone(&clock),
            Arc::clone(&controls),
        ));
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
    let result = (|| -> Result<RunResult> {
        let mut terminal = Terminal::new(BufferedBackend::new()).context("初始化终端失败")?;
        // 首帧前铺一次全屏底色：给 ratatui diff 一个干净起点，并遮挡 AlternateScreen
        // 的不确定残留。后续帧不再每帧全屏铺底（diff 为真增量，固定底色首帧后即不输出）。
        terminal.draw(|f| {
            f.render_widget(Bg(Color::Rgb(8, 9, 12)), f.area());
        })?;
        let mut stats = FrameStats::new();
        let frame_epoch = Instant::now();
        let mut next_ns = frame_epoch.elapsed().as_nanos() as u64;
        // 帧率自适应：work 均值超帧周期 60% → 降帧；持续宽裕 → 逐步回升到
        // config 目标（旧实现「只降不升」一次瞬时抖动即永久锁死低帧 → 已修复）。
        let mut target_fps = config.game.target_fps.max(1);
        let config_target_fps = target_fps;
        let mut frame_period_ns = 1_000_000_000u64 / target_fps as u64;
        let mut fps_headroom_streak = 0u32;
        if cfg!(debug_assertions) {
            tracing::warn!(
                "debug 构建：渲染/ANSI 生成未优化，帧率常不达标；请用 `just release` 游玩验收高刷新率"
            );
        }
        let mut last_frame_ns = next_ns;
        // fps 周期统计（每 5s 日志一次）
        let mut fps_log_last = Instant::now();
        let mut fps_log_frames = 0u64;
        let mut fps_log_work_ms = 0.0f64;
        // 判定字队列（HUD 显示最近 3 个，0.8s 衰减）
        let mut recent_judgements: std::collections::VecDeque<(JudgeEvent, f64)> =
            std::collections::VecDeque::new();
        let audio_offset = config.game.audio_offset_ms;
        let mut audio_offset = audio_offset; // 游戏内 `-`/`=` 实时微调（校准）
                                             // 音画同步偏移：visual_offset 同时作用于视觉与判定（玩家按视觉打谱时
                                             // 两者抵消，判定精确由 audio_offset 控制；校准的 audio 值直接生效）。
        let visual_offset = config.game.visual_offset_ms;
        let mut judge_offset = audio_offset + visual_offset;
        // 暂停状态（计划 §2.2：停音频 + 冻结映射 + 丢弃输入）
        let mut paused = false;
        // 帧主循环退出原因（loop 表达式携带）
        // 帧循环复用缓冲：ctl（控制事件）、events（lane 事件合并）、junk（暂停丢弃）
        // 每帧 clear() 复用容量，避免每帧 Vec::new() 堆分配（热路径，60-240fps）。
        let mut ctl_buf: Vec<ControlEvent> = Vec::with_capacity(8);
        let mut events_buf: Vec<input::InputEvent> = Vec::with_capacity(32);
        let mut junk_buf: Vec<input::InputEvent> = Vec::with_capacity(32);
        let frame_exit: FrameExit = loop {
            // 绝对时间帧 pacing（整数纳秒累加，避免浮点漂移，计划 §9 第 14 条）
            next_ns += frame_period_ns;
            sleep_until_ns(next_ns, frame_epoch);
            // 帧处理耗时起点（sleep 后 → 下一次 sleep 前）
            let work_start = Instant::now();

            // 尺寸变化感知：变化时触发一次全屏 clear（终端 2J），
            // 让新尺寸下所有区域回到干净起点；否则 ratatui diff 在新扩展区域
            // 会因 previous 为空而把上一帧残留当差异输出。
            if let Ok((w, h)) = crossterm::terminal::size() {
                if terminal.backend_mut().set_size(w, h) {
                    let _ = terminal.backend_mut().clear();
                }
            }

            let song_pos = clock.song_pos_ms();

            // 控制事件：q 退出；Esc 暂停/恢复；F3 切换直方图
            ctl_buf.clear();
            if let Some(it) = &mut input_thread {
                it.poll_controls(&mut ctl_buf);
            } else {
                // autoplay 模式：无输入线程竞争，主循环直读 crossterm
                while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                    if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                        let shift = k.modifiers.contains(crossterm::event::KeyModifiers::SHIFT);
                        match k.code {
                            crossterm::event::KeyCode::Char('q') => {
                                ctl_buf.push(ControlEvent::Quit)
                            }
                            // raw mode 下 ISIG 禁用：Ctrl+C 必须在输入层退出
                            crossterm::event::KeyCode::Char('c')
                                if k.modifiers
                                    .contains(crossterm::event::KeyModifiers::CONTROL) =>
                            {
                                ctl_buf.push(ControlEvent::Quit)
                            }
                            crossterm::event::KeyCode::Esc => ctl_buf.push(ControlEvent::Pause),
                            crossterm::event::KeyCode::Char('r') => {
                                ctl_buf.push(ControlEvent::Retry)
                            }
                            crossterm::event::KeyCode::Char('1') => {
                                ctl_buf.push(ControlEvent::Digit(1))
                            }
                            crossterm::event::KeyCode::Char('2') => {
                                ctl_buf.push(ControlEvent::Digit(2))
                            }
                            crossterm::event::KeyCode::Char('3') => {
                                ctl_buf.push(ControlEvent::Digit(3))
                            }
                            crossterm::event::KeyCode::F(3) => {
                                ctl_buf.push(ControlEvent::ToggleStats)
                            }
                            // offset 微调（与 kitty/evdev 后端一致）
                            crossterm::event::KeyCode::Char('-') if !shift => {
                                ctl_buf.push(ControlEvent::OffsetDelta(-1))
                            }
                            crossterm::event::KeyCode::Char('_')
                            | crossterm::event::KeyCode::Char('-')
                                if shift =>
                            {
                                ctl_buf.push(ControlEvent::OffsetDelta(-10))
                            }
                            crossterm::event::KeyCode::Char('=') if !shift => {
                                ctl_buf.push(ControlEvent::OffsetDelta(1))
                            }
                            crossterm::event::KeyCode::Char('+')
                            | crossterm::event::KeyCode::Char('=')
                                if shift =>
                            {
                                ctl_buf.push(ControlEvent::OffsetDelta(10))
                            }
                            _ => {}
                        }
                    }
                }
            }
            // 控制事件语义（暂停菜单 = 模态）：
            //   游玩中：q=退出；Esc=暂停；F3=直方图；-/=/Shift=offset 微调；r/1/2/3 忽略（保留键）
            //   暂停中：Esc/1=继续；r/2=重试；q/3=退出；F3=直方图；offset 微调同样可用
            let mut exit: Option<FrameExit> = None;
            for c in ctl_buf.iter().copied() {
                match c {
                    ControlEvent::Quit => exit = Some(FrameExit::Quit),
                    ControlEvent::ToggleStats => stats.visible = !stats.visible,
                    ControlEvent::OffsetDelta(d) => {
                        // 实时微调判定偏移（校准用；负数合法）。只动 audio 部分
                        // （visual 部分由 visual_offset 决定，两者合成 judge_offset）。
                        let new = (audio_offset + d as f64).clamp(-200.0, 200.0);
                        if (new - audio_offset).abs() > 0.001 {
                            audio_offset = new;
                            judge_offset = audio_offset + visual_offset;
                            tracing::info!(audio_offset, judge_offset, "offset 实时微调");
                        }
                    }
                    ControlEvent::Pause => {
                        if paused {
                            // 继续
                            paused = false;
                            clock.resume();
                            if let Some(pb) = playback {
                                let _ = pb.resume();
                            }
                            tracing::info!("恢复");
                        } else {
                            paused = true;
                            clock.pause();
                            if let Some(pb) = playback {
                                let _ = pb.pause();
                            }
                            // 暂停后重置健康检查计时：暂停导致的 song_pos 冻结
                            // 不是时钟异常，恢复后重新采样（避免误降级）
                            last_pos_change = None;
                            tracing::info!("暂停");
                        }
                    }
                    ControlEvent::Retry if paused => exit = Some(FrameExit::Retry),
                    ControlEvent::Digit(1) if paused => {
                        paused = false;
                        clock.resume();
                        if let Some(pb) = playback {
                            let _ = pb.resume();
                        }
                        tracing::info!("恢复");
                    }
                    ControlEvent::Digit(2) if paused => exit = Some(FrameExit::Retry),
                    ControlEvent::Digit(3) if paused => exit = Some(FrameExit::Quit),
                    _ => {} // 游玩中的 r/数字键：忽略（保留键）
                }
            }
            if let Some(e) = exit {
                break e;
            }

            // 暂停时：丢弃输入线程积压的 lane 事件（暂停期间按键换算成暂停时刻附近的时间，
            // 继续后判定会造成「暂停时按的键在恢复后被判定」——REVIEW 修复）。
            // 控制事件（q/Esc/offset 微调）已在上面处理，不在此列。
            if paused {
                if let Some(it) = &mut input_thread {
                    junk_buf.clear();
                    it.drain(&mut junk_buf);
                    if !junk_buf.is_empty() {
                        tracing::debug!(dropped = junk_buf.len(), "暂停期间丢弃输入事件");
                    }
                }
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
                                    // 停掉音频流：时钟已不可信，音乐继续播只会与画面脱节，
                                    // 且回调线程持续活动会抢占 CPU/锁（fps 低的根因之一）
                                    if let Some(pb) = playback {
                                        let _ = pb.pause();
                                        tracing::info!("降级后已暂停音频流（回调停止）");
                                    }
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
                events_buf.clear();
                let events = &mut events_buf;
                if let Some(it) = &mut input_thread {
                    it.drain(events);
                    let overflows = it.overflows.load(Ordering::Relaxed);
                    if overflows > 0 {
                        tracing::warn!(overflows, "输入 ringbuf 溢出");
                    }
                }
                if let Some(ae) = &auto_events {
                    for ev in crate::autoplay::due(ae, &mut auto_cursor, song_pos, judge_offset) {
                        // 完美玩家：按键时刻 = 音符时刻 - judge_offset（提前偏移量按下，
                        // 命中窗口中心；due 只控制注入时机，handle 还会加一次 offset）
                        events.push(input::InputEvent::new(
                            ev.song_time_ms - judge_offset,
                            ev.lane,
                            ev.kind,
                        ));
                    }
                }
                events.sort_by(|a, b| {
                    a.song_time_ms
                        .partial_cmp(&b.song_time_ms)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.lane.cmp(&b.lane))
                });

                // 同一 Judge 管线（架构铁律）
                for ev in events {
                    recorder.record(*ev);
                    // 按压反馈时间戳（Down 记时、Up 清除）
                    if let Some(slot) = held_at.get_mut(ev.lane as usize) {
                        *slot = match ev.kind {
                            input::KeyEdge::Down => Some(Instant::now()),
                            input::KeyEdge::Up => None,
                        };
                    }
                    if let Some(je) = judge.handle_event(*ev, judge_offset) {
                        // 诊断：Up 事件尾判结果（kitty 尾判必 miss 排查）
                        if ev.kind == input::KeyEdge::Up {
                            if let JudgeEvent::Hit {
                                is_tail: true,
                                judgement,
                                ..
                            } = &je
                            {
                                tracing::debug!(
                                    lane = ev.lane,
                                    song = ev.song_time_ms,
                                    judgement = ?judgement,
                                    "LN 尾判（Up 事件）"
                                );
                            }
                        }
                        fire_hitsound(&je, &bank, &mut trigger_tx, hitsound_volume);
                        recent_judgements.push_back((je, song_pos));
                    } else if ev.kind == input::KeyEdge::Up {
                        tracing::debug!(
                            lane = ev.lane,
                            song = ev.song_time_ms,
                            "UP 事件被忽略（无 Holding 或音符已出队）"
                        );
                    }
                }
                // 超时扫描：Pending 头超时 + Holding 尾超时统一兜底判 Miss。
                // Holding 不再有「每帧轮询按住态 → 到尾白嫖 MAX / 提前松开 miss」的路径：
                // release 可信时由 handle_event(Up) 走窗内尾判；release 缺失/不可信时
                // 本扫描在 end_time+W_miss 兜底判 Miss（兑现 HUD「LN 尾判靠超时」的承诺，
                // 修复「松开不判 miss / 到尾白嫖 MAX」）。
                for je in judge.miss_scan(song_pos + judge_offset) {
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
                    break FrameExit::End(rank(judge.score(), true), true);
                }
            }

            // 渲染（visual_offset 仅影响渲染，计划 §2.2；暂停时冻结画面）
            if full_redraw {
                terminal.backend_mut().clear()?; // Ghostty 2026+增量异常兜底（§3.9）
            }
            let visual_pos = song_pos + config.game.visual_offset_ms;
            let acc_now = judge.score().acc() * 100.0;
            let progress = (song_pos / total_ms).clamp(0.0, 1.0);
            terminal.draw(|f| {
                let area = f.area();
                // 底色：透明终端下不再每帧全屏铺底（Bg widget 曾对 cols×rows 个 cell
                // 逐个写空格，是单帧最大 CPU 开销，且 diff 为真增量时这些固定底色
                // 首帧后即与 previous 一致、不再输出 → 纯 CPU 白写）。空白区域交给
                // ratatui diff 自然维持；首帧与 resize 由 loop 外的全屏 clear 保证干净。
                // 三列布局（text_art 草图）：左状态列 + 中列 + 右状态列
                let center = ratatui::layout::Rect::new(
                    area.x + SIDE_PANEL_W,
                    area.y,
                    area.width.saturating_sub(SIDE_PANEL_W * 2),
                    area.height,
                );
                // 轨道场：中列去掉顶部 Combo 框高度（避免压住 combo）
                let play = ratatui::layout::Rect::new(
                    center.x,
                    center.y + COMBO_TOP_H,
                    center.width,
                    center.height.saturating_sub(COMBO_TOP_H),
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
                        // 独立原子句柄：读延迟不锁 mixer（每帧渲染零锁竞争）
                        hitsound_delay_ms: delay_ns
                            .as_ref()
                            .map(|d| d.load(Ordering::Relaxed) as f64 / 1e6)
                            .unwrap_or(0.0),
                        audio_offset_ms: audio_offset,
                    },
                    area,
                );
                // receptor 按下反馈：按下瞬间变暗（PRESS_FLASH_MS 内），
                // 之后自动恢复（不依赖 Release；Up 提前恢复）
                let press_flash = std::time::Duration::from_millis(100);
                let held: Vec<bool> = held_at
                    .iter()
                    .map(|t| t.is_some_and(|t| t.elapsed() < press_flash))
                    .collect();
                f.render_widget(
                    Playfield::new(
                        chart.key_count,
                        &chart.notes,
                        &map,
                        visual_pos,
                        &held,
                        &lane_colors,
                        config.game.judge_line_offset,
                        judge.missed(),
                        judge.settled_hits(),
                    ),
                    play,
                );
                // 判定字气泡：轨道场正中
                f.render_widget(
                    JudgementBubble {
                        recent_judgements: &recent_judgements,
                        judge_line_offset: config.game.judge_line_offset,
                    },
                    play,
                );
                // 暂停模态（lazer 风格：标题 + 三色按钮 + 统计页脚）
                if paused {
                    render_pause_modal(area, f.buffer_mut(), progress, acc_now);
                }
            })?;
            // 2026 包裹 + 单次 write
            terminal.backend_mut().flush_frame(support_2026)?;

            // F3 直方图：帧间隔（上次唤醒 → 本次唤醒）
            let frame_now = frame_epoch.elapsed().as_nanos() as u64;
            stats.record((frame_now - last_frame_ns) as f32 / 1e6);
            last_frame_ns = frame_now;

            // fps 诊断：每 5s 打一次（验收/用户排查用；暂停也计入，song_pos 冻结可辨识）
            fps_log_frames += 1;
            fps_log_work_ms += work_start.elapsed().as_secs_f64() * 1000.0;
            if fps_log_last.elapsed() >= Duration::from_secs(5) {
                let fps = fps_log_frames as f64 / fps_log_last.elapsed().as_secs_f64();
                let work = fps_log_work_ms / fps_log_frames as f64;
                // 帧间隔分布（真实渲染节奏）：p50 中位、p95/p99 卡顿尾、max 最差
                // 批量取分位数，一次排序（原 4 次 percentile 各排一次 → 4× 堆分配）。
                let pcts = stats.percentiles(&[0.50, 0.95, 0.99, 1.00]);
                let (p50, p95, p99, max) = (pcts[0], pcts[1], pcts[2], pcts[3]);
                // 自适应降/升帧：
                // - work 持续超帧周期 60% → 减半（终端/输出跟不上，降低输出压力）；
                // - work 持续宽裕（<40%）且未达 config 目标 → 累计达标后升一档
                //   （逐步回升，避免一次瞬时抖动永久锁死低帧）。
                let period_ms = frame_period_ns as f64 / 1e6;
                if work > period_ms * 0.6 && target_fps > 30 {
                    target_fps /= 2;
                    frame_period_ns = 1_000_000_000u64 / target_fps as u64;
                    next_ns = frame_epoch.elapsed().as_nanos() as u64; // 重置相位
                    fps_headroom_streak = 0;
                    tracing::warn!(
                        work_ms = format!("{work:.2}"),
                        target_fps,
                        "帧处理耗时超帧周期 60%，自适应降帧"
                    );
                } else if work < period_ms * 0.4
                    && target_fps < config_target_fps
                    && fps >= target_fps as f64 * 0.85
                {
                    fps_headroom_streak += 1;
                    if fps_headroom_streak >= 3 {
                        // 连续 3 个 5s 窗口宽裕 → 升一档（逐步回升防震荡）
                        let next = (target_fps * 2).min(config_target_fps);
                        if next != target_fps {
                            target_fps = next;
                            frame_period_ns = 1_000_000_000u64 / target_fps as u64;
                            next_ns = frame_epoch.elapsed().as_nanos() as u64;
                            tracing::info!(target_fps, "帧处理宽裕，自适应回升帧率");
                        }
                        fps_headroom_streak = 0;
                    }
                } else {
                    fps_headroom_streak = 0;
                }
                // 音频抢占检测（独立）：帧率远低于目标但处理不慢 → 主线程被外部
                // 抢占（音频回调在异常设备上高频活跃/忙循环）→ 停音频降级墙钟模拟
                // （保留进度续跑；修复「打开时低、暂停后才高」的根因）
                if work < period_ms * 0.6
                    && fps < target_fps as f64 * 0.7
                    && !audio_fallback
                    && !audio_stalled
                {
                    tracing::warn!(
                        fps = format!("{fps:.1}"),
                        target_fps,
                        work_ms = format!("{work:.2}"),
                        "帧率低于目标但处理不慢：判定音频回调抢占，停音频降级墙钟"
                    );
                    clock = Arc::new(SimClock::from_ms(song_pos));
                    audio_stalled = true;
                    audio_fallback = true;
                    if let Some(pb) = playback {
                        let _ = pb.pause();
                    }
                }
                tracing::info!(
                    target_fps,
                    fps = format!("{fps:.1}"),
                    work_ms = format!("{work:.2}"),
                    p50 = format!("{p50:.1}"),
                    p95 = format!("{p95:.1}"),
                    p99 = format!("{p99:.1}"),
                    max_ms = format!("{max:.1}"),
                    song_pos = format!("{song_pos:.0}"),
                    "fps 统计"
                );
                fps_log_last = Instant::now();
                fps_log_frames = 0;
                fps_log_work_ms = 0.0;
            }

            // 结束条件：曲末 + 2s（或用户退出）
            if song_pos >= total_ms {
                std::thread::sleep(Duration::from_millis(300));
                break FrameExit::End(rank(judge.score(), false), false);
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

        // 结算屏 / 重试：依帧循环退出原因分流
        let mut final_result = RunResult::Done;
        match frame_exit {
            FrameExit::Retry => {
                // 暂停菜单选「重试」：不弹结算、不打印摘要，直接重开
                final_result = RunResult::Retry;
            }
            FrameExit::Quit => {
                // q 退出：不弹结算（保留原行为），仅 stdout 摘要
            }
            FrameExit::End(r, is_fail) => {
                // 结算面板：R/2 重试，其余任意键退出
                let mut retry = false;
                tracing::info!(is_fail, "进入结算屏（等待按键）");
                loop {
                    let mut ctl = Vec::new();
                    if let Some(it) = &mut input_thread {
                        it.poll_controls(&mut ctl);
                    } else {
                        while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                            if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                                match k.code {
                                    crossterm::event::KeyCode::Char('r')
                                    | crossterm::event::KeyCode::Char('2') => {
                                        ctl.push(ControlEvent::Retry)
                                    }
                                    // raw mode 下 ISIG 禁用：Ctrl+C 必须显式退出
                                    crossterm::event::KeyCode::Char('c')
                                        if k.modifiers
                                            .contains(crossterm::event::KeyModifiers::CONTROL) =>
                                    {
                                        ctl.push(ControlEvent::Quit)
                                    }
                                    _ => ctl.push(ControlEvent::Quit),
                                }
                            }
                        }
                    }
                    let n_ctl = ctl.len();
                    let mut done = false;
                    for c in ctl {
                        match c {
                            ControlEvent::Retry | ControlEvent::Digit(2) => {
                                retry = true;
                                done = true;
                            }
                            _ => done = true,
                        }
                    }
                    if done {
                        tracing::info!(n_ctl, "结算屏退出（收到按键）");
                        break;
                    }
                    terminal.draw(|f| {
                        let area = f.area();
                        f.render_widget(Bg(Color::Rgb(8, 9, 12)), area);
                        render_results_panel(
                            area,
                            f.buffer_mut(),
                            chart,
                            judge.score(),
                            &r,
                            is_fail,
                        );
                    })?;
                    terminal.backend_mut().flush_frame(support_2026)?;
                    std::thread::sleep(Duration::from_millis(30));
                }
                if retry {
                    final_result = RunResult::Retry;
                }
            }
        }

        terminal.backend_mut().flush_frame(false)?;
        // 结算摘要（stdout，终端恢复后可见；重试时不打印，避免循环中刷屏）
        if final_result != RunResult::Retry {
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
        }
        Ok(final_result)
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
                let buf = f.buffer_mut();
                // 不透明底色（修复背景溢出）
                fill_rect(buf, area, Color::Rgb(8, 9, 12));
                // 顶栏
                let head_bg = Color::Rgb(20, 24, 34);
                fill_rect(buf, Rect::new(area.x, area.y, area.width, 1), head_bg);
                let title = format!("term-mania   选曲  ({})", charts.len());
                buf.set_string(
                    area.x + 1,
                    area.y,
                    truncate_disp(&title, area.width.saturating_sub(2)),
                    Style::default()
                        .fg(Color::White)
                        .bg(head_bg)
                        .add_modifier(Modifier::BOLD),
                );
                let hint = "Up/Down 选择  Enter 游玩  q 退出";
                let hw = disp_width(hint);
                if hw + 2 < area.width {
                    buf.set_string(
                        area.right().saturating_sub(hw + 1),
                        area.y,
                        hint,
                        Style::default().fg(Color::DarkGray).bg(head_bg),
                    );
                }
                // 列表（选中行高亮，set_string 处理宽字符 + 截断）
                let win_h = (area.height as usize).saturating_sub(2);
                let start = selected.saturating_sub(win_h / 2);
                let row_w = area.width.saturating_sub(2);
                for row in 0..win_h {
                    let idx = start + row;
                    if idx >= charts.len() {
                        break;
                    }
                    let y = area.y + 1 + row as u16;
                    if y >= area.bottom() {
                        break;
                    }
                    let sel = idx == selected;
                    let row_bg = if sel {
                        Color::Rgb(40, 62, 96)
                    } else {
                        Color::Rgb(12, 14, 19)
                    };
                    fill_rect(buf, Rect::new(area.x, y, area.width, 1), row_bg);
                    let (artist, title, version, keys) = &metas[idx];
                    let line = match (artist, title, version, keys) {
                        (Some(a), Some(t), Some(v), Some(k)) => {
                            format!("{a} - {t} [{v}]  {k}K")
                        }
                        _ => format!("(parse error) {}", charts[idx].1),
                    };
                    let prefix = if sel { "> " } else { "  " };
                    let text = format!("{prefix}{line}");
                    let fg = if sel { Color::White } else { Color::Gray };
                    let st = Style::default().fg(fg).bg(row_bg);
                    let st = if sel {
                        st.add_modifier(Modifier::BOLD)
                    } else {
                        st
                    };
                    buf.set_string(area.x + 1, y, truncate_disp(&text, row_w), st);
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
                        crossterm::event::KeyCode::Char('q') | crossterm::event::KeyCode::Esc => {
                            quit = true
                        }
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
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("读取目录失败: {}", dir.display()))?;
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

/// 字符显示宽度（与终端/unicode-width 对齐：ASCII=1，CJK 全角=2，其余符号=1）。
/// 用于居中/截断计算；宽字符的实际绘制交给 `Buffer::set_string`（它会正确写续半 cell）。
fn char_w(c: char) -> u16 {
    if c.is_ascii() {
        1
    } else if wide_cjk(c) {
        2
    } else {
        1
    }
}

fn wide_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{115F}' |
        '\u{2E80}'..='\u{303E}' |
        '\u{3040}'..='\u{33BF}' |
        '\u{3400}'..='\u{4DBF}' |
        '\u{4E00}'..='\u{9FFF}' |
        '\u{A000}'..='\u{A4CF}' |
        '\u{AC00}'..='\u{D7A3}' |
        '\u{F900}'..='\u{FAFF}' |
        '\u{FE30}'..='\u{FE4F}' |
        '\u{FF00}'..='\u{FF60}' |
        '\u{FFE0}'..='\u{FFE6}'
    )
}

fn disp_width(s: &str) -> u16 {
    s.chars().map(char_w).sum()
}

/// 按显示宽度截断（不切断宽字符）。
fn truncate_disp(s: &str, max_w: u16) -> String {
    let mut out = String::new();
    let mut w = 0u16;
    for c in s.chars() {
        let cw = char_w(c);
        if w + cw > max_w {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

/// 用不透明底色填满矩形（遮挡终端背景图）。
fn fill_rect(buf: &mut ratatui::buffer::Buffer, r: Rect, bg: Color) {
    let s = Style::default().bg(bg);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            buf[(x, y)].set_symbol(" ").set_style(s);
        }
    }
}

/// 在 `area` 内水平居中写一行（用 set_string 处理宽字符；style 需自带 bg 以保持不透明）。
fn line_centered(buf: &mut ratatui::buffer::Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if y < area.y || y >= area.bottom() || area.width == 0 {
        return;
    }
    let t = truncate_disp(text, area.width);
    let dw = disp_width(&t);
    let x = area.x + area.width.saturating_sub(dw) / 2;
    buf.set_string(x, y, t, style);
}

/// 暂停模态（lazer 风格：标题 + 三色按钮 + 统计页脚）。
/// 操作：Esc/1 继续 · R/2 重试 · Q/3 退出。
fn render_pause_modal(area: Rect, buf: &mut ratatui::buffer::Buffer, progress: f64, acc: f64) {
    let panel_bg = Color::Rgb(8, 9, 12);
    let bw = 46u16.min(area.width.saturating_sub(4));
    let bx = area.x + area.width.saturating_sub(bw) / 2;
    let total_h = 13u16; // 标题1 + 空1 + 按钮3*3+2 + 空1 + 页脚1
    let top = area.y + area.height.saturating_sub(total_h) / 2;

    line_centered(
        buf,
        area,
        top,
        "已 暂 停",
        Style::default()
            .fg(Color::LightYellow)
            .bg(panel_bg)
            .add_modifier(Modifier::BOLD),
    );

    let by = top + 2;
    let bh = 3u16;
    let buttons: [(&str, Color); 3] = [
        ("继续    Esc / 1", Color::Rgb(120, 170, 30)),
        ("重试    R / 2", Color::Rgb(214, 158, 20)),
        ("退出    Q / 3", Color::Rgb(176, 42, 52)),
    ];
    for (i, (label, col)) in buttons.iter().enumerate() {
        let y = by + i as u16 * (bh + 1);
        let r = Rect::new(bx, y, bw, bh);
        fill_rect(buf, r, *col);
        line_centered(
            buf,
            r,
            y + 1,
            label,
            Style::default()
                .fg(Color::White)
                .bg(*col)
                .add_modifier(Modifier::BOLD),
        );
    }

    let fy = by + 3 * (bh + 1) + 1;
    let foot = format!("progress {:.0}%    acc {:.2}%", progress * 100.0, acc);
    line_centered(
        buf,
        area,
        fy,
        &foot,
        Style::default().fg(Color::White).bg(panel_bg),
    );
}

/// 结算面板（lazer 风格：标题 + 大评级 + 统计 + 操作提示）。R 重试 / Q 退出。
fn render_results_panel(
    area: Rect,
    buf: &mut ratatui::buffer::Buffer,
    chart: &Chart,
    score: &crate::judge::score::ScoreState,
    rank_str: &str,
    is_fail: bool,
) {
    let panel_bg = Color::Rgb(16, 18, 24);
    let panel_w = 52u16.min(area.width.saturating_sub(4));
    let panel_h = 13u16.min(area.height.saturating_sub(2));
    let px = area.x + area.width.saturating_sub(panel_w) / 2;
    let py = area.y + area.height.saturating_sub(panel_h) / 2;
    let panel = Rect::new(px, py, panel_w, panel_h);
    fill_rect(buf, panel, panel_bg);
    // 边框
    let bstyle = Style::default().fg(Color::DarkGray).bg(panel_bg);
    for x in panel.x..panel.right() {
        buf[(x, panel.y)].set_symbol("─").set_style(bstyle);
        buf[(x, panel.bottom() - 1)]
            .set_symbol("─")
            .set_style(bstyle);
    }
    for y in panel.y..panel.bottom() {
        buf[(panel.x, y)].set_symbol("│").set_style(bstyle);
        buf[(panel.right() - 1, y)]
            .set_symbol("│")
            .set_style(bstyle);
    }

    let rank_color = match rank_str {
        "SS" | "S" => Color::LightYellow,
        "A" => Color::LightGreen,
        "B" => Color::LightCyan,
        "C" => Color::LightBlue,
        "D" => Color::White,
        _ => Color::LightRed,
    };
    let base = Style::default().bg(panel_bg);
    line_centered(
        buf,
        panel,
        py + 1,
        if is_fail { "FAILED" } else { "CLEARED" },
        base.fg(if is_fail {
            Color::LightRed
        } else {
            Color::LightGreen
        })
        .add_modifier(Modifier::BOLD),
    );
    line_centered(
        buf,
        panel,
        py + 2,
        rank_str,
        base.fg(rank_color).add_modifier(Modifier::BOLD),
    );
    let title = format!(
        "{} - {} [{}]",
        chart.meta.artist, chart.meta.title, chart.meta.version
    );
    line_centered(
        buf,
        panel,
        py + 4,
        &truncate_disp(&title, panel_w - 4),
        base.fg(Color::White),
    );
    let l1 = format!(
        "ACC  {:.2}%      SCORE  {}",
        score.acc() * 100.0,
        score.score_v2()
    );
    line_centered(
        buf,
        panel,
        py + 6,
        &truncate_disp(&l1, panel_w - 4),
        base.fg(Color::LightCyan),
    );
    let l2 = format!(
        "MAX {} 300 {} 200 {} 100 {} 50 {} MISS {}",
        score.n_max, score.n_300, score.n_200, score.n_100, score.n_50, score.n_miss
    );
    line_centered(
        buf,
        panel,
        py + 7,
        &truncate_disp(&l2, panel_w - 4),
        base.fg(Color::White),
    );
    let l3 = format!("Combo  {}/{}", score.combo, score.max_combo);
    line_centered(buf, panel, py + 8, &l3, base.fg(Color::White));
    line_centered(
        buf,
        panel,
        py + panel_h - 2,
        "R  retry      Q  quit",
        base.fg(Color::DarkGray),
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
        assert!(
            (49.0..500.0).contains(&pos),
            "50ms 后 song_pos 应 ≈50，实际 {pos}"
        );
        // wall→song 1:1
        let wall = Instant::now();
        let song = c.wall_to_song_ms(wall);
        assert!((song - c.song_pos_ms()).abs() < 5.0);
    }
}

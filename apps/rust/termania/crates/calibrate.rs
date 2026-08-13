//! offset 校准（用户报告问题 4）：节拍器模式跟拍按键 → 统计偏差 →
//! 建议 `audio_offset_ms` → 可一键写入 config.toml。
//!
//! 原理：玩家按**视觉节拍**（看到标记闪现立即按键），按键实际晚于节拍
//! （人类反应 + 输入管线延迟）→ 每次偏差 `dev = 按键时刻 - 节拍时刻` 为正。
//! 判定时 `judge_time = song_time + audio_offset`，取 `audio_offset = -mean(dev)`
//! 把判定窗口延后到玩家实际按键时刻 → MAX。与游戏内 `-`/`=` 微调互为补充
//! （微调看 HUD 的 `dev:` 均值，校准模式给出起点值）。
//!
//! 时钟用墙钟模拟（SimClock 语义），不依赖音频设备——无声卡环境同样可用。

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ratatui::backend::Backend as _;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Terminal;

use crate::render::backend::{probe_2026, BufferedBackend};

/// 默认采样目标次数。
const TARGET_SAMPLES: usize = 30;

/// 校准统计状态机（独立于 TUI，可单测）。
#[derive(Debug, Clone)]
pub struct Calibration {
    /// 拍间隔（ms）
    interval_ms: f64,
    /// 每次按键相对最近节拍的偏差（ms）
    devs: Vec<f64>,
    /// 上次记录的拍索引（同拍重复按键丢弃——真实节拍器一拍一次）
    last_beat_recorded: Option<u64>,
    /// 首拍墙钟时刻（相对 `epoch`）
    epoch: Instant,
    /// 首拍相对 epoch 的偏移（预热倒计时后开始）
    start_at: Duration,
}

impl Calibration {
    pub fn new(bpm: f64) -> Self {
        Self {
            interval_ms: 60_000.0 / bpm.max(1.0),
            devs: Vec::new(),
            last_beat_recorded: None,
            epoch: Instant::now(),
            start_at: Duration::from_secs(2), // 2s 预热
        }
    }

    /// 第 i 拍的墙钟时刻。
    pub fn beat_wall(&self, i: u64) -> Instant {
        let offset = self.start_at + Duration::from_secs_f64(i as f64 * self.interval_ms / 1000.0);
        self.epoch + offset
    }

    /// 当前已过拍数（渲染用：标记属于哪一拍）。
    pub fn beat_index(&self, now: Instant) -> Option<u64> {
        let elapsed = now.duration_since(self.epoch);
        let since_start = elapsed.checked_sub(self.start_at)?;
        Some((since_start.as_secs_f64() * 1000.0 / self.interval_ms).floor() as u64)
    }

    /// 记录一次按键：归到最近节拍，偏差在 ±60% 拍间隔内才算（太偏丢弃）。
    /// 返回记录下的偏差（ms，正 = 按键晚）。
    pub fn record(&mut self, wall: Instant) -> Option<f64> {
        let idx = self.beat_index(wall)?;
        // 带符号偏差（ms，正=晚于该拍）
        let signed = |b: Instant| {
            if wall >= b {
                wall.duration_since(b).as_secs_f64() * 1000.0
            } else {
                -(b.duration_since(wall).as_secs_f64() * 1000.0)
            }
        };
        // 就近：floor 拍的前后各一拍取近者（提前按键会落在 idx-1 区间）
        let (cand, _) = [idx.saturating_sub(1), idx, idx + 1]
            .into_iter()
            .map(|i| (i, signed(self.beat_wall(i))))
            .min_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
            .unwrap();
        let dev = signed(self.beat_wall(cand));
        if dev.abs() > self.interval_ms * 0.6 {
            return None; // 太偏：不是跟拍按键
        }
        if self.last_beat_recorded == Some(cand) {
            return None; // 同拍重复按键：丢弃（一拍一次）
        }
        self.last_beat_recorded = Some(cand);
        self.devs.push(dev);
        Some(dev)
    }

    pub fn count(&self) -> usize {
        self.devs.len()
    }

    pub fn done(&self) -> bool {
        self.devs.len() >= TARGET_SAMPLES
    }

    pub fn mean(&self) -> f64 {
        if self.devs.is_empty() {
            return 0.0;
        }
        self.devs.iter().sum::<f64>() / self.devs.len() as f64
    }

    pub fn std(&self) -> f64 {
        if self.devs.len() < 2 {
            return 0.0;
        }
        let m = self.mean();
        (self.devs.iter().map(|d| (d - m) * (d - m)).sum::<f64>() / self.devs.len() as f64).sqrt()
    }

    /// 建议 audio_offset：判定窗口延后到玩家实际按键时刻（dev 均值取负）。
    pub fn suggest_offset(&self) -> f64 {
        -self.mean()
    }

    pub fn interval_ms(&self) -> f64 {
        self.interval_ms
    }
}

/// 校准 TUI 入口：跟拍按键 30 次 → 显示统计 → Enter 写入 config.toml / q 放弃。
pub fn run_calibrate(bpm: f64, full_redraw: bool) -> Result<()> {
    let support_2026 = probe_2026();
    crossterm::terminal::enable_raw_mode().context("进入 raw mode 失败")?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(
        stdout,
        crossterm::terminal::EnterAlternateScreen,
        crossterm::cursor::Hide
    )
    .context("进入备用屏幕失败")?;
    let result = (|| -> Result<Option<f64>> {
        let mut terminal = Terminal::new(BufferedBackend::new()).context("初始化终端失败")?;
        let mut cal = Calibration::new(bpm);
        // 命中判定线瞬间的「标记闪亮」宽限（ms）
        let flash_ms = 150.0;
        // 应用后保存的 offset（None = 未应用）
        let mut applied_offset: Option<f64> = None;
        let mut finished_msg = String::new();

        loop {
            // 尺寸变化感知
            if let Ok((w, h)) = crossterm::terminal::size() {
                terminal.backend_mut().set_size(w, h);
            }
            let now = Instant::now();
            // ratatui Terminal::size() 返回 Size（列/行）；转 Rect 供渲染
            let size = terminal.size()?;
            let area = Rect::new(0, 0, size.width, size.height);
            terminal.draw(|f| {
                let buf = f.buffer_mut();
                render_frame(buf, area, &cal, now, flash_ms, &finished_msg);
            })?;
            if full_redraw {
                terminal.backend_mut().clear()?;
            }
            terminal.backend_mut().flush_frame(support_2026)?;

            // 按键：50ms 轮询（q 退出 / Enter 应用 / 任意 lane 键采样）
            let mut quit = false;
            let mut apply = false;
            while crossterm::event::poll(Duration::ZERO).unwrap_or(false) {
                if let crossterm::event::Event::Key(k) = crossterm::event::read()? {
                    match k.code {
                        crossterm::event::KeyCode::Char('q') | crossterm::event::KeyCode::Esc => {
                            quit = true
                        }
                        crossterm::event::KeyCode::Enter => apply = true,
                        crossterm::event::KeyCode::Char(c) if c.is_ascii_alphanumeric() => {
                            if !cal.done() {
                                cal.record(Instant::now());
                            }
                        }
                        _ => {}
                    }
                }
            }
            if quit {
                break;
            }
            if apply {
                if cal.done() {
                    // 写入 config.toml（负数合法；保留其它字段与注释）
                    let offset = cal.suggest_offset();
                    crate::config::Config::save_audio_offset_ms(offset)?;
                    applied_offset = Some(offset);
                    break;
                }
                finished_msg = "采样不足，继续跟拍".into();
            }
            if cal.done() && finished_msg.is_empty() {
                finished_msg = "采样完成！按 Enter 应用，q 放弃".into();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(applied_offset)
    })();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        crossterm::terminal::LeaveAlternateScreen
    );
    crossterm::terminal::disable_raw_mode().ok();
    // 终端恢复后打印保存结果（stdout 可见）
    if let Some(offset) = result? {
        println!("已保存 audio_offset_ms = {offset:.1} 到 config.toml（判定提前为正，负值合法）");
    }
    Ok(())
}

/// 渲染一帧：标题 / 节拍轨道（判定线 + 闪亮标记）/ 统计面板 / 操作提示。
fn render_frame(
    buf: &mut Buffer,
    area: Rect,
    cal: &Calibration,
    now: Instant,
    flash_ms: f64,
    msg: &str,
) {
    let bg = Color::Rgb(8, 9, 12);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            buf[(x, y)]
                .set_symbol(" ")
                .set_style(Style::default().bg(bg));
        }
    }
    let cw = area.width.min(60);
    let cx = area.x + area.width.saturating_sub(cw) / 2;
    let mid_x = cx + cw / 2;

    // 标题
    let title = format!(
        "Offset 校准  BPM {:.0}  ({:.0}ms/拍)",
        60_000.0 / cal.interval_ms(),
        cal.interval_ms()
    );
    line_centered(
        buf,
        area,
        area.y + 1,
        &title,
        Style::default()
            .fg(Color::LightYellow)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    );

    // 轨道：判定线在中央偏下
    let judge_y = area.y + area.height / 2 + 2;
    let line_style = Style::default().fg(Color::DarkGray).bg(bg);
    for x in cx..cx + cw {
        buf[(x, judge_y)].set_symbol("═").set_style(line_style);
    }
    // 节拍标记：最近一拍闪亮 150ms
    if let Some(i) = cal.beat_index(now) {
        let flash_elapsed = now.duration_since(cal.beat_wall(i)).as_secs_f64() * 1000.0;
        if flash_elapsed < flash_ms {
            let st = Style::default()
                .fg(Color::LightGreen)
                .bg(bg)
                .add_modifier(Modifier::BOLD);
            buf[(mid_x, judge_y)].set_symbol("●").set_style(st);
        }
    }
    // 轨道两端
    buf[(cx, judge_y)].set_symbol("├").set_style(line_style);
    buf[(cx + cw - 1, judge_y)]
        .set_symbol("┤")
        .set_style(line_style);
    line_centered(
        buf,
        area,
        judge_y + 1,
        "看到 ● 闪现即按键（任意字母/数字键）",
        Style::default().fg(Color::DarkGray).bg(bg),
    );

    // 统计
    let mut stats = format!(
        "已采样 {}/{}    mean {:+.0}ms    std {:.0}ms",
        cal.count(),
        TARGET_SAMPLES,
        cal.mean(),
        cal.std(),
    );
    if cal.count() >= 2 {
        stats.push_str(&format!(
            "    建议 audio_offset = {:+.0}ms",
            cal.suggest_offset()
        ));
    }
    line_centered(
        buf,
        area,
        judge_y + 3,
        &stats,
        Style::default().fg(Color::White).bg(bg),
    );

    let hint = if cal.done() {
        "Enter 写入 config.toml    q 放弃"
    } else {
        "采样完成前 Enter 无效    q 放弃"
    };
    line_centered(
        buf,
        area,
        judge_y + 5,
        hint,
        Style::default().fg(Color::DarkGray).bg(bg),
    );

    if !msg.is_empty() {
        line_centered(
            buf,
            area,
            judge_y + 7,
            msg,
            Style::default().fg(Color::LightCyan).bg(bg),
        );
    } else if let Some(last) = cal.devs.last() {
        line_centered(
            buf,
            area,
            judge_y + 7,
            &format!("最近采样 {:+.0}ms", last),
            Style::default().fg(Color::LightCyan).bg(bg),
        );
    }

    // 说明
    line_centered(
        buf,
        area,
        judge_y + 9,
        "offset 正值 = 判定提前；建议值已含符号（负值合法）",
        Style::default().fg(Color::DarkGray).bg(bg),
    );
}

/// 在 `area` 内水平居中写一行（按显示宽度截断）。
fn line_centered(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if y < area.y || y >= area.bottom() || area.width == 0 {
        return;
    }
    let max_w = area.width as usize;
    let mut t: String = text.chars().take(max_w).collect();
    // 显示宽度近似：ASCII=1，其余按 2（CJK 全角为主）
    let disp: usize = t.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    let x = area.x + area.width.saturating_sub(disp as u16) / 2;
    // 截断到不超宽
    let mut w = 0usize;
    let mut kept = String::new();
    for c in t.chars() {
        let cw = if c.is_ascii() { 1 } else { 2 };
        if w + cw > area.width as usize {
            break;
        }
        kept.push(c);
        w += cw;
    }
    t = kept;
    let st = Style {
        bg: style.bg,
        ..style
    };
    buf.set_string(x, y, &t, st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_exact_beat_zero_dev() {
        let mut c = Calibration::new(120.0); // 500ms/拍
        let b = c.beat_wall(5);
        let dev = c.record(b).expect("应记录");
        assert!(dev.abs() < 0.1, "正好在拍上偏差应≈0，实际 {dev}");
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn record_late_positive_dev() {
        let mut c = Calibration::new(120.0);
        let b = c.beat_wall(5);
        let dev = c.record(b + Duration::from_millis(135)).unwrap();
        assert!((dev - 135.0).abs() < 1.0, "晚 135ms 应记 +135，实际 {dev}");
    }

    #[test]
    fn record_early_negative_dev() {
        let mut c = Calibration::new(120.0);
        let b = c.beat_wall(5);
        let dev = c.record(b - Duration::from_millis(80)).unwrap();
        assert!((dev + 80.0).abs() < 1.0, "早 80ms 应记 -80，实际 {dev}");
    }

    #[test]
    fn same_beat_double_tap_dropped() {
        let mut c = Calibration::new(120.0);
        let b = c.beat_wall(5);
        assert!(c.record(b + Duration::from_millis(10)).is_some());
        assert!(
            c.record(b + Duration::from_millis(20)).is_none(),
            "同拍第二次按键应丢弃"
        );
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn before_start_dropped() {
        let mut c = Calibration::new(120.0);
        // 预热期间（start_at 前）按键：无拍可归 → None
        assert!(c.record(c.epoch + Duration::from_millis(500)).is_none());
        assert_eq!(c.count(), 0);
    }

    #[test]
    fn late_tap_assigns_to_next_beat() {
        let mut c = Calibration::new(120.0); // 500ms/拍
        let b = c.beat_wall(5);
        // +350ms：距第 5 拍 350ms、距第 6 拍 150ms → 归第 6 拍（提前 150ms）
        let dev = c.record(b + Duration::from_millis(350)).unwrap();
        assert!(
            (dev + 150.0).abs() < 1.0,
            "应归第 6 拍 dev=-150，实际 {dev}"
        );
    }

    #[test]
    fn suggest_offset_is_negative_mean() {
        let mut c = Calibration::new(120.0);
        // 全部晚 100ms：mean=+100 → 建议 -100
        for i in 0..5u64 {
            let b = c.beat_wall(i);
            c.record(b + Duration::from_millis(100));
        }
        assert!((c.mean() - 100.0).abs() < 1.0);
        assert!((c.suggest_offset() + 100.0).abs() < 1.0);
        assert!((c.std() - 0.0).abs() < 1.0);
    }

    #[test]
    fn done_after_target_samples() {
        let mut cal = Calibration::new(120.0);
        for i in 0..TARGET_SAMPLES as u64 {
            cal.record(cal.beat_wall(i) + Duration::from_millis(10));
        }
        assert!(cal.done());
        assert_eq!(cal.count(), TARGET_SAMPLES);
        // mean = +10 → 建议 -10
        assert!((cal.suggest_offset() + 10.0).abs() < 0.1);
    }
}

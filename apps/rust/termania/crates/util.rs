//! 跨模块公共工具：单调时钟、终端探测/接管（RAII）、显示宽度文本布局。
//! 此前这些逻辑散落在 main_loop/backend/kitty/calibrate/mixer 各自的私有副本中
//! （且已出现白名单分歧等漂移），统一收敛于此。

use anyhow::{Context, Result};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use std::sync::{Mutex, MutexGuard};

// ---------- 同步 ----------

/// Mutex 上锁，中毒时恢复数据继续而非 panic：持有方（输入线程/音频回调）panic
/// 不应连锁杀死游戏主循环（release 为 panic=abort 无中毒场景，此处保 debug 构建）。
pub fn lock_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- 时间 ----------

/// 单调时钟纳秒（vDSO，音频回调线程内可调用，线程安全）。
pub fn mono_now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

// ---------- 终端探测 / 接管 ----------

/// 增强能力终端白名单（DEC 2026 同步输出与 Kitty 键盘协议共用）：
/// kitty/foot/wezterm/alacritty≥0.13/ghostty/windows terminal/tmux。
/// 刻意不含 screen（老式复用器对两者透传均不可靠）；探测失败一律当不支持，
/// 行为安全（仅失去同步保证/降级普通模式）。
pub fn supported_terminal() -> bool {
    let mut haystack = String::new();
    if let Some(tp) = std::env::var_os("TERM_PROGRAM") {
        haystack.push_str(&tp.to_string_lossy().to_lowercase());
        haystack.push(' ');
    }
    if let Some(term) = std::env::var_os("TERM") {
        haystack.push_str(&term.to_string_lossy().to_lowercase());
    }
    [
        "kitty",
        "foot",
        "wezterm",
        "alacritty",
        "ghostty",
        "windows terminal",
        "tmux",
    ]
    .iter()
    .any(|k| haystack.contains(k))
}

/// TUI 接管（RAII）：进入时 raw mode + 备用屏 + 藏光标，Drop 时自动恢复。
/// 替代此前 main_loop(play/menu)/calibrate 三处手写 init/teardown 样板
/// （menu 提前 return 路径曾靠手抄 teardown，易漏）。
pub struct TerminalGuard;

impl TerminalGuard {
    pub fn enter() -> Result<Self> {
        crossterm::terminal::enable_raw_mode().context("进入 raw mode 失败")?;
        crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::EnterAlternateScreen,
            crossterm::cursor::Hide
        )
        .context("进入备用屏幕失败")?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::cursor::Show,
            crossterm::terminal::LeaveAlternateScreen
        );
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

// ---------- 显示宽度文本布局 ----------

/// 全角判定（CJK 表意/假名/谚文/全角标点等，终端按 2 列渲染）。
pub fn is_fullwidth(c: char) -> bool {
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

fn char_w(c: char) -> u16 {
    if c.is_ascii() || !is_fullwidth(c) {
        1
    } else {
        2
    }
}

pub fn disp_width(s: &str) -> u16 {
    s.chars().map(char_w).sum()
}

/// 按显示宽度截断（不切断宽字符）。
pub fn truncate_disp(s: &str, max_w: u16) -> String {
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

/// 在 `area` 内水平居中写一行（用 set_string 处理宽字符；style 需自带 bg 以保持不透明）。
pub fn line_centered(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if y < area.y || y >= area.bottom() || area.width == 0 {
        return;
    }
    let t = truncate_disp(text, area.width);
    let dw = disp_width(&t);
    let x = area.x + area.width.saturating_sub(dw) / 2;
    buf.set_string(x, y, t, style);
}

/// 用不透明底色填满矩形（遮挡终端背景图）。
pub fn fill_rect(buf: &mut Buffer, r: Rect, bg: Color) {
    let s = Style::default().bg(bg);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            buf[(x, y)].set_symbol(" ").set_style(s);
        }
    }
}

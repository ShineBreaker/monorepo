//! 输出后端（计划 §3.9 backend.rs）：自研 `BufferedBackend` 实现 ratatui `Backend`，
//! 所有绘制写入 `Vec<u8>`，每帧 `\x1b[?2026h`(BSU) … diff … `\x1b[?2026l`(ESU)
//! 包裹后**单次 write(2)**（计划 §3.9「2026 同步输出 + 单次 write」）。

use std::io;

use ratatui::backend::Backend;
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::Color;

/// 2026 同步输出支持探测：`TERM_PROGRAM`/`TERM` 白名单。
/// 白名单终端已知支持 DEC 2026（kitty/foot/wezterm/alacritty≥0.13/ghostty/windows terminal，
/// 计划 §3.9）。探测失败一律当不支持，行为安全（仅失去同步保证）。
pub fn probe_2026() -> bool {
    let mut haystack = String::new();
    if let Some(tp) = std::env::var_os("TERM_PROGRAM") {
        haystack.push_str(&tp.to_string_lossy().to_lowercase());
        haystack.push(' ');
    }
    if let Some(term) = std::env::var_os("TERM") {
        haystack.push_str(&term.to_string_lossy().to_lowercase());
    }
    ["kitty", "foot", "wezterm", "alacritty", "ghostty", "windows terminal", "tmux"]
        .iter()
        .any(|k| haystack.contains(k))
}

/// 帧缓冲后端：draw 期间累积 ANSI 到 `Vec<u8>`，`flush_frame` 一次性写出。
///
/// 增量思路：ratatui `Terminal::draw` 已做 buffer diff（只给变化的 cell），
/// 这里再对连续相同 cell 去重、样式与前一 cell 相同时省略样式序列，压最小输出。
#[derive(Debug, Default)]
pub struct BufferedBackend {
    buf: Vec<u8>,
    /// 上一 cell 的样式（用于省略重复样式序列）
    last_style: Option<(Color, Color, u16)>,
    /// 终端光标当前所在列/行（用于省略「光标已就位」时的定位转义）。
    ///
    /// 关键：ratatui 的 diff 只产出**变化**的 cell，且按行主序、**不相邻**。
    /// 旧实现仅在样式变化时才 `set_cursor`，导致「样式相同但位置不相邻」的 cell
    /// 被写到光标自增后的错误列 → 字形横向/纵向糊成条（截图里的长横条/绿块/菜单塌成一行）。
    /// 这里改为：仅当光标恰好等于目标 (x,y) 时才省略定位；否则一律 `set_cursor`。
    /// `None` 表示光标位置未知（写过宽字符/歧义字符后强制下次重定位）。
    cursor: Option<(u16, u16)>,
    /// 终端尺寸（size() 时从 crossterm 查询并缓存）
    size: Size,
}

impl BufferedBackend {
    pub fn new() -> Self {
        let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
        Self {
            buf: Vec::with_capacity(16 * 1024),
            last_style: None,
            cursor: None,
            size: Size::new(w, h),
        }
    }

    /// 帧结束：BSU/ESU 包裹（若支持 2026）并单次 write(2) 到 stdout。
    ///
    /// 2026 与单次 write 必须 orthogonal 配合（计划 §9 第 8 条）：只开 2026 但多次
    /// flush 仍可能中间态暴露；此处保证一帧只有一次 write 系统调用。
    pub fn flush_frame(&mut self, support_2026: bool) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let mut frame = Vec::with_capacity(self.buf.len() + 16);
        if support_2026 {
            frame.extend_from_slice(b"\x1b[?2026h"); // BSU
        }
        frame.extend_from_slice(&self.buf);
        if support_2026 {
            frame.extend_from_slice(b"\x1b[?2026l"); // ESU
        }
        // 单次 write(2)：一帧一个系统调用（计划 §3.9）
        let fd = 1; // stdout
        let ptr = frame.as_ptr();
        let len = frame.len();
        let written = unsafe { libc::write(fd, ptr.cast(), len) };
        if written < 0 {
            return Err(io::Error::last_os_error());
        }
        self.buf.clear();
        self.last_style = None;
        self.cursor = None;
        Ok(())
    }

    /// 丢弃当前帧累积（不写出）。
    pub fn discard_frame(&mut self) {
        self.buf.clear();
        self.last_style = None;
        self.cursor = None;
    }

    /// 终端尺寸变化时由主循环调用。
    pub fn set_size(&mut self, w: u16, h: u16) {
        self.size = Size::new(w, h);
    }

    fn set_cursor(&mut self, x: u16, y: u16) {
        // 1-based 光标定位
        self.buf
            .extend_from_slice(format!("\x1b[{};{}H", y + 1, x + 1).as_bytes());
    }

    /// 写一个 cell 的样式（与上一 cell 相同则省略）与符号。
    ///
    /// 光标定位与样式省略相互正交：
    /// - 光标不在 (x,y) → 必发 `set_cursor`（修复非相邻同样式 cell 的糊屏）；
    /// - 样式与上次不同 → 必发 SGR；
    ///
    /// 写完后按符号宽度推进 `cursor`；宽/歧义字符宽度不可靠 → 置 `None` 强制下次重定位。
    fn put_cell(&mut self, x: u16, y: u16, cell: &Cell) {
        let style = (cell.fg, cell.bg, cell.modifier.bits());
        if self.cursor != Some((x, y)) {
            self.set_cursor(x, y);
            self.cursor = Some((x, y));
        }
        if self.last_style != Some(style) {
            push_style(&mut self.buf, style);
            self.last_style = Some(style);
        }
        let sym = cell.symbol();
        self.buf.extend_from_slice(sym.as_bytes());
        // 推进光标：宽度已知则累加，未知（宽/歧义字符）则置 None 强制下次重定位
        self.cursor = sym_advance(sym).map(|w| (x.saturating_add(w), y));
    }
}

/// 符号写入后终端光标的列推进量：
/// - 空串（ratatui 宽字符的「续半」占位 cell）→ 0；
/// - ASCII 与我们用到的制表/块元素/几何单宽字符 → 1；
/// - CJK/全角 → 2；
/// - 其余歧义字符（▶ ⏸  等）→ `None`（不可靠，强制下次重定位，宁可多发一次定位也不糊屏）。
fn sym_advance(sym: &str) -> Option<u16> {
    let mut chars = sym.chars();
    let Some(c) = chars.next() else {
        return Some(0);
    };
    if c.is_ascii() {
        return Some(1);
    }
    // 单宽：制表符/块元素/几何/杂项符号（我们 playfield/HUD 用到的）
    if matches!(c,
        '│' | '─' | '═' | '├' | '┤' | '┬' | '┴' | '┼' | '╔' | '╗' | '╚' | '╝' | '║'
        | '░' | '▒' | '▓' | '█' | '▀' | '▄' | '▌' | '▐'
        | '●' | '○' | '◆' | '◇' | '★' | '☆' | '·'
    ) {
        return Some(1);
    }
    if is_fullwidth(c) {
        return Some(2);
    }
    None // 歧义/未知：保守重定位
}

/// 全角判定（CJK 表意/假名/谚文/全角标点等，终端按 2 列渲染）。
fn is_fullwidth(c: char) -> bool {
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

/// 把 (fg, bg, modifier_bits) 写成 ANSI SGR 序列（省略 Reset 与 0 值）。
fn push_style(buf: &mut Vec<u8>, style: (Color, Color, u16)) {
    let (fg, bg, modifier) = style;
    let mut sgr = String::from("\x1b[");
    let mut first = true;
    let mut push = |sgr: &mut String, s: String| {
        if !first {
            sgr.push(';');
        }
        first = false;
        sgr.push_str(&s);
    };
    // modifier（按位解析）
    if modifier & 0b0000_0000_0001 != 0 {
        push(&mut sgr, "1".into()); // BOLD
    }
    if modifier & 0b0000_0000_0010 != 0 {
        push(&mut sgr, "2".into()); // DIM
    }
    if modifier & 0b0000_0000_0100 != 0 {
        push(&mut sgr, "3".into()); // ITALIC
    }
    if modifier & 0b0000_0000_1000 != 0 {
        push(&mut sgr, "4".into()); // UNDERLINED
    }
    if modifier & 0b0000_0010_0000 != 0 {
        push(&mut sgr, "5".into()); // RAPID_BLINK
    }
    if modifier & 0b0000_0100_0000 != 0 {
        push(&mut sgr, "7".into()); // REVERSED
    }
    match fg {
        Color::Reset => {}
        Color::Black => push(&mut sgr, "30".into()),
        Color::Red => push(&mut sgr, "31".into()),
        Color::Green => push(&mut sgr, "32".into()),
        Color::Yellow => push(&mut sgr, "33".into()),
        Color::Blue => push(&mut sgr, "34".into()),
        Color::Magenta => push(&mut sgr, "35".into()),
        Color::Cyan => push(&mut sgr, "36".into()),
        Color::Gray => push(&mut sgr, "37".into()), // ANSI white
        Color::DarkGray => push(&mut sgr, "90".into()),
        Color::LightRed => push(&mut sgr, "91".into()),
        Color::LightGreen => push(&mut sgr, "92".into()),
        Color::LightYellow => push(&mut sgr, "93".into()),
        Color::LightBlue => push(&mut sgr, "94".into()),
        Color::LightMagenta => push(&mut sgr, "95".into()),
        Color::LightCyan => push(&mut sgr, "96".into()),
        Color::White => push(&mut sgr, "97".into()),
        Color::Rgb(r, g, b) => push(&mut sgr, format!("38;2;{r};{g};{b}")),
        Color::Indexed(n) => push(&mut sgr, format!("38;5;{n}")),
    }
    match bg {
        Color::Reset => {}
        Color::Black => push(&mut sgr, "40".into()),
        Color::Red => push(&mut sgr, "41".into()),
        Color::Green => push(&mut sgr, "42".into()),
        Color::Yellow => push(&mut sgr, "43".into()),
        Color::Blue => push(&mut sgr, "44".into()),
        Color::Magenta => push(&mut sgr, "45".into()),
        Color::Cyan => push(&mut sgr, "46".into()),
        Color::Gray => push(&mut sgr, "47".into()),
        Color::DarkGray => push(&mut sgr, "100".into()),
        Color::LightRed => push(&mut sgr, "101".into()),
        Color::LightGreen => push(&mut sgr, "102".into()),
        Color::LightYellow => push(&mut sgr, "103".into()),
        Color::LightBlue => push(&mut sgr, "104".into()),
        Color::LightMagenta => push(&mut sgr, "105".into()),
        Color::LightCyan => push(&mut sgr, "106".into()),
        Color::White => push(&mut sgr, "107".into()),
        Color::Rgb(r, g, b) => push(&mut sgr, format!("48;2;{r};{g};{b}")),
        Color::Indexed(n) => push(&mut sgr, format!("48;5;{n}")),
    }
    if !first {
        sgr.push('m');
        buf.extend_from_slice(sgr.as_bytes());
    }
}

impl Backend for BufferedBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        for (x, y, cell) in content {
            self.put_cell(x, y, cell);
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.buf.extend_from_slice(b"\x1b[?25l");
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.buf.extend_from_slice(b"\x1b[?25h");
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(Position { x: 0, y: 0 })
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let p = position.into();
        self.set_cursor(p.x, p.y);
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        // 整屏清空 + 回原点（full-redraw 模式用）
        self.buf.extend_from_slice(b"\x1b[2J\x1b[H");
        self.cursor = Some((0, 0));
        self.last_style = None;
        Ok(())
    }

    fn size(&self) -> io::Result<Size> {
        Ok(self.size)
    }

    fn window_size(&mut self) -> io::Result<ratatui::backend::WindowSize> {
        Ok(ratatui::backend::WindowSize {
            columns_rows: self.size,
            pixels: Size::default(),
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;
    use ratatui::style::Style;

    #[test]
    fn draw_emits_position_and_symbol() {
        let mut b = BufferedBackend::new();
        let cell = Cell::new("A");
        b.draw(vec![(2u16, 3u16, &cell)].into_iter()).unwrap();
        assert!(
            String::from_utf8_lossy(&b.buf).contains("\x1b[4;3H"),
            "应输出 1-based 光标定位，got: {:?}",
            String::from_utf8_lossy(&b.buf)
        );
        assert!(String::from_utf8_lossy(&b.buf).ends_with('A'));
    }

    #[test]
    fn style_emitted_once_for_same_cells() {
        let mut b = BufferedBackend::new();
        let style = Style::default().fg(Color::Red).add_modifier(Modifier::BOLD);
        let mut c1 = Cell::new("a");
        c1.set_style(style);
        let mut c2 = Cell::new("b");
        c2.set_style(style);
        b.draw(vec![(0u16, 0u16, &c1), (1u16, 0u16, &c2)].into_iter()).unwrap();
        let s = String::from_utf8_lossy(&b.buf);
        // 第二个 cell 不应重复样式序列（只出现一次 BOLD+红）
        assert_eq!(s.matches("\x1b[1;31m").count(), 1, "got: {s}");
        assert!(s.ends_with("ab"), "两字符应紧跟在单一样式序列后，got: {s}");
    }

    #[test]
    fn flush_frame_wraps_2026() {
        let mut b = BufferedBackend::new();
        let cell = Cell::new("X");
        b.draw(vec![(0u16, 0u16, &cell)].into_iter()).unwrap();
        b.flush_frame(true).unwrap();
        // 直接检查内部 buf 已被清空（写出内容无法在此处捕获，交由集成验收）
        assert!(b.buf.is_empty());
    }

    #[test]
    fn non_adjacent_same_style_repositions_cursor() {
        // 回归：同样式但**不相邻**的两个变化 cell 必须各自定位，否则糊屏。
        let mut b = BufferedBackend::new();
        let style = Style::default().fg(Color::Red);
        let mut c1 = Cell::new("a");
        c1.set_style(style);
        let mut c2 = Cell::new("b");
        c2.set_style(style);
        b.draw(vec![(0u16, 0u16, &c1), (5u16, 0u16, &c2)].into_iter())
            .unwrap();
        let s = String::from_utf8_lossy(&b.buf);
        assert!(
            s.contains("\x1b[1;1H") && s.contains("\x1b[1;6H"),
            "不相邻同样式 cell 必须各发一次定位，got: {s:?}"
        );
    }

    #[test]
    fn wide_char_tracked_and_ambiguous_forces_reposition() {
        // 全角字符宽度已知(=2)：后续落在正确列的 cell 不需要重定位（光标追踪准确）。
        let mut b = BufferedBackend::new();
        let style = Style::default().fg(Color::White);
        let mut cw = Cell::new("分");
        cw.set_style(style);
        let mut cn = Cell::new("x");
        cn.set_style(style);
        b.draw(vec![(0u16, 0u16, &cw), (2u16, 0u16, &cn)].into_iter())
            .unwrap();
        let s = String::from_utf8_lossy(&b.buf);
        assert_eq!(
            s.matches("\x1b[").filter(|_| true).count(),
            // 仅一次定位（首个 cell）+ 一次 SGR；第二个 cell 不重定位
            2,
            "全角后正确列不应重定位，got: {s:?}"
        );

        // 歧义字符（▶，不在单宽白名单也非全角）→ 宽度不可靠 → 强制下次重定位。
        let mut b2 = BufferedBackend::new();
        let mut ca = Cell::new("▶");
        ca.set_style(style);
        let mut cn2 = Cell::new("x");
        cn2.set_style(style);
        b2.draw(vec![(0u16, 0u16, &ca), (1u16, 0u16, &cn2)].into_iter())
            .unwrap();
        let s2 = String::from_utf8_lossy(&b2.buf);
        assert!(
            s2.contains("\x1b[1;2H"),
            "歧义字符后必须重定位，got: {s2:?}"
        );
    }
}

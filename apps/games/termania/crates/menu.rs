//! 选曲菜单子命令（计划 M6 / §8 第 4 条）：扫描目录递归 *.osu，列表显示元信息，
//! ↑/↓ 选择、Enter 游玩、q 退出；不做音频预览。

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Terminal;

use crate::chart::parser::parse_chart;
use crate::main_loop::run_play;
use crate::render::backend::{probe_2026, BufferedBackend};
use crate::util::{disp_width, fill_rect, truncate_disp, TerminalGuard};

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

    // TUI 列表（RAII：函数返回时自动恢复终端）
    let _guard = TerminalGuard::enter()?;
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
                // 退出菜单 TUI，进入游玩（须先恢复终端：return 表达式先于 guard Drop 求值）
                drop(_guard);
                return run_play(path, false, None, full_redraw);
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        Ok(())
    })();
    result // _guard 于函数返回时 Drop，自动恢复终端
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

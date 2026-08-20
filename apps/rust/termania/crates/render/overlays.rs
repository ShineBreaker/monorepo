//! 覆盖层渲染：暂停模态 + 结算面板（纯绘制，状态由 main_loop 持有）。

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::chart::model::Chart;
use crate::judge::score::ScoreState;
use crate::util::{fill_rect, line_centered, truncate_disp};

/// 暂停模态（lazer 风格：标题 + 三色按钮 + 统计页脚）。
/// 操作：Esc/1 继续 · R/2 重试 · Q/3 退出。
pub fn render_pause_modal(area: Rect, buf: &mut Buffer, progress: f64, acc: f64) {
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
pub fn render_results_panel(
    area: Rect,
    buf: &mut Buffer,
    chart: &Chart,
    score: &ScoreState,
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

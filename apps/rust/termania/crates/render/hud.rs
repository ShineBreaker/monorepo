//! HUD（计划 §3.9 hud.rs，UI 重做）：三列布局（`test/text_art.txt` 草图 + lazer 打磨）：
//! - 左列 = 厚血条（顶 3 行）+ 曲名/作者 + 状态行（时间/时钟/警告/F3）
//! - 中列顶 = Combo 框（居中，落在轨道场上方）
//! - 右列 = 分数（顶）+ 准确率 + 详细判定框（底）
//! - `JudgementBubble`：判定字居中显示在轨道场正中
//! - `Bg`：不透明底色 widget（遮挡终端背景图，修复背景溢出）

use std::collections::VecDeque;

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget};

use crate::chart::model::Chart;
use crate::judge::score::ScoreState;
use crate::judge::{windows::Judgement, JudgeEvent};

/// 左右状态面板宽度（字符列）。
pub const SIDE_PANEL_W: u16 = 22;
/// 中列顶部 Combo 框占用行数（轨道场从其下方开始）。
pub const COMBO_TOP_H: u16 = 4;

/// 不透明底色：填满区域，杜绝终端背景图透出（「背景溢出」修复）。
pub struct Bg(pub Color);

/// HUD 文本区的统一底色（与旧全屏 Bg 一致）。
///
/// 移除全屏 Bg 后，HUD 的 `Paragraph` 文本 Style 多为 `fg(..)` 不含 bg，
/// cell 的 bg 会留在默认 `Color::Reset`。在流式 SGR 输出下，Reset 被省略 →
/// 终端沿用上一条 bg（可能来自键床/音符/血条）→ 数字背景串入别色。
/// 给 HUD 区域铺此底色，让文本 cell 有明确 bg，杜绝串色。
pub const HUD_BG: Color = Color::Rgb(8, 9, 12);

impl Widget for Bg {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // 高效铺底：直接对 content 切片逐 cell 赋模板（fg=bg=底色），替代逐 cell
        // buf[(x,y)] 索引。fg 一并设为底色：未被后续文本覆盖的空格 cell，其 fg 不会
        // 残留上一帧的音符色（ratatui 双缓冲下 buffer 残留前帧内容）。
        let bw = buf.area.width as usize;
        let x0 = area.x as usize;
        let w = area.width as usize;
        if x0 >= bw || w == 0 || area.height == 0 {
            return;
        }
        let x_end = (x0 + w).min(bw);
        let cols = x_end - x0;
        let mut cell = Cell::new(" ");
        cell.set_fg(self.0);
        cell.set_bg(self.0);
        for y in area.y..area.bottom() {
            let row = y as usize * bw + x0;
            for i in 0..cols {
                buf.content[row + i] = cell.clone();
            }
        }
    }
}

/// 帧时间直方图（F3 切换）：固定 1ms 桶，记录最近 N 帧，统计 p50/p95/p99 与抖动。
pub struct FrameStats {
    /// 每帧间隔（ms），环形缓冲
    buf: Vec<f32>,
    head: usize,
    count: usize,
    /// 是否显示（F3 切换）
    pub visible: bool,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameStats {
    pub fn new() -> Self {
        Self {
            buf: vec![0.0; 512],
            head: 0,
            count: 0,
            visible: false,
        }
    }

    /// 记录一帧间隔（ms）。
    pub fn record(&mut self, dt_ms: f32) {
        self.buf[self.head] = dt_ms;
        self.head = (self.head + 1) % self.buf.len();
        self.count = (self.count + 1).min(self.buf.len());
    }

    /// 分位数（ms）：排序后取 p 分位；样本不足时返回最大样本。
    pub fn percentile(&self, p: f32) -> f32 {
        if self.count == 0 {
            return 0.0;
        }
        let mut v: Vec<f32> = self.buf[..self.count].to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let idx = ((self.count as f32 - 1.0) * p) as usize;
        v[idx.min(self.count - 1)]
    }

    /// 批量分位数：排序一次，返回各 p 对应值。一帧内多处需要 p50/p95/p99 时
    /// 用本方法替代多次 `percentile` 调用，省去重复 to_vec()+sort 的堆分配。
    pub fn percentiles(&self, ps: &[f32]) -> Vec<f32> {
        if self.count == 0 {
            return vec![0.0; ps.len()];
        }
        let mut v: Vec<f32> = self.buf[..self.count].to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        ps.iter()
            .map(|&p| {
                let idx = ((self.count as f32 - 1.0) * p) as usize;
                v[idx.min(self.count - 1)]
            })
            .collect()
    }

    pub fn avg(&self) -> f32 {
        if self.count == 0 {
            return 0.0;
        }
        self.buf[..self.count].iter().sum::<f32>() / self.count as f32
    }
}

/// 判定字样式（M3）。
fn judgement_style(j: Judgement) -> Style {
    match j {
        Judgement::Max => Style::default()
            .fg(Color::LightYellow)
            .add_modifier(Modifier::BOLD),
        Judgement::Perfect300 => Style::default().fg(Color::White),
        Judgement::Good200 => Style::default().fg(Color::LightBlue),
        Judgement::Ok100 => Style::default().fg(Color::LightGreen),
        Judgement::Meh50 => Style::default().fg(Color::LightMagenta),
        Judgement::Miss => Style::default()
            .fg(Color::LightRed)
            .add_modifier(Modifier::BOLD),
    }
}

/// 判定事件 → (显示字, 样式)。GhostTap 不显示。
fn judgement_label(je: &JudgeEvent) -> Option<(String, Style)> {
    match je {
        JudgeEvent::Hit {
            judgement, is_tail, ..
        } => {
            let label = if *is_tail {
                format!("{}·尾", judgement.label())
            } else {
                judgement.label().to_string()
            };
            Some((label, judgement_style(*judgement)))
        }
        JudgeEvent::MissNote { is_tail, .. } => {
            let label = if *is_tail { "MISS·尾" } else { "MISS" };
            Some((label.to_string(), judgement_style(Judgement::Miss)))
        }
        JudgeEvent::GhostTap { .. } => None,
    }
}

/// 三列 HUD：左状态列 + 中列顶 Combo + 右状态列。
pub struct Hud<'a> {
    pub chart: &'a Chart,
    pub song_pos_ms: f64,
    pub total_ms: f64,
    pub stats: &'a FrameStats,
    pub audio_fallback: bool,
    /// Kitty 协议可用（false → LN 尾判不可靠警告）
    pub kitty_ok: bool,
    pub score: &'a ScoreState,
    /// 最近判定事件（JudgementBubble 用；主循环负责 0.8s 衰减裁剪）
    pub recent_judgements: &'a VecDeque<(JudgeEvent, f64)>,
    /// 暂停中（状态行显示）
    pub paused: bool,
    /// 最近 hitsound 触发延迟（ms，F3 显示）
    pub hitsound_delay_ms: f64,
    /// 当前 audio_offset（ms，`-`/`=` 实时微调；校准显示）
    pub audio_offset_ms: f64,
}

impl Widget for Hud<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < SIDE_PANEL_W * 2 + 8 || area.height < 12 {
            return; // 启动尺寸校验已保证，这里防御
        }
        let left = Rect::new(area.x, area.y, SIDE_PANEL_W, area.height);
        let right = Rect::new(
            area.right().saturating_sub(SIDE_PANEL_W),
            area.y,
            SIDE_PANEL_W,
            area.height,
        );
        let center = Rect::new(
            area.x + SIDE_PANEL_W,
            area.y,
            area.width.saturating_sub(SIDE_PANEL_W * 2),
            area.height,
        );
        // 给左右状态列铺不透明底色（中列的 combo 框/判定字自带样式，下落区由
        // Playfield 管）。修复：移除全屏 Bg 后，Paragraph 文本 Style 不含 bg，
        // cell bg 留在 Reset → 流式 SGR 沿用上一条 bg → 数字背景串色。
        // 仅铺 HUD 两列（22×H ×2），远小于全屏遍历，保留性能优化。
        Bg(HUD_BG).render(left, buf);
        Bg(HUD_BG).render(right, buf);
        self.render_left(left, buf);
        self.render_combo(center, buf);
        self.render_right(right, buf);
    }
}

impl Hud<'_> {
    /// 左列：厚血条（3 行）+ 曲名/作者 + 状态行。
    fn render_left(&self, area: Rect, buf: &mut Buffer) {
        if area.height < 6 {
            return;
        }
        let hp = self.score.hp.clamp(0.0, 1.0);
        let hp_color = if hp > 0.5 {
            Color::LightGreen
        } else if hp > 0.25 {
            Color::LightYellow
        } else {
            Color::LightRed
        };
        // 行 0：标签 + 百分比
        Paragraph::new(Line::from(vec![
            Span::styled(
                "Health",
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {:>5.1}%", hp * 100.0),
                Style::default().fg(hp_color),
            ),
        ]))
        .render(Rect::new(area.x, area.y, area.width, 1), buf);
        // 行 1-2：厚血条（满宽）
        let bar_w = area.width as usize;
        let filled = ((hp * bar_w as f64).round() as usize).min(bar_w);
        for row in 1..3 {
            let y = area.y + row;
            if y >= area.bottom() {
                break;
            }
            let bar = "█".repeat(filled) + &"░".repeat(bar_w.saturating_sub(filled));
            Paragraph::new(Span::styled(
                bar,
                Style::default().fg(hp_color).bg(Color::Rgb(30, 32, 38)),
            ))
            .render(Rect::new(area.x, y, area.width, 1), buf);
        }

        // 曲名 / 作者-难度（截断到面板宽）
        let w = area.width as usize;
        let title: String = self.chart.meta.title.chars().take(w).collect();
        let sub = format!("{} [{}]", self.chart.meta.artist, self.chart.meta.version);
        let sub: String = sub.chars().take(w).collect();
        Paragraph::new(Span::styled(
            title,
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(area.x, area.y + 3, area.width, 1), buf);
        Paragraph::new(Span::styled(sub, Style::default().fg(Color::DarkGray)))
            .render(Rect::new(area.x, area.y + 4, area.width, 1), buf);

        // 状态行：时间 / 时钟 / offset+偏差（校准）/ 警告 / 暂停
        let clock = if self.audio_fallback {
            "模拟"
        } else {
            "音频"
        };
        let mut status = format!(
            "{:>5.1}/{:.1}s 时钟:{} offset:{:+.0}",
            self.song_pos_ms / 1000.0,
            self.total_ms / 1000.0,
            clock,
            self.audio_offset_ms
        );
        if let Some(dev) = self.score.hit_dev_mean() {
            // 平均命中偏差：玩家调 offset 到 dev ≈ 0 即为最优（校准指标）
            status.push_str(&format!(" dev:{dev:+.0}"));
        }
        if self.paused {
            status = format!("⏸ {status}");
        }
        let status: String = status.chars().take(w).collect();
        Paragraph::new(Span::styled(status, Style::default().fg(Color::DarkGray)))
            .render(Rect::new(area.x, area.y + 5, area.width, 1), buf);
        if !self.kitty_ok {
            let warn: String = "⚠ 无 Release：LN 尾判靠超时".chars().take(w).collect();
            Paragraph::new(Span::styled(warn, Style::default().fg(Color::LightYellow)))
                .render(Rect::new(area.x, area.y + 6, area.width, 1), buf);
        }
        // F3 直方图（紧凑两行）：一次取全部分位数，避免多次 percentile 各排一次。
        if self.stats.visible {
            let p = self.stats.percentiles(&[0.50, 0.95, 0.99]);
            let l1 = format!("F3 p50 {:.1} p95 {:.1} p99 {:.1}", p[0], p[1], p[2]);
            let l2 = format!(
                "jit {:.1} hs {:.1} ({}f)",
                p[2] - p[0],
                self.hitsound_delay_ms,
                self.stats.count,
            );
            Paragraph::new(Span::styled(l1, Style::default().fg(Color::LightYellow)))
                .render(Rect::new(area.x, area.y + 7, area.width, 1), buf);
            Paragraph::new(Span::styled(l2, Style::default().fg(Color::LightYellow)))
                .render(Rect::new(area.x, area.y + 8, area.width, 1), buf);
        }
    }

    /// 中列顶：Combo 框（居中，落在轨道场上方 COMBO_TOP_H 行内）。
    fn render_combo(&self, area: Rect, buf: &mut Buffer) {
        if area.width < 8 || area.height < COMBO_TOP_H {
            return;
        }
        let bw = 16u16.min(area.width.saturating_sub(2));
        let bx = area.x + area.width.saturating_sub(bw) / 2;
        let cb = Rect::new(bx, area.y + 1, bw, 3);
        Block::bordered()
            .border_style(Style::default().fg(Color::DarkGray))
            .render(cb, buf);
        let inner = Rect::new(cb.x + 1, cb.y, cb.width.saturating_sub(2), 1);
        Paragraph::new(Span::styled("Combo", Style::default().fg(Color::DarkGray)))
            .alignment(Alignment::Center)
            .render(inner, buf);
        let inner2 = Rect::new(cb.x + 1, cb.y + 1, cb.width.saturating_sub(2), 1);
        Paragraph::new(Span::styled(
            format!("{}", self.score.combo),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ))
        .alignment(Alignment::Center)
        .render(inner2, buf);
    }

    /// 右列：分数（顶，右对齐）+ 准确率 + 详细判定框（底）。
    fn render_right(&self, area: Rect, buf: &mut Buffer) {
        if area.height < 10 {
            return;
        }
        // 分数（右对齐，大号）
        Paragraph::new(Span::styled(
            format!("{:>8}", self.score.score_v2()),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ))
        .alignment(Alignment::Right)
        .render(Rect::new(area.x, area.y, area.width, 1), buf);
        Paragraph::new(Span::styled("SCORE", Style::default().fg(Color::DarkGray)))
            .alignment(Alignment::Right)
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
        // 准确率
        Paragraph::new(Span::styled(
            format!("{:.2}%", self.score.acc() * 100.0),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ))
        .alignment(Alignment::Right)
        .render(Rect::new(area.x, area.y + 2, area.width, 1), buf);
        Paragraph::new(Span::styled("ACC", Style::default().fg(Color::DarkGray)))
            .alignment(Alignment::Right)
            .render(Rect::new(area.x, area.y + 3, area.width, 1), buf);

        // 详细判定框（底部 9 行：边框 2 + 标题 1 + 六档判定）
        let db = Rect::new(area.x, area.bottom().saturating_sub(9), area.width, 9);
        Block::bordered()
            .border_style(Style::default().fg(Color::DarkGray))
            .render(db, buf);
        let inner_w = db.width.saturating_sub(2) as usize;
        let rows: [(String, u64, Style); 7] = [
            (
                "详细判定".into(),
                0,
                Style::default()
                    .fg(Color::LightYellow)
                    .add_modifier(Modifier::BOLD),
            ),
            (
                "MAX".into(),
                self.score.n_max,
                judgement_style(Judgement::Max),
            ),
            (
                "300".into(),
                self.score.n_300,
                judgement_style(Judgement::Perfect300),
            ),
            (
                "200".into(),
                self.score.n_200,
                judgement_style(Judgement::Good200),
            ),
            (
                "100".into(),
                self.score.n_100,
                judgement_style(Judgement::Ok100),
            ),
            (
                "50".into(),
                self.score.n_50,
                judgement_style(Judgement::Meh50),
            ),
            (
                "MISS".into(),
                self.score.n_miss,
                judgement_style(Judgement::Miss),
            ),
        ];
        for (i, (label, n, style)) in rows.iter().enumerate() {
            let y = db.y + 1 + i as u16;
            let text = if i == 0 {
                label.clone()
            } else {
                right_padded(label, &format!("{n}"), inner_w)
            };
            Paragraph::new(Line::from(Span::styled(text, *style)))
                .render(Rect::new(db.x + 1, y, db.width.saturating_sub(2), 1), buf);
        }
    }
}

/// 左标签 + 右数字，中间空格填充到 `width`（超宽则截断标签）。
fn right_padded(label: &str, num: &str, width: usize) -> String {
    let nw = num.chars().count();
    if nw >= width {
        return num.chars().take(width).collect();
    }
    let lw = width - nw;
    let lab: String = label.chars().take(lw).collect();
    let pad = lw.saturating_sub(lab.chars().count());
    format!("{}{}{}", lab, " ".repeat(pad), num)
}

/// 判定字气泡：显示最近一个判定在轨道场正中（居中）。
pub struct JudgementBubble<'a> {
    pub recent_judgements: &'a VecDeque<(JudgeEvent, f64)>,
    /// 判定线位置偏移（与 Playfield 相同；判定字显示在判定线上方 2 行）
    pub judge_line_offset: i32,
}

impl Widget for JudgementBubble<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let Some((label, style)) = self
            .recent_judgements
            .back()
            .and_then(|(je, _)| judgement_label(je))
        else {
            return;
        };
        // 判定字跟随判定线（默认判定线在区域倒数第 3 行，气泡在其上方 2 行）
        let y = (area.y as i32 + area.height as i32 - 3 + self.judge_line_offset - 2)
            .clamp(area.y as i32, area.bottom() as i32 - 1) as u16;
        let len = label.chars().count() as u16;
        let x = (area.x + area.width / 2).saturating_sub(len / 2);
        Paragraph::new(Line::from(Span::styled(
            label,
            style.add_modifier(Modifier::BOLD),
        )))
        .render(Rect::new(x, y, len.max(1).min(area.width), 1), buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_record_and_percentile() {
        let mut s = FrameStats::new();
        for _ in 0..10 {
            s.record(1.0);
        }
        for _ in 0..10 {
            s.record(3.0);
        }
        assert!((s.avg() - 2.0).abs() < 1e-6);
        assert!((s.percentile(0.5) - 1.0).abs() < 1e-6, "p50 应 ≈1");
        assert!((s.percentile(0.95) - 3.0).abs() < 1e-6, "p95 应 ≈3");
    }

    #[test]
    fn stats_empty_ok() {
        let s = FrameStats::new();
        assert_eq!(s.percentile(0.99), 0.0);
        assert_eq!(s.avg(), 0.0);
    }

    #[test]
    fn judgement_bubble_follows_judge_line() {
        use crate::judge::windows::Judgement;
        use crate::judge::JudgeEvent;
        let mut q: VecDeque<(JudgeEvent, f64)> = VecDeque::new();
        q.push_back((
            JudgeEvent::Hit {
                judgement: Judgement::Max,
                lane: 0,
                is_tail: false,
                is_hold: false,
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
            0.0,
        ));
        let area = Rect::new(0, 0, 40, 24);
        // 默认（offset=0）：判定线在 bottom-3=21 行，判定字在 21-2=19 行
        let mut buf = Buffer::empty(area);
        JudgementBubble {
            recent_judgements: &q,
            judge_line_offset: 0,
        }
        .render(area, &mut buf);
        let row_text = |b: &Buffer, y: u16| -> String {
            (0..area.width)
                .map(|x| b[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect()
        };
        let y_default = (0..24).find(|&y| row_text(&buf, y).contains("MAX"));
        assert_eq!(y_default, Some(19), "默认判定字应在 y=19");
        // offset=-4：判定线 17 行，判定字 15 行
        let mut buf2 = Buffer::empty(area);
        JudgementBubble {
            recent_judgements: &q,
            judge_line_offset: -4,
        }
        .render(area, &mut buf2);
        let y_off = (0..24).find(|&y| row_text(&buf2, y).contains("MAX"));
        assert_eq!(y_off, Some(15), "offset=-4 判定字应上移到 y=15");
    }

    #[test]
    fn judgement_label_maps_events() {
        use crate::judge::windows::Judgement;
        let je = JudgeEvent::Hit {
            judgement: Judgement::Max,
            lane: 0,
            is_tail: true,
            is_hold: true,
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let (label, _) = judgement_label(&je).unwrap();
        assert_eq!(label, "MAX·尾");
        let je = JudgeEvent::MissNote {
            lane: 1,
            is_tail: false,
        };
        let (label, _) = judgement_label(&je).unwrap();
        assert_eq!(label, "MISS");
    }

    #[test]
    fn bubble_ignores_ghost_tap() {
        let je = JudgeEvent::GhostTap { lane: 2 };
        assert!(judgement_label(&je).is_none());
    }

    #[test]
    fn right_padded_aligns() {
        // width=10, num="123"(3) → label 区 7 列：MAX(3)+4 空格
        assert_eq!(right_padded("MAX", "123", 10), "MAX    123");
        assert_eq!(right_padded("MISS", "0", 6), "MISS 0");
        // 数字超宽：截断到 width
        assert_eq!(right_padded("X", "12345", 3), "123");
    }
}

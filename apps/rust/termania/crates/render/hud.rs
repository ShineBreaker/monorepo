//! HUD（计划 §3.9 hud.rs）：三列布局（test/text_art.txt 草图）：
//! - 左列 = Health 血条（顶）+ Combo 框（底）
//! - 中列顶部 = 歌名/时间/能力警告 + F3 直方图
//! - 右列 = 分数（顶）+ ACC + 详细判定框（底）
//! - `JudgementBubble`：判定字显示在判定线上方（轨道中央）

use std::collections::VecDeque;

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget};

use crate::chart::model::Chart;
use crate::judge::score::ScoreState;
use crate::judge::{windows::Judgement, JudgeEvent};

/// 左右状态面板宽度（字符列）：血条/Combo 框与分数/ACC/详细判定框的最小容纳宽度。
pub const SIDE_PANEL_W: u16 = 20;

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
            judgement,
            is_tail,
            ..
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

/// 三列 HUD：左状态列 + 中列顶部信息 + 右状态列。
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
    /// 暂停中（顶部时间前显示）
    pub paused: bool,
    /// 最近 hitsound 触发延迟（ms，F3 显示）
    pub hitsound_delay_ms: f64,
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
        self.render_left(left, buf);
        self.render_top(center, buf);
        self.render_right(right, buf);
    }
}

impl Hud<'_> {
    /// 左列：行 0 Health 血条；底部 4 行 Combo 框。
    fn render_left(&self, area: Rect, buf: &mut Buffer) {
        if area.height < 6 {
            return;
        }
        // 血条（横向）：`Health ` 标签 + 剩余宽度条
        let label_w = "Health ".len() as u16;
        let bar_w = area.width.saturating_sub(label_w).max(4) as usize;
        let hp = self.score.hp.clamp(0.0, 1.0);
        let filled = ((hp * bar_w as f64).round() as usize).min(bar_w);
        let bar = "█".repeat(filled) + &"░".repeat(bar_w - filled);
        let hp_color = if hp > 0.5 {
            Color::LightGreen
        } else if hp > 0.25 {
            Color::LightYellow
        } else {
            Color::LightRed
        };
        Paragraph::new(Line::from(vec![
            Span::styled(
                "Health ",
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(bar, Style::default().fg(hp_color)),
        ]))
        .render(Rect::new(area.x, area.y, area.width, 1), buf);

        // Combo 框（底部 4 行）：标签 + 当前连击
        let cb = Rect::new(
            area.x,
            area.bottom().saturating_sub(4),
            area.width,
            4,
        );
        Block::bordered()
            .border_style(Style::default().fg(Color::DarkGray))
            .render(cb, buf);
        let inner = Rect::new(cb.x + 1, cb.y + 1, cb.width.saturating_sub(2), 2);
        Paragraph::new(Line::from(Span::styled(
            "Combo",
            Style::default().fg(Color::DarkGray),
        )))
        .render(Rect::new(inner.x, inner.y, inner.width, 1), buf);
        Paragraph::new(Line::from(Span::styled(
            format!("{}", self.score.combo),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(inner.x, inner.y + 1, inner.width, 1), buf);
    }

    /// 中列顶部：行 0 歌名（左）+ 时间/警告（右）；行 1 F3 直方图。
    fn render_top(&self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 {
            return;
        }
        let title = format!(
            "{} - {} [{}]",
            self.chart.meta.artist, self.chart.meta.title, self.chart.meta.version
        );
        let mut right = format!(
            "t={:.1}/{:.1}s {}",
            self.song_pos_ms / 1000.0,
            self.total_ms / 1000.0,
            if self.audio_fallback {
                "时钟:模拟"
            } else {
                "时钟:音频"
            }
        );
        if !self.kitty_ok {
            right = format!("⚠ {right}");
        }
        if self.paused {
            right = format!("⏸ {right}");
        }
        let right_w = right.chars().count() as u16;
        let title_max = area.width.saturating_sub(right_w + 2) as usize;
        let title: String = title.chars().take(title_max).collect();
        let pad = area
            .width
            .saturating_sub(title.chars().count() as u16 + right_w);
        Paragraph::new(Line::from(vec![
            Span::styled(
                title,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(pad as usize)),
            Span::styled(right, Style::default().fg(Color::DarkGray)),
        ]))
        .render(Rect::new(area.x, area.y, area.width, 1), buf);

        // F3 直方图（行 1）
        if self.stats.visible && area.height >= 2 {
            let line = format!(
                "F3 avg {:.2} p50 {:.2} p95 {:.2} p99 {:.2} jit {:.2} hs {:.2} [{}]",
                self.stats.avg(),
                self.stats.percentile(0.50),
                self.stats.percentile(0.95),
                self.stats.percentile(0.99),
                self.stats.percentile(0.99) - self.stats.percentile(0.50),
                self.hitsound_delay_ms,
                if self.stats.count == 0 {
                    "..".to_string()
                } else {
                    format!("{}帧", self.stats.count)
                }
            );
            Paragraph::new(Span::styled(line, Style::default().fg(Color::LightYellow)))
                .render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
        }
    }

    /// 右列：行 0 分数（右对齐）；行 2-3 ACC；底部 9 行详细判定框。
    fn render_right(&self, area: Rect, buf: &mut Buffer) {
        if area.height < 10 {
            return;
        }
        // 分数（右对齐）
        Paragraph::new(Line::from(Span::styled(
            format!("分数 {}", self.score.score_v2()),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        )))
        .alignment(Alignment::Right)
        .render(Rect::new(area.x, area.y, area.width, 1), buf);

        // ACC
        Paragraph::new(Line::from(Span::styled(
            "ACC",
            Style::default().fg(Color::DarkGray),
        )))
        .render(Rect::new(area.x, area.y + 2, area.width, 1), buf);
        Paragraph::new(Line::from(Span::styled(
            format!("{:.2}%", self.score.acc() * 100.0),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(area.x, area.y + 3, area.width, 1), buf);

        // 详细判定框（底部 9 行：边框 2 + 标题 1 + 六档判定）
        let db = Rect::new(
            area.x,
            area.bottom().saturating_sub(9),
            area.width,
            9,
        );
        Block::bordered()
            .border_style(Style::default().fg(Color::DarkGray))
            .render(db, buf);
        let rows: [(String, u64, Style); 7] = [
            ("详细判定".into(), 0, Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
            ("MAX".into(), self.score.n_max, judgement_style(Judgement::Max)),
            ("300".into(), self.score.n_300, judgement_style(Judgement::Perfect300)),
            ("200".into(), self.score.n_200, judgement_style(Judgement::Good200)),
            ("100".into(), self.score.n_100, judgement_style(Judgement::Ok100)),
            ("50".into(), self.score.n_50, judgement_style(Judgement::Meh50)),
            ("MISS".into(), self.score.n_miss, judgement_style(Judgement::Miss)),
        ];
        for (i, (label, n, style)) in rows.iter().enumerate() {
            let y = db.y + 1 + i as u16;
            let text = if i == 0 {
                label.clone()
            } else {
                format!("{label:<5}{n:>11}")
            };
            Paragraph::new(Line::from(Span::styled(text, *style)))
                .render(Rect::new(db.x + 1, y, db.width.saturating_sub(2), 1), buf);
        }
    }
}

/// 判定字气泡：显示最近一个判定在判定线正上方（轨道中央）。
/// 判定线 = area.bottom()-3（见 playfield.rs），字在其上 6 行。
pub struct JudgementBubble<'a> {
    pub recent_judgements: &'a VecDeque<(JudgeEvent, f64)>,
}

impl Widget for JudgementBubble<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 {
            return;
        }
        let Some((label, style)) = self
            .recent_judgements
            .back()
            .and_then(|(je, _)| judgement_label(je))
        else {
            return;
        };
        let y = area.bottom().saturating_sub(9);
        let len = label.chars().count() as u16;
        let x = (area.x + area.width / 2).saturating_sub(len / 2);
        Paragraph::new(Line::from(Span::styled(label, style)))
            .render(Rect::new(x, y, len.max(1), 1), buf);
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
    fn judgement_label_maps_events() {
        use crate::judge::windows::Judgement;
        let je = JudgeEvent::Hit {
            judgement: Judgement::Max,
            lane: 0,
            is_tail: true,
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
}

//! HUD（计划 §3.9 hud.rs）：标题、歌曲时间、判定字/连击/ACC/分数（M3），
//! 血条（M4），F3 帧时间直方图。

use std::collections::VecDeque;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::chart::model::Chart;
use crate::judge::score::ScoreState;
use crate::judge::{windows::Judgement, JudgeEvent};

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

/// 顶部状态栏：标题 + 判定字 + 连击/ACC/分数/血条 + 能力警告 + F3 直方图。
pub struct Hud<'a> {
    pub chart: &'a Chart,
    pub song_pos_ms: f64,
    pub total_ms: f64,
    pub stats: &'a FrameStats,
    pub audio_fallback: bool,
    /// Kitty 协议可用（false → LN 尾判不可靠警告）
    pub kitty_ok: bool,
    pub score: &'a ScoreState,
    /// 最近判定事件（含歌曲时间，主循环负责 0.8s 衰减裁剪）
    pub recent_judgements: &'a VecDeque<(JudgeEvent, f64)>,
    /// 暂停中（标题栏显示）
    pub paused: bool,
    /// 最近 hitsound 触发延迟（ms，F3 显示）
    pub hitsound_delay_ms: f64,
}

impl Widget for Hud<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.height == 0 {
            return;
        }
        // 第 1 行：标题 + 时钟 + 时间
        let title = format!(
            "{} - {} [{}] | {} | t={:.1}s/{:.1}s",
            self.chart.meta.artist,
            self.chart.meta.title,
            self.chart.meta.version,
            if self.audio_fallback {
                "时钟:墙钟模拟"
            } else {
                "时钟:音频"
            },
            self.song_pos_ms / 1000.0,
            self.total_ms / 1000.0,
        );
        let mut line1 = Line::from(Span::styled(
            title,
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
        ));
        // 能力警告（无 Kitty 协议 → LN 尾判不可靠）
        if !self.kitty_ok {
            line1.spans.push(Span::styled(
                " ⚠无键盘增强",
                Style::default().fg(Color::LightRed),
            ));
        }
        if self.paused {
            line1.spans.push(Span::styled(
                " ⏸暂停",
                Style::default().fg(Color::LightYellow),
            ));
        }
        Paragraph::new(line1).render(Rect::new(area.x, area.y, area.width, 1), buf);

        if area.height >= 2 {
            // 第 2 行：判定字（最近 3 个）+ 连击 + ACC + 分数
            let mut line2 = Vec::new();
            let mut shown = 0;
            for (je, _) in self.recent_judgements.iter().rev() {
                let (label, style) = match je {
                    JudgeEvent::Hit { judgement, is_tail, .. } => {
                        let label = if *is_tail {
                            format!("{}·尾", judgement.label())
                        } else {
                            judgement.label().to_string()
                        };
                        (label, judgement_style(*judgement))
                    }
                    JudgeEvent::MissNote { is_tail, .. } => {
                        let label = if *is_tail { "MISS·尾" } else { "MISS" };
                        (label.to_string(), judgement_style(Judgement::Miss))
                    }
                    JudgeEvent::GhostTap { .. } => continue,
                };
                line2.push(Span::styled(format!(" {label} "), style));
                shown += 1;
                if shown >= 3 {
                    break;
                }
            }
            let s = self.score;
            // 血条（计划 §3.5 最小可用：查表常数，M4 校准）
            let hp_w = 10usize;
            let hp_filled = ((s.hp * hp_w as f64).round() as usize).min(hp_w);
            let hp_bar: String = "█".repeat(hp_filled) + &"░".repeat(hp_w - hp_filled);
            let info = format!(
                "│ combo {}  ACC {:.2}%  分数 {}  HP {}",
                s.combo,
                s.acc() * 100.0,
                s.score_v2(),
                hp_bar
            );
            line2.push(Span::styled(
                info,
                Style::default().fg(Color::LightCyan),
            ));
            Paragraph::new(Line::from(line2)).render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
        }

        // F3 直方图：最后一行
        if self.stats.visible && area.height >= 5 {
            let line = format!(
                "F3: avg {:.2}ms  p50 {:.2}  p95 {:.2}  p99 {:.2}  jitter(p99-p50) {:.2}ms  hitsound {:.2}ms  [{}]",
                self.stats.avg(),
                self.stats.percentile(0.50),
                self.stats.percentile(0.95),
                self.stats.percentile(0.99),
                self.stats.percentile(0.99) - self.stats.percentile(0.50),
                self.hitsound_delay_ms,
                if self.stats.count == 0 {
                    "..".to_string()
                } else {
                    format!("{} 帧", self.stats.count)
                }
            );
            Paragraph::new(Span::styled(
                line,
                Style::default().fg(Color::LightYellow),
            ))
            .render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buf);
        }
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
}

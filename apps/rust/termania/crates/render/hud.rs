//! HUD（计划 §3.9 hud.rs）：标题、歌曲时间、F3 帧时间直方图（M2 最小版；
//! M3 加判定字/连击/ACC/分数，M4 加血条）。

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Paragraph, Widget};

use crate::chart::model::Chart;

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

/// 顶部状态栏 + 底部 F3 直方图。
pub struct Hud<'a> {
    pub chart: &'a Chart,
    pub song_pos_ms: f64,
    pub total_ms: f64,
    pub stats: &'a FrameStats,
    pub audio_fallback: bool,
}

impl Widget for Hud<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let title = format!(
            "{} - {} [{}]  {} | t={:.1}s/{:.1}s",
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
        Paragraph::new(Span::styled(
            title,
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(area.x, area.y, area.width, 1), buf);

        if self.stats.visible && area.height >= 5 {
            let line = format!(
                "F3: avg {:.2}ms  p50 {:.2}  p95 {:.2}  p99 {:.2}  jitter(p99-p50) {:.2}ms  [{}]",
                self.stats.avg(),
                self.stats.percentile(0.50),
                self.stats.percentile(0.95),
                self.stats.percentile(0.99),
                self.stats.percentile(0.99) - self.stats.percentile(0.50),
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

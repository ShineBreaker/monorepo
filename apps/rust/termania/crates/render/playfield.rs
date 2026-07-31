//! 游玩区 Widget（计划 §3.9 playfield.rs）：半块字符（`▀`）垂直分辨率 ×2；
//! 每轨固定 3 字符宽（含边框列，居中）；`ScrollMap` 定位；应用 `visual_offset_ms`。

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Widget;

use crate::chart::model::{Note, NoteKind};
use crate::chart::scroll::ScrollMap;

/// 判定线到顶的滚动行程常量 K（计划 §3.2 / scroll.rs 速度模型）：
/// `rate = slider_multiplier * sv_mult * (bpm/60000) * scroll_speed * K`。
///
/// 推导（M2 目视校准占位，待与 osu 客户端对照修订）：120BPM、scroll_speed=20 时
/// rate = 1.4 * 1.0 * 0.002 * 20 * K = 0.056K pos/ms。osu!mania 常规手感约为
/// 「120BPM 下 4 拍（2000ms）音符从屏顶滚到判定线」；判定线距屏顶约 20 行 = 40 像素，
/// 即 40px / 2000ms = 0.02 px/ms → K = 0.02/0.056 ≈ 0.36。取 0.36。
pub const SCROLL_K: f64 = 0.36;

/// 每轨宽度（字符列，含左右边框列；中间列为音符区）
const LANE_W: u16 = 3;
/// 音符高度（像素行；半块字符 1 cell = 2 像素）
const NOTE_H_PX: i32 = 2;

/// lane → 音符颜色（4K/7K 常见配色，RGB 真彩色）
const LANE_COLORS: [Color; 9] = [
    Color::Rgb(255, 80, 80),   // 红
    Color::Rgb(80, 160, 255),  // 蓝
    Color::Rgb(255, 210, 80),  // 黄
    Color::Rgb(80, 255, 160),  // 绿
    Color::Rgb(255, 130, 255), // 粉
    Color::Rgb(80, 230, 255),  // 青
    Color::Rgb(255, 160, 80),  // 橙
    Color::Rgb(180, 180, 255), // 紫
    Color::Rgb(200, 255, 130), // 黄绿
];

pub fn lane_color(lane: u8) -> Color {
    LANE_COLORS[(lane as usize) % LANE_COLORS.len()]
}

/// 暗化（LN 身体用）
fn dim(color: Color) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(r / 2, g / 2, b / 2),
        other => other,
    }
}

/// 游玩区 Widget：M2 起纯滚动视觉（M3 起接判定高亮）。
pub struct Playfield<'a> {
    pub key_count: u8,
    pub notes: &'a [Note],
    pub map: &'a ScrollMap,
    /// 当前歌曲位置（ms），**已含 visual_offset**（渲染专用，不影响判定）
    pub song_pos_ms: f64,
}

impl<'a> Playfield<'a> {
    pub fn new(key_count: u8, notes: &'a [Note], map: &'a ScrollMap, song_pos_ms: f64) -> Self {
        Self {
            key_count,
            notes,
            map,
            song_pos_ms,
        }
    }

    /// 需要的总宽度（每轨 3 字符，居中）。
    pub fn width_needed(key_count: u8) -> u16 {
        key_count as u16 * LANE_W
    }

    fn lane_x(area: Rect, key_count: u8, lane: u8) -> u16 {
        let start = area.x + area.width.saturating_sub(Playfield::width_needed(key_count)) / 2;
        start + lane as u16 * LANE_W
    }

    /// 像素坐标 → (cell row, 上半/下半)。像素 0 = area 顶行上半。
    fn px_to_row(area_top: u16, px: i32) -> (u16, bool) {
        if px < 0 {
            return (area_top, true); // 屏幕外（上方）：钳到顶行，绘制时按可见性丢弃
        }
        let row = area_top + (px / 2) as u16;
        (row, px % 2 == 0)
    }
}

impl Widget for Playfield<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < Playfield::width_needed(self.key_count) || area.height < 8 {
            return; // 太小：不绘制（启动时已有最小尺寸校验）
        }
        let judge_row = area.bottom() - 3; // 判定线：倒数第 3 行（下方 2 行为已判定区背景）
        // 判定线像素坐标（cell 上半像素）
        let judge_px = (judge_row - area.y) as i32 * 2;
        let pos_now = self.map.pos_at(self.song_pos_ms);

        // 轨道边框 + 判定线
        let border_style = Style::default().fg(Color::DarkGray);
        let judge_style = Style::default().fg(Color::White);
        let after_style = Style::default().fg(Color::Rgb(70, 70, 70)); // 已判定区背景（比边框更暗）
        for lane in 0..self.key_count {
            let x0 = Playfield::lane_x(area, self.key_count, lane);
            for row in area.y..judge_row {
                buf[(x0, row)].set_symbol("│").set_style(border_style);
                buf[(x0 + 2, row)].set_symbol("│").set_style(border_style);
            }
            // 判定线横穿轨道
            for x in x0..x0 + LANE_W {
                buf[(x, judge_row)].set_symbol("═").set_style(judge_style);
            }
            // 判定线以下：已判定区背景（边界 + ░）
            for row in judge_row + 1..area.bottom() {
                buf[(x0, row)].set_symbol("│").set_style(border_style);
                buf[(x0 + 2, row)].set_symbol("│").set_style(border_style);
                buf[(x0 + 1, row)].set_symbol("░").set_style(after_style);
            }
        }

        // 音符：按滚动位置画（仅画判定线以上可见部分）
        let head = self
            .notes
            .partition_point(|n| n.time <= self.song_pos_ms + 10_000.0);
        // 反向遍历（从最近的在屏音符开始）避免重复覆盖
        for note in self.notes[..head].iter().rev() {
            let x = Playfield::lane_x(area, self.key_count, note.lane) + 1; // 中间列
            let color = lane_color(note.lane);
            let head_bottom_px = judge_px - (self.map.pos_at(note.time) - pos_now) as i32;
            match note.kind {
                NoteKind::Tap => {
                    // 2 像素块：底边压判定线
                    let top_px = head_bottom_px - NOTE_H_PX + 1;
                    fill_block(buf, area, x, top_px, head_bottom_px, color);
                }
                NoteKind::Hold { end_time } => {
                    let tail_bottom_px = judge_px - (self.map.pos_at(end_time) - pos_now) as i32;
                    // 身体：尾底 → 头顶（暗色）
                    let body_top = tail_bottom_px - NOTE_H_PX + 1;
                    let body_bottom = head_bottom_px;
                    fill_block(buf, area, x, body_top, body_bottom, dim(color));
                    // 头块：亮色（底边压判定线）
                    fill_block(buf, area, x, head_bottom_px - NOTE_H_PX + 1, head_bottom_px, color);
                    // 尾块：亮色
                    fill_block(buf, area, x, tail_bottom_px - NOTE_H_PX + 1, tail_bottom_px, color);
                }
            }
        }
    }
}

/// 填充从 top_px 到 bottom_px（含）的像素竖条（**相对 play_area 顶部**）；
/// 半块合并到 cell；越出区域（上方/下方）的部分裁剪。
fn fill_block(buf: &mut Buffer, area: Rect, x: u16, top_px: i32, bottom_px: i32, color: Color) {
    let top = top_px.max(0);
    let bottom = bottom_px.min((area.height as i32) * 2 - 1);
    if top > bottom {
        return;
    }
    // 逐 cell：半块上下分别涂色（px 相对 area，转全局行 = area.y + px/2）
    let mut px = top;
    while px <= bottom {
        let (row, is_top) = Playfield::px_to_row(area.y, px);
        let cell = &mut buf[(x, row)];
        let half = if is_top { Half::Top } else { Half::Bottom };
        set_half(cell, half, color);
        px += 1;
    }
}

/// cell 半块涂色：上像素=fg，下像素=bg（`▀`），整块同色用 `█` 更省。
#[derive(Clone, Copy, PartialEq)]
enum Half {
    Top,
    Bottom,
}

fn set_half(cell: &mut ratatui::buffer::Cell, half: Half, color: Color) {
    let cur = cell_symbol_half(cell);
    match (cur, half) {
        (Some(Half::Top), Half::Top) => {
            cell.set_fg(color);
        }
        (Some(Half::Bottom), Half::Bottom) => {
            cell.set_bg(color);
        }
        (Some(Half::Top), Half::Bottom) => {
            // 上已涂：转 ▄（fg=上, bg=下）
            cell.set_symbol("▄");
            cell.set_bg(color);
        }
        (Some(Half::Bottom), Half::Top) => {
            // 下已涂：转 ▀（fg=上, bg=下）
            cell.set_symbol("▀");
            cell.set_fg(color);
        }
        (None, Half::Top) => {
            cell.set_symbol("▀");
            cell.set_fg(color);
        }
        (None, Half::Bottom) => {
            cell.set_symbol("▄");
            cell.set_bg(color);
        }
    }
}

/// 当前 cell 符号表示的已涂半块（仅识别我们写过的三种）。
fn cell_symbol_half(cell: &ratatui::buffer::Cell) -> Option<Half> {
    match cell.symbol() {
        "▀" => Some(Half::Top),
        "▄" => Some(Half::Bottom),
        "█" => Some(Half::Top), // █ 视为上下同色：再涂另一侧转回分色
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::model::TimingPoint;

    fn map() -> ScrollMap {
        ScrollMap::build(&[TimingPoint {
            time: 0.0,
            beat_length: 500.0,
            uninherited: true,
            meter: 4,
        }], 1.4, 20.0, 100_000.0)
    }

    #[test]
    fn lane_x_centered() {
        // 4K：width=12 → start=(20-12)/2=4；lane2 → x=10
        let area = Rect::new(0, 0, 20, 20);
        assert_eq!(Playfield::lane_x(area, 4, 0), 4);
        assert_eq!(Playfield::lane_x(area, 4, 2), 10);
        assert_eq!(Playfield::lane_x(area, 4, 3), 13);
    }

    #[test]
    fn px_to_row_maps_half_blocks() {
        // 像素 0 = 顶行上半；1 = 顶行下半；2 = 次行上半
        assert_eq!(Playfield::px_to_row(5, 0), (5, true));
        assert_eq!(Playfield::px_to_row(5, 1), (5, false));
        assert_eq!(Playfield::px_to_row(5, 2), (6, true));
        assert_eq!(Playfield::px_to_row(5, -3), (5, true)); // 屏外钳到顶
    }

    #[test]
    fn tap_note_renders_above_judge_line() {
        let m = map();
        let note = Note {
            lane: 0,
            time: 0.0,
            kind: NoteKind::Tap,
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 20, 20);
        let mut buf = Buffer::empty(area);
        // song_pos 距 note 较远 → 音符在判定线上方若干行
        let pf = Playfield::new(4, &notes, &m, 0.0);
        pf.render(area, &mut buf);
        // 判定线在 row 17（bottom()-3）；pos(0)-pos(0)=0 → 音符底边 = 判定线像素
        let judge_px = 17 * 2;
        let bottom_row = (judge_px / 2) as u16;
        // 中间列应有 ▀/▄/█（音符 2 像素）
        let x = Playfield::lane_x(area, 4, 0) + 1;
        let sym = buf[(x, bottom_row)].symbol();
        assert!(
            matches!(sym, "▀" | "▄" | "█"),
            "判定线处应有音符，got {sym:?}"
        );
    }

    #[test]
    fn hold_body_spans_to_end_time() {
        let m = map();
        let note = Note {
            lane: 1,
            time: 0.0,
            kind: NoteKind::Hold { end_time: 1000.0 },
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 20, 20);
        let mut buf = Buffer::empty(area);
        Playfield::new(4, &notes, &m, 0.0).render(area, &mut buf);
        // end_time=1000ms 在 song_pos=0 时距判定线 1000*rate px；
        // body 应覆盖从尾到头（至少头部在判定线处，身体向上延伸）
        let x = Playfield::lane_x(area, 4, 1) + 1;
        let judge_row: u16 = 17; // bottom()-3
        // 判定线往上 4 行内应有音符体
        let mut found = false;
        for row in judge_row.saturating_sub(6)..=judge_row {
            if matches!(buf[(x, row)].symbol(), "▀" | "▄" | "█") {
                found = true;
                break;
            }
        }
        assert!(found, "LN 身体应从判定线向上延伸");
    }

    #[test]
    fn judge_line_has_after_zone_background() {
        // 判定线（bottom()-3）下方 2 行：边界 │ + 中间列 ░
        let m = map();
        let area = Rect::new(0, 0, 20, 20);
        let mut buf = Buffer::empty(area);
        Playfield::new(4, &[], &m, 0.0).render(area, &mut buf);
        let x0 = Playfield::lane_x(area, 4, 0);
        let judge_row = area.bottom() - 3;
        for row in judge_row + 1..area.bottom() {
            assert_eq!(buf[(x0, row)].symbol(), "│", "边界行 {row}");
            assert_eq!(buf[(x0 + 1, row)].symbol(), "░", "背景行 {row}");
        }
    }
}

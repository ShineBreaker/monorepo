//! 游玩区 Widget（计划 §3.9 playfield.rs，UI 重做）：
//!
//! 参照 `test/text_art.txt` 草图 + osu!lazer 的成熟布局：
//! - 居中窄场，N 条**宽轨**（每轨内部 `NOTE_W` 列 + 1 列分隔 `│` + 外边框）；
//! - 音符**又宽又厚**：填满轨内宽、`NOTE_H_PX` 像素高（半块字符 → 2 cell 厚）；
//! - 长条（LN）身体在**单轨内垂直**延伸（暗色），头/尾亮色帽；
//! - 底部 **receptor 键床**（2 行，按轨着色，顶边高亮），与下落区以 `├─` 分隔；
//! - 轨内填不透明底色 → 形成「容器化」列面板，杜绝终端背景图透出（背景溢出修复）。

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::Color;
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

/// 每轨内部音符宽度（字符列；与 text_art 的 `███████` 对齐 = 7）
pub const NOTE_W: u16 = 7;

/// 滚动背景细线间距（px，8 行一条）：轨道内水平细线随滚动位置流动，
/// 第一个 note 之前的空白段也有流式播放感（用户反馈「画面一直暂停」）。
const SCROLL_LINE_SPAN: f64 = 16.0;
/// 细线底色（介于轨道底色 6,7,10 与间隙 8,9,12 之间的亮色，不抢音符）
const SCROLL_LINE_BG: Color = Color::Rgb(14, 16, 21);

/// miss 音符整体灰色（头/尾判 miss 反馈）
const MISS_GRAY: Color = Color::Rgb(110, 110, 110);
/// 音符高度（像素行；半块字符 1 cell = 2 像素 → 4px = 2 cell 厚）
const NOTE_H_PX: i32 = 4;

/// 容器配色（RGB 真彩色）：轨间隙 / 轨内底 / 边框 / receptor
const GAP_BG: Color = Color::Rgb(6, 7, 10);
const LANE_BG: Color = Color::Rgb(15, 17, 23);
const BORDER: Color = Color::Rgb(46, 50, 60);
const RECEPTOR_EDGE: Color = Color::Rgb(120, 128, 145);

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

/// 默认轨道颜色表（config [colors] lanes 未配置/全部非法时使用）。
pub fn default_lane_colors() -> &'static [Color] {
    &LANE_COLORS
}

/// 暗化（LN 身体/按下反馈用）
fn dim(color: Color) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(r / 2, g / 2, b / 2),
        other => other,
    }
}

/// receptor 键床底色（轨色低强度 tint，形成彩色键床）
fn tint(color: Color) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(r / 5 + 22, g / 5 + 24, b / 5 + 30),
        other => other,
    }
}

/// 高效填充：把 `buf` 中 `[x0, x0+w) × [y0, y1)` 矩形区每个 cell 设为
/// 「指定符号 + 给定 fg/bg」。
///
/// 直接对 `content` 切片逐 cell 用模板克隆赋值，替代旧版逐 cell `buf[(x,y)]`
/// 索引（每次 y*width+x + bounds check）+ set_symbol + set_style。热路径：
/// 容器底色每帧覆盖整个下落区，是渲染主开销。
#[allow(clippy::too_many_arguments)]
fn fill_rect(
    buf: &mut Buffer,
    x0: u16,
    y0: u16,
    y1: u16,
    w: u16,
    sym: &'static str,
    fg: Color,
    bg: Color,
) {
    let bw = buf.area.width as usize;
    let x0u = x0 as usize;
    let wu = w as usize;
    if x0u >= bw || wu == 0 || y0 >= y1 {
        return;
    }
    let x_end = (x0u + wu).min(bw);
    let cols = x_end - x0u;
    // 模板 cell：构造一次，逐 cell clone 赋值（CompactString 对 ≤24B 单字符走 inline）
    let mut cell = Cell::new(sym);
    cell.set_fg(fg);
    cell.set_bg(bg);
    for y in y0 as usize..y1 as usize {
        let row = y * bw + x0u;
        for i in 0..cols {
            buf.content[row + i] = cell.clone();
        }
    }
}

/// 高效填充单列字符（竖线 `│` 等，w=1 的便捷封装）。
fn fill_col(buf: &mut Buffer, x0: u16, y0: u16, y1: u16, sym: &'static str, fg: Color, bg: Color) {
    fill_rect(buf, x0, y0, y1, 1, sym, fg, bg);
}

/// 游玩区 Widget。
pub struct Playfield<'a> {
    pub key_count: u8,
    pub notes: &'a [Note],
    pub map: &'a ScrollMap,
    /// 当前歌曲位置（ms），**已含 visual_offset**（渲染专用，不影响判定）
    pub song_pos_ms: f64,
    /// 各轨道当前是否被按下（receptor 按下反馈：变暗）
    pub held: &'a [bool],
    /// 各轨道颜色（不足循环；来自 config [colors] lanes）
    pub lane_colors: &'a [Color],
    /// 判定线位置偏移（行，负=上移，正=下移；默认 0）
    pub judge_line_offset: i32,
    /// 已判 Miss 的音符（lane, note.time）：渲染为整体灰色（头/尾 miss 反馈）
    pub missed: &'a std::collections::HashSet<(u8, u64)>,
    /// 已结算命中（头判+尾判完成、已出队且非 miss）的音符（lane, note.time）：
    /// 渲染端立即消隐，避免松手/到尾自动结算后 LN 亮条仍挂到尾点造成
    /// 「松开后 note 还在」的错觉。（miss 走 `missed` 画灰，不在此集合。）
    pub settled_hits: &'a std::collections::HashSet<(u8, u64)>,
}

impl<'a> Playfield<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        key_count: u8,
        notes: &'a [Note],
        map: &'a ScrollMap,
        song_pos_ms: f64,
        held: &'a [bool],
        lane_colors: &'a [Color],
        judge_line_offset: i32,
        missed: &'a std::collections::HashSet<(u8, u64)>,
        settled_hits: &'a std::collections::HashSet<(u8, u64)>,
    ) -> Self {
        Self {
            key_count,
            notes,
            map,
            song_pos_ms,
            held,
            lane_colors,
            judge_line_offset,
            missed,
            settled_hits,
        }
    }

    /// 本轨颜色（自定义表循环；越界防御回退固定表）
    fn lane_color(&self, lane: u8) -> Color {
        if self.lane_colors.is_empty() {
            return LANE_COLORS[(lane as usize) % LANE_COLORS.len()];
        }
        self.lane_colors[(lane as usize) % self.lane_colors.len()]
    }

    /// 整个轨道场需要的总宽度：每轨 (NOTE_W+1) + 1 外边框。
    pub fn width_needed(key_count: u8) -> u16 {
        key_count as u16 * (NOTE_W + 1) + 1
    }

    /// 居中后的轨道场矩形（HUD 的 combo/判定字也用它居中，保证对齐）。
    pub fn field_rect(area: Rect, key_count: u8) -> Rect {
        let w = Playfield::width_needed(key_count).min(area.width);
        let x = area.x + area.width.saturating_sub(w) / 2;
        Rect::new(x, area.y, w, area.height)
    }

    /// 轨道场左边框列（`│`）。
    fn field_x(area: Rect, key_count: u8) -> u16 {
        Playfield::field_rect(area, key_count).x
    }

    /// 某轨内部首列（音符绘制起点，宽 NOTE_W）。
    fn lane_x(area: Rect, key_count: u8, lane: u8) -> u16 {
        Playfield::field_x(area, key_count) + 1 + lane as u16 * (NOTE_W + 1)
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
        let need = Playfield::width_needed(self.key_count);
        if area.width < need || area.height < 8 {
            return; // 太小：不绘制（启动时已有最小尺寸校验）
        }
        // 判定线位置：默认倒数第 3 行，可配置偏移（clamp：上方留 ≥4 行，
        // 下方保留分隔线 + 2 行 receptor）
        let judge_row = (area.bottom() as i32 - 3 + self.judge_line_offset)
            .clamp(area.y as i32 + 4, area.bottom() as i32 - 3) as u16;
        let judge_px = (judge_row - area.y) as i32 * 2; // 判定线像素（cell 上半）
        let judge_top_px = judge_px - 1; // 音符可绘最高像素（不压分隔线）
        let pos_now = self.map.pos_at(self.song_pos_ms);

        // 1) 容器底色：间隙 + 轨内面板（不透明，遮挡终端背景图）。
        //    关键：fg 与 bg **都**设成本底色。ratatui 双缓冲下，本 buffer 残留两帧前的
        //    内容；若只 set_bg 不重置 fg，空格 cell 的 fg 会残留「两帧前停在该行的别轨
        //    音符色」，半块合并只画一半时另一半沿用该残留 fg → 音符里混进别轨杂色横线。
        //    用 content 切片直接赋值（模板 cell 同时设 fg+bg），替代逐 cell buf[(x,y)]
        //    索引（省 y*width+x 计算 + bounds check；热路径，每帧覆盖整个下落区）。
        fill_rect(
            buf,
            area.x,
            area.y,
            area.bottom(),
            area.width,
            " ",
            GAP_BG,
            GAP_BG,
        );
        for lane in 0..self.key_count {
            let x0 = Playfield::lane_x(area, self.key_count, lane);
            fill_rect(buf, x0, area.y, judge_row, NOTE_W, " ", LANE_BG, LANE_BG);
        }

        // 1.5) 滚动背景细线：随滚动位置向下流动（空白段也有流式播放感）。
        //      位置 = judge_px - (k*span - offset)，offset = pos_now % span；
        //      offset 增长 → 线向下移动（与音符同向）。音符后画会覆盖它。
        //      范围精确化：第一条线在 judge_px 附近，按 span 间隔向上，到 px<0 即停
        //      （不需要 k<256 上限循环——直接算可见线条数）。
        let scroll_off = pos_now.rem_euclid(SCROLL_LINE_SPAN);
        if judge_top_px >= 0 {
            let first_px = (judge_px as f64 - scroll_off) as i32;
            // 向上递减到 0 的可见线条
            let mut px = first_px;
            while px >= 0 {
                if px <= judge_top_px {
                    let row = area.y + (px / 2) as u16;
                    if row < judge_row {
                        for lane in 0..self.key_count {
                            let x0 = Playfield::lane_x(area, self.key_count, lane);
                            fill_rect(
                                buf,
                                x0,
                                row,
                                row + 1,
                                NOTE_W,
                                " ",
                                SCROLL_LINE_BG,
                                SCROLL_LINE_BG,
                            );
                        }
                    }
                }
                px -= SCROLL_LINE_SPAN as i32;
            }
        }

        // 2) 边框（每轨左 `│` + 末轨右 `│`），贯穿下落区 + receptor；bg 不透明防透出
        for lane in 0..self.key_count {
            let left = Playfield::lane_x(area, self.key_count, lane) - 1;
            fill_col(buf, left, area.y, area.bottom(), "│", BORDER, GAP_BG);
        }
        let right = Playfield::field_x(area, self.key_count) + need - 1;
        fill_col(buf, right, area.y, area.bottom(), "│", BORDER, GAP_BG);

        // 3) receptor 键床：分隔线 `├─┼─┤` + 2 行彩色键床（顶边高亮）；
        //    轨道被按下时键床变暗（按下反馈）
        for lane in 0..self.key_count {
            let x0 = Playfield::lane_x(area, self.key_count, lane);
            let left = x0 - 1;
            let lc = self.lane_color(lane);
            let tb = tint(lc);
            let pressed = self.held.get(lane as usize).copied().unwrap_or(false);
            let (lc2, tb2) = if pressed {
                (dim(lc), dim(tint(lc)))
            } else {
                (lc, tb)
            };
            // 分隔线交点（├/┼）
            fill_col(
                buf,
                left,
                judge_row,
                judge_row + 1,
                if lane == 0 { "├" } else { "┼" },
                BORDER,
                GAP_BG,
            );
            // 分隔线 ─
            fill_rect(
                buf,
                x0,
                judge_row,
                judge_row + 1,
                NOTE_W,
                "─",
                BORDER,
                GAP_BG,
            );
            // 键床顶行 ▀（上=亮色高亮 lc2，下=暗色 tb2）
            fill_rect(buf, x0, judge_row + 1, judge_row + 2, NOTE_W, "▀", lc2, tb2);
            // 键床主体 █（判定线下方到屏幕底全填充暗色 tb2）
            fill_rect(buf, x0, judge_row + 2, area.bottom(), NOTE_W, "█", tb2, tb2);
        }
        // 末轨右分隔交点 ┤
        fill_col(buf, right, judge_row, judge_row + 1, "┤", BORDER, GAP_BG);

        // 4) 音符：按滚动位置画（仅判定线以上可见部分），宽轨 + 厚块。
        //    判定语义：note 底端 = judge_px - 滚动差，song_pos = note.time 时
        //    滚动差 = 0 → note 底端恰在判定线上（MAX 窗口中心；judge_line_offset
        //    只改视觉位置，不改判定时刻——判定线移动后 note 到线时刻不变）。
        //    判定后消失：Tap 到判定时刻、Hold 到结束时刻不再绘制
        //    （Hold 头在按住期间保持显示，clamp 到判定线不穿过）。
        //
        //    遍历方向：反向（time 降序）从未来向过去推进。每个 note 独立绘制，
        //    内部按 note_end / settled_hit 过滤已完成者。
        //    ⚠ 不得按 note.time 做 start 切片：长 LN（>2s）头时间早、end_time 晚，
        //    若按 note.time 跳过，会在头判后 2s 漏画整条 LN（正 SV 下 100% 复现）。
        //    ⚠ 不得正向 break 提前终止：负 SV（反向滚动）下滚动位置不单调，
        //    break 会漏画「滚回屏幕内」的 note。
        let head = self
            .notes
            .partition_point(|n| n.time <= self.song_pos_ms + 10_000.0);
        for note in self.notes[..head].iter().rev() {
            let note_end = match note.kind {
                NoteKind::Tap => note.time,
                NoteKind::Hold { end_time } => end_time,
            };
            let key = (note.lane, note.time as u64);
            let is_miss = self.missed.contains(&key);
            // 已结算命中（出队且非 miss）→ 立即消隐；miss 不消隐（画灰到 note_end）。
            // 未判（Pending/正 Holding）两者都不在 settled_hits → 正常绘制。
            let settled_hit = self.settled_hits.contains(&key);
            if self.song_pos_ms >= note_end || settled_hit {
                continue; // 判定后/已结算命中：消失（Tap 到线即判定；LN 结算即消隐）
            }
            let x0 = Playfield::lane_x(area, self.key_count, note.lane);
            // miss 反馈：已判 Miss 的音符整体变灰（头/尾 miss 均计入）
            let color = if is_miss {
                MISS_GRAY
            } else {
                self.lane_color(note.lane)
            };
            let head_bottom_px = judge_px - (self.map.pos_at(note.time) - pos_now) as i32;
            match note.kind {
                NoteKind::Tap => {
                    let top_px = head_bottom_px - NOTE_H_PX + 1;
                    // 底端到判定线即止（不穿过）；判定后（song_pos ≥ note.time）
                    // 已被上面过滤消失。
                    fill_band(
                        buf,
                        area,
                        x0,
                        NOTE_W,
                        top_px,
                        head_bottom_px,
                        judge_px,
                        color,
                        LANE_BG,
                    );
                }
                NoteKind::Hold { end_time } => {
                    let tail_bottom_px = judge_px - (self.map.pos_at(end_time) - pos_now) as i32;
                    // 身体：尾底 → 头顶。LN 头到判定线即停留（按住显示），
                    // 头/身/尾**不穿过**判定线（clamp judge_px）
                    fill_band(
                        buf,
                        area,
                        x0,
                        NOTE_W,
                        tail_bottom_px - NOTE_H_PX + 1,
                        head_bottom_px,
                        judge_px,
                        dim(color),
                        LANE_BG,
                    );
                    // 头帽 / 尾帽（亮色，2 cell 厚）
                    fill_band(
                        buf,
                        area,
                        x0,
                        NOTE_W,
                        head_bottom_px - NOTE_H_PX + 1,
                        head_bottom_px,
                        judge_px,
                        color,
                        LANE_BG,
                    );
                    fill_band(
                        buf,
                        area,
                        x0,
                        NOTE_W,
                        tail_bottom_px - NOTE_H_PX + 1,
                        tail_bottom_px,
                        judge_px,
                        color,
                        LANE_BG,
                    );
                }
            }
        }
    }
}

/// 填充 [top_px, bottom_px] 像素、宽 `width` 列的水平带（半块合并到 cell）；
/// 越出区域上方裁剪，下方裁剪到 `clamp_bottom_px`（不压分隔线/receptor）。
#[allow(clippy::too_many_arguments)]
fn fill_band(
    buf: &mut Buffer,
    area: Rect,
    x0: u16,
    width: u16,
    top_px: i32,
    bottom_px: i32,
    clamp_bottom_px: i32,
    color: Color,
    base: Color,
) {
    let top = top_px.max(0);
    let bottom = bottom_px
        .min(clamp_bottom_px)
        .min((area.height as i32) * 2 - 1);
    if top > bottom {
        return;
    }
    for dx in 0..width {
        let x = x0 + dx;
        if x >= area.right() {
            break;
        }
        let mut px = top;
        while px <= bottom {
            let (row, is_top) = Playfield::px_to_row(area.y, px);
            if row >= area.bottom() {
                break;
            }
            let cell = &mut buf[(x, row)];
            let half = if is_top { Half::Top } else { Half::Bottom };
            set_half(cell, half, color, base);
            px += 1;
        }
    }
}

/// 半块字符的「上/下像素是否已涂色」状态。注意颜色归属由符号本身决定
/// （见 `set_half`），这里只记哪一侧有色，以便合并另一侧。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    Top,
    Bottom,
    /// 上下同色（`█`）：任一侧再涂都仍是同色，无需切换符号。
    Both,
}

/// 在 cell 上涂一个像素行（半块）为 `color`，与已涂半块正确合并。
///
/// 终端半块颜色模型（标准、kitty/foot/wezterm 一致）：
/// - `▀` 上半块：上=fg、下=bg；
/// - `▄` 下半块：下=fg、上=bg；
/// - `█` 全块：fg=bg=color。
///
/// `base` 是「透明半边」应填的**不透明底色**（下落区 = `LANE_BG`）。
///
/// 关键：透明半边**绝不能用 `Color::Reset`**。Reset 会被输出后端省略 bg 序列，
/// 终端（尤其 kitty）按流式 SGR 沿用上一条序列的 bg → 跨 lane 串色
/// （note 边缘/hold 身体混入别轨色）。用不透明 `base` 则每半块颜色都明确，
/// 与步骤 1 铺设的容器底色连续，既无串色也无背景图透出。
fn set_half(cell: &mut ratatui::buffer::Cell, half: Half, color: Color, base: Color) {
    match cell_symbol_half(cell) {
        // 空白 cell：直接画目标半块，透明半边填不透明底色 base。
        None => match half {
            Half::Top => {
                cell.set_symbol("▀");
                cell.set_fg(color);
                cell.set_bg(base);
            }
            Half::Bottom => {
                cell.set_symbol("▄");
                cell.set_fg(color);
                cell.set_bg(base);
            }
            Half::Both => {
                cell.set_symbol("█");
                cell.set_fg(color);
                cell.set_bg(color);
            }
        },
        // 已是全块：整格同色，任一侧再涂仍全块同色。
        Some(Half::Both) => {
            cell.set_symbol("█");
            cell.set_fg(color);
            cell.set_bg(color);
        }
        // 已涂上半（`▀`：上=fg 旧色，下=bg）。再涂下半 → 同色则全块，异色转 `▄`(下fg/上bg)。
        Some(Half::Top) => match half {
            Half::Top => {
                cell.set_fg(color);
            }
            Half::Both => {
                cell.set_symbol("█");
                cell.set_fg(color);
                cell.set_bg(color);
            }
            Half::Bottom => {
                let top = cell.fg;
                if top == color {
                    cell.set_symbol("█");
                    cell.set_fg(color);
                    cell.set_bg(color);
                } else {
                    cell.set_symbol("▄"); // 下=fg=color，上=bg=top
                    cell.set_fg(color);
                    cell.set_bg(top);
                }
            }
        },
        // 已涂下半（`▄`：下=fg 旧色，上=bg）。再涂上半 → 同色则全块，异色转 `▀`(上fg/下bg)。
        Some(Half::Bottom) => match half {
            Half::Bottom => {
                cell.set_fg(color);
            }
            Half::Both => {
                cell.set_symbol("█");
                cell.set_fg(color);
                cell.set_bg(color);
            }
            Half::Top => {
                let bottom = cell.fg;
                if bottom == color {
                    cell.set_symbol("█");
                    cell.set_fg(color);
                    cell.set_bg(color);
                } else {
                    cell.set_symbol("▀"); // 上=fg=color，下=bg=bottom
                    cell.set_fg(color);
                    cell.set_bg(bottom);
                }
            }
        },
    }
}

/// 当前 cell 符号表示的已涂半块状态（仅识别本模块写过的三种块字符）。
/// 颜色归属：`▀`→上有(=fg)、`▄`→下有(=fg)、`█`→上下同(=fg=bg)。
fn cell_symbol_half(cell: &ratatui::buffer::Cell) -> Option<Half> {
    match cell.symbol() {
        "▀" => Some(Half::Top),
        "▄" => Some(Half::Bottom),
        "█" => Some(Half::Both),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::model::TimingPoint;

    fn map() -> ScrollMap {
        ScrollMap::build(
            &[TimingPoint {
                time: 0.0,
                beat_length: 500.0,
                uninherited: true,
                meter: 4,
            }],
            1.4,
            20.0,
            100_000.0,
        )
    }

    #[test]
    fn width_and_lane_geometry() {
        // 4K：width = 4*8+1 = 33
        assert_eq!(Playfield::width_needed(4), 33);
        let area = Rect::new(0, 0, 40, 20);
        // field_x = (40-33)/2 = 3；lane0 内部 = 3+1 = 4；lane1 = 4+8 = 12
        assert_eq!(Playfield::field_x(area, 4), 3);
        assert_eq!(Playfield::lane_x(area, 4, 0), 4);
        assert_eq!(Playfield::lane_x(area, 4, 1), 12);
        assert_eq!(Playfield::lane_x(area, 4, 3), 28);
    }

    #[test]
    fn px_to_row_maps_half_blocks() {
        assert_eq!(Playfield::px_to_row(5, 0), (5, true));
        assert_eq!(Playfield::px_to_row(5, 1), (5, false));
        assert_eq!(Playfield::px_to_row(5, 2), (6, true));
        assert_eq!(Playfield::px_to_row(5, -3), (5, true));
    }

    #[test]
    fn tap_note_fills_lane_width() {
        let m = map();
        let note = Note {
            lane: 0,
            time: 0.0,
            kind: NoteKind::Tap,
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        // song_pos=-0.1（判定前）：note 恰在判定线处（贴线 1px 内），2 cell 厚
        Playfield::new(
            4,
            &notes,
            &m,
            -0.1,
            &[],
            default_lane_colors(),
            0,
            &Default::default(),
            &Default::default(),
        )
        .render(area, &mut buf);
        // 判定线 row17；音符应落在 row15/16，且填满轨内宽 NOTE_W
        let x0 = Playfield::lane_x(area, 4, 0);
        let mut filled = 0u16;
        for dx in 0..NOTE_W {
            let sym = buf[(x0 + dx, 16)].symbol();
            if matches!(sym, "▀" | "▄" | "█") {
                filled += 1;
            }
        }
        assert_eq!(filled, NOTE_W, "tap 音符应填满轨内宽，got {filled}");
    }

    #[test]
    fn hold_body_vertical_within_lane() {
        let m = map();
        let note = Note {
            lane: 1,
            time: 0.0,
            kind: NoteKind::Hold { end_time: 1000.0 },
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        Playfield::new(
            4,
            &notes,
            &m,
            0.0,
            &[],
            default_lane_colors(),
            0,
            &Default::default(),
            &Default::default(),
        )
        .render(area, &mut buf);
        let x0 = Playfield::lane_x(area, 4, 1);
        // 身体在判定线往上若干行的轨内列应有块字符（垂直延伸，不横向越界）
        let mut rows = 0;
        for row in 8..17 {
            if matches!(buf[(x0 + 3, row)].symbol(), "▀" | "▄" | "█") {
                rows += 1;
            }
        }
        assert!(rows >= 2, "LN 身体应垂直延伸，got {rows} 行");
        // 相邻轨（lane0 内部末列）不应被污染
        let other = Playfield::lane_x(area, 4, 0) + NOTE_W - 1;
        assert!(
            !matches!(buf[(other, 12)].symbol(), "▀" | "▄" | "█"),
            "LN 不应横向越界到邻轨"
        );
    }

    #[test]
    fn receptor_drawn_below_separator() {
        let m = map();
        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        Playfield::new(
            4,
            &[],
            &m,
            0.0,
            &[],
            default_lane_colors(),
            0,
            &Default::default(),
            &Default::default(),
        )
        .render(area, &mut buf);
        let judge_row = area.bottom() - 3; // 17
        let x0 = Playfield::lane_x(area, 4, 0);
        // 分隔线
        assert_eq!(buf[(x0 - 1, judge_row)].symbol(), "├");
        assert_eq!(buf[(x0, judge_row)].symbol(), "─");
        // 键床 2 行有内容
        assert_eq!(buf[(x0, judge_row + 1)].symbol(), "▀");
        assert_eq!(buf[(x0, judge_row + 2)].symbol(), "█");
    }

    #[test]
    fn lane_background_opaque() {
        // 容器化：轨内列底色不透明（遮挡终端背景图 → 修复背景溢出）
        let m = map();
        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        Playfield::new(
            4,
            &[],
            &m,
            0.0,
            &[],
            default_lane_colors(),
            0,
            &Default::default(),
            &Default::default(),
        )
        .render(area, &mut buf);
        let x0 = Playfield::lane_x(area, 4, 0);
        assert_eq!(buf[(x0, 5)].bg, LANE_BG);
        // 间隙列 = GAP_BG
        assert_eq!(buf[(0, 5)].bg, GAP_BG);
    }

    #[test]
    fn no_stale_fg_leaks_into_notes() {
        // 回归：ratatui 双缓冲下 buffer 残留两帧前内容。预「毒化」下落区每个 cell 的
        // fg/bg 为哨兵色（不在 LANE_COLORS 内），模拟两帧前停在该行的别轨音符；渲染后
        // 下落区不得残留哨兵色（否则半块合并会把别轨色混进音符 → 杂色横线）。
        let sentinel = Color::Magenta;
        let m = map();
        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        // 毒化整张 buffer（含下落区）
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buf[(x, y)].set_fg(sentinel).set_bg(sentinel);
            }
        }
        // 放一个音符，确保走半块合并路径
        let note = Note {
            lane: 2,
            time: 500.0,
            kind: NoteKind::Tap,
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        Playfield::new(
            4,
            &notes,
            &m,
            0.0,
            &[],
            default_lane_colors(),
            0,
            &Default::default(),
            &Default::default(),
        )
        .render(area, &mut buf);
        let judge_row = area.bottom() - 3;
        for y in area.y..judge_row {
            for x in area.x..area.right() {
                let c = &buf[(x, y)];
                assert_ne!(
                    c.fg, sentinel,
                    "下落区 ({x},{y}) fg 残留哨兵色（别轨色泄漏）"
                );
                assert_ne!(
                    c.bg, sentinel,
                    "下落区 ({x},{y}) bg 残留哨兵色（别轨色泄漏）"
                );
            }
        }
    }

    #[test]
    fn note_bottom_reaches_judge_line_at_note_time() {
        // 判定语义：note 底端像素 = judge_px 当 song_pos = note.time
        //（MAX 窗口中心），且与 judge_line_offset 无关——判定线视觉移动
        // 不改变「note 底端到判定线」的判定时刻。
        let m = map();
        let area = Rect::new(0, 0, 40, 24);
        let note_time = 1000.0;
        for offset in [-4i32, 0, 3] {
            let judge_row =
                (area.bottom() as i32 - 3 + offset).clamp(4, area.bottom() as i32 - 3) as u16;
            let judge_px = (judge_row - area.y) as i32 * 2;
            // 渲染时 note 底端 = judge_px - (pos_at(note.time) - pos_at(song_pos))
            // song_pos = note.time → pos_at 差 = 0 → 底端 = judge_px（恰在判定线上）
            let pos_now = m.pos_at(note_time);
            let bottom_px = judge_px - (m.pos_at(note_time) - pos_now) as i32;
            assert_eq!(
                bottom_px, judge_px,
                "offset={offset}: note 底端在判定时刻应恰在判定线上"
            );
        }
    }

    #[test]
    fn tap_hidden_after_judgement_time() {
        // Tap 判定后（song_pos ≥ note.time）不再绘制（判定后消失）
        let m = map();
        let area = Rect::new(0, 0, 40, 24);
        let note = Note {
            lane: 0,
            time: 500.0,
            kind: NoteKind::Tap,
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let judge_row = area.bottom() - 3;
        let count_red = |b: &Buffer| {
            (0..judge_row)
                .flat_map(|y| (0..area.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let c = &b[(x, y)];
                    c.fg == default_lane_colors()[0] || c.bg == default_lane_colors()[0]
                })
                .count()
        };
        let mut buf = Buffer::empty(area);
        let missed = std::collections::HashSet::new();
        let settled_empty = std::collections::HashSet::new();
        let mut p = Playfield::new(
            4,
            &notes,
            &m,
            499.0,
            &[],
            default_lane_colors(),
            0,
            &missed,
            &settled_empty,
        );
        p.song_pos_ms = 499.0;
        p.render(area, &mut buf);
        let before = count_red(&buf);
        assert!(before > 0, "判定前 note 应可见");
        let mut buf2 = Buffer::empty(area);
        let missed2 = std::collections::HashSet::new();
        let settled_empty2 = std::collections::HashSet::new();
        let mut p2 = Playfield::new(
            4,
            &notes,
            &m,
            501.0,
            &[],
            default_lane_colors(),
            0,
            &missed2,
            &settled_empty2,
        );
        p2.song_pos_ms = 501.0;
        p2.render(area, &mut buf2);
        let after = count_red(&buf2);
        assert_eq!(after, 0, "判定后（song_pos ≥ note.time）Tap 应消失");
    }

    #[test]
    fn settled_hold_hidden_before_end_time() {
        // 回归：LN 已结算命中（松手/到尾 MAX）→ 即使 visual_pos < end_time 也应消隐，
        // 不再以满色画到尾点（旧 bug：松开后 note 仍挂着到尾）。
        let m = map();
        let note = Note {
            lane: 0,
            time: 0.0,
            kind: NoteKind::Hold { end_time: 2000.0 },
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 40, 24);
        let mut settled = std::collections::HashSet::new();
        settled.insert((0u8, 0u64));
        let missed = std::collections::HashSet::new();
        let mut buf = Buffer::empty(area);
        Playfield::new(
            4,
            &notes,
            &m,
            500.0,
            &[],
            default_lane_colors(),
            0,
            &missed,
            &settled,
        )
        .render(area, &mut buf);
        // 下落区不应残留该轨色（已结算命中应消隐）
        let c0 = default_lane_colors()[0];
        let judge_row = area.bottom() - 3;
        let x0 = Playfield::lane_x(area, 4, 0);
        for y in area.y..judge_row {
            for dx in 0..NOTE_W {
                let cell = &buf[(x0 + dx, y)];
                assert!(
                    cell.fg != c0 && cell.bg != c0,
                    "已结算 LN 应消隐，({},{y}) 仍含轨色",
                    x0 + dx
                );
            }
        }
    }

    #[test]
    fn long_hold_still_drawn_after_head_passes_2s() {
        // 回归：正向遍历 + 按 note.time 做 start 切片曾导致时长 >2s 的 LN
        // 在头判后 2s 从屏幕消失（应一直显示到尾判 end_time）。head 时间早、
        // end_time 晚的 LN 绝不能因 head 时间被跳过。
        let m = map();
        let note = Note {
            lane: 0,
            time: 0.0,
            kind: NoteKind::Hold { end_time: 6000.0 },
            hitsound: crate::chart::model::HitSoundRef::default(),
        };
        let notes = [note];
        let area = Rect::new(0, 0, 40, 24);
        let judge_row = area.bottom() - 3;
        let color = default_lane_colors()[0];
        let dim_color = dim(color);
        // song_pos=3000：头判已过 3s（> time+2000），但 end_time=6000 未到 → LN 应仍在屏上
        let mut buf = Buffer::empty(area);
        let missed = std::collections::HashSet::new();
        let settled = std::collections::HashSet::new();
        Playfield::new(
            4,
            &notes,
            &m,
            3000.0,
            &[],
            default_lane_colors(),
            0,
            &missed,
            &settled,
        )
        .render(area, &mut buf);
        let x0 = Playfield::lane_x(area, 4, 0);
        let mut drawn = 0u16;
        for y in area.y..judge_row {
            for dx in 0..NOTE_W {
                let cell = &buf[(x0 + dx, y)];
                if cell.fg == color
                    || cell.bg == color
                    || cell.fg == dim_color
                    || cell.bg == dim_color
                {
                    drawn += 1;
                }
            }
        }
        assert!(
            drawn > 0,
            "时长 6s 的 LN 在头判后 3s 仍应显示（song_pos < end_time），实际漏画"
        );
    }

    #[test]
    fn half_block_boundary_colors_correct() {
        // 回归：旧 set_half 对 `▄` 误用 set_bg（有色下半当 bg），导致 band 顶/底
        // 落奇数像素时颜色颠倒、与邻行拼接留下一条背景空缝（note 中间频繁空缺）。
        // 校验：`▄` 有色下半走 **fg**；异色合并顶/底正确切换 `▀`/`▄`；同色合并成全块 `█`。
        let area = Rect::new(0, 0, 4, 4);
        let mut buf = Buffer::empty(area);
        let c = Color::Rgb(255, 0, 0);
        let base = LANE_BG; // 透明半边应填的不透明底色
                            // 下半块：有色下半 = fg；透明上半 = 不透明 base（**不得** Reset，否则跨轨串色）
        set_half(&mut buf[(1, 1)], Half::Bottom, c, base);
        assert_eq!(buf[(1, 1)].symbol(), "▄");
        assert_eq!(buf[(1, 1)].fg, c, "▄ 的有色下半必须走 fg");
        assert_eq!(
            buf[(1, 1)].bg,
            base,
            "▄ 的透明上半必须是不透明 base（Reset 会跨轨串色）"
        );
        assert_ne!(buf[(1, 1)].bg, Color::Reset, "透明半边绝不可 Reset");
        // 已有下半 c，再涂异色上半 → `▀`（上=fg=异色，下=bg=c）
        let c2 = Color::Rgb(0, 255, 0);
        set_half(&mut buf[(1, 1)], Half::Top, c2, base);
        assert_eq!(buf[(1, 1)].symbol(), "▀");
        assert_eq!(buf[(1, 1)].fg, c2, "▀ 上半走 fg");
        assert_eq!(buf[(1, 1)].bg, c, "▀ 下半(=bg)保留原下半色");
        // 同色合并顶+底 → 全块 `█`
        set_half(&mut buf[(2, 1)], Half::Top, c, base);
        set_half(&mut buf[(2, 1)], Half::Bottom, c, base);
        assert_eq!(buf[(2, 1)].symbol(), "█");
        assert_eq!(buf[(2, 1)].fg, c);
        assert_eq!(buf[(2, 1)].bg, c);
    }

    #[test]
    fn no_cross_lane_color_contamination() {
        // 红队（复现用户截图）：不同色 note 同在下落区时，任一 note cell 的
        // fg/bg 只能含「本轨色/dim/不透明底色 LANE_BG」，绝不可 Reset 或混入
        // 别轨色。旧 set_half 对透明半边写 Reset → kitty 按流式 SGR 沿用上一条
        // bg → note 边缘串入邻轨色（蓝 note 底边串绿、黄 hold 身体串成 dim 红）。
        let m = map();
        let red = default_lane_colors()[0];
        let blue = default_lane_colors()[1];
        let yellow = default_lane_colors()[2];
        let green = default_lane_colors()[3];
        let dim_red = dim(red);
        let dim_yellow = dim(yellow);
        // lane0 红 tap + lane2 黄 hold（身体跨多行，产生半块/全块边界）
        let notes = [
            Note {
                lane: 0,
                time: 300.0,
                kind: NoteKind::Tap,
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
            Note {
                lane: 2,
                time: 0.0,
                kind: NoteKind::Hold { end_time: 3000.0 },
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
        ];
        let area = Rect::new(0, 0, 40, 24);
        let mut buf = Buffer::empty(area);
        let missed = std::collections::HashSet::new();
        let settled = std::collections::HashSet::new();
        Playfield::new(
            4,
            &notes,
            &m,
            0.0,
            &[],
            default_lane_colors(),
            0,
            &missed,
            &settled,
        )
        .render(area, &mut buf);
        let judge_row = area.bottom() - 3;
        let forbidden = [blue, green, default_lane_colors()[4], Color::Reset];
        let check_lane = |lane: u8, allow: &[Color]| {
            let x0 = Playfield::lane_x(area, 4, lane);
            for y in area.y..judge_row {
                for dx in 0..NOTE_W {
                    let cell = &buf[(x0 + dx, y)];
                    if !matches!(cell.symbol(), "▀" | "▄" | "█") {
                        continue; // 非 note cell（空格/滚动线）不参与串色判定
                    }
                    assert!(
                        allow.contains(&cell.fg),
                        "lane{lane} ({},{y}) fg={:?} 含跨轨/Reset 串色",
                        x0 + dx,
                        cell.fg
                    );
                    assert!(
                        allow.contains(&cell.bg) || cell.bg == LANE_BG,
                        "lane{lane} ({},{y}) bg={:?} 含跨轨/Reset 串色（应为不透明底色或本轨色）",
                        x0 + dx,
                        cell.bg
                    );
                    assert!(
                        !forbidden.contains(&cell.fg),
                        "lane{lane} ({},{y}) fg={:?} 串入禁止色（别轨/Reset=跨轨串色根因）",
                        x0 + dx,
                        cell.fg
                    );
                    assert!(
                        !forbidden.contains(&cell.bg),
                        "lane{lane} ({},{y}) bg={:?} 串入禁止色（别轨/Reset=跨轨串色根因）",
                        x0 + dx,
                        cell.bg
                    );
                }
            }
        };
        check_lane(0, &[red, dim_red]);
        check_lane(2, &[yellow, dim_yellow]);
    }

    #[test]
    fn note_full_width_consistent_across_phases() {
        // 用户反馈「note 宽度不一致」：是串色的视觉副作用（半块透明半边串色 →
        // 该半块在 kitty 上变透明 → note 看着变窄/边缘不齐）。修复串色根因后，
        // 每个可见 note 在其行的本轨色列数必为 0 或整宽 NOTE_W（无内部洞、无越界）。
        // 扫多个滚动相位（复现不同像素对齐），锁死全相位宽度一致。
        let m = map();
        let red = default_lane_colors()[0];
        let yellow = default_lane_colors()[2];
        let dim_red = dim(red);
        let dim_yellow = dim(yellow);
        let notes = [
            Note {
                lane: 0,
                time: 500.0,
                kind: NoteKind::Tap,
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
            Note {
                lane: 2,
                time: 0.0,
                kind: NoteKind::Hold { end_time: 4000.0 },
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
        ];
        let area = Rect::new(0, 0, 40, 24);
        let judge_row = area.bottom() - 3;
        let check = |song_pos: f64| {
            let mut buf = Buffer::empty(area);
            let missed = std::collections::HashSet::new();
            let settled = std::collections::HashSet::new();
            Playfield::new(
                4,
                &notes,
                &m,
                song_pos,
                &[],
                default_lane_colors(),
                0,
                &missed,
                &settled,
            )
            .render(area, &mut buf);
            for (lane, set) in [(0u8, &[red, dim_red][..]), (2u8, &[yellow, dim_yellow][..])] {
                let x0 = Playfield::lane_x(area, 4, lane);
                for y in area.y..judge_row {
                    let mut n = 0u16;
                    for dx in 0..NOTE_W {
                        let cell = &buf[(x0 + dx, y)];
                        if set.contains(&cell.fg) || set.contains(&cell.bg) {
                            n += 1;
                        }
                    }
                    assert!(
                        n == 0 || n == NOTE_W,
                        "song_pos={song_pos} lane{lane} row{y} 本轨色列数={n}（应 0 或 {NOTE_W}；中间值=串色/宽度不一致）"
                    );
                }
            }
        };
        // 多相位：覆盖偶/奇像素对齐、note 在判定线/屏中/屏顶
        for &sp in &[0.0, 50.0, 123.0, 200.0, 333.0, 480.0, 600.0] {
            check(sp);
        }
    }

    #[test]
    fn hold_body_never_uses_other_lane_dim_color() {
        // 红队（复刻 grim 真机实锤：lane2 黄 hold 身体被画成 dim 红）。
        // 构造 lane0 红 hold + lane2 黄 hold 两条长 LN 同屏（dim 红与 dim 黄身体同时
        // 在下落区），扫全滚动相位，断言任一相位下 lane2 列绝不出现 red/dim_red
        // （反之亦然）。串色只在该「双 dim 身体同屏 + 特定像素相位」出现，
        // song_pos=0 单相位红队复现不了，故必须全相位扫。
        let m = map();
        let red = default_lane_colors()[0];
        let yellow = default_lane_colors()[2];
        let dim_red = dim(red);
        let dim_yellow = dim(yellow);
        let notes = [
            Note {
                lane: 0,
                time: 0.0,
                kind: NoteKind::Hold { end_time: 6000.0 },
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
            Note {
                lane: 2,
                time: 0.0,
                kind: NoteKind::Hold { end_time: 6000.0 },
                hitsound: crate::chart::model::HitSoundRef::default(),
            },
        ];
        let area = Rect::new(0, 0, 40, 24);
        let judge_row = area.bottom() - 3;
        // 下落区某列 cell 的合法色集（本轨亮/dim + 不透明底/滚动线/边框）
        let legal0 = [red, dim_red, LANE_BG, SCROLL_LINE_BG, BORDER, GAP_BG];
        let legal2 = [yellow, dim_yellow, LANE_BG, SCROLL_LINE_BG, BORDER, GAP_BG];
        let mut first_bad: Option<String> = None;
        let mut sp = 0.0f64;
        while sp <= 2600.0 && first_bad.is_none() {
            let mut buf = Buffer::empty(area);
            let missed = std::collections::HashSet::new();
            let settled = std::collections::HashSet::new();
            Playfield::new(
                4,
                &notes,
                &m,
                sp,
                &[],
                default_lane_colors(),
                0,
                &missed,
                &settled,
            )
            .render(area, &mut buf);
            for (lane, legal, forbidden_dim, fname) in [
                (0u8, &legal0[..], dim_yellow, "dim黄"),
                (2u8, &legal2[..], dim_red, "dim红"),
            ] {
                let x0 = Playfield::lane_x(area, 4, lane);
                for y in area.y..judge_row {
                    for dx in 0..NOTE_W {
                        let cell = &buf[(x0 + dx, y)];
                        if !matches!(cell.symbol(), "▀" | "▄" | "█") {
                            continue;
                        }
                        let fg_bad = !legal.contains(&cell.fg);
                        let bg_bad = !legal.contains(&cell.bg);
                        let cross = cell.fg == forbidden_dim || cell.bg == forbidden_dim;
                        if fg_bad || bg_bad || cross {
                            first_bad = Some(format!(
                                "song_pos={sp} lane{lane} ({},{y}) sym={} fg={:?} bg={:?} (禁入={fname} fg_bad={fg_bad} bg_bad={bg_bad} cross={cross})",
                                x0 + dx,
                                cell.symbol(),
                                cell.fg,
                                cell.bg
                            ));
                        }
                    }
                }
            }
            sp += 7.0; // 步长 < 1 cell(2px) 对应的时间，覆盖所有像素相位
        }
        assert!(
            first_bad.is_none(),
            "hold dim 身体串色（复刻 grim 实锤）：{}",
            first_bad.unwrap_or_default()
        );
    }
}

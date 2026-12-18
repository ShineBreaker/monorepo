//! 共享几何与多屏纯函数（dsh-pet 的 `shared/motion.ts`、`shared/displays.ts`、
//! `client/pet/motion/geometry.ts`、`shared/pet-size.ts` 的 Rust 移植）。
//!
//! 原生坐标系里 `PetBox` 左上角就是 16:9 画布左上角；`bottom_pad` 只随纯函数测试保留，
//! 运行时传 0（见规格 §2.2.4 / §2.3.3）。

use super::config::Corner;

/// dsh-pet 的 640×360 画布常量。
pub const CANVAS_W: f64 = 640.0;
/// 画布高度。
pub const CANVAS_H: f64 = 360.0;
/// 脚底线的 y 坐标（画布像素）。
pub const FEET_Y: f64 = 330.0;
/// 点击与拖拽的命中矩形（640×360 画布像素）。
pub const HIT_BOX: (f64, f64, f64, f64) = (200.0, 50.0, 440.0, 335.0);
/// 拖拽判定阈值（px）。
pub const DRAG_THRESHOLD: f64 = 5.0;
/// 越界摆放的可见下限（px）。
pub const MIN_REACHABLE_PX: f64 = 24.0;
/// 移动距离缩放的基准宽度（px）。
pub const PET_REF_WIDTH: f64 = 462.0;
/// 人物本体宽度占画框宽度的比例（由命中框反推：240/640）。
pub const BODY_WIDTH_RATIO: f64 = (HIT_BOX.2 - HIT_BOX.0) / CANVAS_W;
/// `sizePercent` 下限（%）。
pub const SIZE_PERCENT_MIN: f64 = 1.0;
/// `sizePercent` 默认值（%）。
pub const SIZE_PERCENT_DEFAULT: f64 = 20.0;

/// 轴对齐矩形（左上角 + 宽高）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 宠物盒的派生度量（px）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PetMetrics {
    pub size: f64,
    pub half_w: f64,
    pub half_h: f64,
    pub bottom_pad: f64,
    pub side_allow: f64,
}

/// 缩放后的命中矩形（相对画布原点）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HitRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 窗口落位结果：窗口左上角 + 本体相对窗口原点的偏移。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowFit {
    pub x: f64,
    pub y: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

/// 越界允许量：本体盒可以超出工作区的像素数。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReachInset {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

/// [`fit_window_in_area`] 的输入。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FitWindowInput {
    pub body_x: f64,
    pub body_y: f64,
    pub width: f64,
    pub height: f64,
    pub body_width: f64,
    pub body_height: f64,
    pub inset_x: f64,
    pub inset_y: f64,
    pub reach: Option<ReachInset>,
    pub area: Option<Rect>,
    pub pin: Option<Rect>,
}

/// 按宠物宽度算出盒子度量。
pub fn derive_pet_metrics(size: f64) -> PetMetrics {
    PetMetrics {
        size,
        half_w: size / 2.0,
        half_h: size * 9.0 / 16.0 / 2.0,
        bottom_pad: size * (9.0 / 16.0) * (CANVAS_H - FEET_Y) / CANVAS_H,
        side_allow: HIT_BOX.0 / CANVAS_W * size,
    }
}

/// 把 640×360 画布上的命中框按 `size / 640` 缩放成像素矩形（不取整）。
pub fn scaled_hit_rect(size: f64) -> HitRect {
    let scale = size / CANVAS_W;
    let x = HIT_BOX.0 * scale;
    let y = HIT_BOX.1 * scale;
    let width = (HIT_BOX.2 - HIT_BOX.0) * scale;
    let height = (HIT_BOX.3 - HIT_BOX.1) * scale;
    HitRect {
        x,
        y,
        width,
        height,
    }
}

/// 命中框边线取整成原生窗口用的整数矩形 `(x, y, width, height)`。
///
/// 先对四条边取整再相减，和 M9.1 的 `scaled_hit_box` 逐位一致（462 宽 → `(144, 36, 174, 206)`），
/// 避免把宽高分别取整后比边线差 1px。
pub fn hit_rect_i32(hit: &HitRect) -> (i32, i32, i32, i32) {
    let x0 = hit.x.round() as i32;
    let y0 = hit.y.round() as i32;
    let x1 = (hit.x + hit.width).round() as i32;
    let y1 = (hit.y + hit.height).round() as i32;
    (x0, y0, x1 - x0, y1 - y0)
}

/// 归一化中心 → 包围盒左上角像素。
pub fn center_to_box(center: (f64, f64), viewport: (f64, f64), half: (f64, f64)) -> (f64, f64) {
    (
        center.0 * viewport.0 - half.0,
        center.1 * viewport.1 - half.1,
    )
}

/// 包围盒左上角像素 → 归一化中心；[`center_to_box`] 的逆运算。
pub fn box_to_ratio(box_pt: (f64, f64), viewport: (f64, f64), half: (f64, f64)) -> (f64, f64) {
    (
        (box_pt.0 + half.0) / viewport.0,
        (box_pt.1 + half.1) / viewport.1,
    )
}

/// 单轴夹取：区间反向（视口太小）时退居中值。
fn clamp_axis_or_center(value: f64, lo: f64, hi: f64, centered: f64) -> f64 {
    if lo > hi {
        centered
    } else {
        value.max(lo).min(hi)
    }
}

/// 把越界摆放的盒子收到「命中区至少还可见 24px」。
pub fn clamp_reachable_box(
    box_pt: (f64, f64),
    viewport: (f64, f64),
    size: f64,
    bottom_pad: f64,
) -> (f64, f64) {
    // 命中区相对盒原点的偏移；这里不引入 physics 模块，直接按同一公式算。
    let height = size * 9.0 / 16.0;
    let inset_left = HIT_BOX.0 / CANVAS_W * size;
    let inset_top = bottom_pad + HIT_BOX.1 / CANVAS_H * height;
    let inset_right = HIT_BOX.2 / CANVAS_W * size;
    let inset_bottom = bottom_pad + HIT_BOX.3 / CANVAS_H * height;
    let min_x = MIN_REACHABLE_PX - inset_right;
    let max_x = viewport.0 - inset_left - MIN_REACHABLE_PX;
    let min_y = MIN_REACHABLE_PX - inset_bottom;
    let max_y = viewport.1 - inset_top - MIN_REACHABLE_PX;
    (
        clamp_axis_or_center(box_pt.0, min_x, max_x, (viewport.0 - size) / 2.0),
        clamp_axis_or_center(box_pt.1, min_y, max_y, (viewport.1 - height) / 2.0),
    )
}

/// 角落 + 边距 → 本体盒左上角像素。
///
/// `viewport` 是缺省工作区尺寸（上游 `W`/`H`）：`area` 为 `None` 时按 `{0, 0, W, H}` 计算，
/// 与上游 `a = area ?? {0,0,W,H}` 一致。原生运行时传主输出工作区 `Some(area)`。
pub fn anchor_pixel(
    corner: Corner,
    margin_x: f64,
    margin_y: f64,
    size: f64,
    viewport: (f64, f64),
    area: Option<Rect>,
) -> (f64, f64) {
    let height = size * 9.0 / 16.0;
    let a = area.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: viewport.0,
        height: viewport.1,
    });
    let left = a.x + margin_x;
    let top = a.y + margin_y;
    let right = a.x + a.width - size - margin_x;
    let bottom = a.y + a.height - height - margin_y;
    match corner {
        Corner::TopLeft => (left, top),
        Corner::TopRight => (right, top),
        Corner::BottomLeft => (left, bottom),
        Corner::BottomRight => (right, bottom),
    }
}

/// 越界允许量：由命中区与 24px 可见下限算出。
pub fn reach_inset(hit: &HitRect, size: f64, window_height: f64) -> ReachInset {
    ReachInset {
        left: hit.x + hit.width - MIN_REACHABLE_PX,
        right: size - hit.x - MIN_REACHABLE_PX,
        top: hit.y + hit.height - MIN_REACHABLE_PX,
        bottom: window_height - hit.y - MIN_REACHABLE_PX,
    }
}

/// 单轴钳制：窗口比工作区还大（max < min）时贴住起点。
fn clamp_axis(want: f64, min: f64, max: f64) -> f64 {
    want.max(min).min(min.max(max))
}

/// 本体位置 → 窗口落位。
pub fn fit_window_in_area(input: FitWindowInput) -> WindowFit {
    let want_x = input.body_x - input.inset_x;
    let want_y = input.body_y - input.inset_y;
    if let Some(pin) = input.pin {
        let x = clamp_axis(want_x, pin.x, displays::rect_right(&pin) - input.width);
        let y = clamp_axis(want_y, pin.y, displays::rect_bottom(&pin) - input.height);
        return WindowFit {
            x,
            y,
            offset_x: input.body_x - x,
            offset_y: input.body_y - y,
        };
    }
    let Some(area) = input.area else {
        return WindowFit {
            x: want_x,
            y: want_y,
            offset_x: input.inset_x,
            offset_y: input.inset_y,
        };
    };
    let reach = input.reach.unwrap_or_default();
    let body_x = clamp_axis(
        input.body_x,
        area.x - reach.left,
        displays::rect_right(&area) - input.body_width + reach.right,
    );
    let body_y = clamp_axis(
        input.body_y,
        area.y - reach.top,
        displays::rect_bottom(&area) - input.body_height + reach.bottom,
    );
    let x = clamp_axis(
        body_x - input.inset_x,
        area.x,
        displays::rect_right(&area) - input.width,
    );
    let y = clamp_axis(
        body_y - input.inset_y,
        area.y,
        displays::rect_bottom(&area) - input.height,
    );
    WindowFit {
        x,
        y,
        offset_x: body_x - x,
        offset_y: body_y - y,
    }
}

/// 窗口落位的去重键：位置、尺寸与本体偏移全部入键。
pub fn window_fit_key(fit: &WindowFit, width: f64, height: f64) -> String {
    format!(
        "{},{},{},{},{},{}",
        fit.x, fit.y, width, height, fit.offset_x, fit.offset_y
    )
}

/// `sizePercent` 是否可用：严格数字、有限、不小于 1（不设上限）。
pub fn is_valid_size_percent(value: f64) -> bool {
    value.is_finite() && value >= SIZE_PERCENT_MIN
}

/// 实际渲染宽度的解析：百分比按人物本体占屏宽换算成画框宽度，`size_px` 是上限。
pub fn resolve_pet_size_px(size_px: f64, size_percent: Option<f64>, viewport_width: f64) -> f64 {
    let percent = size_percent.unwrap_or(SIZE_PERCENT_DEFAULT);
    if !is_valid_size_percent(percent) {
        return size_px;
    }
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return size_px;
    }
    let body_width_px = viewport_width * percent / 100.0;
    size_px.min(body_width_px / BODY_WIDTH_RATIO)
}

/// 多显示器几何：把桌面建模为工作区矩形的并集。
pub mod displays {
    use super::Rect;

    /// 矩形右缘（不含）。
    pub fn rect_right(r: &Rect) -> f64 {
        r.x + r.width
    }

    /// 矩形下缘（不含）。
    pub fn rect_bottom(r: &Rect) -> f64 {
        r.y + r.height
    }

    /// 外接矩形：空列表返回 0×0。
    pub fn bounding_rect(rects: &[Rect]) -> Rect {
        if rects.is_empty() {
            return Rect::default();
        }
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        for r in rects {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(rect_right(r));
            y1 = y1.max(rect_bottom(r));
        }
        Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        }
    }

    /// 点是否落在矩形内（右/下缘不含）。
    pub fn point_in_rect(r: &Rect, x: f64, y: f64) -> bool {
        x >= r.x && x < rect_right(r) && y >= r.y && y < rect_bottom(r)
    }

    /// 点被哪块屏覆盖；重叠时取列表中第一块。
    pub fn rect_at_point(rects: &[Rect], x: f64, y: f64) -> Option<Rect> {
        rects.iter().copied().find(|r| point_in_rect(r, x, y))
    }

    /// 同 [`rect_at_point`]，返回下标（−1 = 无覆盖）。
    pub fn index_at_point(rects: &[Rect], x: f64, y: f64) -> isize {
        rects
            .iter()
            .position(|r| point_in_rect(r, x, y))
            .map_or(-1, |index| index as isize)
    }

    /// 点到矩形的最短距离平方（点在矩形内为 0）。
    pub fn dist_to_rect_sq(r: &Rect, x: f64, y: f64) -> f64 {
        let dx = (r.x - x).max(0.0).max(x - rect_right(r));
        let dy = (r.y - y).max(0.0).max(y - rect_bottom(r));
        dx * dx + dy * dy
    }

    /// 离点最近的屏下标；空列表返回 −1；并列取先出现。
    pub fn nearest_index(rects: &[Rect], x: f64, y: f64) -> isize {
        let mut best = -1isize;
        let mut best_d = f64::INFINITY;
        for (index, r) in rects.iter().enumerate() {
            let d = dist_to_rect_sq(r, x, y);
            if d < best_d {
                best_d = d;
                best = index as isize;
            }
        }
        best
    }

    /// 点所在屏；不在任何屏上时取最近的那块（空列表返回 None）。
    pub fn resolve_rect(rects: &[Rect], x: f64, y: f64) -> Option<Rect> {
        if let Some(hit) = rect_at_point(rects, x, y) {
            return Some(hit);
        }
        let index = nearest_index(rects, x, y);
        if index < 0 {
            None
        } else {
            rects.get(index as usize).copied()
        }
    }

    /// 把点夹进指定矩形（右/下缘留 1px）。
    pub fn clamp_point_in_rect(r: &Rect, x: f64, y: f64) -> (f64, f64) {
        (
            x.max(r.x).min(rect_right(r) - 1.0),
            y.max(r.y).min(rect_bottom(r) - 1.0),
        )
    }

    /// 把点夹进并集：已在并集内原样返回，否则夹进最近的那块屏。
    pub fn clamp_point_to_region(rects: &[Rect], x: f64, y: f64) -> (f64, f64) {
        if rect_at_point(rects, x, y).is_some() {
            return (x, y);
        }
        let index = nearest_index(rects, x, y);
        if index < 0 {
            (x, y)
        } else {
            clamp_point_in_rect(&rects[index as usize], x, y)
        }
    }

    /// 显示器拓扑变化后重定位宠物中心。
    pub fn rebase_center(
        center: (f64, f64),
        from_view: (f64, f64),
        to_view: (f64, f64),
        areas: &[Rect],
    ) -> (f64, f64) {
        clamp_point_to_region(
            areas,
            center.0 + from_view.0 - to_view.0,
            center.1 + from_view.1 - to_view.1,
        )
    }

    /// 并集面积（诊断用；重叠会重复计）。
    pub fn region_area(rects: &[Rect]) -> f64 {
        rects.iter().map(|r| r.width * r.height).sum()
    }

    /// 外接矩形中不属于任何屏的面积占比（诊断用）。
    pub fn region_hole_ratio(rects: &[Rect]) -> f64 {
        let hull = bounding_rect(rects);
        let hull_area = hull.width * hull.height;
        if hull_area <= 0.0 {
            return 0.0;
        }
        (1.0 - region_area(rects) / hull_area).max(0.0)
    }

    /// 整体平移一组矩形。
    pub fn translate_rects(rects: &[Rect], dx: f64, dy: f64) -> Vec<Rect> {
        rects
            .iter()
            .map(|r| Rect {
                x: r.x + dx,
                y: r.y + dy,
                width: r.width,
                height: r.height,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::displays::*;
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn metrics_scale_linearly_and_zero_is_all_zero() {
        let one = derive_pet_metrics(300.0);
        let two = derive_pet_metrics(600.0);
        for (a, b) in [
            (one.half_w, two.half_w),
            (one.half_h, two.half_h),
            (one.bottom_pad, two.bottom_pad),
            (one.side_allow, two.side_allow),
        ] {
            close(b, a * 2.0);
        }
        assert_eq!(derive_pet_metrics(0.0), PetMetrics::default());
        let m = derive_pet_metrics(462.0);
        assert_eq!(m.half_w, 231.0);
        close(m.side_allow, 144.375);
        close(m.bottom_pad, 462.0 * 9.0 / 16.0 * 30.0 / 360.0);
        assert!(m.bottom_pad > 0.0 && m.bottom_pad < m.half_h);
        assert!(m.side_allow > 0.0 && m.side_allow < m.half_w);
    }

    #[test]
    fn hit_rect_scales_from_the_canvas_and_462_matches_m9_1() {
        let hit = scaled_hit_rect(462.0);
        close(hit.x, 144.375);
        close(hit.y, 36.09375);
        close(hit.width, 173.25);
        close(hit.height, 205.734375);
        assert_eq!(hit_rect_i32(&hit), (144, 36, 174, 206));
    }

    #[test]
    fn center_and_box_ratios_are_inverse() {
        let viewport = (1280.0, 800.0);
        let half = (130.0, 73.0);
        assert_eq!(center_to_box((0.5, 0.5), viewport, half), (510.0, 327.0));
        for center in [(0.12, 0.34), (0.5, 0.5), (0.999, 0.001)] {
            let back = box_to_ratio(center_to_box(center, viewport, half), viewport, half);
            close(back.0, center.0);
            close(back.1, center.1);
        }
        assert_eq!(center_to_box((0.0, 0.0), viewport, half), (-130.0, -73.0));
        assert_eq!(
            center_to_box((1.0, 1.0), viewport, half),
            (1280.0 - 130.0, 800.0 - 73.0)
        );
    }

    #[test]
    fn clamp_reachable_box_keeps_twenty_four_pixels_visible() {
        let viewport = (1280.0, 800.0);
        let size = 462.0;
        let right_inset = HIT_BOX.2 / CANVAS_W * size;
        let left_inset = HIT_BOX.0 / CANVAS_W * size;
        let h = size * 9.0 / 16.0;
        let top_inset = HIT_BOX.1 / CANVAS_H * h;
        let bottom_inset = HIT_BOX.3 / CANVAS_H * h;

        let right = clamp_reachable_box((5000.0, 200.0), viewport, size, 0.0);
        close(right.0, viewport.0 - left_inset - MIN_REACHABLE_PX);
        assert_eq!(right.1, 200.0);

        let left = clamp_reachable_box((-5000.0, 200.0), viewport, size, 0.0);
        close(left.0, MIN_REACHABLE_PX - right_inset);

        let bottom = clamp_reachable_box((200.0, 5000.0), viewport, size, 0.0);
        close(bottom.1, viewport.1 - top_inset - MIN_REACHABLE_PX);

        let top = clamp_reachable_box((200.0, -5000.0), viewport, size, 0.0);
        close(top.1, MIN_REACHABLE_PX - bottom_inset);

        assert_eq!(
            clamp_reachable_box((400.0, 300.0), viewport, size, 0.0),
            (400.0, 300.0)
        );

        let narrow = (5.0, 800.0);
        let tiny = 100.0;
        let boxed = clamp_reachable_box((5000.0, 200.0), narrow, tiny, 0.0);
        assert_eq!(boxed.0, (narrow.0 - tiny) / 2.0);
    }

    #[test]
    fn clamp_reachable_box_keeps_bottom_pad_behaviour() {
        // 带脚垫时命中区纵向偏移，夹取上下限随之移动，与上游 bodyPixelBox 公式一致。
        let viewport = (1280.0, 800.0);
        let size = 462.0;
        let bottom_pad = 21.65625;
        let clamped = clamp_reachable_box((0.0, 10_000.0), viewport, size, bottom_pad);
        let h = size * 9.0 / 16.0;
        let top_inset = bottom_pad + HIT_BOX.1 / CANVAS_H * h;
        close(clamped.1, viewport.1 - top_inset - MIN_REACHABLE_PX);
    }

    #[test]
    fn anchor_pixel_handles_four_corners_and_area_offset() {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        let size = 440.0;
        let height = size * 9.0 / 16.0;
        assert_eq!(
            anchor_pixel(
                Corner::TopLeft,
                24.0,
                10.0,
                size,
                (1920.0, 1040.0),
                Some(area)
            ),
            (24.0, 10.0)
        );
        assert_eq!(
            anchor_pixel(
                Corner::TopRight,
                24.0,
                10.0,
                size,
                (1920.0, 1040.0),
                Some(area)
            ),
            (1920.0 - size - 24.0, 10.0)
        );
        assert_eq!(
            anchor_pixel(
                Corner::BottomLeft,
                24.0,
                10.0,
                size,
                (1920.0, 1040.0),
                Some(area)
            ),
            (24.0, 1040.0 - height - 10.0)
        );
        assert_eq!(
            anchor_pixel(
                Corner::BottomRight,
                24.0,
                10.0,
                size,
                (1920.0, 1040.0),
                Some(area)
            ),
            (1920.0 - size - 24.0, 1040.0 - height - 10.0)
        );
        let shifted = Rect {
            x: 100.0,
            y: -50.0,
            ..area
        };
        assert_eq!(
            anchor_pixel(
                Corner::TopRight,
                24.0,
                10.0,
                size,
                (1920.0, 1040.0),
                Some(shifted)
            ),
            (100.0 + 1920.0 - size - 24.0, -50.0 + 10.0)
        );
        // area=None 时按 viewport {0,0,W,H} 计算，四角都不应得到负坐标
        let viewport = (1920.0, 1040.0);
        assert_eq!(
            anchor_pixel(Corner::TopLeft, 24.0, 10.0, size, viewport, None),
            (24.0, 10.0)
        );
        assert_eq!(
            anchor_pixel(Corner::TopRight, 24.0, 10.0, size, viewport, None),
            (1920.0 - size - 24.0, 10.0)
        );
        assert_eq!(
            anchor_pixel(Corner::BottomLeft, 24.0, 10.0, size, viewport, None),
            (24.0, 1040.0 - height - 10.0)
        );
        assert_eq!(
            anchor_pixel(Corner::BottomRight, 24.0, 10.0, size, viewport, None),
            (1920.0 - size - 24.0, 1040.0 - height - 10.0)
        );
    }

    #[test]
    fn reach_inset_matches_window_fit_formula() {
        let hit = scaled_hit_rect(462.0);
        let reach = reach_inset(&hit, 462.0, 260.0);
        close(reach.left, 144.375 + 173.25 - 24.0);
        close(reach.right, 462.0 - 144.375 - 24.0);
        close(reach.top, 36.09375 + 205.734375 - 24.0);
        close(reach.bottom, 260.0 - 36.09375 - 24.0);
    }

    #[test]
    fn fit_window_in_area_without_area_or_with_pin_or_area() {
        let base = FitWindowInput {
            body_x: 1456.0,
            body_y: 782.5,
            width: 880.0,
            height: 782.0,
            body_width: 440.0,
            body_height: 247.5,
            inset_x: 220.0,
            inset_y: 294.0,
            reach: None,
            area: None,
            pin: None,
        };
        let fit = fit_window_in_area(base);
        assert_eq!(
            fit,
            WindowFit {
                x: 1236.0,
                y: 488.5,
                offset_x: 220.0,
                offset_y: 294.0
            }
        );
        assert_eq!(fit.x + fit.offset_x, 1456.0);
        assert_eq!(fit.y + fit.offset_y, 782.5);

        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        let fit = fit_window_in_area(FitWindowInput {
            area: Some(area),
            ..base
        });
        assert_eq!(
            fit,
            WindowFit {
                x: 1040.0,
                y: 258.0,
                offset_x: 416.0,
                offset_y: 524.5
            }
        );
        assert_eq!(fit.x + fit.offset_x, 1456.0);
        assert_eq!(fit.y + fit.offset_y, 782.5);

        let fit = fit_window_in_area(FitWindowInput {
            body_x: 600.0,
            body_y: 400.0,
            area: Some(area),
            ..base
        });
        assert_eq!(
            fit,
            WindowFit {
                x: 380.0,
                y: 106.0,
                offset_x: 220.0,
                offset_y: 294.0
            }
        );

        let narrow = Rect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 400.0,
        };
        let fit = fit_window_in_area(FitWindowInput {
            body_x: 560.0,
            body_y: 700.0,
            area: Some(narrow),
            ..base
        });
        assert_eq!(fit.x, 0.0);
        assert_eq!(fit.x + fit.offset_x, 160.0);
        assert_eq!(fit.y + fit.offset_y, 152.5);

        let reach = ReachInset {
            left: 144.0,
            right: 144.0,
            top: 0.0,
            bottom: 0.0,
        };
        let right = fit_window_in_area(FitWindowInput {
            body_x: 1920.0,
            area: Some(area),
            reach: Some(reach),
            ..base
        });
        assert_eq!(right.x + right.offset_x, 1624.0);
        assert_eq!(right.x + right.offset_x + 440.0, 1920.0 + 144.0);
        let left = fit_window_in_area(FitWindowInput {
            body_x: -100.0,
            area: Some(area),
            reach: Some(reach),
            ..base
        });
        assert_eq!(left.offset_x, -100.0);

        let completely_out = fit_window_in_area(FitWindowInput {
            body_x: 0.0,
            body_y: 0.0,
            area: Some(Rect {
                x: 1000.0,
                y: 500.0,
                width: 800.0,
                height: 600.0,
            }),
            ..base
        });
        assert_eq!(completely_out.x, 1000.0);
        assert_eq!(completely_out.offset_x, 0.0);
        assert_eq!(completely_out.offset_y, 0.0);

        let pin = Rect {
            x: 0.0,
            y: 0.0,
            width: 1710.0,
            height: 1112.0,
        };
        let pinned = fit_window_in_area(FitWindowInput {
            body_x: 1439.0,
            body_y: 300.0,
            pin: Some(pin),
            area: Some(area),
            ..base
        });
        assert!(pinned.x >= pin.x);
        assert!(pinned.x + base.width <= pin.x + pin.width);
        assert_eq!(pinned.x + pinned.offset_x, 1439.0);
        let both = fit_window_in_area(FitWindowInput {
            body_x: 1439.0,
            body_y: 300.0,
            pin: Some(pin),
            area: Some(area),
            ..base
        });
        assert_eq!(both, pinned);
    }

    #[test]
    fn window_fit_key_changes_with_any_field() {
        let fit = WindowFit {
            x: 100.0,
            y: 200.0,
            offset_x: 231.0,
            offset_y: 294.0,
        };
        let key = window_fit_key(&fit, 924.0, 743.0);
        assert_eq!(key, window_fit_key(&fit, 924.0, 743.0));
        assert_ne!(
            key,
            window_fit_key(
                &WindowFit {
                    offset_x: 232.0,
                    ..fit
                },
                924.0,
                743.0
            )
        );
        assert_ne!(
            key,
            window_fit_key(
                &WindowFit {
                    offset_y: 295.0,
                    ..fit
                },
                924.0,
                743.0
            )
        );
        for (w, h) in [(925.0, 743.0), (924.0, 744.0)] {
            assert_ne!(key, window_fit_key(&fit, w, h));
        }
        for patched in [WindowFit { x: 101.0, ..fit }, WindowFit { y: 201.0, ..fit }] {
            assert_ne!(key, window_fit_key(&patched, 924.0, 743.0));
        }
    }

    #[test]
    fn resolve_pet_size_px_matches_the_ts_cases() {
        assert_eq!(resolve_pet_size_px(400.0, None, 1920.0), 400.0);
        assert_eq!(resolve_pet_size_px(400.0, None, 375.0), 200.0);
        assert_eq!(resolve_pet_size_px(462.0, Some(20.0), 375.0), 200.0);
        assert_eq!(resolve_pet_size_px(400.0, Some(40.0), 1920.0), 400.0);
        assert_eq!(resolve_pet_size_px(400.0, Some(40.0), 375.0), 400.0);
        close(resolve_pet_size_px(462.0, Some(15.0), 768.0), 307.2);
        for width in [0.0, -100.0, f64::NAN] {
            assert_eq!(resolve_pet_size_px(400.0, Some(40.0), width), 400.0);
        }
        for percent in [0.0, f64::NAN] {
            assert!(!is_valid_size_percent(percent));
            assert_eq!(resolve_pet_size_px(400.0, Some(percent), 375.0), 400.0);
        }
        assert_eq!(resolve_pet_size_px(400.0, Some(101.0), 375.0), 400.0);
        assert!(is_valid_size_percent(1.0));
        assert!(is_valid_size_percent(150.0));
        assert!(is_valid_size_percent(101.0));
    }

    #[test]
    fn displays_boundaries_hull_and_clamping() {
        let main = Rect {
            x: 0.0,
            y: 0.0,
            width: 2560.0,
            height: 1392.0,
        };
        let side = Rect {
            x: 2560.0,
            y: -532.0,
            width: 1235.0,
            height: 2147.0,
        };
        let areas = [main, side];
        assert_eq!(
            bounding_rect(&areas),
            Rect {
                x: 0.0,
                y: -532.0,
                width: 3795.0,
                height: 2147.0
            }
        );
        assert_eq!(bounding_rect(&[]), Rect::default());
        assert!((region_hole_ratio(&areas) - 0.237).abs() < 0.001);
        assert!(rect_at_point(&areas, 1000.0, -100.0).is_none());
        assert_eq!(rect_at_point(&areas, 1000.0, 700.0), Some(main));
        assert_eq!(rect_at_point(&areas, 1000.0, 1500.0), None);
        assert_eq!(rect_at_point(&areas, 3000.0, -100.0), Some(side));
        assert_eq!(index_at_point(&areas, 2559.0, 700.0), 0);
        assert_eq!(index_at_point(&areas, 2560.0, 700.0), 1);
        assert_eq!(nearest_index(&areas, 1000.0, -100.0), 0);
        assert_eq!(clamp_point_to_region(&areas, 1000.0, -100.0), (1000.0, 0.0));
        assert_eq!(
            clamp_point_to_region(&areas, 3000.0, -400.0),
            (3000.0, -400.0)
        );
        assert_eq!(clamp_point_in_rect(&main, 9999.0, 9999.0), (2559.0, 1391.0));
        assert_eq!(resolve_rect(&[], 1.0, 2.0), None);
        let local = translate_rects(&areas, 0.0, 532.0);
        assert_eq!(local[0].y, 532.0);
        assert_eq!(local[1].y, 0.0);
        assert_eq!(
            rebase_center((1000.0, -100.0), (0.0, -532.0), (0.0, 0.0), &areas),
            (1000.0, 0.0)
        );
        // 右/下缘不含
        assert!(point_in_rect(&main, 2559.0, 1391.0));
        assert!(!point_in_rect(&main, 2560.0, 1391.0));
        assert!(!point_in_rect(&main, 2559.0, 1392.0));
    }
}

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
pub const DRAG_THRESHOLD: f64 = 8.0;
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetFrameGeometry {
    pub w: f64,
    pub h: f64,
    pub hit: HitRect,
    pub top: f64,
    pub feet: f64,
}
impl PetFrameGeometry {
    pub fn video(size: f64) -> Self {
        Self {
            w: size,
            h: size * 9. / 16.,
            hit: scaled_hit_rect(size),
            top: 0.085 * size,
            feet: size * 9. / 16. - 0.04 * size,
        }
    }
    pub fn image(w: f64, h: f64, b: HitRect) -> Self {
        let width = (b.width + 8.).max(44.).min(w);
        let height = (b.height + 8.).max(44.).min(h);
        let hit = HitRect {
            x: (b.x + (b.width - width) * 0.5).clamp(0., w - width),
            y: (b.y + (b.height - height) * 0.5).clamp(0., h - height),
            width,
            height,
        };
        Self {
            w,
            h,
            hit,
            top: b.y,
            feet: b.y + b.height,
        }
    }
    pub fn metrics(self) -> PetMetrics {
        PetMetrics {
            size: self.w,
            half_w: self.w / 2.,
            half_h: self.h / 2.,
            bottom_pad: self.h - self.feet,
            side_allow: self.hit.x.min(self.w - self.hit.x - self.hit.width).max(0.),
        }
    }
    pub fn reachable(self, area: Rect, pos: (f64, f64)) -> bool {
        let (x, y, w, h) = hit_rect_i32(&self.hit);
        let enough = |d: f64, l: i32, max: f64| {
            let l = l as f64;
            (d + l).min(max) - d.max(0.) >= (l / 2.).clamp(25., 44.).min(l).min(max)
        };
        enough((pos.0 - area.x).round() + x as f64, w, area.width)
            && enough((pos.1 - area.y).round() + y as f64, h, area.height)
    }
    pub fn clamp(self, area: Rect, pos: (f64, f64)) -> (f64, f64) {
        let b = self.hit;
        let m = MIN_REACHABLE_PX;
        (
            area.x
                + clamp_axis_or_center(
                    pos.0 - area.x,
                    m - b.x - b.width,
                    area.width - b.x - m,
                    (area.width - self.w) / 2.,
                ),
            area.y
                + clamp_axis_or_center(
                    pos.1 - area.y,
                    m - b.y - b.height,
                    area.height - b.y - m,
                    (area.height - self.h) / 2.,
                ),
        )
    }
    pub fn restore(
        self,
        key: Option<&str>,
        p: (i32, i32),
        areas: &[displays::MonitorArea],
    ) -> Option<(usize, (f64, f64))> {
        let (x, y) = (p.0 as f64, p.1 as f64);
        let i = if key.is_some() {
            displays::fallback_monitor_index(areas, key)?
        } else {
            displays::monitor_index_for_point(
                &displays::area_rects(areas),
                x + self.w / 2.,
                y + self.h / 2.,
            )?
        };
        let r = areas[i].area;
        Some((
            i,
            self.clamp(
                r,
                if key.is_some() {
                    (r.x + x, r.y + y)
                } else {
                    (x, y)
                },
            ),
        ))
    }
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

    /// 显示器面积条目：稳定标识 + 全局逻辑矩形。
    #[derive(Clone, Debug, PartialEq)]
    pub struct MonitorArea {
        pub key: String,
        pub area: Rect,
    }

    /// 面板与徽章的通用摆放方向：提醒条优先上方，快捷输入优先下方。
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum PopupStyle {
        AboveFirst,
        BelowFirst,
    }

    /// 桌面漫游空间：以外接矩形为比例坐标系，同时保留换算到局部后的显示器并集供边界判断。
    #[derive(Clone, Debug, PartialEq)]
    pub struct WalkAreaSpace {
        pub origin: (f64, f64),
        pub size: (f64, f64),
        pub local_areas: Vec<Rect>,
    }

    impl WalkAreaSpace {
        /// 空列表或退化外接矩形返回 None。
        pub fn new(areas: &[Rect]) -> Option<Self> {
            if areas.is_empty() {
                return None;
            }
            let hull = bounding_rect(areas);
            if hull.width <= 0.0 || hull.height <= 0.0 {
                return None;
            }
            Some(Self {
                origin: (hull.x, hull.y),
                size: (hull.width, hull.height),
                local_areas: translate_rects(areas, -hull.x, -hull.y),
            })
        }

        pub fn local_center(&self, global_center: (f64, f64)) -> (f64, f64) {
            (
                global_center.0 - self.origin.0,
                global_center.1 - self.origin.1,
            )
        }

        pub fn body_from_ratio(&self, rx: f64, ry: f64, half: (f64, f64)) -> (f64, f64) {
            (
                self.origin.0 + rx * self.size.0 - half.0,
                self.origin.1 + ry * self.size.1 - half.1,
            )
        }
    }

    pub fn area_rects(monitors: &[MonitorArea]) -> Vec<Rect> {
        monitors.iter().map(|m| m.area).collect()
    }

    /// 稳定显示器标识列表：优先 connector（如 DP-1），缺失退回 model；重复时按原点确定性去重。
    pub fn monitor_keys(
        connectors: &[Option<String>],
        models: &[Option<String>],
        origins: &[(i32, i32)],
    ) -> Vec<String> {
        let mut out = Vec::with_capacity(connectors.len());
        for i in 0..connectors.len() {
            let connector = connectors
                .get(i)
                .and_then(|v| v.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let model = models
                .get(i)
                .and_then(|v| v.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "Unknown");
            let base = match (connector, model) {
                (Some(c), _) => c.to_owned(),
                (None, Some(m)) => format!("model:{m}"),
                (None, None) => "monitor".to_owned(),
            };
            let origin = origins.get(i).copied().unwrap_or((0, 0));
            let mut candidate = base.clone();
            let mut suffix = 0usize;
            while out.contains(&candidate) {
                suffix += 1;
                candidate = if suffix == 1 {
                    format!("{base}@{},{}", origin.0, origin.1)
                } else {
                    format!("{base}@{},{}", origin.0, origin.1) + &format!("#{suffix}")
                };
            }
            out.push(candidate);
        }
        out
    }

    /// 偏好 key 所在显示器；key 缺失或找不到时退回下标 0（GDK monitors 首项）。
    pub fn fallback_monitor_index(
        monitors: &[MonitorArea],
        preferred_key: Option<&str>,
    ) -> Option<usize> {
        if monitors.is_empty() {
            return None;
        }
        if let Some(key) = preferred_key {
            if let Some(index) = monitors.iter().position(|m| m.key == key) {
                return Some(index);
            }
        }
        Some(0)
    }

    /// 点所在显示器下标；落在空洞时取最近显示器；空列表 None。
    pub fn monitor_index_for_point(areas: &[Rect], x: f64, y: f64) -> Option<usize> {
        let hit = index_at_point(areas, x, y);
        if hit >= 0 {
            usize::try_from(hit).ok()
        } else {
            usize::try_from(nearest_index(areas, x, y)).ok()
        }
    }

    /// 桌宠身体中心（与 physics::screen_of_box 同一中心公式）所在显示器下标。
    pub fn monitor_index_for_body(areas: &[Rect], body: (f64, f64), size: f64) -> Option<usize> {
        let center_x = body.0 + size / 2.0;
        let center_y = body.1 + (size * 9.0 / 16.0) / 2.0;
        monitor_index_for_point(areas, center_x, center_y)
    }

    /// 静止后的可操作性按实际输入区域判定，不能把透明画布或气泡算进去。
    /// 拖动中允许只露出 24px；落定后各轴至少露出半个命中区（上限 44px）。
    pub fn pet_reachable(area: Rect, body: (f64, f64), size: f64) -> bool {
        if !body.0.is_finite() || !body.1.is_finite() || !size.is_finite() || size <= 0.0 {
            return false;
        }
        let (x, y, w, h) = super::hit_rect_i32(&super::scaled_hit_rect(size));
        let enough = |offset: f64, length: i32, extent: f64| {
            let length = f64::from(length);
            let visible = (offset + length).min(extent) - offset.max(0.0);
            let required = (length * 0.5).clamp(super::MIN_REACHABLE_PX + 1.0, 44.0);
            extent > 0.0 && visible >= required.min(extent)
        };
        enough((body.0 - area.x).round() + f64::from(x), w, area.width)
            && enough((body.1 - area.y).round() + f64::from(y), h, area.height)
    }

    /// 把全局身体盒位置夹到指定显示器内（命中区至少保留可见像素，小屏居中）。
    pub fn clamp_body_to_area(area: Rect, body: (f64, f64), size: f64) -> (f64, f64) {
        let local = super::clamp_reachable_box(
            (body.0 - area.x, body.1 - area.y),
            (area.width, area.height),
            size,
            0.0,
        );
        (local.0 + area.x, local.1 + area.y)
    }

    /// 持久化桌宠位置还原：有 monitor key 时按该显示器局部坐标，key 拔插失效时夹到首屏；
    /// 无 key 的旧配置按主输出全局坐标解释并吸附到包含/最近的显示器。返回目标显示器下标与全局身体盒。
    pub fn restore_pet_body(
        saved_monitor: Option<&str>,
        saved_x: i32,
        saved_y: i32,
        monitors: &[MonitorArea],
        size: f64,
    ) -> Option<(usize, (f64, f64))> {
        if monitors.is_empty() {
            return None;
        }
        let (index, candidate) = match saved_monitor {
            Some(key) => {
                let index = fallback_monitor_index(monitors, Some(key))?;
                let area = monitors[index].area;
                (
                    index,
                    (area.x + f64::from(saved_x), area.y + f64::from(saved_y)),
                )
            }
            None => {
                let candidate = (f64::from(saved_x), f64::from(saved_y));
                let areas = area_rects(monitors);
                let index = monitor_index_for_body(&areas, candidate, size)?;
                (index, candidate)
            }
        };
        Some((
            index,
            clamp_body_to_area(monitors[index].area, candidate, size),
        ))
    }

    /// 把全局身体盒夹进显示器并集：按身体中心所在（或最近）显示器取可达范围；空列表原样返回。
    pub fn clamp_body_to_regions(areas: &[Rect], body: (f64, f64), size: f64) -> (f64, f64) {
        match monitor_index_for_body(areas, body, size) {
            Some(index) => clamp_body_to_area(areas[index], body, size),
            None => body,
        }
    }

    /// 热插拔后桌宠迁移：优先保留当前 monitor key 的局部偏移；key 失效回退首屏并沿用局部偏移夹取；
    /// 从未绑定 key（旧配置/无 monitor 启动）按全局位置找所在或最近屏夹取。
    pub fn relocate_body_on_hotplug(
        monitors: &[MonitorArea],
        current_key: Option<&str>,
        old_origin: (f64, f64),
        body_global: (f64, f64),
        size: f64,
    ) -> Option<(usize, (f64, f64))> {
        if monitors.is_empty() {
            return None;
        }
        let index = match current_key {
            Some(key) => fallback_monitor_index(monitors, Some(key))?,
            None => monitor_index_for_body(&area_rects(monitors), body_global, size)?,
        };
        let target_area = monitors[index].area;
        let candidate = if current_key.is_some() {
            let local = (body_global.0 - old_origin.0, body_global.1 - old_origin.1);
            (target_area.x + local.0, target_area.y + local.1)
        } else {
            body_global
        };
        Some((index, clamp_body_to_area(target_area, candidate, size)))
    }

    pub fn pet_local_in_area(area: Rect, body: (f64, f64)) -> (i32, i32) {
        (
            (body.0 - area.x).round() as i32,
            (body.1 - area.y).round() as i32,
        )
    }

    /// 指定显示器区域上的默认角落锚点（全局逻辑坐标）。
    pub fn anchor_body_in_area(
        size: f64,
        corner: crate::pet::config::Corner,
        margin_x: f64,
        margin_y: f64,
        area: Rect,
    ) -> (f64, f64) {
        super::anchor_pixel(
            corner,
            margin_x,
            margin_y,
            size,
            (area.width, area.height),
            Some(area),
        )
    }

    fn badge_max_local(area: Rect, size: i32) -> (i32, i32) {
        (
            (area.width.round() as i32 - size).max(0),
            (area.height.round() as i32 - size).max(0),
        )
    }

    pub fn clamp_badge_to_area(area: Rect, global: (i32, i32), size: i32) -> (i32, i32) {
        let ox = area.x.round() as i32;
        let oy = area.y.round() as i32;
        let (max_x, max_y) = badge_max_local(area, size);
        (
            global.0.clamp(ox, ox.saturating_add(max_x)),
            global.1.clamp(oy, oy.saturating_add(max_y)),
        )
    }

    pub fn badge_local_in_area(area: Rect, global: (i32, i32)) -> (i32, i32) {
        (
            global.0 - area.x.round() as i32,
            global.1 - area.y.round() as i32,
        )
    }

    /// 徽章初始/配置解析：返回目标显示器下标与全局左上角。
    pub fn badge_position(
        monitors: &[MonitorArea],
        saved_monitor: Option<&str>,
        pos_x: i32,
        pos_y: i32,
        size: i32,
        edge_margin: i32,
    ) -> Option<(usize, (i32, i32))> {
        let index = fallback_monitor_index(monitors, saved_monitor)?;
        let has_pos = pos_x >= 0 && pos_y >= 0;
        if saved_monitor.is_none() && has_pos {
            let areas = area_rects(monitors);
            let cx = f64::from(pos_x) + f64::from(size) / 2.0;
            let cy = f64::from(pos_y) + f64::from(size) / 2.0;
            let target = monitor_index_for_point(&areas, cx, cy)?;
            let area = monitors[target].area;
            return Some((target, clamp_badge_to_area(area, (pos_x, pos_y), size)));
        }
        let area = monitors[index].area;
        let (max_x, max_y) = badge_max_local(area, size);
        let (lx, ly) = if has_pos {
            (pos_x.clamp(0, max_x), pos_y.clamp(0, max_y))
        } else {
            (
                (area.width.round() as i32 - size - edge_margin)
                    .max(0)
                    .min(max_x),
                (area.height.round() as i32 - size - edge_margin)
                    .max(0)
                    .min(max_y),
            )
        };
        let (ox, oy) = (area.x.round() as i32, area.y.round() as i32);
        Some((index, (ox + lx, oy + ly)))
    }

    /// 徽章拖拽的全局外框边界（跨屏拖动不被首屏右缘截断；落定时再夹进目标屏）。
    pub fn badge_bounds_union(areas: &[Rect], size: i32) -> ((i32, i32), (i32, i32)) {
        let hull = bounding_rect(areas);
        let min = (hull.x.round() as i32, hull.y.round() as i32);
        let max = (
            (hull.x + hull.width).round() as i32 - size,
            (hull.y + hull.height).round() as i32 - size,
        );
        (min, (max.0.max(min.0), max.1.max(min.1)))
    }

    /// 热插拔/显示器顺序变化后的徽章迁移：保留原绑定显示器上的局部坐标，键失效则回退首屏并夹取。
    pub fn badge_relocate(
        monitors: &[MonitorArea],
        prev_monitors: &[MonitorArea],
        current_key: Option<&str>,
        global: (i32, i32),
        size: i32,
    ) -> Option<(usize, (i32, i32))> {
        let index = fallback_monitor_index(monitors, current_key)?;
        let target_area = monitors[index].area;
        let candidate =
            match current_key.and_then(|key| prev_monitors.iter().find(|m| m.key == key)) {
                Some(prev) => {
                    let local = badge_local_in_area(prev.area, global);
                    let (ox, oy) = (target_area.x.round() as i32, target_area.y.round() as i32);
                    (ox + local.0, oy + local.1)
                }
                None => global,
            };
        Some((index, clamp_badge_to_area(target_area, candidate, size)))
    }

    /// 在目标显示器区域内摆放面板/提醒条，返回全局左上角（局部计算再补回显示器原点）。
    pub fn place_popup_in_area(
        anchor_global: (i32, i32, i32, i32),
        area: Rect,
        item: (i32, i32),
        style: PopupStyle,
        gap: i32,
    ) -> (i32, i32) {
        let ox = area.x.round() as i32;
        let oy = area.y.round() as i32;
        let w = area.width.round() as i32;
        let h = area.height.round() as i32;
        let anchor = (
            anchor_global.0 - ox,
            anchor_global.1 - oy,
            anchor_global.2,
            anchor_global.3,
        );
        let max_x = (w - item.0).max(0);
        let x = (anchor.0 + anchor.2 / 2 - item.0 / 2).clamp(0, max_x);
        let below = anchor.1 + anchor.3 + gap;
        let above = anchor.1 - gap - item.1;
        let max_y = (h - item.1).max(0);
        // 根据实测尺寸换边。两侧竖向空间都不足时，优先把可交互的身体让出来。
        let fits_above = above >= 0;
        let fits_below = below + item.1 <= h;
        let y = match (style, fits_above, fits_below) {
            (PopupStyle::AboveFirst, true, _) | (_, true, false) => above,
            (_, _, true) => below,
            (_, false, false) => {
                let left = anchor.0 - gap - item.0;
                let right = anchor.0 + anchor.2 + gap;
                let center_y = (anchor.1 + anchor.3 / 2 - item.1 / 2).clamp(0, max_y);
                if right <= max_x && right >= 0 {
                    return (ox + right, oy + center_y);
                }
                if left >= 0 && left <= max_x {
                    return (ox + left, oy + center_y);
                }
                if anchor.1 >= h - anchor.1 - anchor.3 {
                    above
                } else {
                    below
                }
            }
        };
        (ox + x, oy + y.clamp(0, max_y))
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
    fn monitor_keys_prefer_connector_dedupe_and_ignore_unknown_model() {
        let keys = monitor_keys(
            &[
                Some("DP-1".into()),
                Some("HDMI-1".into()),
                None,
                None,
                Some("DP-1".into()),
            ],
            &[
                None,
                None,
                Some("Panel".into()),
                Some("Unknown".into()),
                None,
            ],
            &[(0, 0), (1920, 0), (-1920, 0), (0, 1080), (1920, 0)],
        );
        assert_eq!(
            keys,
            vec!["DP-1", "HDMI-1", "model:Panel", "monitor", "DP-1@1920,0"]
        );
    }

    #[test]
    fn recovery_checks_the_hit_box_on_the_bound_monitor() {
        let area = Rect {
            x: -1600.0,
            y: -120.0,
            width: 1600.0,
            height: 900.0,
        };
        // 对齐左上角、贴边、负坐标副屏都是有效位置。
        assert!(pet_reachable(area, (-1600.0, -120.0), 462.0));
        assert!(pet_reachable(area, (-1744.0, -156.0), 462.0));
        assert!(pet_reachable(area, (-210.0, 670.0), 462.0));
        for size in [120.0, 240.0, 462.0, 960.0] {
            for point in [(-30000.0, -30000.0), (9999.0, 9999.0), (-30000.0, 200.0)] {
                // 运动钳制保留一小条输入区并不意味着松手后仍能方便地抓住。
                assert!(!pet_reachable(
                    area,
                    clamp_body_to_area(area, point, size),
                    size
                ));
            }
        }
        assert!(!pet_reachable(area, (f64::NAN, 120.0), 462.0));
        assert!(!pet_reachable(area, (0.0, 0.0), 462.0));
    }

    #[test]
    fn point_body_and_hole_resolution_handles_negative_origins() {
        let left = MonitorArea {
            key: "L".into(),
            area: Rect {
                x: -1920.0,
                y: -200.0,
                width: 1920.0,
                height: 1080.0,
            },
        };
        let main = MonitorArea {
            key: "M".into(),
            area: Rect {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
        };
        let monitors = vec![left.clone(), main];
        let areas = area_rects(&monitors);
        assert_eq!(monitor_index_for_point(&areas, -1800.0, 500.0), Some(0));
        assert_eq!(monitor_index_for_point(&areas, 100.0, 100.0), Some(1));
        // 接缝右半开区间：x=0 属于右侧主屏。
        assert_eq!(monitor_index_for_point(&areas, 0.0, 500.0), Some(1));
        // 负 y 空洞外最近屏吸附不返回 None。
        assert!(monitor_index_for_point(&areas, 500.0, -900.0).is_some());

        let saved = restore_pet_body(Some("L"), 100, 200, &monitors, 300.0).unwrap();
        assert_eq!(saved.0, 0);
        close(saved.1 .0, -1820.0);
        close(saved.1 .1, 0.0);
        assert_eq!(pet_local_in_area(monitors[0].area, saved.1), (100, 200));

        // 主屏消失、外接屏顺序变化后，key 仍在则回到原外接屏局部位置。
        let unplug_main = vec![left.clone()];
        let restored = restore_pet_body(Some("L"), 100, 200, &unplug_main, 300.0).unwrap();
        assert_eq!(restored, (0, (-1820.0, 0.0)));

        // 目标外接屏拔插消失：回退到剩余屏，局部偏移夹到可见范围，绝不丢到屏外。
        let fallback = restore_pet_body(Some("GONE"), 5000, -9000, &unplug_main, 300.0).unwrap();
        assert_eq!(fallback.0, 0);
        assert!(
            fallback.1 .0 + 300.0 > unplug_main[0].area.x
                && fallback.1 .0 < rect_right(&unplug_main[0].area)
                && fallback.1 .1 + 170.0 > unplug_main[0].area.y
                && fallback.1 .1 < rect_bottom(&unplug_main[0].area)
        );

        // 旧配置无 monitor 字段：x/y 为全局坐标（含负坐标），按中心所在屏还原。
        let legacy = restore_pet_body(None, -1500, 300, &monitors, 300.0).unwrap();
        assert_eq!(legacy.0, 0);
        close(legacy.1 .0, -1500.0);

        // 落在两块屏之间的空洞：吸附到最近屏内且保持可达。
        let holed = vec![
            MonitorArea {
                key: "A".into(),
                area: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                },
            },
            MonitorArea {
                key: "B".into(),
                area: Rect {
                    x: 1400.0,
                    y: 300.0,
                    width: 800.0,
                    height: 600.0,
                },
            },
        ];
        let hole_restored = restore_pet_body(None, 1000, 100, &holed, 300.0).unwrap();
        assert!(
            hole_restored.1 .0 + 300.0 > holed[hole_restored.0].area.x
                && hole_restored.1 .0 < rect_right(&holed[hole_restored.0].area)
                && hole_restored.1 .1 + 170.0 > holed[hole_restored.0].area.y
                && hole_restored.1 .1 < rect_bottom(&holed[hole_restored.0].area)
        );
    }

    #[test]
    fn walk_area_space_roundtrips_negative_origin_and_translates_areas() {
        let areas = vec![
            Rect {
                x: -1280.0,
                y: 100.0,
                width: 1280.0,
                height: 720.0,
            },
            Rect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
        ];
        let space = WalkAreaSpace::new(&areas).unwrap();
        assert_eq!(space.origin, (-1280.0, 0.0));
        assert_eq!(space.size, (3200.0, 1080.0));
        let global_center = (-640.0, 500.0);
        let local = space.local_center(global_center);
        assert_eq!(local, (640.0, 500.0));
        let half = (150.0, 80.0);
        let body_global = (-640.0 - half.0, 500.0 - half.1);
        let rx = local.0 / space.size.0;
        let ry = local.1 / space.size.1;
        assert_eq!(space.body_from_ratio(rx, ry, half), body_global);
        assert_eq!(space.local_areas[0].x, 0.0);
        assert_eq!(space.local_areas[1].x, 1280.0);
        assert!(WalkAreaSpace::new(&[]).is_none());
    }

    #[test]
    fn badge_position_and_bounds_cover_negative_monitors_holes_and_fallback() {
        let monitors = vec![
            MonitorArea {
                key: "LEFT".into(),
                area: Rect {
                    x: -1920.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                },
            },
            MonitorArea {
                key: "RIGHT".into(),
                area: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1280.0,
                    height: 1024.0,
                },
            },
        ];
        // 默认（-1,-1）落首屏右下，保持单屏既有行为。
        let default_pos = badge_position(&monitors, None, -1, -1, 52, 24).unwrap();
        assert_eq!(default_pos, (0, (-1920 + 1920 - 52 - 24, 1080 - 52 - 24)));
        // 按 monitor key + 局部坐标还原到负坐标外接屏。
        let left_pos = badge_position(&monitors, Some("LEFT"), 40, 60, 52, 24).unwrap();
        assert_eq!(left_pos, (0, (-1880, 60)));
        // 顺序交换后 key 查找仍然落在同一块外接屏。
        let reversed = vec![monitors[1].clone(), monitors[0].clone()];
        let left_pos2 = badge_position(&reversed, Some("LEFT"), 40, 60, 52, 24).unwrap();
        assert_eq!(left_pos2, (1, (-1880, 60)));
        // key 失效回退剩余首屏。
        let fallback = badge_position(&monitors[1..], Some("LEFT"), 40, 60, 52, 24).unwrap();
        assert_eq!(fallback, (0, (40, 60)));
        // 旧全局配置（config 校验允许 pos_x ≥ 0）：落在包含中心的显示器。
        let legacy = badge_position(&monitors, None, 300, 500, 52, 24).unwrap();
        assert_eq!(legacy, (1, (300, 500)));

        let areas = area_rects(&monitors);
        let (min, max) = badge_bounds_union(&areas, 52);
        assert_eq!(min, (-1920, 0));
        assert_eq!(max, (1280 - 52, 1080 - 52));
    }

    #[test]
    fn badge_relocate_preserves_local_coords_across_reorder_and_fallback() {
        let m0 = MonitorArea {
            key: "DP-1".into(),
            area: Rect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
        };
        let m1 = MonitorArea {
            key: "HDMI-1".into(),
            area: Rect {
                x: -1280.0,
                y: -200.0,
                width: 1280.0,
                height: 720.0,
            },
        };
        // 徽章在 HDMI-1 局部 (1100, 640) -> 全局 (-180, 440)
        let global = (-180, 440);
        // 顺序变化：HDMI-1 排到第一，局部坐标不变，全局坐标跟着新原点走。
        let reordered = vec![m1.clone(), m0.clone()];
        let (idx, next) = badge_relocate(
            &reordered,
            &[m0.clone(), m1.clone()],
            Some("HDMI-1"),
            global,
            52,
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert_eq!(badge_local_in_area(reordered[0].area, next), (1100, 640));

        // 拔插：HDMI-1 消失，回退当前列表首项（此时为原 m1 位置上的 DP-1 或 m0）并夹进区域。
        let remaining = vec![m0.clone()];
        let (idx, next) = badge_relocate(
            &remaining,
            &[m0.clone(), m1.clone()],
            Some("HDMI-1"),
            global,
            52,
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert_eq!(next, (1100, 640));
        // 局部坐标超出剩余小屏时夹取，且不会落进空洞。
        let tiny = MonitorArea {
            key: "DP-2".into(),
            area: Rect {
                x: -800.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
        };
        let (_, next) = badge_relocate(
            std::slice::from_ref(&tiny),
            &[m0, m1],
            Some("HDMI-1"),
            global,
            52,
        )
        .unwrap();
        assert_eq!(next, (-52, 548));
    }

    #[test]
    fn pet_clamp_and_hotplug_relocation_cover_seams_holes_and_negative_origins() {
        let left = MonitorArea {
            key: "HDMI-1".into(),
            area: Rect {
                x: -1280.0,
                y: 0.0,
                width: 1280.0,
                height: 720.0,
            },
        };
        let right = MonitorArea {
            key: "DP-1".into(),
            area: Rect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
        };
        let rects = area_rects(&[left.clone(), right.clone()]);

        // 跨接缝（x=0）处两侧可达范围重叠：接缝两侧身体位置都不会被夹回。
        assert_eq!(
            clamp_body_to_regions(&rects, (-20.0, 300.0), 240.0),
            (-20.0, 300.0)
        );
        assert_eq!(
            clamp_body_to_regions(&rects, (-200.0, 300.0), 240.0),
            (-200.0, 300.0)
        );
        // 身体中心跨过 x=0 接缝瞬间全局坐标连续（-120.5 中心 -0.5 与 -119.5 中心 0.5 均原样通过）。
        assert_eq!(
            clamp_body_to_regions(&rects, (-120.5, 300.0), 240.0),
            (-120.5, 300.0)
        );
        assert_eq!(
            clamp_body_to_regions(&rects, (-119.5, 300.0), 240.0),
            (-119.5, 300.0)
        );

        // 空洞点 (1600, -300) 不在任何屏内：身体中心落空洞时吸附到最近屏可达范围。
        let above = MonitorArea {
            key: "TOP".into(),
            area: Rect {
                x: 1920.0,
                y: -600.0,
                width: 1280.0,
                height: 600.0,
            },
        };
        let l_rects = vec![left.area, right.area, above.area];
        assert_eq!(index_at_point(&l_rects, 1680.0, -312.5), -1);
        let clamped = clamp_body_to_regions(&l_rects, (1560.0, -380.0), 240.0);
        assert_eq!(clamped, (1779.0, -380.0));

        // 同 key 几何变化/原点平移：保持显示器局部偏移。
        let moved_left = MonitorArea {
            key: "HDMI-1".into(),
            area: Rect {
                x: -1000.0,
                y: -200.0,
                width: 1600.0,
                height: 900.0,
            },
        };
        let body = (-1000.0 + 300.0, -200.0 + 250.0); // local (300, 250)
        let (idx, next) = relocate_body_on_hotplug(
            &[moved_left.clone(), right.clone()],
            Some("HDMI-1"),
            (-1280.0, 0.0),
            (-1280.0 + 300.0, 0.0 + 250.0),
            240.0,
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert_eq!(
            pet_local_in_area(moved_left.area, next),
            pet_local_in_area(moved_left.area, body)
        );

        // 拔掉所在屏：回退首屏，保留局部坐标并夹进首屏边界。
        let (idx, next) = relocate_body_on_hotplug(
            std::slice::from_ref(&right),
            Some("HDMI-1"),
            (-1280.0, 0.0),
            (-1280.0 + 1500.0, 250.0), // local x=1500 超出首屏宽度
            240.0,
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert_eq!(
            next,
            clamp_body_to_area(
                right.area,
                (right.area.x + 1500.0, right.area.y + 250.0),
                240.0
            )
        );

        // 旧配置无 key：按全局坐标找所在屏。
        let (idx, _) = relocate_body_on_hotplug(
            &[left.clone(), right.clone()],
            None,
            (0.0, 0.0),
            (-500.0, 100.0),
            240.0,
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert!(
            relocate_body_on_hotplug(&[], Some("DP-1"), (0.0, 0.0), (0.0, 0.0), 240.0).is_none()
        );
    }

    #[test]
    fn tall_popups_use_the_free_side_and_keep_the_pet_clickable() {
        let area = Rect {
            x: -1440.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let size = (512, 422);
        for (x, expected) in [(-1200, -1018), (-410, -934)] {
            let anchor = (x, 330, 170, 210);
            let at = place_popup_in_area(anchor, area, size, PopupStyle::BelowFirst, 12);
            assert_eq!(at, (expected, 224));
            assert!(at.0 + size.0 <= x || at.0 >= x + anchor.2);
        }
        let narrow = Rect {
            x: 0.0,
            width: 520.0,
            ..area
        };
        let clipped =
            place_popup_in_area((90, 370, 175, 206), narrow, size, PopupStyle::BelowFirst, 8);
        assert_eq!(clipped, (0, 0));
    }

    #[test]
    fn place_popup_in_area_matches_local_placement_and_clamps_to_target_monitor() {
        let area = Rect {
            x: -1920.0,
            y: -300.0,
            width: 1920.0,
            height: 1080.0,
        };
        // 锚点在负坐标屏中部偏下：AboveFirst 放上方，BelowFirst 视下方空间决定。
        let anchor = (-1800, -100, 100, 80);
        let toast = place_popup_in_area(anchor, area, (280, 60), PopupStyle::AboveFirst, 36);
        assert_eq!(toast, (-1890, -196));
        let panel = place_popup_in_area(anchor, area, (400, 300), PopupStyle::BelowFirst, 8);
        assert_eq!(panel, (-1920, -12));
        let anchor_low = (-1800, 700, 100, 80); // area 局部 y=1000，下方放不下翻到上方
        let panel_above =
            place_popup_in_area(anchor_low, area, (400, 300), PopupStyle::BelowFirst, 8);
        assert_eq!(panel_above.1, 700 - 8 - 300);
        // 空洞中的锚点解析到最近显示器。
        let areas = vec![
            Rect {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
            Rect {
                x: 1200.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
        ];
        assert_eq!(monitor_index_for_point(&areas, 1000.0, 300.0), Some(0));
        assert_eq!(monitor_index_for_point(&areas, 1050.0, 300.0), Some(1));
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

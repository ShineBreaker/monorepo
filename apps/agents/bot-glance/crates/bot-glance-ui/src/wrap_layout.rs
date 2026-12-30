//! 原生 GTK4 自适应流式折行容器（`WrapBox` + `WrapLayout`）。
//!
//! 取代总是按最大列宽均分网格的 `GtkFlowBox`，实现与 CSS `flex-wrap: wrap` 一致的
//! `HeightForWidth` 真实测量与逐行紧排：每个词块严格按自身文字宽度收缩、同行词块等高对齐，
//! 超长单块自动钳制在容器宽度内不溢出；亦支持分句模式的整行铺满纵排。

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{Allocation, LayoutManager, Orientation, SizeRequestMode, Widget};
use std::cell::Cell;

/// 折行布局模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WrapMode {
    /// 词块按各自自然宽度流式紧排，超出可用宽度自动换行。
    #[default]
    NaturalFlow,
    /// 每个子项独占一整行（用于分句模式的多行句子卡片）。
    FillRows,
}

/// 纯几何排布结果（逻辑像素）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemBox {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 根据每个可见子控件已测得的 `(width, height)` 计算流式折行或整行纵排坐标与总高度。
pub fn compute_wrap_layout(
    sizes: &[(i32, i32)],
    avail_width: i32,
    h_gap: i32,
    v_gap: i32,
    mode: WrapMode,
) -> (Vec<ItemBox>, i32) {
    let avail = avail_width.max(1);
    let h_gap = h_gap.max(0);
    let v_gap = v_gap.max(0);
    let mut boxes = Vec::with_capacity(sizes.len());

    if mode == WrapMode::FillRows {
        let mut y = 0;
        for (idx, &(_, h)) in sizes.iter().enumerate() {
            let item_h = h.max(1);
            if idx > 0 {
                y += v_gap;
            }
            boxes.push(ItemBox {
                x: 0,
                y,
                width: avail,
                height: item_h,
            });
            y += item_h;
        }
        return (boxes, y);
    }

    let mut y = 0;
    let mut row_x = 0;
    let mut row_height = 0;
    let mut row_start = 0;

    for &(raw_w, raw_h) in sizes {
        let w = raw_w.clamp(1, avail);
        let h = raw_h.max(1);
        let in_current_row = boxes.len() > row_start;
        let next_x = if in_current_row { row_x + h_gap } else { 0 };

        if in_current_row && next_x + w > avail {
            for item in &mut boxes[row_start..] {
                item.height = row_height;
            }
            y += row_height + v_gap;
            row_start = boxes.len();
            row_x = 0;
            row_height = 0;
        }

        let x = if boxes.len() > row_start {
            row_x + h_gap
        } else {
            0
        };
        boxes.push(ItemBox {
            x,
            y,
            width: w,
            height: h,
        });
        row_x = x + w;
        row_height = row_height.max(h);
    }

    if boxes.len() > row_start {
        for item in &mut boxes[row_start..] {
            item.height = row_height;
        }
        y += row_height;
    }

    (boxes, y)
}

mod layout_imp {
    use super::*;

    #[derive(Default)]
    pub struct WrapLayout {
        pub(super) column_spacing: Cell<i32>,
        pub(super) row_spacing: Cell<i32>,
        pub(super) mode: Cell<WrapMode>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WrapLayout {
        const NAME: &'static str = "BotGlanceWrapLayout";
        type Type = super::WrapLayout;
        type ParentType = LayoutManager;
    }

    impl ObjectImpl for WrapLayout {}

    impl WrapLayout {
        fn visible_children(widget: &Widget) -> Vec<Widget> {
            let mut out = Vec::new();
            let mut child = widget.first_child();
            while let Some(w) = child {
                if w.should_layout() {
                    out.push(w.clone());
                }
                child = w.next_sibling();
            }
            out
        }

        fn measure_children_for_width(
            &self,
            children: &[Widget],
            avail_width: i32,
        ) -> Vec<(i32, i32)> {
            let mode = self.mode.get();
            children
                .iter()
                .map(|child| {
                    let w = match mode {
                        WrapMode::FillRows => avail_width.max(1),
                        WrapMode::NaturalFlow => {
                            let (c_min_w, c_nat_w, _, _) =
                                child.measure(Orientation::Horizontal, -1);
                            let nat = c_nat_w.max(c_min_w).max(1);
                            if avail_width > 0 {
                                nat.min(avail_width)
                            } else {
                                nat
                            }
                        }
                    };
                    let (c_min_h, c_nat_h, _, _) = child.measure(Orientation::Vertical, w);
                    (w, c_nat_h.max(c_min_h).max(1))
                })
                .collect()
        }
    }

    impl LayoutManagerImpl for WrapLayout {
        fn request_mode(&self, _widget: &Widget) -> SizeRequestMode {
            SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &Widget,
            orientation: Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = Self::visible_children(widget);
            if children.is_empty() {
                return (0, 0, -1, -1);
            }
            let h_gap = self.column_spacing.get().max(0);
            let v_gap = self.row_spacing.get().max(0);
            let mode = self.mode.get();

            match orientation {
                Orientation::Horizontal => {
                    let mut min_w = 0i32;
                    let mut nat_w = 0i32;
                    for (idx, child) in children.iter().enumerate() {
                        let (c_min, c_nat, _, _) = child.measure(Orientation::Horizontal, -1);
                        min_w = min_w.max(c_min);
                        match mode {
                            WrapMode::FillRows => nat_w = nat_w.max(c_nat),
                            WrapMode::NaturalFlow => {
                                if idx > 0 {
                                    nat_w = nat_w.saturating_add(h_gap);
                                }
                                nat_w = nat_w.saturating_add(c_nat.max(c_min));
                            }
                        }
                    }
                    (min_w, nat_w.max(min_w), -1, -1)
                }
                Orientation::Vertical => {
                    let avail = if for_size > 0 { for_size } else { i32::MAX / 2 };
                    let sizes = self.measure_children_for_width(&children, avail);
                    let (_, total_h) = compute_wrap_layout(&sizes, avail, h_gap, v_gap, mode);
                    (total_h, total_h, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn allocate(&self, widget: &Widget, width: i32, _height: i32, _baseline: i32) {
            let children = Self::visible_children(widget);
            if children.is_empty() {
                return;
            }
            let avail = width.max(1);
            let sizes = self.measure_children_for_width(&children, avail);
            let (boxes, _) = compute_wrap_layout(
                &sizes,
                avail,
                self.column_spacing.get(),
                self.row_spacing.get(),
                self.mode.get(),
            );
            for (child, b) in children.iter().zip(boxes.iter()) {
                let alloc = Allocation::new(b.x, b.y, b.width, b.height);
                child.size_allocate(&alloc, -1);
            }
        }
    }
}

glib::wrapper! {
    pub struct WrapLayout(ObjectSubclass<layout_imp::WrapLayout>)
        @extends LayoutManager;
}

impl WrapLayout {
    pub fn set_spacing(&self, column_spacing: i32, row_spacing: i32) {
        let imp = self.imp();
        imp.column_spacing.set(column_spacing.max(0));
        imp.row_spacing.set(row_spacing.max(0));
        self.layout_changed();
    }

    pub fn set_mode(&self, mode: WrapMode) {
        let imp = self.imp();
        if imp.mode.replace(mode) != mode {
            self.layout_changed();
        }
    }
}

mod widget_imp {
    use super::*;

    #[derive(Default)]
    pub struct WrapBox;

    #[glib::object_subclass]
    impl ObjectSubclass for WrapBox {
        const NAME: &'static str = "BotGlanceWrapBox";
        type Type = super::WrapBox;
        type ParentType = Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<super::WrapLayout>();
            klass.set_css_name("wrapbox");
        }
    }

    impl ObjectImpl for WrapBox {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for WrapBox {}
}

glib::wrapper! {
    pub struct WrapBox(ObjectSubclass<widget_imp::WrapBox>)
        @extends Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl WrapBox {
    pub fn new(column_spacing: i32, row_spacing: i32) -> Self {
        let widget: Self = glib::Object::new();
        if let Some(layout) = widget.layout_manager().and_downcast::<WrapLayout>() {
            layout.set_spacing(column_spacing, row_spacing);
        }
        widget
    }

    pub fn set_mode(&self, mode: WrapMode) {
        if let Some(layout) = self.layout_manager().and_downcast::<WrapLayout>() {
            layout.set_mode(mode);
        }
        self.queue_resize();
    }

    pub fn append(&self, child: &impl IsA<Widget>) {
        child.as_ref().set_parent(self);
    }

    pub fn clear(&self) {
        while let Some(child) = self.first_child() {
            child.unparent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_flow_packs_variable_widths_and_equalizes_row_heights() {
        // 模拟「中心」「a」「座」「的」「微信」「，」「我们」等变宽词块排入 200px 宽度。
        let sizes = [
            (48, 32), // row 0: x=0..48
            (28, 32), // row 0: x=52..80
            (32, 34), // row 0: x=84..116 (本行最高 34)
            (24, 32), // row 0: x=120..144 (窄标点)
            (64, 32), // 144 + 4 + 64 = 212 > 200 → 自动折入 row 1: x=0..64, y=40
            (48, 32), // row 1: x=68..116, y=40
        ];
        let (boxes, total_h) = compute_wrap_layout(&sizes, 200, 4, 6, WrapMode::NaturalFlow);
        assert_eq!(boxes.len(), 6);
        assert_eq!(
            boxes[0],
            ItemBox {
                x: 0,
                y: 0,
                width: 48,
                height: 34
            }
        );
        assert_eq!(
            boxes[3],
            ItemBox {
                x: 120,
                y: 0,
                width: 24,
                height: 34
            }
        );
        assert_eq!(
            boxes[4],
            ItemBox {
                x: 0,
                y: 40,
                width: 64,
                height: 32
            }
        );
        assert_eq!(
            boxes[5],
            ItemBox {
                x: 68,
                y: 40,
                width: 48,
                height: 32
            }
        );
        assert_eq!(total_h, 72);
    }

    #[test]
    fn natural_flow_clamps_oversized_single_token_to_available_width() {
        let (boxes, total_h) =
            compute_wrap_layout(&[(420, 32), (40, 32)], 260, 4, 6, WrapMode::NaturalFlow);
        assert_eq!(boxes[0].width, 260);
        assert_eq!(boxes[1].y, 38);
        assert_eq!(total_h, 70);
    }

    #[test]
    fn fill_rows_stacks_full_width_sentence_cards() {
        let (boxes, total_h) =
            compute_wrap_layout(&[(120, 36), (90, 52)], 480, 4, 6, WrapMode::FillRows);
        assert_eq!(
            boxes,
            vec![
                ItemBox {
                    x: 0,
                    y: 0,
                    width: 480,
                    height: 36
                },
                ItemBox {
                    x: 0,
                    y: 42,
                    width: 480,
                    height: 52
                },
            ]
        );
        assert_eq!(total_h, 94);
    }
}

//! 设置中心共享的无边框图形控件与交互助手：
//! - 失焦自动保存 + 回车提交 + 内联报错态的 Entry；
//! - 带等宽实时读数与防抖落盘的滑块行；
//! - 像素锐利/双线性自适应缩略图绘图区；
//! - 带状态圆点的状态胶囊与系统文件管理器打开助手。

use crate::icons::{self, Icon};
use bot_glance_shared::pet::image::DecodedImage;
use gtk4::cairo::{Context, Filter, Format, ImageSurface};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, DrawingArea, Entry, EventControllerFocus, Label, Orientation, Scale,
};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StatusKind {
    Ok,
    Warn,
    Err,
    Muted,
}

impl StatusKind {
    fn pill_class(self) -> &'static str {
        match self {
            Self::Ok => "bg-status-ok",
            Self::Warn => "bg-status-warn",
            Self::Err => "bg-status-err",
            Self::Muted => "bg-status-muted",
        }
    }

    fn dot_class(self) -> &'static str {
        match self {
            Self::Ok => "is-ok",
            Self::Warn => "is-warn",
            Self::Err => "is-err",
            Self::Muted => "is-muted",
        }
    }
}

/// 构造带实心状态点 + 短文案的状态胶囊（不单靠颜色传达状态）。
pub(crate) fn status_pill(text: &str, kind: StatusKind) -> (GtkBox, GtkBox, Label) {
    let pill = GtkBox::new(Orientation::Horizontal, 6);
    pill.add_css_class("bg-status-pill");
    pill.add_css_class(kind.pill_class());
    pill.set_valign(Align::Center);

    let dot = GtkBox::new(Orientation::Horizontal, 0);
    dot.add_css_class("bg-status-dot");
    dot.add_css_class(kind.dot_class());
    dot.set_valign(Align::Center);

    let label = Label::new(Some(text));
    label.set_single_line_mode(true);

    pill.append(&dot);
    pill.append(&label);
    (pill, dot, label)
}

pub(crate) fn update_status_pill(
    pill: &GtkBox,
    dot: &GtkBox,
    label: &Label,
    text: &str,
    kind: StatusKind,
) {
    for cls in [
        "bg-status-ok",
        "bg-status-warn",
        "bg-status-err",
        "bg-status-muted",
    ] {
        pill.remove_css_class(cls);
    }
    for cls in ["is-ok", "is-warn", "is-err", "is-muted"] {
        dot.remove_css_class(cls);
    }
    pill.add_css_class(kind.pill_class());
    dot.add_css_class(kind.dot_class());
    label.set_label(text);
}

fn has_opaque_corners(image: &DecodedImage) -> bool {
    let w = image.width as usize;
    let h = image.height as usize;
    if w < 4 || h < 4 {
        return false;
    }
    let alpha_at = |x: usize, y: usize| image.premul_bgra[(y * w + x) * 4 + 3];
    alpha_at(0, 0) >= 240
        && alpha_at(w - 1, 0) >= 240
        && alpha_at(0, h - 1) >= 240
        && alpha_at(w - 1, h - 1) >= 240
}

fn clip_rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi * 0.5);
    cr.arc(x + r, y + h - r, r, pi * 0.5, pi);
    cr.arc(x + r, y + r, r, pi, pi * 1.5);
    cr.close_path();
    cr.clip();
}

/// 在给定逻辑盒子里按比例绘制已解码图像：`crisp = true` 用邻近缩放（像素宠锐利），否则双线性。
/// 四角全不透明的方形头像/徽标自动施加圆角裁剪，避免深色模式下出现生硬白方块。
pub(crate) fn paint_decoded_fit(
    cr: &Context,
    image: &DecodedImage,
    x: f64,
    y: f64,
    box_w: f64,
    box_h: f64,
    crisp: bool,
) {
    if image.width == 0 || image.height == 0 || box_w <= 0.0 || box_h <= 0.0 {
        return;
    }
    let stride = (image.width as i32) * 4;
    let Ok(surface) = ImageSurface::create_for_data(
        image.premul_bgra.clone(),
        Format::ARgb32,
        image.width as i32,
        image.height as i32,
        stride,
    ) else {
        return;
    };
    let scale = (box_w / f64::from(image.width)).min(box_h / f64::from(image.height));
    let draw_w = f64::from(image.width) * scale;
    let draw_h = f64::from(image.height) * scale;
    let dx = x + (box_w - draw_w) * 0.5;
    let dy = y + (box_h - draw_h) * 0.5;
    let _ = cr.save();
    if !crisp && has_opaque_corners(image) {
        clip_rounded_rect(
            cr,
            dx,
            dy,
            draw_w,
            draw_h,
            (draw_w.min(draw_h) * 0.18).max(4.0),
        );
    }
    cr.translate(dx, dy);
    cr.scale(scale, scale);
    let _ = cr.set_source_surface(&surface, 0.0, 0.0);
    cr.source().set_filter(if crisp {
        Filter::Nearest
    } else {
        Filter::Bilinear
    });
    let _ = cr.paint();
    let _ = cr.restore();
}

/// 构造独立图像预览控件，像素宠用锐利缩放到位。
pub(crate) fn image_preview_area(
    image: DecodedImage,
    width: i32,
    height: i32,
    crisp: bool,
) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(width);
    area.set_content_height(height);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.set_can_target(false);
    let shared = Rc::new(image);
    area.set_draw_func(move |_, cr, w, h| {
        paint_decoded_fit(cr, &shared, 0.0, 0.0, f64::from(w), f64::from(h), crisp);
    });
    area
}

/// 给输入框绑定「回车 + 失焦自动保存」：
/// - 仅在值相对上次成功提交有变化时触发保存；
/// - 编辑时自动清除红框错误态；失败时高亮错误态并将原因传给 `feedback`。
pub(crate) fn bind_blur_save_entry(
    entry: &Entry,
    feedback: &Label,
    on_commit: impl Fn(String) -> Result<String, String> + 'static,
) {
    let last_saved = Rc::new(RefCell::new(entry.text().trim().to_owned()));
    let on_commit = Rc::new(on_commit);

    let commit: Rc<dyn Fn(&Entry)> = Rc::new({
        let last_saved = Rc::clone(&last_saved);
        let on_commit = Rc::clone(&on_commit);
        let fb = feedback.clone();
        move |e: &Entry| {
            let current = e.text().trim().to_owned();
            if current == *last_saved.borrow() {
                return;
            }
            match on_commit(current) {
                Ok(canonical) => {
                    *last_saved.borrow_mut() = canonical.clone();
                    if e.text().as_str() != canonical {
                        e.set_text(&canonical);
                    }
                    e.remove_css_class("is-error");
                    fb.set_visible(false);
                }
                Err(msg) => {
                    e.add_css_class("is-error");
                    fb.set_label(&msg);
                    fb.set_visible(true);
                }
            }
        }
    });

    entry.connect_changed(|e| {
        e.remove_css_class("is-error");
    });

    entry.connect_activate({
        let commit = Rc::clone(&commit);
        move |e| commit(e)
    });

    let focus = EventControllerFocus::new();
    focus.connect_leave({
        let entry = entry.clone();
        let commit = Rc::clone(&commit);
        move |_| commit(&entry)
    });
    entry.add_controller(focus);
}

/// 带实时等宽数值和 120ms 防抖保存的平滑滑块行。
#[allow(
    clippy::too_many_arguments,
    reason = "slider row helper accepts explicit range, format, preview and commit callbacks"
)]
pub(crate) fn slider_row(
    title: &str,
    min: f64,
    max: f64,
    step: f64,
    initial: f64,
    format_value: impl Fn(f64) -> String + 'static,
    on_preview: Option<Rc<dyn Fn(f64)>>,
    on_commit: impl Fn(f64) -> Result<(), String> + 'static,
    feedback: &Label,
) -> (GtkBox, Scale, Label) {
    let controls = GtkBox::new(Orientation::Horizontal, 10);
    controls.set_valign(Align::Center);

    let scale = Scale::with_range(Orientation::Horizontal, min, max, step);
    scale.set_size_request(180, -1);
    scale.set_draw_value(false);
    scale.set_value(initial.clamp(min, max));

    let value_label = Label::new(Some(&format_value(initial.clamp(min, max))));
    value_label.add_css_class("bg-mono");
    value_label.set_width_chars(8);
    value_label.set_xalign(1.0);

    let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let last_committed = Rc::new(Cell::new(initial.clamp(min, max)));
    let on_commit = Rc::new(on_commit);

    scale.connect_value_changed({
        let value_label = value_label.clone();
        let pending = Rc::clone(&pending);
        let last_committed = Rc::clone(&last_committed);
        let on_commit = Rc::clone(&on_commit);
        let fb = feedback.clone();
        move |sc| {
            let raw = sc.value();
            let snapped = if step > 0.0 {
                ((raw - min) / step).round() * step + min
            } else {
                raw
            }
            .clamp(min, max);
            value_label.set_label(&format_value(snapped));
            if let Some(preview) = on_preview.as_ref() {
                preview(snapped);
            }
            if let Some(src) = pending.borrow_mut().take() {
                src.remove();
            }
            let pending_done = Rc::clone(&pending);
            let last = Rc::clone(&last_committed);
            let commit = Rc::clone(&on_commit);
            let fb_done = fb.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(120), move || {
                pending_done.borrow_mut().take();
                if (snapped - last.get()).abs() < f64::EPSILON {
                    return;
                }
                match commit(snapped) {
                    Ok(()) => {
                        last.set(snapped);
                        fb_done.set_visible(false);
                    }
                    Err(msg) => {
                        fb_done.set_label(&msg);
                        fb_done.set_visible(true);
                    }
                }
            });
            *pending.borrow_mut() = Some(id);
        }
    });

    controls.append(&scale);
    controls.append(&value_label);
    let row = super::setting_row(title, &controls);
    (row, scale, value_label)
}

/// 在桌面文件管理器中打开目录（传入文件路径时自动打开其父目录）。
pub(crate) fn open_in_file_manager(path: &Path) {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let uri = gio::File::for_path(dir).uri();
    let _ = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>);
}

/// 构造子视图顶部返回条（`← 返回外观` + 子视图标题 + 右侧操作槽）。
pub(crate) fn subview_header(
    back_label: &str,
    title: &str,
    on_back: impl Fn() + 'static,
) -> (GtkBox, GtkBox) {
    let bar = GtkBox::new(Orientation::Horizontal, 10);
    bar.add_css_class("bg-subview-bar");
    bar.set_valign(Align::Center);

    let back_btn = icons::pill_button(Icon::ArrowLeft, back_label, "bg-btn-secondary");
    back_btn.connect_clicked(move |_| on_back());
    bar.append(&back_btn);

    let title_lbl = Label::new(Some(title));
    title_lbl.add_css_class("bg-heading");
    title_lbl.set_hexpand(true);
    title_lbl.set_halign(Align::Start);
    bar.append(&title_lbl);

    let trailing = GtkBox::new(Orientation::Horizontal, 8);
    trailing.set_valign(Align::Center);
    bar.append(&trailing);

    (bar, trailing)
}

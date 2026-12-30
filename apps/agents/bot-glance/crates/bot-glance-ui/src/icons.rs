//! 零外部图标主题依赖的 Cairo 矢量图标绘制器。
//!
//! 所有图标在归一化 `16 × 16` 坐标系中用等宽圆角笔触绘制，绘制时实时读取组件当前 CSS
//! `color`（自动跟随浅/深色主题、悬停、禁用与主按钮反白），在任意 DPI 与精简 Guix/Wayland
//! 环境中均保持锐利、绝不出现缺失图标占位符。

use gtk4::cairo::{Context, LineCap, LineJoin};
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, DrawingArea, Label, Orientation};
use std::f64::consts::PI;

/// 统一的语义矢量图标集。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    Bot,
    Session,
    BigBang,
    Close,
    Clipboard,
    NewChat,
    OpenWindow,
    Send,
    SelectAll,
    Clear,
    Copy,
    AskAgent,
    Summarize,
    Translate,
    Explain,
    Polish,
    Code,
    Image,
    ExtractText,
    File,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Search,
    Check,
    Refresh,
    Plug,
    Sparkle,
    Sliders,
    Settings,
    Folder,
    Companion,
    Badge,
    EyeOff,
    Gauge,
    Quote,
    Palette,
    Info,
    Globe,
    Clock,
    Bell,
    Wrench,
    Download,
    Target,
    Mouse,
    Layers,
    Warning,
    Plus,
    Trash,
    ArrowLeft,
    Store,
    Upload,
    Edit,
    RotateCcw,
}

/// 构造一枚按 `size`（逻辑像素）渲染的矢量图标，自动跟随父控件当前 CSS 文字色。
pub fn widget(icon: Icon, size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.set_can_target(false);
    area.set_draw_func(move |area, cr, width, height| {
        let color = area.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        let side = f64::from(width.min(height)).max(1.0);
        let dx = (f64::from(width) - side) * 0.5;
        let dy = (f64::from(height) - side) * 0.5;
        cr.translate(dx, dy);
        cr.scale(side / 16.0, side / 16.0);
        cr.set_line_width(1.6);
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);
        paint(cr, icon);
    });
    area
}

/// 构造纯图标按钮，完整动作说明放在 tooltip 与无障碍名称中。
pub fn icon_button(icon: Icon, size: i32, tooltip: &str, css_class: &str) -> Button {
    let button = Button::new();
    button.add_css_class(css_class);
    button.set_child(Some(&widget(icon, size)));
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk4::accessible::Property::Label(tooltip)]);
    button
}

/// 构造「图标 + 精简短文字」的无边框胶囊按钮（用于翻译/总结/解释/润色等业务动作）。
pub fn pill_button(icon: Icon, label: &str, css_class: &str) -> Button {
    let content = GtkBox::new(Orientation::Horizontal, 5);
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    content.append(&widget(icon, 13));
    let text = Label::new(Some(label));
    content.append(&text);
    let button = Button::new();
    button.add_css_class(css_class);
    button.set_child(Some(&content));
    button
}

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

fn paint(cr: &Context, icon: Icon) {
    match icon {
        Icon::Bot => {
            rounded_rect(cr, 2.5, 5.0, 11.0, 8.5, 2.4);
            let _ = cr.stroke();
            cr.move_to(8.0, 2.2);
            cr.line_to(8.0, 5.0);
            let _ = cr.stroke();
            cr.arc(6.0, 9.2, 0.9, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(10.0, 9.2, 0.9, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Session => {
            rounded_rect(cr, 2.2, 2.5, 11.6, 8.6, 2.4);
            let _ = cr.stroke();
            cr.move_to(5.2, 11.1);
            cr.line_to(3.6, 13.6);
            cr.line_to(7.8, 11.1);
            let _ = cr.stroke();
        }
        Icon::BigBang => {
            // 清晰分块拆分图标（取代 AI 味星芒）：四枚分离词块表示按词/句拆解
            rounded_rect(cr, 2.2, 2.4, 4.8, 4.6, 1.2);
            let _ = cr.stroke();
            rounded_rect(cr, 9.0, 2.4, 4.8, 4.6, 1.2);
            let _ = cr.stroke();
            rounded_rect(cr, 2.2, 9.0, 4.8, 4.6, 1.2);
            let _ = cr.stroke();
            rounded_rect(cr, 9.0, 9.0, 4.8, 4.6, 1.2);
            let _ = cr.stroke();
        }
        Icon::Close => {
            cr.move_to(4.2, 4.2);
            cr.line_to(11.8, 11.8);
            cr.move_to(11.8, 4.2);
            cr.line_to(4.2, 11.8);
            let _ = cr.stroke();
        }
        Icon::Clipboard => {
            rounded_rect(cr, 5.3, 1.8, 5.4, 2.6, 0.9);
            let _ = cr.stroke();
            cr.move_to(5.2, 3.2);
            cr.line_to(3.8, 3.2);
            cr.curve_to(3.1, 3.2, 2.7, 3.6, 2.7, 4.3);
            cr.line_to(2.7, 13.0);
            cr.curve_to(2.7, 13.7, 3.1, 14.1, 3.8, 14.1);
            cr.line_to(12.2, 14.1);
            cr.curve_to(12.9, 14.1, 13.3, 13.7, 13.3, 13.0);
            cr.line_to(13.3, 4.3);
            cr.curve_to(13.3, 3.6, 12.9, 3.2, 12.2, 3.2);
            cr.line_to(10.8, 3.2);
            let _ = cr.stroke();
        }
        Icon::NewChat => {
            cr.move_to(8.0, 2.7);
            cr.line_to(4.2, 2.7);
            cr.curve_to(3.2, 2.7, 2.5, 3.4, 2.5, 4.4);
            cr.line_to(2.5, 11.8);
            cr.curve_to(2.5, 12.8, 3.2, 13.5, 4.2, 13.5);
            cr.line_to(11.6, 13.5);
            cr.curve_to(12.6, 13.5, 13.3, 12.8, 13.3, 11.8);
            cr.line_to(13.3, 8.0);
            let _ = cr.stroke();
            cr.move_to(11.8, 2.2);
            cr.line_to(11.8, 6.2);
            cr.move_to(9.8, 4.2);
            cr.line_to(13.8, 4.2);
            let _ = cr.stroke();
        }
        Icon::OpenWindow => {
            cr.move_to(8.0, 2.7);
            cr.line_to(4.2, 2.7);
            cr.curve_to(3.2, 2.7, 2.5, 3.4, 2.5, 4.4);
            cr.line_to(2.5, 11.8);
            cr.curve_to(2.5, 12.8, 3.2, 13.5, 4.2, 13.5);
            cr.line_to(11.6, 13.5);
            cr.curve_to(12.6, 13.5, 13.3, 12.8, 13.3, 11.8);
            cr.line_to(13.3, 8.0);
            let _ = cr.stroke();
            cr.move_to(10.0, 2.6);
            cr.line_to(13.4, 2.6);
            cr.line_to(13.4, 6.0);
            let _ = cr.stroke();
            cr.move_to(7.5, 8.5);
            cr.line_to(13.2, 2.8);
            let _ = cr.stroke();
        }
        Icon::Send => {
            cr.set_line_width(1.9);
            cr.move_to(8.0, 12.6);
            cr.line_to(8.0, 3.4);
            let _ = cr.stroke();
            cr.move_to(4.3, 7.0);
            cr.line_to(8.0, 3.3);
            cr.line_to(11.7, 7.0);
            let _ = cr.stroke();
        }
        Icon::SelectAll => {
            cr.move_to(2.5, 8.6);
            cr.line_to(5.4, 11.5);
            cr.line_to(11.2, 4.6);
            let _ = cr.stroke();
            cr.move_to(7.8, 11.5);
            cr.line_to(13.6, 4.6);
            let _ = cr.stroke();
        }
        Icon::Clear => {
            cr.arc(8.0, 8.0, 5.5, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(4.4, 4.4);
            cr.line_to(11.6, 11.6);
            let _ = cr.stroke();
        }
        Icon::Copy => {
            rounded_rect(cr, 5.5, 5.5, 8.0, 8.2, 1.6);
            let _ = cr.stroke();
            cr.move_to(5.5, 10.6);
            cr.line_to(3.8, 10.6);
            cr.curve_to(3.0, 10.6, 2.5, 10.1, 2.5, 9.3);
            cr.line_to(2.5, 3.8);
            cr.curve_to(2.5, 3.0, 3.0, 2.5, 3.8, 2.5);
            cr.line_to(9.3, 2.5);
            cr.curve_to(10.1, 2.5, 10.6, 3.0, 10.6, 3.8);
            cr.line_to(10.6, 5.5);
            let _ = cr.stroke();
        }
        Icon::AskAgent => {
            rounded_rect(cr, 2.2, 2.6, 11.6, 8.6, 2.4);
            let _ = cr.stroke();
            cr.move_to(5.2, 11.2);
            cr.line_to(3.6, 13.7);
            cr.line_to(7.8, 11.2);
            let _ = cr.stroke();
            cr.move_to(5.6, 6.9);
            cr.line_to(10.4, 6.9);
            cr.move_to(8.5, 5.0);
            cr.line_to(10.5, 6.9);
            cr.line_to(8.5, 8.8);
            let _ = cr.stroke();
        }
        Icon::Summarize => {
            cr.move_to(2.6, 4.2);
            cr.line_to(13.4, 4.2);
            cr.move_to(2.6, 8.0);
            cr.line_to(12.2, 8.0);
            cr.move_to(2.6, 11.8);
            cr.line_to(8.6, 11.8);
            let _ = cr.stroke();
        }
        Icon::Translate => {
            cr.arc(8.0, 8.0, 5.6, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(2.6, 8.0);
            cr.line_to(13.4, 8.0);
            let _ = cr.stroke();
            cr.save().ok();
            cr.translate(8.0, 8.0);
            cr.scale(0.5, 1.0);
            cr.arc(0.0, 0.0, 5.6, 0.0, 2.0 * PI);
            cr.restore().ok();
            let _ = cr.stroke();
        }
        Icon::Explain => {
            cr.arc(8.0, 6.6, 3.9, 0.78 * PI, 2.22 * PI);
            cr.line_to(9.8, 11.2);
            cr.line_to(6.2, 11.2);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(6.4, 13.4);
            cr.line_to(9.6, 13.4);
            let _ = cr.stroke();
        }
        Icon::Polish => {
            cr.move_to(3.0, 13.0);
            cr.line_to(10.8, 5.2);
            let _ = cr.stroke();
            cr.move_to(11.8, 2.2);
            cr.line_to(11.8, 5.2);
            cr.move_to(10.3, 3.7);
            cr.line_to(13.3, 3.7);
            cr.move_to(5.0, 3.4);
            cr.line_to(5.0, 5.4);
            cr.move_to(4.0, 4.4);
            cr.line_to(6.0, 4.4);
            let _ = cr.stroke();
        }
        Icon::Code => {
            cr.move_to(5.6, 4.6);
            cr.line_to(2.4, 8.0);
            cr.line_to(5.6, 11.4);
            cr.move_to(10.4, 4.6);
            cr.line_to(13.6, 8.0);
            cr.line_to(10.4, 11.4);
            let _ = cr.stroke();
        }
        Icon::Image => {
            rounded_rect(cr, 2.2, 2.8, 11.6, 10.4, 2.0);
            let _ = cr.stroke();
            cr.arc(5.6, 6.0, 1.0, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.move_to(2.8, 11.4);
            cr.line_to(6.6, 8.0);
            cr.line_to(9.4, 10.5);
            cr.line_to(11.2, 9.0);
            cr.line_to(13.4, 11.2);
            let _ = cr.stroke();
        }
        Icon::ExtractText => {
            cr.move_to(2.4, 5.2);
            cr.line_to(2.4, 3.2);
            cr.line_to(5.2, 3.2);
            cr.move_to(10.8, 3.2);
            cr.line_to(13.6, 3.2);
            cr.line_to(13.6, 5.2);
            cr.move_to(2.4, 10.8);
            cr.line_to(2.4, 12.8);
            cr.line_to(5.2, 12.8);
            cr.move_to(10.8, 12.8);
            cr.line_to(13.6, 12.8);
            cr.line_to(13.6, 10.8);
            cr.move_to(5.2, 6.8);
            cr.line_to(10.8, 6.8);
            cr.move_to(5.2, 9.6);
            cr.line_to(9.2, 9.6);
            let _ = cr.stroke();
        }
        Icon::File => {
            cr.move_to(4.2, 2.4);
            cr.line_to(9.4, 2.4);
            cr.line_to(12.2, 5.2);
            cr.line_to(12.2, 12.8);
            cr.curve_to(12.2, 13.4, 11.8, 13.7, 11.2, 13.7);
            cr.line_to(4.8, 13.7);
            cr.curve_to(4.2, 13.7, 3.8, 13.4, 3.8, 12.8);
            cr.line_to(3.8, 3.4);
            cr.curve_to(3.8, 2.8, 4.0, 2.4, 4.2, 2.4);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(9.2, 2.6);
            cr.line_to(9.2, 5.4);
            cr.line_to(12.0, 5.4);
            let _ = cr.stroke();
        }
        Icon::ChevronLeft | Icon::ChevronRight => {
            let (start, tip) = if icon == Icon::ChevronLeft {
                (10.0, 5.6)
            } else {
                (6.0, 10.4)
            };
            cr.move_to(start, 3.8);
            cr.line_to(tip, 8.0);
            cr.line_to(start, 12.2);
            let _ = cr.stroke();
        }
        Icon::ChevronUp => {
            cr.move_to(3.8, 10.0);
            cr.line_to(8.0, 5.6);
            cr.line_to(12.2, 10.0);
            let _ = cr.stroke();
        }
        Icon::ChevronDown => {
            cr.move_to(3.8, 6.0);
            cr.line_to(8.0, 10.4);
            cr.line_to(12.2, 6.0);
            let _ = cr.stroke();
        }
        Icon::Search => {
            cr.arc(7.1, 7.1, 4.3, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(10.4, 10.4);
            cr.line_to(13.4, 13.4);
            let _ = cr.stroke();
        }
        Icon::Check => {
            cr.move_to(3.2, 8.3);
            cr.line_to(6.5, 11.6);
            cr.line_to(13.0, 4.6);
            let _ = cr.stroke();
        }
        Icon::Refresh => {
            cr.arc(8.0, 8.0, 5.0, 0.25 * PI, 1.78 * PI);
            let _ = cr.stroke();
            cr.move_to(10.8, 2.6);
            cr.line_to(13.2, 4.2);
            cr.line_to(11.4, 6.4);
            let _ = cr.stroke();
        }
        Icon::Plug => {
            cr.move_to(5.8, 2.2);
            cr.line_to(5.8, 5.4);
            cr.move_to(10.2, 2.2);
            cr.line_to(10.2, 5.4);
            let _ = cr.stroke();
            cr.move_to(3.8, 5.4);
            cr.line_to(12.2, 5.4);
            cr.line_to(12.2, 7.6);
            cr.curve_to(12.2, 9.7, 10.3, 11.0, 8.0, 11.0);
            cr.curve_to(5.7, 11.0, 3.8, 9.7, 3.8, 7.6);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(8.0, 11.0);
            cr.line_to(8.0, 13.8);
            let _ = cr.stroke();
        }
        Icon::Sparkle => {
            cr.move_to(8.0, 2.0);
            cr.curve_to(8.4, 6.0, 10.0, 7.6, 14.0, 8.0);
            cr.curve_to(10.0, 8.4, 8.4, 10.0, 8.0, 14.0);
            cr.curve_to(7.6, 10.0, 6.0, 8.4, 2.0, 8.0);
            cr.curve_to(6.0, 7.6, 7.6, 6.0, 8.0, 2.0);
            cr.close_path();
            let _ = cr.stroke();
        }
        Icon::Sliders => {
            cr.move_to(2.4, 4.6);
            cr.line_to(13.6, 4.6);
            cr.move_to(2.4, 11.4);
            cr.line_to(13.6, 11.4);
            let _ = cr.stroke();
            cr.arc(6.0, 4.6, 1.7, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(10.2, 11.4, 1.7, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Settings => {
            cr.arc(8.0, 8.0, 2.1, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.arc(8.0, 8.0, 4.4, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            for step in 0..8 {
                let angle = f64::from(step) * (PI / 4.0);
                let (sin, cos) = angle.sin_cos();
                cr.move_to(8.0 + 4.4 * cos, 8.0 + 4.4 * sin);
                cr.line_to(8.0 + 6.3 * cos, 8.0 + 6.3 * sin);
            }
            let _ = cr.stroke();
        }
        Icon::Folder => {
            cr.move_to(2.4, 4.2);
            cr.line_to(6.2, 4.2);
            cr.line_to(7.6, 5.8);
            cr.line_to(13.6, 5.8);
            cr.line_to(13.6, 12.2);
            cr.curve_to(13.6, 12.8, 13.2, 13.2, 12.6, 13.2);
            cr.line_to(3.4, 13.2);
            cr.curve_to(2.8, 13.2, 2.4, 12.8, 2.4, 12.2);
            cr.close_path();
            let _ = cr.stroke();
        }
        Icon::Companion => {
            // 圆角机器人面孔 + 天线，呼应 BOT Glance 应用图标。
            rounded_rect(cr, 2.6, 5.2, 10.8, 8.2, 2.8);
            let _ = cr.stroke();
            cr.move_to(8.0, 5.2);
            cr.line_to(8.0, 2.6);
            let _ = cr.stroke();
            cr.arc(8.0, 2.2, 0.8, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(5.9, 8.8, 0.8, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(10.1, 8.8, 0.8, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.move_to(6.6, 11.1);
            cr.curve_to(7.2, 11.7, 8.8, 11.7, 9.4, 11.1);
            let _ = cr.stroke();
        }
        Icon::Badge => {
            cr.arc(8.0, 8.0, 5.6, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.arc(8.0, 8.0, 2.1, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::EyeOff => {
            cr.move_to(2.2, 8.0);
            cr.curve_to(4.6, 4.4, 11.4, 4.4, 13.8, 8.0);
            cr.curve_to(11.4, 11.6, 4.6, 11.6, 2.2, 8.0);
            cr.close_path();
            let _ = cr.stroke();
            cr.arc(8.0, 8.0, 2.0, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(3.2, 3.2);
            cr.line_to(12.8, 12.8);
            let _ = cr.stroke();
        }
        Icon::Gauge => {
            // 半圆仪表弧 + 指针 + 中心圆点。
            cr.arc(8.0, 10.6, 5.8, PI, 2.0 * PI);
            let _ = cr.stroke();
            for step in 0..5 {
                let angle = PI + f64::from(step) * PI / 4.0;
                let (sin, cos) = angle.sin_cos();
                cr.move_to(8.0 + 4.4 * cos, 10.6 + 4.4 * sin);
                cr.line_to(8.0 + 5.4 * cos, 10.6 + 5.4 * sin);
            }
            let _ = cr.stroke();
            cr.move_to(8.0, 10.6);
            cr.line_to(10.7, 6.8);
            let _ = cr.stroke();
            cr.arc(8.0, 10.6, 1.1, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Quote => {
            // 对话气泡 + 小尾巴，与桌宠气泡尖角呼应。
            rounded_rect(cr, 2.4, 3.2, 11.2, 8.2, 2.6);
            let _ = cr.stroke();
            cr.move_to(5.6, 11.2);
            cr.line_to(4.8, 13.6);
            cr.line_to(7.8, 11.4);
            let _ = cr.stroke();
            cr.move_to(5.2, 6.4);
            cr.line_to(10.8, 6.4);
            cr.move_to(5.2, 8.5);
            cr.line_to(9.0, 8.5);
            let _ = cr.stroke();
        }
        Icon::Palette => {
            // 圆角调色盘 + 三个取色孔。
            cr.move_to(8.0, 2.6);
            cr.curve_to(12.2, 2.6, 14.0, 5.4, 14.0, 8.2);
            cr.curve_to(14.0, 10.7, 12.1, 12.0, 10.4, 12.0);
            cr.curve_to(9.2, 12.0, 8.6, 12.6, 8.9, 13.4);
            cr.curve_to(7.2, 13.9, 3.8, 12.8, 2.7, 9.6);
            cr.curve_to(1.8, 6.6, 3.8, 2.6, 8.0, 2.6);
            cr.close_path();
            let _ = cr.stroke();
            for (x, y) in [(5.3, 6.0), (8.0, 4.7), (10.6, 6.3)] {
                cr.arc(x, y, 0.9, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
        }
        Icon::Info => {
            cr.arc(8.0, 8.0, 5.8, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(8.0, 7.4);
            cr.line_to(8.0, 11.0);
            let _ = cr.stroke();
            cr.arc(8.0, 5.1, 0.85, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Globe => {
            cr.arc(8.0, 8.0, 5.8, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            let _ = cr.save();
            cr.scale(0.48, 1.0);
            cr.arc(8.0 / 0.48, 8.0, 5.8, 0.0, 2.0 * PI);
            let _ = cr.restore();
            let _ = cr.stroke();
            cr.move_to(2.4, 8.0);
            cr.line_to(13.6, 8.0);
            let _ = cr.stroke();
        }
        Icon::Clock => {
            cr.arc(8.0, 8.0, 5.8, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(8.0, 4.7);
            cr.line_to(8.0, 8.2);
            cr.line_to(10.6, 9.8);
            let _ = cr.stroke();
        }
        Icon::Bell => {
            cr.move_to(3.7, 11.2);
            cr.curve_to(4.6, 9.8, 4.4, 8.2, 4.5, 6.8);
            cr.curve_to(4.6, 4.8, 6.1, 3.4, 8.0, 3.4);
            cr.curve_to(9.9, 3.4, 11.4, 4.8, 11.5, 6.8);
            cr.curve_to(11.6, 8.2, 11.4, 9.8, 12.3, 11.2);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(6.6, 12.8);
            cr.curve_to(7.2, 13.6, 8.8, 13.6, 9.4, 12.8);
            let _ = cr.stroke();
            cr.move_to(8.0, 1.9);
            cr.line_to(8.0, 3.4);
            let _ = cr.stroke();
        }
        Icon::Wrench => {
            cr.move_to(3.0, 13.0);
            cr.line_to(9.2, 6.8);
            let _ = cr.stroke();
            cr.arc(10.6, 5.4, 2.9, PI * 0.15, PI * 1.35);
            let _ = cr.stroke();
            cr.arc(8.5, 3.3, 1.6, 0.0, 2.0 * PI);
            let _ = cr.stroke();
        }
        Icon::Download => {
            cr.move_to(8.0, 2.6);
            cr.line_to(8.0, 10.0);
            cr.move_to(4.9, 7.1);
            cr.line_to(8.0, 10.2);
            cr.line_to(11.1, 7.1);
            cr.move_to(3.0, 12.9);
            cr.line_to(13.0, 12.9);
            let _ = cr.stroke();
        }
        Icon::Target => {
            cr.arc(8.0, 8.0, 5.8, 0.0, 2.0 * PI);
            cr.arc(8.0, 8.0, 2.9, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.arc(8.0, 8.0, 1.1, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Mouse => {
            rounded_rect(cr, 4.3, 2.3, 7.4, 11.4, 3.4);
            let _ = cr.stroke();
            cr.move_to(8.0, 2.7);
            cr.line_to(8.0, 6.6);
            let _ = cr.stroke();
        }
        Icon::Layers => {
            cr.move_to(8.0, 2.8);
            cr.line_to(13.8, 6.0);
            cr.line_to(8.0, 9.2);
            cr.line_to(2.2, 6.0);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(2.5, 8.9);
            cr.line_to(8.0, 12.0);
            cr.line_to(13.5, 8.9);
            cr.move_to(2.5, 11.4);
            cr.line_to(8.0, 14.5);
            cr.line_to(13.5, 11.4);
            let _ = cr.stroke();
        }
        Icon::Warning => {
            cr.move_to(8.0, 2.4);
            cr.line_to(14.1, 13.2);
            cr.line_to(1.9, 13.2);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(8.0, 6.2);
            cr.line_to(8.0, 9.8);
            let _ = cr.stroke();
            cr.arc(8.0, 11.4, 0.75, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Icon::Plus => {
            cr.move_to(8.0, 3.0);
            cr.line_to(8.0, 13.0);
            cr.move_to(3.0, 8.0);
            cr.line_to(13.0, 8.0);
            let _ = cr.stroke();
        }
        Icon::Trash => {
            cr.move_to(3.0, 4.4);
            cr.line_to(13.0, 4.4);
            cr.move_to(6.0, 4.4);
            cr.line_to(6.4, 2.6);
            cr.line_to(9.6, 2.6);
            cr.line_to(10.0, 4.4);
            let _ = cr.stroke();
            cr.move_to(4.2, 4.4);
            cr.line_to(4.8, 12.6);
            cr.curve_to(4.9, 13.2, 5.3, 13.6, 6.0, 13.6);
            cr.line_to(10.0, 13.6);
            cr.curve_to(10.7, 13.6, 11.1, 13.2, 11.2, 12.6);
            cr.line_to(11.8, 4.4);
            let _ = cr.stroke();
            cr.move_to(6.8, 7.0);
            cr.line_to(6.8, 11.2);
            cr.move_to(9.2, 7.0);
            cr.line_to(9.2, 11.2);
            let _ = cr.stroke();
        }
        Icon::ArrowLeft => {
            cr.move_to(12.8, 8.0);
            cr.line_to(3.4, 8.0);
            cr.move_to(7.2, 4.2);
            cr.line_to(3.4, 8.0);
            cr.line_to(7.2, 11.8);
            let _ = cr.stroke();
        }
        Icon::Store => {
            cr.move_to(2.6, 6.0);
            cr.line_to(3.8, 2.8);
            cr.line_to(12.2, 2.8);
            cr.line_to(13.4, 6.0);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(3.4, 6.0);
            cr.line_to(3.4, 12.6);
            cr.curve_to(3.4, 13.1, 3.8, 13.4, 4.3, 13.4);
            cr.line_to(11.7, 13.4);
            cr.curve_to(12.2, 13.4, 12.6, 13.1, 12.6, 12.6);
            cr.line_to(12.6, 6.0);
            let _ = cr.stroke();
            cr.move_to(6.6, 13.4);
            cr.line_to(6.6, 9.4);
            cr.line_to(9.4, 9.4);
            cr.line_to(9.4, 13.4);
            let _ = cr.stroke();
        }
        Icon::Upload => {
            cr.move_to(8.0, 10.2);
            cr.line_to(8.0, 2.8);
            cr.move_to(4.9, 5.8);
            cr.line_to(8.0, 2.6);
            cr.line_to(11.1, 5.8);
            cr.move_to(3.0, 12.9);
            cr.line_to(13.0, 12.9);
            let _ = cr.stroke();
        }
        Icon::Edit => {
            cr.move_to(10.8, 2.6);
            cr.line_to(13.4, 5.2);
            cr.line_to(5.8, 12.8);
            cr.line_to(2.8, 13.2);
            cr.line_to(3.2, 10.2);
            cr.close_path();
            let _ = cr.stroke();
        }
        Icon::RotateCcw => {
            cr.arc(8.0, 8.0, 5.0, -0.75 * PI, 0.85 * PI);
            let _ = cr.stroke();
            cr.move_to(3.0, 3.2);
            cr.line_to(3.2, 6.2);
            cr.line_to(6.2, 5.8);
            let _ = cr.stroke();
        }
    }
}

//! 多显示器弹窗定位辅助：复用 `bot_glance_shared::pet::geometry::displays` 纯函数。

use bot_glance_shared::pet::geometry::{displays as gd, Rect};
use gtk4::gdk;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, LayerShell};

#[derive(Clone)]
pub struct MonitorInfo {
    pub monitor: gdk::Monitor,
    pub geometry: (i32, i32, i32, i32),
}

impl MonitorInfo {
    fn area(&self) -> Rect {
        Rect {
            x: f64::from(self.geometry.0),
            y: f64::from(self.geometry.1),
            width: f64::from(self.geometry.2),
            height: f64::from(self.geometry.3),
        }
    }
}

/// 安全检测 Wayland Layer-Shell 是否可用：先验证当前 GDK Display 确实为 Wayland，
/// 避免 `gtk4-layer-shell` 在 X11/Xvfb 环境下打印 `GDK_IS_WAYLAND_DISPLAY` CRITICAL 断言。
pub fn layer_shell_supported() -> bool {
    gdk::Display::default().is_some_and(|d| d.backend().is_wayland())
        && gtk4_layer_shell::is_supported()
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let Some(display) = gdk::Display::default() else {
        return Vec::new();
    };
    let list = display.monitors();
    let mut out = Vec::new();
    for i in 0..list.n_items() {
        let Some(monitor) = list.item(i).and_downcast::<gdk::Monitor>() else {
            continue;
        };
        let g = monitor.geometry();
        out.push(MonitorInfo {
            monitor,
            geometry: (g.x(), g.y(), g.width(), g.height()),
        });
    }
    out
}

pub fn popup_target_global(
    anchor: (i32, i32, i32, i32),
    item: (i32, i32),
    style: gd::PopupStyle,
    gap: i32,
) -> (i32, i32) {
    let infos = enumerate_monitors();
    let areas: Vec<Rect> = infos.iter().map(MonitorInfo::area).collect();
    let cx = f64::from(anchor.0 + anchor.2 / 2);
    let cy = f64::from(anchor.1 + anchor.3 / 2);
    if let Some(idx) = gd::monitor_index_for_point(&areas, cx, cy) {
        return gd::place_popup_in_area(anchor, areas[idx], item, style, gap);
    }
    gd::place_popup_in_area(
        anchor,
        Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(anchor.0.max(0) + item.0 * 4 + 1920),
            height: f64::from(anchor.1.max(0) + item.1 * 4 + 1080),
        },
        item,
        style,
        gap,
    )
}

pub fn place_window_at_global(window: &gtk4::Window, global: (i32, i32)) {
    if !window.is_layer_window() {
        return;
    }
    let infos = enumerate_monitors();
    let areas: Vec<Rect> = infos.iter().map(MonitorInfo::area).collect();
    let index = gd::monitor_index_for_point(&areas, f64::from(global.0), f64::from(global.1));
    if let Some(info) = index.and_then(|i| infos.get(i)) {
        window.set_monitor(Some(&info.monitor));
        window.set_margin(Edge::Left, global.0 - info.geometry.0);
        window.set_margin(Edge::Top, global.1 - info.geometry.1);
    } else {
        window.set_margin(Edge::Left, global.0);
        window.set_margin(Edge::Top, global.1);
    }
}

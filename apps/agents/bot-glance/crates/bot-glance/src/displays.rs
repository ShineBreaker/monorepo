//! 多显示器运行时：枚举 GDK 显示器、生成稳定标识、追踪热插拔/几何变化，并统一 layer-shell monitor 绑定与弹窗目标屏解析。
//!
//! 纯几何计算复用 [`crate::pet::geometry::displays`]；本模块只做 GDK/layer-shell 适配。
//! Wayland 的 GDK4 不暴露 `Monitor::workarea`，显示器区域统一取逻辑几何 `geometry()`。

use crate::pet::geometry::displays as gd;
use crate::pet::geometry::Rect;
use gtk4::gdk;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// 显示器快照（逻辑坐标；`geometry` 为 `(x, y, width, height)`）。
#[derive(Clone)]
pub(crate) struct MonitorInfo {
    pub key: String,
    pub monitor: gdk::Monitor,
    pub geometry: (i32, i32, i32, i32),
    pub scale_factor: i32,
}

impl MonitorInfo {
    pub(crate) fn area(&self) -> Rect {
        Rect {
            x: f64::from(self.geometry.0),
            y: f64::from(self.geometry.1),
            width: f64::from(self.geometry.2),
            height: f64::from(self.geometry.3),
        }
    }

    pub(crate) fn area_entry(&self) -> gd::MonitorArea {
        gd::MonitorArea {
            key: self.key.clone(),
            area: self.area(),
        }
    }
}

pub(crate) fn monitor_entries(infos: &[MonitorInfo]) -> Vec<gd::MonitorArea> {
    infos.iter().map(MonitorInfo::area_entry).collect()
}

pub(crate) fn monitor_areas(infos: &[MonitorInfo]) -> Vec<Rect> {
    infos.iter().map(MonitorInfo::area).collect()
}

/// 枚举当前显示器；顺序与 `gdk::Display::monitors()` 一致，首项与既有主输出语义一致。
pub(crate) fn enumerate_monitors() -> Vec<MonitorInfo> {
    let Some(display) = gdk::Display::default() else {
        return Vec::new();
    };
    enumerate_monitors_of(&display)
}

fn enumerate_monitors_of(display: &gdk::Display) -> Vec<MonitorInfo> {
    let list = display.monitors();
    let mut raw = Vec::new();
    for i in 0..list.n_items() {
        let Some(monitor) = list.item(i).and_downcast::<gdk::Monitor>() else {
            continue;
        };
        let g = monitor.geometry();
        raw.push((monitor, g));
    }
    let connectors: Vec<Option<String>> = raw
        .iter()
        .map(|(m, _)| m.connector().map(|s| s.to_string()))
        .collect();
    let models: Vec<Option<String>> = raw
        .iter()
        .map(|(m, _)| m.model().map(|s| s.to_string()))
        .collect();
    let origins: Vec<(i32, i32)> = raw.iter().map(|(_, g)| (g.x(), g.y())).collect();
    let keys = gd::monitor_keys(&connectors, &models, &origins);
    raw.into_iter()
        .zip(keys)
        .map(|((monitor, g), key)| {
            let scale_factor = monitor.scale_factor().max(1);
            MonitorInfo {
                key,
                monitor,
                geometry: (g.x(), g.y(), g.width(), g.height()),
                scale_factor,
            }
        })
        .collect()
}

/// 两个 `gdk::Monitor` 是否代表同一物理输出（同 glib 实例，或同非空 connector）。
pub(crate) fn same_monitor(a: &gdk::Monitor, b: &gdk::Monitor) -> bool {
    a == b
        || matches!(
            (a.connector(), b.connector()),
            (Some(ca), Some(cb)) if ca == cb
        )
}

/// 窗口当前绑定的 monitor（优先 layer-shell 请求值，退回合成器实际 surface 所在 monitor）。
pub(crate) fn bound_monitor(window: &gtk4::Window) -> Option<gdk::Monitor> {
    window.monitor().or_else(|| {
        let surface = window.surface()?;
        gdk::Display::default()?.monitor_at_surface(&surface)
    })
}

/// 仅在目标 monitor 变化时调用 `set_monitor`（避免每帧或无意义重映射 layer surface）。
/// 返回是否发起了切换。
pub(crate) fn bind_window_monitor(
    window: &gtk4::Window,
    monitor: Option<&gdk::Monitor>,
) -> bool {
    if !window.is_layer_window() {
        return false;
    }
    match (window.monitor(), monitor) {
        (Some(current), Some(target)) if same_monitor(&current, target) => false,
        (None, None) => false,
        _ => {
            window.set_monitor(monitor);
            true
        }
    }
}

/// 纯函数：按锚点中心解析目标显示器并计算全局弹窗左上角。
pub(crate) fn popup_target_in_areas(
    areas: &[Rect],
    anchor: (i32, i32, i32, i32),
    item: (i32, i32),
    style: gd::PopupStyle,
    gap: i32,
) -> Option<(i32, i32)> {
    let cx = f64::from(anchor.0 + anchor.2 / 2);
    let cy = f64::from(anchor.1 + anchor.3 / 2);
    let index = gd::monitor_index_for_point(areas, cx, cy)?;
    Some(gd::place_popup_in_area(anchor, areas[index], item, style, gap))
}

pub(crate) fn popup_target_global(
    anchor: (i32, i32, i32, i32),
    item: (i32, i32),
    style: gd::PopupStyle,
    gap: i32,
) -> (i32, i32) {
    let infos = enumerate_monitors();
    let areas = monitor_areas(&infos);
    if let Some(global) = popup_target_in_areas(&areas, anchor, item, style, gap) {
        return global;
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

/// 把独立弹窗（Toast / Prompt / BigBang）放到全局坐标：绑定所在显示器并把 margin 换算成该显示器局部值。
pub(crate) fn place_window_at_global(window: &gtk4::Window, global: (i32, i32)) {
    if !window.is_layer_window() {
        window.set_margin(Edge::Left, global.0);
        window.set_margin(Edge::Top, global.1);
        return;
    }
    let infos = enumerate_monitors();
    let areas = monitor_areas(&infos);
    let index = gd::monitor_index_for_point(&areas, f64::from(global.0), f64::from(global.1));
    if let Some(info) = index.and_then(|i| infos.get(i)) {
        bind_window_monitor(window, Some(&info.monitor));
        window.set_margin(Edge::Left, global.0 - info.geometry.0);
        window.set_margin(Edge::Top, global.1 - info.geometry.1);
    } else {
        window.set_margin(Edge::Left, global.0);
        window.set_margin(Edge::Top, global.1);
    }
}

/// 监听 GDK monitor 列表变化及每块 monitor 的 geometry/scale-factor 变化（合并同一事件循环节拍内的连发）。
pub(crate) struct MonitorTracker {
    display: gdk::Display,
    monitors: RefCell<Vec<MonitorInfo>>,
    listeners: RefCell<Vec<Box<dyn Fn(&[MonitorInfo])>>>,
    model_signal: RefCell<Option<glib::SignalHandlerId>>,
    monitor_signals: RefCell<Vec<(gdk::Monitor, Vec<glib::SignalHandlerId>)>>,
    pending: Cell<bool>,
}

impl MonitorTracker {
    pub(crate) fn new() -> Option<Rc<Self>> {
        let display = gdk::Display::default()?;
        let tracker = Rc::new(Self {
            display,
            monitors: RefCell::new(Vec::new()),
            listeners: RefCell::new(Vec::new()),
            model_signal: RefCell::new(None),
            monitor_signals: RefCell::new(Vec::new()),
            pending: Cell::new(false),
        });
        let initial = enumerate_monitors_of(&tracker.display);
        *tracker.monitors.borrow_mut() = initial;
        tracker.reconnect_monitor_signals();

        let weak = Rc::downgrade(&tracker);
        let model = tracker.display.monitors();
        let id = model.connect_items_changed(move |_, _, _, _| {
            if let Some(tracker) = weak.upgrade() {
                tracker.schedule_refresh();
            }
        });
        *tracker.model_signal.borrow_mut() = Some(id);
        Some(tracker)
    }

    pub(crate) fn current(&self) -> Vec<MonitorInfo> {
        self.monitors.borrow().clone()
    }

    pub(crate) fn on_changed(&self, listener: impl Fn(&[MonitorInfo]) + 'static) {
        self.listeners.borrow_mut().push(Box::new(listener));
    }

    fn schedule_refresh(self: &Rc<Self>) {
        if self.pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(tracker) = weak.upgrade() {
                tracker.refresh_now();
            }
        });
    }

    fn refresh_now(self: &Rc<Self>) {
        self.pending.set(false);
        let next = enumerate_monitors_of(&self.display);
        *self.monitors.borrow_mut() = next.clone();
        self.reconnect_monitor_signals();
        for listener in self.listeners.borrow().iter() {
            listener(&next);
        }
    }

    fn reconnect_monitor_signals(self: &Rc<Self>) {
        self.disconnect_monitor_signals();
        let mut all = Vec::new();
        for info in self.monitors.borrow().iter() {
            let monitor = &info.monitor;
            let mut ids = Vec::new();
            for prop in ["geometry", "scale-factor", "connector"] {
                let weak = Rc::downgrade(self);
                ids.push(monitor.connect_notify_local(Some(prop), move |_, _| {
                    if let Some(tracker) = weak.upgrade() {
                        tracker.schedule_refresh();
                    }
                }));
            }
            all.push((monitor.clone(), ids));
        }
        *self.monitor_signals.borrow_mut() = all;
    }

    fn disconnect_monitor_signals(&self) {
        for (monitor, ids) in self.monitor_signals.borrow_mut().drain(..) {
            for id in ids {
                monitor.disconnect(id);
            }
        }
    }
}

impl Drop for MonitorTracker {
    fn drop(&mut self) {
        self.disconnect_monitor_signals();
        if let Some(id) = self.model_signal.borrow_mut().take() {
            self.display.monitors().disconnect(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_target_resolves_anchor_monitor_and_global_position() {
        let areas = vec![
            Rect { x: -1920.0, y: 0.0, width: 1920.0, height: 1080.0 },
            Rect { x: 0.0, y: 0.0, width: 2560.0, height: 1440.0 },
        ];
        // 左侧负坐标屏上的锚点：弹窗落在左屏全局范围内。
        let left = popup_target_in_areas(
            &areas,
            (-1500, 700, 100, 200),
            (280, 60),
            gd::PopupStyle::AboveFirst,
            36,
        )
        .unwrap();
        assert!(left.0 >= -1920 && left.0 + 280 <= 0);
        assert!(left.1 >= 0 && left.1 + 60 <= 700);

        // 右侧屏局部逻辑 2560×1440：钳制在该屏全局范围内（左上原点为 0）。
        let right = popup_target_in_areas(
            &areas,
            (2400, 10, 100, 80),
            (500, 380),
            gd::PopupStyle::BelowFirst,
            8,
        )
        .unwrap();
        assert!(right.0 >= 0 && right.0 + 500 <= 2560);

        // 空洞中的锚点：取最近显示器；空列表 None。
        let hole_anchor = (-20, 50, 20, 20);
        assert!(popup_target_in_areas(
            &areas,
            hole_anchor,
            (280, 60),
            gd::PopupStyle::BelowFirst,
            8
        )
        .is_some());
        assert!(
            popup_target_in_areas(&[], hole_anchor, (280, 60), gd::PopupStyle::BelowFirst, 8)
                .is_none()
        );
    }
}

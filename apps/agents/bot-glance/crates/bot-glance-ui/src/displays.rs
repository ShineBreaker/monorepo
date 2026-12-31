//! GTK 浮窗共用定位器。守护进程负责给出桌宠所在的逻辑输出，GTK 负责测量窗口。
use bot_glance_shared::config::{CompanionMode, Config};
use bot_glance_shared::ipc::{AnchorRect, PopupAnchor};
use bot_glance_shared::pet::geometry::{displays as gd, Rect};
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// 预留模糊半径和向下的偏移。透明留白不属于输入区，也不计入角色到卡片的间距。
const PAD: i32 = 16;

/// 传入卡片的可见尺寸，四周阴影不应挤占输入或菜单内容。
pub const fn window_size(width: i32, height: i32) -> (i32, i32) {
    (width + 2 * PAD, height + 2 * PAD)
}

pub fn style_card(card: &gtk4::Box) {
    card.add_css_class("bg-popup-card");
    card.set_margin_top(PAD);
    card.set_margin_bottom(PAD);
    card.set_margin_start(PAD);
    card.set_margin_end(PAD);
}

/// 仅用于不连接守护进程的独立窗口预览。
pub fn preview_anchor() -> AnchorRect {
    find_monitor(None, (0, 0, 1, 1))
        .map(|m| {
            let g = m.geometry();
            (g.x() + g.width() / 2, g.y() + g.height() / 2, 1, 1)
        })
        .unwrap_or_default()
}

pub fn layer_shell_supported() -> bool {
    gdk::Display::default().is_some_and(|d| d.backend().is_wayland())
        && gtk4_layer_shell::is_supported()
}

/// 浮层与桌宠/徽章共用同一层：桌宠模式跟随 `pet.layer`，徽章模式跟随 `widget.layer`。
fn popup_layer(config: &Config) -> Layer {
    let value = match config.pet.resolved_mode() {
        CompanionMode::Badge => &config.widget.layer,
        _ => &config.pet.layer,
    };
    match value.trim() {
        "top" => Layer::Top,
        "overlay" => Layer::Overlay,
        _ => Layer::Overlay,
    }
}

fn configured_popup_layer() -> Layer {
    let Some(path) = bot_glance_shared::config::config_path().ok() else {
        return Layer::Overlay;
    };
    let config = match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Config::default(),
        Ok(meta) if meta.is_file() => {
            Config::load_existing_from_path_with_env(&path, |key| std::env::var(key).ok())
                .unwrap_or_default()
        }
        _ => return Layer::Overlay,
    };
    popup_layer(&config)
}

fn find_monitor(target: Option<&PopupAnchor>, anchor: AnchorRect) -> Option<gdk::Monitor> {
    let monitors = gdk::Display::default()?.monitors();
    let mut candidates = Vec::new();
    let mut areas = Vec::new();
    for i in 0..monitors.n_items() {
        let Some(monitor) = monitors.item(i).and_downcast::<gdk::Monitor>() else {
            continue;
        };
        if target.is_some_and(|t| monitor.connector().as_deref() == Some(t.output.as_str())) {
            return Some(monitor);
        }
        let g = monitor.geometry();
        areas.push(Rect {
            x: g.x().into(),
            y: g.y().into(),
            width: g.width().into(),
            height: g.height().into(),
        });
        candidates.push(monitor);
    }
    let index = gd::monitor_index_for_point(
        &areas,
        f64::from(anchor.0 + anchor.2 / 2),
        f64::from(anchor.1 + anchor.3 / 2),
    )?;
    candidates.into_iter().nth(index)
}

/// 单个弹窗槽位的跟随状态。只保留窗口弱引用，移动不重建窗口、不抢焦点。
#[derive(Default)]
pub struct Placement {
    target: RefCell<Option<PopupAnchor>>,
    fallback: Cell<AnchorRect>,
    window: glib::WeakRef<gtk4::Window>,
    size: Cell<(i32, i32)>,
    toast: Cell<bool>,
}

impl Placement {
    pub fn select(&self, anchors: &[PopupAnchor], id: Option<&str>) {
        let next = id
            .and_then(|id| anchors.iter().find(|a| a.id == id))
            .or_else(|| anchors.first());
        if self.target.borrow().as_ref() != next {
            self.target.replace(next.cloned());
            self.place();
        }
    }

    pub fn follow(&self, anchors: &[PopupAnchor]) {
        let owner = self.target.borrow();
        let next = owner
            .as_ref()
            .and_then(|current| anchors.iter().find(|a| a.id == current.id));
        drop(owner);
        self.select(anchors, next.map(|a| a.id.as_str()));
    }

    /// 在快捷输入与大爆炸之间保留同一只桌宠，即使剪贴板异步读取期间也能继续跟随。
    pub fn inherit(&self, from: &Self) -> AnchorRect {
        let target = from.target.borrow().clone();
        let anchor = target.as_ref().map_or(from.fallback.get(), |a| a.body);
        self.target.replace(target);
        self.fallback.set(anchor);
        self.place();
        anchor
    }

    pub fn attach(
        self: &Rc<Self>,
        window: &gtk4::Window,
        namespace: &str,
        fallback: AnchorRect,
        size: (i32, i32),
        style: gd::PopupStyle,
    ) {
        self.fallback.set(fallback);
        self.toast.set(style == gd::PopupStyle::AboveFirst);
        window.add_css_class("bg-transparent-layer");
        if !layer_shell_supported() {
            return;
        }
        window.init_layer_shell();
        window.set_namespace(Some(namespace));
        window.set_layer(configured_popup_layer());
        window.set_keyboard_mode(if self.toast.get() {
            KeyboardMode::None
        } else {
            KeyboardMode::OnDemand
        });
        // 与桌宠使用同一输出原点，否则状态栏的保留区会把弹窗额外推开一次。
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Left, true);
        self.window.set(Some(window));
        self.size.set(size);
        self.place();
        let weak = Rc::downgrade(self);
        window.connect_realize(move |win| {
            let Some(surface) = win.surface() else { return };
            let weak = weak.clone();
            surface.connect_layout(move |surface, width, height| {
                let Some(slot) = weak.upgrade() else { return };
                if width <= 0
                    || height <= 0
                    || slot.window.upgrade().and_then(|w| w.surface()).as_ref() != Some(surface)
                {
                    return;
                }
                let region =
                    gtk4::cairo::Region::create_rectangle(&gtk4::cairo::RectangleInt::new(
                        PAD,
                        PAD,
                        (width - 2 * PAD).max(1),
                        (height - 2 * PAD).max(1),
                    ));
                surface.set_input_region(Some(&region));
                if slot.size.replace((width, height)) != (width, height) {
                    slot.place();
                }
            });
        });
    }

    fn place(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let target = self.target.borrow();
        let (style, gap) = if self.toast.get() {
            (gd::PopupStyle::AboveFirst, 24)
        } else {
            (gd::PopupStyle::BelowFirst, 12)
        };
        let anchor = target.as_ref().map_or(self.fallback.get(), |a| {
            if self.toast.get() {
                a.toast
            } else {
                a.body
            }
        });
        let Some(monitor) = find_monitor(target.as_ref(), anchor) else {
            return;
        };
        let g = monitor.geometry();
        // 同一连接器用守护进程的原点。GDK 与 xdg-output 可能在不同帧收到布局变更。
        let origin = target
            .as_ref()
            .filter(|a| a.area.2 > 0 && monitor.connector().as_deref() == Some(a.output.as_str()))
            .map_or((g.x(), g.y()), |a| (a.area.0, a.area.1));
        let area = Rect {
            x: origin.0.into(),
            y: origin.1.into(),
            width: g.width().into(),
            height: g.height().into(),
        };
        let (x, y) = gd::place_popup_in_area(anchor, area, self.size.get(), style, gap - PAD);
        drop(target);
        if window.monitor().as_ref() != Some(&monitor) {
            window.set_monitor(Some(&monitor));
        }
        for (edge, value) in [(Edge::Left, x - origin.0), (Edge::Top, y - origin.1)] {
            if window.margin(edge) != value {
                window.set_margin(edge, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_uses_live_owner_not_the_first_pet_or_original_click() {
        let mut anchors = [
            PopupAnchor {
                id: "a".into(),
                body: (40, 60, 44, 44),
                ..Default::default()
            },
            PopupAnchor {
                id: "b".into(),
                body: (1300, 400, 170, 210),
                ..Default::default()
            },
        ];
        let prompt = Placement::default();
        let bang = Placement::default();
        prompt.select(&anchors, Some("b"));
        assert_eq!(bang.inherit(&prompt), anchors[1].body);
        anchors[1].body = (-620, 800, 170, 210);
        bang.follow(&anchors);
        assert_eq!(prompt.inherit(&bang), anchors[1].body);
        prompt.follow(&anchors[..1]);
        assert_eq!(bang.inherit(&prompt), anchors[0].body);
    }

    #[test]
    fn popup_layer_follows_companion_layer() {
        let mut config = Config::default();
        config.pet.layer = "top".into();
        assert!(matches!(popup_layer(&config), Layer::Top));

        config.pet.layer = "overlay".into();
        assert!(matches!(popup_layer(&config), Layer::Overlay));

        config.pet.mode = "badge".into();
        config.widget.layer = "overlay".into();
        assert!(matches!(popup_layer(&config), Layer::Overlay));

        config.widget.layer = "top".into();
        assert!(matches!(popup_layer(&config), Layer::Top));
    }
}

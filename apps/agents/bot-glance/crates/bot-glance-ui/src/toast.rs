//! 按需提醒条浮窗（Toast）：由守护进程推送展示，悬停暂停自动收起，点击直达对应会话/后端窗口。

use crate::displays;
use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::backend::BackendId;
use bot_glance_core::i18n;
use bot_glance_shared::ipc::ToastKindDto;
use bot_glance_shared::ipc::UiRequestKind;
use bot_glance_shared::pet::geometry::displays as gd;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, EventControllerMotion, GestureClick, Label, Orientation, Window};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

const NAMESPACE: &str = "bot-glance-toast";
const SIZE: (i32, i32) = (300, 66);
const GAP: i32 = 24;

pub struct ToastRequest {
    pub anchor: (i32, i32, i32, i32),
    pub title: String,
    pub status: String,
    pub kind: ToastKindDto,
    pub badge: Option<String>,
    pub backend: Option<BackendId>,
    pub bot_id: Option<String>,
    pub conversation_id: Option<String>,
    pub session_id: Option<String>,
    pub duration_secs: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Target(BackendId, String);

impl Target {
    fn from_request(req: &ToastRequest) -> Option<Self> {
        Some(Self(
            req.backend?,
            req.session_id.as_ref().or(req.bot_id.as_ref())?.clone(),
        ))
    }

    fn matches(&self, backend: BackendId, id: Option<&str>) -> bool {
        self.0 == backend && id.is_none_or(|value| self.1 == value)
    }
}

/// 保留未处理的错误和询问；同一目标的新提醒就地替换，不改变其他目标的顺序。
#[derive(Default)]
struct StickyQueue {
    current: Option<Target>,
    waiting: VecDeque<ToastRequest>,
}

impl StickyQueue {
    fn present(&mut self, req: ToastRequest) -> Option<ToastRequest> {
        let key = Target::from_request(&req);
        let sticky = matches!(req.kind, ToastKindDto::Error | ToastKindDto::NeedsInput);
        if let Some(target) = &key {
            if let Some(pos) = self
                .waiting
                .iter()
                .position(|r| Target::from_request(r).as_ref() == Some(target))
            {
                if sticky {
                    self.waiting[pos] = req;
                } else {
                    self.waiting.remove(pos);
                }
                return None;
            }
        }
        if self.current.is_some() && self.current != key {
            if sticky {
                self.waiting.push_back(req);
            }
            return None;
        }
        self.current = key.filter(|_| sticky);
        Some(req)
    }

    fn dismiss(&mut self, backend: BackendId, id: Option<&str>) -> bool {
        self.waiting
            .retain(|r| !Target::from_request(r).is_some_and(|t| t.matches(backend, id)));
        self.current
            .as_ref()
            .is_some_and(|t| t.matches(backend, id))
    }
}

pub struct ToastHost {
    app: gtk4::Application,
    client: UiClient,
    active_window: RefCell<Option<Window>>,
    timer: RefCell<Option<glib::SourceId>>,
    queue: RefCell<StickyQueue>,
    hovered: Rc<Cell<bool>>,
    on_activity_changed: Rc<dyn Fn()>,
}

impl ToastHost {
    pub fn new(
        app: &gtk4::Application,
        client: UiClient,
        on_activity_changed: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            app: app.clone(),
            client,
            active_window: RefCell::new(None),
            timer: RefCell::new(None),
            queue: RefCell::default(),
            hovered: Rc::new(Cell::new(false)),
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.active_window.borrow().is_some()
    }

    pub fn dismiss(self: &Rc<Self>, backend: BackendId, id: Option<&str>) {
        let visible = self.queue.borrow_mut().dismiss(backend, id);
        if visible {
            self.close();
        }
    }

    pub fn close(self: &Rc<Self>) {
        let next = {
            let mut queue = self.queue.borrow_mut();
            queue.current = None;
            queue.waiting.pop_front()
        };
        if let Some(req) = next {
            self.show(req);
        } else {
            self.hide();
        }
    }

    fn hide(&self) {
        self.hovered.set(false);
        if let Some(source) = self.timer.take() {
            source.remove();
        }
        // destroy 和活跃状态回调都会同步重入，先释放借用。
        let window = self.active_window.take();
        if let Some(win) = window {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    pub fn show(self: &Rc<Self>, req: ToastRequest) {
        let Some(req) = self.queue.borrow_mut().present(req) else {
            return;
        };
        self.hide();

        let window = Window::builder()
            .application(&self.app)
            .decorated(false)
            .resizable(false)
            .default_width(SIZE.0)
            .build();
        window.add_css_class("bg-transparent-layer");
        if crate::displays::layer_shell_supported() {
            window.init_layer_shell();
            window.set_namespace(Some(NAMESPACE));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
            let pos =
                displays::popup_target_global(req.anchor, SIZE, gd::PopupStyle::AboveFirst, GAP);
            displays::place_window_at_global(&window, pos);
        }

        let card = GtkBox::new(Orientation::Horizontal, 10);
        card.add_css_class("bg-popup-card");
        card.add_css_class("bg-toast-card");
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(6);
        card.set_margin_end(6);

        let bar = GtkBox::new(Orientation::Vertical, 0);
        bar.add_css_class("bg-toast-bar");
        bar.add_css_class(match req.kind {
            ToastKindDto::NeedsInput => "is-needs-input",
            ToastKindDto::Error => "is-error",
            ToastKindDto::Done => "is-done",
            ToastKindDto::Info => "is-info",
        });
        card.append(&bar);

        let body = GtkBox::new(Orientation::Vertical, 3);
        body.set_hexpand(true);
        body.set_valign(Align::Center);

        let title_row = GtkBox::new(Orientation::Horizontal, 6);
        let title_lbl = Label::new(Some(&req.title));
        title_lbl.add_css_class("bg-heading");
        title_lbl.set_halign(Align::Start);
        title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title_lbl.set_max_width_chars(24);
        title_row.append(&title_lbl);

        if let Some(badge) = req.badge.as_deref().filter(|s| !s.trim().is_empty()) {
            let b = Label::new(Some(badge));
            b.add_css_class("bg-toast-badge");
            b.set_valign(Align::Center);
            title_row.append(&b);
        }
        body.append(&title_row);

        let status_lbl = Label::new(Some(&req.status));
        status_lbl.add_css_class("bg-secondary");
        status_lbl.set_halign(Align::Start);
        status_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status_lbl.set_max_width_chars(32);
        body.append(&status_lbl);
        card.append(&body);

        let close_btn = icons::icon_button(
            Icon::Close,
            13,
            &i18n::t("wt.toast.close_tooltip"),
            "bg-btn-ghost",
        );
        close_btn.add_css_class("bg-btn-icon");
        close_btn.set_valign(Align::Center);
        let weak = Rc::downgrade(self);
        close_btn.connect_clicked(move |_| {
            if let Some(host) = weak.upgrade() {
                host.close();
            }
        });
        card.append(&close_btn);

        // 点击卡片跳转到会话或后端主窗口
        let click = GestureClick::new();
        let client = self.client.clone();
        let weak_click = Rc::downgrade(self);
        let backend = req.backend;
        let bot_id = req.bot_id;
        let conv = req.conversation_id;
        let sess = req.session_id;
        click.connect_released(move |_, _, _, _| {
            if let Some(sid) = &sess {
                client.fire(UiRequestKind::OpenSession {
                    session_id: sid.clone(),
                });
            } else if let Some(b) = backend {
                client.fire(UiRequestKind::OpenBackendWindow {
                    backend: b,
                    bot_id: bot_id.clone(),
                    conversation_id: conv.clone(),
                });
            }
            if let Some(host) = weak_click.upgrade() {
                host.close();
            }
        });
        body.add_controller(click);

        // 悬停暂停自动关闭
        let motion = EventControllerMotion::new();
        let hov_in = Rc::clone(&self.hovered);
        motion.connect_enter(move |_, _, _| hov_in.set(true));
        let hov_out = Rc::clone(&self.hovered);
        motion.connect_leave(move |_| hov_out.set(false));
        card.add_controller(motion);

        window.set_child(Some(&card));
        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |win| {
            if let Some(host) = weak_close.upgrade() {
                if host.active_window.borrow().as_ref() == Some(win) {
                    host.close();
                }
            }
            glib::Propagation::Stop
        });
        self.active_window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();

        if req.duration_secs > 0 {
            self.schedule_hide(Duration::from_secs(req.duration_secs));
        }
    }

    fn schedule_hide(self: &Rc<Self>, delay: Duration) {
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(delay, move || {
            let Some(host) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if host.hovered.get() {
                return glib::ControlFlow::Continue;
            }
            host.timer.borrow_mut().take();
            host.close();
            glib::ControlFlow::Break
        });
        *self.timer.borrow_mut() = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(id: &str, kind: ToastKindDto) -> ToastRequest {
        ToastRequest {
            anchor: (0, 0, 20, 20),
            title: String::new(),
            status: String::new(),
            kind,
            badge: None,
            backend: Some(BackendId::Dsh),
            bot_id: None,
            conversation_id: None,
            session_id: Some(id.into()),
            duration_secs: 0,
        }
    }

    #[test]
    fn sticky_toasts_keep_order_and_ignore_unrelated_completions() {
        let mut q = StickyQueue::default();
        assert!(q.present(toast("a", ToastKindDto::NeedsInput)).is_some());
        for id in ["b", "c", "b"] {
            assert!(q.present(toast(id, ToastKindDto::Error)).is_none());
        }
        assert!(q.present(toast("d", ToastKindDto::Done)).is_none());
        assert_eq!(q.waiting.len(), 2);
        assert!(!q.dismiss(BackendId::Alma, None));
        assert_eq!(q.waiting[0].session_id.as_deref(), Some("b"));
        assert!(!q.dismiss(BackendId::Dsh, Some("b")));
        assert_eq!(q.waiting[0].session_id.as_deref(), Some("c"));
        assert!(q.dismiss(BackendId::Dsh, None));
        assert!(q.waiting.is_empty());
    }
}

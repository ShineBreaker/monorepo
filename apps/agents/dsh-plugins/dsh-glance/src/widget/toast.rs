//! 会话提醒条：等回答、出错、完成时在徽章旁弹出一枚紧凑半透明浮条。

use super::Actions;
use crate::dsh_client::SessionEvent;
use crate::i18n;
use gtk4::prelude::*;
use gtk4::{Align, Box, Button, Label, Orientation, Window};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

/// 合成器里认出提醒条的 layer 名字。
const NAMESPACE: &str = "dsh-glance-toast";

/// 提醒条窗口的逻辑尺寸；定位计算与窗口默认尺寸共用。
pub(super) const SIZE: (i32, i32) = (280, 60);

/// 提醒条与徽章之间的空隙。比真机截屏四周留的 24px 大，截图不会把提醒条拍进去。
const GAP: i32 = 36;

/// 没有标题时用会话 id 的前几字符代替。
const SHORT_ID_CHARS: usize = 8;

/// 一条提醒条要显示的内容与停留规则。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Notice {
    pub session_id: String,
    pub title: String,
    pub status: String,
    /// `Done` 自动淡出的时间；`None` 表示一直留到点击、关闭或替换。
    pub auto_hide: Option<Duration>,
}

/// 把会话事件变成提醒条内容；不该提醒的事件返回 `None`。`Done` 提醒超过 `done_toast_secs`
/// 为 0 时也不弹。
pub(super) fn notice(event: &SessionEvent, done_toast_secs: u64) -> Option<Notice> {
    match event {
        SessionEvent::NeedsInput {
            session_id,
            title,
            summary,
        } => Some(Notice {
            session_id: session_id.clone(),
            title: display_title(title.as_deref(), session_id),
            status: non_empty(summary).unwrap_or_else(|| i18n::t("wt.toast.status_needs_input")),
            auto_hide: None,
        }),
        SessionEvent::Error {
            session_id,
            title,
            message,
        } => Some(Notice {
            session_id: session_id.clone(),
            title: display_title(title.as_deref(), session_id),
            status: non_empty(message).unwrap_or_else(|| i18n::t("wt.toast.status_error")),
            auto_hide: None,
        }),
        SessionEvent::Done { session_id, title } => (done_toast_secs > 0).then(|| Notice {
            session_id: session_id.clone(),
            title: display_title(title.as_deref(), session_id),
            status: i18n::t("wt.toast.status_done"),
            auto_hide: Some(Duration::from_secs(done_toast_secs)),
        }),
        SessionEvent::Working { .. } | SessionEvent::Removed { .. } => None,
    }
}

fn display_title(title: Option<&str>, session_id: &str) -> String {
    if let Some(title) = non_empty(title.unwrap_or("")) {
        return title;
    }
    let session_id = session_id.trim();
    if session_id.is_empty() {
        return i18n::t("wt.toast.title_fallback");
    }
    let mut short: String = session_id.chars().take(SHORT_ID_CHARS).collect();
    if session_id.chars().count() > SHORT_ID_CHARS {
        short.push('…');
    }
    short
}

fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 提醒条紧挨任意锚点矩形 `(x, y, w, h)`：优先在上方，放不下就翻到下方；
/// 水平以锚点居中并钳制在屏幕内。
pub(super) fn place_rect(
    anchor: (i32, i32, i32, i32),
    screen: (i32, i32),
    toast: (i32, i32),
) -> (i32, i32) {
    let max_x = (screen.0 - toast.0).max(0);
    let x = (anchor.0 + anchor.2 / 2 - toast.0 / 2).clamp(0, max_x);
    let above = anchor.1 - GAP - toast.1;
    let below = anchor.1 + anchor.3 + GAP;
    let y = if above >= 0 { above } else { below };
    let max_y = (screen.1 - toast.1).max(0);
    (x, y.clamp(0, max_y))
}

/// 提醒条紧挨徽章（正方形锚点）。
#[cfg(test)]
pub(super) fn place(
    badge: (i32, i32),
    badge_size: i32,
    screen: (i32, i32),
    toast: (i32, i32),
) -> (i32, i32) {
    place_rect((badge.0, badge.1, badge_size, badge_size), screen, toast)
}

/// 主显示器逻辑尺寸；提醒条定位用。
pub(super) fn display_screen_size() -> (i32, i32) {
    gtk4::gdk::Display::default()
        .and_then(|display| {
            display
                .monitors()
                .item(0)
                .and_downcast::<gtk4::gdk::Monitor>()
        })
        .map(|monitor| monitor.geometry())
        .map_or((0, 0), |geometry| (geometry.width(), geometry.height()))
}

/// 共享会话提醒条宿主：徽章与桌宠共用单例提醒条与队列逻辑。
pub(crate) struct ToastHost {
    application: gtk4::Application,
    actions: Actions,
    anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
    toast: RefCell<Option<Rc<Toast>>>,
}

impl ToastHost {
    pub(crate) fn new(
        application: &gtk4::Application,
        actions: Actions,
        anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
    ) -> Rc<Self> {
        Rc::new(Self {
            application: application.clone(),
            actions,
            anchor,
            toast: RefCell::new(None),
        })
    }

    fn toast(&self) -> Rc<Toast> {
        if let Some(toast) = self.toast.borrow().as_ref() {
            return Rc::clone(toast);
        }
        let toast = Toast::new(&self.application, self.actions.clone());
        *self.toast.borrow_mut() = Some(Rc::clone(&toast));
        toast
    }

    fn show_toast(&self, notice: &Notice) {
        let toast = self.toast();
        let at = place_rect((self.anchor)(), display_screen_size(), SIZE);
        toast.show(notice, at);
    }

    /// 会话事件驱动：收走同会话旧提醒并按事件弹新提醒（完成按配置自动隐藏）。
    pub(crate) fn on_session_event(self: &Rc<Self>, event: &SessionEvent, done_toast_secs: u64) {
        if let SessionEvent::Removed { session_id } = event {
            self.dismiss(session_id);
            return;
        }
        if matches!(
            event,
            SessionEvent::Working { .. } | SessionEvent::Done { .. }
        ) {
            self.dismiss(event.session_id());
        }
        if let Some(notice) = notice(event, done_toast_secs) {
            self.show_toast(&notice);
        }
    }

    /// 去掉某个会话的粘滞提醒；正显示着它时换成下一条或收起。
    pub(crate) fn dismiss(&self, session_id: &str) {
        if let Some(toast) = self.toast.borrow().as_ref() {
            let toast = Rc::clone(toast);
            toast.dismiss(session_id);
        }
    }

    /// 桥重连：清空旧会话提醒。
    pub(crate) fn on_connected(&self) {
        self.hide();
    }

    /// 悬浮窗旁的首次操作提示：不绑定会话，十秒后自己淡出。
    pub(crate) fn show_hint(&self, title: &str, status: &str) {
        self.show_toast(&Notice {
            session_id: String::new(),
            title: title.to_owned(),
            status: status.to_owned(),
            auto_hide: Some(Duration::from_secs(10)),
        });
    }

    /// 收起提醒条并清空队列。
    pub(crate) fn hide(&self) {
        if let Some(toast) = self.toast.borrow().as_ref() {
            let toast = Rc::clone(toast);
            toast.dismiss_all();
        }
    }

    #[cfg(test)]
    pub(super) fn toast_for_test(&self) -> Option<Rc<Toast>> {
        self.toast.borrow().clone()
    }

    #[cfg(test)]
    pub(super) fn shown_session(&self) -> Option<String> {
        self.toast
            .borrow()
            .as_ref()
            .and_then(|toast| toast.shown_session())
    }

    /// 真机测试：走与点击正文相同的 open_session 路径（记录回调参数）。
    #[cfg(test)]
    pub(crate) fn activate_for_test(&self) {
        if let Some(toast) = self.toast.borrow().as_ref() {
            toast.open_session();
        }
    }
}

/// 一枚提醒条窗口。悬浮窗持有强引用；窗口里的回调只拿弱引用。
pub(super) struct Toast {
    window: Window,
    title: Label,
    status: Label,
    actions: Actions,
    provider: gtk4::CssProvider,
    /// 当前显示的那条提醒；`None` 表示没显示。
    current: RefCell<Option<Notice>>,
    /// 等待回答/出错这类粘滞提醒的队列，最后一条是当前显示的（若有）。
    /// `Done` 这类会自动消失的提醒不会顶掉它们。
    sticky: RefCell<Vec<Notice>>,
    /// 最近一次显示的位置：关掉一条粘滞提醒后，下一条还在原地弹出。
    last_at: Cell<(i32, i32)>,
    /// 每次显示/隐藏都加一，旧的自动隐藏计时器发现代数不对就什么也不做。
    generation: Cell<u64>,
}

impl Toast {
    pub(super) fn new(application: &gtk4::Application, actions: Actions) -> Rc<Self> {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(style());
        crate::style::install(&provider, "toast style");
        let window = Window::new();
        window.set_title(Some(&i18n::t("wt.toast.window_title")));
        window.set_default_size(SIZE.0, SIZE.1);
        window.set_decorated(false);
        window.set_resizable(false);
        // 窗口层透明，卡片自己半透明；不施加毛玻璃，绝不抢键盘。
        window.add_css_class("dsh-toast-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        let card = Box::new(Orientation::Horizontal, 8);
        card.add_css_class("dsh-toast-card");
        let text_box = Box::new(Orientation::Vertical, 1);
        text_box.set_hexpand(true);
        text_box.set_valign(Align::Center);
        let title = Label::new(None);
        title.add_css_class("dsh-toast-title");
        title.set_xalign(0.0);
        title.set_halign(Align::Fill);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        // 上限按中文字符的宽度留够：再长就省略，窗口宽度固定在 [SIZE]。
        title.set_max_width_chars(14);
        let status = Label::new(None);
        status.add_css_class("dsh-toast-status");
        status.set_xalign(0.0);
        status.set_halign(Align::Fill);
        status.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status.set_max_width_chars(16);
        text_box.append(&title);
        text_box.append(&status);

        let close = Button::with_label("×");
        close.add_css_class("dsh-toast-close");
        close.set_valign(Align::Center);
        close.set_tooltip_text(Some(&i18n::t("wt.toast.close_tooltip")));
        card.append(&text_box);
        card.append(&close);
        window.set_child(Some(&card));
        application.add_window(&window);

        Rc::new_cyclic(|weak: &Weak<Toast>| {
            {
                let weak = weak.clone();
                let gesture = gtk4::GestureClick::new();
                gesture.set_button(1);
                gesture.connect_released(move |_, _, _, _| {
                    if let Some(toast) = weak.upgrade() {
                        toast.open_session();
                    }
                });
                text_box.add_controller(gesture);
            }
            {
                let weak = weak.clone();
                close.connect_clicked(move |_| {
                    if let Some(toast) = weak.upgrade() {
                        toast.close_current();
                    }
                });
            }
            Self {
                window,
                title,
                status,
                actions,
                provider,
                current: RefCell::new(None),
                sticky: RefCell::new(Vec::new()),
                last_at: Cell::new((0, 0)),
                generation: Cell::new(0),
            }
        })
    }

    /// 换成这条提醒并显示在 `at`。等待回答/出错的粘滞提醒排进队列并立即可见；
    /// 会自动淡出的完成提醒只有在没有未处理粘滞提醒时才开始显示。
    pub(super) fn show(self: &Rc<Self>, notice: &Notice, at: (i32, i32)) {
        self.last_at.set(at);
        if notice.auto_hide.is_some() {
            if !self.sticky.borrow().is_empty() {
                return;
            }
            self.display(notice, at);
            return;
        }
        {
            let mut sticky = self.sticky.borrow_mut();
            sticky.retain(|kept| kept.session_id != notice.session_id);
            sticky.push(notice.clone());
        }
        self.display(notice, at);
    }

    fn display(self: &Rc<Self>, notice: &Notice, at: (i32, i32)) {
        self.title.set_label(&notice.title);
        self.status.set_label(&notice.status);
        *self.current.borrow_mut() = Some(notice.clone());
        self.window.set_margin(Edge::Left, at.0);
        self.window.set_margin(Edge::Top, at.1);
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        self.window.present();
        if let Some(delay) = notice.auto_hide {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(delay, move || {
                if let Some(toast) = weak.upgrade() {
                    if toast.generation.get() == generation {
                        toast.hide();
                    }
                }
            });
        }
    }

    /// 只收起当前窗口（自动隐藏到点）；粘滞队列不动。
    pub(super) fn hide(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.current.borrow_mut().take();
        self.window.set_visible(false);
    }

    /// 用户关掉/点掉当前提醒：粘滞的从队列里拿掉，然后接着显示下一条粘滞提醒（若有）。
    pub(super) fn close_current(self: &Rc<Self>) {
        let current = self.current.borrow().clone();
        if let Some(notice) = current {
            if notice.auto_hide.is_none() {
                self.sticky
                    .borrow_mut()
                    .retain(|kept| kept.session_id != notice.session_id);
            }
        }
        self.show_next_or_hide();
    }

    fn show_next_or_hide(self: &Rc<Self>) {
        let next = self.sticky.borrow().last().cloned();
        if let Some(notice) = next {
            let at = self.last_at.get();
            self.display(&notice, at);
        } else {
            self.hide();
        }
    }

    /// 会话被删掉了或状态换档：去掉它的粘滞提醒；若正显示着它，换成下一条或收起。
    pub(super) fn dismiss(self: &Rc<Self>, session_id: &str) {
        self.sticky
            .borrow_mut()
            .retain(|kept| kept.session_id != session_id);
        let showing = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|notice| notice.session_id == session_id);
        if showing {
            self.show_next_or_hide();
        }
    }

    /// 桥重连：旧会话的提醒全部收走。
    pub(super) fn dismiss_all(&self) {
        self.sticky.borrow_mut().clear();
        self.hide();
    }

    fn open_session(self: &Rc<Self>) {
        let session = self
            .current
            .borrow()
            .as_ref()
            .map(|notice| notice.session_id.clone());
        if let Some(session_id) = session.filter(|session_id| !session_id.is_empty()) {
            (self.actions.open_session)(session_id);
        }
        self.close_current();
    }

    /// 真机测试：此刻显示的是哪个会话的提醒。
    #[cfg(test)]
    pub(super) fn shown_session(&self) -> Option<String> {
        self.current
            .borrow()
            .as_ref()
            .map(|notice| notice.session_id.clone())
    }
}

impl Drop for Toast {
    fn drop(&mut self) {
        // GTK 的顶层窗口表会攥住没销毁的窗口。
        self.window.destroy();
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// 提醒条样式：卡片半透明、不模糊，跟随系统亮/暗主题。
pub(super) fn style() -> &'static str {
    "window.dsh-toast-window { background-color: transparent; }
    .dsh-toast-card {
        background-color: alpha(#ffffff, 0.92); color: #1f2329;
        border: 1px solid alpha(#000000, 0.08); border-radius: 12px; padding: 8px 12px;
    }
    .dsh-toast-title { font-weight: 700; font-size: 13px; }
    .dsh-toast-status { font-size: 12px; color: alpha(#1f2329, 0.78); }
    .dsh-toast-close {
        min-width: 20px; min-height: 20px; padding: 0 4px; margin-left: 4px;
        border: none; background-color: transparent; box-shadow: none;
        color: #1f2329; font-weight: 700; font-size: 16px;
    }
    @media (prefers-color-scheme: dark) {
        .dsh-toast-card {
            background-color: alpha(#1c1c24, 0.88); color: #ececf1;
            border-color: alpha(#ffffff, 0.10);
        }
        .dsh-toast-status { color: alpha(#ececf1, 0.78); }
        .dsh-toast-close { color: #ececf1; }
    }"
}

#[cfg(test)]
mod tests {
    use super::{notice, place, style, SIZE};
    use crate::dsh_client::SessionEvent;
    use crate::i18n;

    fn needs_input(title: Option<&str>, summary: &str) -> SessionEvent {
        SessionEvent::NeedsInput {
            session_id: "session-1234567890".to_owned(),
            title: title.map(str::to_owned),
            summary: summary.to_owned(),
        }
    }

    #[test]
    fn notices_carry_the_title_and_short_status() {
        let waiting = notice(&needs_input(Some("修个 bug"), "用哪个方案？"), 6).unwrap();
        assert_eq!(waiting.title, "修个 bug");
        assert_eq!(waiting.status, "用哪个方案？");
        assert_eq!(waiting.auto_hide, None);

        let fallback = notice(&needs_input(None, "  "), 6).unwrap();
        assert_eq!(fallback.title, "session-…");
        assert_eq!(fallback.status, i18n::t("wt.toast.status_needs_input"));

        let error = notice(
            &SessionEvent::Error {
                session_id: "s".to_owned(),
                title: None,
                message: "no API key".to_owned(),
            },
            6,
        )
        .unwrap();
        assert_eq!(
            (error.title.as_str(), error.status.as_str()),
            ("s", "no API key")
        );
        let blank_error = notice(
            &SessionEvent::Error {
                session_id: "s".to_owned(),
                title: Some("  ".to_owned()),
                message: " ".to_owned(),
            },
            6,
        )
        .unwrap();
        assert_eq!(blank_error.status, i18n::t("wt.toast.status_error"));

        let done = notice(
            &SessionEvent::Done {
                session_id: "s".to_owned(),
                title: Some("修个 bug".to_owned()),
            },
            6,
        )
        .unwrap();
        assert_eq!(done.status, i18n::t("wt.toast.status_done"));
        assert_eq!(done.auto_hide, Some(std::time::Duration::from_secs(6)));
        assert_eq!(
            notice(
                &SessionEvent::Done {
                    session_id: "s".to_owned(),
                    title: None,
                },
                0
            ),
            None
        );
        assert_eq!(
            notice(
                &SessionEvent::Working {
                    session_id: "s".to_owned(),
                    title: None,
                },
                6
            ),
            None
        );
        assert_eq!(
            notice(
                &SessionEvent::Removed {
                    session_id: "s".to_owned()
                },
                6
            ),
            None
        );
        assert_eq!(
            notice(&needs_input(None, ""), 6).unwrap().title,
            "session-…"
        );
    }

    /// 标题缺省时截短会话 id；id 也是空的就是「会话」。
    #[test]
    fn a_missing_title_falls_back_to_the_session_id_or_a_generic_name() {
        let id_only = notice(
            &SessionEvent::NeedsInput {
                session_id: "abcdefgh".to_owned(),
                title: None,
                summary: "?".to_owned(),
            },
            6,
        )
        .unwrap();
        assert_eq!(id_only.title, "abcdefgh");
        let unnamed = notice(
            &SessionEvent::NeedsInput {
                session_id: String::new(),
                title: None,
                summary: "?".to_owned(),
            },
            6,
        )
        .unwrap();
        assert_eq!(unnamed.title, i18n::t("wt.toast.title_fallback"));
    }

    /// 提醒条优先在徽章上方，放不下翻到下方；离徽章比截屏留边远，水平不越出屏幕。
    #[test]
    fn the_toast_sits_beside_the_badge_and_avoids_the_screenshot_pad() {
        assert_eq!(place((500, 300), 52, (1000, 800), SIZE), (386, 204));
        assert_eq!(place((500, 10), 52, (1000, 800), SIZE), (386, 98));
        assert_eq!(place((10, 300), 52, (1000, 800), SIZE), (0, 204));
        assert_eq!(place((980, 300), 52, (1000, 800), SIZE), (720, 204));
        assert_eq!(place((0, 0), 52, (100, 50), SIZE), (0, 0));

        // 上方模式：提醒条底边离徽章顶边至少 [super::GAP] 像素。
        let (_, above_y) = place((500, 300), 52, (1000, 800), SIZE);
        assert!(300 - (above_y + SIZE.1) >= 24);
        // 下方模式：提醒条顶边离徽章底边至少 [super::GAP] 像素。
        let (_, below_y) = place((500, 10), 52, (1000, 800), SIZE);
        assert!(below_y - (10 + 52) >= 24);
    }

    #[test]
    fn the_toast_style_follows_the_theme() {
        let sheet = style();
        assert!(sheet.contains("window.dsh-toast-window"));
        assert!(sheet.contains(".dsh-toast-card"));
        assert!(sheet.contains(".dsh-toast-close"));
        assert!(sheet.contains("prefers-color-scheme: dark"));
    }
}

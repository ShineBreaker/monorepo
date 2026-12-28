//! 会话提醒条：等回答、出错、完成时在徽章旁弹出一枚紧凑浮条。

use super::Actions;
use super::BackendWindowTarget;
use crate::dsh_client::SessionEvent;
use crate::i18n;
use crate::icons::{self, Icon};
use bot_glance_core::backend::{BackendId, BotRunState};
use gtk4::prelude::*;
use gtk4::{Align, Box, EventControllerMotion, Label, Orientation, Window};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// 合成器里认出提醒条的 layer 名字。
const NAMESPACE: &str = "bot-glance-toast";

/// 提醒条窗口的逻辑尺寸；定位计算与窗口默认尺寸共用。
pub(super) const SIZE: (i32, i32) = (280, 60);

/// 提醒条与徽章之间的空隙。比真机截屏四周留的 24px 大，截图不会把提醒条拍进去。
const GAP: i32 = 36;

/// 没有标题时用会话 id 的前几字符代替。
const SHORT_ID_CHARS: usize = 8;

/// 粘滞提醒队列上限：超出时淘汰最旧条目，避免异常事件洪峰无限增长。
const MAX_STICKY_NOTICES: usize = 16;

/// 提醒条的语义状态，决定左侧色条使用哪套统一语义色。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NoticeKind {
    NeedsInput,
    Error,
    Done,
    Info,
}

impl NoticeKind {
    fn css_class(self) -> &'static str {
        match self {
            Self::NeedsInput => "is-needs-input",
            Self::Error => "is-error",
            Self::Done => "is-done",
            Self::Info => "is-info",
        }
    }
}

/// 一条提醒条要显示的内容与停留规则。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Notice {
    pub session_id: String,
    pub title: String,
    pub status: String,
    pub kind: NoticeKind,
    /// `Done` 自动淡出的时间；`None` 表示一直留到点击、关闭或替换。
    pub auto_hide: Option<Duration>,
    /// 多后端事件的来源后端；`None` 表示 DSH 桥的会话提醒。
    pub backend: Option<BackendId>,
    /// Alma 私有线程 id；点击提醒条时传给 `activate_thread`。
    pub conversation_id: Option<String>,
}

/// 把一条粘滞提醒压入队列（同 session 去重），超限时淘汰最旧条目。
fn enqueue_sticky(sticky: &mut Vec<Notice>, notice: &Notice) {
    sticky.retain(|kept| kept.session_id != notice.session_id);
    sticky.push(notice.clone());
    if sticky.len() > MAX_STICKY_NOTICES {
        let overflow = sticky.len() - MAX_STICKY_NOTICES;
        sticky.drain(..overflow);
    }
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
            kind: NoticeKind::NeedsInput,
            auto_hide: None,
            backend: None,
            conversation_id: Some(session_id.clone()),
        }),
        SessionEvent::Error {
            session_id,
            title,
            message,
        } => Some(Notice {
            session_id: session_id.clone(),
            title: display_title(title.as_deref(), session_id),
            status: non_empty(message).unwrap_or_else(|| i18n::t("wt.toast.status_error")),
            kind: NoticeKind::Error,
            auto_hide: None,
            backend: None,
            conversation_id: Some(session_id.clone()),
        }),
        SessionEvent::Done { session_id, title } => (done_toast_secs > 0).then(|| Notice {
            session_id: session_id.clone(),
            title: display_title(title.as_deref(), session_id),
            status: i18n::t("wt.toast.status_done"),
            kind: NoticeKind::Done,
            auto_hide: Some(Duration::from_secs(done_toast_secs)),
            backend: None,
            conversation_id: Some(session_id.clone()),
        }),
        SessionEvent::Working { .. } | SessionEvent::Removed { .. } => None,
    }
}

/// 跨后端 Bot 提醒条的唯一键（去重与收起共用）。
pub(crate) fn bot_notice_key(backend: BackendId, bot_id: &str) -> String {
    format!("{backend}:{bot_id}")
}

/// 把 `BotEvent::StatusChanged` 变成提醒条内容：仅 `NeedsInput` / `Error` / `Done` 会提醒。
pub(crate) fn notice_from_bot(
    backend: BackendId,
    bot_name: &str,
    bot_id: &str,
    conversation_id: Option<&str>,
    state: BotRunState,
    summary: &str,
    done_toast_secs: u64,
) -> Option<Notice> {
    let title = non_empty(bot_name).unwrap_or_else(|| display_title(None, bot_id));
    let session_id = bot_notice_key(backend, bot_id);
    let conversation_id = conversation_id.map(str::to_owned);
    match state {
        BotRunState::NeedsInput => Some(Notice {
            session_id,
            title,
            status: crate::backend_runtime::sanitize_bot_toast_summary(summary)
                .unwrap_or_else(|| i18n::t("wt.toast.status_needs_input")),
            kind: NoticeKind::NeedsInput,
            auto_hide: None,
            backend: Some(backend),
            conversation_id,
        }),
        BotRunState::Error => Some(Notice {
            session_id,
            title,
            status: crate::backend_runtime::sanitize_bot_toast_summary(summary)
                .unwrap_or_else(|| i18n::t("wt.toast.status_error")),
            kind: NoticeKind::Error,
            auto_hide: None,
            backend: Some(backend),
            conversation_id,
        }),
        BotRunState::Done => (done_toast_secs > 0).then(|| Notice {
            session_id,
            title,
            status: i18n::t("wt.toast.status_done"),
            kind: NoticeKind::Done,
            auto_hide: Some(Duration::from_secs(done_toast_secs)),
            backend: Some(backend),
            conversation_id,
        }),
        BotRunState::Working | BotRunState::Idle => None,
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

/// 悬停暂停后剩余的自动隐藏时长：到点或过期时钳到零。
pub(super) fn remaining_at(deadline: Instant, now: Instant) -> Duration {
    deadline.saturating_duration_since(now)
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
            kind: NoticeKind::Info,
            auto_hide: Some(Duration::from_secs(10)),
            backend: None,
            conversation_id: None,
        });
    }

    /// 跨后端 Bot 状态提醒：收走同 Bot 旧提醒后按新状态弹出。
    pub(crate) fn show_bot_notice(&self, notice: &Notice) {
        if notice.kind != NoticeKind::Done {
            self.dismiss(&notice.session_id);
        }
        self.show_toast(notice);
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
    accent: Box,
    title: Label,
    badge: Label,
    status: Label,
    actions: Actions,
    /// 当前显示的那条提醒；`None` 表示没显示。
    current: RefCell<Option<Notice>>,
    /// 等待回答/出错这类粘滞提醒的队列，最后一条是当前显示的（若有）。
    /// `Done` 这类会自动消失的提醒不会顶掉它们。
    sticky: RefCell<Vec<Notice>>,
    /// 最近一次显示的位置：关掉一条粘滞提醒后，下一条还在原地弹出。
    last_at: Cell<(i32, i32)>,
    /// 每次显示/隐藏都加一，旧的自动隐藏计时器发现代数不对就什么也不做。
    generation: Cell<u64>,
    /// 鼠标悬停在提醒条上：暂停自动隐藏倒计时。
    hovered: Cell<bool>,
    /// 暂停时剩下的自动隐藏时长；`None` 表示当前没有自动隐藏。
    remaining: Cell<Option<Duration>>,
    /// 正在运行的自动隐藏到期时刻；暂停时为 `None`。
    deadline: Cell<Option<Instant>>,
}

impl Toast {
    pub(super) fn new(application: &gtk4::Application, actions: Actions) -> Rc<Self> {
        crate::style::install_shared();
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
        let accent = Box::new(Orientation::Vertical, 0);
        accent.add_css_class("dsh-toast-accent");
        accent.set_valign(Align::Fill);
        accent.set_hexpand(false);
        accent.set_can_target(false);

        let text_box = Box::new(Orientation::Vertical, 1);
        text_box.set_hexpand(true);
        text_box.set_valign(Align::Center);
        let title_row = Box::new(Orientation::Horizontal, 6);
        let title = Label::new(None);
        title.add_css_class("dsh-toast-title");
        title.set_xalign(0.0);
        title.set_halign(Align::Fill);
        title.set_hexpand(true);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        // 上限按中文字符的宽度留够：再长就省略，窗口宽度固定在 [SIZE]。
        title.set_max_width_chars(14);
        let badge = Label::new(None);
        badge.add_css_class("dsh-toast-badge");
        badge.set_valign(Align::Center);
        badge.set_visible(false);
        title_row.append(&title);
        title_row.append(&badge);
        let status = Label::new(None);
        status.add_css_class("dsh-toast-status");
        status.set_xalign(0.0);
        status.set_halign(Align::Fill);
        status.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status.set_max_width_chars(16);
        text_box.append(&title_row);
        text_box.append(&status);

        let close = icons::icon_button(
            Icon::Close,
            14,
            &i18n::t("wt.toast.close_tooltip"),
            "dsh-toast-close",
        );
        close.set_valign(Align::Center);
        card.append(&accent);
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
            {
                let motion = EventControllerMotion::new();
                {
                    let weak = weak.clone();
                    motion.connect_enter(move |_, _, _| {
                        if let Some(toast) = weak.upgrade() {
                            toast.hover_enter();
                        }
                    });
                }
                {
                    let weak = weak.clone();
                    motion.connect_leave(move |_| {
                        if let Some(toast) = weak.upgrade() {
                            toast.hover_leave();
                        }
                    });
                }
                card.add_controller(motion);
            }
            Self {
                window,
                accent,
                title,
                badge,
                status,
                actions,
                current: RefCell::new(None),
                sticky: RefCell::new(Vec::new()),
                last_at: Cell::new((0, 0)),
                generation: Cell::new(0),
                hovered: Cell::new(false),
                remaining: Cell::new(None),
                deadline: Cell::new(None),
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
            enqueue_sticky(&mut sticky, notice);
        }
        self.display(notice, at);
    }

    fn display(self: &Rc<Self>, notice: &Notice, at: (i32, i32)) {
        for class in [
            NoticeKind::NeedsInput.css_class(),
            NoticeKind::Error.css_class(),
            NoticeKind::Done.css_class(),
            NoticeKind::Info.css_class(),
        ] {
            self.accent.remove_css_class(class);
        }
        self.accent.add_css_class(notice.kind.css_class());
        self.title.set_label(&notice.title);
        self.status.set_label(&notice.status);
        let queued = if notice.auto_hide.is_none() {
            self.sticky.borrow().len().saturating_sub(1)
        } else {
            0
        };
        if queued > 0 {
            self.badge.set_label(&format!("+{}", queued));
            self.badge.set_visible(true);
        } else {
            self.badge.set_label("");
            self.badge.set_visible(false);
        }
        *self.current.borrow_mut() = Some(notice.clone());
        self.window.set_margin(Edge::Left, at.0);
        self.window.set_margin(Edge::Top, at.1);
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        self.deadline.set(None);
        self.remaining.set(None);
        self.window.present();
        if let Some(delay) = notice.auto_hide {
            self.remaining.set(Some(delay));
            if self.hovered.get() {
                return;
            }
            self.deadline.set(Some(Instant::now() + delay));
            self.schedule_auto_hide(generation, delay);
        }
    }

    fn schedule_auto_hide(self: &Rc<Self>, generation: u64, delay: Duration) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(delay, move || {
            if let Some(toast) = weak.upgrade() {
                if toast.generation.get() == generation && !toast.hovered.get() {
                    toast.hide();
                }
            }
        });
    }

    fn hover_enter(self: &Rc<Self>) {
        if self.hovered.get() {
            return;
        }
        self.hovered.set(true);
        if let Some(deadline) = self.deadline.get() {
            let remaining = remaining_at(deadline, Instant::now());
            self.deadline.set(None);
            self.remaining.set(Some(remaining));
            self.generation.set(self.generation.get().wrapping_add(1));
        }
    }

    fn hover_leave(self: &Rc<Self>) {
        if !self.hovered.get() {
            return;
        }
        self.hovered.set(false);
        if let Some(remaining) = self.remaining.get() {
            let now = Instant::now();
            self.deadline.set(Some(now + remaining));
            let generation = self.generation.get();
            self.schedule_auto_hide(generation, remaining);
        }
    }

    /// 只收起当前窗口（自动隐藏到点）；粘滞队列不动。
    pub(super) fn hide(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.hovered.set(false);
        self.remaining.set(None);
        self.deadline.set(None);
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
        let notice = self.current.borrow().clone();
        if let Some(notice) = notice.filter(|notice| !notice.session_id.is_empty()) {
            let backend = notice.backend.unwrap_or(BackendId::Dsh);
            let target = notice.conversation_id.map_or_else(
                || BackendWindowTarget::main(backend),
                |conversation_id| BackendWindowTarget::conversation(backend, conversation_id),
            );
            (self.actions.open_backend_window)(target);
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
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bot_notice_key, enqueue_sticky, notice, notice_from_bot, place, remaining_at, Notice,
        NoticeKind, MAX_STICKY_NOTICES, SIZE,
    };
    use crate::dsh_client::SessionEvent;
    use crate::i18n;
    use bot_glance_core::backend::{BackendId, BotRunState};
    use std::time::{Duration, Instant};

    fn needs_input(title: Option<&str>, summary: &str) -> SessionEvent {
        SessionEvent::NeedsInput {
            session_id: "session-1234567890".to_owned(),
            title: title.map(str::to_owned),
            summary: summary.to_owned(),
        }
    }

    /// `BotEvent::StatusChanged` 映射：仅 NeedsInput/Error/Done 弹提醒，Alma 携带后端与线程 id。
    #[test]
    fn bot_status_notices_cover_reminders_and_ignore_working_or_idle() {
        assert!(notice_from_bot(
            BackendId::Alma,
            "小帮手",
            "helper",
            Some("thread-9"),
            BotRunState::Working,
            "working",
            6
        )
        .is_none());
        assert!(notice_from_bot(
            BackendId::Alma,
            "小帮手",
            "helper",
            None,
            BotRunState::Idle,
            "",
            6
        )
        .is_none());

        let waiting = notice_from_bot(
            BackendId::Alma,
            "小帮手",
            "helper",
            Some("thread-9"),
            BotRunState::NeedsInput,
            "选哪个方案？",
            6,
        )
        .expect("needs-input notice");
        assert_eq!(
            waiting.session_id,
            bot_notice_key(BackendId::Alma, "helper")
        );
        assert_eq!(waiting.title, "小帮手");
        assert_eq!(waiting.status, "选哪个方案？");
        assert_eq!(waiting.kind, NoticeKind::NeedsInput);
        assert_eq!(waiting.backend, Some(BackendId::Alma));
        assert_eq!(waiting.conversation_id.as_deref(), Some("thread-9"));
        assert_eq!(waiting.auto_hide, None);

        let error = notice_from_bot(
            BackendId::Alma,
            " ",
            "helper",
            None,
            BotRunState::Error,
            "",
            6,
        )
        .expect("error notice");
        assert_eq!(error.title, "helper");
        assert_eq!(error.status, i18n::t("wt.toast.status_error"));
        assert_eq!(error.kind, NoticeKind::Error);

        let done = notice_from_bot(
            BackendId::Alma,
            "小帮手",
            "helper",
            None,
            BotRunState::Done,
            "done",
            6,
        )
        .expect("done notice");
        assert_eq!(done.status, i18n::t("wt.toast.status_done"));
        assert_eq!(done.auto_hide, Some(Duration::from_secs(6)));
        assert!(notice_from_bot(
            BackendId::Alma,
            "小帮手",
            "helper",
            None,
            BotRunState::Done,
            "done",
            0
        )
        .is_none());
    }

    #[test]
    fn notices_carry_the_title_and_short_status() {
        let waiting = notice(&needs_input(Some("修个 bug"), "用哪个方案？"), 6).unwrap();
        assert_eq!(waiting.title, "修个 bug");
        assert_eq!(waiting.status, "用哪个方案？");
        assert_eq!(waiting.kind, NoticeKind::NeedsInput);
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
        assert_eq!(error.kind, NoticeKind::Error);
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
        assert_eq!(done.kind, NoticeKind::Done);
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
    fn hover_pause_keeps_only_the_time_that_was_left() {
        let now = Instant::now();
        let deadline = now + Duration::from_millis(2500);
        assert_eq!(
            remaining_at(deadline, now + Duration::from_millis(1000)),
            Duration::from_millis(1500)
        );
        assert_eq!(
            remaining_at(deadline, now + Duration::from_millis(4000)),
            Duration::ZERO
        );
    }

    #[test]
    fn sticky_queue_caps_oldest_notices_beyond_limit() {
        let make = |id: usize| Notice {
            session_id: format!("s-{id}"),
            title: format!("t-{id}"),
            status: "waiting".to_owned(),
            kind: NoticeKind::NeedsInput,
            auto_hide: None,
            backend: None,
            conversation_id: None,
        };
        let mut sticky = Vec::new();
        for id in 0..(MAX_STICKY_NOTICES + 4) {
            enqueue_sticky(&mut sticky, &make(id));
        }
        assert_eq!(sticky.len(), MAX_STICKY_NOTICES);
        assert_eq!(sticky.first().expect("oldest kept").session_id, "s-4");
        assert_eq!(
            sticky.last().expect("newest").session_id,
            format!("s-{}", MAX_STICKY_NOTICES + 3)
        );
        // 同 session 重入只保留一条并移到队尾，不占新格。
        let repeat = make(4);
        enqueue_sticky(&mut sticky, &repeat);
        assert_eq!(sticky.len(), MAX_STICKY_NOTICES);
        assert_eq!(sticky.last().expect("moved to tail").session_id, "s-4");
    }

    #[test]
    fn the_toast_uses_the_shared_stylesheet_with_a_status_accent() {
        let sheet = crate::style::shared_css();
        for needle in [
            "window.dsh-toast-window",
            ".dsh-toast-card",
            ".dsh-toast-accent",
            ".dsh-toast-badge",
            "is-needs-input",
            "is-error",
            "is-done",
            "is-info",
            ".dsh-toast-close",
            "prefers-color-scheme: dark",
        ] {
            assert!(sheet.contains(needle), "missing shared CSS rule: {needle}");
        }
    }
}

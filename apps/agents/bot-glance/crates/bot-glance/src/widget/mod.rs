//! 原生桌宠悬浮窗：layer-shell 徽章，显示连接桥与会话的状态，长按可拖，右键有菜单。

mod big_bang;
mod drag;
mod pill;
mod prompt_panel;
mod toast;

pub(crate) use big_bang::read_selection;
pub(crate) use prompt_panel::PromptHost;
pub(crate) use toast::{bot_notice_key, notice_from_bot as toast_notice_from_bot, ToastHost};

/// 给桌宠命中区复用文件拖放能力（与徽章/面板同一实现）。
#[allow(
    dead_code,
    reason = "保留给现有文件拖放调用方的兼容 API；当前调用点改用 install_smart_drop"
)]
pub(crate) fn install_file_drop(
    target: &impl gtk4::prelude::IsA<gtk4::Widget>,
    on_paths: impl Fn(Vec<PathBuf>) + 'static,
) {
    drag::install_file_drop(target, on_paths);
}

/// 同时接受文件与纯文本的拖放（文件进快捷输入，纯文本按长度分流给大爆炸或快捷输入）。
pub(crate) fn install_smart_drop(
    target: &impl gtk4::prelude::IsA<gtk4::Widget>,
    on_files: impl Fn(Vec<PathBuf>) + 'static,
    on_text: impl Fn(String) + 'static,
) {
    drag::install_smart_drop(target, on_files, on_text);
}

/// 纯文本落点判断：多词/较长/含换行且非纯 URL 交给大爆炸，其余进快捷输入。
pub(crate) fn text_prefers_big_bang(text: &str) -> bool {
    drag::text_prefers_big_bang(text)
}

use crate::backend_runtime::{PromptTarget, PromptTargetState};
use crate::config::{self, WidgetConfig};
use crate::displays::{self, MonitorInfo, MonitorTracker};
use crate::dsh_client::SessionEvent;
use crate::i18n;
use crate::pet::geometry::displays as gd;
use crate::pet::geometry::Rect;
use crate::window_router::BackendWindowTarget;
use crate::window_types::BridgeSnapshot;
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState, PetAction};
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// 悬浮窗在合成器里的名字，niri 的 layer 规则可以按它匹配。
const NAMESPACE: &str = "bot-glance-widget";

/// 第一次启动时离屏幕右下角的距离。
const EDGE_MARGIN: i32 = 24;

/// 会话完成后翠绿高亮停留的时间。
const DONE_HIGHLIGHT: Duration = Duration::from_secs(3);

/// 快捷输入提交回调（文本 + 附件路径）。
pub type SubmitPromptFn = Rc<dyn Fn(String, Vec<std::path::PathBuf>) -> Result<(), String>>;
/// 带多 Bot 目标的快捷输入提交回调。
pub type SubmitTargetedPromptFn =
    Rc<dyn Fn(String, Vec<std::path::PathBuf>, PromptTarget) -> Result<(), String>>;
/// 静默刷新 Bot 列表完成后的 UI 回调。
pub type TargetRefreshDone = Rc<dyn Fn()>;
/// 静默刷新 Bot 列表回调。
pub type RefreshPromptTargetsFn = Rc<dyn Fn(TargetRefreshDone)>;

/// 右键菜单里要交给应用层去做的事：它才知道主窗口与连接桥在哪。
#[derive(Clone)]
pub struct Actions {
    pub open_main: Rc<dyn Fn()>,
    pub reconnect: Rc<dyn Fn()>,
    /// 快捷提示词：文本 + 拖入的本地文件，按当前选中目标发送；真正的结果由异步回执回来
    /// （`Widget::on_prompt_submitted` / `on_prompt_failed`）。
    pub submit_prompt: SubmitPromptFn,
    /// 带显式多 Bot 目标的快捷提示词提交（Quick Prompt 芯片选择）。
    pub submit_targeted_prompt: SubmitTargetedPromptFn,
    /// 清除当前绑定会话，下一条快捷输入将新建会话。
    pub new_chat: Rc<dyn Fn()>,
    /// 当前是否绑定了 DS-Bot；绑定后会话由 DS-Bot 管理，界面不再提供「新建对话」。
    pub ds_bot_bound: Rc<dyn Fn() -> bool>,
    /// 打开原生设置中心。
    pub open_settings: Rc<dyn Fn()>,
    /// 直接打开原生设置中心的后端设置页。
    pub open_settings_backends: Rc<dyn Fn()>,
    /// 配置的 DSH 外部前端是否受支持且 DSH 后端已启用。
    pub dsh_main_available: Rc<dyn Fn() -> bool>,
    /// 某后端是否有可用桌面窗口 launcher。
    pub backend_window_available: Rc<dyn Fn(BackendId) -> bool>,
    /// 通过统一目标路由器打开后端窗口。
    pub open_backend_window: Rc<dyn Fn(BackendWindowTarget)>,
    /// DSH 后端开关是否启用（徽章按它决定是否呈现 DSH 连接态）。
    pub dsh_backend_enabled: Rc<dyn Fn() -> bool>,
    /// Quick Prompt 目标状态（已启用后端、Bot 列表与当前选中目标）。
    pub prompt_target_state: Rc<dyn Fn() -> PromptTargetState>,
    /// 切换 Quick Prompt 目标。
    pub select_prompt_target: Rc<dyn Fn(PromptTarget)>,
    /// 静默刷新已启用后端的 Bot 列表，并在完成后回调 UI 更新下拉项。
    pub refresh_prompt_targets: RefreshPromptTargetsFn,
}

impl Actions {
    /// 单测与离线场景使用的空动作集合（调用方只需覆盖关心的字段）。
    pub fn stub() -> Self {
        Self {
            open_main: Rc::new(|| {}),
            reconnect: Rc::new(|| {}),
            submit_prompt: Rc::new(|_, _| Ok(())),
            submit_targeted_prompt: Rc::new(|_, _, _| Ok(())),
            new_chat: Rc::new(|| {}),
            ds_bot_bound: Rc::new(|| false),
            open_settings: Rc::new(|| {}),
            open_settings_backends: Rc::new(|| {}),
            dsh_main_available: Rc::new(|| false),
            backend_window_available: Rc::new(|_| false),
            open_backend_window: Rc::new(|_| {}),
            dsh_backend_enabled: Rc::new(|| false),
            prompt_target_state: Rc::new(PromptTargetState::default),
            select_prompt_target: Rc::new(|_| {}),
            refresh_prompt_targets: Rc::new(|done| done()),
        }
    }
}

/// 单个会话最近一次报告的状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Session {
    Working,
    NeedsInput,
    Error,
    Done,
}

/// 常驻的悬浮徽章。
pub struct Widget {
    window: gtk4::Window,
    pill: pill::Pill,
    config: RefCell<WidgetConfig>,
    actions: Actions,
    application: gtk4::Application,
    /// 徽章、面板与提醒条的样式都挂在这一张表上；热重载时重设它的数据。
    provider: gtk4::CssProvider,
    position: Cell<drag::Position>,
    /// 显示器逻辑尺寸兜底；无 GDK monitor 时作为单屏区域尺寸。
    screen: Cell<(i32, i32)>,
    infos: RefCell<Vec<MonitorInfo>>,
    monitor_key: RefCell<Option<String>>,
    /// 当前绑定显示器的全局原点，用于把全局徽章位置换算成窗口局部 margin。
    bound_origin: Cell<(i32, i32)>,
    _monitor_tracker: Option<Rc<MonitorTracker>>,
    bridge: RefCell<BridgeSnapshot>,
    sessions: RefCell<HashMap<String, Session>>,
    /// 统一 `BotEvent::StatusChanged` 维护的跨后端 Bot 状态（键：后端 + bot_id）。
    bot_states: RefCell<HashMap<(BackendId, String), BotRunState>>,
    /// 事件携带的可读标题（如 Alma 线程标题），供 Tooltip 在缺少 Bot 档案时回退。
    bot_titles: RefCell<HashMap<(BackendId, String), String>>,
    /// 翠绿高亮到这个时刻为止。
    done_until: RefCell<Option<Instant>>,
    /// 长按拖动的接线状态：拖动手势要回调悬浮窗，所以得先有悬浮窗、再装它。
    drag: OnceCell<Rc<drag::State>>,
    /// 快捷提示词面板宿主与提醒条宿主共用实现，面板惰性创建、提醒条首次事件时惰性创建。
    prompt: RefCell<Option<Rc<prompt_panel::PromptHost>>>,
    toast: RefCell<Option<Rc<toast::ToastHost>>>,
}

impl Widget {
    /// 创建并显示悬浮窗。
    pub fn new(
        application: &gtk4::Application,
        config: &WidgetConfig,
        screen: (i32, i32),
        actions: Actions,
    ) -> Rc<Self> {
        let size = pill::size(config);
        let infos = displays::enumerate_monitors();
        let entries = badge_entries(&infos, screen);
        // 配置里存着上一次的位置就用它（带 monitor 键按显示器局部坐标，无键兼容旧全局坐标）；没存过（-1）放右下角。
        let (init_index, position) = gd::badge_position(
            &entries,
            config.monitor.as_deref(),
            config.pos_x,
            config.pos_y,
            size,
            EDGE_MARGIN,
        )
        .unwrap_or((0, default_position(screen, size)));
        let bound_origin = infos
            .get(init_index)
            .map_or((0, 0), |info| (info.geometry.0, info.geometry.1));
        let initial_monitor_key = infos.get(init_index).map(|info| info.key.clone());

        crate::style::install_shared();
        let pill = pill::Pill::new(config);
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&style(config));
        crate::style::install(&provider, "widget style");
        let window = gtk4::Window::new();
        window.set_title(Some(&i18n::t("wt.widget.window_title")));
        window.set_default_size(size, size);
        window.set_decorated(false);
        window.set_resizable(false);
        // 窗口层透明，徽章自己半透明：样式表靠这个类找到窗口。不施加毛玻璃。
        window.add_css_class("dsh-widget");
        // 这些都得在窗口 realize 之前定下来。
        let shown_layer = layer(&config.layer);
        let shown_layer_name = if shown_layer == Layer::Overlay {
            "overlay"
        } else {
            "top"
        };
        window.init_layer_shell();
        window.set_layer(shown_layer);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        // 绝不抢键盘焦点。
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        if let Some(info) = infos.get(init_index) {
            window.set_monitor(Some(&info.monitor));
        }
        window.set_margin(Edge::Left, position.0 - bound_origin.0);
        window.set_margin(Edge::Top, position.1 - bound_origin.1);
        window.set_child(Some(&pill.widget));

        let monitor_tracker = MonitorTracker::new();
        let widget = Rc::new(Self {
            window: window.clone(),
            pill,
            config: RefCell::new(config.clone()),
            actions,
            application: application.clone(),
            provider,
            position: Cell::new(position),
            screen: Cell::new(screen),
            infos: RefCell::new(infos),
            monitor_key: RefCell::new(initial_monitor_key),
            bound_origin: Cell::new(bound_origin),
            _monitor_tracker: monitor_tracker.clone(),
            bridge: RefCell::new(BridgeSnapshot::Connecting { attempt: 0 }),
            sessions: RefCell::new(HashMap::new()),
            bot_states: RefCell::new(HashMap::new()),
            bot_titles: RefCell::new(HashMap::new()),
            done_until: RefCell::new(None),
            drag: OnceCell::new(),
            prompt: RefCell::new(None),
            toast: RefCell::new(None),
        });
        if let Some(tracker) = &monitor_tracker {
            let weak = Rc::downgrade(&widget);
            tracker.on_changed(move |infos| {
                if let Some(widget) = weak.upgrade() {
                    widget.handle_monitors_changed(infos);
                }
            });
        }
        {
            let weak = Rc::downgrade(&widget);
            let anchor = Rc::new(move || {
                weak.upgrade().map_or((0, 0, 52, 52), |widget| {
                    let (x, y) = widget.position.get();
                    let size = widget.size();
                    (x, y, size, size)
                })
            });
            *widget.prompt.borrow_mut() = Some(prompt_panel::PromptHost::new(
                application,
                widget.actions.clone(),
                anchor,
            ));
        }

        install_menu(
            &window,
            &widget.pill,
            &widget.actions,
            Rc::downgrade(&widget),
            application,
        );
        let _ = widget.drag.set(drag::install(
            &window,
            &widget.pill.widget,
            config.long_press_ms,
            Rc::new(DragHost(Rc::downgrade(&widget))),
        ));
        {
            let weak = Rc::downgrade(&widget);
            drag::install_smart_drop(
                &widget.pill.widget,
                {
                    let weak = weak.clone();
                    move |paths| {
                        if let Some(widget) = weak.upgrade() {
                            widget.add_prompt_paths(paths);
                        }
                    }
                },
                move |text| {
                    if let Some(widget) = weak.upgrade() {
                        widget.handle_text_drop(text);
                    }
                },
            );
            let weak = Rc::downgrade(&widget);
            let middle = gtk4::GestureClick::new();
            middle.set_button(2);
            middle.connect_released(move |_, _, _, _| {
                if let Some(widget) = weak.upgrade() {
                    widget.open_big_bang_from_selection();
                }
            });
            widget.pill.widget.add_controller(middle);
        }

        // 徽章建出来是空闲的样子：桥已经在连了，先按真实状态画一次。
        widget.refresh();
        application.add_window(&window);
        window.present();
        log::info!(
            "widget: shown at ({}, {}) on the {} layer, {}x{}",
            position.0,
            position.1,
            shown_layer_name,
            size,
            size
        );
        widget
    }

    /// 连接桥事件统一入口（Status / Session / Prompt*）；Work 事件属于桌宠动画驱动。
    pub fn on_bridge_event(self: &Rc<Self>, event: &crate::dsh_client::BridgeEvent) {
        use crate::dsh_client::BridgeEvent;
        match event {
            BridgeEvent::Status(status) => self.on_bridge_status(&BridgeSnapshot::from(status)),
            BridgeEvent::Session(session) => self.on_session_event(session),
            BridgeEvent::PromptSubmitted { .. } => self.on_prompt_submitted(),
            BridgeEvent::PromptFailed { error } => {
                let reason = error.render(i18n::active());
                self.on_prompt_failed(&reason);
            }
            BridgeEvent::Work(_) => {}
        }
    }

    /// 连接桥的状态变了。
    pub fn on_bridge_status(&self, status: &BridgeSnapshot) {
        let was_connected = matches!(&*self.bridge.borrow(), BridgeSnapshot::Connected);
        if matches!(status, BridgeSnapshot::Connected) && !was_connected {
            // 桥重连后会话表从头来过：快照只补运行中的会话，旧会话的状态不能留在徽章上，
            // 旧会话弹出来的提醒条也一并收走。
            self.sessions.borrow_mut().clear();
            if let Some(host) = self.toast.borrow().as_ref() {
                host.dismiss_backend(BackendId::Dsh);
            }
        }
        *self.bridge.borrow_mut() = status.clone();
        self.refresh();
    }

    /// 首次连上后的操作提示：在徽章旁弹一张自动淡出的卡片。
    pub fn show_hint(self: &Rc<Self>, title: &str, status: &str) -> bool {
        let host = self.toast_host();
        host.show_hint(title, status);
        true
    }

    /// 某个会话的状态变了。
    pub fn on_session_event(self: &Rc<Self>, event: &SessionEvent) {
        if let SessionEvent::Removed { session_id } = event {
            self.sessions.borrow_mut().remove(session_id);
            if let Some(host) = self.toast.borrow().as_ref() {
                host.dismiss(session_id);
            }
            self.refresh();
            return;
        }
        let session = match event {
            SessionEvent::Working { .. } => Session::Working,
            SessionEvent::NeedsInput { .. } => Session::NeedsInput,
            SessionEvent::Error { .. } => Session::Error,
            SessionEvent::Done { .. } => Session::Done,
            SessionEvent::Removed { .. } => unreachable!("handled above"),
        };
        self.sessions
            .borrow_mut()
            .insert(event.session_id().to_owned(), session);
        if session == Session::Done {
            // 高亮只停一会儿：到点换回那时该有的样子。计时器只拿弱引用，攥不住悬浮窗。
            *self.done_until.borrow_mut() = Some(Instant::now() + DONE_HIGHLIGHT);
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(DONE_HIGHLIGHT, move || {
                if let Some(widget) = weak.upgrade() {
                    widget.refresh();
                }
            });
        }
        // 会话重新开始跑或完成了：它之前「等你回答」的粘滞提醒不再成立，先收走再按新事件弹。
        let host = self.toast_host();
        host.on_session_event(event, self.config.borrow().done_toast_secs);
        self.refresh();
    }

    /// 统一 `BotEvent` 入口：跨后端状态驱动徽章视觉、Tooltip 与提醒条。
    pub fn on_bot_event(self: &Rc<Self>, event: &BotEvent) {
        match event {
            BotEvent::StatusChanged {
                backend,
                bot_id,
                state,
                summary,
                title,
                ..
            } => {
                let key = (*backend, bot_id.clone());
                let notice_key = bot_notice_key(*backend, bot_id);
                let host = self.toast_host();
                if *state == BotRunState::Idle {
                    self.bot_states.borrow_mut().remove(&key);
                    self.bot_titles.borrow_mut().remove(&key);
                    host.dismiss(&notice_key);
                } else {
                    self.bot_states.borrow_mut().insert(key.clone(), *state);
                    match title
                        .as_deref()
                        .map(str::trim)
                        .filter(|title| !title.is_empty())
                    {
                        Some(title) => {
                            self.bot_titles.borrow_mut().insert(key, title.to_owned());
                        }
                        None => {
                            self.bot_titles.borrow_mut().remove(&key);
                        }
                    }
                    let bot = crate::backend_runtime::EventBot::lookup(*backend, bot_id)
                        .with_title(title.as_deref());
                    if let Some(notice) = toast::notice_from_bot(
                        *backend,
                        &bot.name(),
                        bot_id,
                        bot.conversation().as_deref(),
                        *state,
                        summary,
                        self.config.borrow().done_toast_secs,
                    ) {
                        host.show_bot_notice(&notice);
                    }
                    if *state == BotRunState::Done {
                        *self.done_until.borrow_mut() = Some(Instant::now() + DONE_HIGHLIGHT);
                        let weak = Rc::downgrade(self);
                        glib::timeout_add_local_once(DONE_HIGHLIGHT, move || {
                            if let Some(widget) = weak.upgrade() {
                                widget.refresh();
                            }
                        });
                    }
                }
                self.refresh();
            }
            BotEvent::PetDirective(action) => match action {
                PetAction::Say { text } | PetAction::Remind { text, .. } => {
                    let host = self.toast_host();
                    let title = i18n::t("common.backend_notice_title");
                    host.show_hint(&title, text);
                }
                PetAction::Emote { .. } => {}
            },
            BotEvent::StreamDelta { .. } | BotEvent::ActionRequired(_) => {}
        }
    }

    /// 后端被关闭：收起它留下的状态、粘滞提醒条与运行计数。
    pub fn on_backend_disabled(&self, backend: BackendId) {
        self.bot_states
            .borrow_mut()
            .retain(|(candidate, _), _| *candidate != backend);
        self.bot_titles
            .borrow_mut()
            .retain(|(candidate, _), _| *candidate != backend);
        if let Some(host) = self.toast.borrow().as_ref() {
            host.dismiss_backend(backend);
        }
        if backend == BackendId::Dsh {
            self.sessions.borrow_mut().clear();
            *self.bridge.borrow_mut() = BridgeSnapshot::Connecting { attempt: 0 };
        }
        self.refresh();
    }

    /// 跨后端提示（Alma 激活结果等）：以提醒条呈现。
    pub fn announce(self: &Rc<Self>, text: &str) -> bool {
        let host = self.toast_host();
        let title = i18n::t("common.backend_notice_title");
        host.show_hint(&title, text);
        true
    }

    /// 回到右下角，并记住。
    pub fn reset_position(&self) {
        let entries = badge_entries(&self.infos.borrow(), self.screen.get());
        let current_key = self.monitor_key.borrow().clone();
        let key = current_key
            .as_deref()
            .filter(|key| entries.iter().any(|entry| entry.key == *key));
        let target = gd::badge_position(&entries, key, -1, -1, self.size(), EDGE_MARGIN)
            .map(|(_, g)| g)
            .unwrap_or_else(|| default_position(self.screen.get(), self.size()));
        self.settle(target);
    }

    /// 配置热重载：把能立即生效的字段应用到运行中的悬浮窗（见 SPEC §4.6）。
    /// `enabled`/`layer` 不在其中，重启才生效。
    pub fn apply_config(&self, config: &WidgetConfig) {
        let previous = self.config.borrow().clone();
        let size = pill::size(config);
        self.provider.load_from_string(&style(config));
        self.window.set_default_size(size, size);
        if previous.icon_path != config.icon_path {
            self.pill.set_icon(&config.icon_path);
        }
        if previous.long_press_ms != config.long_press_ms {
            if let Some(drag) = self.drag.get() {
                drag.set_long_press_ms(config.long_press_ms);
            }
        }
        // 配置里存了位置就去那里，没存（-1）就留在原地；都按所在显示器区域夹取。
        let entries = badge_entries(&self.infos.borrow(), self.screen.get());
        let target = if config.pos_x >= 0 && config.pos_y >= 0 {
            gd::badge_position(
                &entries,
                config.monitor.as_deref(),
                config.pos_x,
                config.pos_y,
                size,
                EDGE_MARGIN,
            )
            .map(|(_, g)| g)
            .unwrap_or(self.position.get())
        } else {
            self.position.get()
        };
        let position = self.snap_to_monitor(target);
        self.place(position);
        *self.config.borrow_mut() = config.clone();
        self.window.queue_draw();
        log::debug!(
            "widget: configuration applied (size={}, opacity={}, icon={:?}, position=({}, {}))",
            config.size,
            config.opacity,
            config.icon_path,
            position.0,
            position.1
        );
    }

    /// 左键短按与 `--toggle-prompt`：展开/收起快捷提示词面板。
    pub fn toggle_prompt(&self) {
        if let Some(host) = self.prompt.borrow().as_ref() {
            let host = Rc::clone(host);
            host.toggle();
        }
    }

    /// 连接桥回执：快捷提示词已发出并建好会话。面板清空输入并收起。
    pub fn on_prompt_submitted(&self) {
        if let Some(host) = self.prompt.borrow().as_ref() {
            host.on_prompt_submitted();
        }
    }

    /// 连接桥回执：快捷提示词没发出去。保留输入并在面板上显示原因；面板收起时重新展开。
    pub fn on_prompt_failed(&self, reason: &str) {
        if let Some(host) = self.prompt.borrow().as_ref() {
            host.on_prompt_failed(reason);
        }
    }

    /// 拖入文件：路径进同一个标签条，面板自动展开并聚焦输入。
    fn add_prompt_paths(&self, paths: Vec<PathBuf>) {
        if let Some(host) = self.prompt.borrow().as_ref() {
            let host = Rc::clone(host);
            host.show_with_paths(paths);
        }
    }

    fn handle_text_drop(&self, text: String) {
        if text_prefers_big_bang(&text) {
            self.open_big_bang(text);
        } else {
            self.show_prompt_text(&text);
        }
    }

    fn show_prompt_text(&self, text: &str) {
        if let Some(host) = self.prompt.borrow().as_ref().cloned() {
            host.show_with_text(text);
        }
    }

    /// 请求带着指定文本打开大爆炸弹窗。
    pub(crate) fn open_big_bang(&self, text: String) {
        if let Some(host) = self.prompt.borrow().as_ref().cloned() {
            host.open_big_bang(text);
        }
    }

    /// 读取当前选区/剪贴板并打开大爆炸弹窗。
    pub(crate) fn open_big_bang_from_selection(&self) {
        if let Some(host) = self.prompt.borrow().as_ref().cloned() {
            host.open_big_bang_from_selection();
        }
    }

    fn toast_host(self: &Rc<Self>) -> Rc<toast::ToastHost> {
        if let Some(host) = self.toast.borrow().as_ref() {
            return Rc::clone(host);
        }
        let weak = Rc::downgrade(self);
        let anchor = Rc::new(move || {
            weak.upgrade().map_or((0, 0, 52, 52), |widget| {
                let (x, y) = widget.position.get();
                let size = widget.size();
                (x, y, size, size)
            })
        });
        let host = toast::ToastHost::new(&self.application, self.actions.clone(), anchor);
        *self.toast.borrow_mut() = Some(Rc::clone(&host));
        host
    }

    pub fn describe(&self) -> String {
        format!(
            "widget: position=({}, {}) running={} sessions={}",
            self.position.get().0,
            self.position.get().1,
            self.running(),
            self.sessions.borrow().len()
        )
    }

    fn size(&self) -> i32 {
        pill::size(&self.config.borrow())
    }

    fn bounds(&self) -> (drag::Position, drag::Bounds) {
        let entries = badge_entries(&self.infos.borrow(), self.screen.get());
        let (min, max) = gd::badge_bounds_union(&gd::area_rects(&entries), self.size());
        (self.position.get(), drag::Bounds { min, max })
    }

    fn running(&self) -> usize {
        let sessions = self
            .sessions
            .borrow()
            .values()
            .filter(|session| **session == Session::Working)
            .count();
        let bots = self
            .bot_states
            .borrow()
            .values()
            .filter(|state| **state == BotRunState::Working)
            .count();
        sessions + bots
    }

    /// 把桥与会话的状态汇总成徽章此刻的样子，并记下正在跑的会话数。
    fn refresh(&self) {
        let done_fresh = self
            .done_until
            .borrow()
            .is_some_and(|until| until > Instant::now());
        let dsh_enabled = (self.actions.dsh_backend_enabled)();
        let bridge = self.bridge.borrow().clone();
        let bridge = if dsh_enabled {
            &bridge
        } else {
            // DSH 未启用时不让旧连接状态干扰徽章：没有会话就是安静的空闲态。
            &BridgeSnapshot::Connected
        };
        let look = aggregate_with_bots(
            bridge,
            self.sessions.borrow().values().copied(),
            self.bot_states.borrow().values().copied(),
            done_fresh,
        );
        self.pill.set_look(look);
        self.pill.set_running(self.running());
        self.refresh_tooltip();
    }

    /// 把最近的跨后端 Bot 状态写进徽章 Tooltip（带后端与状态文字，不单靠颜色）。
    fn refresh_tooltip(&self) {
        let bot_states = self.bot_states.borrow();
        let bot_titles = self.bot_titles.borrow();
        let text = bot_states.iter().find_map(|((backend, bot_id), state)| {
            let status = match state {
                BotRunState::Working => i18n::t("wt.bot.state_working"),
                BotRunState::NeedsInput => i18n::t("wt.toast.status_needs_input"),
                BotRunState::Done => i18n::t("wt.toast.status_done"),
                BotRunState::Error => i18n::t("wt.toast.status_error"),
                BotRunState::Idle => return None,
            };
            let title = bot_titles.get(&(*backend, bot_id.clone()));
            Some(i18n::t_args(
                "wt.widget.tooltip_bot",
                &[
                    ("backend", &crate::backend_display_name(backend)),
                    (
                        "bot",
                        &crate::backend_runtime::EventBot::lookup(*backend, bot_id)
                            .with_title(title.map(String::as_str))
                            .name(),
                    ),
                    ("status", &status),
                ],
            ))
        });
        self.pill.widget.set_tooltip_text(text.as_deref());
    }

    /// 拖动中的一步。
    /// 把徽章放到全局坐标；拖拽中不切 monitor，按已绑定显示器原点换算局部 margin。
    fn place(&self, to: drag::Position) {
        let (ox, oy) = self.bound_origin.get();
        self.window.set_margin(Edge::Left, to.0 - ox);
        self.window.set_margin(Edge::Top, to.1 - oy);
        self.position.set(to);
    }

    fn bind_index(&self, index: usize) {
        let infos = self.infos.borrow();
        if let Some(info) = infos.get(index) {
            displays::bind_window_monitor(&self.window, Some(&info.monitor));
            self.bound_origin.set((info.geometry.0, info.geometry.1));
            *self.monitor_key.borrow_mut() = Some(info.key.clone());
        } else {
            self.bound_origin.set((0, 0));
            *self.monitor_key.borrow_mut() = None;
        }
    }

    /// 把全局位置夹进其中心所在（或最近）的显示器区域，并把窗口绑定到该显示器。
    fn snap_to_monitor(&self, at: drag::Position) -> drag::Position {
        let entries = badge_entries(&self.infos.borrow(), self.screen.get());
        let size = self.size();
        let cx = f64::from(at.0) + f64::from(size) / 2.0;
        let cy = f64::from(at.1) + f64::from(size) / 2.0;
        let index = gd::monitor_index_for_point(&gd::area_rects(&entries), cx, cy).unwrap_or(0);
        self.bind_index(index);
        gd::clamp_badge_to_area(entries[index].area, at, size)
    }

    fn persist_position(&self) {
        let infos = self.infos.borrow();
        let global = self.position.get();
        let (key, local) = match self
            .monitor_key
            .borrow()
            .as_deref()
            .and_then(|key| infos.iter().find(|info| info.key == key))
        {
            Some(info) => (
                Some(info.key.as_str()),
                gd::badge_local_in_area(info.area(), global),
            ),
            None => (None, global),
        };
        match config::config_path()
            .and_then(|path| config::save_widget_position_on_monitor(path, key, local.0, local.1))
        {
            Ok(()) => {
                let mut config = self.config.borrow_mut();
                config.pos_x = local.0;
                config.pos_y = local.1;
                config.monitor = key.map(str::to_owned);
                log::debug!("widget: position saved at local ({}, {})", local.0, local.1);
            }
            Err(error) => log::warn!("widget position cannot be saved: {error}"),
        }
    }

    fn handle_monitors_changed(&self, infos: &[MonitorInfo]) {
        if infos.is_empty() {
            // 暂时全部显示器拔出时保留已存 monitor key 与位置，等新屏接入再迁移。
            return;
        }
        let prev_entries = badge_entries(&self.infos.borrow(), self.screen.get());
        let prev_key = self.monitor_key.borrow().clone();
        *self.infos.borrow_mut() = infos.to_vec();
        let entries = badge_entries(&self.infos.borrow(), self.screen.get());
        if let Some((index, next)) = gd::badge_relocate(
            &entries,
            &prev_entries,
            prev_key.as_deref(),
            self.position.get(),
            self.size(),
        ) {
            self.bind_index(index);
            self.place(next);
            self.persist_position();
        }
    }

    /// 位置定了：吸附到所在显示器、写入该显示器局部坐标并保存 monitor 键。
    fn settle(&self, at: drag::Position) {
        let at = self.snap_to_monitor(at);
        self.place(at);
        self.persist_position();
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        // 面板与提醒条各自在 Drop 里销毁自己的顶层窗口；先放掉强引用触发它们。
        self.prompt.borrow_mut().take();
        self.toast.borrow_mut().take();
        // GTK 的全局顶层窗口表攥着窗口，只有 destroy 才丢得掉；不显式销毁会连同控件一起泄漏。
        self.window.destroy();
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// 汇总规则：连接断了或有会话出错最要紧，其次是等你回答，再是有活在跑；
/// 没有要紧事时，刚完成的会话亮一小会儿翠绿；连接中呼吸；其余时候安静。
#[cfg(test)]
fn aggregate(
    bridge: &BridgeSnapshot,
    sessions: impl IntoIterator<Item = Session>,
    done_fresh: bool,
) -> pill::Look {
    aggregate_with_bots(bridge, sessions, [], done_fresh)
}

/// 同时汇总 DSH 会话与跨后端 Bot 状态的徽章样子。
fn aggregate_with_bots(
    bridge: &BridgeSnapshot,
    sessions: impl IntoIterator<Item = Session>,
    bot_states: impl IntoIterator<Item = BotRunState>,
    done_fresh: bool,
) -> pill::Look {
    let mut running = false;
    let mut needs_input = false;
    let mut error = false;
    for session in sessions {
        match session {
            Session::Working => running = true,
            Session::NeedsInput => needs_input = true,
            Session::Error => error = true,
            Session::Done => {}
        }
    }
    for state in bot_states {
        match state {
            BotRunState::Working => running = true,
            BotRunState::NeedsInput => needs_input = true,
            BotRunState::Error => error = true,
            BotRunState::Done | BotRunState::Idle => {}
        }
    }
    if matches!(
        bridge,
        BridgeSnapshot::Failed(_) | BridgeSnapshot::NeedsSetup(_)
    ) || error
    {
        pill::Look::Error
    } else if needs_input {
        pill::Look::NeedsInput
    } else if running {
        pill::Look::Working
    } else if done_fresh {
        pill::Look::Done
    } else if matches!(bridge, BridgeSnapshot::Connecting { .. }) {
        pill::Look::Connecting
    } else {
        pill::Look::Idle
    }
}

fn badge_entries(infos: &[MonitorInfo], fallback_screen: (i32, i32)) -> Vec<gd::MonitorArea> {
    if infos.is_empty() {
        return vec![gd::MonitorArea {
            key: String::new(),
            area: Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(fallback_screen.0),
                height: f64::from(fallback_screen.1),
            },
        }];
    }
    displays::monitor_entries(infos)
}

/// 右下角：离右边和底边各留 [`EDGE_MARGIN`]。
fn default_position(screen: (i32, i32), size: i32) -> drag::Position {
    (
        (screen.0 - size - EDGE_MARGIN).max(0),
        (screen.1 - size - EDGE_MARGIN).max(0),
    )
}

/// 窗口左上角可以待的范围。
fn bounds_of(screen: (i32, i32), size: i32) -> drag::Bounds {
    drag::Bounds {
        min: (0, 0),
        max: ((screen.0 - size).max(0), (screen.1 - size).max(0)),
    }
}

fn layer(name: &str) -> Layer {
    match name {
        "overlay" => Layer::Overlay,
        "top" => Layer::Top,
        other => {
            log::warn!("widget.layer = {other:?} is not \"top\" or \"overlay\", using \"top\"");
            Layer::Top
        }
    }
}

/// 拖动手势要悬浮窗做的事。手势的回调活到窗口销毁，所以只拿弱引用，免得把悬浮窗攥住。
struct DragHost(Weak<Widget>);

impl drag::Host for DragHost {
    fn bounds(&self) -> (drag::Position, drag::Bounds) {
        self.0
            .upgrade()
            .map_or(((0, 0), bounds_of((1, 1), 1)), |widget| widget.bounds())
    }

    fn moved(&self, to: drag::Position) {
        if let Some(widget) = self.0.upgrade() {
            widget.place(to);
        }
    }

    fn settled(&self, at: drag::Position) {
        if let Some(widget) = self.0.upgrade() {
            widget.settle(at);
        }
    }

    fn clicked(&self) {
        if let Some(widget) = self.0.upgrade() {
            widget.toggle_prompt();
        }
    }

    fn set_dragging(&self, dragging: bool) {
        if let Some(widget) = self.0.upgrade() {
            widget.pill.set_dragging(dragging);
        }
    }
}

/// 右键菜单模型：DSH 前端项只在外部 frontend 受支持且 DSH 后端启用时出现。
fn build_widget_menu(actions: &Actions) -> gtk4::gio::Menu {
    use gtk4::gio;
    let menu = gio::Menu::new();
    if (actions.dsh_main_available)() {
        menu.append(
            Some(&i18n::t("wt.widget.menu_open_main")),
            Some("widget.open-main"),
        );
    }
    menu.append(
        Some(&i18n::t("wt.prompt.big_bang")),
        Some("widget.big-bang"),
    );
    menu.append(
        Some(&i18n::t("wt.widget.menu_settings")),
        Some("widget.open-settings"),
    );
    menu.append(Some(&i18n::t("wt.widget.menu_reset")), Some("widget.reset"));
    menu.append(
        Some(&i18n::t("wt.widget.menu_reconnect")),
        Some("widget.reconnect"),
    );
    menu.append(Some(&i18n::t("wt.widget.menu_quit")), Some("widget.quit"));
    menu
}

/// 右键菜单：打开主窗口（按条件）、设置中心、重置到右下角、立即重连、退出。
fn install_menu(
    window: &gtk4::Window,
    pill: &pill::Pill,
    actions: &Actions,
    widget: Weak<Widget>,
    application: &gtk4::Application,
) {
    use gtk4::gio;
    let menu = build_widget_menu(actions);

    // 每个菜单项是一个动作：激活时跑一段闭包。
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, run: Rc<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| run());
        group.add_action(&action);
    };
    add("open-main", Rc::clone(&actions.open_main));
    add(
        "big-bang",
        Rc::new({
            let widget = widget.clone();
            move || {
                let widget = widget.clone();
                big_bang::read_selection(move |text| {
                    if let Some(widget) = widget.upgrade() {
                        widget.open_big_bang(text);
                    }
                });
            }
        }),
    );
    add(
        "reset",
        Rc::new({
            let widget = widget.clone();
            move || {
                if let Some(widget) = widget.upgrade() {
                    widget.reset_position();
                }
            }
        }),
    );
    add("reconnect", Rc::clone(&actions.reconnect));
    add("open-settings", Rc::clone(&actions.open_settings));
    add(
        "quit",
        Rc::new({
            let application = application.clone();
            move || application.quit()
        }),
    );
    window.insert_action_group("widget", Some(&group));

    let popover = gtk4::PopoverMenu::from_model(Some(&menu));
    // 每次弹出时按最新的 DSH 启用状态重建模型，设置中心开关热生效。
    {
        let actions = actions.clone();
        popover.connect_show(move |popover| {
            popover.set_menu_model(Some(&build_widget_menu(&actions)));
        });
    }
    popover.set_parent(&pill.widget);
    popover.add_css_class("dsh-popover");
    popover.set_has_arrow(false);
    popover.set_position(gtk4::PositionType::Bottom);
    let right = gtk4::GestureClick::new();
    right.set_button(3);
    right.connect_released(move |_, _, _, _| popover.popup());
    pill.widget.add_controller(right);
}

/// 徽章自己的样式；快捷输入面板与会话提醒条各自安装样式表，桌宠形态也能用。
fn style(config: &WidgetConfig) -> String {
    pill::style(config)
}

#[cfg(test)]
mod tests {
    use super::{
        aggregate, aggregate_with_bots, bounds_of, default_position, layer, pill::Look, style,
        Actions, Session, Widget, NAMESPACE,
    };
    use crate::config::WidgetConfig;
    use crate::dsh_client::SessionEvent;
    use crate::i18n::{self, Locale, LocalizedMessage};
    use crate::window_types::BridgeSnapshot;
    use bot_glance_core::backend::BotRunState;
    use gtk4::prelude::*;
    use gtk4_layer_shell::{Edge, Layer, LayerShell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    const CONNECTED: BridgeSnapshot = BridgeSnapshot::Connected;

    #[test]
    fn widget_tray_copy_is_localized_in_both_languages() {
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.prompt.open_in_main"),
            "在主窗口打开"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.prompt.open_in_main"),
            "Open in main window"
        );
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.prompt.close_tooltip"), "关闭");
        assert_eq!(i18n::t_in(Locale::En, "wt.prompt.close_tooltip"), "Close");
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.prompt.path_chip"), "{path} ×");
        assert_eq!(i18n::t_in(Locale::En, "wt.prompt.path_chip"), "{path} ×");
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.prompt.send"), "发送");
        assert_eq!(i18n::t_in(Locale::En, "wt.prompt.send"), "Send");
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.prompt.sending"), "发送中…");
        assert_eq!(i18n::t_in(Locale::En, "wt.prompt.sending"), "Sending…");
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.prompt.window_title"),
            "BOT Glance prompt"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.prompt.window_title"),
            "BOT Glance prompt"
        );
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.toast.close_tooltip"), "关闭");
        assert_eq!(i18n::t_in(Locale::En, "wt.toast.close_tooltip"), "Close");
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.toast.status_done"), "已完成");
        assert_eq!(i18n::t_in(Locale::En, "wt.toast.status_done"), "Done");
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.toast.status_error"),
            "任务出错"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.toast.status_error"),
            "Task failed"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.toast.status_needs_input"),
            "等待你的回复"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.toast.status_needs_input"),
            "Waiting for your reply"
        );
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.toast.title_fallback"), "会话");
        assert_eq!(i18n::t_in(Locale::En, "wt.toast.title_fallback"), "Session");
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.toast.window_title"),
            "BOT Glance toast"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.toast.window_title"),
            "BOT Glance toast"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.tray.menu_open_main"),
            "打开 DSH 前端"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.tray.menu_open_main"),
            "Open DSH frontend"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.tray.menu_quick_prompt"),
            "快捷输入"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.tray.menu_quick_prompt"),
            "Quick prompt"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.tray.menu_quit"),
            "退出 BOT Glance"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.tray.menu_quit"),
            "Quit BOT Glance"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.tray.menu_reconnect"),
            "立即重连"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.tray.menu_reconnect"),
            "Reconnect"
        );
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.tray.title"), "BOT Glance");
        assert_eq!(i18n::t_in(Locale::En, "wt.tray.title"), "BOT Glance");
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.tray.tooltip_description"),
            "多后端 AI 桌面伴侣"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.tray.tooltip_description"),
            "Multi-backend AI desktop companion"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.widget.menu_open_main"),
            "打开 DSH 前端"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.widget.menu_open_main"),
            "Open DSH frontend"
        );
        assert_eq!(i18n::t_in(Locale::ZhCn, "wt.widget.menu_quit"), "退出");
        assert_eq!(i18n::t_in(Locale::En, "wt.widget.menu_quit"), "Quit");
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.widget.menu_reconnect"),
            "立即重连"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.widget.menu_reconnect"),
            "Reconnect"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.widget.menu_reset"),
            "重置到右下角"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.widget.menu_reset"),
            "Reset to bottom-right"
        );
        assert_eq!(
            i18n::t_in(Locale::ZhCn, "wt.widget.window_title"),
            "BOT Glance"
        );
        assert_eq!(
            i18n::t_in(Locale::En, "wt.widget.window_title"),
            "BOT Glance"
        );
    }

    #[test]
    fn nothing_happening_is_idle() {
        assert_eq!(aggregate(&CONNECTED, [], false), Look::Idle);
    }

    #[test]
    fn the_bridge_decides_between_breathing_red_and_quiet() {
        assert_eq!(
            aggregate(&BridgeSnapshot::Connecting { attempt: 2 }, [], false),
            Look::Connecting
        );
        assert_eq!(
            aggregate(
                &BridgeSnapshot::Failed(LocalizedMessage::new("wt.toast.status_error")),
                [],
                false
            ),
            Look::Error
        );
    }

    /// 要紧的事压过不要紧的：出错压过等你回答，等你回答压过在跑。
    #[test]
    fn sessions_are_ranked_by_urgency() {
        assert_eq!(
            aggregate(&CONNECTED, [Session::Working], false),
            Look::Working
        );
        assert_eq!(
            aggregate(&CONNECTED, [Session::Working, Session::NeedsInput], false),
            Look::NeedsInput
        );
        assert_eq!(
            aggregate(
                &CONNECTED,
                [Session::Working, Session::NeedsInput, Session::Error],
                false
            ),
            Look::Error
        );
        // 桥断了比什么都红。
        assert_eq!(
            aggregate(
                &BridgeSnapshot::Failed(LocalizedMessage::new("wt.toast.status_error")),
                [Session::NeedsInput],
                false
            ),
            Look::Error
        );
    }

    /// 刚完成的会话亮一小会儿翠绿，但只在没有别的要紧事的时候。
    #[test]
    fn a_fresh_completion_glows_green_unless_something_else_matters() {
        assert_eq!(aggregate(&CONNECTED, [Session::Done], true), Look::Done);
        assert_eq!(
            aggregate(&CONNECTED, [Session::Done, Session::Working], true),
            Look::Working
        );
        assert_eq!(aggregate(&CONNECTED, [Session::Done], false), Look::Idle);
    }

    /// 跨后端 `BotEvent::StatusChanged` 与 DSH 会话同样按紧急度汇总徽章状态。
    #[test]
    fn bot_states_rank_the_badge_by_urgency() {
        assert_eq!(
            aggregate_with_bots(&CONNECTED, [], [BotRunState::Working], false),
            Look::Working
        );
        assert_eq!(
            aggregate_with_bots(
                &CONNECTED,
                [],
                [BotRunState::Working, BotRunState::NeedsInput],
                false
            ),
            Look::NeedsInput
        );
        assert_eq!(
            aggregate_with_bots(
                &CONNECTED,
                [],
                [BotRunState::NeedsInput, BotRunState::Error],
                false
            ),
            Look::Error
        );
        // Done/Idle 不抢占其它状态；完成高亮仍由 done_fresh 控制。
        assert_eq!(
            aggregate_with_bots(&CONNECTED, [], [BotRunState::Done, BotRunState::Idle], true),
            Look::Done
        );
        assert_eq!(
            aggregate_with_bots(&CONNECTED, [], [BotRunState::Done], false),
            Look::Idle
        );
        // DSH 未启用时桥状态由调用方按 Connected 处理，不会卡在 Connecting。
        assert_eq!(
            aggregate_with_bots(&BridgeSnapshot::Connecting { attempt: 1 }, [], [], false),
            Look::Connecting
        );
    }

    #[test]
    fn the_first_launch_sits_in_the_lower_right_corner() {
        assert_eq!(
            default_position((1755, 1097), 52),
            (1755 - 52 - 24, 1097 - 52 - 24)
        );
        // 屏幕比徽章还小也不会出负数。
        assert_eq!(default_position((30, 30), 52), (0, 0));
    }

    #[test]
    fn the_widget_can_reach_every_point_of_the_screen() {
        assert_eq!(
            bounds_of((1755, 1097), 52),
            super::drag::Bounds {
                min: (0, 0),
                max: (1703, 1045)
            }
        );
    }

    #[test]
    fn only_the_two_documented_layers_are_accepted() {
        assert_eq!(layer("top"), Layer::Top);
        assert_eq!(layer("overlay"), Layer::Overlay);
        assert_eq!(layer("Bottom"), Layer::Top);
    }

    /// 徽章样式只管徽章；面板与提醒条在构造时各自安装样式，桌宠和悬浮窗共用。
    #[test]
    fn the_widget_style_sheet_covers_the_badge() {
        let sheet = style(&crate::config::WidgetConfig::default());
        assert!(sheet.contains(".dsh-pill"), "the badge");
        assert!(sheet.contains("prefers-color-scheme: dark"));
    }

    fn niri_json(query: &str) -> serde_json::Value {
        let output = std::process::Command::new("niri")
            .args(["msg", "--json", query])
            .output()
            .expect("this check needs niri");
        serde_json::from_slice(&output.stdout).expect("niri answers in JSON")
    }

    /// 主显示器的逻辑尺寸。
    fn screen() -> (i32, i32) {
        let outputs = niri_json("outputs");
        let (_, first) = outputs
            .as_object()
            .expect("outputs")
            .into_iter()
            .next()
            .expect("an output");
        let logical = &first["logical"];
        (
            logical["width"].as_i64().unwrap() as i32,
            logical["height"].as_i64().unwrap() as i32,
        )
    }

    /// 当前工作区里有没有一个窗口正好占满整个输出。niri 对这样的窗口走直接扫描出，Top 层的
    /// 悬浮窗被盖在下面；其它工作区的窗口不在屏幕上，不算。
    fn covered_by_full_output_window(screen: (i32, i32)) -> bool {
        let active = niri_json("workspaces").as_array().and_then(|spaces| {
            spaces
                .iter()
                .find(|space| space["is_active"].as_bool() == Some(true))
                .and_then(|space| space["id"].as_i64())
        });
        let whole: Vec<serde_json::Value> = vec![screen.0.into(), screen.1.into()];
        niri_json("windows").as_array().is_some_and(|windows| {
            windows.iter().any(|window| {
                window["workspace_id"].as_i64() == active
                    && window["layout"]["window_size"].as_array() == Some(&whole)
            })
        })
    }

    /// 泵着主循环等到条件成立；超时就带着在等什么一起失败。
    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("ok: {what}");
    }

    fn pump(duration: Duration) {
        let context = glib::MainContext::default();
        let started = Instant::now();
        while started.elapsed() < duration {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 样式的过渡要 400ms：等它走完再截图。
    fn settle() {
        pump(Duration::from_millis(900));
    }

    /// 最近几帧里有没有合成器确认画完的。
    fn painted_recently(window: &gtk4::Window) -> bool {
        recent_frames(window).any(|timings| timings.is_complete())
    }

    /// 帧时钟最近记下的几帧，从当前这一帧往回数。
    fn recent_frames(
        window: &gtk4::Window,
    ) -> impl Iterator<Item = gtk4::gdk::FrameTimings> + use<'_> {
        let counter = frame_counter(window);
        (0..8).filter_map(move |back| window.frame_clock()?.timings(counter - back))
    }

    fn frame_counter(window: &gtk4::Window) -> i64 {
        window
            .frame_clock()
            .map_or(0, |clock| clock.frame_counter())
    }

    /// 等窗口安静下来：半秒里一帧都不画。
    fn wait_still(window: &gtk4::Window) {
        for _ in 0..6 {
            let before = frame_counter(window);
            pump(Duration::from_millis(500));
            if frame_counter(window) == before {
                return;
            }
        }
        panic!(
            "the widget never stops painting, {}",
            describe_frames(window)
        );
    }

    /// 等不到帧的时候把帧时钟的状态打出来：是没画，还是画了合成器没回话。
    fn describe_frames(window: &gtk4::Window) -> String {
        let frames: Vec<String> = recent_frames(window)
            .map(|timings| {
                format!(
                    "#{} complete={}",
                    timings.frame_counter(),
                    timings.is_complete()
                )
            })
            .collect();
        let mapped = window.surface().is_some_and(|surface| surface.is_mapped());
        format!(
            "mapped={mapped} frame_counter={} recent=[{}]",
            frame_counter(window),
            frames.join(", ")
        )
    }

    /// 截图在悬浮窗四周多留的边。
    const SHOT_PAD: i32 = 24;

    /// 只截悬浮窗周围的一块，回报徽章边缘环带上的平均颜色（各分量 0..1）：
    /// 状态光环画在边缘上，颜色对不对从这里读。
    fn shot_of(window: &gtk4::Window, size: i32, path: &std::path::Path) -> Colour {
        let at = (window.margin(Edge::Left), window.margin(Edge::Top));
        window.queue_draw();
        pump(Duration::from_millis(150));
        grab(at, size, path);
        edge_colour(path, size)
    }

    /// 截以 `at` 为窗口左上角的一块屏幕，四周多留 [`SHOT_PAD`]。
    fn grab(at: (i32, i32), size: i32, path: &std::path::Path) {
        let geometry = format!(
            "{},{} {}x{}",
            at.0 - SHOT_PAD,
            at.1 - SHOT_PAD,
            size + 2 * SHOT_PAD,
            size + 2 * SHOT_PAD
        );
        let status = std::process::Command::new("grim")
            .args(["-g", &geometry])
            .arg(path)
            .status();
        eprintln!("screenshot: {} ({geometry})", path.display());
        assert!(
            status.is_ok_and(|status| status.success()),
            "grim is unavailable"
        );
    }

    /// 沿徽章边缘的上半圈取像素求平均：光环的描边有 2px 宽，落在离外沿 1px 的地方；
    /// 下半圈被运行数角标盖着，不取。
    fn edge_colour(shot: &std::path::Path, size: i32) -> Colour {
        let (pixels, width) = read_pixels(shot);
        let centre = width as f64 / 2.0;
        let radius = (f64::from(size) / 2.0 - 1.0) * shot_scale(width, size);
        let mut total = [0.0; 3];
        const SAMPLES: i32 = 32;
        for step in 0..SAMPLES {
            let angle = std::f64::consts::PI * (1.0 + f64::from(step) / f64::from(SAMPLES));
            let x = (centre + radius * angle.cos()) as usize;
            let y = (centre + radius * angle.sin()) as usize;
            for (channel, sum) in total.iter_mut().enumerate() {
                *sum += f64::from(pixels[y * width * 3 + x * 3 + channel]);
            }
        }
        total.map(|sum| sum / f64::from(SAMPLES) / 255.0)
    }

    /// 把截图读回内存：每行 `width * 3` 字节（红、绿、蓝）。`gdk::Texture::download` 给出的
    /// 其实是 BGRA（见 [`screenshots_read_back_as_red_green_blue`]），这里换回 RGB。
    fn read_pixels(shot: &std::path::Path) -> (Vec<u8>, usize) {
        let texture = gtk4::gdk::Texture::from_filename(shot).expect("read the screenshot back");
        let width = texture.width() as usize;
        let mut bgra = vec![0u8; width * 4 * texture.height() as usize];
        texture.download(&mut bgra, width * 4);
        let pixels = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect();
        (pixels, width)
    }

    /// 截图的物理像素比上逻辑像素。
    fn shot_scale(width: usize, size: i32) -> f64 {
        width as f64 / f64::from(size + 2 * SHOT_PAD)
    }

    /// 截图里离窗口左上角 `(x, y)` 逻辑像素处的颜色；负坐标落在窗口外面。
    fn pixel_at(shot: &std::path::Path, size: i32, at: (i32, i32)) -> Colour {
        let (pixels, width) = read_pixels(shot);
        let scale = shot_scale(width, size);
        let x = ((f64::from(at.0 + SHOT_PAD) + 0.5) * scale) as usize;
        let y = ((f64::from(at.1 + SHOT_PAD) + 0.5) * scale) as usize;
        let offset = y * width * 3 + x * 3;
        std::array::from_fn(|channel| f64::from(pixels[offset + channel]) / 255.0)
    }

    /// 红、绿、蓝各占多少（0..1），下标见 [`RED`]、[`GREEN`]、[`BLUE`]。
    type Colour = [f64; 3];
    const RED: usize = 0;
    const GREEN: usize = 1;
    const BLUE: usize = 2;

    /// 环带上读到的确实是这种状态色：`first` 明显高于 `second`（若有）与最后一个分量，
    /// `second` 也明显高于最后一个；没有 `second` 时其余两个分量相近（红色就是绿蓝相等的琥珀色）。
    /// 截图衬在固定的深灰底上、呼吸动画已停，描边是不透明的实色，差值就是状态色本身的差值。
    fn halo_is(colour: Colour, first: usize, second: Option<usize>, state: &str) {
        let shown = format!("{state}: the halo shows the state colour, read {colour:?}");
        let leads = match second {
            Some(second) => {
                let last = 3 - first - second;
                vec![(first, second), (first, last), (second, last)]
            }
            None => [(first, RED), (first, GREEN), (first, BLUE)]
                .into_iter()
                .filter(|(high, low)| high != low)
                .collect(),
        };
        for (high, low) in leads {
            assert!(colour[high] > colour[low] + 0.1, "{shown}");
        }
        if second.is_none() {
            assert!((colour[GREEN] - colour[BLUE]).abs() < 0.1, "{shown}");
        }
    }

    /// 配置文件里记下的悬浮窗位置。
    fn saved_position(scratch: &std::path::Path) -> Option<(i32, i32)> {
        let text = std::fs::read_to_string(scratch.join("bot-glance/config.toml")).ok()?;
        let document: toml::Value = toml::from_str(&text).ok()?;
        let widget = document.get("widget")?;
        Some((
            widget.get("pos_x")?.as_integer()? as i32,
            widget.get("pos_y")?.as_integer()? as i32,
        ))
    }

    /// 隔离的配置目录与它替换掉的环境变量：离开作用域（包括断言失败 unwind）时还原、删掉。
    struct LiveScratch {
        dir: std::path::PathBuf,
        previous: Option<std::ffi::OsString>,
    }

    impl LiveScratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "bot-glance-live-widget-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(dir.join("bot-glance")).expect("create the scratch directory");
            let previous = std::env::var_os("XDG_CONFIG_HOME");
            std::env::set_var("XDG_CONFIG_HOME", &dir);
            Self { dir, previous }
        }

        fn path(&self) -> &std::path::Path {
            &self.dir
        }
    }

    impl Drop for LiveScratch {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// 真机验收（手动）：悬浮窗在真实合成器上常驻、不抢焦点，六种样子都对（带颜色的光环
    /// 从截图的像素里读回来核对），位置记得住，拖动真的在挪窗口，自定义图标能显示。
    /// 指针的拖动手势没法合成，要手动验收。
    /// `cargo test live_widget -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_widget() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let app = crate::test_ui::registered_application("org.botglance.App.M6Test.Live")
                .expect("a D-Bus session bus");
            // 有窗口占满整个输出时 niri 直接把它送上显示器，Top 层的悬浮窗被盖在下面，
            // 帧回调也只每秒回一次：屏幕上的一切都验证不了，如实跳过。
            let screen = screen();
            if covered_by_full_output_window(screen) {
                eprintln!(
                    "skipped: a window covers the whole output, the widget is hidden behind it"
                );
                return;
            }
            // 跑到一半别的窗口占满输出时帧会被节流、截图也对不上：任何失败先复查一遍活动工作区，
            // 确实被满屏窗口盖住就如实跳过，不是就原样抛出。
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                live_widget_body(&app, screen);
            }));
            if let Err(payload) = outcome {
                if covered_by_full_output_window(screen) {
                    eprintln!(
                        "skipped: a window covers the whole output while the check was running"
                    );
                    return;
                }
                std::panic::resume_unwind(payload);
            }
        });
    }

    /// `live_widget` 的正文：创建悬浮窗、跑完所有断言。单独成函数，调用方接住 panic 后还能复查环境。
    fn live_widget_body(app: &gtk4::Application, screen: (i32, i32)) {
        // 位置会写进配置文件：用隔离的配置目录，别碰用户自己的。
        let _scratch = LiveScratch::new();
        let scratch = _scratch.path().to_path_buf();

        let mut config = WidgetConfig::default();
        let submitted = Rc::new(std::cell::RefCell::new(Vec::new()));
        let actions = Actions {
            open_main: Rc::new(|| {}),
            reconnect: Rc::new(|| {}),
            submit_prompt: Rc::new({
                let submitted = Rc::clone(&submitted);
                move |text, paths| {
                    submitted.borrow_mut().push((text, paths));
                    Ok(())
                }
            }),
            new_chat: Rc::new(|| {}),
            ds_bot_bound: Rc::new(|| false),
            ..Actions::stub()
        };
        // 悬浮窗出现之前，先把它将要占的那块屏幕截下来。
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create the screenshot directory");
        let bare = shots.join("widget-desktop-bare.png");
        grab(default_position(screen, config.size), config.size, &bare);
        let widget = Widget::new(app, &config, screen, actions.clone());

        // ① 合成器认得它：常驻的悬浮层，键盘交互关着，谁都不抢。
        let mut layer = None;
        wait_until("the compositor maps the widget", || {
            layer = niri_json("layers").as_array().and_then(|layers| {
                layers
                    .iter()
                    .find(|layer| layer["namespace"] == NAMESPACE)
                    .cloned()
            });
            layer.is_some()
        });
        let layer = layer.unwrap();
        // niri 按协议枚举的原名报：`None`、`Top`。
        assert_eq!(layer["keyboard_interactivity"], "None");
        assert_eq!(layer["layer"], "Top");
        // 窗口层透明靠样式表找到窗口；桥已经在连了，徽章一上来就是连接中的样子。
        assert!(widget.window.has_css_class("dsh-widget"));
        assert_eq!(widget.pill.look(), Look::Connecting);
        assert_ne!(
            niri_json("focused-window")["app_id"],
            "org.botglance.App.M6Test.Live",
            "the widget never takes focus"
        );
        // 默认在右下角。
        let corner = default_position(screen, config.size);
        assert_eq!(
            (
                widget.window.margin(Edge::Left),
                widget.window.margin(Edge::Top)
            ),
            corner
        );

        // ② 悬浮窗一上来就是连接中的样子，呼吸让它一帧接一帧地画，合成器每帧都回话。
        // 窗口刚出现、首拍的回调还没回来时头一秒可能没走几拍，所以多给它几次机会。
        let mut painted = 0;
        for _ in 0..3 {
            let before = frame_counter(&widget.window);
            pump(Duration::from_secs(1));
            painted = frame_counter(&widget.window) - before;
            if painted >= 3 {
                break;
            }
        }
        // 别的窗口可能在后几个测试跑的两分钟里重新占满输出：那时再如实跳过，
        // 别把一个被盖住的窗口报成动画画不动。
        if painted < 3 && covered_by_full_output_window(screen) {
            eprintln!("skipped: a window covers the whole output, the widget is hidden behind it");
            return;
        }
        assert!(
            painted >= 3,
            "the breathing animation keeps painting: only {painted} frames in a second, {}",
            describe_frames(&widget.window)
        );
        assert!(
            painted_recently(&widget.window),
            "{}",
            describe_frames(&widget.window)
        );
        // 占位正好是配置的大小：位置的钳制、点击的范围都按它算，描边只能画在里面。
        assert_eq!(
            (widget.window.width(), widget.window.height()),
            (config.size, config.size),
            "the widget occupies exactly its configured size"
        );

        // ③ 截图。先在默认位置（壁纸上）留一张，跟悬浮窗出现前那张比四角：徽章是圆的，
        // 窗口层透明，四角的像素必须一模一样。
        let shot = |name: &str| shot_of(&widget.window, config.size, &shots.join(name));
        let shown = shots.join("widget-desktop.png");
        shot_of(&widget.window, config.size, &shown);
        for (x, y) in [(4, 4), (48, 4), (4, 48), (48, 48)] {
            let (before, after) = (
                pixel_at(&bare, config.size, (x, y)),
                pixel_at(&shown, config.size, (x, y)),
            );
            assert!(
                (0..3).all(|channel| (before[channel] - after[channel]).abs() < 0.04),
                "corner ({x}, {y}) stays transparent: before {before:?}, after {after:?}"
            );
        }
        // 颜色断言衬在固定的深灰底上、停掉呼吸动画：像素不随壁纸背景和动画相位变。
        widget.window.add_css_class("color-probe");
        widget.pill.freeze();

        // 七种样子，一张图只带一种修饰（角标只出现在它自己那张里）。挪到屏幕中间偏上，
        // 截图看得清；带颜色的光环从像素里读回来核对。
        let centred = (screen.0 / 2 - config.size / 2, screen.1 / 4);
        let done = |id: &str| SessionEvent::Done {
            session_id: id.to_owned(),
            title: None,
        };
        let working = |id: &str| SessionEvent::Working {
            session_id: id.to_owned(),
            title: None,
        };
        widget.place(centred);
        // 桥连上了、没有会话在跑：空闲。
        widget.on_bridge_status(&BridgeSnapshot::Connected);
        settle();
        shot("widget-idle.png");
        widget.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 2 });
        settle();
        shot("widget-connecting.png");

        // 翠绿高亮只停三秒，别的修饰都还没上场。
        widget.on_bridge_status(&BridgeSnapshot::Connected);
        widget.on_session_event(&done("s-done"));
        settle();
        halo_is(shot("widget-done.png"), GREEN, Some(BLUE), "done");
        widget.on_session_event(&working("s-1"));
        settle();
        halo_is(shot("widget-working.png"), BLUE, Some(GREEN), "working");
        for id in ["s-2", "s-3"] {
            widget.on_session_event(&working(id));
        }
        settle();
        halo_is(shot("widget-count.png"), BLUE, Some(GREEN), "count");
        // 三个会话都停了，只剩 s-1 在等回答：角标收起。
        for id in ["s-2", "s-3"] {
            widget.on_session_event(&done(id));
        }
        widget.on_session_event(&SessionEvent::NeedsInput {
            session_id: "s-1".to_owned(),
            title: None,
            summary: "用哪个方案？".to_owned(),
        });
        settle();
        halo_is(
            shot("widget-needs-input.png"),
            RED,
            Some(GREEN),
            "needs-input",
        );
        widget.on_session_event(&SessionEvent::Error {
            session_id: "s-2".to_owned(),
            title: None,
            message: "no API key".to_owned(),
        });
        settle();
        halo_is(shot("widget-error.png"), RED, None, "error");

        // 暗色主题：底色是深的，状态色照旧。切主题只动本进程的 GTK 设置，离开时改回去。
        for id in ["s-1", "s-2"] {
            widget.on_session_event(&done(id));
        }
        {
            let _theme = crate::test_ui::RestoreTheme::dark();
            // 会话都结束了，等翠绿高亮过去才是空闲的样子。
            pump(super::DONE_HIGHLIGHT + Duration::from_millis(400));
            settle();
            let idle = shot("widget-dark-idle.png");
            assert!(
                idle[RED] < 0.35 && idle[GREEN] < 0.35 && idle[BLUE] < 0.35,
                "the idle badge is dark in the dark theme, read {idle:?}"
            );
            widget.on_session_event(&done("s-done"));
            settle();
            halo_is(
                shot("widget-dark-done.png"),
                GREEN,
                Some(BLUE),
                "done in the dark theme",
            );
        }

        // ④ 位置记得住：回到右下角，配置文件里跟着改。
        widget.reset_position();
        assert_eq!(saved_position(&scratch), Some(corner));

        // ⑤ 拖动真的在挪窗口：指针右移 10、再右移 10，松手后位置记下来。
        // 窗口得先安静下来：高亮、过渡、主题切换都会让它多画一会儿，那些帧会替拖动
        // 把移动送出去，掩盖掉「指针动了却没请求重绘」的毛病。
        wait_still(&widget.window);
        let drag = widget.drag.get().expect("the drag is installed");
        drag.press((26.0, 26.0));
        assert!(widget.pill.is_dragging());
        drag.pointer((36.0, 26.0));
        wait_until("the widget follows the pointer", || {
            widget.window.margin(Edge::Left) == corner.0 + 10
        });
        // 抓取期间指针局部坐标以按下时的窗口位置为原点，不随窗口移动重算：
        // 指针再右移 10，局部坐标从 36 变成 46。动之前先等窗口安静下来——
        // 上一步排的帧都画完，这一次的移动全靠指针移动自己请求重绘。
        wait_still(&widget.window);
        drag.pointer((46.0, 26.0));
        wait_until("the widget follows the pointer again", || {
            widget.window.margin(Edge::Left) == corner.0 + 20
        });
        // 指针停住后合成器可能补发相同坐标的 motion，窗口不能被推着继续走。
        wait_still(&widget.window);
        drag.pointer((46.0, 26.0));
        pump(Duration::from_millis(400));
        assert_eq!(
            widget.window.margin(Edge::Left),
            corner.0 + 20,
            "standing still does not pull the widget back, drag {}",
            drag.describe()
        );
        drag.release();
        assert!(!widget.pill.is_dragging());
        assert_eq!(saved_position(&scratch), Some((corner.0 + 20, corner.1)));

        // ⑥ 配置热应用：尺寸、样式与位置立刻跟着新配置走；只改回尺寸时留在原地。
        let mut bigger = config.clone();
        bigger.size = 64;
        bigger.pos_x = screen.0 / 2 - bigger.size / 2;
        bigger.pos_y = screen.1 / 4;
        widget.apply_config(&bigger);
        wait_until("the widget resizes to the new size", || {
            (widget.window.width(), widget.window.height()) == (bigger.size, bigger.size)
        });
        assert_eq!(
            (
                widget.window.margin(Edge::Left),
                widget.window.margin(Edge::Top)
            ),
            (bigger.pos_x, bigger.pos_y)
        );
        widget.apply_config(&config);
        wait_until("the widget returns to its configured size", || {
            (widget.window.width(), widget.window.height()) == (config.size, config.size)
        });
        assert_eq!(
            (
                widget.window.margin(Edge::Left),
                widget.window.margin(Edge::Top)
            ),
            (bigger.pos_x, bigger.pos_y),
            "a reload without a stored position leaves the widget where it is"
        );

        // ⑦ 面板显隐：与左键短按、--toggle-prompt 走同一方法；展开时是 OnDemand 的独立 layer。
        widget.toggle_prompt();
        let mut prompt_layer = None;
        wait_until("the prompt panel maps", || {
            prompt_layer = niri_json("layers").as_array().and_then(|layers| {
                layers
                    .iter()
                    .find(|layer| layer["namespace"] == "bot-glance-prompt")
                    .cloned()
            });
            prompt_layer.is_some()
        });
        let prompt_layer = prompt_layer.unwrap();
        assert_eq!(prompt_layer["keyboard_interactivity"], "OnDemand");
        assert_eq!(prompt_layer["layer"], "Top");
        // 提交：等回执期间输入还在；失败保留输入并显示原因；成功清空并收起。
        let panel = widget
            .prompt
            .borrow()
            .as_ref()
            .expect("the prompt host exists")
            .panel_for_test()
            .expect("the panel was created");
        panel.set_draft("帮我看看这个");
        panel.submit();
        assert_eq!(submitted.borrow().len(), 1, "one submission was sent");
        assert_eq!(panel.draft(), "帮我看看这个");
        assert_eq!(panel.status_text(), i18n::t("wt.prompt.sending"));
        panel.submit();
        assert_eq!(
            submitted.borrow().len(),
            1,
            "pending input is not sent twice"
        );
        widget.on_prompt_failed("尚未连接 dsh web");
        assert!(panel.is_visible(), "a failed submission reopens the panel");
        assert_eq!(panel.draft(), "帮我看看这个");
        assert!(panel.status_text().contains("尚未连接 dsh web"));
        widget.on_prompt_submitted();
        assert_eq!(panel.draft(), "");
        wait_until("the prompt panel hides", || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .all(|layer| layer["namespace"] != "bot-glance-prompt")
            })
        });
        // toggle 也能收起（左键短按与 --toggle-prompt 走同一方法）。
        widget.toggle_prompt();
        wait_until("the prompt panel maps again", || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .any(|layer| layer["namespace"] == "bot-glance-prompt")
            })
        });
        widget.toggle_prompt();
        wait_until("the prompt panel hides on toggle", || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .all(|layer| layer["namespace"] != "bot-glance-prompt")
            })
        });

        // ⑧ 提醒条：等回答/出错是粘滞的，不被完成提醒顶掉、排队显示；完成提醒按 done_toast_secs 自动消失。
        let toast_mapped = || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .any(|layer| layer["namespace"] == "bot-glance-toast")
            })
        };
        let shown = || {
            widget
                .toast
                .borrow()
                .as_ref()
                .and_then(|host| host.shown_session())
        };
        widget.on_session_event(&SessionEvent::NeedsInput {
            session_id: "s-toast".to_owned(),
            title: Some("修个 bug".to_owned()),
            summary: "用哪个方案？".to_owned(),
        });
        wait_until("the needs-input toast maps", || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers.iter().any(|layer| {
                    layer["namespace"] == "bot-glance-toast"
                        && layer["keyboard_interactivity"] == "None"
                })
            })
        });
        assert_eq!(shown().as_deref(), Some("s-toast"));
        widget.on_session_event(&done("s-background"));
        pump(Duration::from_millis(150));
        assert_eq!(
            shown().as_deref(),
            Some("s-toast"),
            "a done toast does not replace a waiting reminder"
        );
        widget.on_session_event(&SessionEvent::Removed {
            session_id: "s-toast".to_owned(),
        });
        wait_until("the toast goes away with its session", || !toast_mapped());

        // 两条粘滞提醒排队：后到的先显示，关掉一条后另一条接着显示。
        widget.on_session_event(&SessionEvent::NeedsInput {
            session_id: "s-a".to_owned(),
            title: None,
            summary: "先看这个".to_owned(),
        });
        widget.on_session_event(&SessionEvent::Error {
            session_id: "s-b".to_owned(),
            title: None,
            message: "no API key".to_owned(),
        });
        wait_until("two sticky reminders queue up", || {
            shown().as_deref() == Some("s-b")
        });
        let toast = widget
            .toast
            .borrow()
            .as_ref()
            .expect("the toast host exists")
            .toast_for_test()
            .expect("the toast exists");
        toast.close_current();
        assert_eq!(shown().as_deref(), Some("s-a"));
        toast.close_current();
        wait_until("the sticky reminders are dismissed", || !toast_mapped());

        // 完成提醒按 done_toast_secs 自己消失。
        let mut brief = config.clone();
        brief.done_toast_secs = 1;
        widget.apply_config(&brief);
        widget.on_session_event(&done("s-short"));
        wait_until("the done toast maps", &toast_mapped);
        wait_until("the done toast fades by itself", || !toast_mapped());
        widget.apply_config(&config);

        // ⑨ 自定义图标。
        let icon = scratch.join("pet.svg");
        std::fs::write(
                &icon,
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="28" fill="#f59e0b"/><circle cx="23" cy="23" r="9" fill="#ffffff"/></svg>"##,
            )
            .expect("write a test icon");
        drop(widget);
        config.icon_path = icon.to_string_lossy().into_owned();
        let widget = Widget::new(app, &config, screen, actions);
        assert!(widget.pill.has_custom_icon());
        widget.place(centred);
        settle();
        shot_of(&widget.window, config.size, &shots.join("widget-icon.png"));
        eprintln!("screenshots: {}", shots.display());

        // 只开了悬浮窗：主窗口没被创建，一个 WebKit 进程都不该有。
        drop(widget);
        assert!(
            crate::test_ui::webkit_processes().is_empty(),
            "the widget alone never starts WebKit"
        );
    }

    /// 读回来的通道是红、绿、蓝：`gdk::Texture::download` 的字节序靠这张三色条钉死。
    #[test]
    fn screenshots_read_back_as_red_green_blue() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let path =
                std::env::temp_dir().join(format!("bot-glance-rgb-{}.png", std::process::id()));
            let mut strip = vec![0u8; 3 * 4 * 4];
            for (x, channel) in [0, 1, 2].into_iter().enumerate() {
                for y in 0..4 {
                    let at = (y * 3 + x) * 4;
                    strip[at + channel] = 255;
                    strip[at + 3] = 255;
                }
            }
            gtk4::gdk::MemoryTexture::new(
                3,
                4,
                gtk4::gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(strip),
                3 * 4,
            )
            .save_to_png(&path)
            .expect("write the strip");
            let (pixels, width) = read_pixels(&path);
            let _ = std::fs::remove_file(&path);

            assert_eq!(width, 3);
            for (x, channel) in [0, 1, 2].into_iter().enumerate() {
                let mut expected = [0u8; 3];
                expected[channel] = 255;
                assert_eq!(&pixels[x * 3..x * 3 + 3], &expected[..], "column {x}");
            }
        });
    }
}

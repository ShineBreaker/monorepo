//! 延迟加载的主窗口：首次打开且连上 dsh web 之后才创建 WebView；关闭只是隐藏，
//! 空闲超时后才销毁 WebView 释放 WebKit 进程的内存。

mod error_page;
mod onboarding;
mod webview;

pub use webview::PageError;

use crate::blur::{self, Blur};
use crate::config::{Config, MainWindowConfig};
use crate::dsh_client::BridgeStatus;
use crate::i18n::{self, Localizable, LocalizedMessage};
use error_page::{StatusBar, StatusPage};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box, Button, Entry, EventControllerKey, Label, Orientation, Overlay,
    PropagationPhase, Stack,
};
use onboarding::{ConnectionPage, OnboardingPage};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::rc::{Rc, Weak};
use std::time::SystemTime;
use url::Url;
use webkit6::prelude::*;

const PAGE_WEB: &str = "web";
const PAGE_STATUS: &str = "status";
const PAGE_ONBOARD: &str = "onboard";
const PAGE_CONNECT: &str = "connect";
const ZOOM_STEP: f64 = 1.1;
const ZOOM_LIMITS: (f64, f64) = (0.25, 5.0);

/// 连接桥某一时刻的状态，可以保存下来在主窗口创建后补送。
#[derive(Clone, PartialEq)]
pub enum BridgeSnapshot {
    /// 第 `attempt` 次重试前的等待中；0 表示初次尝试。
    Connecting {
        attempt: usize,
    },
    Connected,
    /// 缺少可用的凭据或会话：需要安装插件、重启 dsh web 或手动提供启动行。
    NeedsSetup(LocalizedMessage),
    /// 5 次重试都失败后的原因，原样展示给用户。
    Failed(LocalizedMessage),
}

impl std::fmt::Debug for BridgeSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connecting { attempt } => {
                write!(formatter, "Connecting {{ attempt: {attempt} }}")
            }
            Self::Connected => formatter.write_str("Connected"),
            Self::NeedsSetup(message) => {
                write!(
                    formatter,
                    "NeedsSetup({:?})",
                    message.render(i18n::active())
                )
            }
            Self::Failed(message) => {
                write!(formatter, "Failed({:?})", message.render(i18n::active()))
            }
        }
    }
}

impl From<&BridgeStatus> for BridgeSnapshot {
    fn from(status: &BridgeStatus) -> Self {
        match status {
            BridgeStatus::Connecting { attempt } => Self::Connecting { attempt: *attempt },
            BridgeStatus::Connected => Self::Connected,
            BridgeStatus::NeedsSetup(error) => Self::NeedsSetup(error.localize()),
            BridgeStatus::Failed(error) => Self::Failed(error.localize()),
        }
    }
}

/// 页面成为可见页之后，窗口再画过这么多帧，页面才算真的露面了。切过去的那一帧多半还是空的：
/// 页面进程刚看到自己可见，还没来得及交出第一帧。
const SETTLE_FRAMES: u64 = 2;

/// 随时间变化的状态；GTK 回调里随时会改，所以与不变的部分分开放。
struct State {
    shell: Option<Rc<webview::Shell>>,
    idle: Option<glib::SourceId>,
    /// 连接桥最近一次报告的状态。窗口撤下页面、重新显示时都按它决定状态页上写什么：
    /// 桥已经失败的时候，「立即重试」不能跟着页面一起没了。
    bridge: BridgeSnapshot,
    /// 当前这个 WebView 成功完成过首次加载；直达会话要等它。
    loaded: bool,
    /// WebView 可用后要打开的会话。
    pending_session: Option<String>,
    /// 窗口可见期间画过的帧数，每画完一帧加一。窗口关着时帧时钟照样可能走完一轮，
    /// 但 GDK 不渲染，那样的帧不算。
    painted: u64,
    /// 可见页最近一次回到状态页时已经画过的帧数。
    status_since: u64,
    /// Web 页成为可见页时已经画过的帧数；再画过 [`SETTLE_FRAMES`] 帧，页面才算真的露面了。
    page_frame: Option<u64>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            shell: None,
            idle: None,
            // 桥的状态还没送来：按正在初次连接处理，绝不当成已连接。
            bridge: BridgeSnapshot::Connecting { attempt: 0 },
            loaded: false,
            pending_session: None,
            painted: 0,
            status_since: 0,
            page_frame: None,
        }
    }
}

impl State {
    fn connected(&self) -> bool {
        matches!(self.bridge, BridgeSnapshot::Connected)
    }
}

pub struct MainWindow {
    window: ApplicationWindow,
    stack: Stack,
    overlay: Overlay,
    status: StatusPage,
    bar: StatusBar,
    find: FindBar,
    onboard: Rc<OnboardingPage>,
    connect_page: Rc<ConnectionPage>,
    /// 首次引导还没走完：在应用层调 `require_onboarding` 后为 true，直到点击完成。
    onboarding_required: Cell<bool>,
    appearance: RefCell<MainWindowConfig>,
    base: Url,
    state: RefCell<State>,
    weak: Weak<Self>,
    /// 配置启用时的模糊登记；与窗口同寿命，提前 drop 会撤掉窗口上的登记。
    _blur: Option<Blur>,
}

/// 原生页内查找条：浮在 overlay 右上角，对接 WebKit FindController。
struct FindBar {
    widget: Box,
    entry: Entry,
    count: Label,
    previous: Button,
    next: Button,
    close: Button,
}

impl FindBar {
    fn new() -> Self {
        let widget = Box::new(Orientation::Horizontal, 6);
        widget.add_css_class("dsh-find-bar");
        widget.set_halign(Align::End);
        widget.set_valign(Align::Start);
        widget.set_visible(false);

        let search_icon = crate::icons::widget(crate::icons::Icon::Search, 14);
        search_icon.add_css_class("dsh-popup-muted");
        let entry = Entry::new();
        entry.add_css_class("dsh-find-entry");
        entry.set_placeholder_text(Some(&i18n::t("mw.find.placeholder")));
        entry.set_tooltip_text(Some(&i18n::t("mw.find.placeholder")));
        let count = Label::new(None);
        count.add_css_class("dsh-find-count");
        let previous = crate::icons::icon_button(
            crate::icons::Icon::ChevronUp,
            15,
            &i18n::t("mw.find.previous"),
            "dsh-btn-icon",
        );
        let next = crate::icons::icon_button(
            crate::icons::Icon::ChevronDown,
            15,
            &i18n::t("mw.find.next"),
            "dsh-btn-icon",
        );
        let close = crate::icons::icon_button(
            crate::icons::Icon::Close,
            14,
            &i18n::t("mw.find.close"),
            "dsh-btn-icon",
        );

        widget.append(&search_icon);
        widget.append(&entry);
        widget.append(&count);
        widget.append(&previous);
        widget.append(&next);
        widget.append(&close);
        Self {
            widget,
            entry,
            count,
            previous,
            next,
            close,
        }
    }
}

/// 内置快捷键。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shortcut {
    /// `Ctrl+W`：隐藏主窗口。
    Hide,
    /// `Ctrl+F`：打开并聚焦页内查找条。
    Find,
    /// 作用在页面上的快捷键。
    Page(PageAction),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PageAction {
    /// 缩放系数。
    Zoom(f64),
    ZoomReset,
    /// `F5` / `Ctrl+R`。
    Reload,
    /// `Ctrl+Shift+R`。
    ReloadBypassCache,
    /// `Alt+Left`。
    Back,
    /// `Alt+Right`。
    Forward,
}

impl MainWindow {
    /// `on_retry` 在用户点击状态页的「立即重试」时调用。
    pub fn new(
        application: &gtk4::Application,
        config: &Config,
        on_retry: impl Fn() + 'static,
    ) -> Rc<Self> {
        let appearance = config.main_window.clone();
        let window = ApplicationWindow::builder()
            .application(application)
            .title(i18n::t("mw.window.title"))
            .default_width(appearance.width)
            .default_height(appearance.height)
            .build();
        // 不画标题栏：关闭靠 Ctrl+W 或合成器。不显式关掉的话，开了客户端装饰的桌面上会多出一条。
        window.set_decorated(false);
        install_style(&appearance);
        crate::style::install_shared();
        window.add_css_class("dsh-main");
        window.set_opacity(if appearance.inject_transparent_css {
            1.0
        } else {
            appearance.opacity
        });

        let overlay = Overlay::new();
        let bar = StatusBar::new();
        overlay.add_overlay(&bar.widget);
        let find = FindBar::new();
        overlay.add_overlay(&find.widget);
        let on_retry: Rc<dyn Fn()> = Rc::new(on_retry);
        let status = StatusPage::new({
            let on_retry = Rc::clone(&on_retry);
            move || on_retry()
        });
        let stack = Stack::new();
        // 不用切页动画：WebView 自己绘制内容，交叉淡入会卡在半途，两页都看不清。
        stack.add_named(&overlay, Some(PAGE_WEB));
        let status_page = scrim_page(&status.widget);
        stack.add_named(&status_page, Some(PAGE_STATUS));
        stack.set_visible_child_name(PAGE_STATUS);
        window.set_child(Some(&stack));

        let blur = appearance
            .blur
            .then(|| blur::attach(window.upcast_ref::<gtk4::Window>()));
        Rc::new_cyclic(|this| {
            window.connect_close_request({
                let this: Weak<MainWindow> = Weak::clone(this);
                move |_| {
                    this.upgrade()
                        .map_or(glib::Propagation::Proceed, |main| main.close())
                }
            });
            // 先于 WebView 拿到按键，快捷键才不会被页面吃掉。
            let keys = EventControllerKey::new();
            keys.set_propagation_phase(PropagationPhase::Capture);
            keys.connect_key_pressed({
                let this: Weak<MainWindow> = Weak::clone(this);
                move |_, key, _, state| {
                    this.upgrade().map_or(glib::Propagation::Proceed, |main| {
                        main.handle_shortcut(key, state)
                    })
                }
            });
            window.add_controller(keys);
            // 每一帧画完之后问一次：已经加载的页面现在可以露面了吗（见 [`Self::frame_painted`]）。
            // 帧时钟属于 GDK surface；隐藏窗口并不销毁 surface，所以一次 realize 挂上就够了。
            window.connect_realize({
                let this: Weak<MainWindow> = Weak::clone(this);
                move |window| {
                    if let Some(clock) = window.frame_clock() {
                        let this = Weak::clone(&this);
                        clock.connect_after_paint(move |_| {
                            if let Some(main) = this.upgrade() {
                                main.frame_painted();
                            }
                        });
                    }
                }
            });
            let connect_page = ConnectionPage::new(config.dsh.home.clone(), Rc::clone(&on_retry));
            let finish: Rc<dyn Fn()> = {
                let weak = Weak::clone(this);
                Rc::new(move || {
                    if let Some(main) = weak.upgrade() {
                        main.finish_onboarding();
                    }
                })
            };
            let onboard =
                OnboardingPage::new(config.dsh.home.clone(), Rc::clone(&on_retry), finish);
            stack.add_named(&onboard.widget, Some(PAGE_ONBOARD));
            stack.add_named(&connect_page.widget, Some(PAGE_CONNECT));
            {
                let this = Weak::clone(this);
                find.entry.connect_changed(move |_| {
                    if let Some(main) = this.upgrade() {
                        main.on_find_query_changed();
                    }
                });
            }
            {
                let this = Weak::clone(this);
                find.previous.connect_clicked(move |_| {
                    if let Some(main) = this.upgrade() {
                        main.find_step(false);
                    }
                });
            }
            {
                let this = Weak::clone(this);
                find.next.connect_clicked(move |_| {
                    if let Some(main) = this.upgrade() {
                        main.find_step(true);
                    }
                });
            }
            {
                let this = Weak::clone(this);
                find.close.connect_clicked(move |_| {
                    if let Some(main) = this.upgrade() {
                        main.close_find();
                    }
                });
            }
            {
                let this = Weak::clone(this);
                find.entry.connect_activate(move |_| {
                    if let Some(main) = this.upgrade() {
                        main.find_step(true);
                    }
                });
            }
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                keys.connect_key_pressed({
                    let this = Weak::clone(this);
                    move |_, key, _, state| {
                        let Some(main) = this.upgrade() else {
                            return glib::Propagation::Proceed;
                        };
                        if key == gdk::Key::Escape {
                            main.close_find();
                            return glib::Propagation::Stop;
                        }
                        if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                            && state.contains(gdk::ModifierType::SHIFT_MASK)
                        {
                            main.find_step(false);
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    }
                });
                find.entry.add_controller(keys);
            }
            Self {
                window,
                stack,
                overlay,
                status,
                bar,
                find,
                onboard,
                connect_page,
                onboarding_required: Cell::new(false),
                appearance: RefCell::new(appearance),
                base: config.dsh.url.clone(),
                state: RefCell::new(State::default()),
                weak: Weak::<MainWindow>::clone(this),
                _blur: blur,
            }
        })
    }

    /// 配置热重载：透明 CSS 开启时窗口保持完全不透明（背景透明度由页面透明样式表承担），
    /// 并把新的透明度热更新到已挂载 WebView；关闭透明 CSS 时透明度直接落在窗口上。
    pub fn apply_config(&self, config: &MainWindowConfig) {
        if config.inject_transparent_css {
            self.window.set_opacity(1.0);
        } else {
            self.window.set_opacity(config.opacity);
        }
        {
            let mut appearance = self.appearance.borrow_mut();
            appearance.opacity = config.opacity;
            appearance.blur_radius = config.blur_radius;
            appearance.inject_transparent_css = config.inject_transparent_css;
        }
        let styling = self.appearance.borrow().clone();
        install_style(&styling);
        if let Some(shell) = self.state.borrow().shell.clone() {
            if config.inject_transparent_css {
                shell.update_transparent_css(config.opacity);
            } else {
                shell.clear_transparent_css();
            }
            shell.update_shell_marker(config.opacity, config.inject_transparent_css);
        }
        self.window.queue_draw();
    }

    /// 关闭只是隐藏：WebView 留着，下次打开立即恢复；空闲到期再销毁。
    fn close(&self) -> glib::Propagation {
        self.window.set_visible(false);
        self.set_webview_paused(true);
        self.arm_idle();
        glib::Propagation::Stop
    }

    /// 打开（或带回前台）主窗口。
    pub fn show(&self) {
        self.disarm_idle();
        self.withdraw_undrawn_page();
        self.window.present();
        self.set_webview_paused(false);
        if self.onboarding_required.get() {
            self.onboard.on_shown();
            self.show_page(PAGE_ONBOARD);
            log::debug!("main window: shown, {}", self.describe());
            return;
        }
        if self.stack.visible_child_name().as_deref() == Some(PAGE_ONBOARD) {
            log::debug!("main window: shown, {}", self.describe());
            return;
        }
        if self.stack.visible_child_name().as_deref() == Some(PAGE_CONNECT) {
            if matches!(self.state.borrow().bridge, BridgeSnapshot::Connected) {
                self.enter_connected_web();
            } else {
                let bridge = self.state.borrow().bridge.clone();
                self.connect_page.on_shown(&bridge);
                log::debug!("main window: shown, {}", self.describe());
                return;
            }
        }
        if matches!(self.state.borrow().bridge, BridgeSnapshot::NeedsSetup(_)) {
            self.show_connect_page();
            log::debug!("main window: shown, {}", self.describe());
            return;
        }
        let ready = {
            let state = self.state.borrow();
            state.connected() && self.overlay.child().is_none()
        };
        if ready {
            self.mount_webview();
        }
        if self.showing_web() {
            self.focus_webview();
        }
        log::debug!("main window: shown, {}", self.describe());
    }

    /// 应用层在首次启动时调用：把向导定为当前页。实际显示窗口由 `show` 负责。
    pub fn require_onboarding(&self) {
        self.onboarding_required.set(true);
        self.onboard.on_shown();
        self.show_page(PAGE_ONBOARD);
    }

    fn show_connect_page(&self) {
        let bridge = self.state.borrow().bridge.clone();
        self.connect_page.on_shown(&bridge);
        self.show_page(PAGE_CONNECT);
    }

    /// 向导完成或在连接页上连上了：走回 WebView 的正常露面流程。
    fn enter_connected_web(&self) {
        self.bar.hide();
        let (mounted, loaded) = {
            let state = self.state.borrow();
            (self.overlay.child().is_some(), state.loaded)
        };
        if loaded {
            if self.page_drawn() {
                self.show_page(PAGE_WEB);
                self.focus_webview();
            } else {
                self.status.show_connecting(0);
                self.show_page(PAGE_STATUS);
                self.window.queue_draw();
            }
        } else {
            self.status.show_connecting(0);
            self.show_page(PAGE_STATUS);
            if !mounted && self.window.is_visible() {
                self.mount_webview();
            }
        }
    }

    fn finish_onboarding(&self) {
        self.onboarding_required.set(false);
        let mut state = crate::onboarding::load_state();
        state.onboarding_completed = true;
        if let Err(error) = crate::onboarding::save_state(&state) {
            log::warn!("cannot save onboarding state: {error}");
        }
        let bridge = self.state.borrow().bridge.clone();
        match bridge {
            BridgeSnapshot::Connected => {
                self.enter_connected_web();
                crate::maybe_show_widget_hint();
            }
            _ => self.show_connect_page(),
        }
    }

    /// 重新呈现窗口之前：还没画出来的页面先收回状态页后面，从这一刻起重新等状态页画出一帧。
    fn withdraw_undrawn_page(&self) {
        if self.showing_web() && !self.page_drawn() {
            self.show_page(PAGE_STATUS);
        }
    }

    /// Web 页真的露面过：成为可见页之后窗口又画了 [`SETTLE_FRAMES`] 帧。没画出来的页面没有
    /// 可恢复的画面，也不能给全透明窗口承担任何一帧。
    fn page_drawn(&self) -> bool {
        let state = self.state.borrow();
        state
            .page_frame
            .is_some_and(|frame| state.painted >= frame + SETTLE_FRAMES)
    }

    /// 帧时钟每一帧画完之后调用。窗口关着的时候帧时钟照样可能走完一轮，但 GDK 不渲染，
    /// 那样的帧不算数。
    fn frame_painted(&self) {
        if self.window.is_visible() {
            self.count_frame();
        }
    }

    /// 记一帧，再看已经加载的页面现在能不能露面。
    fn count_frame(&self) {
        self.state.borrow_mut().painted += 1;
        self.reveal_if_due();
    }

    /// 此刻可见的是不是 Web 页。
    fn showing_web(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some(PAGE_WEB)
    }

    /// 把键盘焦点交给当前 WebView，重开窗口后可以直接输入。
    fn focus_webview(&self) {
        if let Some(shell) = self.state.borrow().shell.clone() {
            shell.view.grab_focus();
        }
    }

    /// 主窗隐藏/展示时暂停或恢复页面动画；没有 WebView 或尚未装上插件时是空操作。
    fn set_webview_paused(&self, paused: bool) {
        let Some(shell) = self.state.borrow().shell.clone() else {
            return;
        };
        let script = if paused {
            "window.__dshGlanceSetPaused?.(true)"
        } else {
            "window.__dshGlanceSetPaused?.(false)"
        };
        shell
            .view
            .evaluate_javascript(script, None, None, None::<&gtk4::gio::Cancellable>, |_| {});
    }

    /// 可见页还是状态页、页面已经加载、连接桥正常，而且状态页这一帧确实画过了，才让页面露面。
    /// 窗口背景全透明：渲染树是空的那一帧 GTK 不提交 buffer，合成器也就不会映射这个窗口，
    /// 而 WebKit 要等窗口可见才产出第一帧。所以第一帧永远交给状态页，页面只在它之后出现。
    fn reveal_if_due(&self) {
        let due = {
            let state = self.state.borrow();
            self.stack.visible_child_name().as_deref() == Some(PAGE_STATUS)
                && self.has_webview()
                && state.loaded
                && state.connected()
                && state.painted > state.status_since
        };
        if due {
            let frame = self.state.borrow().painted;
            self.state.borrow_mut().page_frame = Some(frame);
            self.stack.set_visible_child_name(PAGE_WEB);
            self.focus_webview();
            log::debug!("page: shown after frame {frame}");
        }
    }

    /// 打开主窗口并直达指定会话。
    pub fn open_session(&self, session_id: &str) {
        self.state.borrow_mut().pending_session = Some(session_id.to_owned());
        self.show();
        if self.state.borrow().loaded {
            self.reveal_pending_session();
        }
    }

    /// 此刻是否带着 WebView。挂载与撤下时 overlay 的子控件和 [`State::shell`] 总是一起变，
    /// 状态机只认这一个事实，测试也就能拿一个普通控件顶替 WebView。
    pub fn has_webview(&self) -> bool {
        self.overlay.child().is_some()
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// 已安装的设置插件刚被换掉：DSH 客户端模块系统对已打开的页面不推送更新，页面会一直
    /// 停在旧版插件上，新的配色映射、DS Bot 接管都不会生效。这里重挂一次 WebView，让它
    /// 按新插件重新加载。页面没挂上时什么都不做，下次挂载自然会用新的副本。
    pub fn reload_after_plugin_update(&self) {
        if !self.has_webview() {
            return;
        }
        log::info!("DSH settings plugin changed; reloading the page to pick it up");
        self.discard_webview();
        if self.window.is_visible() {
            self.mount_webview();
        }
    }

    /// 调试用：在已加载的页面里执行一段脚本，返回它的 JSON 值。
    pub fn evaluate(&self, script: &str) -> Result<String, PageError> {
        let shell = self.state.borrow().shell.clone();
        match shell {
            Some(shell) => shell.evaluate(script),
            None => Err(PageError::Localized(LocalizedMessage::new(
                "mw.webview.no_webview",
            ))),
        }
    }

    /// 一行主窗口状态，给 `--status` 与调试心跳用；不含任何凭据。
    pub fn describe(&self) -> String {
        let drawn = self.page_drawn();
        let state = self.state.borrow();
        format!(
            "main window: visible={} page={} webview={} loaded={} drawn={} connected={} frames={} idle={}",
            self.window.is_visible(),
            self.stack.visible_child_name().as_deref().unwrap_or("-"),
            self.has_webview(),
            state.loaded,
            drawn,
            state.connected(),
            self.window
                .frame_clock()
                .map_or(-1, |clock| clock.frame_counter()),
            state.idle.is_some(),
        )
    }

    /// 连接桥某一时刻的状态决定主窗口显示什么。主窗口可能晚于连接桥的各个事件才创建，
    /// 所以调用方在创建后要把最近的状态补送一次。
    pub fn on_bridge_status(&self, status: &BridgeSnapshot) {
        self.state.borrow_mut().bridge = status.clone();
        self.onboard.on_bridge_status(status);
        self.connect_page.on_bridge_status(status);
        let current = self.stack.visible_child_name();
        let in_setup =
            current.as_deref() == Some(PAGE_ONBOARD) || current.as_deref() == Some(PAGE_CONNECT);
        match status {
            // 页面此刻露着，重试期间绝不换页，只在顶部提示。状态页在前面时状态页照常更新：
            // 上一次失败的错误页和「立即重试」不能在重连期间继续挂着。
            BridgeSnapshot::Connecting { attempt } => {
                if self.showing_web() {
                    self.bar.show_connecting(*attempt);
                } else if !in_setup {
                    self.status.show_connecting(*attempt);
                    self.show_page(PAGE_STATUS);
                }
            }
            BridgeSnapshot::Connected => {
                self.bar.hide();
                if current.as_deref() == Some(PAGE_ONBOARD) {
                    // 向导页留着，等用户看完操作说明并点完成。
                } else if current.as_deref() == Some(PAGE_CONNECT) {
                    if !self.onboarding_required.get() {
                        self.enter_connected_web();
                    }
                } else {
                    let (mounted, loaded) = {
                        let state = self.state.borrow();
                        (self.overlay.child().is_some(), state.loaded)
                    };
                    if loaded {
                        // 页面加载过：已经露面的原样保留；还没露面的让帧时钟再走一帧，
                        // [`Self::reveal_if_due`] 会在状态页画完之后决定。
                        self.window.queue_draw();
                    } else if mounted {
                        // 页面还在加载：错误页换成连接中，等它加载完自己露面。
                        self.status.show_connecting(0);
                        self.show_page(PAGE_STATUS);
                    } else if self.window.is_visible() {
                        // 窗口关着就不创建 WebView：常驻时保持轻量，下次打开再说。
                        self.mount_webview();
                    }
                }
            }
            BridgeSnapshot::Failed(reason) => {
                self.bar.hide();
                if !in_setup {
                    // 此刻确实没连上：之后页面加载完也不能把这张错误页顶掉。
                    self.status
                        .show_failed(&i18n::t("mw.error.bridge_failed"), reason);
                    self.show_page(PAGE_STATUS);
                }
            }
            BridgeSnapshot::NeedsSetup(_) => {
                self.bar.hide();
                if current.as_deref() == Some(PAGE_ONBOARD) {
                    // 向导里连接页已经在显示原因。
                } else if current.as_deref() == Some(PAGE_CONNECT) {
                    // 独立连接页自己更新。
                } else if self.onboarding_required.get() {
                    self.onboard.on_shown();
                    self.show_page(PAGE_ONBOARD);
                } else {
                    self.show_connect_page();
                }
            }
        }
    }

    fn handle_shortcut(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        if key == gdk::Key::Escape && self.find.widget.is_visible() {
            self.close_find();
            return glib::Propagation::Stop;
        }
        let Some(shortcut) = shortcut(key, state) else {
            return glib::Propagation::Proceed;
        };
        match shortcut {
            Shortcut::Hide => {
                self.window.set_visible(false);
                self.set_webview_paused(true);
                self.arm_idle();
                glib::Propagation::Stop
            }
            Shortcut::Find => self.open_find(),
            Shortcut::Page(action) => self.run_on_page(action),
        }
    }

    /// 页面级快捷键；还没有 WebView 时原样放行。
    fn run_on_page(&self, action: PageAction) -> glib::Propagation {
        let Some(view) = self
            .state
            .borrow()
            .shell
            .as_ref()
            .map(|shell| shell.view.clone())
        else {
            return glib::Propagation::Proceed;
        };
        match action {
            PageAction::Zoom(factor) => view.set_zoom_level(zoomed(view.zoom_level(), factor)),
            PageAction::ZoomReset => view.set_zoom_level(1.0),
            PageAction::Reload => view.reload(),
            PageAction::ReloadBypassCache => view.reload_bypass_cache(),
            PageAction::Back => view.go_back(),
            PageAction::Forward => view.go_forward(),
        }
        glib::Propagation::Stop
    }

    fn find_controller(&self) -> Option<webkit6::FindController> {
        self.state
            .borrow()
            .shell
            .as_ref()
            .and_then(|shell| shell.view.find_controller())
    }

    fn open_find(&self) -> glib::Propagation {
        if !self.showing_web() || self.find_controller().is_none() {
            return glib::Propagation::Proceed;
        }
        self.find.widget.set_visible(true);
        self.find.entry.grab_focus();
        if !self.find.entry.text().is_empty() {
            self.on_find_query_changed();
        }
        glib::Propagation::Stop
    }

    fn on_find_query_changed(&self) {
        let query = self.find.entry.text();
        let Some(controller) = self.find_controller() else {
            return;
        };
        if query.is_empty() {
            controller.search_finish();
            self.find.count.set_label("");
            return;
        }
        self.find.count.set_label("");
        let options =
            (webkit6::FindOptions::CASE_INSENSITIVE | webkit6::FindOptions::WRAP_AROUND).bits();
        controller.search(query.as_str(), options, u32::MAX);
        controller.count_matches(query.as_str(), options, u32::MAX);
    }

    fn find_step(&self, forward: bool) {
        if self.find.entry.text().is_empty() {
            return;
        }
        let Some(controller) = self.find_controller() else {
            return;
        };
        if forward {
            controller.search_next();
        } else {
            controller.search_previous();
        }
    }

    fn close_find(&self) {
        self.find.widget.set_visible(false);
        self.find.count.set_label("");
        if let Some(controller) = self.find_controller() {
            controller.search_finish();
        }
        self.focus_webview();
    }

    fn set_find_count(&self, count: u32) {
        if !self.find.widget.get_visible() {
            return;
        }
        let count = count.to_string();
        self.find
            .count
            .set_label(&i18n::t_args("mw.find.count", &[("count", count.as_str())]));
    }

    /// 第一次需要时才创建 WebView；连上 dsh web 之后 session 文件里才有可用的 cookie。
    fn mount_webview(&self) {
        // 与连接桥同一条规则：启动行里的地址优先于配置，页面去的就是桥接连上的那个地址。
        let launch_url = crate::auth::load_launch_url();
        let base = crate::auth::dsh_base(launch_url.as_ref().ok(), &self.base);
        let now = SystemTime::now();
        match crate::auth::load_session() {
            Ok(cookie) if cookie.is_valid_at(now) && cookie.matches_base(&base) => {
                self.mount_webview_with(base, cookie);
            }
            Ok(_) => self.page_failed(LocalizedMessage::new("mw.webview.cookie_expired")),
            Err(error) => self.page_failed(
                LocalizedMessage::new("mw.webview.cookie_read_failed")
                    .message("error", error.localize()),
            ),
        }
    }

    fn mount_webview_with(&self, base: Url, cookie: crate::auth::SessionCookie) {
        // 新页面挂上来，状态页回到连接中；上一次「无法打开 DSH 页面」与查找条都不能再留着。
        self.status.show_connecting(0);
        self.find.widget.set_visible(false);
        self.find.count.set_label("");
        let appearance = self.appearance.borrow().clone();
        let shell = Rc::new(webview::Shell::new(&appearance));
        if let Some(controller) = shell.view.find_controller() {
            let this = Weak::clone(&self.weak);
            controller.connect_counted_matches(move |_, count| {
                if let Some(main) = this.upgrade() {
                    main.set_find_count(count);
                }
            });
            let this = Weak::clone(&self.weak);
            controller.connect_failed_to_find_text(move |_| {
                if let Some(main) = this.upgrade() {
                    main.set_find_count(0);
                }
            });
        }
        {
            let this = Weak::clone(&self.weak);
            let current = Rc::downgrade(&shell);
            shell.view.connect_load_changed(move |_, event| {
                if matches!(event, webkit6::LoadEvent::Finished) {
                    let (Some(main), Some(shell)) = (this.upgrade(), current.upgrade()) else {
                        return;
                    };
                    let is_current = main
                        .state
                        .borrow()
                        .shell
                        .as_ref()
                        .is_some_and(|current| Rc::ptr_eq(current, &shell));
                    // 加载失败之后 WebKit 照样发 Finished，那一次不算加载完成。
                    if !is_current || shell.failed() {
                        return;
                    }
                    // 页面还停在空白页也不算：WebKit 对浏览器封锁的端口不发 load-failed，只是
                    // 悄悄拦下导航（见 [`webview::Shell::is_blank`]）。换页要等信号发完再撤。
                    if shell.is_blank() {
                        when_page_is_current(&this, &current, |main| {
                            main.page_failed(LocalizedMessage::new("mw.error.blank_page"));
                        });
                        return;
                    }
                    main.page_loaded();
                }
            });
        }
        {
            let this = Weak::clone(&self.weak);
            let current = Rc::downgrade(&shell);
            // 失败之后 WebKit 紧接着还会发 Finished：失败要先记在页面上才拦得住那一次完成；
            // 换页则要等信号发完（见 [`when_page_is_current`]）。
            shell.view.connect_load_failed(move |_, _, _, error| {
                log::error!("cannot load the DSH WebUI: {}", error.message());
                if let Some(shell) = current.upgrade() {
                    shell.mark_failed();
                }
                let message =
                    LocalizedMessage::new("mw.error.load_failed").text("error", error.message());
                when_page_is_current(&this, &current, move |main| main.page_failed(message));
                // 用自己的错误页报告，不要 WebKit 自带的那张。
                true
            });
        }
        {
            let this = Weak::clone(&self.weak);
            let current = Rc::downgrade(&shell);
            shell
                .view
                .connect_web_process_terminated(move |view, reason| {
                    log::error!("the WebKit process behind the DSH page is gone: {reason:?}");
                    let mut details = String::new();
                    let _ = writeln!(details, "reason: {reason:?}");
                    let _ = writeln!(details, "uri: {:?}", view.uri());
                    let _ = writeln!(details, "title: {:?}", view.title());
                    let _ = writeln!(details, "webview: {}x{}", view.width(), view.height());
                    if let Some(main) = this.upgrade() {
                        let _ = writeln!(details, "{}", main.describe());
                        let _ = writeln!(
                            details,
                            "window: {}x{} scale={}",
                            main.window.width(),
                            main.window.height(),
                            main.window.scale_factor()
                        );
                    }
                    let _ = writeln!(details, "{}", crate::logging::environment_summary());
                    log::debug!("web process terminated details:\n{details}");
                    if crate::debug::flags().log {
                        if let Some(path) =
                            crate::logging::write_crash_report("web process terminated", &details)
                        {
                            log::error!("crash report written: {}", path.display());
                        }
                    }
                    when_page_is_current(&this, &current, |main| {
                        main.page_failed(LocalizedMessage::new("mw.error.process_terminated"));
                    });
                });
        }
        {
            let mut state = self.state.borrow_mut();
            state.shell = Some(Rc::clone(&shell));
            state.loaded = false;
            state.page_frame = None;
        }
        // 页面控件进窗口，可见页先不动：第一帧由状态页承担，理由见 [`Self::reveal_if_due`]。
        self.overlay.set_child(Some(&shell.view));
        let this = Weak::clone(&self.weak);
        log::debug!("webview: mounted, loading {base}");
        glib::MainContext::default().spawn_local(async move {
            if let Err(error) = shell.load(&base, &cookie).await {
                log::error!(
                    "cannot load the DSH WebUI: {}",
                    error.render(i18n::active())
                );
                let message = LocalizedMessage::new("mw.error.load_failed")
                    .message("error", error.localize());
                when_page_is_current(&this, &Rc::downgrade(&shell), move |main| {
                    main.page_failed(message)
                });
            }
        });
    }

    /// 页面成功加载完成；加载失败走的是 [`Self::page_failed`]。
    fn page_loaded(&self) {
        self.state.borrow_mut().loaded = true;
        log::debug!(
            "page: loaded, connected={}",
            self.state.borrow().connected()
        );
        // 让帧时钟再走一帧：[`Self::reveal_if_due`] 在那一帧画完后决定页面能不能露面。
        self.window.queue_draw();
        self.reveal_pending_session();
    }

    /// 有待打开的会话就直达一次，之后清空，绝不重复；还没有页面时先留着，等页面加载完再说。
    fn reveal_pending_session(&self) {
        let Some(shell) = self.state.borrow().shell.clone() else {
            return;
        };
        let Some(session_id) = self.state.borrow_mut().pending_session.take() else {
            return;
        };
        glib::MainContext::default().spawn_local(async move {
            if let Err(error) = shell.open_session(&session_id).await {
                log::warn!(
                    "cannot open the requested session: {}",
                    error.render(i18n::active())
                );
            }
        });
    }

    /// 关着的主窗口开始计空闲；没有 WebView，或配置关闭了销毁，就不计。
    fn arm_idle(&self) {
        self.disarm_idle();
        if !self.appearance.borrow().idle_destroy_enabled || !self.has_webview() {
            return;
        }
        let seconds = self
            .appearance
            .borrow()
            .idle_destroy_secs
            .clamp(1, u64::from(u32::MAX)) as u32;
        let this = Weak::clone(&self.weak);
        let idle = glib::timeout_add_seconds_local(seconds, move || {
            if let Some(main) = this.upgrade() {
                main.discard_webview();
                log::info!("Main WebView destroyed after idle timeout");
            }
            glib::ControlFlow::Break
        });
        self.state.borrow_mut().idle = Some(idle);
        log::debug!("main window: hidden, the WebView goes away in {seconds}s");
    }

    fn disarm_idle(&self) {
        if let Some(idle) = self.state.borrow_mut().idle.take() {
            idle.remove();
        }
    }

    /// 撤下 WebView 并释放最后一个引用，WebKit 的页面进程随之退出。
    fn discard_webview(&self) {
        // 窗口用强引用记着焦点控件；焦点控件被撤下时 GTK 还会再留一个引用，等下一帧画完才把
        // 焦点挪走。空闲销毁发生在窗口关着的时候，没有下一帧，这两个引用就一直挂着，WebView
        // 永远不会释放。它都要走了，先把焦点交还给窗口。
        gtk4::prelude::RootExt::set_focus(&self.window, gtk4::Widget::NONE);
        self.overlay.set_child(gtk4::Widget::NONE);
        self.find.widget.set_visible(false);
        self.find.count.set_label("");
        self.disarm_idle();
        {
            let mut state = self.state.borrow_mut();
            state.shell = None;
            state.loaded = false;
            state.page_frame = None;
        }
        // 没有页面可显示了，状态页顶上，窗口下次打开时的第一帧也由它承担。上面写什么仍由连接桥
        // 最近的状态决定：桥已经失败时还是错误页，「立即重试」不能跟着页面一起没了——桥正等着它。
        self.bar.hide();
        self.show_page(PAGE_STATUS);
        match self.state.borrow().bridge.clone() {
            BridgeSnapshot::Failed(reason) => self
                .status
                .show_failed(&i18n::t("mw.error.bridge_failed"), &reason),
            BridgeSnapshot::Connecting { attempt } => self.status.show_connecting(attempt),
            BridgeSnapshot::Connected => self.status.show_connecting(0),
            BridgeSnapshot::NeedsSetup(_) => self.status.show_connecting(0),
        }
        log::debug!("webview: discarded");
    }

    /// 页面起不来（cookie 不可用、加载失败、进程崩溃）：撤下它，把原因交给状态页。
    /// 连接桥多半还连着，「立即重试」会让它重新连接，页面随之重新挂载。
    fn page_failed(&self, message: LocalizedMessage) {
        self.discard_webview();
        self.status
            .show_failed(&i18n::t("mw.error.page_failed"), &message);
        // 窗口开着的时候，键盘焦点刚随页面一起交还了：把它交给「立即重试」。
        if self.window.is_visible() {
            self.status.retry.grab_focus();
        }
    }

    fn show_page(&self, page: &str) {
        if page == PAGE_STATUS {
            // 从这一刻起，状态页要再画出一帧，已加载的页面才有资格露面。
            let painted = self.state.borrow().painted;
            self.state.borrow_mut().status_since = painted;
        }
        // 切页会发出通知，回调里可能要读状态：借用先在这里还掉。
        self.stack.set_visible_child_name(page);
    }
}

/// 页面的回调只在这个页面仍是窗口当前页面时才生效：页面被撤下或替换之后，它迟到的回调
/// 不能改写新页面的状态。不在页面自己的信号处理过程中动手，等这一轮事件处理完再说。
fn when_page_is_current(
    this: &Weak<MainWindow>,
    shell: &Weak<webview::Shell>,
    action: impl FnOnce(&MainWindow) + 'static,
) {
    let this = Weak::clone(this);
    let shell = Weak::clone(shell);
    // 排到主循环的下一轮：那时页面自己的信号已经发完，撤下它才安全。
    glib::MainContext::default().spawn_local(async move {
        let (Some(main), Some(shell)) = (this.upgrade(), shell.upgrade()) else {
            return;
        };
        let is_current = main
            .state
            .borrow()
            .shell
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, &shell));
        if is_current {
            action(&main);
        }
    });
}

/// 窗口层透明，毛玻璃由 [`blur`] 提供。原生页铺一层与 DSH WebUI 页面外壳一致的整页遮罩
/// （亮色白 86%、暗色 #151517 50%）：状态/错误页直接把居中的提示叠在遮罩上，欢迎向导与
/// 连接页的半透明卡片叠在它上面；WebView 页不套遮罩，页面自己的注入 CSS 已画了同样的一层，
/// 套两份会叠成双重白底。
fn style(config: &MainWindowConfig) -> String {
    let blur = if config.blur {
        blur::css(config.blur_radius)
    } else {
        String::new()
    };
    format!(
        "window.dsh-main {{ background-color: transparent; {blur} }}
        .dsh-page-scrim {{ background-color: alpha(#ffffff, 0.86); }}
        .dsh-page-scrim {{ color: #161920; }}
        .dsh-status-card {{ background-color: #ffffff; color: #161920; \
            border: none; box-shadow: none; \
            border-radius: 16px; padding: 28px 36px; }}
        .dsh-status-card button {{ margin-top: 8px; }}
        .dsh-status-card entry {{ background-image: none; background-color: #f2f4f8; \
            color: #161920; border: none; box-shadow: none; outline: none; \
            border-radius: 10px; min-height: 36px; padding: 4px 12px; }}
        .dsh-status-card entry:focus-within {{ background-color: #ebeff7; }}
        .dsh-onboard-card {{ padding: 26px 34px 22px 34px; }}
        .dsh-onboard-title {{ margin-bottom: 2px; }}
        .dsh-onboard-status {{ font-weight: 600; }}
        .dsh-plugin-name {{ font-weight: 700; }}
        .dsh-onboard-error {{ color: #dc2626; }}
        .dsh-link-button {{ padding: 2px 8px; }}
        .dsh-status-bar {{ background-color: #ffffff; color: #161920; \
            border: none; box-shadow: none; \
            border-radius: 999px; padding: 5px 14px; margin-top: 10px; }}
        @media (prefers-color-scheme: dark) {{
            .dsh-page-scrim {{ background-color: alpha(#151517, 0.50); }}
            .dsh-page-scrim {{ color: #f1f3f7; }}
            .dsh-status-card {{ background-color: #1b1e25; color: #f1f3f7; }}
            .dsh-status-card entry {{ background-color: #252933; color: #f1f3f7; }}
            .dsh-status-card entry:focus-within {{ background-color: #2b303d; }}
            .dsh-onboard-error {{ color: #f87171; }}
            .dsh-status-bar {{ background-color: #1b1e25; color: #f1f3f7; }}
        }}"
    )
}

thread_local! {
    /// 主窗口样式表只向显示器挂一次；热重载时原地换掉它的内容，显示器上的注册跟着 provider 走。
    /// GTK 对象不是 `Send`，所以放在 UI 线程的 `thread_local` 里而不是 `static`。
    static STYLE_PROVIDER: std::cell::OnceCell<gtk4::CssProvider> =
        const { std::cell::OnceCell::new() };
}

/// 原生页（状态/错误、欢迎向导、连接页）的外层整页容器：铺满窗口并带上页面遮罩，
/// 内层把页面内容居中。
fn scrim_page(child: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    page.add_css_class("dsh-page-scrim");
    page.set_halign(gtk4::Align::Fill);
    page.set_valign(gtk4::Align::Fill);
    page.set_hexpand(true);
    page.set_vexpand(true);
    let center = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    center.set_halign(gtk4::Align::Center);
    center.set_valign(gtk4::Align::Center);
    center.set_hexpand(true);
    center.set_vexpand(true);
    center.set_margin_top(24);
    center.set_margin_bottom(24);
    center.set_margin_start(24);
    center.set_margin_end(24);
    center.append(child);
    page.append(&center);
    page
}

fn install_style(config: &MainWindowConfig) {
    STYLE_PROVIDER.with(|cell| {
        let provider = cell.get_or_init(|| {
            let provider = gtk4::CssProvider::new();
            crate::style::install(&provider, "main window style");
            provider
        });
        provider.load_from_string(&style(config));
    });
}

/// 内置快捷键；其余按键一律放行给页面。
fn shortcut(key: gdk::Key, modifiers: gdk::ModifierType) -> Option<Shortcut> {
    let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
    let alt = modifiers.contains(gdk::ModifierType::ALT_MASK);
    match key {
        gdk::Key::w | gdk::Key::W if control && !shift && !alt => Some(Shortcut::Hide),
        gdk::Key::f | gdk::Key::F if control && !shift && !alt => Some(Shortcut::Find),
        gdk::Key::r | gdk::Key::R if control && shift && !alt => {
            Some(Shortcut::Page(PageAction::ReloadBypassCache))
        }
        gdk::Key::r | gdk::Key::R if control && !alt => Some(Shortcut::Page(PageAction::Reload)),
        gdk::Key::F5 if !alt && !shift => Some(Shortcut::Page(PageAction::Reload)),
        gdk::Key::equal | gdk::Key::plus | gdk::Key::KP_Add if control && !alt => {
            Some(Shortcut::Page(PageAction::Zoom(ZOOM_STEP)))
        }
        gdk::Key::minus | gdk::Key::KP_Subtract if control && !alt => {
            Some(Shortcut::Page(PageAction::Zoom(1.0 / ZOOM_STEP)))
        }
        gdk::Key::_0 | gdk::Key::KP_0 if control && !alt => {
            Some(Shortcut::Page(PageAction::ZoomReset))
        }
        gdk::Key::Left if alt && !control => Some(Shortcut::Page(PageAction::Back)),
        gdk::Key::Right if alt && !control => Some(Shortcut::Page(PageAction::Forward)),
        _ => None,
    }
}

/// 按系数缩放并夹在可读范围内。
fn zoomed(current: f64, factor: f64) -> f64 {
    (current * factor).clamp(ZOOM_LIMITS.0, ZOOM_LIMITS.1)
}

#[cfg(test)]
mod tests {
    use super::{
        shortcut, zoomed, BridgeSnapshot, MainWindow, PageAction, Shortcut, PAGE_CONNECT,
        PAGE_ONBOARD, PAGE_STATUS, PAGE_WEB, ZOOM_LIMITS,
    };
    use crate::config::Config;
    use crate::i18n::{self, Locale, LocalizedMessage};
    use crate::test_ui::webkit_processes;
    use gtk4::gdk;
    use gtk4::prelude::*;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    fn control() -> gdk::ModifierType {
        gdk::ModifierType::CONTROL_MASK
    }

    #[test]
    fn the_documented_shortcuts_are_the_only_ones_intercepted() {
        use PageAction::{Back, Forward, Reload, ReloadBypassCache, Zoom, ZoomReset};
        use Shortcut::{Find, Hide, Page};
        let shift_control = control() | gdk::ModifierType::SHIFT_MASK;
        let alt = gdk::ModifierType::ALT_MASK;
        for (key, state, expected) in [
            (gdk::Key::w, control(), Some(Hide)),
            (gdk::Key::W, control(), Some(Hide)),
            (gdk::Key::f, control(), Some(Find)),
            (gdk::Key::F, control(), Some(Find)),
            (gdk::Key::F5, gdk::ModifierType::empty(), Some(Page(Reload))),
            (gdk::Key::r, control(), Some(Page(Reload))),
            (gdk::Key::r, shift_control, Some(Page(ReloadBypassCache))),
            (gdk::Key::R, shift_control, Some(Page(ReloadBypassCache))),
            (gdk::Key::Left, alt, Some(Page(Back))),
            (gdk::Key::Right, alt, Some(Page(Forward))),
            (gdk::Key::equal, control(), Some(Page(Zoom(1.1)))),
            (gdk::Key::plus, control(), Some(Page(Zoom(1.1)))),
            (gdk::Key::KP_Add, control(), Some(Page(Zoom(1.1)))),
            (gdk::Key::minus, control(), Some(Page(Zoom(1.0 / 1.1)))),
            (
                gdk::Key::KP_Subtract,
                control(),
                Some(Page(Zoom(1.0 / 1.1))),
            ),
            (gdk::Key::_0, control(), Some(Page(ZoomReset))),
            (gdk::Key::KP_0, control(), Some(Page(ZoomReset))),
            // 页面自己的按键不能被抢走。
            (gdk::Key::w, gdk::ModifierType::empty(), None),
            (gdk::Key::w, gdk::ModifierType::SHIFT_MASK, None),
            (gdk::Key::w, shift_control, None),
            (gdk::Key::equal, gdk::ModifierType::empty(), None),
            (gdk::Key::_0, gdk::ModifierType::empty(), None),
            (gdk::Key::F5, control(), Some(Page(Reload))),
            (gdk::Key::F5, alt, None),
            (gdk::Key::f, gdk::ModifierType::empty(), None),
            (gdk::Key::f, shift_control, None),
            (gdk::Key::Left, gdk::ModifierType::empty(), None),
            (gdk::Key::Right, gdk::ModifierType::empty(), None),
            (gdk::Key::Left, control(), None),
            (gdk::Key::r, gdk::ModifierType::SHIFT_MASK, None),
        ] {
            assert_eq!(shortcut(key, state), expected, "{key:?} {state:?}");
        }
    }

    /// 连接桥先连上、主窗口后创建时，靠快照补上「已连接」。
    #[test]
    fn a_snapshot_carries_the_failure_reason_and_the_retry_count() {
        use crate::dsh_client::{BridgeStatus, ConnectError};
        let connecting = BridgeStatus::Connecting { attempt: 3 };
        assert_eq!(
            BridgeSnapshot::from(&connecting),
            BridgeSnapshot::Connecting { attempt: 3 }
        );
        assert_eq!(
            BridgeSnapshot::from(&BridgeStatus::Connected),
            BridgeSnapshot::Connected
        );
        let failed = BridgeStatus::Failed(ConnectError::Unreachable);
        assert_eq!(
            BridgeSnapshot::from(&failed),
            BridgeSnapshot::Failed(LocalizedMessage::new("mw.connect.unreachable"))
        );
        let needs_setup = BridgeStatus::NeedsSetup(ConnectError::Unauthorized);
        assert_eq!(
            BridgeSnapshot::from(&needs_setup),
            BridgeSnapshot::NeedsSetup(LocalizedMessage::new("mw.connect.unauthorized"))
        );
    }

    /// 快照的手写 Debug 保持旧形状，并把原因按当前语言渲染而不暴露 key/参数结构。
    #[test]
    fn bridge_snapshot_debug_renders_the_localized_reason() {
        assert_eq!(
            format!("{:?}", BridgeSnapshot::Connecting { attempt: 3 }),
            "Connecting { attempt: 3 }"
        );
        assert_eq!(format!("{:?}", BridgeSnapshot::Connected), "Connected");

        let message = LocalizedMessage::new("mw.connect.unreachable");
        assert_eq!(
            message.render(Locale::ZhCn),
            "无法连接到 dsh web，请确认服务正在运行且地址有效"
        );
        assert_eq!(
            message.render(Locale::En),
            "Cannot reach dsh web. Make sure it is running and the URL is current."
        );
        let failed = BridgeSnapshot::Failed(message);
        let debug = format!("{failed:?}");
        assert!(
            debug.starts_with("Failed(\""),
            "the tuple variant and quotes keep the old shape: {debug}"
        );
        assert!(
            debug.contains("无法连接到 dsh web，请确认服务正在运行且地址有效"),
            "{debug}"
        );
        assert!(!debug.contains("mw.connect.unreachable"), "{debug}");

        let needs_setup =
            BridgeSnapshot::NeedsSetup(LocalizedMessage::new("mw.connect.unauthorized"));
        let debug = format!("{needs_setup:?}");
        assert!(debug.starts_with("NeedsSetup(\""), "{debug}");
        assert!(!debug.contains("args"), "{debug}");
    }

    /// 首次引导页优先于连接桥状态；走完引导之后，缺凭据才交给独立连接页。
    #[test]
    fn onboarding_takes_priority_and_needs_setup_shows_the_connection_page() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.ActivationTest")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let guided = MainWindow::new(&app, &Config::default(), || {});
            guided.require_onboarding();
            assert!(showing(&guided, PAGE_ONBOARD));
            guided.on_bridge_status(&BridgeSnapshot::NeedsSetup(LocalizedMessage::new(
                "mw.connect.needs_setup",
            )));
            assert!(
                showing(&guided, PAGE_ONBOARD),
                "缺凭据时向导不能被连接页顶掉"
            );
            guided.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(
                showing(&guided, PAGE_ONBOARD),
                "连上了也不自动跳过还没看完的向导"
            );

            let returning = MainWindow::new(&app, &Config::default(), || {});
            returning.on_bridge_status(&BridgeSnapshot::NeedsSetup(LocalizedMessage::new(
                "mw.connect.needs_setup",
            )));
            assert!(showing(&returning, PAGE_CONNECT));
            returning.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(
                showing(&returning, PAGE_STATUS),
                "独立连接页连上后回到正常的 Web 页露面流程"
            );
        });
    }

    #[test]
    fn zoom_never_leaves_the_readable_range() {
        assert!((zoomed(1.0, 1.1) - 1.1).abs() < 1e-12);
        assert_eq!(zoomed(ZOOM_LIMITS.1, 1.1), ZOOM_LIMITS.1);
        assert_eq!(zoomed(ZOOM_LIMITS.0, 1.0 / 1.1), ZOOM_LIMITS.0);
    }

    /// 热重载应用 `main_window` 的立即生效字段：透明 CSS 开启时窗口保持不透明，
    /// 由页面透明样式表承担透明度；关闭透明 CSS 时透明度才落回窗口。
    #[test]
    fn applying_config_updates_the_window_opacity() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M7Test.Apply")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            assert!(
                (main.window.opacity() - 1.0).abs() < 1.0 / 255.0,
                "transparent CSS keeps the window fully opaque: {}",
                main.window.opacity()
            );
            let mut config = Config::default();
            config.main_window.opacity = 0.25;
            config.main_window.blur_radius = 64;

            main.apply_config(&config.main_window);

            assert!(
                (main.window.opacity() - 1.0).abs() < 1.0 / 255.0,
                "transparent CSS mode stays fully opaque on hot reload: {}",
                main.window.opacity()
            );
            config.main_window.inject_transparent_css = false;
            main.apply_config(&config.main_window);
            assert!(
                (main.window.opacity() - 0.25).abs() < 1.0 / 255.0,
                "without transparent CSS the opacity lands on the window: {}",
                main.window.opacity()
            );
            let css = super::STYLE_PROVIDER.with(|cell| {
                cell.get()
                    .expect("the stylesheet provider exists after the window is built")
                    .to_str()
                    .to_string()
            });
            assert!(
                css.contains("dsh-main") && css.contains("dsh-status-card"),
                "the stylesheet is reinstalled: {css}"
            );
            // 与其他不显示的窗口测试一样不销毁顶层窗口：还没 realize 的窗口直接 destroy 在当前 GTK 上会崩溃。
        });
    }

    #[test]
    fn native_pages_use_the_same_scrim_as_the_dsh_shell() {
        let css = super::style(&Config::default().main_window);
        assert!(
            css.contains(".dsh-page-scrim { background-color: alpha(#ffffff, 0.86); }"),
            "{css}"
        );
        assert!(css.contains(".dsh-page-scrim { color: #161920; }"), "{css}");
        assert!(
            css.contains(".dsh-page-scrim { background-color: alpha(#151517, 0.50); }"),
            "{css}"
        );
        assert!(css.contains(".dsh-page-scrim { color: #f1f3f7; }"), "{css}");
    }

    #[test]
    fn status_surfaces_use_borderless_solid_tokens() {
        let css = super::style(&Config::default().main_window);
        for needle in [
            ".dsh-status-card { background-color: #ffffff; color: #161920;",
            "border: none; box-shadow: none;",
            "border-radius: 16px;",
            ".dsh-status-bar { background-color: #ffffff; color: #161920;",
            ".dsh-status-card { background-color: #1b1e25; color: #f1f3f7; }",
            ".dsh-status-card entry {",
        ] {
            assert!(css.contains(needle), "missing {needle}: {css}");
        }
        assert!(!css.contains("1px solid"), "must stay borderless: {css}");
        for old in [
            "alpha(#ffffff, 0.88)",
            "alpha(#1c1c24, 0.82)",
            "alpha(#ffffff, 0.92)",
            "alpha(#1c1c24, 0.86)",
        ] {
            assert!(!css.contains(old), "old translucent surface remains: {old}");
        }
    }

    /// 常驻时不打开主窗口，就绝不创建 WebView：连接上了也不创建，但要把「已连接」记下来，
    /// 否则这个负向断言在连接状态完全被忽略时同样成立。
    #[test]
    fn a_hidden_window_never_creates_a_webview() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M5Test.Hidden")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            main.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(!main.window.is_visible(), "the window stays closed");
            assert!(
                main.state.borrow().connected(),
                "the bridge status was taken in"
            );
            assert!(
                !main.has_webview(),
                "connecting alone must not start WebKit"
            );
        });
    }

    /// 关闭只是隐藏：窗口还在，可以一再关闭；空闲计时器只为确实留着的页面而设。
    /// 不显示窗口也能走这条流程，直接发出 close-request 信号，看它是不是被拦下。
    #[test]
    fn closing_only_hides_the_window_and_arms_the_idle_timer() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M5Test.Close")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let mut config = Config::default();
            config.main_window.idle_destroy_secs = 600;
            let main = MainWindow::new(&app, &config, || {});

            let close_request = || main.window.emit_by_name::<bool>("close-request", &[]);
            assert!(
                close_request(),
                "closing is intercepted, so the window survives"
            );
            assert!(!main.window.is_visible());
            assert!(
                main.state.borrow().idle.is_none(),
                "nothing to destroy, so no idle timer"
            );
            assert!(close_request(), "the very same window closes again");

            // 用一个普通控件顶替 WebView：有页面才计时。
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            assert!(close_request());
            assert!(
                main.state.borrow().idle.is_some(),
                "a page is kept around, so it goes away once idle"
            );
            main.disarm_idle();
            assert!(
                main.state.borrow().idle.is_none(),
                "opening the window again cancels the timer"
            );
        });
    }

    /// 窗口用强引用记着它的焦点控件；焦点控件被撤下时，GTK 还要等下一帧画完才把焦点挪走。
    /// 空闲销毁发生在窗口关着的时候，没有下一帧：撤下前不先把焦点交还，页面就一直被窗口攥着。
    #[test]
    fn discarding_the_page_takes_the_window_focus_off_it() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M5Test.Focus")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            // 用一个能拿焦点的普通控件顶替 WebView。
            let page = gtk4::TextView::new();
            main.overlay.set_child(Some(&page));
            gtk4::prelude::RootExt::set_focus(&main.window, Some(&page));
            assert!(
                gtk4::prelude::RootExt::focus(&main.window).is_some(),
                "the page holds the window focus"
            );

            main.discard_webview();

            assert!(main.overlay.child().is_none());
            assert!(
                gtk4::prelude::RootExt::focus(&main.window).is_none(),
                "the focus goes back to the window"
            );
            assert_eq!(
                page.ref_count(),
                1,
                "nothing keeps the discarded page alive"
            );
        });
    }

    /// 重试期间一直停在「连接中」，文案报着第几次；只有最后一次重试失败才换成错误页。
    #[test]
    fn the_error_page_only_appears_after_the_last_retry() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M5Test.Retry")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            // 计数要共享：Cell 是按值复制的，闭包必须拿着同一份。
            let retries = Rc::new(std::cell::Cell::new(0));
            let clicked = Rc::clone(&retries);
            let main = MainWindow::new(&app, &Config::default(), move || {
                clicked.set(clicked.get() + 1)
            });
            let showing = |page: &str| main.stack.visible_child_name().as_deref() == Some(page);

            main.on_bridge_status(&BridgeSnapshot::Connected);
            for attempt in 0..=crate::retry::MAX_RETRIES {
                main.on_bridge_status(&BridgeSnapshot::Connecting { attempt });
                assert!(showing(PAGE_STATUS));
                assert_eq!(
                    main.status.heading.label(),
                    super::error_page::connecting_text(attempt),
                    "attempt {attempt}"
                );
                assert!(main.status.spinner.get_visible());
                assert!(!main.status.detail.get_visible(), "no error text yet");
                assert!(!main.status.retry.get_visible(), "no retry button yet");
            }

            main.on_bridge_status(&BridgeSnapshot::Failed(LocalizedMessage::new(
                "mw.connect.unreachable",
            )));
            assert!(showing(PAGE_STATUS));
            assert!(!main.status.spinner.get_visible());
            assert!(main.status.retry.get_visible());
            assert_eq!(
                main.status.heading.label(),
                i18n::t("mw.error.bridge_failed")
            );
            assert_eq!(
                main.status.detail.label(),
                i18n::t("mw.connect.unreachable")
            );
            assert!(!main.state.borrow().connected());
            main.status.retry.emit_clicked();
            assert_eq!(retries.get(), 1);
        });
    }

    /// 桥失败时页面已经露着：错误页顶上来，「立即重试」可用。点下去桥从头再来，这一回状态页
    /// 必须换回「连接中」：错误和按钮继续挂着的话，用户会以为重试没生效，一再再点。
    #[test]
    fn a_retry_clears_the_error_page_left_by_a_failed_bridge() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M5Test.RetryClear")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            let showing = |page: &str| main.stack.visible_child_name().as_deref() == Some(page);

            // 页面已经露面，桥这时失败：错误页顶到前面。
            main.on_bridge_status(&BridgeSnapshot::Connected);
            main.page_loaded();
            for _ in 0..4 {
                main.count_frame();
            }
            assert!(showing(PAGE_WEB));
            assert!(
                main.page_drawn(),
                "the page is on screen and has been drawn"
            );
            main.on_bridge_status(&BridgeSnapshot::Failed(LocalizedMessage::new(
                "mw.connect.unreachable",
            )));
            assert!(showing(PAGE_STATUS));
            assert!(main.status.retry.get_visible());

            // 「立即重试」：桥从头再来，先是「连接中」。页面曾经露过面也不能让状态页停在错误上。
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 0 });
            assert!(showing(PAGE_STATUS));
            assert!(
                !main.bar.widget.get_visible(),
                "the hint belongs over a shown page"
            );
            assert_eq!(
                main.status.heading.label(),
                super::error_page::connecting_text(0)
            );
            assert!(main.status.spinner.get_visible());
            assert!(
                !main.status.retry.get_visible(),
                "no retry button while connecting"
            );
            assert!(
                !main.status.detail.get_visible(),
                "no error text while connecting"
            );

            // 连上了：页面还在、也加载过，状态页画过一帧之后重新露面，顶部提示收起。
            main.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(showing(PAGE_STATUS));
            main.count_frame();
            assert!(showing(PAGE_WEB));
            assert!(!main.bar.widget.get_visible());
        });
    }

    /// 桥失败后用户关窗，页面被空闲销毁：状态页上的错误和「立即重试」要原样留着。桥正等着
    /// 这一下才会从头再来；换成「连接中」的话，重开窗口就只剩一个永远转的圈。
    #[test]
    fn the_idle_teardown_keeps_the_error_page_of_a_failed_bridge() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M5Test.Teardown")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            let page = gtk4::Label::new(Some("page"));
            let mount = || main.overlay.set_child(Some(&page));

            mount();
            main.on_bridge_status(&BridgeSnapshot::Failed(LocalizedMessage::new(
                "mw.connect.unreachable",
            )));
            main.discard_webview();
            assert!(!main.has_webview());
            assert_eq!(
                main.status.heading.label(),
                i18n::t("mw.error.bridge_failed")
            );
            assert_eq!(
                main.status.detail.label(),
                i18n::t("mw.connect.unreachable")
            );
            assert!(main.status.retry.get_visible());
            assert!(
                !main.state.borrow().connected(),
                "a reopened window must not mount a page while the bridge is down"
            );

            // 桥正在重连：第几次重试也留着。
            mount();
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 2 });
            main.discard_webview();
            assert_eq!(
                main.status.heading.label(),
                super::error_page::connecting_text(2)
            );
            assert!(!main.status.retry.get_visible());

            // 桥连着：页面没有了，重新打开是一次新的连接。
            mount();
            main.on_bridge_status(&BridgeSnapshot::Connected);
            main.discard_webview();
            assert_eq!(
                main.status.heading.label(),
                super::error_page::connecting_text(0)
            );
            assert!(!main.status.retry.get_visible());
        });
    }

    /// 窗口关着的时候帧时钟照样可能走完一轮，但 GDK 不渲染。那样的帧不能算作「画过」，
    /// 否则关着时加载完的页面会在重开时直接占着首帧。
    #[test]
    fn frames_finished_while_the_window_is_hidden_do_not_count() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M5Test.HiddenFrames")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            main.on_bridge_status(&BridgeSnapshot::Connected);
            main.page_loaded();
            assert!(!main.window.is_visible());

            main.frame_painted();
            main.frame_painted();

            assert_eq!(main.state.borrow().painted, 0, "nothing was drawn");
            assert!(
                main.stack.visible_child_name().as_deref() == Some(PAGE_STATUS),
                "the page stays behind the status page"
            );
        });
    }

    /// 窗口背景全透明：渲染树是空的那一帧 GTK 不提交 buffer，合成器永远不会映射这个窗口。
    /// 所以每一帧都必须有内容：页面要等状态页画过一帧之后才露面，关着的时候加载完成不算数，
    /// 重新打开窗口时还没画出来的页面也得先收回去。这里直接驱动帧计数；真实的帧时钟到
    /// [`MainWindow::frame_painted`] 这一段由真机测试 `live_main_window` 覆盖。
    #[test]
    fn a_page_only_takes_over_after_the_status_page_has_been_drawn() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M5Test.FirstFrame")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            // 用一个普通控件顶替 WebView：挂上了，但还没加载出任何东西。
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            let showing = |page: &str| main.stack.visible_child_name().as_deref() == Some(page);

            // 断线期间加载完也不能露面，否则会顶掉错误页。
            main.on_bridge_status(&BridgeSnapshot::Failed(LocalizedMessage::new(
                "mw.connect.unreachable",
            )));
            main.page_loaded();
            main.count_frame();
            assert!(showing(PAGE_STATUS));

            // 连上了、也加载完了，页面还是要等状态页画出一帧。
            main.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(showing(PAGE_STATUS));
            main.page_loaded();
            assert!(!showing(PAGE_WEB), "loading alone never shows the page");
            main.count_frame();
            assert!(showing(PAGE_WEB));
            assert!(!main.page_drawn(), "the page itself has not been drawn yet");

            // 页面刚露面、自己还没画出来就得重新呈现：第一帧仍然交给状态页。
            main.withdraw_undrawn_page();
            assert!(showing(PAGE_STATUS));
            main.count_frame();
            assert!(showing(PAGE_WEB));
            // 切过去的那一帧页面进程多半还没交出第一帧，不算；再下一帧也还不敢算。
            main.count_frame();
            assert!(
                !main.page_drawn(),
                "one frame after the switch is not enough to trust the page"
            );

            // 页面画出来之后，重新呈现时原样保留（秒开恢复）。
            main.count_frame();
            assert!(main.page_drawn());
            main.withdraw_undrawn_page();
            assert!(showing(PAGE_WEB));

            // 页面露面之后，重试期间只在顶部提示，不换页。
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 3 });
            assert!(showing(PAGE_WEB));
            assert!(main.bar.widget.get_visible());
            let retry = super::error_page::connecting_text(3);
            assert!(
                main.bar.widget.label().contains(retry.as_str()),
                "the retry count goes on the bar over the page"
            );

            // 撤掉页面之后回到状态页，顶部提示一起收起；它也是窗口下次打开时的首帧。
            main.discard_webview();
            assert!(main.overlay.child().is_none());
            assert!(showing(PAGE_STATUS));
            assert!(
                !main.bar.widget.get_visible(),
                "the retry hint goes with the page"
            );
            assert!(!main.state.borrow().loaded);
            assert!(!main.page_drawn());
            assert_eq!(
                main.status.heading.label(),
                super::error_page::connecting_text(3),
                "the bridge is still retrying: the count moves from the bar to the status page"
            );
        });
    }

    /// 插件换版后已打开的页面必须重挂：DSH 的客户端模块系统不向已加载的页面推送新的插件
    /// 代码，页面会一直停在旧版插件上。页面没挂上时不能白做——那种情况下次挂载本来就用新的副本。
    #[test]
    fn a_plugin_update_remounts_an_open_page_only() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M5Test.PluginReload")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});

            main.reload_after_plugin_update();
            assert!(!main.has_webview(), "nothing to remount when no page is up");

            // 用一个普通控件顶替 WebView：挂着页面的状态。
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            main.page_loaded();
            assert!(main.has_webview());
            // 窗口看不见时页面撤下、等下次显示再挂：不再白挂一个没人看的页面。
            main.reload_after_plugin_update();
            assert!(
                !main.has_webview(),
                "the stale page is dropped even while hidden"
            );
            assert!(
                main.stack.visible_child_name().as_deref() == Some(PAGE_STATUS),
                "the status page takes over after the page goes away"
            );
        });
    }

    /// 还没有页面的时候，待打开的会话先留着：页面加载完才有地方直达。
    #[test]
    fn a_requested_session_waits_until_there_is_a_page() {
        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M5Test.Session")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let main = MainWindow::new(&app, &Config::default(), || {});
            main.state.borrow_mut().pending_session = Some("session-1".to_owned());
            main.reveal_pending_session();
            assert_eq!(
                main.state.borrow().pending_session.as_deref(),
                Some("session-1"),
                "a page that is not there yet must not swallow the request"
            );
        });
    }

    /// 真机测试的收尾：销毁主窗口，等 WebKit 的进程跟着退出，不留给后面的测试。GTK 给每个顶层
    /// 窗口留着一个内部引用（`gtk_window_constructed` 把它记进全局的顶层窗口表），只有
    /// `gtk_window_destroy()` 才放手；光从 application 里移走、再丢掉自己这一份，窗口连同
    /// 里面的 WebView 永远不释放。
    fn destroy_window(main: Rc<MainWindow>) {
        main.window.destroy();
        drop(main);
        wait_until(
            Duration::from_secs(15),
            "WebKit's helper processes exit when the window is destroyed",
            || webkit_processes().is_empty(),
        );
    }

    /// 泵着主循环等到条件成立；超时就带着在等什么一起失败。
    fn wait_until(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < limit, "timed out waiting for {what}");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(20));
        }
        eprintln!("ok: {what} ({:?})", started.elapsed());
    }

    fn showing(main: &MainWindow, page: &str) -> bool {
        main.stack.visible_child_name().as_deref() == Some(page)
    }

    /// 测试自己的目录：新建的私有目录（0700），离开作用域时连同内容一起清掉，失败也不例外。
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("dsh-glance-{tag}-{}-{unique}", std::process::id()));
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .unwrap();
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 进程级的设置只在这一个测试里改；离开作用域时改回去。
    struct RestoreEnv(&'static str, Option<std::ffi::OsString>);

    impl RestoreEnv {
        fn set(name: &'static str, value: &std::path::Path) -> Self {
            let previous = std::env::var_os(name);
            std::env::set_var(name, value);
            Self(name, previous)
        }
    }

    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            match &self.1 {
                Some(value) => std::env::set_var(self.0, value),
                None => std::env::remove_var(self.0),
            }
        }
    }

    fn niri_json(query: &str) -> serde_json::Value {
        let output = std::process::Command::new("niri")
            .args(["msg", "--json", query])
            .output()
            .expect("this check needs niri");
        serde_json::from_slice(&output.stdout).expect("niri answers in JSON")
    }

    /// 合成器里这个应用的窗口。按 app_id 找，不按标题：用户可能正开着同名的正式窗口。
    fn compositor_window_json(app_id: &str) -> Option<serde_json::Value> {
        niri_json("windows")
            .as_array()?
            .iter()
            .find(|window| window["app_id"] == app_id)
            .cloned()
    }

    fn compositor_window(app_id: &str) -> Option<u64> {
        compositor_window_json(app_id).and_then(|window| window["id"].as_u64())
    }

    /// 把这个应用的窗口聚焦进视图，等合成器把它滚动到位。niri 只在用户刚有输入时才把新窗口
    /// 带到面前；窗口在视图外时合成器不发帧回调，GTK 画不出任何新内容，已加载的页面也就永远
    /// 不会露面。窗口刚 present 时合成器还没把它列出来，聚焦要等它出现；焦点被别的窗口拿走了
    /// 就再要一次。聚焦之后视图还有一小段滚动动画：不等它走完，截图里只能截到窗口的一条边。
    fn focus_in_compositor(app_id: &str) {
        wait_until(
            Duration::from_secs(15),
            "the compositor focuses the window",
            || {
                let focused = compositor_window_json(app_id)
                    .is_some_and(|window| window["is_focused"] == true);
                if !focused {
                    if let Some(id) = compositor_window(app_id) {
                        let _ = std::process::Command::new("niri")
                            .args(["msg", "action", "focus-window", "--id", &id.to_string()])
                            .status();
                    }
                }
                focused
            },
        );
        pump_for(Duration::from_millis(600));
    }

    /// 泵着主循环等一段时间；GTK 线程上不能直接睡，否则合成器截图只能截到旧画面。
    fn pump_for(duration: Duration) {
        let context = glib::MainContext::default();
        let started = Instant::now();
        while started.elapsed() < duration {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn frame_counter(main: &MainWindow) -> i64 {
        main.window
            .frame_clock()
            .map_or(-1, |clock| clock.frame_counter())
    }

    /// 等窗口真的又画出一帧。
    /// 等合成器真的又发来一帧：先请求重绘，再等帧时钟的计数前进。帧时钟只在有东西要画时才走，
    /// 只等不请求，静止的画面（没有动画的错误页）永远等不到帧。
    fn wait_for_frame(main: &MainWindow, what: &str) {
        let before = frame_counter(main);
        main.window.queue_draw();
        wait_until(Duration::from_secs(10), what, || {
            frame_counter(main) > before
        });
    }

    /// 页面此刻的状态，见 [`super::webview::PAGE_STATE`]。
    fn page_state(main: &MainWindow) -> serde_json::Value {
        main.evaluate(super::webview::PAGE_STATE)
            .ok()
            .and_then(|state| serde_json::from_str(&state).ok())
            .unwrap_or(serde_json::Value::Null)
    }

    /// DSH WebUI 已经导航到服务并启动完毕：地址是服务、启动标记没了、应用框架挂上了、
    /// 标题带上了 DSH 的名字。还没开始导航的空白页没有启动标记，登录失败的纯文本页没有
    /// DSH 的界面，都不算数。
    fn page_booted(main: &MainWindow) -> bool {
        let state = page_state(main);
        state["booting"].as_bool() == Some(false)
            && state["frame"].as_bool() == Some(true)
            && state["href"]
                .as_str()
                .is_some_and(|href| href.starts_with(main.base.as_str()))
            && state["title"]
                .as_str()
                .is_some_and(|title| title.ends_with("DeepSeek Harness"))
    }

    /// 按「桥已连接」打开窗口：show() 看到已连接、还没有页面，就走真实的挂载路径读隔离的配置目录。
    fn open_with_page(main: &MainWindow) {
        main.state.borrow_mut().bridge = BridgeSnapshot::Connected;
        main.show();
    }

    /// 打开窗口直到 DSH WebUI 启动完毕：连接桥先连上，页面控件赶在首帧之前就挂上了。
    fn open_until_booted(main: &MainWindow, app_id: &str, attempt: &str) {
        open_with_page(main);
        // 全透明窗口的首帧必须有内容：还没渲染过的页面不能占着可见页。
        assert!(
            showing(main, PAGE_STATUS),
            "a page that has not rendered yet must not take the first frame"
        );
        focus_in_compositor(app_id);
        wait_until(
            Duration::from_secs(60),
            &format!("the page finishes loading {attempt}"),
            || main.state.borrow().loaded,
        );
        // 状态页画过一帧之后，页面才露面。
        wait_until(
            Duration::from_secs(30),
            &format!("the page is shown {attempt}"),
            || showing(main, PAGE_WEB),
        );
        wait_until(
            Duration::from_secs(60),
            &format!("the DSH WebUI finishes booting {attempt}"),
            || page_booted(main),
        );
    }

    /// 一个进程的常驻内存（MiB），匿名页与文件页分开：前者是它自己分配的，后者是映射进来的
    /// 库与数据，内核缺页时会回收。只报总数的话，同一个状态两次读数能差出上百 MiB。
    fn resident_mib(pid: u32) -> (u64, u64) {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let read = |key: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|kib| kib.parse::<u64>().ok())
                .map_or(0, |kib| kib / 1024)
        };
        (read("RssAnon:"), read("RssFile:"))
    }

    /// 报告本进程与各个 WebKit 辅助进程的常驻内存：空闲销毁有没有把内存还回去。
    fn report_memory(when: &str) {
        let mib = |pid: u32| {
            let (anon, file) = resident_mib(pid);
            format!("{anon}+{file} MiB")
        };
        let helpers: Vec<String> = webkit_processes()
            .into_iter()
            .map(|(pid, comm)| format!("{comm} {}", mib(pid)))
            .collect();
        eprintln!(
            "memory {when}: main {} + {} WebKit helper(s): [{}] (anonymous + file-backed)",
            mib(std::process::id()),
            helpers.len(),
            helpers.join(", ")
        );
    }

    /// 此刻没人监听的一个回环端口：先绑住再放开。临时端口范围里只有 10080 在浏览器的封锁
    /// 名单上，碰上的概率可以忽略。
    fn unused_loopback_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// 真机截图落在这里：`target/` 不进 git，每次运行覆盖上一次的。
    fn shots_dir() -> std::path::PathBuf {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 在一个隔离的配置目录里登录一次：启动行与会话 cookie 放在它们该在的位置，主窗口走
    /// 真实的挂载路径时读到的也是它们，绝不会碰到用户自己的配置目录。顺带建一个会话，
    /// 连同它的 id 一起返回。
    fn isolated_login(
        launch: &str,
        scratch: &Scratch,
    ) -> (url::Url, String, crate::auth::SessionCookie) {
        use crate::dsh_client::{ConnectError, CredentialPaths};
        let config = scratch.path().join("dsh-glance");
        std::fs::create_dir_all(&config).unwrap();
        let paths = CredentialPaths {
            launch_url: config.join("launch-url"),
            session: config.join("session"),
        };
        std::fs::copy(launch, &paths.launch_url).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let for_login = paths.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let outcome = async {
                    let base = crate::auth::load_launch_url_from_path(&for_login.launch_url)
                        .unwrap()
                        .base_url()
                        .clone();
                    let client = crate::dsh_client::connect_from(&for_login, base.clone()).await?;
                    let session_id = client
                        .start_session("reply with the single word pong", &[])
                        .await?;
                    Ok::<_, ConnectError>((base, session_id))
                }
                .await
                .map_err(|error| error.to_string());
                let _ = tx.send(outcome);
            });
        });
        let (base, session_id) = rx.recv().unwrap().expect("the bridge logs in");
        let cookie = crate::auth::load_session_from_path(&paths.session).unwrap();
        (base, session_id, cookie)
    }

    /// 先把窗口带进视图、等页面与窗口都画过帧，再截整屏：验收要看的是用户实际看到的画面。
    /// 页面的 DOM 就绪不等于像素已经交给合成器：文字要等字体，内容要等页面进程渲染。所以让页面
    /// 自己等字体就绪、再走两帧（页面可见且在出帧时 requestAnimationFrame 才会回调），然后才等窗口的一帧。
    /// WebKit 不把脚本的 Promise 交给调用方，所以等待结果写进页面的全局变量，这边轮询它。
    fn screenshot(main: &MainWindow, app_id: &str, path: &std::path::Path) {
        focus_in_compositor(app_id);
        if main.has_webview() {
            let settle = "window.__dshSettled = false; \
                (async () => { await document.fonts.ready; \
                    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))); \
                    window.__dshSettled = true; })(); 0";
            main.evaluate(settle).expect("the settling script starts");
            wait_until(
                Duration::from_secs(10),
                "the page settles before the screenshot",
                || {
                    main.evaluate("window.__dshSettled === true")
                        .is_ok_and(|settled| settled == "true")
                },
            );
        }
        wait_for_frame(main, "the compositor delivers frames again");
        match std::process::Command::new("grim").arg(path).status() {
            Ok(status) if status.success() => eprintln!(
                "screenshot: {} ({:?}; {})",
                path.display(),
                main.status.heading.label(),
                main.describe()
            ),
            _ => eprintln!("no screenshot: grim is unavailable"),
        }
    }

    /// 真机验收（手动）：在真实的合成器上走主窗口的打开、恢复、直达、空闲销毁与重新打开。
    /// 需要合成器 niri 与可登录的 dsh web：
    /// `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<启动行文件> cargo test live_main_window -- --ignored --nocapture`
    ///
    /// 这里连接桥的状态是直接设置的，cookie 也是显式给的：它盯的是窗口这边「首帧 → 加载 → 露面」
    /// 的时序；从桥的状态一路到挂载页面的那条路由 `live_retry_then_error_page` 覆盖。
    #[test]
    #[ignore]
    fn live_main_window() {
        const APP_ID: &str = "org.dsh.Glance.M5Test.Live";
        // 真机测试没有 main()：日志要在这里接上，级别照旧看 RUST_LOG。
        crate::logging::init();

        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let launch = std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .into_string()
                .unwrap();
            // 主窗口这边一旦走了真实的挂载路径，读的也是这个隔离的配置目录，不是用户自己的。
            let scratch = Scratch::new("live");
            let _config_home = RestoreEnv::set("XDG_CONFIG_HOME", scratch.path());
            // 连接桥那边先登录一次，顺带建一个会话留给「直达」用。
            let (base, session_id, _cookie) = isolated_login(&launch, &scratch);

            let app = crate::test_ui::registered_application(APP_ID).expect("a D-Bus session bus");
            let mut config = Config::default();
            config.dsh.url = base.clone();
            config.main_window.idle_destroy_secs = 5;
            let main = MainWindow::new(&app, &config, || {});
            // 每两秒采样一次窗口与页面内部的状态：哪一步卡住了一眼就能看出来。
            let sampler = {
                let watched = Rc::downgrade(&main);
                glib::timeout_add_seconds_local(2, move || {
                    if let Some(main) = watched.upgrade() {
                        eprintln!("{} | page: {}", main.describe(), page_state(&main));
                    }
                    glib::ControlFlow::Continue
                })
            };

            // ① 页面还没加载完就关窗。窗口关着的时候加载完成的页面从没露过面：空闲到期之前
            //    重新打开，第一帧仍然必须由状态页承担，之后页面才出现。
            open_with_page(&main);
            main.close();
            wait_until(
                Duration::from_secs(60),
                "the page finishes loading behind a closed window",
                || main.state.borrow().loaded,
            );
            assert!(
                showing(&main, PAGE_STATUS),
                "a page that has never been drawn stays behind the status page"
            );
            main.show();
            focus_in_compositor(APP_ID);
            wait_until(
                Duration::from_secs(30),
                "the page is shown once the status page has been drawn",
                || showing(&main, PAGE_WEB),
            );
            wait_until(
                Duration::from_secs(60),
                "the DSH WebUI finishes booting",
                || page_booted(&main),
            );
            let first_page = main.overlay.child();
            assert!(first_page.is_some());

            // ② 页面露面之后关窗，空闲到期之前马上再开：同一个 WebView 原样恢复，不重新加载。
            main.close();
            wait_until(
                Duration::from_secs(10),
                "closing arms the idle timer",
                || main.state.borrow().idle.is_some(),
            );
            main.show();
            focus_in_compositor(APP_ID);
            assert_eq!(
                main.overlay.child(),
                first_page,
                "the kept WebView is reused, not rebuilt"
            );
            assert!(showing(&main, PAGE_WEB), "a drawn page comes back at once");
            assert!(main.page_drawn());
            wait_for_frame(&main, "the restored window keeps drawing");
            wait_until(
                Duration::from_secs(40),
                "the reopened page is still booted",
                || page_booted(&main),
            );
            // 这是一份控件引用，留着它 WebView 就不会真正被释放，后面的进程检查也就无从谈起。
            drop(first_page);

            main.open_session(&session_id);
            wait_until(
                Duration::from_secs(40),
                "the requested session opens",
                || page_state(&main)["current"].as_str() == Some(session_id.as_str()),
            );
            report_memory("with the WebUI open");

            // ③ 关窗满空闲时间：WebView 被撤下，WebKit 的进程退出，内存还回去。
            main.window.close();
            wait_until(
                Duration::from_secs(20),
                "the idle timeout destroys the WebView",
                || !main.has_webview(),
            );
            assert!(main.overlay.child().is_none());
            assert!(showing(&main, PAGE_STATUS));
            // 独占的进程池随 Shell 一起销毁：页面进程和网络进程都得退出，内存才真的还回去。
            // 页面在 ② 里拿过窗口焦点，这一步同时守着「撤下前先交还焦点」（见 discard_webview）。
            wait_until(
                Duration::from_secs(15),
                "WebKit's helper processes exit",
                || webkit_processes().is_empty(),
            );
            report_memory("after the idle teardown");

            // ④ 空闲销毁之后重新打开：又是一次「页面先挂上、首帧在后」。
            open_until_booted(&main, APP_ID, "after the teardown");

            // 窗口连同页面一起消失，WebKit 的进程不能留给后面的测试。
            sampler.remove();
            destroy_window(main);
        });
    }

    /// 真机验收（手动）：页面加载失败时换成「无法打开 DSH 页面」。失败之后 WebKit 报的那次
    /// 「加载完成」不能算数，等着的会话也不能被它吞掉。两种失败各走一遍：没人监听的端口
    /// （`load-failed`），以及浏览器封锁的端口（WebKit 不报失败，页面悄悄停在空白页）。
    /// 点「立即重试」、桥重连之后页面按真实的挂载路径重新加载，那个会话这才直达。
    /// `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<启动行文件> cargo test live_page_failure -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_page_failure() {
        const APP_ID: &str = "org.dsh.Glance.M5Test.LiveFailure";
        crate::logging::init();

        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let launch = std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .into_string()
                .unwrap();
            let scratch = Scratch::new("live-failure");
            let _config_home = RestoreEnv::set("XDG_CONFIG_HOME", scratch.path());
            let (base, session_id, cookie) = isolated_login(&launch, &scratch);
            assert!(
                webkit_processes().is_empty(),
                "an earlier test left WebKit processes behind"
            );

            let app = crate::test_ui::registered_application(APP_ID).expect("a D-Bus session bus");
            let mut config = Config::default();
            config.dsh.url = base;
            config.main_window.idle_destroy_secs = 5;
            let retries = Rc::new(std::cell::Cell::new(0));
            let clicked = Rc::clone(&retries);
            let main = MainWindow::new(&app, &config, move || clicked.set(clicked.get() + 1));

            // 桥已连接，页面却打不开。没人监听的端口：WebKit 报 load-failed。浏览器封锁的端口
            // （9 是 discard 服务）：WebKit 不报失败，页面悄悄停在空白页却照样报「加载完成」。
            let refused = format!("http://127.0.0.1:{}/", unused_loopback_port());
            let failures = [
                (refused.as_str(), "mw.error.load_failed"),
                ("http://127.0.0.1:9/", "mw.error.blank_page"),
            ];
            let shots = shots_dir();
            for (index, (target, key)) in failures.iter().enumerate() {
                if index == 0 {
                    main.open_session(&session_id);
                }
                main.state.borrow_mut().bridge = BridgeSnapshot::Connected;
                main.mount_webview_with(url::Url::parse(target).unwrap(), cookie.clone());
                focus_in_compositor(APP_ID);
                wait_until(
                    Duration::from_secs(20),
                    &format!("the page at {target} is taken down"),
                    || !main.has_webview(),
                );
                wait_until(
                    Duration::from_secs(15),
                    &format!("WebKit's helper processes exit after the failure at {target}"),
                    || webkit_processes().is_empty(),
                );
                assert!(showing(&main, PAGE_STATUS), "{target}");
                assert_eq!(
                    main.status.heading.label(),
                    i18n::t("mw.error.page_failed"),
                    "{target}"
                );
                let detail = main.status.detail.label();
                let expected = i18n::t(key);
                let prefix = expected
                    .split("{error}")
                    .next()
                    .unwrap_or(expected.as_str());
                assert!(
                    detail.starts_with(prefix),
                    "{target}: the user is told why, but got: {detail}"
                );
                assert!(
                    !main.state.borrow().loaded,
                    "{target}: a failed load is not a finished one"
                );
                assert_eq!(
                    main.state.borrow().pending_session.as_deref(),
                    Some(session_id.as_str()),
                    "{target}: a failed load must not swallow the session that is waiting for a page"
                );
                if index == 0 {
                    screenshot(&main, APP_ID, &shots.join("page-failed.png"));
                }
            }

            // 「立即重试」让桥从头再来：先是连接中，连上之后页面走真实的挂载路径重新加载。
            main.status.retry.emit_clicked();
            assert_eq!(retries.get(), 1);
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 0 });
            assert_eq!(
                main.status.heading.label(),
                super::error_page::connecting_text(0)
            );
            assert!(
                !main.status.retry.get_visible(),
                "no retry button while connecting"
            );
            main.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(
                main.has_webview(),
                "the bridge is up and the window open: the page comes back"
            );
            wait_until(
                Duration::from_secs(60),
                "the DSH WebUI finishes booting",
                || page_booted(&main),
            );
            wait_until(
                Duration::from_secs(40),
                "the session that waited through the failure opens",
                || page_state(&main)["current"].as_str() == Some(session_id.as_str()),
            );

            main.window.close();
            wait_until(
                Duration::from_secs(20),
                "the idle timeout destroys the WebView",
                || !main.has_webview(),
            );
            wait_until(
                Duration::from_secs(15),
                "WebKit's helper processes exit",
                || webkit_processes().is_empty(),
            );
            destroy_window(main);
        });
    }

    /// 真机验收（手动）：页面进程意外退出时换成「无法打开 DSH 页面」，点「立即重试」后页面重新加载。
    /// 页面进程被系统杀掉（例如内存吃紧）时 WebKit 不报加载失败，只报进程没了。
    /// `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<启动行文件> cargo test live_page_crash -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_page_crash() {
        const APP_ID: &str = "org.dsh.Glance.M5Test.LiveCrash";
        crate::logging::init();

        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let launch = std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .into_string()
                .unwrap();
            let scratch = Scratch::new("live-crash");
            let _config_home = RestoreEnv::set("XDG_CONFIG_HOME", scratch.path());
            let (base, _session_id, _cookie) = isolated_login(&launch, &scratch);
            assert!(
                webkit_processes().is_empty(),
                "an earlier test left WebKit processes behind"
            );

            let app = crate::test_ui::registered_application(APP_ID).expect("a D-Bus session bus");
            let mut config = Config::default();
            config.dsh.url = base;
            let main = MainWindow::new(&app, &config, || {});
            open_until_booted(&main, APP_ID, "before the crash");

            // 进程名在 /proc 里截到 15 个字符（WebKitWebProces）。
            let (page, _) = webkit_processes()
                .into_iter()
                .find(|(_, comm)| comm.starts_with("WebKitWebProces"))
                .expect("the page process");
            // SAFETY: page 是本测试进程树里 WebKit 页面进程的 pid，SIGKILL 只发给该进程。
            let killed = unsafe { libc::kill(page as libc::pid_t, libc::SIGKILL) };
            assert_eq!(killed, 0, "the page process is ours to kill");
            wait_until(
                Duration::from_secs(15),
                "the crashed page is taken down",
                || !main.has_webview(),
            );
            assert!(showing(&main, PAGE_STATUS));
            assert_eq!(main.status.heading.label(), i18n::t("mw.error.page_failed"));
            let detail = main.status.detail.label();
            assert!(
                detail.starts_with(i18n::t("mw.error.process_terminated").as_str()),
                "the user is told why, but got: {detail}"
            );
            screenshot(&main, APP_ID, &shots_dir().join("page-crashed.png"));

            // 「立即重试」让桥从头再来，连上之后页面走真实的挂载路径重新加载。
            main.status.retry.emit_clicked();
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 0 });
            main.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(
                main.has_webview(),
                "the bridge is up and the window open: the page comes back"
            );
            focus_in_compositor(APP_ID);
            wait_until(
                Duration::from_secs(60),
                "the DSH WebUI finishes booting after the crash",
                || page_booted(&main) && showing(&main, PAGE_WEB),
            );
            destroy_window(main);
        });
    }

    /// 真机验收（手动）：亮色主题下原生的状态卡片与 DSH 页面都跟着变亮。三处设置一起切：样式表的
    /// 媒体查询看系统偏好（`gtk-interface-color-scheme`），主题变体与 WebKit 报给页面的
    /// `prefers-color-scheme` 看另两处；离开时一并改回去。
    /// `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<启动行文件> cargo test live_light_theme -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_light_theme() {
        const APP_ID: &str = "org.dsh.Glance.M5Test.LiveLight";
        crate::logging::init();

        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(|| {
            let launch = std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE")
                .into_string()
                .unwrap();
            let scratch = Scratch::new("live-light");
            let _config_home = RestoreEnv::set("XDG_CONFIG_HOME", scratch.path());
            let (base, _session_id, cookie) = isolated_login(&launch, &scratch);
            assert!(
                webkit_processes().is_empty(),
                "an earlier test left WebKit processes behind"
            );
            let _theme = crate::test_ui::RestoreTheme::light();

            let app = crate::test_ui::registered_application(APP_ID).expect("a D-Bus session bus");
            let mut config = Config::default();
            config.dsh.url = base;
            let main = MainWindow::new(&app, &config, || {});
            let shots = shots_dir();

            // 原生的状态卡片：浏览器封锁的端口让页面起不来，留下错误页。先打开窗口、后挂这个
            // 注定失败的页面；打开窗口时桥还没连上，所以它不会自己去挂真正的页面。
            main.show();
            main.state.borrow_mut().bridge = BridgeSnapshot::Connected;
            main.mount_webview_with(url::Url::parse("http://127.0.0.1:9/").unwrap(), cookie);
            focus_in_compositor(APP_ID);
            wait_until(
                Duration::from_secs(20),
                "the blocked port becomes the error page",
                || !main.has_webview(),
            );
            assert_eq!(main.status.heading.label(), i18n::t("mw.error.page_failed"));
            wait_until(
                Duration::from_secs(15),
                "WebKit's helper processes exit after the failure",
                || webkit_processes().is_empty(),
            );
            screenshot(&main, APP_ID, &shots.join("light-status.png"));

            // DSH 页面：亮色主题下不带暗色标记。
            main.status.retry.emit_clicked();
            main.on_bridge_status(&BridgeSnapshot::Connecting { attempt: 0 });
            main.on_bridge_status(&BridgeSnapshot::Connected);
            focus_in_compositor(APP_ID);
            wait_until(
                Duration::from_secs(60),
                "the DSH WebUI finishes booting in the light theme",
                || page_booted(&main) && showing(&main, PAGE_WEB),
            );
            let dark = main
                .evaluate(r#"document.body.hasAttribute("data-ds-dark-theme")"#)
                .expect("the page answers");
            assert_eq!(dark, "false", "the page follows the light theme");
            screenshot(&main, APP_ID, &shots.join("light-theme.png"));
            destroy_window(main);
        });
    }

    /// 真机验收（手动）：dsh web 不在时，5 次重试期间窗口只显示「连接中」；之后才换成错误页；
    /// dsh web 回来后点「立即重试」，页面恢复。退避是真的，要走满 75 秒。
    /// `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<启动行文件> cargo test live_retry_then_error_page -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_retry_then_error_page() {
        use crate::dsh_client::{BridgeCommand, BridgeEvent};
        const APP_ID: &str = "org.dsh.Glance.M5Test.LiveRetry";
        crate::logging::init();

        // 连接桥和主窗口都从配置目录读凭据，这个测试得有自己的配置目录；必须在起线程之前设好。
        let scratch = Scratch::new("live-retry");
        let _config_home = RestoreEnv::set("XDG_CONFIG_HOME", scratch.path());
        let credentials = scratch.path().join("dsh-glance");
        std::fs::create_dir(&credentials).unwrap();
        let launch = std::env::var_os("DSH_GLANCE_TEST_LAUNCH_URL_FILE")
            .expect("set DSH_GLANCE_TEST_LAUNCH_URL_FILE")
            .into_string()
            .unwrap();
        let real = crate::auth::load_launch_url_from_path(&launch)
            .unwrap()
            .base_url()
            .clone();

        // 先借一个端口再放掉：此刻它无人监听，相当于 dsh web 停了。
        let gone = {
            let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = probe.local_addr().unwrap().port();
            drop(probe);
            url::Url::parse(&format!("http://127.0.0.1:{port}")).unwrap()
        };
        // 启动行里的地址优先于配置：把它也指到那个端口，桥接才会去连一个没人听的地方。
        let authority = |base: &url::Url| {
            let host = base.host_str().unwrap();
            match base.port() {
                Some(port) => format!("{}://{host}:{port}", base.scheme()),
                None => format!("{}://{host}", base.scheme()),
            }
        };
        let line = std::fs::read_to_string(&launch)
            .unwrap()
            .replace(&authority(&real), &authority(&gone));
        assert!(
            line.contains(&authority(&gone)),
            "the launch line names the DSH address"
        );
        crate::auth::save_launch_url_to_path(credentials.join("launch-url"), &line).unwrap();
        // 收到恢复信号后，把那个端口上的连接原样转给真实的 dsh web，相当于它回来了。
        let (restore, restored) = std::sync::mpsc::channel::<()>();
        let (ready, is_ready) = std::sync::mpsc::channel::<()>();
        let relay_address = format!("127.0.0.1:{}", gone.port().unwrap());
        let upstream = format!(
            "{}:{}",
            real.host_str().unwrap(),
            real.port_or_known_default().unwrap()
        );
        std::thread::spawn(move || {
            if restored.recv().is_err() {
                return;
            }
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let listener = tokio::net::TcpListener::bind(&relay_address).await.unwrap();
                    let _ = ready.send(());
                    loop {
                        let Ok((mut from, _)) = listener.accept().await else {
                            continue;
                        };
                        let upstream = upstream.clone();
                        tokio::spawn(async move {
                            if let Ok(mut to) = tokio::net::TcpStream::connect(&upstream).await {
                                let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
                            }
                        });
                    }
                });
        });

        let (events, receiver) = async_channel::unbounded::<BridgeEvent>();
        let (commands, command_receiver) = async_channel::unbounded::<BridgeCommand>();
        let bridge_base = gone.clone();
        let started = Instant::now();
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(crate::dsh_client::run_bridge(
                    bridge_base,
                    events,
                    command_receiver,
                ));
        });
        // 截图留给人看，所以不放进测试结束就清掉的目录。
        let shots = shots_dir();

        // 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) = crate::test_ui::registered_application(APP_ID) else {
                eprintln!("skipped: no display server or D-Bus session bus");
                return;
            };
            let mut config = Config::default();
            config.dsh.url = gone;
            let main = MainWindow::new(&app, &config, move || {
                let _ = commands.send_blocking(BridgeCommand::Retry);
            });

            // 连接桥的状态交给主窗口，同时连时间戳一起记下：断言要看它到过哪些状态。
            let timeline = Rc::new(std::cell::RefCell::new(Vec::new()));
            let recorded = Rc::clone(&timeline);
            let watched = Rc::downgrade(&main);
            glib::MainContext::default().spawn_local(async move {
                while let Ok(event) = receiver.recv().await {
                    let BridgeEvent::Status(status) = event else {
                        continue;
                    };
                    let status = BridgeSnapshot::from(&status);
                    recorded
                        .borrow_mut()
                        .push((started.elapsed(), status.clone()));
                    if let Some(main) = watched.upgrade() {
                        main.on_bridge_status(&status);
                    }
                }
            });
            // 连接桥是否已经报告过满足 `predicate` 的状态。
            fn announced(
                timeline: &std::cell::RefCell<Vec<(Duration, BridgeSnapshot)>>,
                predicate: impl Fn(&BridgeSnapshot) -> bool,
            ) -> bool {
                timeline
                    .borrow()
                    .iter()
                    .any(|(_, status)| predicate(status))
            }

            main.show();
            focus_in_compositor(APP_ID);
            // 重试期间每一次「连接中」都停在状态页：没有错误页，也没有「立即重试」。
            for attempt in 0..=crate::retry::MAX_RETRIES {
                wait_until(
                    Duration::from_secs(40),
                    &format!("retry {attempt} is announced"),
                    || {
                        announced(
                            &timeline,
                            |status| matches!(status, BridgeSnapshot::Connecting { attempt: seen } if *seen == attempt),
                        )
                    },
                );
                let heading = main.status.heading.label();
                assert!(showing(&main, PAGE_STATUS));
                assert!(main.status.spinner.get_visible());
                assert!(
                    !main.status.retry.get_visible(),
                    "no error page before the last retry fails"
                );
                // 连接被立刻拒绝时，下一段等待已经开始，文案只会比刚宣布的这一次更靠后。
                let connecting = i18n::t("mw.connect.connecting");
                assert!(
                    heading.starts_with(connecting.trim_end_matches('…')),
                    "{heading}"
                );
                if attempt == crate::retry::MAX_RETRIES {
                    let last_retry = super::error_page::connecting_text(crate::retry::MAX_RETRIES);
                    let count = last_retry
                        .rsplit_once(" · ")
                        .map_or(last_retry.as_str(), |(_, right)| right);
                    assert!(heading.ends_with(count), "{heading}");
                }
                if attempt == 3 {
                    screenshot(&main, APP_ID, &shots.join("retrying.png"));
                }
            }
            wait_until(
                Duration::from_secs(40),
                "the bridge gives up after the last retry",
                || {
                    announced(&timeline, |status| {
                        matches!(status, BridgeSnapshot::Failed(_))
                    })
                },
            );
            {
                let timeline = timeline.borrow();
                let connecting =
                    |status: &BridgeSnapshot| matches!(status, BridgeSnapshot::Connecting { .. });
                assert_eq!(
                    timeline
                        .iter()
                        .filter(|(_, status)| connecting(status))
                        .count(),
                    1 + crate::retry::MAX_RETRIES
                );
                let (gave_up, _) = timeline.last().unwrap();
                assert!(*gave_up >= crate::retry::RETRY_DELAYS.iter().sum::<Duration>());
            }
            assert_eq!(
                main.status.heading.label(),
                i18n::t("mw.error.bridge_failed")
            );
            assert!(!main.status.spinner.get_visible());
            assert!(main.status.retry.get_visible());
            screenshot(&main, APP_ID, &shots.join("error-page.png"));

            // dsh web 回来了，点「立即重试」。
            restore.send(()).unwrap();
            is_ready
                .recv_timeout(Duration::from_secs(10))
                .expect("the relay listens on the configured port again");
            main.status.retry.emit_clicked();
            wait_until(Duration::from_secs(60), "the bridge logs in again", || {
                announced(&timeline, |status| {
                    matches!(status, BridgeSnapshot::Connected)
                })
            });
            wait_until(
                Duration::from_secs(60),
                "the recovered page finishes loading",
                || main.state.borrow().loaded,
            );
            focus_in_compositor(APP_ID);
            wait_until(
                Duration::from_secs(30),
                "the recovered page is shown",
                || showing(&main, PAGE_WEB),
            );
            wait_until(
                Duration::from_secs(60),
                "the DSH WebUI finishes booting",
                || page_booted(&main),
            );
            screenshot(&main, APP_ID, &shots.join("recovered.png"));
            eprintln!("screenshots: {}", shots.display());
            destroy_window(main);
        });
    }
}

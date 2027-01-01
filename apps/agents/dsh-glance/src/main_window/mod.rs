//! 延迟加载的主窗口：首次打开且连上 dsh web 之后才创建 WebView；关闭只是隐藏，
//! 空闲超时后才销毁 WebView 释放 WebKit 进程的内存。

mod error_page;
mod onboarding;
mod webview;

pub use crate::window_types::{BridgeSnapshot, PageError};

use crate::blur::{self, Blur};
use crate::config::{Config, MainWindowConfig};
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
use std::cell::{OnceCell, RefCell};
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
    /// 当前文档已加载；后继导航提交新文档时重置，直达会话要等它。
    loaded: bool,
    /// WebView 可用后要打开的会话。
    pending_session: Option<String>,
    /// 窗口可见期间画过的帧数，每画完一帧加一。窗口关着时帧时钟照样可能走完一轮，
    /// 但 GDK 不渲染，那样的帧不算。
    painted: u64,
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
    // 正常直连时不构造引导控件，也不在主线程探测插件目录。
    onboard: RefCell<Option<Rc<OnboardingPage>>>,
    connect_page: OnceCell<Rc<ConnectionPage>>,
    dsh_home: std::path::PathBuf,
    on_retry: Rc<dyn Fn()>,
    appearance: RefCell<MainWindowConfig>,
    base: RefCell<Url>,
    state: RefCell<State>,
    weak: Weak<Self>,
    /// 配置启用时的模糊登记；与窗口同寿命，提前 drop 会撤掉窗口上的登记。
    blur: RefCell<Option<Blur>>,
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
                onboard: RefCell::new(None),
                connect_page: OnceCell::new(),
                dsh_home: config.dsh.home.clone(),
                on_retry,
                appearance: RefCell::new(appearance),
                base: RefCell::new(config.dsh.url.clone()),
                state: RefCell::new(State::default()),
                weak: Weak::<MainWindow>::clone(this),
                blur: RefCell::new(blur),
            }
        })
    }

    /// 配置热重载：透明 CSS 开启时窗口保持完全不透明（背景透明度由页面透明样式表承担），
    /// 并把新的透明度热更新到已挂载 WebView；关闭透明 CSS 时透明度直接落在窗口上。
    pub fn apply_config(&self, config: &MainWindowConfig) {
        let previous = self.appearance.replace(config.clone());
        if (previous.idle_destroy_enabled != config.idle_destroy_enabled
            || previous.idle_destroy_secs != config.idle_destroy_secs)
            && !self.window.is_visible()
        {
            self.arm_idle();
        }
        if previous.blur != config.blur {
            // 同一个 Wayland surface 只允许有一个登记；关掉时归还旧句柄。
            self.blur
                .replace(config.blur.then(|| blur::attach(self.window.upcast_ref())));
            self.window.queue_draw();
        }
        if blur::css_native()
            && (previous.blur != config.blur
                || (config.blur && previous.blur_radius != config.blur_radius))
        {
            install_style(config);
        }
        if previous.opacity == config.opacity
            && previous.inject_transparent_css == config.inject_transparent_css
        {
            return;
        }
        self.window.set_opacity(if config.inject_transparent_css {
            1.0
        } else {
            config.opacity
        });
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
        let hidden = !self.window.is_visible();
        if hidden {
            self.disarm_idle();
            self.withdraw_undrawn_page();
        }
        self.window.present();
        if hidden {
            self.set_webview_paused(false);
        }
        if let Some(onboard) = self.onboard.borrow().as_ref() {
            onboard.on_shown();
            self.show_page(PAGE_ONBOARD);
            log::debug!("main window: shown, {}", self.describe());
            return;
        }
        if self.stack.visible_child_name().as_deref() == Some(PAGE_CONNECT) {
            if matches!(self.state.borrow().bridge, BridgeSnapshot::Connected) {
                self.enter_connected_web();
            } else {
                self.show_connect_page();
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
        let weak = self.weak.clone();
        let page = OnboardingPage::new(
            self.dsh_home.clone(),
            Rc::clone(&self.on_retry),
            Rc::new(move || {
                if let Some(main) = weak.upgrade() {
                    main.finish_onboarding();
                }
            }),
        );
        self.stack.add_named(&page.widget, Some(PAGE_ONBOARD));
        self.onboard.replace(Some(page));
        self.show_page(PAGE_ONBOARD);
    }

    fn show_connect_page(&self) {
        let page = self.connect_page.get_or_init(|| {
            let page = ConnectionPage::new(self.dsh_home.clone(), Rc::clone(&self.on_retry));
            self.stack.add_named(&page.widget, Some(PAGE_CONNECT));
            page
        });
        let bridge = self.state.borrow().bridge.clone();
        page.on_shown(&bridge);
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
            self.reveal_pending_session();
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
        let onboard = self.onboard.take();
        let mut state = crate::onboarding::load_state();
        state.onboarding_completed = true;
        if let Err(error) = crate::onboarding::save_state(&state) {
            log::warn!("cannot save onboarding state: {error}");
        }
        let bridge = self.state.borrow().bridge.clone();
        match bridge {
            BridgeSnapshot::Connected => {
                self.enter_connected_web();
            }
            _ => self.show_connect_page(),
        }
        if let Some(page) = onboard {
            self.stack.remove(&page.widget);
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
        let frame = {
            let mut state = self.state.borrow_mut();
            state.painted += 1;
            // 已切到 Web 页后只计帧，不再逐帧查询 GTK 控件或分配页名。
            if state.page_frame.is_some() || !state.loaded || !state.connected() {
                return;
            }
            state.painted
        };
        self.reveal_if_due(frame);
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
    fn reveal_if_due(&self, frame: u64) {
        if self.stack.visible_child_name().as_deref() == Some(PAGE_STATUS) && self.has_webview() {
            self.state.borrow_mut().page_frame = Some(frame);
            self.stack.set_visible_child_name(PAGE_WEB);
            self.focus_webview();
            log::debug!("page: shown after frame {frame}");
        }
    }

    /// 调用方已激活主窗口；页面还没就绪时保留最后一次直达请求。
    pub fn open_session(&self, session_id: &str) {
        self.state.borrow_mut().pending_session = Some(session_id.to_owned());
        self.reveal_pending_session();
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
    /// 停在旧版插件上，新的配色映射与外观快照都不会生效。这里重挂一次 WebView，让它
    /// 按新插件重新加载。页面没挂上时什么都不做，下次挂载自然会用新的副本。
    pub fn on_plugin_refresh(&self, result: crate::onboarding::PluginRefresh) {
        use crate::onboarding::PluginRefresh;
        if matches!(result, PluginRefresh::Failed(_)) {
            log::warn!("DSH settings plugin refresh failed: {result:?}");
        }
        if result != PluginRefresh::Updated || !self.has_webview() {
            return;
        }
        log::info!("DSH settings plugin changed; reloading the page to pick it up");
        self.discard_webview();
        if self.window.is_visible() && self.state.borrow().connected() {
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

    /// 以探测成功的实际地址为准。重试期间保留原页，只有确认换站才撤下它。
    pub fn set_connected_base(&self, base: Url) {
        if *self.base.borrow() != base {
            self.base.replace(base);
            if self.has_webview() {
                self.discard_webview();
            }
        }
    }

    /// 连接桥事件只送给当前需要展示状态的页面。
    pub fn on_bridge_status(&self, status: &BridgeSnapshot) {
        self.state.borrow_mut().bridge = status.clone();
        if let Some(onboard) = self.onboard.borrow().as_ref() {
            onboard.on_bridge_status(status);
            return;
        }
        let current = self.stack.visible_child_name();
        let in_setup = current.as_deref() == Some(PAGE_CONNECT);
        if in_setup {
            if let Some(page) = self.connect_page.get() {
                page.on_bridge_status(status);
            }
        }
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
                if in_setup {
                    self.enter_connected_web();
                } else {
                    let (mounted, loaded) = {
                        let state = self.state.borrow();
                        (self.overlay.child().is_some(), state.loaded)
                    };
                    if loaded {
                        self.reveal_pending_session();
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
                if !in_setup {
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
            Shortcut::Hide => self.close(),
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
        let base = self.base.borrow().clone();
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
                let (Some(main), Some(shell)) = (this.upgrade(), current.upgrade()) else {
                    return;
                };
                if !main.is_current(&shell) {
                    return;
                }
                if event == webkit6::LoadEvent::Committed {
                    main.state.borrow_mut().loaded = false;
                }
                if matches!(event, webkit6::LoadEvent::Finished) {
                    // 加载失败之后 WebKit 照样发 Finished，那一次不算加载完成。
                    if shell.take_failed_load() {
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
            shell.view.connect_load_failed(move |_, stage, _, error| {
                let Some(shell) = current.upgrade() else {
                    return true;
                };
                shell.mark_failed();
                let message =
                    LocalizedMessage::new("mw.error.load_failed").text("error", error.message());
                if navigation_interrupted(error) {
                    log::debug!("WebKit navigation interrupted at {stage:?}: {error:?}");
                    // 下载或取消一般保留旧文档；首载没有旧页时，等下一轮确认是否已有后继导航。
                    when_page_is_current(&this, &current, move |main| {
                        if !main.state.borrow().loaded && !shell.view.is_loading() {
                            main.page_failed(message);
                        }
                    });
                    return true;
                }
                log::error!("cannot load the DSH WebUI at {stage:?}: {error:?}");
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
                    if let Some(uri) = view.uri() {
                        let _ = writeln!(details, "origin: {}", webview::redact_uri_for_log(&uri));
                    }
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
                    match crate::logging::write_crash_report("web process terminated", &details) {
                        Some(path) => {
                            log::error!("crash report written: {}", path.display());
                        }
                        None => {
                            log::error!("cannot write crash report: state directory unavailable");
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
        log::debug!(
            "webview: mounted, loading {}",
            webview::redact_uri_for_log(base.as_str())
        );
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

    fn is_current(&self, shell: &Rc<webview::Shell>) -> bool {
        self.state
            .borrow()
            .shell
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, shell))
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
        let (shell, session_id) = {
            let mut state = self.state.borrow_mut();
            if !state.loaded || !state.connected() {
                return;
            }
            let Some(shell) = state.shell.clone() else {
                return;
            };
            let Some(session_id) = state.pending_session.take() else {
                return;
            };
            (shell, session_id)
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
                // 当前源由 Break 回收，撤页时不要再手动移除它。
                main.state.borrow_mut().idle = None;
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
            self.state.borrow_mut().page_frame = None;
        }
        // 切页会发出通知，回调里可能要读状态：借用先在这里还掉。
        self.stack.set_visible_child_name(page);
    }
}

/// 与 WebKitGTK 默认错误页的排除项一致，不能按翻译文案或单独的错误码判断。
fn navigation_interrupted(error: &glib::Error) -> bool {
    error.matches(webkit6::NetworkError::Cancelled)
        || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange)
        || error.matches(webkit6::MediaError::Load)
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
        if main.is_current(&shell) {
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
    use gtk4::gdk;
    use gtk4::prelude::*;
    use std::rc::Rc;

    fn control() -> gdk::ModifierType {
        gdk::ModifierType::CONTROL_MASK
    }

    #[test]
    fn navigation_interruptions_match_the_webkit_error_domain_and_code() {
        use webkit6::{MediaError, NetworkError, PolicyError};
        for error in [
            glib::Error::new(NetworkError::Cancelled, ""),
            glib::Error::new(PolicyError::FrameLoadInterruptedByPolicyChange, ""),
            glib::Error::new(MediaError::Load, ""),
        ] {
            assert!(super::navigation_interrupted(&error));
        }
        for error in [
            glib::Error::new(NetworkError::Transport, ""),
            glib::Error::new(PolicyError::CannotUseRestrictedPort, ""),
            glib::Error::new(NetworkError::__Unknown(204), ""),
        ] {
            assert!(!super::navigation_interrupted(&error));
        }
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

    /// 快照只传达展示状态，成功地址由窗口单独接收。
    #[test]
    fn a_snapshot_carries_the_failure_reason_and_the_retry_count() {
        use crate::dsh_client::{BridgeStatus, ConnectError};
        let connecting = BridgeStatus::Connecting { attempt: 3 };
        assert_eq!(
            BridgeSnapshot::from(&connecting),
            BridgeSnapshot::Connecting { attempt: 3 }
        );
        assert_eq!(
            BridgeSnapshot::from(&BridgeStatus::Connected(Config::default().dsh.url)),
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
            returning.on_bridge_status(&BridgeSnapshot::Connected);
            assert!(returning.stack.child_by_name(PAGE_ONBOARD).is_none());
            assert!(returning.stack.child_by_name(PAGE_CONNECT).is_none());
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
            let timer = || {
                main.state
                    .borrow()
                    .idle
                    .as_ref()
                    .map(glib::SourceId::as_raw)
            };
            let initial = timer();
            config.main_window.opacity = 0.7;
            config.main_window.blur = false;
            main.apply_config(&config.main_window);
            assert_eq!(timer(), initial, "外观修改不能延长空闲倒计时");
            config.main_window.idle_destroy_secs = 1;
            main.apply_config(&config.main_window);
            assert_ne!(timer(), initial);
            config.main_window.idle_destroy_enabled = false;
            main.apply_config(&config.main_window);
            assert_eq!(timer(), None);
            config.main_window.idle_destroy_enabled = true;
            main.apply_config(&config.main_window);
            assert!(timer().is_some());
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

            use crate::onboarding::PluginRefresh;
            main.on_plugin_refresh(PluginRefresh::Updated);
            assert!(!main.has_webview(), "nothing to remount when no page is up");

            // 用一个普通控件顶替 WebView：挂着页面的状态。
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            main.page_loaded();
            assert!(main.has_webview());
            // 窗口看不见时页面撤下、等下次显示再挂：不再白挂一个没人看的页面。
            for unchanged in [
                PluginRefresh::NotInstalled,
                PluginRefresh::UpToDate,
                PluginRefresh::Unavailable,
                PluginRefresh::Incompatible {
                    runtime: "0.3".into(),
                    requirement: ">=0.4".into(),
                },
                PluginRefresh::Failed(None),
            ] {
                main.on_plugin_refresh(unchanged);
                assert!(main.has_webview());
            }
            main.on_plugin_refresh(PluginRefresh::Updated);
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
            main.open_session("session-1");
            main.overlay
                .set_child(Some(&gtk4::Label::new(Some("page"))));
            main.set_connected_base(Config::default().dsh.url);
            assert!(main.has_webview(), "连接原地址不撤页");
            main.set_connected_base(crate::auth::parse_base_url("http://localhost:3081/").unwrap());
            assert!(!main.has_webview(), "换站不能保留旧页");
            assert_eq!(
                main.state.borrow().pending_session.as_deref(),
                Some("session-1"),
                "a page that is not there yet must not swallow the request"
            );
        });
    }

    fn showing(main: &MainWindow, page: &str) -> bool {
        main.stack.visible_child_name().as_deref() == Some(page)
    }
}

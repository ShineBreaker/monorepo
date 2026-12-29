//! 按需 GTK4 设置中心：4 页平铺导航（连接 / 桌宠与交互 / 额度提醒 / 通用）。
//!
//! 严格遵循 `docs/DESIGN.md`：
//! - 去掉单条目侧边栏分组头与装饰性大图标瓷砖；
//! - 窗口关闭直接 `destroy()`，让 `bot-glance-ui` 5 秒后自动退出并把全部 GTK/字体内存还给系统；
//! - 所有表单输入保留宽敞宽度，语言切换即时刷新界面无需重启。

pub mod backends_page;
pub mod companion_page;
pub mod general_page;
pub mod quota_page;

use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::i18n;
use bot_glance_shared::config::{self, Config};
use bot_glance_shared::ipc::{UiRequestKind, UiStateSnapshot};
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, EventControllerKey, Image, Label, Orientation, PolicyType,
    ScrolledWindow, Stack, StackTransitionType, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../assets/ui-app.png");
pub(crate) const ALMA_ICON_PNG: &[u8] = include_bytes!("../../../../assets/ui-alma.png");
pub(crate) const DSH_ICON_PNG: &[u8] = include_bytes!("../../../../assets/ui-dsh.png");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsPage {
    Backends,
    Companion,
    Quota,
    General,
}

impl SettingsPage {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "companion" | "pet" | "assistant" | "lines" => Self::Companion,
            "quota" => Self::Quota,
            "general" => Self::General,
            _ => Self::Backends,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Backends => "backends",
            Self::Companion => "companion",
            Self::Quota => "quota",
            Self::General => "general",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Backends => i18n::t("wt.settings.nav_connection"),
            Self::Companion => i18n::t("wt.settings.nav_companion"),
            Self::Quota => i18n::t("wt.settings.nav_quota_short"),
            Self::General => i18n::t("wt.settings.nav_general_short"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Backends => Icon::Plug,
            Self::Companion => Icon::Companion,
            Self::Quota => Icon::Gauge,
            Self::General => Icon::Sliders,
        }
    }

    const ALL: [Self; 4] = [Self::Backends, Self::Companion, Self::Quota, Self::General];
}

pub(crate) fn png_image(bytes: &'static [u8], px: i32) -> Image {
    let img = match gdk::Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        Ok(tex) => Image::from_paintable(Some(&tex)),
        Err(_) => Image::new(),
    };
    img.set_pixel_size(px);
    img
}

/// 原子读盘、修改、写盘并通知守护进程热重载配置。
pub(crate) fn save_config_update(
    client: &UiClient,
    mutate: impl FnOnce(&mut Config),
) -> Result<Config, String> {
    let path = config::config_path().map_err(|e| e.to_string())?;
    let mut cfg = if path.is_file() {
        Config::load_existing_from_path_with_env(&path, |k| std::env::var(k).ok())
            .unwrap_or_else(|_| Config::default())
    } else {
        Config::load().unwrap_or_else(|_| Config::default())
    };
    mutate(&mut cfg);
    cfg.save_full(&path).map_err(|e| e.to_string())?;
    client.fire(UiRequestKind::ReloadConfig);
    Ok(cfg)
}

pub(crate) fn load_current_config() -> Config {
    let Ok(path) = config::config_path() else {
        return Config::default();
    };
    if path.is_file() {
        Config::load_existing_from_path_with_env(&path, |k| std::env::var(k).ok())
            .unwrap_or_else(|_| Config::default())
    } else {
        Config::load().unwrap_or_else(|_| Config::default())
    }
}

pub(crate) fn section_card(title: &str, subtitle: Option<&str>) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("bg-card");
    if !title.is_empty() {
        let head = GtkBox::new(Orientation::Vertical, 2);
        let h = Label::new(Some(title));
        h.add_css_class("bg-heading");
        h.set_halign(Align::Start);
        head.append(&h);
        if let Some(sub) = subtitle {
            let s = Label::new(Some(sub));
            s.add_css_class("bg-secondary");
            s.set_halign(Align::Start);
            s.set_wrap(true);
            s.set_xalign(0.0);
            head.append(&s);
        }
        card.append(&head);
    }
    card
}

pub(crate) fn setting_row(
    title: &str,
    subtitle: Option<&str>,
    control: &impl IsA<gtk4::Widget>,
) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 16);
    row.add_css_class("bg-row");
    row.set_valign(Align::Center);
    let left = GtkBox::new(Orientation::Vertical, 2);
    left.set_hexpand(true);
    left.set_valign(Align::Center);
    let t = Label::new(Some(title));
    t.add_css_class("bg-body");
    t.set_halign(Align::Start);
    left.append(&t);
    if let Some(sub) = subtitle {
        let s = Label::new(Some(sub));
        s.add_css_class("bg-secondary");
        s.set_halign(Align::Start);
        s.set_wrap(true);
        s.set_xalign(0.0);
        left.append(&s);
    }
    row.append(&left);
    control.set_valign(Align::Center);
    row.append(control);
    row
}

pub(crate) fn page_header(title: &str, subtitle: &str) -> GtkBox {
    let head = GtkBox::new(Orientation::Vertical, 4);
    head.set_margin_bottom(8);
    let t = Label::new(Some(title));
    t.add_css_class("bg-title");
    t.set_halign(Align::Start);
    head.append(&t);
    if !subtitle.trim().is_empty() {
        let s = Label::new(Some(subtitle));
        s.add_css_class("bg-secondary");
        s.set_halign(Align::Start);
        s.set_wrap(true);
        s.set_xalign(0.0);
        head.append(&s);
    }
    head
}

pub(crate) fn wrap_scroll(content: &GtkBox) -> ScrolledWindow {
    content.add_css_class("bg-settings-content");
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .build();
    scroll.set_child(Some(content));
    scroll
}

pub(crate) type StateRefreshFn = Rc<dyn Fn(&UiStateSnapshot)>;

pub struct SettingsHost {
    app: gtk4::Application,
    client: UiClient,
    window: RefCell<Option<Window>>,
    current_page: Cell<SettingsPage>,
    backends_refresh: RefCell<Option<StateRefreshFn>>,
    quota_refresh: RefCell<Option<StateRefreshFn>>,
    on_activity_changed: Rc<dyn Fn()>,
}

impl SettingsHost {
    pub fn new(
        app: &gtk4::Application,
        client: UiClient,
        on_activity_changed: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            app: app.clone(),
            client,
            window: RefCell::new(None),
            current_page: Cell::new(SettingsPage::Backends),
            backends_refresh: RefCell::new(None),
            quota_refresh: RefCell::new(None),
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.window.borrow().is_some()
    }

    pub fn close(&self) {
        self.backends_refresh.borrow_mut().take();
        self.quota_refresh.borrow_mut().take();
        if let Some(win) = self.window.borrow_mut().take() {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    pub fn on_state_updated(&self, state: &UiStateSnapshot) {
        if let Some(f) = self.backends_refresh.borrow().as_ref() {
            f(state);
        }
        if let Some(f) = self.quota_refresh.borrow().as_ref() {
            f(state);
        }
    }

    pub fn open(self: &Rc<Self>, page: SettingsPage) {
        self.current_page.set(page);
        // 打开前主动拉取一次守护进程实时状态（后端与额度读数）
        self.client.fire(UiRequestKind::GetState);
        if self.window.borrow().is_some() {
            // 已打开时重建内容或切换到目标页并前置
            self.rebuild_window(page);
            return;
        }
        self.rebuild_window(page);
    }

    /// 切换界面语言后无重启即时重建当前设置窗口。
    pub fn rebuild_for_language(self: &Rc<Self>) {
        if self.window.borrow().is_some() {
            let page = self.current_page.get();
            self.rebuild_window(page);
        }
    }

    fn rebuild_window(self: &Rc<Self>, initial_page: SettingsPage) {
        if let Some(old) = self.window.borrow_mut().take() {
            old.destroy();
        }
        self.backends_refresh.borrow_mut().take();
        self.quota_refresh.borrow_mut().take();

        let window = Window::builder()
            .application(&self.app)
            .title(i18n::t("wt.settings.window_title"))
            .default_width(820)
            .default_height(580)
            .build();
        window.set_size_request(680, 500);
        window.add_css_class("bg-settings-window");

        let root = GtkBox::new(Orientation::Horizontal, 0);

        // 左侧精简平铺侧栏（4 项直达，零单条分组头，固定宽度不随窗口拉宽膨胀）
        let sidebar = GtkBox::new(Orientation::Vertical, 4);
        sidebar.add_css_class("bg-settings-sidebar");
        sidebar.set_hexpand(false);
        sidebar.set_width_request(196);

        let brand = GtkBox::new(Orientation::Horizontal, 10);
        brand.set_margin_bottom(14);
        brand.set_margin_start(4);
        brand.append(&png_image(APP_ICON_PNG, 26));
        let brand_txt = GtkBox::new(Orientation::Vertical, 1);
        let brand_name = Label::new(Some(&i18n::t("wt.settings.nav_brand")));
        brand_name.add_css_class("bg-settings-brand-title");
        brand_name.set_halign(Align::Start);
        let ver = Label::new(Some(&i18n::t_args(
            "wt.settings.brand_version",
            &[("version", env!("CARGO_PKG_VERSION"))],
        )));
        ver.add_css_class("bg-settings-brand-ver");
        ver.set_halign(Align::Start);
        brand_txt.append(&brand_name);
        brand_txt.append(&ver);
        brand.append(&brand_txt);
        sidebar.append(&brand);

        let stack = Stack::new();
        stack.set_transition_type(StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        let (backends_widget, backends_cb) = backends_page::build(&self.client, &window);
        *self.backends_refresh.borrow_mut() = Some(backends_cb);
        let companion_widget = companion_page::build(&self.client, &window);
        let (quota_widget, quota_cb) = quota_page::build(&self.client);
        *self.quota_refresh.borrow_mut() = Some(quota_cb);
        let weak_lang = Rc::downgrade(self);
        let general_widget = general_page::build(
            &self.client,
            Rc::new(move || {
                if let Some(h) = weak_lang.upgrade() {
                    h.rebuild_for_language();
                }
            }),
        );

        stack.add_named(&backends_widget, Some(SettingsPage::Backends.name()));
        stack.add_named(&companion_widget, Some(SettingsPage::Companion.name()));
        stack.add_named(&quota_widget, Some(SettingsPage::Quota.name()));
        stack.add_named(&general_widget, Some(SettingsPage::General.name()));

        let nav_buttons: Rc<RefCell<Vec<(SettingsPage, Button)>>> =
            Rc::new(RefCell::new(Vec::new()));
        for page in SettingsPage::ALL {
            let btn = Button::new();
            btn.add_css_class("bg-nav-item");
            let row = GtkBox::new(Orientation::Horizontal, 8);
            row.append(&icons::widget(page.icon(), 15));
            let lbl = Label::new(Some(&page.label()));
            lbl.set_halign(Align::Start);
            row.append(&lbl);
            btn.set_child(Some(&row));
            if page == initial_page {
                btn.add_css_class("is-active");
            }

            let st = stack.clone();
            let all_btns = Rc::clone(&nav_buttons);
            let weak_self = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                st.set_visible_child_name(page.name());
                if let Some(h) = weak_self.upgrade() {
                    h.current_page.set(page);
                }
                for (p, b) in all_btns.borrow().iter() {
                    if *p == page {
                        b.add_css_class("is-active");
                    } else {
                        b.remove_css_class("is-active");
                    }
                }
            });
            nav_buttons.borrow_mut().push((page, btn.clone()));
            sidebar.append(&btn);
        }

        stack.set_visible_child_name(initial_page.name());
        root.append(&sidebar);
        root.append(&stack);
        window.set_child(Some(&root));

        let key = EventControllerKey::new();
        let weak_esc = Rc::downgrade(self);
        key.connect_key_pressed(move |_, keyval, _, mods| {
            let is_ctrl_w = mods.contains(gdk::ModifierType::CONTROL_MASK)
                && (keyval == gdk::Key::w || keyval == gdk::Key::W);
            if keyval == gdk::Key::Escape || is_ctrl_w {
                if let Some(h) = weak_esc.upgrade() {
                    h.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(h) = weak_close.upgrade() {
                h.backends_refresh.borrow_mut().take();
                h.quota_refresh.borrow_mut().take();
                h.window.borrow_mut().take();
                (h.on_activity_changed)();
            }
            glib::Propagation::Proceed
        });

        window.present();
        *self.window.borrow_mut() = Some(window);
        (self.on_activity_changed)();
    }
}

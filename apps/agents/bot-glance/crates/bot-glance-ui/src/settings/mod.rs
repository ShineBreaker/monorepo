//! 按需 GTK4 设置中心：5 页平铺导航（连接 / 外观 / 交互与台词 / 额度提醒 / 关于）+ 内嵌子视图。
//!
//! 严格遵循 `docs/DESIGN.md`：
//! - 5 页直达、零单条目分组头与装饰性大图标瓷砖；
//! - Petdex 社区与立绘编辑器以内嵌子视图在同窗切换，支持 `Esc` 逐层返回与未保存草稿拦截；
//! - 窗口关闭直接 `destroy()`，所有窗口和在途操作结束后，前端空闲 5 秒自动退出；
//! - 语言切换即时刷新界面无需重启。

pub mod appearance_page;
pub mod backends_page;
pub mod codex_gallery;
pub mod general_page;
pub mod interaction_page;
pub mod portrait_editor;
pub mod quota_page;
pub mod widgets;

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

const MAIN_CONTENT_NAME: &str = "pages";
const SUBVIEW_CONTENT_NAME: &str = "subview";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsPage {
    Backends,
    Appearance,
    Interaction,
    Quota,
    General,
}

impl SettingsPage {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "appearance" | "companion" | "pet" => Self::Appearance,
            "interaction" | "assistant" | "lines" => Self::Interaction,
            "quota" => Self::Quota,
            "general" => Self::General,
            _ => Self::Backends,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Backends => "backends",
            Self::Appearance => "appearance",
            Self::Interaction => "interaction",
            Self::Quota => "quota",
            Self::General => "general",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Backends => i18n::t("wt.settings.nav_connection"),
            Self::Appearance => i18n::t("wt.settings.nav_pet"),
            Self::Interaction => i18n::t("wt.settings.nav_interaction"),
            Self::Quota => i18n::t("wt.settings.nav_quota_short"),
            Self::General => i18n::t("wt.settings.nav_about"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Backends => Icon::Plug,
            Self::Appearance => Icon::Companion,
            Self::Interaction => Icon::Quote,
            Self::Quota => Icon::Gauge,
            Self::General => Icon::Info,
        }
    }

    const ALL: [Self; 5] = [
        Self::Backends,
        Self::Appearance,
        Self::Interaction,
        Self::Quota,
        Self::General,
    ];
}

pub(crate) fn png_image(bytes: &'static [u8], px: i32) -> Image {
    let img = match gdk::Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        Ok(tex) => Image::from_paintable(Some(&tex)),
        Err(_) => Image::new(),
    };
    img.set_pixel_size(px);
    img
}

// 编辑的是磁盘文档，不把 DSH_URL、DSH_HOME 或展开后的用户目录写回配置。
fn read_config(path: &std::path::Path) -> Result<Config, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Ok(meta) if meta.is_file() => Config::load_existing_from_path_with_env(path, |_| None)
            .map_err(|_| i18n::t("wt.settings.config_read_failed")),
        _ => Err(i18n::t("wt.settings.config_read_failed")),
    }
}

fn change_config(
    path: &std::path::Path,
    mutate: impl FnOnce(&mut Config),
) -> Result<Config, String> {
    let mut cfg = read_config(path)?;
    mutate(&mut cfg);
    cfg.save_full(path)
        .map_err(|_| i18n::t("wt.settings.config_write_failed"))?;
    Ok(cfg)
}

#[derive(Clone)]
pub(super) struct SettingsEditor {
    ipc: UiClient,
    host: std::rc::Weak<SettingsHost>,
    saved: Rc<RefCell<Config>>,
}

impl SettingsEditor {
    fn config(&self) -> Config {
        self.saved.borrow().clone()
    }
}

fn save_config_update(
    editor: &SettingsEditor,
    mutate: impl FnOnce(&mut Config),
) -> Result<Config, String> {
    let result = config::config_path()
        .map_err(|_| i18n::t("wt.settings.config_read_failed"))
        .and_then(|path| change_config(&path, mutate));
    let host = editor.host.clone();
    match result {
        Ok(cfg) => {
            editor.saved.replace(cfg.clone());
            // 已经落盘，重载失败不能再把文件写回旧值。
            editor
                .ipc
                .request(UiRequestKind::ReloadConfig, move |reply| {
                    if let Some(h) = host.upgrade() {
                        h.show_error((!reply.ok).then(|| i18n::t("wt.settings.reload_failed")));
                    }
                });
            Ok(cfg)
        }
        Err(message) => {
            // 等当前 GTK 信号结束，再统一还原开关、下拉框及数值输入，避免回填触发二次写入。
            let error = message.clone();
            glib::idle_add_local_once(move || {
                if let Some(h) = host.upgrade().filter(|h| h.is_open()) {
                    h.rebuild_window(h.current_page.get());
                    h.show_error(Some(error));
                }
            });
            Err(message)
        }
    }
}

pub(crate) fn section_card(title: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("bg-card");
    if !title.is_empty() {
        let h = Label::new(Some(title));
        h.add_css_class("bg-heading");
        h.set_halign(Align::Start);
        card.append(&h);
    }
    card
}

pub(crate) fn setting_row(title: &str, control: &impl IsA<gtk4::Widget>) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 16);
    row.add_css_class("bg-row");
    row.set_valign(Align::Center);
    let t = Label::new(Some(title));
    t.add_css_class("bg-body");
    t.set_hexpand(true);
    t.set_halign(Align::Start);
    row.append(&t);
    control.set_valign(Align::Center);
    row.append(control);
    row
}

pub(crate) fn page_header(title: &str) -> GtkBox {
    let head = GtkBox::new(Orientation::Vertical, 0);
    head.set_margin_bottom(4);
    let t = Label::new(Some(title));
    t.add_css_class("bg-title");
    t.set_halign(Align::Start);
    head.append(&t);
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
    content_stack: RefCell<Option<Stack>>,
    stack: RefCell<Option<Stack>>,
    subview_dirty: RefCell<Option<Rc<Cell<bool>>>>,
    subview_save: RefCell<Option<Rc<dyn Fn()>>>,
    aux_windows: RefCell<Vec<glib::WeakRef<Window>>>,
    current_page: Cell<SettingsPage>,
    saved: Rc<RefCell<Config>>,
    banner: Label,
    download: appearance_page::DownloadState,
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
        let banner = Label::new(None);
        banner.add_css_class("bg-banner-err");
        banner.set_wrap(true);
        banner.set_visible(false);
        let host = Rc::new(Self {
            saved: Rc::new(RefCell::new(Config::default())),
            banner,
            download: appearance_page::DownloadState::default(),
            app: app.clone(),
            client,
            window: RefCell::new(None),
            content_stack: RefCell::new(None),
            stack: RefCell::new(None),
            subview_dirty: RefCell::new(None),
            subview_save: RefCell::new(None),
            aux_windows: RefCell::new(Vec::new()),
            current_page: Cell::new(SettingsPage::Backends),
            backends_refresh: RefCell::new(None),
            quota_refresh: RefCell::new(None),
            on_activity_changed,
        });
        let weak = Rc::downgrade(&host);
        host.client.on_state_updated(move |state| {
            if let Some(host) = weak.upgrade() {
                host.on_state_updated(state);
            }
        });
        host
    }

    fn show_error(&self, error: Option<String>) {
        self.banner.set_label(error.as_deref().unwrap_or_default());
        self.banner.set_visible(error.is_some());
    }

    pub fn downloading(&self) -> bool {
        self.download.running.get()
    }

    pub fn is_open(&self) -> bool {
        self.window.borrow().is_some()
            || self
                .aux_windows
                .borrow()
                .iter()
                .any(|window| window.upgrade().is_some_and(|window| window.is_visible()))
    }

    pub fn track_aux_window(self: &Rc<Self>, window: &Window) {
        self.aux_windows.borrow_mut().push(window.downgrade());
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(host) = weak.upgrade() {
                    (host.on_activity_changed)();
                }
            });
            glib::Propagation::Proceed
        });
        (self.on_activity_changed)();
    }

    pub(crate) fn has_subview(&self) -> bool {
        self.content_stack
            .borrow()
            .as_ref()
            .and_then(|s| s.visible_child_name())
            .is_some_and(|name| name == SUBVIEW_CONTENT_NAME)
    }

    /// 在右侧内容区打开内嵌子视图（如 Petdex 社区、立绘编辑器）。
    pub(crate) fn open_subview(
        self: &Rc<Self>,
        widget: &impl IsA<gtk4::Widget>,
        dirty: Option<Rc<Cell<bool>>>,
        on_save: Option<Rc<dyn Fn()>>,
    ) {
        let Some(content_stack) = self.content_stack.borrow().clone() else {
            return;
        };
        if let Some(old) = content_stack.child_by_name(SUBVIEW_CONTENT_NAME) {
            content_stack.remove(&old);
        }
        content_stack.add_named(widget, Some(SUBVIEW_CONTENT_NAME));
        *self.subview_dirty.borrow_mut() = dirty;
        *self.subview_save.borrow_mut() = on_save;
        content_stack.set_visible_child_name(SUBVIEW_CONTENT_NAME);
    }

    /// 退出当前内嵌子视图并回到主页面栈。
    pub(crate) fn pop_subview(&self) {
        *self.subview_dirty.borrow_mut() = None;
        *self.subview_save.borrow_mut() = None;
        if let Some(content_stack) = self.content_stack.borrow().clone() {
            content_stack.set_visible_child_name(MAIN_CONTENT_NAME);
            if let Some(old) = content_stack.child_by_name(SUBVIEW_CONTENT_NAME) {
                content_stack.remove(&old);
            }
        }
    }

    /// 若当前子视图存在未保存草稿，先弹窗确认；确认放弃或无草稿时执行 `on_proceed`。
    pub(crate) fn guard_leave(self: &Rc<Self>, on_proceed: impl Fn() + 'static) {
        let dirty = self.subview_dirty.borrow().clone();
        let is_dirty = self.has_subview() && dirty.as_ref().is_some_and(|flag| flag.get());
        if !is_dirty {
            on_proceed();
            return;
        }
        let Some(win) = self.window.borrow().clone() else {
            on_proceed();
            return;
        };
        let dialog = gtk4::AlertDialog::builder()
            .message(i18n::t("wt.portrait.unsaved"))
            .buttons([
                i18n::t("wt.portrait.keep_editing"),
                i18n::t("wt.portrait.discard"),
            ])
            .cancel_button(0)
            .default_button(0)
            .build();
        let host = Rc::clone(self);
        dialog.choose(Some(&win), None::<&gio::Cancellable>, move |result| {
            if matches!(result, Ok(1)) {
                if let Some(flag) = dirty.as_ref() {
                    flag.set(false);
                }
                host.pop_subview();
                on_proceed();
            }
        });
    }

    pub fn close(&self) {
        self.backends_refresh.borrow_mut().take();
        self.quota_refresh.borrow_mut().take();
        self.stack.borrow_mut().take();
        self.content_stack.borrow_mut().take();
        self.subview_dirty.borrow_mut().take();
        self.subview_save.borrow_mut().take();
        // destroy 和活跃状态回调都会同步重入，先释放借用。
        let window = self.window.take();
        if let Some(win) = window {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    pub fn on_state_updated(&self, state: &UiStateSnapshot) {
        if let Some(f) = self.backends_refresh.borrow().clone() {
            f(state);
        }
        if let Some(f) = self.quota_refresh.borrow().clone() {
            f(state);
        }
    }

    pub fn open(self: &Rc<Self>, page: SettingsPage) {
        self.current_page.set(page);
        // 进程在空闲宽限期内可能被重用，不能沿用旧语言或直接解析 auto。
        crate::refresh_locale();
        // 打开前主动拉取一次守护进程实时状态（后端与额度读数）
        self.client.fire(UiRequestKind::GetState);
        self.show_error(None);
        self.rebuild_window(page);
    }

    pub fn rebuild_current(self: &Rc<Self>, page: SettingsPage) {
        self.current_page.set(page);
        self.rebuild_window(page);
    }

    /// 安装、导入或保存宠物后原地重建「外观」页，刷新宠物画廊与当前选择。
    pub fn refresh_companion(self: &Rc<Self>) {
        let host = Rc::clone(self);
        glib::idle_add_local_once(move || host.refresh_appearance_now());
    }

    fn refresh_appearance_now(self: &Rc<Self>) {
        let Some(stack) = self.stack.borrow().clone() else {
            return;
        };
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        if let Some(config) = config::config_path()
            .ok()
            .and_then(|path| read_config(&path).ok())
        {
            self.saved.replace(config);
        }
        let editor = SettingsEditor {
            ipc: self.client.clone(),
            host: Rc::downgrade(self),
            saved: self.saved.clone(),
        };
        let weak = Rc::downgrade(self);
        let on_language_changed: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(h) = weak.upgrade() {
                if h.is_open() {
                    h.rebuild_window(h.current_page.get());
                }
            }
        });
        let page = appearance_page::build(&editor, &window, on_language_changed);
        if let Some(old) = stack.child_by_name(SettingsPage::Appearance.name()) {
            stack.remove(&old);
        }
        stack.add_named(&page, Some(SettingsPage::Appearance.name()));
        if self.current_page.get() == SettingsPage::Appearance {
            stack.set_visible_child_name(SettingsPage::Appearance.name());
        }
    }

    fn rebuild_window(self: &Rc<Self>, initial_page: SettingsPage) {
        if let Some(old) = self.window.take() {
            old.destroy();
        }
        self.backends_refresh.borrow_mut().take();
        self.quota_refresh.borrow_mut().take();
        self.subview_dirty.borrow_mut().take();

        match config::config_path()
            .ok()
            .and_then(|path| read_config(&path).ok())
        {
            Some(config) => {
                self.saved.replace(config);
            }
            None => self.show_error(Some(i18n::t("wt.settings.config_read_failed"))),
        }
        let editor = SettingsEditor {
            ipc: self.client.clone(),
            host: Rc::downgrade(self),
            saved: self.saved.clone(),
        };
        let window = Window::builder()
            .application(&self.app)
            .title(i18n::t("wt.settings.window_title"))
            .default_width(880)
            .default_height(640)
            .build();
        window.set_size_request(740, 540);
        window.add_css_class("bg-settings-window");

        let root = GtkBox::new(Orientation::Horizontal, 0);

        // 左侧精简平铺侧栏（5 项直达，零单条分组头，固定宽度不随窗口拉宽膨胀）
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
        self.stack.replace(Some(stack.clone()));
        stack.set_transition_type(StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        let weak_lang = Rc::downgrade(self);
        let on_language_changed: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(h) = weak_lang.upgrade() {
                if h.is_open() {
                    h.rebuild_window(h.current_page.get());
                }
            }
        });
        let (backends_widget, backends_cb) = backends_page::build(&editor, &window);
        *self.backends_refresh.borrow_mut() = Some(backends_cb);
        let appearance_widget =
            appearance_page::build(&editor, &window, Rc::clone(&on_language_changed));
        let interaction_widget = interaction_page::build(&editor, &window);
        let (quota_widget, quota_cb) = quota_page::build(&editor);
        *self.quota_refresh.borrow_mut() = Some(quota_cb);
        let general_widget = general_page::build(&editor);

        stack.add_named(&backends_widget, Some(SettingsPage::Backends.name()));
        stack.add_named(&appearance_widget, Some(SettingsPage::Appearance.name()));
        stack.add_named(&interaction_widget, Some(SettingsPage::Interaction.name()));
        stack.add_named(&quota_widget, Some(SettingsPage::Quota.name()));
        stack.add_named(&general_widget, Some(SettingsPage::General.name()));

        let content_stack = Stack::new();
        content_stack.set_transition_type(StackTransitionType::Crossfade);
        content_stack.set_transition_duration(140);
        content_stack.set_hexpand(true);
        content_stack.set_vexpand(true);
        content_stack.add_named(&stack, Some(MAIN_CONTENT_NAME));
        content_stack.set_visible_child_name(MAIN_CONTENT_NAME);
        self.content_stack.replace(Some(content_stack.clone()));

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
                let Some(host) = weak_self.upgrade() else {
                    return;
                };
                let st = st.clone();
                let all_btns = Rc::clone(&all_btns);
                let host_nav = Rc::clone(&host);
                host.guard_leave(move || {
                    host_nav.pop_subview();
                    st.set_visible_child_name(page.name());
                    host_nav.current_page.set(page);
                    for (p, b) in all_btns.borrow().iter() {
                        if *p == page {
                            b.add_css_class("is-active");
                        } else {
                            b.remove_css_class("is-active");
                        }
                    }
                });
            });
            nav_buttons.borrow_mut().push((page, btn.clone()));
            sidebar.append(&btn);
        }

        stack.set_visible_child_name(initial_page.name());
        root.append(&sidebar);
        let content = GtkBox::new(Orientation::Vertical, 0);
        content.set_hexpand(true);
        content.set_vexpand(true);
        if self.banner.parent().is_some() {
            self.banner.unparent();
        }
        content.append(&self.banner);
        content.append(&content_stack);
        root.append(&content);
        window.set_child(Some(&root));

        let key = EventControllerKey::new();
        let weak_esc = Rc::downgrade(self);
        key.connect_key_pressed(move |_, keyval, _, mods| {
            let is_ctrl_w = mods.contains(gdk::ModifierType::CONTROL_MASK)
                && (keyval == gdk::Key::w || keyval == gdk::Key::W);
            if keyval == gdk::Key::Escape {
                if let Some(h) = weak_esc.upgrade() {
                    if h.has_subview() {
                        let h_pop = Rc::clone(&h);
                        h.guard_leave(move || h_pop.pop_subview());
                    } else {
                        h.close();
                    }
                }
                return glib::Propagation::Stop;
            }
            if is_ctrl_w {
                if let Some(h) = weak_esc.upgrade() {
                    let h_close = Rc::clone(&h);
                    h.guard_leave(move || h_close.close());
                }
                return glib::Propagation::Stop;
            }
            let is_ctrl_s = mods.contains(gdk::ModifierType::CONTROL_MASK)
                && (keyval == gdk::Key::s || keyval == gdk::Key::S);
            if is_ctrl_s {
                if let Some(h) = weak_esc.upgrade() {
                    if h.has_subview() {
                        if let Some(save) = h.subview_save.borrow().clone() {
                            save();
                            return glib::Propagation::Stop;
                        }
                    }
                }
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(h) = weak_close.upgrade() {
                let is_dirty = h.has_subview()
                    && h.subview_dirty
                        .borrow()
                        .as_ref()
                        .is_some_and(|flag| flag.get());
                if is_dirty {
                    let h_close = Rc::clone(&h);
                    h.guard_leave(move || h_close.close());
                    return glib::Propagation::Stop;
                }
                h.backends_refresh.borrow_mut().take();
                h.quota_refresh.borrow_mut().take();
                h.window.borrow_mut().take();
                h.stack.borrow_mut().take();
                h.content_stack.borrow_mut().take();
                h.subview_dirty.borrow_mut().take();
                (h.on_activity_changed)();
            }
            glib::Propagation::Proceed
        });

        self.window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();
    }
}

#[cfg(test)]
mod gtk_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_page_maps_legacy_and_new_names() {
        assert_eq!(SettingsPage::from_name("backends"), SettingsPage::Backends);
        assert_eq!(
            SettingsPage::from_name("appearance"),
            SettingsPage::Appearance
        );
        assert_eq!(
            SettingsPage::from_name("companion"),
            SettingsPage::Appearance
        );
        assert_eq!(SettingsPage::from_name("pet"), SettingsPage::Appearance);
        assert_eq!(
            SettingsPage::from_name("interaction"),
            SettingsPage::Interaction
        );
        assert_eq!(
            SettingsPage::from_name("assistant"),
            SettingsPage::Interaction
        );
        assert_eq!(SettingsPage::from_name("lines"), SettingsPage::Interaction);
        assert_eq!(SettingsPage::from_name("quota"), SettingsPage::Quota);
        assert_eq!(SettingsPage::from_name("general"), SettingsPage::General);
    }

    #[test]
    fn edits_preserve_invalid_documents_and_unrelated_settings() {
        let dir = std::env::temp_dir().join(format!("bot-glance-edit-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        for original in [
            "[ui",
            "[widget]\nlong_press_ms = 0\n",
            "[ui]\nlanguage = 'bad'\n",
        ] {
            std::fs::write(&path, original).unwrap();
            assert!(change_config(&path, |c| c.pet.enabled = false).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        }
        std::fs::remove_file(&path).unwrap();
        change_config(&path, |c| c.widget.size = 82).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert!(change_config(&path, |c| c.widget.size = 0).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        change_config(&path, |c| c.ui.language = "auto".into()).unwrap();
        let saved = Config::load_existing_from_path_with_env(&path, |_| None).unwrap();
        assert_eq!(saved.widget.size, 82);
        assert_eq!(saved.ui.language, "auto");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

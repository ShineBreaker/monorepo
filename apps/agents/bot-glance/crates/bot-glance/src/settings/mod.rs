//! 原生 GTK4 设置中心：单一窗口、左侧固定四项导航与四页内容。
//!
//! 所有页面复用 `style.rs` 的明暗双模 `SurfaceTokens` 令牌（不新造主题系统、不硬编码色值、
//! 不使用毛玻璃文字容器）。设置中心完全不依赖 WebKit6，关闭 `dsh-webview` feature 也可编译。

pub mod assistant_page;
pub mod backends_page;
pub mod general_page;
mod model;
pub mod pet_page;

pub use model::SettingsPage;

use crate::i18n;
use crate::icons::{self, Icon};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../assets/bot-glance.png");

thread_local! {
    static SETTINGS_WINDOW: RefCell<Option<Rc<SettingsWindow>>> = const { RefCell::new(None) };
}

/// 打开（或聚焦）原生设置中心并切到指定页。
pub fn open_settings(page: SettingsPage) {
    let existing = SETTINGS_WINDOW.with(|slot| slot.borrow().clone());
    if let Some(window) = existing {
        window.show_page(page);
        return;
    }
    let Some(application) = crate::gtk_application() else {
        log::warn!("settings center requested before the GTK application is ready");
        return;
    };
    let window = SettingsWindow::new(&application);
    SETTINGS_WINDOW.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&window)));
    window.show_page(page);
}

struct SettingsWindow {
    window: gtk4::Window,
    stack: gtk4::Stack,
    nav_buttons: Vec<(SettingsPage, gtk4::Button)>,
    backends: Rc<backends_page::BackendsPage>,
    pet: Rc<pet_page::PetPage>,
    assistant: Rc<assistant_page::AssistantPage>,
    general: Rc<general_page::GeneralPage>,
}

impl SettingsWindow {
    fn new(application: &gtk4::Application) -> Rc<Self> {
        crate::style::install_shared();
        let window = gtk4::Window::new();
        window.set_title(Some(&i18n::t("wt.settings.window_title")));
        window.set_default_size(880, 640);
        window.set_size_request(760, 520);
        window.add_css_class("dsh-settings-window");
        window.set_hide_on_close(true);

        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        let nav = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        nav.add_css_class("dsh-settings-nav");
        // 显式关闭侧栏横向扩展，阻断内部 label 的 hexpand 向上传播，避免侧栏随窗口等比拉宽。
        nav.set_hexpand(false);
        nav.set_halign(gtk4::Align::Start);
        nav.set_valign(gtk4::Align::Fill);
        nav.set_size_request(196, -1);

        let brand_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        brand_row.add_css_class("dsh-settings-brand-row");
        brand_row.set_valign(gtk4::Align::Center);
        brand_row.append(&brand_icon());
        let brand = gtk4::Label::new(Some(&i18n::t("wt.settings.nav_brand")));
        brand.add_css_class("dsh-settings-brand");
        brand.set_xalign(0.0);
        brand.set_hexpand(true);
        let pkg_version = env!("CARGO_PKG_VERSION");
        let version_text = i18n::t_args("wt.settings.brand_version", &[("version", pkg_version)]);
        let version = gtk4::Label::new(Some(&version_text));
        version.add_css_class("dsh-settings-version");
        brand_row.append(&brand);
        brand_row.append(&version);
        nav.append(&brand_row);

        let stack = gtk4::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);

        let backends = backends_page::BackendsPage::new();
        let pet = pet_page::PetPage::new();
        let assistant = assistant_page::AssistantPage::new();
        let general = general_page::GeneralPage::new();

        for (page, content) in [
            (SettingsPage::Backends, wrap_scrolled(backends.root())),
            (SettingsPage::Pet, wrap_scrolled(pet.root())),
            (SettingsPage::Assistant, wrap_scrolled(assistant.root())),
            (SettingsPage::General, wrap_scrolled(general.root())),
        ] {
            stack.add_named(&content, Some(page.name()));
        }

        let mut nav_buttons = Vec::new();
        for page in SettingsPage::ALL {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row.set_valign(gtk4::Align::Center);
            row.append(&icons::widget(nav_icon(page), 15));
            let label = gtk4::Label::new(Some(&page.title()));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            row.append(&label);
            let button = gtk4::Button::new();
            button.set_child(Some(&row));
            button.add_css_class("dsh-settings-nav-item");
            button.set_halign(gtk4::Align::Fill);
            nav.append(&button);
            nav_buttons.push((page, button));
        }
        root.append(&nav);
        root.append(&stack);
        window.set_child(Some(&root));

        let settings = Rc::new(Self {
            window,
            stack,
            nav_buttons,
            backends,
            pet,
            assistant,
            general,
        });
        settings.install_interactions();
        application.add_window(&settings.window);
        settings
    }

    fn install_interactions(self: &Rc<Self>) {
        for (page, button) in &self.nav_buttons {
            let weak = Rc::downgrade(self);
            let page = *page;
            button.connect_clicked(move |_| {
                if let Some(settings) = weak.upgrade() {
                    settings.show_page(page);
                }
            });
        }
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                if let Some(settings) = weak.upgrade() {
                    let composing = gtk4::prelude::GtkWindowExt::focus(&settings.window)
                        .is_some_and(|focus| widget_ime_composing(&focus));
                    if !ime_allows_commit(composing) {
                        return glib::Propagation::Proceed;
                    }
                    settings.window.set_visible(false);
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(keys);
    }

    fn show_page(self: &Rc<Self>, page: SettingsPage) {
        self.stack.set_visible_child_name(page.name());
        for (candidate, button) in &self.nav_buttons {
            if *candidate == page {
                button.add_css_class("is-active");
            } else {
                button.remove_css_class("is-active");
            }
        }
        match page {
            SettingsPage::Backends => self.backends.refresh(),
            SettingsPage::Pet => self.pet.refresh(),
            SettingsPage::Assistant => self.assistant.refresh(),
            SettingsPage::General => self.general.refresh(),
        }
        self.window.present();
    }
}

/// IME 组词态下禁止触发保存 / 关窗；未组词时正常提交。
pub(crate) fn ime_allows_commit(composing: bool) -> bool {
    !composing
}

/// 判断 Entry 自带的 GtkIMContext 是否处于 preedit 组词态。
pub(crate) fn widget_ime_composing(widget: &gtk4::Widget) -> bool {
    let Some(entry) = widget.downcast_ref::<gtk4::Entry>() else {
        return false;
    };
    let controllers = entry.observe_controllers();
    (0..controllers.n_items()).any(|index| {
        controllers
            .item(index)
            .and_downcast::<gtk4::EventControllerKey>()
            .and_then(|controller| controller.im_context())
            .is_some_and(|context| !context.preedit_string().0.is_empty())
    })
}

/// 为设置页 Entry 接线回车保存：IME 组词时按回车选词不误触发保存。
pub(crate) fn connect_entry_save(entry: &gtk4::Entry, save: impl Fn() + 'static) {
    entry.connect_activate(move |entry| {
        let controllers = entry.observe_controllers();
        let composing = (0..controllers.n_items()).any(|index| {
            controllers
                .item(index)
                .and_downcast::<gtk4::EventControllerKey>()
                .and_then(|controller| controller.im_context())
                .is_some_and(|context| !context.preedit_string().0.is_empty())
        });
        if !ime_allows_commit(composing) {
            return;
        }
        save();
    });
}

// ---------------------------------------------------------------------------
// 页面共享构建辅助（全部沿用 style.rs 语义类）
// ---------------------------------------------------------------------------

/// 品牌行应用图标：内嵌渲染好的 512px PNG，直接裁成 28px 展示；解码失败时退回通用机器人图标。
fn brand_icon() -> gtk4::Widget {
    let bytes = glib::Bytes::from_static(APP_ICON_PNG);
    match gtk4::gdk::Texture::from_bytes(&bytes) {
        Ok(texture) => {
            let picture = gtk4::Picture::for_paintable(&texture);
            picture.set_size_request(28, 28);
            picture.set_content_fit(gtk4::ContentFit::Contain);
            picture.set_halign(gtk4::Align::Center);
            picture.set_valign(gtk4::Align::Center);
            picture.set_can_target(false);
            picture.upcast()
        }
        Err(_) => icons::widget(Icon::Bot, 20).upcast(),
    }
}

/// 页面骨架：标题 + 单行说明 + 内容容器。
pub(crate) fn page_shell(title: &str, description: &str) -> (gtk4::Box, gtk4::Box) {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    page.add_css_class("dsh-settings-page");
    let title_label = gtk4::Label::new(Some(title));
    title_label.add_css_class("dsh-settings-title");
    title_label.set_xalign(0.0);
    page.append(&title_label);
    if !description.is_empty() {
        let description_label = gtk4::Label::new(Some(description));
        description_label.add_css_class("dsh-settings-muted");
        description_label.set_xalign(0.0);
        description_label.set_wrap(true);
        page.append(&description_label);
    }
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    content.set_hexpand(true);
    page.append(&content);
    (page, content)
}

fn nav_icon(page: SettingsPage) -> Icon {
    match page {
        SettingsPage::Backends => Icon::Plug,
        SettingsPage::Pet => Icon::Sparkle,
        SettingsPage::Assistant => Icon::Sliders,
        SettingsPage::General => Icon::Settings,
    }
}

/// 实心分层卡片：大区块用 `surface_subtle` 背景，不使用边框套娃。
pub(crate) fn section_card() -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    card.add_css_class("dsh-settings-section");
    card
}

/// 统一左标题/说明 + 右控件的设置行，确保四页垂直对齐节奏一致。
pub(crate) fn setting_row(
    title: &str,
    subtitle: Option<&str>,
    control: &impl IsA<gtk4::Widget>,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    row.add_css_class("dsh-settings-switch-row");
    row.set_valign(gtk4::Align::Center);
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    let title_label = body_label(title);
    text.append(&title_label);
    if let Some(sub) = subtitle.filter(|value| !value.trim().is_empty()) {
        text.append(&muted_label(sub));
    }
    control.set_valign(gtk4::Align::Center);
    row.append(&text);
    row.append(control);
    row
}

/// 卡片内行间细微色阶分隔（纯底色，不使用 CSS 1px 线框）。
pub(crate) fn row_divider() -> gtk4::Box {
    let divider = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    divider.add_css_class("dsh-settings-row-divider");
    divider
}

/// 自动换行的胶囊流容器（用于多个 Bot / 桌宠形象选择，防止横向撑爆窗口）。
pub(crate) fn flow_box() -> gtk4::FlowBox {
    let flow = gtk4::FlowBox::new();
    flow.add_css_class("dsh-settings-flow");
    flow.set_selection_mode(gtk4::SelectionMode::None);
    flow.set_homogeneous(false);
    flow.set_row_spacing(6);
    flow.set_column_spacing(6);
    flow.set_max_children_per_line(12);
    flow.set_halign(gtk4::Align::Fill);
    flow
}

/// 胶囊按钮（带可选勾选图标）。
pub(crate) fn selectable_chip(label: &str, selected: bool) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.set_valign(gtk4::Align::Center);
    if selected {
        content.append(&icons::widget(Icon::Check, 12));
    }
    let text = gtk4::Label::new(Some(label));
    text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    text.set_max_width_chars(24);
    content.append(&text);
    let button = gtk4::Button::new();
    button.add_css_class("dsh-chip-token");
    if selected {
        button.add_css_class("is-selected");
    }
    button.set_child(Some(&content));
    button.update_property(&[gtk4::accessible::Property::Label(label)]);
    button
}

pub(crate) fn body_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("dsh-settings-body");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

pub(crate) fn muted_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("dsh-settings-muted");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

pub(crate) fn heading_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("dsh-settings-heading");
    label.set_xalign(0.0);
    label
}

pub(crate) fn secondary_button(label: &str) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    button.add_css_class("dsh-btn-secondary");
    button
}

pub(crate) fn wrap_scrolled(child: &gtk4::Box) -> gtk4::ScrolledWindow {
    let scrolled = gtk4::ScrolledWindow::new();
    scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_child(Some(child));
    scrolled
}

/// 用系统默认应用打开本地路径（日志目录等）。
pub(crate) fn open_with_default_app(path: &std::path::Path) {
    if let Err(error) = std::process::Command::new("xdg-open").arg(path).spawn() {
        log::warn!("cannot open {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composition_blocks_commit_and_escape() {
        assert!(ime_allows_commit(false));
        assert!(!ime_allows_commit(true));
    }

    #[test]
    fn plain_entry_activate_triggers_save_without_composition() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let entry = gtk4::Entry::new();
            assert!(!widget_ime_composing(entry.upcast_ref()));
            let calls = Rc::new(std::cell::Cell::new(0u32));
            let target = Rc::clone(&calls);
            connect_entry_save(&entry, move || target.set(target.get() + 1));
            entry.emit_activate();
            assert_eq!(calls.get(), 1);
        });
    }

    #[test]
    fn sidebar_blocks_child_hexpand_propagation() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let nav = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            nav.set_hexpand(false);
            nav.set_size_request(196, -1);
            let label = gtk4::Label::new(Some("BOT Glance"));
            label.set_hexpand(true);
            nav.append(&label);
            assert!(
                !nav.compute_expand(gtk4::Orientation::Horizontal),
                "settings sidebar must not inherit child hexpand"
            );
        });
    }
}

//! 原生 GTK4 设置中心：单一窗口、左侧固定四项导航与四页内容。
//!
//! 所有页面复用 `style.rs` 的明暗双模 `SurfaceTokens` 令牌（不新造主题系统、不硬编码色值、
//! 不使用毛玻璃文字容器）。设置中心完全不依赖 WebKit6。

pub mod assistant_page;
pub mod backends_page;
pub mod general_page;
pub mod lines_page;
mod model;
pub mod pet_page;
pub mod quota_page;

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
    quota: Rc<quota_page::QuotaPage>,
    lines: Rc<lines_page::LinesPage>,
    assistant: Rc<assistant_page::AssistantPage>,
    general: Rc<general_page::GeneralPage>,
}

impl SettingsWindow {
    fn new(application: &gtk4::Application) -> Rc<Self> {
        crate::style::install_shared();
        let window = gtk4::Window::new();
        window.set_title(Some(&i18n::t("wt.settings.window_title")));
        window.set_default_size(960, 720);
        window.set_size_request(820, 600);
        window.add_css_class("dsh-settings-window");
        window.set_hide_on_close(true);

        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        let nav = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        nav.add_css_class("dsh-settings-nav");
        // 显式关闭侧栏横向扩展，阻断内部 label 的 hexpand 向上传播，避免侧栏随窗口等比拉宽。
        nav.set_hexpand(false);
        nav.set_halign(gtk4::Align::Start);
        nav.set_valign(gtk4::Align::Fill);
        nav.set_size_request(228, -1);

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
        let quota = quota_page::QuotaPage::new();
        let lines = lines_page::LinesPage::new();
        let assistant = assistant_page::AssistantPage::new();
        let general = general_page::GeneralPage::new();

        for (page, content) in [
            (SettingsPage::Backends, wrap_scrolled(backends.root())),
            (SettingsPage::Pet, wrap_scrolled(pet.root())),
            (SettingsPage::Quota, wrap_scrolled(quota.root())),
            (SettingsPage::Lines, wrap_scrolled(lines.root())),
            (SettingsPage::Assistant, wrap_scrolled(assistant.root())),
            (SettingsPage::General, wrap_scrolled(general.root())),
        ] {
            stack.add_named(&content, Some(page.name()));
        }

        let mut nav_buttons = Vec::new();
        let mut current_group = None;
        for page in SettingsPage::ALL {
            let group = page.group();
            if current_group != Some(group) {
                current_group = Some(group);
                let group_label = gtk4::Label::new(Some(&group.title()));
                group_label.add_css_class("dsh-settings-nav-group");
                group_label.set_xalign(0.0);
                nav.append(&group_label);
            }
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row.set_valign(gtk4::Align::Center);
            row.append(&icon_tile(nav_icon(page), 18, 32, "dsh-settings-nav-tile"));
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
            quota,
            lines,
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
            SettingsPage::Quota => self.quota.refresh(),
            SettingsPage::Lines => self.lines.refresh(),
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

/// 品牌行应用图标：内嵌渲染好的 512px PNG，按逻辑尺寸缩放绘制；解码失败时退回通用机器人图标。
fn brand_icon() -> gtk4::Widget {
    let bytes = glib::Bytes::from_static(APP_ICON_PNG);
    gtk4::gdk::Texture::from_bytes(&bytes)
        .ok()
        .and_then(|texture| texture_preview(&texture, 28))
        .unwrap_or_else(|| icons::widget(Icon::Bot, 20).upcast())
}

/// 把任意尺寸的 PNG 纹理按等比缩放绘制成固定尺寸的 Cairo 缩略图，避免 GtkPicture 撑大布局。
pub(crate) fn texture_preview(texture: &gtk4::gdk::Texture, size: i32) -> Option<gtk4::Widget> {
    let width = texture.width();
    let height = texture.height();
    if width <= 0 || height <= 0 {
        return None;
    }
    let stride = width * 4;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    texture.download(&mut pixels, stride as usize);
    let surface = gtk4::cairo::ImageSurface::create_for_data(
        pixels,
        gtk4::cairo::Format::ARgb32,
        width,
        height,
        stride,
    )
    .ok()?;
    let area = gtk4::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk4::Align::Center);
    area.set_valign(gtk4::Align::Center);
    area.set_can_target(false);
    area.set_draw_func(move |_, cr, w, h| {
        let w = f64::from(w);
        let h = f64::from(h);
        let scale = (w / f64::from(width)).min(h / f64::from(height));
        let draw_w = f64::from(width) * scale;
        let draw_h = f64::from(height) * scale;
        let x = (w - draw_w) * 0.5;
        let y = (h - draw_h) * 0.5;
        let radius = f64::from(size) * 0.22;
        let r = radius.min(draw_w * 0.5).min(draw_h * 0.5);
        cr.new_sub_path();
        cr.arc(x + draw_w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.arc(
            x + draw_w - r,
            y + draw_h - r,
            r,
            0.0,
            std::f64::consts::FRAC_PI_2,
        );
        cr.arc(
            x + r,
            y + draw_h - r,
            r,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cr.arc(
            x + r,
            y + r,
            r,
            std::f64::consts::PI,
            1.5 * std::f64::consts::PI,
        );
        cr.close_path();
        cr.clip();
        cr.translate(x, y);
        cr.scale(scale, scale);
        let _ = cr.set_source_surface(&surface, 0.0, 0.0);
        let _ = cr.paint();
    });
    Some(area.upcast())
}

/// 页面骨架：大图标标题区 + 布局容器。
pub(crate) fn page_shell(icon: Icon, title: &str, description: &str) -> (gtk4::Box, gtk4::Box) {
    page_shell_inner(icon, title, description, None)
}

/// 带右上角操作按钮的页面骨架（「后端与插件」页的刷新按钮使用）。
pub(crate) fn page_shell_with_action(
    icon: Icon,
    title: &str,
    description: &str,
    action: &gtk4::Button,
) -> (gtk4::Box, gtk4::Box) {
    page_shell_inner(icon, title, description, Some(action))
}

fn page_shell_inner(
    icon: Icon,
    title: &str,
    description: &str,
    action: Option<&gtk4::Button>,
) -> (gtk4::Box, gtk4::Box) {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    page.add_css_class("dsh-settings-page");
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    header.set_valign(gtk4::Align::Center);
    header.add_css_class("dsh-settings-page-head");
    header.append(&icon_tile(icon, 28, 56, "dsh-settings-page-icon"));
    let heading = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    heading.set_hexpand(true);
    heading.set_valign(gtk4::Align::Center);
    let title_label = gtk4::Label::new(Some(title));
    title_label.add_css_class("dsh-settings-title");
    title_label.set_xalign(0.0);
    heading.append(&title_label);
    if !description.is_empty() {
        let description_label = gtk4::Label::new(Some(description));
        description_label.add_css_class("dsh-settings-description");
        description_label.set_xalign(0.0);
        description_label.set_wrap(true);
        heading.append(&description_label);
    }
    header.append(&heading);
    if let Some(action) = action {
        action.set_valign(gtk4::Align::Center);
        header.append(action);
    }
    page.append(&header);
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    content.set_hexpand(true);
    page.append(&content);
    (page, content)
}

fn nav_icon(page: SettingsPage) -> Icon {
    match page {
        SettingsPage::Backends => Icon::Plug,
        SettingsPage::Pet => Icon::Companion,
        SettingsPage::Quota => Icon::Gauge,
        SettingsPage::Lines => Icon::Quote,
        SettingsPage::Assistant => Icon::Sliders,
        SettingsPage::General => Icon::Settings,
    }
}

/// 实心分层卡片：大区块用 `surface_subtle` 背景，不使用边框套娃。
pub(crate) fn section_card() -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.add_css_class("dsh-settings-section");
    card
}

/// 卡片顶部标题行：图标底座 + 标题 + 可选一句说明。
pub(crate) fn section_header(icon: Icon, title: &str, subtitle: Option<&str>) -> gtk4::Box {
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    header.add_css_class("dsh-settings-section-head");
    header.set_valign(gtk4::Align::Center);
    header.append(&icon_tile(icon, 18, 32, "dsh-settings-section-icon"));
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    let title_label = gtk4::Label::new(Some(title));
    title_label.add_css_class("dsh-settings-section-title");
    title_label.set_xalign(0.0);
    text.append(&title_label);
    if let Some(sub) = subtitle.filter(|value| !value.trim().is_empty()) {
        text.append(&muted_label(sub));
    }
    header.append(&text);
    header
}

/// 统一左图标/标题/说明 + 右控件的设置行，确保六页垂直对齐节奏一致。
pub(crate) fn setting_row(
    icon: Icon,
    title: &str,
    subtitle: Option<&str>,
    control: &impl IsA<gtk4::Widget>,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    row.add_css_class("dsh-settings-switch-row");
    row.set_valign(gtk4::Align::Center);
    row.append(&icon_tile(icon, 18, 34, "dsh-settings-row-icon"));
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
    flow.set_row_spacing(8);
    flow.set_column_spacing(8);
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

/// 固定尺寸的矢量图标底座：用 `CenterBox` 让图标在两轴上真正居中。
/// 普通 `GtkBox` 的主轴按起点排布非扩展子项，会把图标挤出方块中心。
pub(crate) fn icon_tile(
    icon: Icon,
    icon_size: i32,
    tile_size: i32,
    css_class: &str,
) -> gtk4::CenterBox {
    let tile = gtk4::CenterBox::new();
    tile.add_css_class(css_class);
    tile.set_size_request(tile_size, tile_size);
    tile.set_halign(gtk4::Align::Start);
    tile.set_valign(gtk4::Align::Center);
    tile.set_center_widget(Some(&icons::widget(icon, icon_size)));
    tile
}

/// 可选择的图形卡片：实心表面 + 选中强调色外圈与右上角勾选徽标。
pub(crate) fn choice_card(
    content: &impl IsA<gtk4::Widget>,
    label: &str,
) -> (gtk4::Button, gtk4::CenterBox) {
    let button = gtk4::Button::new();
    button.add_css_class("dsh-choice-card");
    button.update_property(&[gtk4::accessible::Property::Label(label)]);
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(content));
    let check = gtk4::CenterBox::new();
    check.add_css_class("dsh-choice-check");
    check.set_halign(gtk4::Align::End);
    check.set_valign(gtk4::Align::Start);
    check.set_size_request(20, 20);
    check.set_can_target(false);
    check.set_center_widget(Some(&icons::widget(Icon::Check, 12)));
    check.set_visible(false);
    overlay.add_overlay(&check);
    button.set_child(Some(&overlay));
    (button, check)
}

/// 设置页统一的无边框实心 Entry：9px 圆角、5 字符宽、最小 132px。
pub(crate) fn settings_entry() -> gtk4::Entry {
    let entry = gtk4::Entry::new();
    entry.add_css_class("dsh-settings-entry");
    entry.set_width_chars(5);
    entry.set_max_width_chars(5);
    entry.set_size_request(132, -1);
    entry
}

/// 设置页统一的数值 SpinButton：5 字符宽、132px 固定宽度、等宽数字。
pub(crate) fn settings_spin_button(min: f64, max: f64, step: f64) -> gtk4::SpinButton {
    let spin = gtk4::SpinButton::with_range(min, max, step);
    spin.set_numeric(true);
    spin.set_width_chars(5);
    spin.set_size_request(132, -1);
    spin
}

/// 设置页统一的 44×24 胶囊开关。
pub(crate) fn settings_switch() -> gtk4::Switch {
    let switch = gtk4::Switch::new();
    switch.add_css_class("dsh-settings-switch");
    switch
}

/// 表单字段的小标签（分组内层级低于设置行标题）。
pub(crate) fn field_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("dsh-settings-field-label");
    label.set_xalign(0.0);
    label
}

/// 数值读数标签（等宽数字，右对齐）。
pub(crate) fn settings_value_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("dsh-settings-value");
    label.set_xalign(1.0);
    label.set_size_request(40, -1);
    label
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

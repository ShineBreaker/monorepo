//! 桌宠/徽章按需浮层：右键上下文菜单、本地表情包网格与关于卡片。
//!
//! 常驻守护进程零 GTK4；用户右键或打开表情包时，通过 `control.sock` 推送给本模块渲染，
//! 菜单关闭即 `destroy()`，不留任何后台 GTK 资源。

use crate::displays;
use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::i18n;
use bot_glance_shared::ipc::{MenuItemDto, UiRequestKind};
use bot_glance_shared::pet::geometry::displays as gd;
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, EventControllerKey, FlowBox, Image, Label, Orientation,
    PolicyType, ScrolledWindow, SelectionMode, Separator, Window,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub struct PetPopupsHost {
    pub(crate) placement: Rc<displays::Placement>,
    app: gtk4::Application,
    client: UiClient,
    active_window: RefCell<Option<Window>>,
    on_activity_changed: Rc<dyn Fn()>,
}

impl PetPopupsHost {
    pub fn new(
        app: &gtk4::Application,
        client: UiClient,
        on_activity_changed: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            placement: Rc::default(),
            app: app.clone(),
            client,
            active_window: RefCell::new(None),
            on_activity_changed,
        })
    }

    pub fn is_open(&self) -> bool {
        self.active_window.borrow().is_some()
    }

    pub fn close(&self) {
        // destroy 和活跃状态回调都会同步重入，先释放借用。
        let window = self.active_window.take();
        if let Some(win) = window {
            win.destroy();
            (self.on_activity_changed)();
        }
    }

    fn create_popup_window(
        self: &Rc<Self>,
        namespace: &str,
        anchor: (i32, i32),
        width: i32,
        height: i32,
    ) -> Window {
        self.close();
        let (width, height) = displays::window_size(width, height);
        let window = Window::builder()
            .application(&self.app)
            .decorated(false)
            .resizable(false)
            .default_width(width)
            .build();
        self.placement.attach(
            &window,
            namespace,
            (anchor.0, anchor.1, 4, 4),
            (width, height),
            gd::PopupStyle::BelowFirst,
        );

        let key = EventControllerKey::new();
        let weak = Rc::downgrade(self);
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gdk::Key::Escape {
                if let Some(host) = weak.upgrade() {
                    host.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        let weak_close = Rc::downgrade(self);
        window.connect_close_request(move |win| {
            if let Some(host) = weak_close.upgrade() {
                if host.active_window.borrow().as_ref() == Some(win) {
                    host.close();
                }
            }
            glib::Propagation::Stop
        });
        let weak_active = Rc::downgrade(self);
        window.connect_is_active_notify(move |win| {
            if !win.is_active() {
                if let Some(host) = weak_active
                    .upgrade()
                    .filter(|h| h.active_window.borrow().as_ref() == Some(win))
                {
                    host.close();
                }
            }
        });

        window
    }

    /// 主菜单和各级子菜单共用一个跟随窗口，不在菜单内展开缩进树。
    pub fn show_context_menu(
        self: &Rc<Self>,
        anchor: (i32, i32),
        pet_id: String,
        items: Vec<MenuItemDto>,
    ) {
        let est_h = (items.len().min(8) as i32 * MENU_STEP + 26).max(72);
        let window = self.create_popup_window("bot-glance-menu", anchor, 212, est_h);

        let card = GtkBox::new(Orientation::Vertical, 2);
        displays::style_card(&card);

        let pages = Rc::new(MenuPages {
            stack: gtk4::Stack::builder()
                .hhomogeneous(false)
                .vhomogeneous(false)
                .build(),
            previous: RefCell::default(),
            host: Rc::downgrade(self),
            pet_id,
        });
        pages.show(None, &items);
        card.append(&pages.stack);
        // 键盘控制器随窗口销毁；页内按钮只持有弱引用。
        let keys = EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            if matches!(key, gdk::Key::Left | gdk::Key::BackSpace | gdk::Key::Escape)
                && pages.back()
            {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);

        window.set_child(Some(&card));
        self.active_window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();
    }

    /// 渲染本地表情包选择网格。
    pub fn show_meme_picker(
        self: &Rc<Self>,
        anchor: (i32, i32),
        pet_id: String,
        memes: Vec<(String, String, PathBuf)>,
    ) {
        let window = self.create_popup_window("bot-glance-meme", anchor, 328, 288);

        let card = GtkBox::new(Orientation::Vertical, 8);
        displays::style_card(&card);

        let header = GtkBox::new(Orientation::Horizontal, 8);
        let title = Label::new(Some(&i18n::t("wt.pet.meme_title")));
        title.add_css_class("bg-heading");
        title.set_hexpand(true);
        title.set_halign(Align::Start);
        header.append(&title);
        let close_btn = icons::icon_button(
            Icon::Close,
            14,
            &i18n::t("wt.toast.close_tooltip"),
            "bg-btn-ghost",
        );
        close_btn.add_css_class("bg-btn-icon");
        let weak = Rc::downgrade(self);
        close_btn.connect_clicked(move |_| {
            if let Some(h) = weak.upgrade() {
                h.close();
            }
        });
        header.append(&close_btn);
        card.append(&header);

        let flow = FlowBox::new();
        flow.set_selection_mode(SelectionMode::None);
        flow.set_max_children_per_line(4);
        flow.set_column_spacing(6);
        flow.set_row_spacing(6);
        for (name, desc, path) in memes {
            let btn = Button::new();
            btn.add_css_class("bg-btn-secondary");
            if !desc.trim().is_empty() {
                btn.set_tooltip_text(Some(&desc));
            } else {
                btn.set_tooltip_text(Some(&name));
            }
            let img = Image::from_file(&path);
            img.set_pixel_size(64);
            btn.set_child(Some(&img));
            let client = self.client.clone();
            let pid = pet_id.clone();
            let weak_pick = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                client.fire(UiRequestKind::PickMeme {
                    pet_id: pid.clone(),
                    name: name.clone(),
                });
                if let Some(h) = weak_pick.upgrade() {
                    h.close();
                }
            });
            flow.insert(&btn, -1);
        }

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .min_content_height(220)
            .max_content_height(320)
            .build();
        scroll.set_child(Some(&flow));
        card.append(&scroll);

        window.set_child(Some(&card));
        self.active_window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();
    }

    /// 渲染简洁的关于浮卡。
    pub fn show_about(self: &Rc<Self>, anchor: (i32, i32), title_text: String, lines: Vec<String>) {
        let window = self.create_popup_window("bot-glance-about", anchor, 308, 128);
        let card = GtkBox::new(Orientation::Vertical, 8);
        displays::style_card(&card);

        let header = GtkBox::new(Orientation::Horizontal, 8);
        let title = Label::new(Some(&title_text));
        title.add_css_class("bg-heading");
        title.set_hexpand(true);
        title.set_halign(Align::Start);
        header.append(&title);
        let close_btn = icons::icon_button(
            Icon::Close,
            14,
            &i18n::t("wt.toast.close_tooltip"),
            "bg-btn-ghost",
        );
        close_btn.add_css_class("bg-btn-icon");
        let weak = Rc::downgrade(self);
        close_btn.connect_clicked(move |_| {
            if let Some(h) = weak.upgrade() {
                h.close();
            }
        });
        header.append(&close_btn);
        card.append(&header);

        for line in lines {
            let lbl = Label::new(Some(&line));
            lbl.add_css_class("bg-secondary");
            lbl.set_wrap(true);
            lbl.set_xalign(0.0);
            lbl.set_selectable(true);
            card.append(&lbl);
        }

        window.set_child(Some(&card));
        self.active_window.replace(Some(window.clone()));
        window.present();
        (self.on_activity_changed)();
    }
}

// 36px 内容高度、上下各 4px 内边距，再加 2px 行间距。
const MENU_STEP: i32 = 46;

struct MenuPages {
    stack: gtk4::Stack,
    previous: RefCell<Vec<(gtk4::Widget, Button)>>,
    host: std::rc::Weak<PetPopupsHost>,
    pet_id: String,
}

impl MenuPages {
    fn back(&self) -> bool {
        let Some((parent, trigger)) = self.previous.borrow_mut().pop() else {
            return false;
        };
        let child = self.stack.visible_child();
        self.stack.set_visible_child(&parent);
        if let Some(child) = child {
            self.stack.remove(&child);
        }
        trigger.grab_focus();
        true
    }

    fn show(self: &Rc<Self>, title: Option<&str>, items: &[MenuItemDto]) {
        let page = GtkBox::new(Orientation::Vertical, 2);
        if let Some(title) = title {
            // 返回行留在滚动区之外，即使长列表滚到底也能直接返回。
            let back = menu_row(title, Some(Icon::ChevronLeft));
            let hint = i18n::t("wt.pet.menu_back");
            back.set_tooltip_text(Some(&hint));
            back.update_property(&[
                gtk4::accessible::Property::Label(&hint),
                gtk4::accessible::Property::Description(title),
            ]);
            let weak = Rc::downgrade(self);
            back.connect_clicked(move |_| {
                if let Some(nav) = weak.upgrade() {
                    nav.back();
                }
            });
            page.append(&back);
            let divider = Separator::new(Orientation::Horizontal);
            divider.add_css_class("bg-divider");
            page.append(&divider);
        }
        let rows = if title.is_some() { 7 } else { 8 };
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .max_content_height(rows * MENU_STEP - 2)
            .propagate_natural_height(true)
            .build();
        let list = GtkBox::new(Orientation::Vertical, 2);
        for item in items {
            if item.separator {
                let sep = Separator::new(Orientation::Horizontal);
                sep.add_css_class("bg-divider");
                list.append(&sep);
                continue;
            }
            let icon = if !item.children.is_empty() {
                Some(Icon::ChevronRight)
            } else {
                item.checked.then_some(Icon::Check)
            };
            let row = menu_row(&item.label, icon);
            if !item.children.is_empty() {
                let weak = Rc::downgrade(self);
                let children = item.children.clone();
                let title = item.label.clone();
                row.connect_clicked(move |button| {
                    let Some(nav) = weak.upgrade() else {
                        return;
                    };
                    let Some(parent) = nav.stack.visible_child() else {
                        return;
                    };
                    nav.previous.borrow_mut().push((parent, button.clone()));
                    nav.show(Some(&title), &children);
                });
                let keys = EventControllerKey::new();
                keys.connect_key_pressed(move |ctrl, key, _, _| {
                    if key == gdk::Key::Right {
                        if let Some(btn) = ctrl.widget().and_downcast::<Button>() {
                            btn.emit_clicked();
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                });
                row.add_controller(keys);
            } else if let Some(action) = item.action.clone() {
                let weak = self.host.clone();
                let pet_id = self.pet_id.clone();
                row.connect_clicked(move |_| {
                    if let Some(host) = weak.upgrade() {
                        host.client.fire(UiRequestKind::PetMenuAction {
                            pet_id: pet_id.clone(),
                            action: action.clone(),
                        });
                        host.close();
                    }
                });
            } else {
                row.set_sensitive(false);
            }
            list.append(&row);
        }
        scroll.set_child(Some(&list));
        page.append(&scroll);
        self.stack.add_child(&page);
        self.stack.set_visible_child(&page);
        if title.is_some() {
            list.child_focus(gtk4::DirectionType::TabForward);
        }
    }
}

fn menu_row(text: &str, icon: Option<Icon>) -> Button {
    let button = Button::new();
    button.add_css_class("bg-btn-ghost");
    button.add_css_class("bg-menu-row");
    let content = GtkBox::new(Orientation::Horizontal, 8);
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_single_line_mode(true);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    content.append(&label);
    if let Some(icon) = icon {
        let mark = icons::widget(icon, 14);
        if icon == Icon::ChevronLeft {
            content.prepend(&mark);
        } else {
            content.append(&mark);
        }
    }
    label.set_has_tooltip(true);
    label.connect_query_tooltip(|lbl, _, _, _, tooltip| {
        if !lbl.layout().is_ellipsized() {
            return false;
        }
        tooltip.set_text(Some(&lbl.text()));
        true
    });
    button.set_child(Some(&content));
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested_menu() -> Vec<MenuItemDto> {
        let item = |name: &str, children: Vec<MenuItemDto>| MenuItemDto {
            label: name.into(),
            action: children.is_empty().then(|| "anim:idle".into()),
            checked: false,
            separator: false,
            children,
        };
        vec![
            item("0", vec![]),
            item("1", vec![item("2", vec![item("3", vec![])])]),
        ]
    }

    #[test]
    #[ignore = "需要隔离的 Xvfb、HOME 和 D-Bus"]
    fn isolated_menu_navigation_keeps_uniform_rows_and_restores_the_parent() {
        let home = std::env::var_os("BOT_GLANCE_UI_TEST_HOME").unwrap();
        assert_eq!(std::env::var_os("HOME").unwrap(), home);
        gtk4::init().unwrap();
        crate::style::install_shared();
        let nav = Rc::new(MenuPages {
            stack: gtk4::Stack::new(),
            previous: RefCell::default(),
            host: std::rc::Weak::new(),
            pet_id: "main".into(),
        });
        let page = || nav.stack.visible_child().unwrap();
        let row = |index: u32| {
            let scroll = page()
                .last_child()
                .unwrap()
                .downcast::<ScrolledWindow>()
                .unwrap();
            let viewport = scroll
                .child()
                .unwrap()
                .downcast::<gtk4::Viewport>()
                .unwrap();
            let list = viewport.child().unwrap();
            let button = list
                .observe_children()
                .item(index)
                .and_downcast::<Button>()
                .unwrap();
            assert!(button.has_css_class("bg-menu-row") && button.has_css_class("bg-btn-ghost"));
            button
        };
        // 焦点交接需要实际的 GtkRoot，不能只用未挂载的 Stack 测试。
        let window = Window::new();
        window.set_child(Some(&nav.stack));
        nav.show(None, &nested_menu());
        window.present();
        let root = page();
        let height = row(0).measure(Orientation::Vertical, -1).1;
        assert_eq!(row(1).measure(Orientation::Vertical, -1).1, height);
        row(1).emit_clicked();
        let category = page();
        assert_ne!(category, root);
        assert_eq!(row(0).measure(Orientation::Vertical, -1).1, height);
        row(0).emit_clicked();
        assert_ne!(page(), category);
        assert_eq!(row(0).measure(Orientation::Vertical, -1).1, height);
        page()
            .first_child()
            .unwrap()
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        assert_eq!(page(), category);
        assert!(nav.back());
        assert_eq!(page(), root);
        assert!(!nav.back());
        assert_eq!(nav.stack.pages().n_items(), 1);
        assert_eq!(
            gtk4::prelude::GtkWindowExt::focus(&window),
            Some(row(1).upcast())
        );
        window.destroy();
    }
}

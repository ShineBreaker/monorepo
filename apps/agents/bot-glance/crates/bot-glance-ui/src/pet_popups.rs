//! 桌宠/徽章按需浮层：右键上下文菜单、本地表情包网格与关于卡片。
//!
//! 常驻守护进程零 GTK4；用户右键或打开表情包时，通过 `control.sock` 推送给本模块渲染，
//! 菜单关闭即 `destroy()`，不留任何后台 GTK 资源。

use crate::icons::{self, Icon};
use crate::ipc_client::UiClient;
use bot_glance_core::i18n;
use bot_glance_shared::ipc::{MenuItemDto, UiRequestKind};
use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, EventControllerKey, FlowBox, Image, Label, Orientation,
    PolicyType, ScrolledWindow, SelectionMode, Separator, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub struct PetPopupsHost {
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
        let window = Window::builder()
            .application(&self.app)
            .decorated(false)
            .resizable(false)
            .default_width(width)
            .build();
        window.add_css_class("bg-transparent-layer");
        if crate::displays::layer_shell_supported() {
            window.init_layer_shell();
            window.set_namespace(Some(namespace));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::OnDemand);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
            let pos = crate::displays::popup_target_global(
                (anchor.0, anchor.1, 4, 4),
                (width, height),
                bot_glance_shared::pet::geometry::displays::PopupStyle::BelowFirst,
                4,
            );
            crate::displays::place_window_at_global(&window, pos);
        }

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

    /// 渲染桌宠/徽章右键菜单（支持子菜单折叠展开）。
    pub fn show_context_menu(
        self: &Rc<Self>,
        anchor: (i32, i32),
        pet_id: String,
        items: Vec<MenuItemDto>,
    ) {
        let est_h = (items.len() as i32 * 36 + 24).clamp(120, 420);
        let window = self.create_popup_window("bot-glance-menu", anchor, 224, est_h);

        let card = GtkBox::new(Orientation::Vertical, 2);
        card.add_css_class("bg-popup-card");
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(6);
        card.set_margin_end(6);

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .max_content_height(380)
            .propagate_natural_height(true)
            .build();
        let list = GtkBox::new(Orientation::Vertical, 2);
        populate_menu_items(&list, &items, &pet_id, &self.client, self);
        scroll.set_child(Some(&list));
        card.append(&scroll);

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
        let window = self.create_popup_window("bot-glance-meme", anchor, 340, 300);

        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("bg-popup-card");
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(6);
        card.set_margin_end(6);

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
        let window = self.create_popup_window("bot-glance-about", anchor, 320, 140);
        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("bg-popup-card");
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(6);
        card.set_margin_end(6);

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

fn populate_menu_items(
    container: &GtkBox,
    items: &[MenuItemDto],
    pet_id: &str,
    client: &UiClient,
    host: &Rc<PetPopupsHost>,
) {
    for item in items {
        if item.separator {
            let sep = Separator::new(Orientation::Horizontal);
            sep.add_css_class("bg-divider");
            container.append(&sep);
            continue;
        }
        if !item.children.is_empty() {
            let exp = gtk4::Expander::new(Some(&item.label));
            let sub = GtkBox::new(Orientation::Vertical, 2);
            sub.set_margin_start(12);
            populate_menu_items(&sub, &item.children, pet_id, client, host);
            exp.set_child(Some(&sub));
            container.append(&exp);
            continue;
        }
        let btn = Button::new();
        btn.add_css_class("bg-btn-ghost");
        btn.add_css_class("bg-menu-row");
        let lbl = Label::new(Some(&item.label));
        lbl.set_halign(Align::Start);
        lbl.set_hexpand(true);
        btn.set_child(Some(&lbl));
        if let Some(act) = item.action.clone() {
            let c = client.clone();
            let pid = pet_id.to_owned();
            let weak = Rc::downgrade(host);
            btn.connect_clicked(move |_| {
                c.fire(UiRequestKind::PetMenuAction {
                    pet_id: pid.clone(),
                    action: act.clone(),
                });
                if let Some(h) = weak.upgrade() {
                    h.close();
                }
            });
        }
        container.append(&btn);
    }
}
